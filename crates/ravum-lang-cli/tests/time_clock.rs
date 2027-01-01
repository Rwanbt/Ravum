//! STD-23: the clocks and `sleep_ms` on the three engines, the virtual clock
//! of `det`, record and replay, and `wasm32-wasip1`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host, Host, HostVal, StdHost, DEFAULT_STEPS};
use ravum_lang_ir::ir::HostTable;

/// Real clocks: a sleep advances both, and counts against a timeout.
const REAL: &str = include_str!("../../../conformance/cases/run/time-clocks/src/main.rv");

/// Sleeps past the end of the virtual clock, which must stop there.
const SATURATE: &str = r#"use std::io;
use std::task;
use std::time;

async fn naps() -> bool {
    time::sleep_ms(5);
    time::sleep_ms(18446744073709551615);
    return true;
}

async fn bounded() -> bool {
    let late = task::timeout(10, naps()).await;
    return late.is_none();
}

fn main() {
    io::println(task::block_on(bounded()).to_string().as_str());
    io::println(time::monotonic_ms().to_string().as_str());
}
"#;

/// Sleeps for as long as the environment says.
const FROM_ENV: &str = r#"use std::env;
use std::io;
use std::time;

fn main() -> Result<(), Error> effects(io, alloc, nondet) {
    let ms = env::var("RV_NAP_MS")?.parse_i64()?;
    time::sleep_ms(ms as u64);
    io::println(ms.to_string().as_str());
    return Ok(());
}
"#;

/// A host that accepts a sleep without waiting.
struct NoWait(StdHost, u32);

impl Host for NoWait {
    fn retained_words(&self, root: &mut dyn FnMut(u64)) {
        self.0.retained_words(root);
    }

    fn table(&self) -> &HostTable {
        self.0.table()
    }

    fn call(&mut self, op: u32, args: Vec<HostVal>) -> Result<HostVal, String> {
        if op == self.1 {
            return Ok(HostVal::Unit);
        }
        self.0.call(op, args)
    }
}

fn no_wait() -> NoWait {
    let host = StdHost::new(vec![]);
    let op = host
        .table()
        .ops
        .iter()
        .position(|op| op.name == "std::time::sleep_ms")
        .unwrap();
    NoWait(host, op as u32)
}

/// The digest of one argument in a journal (FNV-1a 64, then a 0 byte).
fn digest(arg: &str) -> String {
    let hash = arg
        .bytes()
        .chain([0])
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{hash:016x}")
}

/// Prints the clocks themselves, to compare two runs.
const READINGS: &str = r#"use std::io;
use std::time;

fn main() -> () effects(io, alloc, nondet) {
    let a = time::monotonic_ms();
    let w = time::now_ms();
    time::sleep_ms(1500);
    let b = time::monotonic_ms();
    io::println(a.to_string().as_str());
    io::println(w.to_string().as_str());
    io::println((b - a).to_string().as_str());
}
"#;

fn package(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rv-time-{name}-{}", std::process::id()));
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

fn run(pkg: &Path, flags: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(pkg)
        .args(flags)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn a_sleep_is_seen_by_the_clocks_and_timeouts_on_three_engines() {
    let expected = "true\ntrue\ntrue\n";
    let pkg = package("real", REAL);
    assert_eq!(run(&pkg, &[]), expected, "publication");

    let ir = compile_source(REAL).unwrap();
    let mut host = StdHost::new(vec![]);
    let (result, out) = run_with_host(&ir, "main", DEFAULT_STEPS, &mut host);
    assert!(format!("{result:?}").starts_with("Value"), "{result:?}");
    assert_eq!(out.stdout, expected, "interpreter");

    let mut host = StdHost::new(vec![]);
    let (result, out) = ravum_lang_jit::compile(&ir).unwrap().run_with_host(
        "main",
        ravum_lang_jit::DEFAULT_FUEL,
        &mut host,
    );
    assert!(format!("{result:?}").starts_with("Value"), "{result:?}");
    assert_eq!(out.stdout, expected, "JIT");
    let _ = fs::remove_dir_all(pkg);
}

#[test]
fn det_uses_a_virtual_clock_and_replay_serves_the_recorded_time() {
    let pkg = package("det", READINGS);
    assert_eq!(run(&pkg, &["--profile", "det"]), "0\n0\n1500\n");

    let journal = pkg.join("journal");
    let journal = journal.to_str().unwrap();
    let recorded = run(&pkg, &["--profile", "det", "--record", journal]);
    let lines: Vec<u64> = recorded.lines().map(|l| l.parse().unwrap()).collect();
    assert!(
        lines[1] > 1_000_000_000_000 && lines[2] >= 1500,
        "{recorded}"
    );

    assert_eq!(
        run(&pkg, &["--profile", "det", "--replay", journal]),
        recorded
    );
    let _ = fs::remove_dir_all(pkg);
}

/// Replay must not wait: the journal is rewritten to hold a sleep of about
/// three hundred years, which only a replay that waits for none can finish.
#[test]
fn replay_waits_for_no_recorded_sleep() {
    let pkg = package("nap", FROM_ENV);
    let journal = pkg.join("journal");
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(["run"])
        .arg(&pkg)
        .args(["--profile", "det", "--record"])
        .arg(&journal)
        .env("RV_NAP_MS", "1")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1\n");

    let huge = "9000000000000";
    let recorded = fs::read_to_string(&journal).unwrap();
    let edited = recorded
        .replace("\tok:1\n", &format!("\tok:{huge}\n"))
        .replace(&digest("1"), &digest(huge));
    assert_ne!(edited, recorded);
    fs::write(&journal, edited).unwrap();

    let (done, replayed) = mpsc::channel();
    let dir = pkg.clone();
    std::thread::spawn(move || {
        let journal = dir.join("journal");
        let flags = ["--profile", "det", "--replay", journal.to_str().unwrap()];
        done.send(run(&dir, &flags)).unwrap();
    });
    let replayed = replayed
        .recv_timeout(Duration::from_secs(300))
        .expect("replay waited for the recorded sleep");
    assert_eq!(replayed, format!("{huge}\n"));
    let _ = fs::remove_dir_all(pkg);
}

#[test]
fn the_virtual_clock_saturates_on_three_engines() {
    let pkg = package("saturate", SATURATE);
    let max = u64::MAX;
    assert_eq!(
        run(&pkg, &["--profile", "det"]),
        format!("true\n{max}\n"),
        "publication"
    );

    // The dev engines read a real monotonic clock; their virtual one is the
    // clock of `task::timeout`, which must expire and not wrap or overflow.
    let ir = compile_source(SATURATE).unwrap();
    let (result, out) = run_with_host(&ir, "main", DEFAULT_STEPS, &mut no_wait());
    assert!(format!("{result:?}").starts_with("Value"), "{result:?}");
    assert!(
        out.stdout.starts_with("true\n"),
        "interpreter: {}",
        out.stdout
    );

    let (result, out) = ravum_lang_jit::compile(&ir).unwrap().run_with_host(
        "main",
        ravum_lang_jit::DEFAULT_FUEL,
        &mut no_wait(),
    );
    assert!(format!("{result:?}").starts_with("Value"), "{result:?}");
    assert!(out.stdout.starts_with("true\n"), "JIT: {}", out.stdout);
    let _ = fs::remove_dir_all(pkg);
}

#[test]
fn the_clocks_build_and_run_on_wasm32_wasip1() {
    let pkg = package("wasm", REAL);
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(&pkg)
        .args(["--target", "wasm32-wasip1"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() && (text.contains("E-CLI-WASM-RUNTIME") || text.contains("E0463")) {
        eprintln!("SKIP: no wasm runtime or target: {text}");
        return;
    }
    assert!(out.status.success(), "{text}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "true\ntrue\ntrue\n");
    let _ = fs::remove_dir_all(pkg);
}
