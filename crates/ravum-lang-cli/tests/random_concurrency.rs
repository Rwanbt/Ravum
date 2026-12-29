//! T15 generative oracle for what the other generators do not reach: threads,
//! tasks, channels, host handles held in `Vec`s and structs, generic `impl`
//! blocks, and their mixtures (tasks beside threads and channels, channels of
//! inner blocks, stored futures, deadlines), with a trap or an exit injected
//! in part of the programs.
//! Publication (`run --profile det`) vs IR interpreter vs JIT, for the same
//! scheduler seed: stdout, exit status and panic message. Not covered: the
//! network (refused by `det`), arenas (see `arena_fuzz`), hot swap.
//!
//! Long campaign: `RAVUM_CONC_SEED=0 RAVUM_CONC_COUNT=500
//! cargo test --release -p ravum-lang-cli --test random_concurrency -- --ignored --nocapture`

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host_seeded, RunOutcome, StdHost, DEFAULT_STEPS};

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const PRELUDE: &str = r#"use std::io;
use std::sync;
use std::thread;
use std::task;
use std::process;

struct Acc<T> { items: Vec<T>, seen: i64 }

impl<T> Acc<T> {
    fn push(&mut self, x: T) -> () effects(alloc) {
        self.items.push(x);
        self.seen = self.seen + 1;
    }
    fn count(&self) -> usize effects() {
        return self.items.len();
    }
    fn take(&mut self) -> Option<T> effects(alloc) {
        return self.items.pop();
    }
}

struct Job { out: Sender<i64>, base: i64 }
struct Ends { senders: Vec<Sender<i64>>, workers: Vec<JoinHandle<i64>> }
"#;

/// The expression a faulty block evaluates when its value reaches `bad`.
fn fault(rng: &mut Rng) -> &'static str {
    match rng.below(4) {
        0 => "let z: i64 = 0; io::println((1 / z).to_string().as_str());",
        1 => "let big: i64 = 9223372036854775807; io::println((big + v).to_string().as_str());",
        2 => "let e: Vec<i64> = Vec::new(); io::println(e[2].to_string().as_str());",
        _ => "panic(\"injected\");",
    }
}

fn program(seed: u64) -> String {
    let mut rng = Rng(seed);
    let mut items = String::new();
    let mut main = String::new();
    let blocks = 1 + rng.below(4);
    // At most one block traps, in about one program out of three.
    let faulty = if rng.below(3) == 0 {
        rng.below(blocks)
    } else {
        blocks
    };
    for b in 0..blocks {
        let workers = 1 + rng.below(4);
        let rounds = 1 + rng.below(5);
        let trap = if b == faulty {
            format!("if v == {} {{ {} }}", rng.below(rounds), fault(&mut rng))
        } else {
            String::new()
        };
        let kind = rng.below(8);
        match kind {
            // Producers on threads, senders held in a `Vec` of a struct.
            0 => {
                items.push_str(&format!(
                    "fn produce{b}(job: Job) -> i64 effects(io, thread, alloc, panic) {{\n    \
                     for i in 0..{rounds} {{\n        let v: i64 = i as i64;\n        {trap}\n        \
                     io::println(\"p{b}\");\n        let sent: bool = sync::send(&job.out, job.base + v);\n        drop(sent);\n    }}\n    \
                     return job.base;\n}}\n"
                ));
                let body = format!(
                    "        let c: Channel<i64> = sync::channel();\n        \
                     let tx: Sender<i64> = sync::sender(&c);\n        \
                     let mut ends = Ends {{ senders: Vec::new(), workers: Vec::new() }};\n        \
                     for i in 0..{workers} {{ ends.senders.push(sync::clone_sender(&tx)); }}\n        \
                     drop(tx);\n        let rx: Receiver<i64> = sync::receiver(c);\n        \
                     let mut n: i64 = 0;\n        let mut more: bool = true;\n        \
                     while more {{\n            match ends.senders.pop() {{\n                \
                     Some(s) => {{ n = n + 100; ends.workers.push(thread::spawn(produce{b}, Job {{ out: s, base: n }})); }}\n                \
                     None => {{ more = false; }}\n            }}\n        }}\n        \
                     let mut open: bool = true;\n        while open {{\n            match sync::recv(&rx) {{\n                \
                     Some(v) => io::println(v.to_string().as_str()),\n                \
                     None => {{ open = false; }}\n            }}\n        }}\n        \
                     let mut left: bool = true;\n        while left {{\n            match ends.workers.pop() {{\n                \
                     Some(h) => io::println(thread::join(h).to_string().as_str()),\n                \
                     None => {{ left = false; }}\n            }}\n        }}\n"
                );
                // In its own function, in a block, or in a loop body.
                match rng.below(3) {
                    0 => {
                        items.push_str(&format!(
                            "fn chan{b}() -> () effects(io, thread, alloc, panic) {{\n{body}}}\n"
                        ));
                        main.push_str(&format!("    chan{b}();\n"));
                    }
                    1 => main.push_str(&format!("    {{\n{body}    }}\n")),
                    _ => main.push_str(&format!("    for again in 0..2 {{\n{body}    }}\n")),
                }
            }
            // Tasks yielding different numbers of times.
            1 => {
                items.push_str(&format!(
                    "async fn say{b}(tag: i64, times: i64) -> () effects(io, alloc, async, panic) {{\n    \
                     for i in 0..times {{\n        let v: i64 = i as i64;\n        {trap}\n        \
                     io::println((tag * 10 + v).to_string().as_str());\n        task::yield_now().await;\n    }}\n}}\n\
                     async fn run{b}() -> () effects(io, alloc, async, panic) {{\n"
                ));
                for w in 0..workers {
                    let times = rng.below(rounds + 2);
                    items.push_str(&format!("    task::spawn(say{b}({w}, {times}));\n"));
                }
                if rng.below(2) == 0 {
                    items.push_str(&format!("    say{b}(8, {rounds}).await;\n"));
                }
                items.push_str("    task::yield_now().await;\n    io::println(\"run\");\n}\n");
                main.push_str(&format!("    task::block_on(run{b}());\n"));
            }
            // A generic `impl` on two element types, one of them in a thread.
            2 | 4 => {
                items.push_str(&format!(
                    "fn fill{b}(n: i64) -> i64 effects(io, alloc, panic) {{\n    \
                     let mut a: Acc<i64> = Acc {{ items: Vec::new(), seen: 0 }};\n    \
                     let mut s: Acc<String> = Acc {{ items: Vec::new(), seen: 0 }};\n    \
                     for i in 0..{rounds} {{\n        let v: i64 = i as i64;\n        {trap}\n        \
                     a.push(v * n);\n        s.push(v.to_string());\n    }}\n    \
                     io::println(a.count().to_string().as_str());\n    \
                     match s.take() {{ Some(t) => io::println(t.as_str()), None => io::println(\"-\") }}\n    \
                     let mut sum: i64 = a.seen + s.seen;\n    let mut more: bool = true;\n    \
                     while more {{\n        match a.take() {{ Some(x) => {{ sum = sum + x; }} None => {{ more = false; }} }}\n    }}\n    \
                     return sum;\n}}\n"
                ));
                if kind == 4 {
                    main.push_str(&format!("    io::println(fill{b}({workers}).to_string().as_str());\n    io::println(\"block {b}\");\n"));
                    continue;
                }
                main.push_str("    {\n        let mut hs: Vec<JoinHandle<i64>> = Vec::new();\n");
                for w in 0..workers {
                    main.push_str(&format!("        hs.push(thread::spawn(fill{b}, {w}));\n"));
                }
                main.push_str(
                    "        io::println(\"spawned\");\n        let mut left: bool = true;\n        \
                     while left {\n            match hs.pop() {\n                \
                     Some(h) => io::println(thread::join(h).to_string().as_str()),\n                \
                     None => { left = false; }\n            }\n        }\n    }\n",
                );
            }
            // Tasks sending to a consumer thread, beside a thread that runs
            // its own executor.
            5 => {
                items.push_str(&format!(
                    "async fn send{b}(tx: Sender<i64>, tag: i64) -> () effects(io, thread, alloc, async, panic) {{\n    \
                     for i in 0..{rounds} {{\n        let v: i64 = i as i64;\n        {trap}\n        \
                     let sent: bool = sync::send(&tx, tag * 100 + v);\n        drop(sent);\n        \
                     io::println(\"sent\");\n        task::yield_now().await;\n    }}\n}}\n\
                     fn drain{b}(rx: Receiver<i64>) -> i64 effects(io, thread, alloc) {{\n    \
                     let mut s: i64 = 0;\n    let mut open: bool = true;\n    while open {{\n        \
                     match sync::recv(&rx) {{ Some(v) => {{ io::println(v.to_string().as_str()); s = s + v; }} None => {{ open = false; }} }}\n    }}\n    \
                     return s;\n}}\n\
                     async fn step{b}(tag: i64) -> () effects(io, alloc, async) {{\n    io::println(tag.to_string().as_str());\n    \
                     task::yield_now().await;\n    io::println(\"step\");\n}}\n\
                     fn own{b}(tag: i64) -> i64 effects(io, alloc, async) {{\n    task::block_on(step{b}(tag));\n    return tag;\n}}\n\
                     async fn run{b}(tx: Sender<i64>) -> () effects(io, thread, alloc, async, panic) {{\n"
                ));
                for w in 0..workers {
                    items.push_str(&format!(
                        "    task::spawn(send{b}(sync::clone_sender(&tx), {w}));\n"
                    ));
                }
                items.push_str(&format!(
                    "    let h: JoinHandle<i64> = thread::spawn(own{b}, {rounds});\n    \
                     task::yield_now().await;\n    io::println(thread::join(h).to_string().as_str());\n    \
                     task::spawn(step{b}(9));\n}}\n\
                     fn mixed{b}() -> () effects(io, thread, alloc, async, panic) {{\n    \
                     let c: Channel<i64> = sync::channel();\n    let tx: Sender<i64> = sync::sender(&c);\n    \
                     let h: JoinHandle<i64> = thread::spawn(drain{b}, sync::receiver(c));\n    \
                     task::block_on(run{b}(tx));\n    io::println(thread::join(h).to_string().as_str());\n}}\n"
                ));
                main.push_str(&format!("    mixed{b}();\n"));
            }
            // The executor's thread receives from threads while its tasks wait.
            6 => {
                items.push_str(&format!(
                    "fn feed{b}(tx: Sender<i64>) -> i64 effects(io, thread, alloc, panic) {{\n    \
                     for i in 0..{rounds} {{\n        let v: i64 = i as i64;\n        {trap}\n        \
                     io::println(\"fed\");\n        drop(sync::send(&tx, v));\n    }}\n    return 1;\n}}\n\
                     async fn tick{b}(tag: i64) -> () effects(io, alloc, async) {{\n    for i in 0..{workers} {{\n        \
                     io::println((tag * 10 + i as i64).to_string().as_str());\n        task::yield_now().await;\n    }}\n}}\n\
                     async fn run{b}() -> () effects(io, thread, alloc, async, panic) {{\n    \
                     let c: Channel<i64> = sync::channel();\n    let tx: Sender<i64> = sync::sender(&c);\n    \
                     let h: JoinHandle<i64> = thread::spawn(feed{b}, tx);\n    \
                     let rx: Receiver<i64> = sync::receiver(c);\n    task::spawn(tick{b}(1));\n    task::spawn(tick{b}(2));\n    \
                     let mut open: bool = true;\n    while open {{\n        match sync::recv(&rx) {{\n            \
                     Some(v) => {{ io::println(v.to_string().as_str()); task::yield_now().await; }}\n            \
                     None => {{ open = false; }}\n        }}\n    }}\n    io::println(thread::join(h).to_string().as_str());\n}}\n"
                ));
                main.push_str(&format!("    task::block_on(run{b}());\n"));
            }
            // Stored futures and deadlines beside threads.
            7 => {
                let ms = rng.below(4);
                items.push_str(&format!(
                    "struct Held{b} {{ f: Future<i64> }}\n\
                     async fn slow{b}(n: i64) -> i64 effects(io, alloc, async, panic) {{\n    \
                     for i in 0..n {{\n        let v: i64 = i as i64;\n        {trap}\n        \
                     io::println(v.to_string().as_str());\n        task::yield_now().await;\n    }}\n    return n;\n}}\n\
                     fn side{b}(n: i64) -> i64 effects(io) {{\n    io::println(\"side\");\n    return n;\n}}\n\
                     async fn run{b}() -> () effects(io, thread, alloc, async, panic, nondet) {{\n    \
                     let held: Held{b} = Held{b} {{ f: slow{b}({rounds}) }};\n    \
                     let later: Future<i64> = slow{b}({workers});\n    \
                     let h: JoinHandle<i64> = thread::spawn(side{b}, {workers});\n    \
                     match task::timeout({ms}u64, slow{b}({rounds})).await {{ Some(v) => io::println(v.to_string().as_str()), None => io::println(\"late\") }}\n    \
                     io::println(held.f.await.to_string().as_str());\n    \
                     io::println(thread::join(h).to_string().as_str());\n    \
                     io::println(later.await.to_string().as_str());\n}}\n"
                ));
                main.push_str(&format!("    task::block_on(run{b}());\n"));
            }
            // Threads whose handles are dropped, not joined.
            _ => {
                items.push_str(&format!(
                    "fn detached{b}(tag: i64) -> i64 effects(io, alloc, panic) {{\n    \
                     for i in 0..{rounds} {{\n        let v: i64 = i as i64;\n        {trap}\n        \
                     io::println((tag * 1000 + v).to_string().as_str());\n    }}\n    return tag;\n}}\n"
                ));
                for w in 0..workers {
                    main.push_str(&format!("    drop(thread::spawn(detached{b}, {w}));\n"));
                }
            }
        }
        main.push_str(&format!("    io::println(\"block {b}\");\n"));
    }
    if rng.below(5) == 0 {
        main.push_str(&format!("    process::exit({});\n", rng.below(300)));
    }
    format!(
        "{PRELUDE}{items}fn main() -> () effects(io, thread, alloc, async, panic, nondet) {{\n{main}}}\n"
    )
}

#[derive(Default)]
struct Tally {
    exits: BTreeMap<i32, u32>,
    refused: Vec<String>,
    divergences: Vec<String>,
}

fn one(dir: &Path, seed: u64, t: &mut Tally) {
    let src = program(seed);
    let schedule = seed % 7;
    std::fs::write(dir.join("src/main.rv"), &src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(["run", "--profile", "det", "--seed", &schedule.to_string()])
        .arg(dir)
        .output()
        .unwrap();
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        stderr.contains("profile det: seed="),
        "seed {seed}: the generator wrote a program that does not run:\n{stderr}\n{src}"
    );
    *t.exits.entry(code).or_default() += 1;
    let ir = match compile_source(&src) {
        Ok(ir) => ir,
        Err(e) => {
            t.refused.push(format!("seed {seed}: {e:?}"));
            return;
        }
    };
    let jit = ravum_lang_jit::compile(&ir).expect("JIT");
    let host = || StdHost::new(vec!["conc".into()]);
    for (name, (outcome, output)) in [
        (
            "interp",
            run_with_host_seeded(&ir, "main", DEFAULT_STEPS, &mut host(), schedule),
        ),
        (
            "jit",
            jit.run_with_host_seeded("main", DEFAULT_STEPS, &mut host(), schedule),
        ),
    ] {
        let (engine_code, message) = match &outcome {
            RunOutcome::Value(_) => (0, None),
            RunOutcome::Exit(c) => (*c & 0xff, None),
            RunOutcome::Panic(_) => (
                1,
                Some(format!(
                    "{}\n",
                    output
                        .render_stop(&outcome)
                        .replace("src/lib.rv", "src/main.rv")
                )),
            ),
            _ => (-1, Some(outcome.render())),
        };
        let same = engine_code == code
            && output.stdout == stdout
            && message.as_ref().is_none_or(|m| stderr.contains(m));
        if !same {
            t.divergences.push(format!(
                "seed {seed} {name}: {} code {engine_code} stdout {:?}\nrustc code {code} stdout {stdout:?}\nstderr {stderr}\n{src}",
                output.render_stop(&outcome),
                output.stdout,
            ));
        }
    }
}

fn campaign(first: u64, count: u64) {
    let dir = std::env::temp_dir().join(format!("rv-conc-{first}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"conc\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    let mut t = Tally::default();
    for seed in first..first + count {
        one(&dir, seed, &mut t);
    }
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!(
        "random concurrency: seeds {first}..{}, publication exit codes {:?}, {} refused by the IR, {} divergence(s)",
        first + count,
        t.exits,
        t.refused.len(),
        t.divergences.len()
    );
    assert!(t.refused.is_empty(), "{}", t.refused[0]);
    assert!(
        t.divergences.is_empty(),
        "{} divergence(s), first:\n{}",
        t.divergences.len(),
        t.divergences[0]
    );
}

#[test]
fn random_concurrency_smoke() {
    campaign(0, 8);
}

#[test]
#[ignore = "long campaign; run explicitly"]
fn random_concurrency_campaign() {
    let env = |k: &str, d: u64| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    campaign(env("RAVUM_CONC_SEED", 0), env("RAVUM_CONC_COUNT", 500));
}
