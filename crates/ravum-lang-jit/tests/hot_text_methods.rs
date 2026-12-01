//! T15: a per-function hot swap that reaches the text methods (`lines`,
//! `contains`). The swapped result must equal a fresh compile of the same
//! program, and a signature change is still refused fail-closed.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run, DEFAULT_STEPS};
use ravum_lang_jit::hot::{HotEngine, Refusal};

/// `count` counts the lines, `check` turns that into a number and folds in a
/// `contains` answer, so both text methods sit behind the entry.
fn program(count_extra: &str, needle: &str) -> String {
    format!(
        r#"fn count(text: &String) -> i64 effects(alloc) {{
    return text.lines().len() as i64{count_extra};
}}
fn check() -> i64 effects(alloc) {{
    let t = String::from("a\nb\nc");
    let mut n = count(&t) * 10;
    if t.contains("{needle}") {{
        n = n + 1;
    }}
    return n;
}}
"#
    )
}

#[test]
fn a_swap_across_the_text_methods_matches_a_fresh_compile() {
    let v1 = compile_source(&program("", "b")).unwrap();
    let (mut engine, mut runner) = HotEngine::start(&v1, "check").unwrap();
    assert_eq!(
        runner.run_nullary(engine.messages()).render(),
        "value i64 31"
    );

    // `contains` answer flips: only the entry is recompiled.
    let v2 = compile_source(&program("", "z")).unwrap();
    let report = engine.update(&v2).unwrap();
    assert_eq!(report.recompiled, vec!["check".to_string()]);
    // A published version takes effect at the next safepoint.
    assert_eq!(
        runner.run_nullary(engine.messages()).render(),
        "value i64 31"
    );
    assert!(runner.poll());
    assert_eq!(
        runner.run_nullary(engine.messages()).render(),
        "value i64 30"
    );
    // The swapped module agrees with a fresh run of the same source.
    assert_eq!(run(&v2, "check", DEFAULT_STEPS).render(), "value i64 30");

    // A helper change (`lines` count) propagates through the caller.
    let v3 = compile_source(&program(" + 1", "z")).unwrap();
    let report = engine.update(&v3).unwrap();
    assert_eq!(report.recompiled, vec!["count".to_string()]);
    assert!(runner.poll());
    assert_eq!(
        runner.run_nullary(engine.messages()).render(),
        "value i64 40"
    );
    assert_eq!(run(&v3, "check", DEFAULT_STEPS).render(), "value i64 40");
}

#[test]
fn a_changed_entry_signature_is_refused_and_the_old_version_stays() {
    let v1 = compile_source(&program("", "b")).unwrap();
    let (mut engine, mut runner) = HotEngine::start(&v1, "check").unwrap();
    assert_eq!(
        runner.run_nullary(engine.messages()).render(),
        "value i64 31"
    );

    let bad = compile_source(
        "fn count(text: &String) -> i64 effects(alloc) { return text.lines().len() as i64; }\nfn check() -> f64 effects(alloc) { return 3.0; }\n",
    )
    .unwrap();
    assert!(matches!(
        engine.update(&bad),
        Err(Refusal::EntrySignature(_))
    ));
    assert!(!runner.poll());
    assert_eq!(
        runner.run_nullary(engine.messages()).render(),
        "value i64 31"
    );
}

#[test]
fn an_empty_text_still_has_no_line_after_a_swap() {
    let v1 = compile_source(
        "fn count(text: &String) -> i64 effects(alloc) { return text.lines().len() as i64; }\nfn check() -> i64 effects(alloc) { return count(&String::from(\"\")); }\n",
    )
    .unwrap();
    let (mut engine, mut runner) = HotEngine::start(&v1, "check").unwrap();
    assert_eq!(
        runner.run_nullary(engine.messages()).render(),
        "value i64 0"
    );

    let v2 = compile_source(
        "fn count(text: &String) -> i64 effects(alloc) { return text.lines().len() as i64 + 1; }\nfn check() -> i64 effects(alloc) { return count(&String::from(\"\")); }\n",
    )
    .unwrap();
    let report = engine.update(&v2).unwrap();
    assert_eq!(report.recompiled, vec!["count".to_string()]);
    assert!(runner.poll());
    assert_eq!(
        runner.run_nullary(engine.messages()).render(),
        "value i64 1"
    );
    assert_eq!(run(&v2, "check", DEFAULT_STEPS).render(), "value i64 1");
}
