//! TYP-4.1 puts no bound on tuple arity: what `check` accepts, the published
//! build, the interpreter, the JIT and `watch --reload` compile. `std` stops
//! its tuple traits at 12 and the reload prelude its canonical impls at 6.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn scratch(tag: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rv-wide-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"wide\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), source).unwrap();
    dir
}

/// `(i64, ..)` and `(1, ..)` of the given arity.
fn tuple(arity: usize) -> (String, String) {
    let types = vec!["i64"; arity].join(", ");
    let values: Vec<String> = (1..=arity).map(|i| i.to_string()).collect();
    (format!("({types})"), format!("({})", values.join(", ")))
}

#[test]
fn wide_tuples_in_aggregates_agree_across_the_three_engines() {
    let (t7, v7) = tuple(7);
    let (t13, v13) = tuple(13);
    let src = format!(
        r#"use std::io;
struct Wide {{ narrow: {t7}, wide: {t13} }}
struct Outer {{ inner: Wide, many: [{t13}; 2] }}
enum Kind {{ Full(Wide), Raw({t13}), Empty }}
struct Holder<T> {{ held: T }}
fn main() -> () effects(io, alloc, panic) {{
    let outer: Outer = Outer {{ inner: Wide {{ narrow: {v7}, wide: {v13} }}, many: [{v13}, {v13}] }};
    let copy = outer.clone();
    let held: Holder<{t13}> = Holder {{ held: {v13} }};
    let raw: Kind = Kind::Raw({v13});
    let mut all: Vec<Kind> = Vec::new();
    all.push(Kind::Full(copy.inner));
    all.push(Kind::Empty);
    all.push(raw);
    io::println(&outer.many[1].12.to_string());
    io::println(&held.held.11.to_string());
    io::println(&all.len().to_string());
}}
"#
    );
    let dir = scratch("engines", &src);
    let built = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(&dir)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{stderr}");
    assert_eq!(built.stdout, b"13\n12\n3\n");
    let ir = compile_source(&src).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(iout, nout);
    assert_eq!(iout.stdout.as_bytes(), built.stdout);
    assert_eq!(interpreted.render(), native.render());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_state_with_wide_tuples_reloads() {
    for arity in [7, 12, 13] {
        let (ty, value) = tuple(arity);
        let src = format!(
            "struct State {{ v: {ty}, o: Option<Vec<{ty}>> }}\n\
             fn init() -> State effects() {{ State {{ v: {value}, o: None }} }}\n\
             fn step(state: State, line: String) -> State effects() {{ state }}\n\
             fn main() -> () effects() {{ }}\n"
        );
        let dir = scratch(&format!("reload{arity}"), &src);
        let mut child = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
            .args(["watch", "--reload"])
            .arg(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(b"event\n").unwrap();
        let out = child.wait_with_output().unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let fields: String = (1..=arity).map(|i| format!("{i};")).collect();
        assert!(out.status.success(), "{text}");
        assert!(
            text.contains(&format!("final state {{({fields});")),
            "{text}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
