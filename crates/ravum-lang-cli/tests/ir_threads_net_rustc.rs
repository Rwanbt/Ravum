//! IRS-7: a program with threads and blocking `std::net`/`std::http`. A socket
//! that is not ready gives the turn away. The deterministic profile refuses
//! `net`, so the reference is the publication's `run` on real threads, and
//! these programs print the same whatever the order.

use std::io::Write;
use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host_seeded, RunOutcome, StdHost, DEFAULT_STEPS};

/// (exit status, stdout, stderr) of the publication.
fn publication(tag: &str, source: &str) -> (i32, String, String) {
    let dir = std::env::temp_dir().join(format!("rv-netthr-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"netthr\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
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

/// Both in-process engines, which must agree.
fn engines(source: &str, seed: u64, budget: u64) -> (RunOutcome, String) {
    let ir = compile_source(source).unwrap();
    let host = || StdHost::new(vec!["netthr".into()]);
    let (r, out) = run_with_host_seeded(&ir, "main", budget, &mut host(), seed);
    let jit = ravum_lang_jit::compile(&ir).unwrap();
    let (rj, outj) = jit.run_with_host_seeded("main", budget, &mut host(), seed);
    assert_eq!(rj.render(), r.render(), "jit, seed {seed}: {}", outj.stderr);
    assert_eq!(outj.stdout, out.stdout, "jit, seed {seed}");
    (r, out.stdout)
}

fn same_as_publication(tag: &str, source: &str) -> String {
    let (code, stdout, stderr) = publication(tag, source);
    assert_eq!(code, 0, "{stderr}");
    for seed in 0..4 {
        let (r, text) = engines(source, seed, DEFAULT_STEPS);
        assert!(matches!(r, RunOutcome::Value(_)), "{tag}: {}", r.render());
        assert_eq!(text, stdout, "{tag}, seed {seed}");
    }
    stdout
}

#[test]
fn a_threaded_http_server_answers_like_the_publication() {
    let source = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../conformance/cases/run/http-loopback-server/src/main.rv"
    ))
    .unwrap();
    let text = same_as_publication("http", &source);
    assert!(text.ends_with("https refused\n"), "{text}");
}

/// A server thread and three client threads: every side waits for another.
/// Messages of 1 MiB cross in many partial reads and writes.
const ECHO: &str = r#"use std::io;
use std::net;
use std::thread;

fn serve(listener: TcpListener) -> () effects(net, alloc) {
    for n in 0..3 {
        match net::accept(&listener) {
            Ok(conn) => {
                let mut stream: TcpStream = conn;
                match net::read_line(&mut stream) {
                    Ok(line) => {
                        let mut reply: String = line.unwrap_or(String::from("?"));
                        reply.push_str("\n");
                        let sent: Result<(), Error> = net::write_str(&mut stream, reply.as_str());
                        drop(sent);
                    }
                    Err(e) => drop(e),
                }
            }
            Err(e) => drop(e),
        }
    }
}

fn ask(job: (Sender<usize>, String)) -> () effects(net, thread, alloc) {
    match job {
        (done, addr) => {
            let mut text: String = String::from("0123456789abcdef");
            for i in 0..16 {
                let copy: String = text.clone();
                text.push_str(copy.as_str());
            }
            let mut message: String = text.clone();
            message.push_str("\n");
            match net::connect(addr.as_str()) {
                Ok(conn) => {
                    let mut stream: TcpStream = conn;
                    let sent: Result<(), Error> = net::write_str(&mut stream, message.as_str());
                    drop(sent);
                    match net::read_exact(&mut stream, text.len()) {
                        Ok(back) => {
                            let delivered: bool = sync::send(&done, back.len());
                            drop(delivered);
                        }
                        Err(e) => drop(e),
                    }
                }
                Err(e) => drop(e),
            }
        }
    }
}

fn main() -> Result<(), Error> effects(io, net, thread, alloc) {
    let listener: TcpListener = net::listen("127.0.0.1:0")?;
    let mut addr: String = String::from("127.0.0.1:");
    addr.push_str(net::local_port(&listener).to_string().as_str());
    let server: JoinHandle<()> = thread::spawn(serve, listener);
    let done: Channel<usize> = sync::channel();
    let a: JoinHandle<()> = thread::spawn(ask, (sync::sender(&done), addr.clone()));
    let b: JoinHandle<()> = thread::spawn(ask, (sync::sender(&done), addr.clone()));
    let c: JoinHandle<()> = thread::spawn(ask, (sync::sender(&done), addr));
    let results: Receiver<usize> = sync::receiver(done);
    let mut open: bool = true;
    while open {
        match sync::recv(&results) {
            Some(n) => io::println(n.to_string().as_str()),
            None => { open = false; }
        }
    }
    thread::join(a);
    thread::join(b);
    thread::join(c);
    thread::join(server);
    Ok(())
}
"#;

#[test]
fn threads_that_wait_on_each_other_through_sockets_finish() {
    let source = ECHO.replace("use std::net;\n", "use std::net;\nuse std::sync;\n");
    let text = same_as_publication("echo", &source);
    assert_eq!(text, "1048576\n".repeat(3));
}

/// A program with a thread that reads from a server outside it.
fn reader(port: u16) -> String {
    format!(
        "use std::io;\nuse std::net;\nuse std::thread;\nfn w(n: i64) -> i64 {{ return n; }}\n\
         fn main() -> Result<(), Error> effects(io, net, thread, alloc) {{\n    \
         let t: JoinHandle<i64> = thread::spawn(w, 1);\n    \
         let mut s: TcpStream = net::connect(\"127.0.0.1:{port}\")?;\n    \
         let line: Option<String> = net::read_line(&mut s)?;\n    \
         io::println(line.unwrap_or(String::from(\"eof\")).as_str());\n    \
         io::println(thread::join(t).to_string().as_str());\n    Ok(())\n}}\n"
    )
}

#[test]
fn waiting_for_a_slow_peer_does_not_spend_the_budget() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // Two runs: the interpreter's, then the JIT's.
    let peer = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut s, _) = listener.accept().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(500));
            s.write_all(b"late\n").unwrap();
        }
    });
    // Spinning would use this up long before the peer answers.
    let (r, text) = engines(&reader(port), 0, 5_000);
    assert!(matches!(r, RunOutcome::Value(_)), "{}", r.render());
    assert_eq!(text, "late\n1\n");
    peer.join().unwrap();
}

#[test]
fn a_wait_nothing_ends_stops_on_the_budget() {
    let source = "use std::net;\nuse std::thread;\nfn w(n: i64) -> i64 { return n; }\n\
        fn main() -> Result<(), Error> effects(net, thread, alloc) {\n    \
        let l: TcpListener = net::listen(\"127.0.0.1:0\")?;\n    \
        let t: JoinHandle<i64> = thread::spawn(w, 1);\n    drop(t);\n    \
        let s: TcpStream = net::accept(&l)?;\n    drop(s);\n    Ok(())\n}\n";
    let (r, _) = engines(source, 0, 200);
    assert_eq!(r, RunOutcome::Diverge);
}

#[test]
fn a_panic_in_a_thread_ends_a_program_waiting_on_a_socket() {
    let source = "use std::net;\nuse std::thread;\n\
        fn w(n: i64) -> i64 effects(panic) { panic(\"worker failed\"); }\n\
        fn main() -> Result<(), Error> effects(net, thread, alloc, panic) {\n    \
        let l: TcpListener = net::listen(\"127.0.0.1:0\")?;\n    \
        let t: JoinHandle<i64> = thread::spawn(w, 1);\n    \
        let s: TcpStream = net::accept(&l)?;\n    drop(s);\n    drop(t);\n    Ok(())\n}\n";
    let (code, _, stderr) = publication("panic", source);
    assert_eq!(code, 1);
    assert!(stderr.contains("panic: worker failed"), "{stderr}");
    for seed in 0..4 {
        let (r, _) = engines(source, seed, DEFAULT_STEPS);
        assert_eq!(r.render(), "panic: worker failed");
    }
}

/// STD-17.9 (DEC-1225-2): lines and counts past 16 MiB are an `Err`, the same
/// in the three engines, synchronous or not.
#[test]
fn a_line_or_count_past_the_network_limit_is_an_error_everywhere() {
    const LIMIT: usize = 16 * 1024 * 1024;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // Publication, interpreter, JIT; four connections each.
    let peer = std::thread::spawn(move || {
        for _ in 0..3 {
            for size in [LIMIT, LIMIT + 1, LIMIT, LIMIT + 1] {
                let (mut s, _) = listener.accept().unwrap();
                let mut line = vec![b'a'; size];
                line.push(b'\n');
                // The reader closes as soon as it has refused the line.
                let _ = s.write_all(&line);
            }
        }
    });
    let source = r#"use std::io;
use std::net;
use std::task;

fn show(line: Result<Option<String>, Error>) -> () effects(io, alloc) {
    match line {
        Ok(Some(text)) => io::println(text.len().to_string().as_str()),
        Ok(None) => io::println("eof"),
        Err(e) => io::println(e.message.as_str()),
    }
}

fn count(text: Result<String, Error>) -> () effects(io, alloc) {
    match text {
        Ok(_) => io::println("read"),
        Err(e) => io::println(e.message.as_str()),
    }
}

async fn later(mut s: TcpStream) -> () effects(io, net, async, alloc) {
    show(net::read_line_async(&mut s).await);
    count(net::read_exact_async(&mut s, 16777217usize).await);
}

fn main() -> Result<(), Error> effects(io, net, async, alloc) {
    for i in 0..4 {
        let mut s: TcpStream = net::connect("127.0.0.1:PORT")?;
        if i < 2 {
            show(net::read_line(&mut s));
            count(net::read_exact(&mut s, 18446744073709551615usize));
        } else {
            task::block_on(later(s));
        }
    }
    Ok(())
}
"#
    .replace("PORT", &port.to_string());
    let (code, stdout, stderr) = publication("limit", &source);
    assert_eq!(code, 0, "{stderr}");
    let line = "16777216\nnet: read count larger than 16777216 bytes\n";
    let long = "net: line longer than 16777216 bytes\nnet: read count larger than 16777216 bytes\n";
    assert_eq!(stdout, format!("{line}{long}{line}{long}"));
    let ir = compile_source(&source).unwrap();
    let host = || StdHost::new(vec!["netthr".into()]);
    let (r, out) = run_with_host_seeded(&ir, "main", DEFAULT_STEPS, &mut host(), 0);
    assert!(matches!(r, RunOutcome::Value(_)), "{}", r.render());
    assert_eq!(out.stdout, stdout);
    let jit = ravum_lang_jit::compile(&ir).unwrap();
    let (r, out) = jit.run_with_host_seeded("main", DEFAULT_STEPS, &mut host(), 0);
    assert!(matches!(r, RunOutcome::Value(_)), "{}", r.render());
    assert_eq!(out.stdout, stdout);
    peer.join().unwrap();
}
