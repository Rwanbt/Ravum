use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_ir::{compile_source, ir::Term};
use ravum_lang_jit::{compile, DEFAULT_FUEL};
use std::process::Command;

#[test]
fn fixed_array_bounds_agree_across_backends() {
    let dir = std::env::temp_dir().join(format!("rv-array-bounds-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"arraybounds\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    for (index, panics) in [(2u64, false), (3, true), (u64::MAX, true)] {
        let src = format!(
            r#"use std::io;
fn read(a: [i32; 3], i: usize) -> i32 {{ a[i] }}
fn main() -> () effects(io, alloc) {{
    io::println("before");
    let x = read([10, 20, 30], {index});
    io::println(&x.to_string());
}}
"#
        );
        std::fs::write(dir.join("src/main.rv"), &src).unwrap();
        let reference = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
            .arg("run")
            .arg(&dir)
            .output()
            .unwrap();
        assert_eq!(reference.status.code(), Some(i32::from(panics)));
        let ir = compile_source(&src).unwrap();
        assert!(ir
            .functions
            .iter()
            .flat_map(|f| &f.blocks)
            .any(|b| matches!(b.term, Term::TrapBounds { .. })));
        let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
        let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
        assert_eq!(iout, nout);
        assert_eq!(iout.stdout.as_bytes(), reference.stdout);
        assert_eq!(interpreted.render(), native.render());
        if panics {
            let expected =
                format!("panic: index out of bounds: the len is 3 but the index is {index}");
            assert_eq!(native.render(), expected);
            let stderr = String::from_utf8(reference.stderr).unwrap();
            assert!(stderr.lines().any(|line| line == expected), "{stderr}");
            assert_eq!(reference.stdout, b"before\n");
        } else {
            assert_eq!(native.render(), "value () ()");
            assert_eq!(reference.stdout, b"before\n30\n");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
