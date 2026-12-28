//! DEC-1227-3: `to_string` on text, `expr;` discarding a value and `let _`.
//! The publication, the interpreter and the JIT agree, drop points included.

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host, StdHost};

const STEPS: u64 = 100_000_000;

/// Publication output, checked against `expected`, then both in-process
/// engines against it, on a thread with the stack the CLI gives a run.
fn agree(tag: &str, source: &str, expected: &str) {
    let dir = std::env::temp_dir().join(format!("ravum-discard-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"discard\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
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
            let mut host = StdHost::new(vec!["discard".into()]);
            let (r, output) = run_with_host(&ir, "main", STEPS, &mut host);
            assert!(
                r.render().starts_with("value"),
                "{}: {}",
                r.render(),
                output.stderr
            );
            assert_eq!(output.stdout, expected, "interpreter");
            let compiled = ravum_lang_jit::compile(&ir).unwrap();
            let mut host = StdHost::new(vec!["discard".into()]);
            let (rj, jout) = compiled.run_with_host("main", STEPS, &mut host);
            assert_eq!(rj.render(), r.render(), "{}", jout.stderr);
            assert_eq!(jout.stdout, expected, "JIT");
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn discarded_values_and_places() {
    agree(
        "values",
        r#"use std::io;
use std::sync;
use std::thread;

struct P { name: String, n: i64 }

fn produce(tx: Sender<i64>) -> i64 effects(io, thread) {
    let _ = sync::send(&tx, 7);
    io::println("produced");
    1
}

fn peek(r: &P) {
    let _ = *r;
    let _ = r.name;
}

fn pick(c: bool) -> i64 effects(io, alloc) {
    if c { 1 } else { 2 };
    match c { true => String::from("a"), false => String::from("b") };
    { 5 };
    1 + 2;
    3
}

fn main() effects(io, alloc, thread) {
    let s = "gold".to_string();
    let t = s.to_string();
    io::println(&s);
    io::println(&t);
    let mut v: Vec<String> = Vec::new();
    v.push(t.to_string());
    v.push("b".to_string());
    v.pop();
    let _ = v[0];
    io::println(&v[0]);
    let p = P { name: "n".to_string(), n: 2 };
    let _ = p;
    let _ = p.name;
    let _ = p;
    io::println(&p.name);
    p.n;
    peek(&p);
    let pair = (s, 1);
    let _ = pair.0;
    io::println(&pair.0);
    let q = P { name: "q".to_string(), n: 3 };
    q;
    let w = "w".to_string();
    let _ = { w };
    let res: Result<i64, String> = Result::Err("x".to_string());
    let _ = res;
    let _ = res;
    let _: i64 = pick(true);
    pick(false);
    pair.0.len();
    pair.0.as_str();
    &pair;
    (1, pick(true));
    let c: Channel<i64> = sync::channel();
    let tx = sync::sender(&c);
    let rx = sync::receiver(c);
    let _ = tx;
    thread::spawn(produce, tx);
    io::println("after spawn");
    match sync::recv(&rx) {
        Option::Some(x) => io::println(x.to_string().as_str()),
        Option::None => io::println("closed"),
    }
    let c2: Channel<i64> = sync::channel();
    let tx2 = sync::sender(&c2);
    let rx2 = sync::receiver(c2);
    sync::clone_sender(&tx2);
    let _ = tx2;
    drop(tx2);
    match sync::recv(&rx2) {
        Option::Some(x) => io::println(x.to_string().as_str()),
        Option::None => io::println("closed"),
    }
}
"#,
        "gold\ngold\ngold\nn\ngold\nproduced\nafter spawn\n7\nclosed\n",
    );
}

#[test]
fn drop_points_of_discarded_handles() {
    agree(
        "drops",
        r#"use std::io;
use std::sync;

struct Holder { tx: Sender<i64> }

fn show(x: Option<i64>) effects(io, alloc) {
    match x {
        Option::Some(n) => io::println(&n.to_string()),
        Option::None => io::println("closed"),
    }
}

fn main() effects(io, alloc, thread) {
    let c: Channel<i64> = sync::channel();
    let h = Holder { tx: sync::sender(&c) };
    let rx = sync::receiver(c);
    // A place is not moved: the sender stays alive.
    let _ = h;
    let _ = h.tx;
    let _ = sync::send(&h.tx, 1);
    show(sync::recv(&rx));
    // A statement moves the place and drops it at once.
    h;
    show(sync::recv(&rx));
    // A discarded value is dropped at once, not at the end of the scope.
    let c2: Channel<i64> = sync::channel();
    let tx = sync::sender(&c2);
    let _ = sync::receiver(c2);
    let sent = sync::send(&tx, 2);
    io::println(&sent.to_string());
    let c3: Channel<i64> = sync::channel();
    sync::sender(&c3);
    let rx3 = sync::receiver(c3);
    show(sync::recv(&rx3));
}
"#,
        "1\nclosed\nfalse\nclosed\n",
    );
}

/// `let _ = v[i];` moves nothing and still checks its index.
#[test]
fn wildcard_place_traps_on_a_bad_index() {
    let source = "fn main() {\n    let v: Vec<String> = Vec::new();\n    let _ = v[5];\n}\n";
    let ir = compile_source(source).unwrap();
    let mut host = StdHost::new(vec!["discard".into()]);
    let (result, _) = run_with_host(&ir, "main", STEPS, &mut host);
    let interpreted = result.render();
    assert!(interpreted.contains("index out of bounds"), "{interpreted}");
    let compiled = ravum_lang_jit::compile(&ir).unwrap();
    let mut host = StdHost::new(vec!["discard".into()]);
    let (result, _) = compiled.run_with_host("main", STEPS, &mut host);
    assert_eq!(result.render(), interpreted);

    let dir = std::env::temp_dir().join(format!("ravum-discard-trap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("trap.rv"), source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(dir.join("trap.rv"))
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("index out of bounds"), "{stderr}");
}
