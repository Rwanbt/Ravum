//! EXPERIMENTAL JIT heap state (RFC-JIT-HEAP-STATE, PROPOSED): a `HostCall`
//! `State` holding `String`/`Vec` across calls, hot swaps and migrations.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::RunOutcome;
use ravum_lang_ir::ir::Module;
use ravum_lang_jit::hot::{HotEngine, Refusal, RtRunner};

/// op 1 appends, op 2 mutates then traps, any op prints the whole state.
const V1: &str = r#"use std::io;
struct Item { label: String }
struct State {
    name: String,
    log: Vec<String>,
    items: Vec<Item>,
    last: Option<String>,
    pair: (String, [String; 2]),
}
fn init() -> State effects(alloc) {
    return State {
        name: String::from("n"),
        log: Vec::new(),
        items: Vec::new(),
        last: None,
        pair: (String::from("p"), [String::from("a"), String::from("b")]),
    };
}
fn tag() -> String effects(alloc) { return String::from("v1"); }
fn run(state: &mut State, op: u64, key: u64, value: f32) -> () effects(io, alloc) {
    if op == 1 {
        let t = key.to_string();
        state.name.push_str(&t);
        state.log.push(tag());
        state.items.push(Item { label: key.to_string() });
        state.last = Some(key.to_string());
    }
    if op == 2 {
        state.name.push_str("BAD");
        state.log.push(String::from("BAD"));
        let d: i32 = 0;
        let stopped: i32 = 1 / d;
    }
    io::println(&state.name);
    let mut i: u64 = 0;
    while i < state.log.len() as u64 {
        io::println(&state.log[i as usize]);
        i = i + 1;
    }
    let mut j: u64 = 0;
    while j < state.items.len() as u64 {
        io::println(&state.items[j as usize].label);
        j = j + 1;
    }
    match &state.last {
        Some(s) => io::println(s),
        None => io::println("none"),
    }
    io::println(&state.pair.0);
    io::println(&state.pair.1[1]);
}
fn main() -> () effects() {}
"#;

/// V1 with a new field, `migrate` moving the old heap values over.
fn v2_source() -> String {
    V1.replace(
        "    pair: (String, [String; 2]),\n}",
        "    pair: (String, [String; 2]),\n    note: String,\n}\n\
         struct Before { name: String, log: Vec<String>, items: Vec<Item>, \
         last: Option<String>, pair: (String, [String; 2]) }\n\
         fn migrate(old: Before) -> State effects(alloc) {\n\
         return State { name: old.name, log: old.log, items: old.items, last: old.last, \
         pair: old.pair, note: String::from(\"migrated\") };\n}",
    )
    .replace(
        "[String::from(\"a\"), String::from(\"b\")]),\n",
        "[String::from(\"a\"), String::from(\"b\")]),\n        note: String::new(),\n",
    )
    .replace(
        "io::println(&state.pair.0);",
        "io::println(&state.pair.0);\n    io::println(&state.note);",
    )
}

fn ir(source: &str) -> Module {
    compile_source(source).unwrap_or_else(|e| panic!("{e:?}\n{source}"))
}

fn start(source: &str) -> (HotEngine, RtRunner) {
    HotEngine::start_experimental_heap_state(&ir(source), "run").unwrap()
}

fn call(engine: &HotEngine, runner: &mut RtRunner, op: u64, key: u64) -> (RunOutcome, String) {
    let (r, out) = runner.run_host_with_output(op, key, 0.0, engine.messages());
    (r, out.stdout)
}

fn show(engine: &HotEngine, runner: &mut RtRunner) -> String {
    let (r, out) = call(engine, runner, 0, 0);
    assert!(matches!(r, RunOutcome::Value(_)), "{r:?}");
    out
}

#[test]
fn heap_state_is_refused_without_the_experimental_flag_and_in_real_time() {
    let v1 = ir(V1);
    assert!(matches!(
        HotEngine::start(&v1, "run"),
        Err(Refusal::HeapState(_))
    ));
    let dsp = ir("struct State { name: String }\n\
         fn init() -> State effects(alloc) { return State { name: String::from(\"x\") }; }\n\
         fn process_sample(state: &mut State, input: f32) -> f32 effects() { return input; }\n\
         fn main() -> () effects() {}\n");
    for r in [
        HotEngine::start(&dsp, "process_sample"),
        HotEngine::start_experimental_heap_state(&dsp, "process_sample"),
    ] {
        assert!(matches!(r, Err(Refusal::HeapState(_))));
    }
    let no_init = ir(&V1.replace("fn init()", "fn other()"));
    assert!(matches!(
        HotEngine::start_experimental_heap_state(&no_init, "run"),
        Err(Refusal::Invalid(m)) if m.contains("needs `fn init()")
    ));
}

#[test]
fn a_hot_swap_keeps_strings_and_vectors() {
    let (mut engine, mut runner) = start(V1);
    call(&engine, &mut runner, 1, 7);
    let report = engine.update(&ir(&V1.replace("\"v1\"", "\"v2\""))).unwrap();
    assert!(!report.migration_pending);
    assert!(runner.poll());
    let (_, out) = call(&engine, &mut runner, 1, 8);
    assert_eq!(out, "n78\nv1\nv2\n7\n8\n8\np\nb\n");
}

#[test]
fn a_trap_restores_the_heap_contents_not_only_the_handles() {
    let (engine, mut runner) = start(V1);
    call(&engine, &mut runner, 1, 7);
    let before = show(&engine, &mut runner);
    let usage = runner.state_heap_usage();
    let (r, _) = call(&engine, &mut runner, 2, 0);
    assert!(!matches!(r, RunOutcome::Value(_)), "{r:?}");
    assert_eq!(show(&engine, &mut runner), before);
    assert_eq!(runner.state_heap_usage(), usage);
}

#[test]
fn migrate_carries_heap_values_to_the_new_schema() {
    let (mut engine, mut runner) = start(V1);
    call(&engine, &mut runner, 1, 7);
    assert!(engine.update(&ir(&v2_source())).unwrap().migration_pending);
    assert!(runner.poll_event().snapshot);
    engine.collect_migration().unwrap();
    assert!(runner.poll());
    assert_eq!(show(&engine, &mut runner), "n7\nv1\n7\n7\np\nmigrated\nb\n");
    let (_, out) = call(&engine, &mut runner, 1, 9);
    assert_eq!(out, "n79\nv1\nv1\n7\n9\n9\np\nmigrated\nb\n");
}

#[test]
fn an_incompatible_schema_or_a_trapping_migrate_keeps_the_heap_state() {
    let (mut engine, mut runner) = start(V1);
    call(&engine, &mut runner, 1, 7);
    let before = show(&engine, &mut runner);

    let no_migrate = v2_source().replace("fn migrate(", "fn unused(");
    assert!(matches!(
        engine.update(&ir(&no_migrate)),
        Err(Refusal::StateSchemaChanged { .. })
    ));
    let trapping = v2_source().replace(
        "return State { name: old.name",
        "let d: i32 = 0;\nlet stopped: i32 = 1 / d;\nreturn State { name: old.name",
    );
    engine.update(&ir(&trapping)).unwrap();
    assert!(runner.poll_event().snapshot);
    assert!(matches!(
        engine.collect_migration(),
        Err(Refusal::Invalid(m)) if m.starts_with("migrate trapped")
    ));
    assert!(!runner.poll());
    assert_eq!(show(&engine, &mut runner), before);
}

/// Bounded assertion: the state keeps the same contents, so what the heap
/// keeps must not grow with the number of swaps, migrations and calls.
#[test]
fn many_swaps_and_migrations_do_not_grow_the_heap() {
    let churn = |src: &str| {
        src.replace(
            "if op == 1 {",
            "if op == 3 {\n\
        let t = key.to_string();\n state.name = String::from(\"same\");\n\
        state.last = Some(String::from(\"same\"));\n }\n if op == 1 {",
        )
    };
    let v1 = churn(V1);
    // v2 -> v1: drop `note`.
    let down = v1.replace(
        "fn tag()",
        "struct After { name: String, log: Vec<String>, items: Vec<Item>, \
         last: Option<String>, pair: (String, [String; 2]), note: String }\n\
         fn migrate(old: After) -> State effects() {\n\
         return State { name: old.name, log: old.log, items: old.items, last: old.last, \
         pair: old.pair };\n}\nfn tag()",
    );
    let up = ir(&churn(&v2_source()));
    let down = ir(&down);
    let edited = ir(&churn(&v2_source()).replace("\"v1\"", "\"v2\""));
    let (mut engine, mut runner) = start(&v1);
    call(&engine, &mut runner, 3, 0);
    let mut first = None;
    for round in 0..50 {
        for (module, migrates) in [(&up, true), (&edited, false), (&down, true)] {
            assert_eq!(
                engine.update(module).unwrap().migration_pending,
                migrates,
                "round {round}"
            );
            if migrates {
                assert!(runner.poll_event().snapshot);
                engine.collect_migration().unwrap();
            }
            assert!(runner.poll());
            let (r, _) = call(&engine, &mut runner, 3, round);
            assert!(matches!(r, RunOutcome::Value(_)), "{r:?}");
            engine.collect();
        }
        let usage = runner.state_heap_usage().unwrap();
        let first = *first.get_or_insert(usage);
        assert_eq!(usage.1, first.1, "objects at round {round}");
        assert!(usage.0 <= first.0 + 64, "{usage:?} after {first:?}");
    }
    assert!(engine.live_modules() <= 8, "{}", engine.live_modules());
}

/// Handles behind narrow scalars, enum and `Result` payloads: the
/// conservative root scan must find every one of them.
#[test]
fn handles_in_variants_and_packed_fields_stay_rooted() {
    let source = r#"use std::io;
enum Tag { Named(u8, String), Off }
struct State { flag: bool, tag: Tag, small: u8, res: Result<u8, String>, nested: Vec<Option<(u8, String)>> }
fn init() -> State effects(alloc) {
    let mut nested: Vec<Option<(u8, String)>> = Vec::new();
    nested.push(Some((1, String::from("deep"))));
    return State { flag: true, tag: Tag::Named(2, String::from("tag")), small: 3,
        res: Err(String::from("err")), nested: nested };
}
fn run(state: &mut State, op: u64, key: u64, value: f32) -> () effects(io, alloc) {
    let junk = String::from("junk");
    match &state.tag {
        Tag::Named(n, s) => io::println(s),
        Tag::Off => io::println("off"),
    }
    match &state.res {
        Ok(n) => io::println("ok"),
        Err(e) => io::println(e),
    }
    match &state.nested[0] {
        Some(p) => io::println(&p.1),
        None => io::println("none"),
    }
}
fn main() -> () effects() {}
"#;
    let (engine, mut runner) = start(source);
    for round in 0..3 {
        assert_eq!(
            show(&engine, &mut runner),
            "tag\nerr\ndeep\n",
            "round {round}"
        );
    }
}
