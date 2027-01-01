//! EXPR-4.1 / EXPR-10.4 parity: non-finite values, saturating casts, rounding
//! and `%` print the same bytes through `ravum-lang run` (rustc, debug and
//! release), the IR interpreter and Cranelift. The values come from a function
//! call, so no engine can answer from a literal alone.

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const SOURCE: &str = r#"use std::io;
fn div(a: f64, b: f64) -> f64 effects() {
    return a / b;
}
fn div32(a: f32, b: f32) -> f32 effects() {
    return a / b;
}
fn casts(x: f64) -> () effects(io, alloc) {
    io::println(&x.to_string());
    io::println(&(x as i8).to_string());
    io::println(&(x as u8).to_string());
    io::println(&(x as i32).to_string());
    io::println(&(x as u32).to_string());
    io::println(&(x as i64).to_string());
    io::println(&(x as u64).to_string());
    io::println(&(x as f32).to_string());
}
fn main() -> () effects(io, alloc) {
    let zero: f64 = 0.0;
    casts(div(zero, zero));
    casts(div(1.0, zero));
    casts(div(-1.0, zero));
    casts(div(300.9, 1.0));
    casts(div(-300.9, 1.0));
    casts(div(-0.0, 1.0));
    casts(div(1e300, 1.0));
    io::println(&div(1.0, 3.0).to_string());
    io::println(&(div(1.0, 10.0) + div(2.0, 10.0)).to_string());
    io::println(&div(1e21, 1.0).to_string());
    io::println(&div(1.0, 1e7).to_string());
    io::println(&(div(5.5, 1.0) % div(-2.0, 1.0)).to_string());
    io::println(&(div(-5.5, 1.0) % div(2.0, 1.0)).to_string());
    io::println(&(div(1.0, 1.0) % zero).to_string());
    io::println(&div32(1.0, 3.0).to_string());
    io::println(&(div32(16777216.0, 1.0) + div32(1.0, 1.0)).to_string());
    let big: i64 = 9007199254740993;
    io::println(&(big as f64).to_string());
    let top: u64 = 18446744073709551615;
    io::println(&(top as f64).to_string());
    io::println(&(top as f32).to_string());
}
"#;

#[test]
fn float_edges_are_byte_identical_on_three_engines() {
    let dir = std::env::temp_dir().join(format!("rv-float-edges-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"floatedges\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), SOURCE).unwrap();
    let publication = |release: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ravum-lang"));
        if release {
            // `run` has no release switch: build, then run the published binary.
            command.arg("build").arg(&dir).arg("--release");
            assert!(command.status().unwrap().success());
            let name = format!("floatedges{}", std::env::consts::EXE_SUFFIX);
            command = Command::new(dir.join(".ravum/bin").join(name));
        } else {
            command.arg("run").arg(&dir);
        }
        let out = command.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let reference = publication(false);
    assert_eq!(publication(true), reference, "optimisation changes floats");
    // EXPR-10.4: `NaN as i32` is 0, the infinities saturate.
    assert!(reference.starts_with("NaN\n0\n0\n0\n0\n0\n0\nNaN\ninf\n127\n255\n2147483647\n"));

    let ir = compile_source(SOURCE).unwrap();
    let (interpreted, interpreter_output) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, native_output) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), "value () ()");
    assert_eq!(interpreted.render(), native.render());
    assert_eq!(interpreter_output.stdout, reference);
    assert_eq!(native_output.stdout, reference);
    let _ = std::fs::remove_dir_all(&dir);
}
