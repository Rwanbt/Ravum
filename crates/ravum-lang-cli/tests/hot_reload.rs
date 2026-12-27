//! RFC-E11-HOT-RELOAD §4 — "0 perte" for `ravum-lang watch --reload`.
//!
//! Each test drives a real host: events on its standard input, edits of
//! `src/main.rv` on disk, and the host's messages read on its standard error.
//! The final state is printed by the host when its input ends, so every
//! assertion is on the exact state, never on timing.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(240);

const COUNTER: &str = r#"struct State { count: i64 }

fn init() -> State effects(alloc) {
    State { count: 0 }
}

fn step(state: State, line: String) -> State effects(alloc) {
    drop(line);
    State { count: state.count + 1 }
}

fn main() -> () effects(alloc) {
    drop(step(init(), String::from("x")));
}
"#;

struct Session {
    root: PathBuf,
    child: Child,
    input: Option<ChildStdin>,
    messages: Receiver<String>,
    log: Vec<String>,
    edits: usize,
}

impl Session {
    fn start(tag: &str, source: &str) -> Session {
        Session::start_with(tag, source, &[])
    }

    fn start_with(tag: &str, source: &str, envs: &[(&str, &str)]) -> Session {
        let root =
            std::env::temp_dir().join(format!("ravum-hot-reload-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("ravum.toml"),
            "[package]\nname = \"counter\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
        )
        .unwrap();
        fs::write(root.join("src/main.rv"), source).unwrap();
        Session::open(root, envs)
    }

    /// Start a host on an existing package.
    fn open(root: PathBuf, envs: &[(&str, &str)]) -> Session {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
            .args(["watch", "--reload", "."])
            .current_dir(&root)
            .envs(envs.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start ravum-lang watch --reload");
        let input = child.stdin.take();
        let stderr = child.stderr.take().unwrap();
        let (tx, messages) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        let mut session = Session {
            root,
            child,
            input,
            messages,
            log: Vec::new(),
            edits: 0,
        };
        session.wait_for("reload: started");
        session
    }

    fn wait_for(&mut self, needle: &str) -> String {
        loop {
            match self.messages.recv_timeout(WAIT) {
                Ok(line) => {
                    self.log.push(line.clone());
                    if line.contains(needle) {
                        return line;
                    }
                }
                Err(_) => panic!("`{needle}` never came; host said:\n{}", self.log.join("\n")),
            }
        }
    }

    /// SIGKILL the host: no cleanup runs. The package stays on disk.
    fn crash(mut self) -> PathBuf {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
        self.root.clone()
    }

    /// Module copies the running host keeps on disk.
    fn module_copies(&self) -> usize {
        let dir = self
            .root
            .join(".ravum/watch")
            .join(format!("reload-{}", self.child.id()));
        fs::read_dir(dir).unwrap().count()
    }

    fn events(&mut self, count: usize, text: &str) {
        let input = self.input.as_mut().unwrap();
        for _ in 0..count {
            writeln!(input, "{text}").unwrap();
        }
        input.flush().unwrap();
    }

    /// Replace the source. A trailing comment that grows with each edit makes
    /// the size differ, so the poller sees the change even within one mtime tick.
    fn edit(&mut self, source: &str) {
        self.edits += 1;
        let text = format!("{source}// edit {}\n", "#".repeat(self.edits));
        fs::write(self.root.join("src/main.rv"), text).unwrap();
    }

    fn finish(mut self) -> String {
        drop(self.input.take());
        let line = self.wait_for("reload: final state");
        let status = self.child.wait().unwrap();
        assert!(
            status.success(),
            "host exit {status:?}; log:\n{}",
            self.log.join("\n")
        );
        let _ = fs::remove_dir_all(&self.root);
        line.split("final state ").nth(1).unwrap().to_string()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// 10 000 events, 20 compatible edits applied while they flow: the count is exact.
#[test]
fn twenty_compatible_edits_lose_no_event() {
    let mut session = Session::start("zero-loss", COUNTER);
    for _ in 0..20 {
        session.events(250, "tick");
        session.edit(COUNTER);
        session.events(250, "tick");
        session.wait_for("reload: applied (state kept)");
    }
    assert_eq!(session.finish(), "{10000;}");
}

/// HR-2.4: a line at the limit is an event; one byte more ends the stream.
#[test]
fn an_event_line_past_the_limit_closes_the_input() {
    let mut session = Session::start("long-line", COUNTER);
    let line = "a".repeat(16 * 1024 * 1024);
    session.events(1, &line);
    // The host may stop reading before the newline.
    let _ = writeln!(session.input.as_mut().unwrap(), "{line}a");
    session.wait_for("line longer than 16777216 bytes");
    assert_eq!(session.finish(), "{1;}");
}

/// HR-2.4: a line that is not UTF-8 is reported and ends the stream; the event
/// after it is not delivered.
#[test]
fn an_event_line_that_is_not_utf8_closes_the_input() {
    let mut session = Session::start("not-utf8", COUNTER);
    session.events(1, "tick");
    let input = session.input.as_mut().unwrap();
    // The host may stop reading before the last line.
    let _ = input.write_all(b"\xff\ntick\n");
    let _ = input.flush();
    session.wait_for("UTF-8");
    assert_eq!(session.finish(), "{1;}");
}

/// A changed `State` without `migrate` is refused; the old module keeps counting.
#[test]
fn a_state_schema_change_is_refused() {
    let mut session = Session::start("schema", COUNTER);
    session.events(10, "tick");
    session.edit(
        &COUNTER
            .replace(
                "struct State { count: i64 }",
                "struct State { count: i64, extra: bool }",
            )
            .replace("State { count: 0 }", "State { count: 0, extra: false }")
            .replace(
                "State { count: state.count + 1 }",
                "State { count: state.count + 1, extra: true }",
            ),
    );
    let refusal = session.wait_for("reload: refused");
    assert!(refusal.contains("state schema changed"), "{refusal}");
    session.events(5, "tick");
    assert_eq!(session.finish(), "{15;}");
}

/// `migrate` takes exactly the current schema: the state is converted (HR-1.7).
#[test]
fn migrate_converts_the_current_state() {
    let mut session = Session::start("migrate", COUNTER);
    session.events(7, "tick");
    let migrated = r#"struct Before { count: i64 }
struct State { total: i64, last: String }

fn init() -> State effects(alloc) {
    State { total: 0, last: String::from("") }
}

fn migrate(old: Before) -> State effects(alloc) {
    State { total: old.count * 10, last: String::from("migrated") }
}

fn step(state: State, line: String) -> State effects(alloc) {
    State { total: state.total + 1, last: line }
}

fn main() -> () effects(alloc) {
    drop(step(init(), String::from("x")));
}
"#;
    session.edit(migrated);
    session.wait_for("reload: applied (state migrated)");
    session.events(2, "after \"quoted\"");
    assert_eq!(session.finish(), "{72;\"after \\\"quoted\\\"\";}");
}

/// HR-1.9: events sent while the migrating module builds are counted: the
/// state is read and converted between two events, never from an older copy.
#[test]
fn a_migration_under_traffic_loses_no_event() {
    let mut session = Session::start("migrate-traffic", COUNTER);
    session.events(1000, "tick");
    session.edit(
        &COUNTER
            .replace(
                "struct State { count: i64 }",
                "struct Before { count: i64 }\nstruct State { count: i64, extra: bool }\n\nfn migrate(old: Before) -> State effects(alloc) {\n    State { count: old.count, extra: true }\n}",
            )
            .replace("State { count: 0 }", "State { count: 0, extra: false }")
            .replace(
                "State { count: state.count + 1 }",
                "State { count: state.count + 1, extra: state.extra }",
            ),
    );
    session.events(1000, "tick");
    session.wait_for("reload: applied (state migrated)");
    session.events(1000, "tick");
    assert_eq!(session.finish(), "{3000;t;}");
}

/// A panic in the new `step` restores the state and replays the event on the
/// previous module: no event is lost (HR-1.5).
#[test]
fn a_panicking_step_reverts_without_losing_the_event() {
    let mut session = Session::start("panic", COUNTER);
    session.events(3, "tick");
    session.edit(
        &COUNTER
            .replace(
                "    drop(line);\n",
                "    if line == String::from(\"boom\") {\n        panic(\"boom\");\n    }\n",
            )
            .replace("effects(alloc)", "effects(alloc, panic)"),
    );
    session.wait_for("reload: applied (state kept)");
    session.events(2, "tick");
    session.events(1, "boom");
    session.wait_for("reverted to the previous module");
    session.events(4, "tick");
    assert_eq!(session.finish(), "{10;}");
}

/// An edit that does not compile changes nothing (HR-1.4).
#[test]
fn an_edit_that_does_not_compile_changes_nothing() {
    let mut session = Session::start("broken", COUNTER);
    session.events(4, "tick");
    session.edit(&COUNTER.replace("state.count + 1", "state.count + "));
    session.wait_for("reload: refused: the program has errors");
    session.events(4, "tick");
    assert_eq!(session.finish(), "{8;}");
}

/// Every canonical form (enum variants, `Vec`, `Option`, `f64`, `char`, tuple,
/// array, escaped text) crosses a compatible swap unchanged (HR-2.1).
#[test]
fn a_rich_state_survives_a_compatible_edit() {
    let source =
        include_str!("../../../conformance/cases/types/reload-contract-accepted/src/main.rv");
    let mut session = Session::start("rich", source);
    session.events(1, "a \"b\"");
    session.events(1, "back\\slash");
    session.edit(source);
    session.wait_for("reload: applied (state kept)");
    session.events(1, "c");
    assert_eq!(
        session.finish(),
        "{3;2(\"ok\";);[\"a \\\"b\\\"\";\"back\\\\slash\";\"c\";];x3fe0000000000000;N;(1;t;);[0;0;0;];}"
    );
}

/// A counter whose `step` is edited by replacing `from` with `to`.
fn counter_with(from: &str, to: &str) -> String {
    assert!(COUNTER.contains(from));
    COUNTER.replace(from, to)
}

/// COUNTER moved to a wider schema, with the given `migrate` statements.
fn widened(migrate_body: &str) -> String {
    format!(
        r#"struct Before {{ count: i64 }}
struct State {{ count: i64, extra: bool }}

fn init() -> State effects(alloc) {{
    State {{ count: 0, extra: false }}
}}

fn migrate(old: Before) -> State effects(alloc, panic) {{
    {migrate_body}
}}

fn step(state: State, line: String) -> State effects(alloc) {{
    drop(line);
    State {{ count: state.count + 1, extra: state.extra }}
}}

fn main() -> () effects(alloc) {{
    drop(step(init(), String::from("x")));
}}
"#
    )
}

/// A `migrate` that panics is refused and the old module keeps its state
/// (HR-1.7); a valid one is then accepted.
#[test]
fn a_panicking_migrate_is_refused_and_loses_nothing() {
    let mut session = Session::start("bad-migrate", COUNTER);
    session.events(6, "tick");
    session.edit(&widened("panic(\"no\")"));
    let refusal = session.wait_for("reload: refused");
    assert!(refusal.contains("`migrate` failed"), "{refusal}");
    session.events(2, "tick");
    session.edit(&widened("State { count: old.count, extra: true }"));
    session.wait_for("reload: applied (state migrated)");
    session.events(1, "tick");
    assert_eq!(session.finish(), "{9;t;}");
}

/// A new module whose process dies on its first event is replaced by the
/// previous one, which gets that event: nothing is lost or counted twice.
#[test]
fn a_module_that_dies_right_after_activation_is_reverted() {
    let mut session = Session::start("dies", COUNTER);
    session.events(3, "tick");
    session.edit(
        &counter_with(
            "    drop(line);\n",
            "    if line == String::from(\"die\") {\n        process::exit(1);\n    }\n",
        )
        .replace("effects(alloc)", "effects(alloc, io)")
        .replace("struct State", "use std::process;\nstruct State"),
    );
    session.wait_for("reload: applied (state kept)");
    session.events(1, "die");
    session.wait_for("reverted to the previous module");
    session.events(2, "tick");
    assert_eq!(session.finish(), "{6;}");
}

/// A step that answers the event "probe" with its version number.
fn probed(version: u32) -> String {
    format!("use std::io;\n{COUNTER}")
        .replace(
            "    drop(line);\n",
            &format!(
                "    if line == String::from(\"probe\") {{\n        \
                 io::eprintln(\"version {version};\");\n    }}\n"
            ),
        )
        .replace("effects(alloc)", "effects(alloc, io)")
}

/// Edits written back to back, faster than a build: the last one ends up
/// active and every event is counted once.
#[test]
fn rapid_edits_end_on_the_last_version() {
    let mut session = Session::start("rapid", &probed(1));
    session.events(10, "tick");
    for version in 2..=20 {
        session.edit(&probed(version));
        session.events(1, "tick");
        std::thread::sleep(Duration::from_millis(40));
    }
    let mut events = 29;
    let started = std::time::Instant::now();
    loop {
        session.events(1, "probe");
        events += 1;
        if session.wait_for("version ").contains("version 20;") {
            break;
        }
        assert!(started.elapsed() < WAIT, "{}", session.log.join("\n"));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(session.finish(), format!("{{{events};}}"));
}

/// Superseded and refused module copies are removed while the host runs.
#[test]
fn module_copies_do_not_accumulate() {
    let mut session = Session::start("copies", COUNTER);
    for _ in 0..4 {
        session.edit(COUNTER);
        session.wait_for("reload: applied (state kept)");
        session.events(1, "tick");
    }
    session.edit(&counter_with("state.count + 1", "state.count + "));
    session.wait_for("reload: refused");
    session.edit(COUNTER);
    session.wait_for("reload: applied (state kept)");
    // The copies are pruned right after the message: the next edit's message
    // shows that the pruning is done.
    session.edit(&counter_with("state.count + 1", "state.count + "));
    session.wait_for("reload: refused");
    assert!(session.module_copies() <= 2, "{}", session.module_copies());
    assert_eq!(session.finish(), "{4;}");
}

/// A host killed with no cleanup, after an activation and in the middle of the
/// next build, restarts from `init` with the sources on disk.
#[test]
fn a_killed_host_restarts_from_init_with_the_current_sources() {
    let mut session = Session::start("crash", COUNTER);
    session.events(5, "tick");
    session.edit(&counter_with("state.count + 1", "state.count + 10"));
    session.wait_for("reload: applied (state kept)");
    session.events(5, "tick");
    let root = session.crash();

    let mut session = Session::open(root, &[]);
    session.events(2, "tick");
    session.edit(&counter_with("state.count + 1", "state.count + 100"));
    session.wait_for("reload: change detected");
    let root = session.crash();

    let mut session = Session::open(root, &[]);
    session.events(3, "tick");
    assert_eq!(session.finish(), "{300;}");
}

/// A `rustc` that takes two more seconds, so that an edit lands during a build.
#[cfg(unix)]
fn slow_rustc(tag: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let shim = std::env::temp_dir().join(format!("ravum-slow-{tag}-{}", std::process::id()));
    fs::write(&shim, "#!/bin/sh\nsleep 2\nexec rustc \"$@\"\n").unwrap();
    fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).unwrap();
    shim
}

/// A build whose sources changed while it ran is discarded: neither its code
/// nor its `migrate` ever touches the state.
#[cfg(unix)]
#[test]
fn a_build_superseded_while_it_ran_is_never_activated() {
    let shim = slow_rustc("stale");
    let mut session =
        Session::start_with("stale", COUNTER, &[("RAVUM_RUSTC", shim.to_str().unwrap())]);
    session.events(3, "tick");
    session.edit(&widened("State { count: old.count * 1000, extra: true }"));
    session.wait_for("reload: change detected");
    session.edit(&counter_with("state.count + 1", "state.count + 10"));
    session.wait_for("reload: sources changed during the build");
    session.wait_for("reload: applied (state kept)");
    session.events(1, "tick");
    assert_eq!(session.finish(), "{13;}");
    let _ = fs::remove_file(shim);
}

/// Back-to-back edits do not starve events: those queued during a build are
/// handled before the next one starts.
#[cfg(unix)]
#[test]
fn events_queued_during_a_build_run_before_the_next_build() {
    let shim = slow_rustc("queued");
    let mut session = Session::start_with(
        "queued",
        &probed(1),
        &[("RAVUM_RUSTC", shim.to_str().unwrap())],
    );
    session.edit(&probed(2));
    session.wait_for("reload: change detected");
    session.events(5, "probe");
    session.edit(&probed(3));
    session.wait_for("reload: sources changed during the build");
    let from = session.log.len();
    session.wait_for("reload: change detected");
    let answered = session.log[from..]
        .iter()
        .filter(|line| line.starts_with("version "))
        .count();
    assert_eq!(answered, 5, "{}", session.log.join("\n"));
    session.wait_for("reload: applied (state kept)");
    assert_eq!(session.finish(), "{5;}");
    let _ = fs::remove_file(shim);
}

/// Exploratory campaign (not run by default): 100 000 events and 1 000 swaps,
/// one `rustc` build per swap. Every fifth swap changes the schema through
/// `migrate`. The host's resources are read from `/proc`.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "long: 1 000 rustc builds"]
fn endurance_100k_events_1000_swaps() {
    const SWAPS: u64 = 1000;
    let narrow = |step: u64| {
        format!(
            r#"struct Wide {{ count: i64, extra: bool }}
struct State {{ count: i64 }}

fn init() -> State effects(alloc) {{
    State {{ count: 0 }}
}}

fn migrate(old: Wide) -> State effects(alloc) {{
    State {{ count: old.count }}
}}

fn step(state: State, line: String) -> State effects(alloc) {{
    drop(line);
    State {{ count: state.count + {step} - {step} + 1 }}
}}

fn main() -> () effects(alloc) {{
    drop(step(init(), String::from("x")));
}}
"#
        )
    };
    let mut session = Session::start("endurance", COUNTER);
    let pid = session.child.id();
    let sample = |session: &Session| {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
        let field = |name: &str| -> u64 {
            let line = status.lines().find(|l| l.starts_with(name)).unwrap();
            line.split_whitespace().nth(1).unwrap().parse().unwrap()
        };
        let count = |path: String| fs::read_dir(path).unwrap().count();
        format!(
            "rss_kib={} threads={} fds={} mmaps={} module_copies={} children={}",
            field("VmRSS:"),
            field("Threads:"),
            count(format!("/proc/{pid}/fd")),
            fs::read_to_string(format!("/proc/{pid}/maps"))
                .unwrap()
                .lines()
                .count(),
            session.module_copies(),
            fs::read_to_string(format!("/proc/{pid}/task/{pid}/children"))
                .unwrap()
                .split_whitespace()
                .count(),
        )
    };
    let started = std::time::Instant::now();
    let mut wide = false;
    for swap in 1..=SWAPS {
        session.events(50, "tick");
        let migrates = swap % 5 == 0;
        wide ^= migrates;
        let source = if wide {
            widened(&format!(
                "State {{ count: old.count + {swap} - {swap}, extra: true }}"
            ))
        } else if swap > 5 {
            narrow(swap)
        } else {
            COUNTER.to_string()
        };
        // Once `State` is wide, its own schema needs no `migrate`.
        session.edit(&source);
        session.events(50, "tick");
        session.wait_for(if migrates {
            "reload: applied (state migrated)"
        } else {
            "reload: applied (state kept)"
        });
        session.log.clear();
        if swap == 1 || swap % 100 == 0 {
            eprintln!(
                "swap {swap}: {} elapsed_s={}",
                sample(&session),
                started.elapsed().as_secs()
            );
        }
    }
    let expected = if wide { "{100000;t;}" } else { "{100000;}" };
    assert_eq!(session.finish(), expected);
}
