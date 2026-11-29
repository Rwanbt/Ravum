use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};
use std::process::Command;

const SOURCE: &str = r#"use std::io;
use std::ui;
fn main() -> () effects(io, ui, alloc) {
    let root = ui::node(1);
    ui::emit_begin(root);
    ui::emit_dir(root, 1);
    ui::emit_len(root, 0, 1, 240.0);
    ui::emit_style(root, 0, 8.0);
    ui::emit_style(root, 4, 1.0);
    let label = String::from("é");
    ui::emit_text(root, label.as_str());
    let child = ui::node(2);
    ui::emit_begin(child);
    ui::emit_text(child, "猫");
    ui::emit_end(child);
    ui::emit_end(root);
    io::print(&ui::snapshot());
}
"#;

#[test]
fn ui_snapshot_is_byte_identical_on_rustc_interpreter_and_jit() {
    let dir = std::env::temp_dir().join(format!("rv-jit-ui-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"jitui\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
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
    let ir = compile_source(SOURCE).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(interpreted.render(), "value () ()");
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(iout, nout);
    assert_eq!(nout.stdout.as_bytes(), reference.stdout);
    assert_eq!(iout.ui, nout.ui);
    std::fs::remove_dir_all(dir).unwrap();
}
