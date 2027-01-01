use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};
use std::process::Command;

const SOURCE: &str = r#"use std::io;
fn classify(s: &str) -> i32 {
    match s {
        "" => 0,
        "é" => 1,
        "é😀" => 2,
        _ => 3,
    }
}
fn main() -> () effects(io, alloc) {
    io::println(&classify("").to_string());
    let owned = String::from("é");
    io::println(&classify(owned.as_str()).to_string());
    io::println(&classify("é😀").to_string());
    io::println(&classify("é").to_string());
    io::println(&classify("é😀!").to_string());
}
"#;

#[test]
fn text_patterns_match_the_rustc_path() {
    let dir = std::env::temp_dir().join(format!("rv-text-patterns-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"textpatterns\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), SOURCE).unwrap();
    let reference = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(&dir)
        .output()
        .unwrap();
    assert!(
        reference.status.success(),
        "{}",
        String::from_utf8_lossy(&reference.stderr)
    );
    assert_eq!(reference.stdout, b"0\n1\n2\n3\n3\n");
    let ir = compile_source(SOURCE).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(interpreted.render(), "value () ()");
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(iout, nout);
    assert_eq!(nout.stdout.as_bytes(), reference.stdout);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn real_time_engine_rejects_a_text_pattern() {
    let ir = compile_source(
        r#"fn process_sample(x: f32) -> f32 {
            match "a" { "a" => x, _ => 0.0 }
        }"#,
    )
    .unwrap();
    match ravum_lang_jit::hot::HotEngine::start(&ir, "process_sample") {
        Err(ravum_lang_jit::hot::Refusal::Invalid(detail)) => {
            assert!(detail.contains("INV-05"), "{detail}");
        }
        _ => panic!("text patterns touch the heap and must be refused in real time"),
    }
}

#[test]
fn non_exhaustive_text_patterns_are_rejected() {
    assert!(compile_source("fn classify(s: &str) -> i32 { match s { \"a\" => 1 } }").is_err());
}
