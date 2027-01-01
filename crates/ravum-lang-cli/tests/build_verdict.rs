//! Build verdict (`<artifact>.verdict.json`): the trusted base of a build.
//!
//! Positive and negative tests on the real `ravum-lang` binary:
//! * without `extern`/`unsafe` → empty assumption and unsafe lists;
//! * with `extern "C"` → the function is listed as an unverified assumption
//!   and its `unsafe` site is listed;
//! * contracts are listed as `runtime-checked`;
//! * the status is never `proved`;
//! * two builds of one snapshot produce byte-identical verdicts;
//! * a failing build leaves the previous verdict untouched, and no temporary
//!   file is left next to it (atomic publication, like the artifact).

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "ravum-build-verdict-{tag}-{}-{}-{nanos}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn package(temp: &TempDir, name: &str, source: &str) -> PathBuf {
    let dir = temp.0.join(name);
    fs::create_dir_all(dir.join("src")).expect("create package");
    fs::write(
        dir.join("ravum.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n"),
    )
    .expect("write manifest");
    fs::write(dir.join("src/main.rv"), source).expect("write source");
    dir
}

fn build(dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(["build", "."])
        .current_dir(dir)
        .output()
        .expect("run ravum-lang")
}

fn build_ok(dir: &Path) {
    let output = build(dir);
    assert!(
        output.status.success(),
        "build must succeed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("verdict: "),
        "build must print the verdict path"
    );
}

fn verdict_path(dir: &Path, name: &str) -> PathBuf {
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    dir.join(".ravum/bin").join(format!("{file}.verdict.json"))
}

fn verdict(dir: &Path, name: &str) -> Value {
    let text = fs::read_to_string(verdict_path(dir, name)).expect("read verdict");
    serde_json::from_str(&text).expect("verdict is JSON")
}

fn assert_never_proved(v: &Value) {
    assert_eq!(v["schema_version"], 1);
    assert_eq!(v["proved"], false);
    let status = v["status"].as_str().expect("status");
    assert!(!status.to_lowercase().contains("proved") || status.starts_with("unproved"));
    assert_ne!(status, "proved");
}

const PLAIN: &str = "use std::io;\nfn main() {\n    io::println(\"hi\");\n}\n";

const FFI: &str = "use std::io;\nextern \"C\" {\n    fn abs(x: i32) -> i32;\n}\n\nfn main() {\n    let value = unsafe { abs(-3) };\n    io::println(&value.to_string());\n}\n";

const CONTRACT: &str = "use std::io;\nfn half(x: i32) -> i32\n    requires x >= 0\n    ensures result >= 0\n{\n    x / 2\n}\n\nfn main() {\n    io::println(&half(4).to_string());\n}\n";

#[test]
fn without_extern_lists_no_assumption_and_no_unsafe_site() {
    let temp = TempDir::new("plain");
    let dir = package(&temp, "plain", PLAIN);
    build_ok(&dir);
    let v = verdict(&dir, "plain");
    assert_never_proved(&v);
    assert_eq!(v["assumptions"]["extern_functions"], serde_json::json!([]));
    assert_eq!(v["unsafe_sites"], serde_json::json!([]));
    assert_eq!(v["status"], "unproved-runtime-checked");
    assert_eq!(v["effect_profile"], "core");
    assert_eq!(v["backend"]["kind"], "rustc");
    assert!(v["build"]["identity"]
        .as_str()
        .unwrap()
        .starts_with("sha256:"));
    assert!(v["toolchain"]["rustc"].as_str().is_some());
    assert!(v["toolchain"]["ravum_lang"].as_str().is_some());
}

#[test]
fn extern_function_is_listed_as_unverified_assumption() {
    let temp = TempDir::new("ffi");
    let dir = package(&temp, "ffi", FFI);
    build_ok(&dir);
    let v = verdict(&dir, "ffi");
    assert_never_proved(&v);
    let externs = v["assumptions"]["extern_functions"].as_array().unwrap();
    assert_eq!(externs.len(), 1, "{v:#}");
    assert_eq!(externs[0]["symbol"], "abs");
    assert_eq!(externs[0]["abi"], "C");
    assert_eq!(externs[0]["kind"], "assumption");
    assert_eq!(externs[0]["verification"], "unverified");
    assert_eq!(externs[0]["location"]["file"], "src/main.rv");
    assert_eq!(externs[0]["location"]["line"], 3);
    let sites = v["unsafe_sites"].as_array().unwrap();
    assert_eq!(sites.len(), 1, "{v:#}");
    assert_eq!(sites[0]["location"]["line"], 7);
    assert_eq!(v["status"], "unproved-with-assumptions");
}

#[test]
fn contracts_are_runtime_checked_never_proved() {
    let temp = TempDir::new("contract");
    let dir = package(&temp, "contract", CONTRACT);
    build_ok(&dir);
    let v = verdict(&dir, "contract");
    assert_never_proved(&v);
    let contracts = v["contracts"].as_array().unwrap();
    let ids: Vec<&str> = contracts
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["half#ensures.0", "half#requires.0"]);
    for contract in contracts {
        assert_eq!(contract["verification"], "runtime-checked");
    }
}

#[test]
fn two_builds_produce_byte_identical_verdicts() {
    let temp = TempDir::new("det");
    let dir = package(&temp, "det", FFI);
    build_ok(&dir);
    let first = fs::read(verdict_path(&dir, "det")).unwrap();
    build_ok(&dir);
    let second = fs::read(verdict_path(&dir, "det")).unwrap();
    assert_eq!(first, second, "verdict must be deterministic");
    // A second package directory with the same sources: identical too
    // (no absolute path, no timestamp).
    let other = TempDir::new("det2");
    let dir2 = package(&other, "det", FFI);
    build_ok(&dir2);
    assert_eq!(first, fs::read(verdict_path(&dir2, "det")).unwrap());
}

#[test]
fn failing_build_keeps_previous_verdict_and_leaves_no_temporary() {
    let temp = TempDir::new("fail");
    let dir = package(&temp, "fail", PLAIN);
    build_ok(&dir);
    let before = fs::read(verdict_path(&dir, "fail")).unwrap();
    fs::write(
        dir.join("src/main.rv"),
        "fn main() {\n    let x: i32 = \"no\";\n}\n",
    )
    .unwrap();
    let output = build(&dir);
    assert!(!output.status.success(), "a type error must fail the build");
    assert_eq!(before, fs::read(verdict_path(&dir, "fail")).unwrap());
    let leftovers: Vec<_> = fs::read_dir(dir.join(".ravum/bin"))
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.contains(".tmp-"))
        .collect();
    assert!(leftovers.is_empty(), "temporary files left: {leftovers:?}");
}
