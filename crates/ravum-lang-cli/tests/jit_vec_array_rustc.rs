use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};
use std::process::Command;

#[test]
fn vec_arrays_of_structs_agree_across_backends() {
    let dir = std::env::temp_dir().join(format!("rv-vec-arrays-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"vecarrays\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    for (index, panics) in [(1u64, false), (2, true), (u64::MAX, true)] {
        let src = format!(
            r#"use std::io;
struct Cell {{ left: i64, right: i64 }}
fn update(cells: &mut Vec<[Cell; 2]>, i: usize) {{
    cells[0][i].right = 42;
}}
fn main() -> () effects(io, alloc) {{
    let mut cells: Vec<[Cell; 2]> = Vec::new();
    cells.push([Cell {{ left: 7, right: 9 }}, Cell {{ left: 11, right: 13 }}]);
    io::println("before");
    update(&mut cells, {index});
    io::println(&cells[0][0].right.to_string());
    io::println(&cells[0][1].left.to_string());
    io::println(&cells[0][1].right.to_string());
}}
"#
        );
        std::fs::write(dir.join("src/main.rv"), &src).unwrap();
        let reference = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
            .arg("run")
            .arg(&dir)
            .output()
            .unwrap();
        let stderr = String::from_utf8(reference.stderr).unwrap();
        assert_eq!(reference.status.code(), Some(i32::from(panics)), "{stderr}");
        let ir = compile_source(&src).unwrap();
        let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
        let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
        assert_eq!(iout, nout);
        assert_eq!(iout.stdout.as_bytes(), reference.stdout);
        assert_eq!(interpreted.render(), native.render());
        if panics {
            let expected =
                format!("panic: index out of bounds: the len is 2 but the index is {index}");
            assert_eq!(native.render(), expected);
            assert!(stderr.lines().any(|line| line == expected), "{stderr}");
            assert_eq!(reference.stdout, b"before\n");
        } else {
            assert_eq!(native.render(), "value () ()");
            assert_eq!(reference.stdout, b"before\n9\n11\n42\n");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
