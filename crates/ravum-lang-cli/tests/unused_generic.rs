//! A generic parameter no parameter or result type names
//! (`fn g<T>() -> i64`, TYP-11): it builds, and the publication, the
//! interpreter and the JIT agree.

use std::path::{Path, PathBuf};
use std::process::Command;

use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_sema::loader::load_package;
use ravum_lang_sema::syntax::{Severity, LANGUAGE_EDITION};
use ravum_lang_sema::{check, CheckOptions, Profile};

fn source(name: &str, text: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "ravum-unused-generic-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), text).unwrap();
    dir
}

fn lower(root: &Path) -> Result<ravum_lang_ir::ir::Module, String> {
    let package = load_package(root);
    let program = package.program.as_ref().expect("loads");
    let options = CheckOptions {
        profile: Profile::Core,
        edition: LANGUAGE_EDITION.to_string(),
    };
    let result = check(program, &package.sources, &options);
    assert!(
        !result.diags.iter().any(|d| d.severity == Severity::Error),
        "{:?}",
        result.diags
    );
    ravum_lang_ir::lower_checked(&result.checked.unwrap()).map_err(|e| format!("{e:?}"))
}

/// Outcome and standard output of the interpreter and of the JIT, on a thread
/// with the stack the CLI gives a run.
fn in_process(root: &Path) -> [(String, String); 2] {
    let ir = lower(root).expect("lowers");
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let (outcome, output) = run_with_output(&ir, "main", DEFAULT_STEPS);
            let interpreted = (outcome.render(), output.stdout);
            let (outcome, output) = ravum_lang_jit::compile(&ir)
                .expect("JIT")
                .run_with_output("main", DEFAULT_STEPS);
            [interpreted, (outcome.render(), output.stdout)]
        })
        .unwrap()
        .join()
        .unwrap()
}

fn published(root: &Path) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(["run", root.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn agree(name: &str, text: &str, expected: &str, in_ir: bool) {
    let dir = source(name, text);
    assert_eq!(published(&dir), expected);
    if in_ir {
        for (outcome, stdout) in in_process(&dir) {
            assert_eq!(stdout, expected, "{outcome}");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn free_functions_with_an_unnamed_parameter_run_alike() {
    agree(
        "free",
        r#"use std::io;

fn g<T>() -> i64 { return 1; }
fn body<T>() -> i64 {
    let v: Vec<T> = Vec::new();
    return v.len() as i64 + 2;
}
fn caller<U>(u: U) -> i64 { return body(); }
fn mixed<A, T>(a: A) -> A { return a; }
fn down<T>(n: i64) -> i64 {
    if n == 0 { return 4; }
    return down(n - 1);
}

fn main() {
    io::println(&g().to_string());
    io::println(&caller(true).to_string());
    io::println(&mixed(3).to_string());
    io::println(&down(3).to_string());
}
"#,
        "1\n2\n3\n4\n",
        true,
    );
}

/// The IR does not cover a generic `impl`: publication only.
#[test]
fn generic_impl_functions_with_an_unnamed_parameter_build() {
    agree(
        "impl",
        r#"use std::io;

struct S<T, U> { v: Vec<T>, w: Vec<U> }
impl<T, U> S<T, U> {
    fn k() -> i64 { return 5; }
    fn n(x: U) -> U { return x; }
}

fn main() {
    io::println(&S::k().to_string());
    io::println(&S::n(6).to_string());
}
"#,
        "5\n6\n",
        false,
    );
}

#[test]
fn nested_arguments_infer_used_parameters_alongside_an_unused_one() {
    agree(
        "nested",
        r#"use std::io;

fn count<T, U>(input: (Option<Result<T, i64>>, i64)) -> i64 {
    match input {
        (Some(Ok(_)), n) => n,
        _ => 0,
    }
}

fn main() {
    let value: Result<i64, i64> = Ok(7);
    let wrapped: Option<Result<i64, i64>> = Some(value);
    io::println(&count((wrapped, 42)).to_string());
}
"#,
        "42\n",
        true,
    );
}
