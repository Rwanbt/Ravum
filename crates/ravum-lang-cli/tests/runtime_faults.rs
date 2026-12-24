//! Command-line behaviour on inputs that used to panic or report a false
//! success: non-UTF-8 arguments, a full stdout, an unknown help topic, a
//! journal of a program without input, and DSP blocks.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn package(name: &str, file: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ravum-faults-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("ravum.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n"),
    )
    .unwrap();
    fs::write(dir.join("src").join(file), source).unwrap();
    dir
}

fn lang() -> Command {
    Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

const BLOCK: &str = "struct State { z1: f32, z2: f32 }\n\n\
    pub fn process_sample(state: &mut State, input: f32) -> f32 effects() {\n    \
    state.z1 = input;\n    input\n}\n";

#[test]
fn an_unknown_help_topic_is_a_usage_error() {
    let out = lang().args(["help", "unknownthing"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    assert!(lang()
        .args(["help", "dev"])
        .output()
        .unwrap()
        .status
        .success());
}

#[cfg(unix)]
#[test]
fn a_non_utf8_argument_is_reported_by_the_cli_and_by_the_program() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let bad = OsStr::from_bytes(b"\xff");
    let out = lang().arg("check").arg(bad).output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    assert!(!text(&out).contains("panicked"), "{}", text(&out));

    let dir = package(
        "argv",
        "main.rv",
        "use std::env;\n\nfn main() -> () effects(io, alloc) {\n    let n = env::args().len();\n}\n",
    );
    let out = lang()
        .arg("run")
        .arg(&dir)
        .arg("--")
        .arg(bad)
        .output()
        .unwrap();
    assert!(!out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("non-UTF-8 argument"), "{}", text(&out));
    assert!(!text(&out).contains("Result::unwrap"), "{}", text(&out));
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn a_full_stdout_fails_without_a_panic() {
    use std::process::Stdio;
    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let out = lang()
        .arg("--version")
        .stdout(Stdio::from(full))
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(!text(&out).contains("panicked"), "{}", text(&out));
}

#[test]
fn a_program_without_input_records_a_journal_that_replays() {
    let dir = package("noinput", "main.rv", "fn main() -> () effects() {}\n");
    let journal = dir.join("run.rvlog");
    for flag in ["--record", "--replay"] {
        let out = lang()
            .arg("run")
            .arg(&dir)
            .args(["--profile", "det", flag])
            .arg(&journal)
            .output()
            .unwrap();
        assert!(out.status.success(), "{flag}: {}", text(&out));
        assert!(fs::read_to_string(&journal)
            .unwrap()
            .starts_with("ravum-rvlog-2"));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_dsp_block_of_a_library_package_is_a_cdylib() {
    let dir = package("libblock", "lib.rv", BLOCK);
    let out = lang()
        .args(["build", "--emit", "dsp-block"])
        .arg(&dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    let built = dir.join(".ravum/lib").join(format!(
        "{}libblock{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    ));
    // Not the `ar` archive of an `rlib` under a library's name.
    let artifact = fs::read(&built).unwrap();
    assert!(!artifact.starts_with(b"!<arch>"), "{}", text(&out));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn watch_jit_runs_a_named_dsp_entry_and_refuses_a_parameterized_one() {
    let source = format!("{BLOCK}\nfn gain(x: f32) -> f32 effects() {{\n    x\n}}\n");
    let dir = package("watchentry", "lib.rv", &source);
    for (entry, expected) in [
        ("process_sample", "samples, peak"),
        ("gain", "refused: entry `gain` takes parameters"),
    ] {
        let out = lang()
            .arg("watch")
            .arg(&dir)
            .args(["--backend", "jit", "--entry", entry, "--max-rebuilds", "0"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{entry}: {}", text(&out));
        assert!(text(&out).contains(expected), "{entry}: {}", text(&out));
    }
    fs::remove_dir_all(dir).unwrap();
}
