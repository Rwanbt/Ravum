use super::*;
use std::fs;

fn observe(session: &mut Option<Session>) -> (u64, String) {
    let s = session.as_mut().unwrap();
    s.runner.poll();
    (
        s.runner.generation(),
        s.runner.run_nullary(s.engine.messages()).render(),
    )
}

#[test]
fn the_poll_interval_follows_the_scan_cost_within_its_bounds() {
    let us = Duration::from_micros;
    assert_eq!(poll_interval(us(0)), MIN_POLL);
    assert_eq!(poll_interval(us(100)), MIN_POLL);
    assert_eq!(poll_interval(us(400)), Duration::from_millis(40));
    assert_eq!(poll_interval(us(2_000)), MAX_POLL);
    assert_eq!(poll_interval(Duration::MAX), MAX_POLL);
}

#[test]
fn stale_start_error_and_restore_match_cold() {
    let file = std::env::temp_dir().join(format!("watch-snapshot-{}.rv", std::process::id()));
    let mut target = Target::File(file.clone());
    let (mut session, mut incr) = (None, Default::default());
    let write = |v| fs::write(&file, format!("fn check() -> i64 {{ {v} }}\n")).unwrap();
    let mut build = |text, replacement| {
        write(text);
        let mut seen = target.contents();
        let mut edit: Option<&str> = replacement;
        rebuild(
            &mut target,
            Some("check"),
            &mut session,
            &mut incr,
            &mut seen,
            || {
                if let Some(next) = edit.take() {
                    write(next);
                }
            },
        );
        assert!(edit.is_none());
        observe(&mut session)
    };
    let initial = build("1", Some("2"));
    assert_eq!(initial, (1, "value i64 2".into()));
    assert_eq!(build("3", Some("(")), initial);
    assert_eq!(build("true", None), initial);
    assert_eq!(build("4", Some("2")), (2, initial.1));
    let warm = build("5", Some("6"));
    let mut cold = None;
    let mut seen = target.contents();
    rebuild(
        &mut target,
        Some("check"),
        &mut cold,
        &mut Default::default(),
        &mut seen,
        || {},
    );
    assert_eq!(warm, (3, observe(&mut cold).1));
    assert_eq!(warm.1, "value i64 6");
    fs::remove_file(file).unwrap();
}

#[test]
fn package_churn_is_bounded_and_keeps_previous_generation() {
    let root = std::env::temp_dir().join(format!("watch-churn-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("ravum.toml"),
        r#"[package]
name = "churn"
version = "0.1.0"
edition = "core-1.0"
"#,
    )
    .unwrap();
    fs::write(
        root.join("src/main.rv"),
        "mod calc;\nfn main() {}\nfn check() -> i64 { calc::value() }\n",
    )
    .unwrap();
    let module = root.join("src/calc.rv");
    let write = |n| fs::write(&module, format!("pub fn value() -> i64 {{ {n} }}\n")).unwrap();
    let mut target = Target::Package(PackageWatch {
        root: root.clone(),
        cache: ParseCache::default(),
        file_ids: Default::default(),
        loaded_paths: Default::default(),
    });
    let (mut session, mut incr) = (None, Default::default());
    write(0);
    let mut seen = target.contents();
    let mut build = |hook: &mut dyn FnMut()| {
        let settled = rebuild(
            &mut target,
            Some("check"),
            &mut session,
            &mut incr,
            &mut seen,
            hook,
        );
        (settled, observe(&mut session))
    };
    assert_eq!(build(&mut || {}), (true, (1, "value i64 0".into())));
    let mut n = 1;
    write(n);
    let retained = build(&mut || {
        n += 1;
        write(n);
    });
    assert_eq!(n, 17);
    assert_eq!(retained, (false, (1, "value i64 0".into())));
    // Exhaustion keeps the previous generation active and leaves the newest
    // observed bytes unsettled: the next poll must retry even without a new
    // edit.
    let bytes = target.contents();
    assert_eq!(seen, bytes);
    assert!(!skip_poll(retained.0, &bytes, &seen));
    assert!(skip_poll(true, &bytes, &seen));
    let settled = rebuild(
        &mut target,
        Some("check"),
        &mut session,
        &mut incr,
        &mut seen,
        || {},
    );
    assert!(settled);
    assert_eq!(observe(&mut session), (2, "value i64 17".into()));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn edit_at_migration_commit_does_not_replace_the_active_generation() {
    let file = std::env::temp_dir().join(format!("watch-migration-{}.rv", std::process::id()));
    let initial = r#"
struct State { gain: f32, }
fn init() -> State { State { gain: 1.0 } }
fn process_sample(state: &mut State, input: f32) -> f32 { input * state.gain }
"#;
    let migration = r#"
struct Before { gain: f32, }
struct State { gain: f32, extra: f32, }
fn init() -> State { State { gain: 2.0, extra: 0.0 } }
fn migrate(old: Before) -> State { State { gain: old.gain, extra: 1.0 } }
fn process_sample(state: &mut State, input: f32) -> f32 { input * state.gain + state.extra }
"#;
    fs::write(&file, initial).unwrap();
    let mut target = Target::File(file.clone());
    let (mut session, mut incr) = (None, Default::default());
    let mut seen = target.contents();
    assert!(rebuild(
        &mut target,
        None,
        &mut session,
        &mut incr,
        &mut seen,
        || {}
    ));
    let active = session.as_ref().unwrap().runner.generation();

    fs::write(&file, migration).unwrap();
    seen = target.contents();
    let mut checks = 0;
    assert!(rebuild(
        &mut target,
        None,
        &mut session,
        &mut incr,
        &mut seen,
        || {
            checks += 1;
            if checks == 2 {
                fs::write(&file, "(").unwrap();
            }
        }
    ));
    assert_eq!(
        checks, 2,
        "guard ran after compilation and again after migration"
    );
    let runner = &mut session.as_mut().unwrap().runner;
    assert!(
        !runner.poll(),
        "stale migration must never reach the mailbox"
    );
    assert_eq!(runner.generation(), active);
    assert_eq!(runner.process_sample(2.0), 2.0);
    fs::remove_file(file).unwrap();
}

#[test]
fn dependency_edit_before_publication_rebuilds_from_the_new_snapshot() {
    let dir = std::env::temp_dir().join(format!("watch-dependency-{}", std::process::id()));
    let app = dir.join("app");
    let util = dir.join("util");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::create_dir_all(util.join("src")).unwrap();
    let manifest = |name| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n")
    };
    fs::write(
        app.join("ravum.toml"),
        manifest("app") + "\n[dependencies]\nutil = { path = \"../util\" }\n",
    )
    .unwrap();
    fs::write(util.join("ravum.toml"), manifest("util")).unwrap();
    fs::write(
        app.join("src/main.rv"),
        "fn main() {}\nfn check() -> i64 { util::value() }\n",
    )
    .unwrap();
    let dependency = util.join("src/lib.rv");
    let write = |value| {
        fs::write(
            &dependency,
            format!("pub fn value() -> i64 {{ {value} }}\n"),
        )
        .unwrap();
    };
    write(1);
    let mut target = Target::Package(PackageWatch {
        root: app,
        cache: ParseCache::default(),
        file_ids: Default::default(),
        loaded_paths: Default::default(),
    });
    let mut seen = target.contents();
    let (mut session, mut incr) = (None, Default::default());
    assert!(rebuild(
        &mut target,
        Some("check"),
        &mut session,
        &mut incr,
        &mut seen,
        || {}
    ));
    assert_eq!(observe(&mut session), (1, "value i64 1".into()));
    assert!(seen
        .iter()
        .any(|(path, _)| path == &dependency.canonicalize().unwrap()));

    write(2);
    seen = target.contents();
    let mut edit = true;
    assert!(rebuild(
        &mut target,
        Some("check"),
        &mut session,
        &mut incr,
        &mut seen,
        || {
            if std::mem::take(&mut edit) {
                write(3);
            }
        }
    ));
    assert_eq!(observe(&mut session), (2, "value i64 3".into()));
    fs::remove_dir_all(dir).unwrap();
}

/// H2: the sources move after the candidate is in the runner's mailbox, so
/// the freshness guard of `update_if` has already passed. Without
/// `withdraw`, the next safepoint would adopt it.
#[test]
fn a_dependency_broken_after_publication_withdraws_the_candidate() {
    let dir = std::env::temp_dir().join(format!("watch-withdraw-{}", std::process::id()));
    let app = dir.join("app");
    let util = dir.join("util");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::create_dir_all(util.join("src")).unwrap();
    let manifest = |name| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n")
    };
    fs::write(
        app.join("ravum.toml"),
        manifest("app") + "\n[dependencies]\nutil = { path = \"../util\" }\n",
    )
    .unwrap();
    fs::write(util.join("ravum.toml"), manifest("util")).unwrap();
    fs::write(
        app.join("src/main.rv"),
        "fn main() {}\nfn check() -> i64 { util::value() }\n",
    )
    .unwrap();
    let dependency = util.join("src/lib.rv");
    let write = |body: &str| {
        fs::write(&dependency, format!("pub fn value() -> i64 {{ {body} }}\n")).unwrap();
    };
    write("1");
    let mut target = Target::Package(PackageWatch {
        root: app,
        cache: ParseCache::default(),
        file_ids: Default::default(),
        loaded_paths: Default::default(),
    });
    let (mut session, mut incr) = (None, Default::default());
    // `then` replaces the dependency at the second freshness check: the first
    // one guards the commit, the second one the adoption.
    let mut build = |session: &mut Option<Session>, then: Option<&str>| {
        let mut seen = target.contents();
        let mut checks = 0;
        assert!(rebuild(
            &mut target,
            Some("check"),
            session,
            &mut incr,
            &mut seen,
            || {
                checks += 1;
                if let Some(body) = then.filter(|_| checks == 2) {
                    write(body);
                }
            }
        ));
        checks
    };
    build(&mut session, None);
    assert_eq!(observe(&mut session), (1, "value i64 1".into()));

    // Broken dependency: the rebuild that follows is rejected, and the
    // candidate built from the old text is no longer in the mailbox.
    write("2");
    assert_eq!(build(&mut session, Some("true")), 2);
    let s = session.as_mut().unwrap();
    assert!(!s.runner.poll(), "withdrawn candidate reached the runner");
    assert_eq!(observe(&mut session), (1, "value i64 1".into()));

    // Stale but valid: only the newest text is adopted (generation 3 was
    // withdrawn, never run).
    write("3");
    build(&mut session, Some("4"));
    assert_eq!(observe(&mut session), (4, "value i64 4".into()));

    fs::remove_dir_all(dir).unwrap();
}

/// A published migrating candidate has not run `migrate` yet: an edit landing
/// then withdraws it too, and the old state and code keep running.
#[test]
fn an_edit_after_a_migration_is_published_withdraws_it() {
    let file = std::env::temp_dir().join(format!("watch-withdraw-mig-{}.rv", std::process::id()));
    let initial = r#"
struct State { gain: f32, }
fn init() -> State { State { gain: 1.0 } }
fn process_sample(state: &mut State, input: f32) -> f32 { input * state.gain }
"#;
    let migration = r#"
struct Before { gain: f32, }
struct State { gain: f32, extra: f32, }
fn init() -> State { State { gain: 2.0, extra: 0.0 } }
fn migrate(old: Before) -> State { State { gain: old.gain, extra: 1.0 } }
fn process_sample(state: &mut State, input: f32) -> f32 { input * state.gain + state.extra }
"#;
    fs::write(&file, initial).unwrap();
    let mut target = Target::File(file.clone());
    let (mut session, mut incr) = (None, Default::default());
    let mut seen = target.contents();
    assert!(rebuild(
        &mut target,
        None,
        &mut session,
        &mut incr,
        &mut seen,
        || {}
    ));
    fs::write(&file, migration).unwrap();
    seen = target.contents();
    let mut checks = 0;
    assert!(rebuild(
        &mut target,
        None,
        &mut session,
        &mut incr,
        &mut seen,
        || {
            checks += 1;
            if checks == 2 {
                fs::write(&file, "(").unwrap();
            }
        }
    ));
    assert_eq!(checks, 2, "after compilation, before adoption");
    let runner = &mut session.as_mut().unwrap().runner;
    assert!(!runner.poll(), "withdrawn migration reached the runner");
    assert_eq!((runner.generation(), runner.state_words().len()), (1, 1));
    assert_eq!(runner.process_sample(2.0), 2.0);
    fs::remove_file(file).unwrap();
}

/// Oracle: the IR of a warm session, syntax errors and refusals included,
/// is the IR of a cold one, and an error does not drop the checked bodies.
#[test]
fn warm_ir_equals_cold_ir_across_syntax_errors_and_refusals() {
    let program = |scale: &str, ty: &str, body: &str| {
        format!(
            "const SCALE: i64 = {scale};\nfn id<T>(x: T) -> T {{ x }}\n\
             fn twice(x: {ty}) -> {ty} {{ id(x) + id(x) }}\n\
             fn untouched(x: i64) -> i64 {{ x * SCALE }}\n\
             fn check() -> i64 {{ {body} }}\n"
        )
    };
    let base = program("2", "i64", "twice(untouched(1))");
    let edits = [
        base.clone(),
        "fn check( {".to_string(),
        program("3", "i64", "twice(untouched(1))"),
        program("3", "i32", "twice(untouched(1) as i32) as i64"),
        program("3", "i32", "twice(2) as i64 + untouched(3)"),
        // Functions, types and generic instances added, changed and removed.
        format!("{base}fn extra() -> i64 {{ 7 }}\n"),
        program("2", "i64", "extra()") + "fn extra() -> i64 { untouched(7) }\n",
        program("2", "i64", "extra()"),
        "struct P { a: i64 }\n".to_string() + &program("2", "i64", "id(P { a: 4 }.a)"),
        "struct P { b: i64, a: i64 }\n".to_string()
            + &program("2", "i64", "id(P { b: 1, a: 4 }.a)"),
        "struct P { a: i64 }\n".to_string() + &program("2", "i64", "P { b: 1 }.a"),
        "enum E { V(i64), N }\nfn pick<T>(a: T, b: T) -> T { drop(b); a }\n".to_string()
            + &program(
                "2",
                "i64",
                "match pick(E::V(5), E::N) { E::V(n) => pick(n, 1), E::N => 0 }",
            ),
        program("2", "i64", "pick(1, 2)"),
        "fn".to_string(),
        format!("// moved\n{base}"),
        base.clone(),
    ];
    let mut warm = RetainedCheck::default();
    let (mut accepted, mut reusing) = (0, 0);
    for (step, text) in edits.iter().enumerate() {
        let had_state = warm.is_warm();
        let got = compile_incremental(text, Some("check"), &mut warm, &mut Stages::from_env());
        let cold = compile_incremental(
            text,
            Some("check"),
            &mut Default::default(),
            &mut Stages::from_env(),
        );
        assert_eq!(got, cold, "step {step}");
        assert!(!had_state || warm.is_warm(), "state dropped at step {step}");
        accepted += usize::from(got.is_ok());
        reusing += usize::from(got.is_ok() && warm.reused_bodies() > 0);
    }
    // All but the two syntax errors and the three edits that use a removed
    // function, field or generic: the comparison is not between two refusals.
    assert_eq!(accepted, edits.len() - 5, "accepted {accepted}");
    // The equality above also covers IR built from reused facts.
    assert!(reusing >= 4, "accepted versions reusing bodies: {reusing}");
    // The last edit removes a leading comment: every body is reused.
    assert_eq!(warm.reused_bodies(), 4);
}

#[cfg(unix)]
#[test]
fn package_files_are_canonical_and_listed_once() {
    let base = std::env::temp_dir().join(format!("watch-files-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(base.join("package/src/sub")).unwrap();
    for file in ["package/ravum.toml", "package/src/sub/a.rv", "outside.rv"] {
        fs::write(base.join(file), "").unwrap();
    }
    std::os::unix::fs::symlink(base.join("outside.rv"), base.join("package/src/link.rv")).unwrap();
    std::os::unix::fs::symlink(base.join("package"), base.join("alias")).unwrap();

    let real = base.canonicalize().unwrap();
    let mut watch = PackageWatch::new(base.join("alias"));
    watch.loaded_paths.insert(real.join("package/src/sub/a.rv"));
    assert_eq!(
        watch.files(),
        ["outside.rv", "package/ravum.toml", "package/src/sub/a.rv"].map(|file| real.join(file))
    );
    fs::remove_dir_all(base).unwrap();
}
