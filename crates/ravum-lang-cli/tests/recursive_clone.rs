//! `clone` of a recursive type (`struct N { kids: Vec<N> }`): the
//! publication, the interpreter and the JIT agree, and none of them overflows
//! the stack while lowering.

use std::path::{Path, PathBuf};
use std::process::Command;

use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_sema::loader::load_package;
use ravum_lang_sema::syntax::{Severity, LANGUAGE_EDITION};
use ravum_lang_sema::{check, CheckOptions, Profile};

fn source(name: &str, text: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ravum-recursive-{name}-{}", std::process::id()));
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

const SHAPES: &str = r#"use std::io;

struct N { s: String, kids: Vec<N>, named: Map<String, N>, held: Arena<N> }
struct U { t: Vec<T>, s: String }
enum T { Leaf, Node(Vec<T>), Pair(Vec<U>) }
struct L { next: Vec<Option<L>>, v: i64 }
struct G<A> { v: A, kids: Vec<G<A>> }

fn leaf(s: &str) -> N {
    return N { s: String::from(s), kids: Vec::new(), named: Map::new(), held: Arena::new() };
}

fn main() {
    let mut kids: Vec<N> = Vec::new();
    kids.push(leaf("kid"));
    let mut named: Map<String, N> = Map::new();
    let old = named.insert(String::from("a"), leaf("named"));
    let mut held: Arena<N> = Arena::new();
    let h = held.insert(leaf("held"));
    let a = N { s: String::from("root"), kids: kids, named: named, held: held };
    let mut b = a.clone();
    let gone = b.kids.pop();
    io::println(b.s.as_str());
    io::println(&a.kids.len().to_string());
    io::println(&b.kids.len().to_string());
    io::println(&b.named.len().to_string());
    io::println(&b.held.len().to_string());

    let mut us: Vec<U> = Vec::new();
    us.push(U { t: Vec::new(), s: String::from("u") });
    let t = T::Pair(us);
    match t.clone() {
        T::Leaf => io::println("leaf"),
        T::Node(v) => io::println(&v.len().to_string()),
        T::Pair(v) => io::println(&v.len().to_string()),
    }

    let mut chain = L { next: Vec::new(), v: 0 };
    let mut i: i64 = 0;
    while i < 100 {
        i += 1;
        let mut next: Vec<Option<L>> = Vec::new();
        next.push(Option::Some(chain));
        chain = L { next: next, v: i };
    }
    let mut copy = chain.clone();
    io::println(&copy.v.to_string());
    match copy.next.pop() {
        Option::Some(Option::Some(l)) => io::println(&l.v.to_string()),
        _ => io::println("none"),
    }
    io::println(&chain.next.len().to_string());

    let mut gs: Vec<G<String>> = Vec::new();
    gs.push(G { v: String::from("g"), kids: Vec::new() });
    let gs2 = gs.clone();
    io::println(&gs2.len().to_string());
}
"#;

#[test]
fn recursive_clones_agree_between_the_three_engines() {
    let dir = source("shapes", SHAPES);
    let expected = "root\n1\n0\n1\n1\n1\n100\n99\n1\n1\n";
    assert_eq!(published(&dir), expected);
    for (outcome, stdout) in in_process(&dir) {
        assert_eq!(stdout, expected, "{outcome}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// A structure deeper than the call depth limit is a named fault in process,
/// never a crash.
#[test]
fn a_clone_deeper_than_the_call_limit_faults() {
    let dir = source(
        "deep",
        r#"struct N { kids: Vec<N> }
fn main() {
    let mut a = N { kids: Vec::new() };
    let mut i: i64 = 0;
    while i < 100000 {
        i += 1;
        let mut k: Vec<N> = Vec::new();
        k.push(a);
        a = N { kids: k };
    }
    let b = a.clone();
}
"#,
    );
    for (outcome, _) in in_process(&dir) {
        assert!(outcome.contains("call depth limit"), "{outcome}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// A type that nests a new instance of itself at every level has no finite
/// set of clone functions: `check` refuses it before lowering (TYP-10.9).
#[test]
fn an_expanding_recursive_type_is_refused_by_check() {
    let dir = source(
        "expanding",
        r#"struct N<T> { v: T, kids: Vec<N<Vec<T>>> }
fn main() {
    let a: N<i64> = N { v: 1, kids: Vec::new() };
    let b = a.clone();
}
"#,
    );
    let package = load_package(&dir);
    let program = package.program.as_ref().expect("loads");
    let options = CheckOptions {
        profile: Profile::Core,
        edition: LANGUAGE_EDITION.to_string(),
    };
    let result = check(program, &package.sources, &options);
    assert!(
        result.diags.iter().any(|d| d.code == "E-TYP-RECURSIVE"),
        "{:?}",
        result.diags
    );
    std::fs::remove_dir_all(dir).unwrap();
}
