//! Owned values the IR lowers like the published build: methods of generic
//! `impl` blocks, and host handles inside aggregates and containers. The
//! publication, the interpreter and the JIT print the same bytes.

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host, StdHost, DEFAULT_STEPS};

/// Publication output, checked against `expected`, then both in-process
/// engines against it, on a thread with the stack the CLI gives a run.
fn agree(tag: &str, source: &str, expected: &str) {
    let dir = std::env::temp_dir().join(format!("rv-owned-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"owned\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), source).unwrap();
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
    assert_eq!(String::from_utf8(out.stdout).unwrap(), expected, "rustc");
    std::fs::remove_dir_all(&dir).unwrap();

    let ir = compile_source(source).unwrap();
    let expected = expected.to_string();
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut host = StdHost::new(vec!["owned".into()]);
            let (r, output) = run_with_host(&ir, "main", DEFAULT_STEPS, &mut host);
            assert!(
                r.render().starts_with("value"),
                "{}: {}",
                r.render(),
                output.stderr
            );
            assert_eq!(output.stdout, expected, "interpreter");
            let compiled = ravum_lang_jit::compile(&ir).unwrap();
            let mut host = StdHost::new(vec!["owned".into()]);
            let (rj, jout) =
                compiled.run_with_host("main", ravum_lang_jit::DEFAULT_FUEL, &mut host);
            assert_eq!(rj.render(), r.render(), "{}", jout.stderr);
            assert_eq!(jout.stdout, expected, "JIT");
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn generic_impl_methods_run_alike() {
    agree(
        "generic-impl",
        r#"use std::io;

struct Stack<T> { items: Vec<T> }

impl<T> Stack<T> {
    fn new() -> Stack<T> { Stack { items: Vec::new() } }
    fn put(&mut self, x: T) { self.items.push(x); }
    fn size(&self) -> i64 { self.items.len() as i64 }
    fn into_size(self) -> i64 { self.size() }
}

fn main() {
    let mut a: Stack<i64> = Stack::new();
    a.put(1);
    a.put(2);
    let mut b: Stack<String> = Stack::new();
    b.put(String::from("x"));
    io::println(&a.size().to_string());
    io::println(&b.size().to_string());
    io::println(&a.into_size().to_string());
}
"#,
        "2\n1\n2\n",
    );
}
