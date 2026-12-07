//! IR 1.22 (STD-5): `process::exit(code)` ends the program on the three
//! engines. The rustc binary's exit status is the POSIX 8-bit code (STD-5.4,
//! platform-dependent); the interpreter and the JIT report the requested
//! `i32` (`exit N`) and keep exactly the output written before the call.

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

fn program(code: &str) -> String {
    format!(
        "use std::io;\nuse std::process;\nfn deep(n: i32, code: i32) -> i64 effects(io) {{\n    if n == 0 {{\n        io::println(\"bye\");\n        process::exit(code);\n    }}\n    deep(n - 1, code) + 1\n}}\nfn main() -> () effects(io, alloc) {{\n    io::println(\"start\");\n    let mut i: i32 = 0;\n    while i < 3 {{\n        io::println(&i.to_string());\n        i = i + 1;\n    }}\n    let r = deep(4, {code});\n    io::println(\"never\");\n    io::println(&r.to_string());\n}}\n"
    )
}

#[test]
fn exit_stops_all_three_engines_at_the_same_point() {
    for (code, posix) in [("3", 3), ("0", 0), ("255", 255), ("256", 0), ("-1", 255)] {
        let src = program(code);
        let dir = std::env::temp_dir().join(format!("rv-exit-{}-{}", std::process::id(), posix));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("ravum.toml"),
            "[package]\nname = \"exitprobe\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/main.rv"), &src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
            .arg("run")
            .arg(&dir)
            .output()
            .unwrap();
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert_eq!(stdout, "start\n0\n1\n2\nbye\n", "exit({code}) rustc");
        // `ravum-lang run` forwards the program's status (`child_exit_code`:
        // 1..=255 as is, anything else reported as 1). STD-5.4: the OS
        // status is platform-dependent — POSIX keeps the low 8 bits, Windows
        // the 32-bit value (so 256 and -1 fall outside 1..=255 there).
        let requested: i32 = code.parse().unwrap();
        let os_status = if cfg!(unix) { posix } else { requested };
        let expected = if os_status == 0 || (1..=255).contains(&os_status) {
            os_status
        } else {
            1
        };
        assert_eq!(out.status.code(), Some(expected), "exit({code}) status");

        let ir = compile_source(&src).unwrap();
        let (i, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
        let (j, jout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
        let want = format!("exit {}", code.parse::<i32>().unwrap());
        assert_eq!(i.render(), want, "interpreter");
        assert_eq!(j.render(), want, "JIT");
        assert_eq!(iout.stdout, stdout);
        assert_eq!(jout.stdout, stdout);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_forged_exit_with_a_wrong_code_type_is_refused() {
    let ir = compile_source(&program("3")).unwrap();
    let mut forged = ir.clone();
    // Retype every i32 local to i64: the `Exit` operand is no longer i32.
    for f in &mut forged.functions {
        for t in &mut f.locals {
            if *t == ravum_lang_ir::ir::Ty::I32 {
                *t = ravum_lang_ir::ir::Ty::I64;
            }
        }
    }
    let err = forged.validate().unwrap_err();
    assert!(
        err.contains("exit code is not i32") || err.contains("mistyped"),
        "{err}"
    );
}

#[test]
fn a_real_time_entry_never_reaches_exit() {
    let src = "use std::process;\nfn gain(x: f64) -> f64 effects(io) {\n    if x > 1.0 {\n        process::exit(9);\n    }\n    x\n}\nfn main() {}\n";
    let ir = compile_source(src).unwrap();
    let err = match ravum_lang_jit::hot::HotEngine::start(&ir, "gain") {
        Ok(_) => panic!("a real-time entry may end the process"),
        Err(e) => format!("{e:?}"),
    };
    assert!(
        err.contains("process::exit") && err.contains("INV-05"),
        "{err}"
    );
}
