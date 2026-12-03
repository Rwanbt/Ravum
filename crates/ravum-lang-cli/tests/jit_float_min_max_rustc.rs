//! STD-6.5 parity: `f64::min`/`max` (method form) and `math::min`/`max`
//! (free form) print the same bytes through `ravum-lang run` (rustc), the IR
//! interpreter and Cranelift, including the signed-zero tie and NaN. The
//! expected text is pinned: agreement alone is not enough, since the rustc
//! path used to answer the `±0` tie wrongly for the method form.

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const SOURCE: &str = r#"use std::io;
use std::math;
fn show(x: f64) -> () effects(io, alloc) {
    // The sign of a zero is visible through the sign of its reciprocal.
    io::println(&x.to_string());
    io::println(&(1.0 / x).to_string());
}
fn noisy(tag: i64, x: f64) -> f64 effects(io, alloc) {
    io::println(&tag.to_string());
    x
}
fn main() -> () effects(io, alloc) {
    let pz: f64 = 0.0;
    let nz: f64 = -0.0;
    let nan: f64 = 0.0 / 0.0;
    show(pz.min(nz));
    show(nz.min(pz));
    show(pz.max(nz));
    show(nz.max(pz));
    show(math::min(pz, nz));
    show(math::max(nz, pz));
    show(nan.min(2.5));
    show((2.5f64).max(nan));
    show((1.5f64).min(-3.0));
    show((1.5f64).max(-3.0));
    // Receiver before argument.
    show(noisy(1, 4.0).min(noisy(2, 7.0)));
}
"#;

const EXPECTED: &str = "-0\n-inf\n-0\n-inf\n0\ninf\n0\ninf\n-0\n-inf\n0\ninf\n\
2.5\n0.4\n2.5\n0.4\n-3\n-0.3333333333333333\n1.5\n0.6666666666666666\n\
1\n2\n4\n0.25\n";

#[test]
fn min_max_are_byte_identical_and_std_6_5_exact_on_three_engines() {
    let dir = std::env::temp_dir().join(format!("rv-jit-min-max-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"jitminmax\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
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
    assert_eq!(reference, EXPECTED, "rustc path deviates from STD-6.5");

    let ir = compile_source(SOURCE).unwrap();
    let (interpreted, interpreter_output) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, native_output) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), "value () ()");
    assert_eq!(interpreted.render(), native.render());
    assert_eq!(interpreter_output, native_output);
    assert_eq!(native_output.stdout, EXPECTED);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn min_with_a_non_float_argument_is_refused_before_any_engine() {
    // Negative: no implicit conversion `i64 -> f64` for the argument.
    let source = "fn main() -> f64 { let a: f64 = 1.0; let b: i64 = 2; a.min(b) }\n";
    assert!(compile_source(source).is_err());
}
