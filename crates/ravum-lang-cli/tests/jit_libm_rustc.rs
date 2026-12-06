//! Decision D5 (2026-12-06), MACH-5.4: the libm functions (`sin`, `cos`,
//! `tan`, `exp`, `ln`, `log10`, `pow`, `f64::powf`) lower to IR 1.21.
//! - interpreter and JIT evaluate them through one shared function, so they
//!   must agree **bit for bit**;
//! - the publication path (`rustc`) is compared with a **declared
//!   tolerance** (`ULPS`), never presented as identical;
//! - special values (NaN, ±inf, ±0, domain errors) must match exactly in
//!   class on all three engines.

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

/// Declared tolerance between the development engines and `rustc`.
const ULPS: u64 = 4;

const SOURCE: &str = r#"use std::io;
use std::math;
fn show(x: f64) -> () effects(io, alloc) {
    io::println(&x.to_string());
}
fn main() -> () effects(io, alloc) {
    // Inputs built at run time (a loop), so no engine folds them early.
    let mut x: f64 = -3.0;
    let mut i: i64 = 0;
    while i < 13 {
        show(math::sin(x));
        show(math::cos(x));
        show(math::tan(x));
        show(math::exp(x));
        show(math::ln(x + 3.5));
        show(math::log10(x + 3.5));
        show(math::pow(x, 3.0));
        show((x + 3.5).powf(0.5));
        x = x + 0.5;
        i = i + 1;
    }
    let zero: f64 = x - x;
    let nan: f64 = zero / zero;
    let inf: f64 = 1.0 / zero;
    show(math::ln(zero));
    show(math::ln(-1.0));
    show(math::log10(zero - 0.0));
    show(math::exp(inf));
    show(math::exp(zero - inf));
    show(math::sin(inf));
    show(math::cos(nan));
    show(math::pow(nan, zero));
    show(math::pow(zero, zero - 1.0));
    show((zero - 8.0).powf(1.0 / 3.0));
    show(math::sin(-zero));
}
"#;

fn ulps_apart(a: f64, b: f64) -> Option<u64> {
    if a.is_nan() || b.is_nan() {
        return (a.is_nan() && b.is_nan()).then_some(0);
    }
    if a.is_infinite() || b.is_infinite() || a == 0.0 || b == 0.0 {
        // Exact class and sign required.
        return (a.to_bits() == b.to_bits()).then_some(0);
    }
    if a.is_sign_negative() != b.is_sign_negative() {
        return None;
    }
    Some((a.to_bits() as i64 - b.to_bits() as i64).unsigned_abs())
}

#[test]
fn libm_is_bit_identical_on_ir_engines_and_within_tolerance_of_rustc() {
    let dir = std::env::temp_dir().join(format!("rv-jit-libm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"jitlibm\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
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
    // Bit for bit between the two IR engines (same printed shortest form).
    assert_eq!(interpreter_output, native_output);

    let ours: Vec<&str> = native_output.stdout.lines().collect();
    let theirs: Vec<&str> = reference.lines().collect();
    assert_eq!(ours.len(), 13 * 8 + 11);
    assert_eq!(ours.len(), theirs.len());
    let mut worst = 0;
    for (k, (a, b)) in ours.iter().zip(&theirs).enumerate() {
        let (x, y): (f64, f64) = (a.parse().unwrap(), b.parse().unwrap());
        let d = ulps_apart(x, y)
            .unwrap_or_else(|| panic!("line {k}: `{a}` vs rustc `{b}`: different class/sign"));
        assert!(
            d <= ULPS,
            "line {k}: `{a}` vs rustc `{b}`: {d} ulps > {ULPS}"
        );
        worst = worst.max(d);
    }
    eprintln!("[libm] worst distance to rustc: {worst} ulp(s), tolerance {ULPS}");
    // Special values: exact on all three.
    let tail: Vec<&str> = ours[13 * 8..].to_vec();
    assert_eq!(
        tail,
        ["-inf", "NaN", "-inf", "inf", "0", "NaN", "NaN", "1", "inf", "NaN", "-0"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn libm_on_a_non_float_is_refused_and_a_forged_module_never_runs() {
    // Checker: no implicit `i64 -> f64`.
    assert!(
        compile_source("use std::math;\nfn main() -> f64 { let n: i64 = 2; math::sin(n) }\n")
            .is_err()
    );
    // Forged IR: `Sin` on an integer local is refused by validation.
    let ir = compile_source(
        "use std::math;\nfn check() -> f64 effects() {\n    let x: f64 = 2.0;\n    return math::sin(x);\n}\n",
    )
    .unwrap();
    let json = ir.to_json().replace("\"F64\"", "\"I64\"");
    let forged = ravum_lang_ir::ir::Module::from_json(&json);
    assert!(forged.is_err() || forged.unwrap().validate().is_err());
}

#[test]
fn an_unknown_libm_code_is_nan_never_another_function() {
    assert!(ravum_lang_ir::ir::libm_eval(99, 1.0, 1.0).is_nan());
    assert!(ravum_lang_ir::ir::libm_eval(-1, 0.0, 0.0).is_nan());
}
