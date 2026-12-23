//! Mixtures the IR once refused (DEC-1223-12): tasks beside threads, channels
//! and sockets, a channel of an inner block, a stored future. Publication,
//! interpreter and JIT must agree; `random_concurrency` generates more.

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host_seeded, RunOutcome, StdHost, DEFAULT_STEPS};

/// (exit status, stdout, stderr) of the publication.
fn publication(tag: &str, source: &str, args: &[&str]) -> (i32, String, String) {
    let dir = std::env::temp_dir().join(format!("rv-mixed-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"mixed\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .args(args)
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

/// The interpreter then the JIT, each with what it printed.
fn each_engine(source: &str, seed: u64) -> [(RunOutcome, String); 2] {
    let ir = compile_source(source).unwrap();
    let host = || StdHost::new(vec!["mixed".into()]);
    let (r, out) = run_with_host_seeded(&ir, "main", DEFAULT_STEPS, &mut host(), seed);
    let jit = ravum_lang_jit::compile(&ir).unwrap();
    let (rj, outj) = jit.run_with_host_seeded("main", DEFAULT_STEPS, &mut host(), seed);
    [(r, out.stdout), (rj, outj.stdout)]
}

/// Both in-process engines, which must agree.
fn engines(source: &str, seed: u64) -> (RunOutcome, String) {
    let [(r, out), (rj, outj)] = each_engine(source, seed);
    assert_eq!(rj.render(), r.render(), "jit, seed {seed}");
    assert_eq!(outj, out, "jit, seed {seed}");
    (r, out)
}

fn same_as_det(tag: &str, source: &str) {
    for seed in 0..2u64 {
        let text = seed.to_string();
        let (code, stdout, stderr) =
            publication(tag, source, &["--profile", "det", "--seed", &text]);
        assert_eq!(code, 0, "{stderr}");
        let (r, out) = engines(source, seed);
        assert!(matches!(r, RunOutcome::Value(_)), "{tag}: {}", r.render());
        assert_eq!(out, stdout, "{tag}, seed {seed}");
    }
}

const TASKS_AND_THREADS: &str = r#"use std::io;
use std::sync;
use std::thread;
use std::task;
async fn push(tx: Sender<i64>, tag: i64) -> () effects(io, alloc, async, thread) {
    for i in 0..3 { drop(sync::send(&tx, tag*10 + i as i64)); io::println("sent"); task::yield_now().await; }
}
fn drain(rx: Receiver<i64>) -> i64 effects(io, alloc, thread) {
    let mut s: i64 = 0; let mut open: bool = true;
    while open { match sync::recv(&rx) { Some(v) => { io::println(v.to_string().as_str()); s = s + v; } None => { open = false; } } }
    return s;
}
async fn inner() -> () effects(io, alloc, async, thread) { io::println("inner"); task::yield_now().await; io::println("inner2"); }
fn worker(x: i64) -> i64 effects(io, alloc, async, thread) { task::block_on(inner()); return x; }
async fn run(tx: Sender<i64>) -> () effects(io, alloc, async, thread) {
    task::spawn(push(sync::clone_sender(&tx), 1));
    task::spawn(push(sync::clone_sender(&tx), 2));
    let h = thread::spawn(worker, 7);
    task::yield_now().await;
    io::println(thread::join(h).to_string().as_str());
    task::spawn(inner());
}
fn main() -> () effects(io, thread, alloc, async) {
    let c: Channel<i64> = sync::channel();
    let tx: Sender<i64> = sync::sender(&c);
    let h = thread::spawn(drain, sync::receiver(c));
    task::block_on(run(tx));
    io::println(thread::join(h).to_string().as_str());
}
"#;

#[test]
fn tasks_send_to_threads_and_spawn_threads() {
    same_as_det("tasks", TASKS_AND_THREADS);
}

/// The listener and the sender are dropped where their block ends.
const INNER_SCOPE: &str = r#"use std::io;
use std::net;
use std::sync;

fn main() -> () effects(io, net, thread, alloc) {
    let c: Channel<i64> = sync::channel();
    {
        let tx: Sender<i64> = sync::sender(&c);
        drop(sync::send(&tx, 5));
    }
    let rx: Receiver<i64> = sync::receiver(c);
    for i in 0..2 {
        let d: Channel<i64> = sync::channel();
        let tx: Sender<i64> = sync::sender(&d);
        drop(sync::send(&tx, i as i64));
        if i == 0 { continue; }
        io::println("second");
    }
    let mut open: bool = true;
    while open {
        match sync::recv(&rx) {
            Some(v) => io::println(v.to_string().as_str()),
            None => { open = false; }
        }
    }
    let mut endpoint: String = String::from("127.0.0.1:");
    if open == false {
        match net::listen("127.0.0.1:0") {
            Ok(l) => {
                let owner: TcpListener = l;
                endpoint.push_str(net::local_port(&owner).to_string().as_str());
            }
            Err(e) => drop(e),
        }
    }
    let probe: Result<TcpStream, Error> = net::connect(endpoint.as_str());
    io::println(if probe.is_err() { "closed" } else { "leaked" });
}
"#;

#[test]
fn handles_of_an_inner_block_are_dropped_at_its_end() {
    let (code, stdout, stderr) = publication("scope", INNER_SCOPE, &[]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "second\n5\nclosed\n");
    let (r, out) = engines(INNER_SCOPE, 0);
    assert!(matches!(r, RunOutcome::Value(_)), "{}", r.render());
    assert_eq!(out, stdout);
}

const STORED: &str = r#"use std::io;
use std::sync;
use std::thread;
use std::task;
struct Held { f: Future<String>, n: i64 }
struct P { a: i64, b: i64 }
async fn greet(s: String, k: i64) -> String effects(io, alloc, async) { io::println("body"); task::yield_now().await; return s; }
async fn pair(a: i64) -> P effects(async) { return P { a: a, b: a + 1 }; }
async fn nothing() -> () effects(io, async) { io::println("nothing"); }
fn w(x: i64) -> i64 effects() { return x; }
async fn go() -> () effects(io, alloc, async, thread) {
    let a = Held { f: greet(String::from("hi"), 1), n: 2 };
    let unused = greet(String::from("never"), 1);
    let p: Future<P> = pair(4);
    let z = nothing();
    io::println("made");
    let h = thread::spawn(w, 3);
    let s: String = a.f.await;
    io::println(s.as_str());
    let q = p.await;
    io::println((q.a * 10 + q.b).to_string().as_str());
    z.await;
    io::println(thread::join(h).to_string().as_str());
}
fn main() -> () effects(io, thread, alloc, async) { task::block_on(go()); }
"#;

#[test]
fn a_stored_future_runs_when_awaited() {
    same_as_det("stored", STORED);
}

#[test]
fn a_stored_future_the_ir_cannot_keep_is_refused_by_name() {
    let refused = |body: &str| match compile_source(&format!("use std::task;\n{body}\n")) {
        Err(ravum_lang_ir::CompileError::Lower(e)) => e.to_string(),
        other => panic!("accepted or rejected otherwise: {other:?}\n{body}"),
    };
    let e = refused(
        "struct P { a: i64 }\nasync fn f(p: P) -> i64 { p.a }\nasync fn go() -> () { let x = f(P { a: 1 }); let v: i64 = x.await; drop(v); }\nfn main() { task::block_on(go()); }",
    );
    assert!(e.contains("a stored future of"), "{e}");
    let e =
        refused("async fn f() -> () {}\nfn main() { let x: Future<()> = f(); task::block_on(x); }");
    assert!(e.contains("consumed where it is created"), "{e}");
}

/// Every thread waits, one of them inside a task.
const DEADLOCK: &str = r#"use std::io;
use std::sync;
use std::thread;
use std::task;
async fn t(rx: Receiver<i64>) -> () effects(io, alloc, async, thread) {
    match sync::recv(&rx) { Some(v) => io::println(v.to_string().as_str()), None => io::println("-") }
}
async fn run() -> () effects(io, alloc, async, thread) {
    let c: Channel<i64> = sync::channel();
    let tx: Sender<i64> = sync::sender(&c);
    task::spawn(t(sync::receiver(c)));
    task::yield_now().await;
    drop(sync::send(&tx, 1));
}
fn main() -> () effects(io, thread, alloc, async) { task::block_on(run()); }
"#;

#[test]
fn a_deadlock_inside_a_task_stops_every_engine() {
    let (code, stdout, stderr) = publication("dead", DEADLOCK, &["--profile", "det"]);
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("deadlock (det, seed=0)"), "{stderr}");
    let (r, out) = engines(DEADLOCK, 0);
    assert!(r.render().contains("deadlock (seed=0)"), "{}", r.render());
    assert_eq!(out, stdout);
}

/// A task's blocking socket call holds its thread: the task it spawned runs
/// only after both calls.
const SOCKETS: &str = r#"use std::io;
use std::sync;
use std::thread;
use std::task;
use std::net;
fn serve(l: TcpListener) -> () effects(io, net, alloc, panic) {
    match net::accept(&l) {
        Ok(stream) => {
            let mut s: TcpStream = stream;
            match net::read_line(&mut s) { Ok(t) => io::println("got"), Err(e) => io::println("rerr") }
            match net::write_str(&mut s, "pong\n") { Ok(n) => io::println("wrote"), Err(e) => io::println("werr") }
        }
        Err(e) => io::println("aerr"),
    }
}
async fn other() -> () effects(io, async) { io::println("other"); }
async fn talk(addr: String) -> () effects(io, net, alloc, async, panic) {
    task::spawn(other());
    match net::connect(addr.as_str()) {
        Ok(stream) => {
            let mut s: TcpStream = stream;
            match net::write_str(&mut s, "ping\n") { Ok(n) => io::println("sent"), Err(e) => io::println("cerr") }
            match net::read_line(&mut s) { Ok(t) => io::println("answer"), Err(e) => io::println("cerr2") }
        }
        Err(e) => io::println("conn"),
    }
}
fn client(port: u16) -> () effects(io, net, alloc, async, panic) {
    let mut addr: String = String::from("127.0.0.1:");
    addr.push_str(port.to_string().as_str());
    task::block_on(talk(addr));
}
fn go() -> Result<(), Error> effects(io, thread, net, alloc, async, panic) {
    let l: TcpListener = net::listen("127.0.0.1:0")?;
    let port: u16 = net::local_port(&l);
    let h = thread::spawn(serve, l);
    client(port);
    thread::join(h);
    return Ok(());
}
fn main() -> () effects(io, thread, net, alloc, async, panic) {
    match go() { Ok(u) => io::println("ok"), Err(e) => io::println(e.message.as_str()) }
}
"#;

#[test]
fn a_blocking_socket_call_in_a_task_holds_its_thread() {
    let (code, stdout, stderr) = publication("net", SOCKETS, &[]);
    assert_eq!(code, 0, "{stderr}");
    // Real sockets: neither `run` nor the in-process engines fix the order
    // between the two threads, only the order within each.
    let mut outputs = vec![("publication", stdout)];
    for (engine, (r, out)) in ["interpreter", "jit"]
        .into_iter()
        .zip(each_engine(SOCKETS, 0))
    {
        assert!(
            matches!(r, RunOutcome::Value(_)),
            "{engine}: {}",
            r.render()
        );
        outputs.push((engine, out));
    }
    for (engine, text) in &outputs {
        for thread in [
            &["sent", "answer", "other", "ok"][..],
            &["got", "wrote", "ok"],
        ] {
            let of: Vec<&str> = text.lines().filter(|l| thread.contains(l)).collect();
            assert_eq!(of, thread, "{engine}");
        }
        assert_eq!(text.lines().count(), 6, "{engine}: {text}");
    }
}
