//! `ravum-lang watch --backend jit` — continuous compilation on the native
//! development backend (gates T15/T16, V1).
//!
//! On every saved change of the watched `.rv` file:
//!
//! 1. parse + check the file (the checker is the authority, P0-C);
//! 2. lower it to IR v1.1 and hand it to the hot-swap engine, which compiles
//!    **only the functions whose code changed** (`ravum-lang-jit::hot`);
//! 3. activate the new version and run the entry once, printing its result.
//!
//! Fail-closed (INV-03): a file that does not parse, does not check, uses a
//! construct the IR does not cover, or changes an incompatible entry is
//! reported and **the previous version stays active**.
//!
//! Scope: a package whose `src/` holds module files (all of them, loaded like
//! the language server does: parse cache, stable file ids, incremental check
//! of the whole package; a binary package needs its `main`, as for `build`),
//! or that declares dependencies, or a single-file program (`src/main.rv`, else `src/lib.rv`, or the file
//! given), checked as a library since the session runs an entry. Only what
//! the entry reaches must be covered by the IR (`lower_checked_for`). Entry: `process_sample` when the file declares a DSP block
//! (the block is driven with a deterministic test signal: no audio device),
//! otherwise `--entry NAME` (default `main`), a function without parameters;
//! what it prints with `io::print*` is shown before its result.
//! For a DSP block, what `check --dsp-block` would refuse (`rt` profile and
//! block contract) is shown as warnings; the version still runs, except when
//! its compiled stack need exceeds the runner's bound: it is then refused
//! (`ravum_lang_jit::hot::ENTRY_RT_STACK_LIMIT`).
//! The default backend (`rustc`) remains the reference for builds.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use ravum_lang_incr::package::RetainedCheck;
use ravum_lang_ir::lower::LowerError;
use ravum_lang_ir::CompileError;
use ravum_lang_jit::hot::{EntryKind, HotEngine, RtRunner};
use ravum_lang_sema::loader::{
    declared_dependencies, load_package_with_parse_cache, LoadOptions, ParseCache,
};
use ravum_lang_sema::syntax::{parser, FileId, Severity, SourceMap, LANGUAGE_EDITION};
use ravum_lang_sema::{check, CheckOptions, Profile};

use crate::util;

const MIN_POLL: Duration = Duration::from_millis(25);
const MAX_POLL: Duration = Duration::from_millis(100);
/// Idle time between two source scans per unit of time one scan took: scanning
/// stays near 1 % of a core, up to [`MAX_POLL`].
const IDLE_PER_SCAN: u32 = 100;
/// Set to `1` to print the wall time of each stage of an accepted rebuild.
const TIMINGS_ENV: &str = "RAVUM_WATCH_TIMINGS";
const DSP_ENTRY: &str = "process_sample";
/// Samples processed after each accepted version of a DSP block.
const DSP_SAMPLES: usize = 4096;

fn say(line: &str) {
    use std::io::Write;
    println!("{line}");
    let _ = std::io::stdout().flush();
}

/// Stage times of one rebuild; records nothing unless [`TIMINGS_ENV`] is set.
struct Stages {
    since: Option<Instant>,
    done: Vec<(&'static str, Duration)>,
}

impl Stages {
    fn from_env() -> Self {
        let on = std::env::var_os(TIMINGS_ENV).is_some_and(|v| v == "1");
        Stages {
            since: on.then(Instant::now),
            done: Vec::new(),
        }
    }

    /// Close the stage that started at the previous mark.
    fn mark(&mut self, name: &'static str) {
        if let Some(since) = &mut self.since {
            let now = Instant::now();
            self.done.push((name, now - *since));
            *since = now;
        }
    }

    fn report(&self) {
        if self.since.is_none() {
            return;
        }
        let times: Vec<String> = self
            .done
            .iter()
            .map(|(name, t)| format!("{name}={:.1}", t.as_secs_f64() * 1e3))
            .collect();
        say(&format!("[ravum] timings_ms: {}", times.join(" ")));
    }
}

fn source_file(path: &Path) -> Result<PathBuf, String> {
    if path.is_file() {
        return Ok(path.to_path_buf());
    }
    for rel in ["src/main.rv", "src/lib.rv"] {
        let p = path.join(rel);
        if p.is_file() {
            return Ok(p);
        }
    }
    Err(format!(
        "`{}` has no `src/main.rv` or `src/lib.rv` (the jit backend watches a single-file program)",
        path.display()
    ))
}

fn stamp(p: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// Name a file watched alone is checked under.
const VIRTUAL_FILE: &str = "src/lib.rv";

/// Human diagnostics (`file:line:col: code: message`) for a rejected file.
fn diagnostics(file: &Path, src: &str) -> Vec<String> {
    // Same checking mode as `compile_source` (a library: the jit backend runs
    // an entry, not a binary `main`), shown under the real file name.
    let mut sources = SourceMap::new();
    let id = sources.add(VIRTUAL_FILE, src);
    let parsed = parser::parse_file(id, src);
    let mut out: Vec<String> = Vec::new();
    let mut push = |sources: &SourceMap, d: &ravum_lang_sema::syntax::Diagnostic| {
        let at = sources
            .location(d.span)
            .replacen(VIRTUAL_FILE, &file.display().to_string(), 1);
        out.push(format!("{at}: {}: {}", d.code, d.message));
    };
    if !parsed.diags.is_empty() {
        for d in parsed.diags.iter() {
            push(&sources, d);
        }
        return out;
    }
    let options = CheckOptions {
        profile: Profile::Core,
        edition: LANGUAGE_EDITION.to_string(),
    };
    for d in check(&parsed.program, &sources, &options).diags.iter() {
        if d.severity == Severity::Error {
            push(&sources, d);
        }
    }
    out
}

/// Deterministic test signal for a DSP block (no audio device involved).
fn test_signal(n: usize) -> Vec<f32> {
    let mut s: u32 = 0x2545_f491;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s % 2001) as f32 / 1000.0 - 1.0
        })
        .collect()
}

struct Session {
    engine: HotEngine,
    runner: RtRunner,
    entry: String,
    dsp: bool,
    /// Name of a file watched alone, which is checked as [`VIRTUAL_FILE`].
    file: Option<String>,
    /// A version was activated and its `rt` warnings are still to be shown.
    unwarned: bool,
}

impl Session {
    fn exercise(&mut self) {
        if self.dsp {
            let x = test_signal(DSP_SAMPLES);
            let (mut peak, mut energy) = (0.0f32, 0.0f64);
            for v in &x {
                let y = self.runner.process_sample(*v);
                peak = peak.max(y.abs());
                energy += (y as f64) * (y as f64);
            }
            let rms = (energy / DSP_SAMPLES as f64).sqrt();
            say(&format!(
                "[ravum] {}: {DSP_SAMPLES} samples, peak {peak:.6}, rms {rms:.6} (state kept across versions)",
                self.entry
            ));
            let rolled = self
                .engine
                .mailbox()
                .rolled_back_generation
                .load(std::sync::atomic::Ordering::SeqCst);
            if rolled != 0 {
                say(&format!(
                    "[ravum] generation {rolled} trapped and was rolled back"
                ));
            }
        } else {
            // UI-D30: a module calling `std::env`/`std::fs` gets the real
            // standard host (program name = the entry), like `run` does.
            let mut host = ravum_lang_ir::interp::StdHost::new(vec![self.entry.clone()]);
            let (outcome, out) = self.runner.run_nullary_with_host(
                self.engine.messages(),
                self.engine.host_ops(),
                &mut host,
            );
            // The program's own output, as it printed it, then the result.
            if !out.stdout.is_empty() {
                use std::io::Write;
                print!("{}", out.stdout);
                let _ = std::io::stdout().flush();
            }
            if !out.stderr.is_empty() {
                eprint!("{}", out.stderr);
            }
            let mut stop = out.render_stop(&outcome);
            if let Some(file) = &self.file {
                for before in ["\n  --> ", "panic: assertion failed: "] {
                    let shown = format!("{before}{file}:");
                    stop = stop.replacen(&format!("{before}{VIRTUAL_FILE}:"), &shown, 1);
                }
            }
            say(&format!("[ravum] {}() -> {stop}", self.entry));
        }
    }
}

/// T13: [`ravum_lang_ir::compile_source`], with the check done by
/// [`ravum_lang_incr::package::check_package`] (same virtual `src/lib.rv`,
/// same options), reusing the unchanged bodies of the previous text; the
/// facts are complete, so the IR is the same as a full check's.
fn compile_incremental(
    src: &str,
    entry: Option<&str>,
    state: &mut RetainedCheck,
    stages: &mut Stages,
) -> Result<ravum_lang_ir::Module, CompileError> {
    let mut sources = SourceMap::new();
    let id = sources.add(VIRTUAL_FILE, src);
    let parsed = parser::parse_file(id, src);
    // A text that does not parse or load leaves `state` in place, as a
    // rejected check does: it holds the last complete check.
    if !parsed.diags.is_empty() {
        return Err(CompileError::Rejected(
            parsed.diags.iter().map(|d| d.code.clone()).collect(),
        ));
    }
    let options = CheckOptions {
        profile: Profile::Core,
        edition: LANGUAGE_EDITION.to_string(),
    };
    stages.mark("load");
    let (result, stats) = state.check(parsed.program, &sources, &options);
    stages.mark("check");
    say(&format!(
        "[ravum] check: {} bodies reused, {} checked{}",
        stats.reused_bodies,
        stats.checked_bodies,
        stats
            .full
            .map(|r| format!(" (full: {r})"))
            .unwrap_or_default()
    ));
    let errors: Vec<String> = result
        .diags
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.code.clone())
        .collect();
    let Some(checked) = result.checked else {
        return Err(CompileError::Rejected(errors));
    };
    let ir = if errors.is_empty() {
        lower_for_session(&checked, entry)
    } else {
        Err(CompileError::Rejected(errors))
    };
    state.keep(checked.facts);
    stages.mark("lower");
    ir
}

/// The entries the session needs: the one it runs (`--entry`, else
/// `process_sample` when the root declares a DSP block, else `main`), plus
/// the root's reload-contract functions the engine calls itself (`init`,
/// `step`, `migrate`, HR-1). Only what they reach is lowered
/// (`lower_checked_for`).
fn entries_of(checked: &ravum_lang_sema::CheckedProgram, entry: Option<&str>) -> Vec<String> {
    let root: Vec<&str> = checked
        .program
        .root
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ravum_lang_sema::syntax::ast::ItemKind::Fn(f) => Some(f.name.name.as_str()),
            _ => None,
        })
        .collect();
    let main = match entry {
        Some(e) => e,
        None if root.contains(&DSP_ENTRY) => DSP_ENTRY,
        None => "main",
    };
    let mut out = vec![main.to_string()];
    for extra in ["init", "step", "migrate"] {
        if extra != main && root.contains(&extra) {
            out.push(extra.to_string());
        }
    }
    out
}

fn lower_for_session(
    checked: &ravum_lang_sema::CheckedProgram,
    entry: Option<&str>,
) -> Result<ravum_lang_ir::Module, CompileError> {
    let entries = entries_of(checked, entry);
    let refs: Vec<&str> = entries.iter().map(String::as_str).collect();
    ravum_lang_ir::lower_checked_for(checked, &refs)
}

/// A watched package: everything kept across edits so that an edit costs
/// what it changed (parses of untouched files, their `FileId`s, the checked
/// bodies).
struct PackageWatch {
    root: PathBuf,
    cache: ParseCache,
    file_ids: std::collections::BTreeMap<PathBuf, FileId>,
    loaded_paths: std::collections::BTreeSet<PathBuf>,
}

impl PackageWatch {
    fn new(root: PathBuf) -> Self {
        PackageWatch {
            root,
            cache: ParseCache::default(),
            file_ids: Default::default(),
            loaded_paths: Default::default(),
        }
    }

    /// The source files whose changes trigger a rebuild, each once (the
    /// loader reports canonical paths, the watched root may be relative).
    fn files(&self) -> Vec<PathBuf> {
        let canonical = |p: PathBuf| p.canonicalize().unwrap_or(p);
        let mut files = std::collections::BTreeSet::new();
        files.insert(canonical(self.root.join("ravum.toml")));
        // This runs every poll: entries under a canonical directory are already
        // canonical, so only links and paths outside `src` are resolved again.
        let mut dirs = vec![canonical(self.root.join("src"))];
        while let Some(d) = dirs.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else {
                continue;
            };
            for e in rd.flatten() {
                let p = e.path();
                let kind = e.file_type();
                if kind.as_ref().is_ok_and(|kind| kind.is_dir()) {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x == "rv") {
                    let link = kind.map_or(true, |kind| kind.is_symlink());
                    files.insert(if link { canonical(p) } else { p });
                }
            }
        }
        for path in &self.loaded_paths {
            if !files.contains(path) {
                files.insert(canonical(path.clone()));
            }
        }
        files.into_iter().collect()
    }
}

/// A package compilation that did not produce a module.
enum PackageFailure {
    /// The load found inputs the snapshot does not hold (first load, new
    /// dependency or module): nothing was checked, snapshot again.
    NewInputs,
    Error(CompileError, Vec<String>),
}

/// T13 on a package: load it (parse cache, stable file ids), check it
/// incrementally, lower it. A rejection carries the rendered diagnostics.
fn compile_package(
    w: &mut PackageWatch,
    snapshot: &Snapshot,
    entry: Option<&str>,
    state: &mut RetainedCheck,
    stages: &mut Stages,
) -> Result<ravum_lang_ir::Module, PackageFailure> {
    let options = LoadOptions {
        locked: false,
        overrides: snapshot
            .iter()
            .filter_map(|(path, bytes)| {
                if path.extension()? != "rv" {
                    return None;
                }
                Some((
                    path.canonicalize().ok()?,
                    std::str::from_utf8(bytes.as_deref()?).ok()?.to_owned(),
                ))
            })
            .collect(),
        file_ids: Some(w.file_ids.clone()),
    };
    let mut package = load_package_with_parse_cache(&w.root, &options, &mut w.cache);
    let paths = package
        .file_ids
        .iter()
        .filter_map(|(path, id)| package.sources.file(*id).map(|_| path.clone()));
    if package.program.is_some() && !package.diags.has_errors() {
        w.loaded_paths = paths.collect();
    } else {
        // Keep watching previously loaded inputs while the graph is broken.
        w.loaded_paths.extend(paths);
    }

    for (path, id) in &package.file_ids {
        w.file_ids.insert(path.clone(), *id);
    }
    if !w.files().iter().eq(snapshot.iter().map(|(path, _)| path)) {
        return Err(PackageFailure::NewInputs);
    }
    let render =
        |sources: &SourceMap,
         ds: &mut dyn Iterator<Item = &ravum_lang_sema::syntax::Diagnostic>| {
            ds.filter(|d| d.severity == Severity::Error)
                .map(|d| format!("{}: {}: {}", sources.location(d.span), d.code, d.message))
                .collect::<Vec<String>>()
        };
    let rejected = |lines: Vec<String>| {
        let codes = lines.clone();
        PackageFailure::Error(CompileError::Rejected(codes), lines)
    };
    let program = match package.program.take() {
        Some(p) if !package.diags.has_errors() => p,
        _ => {
            return Err(rejected(render(
                &package.sources,
                &mut package.diags.iter(),
            )));
        }
    };
    let options = CheckOptions {
        profile: Profile::Core,
        edition: LANGUAGE_EDITION.to_string(),
    };
    stages.mark("load");
    let (result, stats) = state.check(program, &package.sources, &options);
    stages.mark("check");
    say(&format!(
        "[ravum] check: {} bodies reused, {} checked{}",
        stats.reused_bodies,
        stats.checked_bodies,
        stats
            .full
            .map(|r| format!(" (full: {r})"))
            .unwrap_or_default()
    ));
    let errors = render(&package.sources, &mut result.diags.iter());
    let Some(checked) = result.checked else {
        return Err(rejected(errors));
    };
    let ir = if errors.is_empty() {
        lower_for_session(&checked, entry).map_err(|e| PackageFailure::Error(e, Vec::new()))
    } else {
        Err(rejected(errors))
    };
    state.keep(checked.facts);
    stages.mark("lower");
    ir
}

/// Whether `src/` of a package holds module files besides its root
/// (`main.rv`/`lib.rv`). A one-file package keeps the single-file mode, whose
/// root is checked as a library (the session runs an entry, not `main`).
fn has_modules(root: &Path) -> bool {
    let mut dirs = vec![root.join("src")];
    while let Some(d) = dirs.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                dirs.push(p);
            } else if p.extension().is_some_and(|x| x == "rv")
                && !(d == root.join("src")
                    && matches!(
                        p.file_name().and_then(|n| n.to_str()),
                        Some("main.rv" | "lib.rv")
                    ))
            {
                return true;
            }
        }
    }
    false
}

/// What is watched: one file, or a whole package.
enum Target {
    File(PathBuf),
    Package(PackageWatch),
}

impl Target {
    fn describe(&self) -> String {
        match self {
            Target::File(f) => f.display().to_string(),
            Target::Package(w) => format!("package {}", w.root.display()),
        }
    }

    /// The name `run` gives a file watched alone, never an absolute path.
    fn panic_file(&self) -> Option<String> {
        let Target::File(file) = self else {
            return None;
        };
        for root in ["src/main.rv", "src/lib.rv"] {
            if file.ends_with(root) {
                return Some(root.to_string());
            }
        }
        Some(file.file_name()?.to_string_lossy().into_owned())
    }

    /// The source files whose changes trigger a rebuild.
    fn files(&self) -> Vec<PathBuf> {
        match self {
            Target::File(f) => vec![f.clone()],
            Target::Package(w) => w.files(),
        }
    }

    /// Cheap per-poll view: each file and its (modification time, length).
    fn stamps(&self) -> Vec<(PathBuf, Option<(SystemTime, u64)>)> {
        self.files()
            .into_iter()
            .map(|p| {
                let st = stamp(&p);
                (p, st)
            })
            .collect()
    }

    /// The bytes of every watched file, read only once a stamp moved.
    fn contents(&self) -> Vec<(PathBuf, Option<Vec<u8>>)> {
        self.files()
            .into_iter()
            .map(|p| {
                let b = std::fs::read(&p).ok();
                (p, b)
            })
            .collect()
    }
}

type Snapshot = Vec<(PathBuf, Option<Vec<u8>>)>;

fn refusal_status(session: Option<&Session>) -> &'static str {
    if session.is_some() {
        "previous version kept"
    } else {
        "no version active"
    }
}

fn rebuild(
    target: &mut Target,
    entry: Option<&str>,
    session: &mut Option<Session>,
    incr: &mut RetainedCheck,
    seen: &mut Snapshot,
    mut before_commit: impl FnMut(),
) -> bool {
    const MAX_ATTEMPTS: usize = 16;
    for _ in 0..MAX_ATTEMPTS {
        let mut newer = None;
        attempt(target, entry, session, incr, seen, |target| {
            before_commit();
            let current = target.contents();
            newer = (current != *seen).then_some(current);
            newer.is_none()
        });
        let Some(current) = newer else {
            return true;
        };
        // Keep the newest observed bytes so the next poll retries that snapshot.
        *seen = current;
    }
    say(&format!(
        "[ravum] sources did not stabilize; {}",
        refusal_status(session.as_ref())
    ));
    false
}

/// Wait before the next scan, from what the last one cost: a small package
/// sees a save sooner, a large one keeps its idle cost.
fn poll_interval(scan: Duration) -> Duration {
    scan.saturating_mul(IDLE_PER_SCAN).clamp(MIN_POLL, MAX_POLL)
}

/// Same contents as the last snapshot are skipped only once it settled; an
/// exhausted rebuild leaves it unsettled so the next poll retries it.
fn skip_poll(settled: bool, bytes: &Snapshot, seen: &Snapshot) -> bool {
    settled && bytes == seen
}

/// Take back the published version the runner has not adopted yet when the
/// sources moved (a dependency edited or broken since the snapshot).
fn withdraw_if_stale(engine: &mut HotEngine, fresh: impl FnOnce() -> bool) -> bool {
    if fresh() || !engine.withdraw() {
        return false;
    }
    say("[ravum] sources changed before adoption: candidate withdrawn; previous version kept");
    true
}

/// The errors `check --dsp-block` would report on a newly activated DSP
/// block, printed as warnings: the development loop runs the version anyway
/// (DEC-1225-10). Called after activation, so it does not delay the swap. The
/// analysis reads the files again: `moved` tells whether they changed since the
/// activated snapshot, and then nothing is said (the next version warns).
fn warn_dsp_refusals(path: &Path, session: &mut Option<Session>, moved: impl FnOnce() -> bool) {
    let Some(s) = session.as_mut() else { return };
    if !std::mem::take(&mut s.unwarned) || !s.dsp || s.entry != DSP_ENTRY {
        return;
    }
    let (frontend, _) = crate::pipeline::analyze_dsp(path, false);
    let refusals: Vec<String> = frontend
        .diags
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| {
            let at = frontend.pkg.sources.location(d.span);
            format!("  warning: {at}: {}: {}", d.code, d.message)
        })
        .collect();
    if refusals.is_empty() || moved() {
        return;
    }
    say(
        "[ravum] warning: this version is active, but `check --dsp-block` and \
         `build --emit dsp-block` will refuse it:",
    );
    for line in refusals {
        say(&line);
    }
}

/// One attempt: compile the current text; start or update the session.
/// Returns `true` when a new version became active.
fn attempt(
    target: &mut Target,
    entry_opt: Option<&str>,
    session: &mut Option<Session>,
    incr: &mut RetainedCheck,
    snapshot: &Snapshot,
    mut fresh: impl FnMut(&Target) -> bool,
) -> bool {
    let started = Instant::now();
    let mut stages = Stages::from_env();
    let status = refusal_status(session.as_ref());
    let compiled = match target {
        Target::Package(w) => match compile_package(w, snapshot, entry_opt, incr, &mut stages) {
            Ok(ir) => Ok(ir),
            Err(PackageFailure::Error(e, lines)) => Err((e, lines)),
            Err(PackageFailure::NewInputs) => {
                // The guard sees the wider input set and makes `rebuild`
                // start over from a snapshot that holds it.
                fresh(target);
                return false;
            }
        },
        Target::File(file) => {
            let Some(src) = snapshot[0]
                .1
                .as_deref()
                .and_then(|bytes| std::str::from_utf8(bytes).ok())
            else {
                say(&format!("[ravum] cannot read {}; {status}", file.display()));
                return false;
            };
            compile_incremental(src, entry_opt, incr, &mut stages).map_err(|e| {
                let lines = match e {
                    CompileError::Rejected(_) => diagnostics(file, src),
                    _ => Vec::new(),
                };
                (e, lines)
            })
        }
    };
    let ir = match compiled {
        Ok(ir) => ir,
        Err((CompileError::Rejected(_), lines)) => {
            say(&format!("[ravum] rejected by the checker; {status}"));
            for d in lines {
                say(&format!("  {d}"));
            }
            return false;
        }
        Err((CompileError::Lower(LowerError::Unsupported(what)), _)) => {
            say(&format!(
                "[ravum] not supported by the jit backend: {what}; {status} \
                 (use the default backend for this program)"
            ));
            return false;
        }
        Err((CompileError::Lower(LowerError::MissingFact(what)), _))
            if what.starts_with("entry `") =>
        {
            let name = what.trim_start_matches("entry ");
            say(&format!(
                "[ravum] no function {name} to run as entry (expected a non-generic function); \
                 check `--entry`; nothing new activated"
            ));
            return false;
        }
        Err((CompileError::Lower(e), _)) => {
            say(&format!("[ravum] internal lowering error: {e}; {status}"));
            return false;
        }
    };
    let front = started.elapsed();
    match session {
        None => {
            let entry = match entry_opt {
                Some(e) => e,
                None if ir.func_id(DSP_ENTRY).is_some() => DSP_ENTRY,
                None => "main",
            };
            match HotEngine::start_if(&ir, entry, || fresh(target)) {
                Ok((engine, runner)) => {
                    let dsp = match runner.kind() {
                        EntryKind::DspF32 => true,
                        EntryKind::Nullary(_) => false,
                        _ => {
                            say(&format!(
                                "[ravum] refused: entry `{entry}` takes parameters; `watch` runs \
                                 a function without parameters or a DSP `process_sample`; {status}"
                            ));
                            return false;
                        }
                    };
                    say(&format!(
                        "[ravum] jit: {} functions compiled (front {:.1} ms, total {:.1} ms)",
                        ir.functions.len(),
                        front.as_secs_f64() * 1e3,
                        started.elapsed().as_secs_f64() * 1e3
                    ));
                    let mut s = Session {
                        engine,
                        runner,
                        entry: entry.to_string(),
                        dsp,
                        file: target.panic_file(),
                        unwarned: true,
                    };
                    s.exercise();
                    *session = Some(s);
                    true
                }
                Err(r) => {
                    say(&format!("[ravum] refused: {r}; {status}"));
                    false
                }
            }
        }
        Some(s) => match s.engine.update_if(&ir, || fresh(target)) {
            Ok(report) => {
                stages.mark("publish");
                // H2: an edit may land between publication and adoption.
                if withdraw_if_stale(&mut s.engine, || fresh(target)) {
                    return false;
                }
                // The safepoint; a schema change runs `migrate` here (HR-1.9).
                s.runner.poll();
                if report.migration_pending {
                    if let Err(r) = s.engine.collect_migration() {
                        say(&format!("[ravum] refused: {r}; previous version kept"));
                        return false;
                    }
                    say("[ravum] state migrated with `migrate` (HR-1.7)");
                }
                s.engine.collect();
                stages.mark("adopt");
                let names = if report.recompiled.is_empty() {
                    "none".to_string()
                } else {
                    report.recompiled.join(", ")
                };
                say(&format!(
                    "[ravum] jit: {} recompiled ({names}), {} reused (front {:.1} ms, jit {:.1} ms)",
                    report.recompiled.len(),
                    report.reused,
                    front.as_secs_f64() * 1e3,
                    report.compile_time.as_secs_f64() * 1e3
                ));
                s.exercise();
                stages.mark("run");
                stages.report();
                s.unwarned = true;
                true
            }
            Err(r) => {
                say(&format!("[ravum] refused: {r}; previous version kept"));
                false
            }
        },
    }
}

pub fn run(path: &Path, entry: Option<&str>, max_rebuilds: Option<u64>) -> i32 {
    let is_package = path.is_dir() && path.join("ravum.toml").is_file();
    // An unreadable manifest takes the package load, which reports it.
    let mut target = if is_package && (has_modules(path) || declared_dependencies(path) != Some(0))
    {
        Target::Package(PackageWatch::new(path.to_path_buf()))
    } else {
        match source_file(path) {
            Ok(f) => Target::File(f),
            Err(m) => {
                util::err(m);
                return util::EXIT_FAIL;
            }
        }
    };
    say(&format!(
        "[ravum] watching {} (backend: jit)",
        target.describe()
    ));
    let mut session: Option<Session> = None;
    // T13: the incremental check state, kept across edits.
    let mut incr = RetainedCheck::default();
    // The bytes last checked: a new stamp with the same contents (a
    // duplicate file-system notification, a touch) is not a change and does
    // not count against `--max-rebuilds`.
    let mut last = target.stamps();
    let mut seen = target.contents();
    let mut settled = rebuild(
        &mut target,
        entry,
        &mut session,
        &mut incr,
        &mut seen,
        || {},
    );
    warn_dsp_refusals(path, &mut session, || target.contents() != seen);
    if max_rebuilds == Some(0) {
        return util::EXIT_OK;
    }
    let mut changes: u64 = 0;
    let mut wait = MIN_POLL;
    loop {
        std::thread::sleep(wait);
        let scan = Instant::now();
        // A one-file package that gains a dependency needs the package load.
        if is_package
            && matches!(target, Target::File(_))
            && declared_dependencies(path).is_some_and(|n| n > 0)
        {
            target = Target::Package(PackageWatch::new(path.to_path_buf()));
            say(&format!("[ravum] now watching {}", target.describe()));
            incr = RetainedCheck::default();
            settled = false;
        }
        let now = target.stamps();
        wait = poll_interval(scan.elapsed());
        if settled && now == last {
            continue;
        }
        last = now;
        let bytes = target.contents();
        if skip_poll(settled, &bytes, &seen) {
            continue;
        }
        seen = bytes;
        say("[ravum] change detected");
        settled = rebuild(
            &mut target,
            entry,
            &mut session,
            &mut incr,
            &mut seen,
            || {},
        );
        warn_dsp_refusals(path, &mut session, || target.contents() != seen);
        changes += 1;
        if max_rebuilds.is_some_and(|m| changes >= m) {
            return util::EXIT_OK;
        }
    }
}

#[cfg(test)]
mod snapshot_tests;
