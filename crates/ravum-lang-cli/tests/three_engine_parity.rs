//! Measure, run by hand: every `run-pass` program the IR lowers,
//! executed by the publication, the interpreter and the JIT.
//! `cargo test -p ravum-lang-cli --test three_engine_parity -- --ignored --nocapture`
//!
//! Each engine runs in its own process, in its own directory, with the case's
//! arguments and standard input. Nothing is skipped silently: every case ends
//! in exactly one of the printed buckets.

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
    /// Files the program left in its directory.
    files: BTreeMap<String, Vec<u8>>,
}

/// Every file of `dir`, by relative path, without the harness's own files and
/// the publication's build output.
fn files(dir: &Path, prefix: &str, into: &mut BTreeMap<String, Vec<u8>>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if ["child.out", "child.err", "parity.stdout", "parity.code"].contains(&name.as_str())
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
        RunOutcome::Panic(_) => 101,
        other => panic!("no result: {}", other.render()),
    };
    std::fs::write("parity.stdout", output.stdout).unwrap();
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
        files: written(&work, &case.dir),
    })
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
    match (read("parity.code"), read("parity.stdout")) {
        (Ok(code), Ok(stdout)) => Ok(Seen {
            code: code.parse().unwrap(),
            stdout,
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

/// Every `run-pass` case the IR lowers, and the ones it refuses with why.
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
            if json["mode"] != "run-pass" {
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
            };
            let work = workdir(scratch, &case, "lower");
            match compile(&work.join(&case.project)) {
                Ok(_) => found.push(case),
                Err(e) => {
                    refused.push(format!("REFUSED {} (multi={}): {e}", case.name, case.multi))
                }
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
    let mut problems = Vec::new();
    for case in cases.iter().filter(|c| c.name.contains(&filter)) {
        total += 1;
        let source = sources(&case.dir);
        // Threads print in scheduler order: only the deterministic profile
        // has the order the IR reproduces.
        // `det` refuses the network, whose programs order themselves.
        let det = source.contains("thread::") && !source.contains("std::net");
        let reference = match publication(&root, case, det) {
            Ok(seen) => seen,
            Err(e) => {
                problems.push(format!("PUBLICATION {}: {e}", case.name));
                continue;
            }
        };
        let mut ok = true;
        for name in ["interp", "jit"] {
            match engine(&root, case, name) {
                Ok(seen) if seen == reference => {}
                Ok(seen) => {
                    ok = false;
                    problems.push(format!(
                        "DIVERGENCE {} {name}: {seen:?} != {reference:?}",
                        case.name
                    ));
                }
                Err(e) => {
                    ok = false;
                    problems.push(format!("NO RESULT {} {name}: {e}", case.name));
                }
            }
        }
        same += usize::from(ok);
    }
    for p in refused.iter().chain(&problems) {
        println!("{}", p.chars().take(600).collect::<String>());
    }
    println!(
        "parity {same}/{total} (lowered, {} multi-file), refused by the IR {}",
        cases.iter().filter(|c| c.multi).count(),
        refused.len()
    );
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(same, total);
}
