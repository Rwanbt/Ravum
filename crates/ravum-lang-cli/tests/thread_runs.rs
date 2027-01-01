//! Threads end to end through the binary: a failed test with a thread ends,
//! and the `examples/kv-server` package runs.
//!
//! Every run has a time limit: the defect under test is a run that never ends.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Far above a build and a run; only a hang reaches it.
const LIMIT: Duration = Duration::from_secs(180);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!("ravum-threads-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(path.join("src")).expect("create temp dir");
        Self(path)
    }

    fn package(tag: &str, manifest: &str, source: &str) -> Self {
        let dir = Self::new(tag);
        fs::write(dir.0.join("ravum.toml"), manifest).expect("write manifest");
        fs::write(dir.0.join("src/main.rv"), source).expect("write source");
        dir
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Exit code and standard output of `ravum-lang <args> <dir>`.
fn cli(args: &[&str], dir: &Path) -> (i32, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(args)
        .arg(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("run ravum-lang");
    let mut pipe = child.stdout.take().expect("piped stdout");
    let reader = std::thread::spawn(move || {
        let mut out = String::new();
        let _ = pipe.read_to_string(&mut out);
        out
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait for ravum-lang") {
            break status;
        }
        if start.elapsed() > LIMIT {
            let _ = child.kill();
            panic!("`ravum-lang {args:?}` did not end in {LIMIT:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let out = reader.join().expect("read stdout");
    (status.code().unwrap_or(-1), out)
}

const BOOM: &str = "use std::sync;
use std::thread;

fn boom(n: i64) -> i64 effects(panic) {
    panic(\"boom in thread\");
}

fn waits(q: Receiver<i64>) -> i64 effects(thread) {
    match sync::recv(&q) {
        Some(v) => v,
        None => 0,
    }
}

fn main() -> () {}

test fn joined() {
    let h = thread::spawn(boom, 1);
    assert_eq(thread::join(h), 1);
}

test fn joined_while_a_peer_waits() {
    let c: Channel<i64> = sync::channel();
    let s = sync::sender(&c);
    let w = thread::spawn(waits, sync::receiver(c));
    let h = thread::spawn(boom, 1);
    let _n = thread::join(h);
    let _ = sync::send(&s, 1);
    let _m = thread::join(w);
}

test fn never_joined() {
    let _h = thread::spawn(boom, 1);
}

test fn after_them() {}
";

#[test]
fn a_test_with_a_panicking_thread_fails_and_the_run_ends() {
    let package = TempDir::package(
        "boom",
        "[package]\nname = \"boom\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
        BOOM,
    );
    for args in [&["test"][..], &["test", "--profile", "det"]] {
        let (code, out) = cli(args, &package.0);
        assert_eq!(code, 1, "{args:?}\n{out}");
        for name in ["joined", "joined_while_a_peer_waits", "never_joined"] {
            assert!(out.contains(&format!("test {name} ... FAILED")), "{out}");
        }
        assert_eq!(out.matches("panicked: boom in thread").count(), 3, "{out}");
        assert_eq!(out.matches("--> src/main.rv:5").count(), 3, "{out}");
        assert!(out.contains("test after_them ... ok"), "{out}");
    }
}

#[test]
fn the_kv_server_example_runs_and_passes_its_test() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/kv-server");
    let read = |name: &str| fs::read_to_string(example.join(name)).expect("read the example");
    // A copy, so that `.ravum/` is not written in the working tree.
    let package = TempDir::package("kv", &read("ravum.toml"), &read("src/main.rv"));
    let (code, out) = cli(&["run"], &package.0);
    assert_eq!(code, 0, "{out}");
    assert_eq!(
        out,
        "apple = 1\nfig = 2\napple = 4\nbanana = 4\nfig = 7\napple = 10\n\
         worker 1 served 3\nworker 2 served 0\nworker 3 served 3\n"
    );
    for args in [&["test"][..], &["test", "--profile", "det"]] {
        let (code, out) = cli(args, &package.0);
        assert_eq!(code, 0, "{args:?}\n{out}");
    }
}
