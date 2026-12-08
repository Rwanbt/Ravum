//! Decision D6 (2026-12-08), STD-6.9: `math::sum_i64(&v) -> i128` is an
//! exact sum. The publication runtime sums large vectors in parallel
//! (scoped threads); the IR sums sequentially (no thread in the IR, D1b).
//! The three engines print the same bytes, including sums beyond `i64`
//! and a vector large enough to take the parallel path.

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const SOURCE: &str = r#"use std::io;
use std::math;
fn main() -> () effects(io, alloc) {
    let empty: Vec<i64> = Vec::new();
    io::println(&math::sum_i64(&empty).to_string());
    let mut edge: Vec<i64> = Vec::new();
    edge.push(9223372036854775807);
    edge.push(9223372036854775807);
    edge.push(-9223372036854775807 - 1);
    edge.push(-1);
    edge.push(9223372036854775807);
    io::println(&math::sum_i64(&edge).to_string());
    let mut big: Vec<i64> = Vec::new();
    let mut i: i64 = 0;
    while i < 300000 {
        if i % 3 == 0 {
            big.push(9223372036854775807 - i);
        } else {
            big.push(0 - i * 7);
        }
        i = i + 1;
    }
    io::println(&big.len().to_string());
    io::println(&math::sum_i64(&big).to_string());
}
"#;

fn expected() -> String {
    let edge: i128 = 3 * i64::MAX as i128 + i64::MIN as i128 - 1;
    let big: i128 = (0..300_000i64)
        .map(|i| {
            if i % 3 == 0 {
                (i64::MAX - i) as i128
            } else {
                -(i as i128) * 7
            }
        })
        .sum();
    format!("0\n{edge}\n300000\n{big}\n")
}

#[test]
fn sum_i64_is_exact_and_byte_identical_on_three_engines() {
    let want = expected();
    let dir = std::env::temp_dir().join(format!("rv-sum-i64-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"sumi64\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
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
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        want,
        "rustc (parallel)"
    );

    let ir = compile_source(SOURCE).unwrap();
    let (i, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (j, jout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(i.render(), "value () ()");
    assert_eq!(j.render(), "value () ()");
    assert_eq!(iout.stdout, want, "interpreter");
    assert_eq!(jout.stdout, want, "JIT");
    // No thread in the IR (D1b): the lowered module is plain code.
    assert!(ir.host.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sum_i64_refuses_anything_but_a_borrowed_vec_of_i64() {
    for body in [
        "    let v: Vec<i32> = Vec::new();\n    let s = math::sum_i64(&v);",
        "    let v: Vec<i64> = Vec::new();\n    let s = math::sum_i64(v);",
        "    let s = math::sum_i64(3);",
    ] {
        let src = format!("use std::math;\nfn main() -> () effects(alloc) {{\n{body}\n}}\n");
        assert!(compile_source(&src).is_err(), "accepted: {body}");
    }
}
