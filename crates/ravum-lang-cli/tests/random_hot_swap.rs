//! Generative oracle for per-function hot swap (`HotEngine`, the engine of
//! `watch --backend jit`). Each seed is a session of successive random edits
//! of one program.
//!
//! * **On-demand entry** (`main`): after each adopted edit the swapped runner
//!   must print and end exactly as a fresh JIT build and the interpreter of
//!   the edited source, and as its publication (`run`, rustc) for the last
//!   version of each session (every version in the campaign). Generated edits:
//!   statement and body rewrites, a helper's parameter type (`i64`/`i32`, so
//!   its callers change), add/remove/rename a function, definitions reordered,
//!   string literals, traps added and removed, thread or task use appearing and
//!   disappearing, `main` becoming fallible and back, return to an earlier
//!   version, edits published without being adopted; refused: the entry renamed
//!   (`main` has no other signature the checker accepts).
//! * **Real-time DSP entry** (`process_sample(&mut State, f32)`): output and
//!   state against a Rust model of the edited source, and against a fresh
//!   engine given the same state. Generated edits: formulas, a helper, fields
//!   added or removed with `migrate`, traps on some samples (rollback);
//!   refused: a schema change without (or with a stale) `migrate`, a trapping
//!   `migrate`, another entry signature, a renamed entry, a `println`.
//!
//! Not generated: `HostCall` (UI) entries, stateless `f32`/`f64` entries,
//! concurrent publication from a second thread (see `hot_swap`,
//! `hot_threads`), `ravum-lang watch`'s file loop, the rustc `--reload` path.
//!
//! Long campaign: `RAVUM_HOT_SEED=0 RAVUM_HOT_COUNT=200
//! cargo test --release -p ravum-lang-cli --test random_hot_swap -- --ignored --nocapture`

mod random_engines;

use std::fmt::Write;

use random_engines::{campaign_range, differs, host, in_process, Package, Rng};
use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::DEFAULT_STEPS;
use ravum_lang_jit::hot::{HotEngine, Refusal, RtRunner};

// ---- on-demand entry ---------------------------------------------------------

#[derive(Clone)]
enum Stmt {
    Text(String),
    /// `n` takes the callee's result; the flag runs it on a thread or a task.
    Call(usize, u64, bool),
}

#[derive(Clone)]
struct Func {
    id: usize,
    name: String,
    narrow: bool,
    body: Vec<Stmt>,
}

#[derive(Clone)]
struct Program {
    /// Callees have a greater id than their callers: no recursion.
    funcs: Vec<Func>,
    next_id: usize,
    /// Definition order.
    reversed: bool,
    /// Threads or tasks, never both (the IR refuses the mix).
    tasks: bool,
    /// `main` returns `Result`: the lowering wraps it.
    fallible: bool,
}

#[derive(Default, Debug)]
struct Stats {
    sessions: u64,
    adopted: u64,
    unadopted: u64,
    refused: u64,
    publications: u64,
    panics: u64,
    recompiled: u64,
    reused: u64,
    migrations: u64,
    rollbacks: u64,
    samples: u64,
}

fn statement(rng: &mut Rng, p: &Program, id: usize) -> Stmt {
    let later: Vec<usize> = p.funcs.iter().map(|f| f.id).filter(|c| *c > id).collect();
    let k = rng.below(40);
    let text = match rng.below(9) {
        0 | 1 if !later.is_empty() => {
            return Stmt::Call(*rng.pick(&later), k, rng.chance(4));
        }
        0 => format!("n = (n * {} + {k}) % 10007;", 1 + rng.below(9)),
        2 => format!("io::println((n + {k}).to_string().as_str());"),
        3 => {
            let word = *rng.pick(&["a", "bb", "é", "swap", ""]);
            format!("{{ let mut s: String = String::from(\"{word}{k}\"); s.push_str(n.to_string().as_str()); io::println(s.as_str()); n = n + s.len() as i64; }}")
        }
        4 => format!("for i in 0..{} {{ n = n + i as i64 * {k}; }}", rng.below(5)),
        5 => format!("{{ let mut v: Vec<i64> = Vec::new(); v.push(n); v.push({k}); n = v[0] + v[1] + v.len() as i64; }}"),
        6 => format!("if n % {} == 0 {{ n = n + {k}; }} else {{ io::println(\"odd {k}\"); }}", 2 + rng.below(3)),
        7 => format!("{{ let q: Pair = Pair {{ a: n, b: {k} }}; n = q.a - q.b; }}"),
        _ => format!("n = n - {k};"),
    };
    Stmt::Text(text)
}

fn body(rng: &mut Rng, p: &Program, id: usize) -> Vec<Stmt> {
    (0..1 + rng.below(4))
        .map(|_| statement(rng, p, id))
        .collect()
}

impl Program {
    fn new(rng: &mut Rng) -> Self {
        let count = 2 + rng.below(5) as usize;
        let mut p = Program {
            funcs: (0..count)
                .map(|id| Func {
                    id,
                    name: format!("g{id}"),
                    narrow: rng.chance(3),
                    body: Vec::new(),
                })
                .collect(),
            next_id: count,
            reversed: false,
            tasks: rng.chance(2),
            fallible: false,
        };
        for i in 0..count {
            p.funcs[i].body = body(rng, &p, i);
        }
        p
    }

    fn render(&self, entry: &str) -> String {
        let mut out = String::from(
            "use std::io;\nuse std::task;\nuse std::thread;\n\nstruct Pair { a: i64, b: i64 }\n",
        );
        let effects = "effects(io, alloc, thread, async, panic)";
        let mut order: Vec<&Func> = self.funcs.iter().collect();
        if self.reversed {
            order.reverse();
        }
        let mut wrappers = std::collections::BTreeSet::new();
        for f in order {
            let ty = if f.narrow { "i32" } else { "i64" };
            writeln!(
                out,
                "fn {}(x: {ty}) -> i64 {effects} {{\n    let mut n: i64 = x as i64;",
                f.name
            )
            .unwrap();
            for s in &f.body {
                match s {
                    Stmt::Text(t) => writeln!(out, "    {t}").unwrap(),
                    Stmt::Call(callee, k, apart) => {
                        let g = self.funcs.iter().find(|g| g.id == *callee).unwrap();
                        let ty = if g.narrow { "i32" } else { "i64" };
                        let arg = format!("((n % 50) as {ty} + {k}{ty})");
                        let name = &g.name;
                        let call = if *apart {
                            // The IR refuses a handle bound in an inner block.
                            wrappers.insert(g.id);
                            format!("apart_{name}({arg})")
                        } else {
                            format!("{name}({arg})")
                        };
                        writeln!(out, "    n = (n + {call}) % 100003;").unwrap();
                    }
                }
            }
            out.push_str("    return n;\n}\n\n");
        }
        for id in wrappers {
            let g = self.funcs.iter().find(|g| g.id == id).unwrap();
            let ty = if g.narrow { "i32" } else { "i64" };
            let name = &g.name;
            if self.tasks {
                writeln!(out, "async fn later_{name}(x: {ty}) -> i64 {effects} {{\n    task::yield_now().await;\n    return {name}(x);\n}}\n\nfn apart_{name}(x: {ty}) -> i64 {effects} {{\n    return task::block_on(later_{name}(x));\n}}\n").unwrap();
            } else {
                writeln!(out, "fn apart_{name}(x: {ty}) -> i64 {effects} {{\n    let h: JoinHandle<i64> = thread::spawn({name}, x);\n    return thread::join(h);\n}}\n").unwrap();
            }
        }
        let ret = if self.fallible {
            "Result<(), Error>"
        } else {
            "()"
        };
        writeln!(out, "fn {entry}() -> {ret} {effects} {{").unwrap();
        for f in &self.funcs {
            let ty = if f.narrow { "i32" } else { "i64" };
            writeln!(
                out,
                "    io::println({}(3{ty}).to_string().as_str());",
                f.name
            )
            .unwrap();
        }
        if self.fallible {
            out.push_str("    return Ok(());\n");
        }
        out.push_str("}\n");
        out
    }

    fn source(&self) -> String {
        self.render("main")
    }

    fn edit(&mut self, rng: &mut Rng) {
        let at = rng.below(self.funcs.len() as u64) as usize;
        let id = self.funcs[at].id;
        match rng.below(13) {
            0..=2 => {
                let s = statement(rng, self, id);
                let i = rng.below(self.funcs[at].body.len() as u64 + 1) as usize;
                if i == self.funcs[at].body.len() {
                    self.funcs[at].body.push(s);
                } else {
                    self.funcs[at].body[i] = s;
                }
            }
            3 => self.funcs[at].body = body(rng, self, id),
            4 => self.funcs[at].narrow = !self.funcs[at].narrow,
            5 if self.funcs.len() < 8 => {
                // A new function, called by an existing one.
                let new = self.next_id;
                self.next_id += 1;
                let b = body(rng, self, new);
                self.funcs.push(Func {
                    id: new,
                    name: format!("g{new}"),
                    narrow: rng.chance(3),
                    body: b,
                });
                self.funcs[at]
                    .body
                    .push(Stmt::Call(new, rng.below(9), rng.chance(3)));
            }
            6 if self.funcs.len() > 1 => {
                self.funcs.remove(at);
                for f in &mut self.funcs {
                    f.body
                        .retain(|s| !matches!(s, Stmt::Call(c, ..) if *c == id));
                }
            }
            7 => self.funcs[at].name = format!("r{}_{id}", rng.below(1000)),
            8 => self.reversed = !self.reversed,
            9 => {
                let k = rng.below(30);
                self.funcs[at].body.push(Stmt::Text(format!(
                    "if n % 3 == {} {{ let z: i64 = 0; n = (n + {k}) / z; }}",
                    rng.below(3)
                )));
            }
            10 => {
                for f in &mut self.funcs {
                    f.body
                        .retain(|s| !matches!(s, Stmt::Text(t) if t.contains("/ z")));
                }
            }
            11 => self.fallible = !self.fallible,
            _ => self.tasks = !self.tasks,
        }
    }
}

/// Runs the adopted version and compares it with fresh builds of `src`.
fn check_run(
    engine: &HotEngine,
    rt: &mut RtRunner,
    src: &str,
    package: Option<&Package>,
    seed: u64,
    stats: &mut Stats,
) {
    let (outcome, output) =
        rt.run_nullary_with_host(engine.messages(), engine.host_ops(), &mut host());
    let ir = compile_source(src).unwrap();
    stats.panics += u64::from(matches!(
        outcome,
        ravum_lang_ir::interp::RunOutcome::Panic(_)
    ));
    for (name, fresh, fresh_output) in in_process(&ir, 0) {
        assert_eq!(
            (outcome.render(), &output.stdout),
            (fresh.render(), &fresh_output.stdout),
            "seed {seed}: the swapped engine differs from a fresh {name} build of\n{src}"
        );
    }
    if let Some(package) = package {
        stats.publications += 1;
        let publication = package.publication(src, &[]);
        if let Some(d) = differs("swapped", &outcome, &output.stdout, &publication) {
            panic!("seed {seed} {d}\n{src}");
        }
    }
}

fn session(seed: u64, package: &Package, publish_all: bool, stats: &mut Stats) {
    stats.sessions += 1;
    let mut rng = Rng(seed);
    let mut program = Program::new(&mut rng);
    let mut history = vec![program.clone()];
    let first = program.source();
    let ir = compile_source(&first).unwrap_or_else(|e| panic!("seed {seed}: {e:?}\n{first}"));
    let (mut engine, mut rt) = HotEngine::start(&ir, "main").unwrap();
    rt.set_fuel_budget(DEFAULT_STEPS);
    let publish = |on: bool| on.then_some(package);
    check_run(&engine, &mut rt, &first, publish(publish_all), seed, stats);
    // `running`: what the runner executes; `latest`: the last accepted edit.
    let (mut running, mut latest) = (first.clone(), first);
    for _ in 0..8 {
        if rng.chance(7) {
            let bad = program.render("mian");
            let ir = compile_source(&bad).unwrap_or_else(|e| panic!("seed {seed}: {e:?}\n{bad}"));
            let refusal = engine.update(&ir).expect_err("incompatible edit accepted");
            assert!(
                matches!(refusal, Refusal::EntryMissing(_)),
                "seed {seed}: {refusal}"
            );
            stats.refused += 1;
        } else {
            if rng.chance(8) {
                program = rng.pick(&history).clone();
            } else {
                program.edit(&mut rng);
            }
            history.push(program.clone());
            latest = program.source();
            let ir =
                compile_source(&latest).unwrap_or_else(|e| panic!("seed {seed}: {e:?}\n{latest}"));
            let report = engine
                .update(&ir)
                .unwrap_or_else(|e| panic!("seed {seed}: {e}\n{latest}"));
            stats.recompiled += report.recompiled.len() as u64;
            stats.reused += report.reused as u64;
        }
        // Sometimes the safepoint comes only after several edits.
        if rng.chance(4) {
            stats.unadopted += 1;
        } else if rt.poll() {
            stats.adopted += 1;
            running.clone_from(&latest);
        }
        if rng.chance(3) {
            engine.collect();
        }
        check_run(
            &engine,
            &mut rt,
            &running,
            publish(publish_all),
            seed,
            stats,
        );
    }
    if rt.poll() {
        stats.adopted += 1;
        running = latest;
    }
    engine.collect();
    check_run(&engine, &mut rt, &running, Some(package), seed, stats);
}

// ---- real-time DSP entry -----------------------------------------------------

#[derive(Clone, Debug)]
enum Expr {
    Input,
    Field(u32),
    Const(f32),
    Add(Box<Expr>, Box<Expr>),
    Sub(Box<Expr>, Box<Expr>),
    Mul(Box<Expr>, Box<Expr>),
}

fn expression(rng: &mut Rng, fields: &[u32], depth: u32) -> Expr {
    let kind = rng.below(if depth < 2 { 6 } else { 3 });
    let side = |rng: &mut Rng| Box::new(expression(rng, fields, depth + 1));
    match kind {
        0 => Expr::Input,
        1 => Expr::Field(*rng.pick(fields)),
        2 => Expr::Const(rng.below(32) as f32 / 16.0 - 1.0),
        3 => Expr::Add(side(rng), side(rng)),
        4 => Expr::Sub(side(rng), side(rng)),
        _ => Expr::Mul(side(rng), side(rng)),
    }
}

impl Expr {
    fn eval(&self, input: f32, state: &[(u32, f32)]) -> f32 {
        match self {
            Expr::Input => input,
            Expr::Field(f) => state.iter().find(|(n, _)| n == f).unwrap().1,
            Expr::Const(c) => *c,
            Expr::Add(a, b) => a.eval(input, state) + b.eval(input, state),
            Expr::Sub(a, b) => a.eval(input, state) - b.eval(input, state),
            Expr::Mul(a, b) => a.eval(input, state) * b.eval(input, state),
        }
    }

    fn text(&self) -> String {
        match self {
            Expr::Input => "input".into(),
            Expr::Field(f) => format!("state.s{f}"),
            Expr::Const(c) => format!("{c:?}f32"),
            Expr::Add(a, b) => format!("({} + {})", a.text(), b.text()),
            Expr::Sub(a, b) => format!("({} - {})", a.text(), b.text()),
            Expr::Mul(a, b) => format!("({} * {})", a.text(), b.text()),
        }
    }

    /// Without the fields that no longer exist.
    fn keep(&mut self, fields: &[u32]) {
        match self {
            Expr::Field(f) if !fields.contains(f) => *self = Expr::Input,
            Expr::Add(a, b) | Expr::Sub(a, b) | Expr::Mul(a, b) => {
                a.keep(fields);
                b.keep(fields);
            }
            _ => {}
        }
    }
}

fn clamp(x: f32) -> f32 {
    x.clamp(-4.0, 4.0)
}

#[derive(Clone)]
struct Dsp {
    /// Field names `s{n}`, in declaration order.
    fields: Vec<u32>,
    next_field: u32,
    updates: Vec<(u32, Expr)>,
    helper: f32,
    output: Expr,
    /// Traps when the input is above this.
    trap_above: Option<f32>,
}

fn declare(name: &str, fields: &[u32]) -> String {
    let list: String = fields.iter().map(|f| format!("    s{f}: f32,\n")).collect();
    format!("struct {name} {{\n{list}}}\n\n")
}

impl Dsp {
    fn new(rng: &mut Rng) -> Self {
        let fields: Vec<u32> = (0..1 + rng.below(3) as u32).collect();
        let mut d = Dsp {
            next_field: fields.len() as u32,
            updates: Vec::new(),
            helper: 0.5,
            output: expression(rng, &fields, 0),
            trap_above: None,
            fields,
        };
        for f in d.fields.clone() {
            d.updates.push((f, expression(rng, &d.fields, 0)));
        }
        d
    }

    /// `migrate` is `(old fields, initial value of the new fields, extra line)`.
    fn source(&self, migrate: Option<(&[u32], f32, &str)>) -> String {
        let mut s = declare("State", &self.fields);
        let zero: Vec<String> = self.fields.iter().map(|f| format!("s{f}: 0.0")).collect();
        writeln!(
            s,
            "fn init() -> State effects() {{\n    return State {{ {} }};\n}}\n",
            zero.join(", ")
        )
        .unwrap();
        if let Some((old, initial, extra)) = migrate {
            s.push_str(&declare("Before", old));
            let values: Vec<String> = self
                .fields
                .iter()
                .map(|f| {
                    if old.contains(f) {
                        format!("s{f}: old.s{f}")
                    } else {
                        format!("s{f}: {initial:?}f32")
                    }
                })
                .collect();
            writeln!(s, "fn migrate(old: Before) -> State effects() {{\n    {extra}return State {{ {} }};\n}}\n", values.join(", ")).unwrap();
        }
        writeln!(s, "fn shape(x: f32) -> f32 effects() {{\n    let mut y: f32 = x * {:?}f32 * 2.0;\n    if y > 4.0 {{ y = 4.0; }}\n    if y < -4.0 {{ y = -4.0; }}\n    return y;\n}}\n", self.helper).unwrap();
        s.push_str("fn process_sample(state: &mut State, input: f32) -> f32 effects(panic) {\n");
        if let Some(limit) = self.trap_above {
            writeln!(s, "    state.s{} = 3.0;\n    if input > {limit:?}f32 {{ let d: i32 = 0; let k: i32 = 1 / d; drop(k); }}", self.fields[0]).unwrap();
        }
        for (f, e) in &self.updates {
            // Both bounds: a NaN can never appear from finite clamped values.
            writeln!(s, "    let mut t{f}: f32 = {};\n    if t{f} > 4.0 {{ t{f} = 4.0; }}\n    if t{f} < -4.0 {{ t{f} = -4.0; }}\n    state.s{f} = t{f};", e.text()).unwrap();
        }
        writeln!(s, "    return shape({});\n}}", self.output.text()).unwrap();
        s
    }

    /// The model of one sample; `None` if it traps.
    fn process(&self, input: f32, state: &mut [(u32, f32)]) -> Option<f32> {
        if let Some(limit) = self.trap_above {
            if input > limit {
                return None;
            }
            state[0].1 = 3.0;
        }
        for (f, e) in &self.updates {
            let v = clamp(e.eval(input, state));
            state.iter_mut().find(|(n, _)| n == f).unwrap().1 = v;
        }
        Some(clamp(self.output.eval(input, state) * self.helper * 2.0))
    }

    fn edit(&mut self, rng: &mut Rng) {
        match rng.below(6) {
            0 | 1 => {
                let i = rng.below(self.updates.len() as u64) as usize;
                self.updates[i].1 = expression(rng, &self.fields, 0);
            }
            2 => self.output = expression(rng, &self.fields, 0),
            3 => self.helper = rng.below(16) as f32 / 16.0,
            4 => self.trap_above = Some(rng.below(16) as f32 / 16.0),
            _ => self.trap_above = None,
        }
    }

    fn change_schema(&mut self, rng: &mut Rng) {
        if self.fields.len() > 1 && (self.fields.len() == 5 || rng.chance(2)) {
            let gone = self
                .fields
                .remove(rng.below(self.fields.len() as u64) as usize);
            self.updates.retain(|(f, _)| *f != gone);
        } else {
            let new = self.next_field;
            self.next_field += 1;
            self.fields.push(new);
            self.updates.push((new, expression(rng, &self.fields, 0)));
        }
        let fields = self.fields.clone();
        self.output.keep(&fields);
        for (_, e) in &mut self.updates {
            e.keep(&fields);
        }
        self.trap_above = None;
    }
}

type State = Vec<(u32, f32)>;

/// The model of the runner: the version it runs, the one it can return to,
/// and that one's own state if the adoption migrated.
struct Model {
    current: Dsp,
    previous: Option<(Dsp, Option<State>)>,
    state: State,
    /// Published, not yet adopted at a safepoint.
    pending: Option<Dsp>,
    /// Migrated and no call completed yet (HR-1.9).
    unproven: bool,
}

impl Model {
    fn adopt(&mut self) {
        if let Some(next) = self.pending.take() {
            let left = std::mem::replace(&mut self.current, next);
            self.previous = Some((left, None));
            self.unproven = false;
        }
    }

    fn process(&mut self, input: f32, stats: &mut Stats) -> f32 {
        let mut next = self.state.clone();
        if let Some(y) = self.current.process(input, &mut next) {
            self.state = next;
            if std::mem::take(&mut self.unproven) {
                self.previous = None;
            }
            return y;
        }
        self.unproven = false;
        let Some((previous, saved)) = self.previous.take() else {
            return 0.0;
        };
        stats.rollbacks += 1;
        // The rejected version is never returned to (HR-1.5).
        self.current = previous;
        if let Some(s) = saved {
            self.state = s;
        }
        let mut next = self.state.clone();
        match self.current.process(input, &mut next) {
            Some(y) => {
                self.state = next;
                y
            }
            None => 0.0,
        }
    }
}

fn words(state: &State) -> Vec<u64> {
    state
        .chunks(2)
        .map(|c| {
            let high = c.get(1).map_or(0, |x| u64::from(x.1.to_bits()));
            u64::from(c[0].1.to_bits()) | (high << 32)
        })
        .collect()
}

/// Samples through the swapped runner, the model and, unless a trap is armed,
/// a fresh engine of the running source holding the same state.
fn samples(rng: &mut Rng, rt: &mut RtRunner, model: &mut Model, seed: u64, stats: &mut Stats) {
    let source = model.current.source(None);
    let mut fresh = model.current.trap_above.is_none().then(|| {
        let ir = compile_source(&source).unwrap();
        let (_, mut fresh) = HotEngine::start(&ir, "process_sample").unwrap();
        fresh.restore_state_words(rt.state_words());
        fresh
    });
    for _ in 0..1 + rng.below(20) {
        let x = rng.below(64) as f32 / 32.0 - 1.0;
        let got = rt.process_sample(x);
        let want = model.process(x, stats);
        stats.samples += 1;
        assert_eq!(
            got.to_bits(),
            want.to_bits(),
            "seed {seed}: {got} != {want}, input {x}\n{source}"
        );
        if let Some(fresh) = &mut fresh {
            assert_eq!(
                fresh.process_sample(x).to_bits(),
                got.to_bits(),
                "seed {seed}: fresh build\n{source}"
            );
            assert_eq!(
                fresh.state_words(),
                rt.state_words(),
                "seed {seed}: fresh state\n{source}"
            );
        }
        assert_eq!(
            rt.state_words(),
            words(&model.state),
            "seed {seed}: state\n{source}"
        );
    }
}

fn dsp_session(seed: u64, stats: &mut Stats) {
    stats.sessions += 1;
    let mut rng = Rng(seed ^ 0x00d5_9000);
    let first = Dsp::new(&mut rng);
    let source = first.source(None);
    let ir = compile_source(&source).unwrap_or_else(|e| panic!("seed {seed}: {e:?}\n{source}"));
    let (mut engine, mut rt) = HotEngine::start(&ir, "process_sample").unwrap();
    let mut model = Model {
        state: first.fields.iter().map(|f| (*f, 0.0)).collect(),
        current: first.clone(),
        previous: None,
        pending: None,
        unproven: false,
    };
    // `init` is not run by the engine: the state starts zeroed.
    let mut latest = first;
    samples(&mut rng, &mut rt, &mut model, seed, stats);
    let build = |s: &str| compile_source(s).unwrap_or_else(|e| panic!("seed {seed}: {e:?}\n{s}"));
    for _ in 0..10 {
        // The schema the runner really runs can be older after a rollback.
        let running_fields = model.current.fields.clone();
        let rolled_back = running_fields != latest.fields;
        if rolled_back {
            latest = model.current.clone();
            // The engine still compares with the version it published last.
            let ir = build(&latest.source(None));
            match engine.update(&ir) {
                Err(Refusal::StateSchemaChanged { .. }) => {}
                Ok(_) => panic!("seed {seed}: old schema accepted after a rollback"),
                Err(e) => panic!("seed {seed}: {e}"),
            }
            return;
        }
        match rng.below(8) {
            0 => {
                // Refused edits.
                let mut next = latest.clone();
                let text = match rng.below(5) {
                    0 => {
                        next.change_schema(&mut rng);
                        next.source(None)
                    }
                    1 => {
                        next.change_schema(&mut rng);
                        let mut stale = latest.fields.clone();
                        stale.push(next.next_field);
                        next.source(Some((&stale, 0.0, "")))
                    }
                    2 => next.source(None).replace(
                        "input: f32) -> f32 effects(panic) {\n",
                        "input: f64) -> f32 effects(panic) {\n    let input: f32 = input as f32;\n",
                    ),
                    3 => next
                        .source(None)
                        .replace("fn process_sample", "fn process_block"),
                    _ => format!(
                        "use std::io;\nfn talk() -> () effects(io) {{ io::println(\"no\"); }}\n{}",
                        next.source(None)
                    ),
                };
                let ir = build(&text);
                assert!(engine.update(&ir).is_err(), "seed {seed}: accepted\n{text}");
                stats.refused += 1;
                assert!(!engine.migration_pending());
            }
            1 | 2 => {
                let mut next = latest.clone();
                next.change_schema(&mut rng);
                let initial = rng.below(8) as f32 / 4.0;
                let trapping = rng.chance(5);
                let extra = if trapping {
                    "let d: i32 = 0; let k: i32 = 1 / d; drop(k);\n    "
                } else {
                    ""
                };
                let text = next.source(Some((&latest.fields, initial, extra)));
                let report = engine
                    .update(&build(&text))
                    .unwrap_or_else(|e| panic!("seed {seed}: {e}\n{text}"));
                assert!(report.migration_pending, "seed {seed}");
                // A version still pending, of the same schema, is replaced by
                // this migration before the runner sees it.
                model.pending = None;
                // The stream goes on between the update and the safepoint.
                let running = model.current.fields.clone();
                if rng.chance(2) {
                    samples(&mut rng, &mut rt, &mut model, seed, stats);
                }
                // A second update, helpers changed, is refused while the
                // migration is not adopted.
                if rng.chance(3) {
                    let mut other = next.clone();
                    other.edit(&mut rng);
                    assert!(
                        matches!(
                            engine.update(&build(&other.source(None))),
                            Err(Refusal::Invalid(_))
                        ),
                        "seed {seed}"
                    );
                    samples(&mut rng, &mut rt, &mut model, seed, stats);
                }
                let snapshot = model.state.clone();
                let event = rt.poll_event();
                if model.current.fields != running {
                    // A trap rolled back to an older schema meanwhile.
                    assert!(!event.adopted && !event.refused, "seed {seed}");
                    engine.collect_migration().unwrap();
                    continue;
                }
                assert_eq!(
                    (event.adopted, event.refused),
                    (!trapping, trapping),
                    "seed {seed}"
                );
                match engine.collect_migration() {
                    Ok(()) if !trapping => {}
                    Err(Refusal::Invalid(_)) if trapping => {
                        stats.refused += 1;
                        assert!(!rt.poll());
                        continue;
                    }
                    other => panic!("seed {seed}: migration {other:?}\n{text}"),
                }
                stats.migrations += 1;
                stats.adopted += 1;
                let migrated = next
                    .fields
                    .iter()
                    .map(|f| {
                        (
                            *f,
                            snapshot.iter().find(|x| x.0 == *f).map_or(initial, |x| x.1),
                        )
                    })
                    .collect();
                let before = std::mem::replace(&mut model.state, migrated);
                let left = std::mem::replace(&mut model.current, next.clone());
                model.previous = Some((left, Some(before)));
                model.unproven = true;
                latest = next;
            }
            _ => {
                latest.edit(&mut rng);
                let text = latest.source(None);
                engine
                    .update(&build(&text))
                    .unwrap_or_else(|e| panic!("seed {seed}: {e}\n{text}"));
                model.pending = Some(latest.clone());
                // Samples, then possibly a second update, before the safepoint.
                if rng.chance(3) {
                    samples(&mut rng, &mut rt, &mut model, seed, stats);
                }
                if rng.chance(4) && model.current.fields == latest.fields {
                    latest.edit(&mut rng);
                    engine
                        .update(&build(&latest.source(None)))
                        .unwrap_or_else(|e| panic!("seed {seed}: second update {e}"));
                    model.pending = Some(latest.clone());
                }
                if rng.chance(5) {
                    stats.unadopted += 1;
                } else if model.current.fields == latest.fields {
                    assert!(rt.poll(), "seed {seed}");
                    stats.adopted += 1;
                    model.adopt();
                } else {
                    // Rolled back to an older schema meanwhile: never run.
                    assert!(!rt.poll(), "seed {seed}");
                    model.pending = None;
                }
                if rng.chance(3) {
                    engine.collect();
                }
            }
        }
        samples(&mut rng, &mut rt, &mut model, seed, stats);
    }
}

fn campaign(first: u64, count: u64, publish_all: bool) {
    let package = Package::new(&format!("hot-{first}"));
    let mut main = Stats::default();
    let mut dsp = Stats::default();
    for seed in first..first + count {
        session(seed, &package, publish_all, &mut main);
        for k in 0..4 {
            dsp_session(seed * 4 + k, &mut dsp);
        }
    }
    eprintln!(
        "random hot swap: seeds {first}..{}\nmain {main:?}\ndsp {dsp:?}",
        first + count
    );
}

#[test]
fn random_hot_swap_smoke() {
    campaign(0, 3, false);
}

#[test]
#[ignore = "long campaign; run explicitly"]
fn random_hot_swap_campaign() {
    let (first, count) = campaign_range("RAVUM_HOT", 200);
    campaign(first, count, true);
}
