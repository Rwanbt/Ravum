//! `contains` and `lines` print the same bytes through `ravum-lang run`
//! (rustc), the IR interpreter and Cranelift — the three-engine oracle for
//! the text methods that reuse the existing text ops.

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const SOURCE: &str = r#"use std::io;
fn show_bool(b: bool) -> () effects(io, alloc) { io::println(&b.to_string()); }
fn show_lines(v: &Vec<String>) -> () effects(io, alloc) {
    io::println(&v.len().to_string());
    for s in v {
        io::println(s.as_str());
    }
}
fn main() -> () effects(io, alloc) {
    let s = String::from("abc");
    show_bool(s.contains("b"));
    show_bool(s.contains(""));
    show_bool(s.contains("abcd"));
    show_bool("aé😀b".contains("😀"));
    show_bool(String::from("aaa").contains("aa"));
    let t: &str = "haystack";
    show_bool(t.contains("stack"));
    show_bool(t.contains("haystack-and"));
    show_bool("".contains(""));
    show_lines(&String::from("a\nb").lines());
    show_lines(&String::from("a\nb\n").lines());
    show_lines(&String::from("").lines());
    show_lines(&String::from("\n").lines());
    show_lines(&String::from("a\r\nb\r\n").lines());
    show_lines(&String::from("a\n\nb\n").lines());
    show_lines(&"é😀\nx".lines());
}
"#;

#[test]
fn contains_and_lines_are_byte_identical_on_rustc_interpreter_and_jit() {
    let dir = std::env::temp_dir().join(format!("rv-jit-text-methods-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"jittmethods\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), SOURCE).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(&dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "rustc path failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let reference = String::from_utf8(out.stdout).unwrap();

    let ir = compile_source(SOURCE).unwrap();
    let (interpreted, interpreter_output) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, native_output) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), "value () ()");
    assert_eq!(interpreted.render(), native.render());
    assert_eq!(interpreter_output, native_output);
    assert_eq!(native_output.stdout, reference);
    // 8 booleans, then each line vector (its count plus its lines): 3, 3, 1,
    // 2, 3, 4, 3 for the seven texts.
    assert_eq!(
        reference.lines().count(),
        8 + 3 + 3 + 1 + 2 + 3 + 4 + 3,
        "{reference}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
