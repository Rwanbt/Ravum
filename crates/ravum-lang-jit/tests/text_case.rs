//! STD-9.6 `String::to_lowercase` / `to_uppercase` (and the `str::` forms):
//! the simple Unicode case mappings, a fresh owned copy each time (STD-9.1).
//! Interpreter and JIT agree byte for byte with the `rustc` path, including
//! the mappings that change the byte length or the char count (`ß` → `SS`,
//! `µ` → `Μ`, `İ` → `i` + combining dot, Greek final sigma).

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const SOURCE: &str = r#"use std::io;
fn show(s: &str) -> () effects(io) { io::println(s); }
fn main() -> () effects(io, alloc) {
    let s = String::from("Straße");
    show(&s.to_uppercase());
    show(&s.to_lowercase());
    show(&String::from("İSTANBUL").to_lowercase());
    show(&String::from("ΣΟΦΟΣ").to_lowercase());
    show(&"ΑΣ".to_uppercase());
    show(&String::from("µ").to_uppercase());
    show(&"".to_uppercase());
    show(&"é😀".to_uppercase());
}
"#;

/// Bytes recorded verbatim from `ravum-lang run` on the same program.
const EXPECTED: &str = "STRASSE\nstraße\ni̇stanbul\nσοφος\nΑΣ\nΜ\n\nÉ😀\n";

#[test]
fn case_mapping_agrees_with_the_interpreter() {
    let ir = compile_source(SOURCE).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(nout, iout);
    assert_eq!(nout.stdout, EXPECTED);
}

/// STD-9.1: the receiver is unchanged and the result is a fresh string, so
/// mapping twice does not accumulate and the source text is still lowercase.
#[test]
fn mapping_returns_a_fresh_string_and_leaves_the_receiver() {
    let src = r#"use std::io;
fn show(s: &str) -> () effects(io) { io::println(s); }
fn main() -> () effects(io, alloc) {
    let mut s = String::from("AbC");
    let upper = s.to_uppercase();
    let again = upper.to_uppercase();
    show(&again);
    show(&s);
    s.push('!');
    show(&s);
    show(&upper);
}
"#;
    let ir = compile_source(src).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(nout, iout);
    assert_eq!(nout.stdout, "ABC\nAbC\nAbC!\nABC\n");
}
