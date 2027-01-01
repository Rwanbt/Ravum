//! Measure, run by hand: every `run-pass` and `run-fail` program the IR
//! lowers, executed by the publication, the interpreter and the JIT, comparing
//! exit code, stdout, stderr (failure message included) and files.
//! `cargo test -p ravum-lang-cli --test three_engine_parity -- --ignored --nocapture`
//!
//! Each engine runs in its own process, in its own directory, with the case's
//! arguments and standard input. Nothing is skipped silently: every case ends
//! in exactly one of the printed buckets (SAME, DIVERGENCE, NO-RESULT,
//! EXPECTATION, PUBLICATION, REFUSED).
//!
//! An engine yields the program's output and a `RunOutcome`; the exit code and
//! the final line of a panic are rendered as `watch --backend jit` shows the
//! outcome (`panic: <message>`), with the publication's exit code 1.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ravum_lang_ir::interp::{run_with_host_seeded, RunOutcome, StdHost, DEFAULT_STEPS};
use ravum_lang_sema::loader::load_package;
use ravum_lang_sema::syntax::{Severity, LANGUAGE_EDITION};
use ravum_lang_sema::{check, CheckOptions, Profile};

/// Load, check and lower the package at `root` (modules and dependencies
/// included). Call it on a copy: the loader may write `ravum.lock`.
fn compile(root: &Path) -> Result<ravum_lang_ir::ir::Module, String> {
    let package = load_package(root);
    let program = match &package.program {
        Some(p) if !package.diags.has_errors() => p,
        _ => return Err("the package does not load".into()),
    };
    let options = CheckOptions {
        profile: Profile::Core,
        edition: LANGUAGE_EDITION.to_string(),
    };
    let result = check(program, &package.sources, &options);
    let failed = result.diags.iter().any(|d| d.severity == Severity::Error);
    match result.checked {
        Some(checked) if !failed => {
            ravum_lang_ir::lower_checked(&checked).map_err(|e| format!("{e:?}"))
        }
        _ => Err("the package is rejected".into()),
    }
}

const TIMEOUT: Duration = Duration::from_secs(120);
const STEPS: u64 = 100 * DEFAULT_STEPS;

struct Case {
    name: String,
    /// The case's `case.json`: mode and expectations.
    json: serde_json::Value,
    dir: PathBuf,
    /// The package inside the case directory (`""`: the directory itself).
    project: String,
    /// More than one source file, or dependencies.
    multi: bool,
    args: Vec<String>,
    stdin: String,
}

#[derive(PartialEq, Debug)]
struct Seen {
    code: i32,
    stdout: String,
    stderr: String,
    /// Files the program left in its directory.
    files: BTreeMap<String, Vec<u8>>,
}

/// Every file of `dir`, by relative path, without the harness's own files and
/// the publication's build output.
fn files(dir: &Path, prefix: &str, into: &mut BTreeMap<String, Vec<u8>>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if [
            "child.out",
            "child.err",
            "parity.stdout",
            "parity.stderr",
            "parity.code",
        ]
        .contains(&name.as_str())
            || name.ends_with(".ravum/build")
        {
            continue;
        }
        if entry.file_type().unwrap().is_dir() {
            files(&entry.path(), &format!("{name}/"), into);
        } else {
            into.insert(name, std::fs::read(entry.path()).unwrap());
        }
    }
}

/// The files the program created or changed, against the case as copied.
fn written(work: &Path, original: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    files(work, "", &mut found);
    // The publication adds its own lock and metadata under `.ravum`; only the
    // programs' probe files there are theirs.
    found.retain(|name, bytes| {
        // The publication's own files; only a program's probe files are its.
        if name.ends_with("ravum.lock") || (name.contains(".ravum/") && !name.ends_with(".txt")) {
            return false;
        }
        std::fs::read(original.join(name)).ok().as_ref() != Some(bytes)
    });
    found
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() == ".ravum" {
            continue;
        }
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Body of an engine child: `RAVUM_PARITY_ENGINE` names the engine.
#[test]
#[ignore = "child process of `parity`"]
fn engine_child() {
    let Ok(engine) = std::env::var("RAVUM_PARITY_ENGINE") else {
        return;
    };
    let package = std::env::var("RAVUM_PARITY_PACKAGE").unwrap();
    let args: Vec<String> =
        serde_json::from_str(&std::env::var("RAVUM_PARITY_ARGS").unwrap()).unwrap();
    let ir = compile(Path::new(&package)).unwrap();
    let mut host = StdHost::new(args);
    let (outcome, output) = if engine == "jit" {
        ravum_lang_jit::compile(&ir)
            .expect("JIT")
            .run_with_host_seeded("main", STEPS, &mut host, 0)
    } else {
        run_with_host_seeded(&ir, "main", STEPS, &mut host, 0)
    };
    let code = match &outcome {
        RunOutcome::Value(_) => 0,
        RunOutcome::Exit(c) => *c,
        RunOutcome::Panic(_) => 1,
        other => panic!("no result: {}", other.render()),
    };
    let stop = output.render_stop(&outcome);
    let mut stderr = output.stderr;
    if let RunOutcome::Panic(_) = &outcome {
        stderr.push_str(&stop);
        stderr.push('\n');
    }
    std::fs::write("parity.stdout", output.stdout).unwrap();
    std::fs::write("parity.stderr", stderr).unwrap();
    std::fs::write("parity.code", code.to_string()).unwrap();
}

/// Run to completion or kill; `None` on timeout.
fn bounded(mut command: Command, stdin: &str, work: &Path) -> Option<(i32, String, String)> {
    let out = std::fs::File::create(work.join("child.out")).unwrap();
    let err = std::fs::File::create(work.join("child.err")).unwrap();
    let mut child = command
        .current_dir(work)
        .stdin(Stdio::piped())
        .stdout(out)
        .stderr(err)
        .spawn()
        .unwrap();
    // A program that never reads may have exited already.
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let read = |f| String::from_utf8_lossy(&std::fs::read(work.join(f)).unwrap()).into();
            return Some((
                status.code().unwrap_or(-1),
                read("child.out"),
                read("child.err"),
            ));
        }
        if start.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn workdir(root: &Path, case: &Case, engine: &str) -> PathBuf {
    let dir = root.join(format!("{}-{engine}", case.name));
    let _ = std::fs::remove_dir_all(&dir);
    copy(&case.dir, &dir);
    std::fs::create_dir_all(dir.join(".ravum")).unwrap();
    dir
}

fn publication(root: &Path, case: &Case, det: bool) -> Result<Seen, String> {
    let work = workdir(root, case, "rustc");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ravum-lang"));
    command.arg("run");
    if det {
        command.args(["--profile", "det", "--seed", "0"]);
    }
    command.arg(work.join(&case.project));
    if !case.args.is_empty() {
        command.arg("--").args(&case.args);
    }
    let (code, stdout, stderr) = bounded(command, &case.stdin, &work).ok_or("timeout")?;
    if stderr.contains("the program was not executed") {
        return Err(format!("not executed: {stderr}"));
    }
    Ok(Seen {
        code,
        stdout: stdout.replace("\r\n", "\n"),
        stderr: program_stderr(&stderr.replace("\r\n", "\n"), det)?,
        files: written(&work, &case.dir),
    })
}

/// The publication's stderr without the two lines `run` itself writes before
/// it starts the program (`commands/run.rs`). Anything else is the program's:
/// an unexpected preamble is reported, never dropped.
fn program_stderr(stderr: &str, det: bool) -> Result<String, String> {
    let unexpected = || format!("unexpected `run` preamble: {stderr}");
    let (first, mut rest) = stderr.split_once('\n').ok_or_else(unexpected)?;
    if !first.starts_with("running: ") {
        return Err(unexpected());
    }
    if det {
        rest = rest
            .strip_prefix("profile det: seed=0\n")
            .ok_or_else(unexpected)?;
    }
    Ok(rest.to_string())
}

fn engine(root: &Path, case: &Case, engine: &str) -> Result<Seen, String> {
    let work = workdir(root, case, engine);
    let mut args = vec![case.name.clone()];
    args.extend(case.args.iter().cloned());
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["engine_child", "--exact", "--ignored", "--nocapture"])
        .env("RAVUM_PARITY_ENGINE", engine)
        .env("RAVUM_PARITY_PACKAGE", work.join(&case.project))
        .env("RAVUM_PARITY_ARGS", serde_json::to_string(&args).unwrap());
    let (code, stdout, stderr) = bounded(command, &case.stdin, &work).ok_or("timeout")?;
    let read = |f| std::fs::read_to_string(work.join(f));
    match (
        read("parity.code"),
        read("parity.stdout"),
        read("parity.stderr"),
    ) {
        // Nothing may bypass the captured output.
        (Ok(_), Ok(_), Ok(_)) if !stderr.is_empty() => Err(format!("direct stderr: {stderr}")),
        (Ok(code), Ok(out), Ok(err)) => Ok(Seen {
            code: code.parse().unwrap(),
            stdout: out,
            stderr: err,
            files: written(&work, &case.dir),
        }),
        _ => Err(format!("child {code}: {stdout}{stderr}")),
    }
}

fn sources(dir: &Path) -> String {
    let mut all = String::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all.push_str(&sources(&path));
        } else if path.extension().is_some_and(|e| e == "rv") {
            all.push_str(&std::fs::read_to_string(path).unwrap());
        }
    }
    all
}

/// What `case.json` requires of the reference and `seen` does not meet.
fn unmet(case: &Case, seen: &Seen) -> Option<String> {
    let fail = case.json["mode"] == "run-fail";
    let code = &case.json["exit_code"];
    let code_ok = match code.as_i64() {
        Some(c) => i64::from(seen.code) == c,
        None => (seen.code != 0) == fail,
    };
    let contains = |key: &str, text: &str| {
        case.json[key]
            .as_str()
            .is_none_or(|expected| text.contains(expected))
    };
    (!code_ok
        || !contains("stdout_contains", &seen.stdout)
        || !contains("stderr_contains", &seen.stderr))
    .then(|| format!("{seen:?}"))
}

/// Every `run-pass` and `run-fail` case the IR lowers, and the ones it refuses with why.
fn cases(scratch: &Path) -> (Vec<Case>, Vec<String>) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/cases");
    let (mut found, mut refused) = (Vec::new(), Vec::new());
    for group in std::fs::read_dir(root).unwrap() {
        for entry in std::fs::read_dir(group.unwrap().path()).unwrap() {
            let dir = entry.unwrap().path().canonicalize().unwrap();
            let Ok(text) = std::fs::read_to_string(dir.join("case.json")) else {
                continue;
            };
            let json: serde_json::Value = serde_json::from_str(&text).unwrap();
            if json["mode"] != "run-pass" && json["mode"] != "run-fail" {
                continue;
            }
            let project = json["project"].as_str().unwrap_or_default().to_string();
            let case = Case {
                name: dir.file_name().unwrap().to_string_lossy().into(),
                multi: !project.is_empty()
                    || std::fs::read_dir(dir.join("src")).unwrap().count() > 1,
                args: serde_json::from_value(json["args"].clone()).unwrap_or_default(),
                stdin: json["stdin"].as_str().unwrap_or_default().into(),
                project,
                dir,
                json,
            };
            let work = workdir(scratch, &case, "lower");
            match compile(&work.join(&case.project)) {
                Ok(_) => found.push(case),
                Err(e) => refused.push(format!(
                    "REFUSED {} (mode={}, multi={}): {e}",
                    case.name, case.json["mode"], case.multi
                )),
            }
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    refused.sort();
    (found, refused)
}

#[test]
#[ignore = "measure: builds every case with rustc"]
fn parity() {
    let root = std::env::temp_dir().join(format!("rv-parity-{}", std::process::id()));
    let (cases, refused) = cases(&root);
    let filter = std::env::var("RAVUM_PARITY_CASE").unwrap_or_default();
    let (mut same, mut total) = (0, 0);
    let mut fail_cases = 0;
    let mut lines = refused.clone();
    for case in cases.iter().filter(|c| c.name.contains(&filter)) {
        total += 1;
        fail_cases += usize::from(case.json["mode"] == "run-fail");
        let source = sources(&case.dir);
        // Threads print in scheduler order: only the deterministic profile
        // has the order the IR reproduces.
        // `det` refuses the network, whose programs order themselves.
        let det = source.contains("thread::") && !source.contains("std::net");
        let reference = match publication(&root, case, det) {
            Ok(seen) => seen,
            Err(e) => {
                lines.push(format!("PUBLICATION {}: {e}", case.name));
                continue;
            }
        };
        if let Some(seen) = unmet(case, &reference) {
            lines.push(format!("EXPECTATION {}: {seen}", case.name));
            continue;
        }
        let (mut diverged, mut missing) = (String::new(), String::new());
        for name in ["interp", "jit"] {
            match engine(&root, case, name) {
                Ok(seen) if seen == reference => {}
                Ok(seen) => {
                    diverged.push_str(&format!(" {name}: {seen:?} != {reference:?}"));
                }
                Err(e) => missing.push_str(&format!(" {name}: {e}")),
            }
        }
        lines.push(if !missing.is_empty() {
            format!("NO-RESULT {}:{missing}{diverged}", case.name)
        } else if !diverged.is_empty() {
            format!("DIVERGENCE {}:{diverged}", case.name)
        } else {
            same += 1;
            format!("SAME {}", case.name)
        });
    }
    for line in &lines {
        println!("{}", line.chars().take(900).collect::<String>());
    }
    println!(
        "parity {same}/{total} (lowered, {fail_cases} run-fail, {} multi-file), refused by the IR {}",
        cases.iter().filter(|c| c.multi).count(),
        refused.len()
    );
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(same, total);
}
