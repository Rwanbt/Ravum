//! Non-real-time HostCall entries: hot-swappable UI view/update functions with
//! host-owned state and a fresh output/heap/UI environment per call.

use std::sync::atomic::Ordering::SeqCst;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{RunOutcome, Val};
use ravum_lang_jit::hot::{EntryKind, HotEngine, Refusal};
use ravum_lang_sema::ui_runtime::UiEvent;

fn program(label_body: &str) -> String {
    format!(
        "use std::io;\n\
         use std::ui;\n\
         struct State {{\n\
             count: u64,\n\
             total: f32,\n\
         }}\n\n\
         fn init() -> State effects() {{\n\
             return State {{ count: 10, total: 1.0 }};\n\
         }}\n\n\
         fn label_value() -> f32 effects() {{\n\
             {label_body}\n\
         }}\n\n\
         fn unchanged() -> f32 effects() {{\n\
             return 2.0;\n\
         }}\n\n\
         fn spin() -> () effects() {{\n\
             let mut i: u64 = 0;\n\
             while i < 200000 {{\n\
                 i = i + 1;\n\
             }}\n\
         }}\n\n\
         fn host_call(state: &mut State, op: u64, key: u64, value: f32) -> () effects(io, ui, alloc) {{\n\
             if op == 2 {{\n\
                 state.count = state.count + key;\n\
                 state.total = state.total + value;\n\
                 let id = ui::node(key);\n\
                 ui::emit_begin(id);\n\
                 return;\n\
             }}\n\
             if op == 3 {{\n\
                 state.count = state.count + key;\n\
                 state.total = state.total + value;\n\
                 let d: i32 = 0;\n\
                 let stopped: i32 = 1 / d;\n\
                 return;\n\
             }}\n\
             if op == 4 {{\n\
                 state.count = state.count + 1;\n\
                 spin();\n\
                 return;\n\
             }}\n\
             state.count = state.count + key;\n\
             state.total = state.total + value * label_value() * unchanged();\n\
             io::println(&key.to_string());\n\
             let id = ui::node(key);\n\
             ui::emit_begin(id);\n\
             ui::emit_len(id, 0, 1, value);\n\
             ui::emit_text(id, \"host\");\n\
             ui::emit_end(id);\n\
         }}\n"
    )
}

fn state_count(words: &[u64]) -> u64 {
    u64::from_ne_bytes(words[0].to_ne_bytes())
}

fn state_total(words: &[u64]) -> f32 {
    f32::from_ne_bytes(words[1].to_ne_bytes()[..4].try_into().unwrap())
}

#[test]
fn host_call_runs_init_emits_ui_and_commits_state_per_call() {
    let ir = compile_source(&program("return 1.0;")).unwrap();
    let (engine, mut runner) = HotEngine::start(&ir, "host_call").unwrap();
    assert_eq!(runner.kind(), EntryKind::HostCall);
    assert_eq!(state_count(runner.state_words()), 10);
    assert_eq!(state_total(runner.state_words()), 1.0);

    let messages = engine.messages().to_vec();
    let (outcome, output) = runner.run_host_with_output(1, 7, 1.5, &messages);
    assert_eq!(outcome, RunOutcome::Value(Val::Unit));
    assert_eq!(output.stdout, "7\n");
    assert_eq!(output.stderr, "");
    assert_eq!(
        output.ui.events(),
        &[
            UiEvent::Begin { key: 7 },
            UiEvent::Len {
                key: 7,
                prop: 0,
                kind: 1,
                value_bits: 1.5f32.to_bits(),
            },
            UiEvent::Text {
                key: 7,
                text: "host".into(),
            },
            UiEvent::End { key: 7 },
        ]
    );
    assert_eq!(state_count(runner.state_words()), 17);
    assert_eq!(state_total(runner.state_words()), 4.0);

    // Output, heap and UI state belong to one call, not to the runner.
    let (outcome, second) = runner.run_host_with_output(1, 2, 0.5, &messages);
    assert_eq!(outcome, RunOutcome::Value(Val::Unit));
    assert_eq!(second.stdout, "2\n");
    assert_eq!(second.ui.events()[0], UiEvent::Begin { key: 2 });
    assert_eq!(second.ui.events().len(), 4);
    assert_eq!(state_count(runner.state_words()), 19);
    assert_eq!(state_total(runner.state_words()), 5.0);
}

#[test]
fn unbalanced_ui_restores_the_prior_state_and_keeps_the_version() {
    let ir = compile_source(&program("return 1.0;")).unwrap();
    let (engine, mut runner) = HotEngine::start(&ir, "host_call").unwrap();
    let before = runner.state_words().to_vec();
    let generation = runner.generation();

    let (outcome, output) = runner.run_host_with_output(2, 5, 2.5, engine.messages());
    assert_eq!(outcome.render(), "panic: ui: unbalanced UI event stack");
    assert_eq!(output.ui.events(), &[UiEvent::Begin { key: 5 }]);
    assert_eq!(runner.state_words(), before);
    assert_eq!(runner.generation(), generation);
}

#[test]
fn a_trap_after_hot_swap_restores_state_without_switching_versions() {
    let v1 = compile_source(&program("return 1.0;")).unwrap();
    let (mut engine, mut runner) = HotEngine::start(&v1, "host_call").unwrap();
    let bad_label = "let d: i32 = 0;\n    let stopped: i32 = 1 / d;\n    return 1.0;";
    let v2 = compile_source(&program(bad_label)).unwrap();
    let report = engine.update(&v2).unwrap();
    assert_eq!(report.recompiled, vec!["label_value".to_string()]);
    assert!(runner.poll());
    assert_eq!(runner.generation(), report.generation);
    let before = runner.state_words().to_vec();

    let (outcome, output) = runner.run_host_with_output(1, 3, 4.0, engine.messages());
    assert_eq!(outcome.render(), "panic: division by zero");
    assert!(output.ui.is_empty());
    assert_eq!(runner.state_words(), before);
    assert_eq!(runner.generation(), report.generation);
    assert_eq!(engine.mailbox().rolled_back_generation.load(SeqCst), 0);
}

#[test]
fn updating_one_helper_reuses_every_other_function_and_keeps_state() {
    let v1 = compile_source(&program("return 1.0;")).unwrap();
    let (mut engine, mut runner) = HotEngine::start(&v1, "host_call").unwrap();
    let messages = engine.messages().to_vec();
    let (outcome, _) = runner.run_host_with_output(1, 1, 1.0, &messages);
    assert_eq!(outcome, RunOutcome::Value(Val::Unit));
    assert_eq!(state_total(runner.state_words()), 3.0);

    let v2 = compile_source(&program("return 3.0;")).unwrap();
    let report = engine.update(&v2).unwrap();
    assert_eq!(report.recompiled, vec!["label_value".to_string()]);
    assert_eq!(report.reused, 4);
    assert!(runner.poll());

    let (outcome, output) = runner.run_host_with_output(1, 1, 1.0, &messages);
    assert_eq!(outcome, RunOutcome::Value(Val::Unit));
    assert_eq!(output.stdout, "1\n");
    assert_eq!(state_count(runner.state_words()), 12);
    assert_eq!(state_total(runner.state_words()), 9.0);
}

#[test]
fn host_call_uses_default_fuel_even_if_the_rt_budget_was_lowered() {
    let ir = compile_source(&program("return 1.0;")).unwrap();
    let (engine, mut runner) = HotEngine::start(&ir, "host_call").unwrap();
    runner.set_fuel_budget(1);

    let (outcome, output) = runner.run_host_with_output(4, 0, 0.0, engine.messages());
    assert_eq!(outcome, RunOutcome::Value(Val::Unit));
    assert!(output.ui.is_empty());
    assert_eq!(state_count(runner.state_words()), 11);
}

#[test]
fn host_call_requires_the_exact_signature_state_and_alignment() {
    let ir = compile_source(&program("return 1.0;")).unwrap();
    let id = ir.func_id("host_call").unwrap();

    let mut wrong_value = ir.clone();
    wrong_value.functions[id as usize].locals[3] = ravum_lang_ir::ir::Ty::F64;
    assert!(matches!(
        HotEngine::start(&wrong_value, "host_call"),
        Err(Refusal::EntrySignature(_))
    ));

    let mut wrong_return = ir.clone();
    wrong_return.functions[id as usize].ret = ravum_lang_ir::ir::Ty::F32;
    assert!(matches!(
        HotEngine::start(&wrong_return, "host_call"),
        Err(Refusal::EntrySignature(_))
    ));

    let mut missing_state = ir.clone();
    missing_state.state = None;
    assert!(matches!(
        HotEngine::start(&missing_state, "host_call"),
        Err(Refusal::EntrySignature(message)) if message.contains("struct State")
    ));

    let mut misaligned = ir;
    misaligned.state.as_mut().unwrap().align = 32;
    assert!(matches!(
        HotEngine::start(&misaligned, "host_call"),
        Err(Refusal::Invalid(message)) if message.contains("16-byte alignment")
    ));
}

#[test]
fn a_real_unrelated_pointer_entry_is_refused() {
    // `&mut Big` erases to the same `Ptr` as `&mut State`: without the
    // lowering mark, the engine used to hand it a `State`-sized buffer and a
    // write through `a[63]` escaped it.
    let source = "struct State { x: u64 }\n\
        struct Big { a: [u64; 64] }\n\
        fn run(p: &mut Big, op: u64, key: u64, value: f32) -> () { p.a[63] = key; }\n";
    let ir = compile_source(source).unwrap();
    assert_eq!(
        ir.func_id("run")
            .map(|id| &ir.functions[id as usize].state_param),
        Some(&None)
    );
    assert!(matches!(
        HotEngine::start(&ir, "run"),
        Err(Refusal::EntrySignature(_))
    ));
}

#[test]
fn heap_bearing_host_state_is_refused() {
    // A `String` field is a handle into the call's heap: it cannot outlive
    // the call, so a host-owned buffer must not keep it.
    let source = "struct State { last: String }\n\
        fn init() -> State { return State { last: String::from(\"seed\") }; }\n\
        fn run(_state: &mut State, op: u64, key: u64, value: f32) -> () {}\n";
    let ir = compile_source(source).unwrap();
    assert!(ir.state.as_ref().unwrap().has_heap_handles);
    assert!(matches!(
        HotEngine::start(&ir, "run"),
        Err(e @ Refusal::HeapState(_)) if e.to_string().starts_with("E-HR-STATE-HEAP: ")
            && e.to_string().contains("run-heap handle")
    ));
}

#[test]
fn an_on_demand_entry_runs_even_if_the_state_of_another_mode_holds_heap_handles() {
    // `apps/ledger` declares `struct State { lines: Vec<String> }` for its
    // `step` mode; its `main` never sees a host-owned buffer, so it must run
    // (and be hot-swapped) on the JIT. The heap-bearing state stays refused
    // for an entry that does keep it (`heap_bearing_host_state_is_refused`).
    let source = "use std::io;\n\
        struct State { last: String }\n\
        fn init() -> State { return State { last: String::from(\"seed\") }; }\n\
        fn run(_state: &mut State, op: u64, key: u64, value: f32) -> () {}\n\
        fn main() -> () effects(io) { io::println(\"v1\"); }\n";
    let ir = compile_source(source).unwrap();
    assert!(ir.state.as_ref().unwrap().has_heap_handles);
    let (mut engine, mut runner) = HotEngine::start(&ir, "main").unwrap();
    let (r, out) = runner.run_nullary_with_output(engine.messages());
    assert_eq!(r, RunOutcome::Value(Val::Unit));
    assert_eq!(out.stdout, "v1\n");
    // A hot edit of `main` is accepted too.
    let v2 = compile_source(&source.replace("v1", "v2")).unwrap();
    engine.update(&v2).unwrap();
    runner.poll();
    let (_, out) = runner.run_nullary_with_output(engine.messages());
    assert_eq!(out.stdout, "v2\n");
    // The entry that keeps the state is still refused.
    assert!(matches!(
        HotEngine::start(&ir, "run"),
        Err(e @ Refusal::HeapState(_)) if e.to_string().starts_with("E-HR-STATE-HEAP: ")
            && e.to_string().contains("run-heap handle")
    ));
}

#[test]
fn host_call_migration_preserves_the_host_state() {
    let v1 = compile_source(&program("return 1.0;")).unwrap();
    let (mut engine, mut runner) = HotEngine::start(&v1, "host_call").unwrap();
    let messages = engine.messages().to_vec();
    let (outcome, _) = runner.run_host_with_output(1, 2, 1.0, &messages);
    assert_eq!(outcome, RunOutcome::Value(Val::Unit));
    assert_eq!(state_count(runner.state_words()), 12);
    assert_eq!(state_total(runner.state_words()), 3.0);

    let migrated = program("return 1.0;")
        .replace("total: f32,\n}", "total: f32,\nextra: f32,\n}")
        .replace(
            "State { count: 10, total: 1.0 }",
            "State { count: 10, total: 1.0, extra: 0.0 }",
        )
        .replacen(
            "struct State {",
            "struct Before {\ncount: u64,\ntotal: f32,\n}\n\nstruct State {",
            1,
        )
        .replace(
            "fn label_value",
            "fn migrate(old: Before) -> State effects() {\nreturn State { count: old.count, total: old.total, extra: 7.0 };\n}\n\nfn label_value",
        );
    let v2 = compile_source(&migrated).unwrap_or_else(|e| panic!("{e:?}\n{migrated}"));
    let mut bad_abi = v2.clone();
    let migrate = bad_abi.func_id("migrate").unwrap();
    bad_abi.functions[migrate as usize].locals[0] = ravum_lang_ir::ir::Ty::F32;
    assert!(matches!(
        engine.update(&bad_abi),
        Err(Refusal::EntrySignature(_))
    ));
    assert!(!engine.migration_pending());

    let report = engine.update(&v2).unwrap();
    assert!(report.migration_pending);
    // A published migration is not replaced before the runner has run it.
    let v3 = compile_source(&migrated.replace("return 1.0;", "return 2.0;")).unwrap();
    assert!(matches!(engine.update(&v3), Err(Refusal::Invalid(_))));
    assert!(runner.poll());
    assert_eq!(state_count(runner.state_words()), 12);
    assert_eq!(state_total(runner.state_words()), 3.0);
    engine.update(&v3).unwrap();
    assert!(runner.poll());

    let (outcome, _) = runner.run_host_with_output(1, 1, 1.0, &messages);
    assert_eq!(outcome, RunOutcome::Value(Val::Unit));
    assert_eq!(state_count(runner.state_words()), 13);
    // `label_value` now returns 2.0: the adopted version is the new one.
    assert_eq!(state_total(runner.state_words()), 7.0);
}

#[test]
fn a_state_schema_change_without_migrate_is_refused() {
    let v1 = compile_source(&program("return 1.0;")).unwrap();
    let (mut engine, mut runner) = HotEngine::start(&v1, "host_call").unwrap();
    let generation = runner.generation();
    let wider = program("return 1.0;")
        .replace("total: f32,\n}", "total: f32,\nextra: f32,\n}")
        .replace(
            "State { count: 10, total: 1.0 }",
            "State { count: 10, total: 1.0, extra: 0.0 }",
        );
    let v2 = compile_source(&wider).unwrap_or_else(|e| panic!("{e:?}\n{wider}"));

    assert!(matches!(
        engine.update(&v2),
        Err(Refusal::StateSchemaChanged { old, new }) if old != new
    ));
    assert!(!runner.poll());
    assert_eq!(runner.generation(), generation);
    let (outcome, _) = runner.run_host_with_output(1, 1, 1.0, engine.messages());
    assert_eq!(outcome, RunOutcome::Value(Val::Unit));
    assert_eq!(state_count(runner.state_words()), 11);
    assert_eq!(state_total(runner.state_words()), 3.0);
}
