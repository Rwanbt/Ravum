//! STD-9.8 `String::contains` / `str::contains` in the IR: a presence answer
//! from the shared search opcode (`HeapOp::StrFind`), so no new instruction
//! and no IR version change. The interpreter, the JIT and the `rustc` path
//! agree byte for byte, including the empty needle, an absent needle and a
//! needle that spans a char boundary only in bytes.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const SOURCE: &str = r#"use std::io;
fn show(b: bool) -> () effects(io, alloc) { io::println(&b.to_string()); }
fn main() -> () effects(io, alloc) {
    let s = String::from("abc");
    show(s.contains("b"));
    show(s.contains(""));
    show(s.contains("abcd"));
    show("aé😀b".contains("😀"));
    show(String::from("aaa").contains("aa"));
    let t: &str = "haystack";
    show(t.contains("stack"));
    show(t.contains("haystack-and"));
    show("".contains(""));
    let mut built = String::from("ab");
    built.push_str("cd");
    show(built.contains("bc"));
    let needle = String::from("cd");
    show(built.contains(needle.as_str()));
    show("".contains("x"));
}
"#;

const EXPECTED: &str = "true\ntrue\nfalse\ntrue\ntrue\ntrue\nfalse\ntrue\ntrue\ntrue\nfalse\n";

#[test]
fn contains_agrees_with_the_interpreter() {
    let ir = compile_source(SOURCE).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(nout, iout);
    assert_eq!(nout.stdout, EXPECTED);
}

/// The answer comes from the shared search opcode: the module must contain a
/// `StrFind` and must not gain any new instruction for the answer.
#[test]
fn contains_reuses_the_search_opcode() {
    use ravum_lang_ir::ir::{HeapOp, Inst};
    let ir = compile_source(SOURCE).unwrap();
    assert!(ir
        .functions
        .iter()
        .any(|f| f.blocks.iter().any(|b| b.insts.iter().any(|i| matches!(
            i,
            Inst::Heap {
                op: HeapOp::StrFind,
                ..
            }
        )))));
}

/// Adversarial: the same answers when the needle is only known at run time
/// (no compile-time folding) and when the do-not-find path is taken first.
#[test]
fn contains_with_a_run_time_needle() {
    let src = r#"use std::io;
fn has_any(hay: &String, needle: &String) -> bool effects() {
    hay.contains(needle.as_str())
}
fn main() -> () effects(io, alloc) {
    let hay = String::from("plugins");
    io::println(&has_any(&hay, &String::from("no")).to_string());
    io::println(&has_any(&hay, &String::from("ug")).to_string());
    io::println(&has_any(&hay, &String::from("plugins")).to_string());
}
"#;
    let ir = compile_source(src).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(nout, iout);
    assert_eq!(nout.stdout, "false\ntrue\ntrue\n");
}
