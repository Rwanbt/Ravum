//! G4.2 — targeted replacement: an update compiles the added, modified and
//! affected functions only, the others reach them through the call table, and
//! the runner sees one whole version or the other.

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;

use ravum_lang_ir::compile_source;
use ravum_lang_jit::hot::{HotEngine, RtRunner, UpdateReport};

fn update(engine: &mut HotEngine, source: &str) -> UpdateReport {
    engine.update(&compile_source(source).unwrap()).unwrap()
}

fn start(source: &str) -> (HotEngine, RtRunner) {
    HotEngine::start(&compile_source(source).unwrap(), "process").unwrap()
}

fn names(report: &UpdateReport) -> Vec<&str> {
    let mut names: Vec<&str> = report.recompiled.iter().map(String::as_str).collect();
    names.sort_unstable();
    names
}

const BASE: &str = "fn one() -> f64 effects() { return 1.0; }\n\
    fn keep() -> f64 effects() { return 10.0; }\n\
    fn process(x: f64) -> f64 effects() { return x + one() + keep(); }\n";

#[test]
fn an_added_or_removed_function_recompiles_only_itself_and_its_caller() {
    let added = BASE.replace("x + one()", "x + two() + one()")
        + "fn two() -> f64 effects() { return 2.0; }\n";
    let (mut engine, mut rt) = start(BASE);

    let report = update(&mut engine, &added);
    assert_eq!(names(&report), ["process", "two"]);
    assert_eq!(report.reused, 2);
    assert!(rt.poll());
    assert_eq!(rt.process_f64(0.0), 13.0);

    let report = update(&mut engine, BASE);
    assert_eq!(names(&report), ["process"]);
    assert_eq!(report.reused, 2);
    assert!(rt.poll());
    assert_eq!(rt.process_f64(0.0), 11.0);

    // Back again, unchanged: its earlier machine code is reused.
    let report = update(&mut engine, &added);
    assert_eq!(names(&report), ["process"]);
    assert!(rt.poll());
    assert_eq!(rt.process_f64(0.0), 13.0);
}

/// \`process -> mid -> leaf\`, \`keep\` untouched.
fn chain(params: &str, args: &str, body: &str) -> String {
    format!(
        "fn leaf({params}) -> f64 effects() {{ {body} }}\n\
         fn mid(x: f64) -> f64 effects() {{ return leaf({args}); }}\n\
         fn keep() -> f64 effects() {{ return 100.0; }}\n\
         fn process(x: f64) -> f64 effects() {{ return mid(x) + keep(); }}\n"
    )
}

#[test]
fn a_signature_change_recompiles_direct_callers_and_old_versions_stay_whole() {
    let v1 = chain("x: f64", "x", "return x + 1.0;");
    let v2 = chain("x: f64, y: f64", "x, 2.0", "return x + y;");
    // Traps on every input, with a third signature of \`leaf\`.
    let v3 = chain(
        "x: f64, y: f64, d: i64",
        "x, 3.0, 0",
        "let q: i64 = 1 / d; return x + y;",
    );
    let (mut engine, mut rt) = start(&v1);

    let report = update(&mut engine, &v2);
    assert_eq!(names(&report), ["leaf", "mid"]);
    assert_eq!(report.reused, 2);
    // Published, not adopted: the old code runs with its own callees.
    assert_eq!(rt.process_f64(5.0), 106.0);
    assert!(rt.poll());
    // \`process\` was not recompiled and reaches the new \`mid\`.
    assert_eq!(rt.process_f64(5.0), 107.0);

    let report = update(&mut engine, &v3);
    assert_eq!(names(&report), ["leaf", "mid"]);
    engine.collect();
    assert!(rt.poll());
    // The trap rolls back to the previous version and its two-argument call.
    assert_eq!(rt.process_f64(5.0), 107.0);
    engine.collect();
    assert_eq!(rt.process_f64(5.0), 107.0);
}

/// A struct returned by value, read by \`first\`, only passed on by \`forward\`.
fn layout(fields: &str, value: &str) -> String {
    format!(
        "struct P {{ {fields} }}\n\
         fn make() -> P effects() {{ return P {{ {value} }}; }}\n\
         fn first(p: &P) -> f64 effects() {{ return p.a; }}\n\
         fn forward(p: &P) -> f64 effects() {{ return first(p); }}\n\
         fn process(x: f64) -> f64 effects() {{ let p: P = make(); return x + forward(&p); }}\n"
    )
}

#[test]
fn a_layout_change_recompiles_the_functions_that_see_the_layout() {
    let (mut engine, mut rt) = start(&layout("a: f64, b: f64", "a: 1.0, b: 2.0"));
    assert_eq!(rt.process_f64(0.0), 1.0);

    // Same size, other offsets: \`process\` only holds the value.
    let report = update(&mut engine, &layout("b: f64, a: f64", "a: 3.0, b: 4.0"));
    assert_eq!(names(&report), ["first", "make"]);
    assert!(rt.poll());
    assert_eq!(rt.process_f64(0.0), 3.0);

    // Larger value: the frame that owns it is recompiled too, not \`forward\`.
    let report = update(
        &mut engine,
        &layout("pad: [f64; 8], a: f64", "pad: [9.0; 8], a: 5.0"),
    );
    assert_eq!(names(&report), ["first", "make", "process"]);
    assert!(rt.poll());
    assert_eq!(rt.process_f64(0.0), 5.0);
}

/// Two callees that only agree within one version, with an arity that changes
/// every other edit: any mix of two versions gives a non-zero difference.
fn paired(version: u64) -> String {
    let (params, args) = if version.is_multiple_of(2) {
        ("", String::new())
    } else {
        ("k: f64", format!("{version}.0"))
    };
    let value = if version.is_multiple_of(2) {
        format!("{version}.0")
    } else {
        "k".to_string()
    };
    format!(
        "fn a({params}) -> f64 effects() {{ return {value}; }}\n\
         fn b() -> f64 effects() {{ return {version}.0; }}\n\
         fn process(x: f64) -> f64 effects() {{ return (a({args}) - b()) + x; }}\n"
    )
}

#[test]
fn publication_is_atomic_while_the_runner_keeps_calling() {
    const EDITS: u64 = 200;
    let (mut engine, mut rt) = start(&paired(0));
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let audio = std::thread::spawn(move || {
        let mut mixed = 0u64;
        while !stopped.load(SeqCst) {
            rt.poll();
            mixed += u64::from(rt.process_f64(0.5) != 0.5);
        }
        (rt, mixed)
    });
    let mailbox = engine.mailbox().clone();
    for version in 1..=EDITS {
        let generation = update(&mut engine, &paired(version)).generation;
        while mailbox.active_generation.load(SeqCst) != generation {
            engine.collect();
            std::thread::yield_now();
        }
    }
    stop.store(true, SeqCst);
    let (_, mixed) = audio.join().unwrap();
    assert_eq!(mixed, 0, "a call mixed two versions");
}
