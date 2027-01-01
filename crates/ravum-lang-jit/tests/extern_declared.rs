//! RFC-IR-NATIVE-HOST lot 1: a program may declare `extern "C"` functions;
//! the IR runs it without any native code and refuses, by name, every
//! reachable call.

use ravum_lang_ir::lower::LowerError;
use ravum_lang_ir::{compile_source, compile_source_for, CompileError, Module};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const DECLS: &str = r#"
use std::ffi;
extern "C" {
    fn rv_conf_open(path: &str) -> CHandle;
    fn rv_conf_name(handle: CHandle) -> Option<String>;
    fn abs(x: i32) -> i32;
}
"#;

fn refusal(r: Result<Module, CompileError>) -> String {
    match r {
        Err(CompileError::Lower(LowerError::Unsupported(w))) => w,
        other => panic!("expected Unsupported, got {other:?}"),
    }
}

fn agree(ir: &Module, entry: &str, expected: &str) {
    let interp = ravum_lang_ir::interp::run(ir, entry, 1_000_000).render();
    let native = compile(ir)
        .expect("compile")
        .run(entry, DEFAULT_FUEL)
        .render();
    assert_eq!(native, interp);
    assert_eq!(interp, expected);
}

#[test]
fn declared_extern_functions_and_null_handles_run_on_both_engines() {
    let src = format!(
        r#"{DECLS}
struct Slot {{ h: CHandle, n: i64 }}
fn pass(h: CHandle) -> CHandle {{ h }}
fn check() -> i64 effects(alloc) {{
    let s = Slot {{ h: ffi::null(), n: 40 }};
    let mut all: Vec<CHandle> = Vec::new();
    all.push(pass(s.h));
    all.push(ffi::null());
    let some: Option<CHandle> = Some(s.h);
    let inner = match some {{ Some(h) => ffi::is_null(h), None => false }};
    if inner && ffi::is_null(all[1]) && ffi::is_null(s.h) {{ s.n + all.len() as i64 }} else {{ 0 }}
}}
"#
    );
    let ir = compile_source(&src).expect("declarations alone lower");
    agree(&ir, "check", "value i64 42");
}

#[test]
fn a_reachable_extern_call_is_refused_by_name() {
    let src = format!(
        r#"{DECLS}
fn native(x: i32) -> i32 effects(ffi, unsafe) {{ unsafe {{ abs(x) }} }}
fn check() -> i32 effects(ffi, unsafe) {{ native(-1) }}
"#
    );
    for r in [compile_source_for(&src, &["check"]), compile_source(&src)] {
        let w = refusal(r);
        assert!(w.contains("call to extern function `abs`"), "{w}");
    }
    let w = refusal(compile_source_for(&src, &["check"]));
    assert!(w.contains("in `native`"), "{w}");
}

#[test]
fn an_unreachable_extern_call_follows_the_entry_reachability_rule() {
    let src = format!(
        r#"{DECLS}
fn native(x: i32) -> i32 effects(ffi, unsafe) {{ unsafe {{ abs(x) }} }}
fn check() -> i64 effects() {{ 7 }}
"#
    );
    let ir = compile_source_for(&src, &["check"]).expect("check reaches no call");
    agree(&ir, "check", "value i64 7");
    // The caller is a trapping stub: no native code is ever entered.
    let stubbed = compile(&ir).expect("compile").run("native", DEFAULT_FUEL);
    assert!(
        stubbed.render().contains("call to extern function `abs`"),
        "{}",
        stubbed.render()
    );
    // The strict lowering still refuses the whole program.
    let w = refusal(compile_source(&src));
    assert!(w.contains("call to extern function `abs`"), "{w}");
}

#[test]
fn a_state_holding_a_c_handle_is_refused() {
    let src = format!(
        r#"{DECLS}
struct State {{ h: CHandle }}
fn init() -> State {{ State {{ h: ffi::null() }} }}
"#
    );
    let w = refusal(compile_source(&src));
    assert!(w.contains("`State` has no canonical schema"), "{w}");
}
