//! UI-D29 / STD-8.1: `assert` prints the same Ravum coordinates through the
//! publication path, the interpreter and the JIT.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};
use std::process::Command;

/// UI-D29 / STD-8.1: `assert` prints the same Ravum coordinates through the
/// publication path, the interpreter and the JIT.
const ASSERT_FAIL: &str = "fn main() effects(panic) {\n    assert(1 == 2);\n}\n";

#[test]
fn a_failing_assert_prints_the_same_point_on_rustc_interpreter_and_jit() {
    let dir = std::env::temp_dir().join(format!("rv-jit-assert-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"jitassert\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), ASSERT_FAIL).unwrap();
    let reference = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(&dir)
        .output()
        .unwrap();
    assert_eq!(reference.status.code(), Some(1));
    let reference_stderr = String::from_utf8_lossy(&reference.stderr).to_string();
    let point = "panic: assertion failed: src/main.rv:2:5";
    assert!(reference_stderr.contains(point), "{reference_stderr}");

    let ir = compile_source(ASSERT_FAIL).unwrap();
    let (interpreted, _) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, _) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), interpreted.render());
    // The IR names its single input `src/lib.rv`; the coordinates and the
    // text are otherwise identical to the publication's.
    let ir_point = point.replace("src/main.rv", "src/lib.rv");
    assert!(
        interpreted.render().contains(&ir_point),
        "{}",
        interpreted.render()
    );
    std::fs::remove_dir_all(dir).unwrap();
}
