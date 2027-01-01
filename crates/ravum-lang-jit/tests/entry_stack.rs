//! A DSP, sample or UI entry whose stack need exceeds the runner's bound is
//! refused at load and at update: the stack guard of compiled code runs after
//! the prologue has touched the frame. The running version is kept.

use ravum_lang_ir::compile_source;
use ravum_lang_jit::hot::{HotEngine, Refusal};

/// `n` live 32 KiB arrays: a frame of at least `32 * n` KiB.
fn arrays(n: usize) -> (String, String) {
    let lets = (0..n)
        .map(|i| format!("    let a{i}: [i64; 4096] = [{i}; 4096];\n"))
        .collect();
    let sum = (0..n).map(|i| format!("a{i}[7]")).collect::<Vec<_>>();
    (lets, sum.join(" + "))
}

fn dsp(body: &str) -> String {
    format!(
        "struct State {{ z: f32 }}\n\
         fn init() -> State {{ State {{ z: 0.0 }} }}\n\
         {body}"
    )
}

fn dsp_frame(n: usize) -> String {
    let (lets, sum) = arrays(n);
    dsp(&format!(
        "fn process_sample(state: &mut State, input: f32) -> f32 {{\n{lets}\
         state.z = input;\n    return input + (({sum}) as f32);\n}}\n"
    ))
}

/// `calls` functions of one array each, called one from the other.
fn dsp_chain(calls: usize) -> String {
    let (lets, sum) = arrays(1);
    let mut body = format!("fn f0() -> i64 {{\n{lets}    return {sum};\n}}\n");
    for i in 1..calls {
        body += &format!(
            "fn f{i}() -> i64 {{\n{lets}    return f{}() + {sum};\n}}\n",
            i - 1
        );
    }
    body += &format!(
        "fn process_sample(state: &mut State, input: f32) -> f32 {{\n    \
         state.z = input;\n    return input + (f{}() as f32);\n}}\n",
        calls - 1
    );
    dsp(&body)
}

const DSP_OK: &str = "fn process_sample(state: &mut State, input: f32) -> f32 {\n    \
                      state.z = input;\n    return input * 0.5;\n}\n";

fn refused_at_load(src: &str, entry: &str, why: &str) {
    let ir = compile_source(src).unwrap();
    let e = match HotEngine::start(&ir, entry) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.to_string(),
    };
    assert!(e.contains("cannot run on the runner's stack"), "{e}");
    assert!(e.contains(why), "{e}");
}

#[test]
fn a_dsp_entry_over_the_stack_bound_is_refused_at_load() {
    refused_at_load(&dsp_frame(10), "process_sample", "it needs");
    refused_at_load(&dsp_chain(8), "process_sample", "it needs");
}

/// A cycle must not hide what one of its members needs, whichever member the
/// walk meets first.
#[test]
fn a_mutual_recursion_is_bounded_whatever_the_call_order() {
    let (lets, sum) = arrays(3);
    for calls in ["b(1) + a(1)", "a(1) + b(1)", "b(1)", "a(1)"] {
        let src = dsp(&format!(
            "fn c() -> i64 {{\n{lets}    return {sum};\n}}\n\
             fn a(n: i64) -> i64 {{\n    if n > 0 {{ return b(n - 1); }}\n    return c();\n}}\n\
             fn b(n: i64) -> i64 {{\n{lets}    if n > 0 {{ return a(n - 1) + {sum}; }}\n    \
             return {sum};\n}}\n\
             fn process_sample(state: &mut State, input: f32) -> f32 {{\n    \
             state.z = input;\n    return input + (({calls}) as f32);\n}}\n"
        ));
        refused_at_load(&src, "process_sample", "it needs");
    }
}

#[test]
fn a_refused_update_keeps_the_running_version() {
    let ok = compile_source(&dsp(DSP_OK)).unwrap();
    let (mut e, mut rt) = HotEngine::start(&ok, "process_sample").unwrap();
    for bad in [dsp_frame(10), dsp_chain(8)] {
        let refusal = e.update(&compile_source(&bad).unwrap()).unwrap_err();
        assert!(matches!(refusal, Refusal::Invalid(_)), "{refusal}");
        assert!(!rt.poll(), "nothing was published");
        assert_eq!(rt.process_sample(1.0), 0.5);
    }
    // A later edit within the bound is compiled and adopted.
    e.update(&compile_source(&dsp_frame(2)).unwrap()).unwrap();
    assert!(rt.poll());
    assert_eq!(rt.process_sample(1.0), 2.0);
}

#[test]
fn a_dsp_entry_within_the_stack_bound_runs() {
    for src in [dsp_frame(2), dsp_chain(2)] {
        let ir = compile_source(&src).unwrap();
        let (_e, mut rt) = HotEngine::start(&ir, "process_sample").unwrap();
        assert!(rt.process_sample(1.0).is_finite());
    }
}

/// Recursion whose frames fit is left to the guard of compiled code: it traps
/// and the runner rolls back.
#[test]
fn a_recursive_dsp_entry_traps_without_aborting() {
    let (lets, sum) = arrays(2);
    let deep = dsp(&format!(
        "fn r(n: i64) -> i64 {{\n{lets}    if n <= 0 {{ return {sum}; }}\n    \
         return r(n - 1) + {sum};\n}}\n\
         fn process_sample(state: &mut State, input: f32) -> f32 {{\n    \
         state.z = input;\n    return input + (r(400) as f32);\n}}\n"
    ));
    let ok = compile_source(&dsp(DSP_OK)).unwrap();
    let (mut e, mut rt) = HotEngine::start(&ok, "process_sample").unwrap();
    rt.set_stack_budget(256 << 10);
    rt.set_fuel_budget(1 << 30);
    e.update(&compile_source(&deep).unwrap()).unwrap();
    let y = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || {
            assert!(rt.poll());
            rt.process_sample(1.0)
        })
        .unwrap()
        .join()
        .expect("overflowed the runner's stack");
    assert_eq!(y, 0.5, "trapped and rolled back");
}

#[test]
fn a_sample_entry_over_the_stack_bound_is_refused() {
    let (lets, sum) = arrays(10);
    let big = format!("fn gain(x: f32) -> f32 {{\n{lets}    return x + (({sum}) as f32);\n}}\n");
    refused_at_load(&big, "gain", "it needs");

    let ok = compile_source("fn gain(x: f32) -> f32 {\n    return x * 0.5;\n}\n").unwrap();
    let (mut e, mut rt) = HotEngine::start(&ok, "gain").unwrap();
    e.update(&compile_source(&big).unwrap()).unwrap_err();
    assert!(!rt.poll());
    assert_eq!(rt.process_f32(1.0), 0.5);
}

/// The UI entry runs on the editor's thread: its bound is the stack budget.
/// The optimizer keeps its frames small, so the need comes from a long chain.
#[test]
fn a_host_call_entry_is_bounded_by_the_stack_budget() {
    let ui = |calls: usize| {
        let mut src = String::from(
            "struct State { n: i64 }\n\
             fn init() -> State { State { n: 0 } }\n\
             fn f0(p: i64) -> i64 { return p; }\n",
        );
        for i in 1..calls {
            src += &format!("fn f{i}(p: i64) -> i64 {{ return f{}(p) + p; }}\n", i - 1);
        }
        src + &format!(
            "fn run(state: &mut State, op: u64, key: u64, value: f32) -> () {{\n    \
             state.n = state.n + f{}(1);\n}}\n",
            calls - 1
        )
    };
    let compile = |calls: usize| compile_source(&ui(calls)).unwrap();
    let too_long = compile(4000);
    let e = match HotEngine::start(&too_long, "run") {
        Ok(_) => panic!("accepted"),
        Err(e) => e.to_string(),
    };
    assert!(e.contains("limit 1048576 bytes"), "{e}");

    // Above the audio bound, below the budget.
    let (mut e, mut rt) = HotEngine::start(&compile(1500), "run").unwrap();
    let refusal = e.update(&too_long).unwrap_err();
    assert!(refusal.to_string().contains("runner's stack"), "{refusal}");
    assert!(!rt.poll());
}
