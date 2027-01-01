//! TYP-13.1: one source function, distinct array lengths and a Vec view.
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};
use std::process::Command;

const MIXED: &str = r#"use std::io;
fn last(xs: &[i64]) -> i64 {
    if xs.is_empty() { return 0; }
    return xs[xs.len() - 1];
}
fn relay(xs: &[i64]) -> i64 { return last(xs); }
fn main() {
    let a: [i64; 2] = [1, 2];
    let b: [i64; 3] = [3, 4, 5];
    let mut v: Vec<i64> = Vec::new();
    v.push(9);
    io::println(&relay(&a).to_string());
    io::println(&relay(&b).to_string());
    io::println(&relay(v.as_slice()).to_string());
}
"#;

#[test]
fn forwarded_views_match_publication() {
    let dir = std::env::temp_dir().join(format!("rv-slices-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let src = dir.join("main.rv");
    std::fs::write(&src, MIXED).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(&src)
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.stdout, b"2\n5\n9\n");
    let ir = ravum_lang_ir::compile_source(MIXED).unwrap();
    let (a, text) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (b, native) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(text.stdout.as_bytes(), out.stdout);
    assert_eq!(text, native);
    assert_eq!(a.render(), b.render());
}

#[test]
fn first_invalid_index_traps_before_load() {
    let src = "fn read(xs: &[i64]) -> i64 { return xs[xs.len()]; }
               fn check() -> i64 { let a: [i64; 2] = [1,2]; return read(&a); }";
    let ir = ravum_lang_ir::compile_source(src).unwrap();
    let (a, _) = run_with_output(&ir, "check", DEFAULT_STEPS);
    let (b, _) = compile(&ir).unwrap().run_with_output("check", DEFAULT_FUEL);
    assert_eq!(
        a.render(),
        "panic: index out of bounds: the len is 2 but the index is 2"
    );
    assert_eq!(a.render(), b.render());
}
