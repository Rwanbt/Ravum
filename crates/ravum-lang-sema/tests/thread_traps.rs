//! `W-CONC-DROPPED-HANDLE` (DIAG-1.12): only a handle certainly dropped before
//! the next spawn or statement is reported.

use ravum_lang_sema::loader::{load_package_with_parse_cache, LoadOptions, ParseCache};
use ravum_lang_sema::syntax::diag::{Severity, DROPPED_HANDLE_CODE};
use ravum_lang_sema::{check, CheckOptions, CheckResult};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

const HEAD: &str = "use std::thread;\n\nfn work(n: i64) -> i64 effects() {\n    return n;\n}\n\n";

fn checked(main: &str) -> CheckResult {
    let path = std::env::temp_dir().join(format!(
        "rv-handles-{}-{}.rv",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, format!("{HEAD}{main}")).expect("write source");
    let package = load_package_with_parse_cache(
        &path,
        &LoadOptions {
            locked: false,
            overrides: Default::default(),
            file_ids: None,
        },
        &mut ParseCache::default(),
    );
    let _ = std::fs::remove_file(&path);
    assert!(!package.diags.has_errors(), "{:?}", package.diags);
    let result = check(
        package.program.as_ref().expect("parsed program"),
        &package.sources,
        &CheckOptions::default(),
    );
    assert!(!result.diags.has_errors(), "{main}\n{:?}", result.diags);
    result
}

fn warnings(main: &str) -> usize {
    checked(main)
        .diags
        .iter()
        .filter(|d| d.code == DROPPED_HANDLE_CODE)
        .inspect(|d| assert_eq!(d.severity, Severity::Warning))
        .count()
}

fn in_main(body: &str) -> String {
    format!("fn main() -> () effects(thread, alloc) {{\n{body}\n}}\n")
}

#[test]
fn a_handle_dropped_at_once_is_reported() {
    for body in [
        "thread::spawn(work, 1);",
        "for i in 0i64..4 { let h = thread::spawn(work, i); }",
        "let mut i = 0i64; while i < 4 { i += 1; thread::spawn(work, i); }",
        "loop { let h = thread::spawn(work, 1); }",
        "for i in 0i64..4 { if i > 1 { thread::spawn(work, i); } }",
        "match 1i64 { _ => { thread::spawn(work, 1); } }",
    ] {
        assert_eq!(warnings(&in_main(body)), 1, "{body}");
    }
    let returned = "fn start() -> JoinHandle<i64> effects(thread, alloc) {\n    return thread::spawn(work, 1);\n}\n\n";
    let main = format!("{returned}{}", in_main("start();"));
    assert_eq!(warnings(&main), 1, "{main}");
}

#[test]
fn a_joined_kept_or_intended_handle_is_not_reported() {
    for body in [
        "let h = thread::spawn(work, 1); let _n = thread::join(h);",
        "for i in 0i64..4 { let h = thread::spawn(work, i); let _n = thread::join(h); }",
        "let mut v = Vec::new(); for i in 0i64..4 { v.push(thread::spawn(work, i)); }",
        "for i in 0i64..4 { let _ = thread::spawn(work, i); }",
        "for i in 0i64..4 { let _h = thread::spawn(work, i); }",
        // The rest of the iteration runs beside the thread.
        "for i in 0i64..4 { let h = thread::spawn(work, i); let _x = i + 1; }",
        // Outside a loop the handle lives to the end of its scope.
        "let h = thread::spawn(work, 1);",
    ] {
        assert_eq!(warnings(&in_main(body)), 0, "{body}");
    }
}

#[test]
fn the_warning_only_takes_free_places_of_the_budget() {
    let result = checked(&in_main(
        &("thread::spawn(work, 1);\n".repeat(150) + "let unused = 1;"),
    ));
    let codes: Vec<&str> = result.diags.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes.len(), 100);
    assert!(codes.contains(&"W-OWN-UNUSED-VARIABLE"));
    assert!(!codes.contains(&"E-PARSE-TOO-LARGE"));
}
