//! STD-23: the clocks and `sleep_ms` on the three engines, the virtual clock
//! of `det`, record and replay, and `wasm32-wasip1`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host, StdHost, DEFAULT_STEPS};

/// Real clocks: a sleep advances both, and counts against a timeout.
const REAL: &str = include_str!("../../../conformance/cases/run/time-clocks/src/main.rv");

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

    // The same build again: only the sleep could take this long.
    let started = Instant::now();
    assert_eq!(
        run(&pkg, &["--profile", "det", "--replay", journal]),
        recorded
    );
    assert!(started.elapsed().as_millis() < 1500, "replay waited");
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
