//! HR-1.9 (DEC-1226-1): a live state migration loses no update.

use ravum_lang_ir::compile_source;
use ravum_lang_jit::hot::HotEngine;

const COUNTER: &str = "struct State { n: f32 }
fn init() -> State { State { n: 0.0 } }
fn process_sample(state: &mut State, input: f32) -> f32 { state.n = state.n + 1.0; state.n }
";

const WIDER: &str = "struct Before { n: f32 }
struct State { n: f32, extra: f32 }
fn init() -> State { State { n: 0.0, extra: 0.0 } }
fn migrate(old: Before) -> State { State { n: old.n, extra: 0.0 } }
fn process_sample(state: &mut State, input: f32) -> f32 { state.n = state.n + 1.0; state.n }
";

const UI_COUNTER: &str = "use std::io;
struct State { n: i64 }
fn init() -> State { State { n: 0 } }
fn run(state: &mut State, op: u64, key: u64, value: f32) -> () effects(io, alloc) {
    if op == 1 { state.n = state.n + 1; }
    let t = state.n.to_string(); io::println(&t);
}
";

const UI_WIDER: &str = "use std::io;
struct Before { n: i64 }
struct State { n: i64, extra: i64 }
fn init() -> State { State { n: 0, extra: 0 } }
fn migrate(old: Before) -> State { State { n: old.n, extra: 0 } }
fn run(state: &mut State, op: u64, key: u64, value: f32) -> () effects(io, alloc) {
    if op == 1 { state.n = state.n + 1; }
    let t = state.n.to_string(); io::println(&t);
}
";

#[test]
fn a_dsp_counter_never_rewinds() {
    let (mut engine, mut rt) =
        HotEngine::start(&compile_source(COUNTER).unwrap(), "process_sample").unwrap();
    for _ in 0..10 {
        rt.process_sample(0.0);
    }
    engine.update(&compile_source(WIDER).unwrap()).unwrap();
    rt.poll();
    // The stream goes on while the editor finishes the migration.
    for _ in 0..100 {
        rt.process_sample(0.0);
    }
    engine.collect_migration().unwrap();
    rt.poll();
    assert_eq!(rt.process_sample(0.0), 111.0);
}

#[test]
fn a_ui_counter_never_rewinds() {
    let (mut engine, mut rt) =
        HotEngine::start(&compile_source(UI_COUNTER).unwrap(), "run").unwrap();
    for _ in 0..10 {
        rt.run_host_with_output(1, 0, 0.0, engine.messages());
    }
    engine.update(&compile_source(UI_WIDER).unwrap()).unwrap();
    rt.poll();
    for _ in 0..100 {
        rt.run_host_with_output(1, 0, 0.0, engine.messages());
    }
    engine.collect_migration().unwrap();
    rt.poll();
    let (_, out) = rt.run_host_with_output(1, 0, 0.0, engine.messages());
    assert_eq!(out.stdout, "111\n");
}
