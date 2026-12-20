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
fn stale_start_error_and_restore_match_cold() {
    let file = std::env::temp_dir().join(format!("watch-snapshot-{}.rv", std::process::id()));
    let mut target = Target::File(file.clone());
    let (mut session, mut incr) = (None, None);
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
        &mut None,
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
    });
    let (mut session, mut incr) = (None, None);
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
