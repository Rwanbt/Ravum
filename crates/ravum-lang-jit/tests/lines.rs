//! STD-9.8 `String::lines` / `str::lines` in the IR: split on `\n`, drop a
//! trailing `\r` from each line, drop a final empty line. Built from the
//! existing text ops and a vector walk, so no new instruction and no IR
//! version change. The interpreter and the JIT agree byte for byte with the
//! `rustc` path, on the empty text, the lone newline, CRLF and Unicode.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const SOURCE: &str = r#"use std::io;
fn show(v: &Vec<String>) -> () effects(io, alloc) {
    io::println(&v.len().to_string());
    for s in v {
        io::println(s.as_str());
    }
}
fn main() -> () effects(io, alloc) {
    show(&String::from("a\nb").lines());
    show(&String::from("a\nb\n").lines());
    show(&String::from("").lines());
    show(&String::from("\n").lines());
    show(&String::from("a\r\nb\r\n").lines());
    show(&String::from("a\n\nb\n").lines());
    show(&"é😀\nx".lines());
}
"#;

/// The bytes the `rustc` path prints for the same program (recorded from
/// `ravum-lang run`), verbatim.
const EXPECTED: &str = "2\na\nb\n2\na\nb\n0\n1\n\n2\na\nb\n3\na\n\nb\n2\né😀\nx\n";

#[test]
fn lines_agrees_with_the_interpreter() {
    let ir = compile_source(SOURCE).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(nout, iout);
    assert_eq!(nout.stdout, EXPECTED, "render: {}", native.render());
}

/// The lines really are fresh text objects in a vector: reading one after the
/// vector is dropped cannot resurrect bytes, and mutating a line does not
/// touch the source text.
#[test]
fn lines_are_owned_copies() {
    let src = r#"use std::io;
fn main() -> () effects(io, alloc) {
    let text = String::from("one\ntwo");
    let mut parts = text.lines();
    parts.push(String::from("three"));
    io::println(&parts.len().to_string());
    io::println(parts[1].as_str());
    io::println(&text.as_str().len().to_string());
}
"#;
    let ir = compile_source(src).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(nout, iout);
    assert_eq!(nout.stdout, "3\ntwo\n7\n");
}

/// Adversarial: a text made only of newlines, a `\r` that is not part of a
/// `\r\n`, and a trailing `\r` with no newline. `\r` alone is not a line
/// break, and a line keeps an inner `\r`.
#[test]
fn lines_only_breaks_on_newline() {
    let src = r#"use std::io;
fn show(v: &Vec<String>) -> () effects(io, alloc) {
    io::println(&v.len().to_string());
    for s in v {
        io::println(s.as_str());
    }
}
fn main() -> () effects(io, alloc) {
    show(&String::from("\n\n").lines());
    show(&String::from("a\rb").lines());
    show(&String::from("crlf\r").lines());
}
"#;
    let ir = compile_source(src).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(nout, iout);
    assert_eq!(nout.stdout, "2\n\n\n1\na\rb\n1\ncrlf\r\n");
}
