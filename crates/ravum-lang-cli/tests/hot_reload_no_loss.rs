//! DEC-1227-1 — `watch --reload` loses no event and no state update
//! (HR-1.5, HR-1.10, HR-1.11). The state is the ordered list of the events
//! applied, so every assertion checks exactness, order and single application.

mod reload_session;

use reload_session::Session;
use std::io::{Read, Write};
use std::process::{Command, Stdio};

/// Records every event. `guard` runs first and may fail on it.
fn journal(guard: &str) -> String {
    format!(
        r#"use std::process;
struct State {{ log: Vec<String> }}

fn init() -> State effects(alloc) {{
    State {{ log: Vec::new() }}
}}

fn step(state: State, line: String) -> State effects(alloc, io, panic) {{
    {guard}
    let mut log: Vec<String> = state.log;
    log.push(line);
    State {{ log: log }}
}}

fn main() -> () effects(alloc, io, panic) {{
    drop(step(init(), String::from("x")));
}}
"#
    )
}

fn on(event: &str, action: &str) -> String {
    format!("if line == String::from(\"{event}\") {{\n        {action};\n    }}")
}

const PANIC: &str = "panic(\"no\")";
const DIE: &str = "process::exit(1)";
#[cfg(target_os = "linux")]
const HANG: &str = "loop {}";

/// The same journal on a wider schema, with a `migrate` from the narrow one.
fn migrated(guard: &str) -> String {
    format!(
        r#"use std::process;
struct Before {{ log: Vec<String> }}
struct State {{ log: Vec<String>, extra: bool }}

fn init() -> State effects(alloc) {{
    State {{ log: Vec::new(), extra: false }}
}}

fn migrate(old: Before) -> State effects(alloc) {{
    let mut log: Vec<String> = old.log;
    log.push(String::from("migrated"));
    State {{ log: log, extra: true }}
}}

fn step(state: State, line: String) -> State effects(alloc, io, panic) {{
    {guard}
    let mut log: Vec<String> = state.log;
    log.push(line);
    State {{ log: log, extra: state.extra }}
}}

fn main() -> () effects(alloc, io, panic) {{
    drop(step(init(), String::from("x")));
}}
"#
    )
}

fn send(session: &mut Session, events: &str) {
    for event in events.split(' ') {
        session.events(1, event);
    }
}

fn count(session: &Session, needle: &str) -> usize {
    session.log.iter().filter(|l| l.contains(needle)).count()
}

/// The canonical text of a list of events.
fn list(events: &str) -> String {
    let items: String = events.split(' ').map(|e| format!("\"{e}\";")).collect();
    format!("[{items}]")
}

const KEPT: &str = "the event and the state are kept";
const REPLAY: &str = "external effects made before the failure may happen again";

#[test]
fn a_failing_event_waits_for_a_fix_and_order_is_kept() {
    let bad = journal(&on("boom", PANIC));
    let mut session = Session::start("nl-held", &bad);
    send(&mut session, "a boom b c");
    session.wait_for(KEPT);
    // Refused versions keep both the state and the pending events.
    session.edit(&bad.replace("log.push(line);", "log.push(line;"));
    session.wait_for("reload: refused: the program has errors");
    session.edit(
        &bad.replace("{ log: Vec<String> }", "{ log: Vec<String>, n: i64 }")
            .replace(
                "State { log: Vec::new() }",
                "State { log: Vec::new(), n: 0 }",
            )
            .replace("State { log: log }", "State { log: log, n: state.n }"),
    );
    let refusal = session.wait_for("reload: refused");
    assert!(refusal.contains("state schema changed"), "{refusal}");
    // A version that still fails on the event keeps it.
    session.edit(&bad);
    session.wait_for("the event and the state are still kept");
    session.edit(&journal(""));
    session.wait_for("the kept event was applied");
    send(&mut session, "d");
    assert!(count(&session, REPLAY) >= 2);
    assert_eq!(session.finish(), format!("{{{};}}", list("a boom b c d")));
}

/// After a migrating swap has completed an event no revert is possible.
#[test]
fn a_panic_after_a_migration_keeps_the_event() {
    let mut session = Session::start("nl-migrate", &journal(""));
    send(&mut session, "a");
    session.edit(&migrated(&on("boom", PANIC)));
    session.wait_for("reload: applied (state migrated)");
    send(&mut session, "b boom c");
    session.wait_for(KEPT);
    session.edit(&migrated(""));
    session.wait_for("the kept event was applied");
    assert_eq!(
        session.finish(),
        format!("{{{};t;}}", list("a migrated b boom c"))
    );
}

/// The event fails on the old code; the fix changes the schema: the state is
/// migrated before the replay.
#[test]
fn a_fix_that_changes_the_schema_migrates_before_the_replay() {
    let mut session = Session::start("nl-fix-migrate", &journal(&on("boom", PANIC)));
    send(&mut session, "a boom b");
    session.wait_for(KEPT);
    session.edit(&migrated(""));
    session.wait_for("the kept event was applied");
    assert_eq!(
        session.finish(),
        format!("{{{};t;}}", list("a migrated boom b"))
    );
}

/// A second panic after the revert keeps the event instead of dropping it.
#[test]
fn an_event_that_also_fails_on_the_previous_module_is_kept() {
    let bad = journal(&on("boom", PANIC));
    let mut session = Session::start("nl-twice", &bad);
    send(&mut session, "a");
    session.edit(&bad);
    session.wait_for("reload: applied (state kept)");
    send(&mut session, "boom b");
    session.wait_for("reverted to the previous module");
    session.wait_for(KEPT);
    session.edit(&journal(""));
    session.wait_for("the kept event was applied");
    assert_eq!(session.finish(), format!("{{{};}}", list("a boom b")));
}

/// A dead module is restarted once with the kept state; if the event kills it
/// again, it waits for a fix instead of spinning.
#[test]
fn a_module_that_keeps_dying_is_restarted_once_and_loses_nothing() {
    let mut session = Session::start("nl-die", &journal(&on("die", DIE)));
    send(&mut session, "a b die c");
    session.wait_for("restarted the module with the kept state");
    session.wait_for(KEPT);
    session.edit(&journal(""));
    session.wait_for("the kept event was applied");
    assert_eq!(count(&session, "restarted the module"), 1);
    assert_eq!(session.finish(), format!("{{{};}}", list("a b die c")));
}

/// A death at activation of a migrating version returns to the old schema.
#[test]
fn a_death_right_after_a_migration_reverts_with_the_old_state() {
    let mut session = Session::start("nl-die-activation", &journal(""));
    send(&mut session, "a");
    session.edit(&migrated(&on("die", DIE)));
    session.wait_for("reload: applied (state migrated)");
    send(&mut session, "die b");
    session.wait_for("reverted to the previous module");
    assert_eq!(session.finish(), format!("{{{};}}", list("a die b")));
}

/// A module killed from outside is restarted with its state.
#[cfg(target_os = "linux")]
#[test]
fn a_module_killed_from_outside_is_restarted_with_its_state() {
    let echo = format!(
        "use std::io;\n{}",
        journal(&on("b", "io::eprintln(\"seen b\")"))
    );
    let mut session = Session::start("nl-kill", &echo);
    send(&mut session, "a b");
    session.wait_for("seen b");
    // The reply of `b` may still be on its way.
    std::thread::sleep(std::time::Duration::from_millis(500));
    let pid = session.child.id();
    // The modules are children of whichever host thread spawned them.
    let children: String = std::fs::read_dir(format!("/proc/{pid}/task"))
        .unwrap()
        .map(|task| {
            std::fs::read_to_string(task.unwrap().path().join("children")).unwrap_or_default()
        })
        .collect();
    assert!(!children.trim().is_empty());
    // A terminal Ctrl+C goes to the host's process group, not to its modules.
    let group = |id: &str| {
        let stat = std::fs::read_to_string(format!("/proc/{id}/stat")).unwrap();
        let after = stat.rsplit(')').next().unwrap();
        after.split_whitespace().nth(2).unwrap().to_string()
    };
    for module in children.split_whitespace() {
        assert_ne!(group(module), group(&pid.to_string()));
    }
    for module in children.split_whitespace() {
        let killed = std::process::Command::new("kill")
            .args(["-9", module])
            .status()
            .unwrap();
        assert!(killed.success());
    }
    send(&mut session, "c");
    session.wait_for("restarted the module with the kept state");
    assert_eq!(session.finish(), format!("{{{};}}", list("a b c")));
}

/// The end of the input with a pending event is a reported failure.
#[test]
fn the_end_of_input_with_a_pending_event_is_not_a_success() {
    let mut session = Session::start("nl-eof", &journal(&on("boom", PANIC)));
    send(&mut session, "a boom b c");
    let (log, code) = session.close();
    assert_eq!(code, Some(1), "{log}");
    assert!(log.contains("3 unprocessed event(s)"), "{log}");
    assert!(
        log.contains(&format!("state at exit {{{};}}", list("a"))),
        "{log}"
    );
}

/// More events than the queue holds: the producer waits and nothing is lost.
#[test]
fn a_full_queue_behind_a_held_event_loses_nothing() {
    let mut session = Session::start("nl-full", &journal(&on("boom", PANIC)));
    let mut input = session.input.take().unwrap();
    let writer = std::thread::spawn(move || {
        writeln!(input, "boom").unwrap();
        // Far more than the queue and the pipe hold.
        let filler = "y".repeat(100);
        for _ in 0..3000 {
            writeln!(input, "{filler}").unwrap();
        }
        input
    });
    session.wait_for(KEPT);
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(!writer.is_finished(), "the producer was not held back");
    session.edit(&journal(""));
    session.wait_for("the kept event was applied");
    session.input = Some(writer.join().unwrap());
    let state = session.finish();
    assert!(state.starts_with("{[\"boom\";"), "{}", &state[..40]);
    assert_eq!(state.matches('y').count(), 300_000);
}

#[cfg(unix)]
fn interrupt(session: &Session) {
    let status = std::process::Command::new("kill")
        .args(["-INT", &session.child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
}

/// A stop request processes the events already read, with the input still open.
#[cfg(unix)]
#[test]
fn a_stop_request_drains_the_queued_events() {
    let slow = journal("let mut i: i64 = 0;\n    while i < 200000 {\n        i = i + 1;\n    }");
    let mut session = Session::start("nl-drain", &slow);
    session.events(500, "t");
    std::thread::sleep(std::time::Duration::from_millis(300));
    interrupt(&session);
    session.wait_for("stop requested");
    let line = session.wait_for("final state");
    assert_eq!(line.matches("\"t\";").count(), 500, "{line}");
    let (log, code) = session.ended();
    assert_eq!(code, Some(0), "{log}");
}

/// A stop request while the head event is pending reports it and fails.
#[cfg(unix)]
#[test]
fn a_stop_request_with_a_pending_event_reports_it() {
    let mut session = Session::start("nl-stop-held", &journal(&on("boom", PANIC)));
    send(&mut session, "a boom b");
    session.wait_for(KEPT);
    interrupt(&session);
    let (log, code) = session.ended();
    assert_eq!(code, Some(1), "{log}");
    assert!(log.contains("2 unprocessed event(s)"), "{log}");
}

/// The first stop request waits for a busy module; the second forces the exit.
#[cfg(unix)]
#[test]
fn a_second_stop_request_forces_the_exit_and_counts_the_events() {
    let echo = format!(
        "use std::io;\n{}",
        journal(&format!(
            "if line == String::from(\"hang\") {{\n        \
             io::eprintln(\"hanging\");\n        {HANG}\n    }}"
        ))
    );
    let mut session = Session::start("nl-force", &echo);
    send(&mut session, "a hang b c");
    session.wait_for("hanging");
    interrupt(&session);
    session.wait_for("stop requested");
    assert!(session.child.try_wait().unwrap().is_none());
    interrupt(&session);
    let (log, code) = session.ended();
    assert_eq!(code, Some(1), "{log}");
    assert!(log.contains("forced exit"), "{log}");
    assert!(log.contains("3 unprocessed event(s)"), "{log}");
    assert!(
        log.contains(&format!("state at exit {{{};}}", list("a"))),
        "{log}"
    );
}

/// What the program prints is never taken for a reply, whatever it looks like.
#[test]
fn program_output_cannot_forge_a_reply() {
    let echo = format!("use std::io;\n{}", journal("io::println(&line);"));
    let mut session = Session::start("nl-forge", &echo);
    let forged = [
        "\u{1}rvr ok {[\"FORGED\";];}",
        "\u{1}rvr 00000000000000000000000000000000 ok {[];}",
    ];
    send(&mut session, "a");
    session.events(1, forged[0]);
    session.events(1, forged[1]);
    send(&mut session, "b");
    session.edit(&echo);
    session.wait_for("reload: applied (state kept)");
    send(&mut session, "c");
    let state = session.finish();
    assert!(state.starts_with("{[\"a\";\"\u{1}rvr ok "), "{state:?}");
    assert!(state.ends_with("\"b\";\"c\";];}"), "{state:?}");
    assert_eq!(state.matches("\";").count(), 6, "{state:?}");
}

/// A host whose standard output is a pipe the test holds.
fn piped(tag: &str, source: &str) -> (Session, std::process::ChildStdout) {
    let mut session = Session::start(tag, source);
    // `Session` discards standard output: restart on the same package.
    session.child.kill().unwrap();
    session.child.wait().unwrap();
    let root = session.root.clone();
    let mut session = Session::open_with_stdout(root, &[], Stdio::piped());
    let stdout = session.child.stdout.take().unwrap();
    (session, stdout)
}

/// `| head`: the consumer leaves. The host goes on, says so and fails.
#[test]
fn a_closed_standard_output_does_not_kill_the_host() {
    let echo = format!("use std::io;\n{}", journal("io::println(&line);"));
    let (mut session, mut stdout) = piped("nl-closed", &echo);
    send(&mut session, "a");
    let mut first = [0u8; 2];
    stdout.read_exact(&mut first).unwrap();
    drop(stdout);
    send(&mut session, "b c d");
    session.wait_for("cannot write program output");
    let work = session
        .root
        .join(format!(".ravum/watch/reload-{}", session.child.id()));
    drop(session.input.take());
    session.wait_for(&format!("final state {{{};}}", list("a b c d")));
    assert_eq!(session.child.wait().unwrap().code(), Some(1));
    assert!(!work.exists());
}

#[cfg(target_os = "linux")]
fn signal(session: &Session, name: &str) {
    let status = Command::new("kill")
        .args([name, &session.child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
}

/// A consumer that stops reading does not defeat the second stop request.
#[cfg(unix)]
#[test]
fn a_blocked_standard_output_does_not_prevent_a_forced_exit() {
    let echo = format!("use std::io;\n{}", journal("io::println(&line);"));
    let (mut session, stdout) = piped("nl-blocked", &echo);
    let mut input = session.input.take().unwrap();
    std::thread::spawn(move || {
        let line = "y".repeat(1000);
        while writeln!(input, "{line}").is_ok() {}
    });
    std::thread::sleep(std::time::Duration::from_secs(3));
    interrupt(&session);
    session.wait_for("stop requested");
    assert!(session.child.try_wait().unwrap().is_none());
    let started = std::time::Instant::now();
    interrupt(&session);
    session.wait_for("unprocessed event(s)");
    assert_eq!(session.child.wait().unwrap().code(), Some(1));
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    drop(stdout);
}

/// The second stop request does not wait for a build to end.
#[cfg(unix)]
#[test]
fn a_second_stop_request_interrupts_a_build() {
    let shim = reload_session::slow_rustc("nl-build", 20);
    let counter = journal("");
    let mut session = Session::start("nl-build", &counter);
    let root = session.root.clone();
    session.child.kill().unwrap();
    session.child.wait().unwrap();
    // Cached artifacts start the host without the slow compiler.
    let envs = [("RAVUM_RUSTC", shim.to_str().unwrap())];
    let mut session = Session::open(root, &envs);
    send(&mut session, "a");
    session.edit(&journal(&on("x", PANIC)));
    session.wait_for("reload: change detected");
    let started = std::time::Instant::now();
    interrupt(&session);
    std::thread::sleep(std::time::Duration::from_millis(200));
    interrupt(&session);
    session.wait_for("forced exit");
    // Nothing was left unprocessed.
    session.wait_for(&format!("final state {{{};}}", list("a")));
    session.child.wait().unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    let _ = std::fs::remove_file(shim);
}

/// The module processes of a host, found through `/proc`.
#[cfg(target_os = "linux")]
fn modules(session: &Session) -> Vec<String> {
    let pid = session.child.id();
    std::fs::read_dir(format!("/proc/{pid}/task"))
        .unwrap()
        .filter_map(|task| std::fs::read_to_string(task.ok()?.path().join("children")).ok())
        .flat_map(|list| {
            list.split_whitespace()
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Gone, or a zombie nobody reaped yet: not running either way.
#[cfg(target_os = "linux")]
fn stopped(id: &str) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{id}/stat")).unwrap_or_default();
    stat.rsplit(')')
        .next()
        .and_then(|rest| rest.split_whitespace().next())
        .is_none_or(|state| state == "Z")
}

/// A hang-up, a quit or a kill of the host leaves no module spinning.
#[cfg(target_os = "linux")]
#[test]
fn a_spinning_module_never_outlives_the_host() {
    let echo = format!(
        "use std::io;\n{}",
        journal(&format!(
            "if line == String::from(\"hang\") {{\n        \
             io::eprintln(\"hanging\");\n        {HANG}\n    }}"
        ))
    );
    for name in ["-HUP", "-QUIT", "-KILL"] {
        let mut session = Session::start("nl-orphan", &echo);
        send(&mut session, "a hang");
        session.wait_for("hanging");
        let found = modules(&session);
        assert!(!found.is_empty());
        signal(&session, name);
        if name != "-KILL" {
            session.wait_for("1 unprocessed event(s)");
        }
        session.child.wait().unwrap();
        let started = std::time::Instant::now();
        while !found.iter().all(|id| stopped(id)) {
            assert!(
                started.elapsed() < reload_session::WAIT,
                "{name}: {found:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

/// An input line that is still being written does not hold a stop back, and is
/// reported as not processed.
#[cfg(unix)]
#[test]
fn a_stop_request_does_not_wait_for_an_incomplete_line() {
    let mut session = Session::start("nl-half", &journal(""));
    let input = session.input.as_mut().unwrap();
    input.write_all(b"a\nhalf").unwrap();
    input.flush().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let started = std::time::Instant::now();
    interrupt(&session);
    session.wait_for("4 byte(s) of an incomplete input line");
    session.wait_for(&format!("state at exit {{{};}}", list("a")));
    assert_eq!(session.child.wait().unwrap().code(), Some(1));
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

/// A package whose `init` prints 3 000 lines and fails.
fn failing_start(tag: &str) -> std::process::Child {
    let source = r#"use std::io;
struct State { count: i64 }

fn init() -> State effects(alloc, io, panic) {
    let mut i: i64 = 0;
    while i < 3000 {
        io::println("a line of the program, long enough to fill the pipe of the host");
        i = i + 1;
    }
    panic("no start");
    State { count: 0 }
}

fn step(state: State, line: String) -> State effects(alloc) {
    drop(line);
    state
}

fn main() -> () effects(alloc) {}
"#;
    let root = std::env::temp_dir().join(format!("ravum-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("ravum.toml"),
        "[package]\nname = \"counter\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(root.join("src/main.rv"), source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(["watch", "--reload", "."])
        .current_dir(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// A start that fails still delivers what the program printed, or says it
/// could not.
#[test]
fn a_failed_start_loses_no_program_output() {
    let mut child = failing_start("nl-start-slow");
    let mut stdout = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut all = Vec::new();
        let mut piece = [0u8; 1024];
        loop {
            match stdout.read(&mut piece).unwrap() {
                0 => return all,
                count => all.extend_from_slice(&piece[..count]),
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    });
    let done = child.wait_with_output().unwrap();
    let log = String::from_utf8_lossy(&done.stderr);
    assert_eq!(done.status.code(), Some(1), "{log}");
    assert!(log.contains("cannot start"), "{log}");
    let all = reader.join().unwrap();
    assert_eq!(all.iter().filter(|&&b| b == b'\n').count(), 3000, "{log}");

    let mut child = failing_start("nl-start-closed");
    drop(child.stdout.take());
    let done = child.wait_with_output().unwrap();
    let log = String::from_utf8_lossy(&done.stderr);
    assert_eq!(done.status.code(), Some(1), "{log}");
    assert!(
        log.contains("some program output was not delivered"),
        "{log}"
    );
}

/// Output without a newline is forwarded in pieces while the call still runs,
/// and none of it is lost.
#[test]
fn a_long_output_line_is_forwarded_in_pieces() {
    let long = r#"if line == String::from("big") {
        let mut i: i64 = 0;
        while i < 20000 {
            io::print("0123456789");
            i = i + 1;
        }
    }
    if line == String::from("hang") {
        loop {}
    }"#;
    let (mut session, mut stdout) = piped("nl-long", &format!("use std::io;\n{}", journal(long)));
    let (sizes, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut piece = [0u8; 4096];
        while let Ok(count) = stdout.read(&mut piece) {
            if count == 0 || sizes.send(piece[..count].to_vec()).is_err() {
                return;
            }
        }
    });
    send(&mut session, "big big hang");
    let mut all = Vec::new();
    // Two full lines of 200 000 bytes, less what may still be buffered.
    while all.len() < 390_000 {
        all.extend(received.recv_timeout(reload_session::WAIT).unwrap());
    }
    assert!(all
        .iter()
        .enumerate()
        .all(|(i, b)| *b == b'0' + (i % 10) as u8));
}
