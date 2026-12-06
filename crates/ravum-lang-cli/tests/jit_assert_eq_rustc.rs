//! Decision D2 (2026-12-06), STD-8.2/8.3: `assert_eq(a, b)` lowers to the IR
//! and fails with `panic: assertion failed: <file>:<line>:<col>: left = <a>,
//! right = <b>` — scalars as `to_string` (§12), text raw — byte for byte on
//! `ravum-lang run` (rustc), the interpreter and the JIT. The expected text
//! is pinned: the rustc path used `Debug` (`1.0`, `'x'`, `"a b"`) before.

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

fn program(body: &str) -> String {
    format!(
        "use std::io;\nfn main() -> () effects(io, panic, alloc) {{\n    io::println(\"start\");\n{body}\n    io::println(\"end\");\n}}\n"
    )
}

/// (statements, expected panic line or `None` when every assertion holds).
fn cases() -> Vec<(&'static str, Option<&'static str>)> {
    vec![
        (
            "    assert_eq(3, 4);",
            Some("panic: assertion failed: src/main.rv:4:5: left = 3, right = 4"),
        ),
        (
            "    let x: i64 = -9223372036854775807 - 1;\n    assert_eq(x, 0);",
            Some("panic: assertion failed: src/main.rv:5:5: left = -9223372036854775808, right = 0"),
        ),
        (
            "    assert_eq(1.0, 2.5);",
            Some("panic: assertion failed: src/main.rv:4:5: left = 1, right = 2.5"),
        ),
        (
            "    let z: f64 = 0.0;\n    assert_eq(z / z, -z);",
            Some("panic: assertion failed: src/main.rv:5:5: left = NaN, right = -0"),
        ),
        (
            "    let a: f32 = 0.1;\n    assert_eq(a, 0.2);",
            Some("panic: assertion failed: src/main.rv:5:5: left = 0.1, right = 0.2"),
        ),
        (
            "    assert_eq(true, false);",
            Some("panic: assertion failed: src/main.rv:4:5: left = true, right = false"),
        ),
        (
            "    assert_eq('x', 'é');",
            Some("panic: assertion failed: src/main.rv:4:5: left = x, right = é"),
        ),
        (
            "    let s = String::from(\"a b\");\n    assert_eq(s, \"c\\\"d😀\");",
            Some("panic: assertion failed: src/main.rv:5:5: left = a b, right = c\"d😀"),
        ),
        (
            "    let u: u8 = 255;\n    assert_eq(u, 254);",
            Some("panic: assertion failed: src/main.rv:5:5: left = 255, right = 254"),
        ),
        // Every assertion holds: no panic, both prints run; ±0 are equal,
        // text of different Rust types compares by contents.
        (
            "    assert_eq(7, 7);\n    let z: f64 = 0.0;\n    assert_eq(z, -z);\n    let s = String::from(\"ab\");\n    assert_eq(s, \"ab\");\n    assert_eq('é', 'é');",
            None,
        ),
    ]
}

#[test]
fn assert_eq_is_byte_identical_and_std_8_3_exact_on_three_engines() {
    for (k, (body, want)) in cases().into_iter().enumerate() {
        let src = program(body);
        let dir = std::env::temp_dir().join(format!("rv-assert-eq-{}-{k}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("ravum.toml"),
            "[package]\nname = \"asserteq\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/main.rv"), &src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
            .arg("run")
            .arg(&dir)
            .output()
            .unwrap();
        let stdout = String::from_utf8(out.stdout).unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        let rustc_panic = stderr
            .lines()
            .find(|l| l.starts_with("panic:"))
            .map(str::to_string);

        // The IR names its single input `src/lib.rv` (as for `assert`,
        // `jit_assert_rustc.rs`); coordinates and text are otherwise equal.
        let ir = compile_source(&src).unwrap_or_else(|e| panic!("case {k}: not lowered: {e:?}"));
        let (interpreted, interpreter_output) = run_with_output(&ir, "main", DEFAULT_STEPS);
        let (native, native_output) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
        assert_eq!(interpreted.render(), native.render(), "case {k}");
        assert_eq!(interpreter_output.stdout, native_output.stdout, "case {k}");

        match want {
            Some(line) => {
                assert!(!out.status.success(), "case {k}: rustc run succeeded");
                assert_eq!(rustc_panic.as_deref(), Some(line), "case {k}: rustc");
                assert_eq!(stdout, "start\n", "case {k}: rustc stdout");
                assert_eq!(native_output.stdout, "start\n", "case {k}: jit stdout");
                let ir_line = line.replace("src/main.rv", "src/lib.rv");
                assert_eq!(native.render(), ir_line, "case {k}: jit");
            }
            None => {
                assert!(out.status.success(), "case {k}: {stderr}");
                assert_eq!(stdout, "start\nend\n", "case {k}");
                assert_eq!(native_output.stdout, stdout, "case {k}");
                assert_eq!(native.render(), "value () ()", "case {k}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn assert_eq_outside_std_8_2_never_reaches_an_engine() {
    // Vectors have no `==` (E-TYP-EQ), mixing text and a number is a type
    // error: refused by the checker, never lowered.
    for body in [
        "    let a: Vec<i32> = Vec::new();\n    let b: Vec<i32> = Vec::new();\n    assert_eq(a, b);",
        "    assert_eq(\"1\", 1);",
    ] {
        assert!(
            compile_source(&program(body)).is_err(),
            "accepted: {body}"
        );
    }
}
