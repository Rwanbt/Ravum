//! Every row of `skills/ravum/references/errors.md` is backed by two programs:
//! `seen.rv` must make `ravum-lang check --json` emit the row's code, and
//! `write.rv` must pass `check` with no diagnostic at all. A fix that stops
//! compiling, or a code the checker no longer emits, fails here.

use std::path::{Path, PathBuf};
use std::process::Command;

fn refs_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/ravum/references")
}

fn check(file: &Path, extra: &[String]) -> (i32, serde_json::Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("check")
        .arg(file)
        .arg("--json")
        .args(extra)
        .output()
        .expect("run ravum-lang check");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("{}: stdout is not JSON ({e})", file.display()));
    (output.status.code().unwrap_or(-1), json)
}

fn codes(json: &serde_json::Value) -> Vec<String> {
    json["diagnostics"]
        .as_array()
        .expect("diagnostics array")
        .iter()
        .map(|d| d["code"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn every_error_table_example_emits_its_code_and_its_fix_checks_clean() {
    let refs = refs_dir();
    let fixes: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(refs.join("error_fixes.json")).expect("read error_fixes.json"),
    )
    .expect("error_fixes.json is JSON");
    let entries = fixes["entries"].as_array().expect("entries");
    assert!(!entries.is_empty(), "error table has no entries");
    let mut failures = Vec::new();
    for entry in entries {
        let code = entry["code"].as_str().expect("code");
        let extra: Vec<String> = entry["check_args"]
            .as_array()
            .map(|a| a.iter().map(|v| v.as_str().unwrap().to_owned()).collect())
            .unwrap_or_default();
        let dir = refs.join("examples").join(code);

        let (_, seen) = check(&dir.join("seen.rv"), &extra);
        let seen_codes = codes(&seen);
        if !seen_codes.iter().any(|c| c == code) {
            failures.push(format!(
                "{code}: seen.rv emitted {seen_codes:?}, not {code}"
            ));
        }

        let (status, write) = check(&dir.join("write.rv"), &extra);
        let write_codes = codes(&write);
        if status != 0 || !write_codes.is_empty() {
            failures.push(format!(
                "{code}: write.rv exit {status}, diagnostics {write_codes:?}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "error table examples:\n{}",
        failures.join("\n")
    );
}
