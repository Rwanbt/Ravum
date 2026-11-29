use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};
use std::process::Command;

// The outer spaces include U+3000 IDEOGRAPHIC SPACE and U+00A0 NO-BREAK SPACE.
const SOURCE: &str = r#"use std::io;
fn main() -> () effects(alloc, io) {
    let original = String::from("　é 猫 ");
    let mut trimmed = original.trim();
    io::println(&trimmed);
    trimmed.push_str("!");
    io::println(&trimmed);
    io::println(&original);
    io::println(&original.as_str().trim());
    io::println(&"　 ".trim());
    io::println(&"".trim());
    let clean = String::from("猫");
    let mut copy = clean.trim();
    copy.push_str("!");
    io::println(&clean);
    io::println(&copy);
}
"#;

#[test]
fn trim_matches_rustc_ir_and_jit_without_mutating_the_receiver() {
    let dir = std::env::temp_dir().join(format!("rv-jit-trim-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"jittrim\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), SOURCE).unwrap();
    let reference = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(&dir)
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert!(
        reference.status.success(),
        "{}",
        String::from_utf8_lossy(&reference.stderr)
    );
    assert_eq!(
        reference.stdout,
        "é 猫\né 猫!\n　é 猫 \né 猫\n\n\n猫\n猫!\n".as_bytes()
    );

    // Round-trip the versioned IR before running it through both consumers.
    let lowered = compile_source(SOURCE).unwrap();
    let ir = ravum_lang_ir::Module::from_json(&lowered.to_json()).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(interpreted.render(), "value () ()");
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(iout, nout);
    assert_eq!(nout.stdout.as_bytes(), reference.stdout);
    assert!(nout.stderr.is_empty());
}
