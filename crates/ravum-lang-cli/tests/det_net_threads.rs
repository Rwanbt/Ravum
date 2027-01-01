//! DEC-1223-1: `run --profile det --record` on multithreaded network programs.
//! Blocking calls are scheduling points; `ravum-rvlog-2` records which thread
//! resumes when, so a replay is faithful and opens no socket.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Loopback HTTP server in one thread, three clients in three threads; `main`
/// prints the replies in arrival order.
const ECHO: &str = r#"use std::http;
use std::io;
use std::net;
use std::sync;
use std::thread;

fn serve(listener: TcpListener) -> () effects(io, net, alloc) {
    let mut count: i32 = 0;
    while count < 3 {
        match net::accept(&listener) {
            Ok(conn) => {
                let mut stream: TcpStream = conn;
                match http::read_request(&mut stream) {
                    Ok(request) => {
                        let path: String = http::path(&request);
                        io::println(path.as_str());
                        let sent: Result<(), Error> = http::respond(&mut stream, 200, "text/plain", path.as_str());
                        drop(sent);
                    }
                    Err(e) => drop(e),
                }
            }
            Err(e) => drop(e),
        }
        count = count + 1;
    }
}

fn client(job: (Sender<String>, String)) -> () effects(net, thread, alloc) {
    match job {
        (tx, url) => match http::get(url.as_str()) {
            Ok(reply) => {
                let sent: bool = sync::send(&tx, http::response_body(&reply));
                drop(sent);
            }
            Err(e) => drop(e),
        },
    }
}

fn main() -> Result<(), Error> effects(io, net, thread, alloc) {
    let listener: TcpListener = net::listen("127.0.0.1:0")?;
    let mut base: String = String::from("http://127.0.0.1:");
    base.push_str(net::local_port(&listener).to_string().as_str());
    let server: JoinHandle<()> = thread::spawn(serve, listener);
    let ch: Channel<String> = sync::channel();
    let mut a: String = base.clone();
    a.push_str("/a");
    let mut b: String = base.clone();
    b.push_str("/b");
    let mut c: String = base.clone();
    c.push_str("/c");
    let t1: JoinHandle<()> = thread::spawn(client, (sync::sender(&ch), a));
    let t2: JoinHandle<()> = thread::spawn(client, (sync::sender(&ch), b));
    let t3: JoinHandle<()> = thread::spawn(client, (sync::sender(&ch), c));
    let rx: Receiver<String> = sync::receiver(ch);
    let mut done: bool = false;
    while !done {
        match sync::recv(&rx) {
            Some(reply) => io::println(reply.as_str()),
            None => {
                done = true;
            }
        }
    }
    thread::join(t1);
    thread::join(t2);
    thread::join(t3);
    thread::join(server);
    Ok(())
}
"#;

/// An asynchronous operation while another thread runs: refused, not hung.
const ASYNC_THREADS: &str = r#"use std::net;
use std::sync;
use std::task;
use std::thread;

fn idle(rx: Receiver<i64>) -> () effects(thread) {
    let got: Option<i64> = sync::recv(&rx);
    drop(got);
}

async fn wait(listener: TcpListener) -> () effects(net, async, alloc) {
    let conn: Result<TcpStream, Error> = net::accept_async(&listener).await;
    drop(conn);
}

fn main() -> Result<(), Error> effects(net, thread, async, alloc) {
    let listener: TcpListener = net::listen("127.0.0.1:0")?;
    let ch: Channel<i64> = sync::channel();
    let tx: Sender<i64> = sync::sender(&ch);
    let t: JoinHandle<()> = thread::spawn(idle, sync::receiver(ch));
    task::block_on(wait(listener));
    drop(tx);
    thread::join(t);
    Ok(())
}
"#;

fn package(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ravum-detnet-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("ravum.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n"),
    )
    .unwrap();
    fs::write(dir.join("src/main.rv"), source).unwrap();
    dir
}

/// Run with a time limit: a hang is the defect under test.
fn run(dir: &Path, extra: &[&str]) -> (i32, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(dir)
        .args(extra)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("ravum-lang runs");
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let out = std::thread::spawn(move || {
        let mut text = String::new();
        out.read_to_string(&mut text).unwrap();
        text
    });
    let err = std::thread::spawn(move || {
        let mut text = String::new();
        err.read_to_string(&mut text).unwrap();
        text
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(120) {
            // SIGKILL would leave the program running: interrupt instead.
            #[cfg(unix)]
            let _ = Command::new("kill")
                .args(["-TERM", &child.id().to_string()])
                .status();
            #[cfg(not(unix))]
            let _ = child.kill();
            let _ = child.wait();
            panic!("run {extra:?} did not terminate");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    (
        status.code().unwrap_or(-1),
        out.join().unwrap(),
        err.join().unwrap(),
    )
}

/// Record and replay `dir` for each seed; returns the journals and outputs.
fn record_replay(dir: &Path, seeds: std::ops::Range<u64>) -> Vec<(String, String)> {
    seeds
        .map(|seed| {
            let journal = dir.join(format!("{seed}.rvlog"));
            let journal_arg = journal.to_string_lossy().into_owned();
            let seed_text = seed.to_string();
            let (code, recorded, err) = run(
                dir,
                &[
                    "--profile",
                    "det",
                    "--seed",
                    &seed_text,
                    "--record",
                    &journal_arg,
                ],
            );
            assert_eq!(code, 0, "record seed {seed}: {err}");
            for _ in 0..3 {
                let (code, replayed, err) =
                    run(dir, &["--profile", "det", "--replay", &journal_arg]);
                assert_eq!(code, 0, "replay seed {seed}: {err}");
                assert_eq!(replayed, recorded, "seed {seed}");
            }
            (fs::read_to_string(journal).unwrap(), recorded)
        })
        .collect()
}

#[test]
fn the_loopback_server_case_records_and_replays() {
    let case = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance/cases/run/http-loopback-server");
    let source = fs::read_to_string(case.join("src/main.rv")).unwrap();
    let dir = package("loopback", &source);
    let runs = record_replay(&dir, 0..12);
    let (code, plain, err) = run(&dir, &[]);
    assert_eq!(code, 0, "{err}");
    for (journal, output) in runs {
        assert_eq!(output, plain);
        assert!(journal.starts_with("ravum-rvlog-2\t"), "{journal}");
        assert!(journal.contains("\tdet::resume\t"), "{journal}");
    }
}

#[test]
fn several_client_threads_replay_in_the_recorded_order() {
    let dir = package("echo", ECHO);
    for (_, output) in record_replay(&dir, 0..8) {
        let mut lines: Vec<&str> = output.lines().collect();
        lines.sort_unstable();
        assert_eq!(lines, ["/a", "/a", "/b", "/b", "/c", "/c"], "{output}");
    }
}

#[test]
fn a_truncated_tampered_or_old_journal_never_replays_silently() {
    let dir = package("tamper", ECHO);
    let (text, _) = record_replay(&dir, 3..4).remove(0);
    let journal = dir.join("bad.rvlog");
    let journal_arg = journal.to_string_lossy().into_owned();
    let replay = |content: &str| {
        fs::write(&journal, content).unwrap();
        run(&dir, &["--profile", "det", "--replay", &journal_arg])
    };
    let lines: Vec<&str> = text.lines().collect();
    let join = |lines: &[&str]| lines.join("\n") + "\n";

    // Truncated after any line, or inside the last one.
    for keep in [1, 2, lines.len() / 2, lines.len() - 1] {
        let (code, _, err) = replay(&join(&lines[..keep]));
        assert_eq!(code, 1, "{keep} lines: {err}");
        assert!(err.contains("replay diverged"), "{err}");
    }
    let (code, _, err) = replay(&text[..text.len() - 3]);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("truncated"), "{err}");

    // A resume moved to another thread or another decision; a result given to
    // another thread.
    let resume = lines
        .iter()
        .position(|l| l.contains("\tdet::resume\t"))
        .expect("a resume");
    let result = lines
        .iter()
        .position(|l| l.contains("\thttp::get\t"))
        .expect("a result");
    for (line, field, value) in [(resume, 1, "99"), (resume, 3, "999999"), (result, 1, "0")] {
        let mut fields: Vec<&str> = lines[line].split('\t').collect();
        fields[field] = value;
        let edited = fields.join("\t");
        let mut copy = lines.clone();
        copy[line] = &edited;
        let (code, _, err) = replay(&join(&copy));
        assert_eq!(code, 1, "{edited}: {err}");
        assert!(err.contains("replay diverged"), "{err}");
    }

    let (code, out, err) = replay(&text.replacen("ravum-rvlog-2", "ravum-rvlog-1", 1));
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("old format ravum-rvlog-1"), "{err}");
    assert!(out.is_empty(), "{out}");
}

#[test]
fn an_async_operation_with_several_threads_is_refused_not_hung() {
    let dir = package("async-threads", ASYNC_THREADS);
    let journal = dir.join("a.rvlog").to_string_lossy().into_owned();
    let (code, _, err) = run(&dir, &["--profile", "det", "--record", &journal]);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("while several threads run"), "{err}");
}
