//! DEC-1227-1 — `watch --reload` loses no event and no state update
//! (HR-1.5, HR-1.10, HR-1.11). The state is the ordered list of the events
//! applied, so every assertion checks exactness, order and single application.

mod reload_session;

use reload_session::Session;
use std::io::Write;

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

/// Close the input and return every message with the exit code.
fn close(mut session: Session) -> (String, Option<i32>) {
    drop(session.input.take());
    ended(session)
}

/// Wait for the host to exit on its own.
fn ended(mut session: Session) -> (String, Option<i32>) {
    while let Ok(line) = session.messages.recv_timeout(reload_session::WAIT) {
        session.log.push(line);
    }
    let status = session.child.wait().unwrap();
    let _ = std::fs::remove_dir_all(&session.root);
    (session.log.join("\n"), status.code())
}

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
    let (log, code) = close(session);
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
    let (log, code) = ended(session);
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
    let (log, code) = ended(session);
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
    let (log, code) = ended(session);
    assert_eq!(code, Some(1), "{log}");
    assert!(log.contains("forced exit"), "{log}");
    assert!(log.contains("3 unprocessed event(s)"), "{log}");
    assert!(
        log.contains(&format!("state at exit {{{};}}", list("a"))),
        "{log}"
    );
}
