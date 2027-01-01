//! The published binary runs user code on a 256 MiB stack on 64-bit hosts:
//! deep recursion, and `clone` and drop of a deep structure, finish on the
//! main thread and on spawned ones. An exhausted stack still stops the program
//! with Rust's guard-page message and never takes the CLI down.
#![cfg(target_pointer_width = "64")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn package(name: &str, text: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ravum-stack-{name}-{}", std::process::id()));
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

fn ravum(args: &[&str], root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(args)
        .arg(root)
        .output()
        .unwrap()
}

const DEEP: &str = r#"use std::io;
use std::thread;

struct N { v: i64, kids: Vec<N> }

fn down(n: i64) -> i64 {
    if n == 0 { return 0; }
    return down(n - 1) + 1;
}

fn work(n: i64) -> i64 {
    let mut a = N { v: 0, kids: Vec::new() };
    let mut i: i64 = 0;
    while i < n {
        i += 1;
        let mut k: Vec<N> = Vec::new();
        k.push(a);
        a = N { v: i, kids: k };
    }
    let b = a.clone();
    return down(n) + b.v;
}

fn main() {
    io::println(&work(200000).to_string());
    let h = thread::spawn(work, 200000);
    io::println(&thread::join(h).to_string());
}

test fn deep_in_a_test() {
    assert_eq(work(200000), 400000);
}
"#;

#[test]
fn deep_structures_finish_on_the_main_and_spawned_threads() {
    let dir = package("deep", DEEP);
    for args in [&["run"][..], &["run", "--profile", "det"], &["test"]] {
        let out = ravum(args, &dir);
        let text = String::from_utf8_lossy(&out.stdout);
        let errors = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {text}{errors}");
        let expected = if args[0] == "test" {
            "test deep_in_a_test ... ok"
        } else {
            "400000\n400000\n"
        };
        assert!(text.contains(expected), "{args:?}: {text}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_exhausted_stack_is_a_reported_failure() {
    for (name, main) in [
        ("main", "let x = down(0);"),
        (
            "spawned",
            "let h = thread::spawn(down, 0); let x = thread::join(h);",
        ),
    ] {
        let dir = package(
            name,
            &format!(
                "use std::thread;\nfn down(n: i64) -> i64 {{ return down(n + 1) + 1; }}\n\
                 fn main() {{ {main} }}\n"
            ),
        );
        let out = ravum(&["run"], &dir);
        let errors = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{name}: {errors}");
        assert!(
            errors.contains("has overflowed its stack"),
            "{name}: {errors}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
