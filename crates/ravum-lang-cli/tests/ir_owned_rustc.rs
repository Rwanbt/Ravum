//! Owned values the IR lowers like the published build: methods of generic
//! `impl` blocks, and host handles inside aggregates and containers. The
//! publication, the interpreter and the JIT print the same bytes.

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host, StdHost};

/// Enough for the dogfood workers, which count primes.
const STEPS: u64 = 100_000_000;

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
            let (r, output) = run_with_host(&ir, "main", STEPS, &mut host);
            assert!(
                r.render().starts_with("value"),
                "{}: {}",
                r.render(),
                output.stderr
            );
            assert_eq!(output.stdout, expected, "interpreter");
            let compiled = ravum_lang_jit::compile(&ir).unwrap();
            let mut host = StdHost::new(vec!["owned".into()]);
            let (rj, jout) = compiled.run_with_host("main", STEPS, &mut host);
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

#[test]
fn the_conformance_case_and_the_dogfood_workers_run_alike() {
    agree(
        "aggregates-case",
        include_str!("../../../conformance/cases/run/handles-in-aggregates/src/main.rv"),
        "42\n",
    );
    agree(
        "workers",
        include_str!("../../../examples-dogfood/workers/src/main.rv"),
        "4203\n",
    );
    agree(
        "finite",
        include_str!("../../../conformance/cases/run/finite-generic-recursion/src/main.rv"),
        "up\n",
    );
}

/// Every `recv` returns `None` only once each `Sender` was dropped: a leaked
/// one is a deadlock fault in process, a double drop a stale-handle fault.
const PRELUDE: &str = r#"use std::io;
use std::sync;
use std::thread;

struct Job { out: Sender<i64>, value: i64 }
enum Slot { Full(Job, Sender<i64>), Named { out: Sender<i64> }, Empty }

fn drain(rx: &Receiver<i64>) -> i64 {
    let mut total: i64 = 0;
    loop {
        match sync::recv(rx) {
            Some(v) => total += v,
            None => break,
        }
    }
    total
}

fn work(job: Job) {
    let _s = sync::send(&job.out, job.value);
}
"#;

fn drops(tag: &str, body: &str, expected: &str) {
    let source = format!(
        "{PRELUDE}\nfn fill(ch: &Channel<i64>) {{\n{body}\n}}\n\nfn main() {{\n    let ch: Channel<i64> = sync::channel();\n    fill(&ch);\n    let rx = sync::receiver(ch);\n    io::println(&drain(&rx).to_string());\n}}\n"
    );
    agree(tag, &source, expected);
}

#[test]
fn handles_in_aggregates_are_dropped_exactly_once() {
    drops(
        "struct",
        r#"    let job = Job { out: sync::sender(ch), value: 1 };
    let _s = sync::send(&job.out, job.value);
    let moved: Job = job;"#,
        "1\n",
    );
    drops(
        "nested",
        r#"    let a = (Some(Job { out: sync::sender(ch), value: 2 }), 3);
    let b = Slot::Full(Job { out: sync::sender(ch), value: 4 }, sync::sender(ch));
    let c = Slot::Empty;
    let tx = sync::sender(ch);
    let e = Slot::Named { out: tx };
    let d = [sync::sender(ch), sync::sender(ch)];"#,
        "0\n",
    );
    drops(
        "matched",
        r#"    match Some(Job { out: sync::sender(ch), value: 5 }) {
        Some(job) => work(job),
        None => io::println("none"),
    }
    for i in 0..3 {
        let job = Job { out: sync::sender(ch), value: i as i64 };
        if i == 1 { continue; }
        work(job);
    }"#,
        "7\n",
    );
    drops(
        "spawned",
        r#"    let h = thread::spawn(work, Job { out: sync::sender(ch), value: 6 });
    thread::join(h);"#,
        "6\n",
    );
    drops(
        "conditional",
        r#"    let job = Job { out: sync::sender(ch), value: 8 };
    if job.value > 0 {
        work(job);
    }
    let other = Job { out: sync::sender(ch), value: 9 };
    let kept: Job = if other.value < 0 { other } else { Job { out: sync::sender(ch), value: 1 } };
    work(kept);"#,
        "9\n",
    );
}

#[test]
fn handles_in_vectors_are_dropped_exactly_once() {
    drops(
        "senders",
        r#"    let mut v: Vec<Sender<i64>> = Vec::new();
    v.push(sync::sender(ch));
    let tx = sync::sender(ch);
    v.push(tx);
    for t in &v {
        let _s = sync::send(t, 10);
    }
    match v.pop() {
        Some(last) => { let _s = sync::send(&last, 1); }
        None => io::println("none"),
    }
    io::println(&v.len().to_string());"#,
        "1\n21\n",
    );
    drops(
        "joined",
        r#"    let mut v: Vec<JoinHandle<()>> = Vec::new();
    for i in 0..3 {
        v.push(thread::spawn(work, Job { out: sync::sender(ch), value: i as i64 }));
    }
    for h in v {
        thread::join(h);
    }"#,
        "3\n",
    );
    drops(
        "consumed",
        r#"    let mut v: Vec<Sender<i64>> = Vec::new();
    v.push(sync::sender(ch));
    v.push(sync::sender(ch));
    for t in v {
        let _s = sync::send(&t, 2);
        continue;
    }"#,
        "4\n",
    );
}

#[test]
fn an_error_return_releases_the_handles_it_owns() {
    drops(
        "error",
        r#"    let failed: Result<i64, Error> = attempt(Job { out: sync::sender(ch), value: 3 });
    io::println(if failed.is_err() { "err" } else { "ok" });
}

fn parse() -> Result<i64, Error> {
    let n: i64 = "x".parse_i64()?;
    Ok(n)
}

fn attempt(job: Job) -> Result<i64, Error> {
    let _s = sync::send(&job.out, job.value);
    let spare: Channel<i64> = sync::channel();
    let kept = Slot::Full(job, sync::sender(&spare));
    let n = parse()?;
    Ok(n)"#,
        "err\n3\n",
    );
}

/// What the lowering cannot drop exactly once is refused, never run.
#[test]
fn positions_without_a_single_owner_are_refused() {
    let refused = |body: &str, wanted: &str| {
        let src = format!(
            "{PRELUDE}\nfn main() {{\n    let ch: Channel<i64> = sync::channel();\n{body}\n}}\n"
        );
        match compile_source(&src) {
            Err(ravum_lang_ir::CompileError::Lower(e)) => {
                assert!(e.to_string().contains(wanted), "{e}\n{body}")
            }
            other => panic!("accepted or rejected otherwise: {other:?}\n{body}"),
        }
    };
    let pushed = "    let mut v: Vec<Sender<i64>> = Vec::new();\n    v.push(sync::sender(&ch));\n";
    refused(&format!("{pushed}    v.clear();"), "holding host handles");
    refused(
        &format!("{pushed}    for t in v {{ break; }}"),
        "consumes host handles",
    );
    refused(
        "    let mut v: Vec<Job> = Vec::new();\n    v.push(Job { out: sync::sender(&ch), value: 1 });",
        "holding host handles",
    );
    refused(
        "    let mut m: Map<i64, Sender<i64>> = Map::new();\n    let _o = m.insert(1, sync::sender(&ch));",
        "holding host handles",
    );
    refused(
        "    let mut job = Job { out: sync::sender(&ch), value: 1 };\n    job.out = sync::sender(&ch);",
        "assignment of a host handle",
    );
    refused(
        "    match Slot::Full(Job { out: sync::sender(&ch), value: 1 }, sync::sender(&ch)) {\n        Slot::Full(j, _) => work(j),\n        _ => io::println(\"e\"),\n    }",
        "only some of the host handles",
    );
}

/// The checker refuses reuse of a moved handle or of a joined thread.
#[test]
fn a_moved_handle_cannot_be_used_again() {
    for body in [
        "    let job = Job { out: sync::sender(&ch), value: 1 };\n    work(job);\n    work(job);",
        "    let h = thread::spawn(work, Job { out: sync::sender(&ch), value: 1 });\n    thread::join(h);\n    thread::join(h);",
        "    let mut v: Vec<JoinHandle<()>> = Vec::new();\n    let h = thread::spawn(work, Job { out: sync::sender(&ch), value: 1 });\n    v.push(h);\n    thread::join(h);",
    ] {
        let src = format!("{PRELUDE}\nfn main() {{\n    let ch: Channel<i64> = sync::channel();\n{body}\n}}\n");
        match compile_source(&src) {
            Err(ravum_lang_ir::CompileError::Rejected(codes)) => {
                assert!(codes.iter().any(|c| c.starts_with("E-OWN")), "{codes:?}\n{body}")
            }
            other => panic!("accepted or rejected otherwise: {other:?}\n{body}"),
        }
    }
}

/// A `State` holding a handle has no canonical schema, so neither hot swap
/// nor host-owned state accepts it.
#[test]
fn a_state_holding_a_handle_is_refused() {
    let refused = compile_source(
        "use std::sync;\nstruct State { out: Option<Sender<i64>> }\nfn step(state: &mut State) {\n}\nfn main() {\n}\n",
    );
    match refused {
        Err(ravum_lang_ir::CompileError::Lower(e)) => {
            assert!(e.to_string().contains("no canonical schema"), "{e}")
        }
        other => panic!("accepted or rejected otherwise: {other:?}"),
    }
}
