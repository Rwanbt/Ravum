//! U1 exit criterion (docs/archive/ui/PLAN.md): **extended ownership fuzzing** of the
//! RFC-UI-LANG-1 features — bounded borrows in `match` on references (OWN-6.8
//! to 6.12), `for` over `&v` / `&mut v` (OWN-6.13), `Map` views (STD-20),
//! structural clone (OWN-6.14), text primitives (STD-9.13 to 9.19).
//!
//! Unlike `differential_oracle.rs` (well-owned programs by construction),
//! this generator assembles statements **at random, legal or not**: borrows
//! held across conflicting writes, moves followed by uses, pushes during an
//! iteration, writes through views, early exits. The checker decides.
//!
//! Properties, for every generated program:
//! 1. **soundness**: if Ravum accepts it, the generated Rust compiles (rustc's
//!    borrow checker agrees) — a rustc error is a hole in Ravum's checker;
//! 2. **parity**: if Ravum accepts it, the IR path lowers it, and the rustc
//!    binary, the IR interpreter and the JIT print the same stdout and panic
//!    with the same text (or all exit normally);
//! 3. **determinism**: two `check` runs give the same verdict.
//!
//! A refusal by Ravum is allowed (the checker is conservative); the rate is
//! printed, never hidden.
//!
//! Modes: fast (`cargo test`, 3 seeds x 12 programs, needs `rustc` on the
//! path, else skipped and said so) and long (`#[ignore]`, 3 seeds x 200,
//! `RAVUM_OWN_FUZZ_PROGRAMS` to override):
//! `cargo test -p ravum-lang-jit --test ownership_fuzz -- --ignored --nocapture`.
//! On a failure, the program is written to `target/own-fuzz-failures/`.

use ravum_lang_codegen::{generate, GenOptions};
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};
use ravum_lang_sema::facts::{CheckOptions, Profile};
use ravum_lang_sema::loader::{load_package_with_options, LoadOptions};
use ravum_lang_sema::{check, syntax};
use std::path::{Path, PathBuf};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const PRELUDE: &str = r#"use std::io;
use std::string;
struct Item { a: i64, s: String }
enum Shape { Dot, Box(i64, i64) }
fn total(v: &Vec<Item>) -> i64 effects() {
    let mut t: i64 = 0;
    for x in v { t += x.a; }
    return t;
}
fn show(b: &Vec<Shape>) -> () effects(io, alloc) {
    for x in b {
        match x {
            Shape::Box(w, h) => { io::println(&(*w).to_string()); io::println(&(*h).to_string()); }
            Shape::Dot => io::println("dot"),
        }
    }
}
fn bump(v: &mut Vec<Item>, k: i64) -> i64 effects() {
    for x in v {
        x.a += k;
        if x.a > 50 { return x.a; }
    }
    return 0;
}
"#;

/// Statement templates. `{k}` is a small literal, `{i}` an index (0..=2,
/// so out of bounds sometimes), `{t}` a short text. Many are illegal on
/// purpose (marked `// bad:` for the reader; the checker is not told).
const STMTS: &[&str] = &[
    "for x in &mut v { x.a += {k}; }",
    "for x in &v { if x.a > {k} { io::println(x.s.as_str()); } }",
    "for x in &mut v { if x.a > {k} { break; } x.a += 1; }",
    "for x in &mut v { if x.a == {k} { continue; } x.s.push_str(\"{t}\"); }",
    "for x in &mut v { v.push(Item { a: {k}, s: String::from(\"{t}\") }); } // bad: push during iteration",
    "for x in &v { v[0].a = {k}; } // bad: write during a shared iteration",
    "for x in &mut v { let y = x; } // bad?: a bounded borrow moved into a let",
    "match &mut b[{i}] { Shape::Box(w, h) => { *w += {k}; *h = *w; } Shape::Dot => {} }",
    "match &mut b[{i}] { Shape::Box(w, _) => { b.push(Shape::Dot); *w += 1; } Shape::Dot => {} } // bad: push during a view",
    "match &b[{i}] { Shape::Box(w, _) => { io::println(&(*w).to_string()); } Shape::Dot => { io::println(\"dot\"); } }",
    "match &mut b[{i}] { Shape::Box(w, _) => { if *w > {k} { return; } *w += 2; } Shape::Dot => {} }",
    "for x in &mut v { match &mut b[0] { Shape::Box(w, _) => { *w += x.a; } Shape::Dot => {} } }",
    "match m.get(&String::from(\"k\")) { Some(x) => { io::println(&(*x).to_string()); } None => { io::println(\"none\"); } }",
    "match m.get_mut(&String::from(\"k\")) { Some(x) => { *x += {k}; } None => {} }",
    "match m.get_mut(&String::from(\"k\")) { Some(x) => { let _o = m.insert(String::from(\"z\"), 1); *x += 1; } None => {} } // bad: insert during a view",
    "let _o = m.insert(String::from(\"{t}\"), {k});",
    "for (key, x) in &mut m { *x += {k}; io::println(key.as_str()); }",
    "for (key, x) in &m { let _o = m.insert(String::from(\"w\"), *x); } // bad: insert during iteration",
    "let c = v.clone(); io::println(&total(&c).to_string());",
    "let c = b.clone(); show(&c);",
    "let w = v; v = w;",
    "let w = v; io::println(&total(&w).to_string()); // bad: v used later after the move",
    "let r = bump(&mut v, {k}); io::println(&r.to_string());",
    "let parts = s.split(\",\"); for p in &parts { io::println(p.as_str()); }",
    "match s.find(\",\") { Some(i) => { s = s.substring(0, i); } None => { s.push_str(\",{t}\"); } }",
    "match s.strip_prefix(\"{t}\") { Some(r) => { s = r; } None => {} }",
    "let cs = s.chars(); io::println(&cs.len().to_string());",
    "let mut k2: i64 = 0; while k2 < 2 { for x in &mut v { x.a += k2; } k2 += 1; }",
    "for x in &v { s.push_str(x.s.as_str()); }",
    "for x in &v { s = x.s; } // bad: move out of a borrow",
    "let q = s.as_str() == \"a\"; s.push_str(\"{t}\"); io::println(&q.to_string());",
    "io::println(string::join(&s.split(s.as_str()), \"{t}\").as_str());",
    "let q = (if {k} > 3 { s.as_str() } else { \"{t}\" }) == { s.push_str(\"{t}\"); \"a\" }; // bad: write under a view",
    "s.push_str(s.as_str()); // bad: view of the receiver",
    "v[{i}].a = v.len() as i64;",
    "v[v.len() - 1] = Item { a: {k}, s: String::new() }; // bad: index reads the written Vec",
    "v[{ v.clear(); 0 }].a = {k}; // bad: index mutates the indexed Vec",
    "let q = v[{i}].a + v[v.len() - 1].a; io::println(&q.to_string());",
];

fn instantiate(t: &str, rng: &mut Rng) -> String {
    let texts = ["a", "k", "xy", "é", ""];
    let mut out = t.to_string();
    while out.contains("{k}") {
        out = out.replacen("{k}", &(rng.below(8) as i64).to_string(), 1);
    }
    while out.contains("{i}") {
        out = out.replacen("{i}", &rng.below(3).to_string(), 1);
    }
    while out.contains("{t}") {
        out = out.replacen("{t}", texts[rng.below(texts.len())], 1);
    }
    out
}

fn program(seed: u64) -> String {
    let mut rng = Rng(seed | 1);
    let n = 2 + rng.below(5);
    let mut body = String::new();
    for _ in 0..n {
        let t = STMTS[rng.below(STMTS.len())];
        body.push_str("    ");
        body.push_str(&instantiate(t, &mut rng));
        body.push('\n');
    }
    format!(
        "{PRELUDE}fn main() -> () effects(io, alloc) {{
    let mut v: Vec<Item> = Vec::new();
    v.push(Item {{ a: 1, s: String::from(\"x\") }});
    v.push(Item {{ a: 2, s: String::from(\"y\") }});
    let mut b: Vec<Shape> = Vec::new();
    b.push(Shape::Box(1, 1));
    b.push(Shape::Dot);
    let mut m: Map<String, i64> = Map::new();
    let _o = m.insert(String::from(\"k\"), 3);
    let mut s = String::from(\"a,b,c\");
{body}    io::println(&total(&v).to_string());
    show(&b);
    for (key, x) in &m {{ io::print(key.as_str()); io::print(\"=\"); io::println(&(*x).to_string()); }}
    io::println(s.as_str());
    io::println(string::join(&s.split(\",\"), \"|\").as_str());
}}
"
    )
}

// ------------------------------------------------------------------ paths

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp(label: &str) -> Tmp {
    let p = std::env::temp_dir().join(format!("ravum-ownfuzz-{}-{label}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(p.join("src")).unwrap();
    Tmp(p)
}

/// `Ok(rust)` when Ravum accepts; `Err(codes)` when it refuses.
fn ravum_check(src: &str, label: &str) -> Result<String, String> {
    let d = tmp(label);
    std::fs::write(
        d.0.join("ravum.toml"),
        format!("[package]\nname = \"{label}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n"),
    )
    .unwrap();
    std::fs::write(d.0.join("src/main.rv"), src).unwrap();
    let loaded = load_package_with_options(
        &d.0,
        &LoadOptions {
            locked: false,
            ..Default::default()
        },
    );
    if loaded.diags.has_errors() {
        return Err(loaded.diags.render(&loaded.sources));
    }
    let program = loaded.program.expect("loader produced no program");
    let r = check(
        &program,
        &loaded.sources,
        &CheckOptions {
            profile: Profile::Core,
            edition: syntax::LANGUAGE_EDITION.to_string(),
        },
    );
    if r.diags.has_errors() {
        return Err(r.diags.render(&loaded.sources));
    }
    let checked = r.checked.expect("no CheckedProgram");
    generate(&checked, &GenOptions::default()).map_err(|e| format!("CODEGEN: {}", e.message))
}

fn rustc_run(rust: &str, label: &str) -> Result<(String, String, i32), String> {
    let d = tmp(&format!("{label}-rs"));
    let src = d.0.join("p.rs");
    let bin = d.0.join(if cfg!(windows) { "p.exe" } else { "p" });
    std::fs::write(&src, rust).unwrap();
    let rustc = std::env::var("RAVUM_RUSTC").unwrap_or_else(|_| "rustc".into());
    let o = std::process::Command::new(rustc)
        .args([
            "--edition",
            "2021",
            "-C",
            "overflow-checks=on",
            "-C",
            "opt-level=0",
            "--crate-name",
            "own_fuzz",
            "-o",
        ])
        .arg(&bin)
        .arg(&src)
        .output()
        .expect("cannot run rustc");
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).into_owned());
    }
    let r = std::process::Command::new(&bin)
        .output()
        .expect("cannot run the binary");
    Ok((
        String::from_utf8_lossy(&r.stdout).into_owned(),
        String::from_utf8_lossy(&r.stderr).into_owned(),
        r.status.code().unwrap_or(-1),
    ))
}

/// The panic text of a rustc-path run (`panic: <text>` on stderr), if any.
fn panic_text(stderr: &str) -> Option<String> {
    stderr
        .lines()
        .find_map(|l| l.strip_prefix("panic: ").map(str::to_string))
}

#[derive(Default, Debug)]
struct Tally {
    accepted: usize,
    refused: usize,
    failures: Vec<String>,
}

fn save_failure(seed: u64, src: &str, why: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/own-fuzz-failures");
    let _ = std::fs::create_dir_all(&dir);
    let f = dir.join(format!("seed-{seed:016x}.rv"));
    let _ = std::fs::write(&f, format!("// {why}\n{src}"));
    format!("seed {seed:#018x}: {why} ({})", f.display())
}

fn one(seed: u64, t: &mut Tally) {
    let src = program(seed);
    let label = format!("s{seed:016x}");
    let first = ravum_check(&src, &label);
    let again = ravum_check(&src, &format!("{label}b"));
    if first.is_ok() != again.is_ok() {
        t.failures
            .push(save_failure(seed, &src, "non-deterministic check verdict"));
        return;
    }
    let rust = match first {
        Err(e) if e.starts_with("CODEGEN:") => {
            t.failures.push(save_failure(seed, &src, &e));
            return;
        }
        Err(_) => {
            t.refused += 1;
            return;
        }
        Ok(r) => r,
    };
    t.accepted += 1;
    // 1. Soundness: rustc's borrow checker must agree.
    let (out, err, _code) = match rustc_run(&rust, &label) {
        Ok(x) => x,
        Err(e) => {
            let head: String = e.lines().take(6).collect::<Vec<_>>().join(" | ");
            t.failures.push(save_failure(
                seed,
                &src,
                &format!("SOUNDNESS: accepted by Ravum, rejected by rustc: {head}"),
            ));
            return;
        }
    };
    let b_panic = panic_text(&err);
    // 2. Parity: the IR path lowers it and agrees.
    let ir = match ravum_lang_ir::compile_source(&src) {
        Ok(ir) => ir,
        Err(e) => {
            t.failures.push(save_failure(
                seed,
                &src,
                &format!("PARITY: accepted, but the IR path refuses it: {e:?}"),
            ));
            return;
        }
    };
    let (iv, io) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (jv, jo) = compile(&ir)
        .expect("JIT")
        .run_with_output("main", DEFAULT_FUEL);
    if io.stdout != jo.stdout || iv.render() != jv.render() {
        t.failures.push(save_failure(
            seed,
            &src,
            "PARITY: interpreter and JIT disagree",
        ));
        return;
    }
    if io.stdout != out {
        t.failures.push(save_failure(
            seed,
            &src,
            &format!(
                "PARITY: stdout differs\n// rustc: {out:?}\n// IR:    {:?}",
                io.stdout
            ),
        ));
        return;
    }
    let c_render = iv.render();
    let c_panicked = c_render.contains("panic") || c_render.contains("trap");
    match (&b_panic, c_panicked) {
        (Some(text), true) if !c_render.contains(text.as_str()) => {
            t.failures.push(save_failure(
                seed,
                &src,
                &format!("PARITY: panic text differs: rustc {text:?}, IR {c_render:?}"),
            ));
        }
        (Some(_), false) | (None, true) => {
            t.failures.push(save_failure(
                seed,
                &src,
                &format!("PARITY: one path panicked: rustc {b_panic:?}, IR {c_render:?}"),
            ));
        }
        _ => {}
    }
}

fn campaign(programs: usize) {
    if std::process::Command::new("rustc")
        .arg("--version")
        .output()
        .map(|o| !o.status.success())
        .unwrap_or(true)
    {
        eprintln!("ownership_fuzz: rustc not found — NOT_RUN (never a PASS)");
        return;
    }
    let mut t = Tally::default();
    for base in [0x5EED_0001u64, 0x5EED_0002, 0x5EED_0003] {
        for i in 0..programs as u64 {
            one(
                base.wrapping_mul(0x9E37_79B9)
                    .wrapping_add(i * 0x1_0000_0001),
                &mut t,
            );
        }
    }
    eprintln!(
        "ownership_fuzz: {} programs, {} accepted (all checked), {} refused by the checker, {} failure(s)",
        3 * programs,
        t.accepted,
        t.refused,
        t.failures.len()
    );
    assert!(
        t.accepted > 0,
        "the generator produced no accepted program: it tests nothing"
    );
    assert!(
        t.refused > 0,
        "the generator produced no refused program: it does not exercise refusals"
    );
    assert!(
        t.failures.is_empty(),
        "ownership fuzz failures:\n{}",
        t.failures.join("\n")
    );
}

#[test]
fn ownership_fuzz_fast() {
    campaign(12);
}

#[test]
#[ignore]
fn ownership_fuzz_long() {
    campaign(
        std::env::var("RAVUM_OWN_FUZZ_PROGRAMS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(200),
    );
}

// ------------------------------------------------------ views and indexing

/// One cell of the generated matrix: a whole program around one statement.
fn matrix_program(stmt: &str) -> String {
    format!(
        "use std::io;
use std::string;
fn text_and_mut(a: &str, m: &mut String) -> () effects(io, alloc) {{ m.push_str(\"zzzz\"); io::println(a); }}
fn text_and_owned(a: &str, m: String) -> () effects(io) {{ io::println(a); io::println(m.as_str()); }}
fn slice_and_mut(a: &[i64], m: &mut Vec<i64>) -> () effects(io, alloc) {{ m.push(1); io::println(a.len().to_string().as_str()); }}
fn mutate(v: &mut Vec<i64>) -> usize effects(alloc) {{ v.push(1); return 0; }}
fn mutate_s(s: &mut String) -> &str effects(alloc) {{ s.push_str(\"x\"); return \"a\"; }}
fn last(v: &Vec<i64>) -> usize effects() {{ return v.len() - 1; }}
fn maybe(m: &Map<String, String>) -> Option<usize> effects(alloc) {{ let n = m.get(&String::from(\"k\"))?.len(); return Some(n); }}
fn main() -> () effects(io, alloc) {{
    let mut s = String::from(\"abc\");
    let mut t = String::from(\"d\");
    let mut v: Vec<i64> = Vec::new();
    v.push(1);
    v.push(2);
    let mut m: Map<String, String> = Map::new();
    let _o = m.insert(String::from(\"k\"), String::from(\"abc\"));
    let c = true;
    {stmt}
    io::println(t.as_str());
}}
"
    )
}

fn view_statements() -> Vec<String> {
    // Views of `s`; every consumer below places a use of `s` after the view.
    let views = [
        "s.as_str()",
        "&s",
        "{ s.as_str() }",
        "if c { s.as_str() } else { \"q\" }",
        "match c { true => s.as_str(), false => \"q\" }",
        "match &s { x => x.as_str() }",
        "unsafe { s.as_str() }",
        "s.as_str().as_str()",
        "{ let u = String::from(\"u\"); u.as_str() }",
        "String::from(\"tmp\").as_str()",
    ];
    let mutators = [
        "{ s.push_str(\"yyyyyyyy\"); \"a\" }",
        "mutate_s(&mut s)",
        "{ t = s; \"a\" }",
        "{ s = String::from(\"n\"); \"a\" }",
        "{ t.push_str(\"a\"); \"a\" }",
    ];
    let mut out = Vec::new();
    for view in views {
        out.push(format!("text_and_mut({view}, &mut s);"));
        out.push(format!("text_and_owned({view}, s);"));
        out.push(format!("text_and_mut({view}, &mut t);"));
        out.push(format!("io::println({view});"));
        for mutator in mutators {
            out.push(format!(
                "let b = ({view}) == {mutator}; io::println(b.to_string().as_str());"
            ));
            out.push(format!(
                "let b = {mutator} == ({view}); io::println(b.to_string().as_str());"
            ));
            out.push(format!("assert_eq({view}, {mutator});"));
            out.push(format!(
                "let b = ({view}).contains({mutator}); io::println(b.to_string().as_str());"
            ));
        }
        out.push(format!(
            "let n = ({view}).len(); s.push_str(\"a\"); io::println(n.to_string().as_str());"
        ));
        out.push(format!("if ({view}) == \"abc\" {{ s.push_str(\"a\"); }}"));
        out.push(format!(
            "match ({view}).len() {{ 3 => s.push_str(\"a\"), _ => {{}} }}"
        ));
        out.push(format!(
            "match {view} {{ \"abc\" => s.push_str(\"a\"), _ => {{}} }}"
        ));
    }
    for mutator in mutators {
        out.push(format!(
            "let b = s == {mutator}; io::println(b.to_string().as_str());"
        ));
        out.push(format!(
            "let b = {mutator} == s; io::println(b.to_string().as_str());"
        ));
        out.push(format!("assert_eq(s, {mutator});"));
    }
    out.push("slice_and_mut(v.as_slice(), &mut v);".into());
    out.push("slice_and_mut(&v, &mut v);".into());
    out.push("let n = v.as_slice().len(); v.push(2); io::println(n.to_string().as_str());".into());
    out.push(
        "let b = v.as_slice()[mutate(&mut v)] == 1; io::println(b.to_string().as_str());".into(),
    );
    out.push("let n = v.as_slice()[0]; v.push(n);".into());
    for key in [
        "m.get(&String::from(\"k\"))",
        "m.get_mut(&String::from(\"k\"))",
    ] {
        out.push(format!("match {key} {{ Some(x) => {{ let _o = m.insert(String::from(\"z\"), String::new()); io::println(x.as_str()); }} None => {{}} }}"));
        out.push(format!("text_and_owned({key}.unwrap().as_str(), {{ let _o = m.remove(&String::from(\"k\")); String::new() }});"));
        out.push(format!("let b = {key}.unwrap().as_str() == {{ m = Map::new(); \"a\" }}; io::println(b.to_string().as_str());"));
        out.push(format!("let n = {key}.unwrap().len(); let _o = m.remove(&String::from(\"k\")); io::println(n.to_string().as_str());"));
    }
    for body in [
        "match s.as_str() { x => { s.push_str(\"yyyyyyyy\"); io::println(x); } }",
        "match s.as_str() { x => { t = s; io::println(x); } }",
        "match v.as_slice() { x => { v.push(3); io::println(x.len().to_string().as_str()); } }",
        "text_and_mut(match s.as_str() { x => x }, &mut s);",
        "match s.as_str() { \"abc\" => io::println(\"ok\"), _ => {} } s.push_str(\"a\");",
        "let n = *m.get(&String::from(\"k\")).unwrap().len().to_string().as_str() == *\"3\"; io::println(n.to_string().as_str()); s.push_str(\"a\");",
        "text_and_mut(s.as_str(), &mut t); s.push_str(\"a\");",
        "let b = s.as_str() == \"abc\"; s.push_str(\"a\"); io::println(b.to_string().as_str());",
        "let b = s == t; t.push_str(\"a\"); io::println(b.to_string().as_str());",
    ] {
        out.push(body.to_string());
    }
    out.push("let n = maybe(&m).unwrap_or(0); let _o = m.remove(&String::from(\"k\")); io::println(n.to_string().as_str());".into());
    out
}

fn index_statements() -> Vec<String> {
    let indexes = [
        "0",
        "v.len() - 1",
        "last(&v)",
        "{ v.clear(); 0 }",
        "{ v.push(7); 0 }",
        "mutate(&mut v)",
        "{ let w = v; 0 }",
        "{ v = Vec::new(); 0 }",
        "v.pop().unwrap_or(0) as usize",
        "v[0] as usize",
    ];
    let mut out = Vec::new();
    for index in indexes {
        out.push(format!("v[{index}] = 5;"));
        out.push(format!("v[{index}] += 5;"));
        out.push(format!(
            "let x = v[{index}]; io::println(x.to_string().as_str());"
        ));
        out.push(format!(
            "let b = v[{index}] == 1; io::println(b.to_string().as_str());"
        ));
        out.push(format!(
            "let r = v[{index}].wrapping_add(1); io::println(r.to_string().as_str());"
        ));
        out.push(format!("v.push(v[{index}]);"));
    }
    for value in [
        "mutate(&mut v) as i64",
        "v.len() as i64",
        "{ v.clear(); 1 }",
        "{ v = Vec::new(); 1 }",
        "v[0]",
    ] {
        for target in ["v[0]", "v[v.len() - 1]"] {
            out.push(format!("{target} = {value};"));
            out.push(format!("{target} += {value};"));
        }
    }
    for index in [
        "0",
        "g.len() - 1",
        "{ g.clear(); 0 }",
        "{ g.push(Vec::new()); 0 }",
    ] {
        let setup = "let mut g: Vec<Vec<i64>> = Vec::new(); g.push(Vec::new()); g[0].push(1);";
        out.push(format!("{setup} g[{index}].push(2);"));
        out.push(format!("{setup} g[{index}][0] = 2;"));
        out.push(format!("{setup} g[0][{index}] = 2;"));
        out.push(format!("{setup} slice_and_mut(&v, &mut g[{index}]);"));
        out.push(format!(
            "{setup} let n = g[{index}].len(); io::println(n.to_string().as_str());"
        ));
    }
    for index in ["0", "a.len() - 1", "{ a = [0, 0]; 0 }", "{ a[0] = 9; 0 }"] {
        let index = index.replace("a.len() - 1", "1");
        out.push(format!("let mut a = [1, 2]; a[{index}] = 5;"));
        out.push(format!("let mut a = [1, 2]; a[{index}] += 5;"));
        out.push(format!(
            "let mut a = [1, 2]; let x = a[{index}]; io::println(x.to_string().as_str());"
        ));
    }
    out
}

/// `check` accepts => the generated Rust compiles, over every view form and
/// index expression against every conflicting use (OWN-3.7, OWN-3.11).
#[test]
fn views_and_index_expressions_accepted_programs_compile() {
    let statements: Vec<String> = view_statements()
        .into_iter()
        .chain(index_statements())
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let accepted = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(statement) = statements.get(i) else {
                    break;
                };
                let label = format!("m{i}");
                let Ok(rust) = ravum_check(&matrix_program(statement), &label) else {
                    continue;
                };
                accepted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if let Err(error) = rustc_run(&rust, &label) {
                    let head: String = error.lines().take(1).collect();
                    failures
                        .lock()
                        .unwrap()
                        .push(format!("{statement}  -> {head}"));
                }
            });
        }
    });
    let accepted = accepted.into_inner();
    let mut failures = failures.into_inner().unwrap();
    failures.sort();
    eprintln!(
        "view/index matrix: {} programs, {accepted} accepted, {} failure(s)",
        statements.len(),
        failures.len()
    );
    assert!(accepted > 0 && accepted < statements.len());
    assert!(
        failures.is_empty(),
        "accepted by Ravum, rejected by rustc ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}
