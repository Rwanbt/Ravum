//! Pruning and the three-engine oracle (see `random_programs.rs`).

use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::gen::{Gen, Package};

pub const PACKAGE: &str = "rvrandom";
const MAX_PRUNE_ROUNDS: usize = 200;
const RUN_TIMEOUT: Duration = Duration::from_secs(60);

/// The result of one program, from generation to comparison.
#[derive(Debug, Default)]
pub struct Verdict {
    pub accepted: bool,
    /// The pruner found an error it could not map to a line (or ran out of
    /// rounds): the program is dropped, not counted as accepted.
    pub unprunable: Option<String>,
    pub rounds: usize,
    pub lines_before: usize,
    pub lines_after: usize,
    /// Any compiler panic, crash or internal error: always a defect.
    pub crashes: Vec<String>,
    /// `engine: cause` for an engine that refused the accepted program by name.
    pub refusals: Vec<String>,
    /// Engines that ran, with their normalized outcome.
    pub outcomes: BTreeMap<&'static str, (String, String)>,
    pub divergence: Option<String>,
}

pub struct Toolchain {
    pub bin: PathBuf,
}

fn command_output(
    mut cmd: Command,
    timeout: Duration,
) -> Result<(Option<i32>, String, String), String> {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn: {e}"))?;
    let out_pipe = child.stdout.take().unwrap();
    let err_pipe = child.stderr.take().unwrap();
    let out_t = std::thread::spawn(move || read_all(out_pipe));
    let err_t = std::thread::spawn(move || read_all(err_pipe));
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err("timeout".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let stdout = out_t.join().unwrap();
    let stderr = err_t.join().unwrap();
    Ok((status.code(), stdout, stderr))
}

fn read_all(mut r: impl std::io::Read) -> String {
    let mut v = Vec::new();
    let _ = r.read_to_end(&mut v);
    String::from_utf8_lossy(&v).into_owned()
}

pub fn write_package(dir: &Path, pkg: &Package) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        format!("[package]\nname = \"{PACKAGE}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n"),
    )
    .unwrap();
    for f in &pkg.files {
        std::fs::write(dir.join(&f.path), f.text()).unwrap();
    }
}

/// Error lines reported by `ravum-lang check --json`, or a crash.
enum Check {
    Accepted,
    Errors(Vec<(String, usize, String)>),
    Crash(String),
}

fn check(tc: &Toolchain, dir: &Path) -> Check {
    let mut cmd = Command::new(&tc.bin);
    cmd.arg("check").arg("--json").arg(dir);
    let (code, stdout, stderr) = match command_output(cmd, RUN_TIMEOUT) {
        Ok(x) => x,
        Err(e) => return Check::Crash(format!("check: {e}")),
    };
    if stderr.contains("panicked") || !matches!(code, Some(0) | Some(1)) {
        return Check::Crash(format!("check exit {code:?}: {}", first_lines(&stderr)));
    }
    let v: serde_json::Value = match serde_json::from_str(&stdout) {
        Ok(v) => v,
        Err(e) => return Check::Crash(format!("check json: {e}")),
    };
    if code == Some(0) {
        return Check::Accepted;
    }
    let mut errs = Vec::new();
    for d in v["diagnostics"].as_array().into_iter().flatten() {
        if d["severity"] != "error" {
            continue;
        }
        let code = d["code"].as_str().unwrap_or("?").to_string();
        if code
            .split_once('-')
            .is_some_and(|(level, kind)| level == "E" && kind.starts_with("INTERNAL"))
            || code.starts_with("ICE")
        {
            return Check::Crash(format!(
                "check internal diagnostic {code}: {}",
                d["message"]
            ));
        }
        let file = d["file"].as_str().unwrap_or("").replace('\\', "/");
        let line = d["line"].as_u64().unwrap_or(0) as usize;
        errs.push((file, line, code));
    }
    Check::Errors(errs)
}

fn first_lines(s: &str) -> String {
    s.lines().take(4).collect::<Vec<_>>().join(" | ")
}

/// Blank the refused lines until `check` accepts, then run the three engines.
pub fn evaluate(tc: &Toolchain, seed: u64, max_lines: usize, dir: &Path) -> (Verdict, Package) {
    let mut pkg = Gen::new(seed, max_lines).package();
    let mut v = Verdict {
        lines_before: pkg.lines(),
        ..Verdict::default()
    };
    loop {
        write_package(dir, &pkg);
        match check(tc, dir) {
            Check::Accepted => break,
            Check::Crash(c) => {
                v.crashes.push(c);
                return (v, pkg);
            }
            Check::Errors(errs) => {
                v.rounds += 1;
                if v.rounds > MAX_PRUNE_ROUNDS {
                    v.unprunable = Some("rounds".into());
                    return (v, pkg);
                }
                let mut blanked = false;
                for (file, line, code) in errs {
                    let Some(f) = pkg.files.iter_mut().find(|f| file.ends_with(&f.path)) else {
                        continue;
                    };
                    if line == 0 || line > f.lines.len() {
                        continue;
                    }
                    let i = line - 1;
                    if std::env::var_os("RAVUM_RANDOM_DUMP").is_some() {
                        eprintln!("prune {code} {}:{line}: {}", f.path, f.lines[i].text.trim());
                    }
                    let (a, z) = f.lines[i].block.unwrap_or((i, i));
                    for l in &mut f.lines[a..=z] {
                        if !l.text.trim().is_empty() {
                            l.text.clear();
                            l.block = None;
                            blanked = true;
                        }
                    }
                    let _ = code;
                }
                if !blanked {
                    v.unprunable = Some("unlocated error".into());
                    return (v, pkg);
                }
            }
        }
    }
    v.accepted = true;
    v.lines_after = pkg
        .files
        .iter()
        .flat_map(|f| &f.lines)
        .filter(|l| !l.text.is_empty())
        .count();
    run_engines(tc, dir, &mut v);
    (v, pkg)
}

fn class_of_render(r: &str) -> String {
    if r == "value () ()" {
        "ok".into()
    } else if r.starts_with("panic") {
        "panic".into()
    } else {
        r.to_string()
    }
}

fn run_engines(tc: &Toolchain, dir: &Path, v: &mut Verdict) {
    // rustc: build, then run the published binary.
    let mut cmd = Command::new(&tc.bin);
    cmd.arg("build").arg(dir);
    match command_output(cmd, Duration::from_secs(300)) {
        Err(e) if e == "timeout" => v.crashes.push("rustc build timed out".into()),
        Err(e) => v.refusals.push(format!("rustc: build {e}")),
        Ok((code, _, stderr)) => {
            if stderr.contains("panicked") && code != Some(0) {
                v.crashes
                    .push(format!("build panicked: {}", first_lines(&stderr)));
            } else if code != Some(0) {
                // Accepted by `check` but refused by the rustc path: a
                // generated-Rust defect, never a mere refusal.
                v.crashes.push(format!(
                    "rustc build failed after check: {}",
                    first_lines(&stderr)
                ));
            } else {
                let exe = dir
                    .join(".ravum/bin")
                    .join(format!("{PACKAGE}{}", std::env::consts::EXE_SUFFIX));
                match command_output(Command::new(exe), RUN_TIMEOUT) {
                    Err(e) => v.crashes.push(format!("rustc execution {e}")),
                    Ok((code, out, _)) => {
                        if code.is_none() {
                            v.crashes
                                .push("rustc executable terminated without an exit code".into());
                            return;
                        }
                        let class = match code {
                            Some(0) => "ok".to_string(),
                            Some(101) => "panic".to_string(),
                            other => format!("exit {other:?}"),
                        };
                        v.outcomes.insert("rustc", (class, out));
                    }
                }
            }
        }
    }

    // IR interpreter and JIT, from the same loaded and checked package.
    let lowered = catch_unwind(AssertUnwindSafe(|| {
        let loaded = ravum_lang_sema::load_package(dir);
        let program = loaded
            .program
            .ok_or_else(|| "load: no program".to_string())?;
        let options = ravum_lang_sema::CheckOptions {
            profile: ravum_lang_sema::Profile::Core,
            edition: ravum_lang_sema::syntax::LANGUAGE_EDITION.to_string(),
        };
        let result = ravum_lang_sema::check(&program, &loaded.sources, &options);
        let checked = result
            .checked
            .ok_or_else(|| "check: no facts".to_string())?;
        Ok::<_, String>(ravum_lang_ir::lower_checked_for(&checked, &["main"]))
    }));
    let ir = match lowered {
        Err(p) => {
            v.crashes
                .push(format!("IR lowering panicked: {}", panic_text(&p)));
            return;
        }
        Ok(Err(e)) => {
            v.crashes
                .push(format!("in-process {e} after check accepted"));
            return;
        }
        Ok(Ok(Err(ravum_lang_ir::CompileError::Lower(e)))) => {
            v.refusals.push(format!("ir: {}", cause(&e.to_string())));
            None
        }
        Ok(Ok(Err(ravum_lang_ir::CompileError::Rejected(codes)))) => {
            v.crashes.push(format!(
                "in-process check rejected {codes:?} after CLI accepted"
            ));
            None
        }
        Ok(Ok(Ok(m))) => Some(m),
    };
    let Some(ir) = ir else {
        compare(v);
        return;
    };
    let interp = catch_unwind(AssertUnwindSafe(|| {
        ravum_lang_ir::interp::run_with_output(&ir, "main", ravum_lang_ir::interp::DEFAULT_STEPS)
    }));
    match interp {
        Err(p) => v
            .crashes
            .push(format!("interpreter panicked: {}", panic_text(&p))),
        Ok((r, out)) => {
            v.outcomes
                .insert("ir", (class_of_render(&r.render()), out.stdout));
        }
    }
    let jit = catch_unwind(AssertUnwindSafe(|| {
        ravum_lang_jit::compile(&ir).map(|c| {
            let (r, out) = c.run_with_output("main", ravum_lang_jit::DEFAULT_FUEL);
            (r.render(), out.stdout)
        })
    }));
    match jit {
        Err(p) => v.crashes.push(format!("JIT panicked: {}", panic_text(&p))),
        Ok(Err(e)) => v.refusals.push(format!("jit: {}", cause(&e.to_string()))),
        Ok(Ok((r, out))) => {
            v.outcomes.insert("jit", (class_of_render(&r), out));
        }
    }
    compare(v);
}

fn compare(v: &mut Verdict) {
    let mut it = v.outcomes.iter();
    if let Some((first, reference)) = it.next() {
        for (name, other) in it {
            if other != reference {
                v.divergence = Some(format!("{first}={:?} vs {name}={:?}", reference.0, other.0));
                return;
            }
        }
    }
}

/// The refusal message without its program-specific details.
fn cause(msg: &str) -> String {
    let m: String = msg
        .split(['`', '(', ':'])
        .next()
        .unwrap_or(msg)
        .trim()
        .to_string();
    if m.is_empty() {
        msg.chars().take(60).collect()
    } else {
        m.chars().take(80).collect()
    }
}

fn panic_text(p: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        s.to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "?".into()
    }
}
