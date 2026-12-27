//! `ravum-lang watch --reload` — hot reload with state preservation
//! (RFC-E11-HOT-RELOAD, `spec/language/reload.md`).
//!
//! The host owns the event stream: every line on its standard input is one
//! event, handed to the module as `step(state, line)`. The module is a child
//! process built by the pipeline with the reload runtime; it answers one
//! protocol command at a time on its standard output (lines that start with
//! `\u{1}rvr `; every other line is program output and is forwarded), and
//! each successful command returns the state, which the host keeps a copy of.
//! Messages of the host go to standard error.
//!
//! Guarantees, each tested by `crates/ravum-lang-cli/tests/hot_reload*.rs`:
//! * HR-1.2 — a swap happens only between two events: the event loop and the
//!   swap run on the same thread, and a command waits for its reply;
//! * HR-1.3 — a module whose state schema digest differs from the current one
//!   is refused, unless its `migrate` takes exactly the current schema
//!   (HR-1.7); the old module keeps running;
//! * HR-1.4 — a build failure (diagnostics, contract, rustc) changes nothing,
//!   and a build whose sources changed meanwhile is never activated;
//! * HR-1.5, HR-1.10 — no event and no state update is lost (DEC-1227-1): a
//!   failing event is replayed on the previous module or kept until a fix, a
//!   dead module is restarted from the host's copy of the state;
//! * HR-1.11 — a stop request drains the events already read; a second one
//!   forces the exit and reports how many were not processed.
//!
//! No process-level unsafe code and no dynamic loading: the state crosses a
//! swap as its canonical text (§3 of the RFC), produced by the old module and
//! parsed by the new one.

mod input;
mod module;
mod output;

use super::{scan, signal, source_snapshot, stop_count, watch_root, POLL_INTERVAL};
use crate::pipeline::{self, BuildOptions};
use crate::retention;
use crate::util;
use input::Events;
use module::{Failure, Module};
use ravum_lang_sema::Profile;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How often a wait for a build looks for a forced stop.
const BUILD_TICK: Duration = Duration::from_millis(100);

fn note(line: &str) {
    message(format!("[ravum] reload: {line}\n"));
}

/// Write to standard error, in order with the module's own, without ever
/// blocking a forced exit or failing on a closed stream.
fn message(text: String) {
    let errors = output::stderr();
    let _ = errors.send(text.into_bytes()).and_then(|()| errors.flush());
}

/// Whether the current stop request has been announced.
static ANNOUNCED: AtomicBool = AtomicBool::new(false);

/// Say once that a stop request is being served, even while a command runs.
fn announce_stop() {
    if stop_count() > 0 && !ANNOUNCED.swap(true, Ordering::SeqCst) {
        note("stop requested; processing queued events (stop again to force the exit)");
    }
}

/// A second stop request interrupted a command.
struct Forced;

struct Host {
    root: PathBuf,
    dir: PathBuf,
    counter: u64,
    current: Module,
    /// Canonical text of the state after the last successful command: the
    /// authority, so a dead module loses nothing.
    state: String,
    /// The module replaced by the last swap, with the state of the swap, until
    /// the new module completes one event (HR-1.5 after `migrate`).
    probation: Option<(Module, String)>,
    /// Artifact and digest of the previous module, for a later reversion.
    previous: Option<(PathBuf, String)>,
    /// The event no module could process yet. Later events wait behind it.
    held: Option<String>,
    /// Build directory of each module copy that can still run.
    builds: BTreeMap<PathBuf, PathBuf>,
}

/// A module copy and the build directory it comes from.
type Built = (PathBuf, PathBuf);

/// Build one reloadable module and copy it into the session directory.
fn build(path: &Path, release: bool, dir: &Path, counter: u64) -> Result<Built, String> {
    let mut frontend = pipeline::analyze(path, Profile::Core, false);
    let contract = pipeline::reload_contract(&mut frontend);
    if !frontend.success() {
        message(pipeline::render_diags(&frontend));
        return Err("the program has errors".to_string());
    }
    let options = BuildOptions {
        release,
        reload: contract,
        ..BuildOptions::default()
    };
    let artifacts = pipeline::compile_program(&frontend, &options).map_err(|e| e.message())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let name = artifacts
        .binary
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let copy = dir.join(format!("{counter}-{name}"));
    let _ = std::fs::remove_file(&copy);
    std::fs::copy(&artifacts.binary, &copy).map_err(|e| e.to_string())?;
    Ok((copy, artifacts.build_dir))
}

/// Build on another thread, so a second stop request is honoured meanwhile.
fn build_apart(
    path: &Path,
    release: bool,
    dir: &Path,
    counter: u64,
) -> Result<Result<Built, String>, Forced> {
    let (done, result) = mpsc::channel();
    let (path, dir) = (path.to_path_buf(), dir.to_path_buf());
    let spawned = std::thread::Builder::new()
        .stack_size(crate::STACK_BYTES)
        .spawn(move || {
            let _ = done.send(build(&path, release, &dir, counter));
        });
    if let Err(error) = spawned {
        return Ok(Err(format!("cannot start the compiler thread: {error}")));
    }
    loop {
        let built = result.recv_timeout(BUILD_TICK);
        announce_stop();
        if stop_count() > 1 {
            return Err(Forced);
        }
        match built {
            Ok(built) => return Ok(built),
            Err(RecvTimeoutError::Disconnected) => {
                return Ok(Err("the compiler failed".to_string()))
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

impl Host {
    fn start(root: &Path, path: &Path, release: bool) -> Result<Host, String> {
        let dir = root
            .join(util::CACHE_DIR)
            .join("watch")
            .join(format!("reload-{}", std::process::id()));
        let relative = Path::new("watch").join(format!("reload-{}", std::process::id()));
        util::ensure_in_cache(root, &relative)?;
        let (binary, build_dir) =
            build_apart(path, release, &dir, 0).map_err(|Forced| "forced exit".to_string())??;
        let mut current = Module::spawn(root, &binary).map_err(|e| e.to_string())?;
        let state = current
            .state_after("init")
            .map_err(|reply| format!("`init` failed: {reply}"))?;
        note(&format!(
            "started (state schema {})",
            short(&current.digest)
        ));
        Ok(Host {
            root: root.to_path_buf(),
            dir,
            counter: 1,
            current,
            state,
            probation: None,
            previous: None,
            held: None,
            builds: BTreeMap::from([(binary, build_dir)]),
        })
    }

    /// Remove the module copies nothing can run any more.
    fn prune(&mut self) {
        let keep = [
            Some(&self.current.binary),
            self.previous.as_ref().map(|(binary, _)| binary),
            self.probation.as_ref().map(|(module, _)| &module.binary),
        ];
        for entry in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            if !keep.contains(&Some(&entry.path())) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        self.builds.retain(|copy, _| keep.contains(&Some(copy)));
        let protected: Vec<&Path> = self.builds.values().map(PathBuf::as_path).collect();
        retention::prune(&self.root, &protected);
    }

    /// A new build: accept it only if its state schema is compatible, and only
    /// if `fresh` says the sources did not change while it was built. A held
    /// event is then replayed on it.
    fn try_swap(
        &mut self,
        path: &Path,
        release: bool,
        fresh: impl FnOnce() -> bool,
    ) -> Result<(), Forced> {
        let refused = |message: String| {
            note(&format!(
                "refused: {message}; the previous module keeps running"
            ));
            Ok(())
        };
        let binary = match build_apart(path, release, &self.dir, self.counter)? {
            Ok((binary, build_dir)) => {
                self.builds.insert(binary.clone(), build_dir);
                binary
            }
            Err(message) => return refused(message),
        };
        self.counter += 1;
        if !fresh() {
            note("sources changed during the build; discarding that result");
            return Ok(());
        }
        let mut next = match Module::spawn(&self.root, &binary) {
            Ok(module) => module,
            Err(Failure::Forced) => return Err(Forced),
            Err(failure) => return refused(failure.to_string()),
        };
        let migrating = next.digest != self.current.digest;
        if migrating && next.old_digest.as_deref() != Some(self.current.digest.as_str()) {
            return refused(format!(
                "the state schema changed ({} -> {}) and no `migrate` takes the current state",
                short(&self.current.digest),
                short(&next.digest)
            ));
        }
        let verb = if migrating { "migrate" } else { "load" };
        let state = match next.state_after(&format!("{verb} {}", self.state)) {
            Ok(state) => state,
            Err(Failure::Forced) => return Err(Forced),
            Err(failure) => return refused(format!("`{verb}` failed ({failure})")),
        };
        let old = std::mem::replace(&mut self.current, next);
        let old_state = std::mem::replace(&mut self.state, state);
        self.previous = Some((old.binary.clone(), old.digest.clone()));
        self.probation = Some((old, old_state));
        note(if migrating {
            "applied (state migrated)"
        } else {
            "applied (state kept)"
        });
        self.retry_held()
    }

    /// Run one event on the current module. The state changes only when the
    /// module returns it, so a failed attempt is never applied.
    fn apply(&mut self, line: &str) -> Result<(), Failure> {
        self.state = self.current.state_after(&format!("step {line}"))?;
        self.probation = None;
        Ok(())
    }

    fn replay(&mut self, line: &str) -> Result<(), Failure> {
        note("replaying the event; external effects made before the failure may happen again");
        self.apply(line)
    }

    /// Deliver a new event. A failure is retried a bounded number of times,
    /// then the event is held until a fix.
    fn deliver(&mut self, line: String) -> Result<(), Forced> {
        let mut result = self.apply(&line);
        let mut restarted = false;
        while let Err(failure) = result {
            result = match failure {
                Failure::Forced => {
                    self.held = Some(line);
                    return Err(Forced);
                }
                failure => {
                    note(&format!("step failed: {failure}"));
                    let died = matches!(failure, Failure::Died(_));
                    if self.revert_probation() {
                        self.replay(&line)
                    } else if died && !restarted {
                        restarted = true;
                        let binary = self.current.binary.clone();
                        self.restart(&binary, "restarted the module with the kept state")
                            .and_then(|()| self.replay(&line))
                    } else if let Some(binary) = self.take_previous() {
                        self.restart(&binary, "reverted to the previous module")
                            .and_then(|()| self.replay(&line))
                    } else {
                        note(
                            "the event and the state are kept; later events wait until a fix \
                             is applied",
                        );
                        self.held = Some(line);
                        return Ok(());
                    }
                }
            };
        }
        Ok(())
    }

    /// Replay the held event on a new version, once. A version that fails on
    /// it before any success is left, with the state it was given.
    fn retry_held(&mut self) -> Result<(), Forced> {
        let Some(line) = self.held.take() else {
            return Ok(());
        };
        match self.replay(&line) {
            Ok(()) => note("the kept event was applied"),
            Err(failure) => {
                let forced = matches!(failure, Failure::Forced);
                if !forced {
                    note(&format!("step failed: {failure}"));
                    self.revert_probation();
                    note("the event and the state are still kept; waiting for another fix");
                }
                self.held = Some(line);
                if forced {
                    return Err(Forced);
                }
            }
        }
        Ok(())
    }

    /// Go back to the module and the state of before the last swap, when the
    /// new module has not completed any event.
    fn revert_probation(&mut self) -> bool {
        let Some((old, state)) = self.probation.take() else {
            return false;
        };
        self.current = old;
        self.state = state;
        self.previous = None;
        note("reverted to the previous module");
        true
    }

    /// The previous module's artifact, if it reads the current state.
    fn take_previous(&mut self) -> Option<PathBuf> {
        let (binary, digest) = self.previous.take()?;
        (digest == self.current.digest).then_some(binary)
    }

    /// Replace the current module by a new process holding the kept state.
    fn restart(&mut self, binary: &Path, done: &str) -> Result<(), Failure> {
        let mut module = Module::spawn(&self.root, binary)?;
        module.state_after(&format!("load {}", self.state))?;
        self.current = module;
        note(done);
        Ok(())
    }

    /// Exit: success only when the whole input was read and processed, and the
    /// program output delivered.
    fn finish(self, events: &Events) -> i32 {
        let delivered = delivered();
        // At the end of the input the last line is an event, complete or not.
        let partial = events.partial();
        let cut = partial > 0 && stop_count() > 0;
        if cut {
            note(&format!(
                "{partial} byte(s) of an incomplete input line were read and not processed"
            ));
        }
        let held = usize::from(self.held.is_some());
        let unprocessed = held + events.waiting();
        if events.rejected() {
            note(&format!(
                "input rejected: 1 line could not be read and nothing after it was; \
                 {} event(s) processed before it",
                events.taken() - held
            ));
        }
        if unprocessed > 0 {
            let rest = if events.closed() {
                ""
            } else {
                " (input not read yet is not counted)"
            };
            note(&format!("{unprocessed} unprocessed event(s){rest}"));
        }
        if unprocessed > 0 || events.rejected() || cut {
            note(&format!("state at exit {}", self.state));
            return util::EXIT_FAIL;
        }
        note(&format!("final state {}", self.state));
        if delivered {
            util::EXIT_OK
        } else {
            util::EXIT_FAIL
        }
    }
}

/// Flush the program output, on every way out, and say if any of it was lost.
fn delivered() -> bool {
    let delivered = output::stdout().flush().is_ok() && !output::stdout().lost();
    if !delivered {
        note("some program output was not delivered");
    }
    delivered
}

fn short(digest: &str) -> &str {
    digest.get(..12).unwrap_or(digest)
}

pub(crate) fn run(path: &Path, release: bool) -> i32 {
    let root = match watch_root(path) {
        Ok(root) => root,
        Err(message) => {
            util::err(message);
            return util::EXIT_FAIL;
        }
    };
    super::reset_stop();
    ANNOUNCED.store(false, Ordering::SeqCst);
    signal::install();
    signal::install_hangup();
    let snapshot = source_snapshot(scan(&root));
    let mut host = match Host::start(&root, path, release) {
        Ok(host) => host,
        Err(message) => {
            delivered();
            note(&format!("cannot start: {message}"));
            let session = format!("watch/reload-{}", std::process::id());
            let _ = std::fs::remove_dir_all(root.join(util::CACHE_DIR).join(session));
            return util::EXIT_FAIL;
        }
    };
    // Bounded: a reader ahead of the module waits instead of queueing.
    let mut events = Events::from_stdin();
    serve(&mut host, &mut events, &root, path, release, snapshot);
    let dir = host.dir.clone();
    let code = host.finish(&events);
    let _ = std::fs::remove_dir_all(dir);
    code
}

/// The event loop. It returns when the input is processed, when a stop request
/// has drained it, or when events cannot be processed any more.
fn serve(
    host: &mut Host,
    events: &mut Events,
    root: &Path,
    path: &Path,
    release: bool,
    mut snapshot: BTreeMap<PathBuf, super::Stamp>,
) {
    let mut last_scan = Instant::now();
    loop {
        announce_stop();
        let draining = stop_count() > 0;
        if stop_count() > 1 {
            note("forced exit");
            return;
        }
        // Events and polling share this thread, so a swap always falls between
        // two events (HR-1.2); a steady stream of events still lets the
        // sources be scanned once per interval.
        let wait = POLL_INTERVAL.saturating_sub(last_scan.elapsed());
        if host.held.is_some() {
            // Nothing can change while draining, and nothing is left to wait
            // for once the input has ended.
            if draining || events.closed() {
                return;
            }
            std::thread::sleep(wait);
        } else {
            let next = if draining {
                events.next_draining()
            } else {
                events.next(wait)
            };
            match next {
                Ok(line) => {
                    if host.deliver(line).is_err() {
                        note("forced exit");
                        return;
                    }
                    if last_scan.elapsed() < POLL_INTERVAL {
                        continue;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        if draining {
            continue;
        }
        last_scan = Instant::now();
        let now = source_snapshot(scan(root));
        if now != snapshot {
            snapshot = now;
            note("change detected");
            let swapped = host.try_swap(path, release, || source_snapshot(scan(root)) == snapshot);
            if swapped.is_err() {
                note("forced exit");
                return;
            }
            host.prune();
            // Events queued during the build get a full interval before the
            // next scan, even when another edit is already waiting.
            last_scan = Instant::now();
            // An edit during the build is picked up on the next tick.
            snapshot = {
                let after = source_snapshot(scan(root));
                if after != snapshot {
                    BTreeMap::new()
                } else {
                    after
                }
            };
        }
    }
}
