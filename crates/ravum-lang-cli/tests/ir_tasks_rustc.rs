//! RFC-IR-DET-SCHEDULER, lot 3 first half: `task::block_on`/`spawn`/
//! `yield_now` and `.await` in the IR. The publication, the interpreter and
//! the JIT must print the same bytes and stop the same way (CONC-6.2 FIFO).

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host_seeded, StdHost, DEFAULT_STEPS};

fn package(tag: &str, source: &str) -> (i32, String, String) {
    let dir = std::env::temp_dir().join(format!("rv-tasks-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"tasks\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(&dir)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// (rendered outcome, stdout), which both in-process engines must share.
fn engines(source: &str) -> (String, String) {
    let ir = compile_source(source).unwrap();
    let host = || StdHost::new(vec!["tasks".into()]);
    let (r, out) = run_with_host_seeded(&ir, "main", DEFAULT_STEPS, &mut host(), 0);
    let jit = ravum_lang_jit::compile(&ir).unwrap();
    let (rj, outj) = jit.run_with_host_seeded("main", DEFAULT_STEPS, &mut host(), 0);
    assert_eq!(rj.render(), r.render(), "jit");
    assert_eq!(outj.stdout, out.stdout, "jit");
    (r.render(), out.stdout)
}

fn same_as_publication(tag: &str, source: &str) -> String {
    let (code, stdout, stderr) = package(tag, source);
    assert_eq!(code, 0, "{stderr}");
    let (r, text) = engines(source);
    assert!(r.starts_with("value"), "{r}");
    assert_eq!(text, stdout);
    text
}

/// Tasks that yield a different number of times, tasks queued by a task and
/// by the main future between two rounds, a task that never yields, a result
/// after the queue drains, and two `block_on` in a row.
const ORDER: &str = r#"use std::io;
use std::task;

async fn say(name: String, times: i64) -> () effects(io, alloc, async) {
    for i in 0..times {
        let mut line: String = name.clone();
        line.push_str(" ");
        line.push_str(&i.to_string());
        io::println(&line);
        task::yield_now().await;
    }
}

async fn parent() -> () effects(io, alloc, async) {
    io::println("parent");
    task::spawn(say(String::from("child"), 3));
    task::yield_now().await;
    io::println("parent again");
}

async fn run(tag: i64) -> i64 effects(io, alloc, async) {
    task::spawn(say(String::from("a"), 3));
    task::spawn(parent());
    task::spawn(say(String::from("never"), 0));
    io::println("main 1");
    task::yield_now().await;
    io::println("main 2");
    task::spawn(say(String::from("late"), 2));
    say(String::from("awaited"), 2).await;
    io::println("main 3");
    tag * 2
}

fn main() -> () effects(io, alloc, async) {
    let r: i64 = task::block_on(run(21));
    io::println(&r.to_string());
    io::println(&task::block_on(run(1)).to_string());
}
"#;

#[test]
fn tasks_run_in_the_publication_order() {
    let text = same_as_publication("order", ORDER);
    assert!(text.ends_with("2\n"), "{text}");
}

#[test]
fn the_corpus_task_program_matches() {
    let source = std::fs::read_to_string(format!(
        "{}/../../conformance/cases/run/async-tasks-fifo/src/main.rv",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    same_as_publication("fifo", &source);
}

/// A nested `block_on` has its own queue, from the main future and from a task.
#[test]
fn nested_executors_keep_their_own_queue() {
    let source = r#"use std::io;
use std::task;

async fn leaf(n: i64) -> () effects(io, alloc, async) {
    io::println(&n.to_string());
    task::yield_now().await;
    io::println(&(n + 100).to_string());
}

fn inner(n: i64) -> () effects(io, alloc, async) {
    task::block_on(leaf(n));
}

async fn worker() -> () effects(io, alloc, async) {
    task::spawn(leaf(1));
    inner(2);
    task::yield_now().await;
    io::println("worker");
}

async fn run() -> () effects(io, alloc, async) {
    task::spawn(worker());
    task::spawn(leaf(3));
    task::yield_now().await;
    inner(4);
    io::println("run");
}

fn main() -> () effects(io, alloc, async) {
    task::block_on(run());
}
"#;
    same_as_publication("nested", source);
}

/// Far more tasks over a run than the limit of live fibers.
#[test]
fn a_finished_task_frees_its_fiber() {
    let source = "use std::io;\nuse std::task;\n\
        async fn one() -> () effects(async) { task::yield_now().await; }\n\
        async fn run() -> () effects(async) {\n    for i in 0..200 { task::spawn(one()); }\n}\n\
        fn main() -> () effects(io, async) {\n    task::block_on(run());\n    task::block_on(run());\n    io::println(\"ok\");\n}\n";
    assert_eq!(same_as_publication("many", source), "ok\n");
}

#[test]
fn a_panic_in_a_task_and_a_spawn_without_executor_stop_every_engine() {
    for (tag, source, message) in [
        (
            "panic",
            "use std::io;\nuse std::task;\n\
             async fn bad() -> () effects(panic, async) { panic(\"task failed\"); }\n\
             async fn run() -> () effects(io, async, panic) {\n    task::spawn(bad());\n    io::println(\"before\");\n}\n\
             fn main() -> () effects(io, async, panic) {\n    task::block_on(run());\n    io::println(\"after\");\n}\n",
            "task failed",
        ),
        (
            "outside",
            "use std::task;\nasync fn w() -> () effects(async) {}\n\
             fn main() -> () effects(async, panic) {\n    task::spawn(w());\n}\n",
            "task::spawn outside task::block_on",
        ),
    ] {
        let (code, stdout, stderr) = package(tag, source);
        assert_eq!(code, 1, "{stderr}");
        assert!(stderr.contains(message), "{stderr}");
        let (r, text) = engines(source);
        assert_eq!(r, format!("panic: {message}"));
        assert_eq!(text, stdout);
    }
}

#[test]
fn what_the_first_half_does_not_cover_is_refused_by_name() {
    let refused = |source: &str| match compile_source(source) {
        Err(ravum_lang_ir::CompileError::Lower(e)) => e.to_string(),
        other => panic!("accepted or rejected otherwise: {other:?}"),
    };
    let head = "use std::task;\nasync fn w() -> () effects(async) {}\n";
    let e = refused(&format!(
        "{head}fn main() -> () effects(async) {{\n    let f: Future<()> = w();\n    task::block_on(f);\n}}\n"
    ));
    assert!(
        e.contains("consumed where it is created") || e.contains("Future"),
        "{e}"
    );
    let e = refused(&format!(
        "{head}async fn run() -> () effects(async, alloc, nondet) {{\n    drop(task::timeout(5u64, w()).await);\n}}\nfn main() -> () effects(async, alloc, nondet) {{\n    task::block_on(run());\n}}\n"
    ));
    assert!(e.contains("timeout"), "{e}");
    let ir = compile_source(&format!(
        "{head}fn main() -> () effects(async) {{\n    task::block_on(w());\n}}\n"
    ))
    .unwrap();
    let e = ravum_lang_jit::hot::HotEngine::start(&ir, "main")
        .err()
        .expect("tasks under hot swap");
    assert!(e.to_string().contains("IRS-6"), "{e}");
}
