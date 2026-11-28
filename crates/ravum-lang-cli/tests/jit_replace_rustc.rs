//! IR v1.11 positive oracle: `replace` prints the same bytes through
//! `ravum-lang run` (rustc), the IR interpreter and Cranelift.

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const SOURCE: &str = r#"use std::io;
fn show(s: &String) -> () effects(io) { io::println(s.as_str()); }
fn main() -> () effects(io, alloc) {
    let s = String::from("aaa");
    show(&s.replace("aa", "b"));
    show(&s.replace("", "-"));
    show(&String::from("").replace("", "x"));
    show(&String::from("aé😀b").replace("😀", "<>"));
    show(&String::from("abab").replace("ab", "x"));
    show(&String::from("abc").replace("z", "q"));
    let text: &str = "str-str";
    show(&text.replace("str", "s"));
    show(&"é".replace("", "😀"));
}
"#;

#[test]
fn replace_output_is_byte_identical_on_rustc_interpreter_and_jit() {
    let dir = std::env::temp_dir().join(format!("rv-jit-replace-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"jitreplace\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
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
    assert_eq!(reference.lines().count(), 8, "{reference}");
    let _ = std::fs::remove_dir_all(&dir);
}
