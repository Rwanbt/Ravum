//! OWN-6.9 with D13: a borrow of static text in a `Vec` element, in an enum
//! payload and through a borrow of a borrow. A `&str` is one handle word in
//! the IR, so those places store the word itself — never an address of it.
//! The interpreter and the JIT agree byte for byte; an out-of-range index
//! still traps; no instruction in the module loads through a handle.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const SOURCE: &str = r#"use std::io;
enum T { A(&str), B }
fn name(t: &T) -> &str effects() {
    match t {
        T::A(x) => *x,
        T::B => "b",
    }
}
fn first(v: &Vec<&str>) -> &str effects() {
    for x in v {
        return *x;
    }
    return "none";
}
fn at(v: &Vec<&str>, i: usize) -> &str effects() {
    return v[i];
}
fn main() -> () effects(io, alloc) {
    let t = T::A("a");
    io::println(name(&t));
    io::println(name(&T::B));
    let mut v: Vec<&str> = Vec::new();
    v.push("x");
    v.push("y");
    io::println(first(&v));
    io::println(at(&v, 1));
    let s: &str = "lit";
    let k: &str = match &s { y => *y };
    io::println(k);
    let mut m: &str = "mut";
    let w = match &mut m { z => *z };
    io::println(w);
    let empty: Vec<&str> = Vec::new();
    io::println(first(&empty));
    let owned = String::from("borrowed");
    let mut refs: Vec<&String> = Vec::new();
    refs.push(&owned);
    io::println(refs[0].as_str());
}
"#;

const EXPECTED: &str = "a\nb\nx\ny\nlit\nmut\nnone\nborrowed\n";

#[test]
fn static_text_borrows_agree_with_the_interpreter() {
    let ir = compile_source(SOURCE).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(nout, iout);
    assert_eq!(nout.stdout, EXPECTED);
}

/// A handle word is never an address: no `Load`/`Store` may read or write
/// *through* a local that holds an object, or the module would read the text
/// pointer as memory (this is what `Module::validate` rejects).
#[test]
fn no_instruction_addresses_a_handle() {
    use ravum_lang_ir::ir::Inst;
    let ir = compile_source(SOURCE).unwrap();
    for f in &ir.functions {
        for b in &f.blocks {
            for i in &b.insts {
                let addr = match i {
                    Inst::Load { addr, .. } | Inst::Store { addr, .. } => *addr,
                    _ => continue,
                };
                assert_ne!(
                    f.locals[addr as usize],
                    ravum_lang_ir::ir::Ty::Obj,
                    "{}: a handle is used as an address in {i:?}",
                    f.name
                );
            }
        }
    }
    // The elements really are the handles of the text, pushed as words.
    assert!(ir
        .functions
        .iter()
        .any(|f| f.blocks.iter().any(|b| b.insts.iter().any(|i| matches!(
            i,
            Inst::Heap {
                op: ravum_lang_ir::ir::HeapOp::VecPush,
                b: Some(src),
                ..
            } if f.locals[*src as usize] == ravum_lang_ir::ir::Ty::Obj
        )))));
}

/// Adversarial: an out-of-range index into a `Vec<&str>` traps (EXPR-7.6) in
/// both engines; it must never return a stray handle.
#[test]
fn out_of_range_index_traps() {
    let src = r#"use std::io;
fn main() -> () effects(io, alloc) {
    let mut v: Vec<&str> = Vec::new();
    v.push("only");
    io::println(v[3]);
}
"#;
    let ir = compile_source(src).unwrap();
    let (interpreted, _) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, _) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    for r in [interpreted.render(), native.render()] {
        assert!(
            r.contains("index out of bounds"),
            "a stray handle instead of a trap: {r}"
        );
    }
    assert_eq!(native.render(), interpreted.render());
}
