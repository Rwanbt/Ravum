//! `ravum-lang watch --backend jit`: continuous compilation on the native
//! backend, per-function recompilation, fail-closed activation.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

fn package(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rv-watch-jit-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), src).unwrap();
    dir
}

fn spawn(args: &[&str]) -> (Child, Receiver<String>) {
    spawn_with(args, &[])
}

fn spawn_with(args: &[&str], envs: &[(&str, &str)]) -> (Child, Receiver<String>) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(args)
        .env_remove("RAVUM_WATCH_TIMINGS")
        .envs(envs.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let out = child.stdout.take().unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    (child, rx)
}

/// Lines up to and including the first one containing `needle`.
fn until(rx: &Receiver<String>, needle: &str) -> Vec<String> {
    let mut seen = Vec::new();
    loop {
        match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(l) => {
                let hit = l.contains(needle);
                seen.push(l);
                if hit {
                    return seen;
                }
            }
            // Distinguish a slow child from one whose stdout closed (it
            // exited, or could not start: e.g. its binary was being
            // rewritten by a concurrent build).
            Err(e) => panic!(
                "{} waiting for `{needle}`; got:\n{}",
                match e {
                    std::sync::mpsc::RecvTimeoutError::Timeout => "timed out",
                    std::sync::mpsc::RecvTimeoutError::Disconnected =>
                        "the child's stdout closed (child exited)",
                },
                seen.join("\n")
            ),
        }
    }
}

fn edit(file: &Path, from: &str, to: &str) {
    // Make sure the modification time moves even on coarse file systems.
    std::thread::sleep(Duration::from_millis(30));
    let text = std::fs::read_to_string(file).unwrap();
    assert!(text.contains(from), "`{from}` not in source");
    // Publish a complete file in one rename: a watcher must never observe the
    // transient empty/truncated file produced by `write` on the same path.
    let tmp = file.with_extension("rv.tmp");
    std::fs::write(&tmp, text.replacen(from, to, 1)).unwrap();
    std::fs::rename(&tmp, file).unwrap();
}

const PROGRAM: &str = "fn square(x: i64) -> i64 effects() {\n    return x * x;\n}\n\nfn offset() -> i64 effects() {\n    return 1;\n}\n\nfn check() -> i64 effects() {\n    return square(6) + offset();\n}\n";

#[test]
fn watch_jit_prints_stage_times_only_when_asked() {
    for (name, envs, wanted) in [
        ("timings-on", &[("RAVUM_WATCH_TIMINGS", "1")][..], true),
        ("timings-off", &[][..], false),
    ] {
        let dir = package(name, PROGRAM);
        let file = dir.join("src/main.rv");
        let (mut child, rx) = spawn_with(
            &[
                "watch",
                "--backend",
                "jit",
                "--entry",
                "check",
                "--max-rebuilds",
                "1",
                dir.to_str().unwrap(),
            ],
            envs,
        );
        until(&rx, "check() -> ");
        edit(&file, "return 1;", "return 2;");
        let mut seen = until(&rx, "check() -> ");
        assert!(child.wait().unwrap().success());
        while let Ok(line) = rx.recv_timeout(Duration::from_secs(5)) {
            seen.push(line);
        }
        let line = seen.iter().find(|l| l.contains("timings_ms:"));
        assert_eq!(line.is_some(), wanted, "{seen:?}");
        if let Some(line) = line {
            for stage in ["load=", "check=", "lower=", "publish=", "adopt=", "run="] {
                assert!(line.contains(stage), "{line}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn watch_jit_recompiles_only_the_edited_function_and_keeps_the_last_good_version() {
    let dir = package("basic", PROGRAM);
    let file = dir.join("src/main.rv");
    let (mut child, rx) = spawn(&[
        "watch",
        "--backend",
        "jit",
        "--entry",
        "check",
        "--max-rebuilds",
        "4",
        dir.to_str().unwrap(),
    ]);
    until(&rx, "check() -> value i64 37");

    edit(&file, "return 1;", "return 2;");
    let lines = until(&rx, "check() -> ");
    assert!(
        lines
            .iter()
            .any(|l| l.contains("1 recompiled (offset), 2 reused")),
        "{lines:?}"
    );
    assert!(lines.last().unwrap().ends_with("value i64 38"), "{lines:?}");
    // T13: the check reused `square` (before the change); `offset` and
    // `check` (from the change on) were checked again.
    assert!(
        lines
            .iter()
            .any(|l| l == "[ravum] check: 1 bodies reused, 2 checked"),
        "{lines:?}"
    );

    // Negative: an ill-typed edit is reported, nothing is activated.
    edit(&file, "return 2;", "return true;");
    let lines = until(&rx, "previous version kept");
    let diags = until(&rx, "E-TYP");
    assert!(
        diags
            .iter()
            .any(|l| l.contains("main.rv:6:12: E-TYP-MISMATCH")),
        "{diags:?}"
    );
    assert!(
        !lines.iter().chain(&diags).any(|l| l.contains("E-TYP-MAIN")),
        "spurious binary diagnostics"
    );

    // Negative: a construct the IR does not cover is refused, nothing activated.
    edit(
        &file,
        "return true;",
        "let v: f64 = -3.5;\n    return v.round() as i64;",
    );
    until(
        &rx,
        "not supported by the jit backend: method call `.round()`",
    );

    // Recovery: the next good edit compiles from the last good version.
    edit(
        &file,
        "let v: f64 = -3.5;\n    return v.round() as i64;",
        "return 3;",
    );
    let lines = until(&rx, "check() -> ");
    assert!(lines.last().unwrap().ends_with("value i64 39"), "{lines:?}");
    assert!(child.wait().unwrap().success());
}

#[test]
fn watch_jit_drives_a_dsp_block_and_refuses_a_state_schema_change() {
    let src = "struct State {\n    z1: f32,\n    z2: f32,\n}\n\nfn init() -> State effects() {\n    return State { z1: 0.0, z2: 0.0 };\n}\n\nfn gain() -> f32 effects() {\n    return 0.5;\n}\n\nfn process_sample(state: &mut State, input: f32) -> f32 effects() {\n    let y = input * gain() + state.z1 * 0.5;\n    state.z1 = y;\n    return y;\n}\n";
    let dir = package("dsp", src);
    let file = dir.join("src/main.rv");
    let (mut child, rx) = spawn(&[
        "watch",
        "--backend",
        "jit",
        "--max-rebuilds",
        "2",
        dir.to_str().unwrap(),
    ]);
    until(&rx, "process_sample: 4096 samples");
    edit(&file, "return 0.5;", "return 0.25;");
    let lines = until(&rx, "process_sample: 4096 samples");
    assert!(
        lines.iter().any(|l| l.contains("1 recompiled (gain)")),
        "{lines:?}"
    );
    // Negative: same program, wider `State` (struct and `init` changed in one
    // save): the checker accepts it, the schema check refuses it (HR-1.3).
    std::thread::sleep(Duration::from_millis(30));
    let wider = std::fs::read_to_string(&file)
        .unwrap()
        .replacen("    z2: f32,\n}", "    z2: f32,\n    z3: f32,\n}", 1)
        .replacen(
            "State { z1: 0.0, z2: 0.0 }",
            "State { z1: 0.0, z2: 0.0, z3: 0.0 }",
            1,
        );
    std::fs::write(&file, wider).unwrap();
    let lines = until(&rx, "previous version kept");
    assert!(
        lines
            .last()
            .unwrap()
            .contains("refused: state schema changed"),
        "{lines:?}"
    );
    assert!(child.wait().unwrap().success());
}

/// DEC-1225-10: what `check --dsp-block` refuses is a warning in `watch`, on
/// the first load and on an incremental edit; the version runs anyway.
#[test]
fn watch_jit_warns_about_what_check_dsp_block_would_refuse() {
    let clean = "struct State {\n    z1: f32,\n    z2: f32,\n}\n\nfn down(n: i64) -> i64 effects() {\n    return n;\n}\n\nfn process_sample(state: &mut State, input: f32) -> f32 effects() {\n    state.z1 = input * 0.5;\n    return state.z1 + (down(0) as f32);\n}\n";
    let dir = package("dsp_warn", clean);
    // A library root, as a DSP block has no `main`.
    let file = dir.join("src/lib.rv");
    std::fs::rename(dir.join("src/main.rv"), &file).unwrap();
    let (mut child, rx) = spawn(&[
        "watch",
        "--backend",
        "jit",
        "--max-rebuilds",
        "2",
        dir.to_str().unwrap(),
    ]);
    until(&rx, "process_sample: 4096 samples");
    std::thread::sleep(Duration::from_millis(30));
    edit(
        &file,
        "return n;",
        "if n > 0 {\n        return down(n - 1);\n    }\n    return n;",
    );
    // Nothing was said about the clean first version.
    let lines = until(&rx, "E-RT-RECURSION");
    assert!(
        !lines[..lines.len() - 3]
            .iter()
            .any(|l| l.contains("warning:")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("4096 samples")),
        "the version is active: {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("will refuse it")),
        "{lines:?}"
    );
    std::thread::sleep(Duration::from_millis(30));
    edit(&file, "return down(n - 1);", "return 0;");
    let lines = until(&rx, "4096 samples");
    assert!(child.wait().unwrap().success());
    let rest: Vec<String> = rx.iter().collect();
    assert!(
        !rest.iter().any(|l| l.contains("warning:")),
        "{lines:?} {rest:?}"
    );
}

#[test]
fn watch_jit_refuses_an_incompatible_entry_change() {
    let dir = package("entry", PROGRAM);
    let file = dir.join("src/main.rv");
    let (mut child, rx) = spawn(&[
        "watch",
        "--backend",
        "jit",
        "--entry",
        "check",
        "--max-rebuilds",
        "1",
        dir.to_str().unwrap(),
    ]);
    until(&rx, "check() -> value i64 37");
    edit(
        &file,
        "fn check() -> i64 effects() {\n    return square(6) + offset();",
        "fn check() -> bool effects() {\n    return square(6) > offset();",
    );
    let lines = until(&rx, "previous version kept");
    assert!(
        lines
            .last()
            .unwrap()
            .contains("refused: entry `check` changed signature"),
        "{lines:?}"
    );
    assert!(child.wait().unwrap().success());
}

#[test]
fn watch_jit_shows_what_main_prints_and_follows_an_edit() {
    let src = "use std::io;\nfn label() -> i64 effects() {\n    return 41;\n}\n\nfn main() -> () effects(io, alloc) {\n    io::print(\"total=\");\n    io::println(&(label() + 1).to_string());\n}\n";
    let dir = package("prints", src);
    let file = dir.join("src/main.rv");
    let (mut child, rx) = spawn(&[
        "watch",
        "--backend",
        "jit",
        "--max-rebuilds",
        "1",
        dir.to_str().unwrap(),
    ]);
    let lines = until(&rx, "main() -> value () ()");
    assert!(lines.iter().any(|l| l == "total=42"), "{lines:?}");
    edit(&file, "return 41;", "return 99;");
    let lines = until(&rx, "main() -> value () ()");
    assert!(lines.iter().any(|l| l == "total=100"), "{lines:?}");
    assert!(
        lines.iter().any(|l| l.contains("1 recompiled (label)")),
        "{lines:?}"
    );
    assert!(child.wait().unwrap().success());
}

#[test]
fn watch_jit_migrates_a_wider_state_with_migrate() {
    let v1 = "struct State {\n    z1: f32,\n}\n\nfn init() -> State effects() {\n    return State { z1: 0.0 };\n}\n\nfn process_sample(state: &mut State, input: f32) -> f32 effects() {\n    let y = input * 0.5 + state.z1 * 0.5;\n    state.z1 = y;\n    return y;\n}\n";
    let v2 = "struct Before {\n    z1: f32,\n}\n\nstruct State {\n    z1: f32,\n    gain: f32,\n}\n\nfn init() -> State effects() {\n    return State { z1: 0.0, gain: 1.0 };\n}\n\nfn migrate(old: Before) -> State effects() {\n    return State { z1: old.z1, gain: 2.0 };\n}\n\nfn process_sample(state: &mut State, input: f32) -> f32 effects() {\n    let y = input * 0.5 + state.z1 * 0.5;\n    state.z1 = y;\n    return y * state.gain;\n}\n";
    let dir = package("migrate", v1);
    let file = dir.join("src/main.rv");
    let (mut child, rx) = spawn(&[
        "watch",
        "--backend",
        "jit",
        "--max-rebuilds",
        "1",
        dir.to_str().unwrap(),
    ]);
    until(&rx, "process_sample: 4096 samples");
    std::thread::sleep(Duration::from_millis(30));
    std::fs::write(&file, v2).unwrap();
    let lines = until(&rx, "process_sample: 4096 samples");
    assert!(
        lines
            .iter()
            .any(|l| l.contains("state migrated with `migrate`")),
        "{lines:?}"
    );
    assert!(child.wait().unwrap().success());
}

/// A rewrite with identical contents (a touch, or a duplicate file-system
/// notification as seen on macOS) is not a change: it must not use up a
/// rebuild. With `--max-rebuilds 1`, the real edit after the touch is still
/// compiled; before the fix the touch consumed the only rebuild and the
/// watcher exited first.
#[test]
fn watch_jit_ignores_a_rewrite_with_the_same_contents() {
    let dir = package("touch", PROGRAM);
    let file = dir.join("src/main.rv");
    let (mut child, rx) = spawn(&[
        "watch",
        "--backend",
        "jit",
        "--entry",
        "check",
        "--max-rebuilds",
        "1",
        dir.to_str().unwrap(),
    ]);
    until(&rx, "check() -> value i64 37");
    std::thread::sleep(Duration::from_millis(30));
    let same = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, same.as_bytes()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    edit(&file, "return 1;", "return 2;");
    let lines = until(&rx, "check() -> ");
    assert!(lines.last().unwrap().ends_with("value i64 38"), "{lines:?}");
    assert_eq!(
        lines
            .iter()
            .filter(|l| *l == "[ravum] change detected")
            .count(),
        1,
        "{lines:?}"
    );
    assert!(child.wait().unwrap().success());
}

/// F2: a one-file package with a dependency is loaded as a package, and an
/// edit of the dependency is recompiled; so is the dependency of a package
/// that gains it while watched.
#[test]
fn watch_jit_follows_dependencies_of_a_one_file_package() {
    let util = package("deputil", "");
    std::fs::remove_file(util.join("src/main.rv")).unwrap();
    std::fs::write(
        util.join("src/lib.rv"),
        "pub fn value() -> i64 {\n    1\n}\n",
    )
    .unwrap();
    let dependency = format!(
        "\n[dependencies]\ndeputil = {{ path = \"../{}\" }}\n",
        util.file_name().unwrap().to_str().unwrap()
    );
    let body = "fn main() {}\n\nfn check() -> i64 {\n    deputil::value()\n}\n";
    let app = package("depapp", body);
    let manifest = app.join("ravum.toml");
    let plain = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, format!("{plain}{dependency}")).unwrap();
    let args = [
        "watch",
        "--backend",
        "jit",
        "--entry",
        "check",
        "--max-rebuilds",
        "1",
        app.to_str().unwrap(),
    ];
    let (mut child, rx) = spawn(&args);
    let first = until(&rx, "check() -> value i64 1");
    assert!(
        first.iter().any(|l| l.contains("watching package")),
        "{first:?}"
    );
    edit(&util.join("src/lib.rv"), "    1\n", "    2\n");
    until(&rx, "check() -> value i64 2");
    assert!(child.wait().unwrap().success());

    // Same, the dependency being added during the session.
    std::fs::write(&manifest, &plain).unwrap();
    edit(&app.join("src/main.rv"), "deputil::value()", "7");
    let (mut child, rx) = spawn(&args);
    until(&rx, "check() -> value i64 7");
    std::fs::write(&manifest, format!("{plain}{dependency}")).unwrap();
    until(&rx, "now watching package");
    until(&rx, "check() -> value i64 7");
    assert!(child.wait().unwrap().success());
    let _ = std::fs::remove_dir_all(&app);
    let _ = std::fs::remove_dir_all(&util);
}

/// F4: the first load of a multi-module package (watched as `.`) is accepted
/// at once. F9: an unknown `--entry` is a user diagnostic.
#[test]
fn watch_jit_first_load_of_a_package_is_not_refused_and_names_an_unknown_entry() {
    let dir = package("first", "mod x;\n\nfn main() {\n    let _v = x::f();\n}\n");
    std::fs::write(dir.join("src/x.rv"), "pub fn f() -> i64 {\n    1\n}\n").unwrap();
    let run = |entry: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
            .args(["watch", ".", "--backend", "jit", "--entry", entry])
            .args(["--max-rebuilds", "0"])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    };
    let out = run("main");
    assert!(out.contains("main() -> value"), "{out}");
    assert!(!out.contains("refused"), "{out}");
    assert_eq!(out.matches("[ravum] check:").count(), 1, "{out}");

    let out = run("nope");
    assert!(out.contains("no function `nope` to run as entry"), "{out}");
    assert!(!out.contains("internal"), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A package with module files: every file of `src/` is watched, an edit in
/// a module recompiles only the function that changed, an ill-typed edit in a
/// module is reported at its own file, host I/O reached by the entry runs
/// with the standard host (UI-D30), and a construct the IR still refuses is
/// refused naming its function while the previous version stays active.
#[test]
fn watch_jit_watches_a_multi_file_package() {
    let dir = package(
        "modules",
        "use std::env;\nmod calc;\n\nfn main() {\n    let n = env::args().len();\n}\n\nfn check() -> i64 {\n    calc::square(6) + calc::offset()\n}\n",
    );
    let module = dir.join("src/calc.rv");
    std::fs::write(
        &module,
        "pub fn square(x: i64) -> i64 {\n    x * x\n}\n\npub fn offset() -> i64 {\n    1\n}\n",
    )
    .unwrap();
    let (mut child, rx) = spawn(&[
        "watch",
        "--backend",
        "jit",
        "--entry",
        "check",
        "--max-rebuilds",
        "5",
        dir.to_str().unwrap(),
    ]);
    let first = until(&rx, "check() -> value i64 37");
    assert!(
        first.iter().any(|l| l.contains("watching package")),
        "{first:?}"
    );

    edit(&module, "    1\n", "    5\n");
    let lines = until(&rx, "check() -> ");
    assert!(
        lines
            .iter()
            .any(|l| l.contains("1 recompiled (calc::offset)")),
        "{lines:?}"
    );
    assert!(lines.last().unwrap().ends_with("value i64 41"), "{lines:?}");

    // Negative: an ill-typed edit in the module is reported at its file;
    // the previous version stays active.
    edit(&module, "    5\n", "    true\n");
    let lines = until(&rx, "previous version kept");
    let diags = until(&rx, "E-TYP");
    assert!(
        diags
            .iter()
            .any(|l| l.contains("src/calc.rv:5:24: E-TYP-MISMATCH")),
        "{lines:?} {diags:?}"
    );

    edit(&module, "    true\n", "    5\n");
    until(&rx, "check() -> value i64 41");

    // UI-D30: the entry now reaches host I/O (`env::args`): it runs on the
    // JIT with the standard host (program name only: 1 argument).
    let root = dir.join("src/main.rv");
    edit(
        &root,
        "calc::square(6) + calc::offset()",
        "calc::square(6) + env::args().len() as i64",
    );
    let lines = until(&rx, "check() -> ");
    assert!(lines.last().unwrap().ends_with("value i64 37"), "{lines:?}");

    // IRS-6: the entry now starts a thread; it is adopted between two runs.
    let text = std::fs::read_to_string(&root).unwrap().replace(
        "fn check() -> i64 {\n    calc::square(6) + env::args().len() as i64",
        "fn work(x: i64) -> i64 {\n    x * 100\n}\n\nfn bye() -> i64 {\n    let h: JoinHandle<i64> = std::thread::spawn(work, 1);\n    std::thread::join(h)\n}\n\nfn check() -> i64 {\n    calc::square(6) + bye()",
    );
    assert!(text.contains("bye()"), "{text}");
    std::fs::write(&root, text).unwrap();
    let lines = until(&rx, "check() -> ");
    assert!(
        lines.last().unwrap().ends_with("value i64 136"),
        "{lines:?}"
    );
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

/// RFC-IR-NATIVE-HOST lot 1: declarations swap like any code; an edit that
/// adds an extern call is refused by name and the last good version stays.
#[test]
fn watch_jit_accepts_extern_declarations_and_refuses_a_new_extern_call() {
    let src = "extern \"C\" {\n    fn abs(x: i32) -> i32;\n}\n\nfn check() -> i32 effects() {\n    return 1;\n}\n";
    let dir = package("extern", src);
    let file = dir.join("src/main.rv");
    let (mut child, rx) = spawn(&[
        "watch",
        "--backend",
        "jit",
        "--entry",
        "check",
        "--max-rebuilds",
        "2",
        dir.to_str().unwrap(),
    ]);
    until(&rx, "check() -> value i32 1");
    edit(
        &file,
        "effects() {\n    return 1;",
        "effects(ffi, unsafe) {\n    return unsafe { abs(-2) };",
    );
    until(&rx, "call to extern function `abs`");
    // A changed declaration that is still never called is adopted.
    std::thread::sleep(Duration::from_millis(30));
    std::fs::write(
        &file,
        src.replace("fn abs(x: i32) -> i32", "fn abs(x: i64) -> i64")
            .replace("return 1;", "return 3;"),
    )
    .unwrap();
    let lines = until(&rx, "check() -> ");
    assert!(lines.last().unwrap().ends_with("value i32 3"), "{lines:?}");
    assert!(child.wait().unwrap().success());
}

#[test]
fn first_refusal_has_no_active_version_until_a_good_edit() {
    let bad = "let v: f64 = -3.5; return v.round() as i64;";
    let dir = package("first-refusal", &PROGRAM.replace("return 1;", bad));
    let file = dir.join("src/main.rv");
    let (mut child, rx) = spawn(&[
        "watch",
        "--backend",
        "jit",
        "--entry",
        "check",
        "--max-rebuilds",
        "2",
        dir.to_str().unwrap(),
    ]);
    let first = until(&rx, "not supported by the jit backend");
    assert!(
        first.last().unwrap().contains("no version active"),
        "{first:?}"
    );
    assert!(!first
        .iter()
        .any(|line| line.contains("previous version kept")));
    edit(&file, bad, "return 1;");
    until(&rx, "check() -> value i64 37");
    edit(&file, "return 1;", bad);
    let next = until(&rx, "not supported by the jit backend");
    assert!(
        next.last().unwrap().contains("previous version kept"),
        "{next:?}"
    );
    assert!(child.wait().unwrap().success());
    std::fs::remove_dir_all(dir).unwrap();
}

/// A DSP version that could overflow the runner's stack is refused at load
/// and at update; the previous version keeps running.
#[test]
fn watch_jit_refuses_a_dsp_block_over_the_stack_bound() {
    const BLOCK: &str = "struct State {\n    z: f32,\n}\n\nfn init() -> State effects() {\n    return State { z: 0.0 };\n}\n\nfn depth(n: i64) -> i64 effects() {\n    return n;\n}\n\nfn process_sample(state: &mut State, input: f32) -> f32 effects() {\n    state.z = input;\n    return input * 0.5;\n}\n";
    const FLAT: &str = "return n;";
    // 320 KiB of arrays: more than the runner's bound.
    let big: String = (0..10)
        .map(|i| format!("let a{i}: [i64; 4096] = [n; 4096];\n    "))
        .collect();
    let sum: Vec<String> = (0..10).map(|i| format!("a{i}[7]")).collect();
    let big = format!("{big}return {};", sum.join(" + "));
    let called = BLOCK.replace("input * 0.5", "input * (depth(1) as f32)");

    // Initial load: nothing is activated, then the fixed text is.
    let dir = package("stack-load", &called.replace(FLAT, &big));
    let file = dir.join("src/main.rv");
    let args = ["watch", "--backend", "jit", "--max-rebuilds", "1"];
    let (mut child, rx) = spawn(&[&args[..], &[dir.to_str().unwrap()]].concat());
    let lines = until(&rx, "no version active");
    assert!(
        lines.last().unwrap().contains("limit 262144 bytes"),
        "{lines:?}"
    );
    edit(&file, &big, FLAT);
    until(&rx, "process_sample: 4096 samples");
    child.wait().unwrap();

    // Update: the running version is kept.
    let dir = package("stack-update", &called);
    let file = dir.join("src/main.rv");
    let (mut child, rx) = spawn(&[&args[..], &[dir.to_str().unwrap()]].concat());
    until(&rx, "process_sample: 4096 samples");
    edit(&file, FLAT, &big);
    let lines = until(&rx, "previous version kept");
    assert!(
        lines
            .last()
            .unwrap()
            .contains("`process_sample` cannot run on the runner's stack"),
        "{lines:?}"
    );
    child.wait().unwrap();
}
