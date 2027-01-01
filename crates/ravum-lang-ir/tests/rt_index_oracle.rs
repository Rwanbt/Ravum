//! RFC-RT-TRAPS-1 oracle: a program profile `rt` accepts does not panic.
//!
//! Exhaustive over small shapes: every way the generator knows to rebind or
//! change the loop variable or the indexed slice, inside every wrapper.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run, RunOutcome, DEFAULT_STEPS};
use ravum_lang_sema::syntax::{parser, source::SourceMap, LANGUAGE_EDITION};
use ravum_lang_sema::{check, CheckOptions, Profile};

fn accepted_by_rt(source: &str) -> bool {
    let mut sources = SourceMap::new();
    let file = sources.add("main.rv", source);
    let parsed = parser::parse_file(file, source);
    assert!(parsed.diags.is_empty(), "parse: {source}");
    let options = CheckOptions {
        profile: Profile::Rt,
        edition: LANGUAGE_EDITION.to_string(),
    };
    !check(&parsed.program, &sources, &options)
        .diags
        .has_errors()
}

/// `X` is where the access goes.
const WRAPPERS: &[&str] = &[
    "X",
    "{ X }",
    "if true { X }",
    "if false { } else { X }",
    "match n { _ => { X } }",
    "match n { i => { X } }",
    "match n { a => { X } }",
    "match o { Some(i) => { X }, None => {} }",
    "match o { Some(k) => { X }, None => {} }",
    "match &n { i => { X } }",
    "let i: usize = 9; X",
    "let a = short; X",
    "for i in 9..10usize { X }",
    "for k in 0..2usize { X }",
    "while once { X once = false; }",
    "i = 9; X",
    "i += 9; X",
    "bump(&mut i); X",
    "match 1 { _ => { bump(&mut i); } } X",
    "a = short; X",
    "X bump(&mut i);",
];

const ACCESS: &str = "s = s.wrapping_add(a[i]);";

#[test]
fn a_program_accepted_by_rt_does_not_panic() {
    let loops = [
        ("for i in 0..4usize", "[1, 2, 3, 4]", "[1]"),
        ("for mut i in 0..4usize", "[1, 2, 3, 4]", "[1]"),
        ("for i in 0..a.len()", "&[1, 2, 3, 4]", "&[1]"),
        ("for mut i in 0..a.len()", "&[1, 2, 3, 4]", "&[1]"),
    ];
    let (mut accepted, mut panicked) = (0, 0);
    for (header, long, short) in loops {
        for outer in WRAPPERS {
            for inner in WRAPPERS {
                let body = outer.replace('X', &inner.replace('X', ACCESS));
                let source = format!(
                    "fn bump(x: &mut usize) {{ *x = 9; }}\n\
                     fn check() -> i32 {{\n\
                     let mut a = {long}; let short = {short};\n\
                     let n: usize = 9; let o: Option<usize> = Some(9);\n\
                     let mut once = true; let mut s: i32 = 0;\n\
                     {header} {{ {body} }}\n\
                     s }}\n\
                     fn main() {{ drop(check()); }}\n"
                );
                // Ill-typed combinations are not programs.
                let Ok(module) = compile_source(&source) else {
                    continue;
                };
                let outcome = run(&module, "check", DEFAULT_STEPS);
                let rt = accepted_by_rt(&source);
                if matches!(outcome, RunOutcome::Panic(_)) {
                    panicked += 1;
                    assert!(!rt, "rt accepts a program that panics:\n{source}");
                }
                accepted += usize::from(rt);
            }
        }
    }
    assert!(accepted >= 40, "only {accepted} programs accepted");
    assert!(panicked >= 100, "only {panicked} programs panicked");
}
