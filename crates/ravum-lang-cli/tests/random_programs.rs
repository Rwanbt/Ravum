//! Pruning oracle over random multi-module packages (inspired by rattle's
//! `tests/random`; nothing of it is copied).
//!
//! Each seed gives a package of up to three files with inline and file
//! modules whose names, like those of functions, structs, constants and
//! variables, are drawn from tiny pools. Most lines are wrong: the pruner
//! blanks the lines `ravum-lang check` refuses until it accepts the rest,
//! then the survivor runs on rustc, the IR interpreter and the JIT and the
//! outputs are compared byte for byte. An engine that refuses the program by
//! name (an IR `Unsupported` construct, a JIT error) is counted as a refusal,
//! not a divergence. Any compiler panic, any check/build disagreement and any
//! divergence fails the test.
//!
//! Smoke (CI): a few fixed seeds. Campaign:
//! `RAVUM_RANDOM_COUNT=2000 RAVUM_RANDOM_SEED=0 RAVUM_RANDOM_BUDGET_SECS=3600
//!  cargo test -p ravum-lang-cli --test random_programs -- --ignored`
//! The summary goes to a count/seed-specific JSON file under
//! `target/random-programs/`; each failing package is kept without replacing
//! any existing `fail-<seed>/` evidence.

#[path = "random_programs/gen.rs"]
mod gen;
#[path = "random_programs/oracle.rs"]
mod oracle;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use oracle::{evaluate, Toolchain};

const MAX_LINES: usize = 120;
const MAX_CAMPAIGN_THREADS: u64 = 2;

#[derive(Default)]
struct Summary {
    programs: u64,
    accepted: u64,
    unprunable: BTreeMap<String, u64>,
    ran_all_three: u64,
    refusals: BTreeMap<String, u64>,
    divergences: Vec<(u64, String)>,
    crashes: Vec<(u64, String)>,
    lines_before: u64,
    lines_after: u64,
    rounds: u64,
    output_lines: u64,
}

fn work_dir() -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"));
    target.join("random-programs")
}

fn campaign(seed0: u64, count: u64, budget: Duration, threads: usize) -> Summary {
    let tc = Toolchain {
        bin: PathBuf::from(env!("CARGO_BIN_EXE_ravum-lang")),
    };
    let root = work_dir();
    std::fs::create_dir_all(&root).unwrap();
    let next = AtomicU64::new(0);
    let summary = Mutex::new(Summary::default());
    let start = Instant::now();
    std::thread::scope(|s| {
        for t in 0..threads {
            let (tc, root, next, summary) = (&tc, &root, &next, &summary);
            s.spawn(move || {
                let dir = root.join(format!("w{}-{t}", std::process::id()));
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= count || start.elapsed() > budget {
                        break;
                    }
                    let seed = seed0 + i;
                    let (v, pkg) = evaluate(tc, seed, MAX_LINES, &dir);
                    if std::env::var_os("RAVUM_RANDOM_DUMP").is_some() {
                        let files: Vec<String> = pkg
                            .files
                            .iter()
                            .map(|f| format!("// {}\n{}", f.path, f.text()))
                            .collect();
                        eprintln!("seed {seed}\n{}\n{v:#?}", files.join(""));
                    }
                    let failed = !v.crashes.is_empty() || v.divergence.is_some();
                    if failed {
                        let base = root.join(format!("fail-{seed}"));
                        let keep = if base.exists() {
                            let mut suffix = 1_u64;
                            loop {
                                let candidate = root.join(format!(
                                    "fail-{seed}-run-{}-{suffix}",
                                    std::process::id()
                                ));
                                if !candidate.exists() {
                                    break candidate;
                                }
                                suffix += 1;
                            }
                        } else {
                            base
                        };
                        if let Err(e) = std::fs::create_dir_all(&keep) {
                            let mut s = summary.lock().unwrap();
                            s.crashes
                                .push((seed, format!("preserve failure package: {e}")));
                            continue;
                        }
                        for sub in ["ravum.toml", "src"] {
                            if let Err(e) = copy(&dir.join(sub), &keep.join(sub)) {
                                let mut s = summary.lock().unwrap();
                                s.crashes
                                    .push((seed, format!("preserve failure package: {e}")));
                            }
                        }
                        if let Err(e) =
                            std::fs::write(keep.join("verdict.txt"), format!("{v:#?}\n"))
                        {
                            let mut s = summary.lock().unwrap();
                            s.crashes
                                .push((seed, format!("write failure verdict: {e}")));
                        }
                    }
                    let mut s = summary.lock().unwrap();
                    s.programs += 1;
                    s.lines_before += v.lines_before as u64;
                    s.rounds += v.rounds as u64;
                    if let Some(u) = &v.unprunable {
                        *s.unprunable.entry(u.clone()).or_default() += 1;
                    }
                    if v.accepted {
                        s.accepted += 1;
                        s.lines_after += v.lines_after as u64;
                    }
                    if v.outcomes.len() == 3 {
                        s.ran_all_three += 1;
                    }
                    if let Some((_, out)) = v.outcomes.get("rustc") {
                        s.output_lines += out.lines().count() as u64;
                    }
                    for r in &v.refusals {
                        *s.refusals.entry(r.clone()).or_default() += 1;
                    }
                    for c in &v.crashes {
                        s.crashes.push((seed, c.clone()));
                    }
                    if let Some(d) = &v.divergence {
                        s.divergences.push((seed, d.clone()));
                    }
                }
                let _ = std::fs::remove_dir_all(&dir);
            });
        }
    });
    summary.into_inner().unwrap()
}

fn bounded_thread_count(requested: u64) -> usize {
    requested.clamp(1, MAX_CAMPAIGN_THREADS) as usize
}

fn copy(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy(&e.path(), &to.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

fn command_text(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn report(
    s: &Summary,
    seed0: u64,
    expected_programs: u64,
    budget: Duration,
    threads: usize,
    elapsed: Duration,
) -> serde_json::Value {
    serde_json::json!({
        "first_seed": seed0,
        "programs": s.programs,
        "expected_programs": expected_programs,
        "complete": s.programs == expected_programs,
        "budget_secs": budget.as_secs(),
        "threads": threads,
        "source_sha": command_text("git", &["rev-parse", "HEAD"]),
        "source_worktree_dirty": command_text("git", &["status", "--porcelain"])
            .map(|status| !status.is_empty()),
        "rustc": command_text("rustc", &["--version"]),
        "host": format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        "max_lines_per_builder": MAX_LINES,
        "accepted": s.accepted,
        "unprunable": s.unprunable,
        "ran_on_all_three_engines": s.ran_all_three,
        "refusals_by_cause": s.refusals,
        "divergences": s.divergences,
        "crashes": s.crashes,
        "mean_lines_generated": s.lines_before as f64 / s.programs.max(1) as f64,
        "mean_lines_surviving": s.lines_after as f64 / s.accepted.max(1) as f64,
        "mean_rustc_output_lines": s.output_lines as f64 / s.accepted.max(1) as f64,
        "mean_prune_rounds": s.rounds as f64 / s.programs.max(1) as f64,
        "elapsed_secs": elapsed.as_secs_f64(),
    })
}

fn assert_clean(s: &Summary, json: &serde_json::Value) {
    assert!(
        s.crashes.is_empty() && s.divergences.is_empty(),
        "random programs found defects:\n{}",
        serde_json::to_string_pretty(json).unwrap()
    );
}

/// Generation is a pure function of the seed.
#[test]
fn generation_is_deterministic() {
    for seed in 0..50 {
        let a = gen::Gen::new(seed, MAX_LINES).package();
        let b = gen::Gen::new(seed, MAX_LINES).package();
        let ta: Vec<String> = a.files.iter().map(|f| f.path.clone() + &f.text()).collect();
        let tb: Vec<String> = b.files.iter().map(|f| f.path.clone() + &f.text()).collect();
        assert_eq!(ta, tb);
        assert!(
            a.lines() <= MAX_LINES * 4,
            "seed {seed}: {} lines",
            a.lines()
        );
    }
}

#[test]
fn campaign_thread_count_is_bounded() {
    assert_eq!(bounded_thread_count(0), 1);
    assert_eq!(bounded_thread_count(1), 1);
    assert_eq!(bounded_thread_count(2), 2);
    assert_eq!(bounded_thread_count(u64::MAX), 2);
}

/// CI smoke: a handful of fixed seeds through the whole pipeline.
#[test]
fn random_programs_smoke() {
    let start = Instant::now();
    let s = campaign(0, 6, Duration::from_secs(600), 2);
    let json = report(&s, 0, 6, Duration::from_secs(600), 2, start.elapsed());
    eprintln!("{}", serde_json::to_string_pretty(&json).unwrap());
    assert_eq!(s.programs, 6);
    assert!(s.accepted > 0, "no program survived pruning");
    assert!(
        s.ran_all_three > 0,
        "smoke never compared all three engines"
    );
    assert_clean(&s, &json);
}

/// Long campaign: `RAVUM_RANDOM_COUNT`, `RAVUM_RANDOM_SEED`,
/// `RAVUM_RANDOM_BUDGET_SECS`, `RAVUM_RANDOM_THREADS`.
#[test]
#[ignore = "long campaign; run explicitly"]
fn random_programs_campaign() {
    let env = |k: &str, d: u64| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let seed0 = env("RAVUM_RANDOM_SEED", 0);
    let count = env("RAVUM_RANDOM_COUNT", 2000);
    let budget = Duration::from_secs(env("RAVUM_RANDOM_BUDGET_SECS", 3600));
    let threads = bounded_thread_count(env("RAVUM_RANDOM_THREADS", 2));
    let start = Instant::now();
    let s = campaign(seed0, count, budget, threads);
    let json = report(&s, seed0, count, budget, threads, start.elapsed());
    let text = serde_json::to_string_pretty(&json).unwrap();
    let summary_path = work_dir().join(format!("summary-seed{seed0}-count{count}.json"));
    std::fs::write(summary_path, &text).unwrap();
    eprintln!("{text}");
    assert_eq!(
        s.programs, count,
        "campaign stopped before its requested sample count; partial results are not a pass"
    );
    assert!(s.accepted > 0, "no generated program survived pruning");
    assert!(
        s.ran_all_three > 0,
        "campaign never compared all three engines"
    );
    assert_clean(&s, &json);
}
