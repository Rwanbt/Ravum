//! RFC-IR-DET-SCHEDULER, lot 3 first half: `task::block_on`/`spawn`/
//! `yield_now` and `.await` in the IR. The publication, the interpreter and
//! the JIT must print the same bytes and stop the same way (CONC-6.2 FIFO).

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host_seeded, StdHost, DEFAULT_STEPS};

fn package(tag: &str, source: &str) -> (i32, String, String) {
    package_with(tag, source, &[])
}

fn package_with(tag: &str, source: &str, options: &[&str]) -> (i32, String, String) {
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
        .args(options)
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
    let ir = compile_source(&format!(
        "{head}fn main() -> () effects(async) {{\n    task::block_on(w());\n}}\n"
    ))
    .unwrap();
    // Tasks run under hot swap: every fiber ends with the entry call (IRS-6).
    let (engine, mut rt) = ravum_lang_jit::hot::HotEngine::start(&ir, "main").unwrap();
    let r = rt.run_nullary(engine.messages());
    assert!(
        matches!(r, ravum_lang_ir::interp::RunOutcome::Value(_)),
        "{}",
        r.render()
    );
}

#[test]
fn async_tcp_echo_shares_the_fifo() {
    let source = include_str!("../../../conformance/cases/run/async-net-echo/src/main.rv");
    assert_eq!(
        same_as_publication("tcp-echo", source),
        "echo one\necho two\ndone\n"
    );
}

#[test]
fn async_client_errors_are_err() {
    let source =
        include_str!("../../../conformance/cases/run/l7b-async-client-errors-are-err/src/main.rv");
    assert_eq!(same_as_publication("client-errors-are-err", source),"refused connect is Err\nrefused get is Err\nrefused post is Err\nhttps is Err\nftp is Err\ndns get is Err\ndns connect is Err\n");
}

#[test]
fn async_http_100_clients() {
    let source =
        include_str!("../../../conformance/cases/run/l7b-async-http-100-clients/src/main.rv");
    assert_eq!(same_as_publication("http-100-clients", source), "100\n");
}

#[test]
fn async_http_limits_are_err() {
    let source =
        include_str!("../../../conformance/cases/run/l7b-async-http-limits-are-err/src/main.rv");
    assert_eq!(same_as_publication("http-limits-are-err", source),"small request accepted\nline over 8 KiB is Err\n101 headers is Err\nbody over 16 MiB is Err\n");
}

#[test]
fn async_http_server() {
    let source = include_str!("../../../conformance/cases/run/l7b-async-http-server/src/main.rv");
    assert_eq!(same_as_publication("http-server", source),"b: HTTP/1.1 200 OK Content-Type: text/plain Content-Length: 13 Connection: close  POST /b hello\na: HTTP/1.1 200 OK Content-Type: text/plain Content-Length: 7 Connection: close  GET /a \ndone\n");
}

#[test]
fn exact_reads_preserve_partial_bytes_and_report_eof() {
    let source = r#"use std::io;
use std::net;
use std::task;

async fn send(addr: String) -> () effects(net, async, alloc) {
    match net::connect_async(&addr).await {
        Ok(stream) => {
            let mut s: TcpStream = stream;
            drop(net::write_str_async(&mut s, "ab").await);
            task::yield_now().await;
            drop(net::write_str_async(&mut s, "cd!").await);
        }
        Err(e) => {}
    }
}

async fn run() -> () effects(net, async, alloc, io) {
    match net::listen("127.0.0.1:0") {
        Ok(listener) => {
            let mut addr: String = String::from("127.0.0.1:");
            addr.push_str(&net::local_port(&listener).to_string());
            task::spawn(send(addr));
            match net::accept_async(&listener).await {
                Ok(stream) => {
                    let mut s: TcpStream = stream;
                    match net::read_exact_async(&mut s, 4).await {
                        Ok(text) => io::println(&text),
                        Err(e) => io::println("unexpected error"),
                    }
                    if net::read_exact_async(&mut s, 2).await.is_err() {
                        io::println("short");
                    }
                }
                Err(e) => {}
            }
        }
        Err(e) => {}
    }
}
fn main() -> () effects(net, async, alloc, io) { task::block_on(run()); }
"#;
    assert_eq!(same_as_publication("exact", source), "abcd\nshort\n");
}

#[test]
fn pending_accept_consumes_fuel_in_both_engines() {
    let source = r#"use std::net;
use std::task;
async fn run() -> () effects(net, async, alloc) {
    match net::listen("127.0.0.1:0") {
        Ok(listener) => drop(net::accept_async(&listener).await),
        Err(e) => {}
    }
}
fn main() -> () effects(net, async, alloc) { task::block_on(run()); }
"#;
    let ir = compile_source(source).unwrap();
    let host = || StdHost::new(vec![]);
    let (a, _) = run_with_host_seeded(&ir, "main", 1000, &mut host(), 0);
    let (b, _) =
        ravum_lang_jit::compile(&ir)
            .unwrap()
            .run_with_host_seeded("main", 1000, &mut host(), 0);
    assert_eq!(a.render(), b.render());
    assert!(matches!(a, ravum_lang_ir::interp::RunOutcome::Diverge));
}

/// The publication under `--profile det` and both engines: same bytes, so the
/// same number of rounds passed on the virtual clock.
fn same_as_det(tag: &str, source: &str) -> String {
    let (code, stdout, stderr) = package_with(tag, source, &["--profile", "det"]);
    assert_eq!(code, 0, "{stderr}");
    let (r, text) = engines(source);
    assert!(r.starts_with("value"), "{r}");
    assert_eq!(text, stdout);
    text
}

#[test]
fn the_corpus_timeout_program_matches() {
    let source = include_str!("../../../conformance/cases/run/l7b-task-timeout/src/main.rv");
    assert_eq!(
        same_as_publication("timeout", source),
        "silent: timed out\n42\n"
    );
}

/// Zero, expiring, nested and sufficient deadlines over tasks that only yield.
#[test]
fn deadlines_expire_after_the_same_rounds() {
    let source = r#"use std::io;
use std::task;

async fn count(tag: String, rounds: i64) -> i64 effects(io, alloc, async) {
    for i in 0..rounds {
        let mut line: String = tag.clone();
        line.push_str(&i.to_string());
        io::println(&line);
        task::yield_now().await;
    }
    rounds
}

fn show(v: Option<i64>) -> () effects(io, alloc) {
    match v {
        Some(n) => io::println(&n.to_string()),
        None => io::println("late"),
    }
}

async fn inner(ms: u64) -> i64 effects(io, alloc, async, nondet) {
    show(task::timeout(ms, count(String::from("in "), 9)).await);
    io::println("inner goes on");
    7
}

async fn run() -> () effects(io, alloc, async, nondet) {
    task::spawn(beside());
    show(task::timeout(0u64, count(String::from("zero "), 3)).await);
    show(task::timeout(4u64, count(String::from("four "), 9)).await);
    show(task::timeout(50u64, count(String::from("fifty "), 2)).await);
    show(task::timeout(50u64, inner(3u64)).await);
    show(task::timeout(3u64, inner(50u64)).await);
    show(task::timeout(3u64, inner(0u64)).await);
}

async fn beside() -> () effects(io, alloc, async) {
    let n: i64 = count(String::from("beside "), 20).await;
}

fn main() -> () effects(io, alloc, async, nondet) {
    task::block_on(run());
}
"#;
    let text = same_as_det("rounds", source);
    assert!(text.contains("late\n"), "{text}");
}

/// A cancelled future releases what it owns, as Rust drops it: the peer of the
/// socket it held sees the end of the stream.
#[test]
fn a_cancelled_future_closes_its_socket() {
    let source = r#"use std::io;
use std::net;
use std::task;

async fn hold(stream: TcpStream) -> i64 effects(net, async, alloc) {
    let mut s: TcpStream = stream;
    match net::read_line_async(&mut s).await {
        Ok(line) => 1,
        Err(e) => 2,
    }
}

async fn outer(stream: TcpStream) -> i64 effects(net, async, alloc, io) {
    let n: i64 = hold(stream).await;
    io::println("unreachable");
    n
}

async fn run() -> () effects(net, async, alloc, io, nondet) {
    match net::listen("127.0.0.1:0") {
        Ok(listener) => {
            let mut addr: String = String::from("127.0.0.1:");
            addr.push_str(&net::local_port(&listener).to_string());
            match net::connect_async(&addr).await {
                Ok(stream) => {
                    let mut client: TcpStream = stream;
                    match net::accept_async(&listener).await {
                        Ok(server) => {
                            match task::timeout(5u64, outer(server)).await {
                                Some(n) => io::println("completed"),
                                None => io::println("timed out"),
                            }
                        }
                        Err(e) => {}
                    }
                    match net::read_line_async(&mut client).await {
                        Ok(Some(line)) => io::println(&line),
                        Ok(None) => io::println("closed"),
                        Err(e) => io::println("read failed"),
                    }
                }
                Err(e) => {}
            }
        }
        Err(e) => {}
    }
}

fn main() -> () effects(net, async, alloc, io, nondet) {
    task::block_on(run());
}
"#;
    assert_eq!(same_as_publication("cancel", source), "timed out\nclosed\n");
}

/// A nested `block_on` is not cancelled from outside it, and a result that is
/// not one word comes back intact.
#[test]
fn deadlines_stop_at_a_nested_executor_and_carry_aggregates() {
    let source = r#"use std::io;
use std::task;

struct Pair { a: i64, b: String }

async fn spin(rounds: i64) -> () effects(async, alloc) {
    for i in 0..rounds {
        task::yield_now().await;
    }
}

fn blocking(rounds: i64) -> () effects(async, alloc, io) {
    task::block_on(spin(rounds));
    io::println("nested done");
}

async fn nested() -> String effects(async, alloc, io) {
    blocking(10);
    String::from("not cancelled inside")
}

async fn pair(rounds: i64) -> Pair effects(async, alloc) {
    spin(rounds).await;
    Pair { a: rounds, b: String::from("pair") }
}

async fn run() -> () effects(io, alloc, async, nondet) {
    match task::timeout(2u64, nested()).await {
        Some(s) => io::println(&s),
        None => io::println("late"),
    }
    for limit in 1i64..6i64 {
        match task::timeout(3u64, pair(limit)).await {
            Some(p) => {
                io::println(&p.b);
                io::println(&p.a.to_string());
            }
            None => io::println("late"),
        }
    }
}

fn main() -> () effects(io, alloc, async, nondet) {
    task::block_on(run());
}
"#;
    same_as_det("nestedtimeout", source);
}

#[test]
fn a_move_that_a_cancellation_could_lose_is_refused() {
    let source = r#"use std::net;
use std::task;

async fn later() -> i64 effects(async) {
    task::yield_now().await;
    1
}

fn take(listener: TcpListener, n: i64) -> () effects(net) {}

async fn run() -> () effects(net, async, alloc, nondet) {
    match net::listen("127.0.0.1:0") {
        Ok(listener) => take(listener, later().await),
        Err(e) => {}
    }
    drop(task::timeout(1u64, later()).await);
}

fn main() -> () effects(net, async, alloc, nondet) {
    task::block_on(run());
}
"#;
    let e = compile_source(source).unwrap_err();
    assert!(format!("{e:?}").contains("handle moved"), "{e:?}");
}

/// A slow peer costs time, not the step budget: an idle executor sleeps
/// instead of retrying at full speed (a refused connection takes seconds on
/// Windows).
#[test]
fn waiting_for_a_slow_peer_does_not_exhaust_the_budget() {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let replies = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut peer, _) = server.accept().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(300));
            std::io::Write::write_all(&mut peer, b"slow\n").unwrap();
        }
    });
    let source = format!(
        r#"use std::io;
use std::net;
use std::task;

async fn run() -> () effects(net, async, alloc, io) {{
    match net::connect_async("127.0.0.1:{port}").await {{
        Ok(stream) => {{
            let mut s: TcpStream = stream;
            match net::read_line_async(&mut s).await {{
                Ok(Some(line)) => io::println(&line),
                Ok(None) => io::println("closed"),
                Err(e) => io::println("read failed"),
            }}
        }}
        Err(e) => io::println("connect failed"),
    }}
}}

fn main() -> () effects(net, async, alloc, io) {{
    task::block_on(run());
}}
"#
    );
    let ir = compile_source(&source).unwrap();
    let host = || StdHost::new(vec![]);
    let (r, out) = run_with_host_seeded(&ir, "main", 5_000, &mut host(), 0);
    assert_eq!(out.stdout, "slow\n", "{}", r.render());
    let jit = ravum_lang_jit::compile(&ir).unwrap();
    let (r, out) = jit.run_with_host_seeded("main", 5_000, &mut host(), 0);
    assert_eq!(out.stdout, "slow\n", "jit: {}", r.render());
    replies.join().unwrap();
}
