//! STD-10.3 `Vec::clear`: drop every element in place, length becomes 0,
//! **no allocation** (it is declared `effects()`), the elements' objects are
//! released, and a clone made beforehand keeps its own elements.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const SOURCE: &str = r#"use std::io;
fn show(s: &str) -> () effects(io) { io::println(s); }
fn wiped(v: &mut Vec<String>) -> () effects() {
    v.clear();
}
fn main() -> () effects(io, alloc) {
    let mut v: Vec<String> = Vec::new();
    v.push(String::from("a"));
    v.push(String::from("b"));
    let copy = v.clone();
    wiped(&mut v);
    show(&v.len().to_string());
    show(&v.is_empty().to_string());
    show(&copy.len().to_string());
    v.clear();
    show(&v.len().to_string());
    let empty: Vec<i64> = Vec::new();
    let mut e = empty.clone();
    e.clear();
    show(&e.len().to_string());
}
"#;

/// Bytes recorded verbatim from `ravum-lang run` on the same program.
const EXPECTED: &str = "0\ntrue\n2\n0\n0\n";

#[test]
fn clear_agrees_with_the_interpreter() {
    let ir = compile_source(SOURCE).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(nout, iout);
    assert_eq!(nout.stdout, EXPECTED);
}

/// STD-10.3: `clear` declares **no** `alloc`. The checker accepts a function
/// that only clears with `effects()`, and the native engine still refuses the
/// module conservatively for a real-time entry (INV-05: any heap access in the
/// module), so nothing silently allocates on the audio thread.
#[test]
fn clear_needs_no_allocation_and_stays_off_the_audio_thread() {
    let src = r#"struct State { n: i64 }
fn init() -> State effects() { return State { n: 0 }; }
fn wiped(v: &mut Vec<i64>) -> () effects() { v.clear(); }
fn process_sample(state: &mut State, x: f32) -> f32 effects() {
    state.n = state.n + 1;
    return x;
}
"#;
    // The checker accepts `wiped` with no declared effect: `clear` allocates.
    let ir = compile_source(src).expect("`Vec::clear` declares no `alloc`");
    match ravum_lang_jit::hot::HotEngine::start(&ir, "process_sample") {
        Err(ravum_lang_jit::hot::Refusal::Invalid(m)) => {
            assert!(
                m.contains("INV-05") && m.contains("heap"),
                "expected the conservative INV-05 refusal, got {m}"
            );
        }
        Err(other) => panic!("expected the INV-05 refusal, got {other:?}"),
        Ok(_) => panic!("a module touching the heap must not run a real-time entry"),
    }
}
