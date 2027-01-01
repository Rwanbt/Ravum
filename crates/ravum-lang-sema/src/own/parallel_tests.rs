//! Ownership checking gives the same diagnostics and the same facts on one
//! thread and on several.

use crate::check::check_reusing;
use crate::loader::{load_package, prefetch_tests::corpus};
use crate::syntax::ast::{ItemKind, NodeId, Program};
use crate::syntax::{parser, SourceMap, LANGUAGE_EDITION};
use crate::threads::TEST_WORKERS;
use crate::{check, CheckOptions, CheckResult, Profile};

fn options() -> CheckOptions {
    CheckOptions {
        profile: Profile::Core,
        edition: LANGUAGE_EDITION.to_string(),
    }
}

fn on<T>(workers: usize, run: impl FnOnce() -> T) -> T {
    TEST_WORKERS.with(|w| w.set(Some(workers)));
    let out = run();
    TEST_WORKERS.with(|w| w.set(None));
    out
}

fn shown(result: &CheckResult) -> String {
    let facts = result.checked.as_ref().map(|c| &c.facts.own);
    format!("{:#?}\n{facts:#?}", result.diags)
}

/// The diagnostics of `program`, after comparing both ways.
fn same(program: &Program, sources: &SourceMap, what: &str) -> CheckResult {
    let expected = on(1, || check(program, sources, &options()));
    for workers in [2, 5] {
        let found = on(workers, || check(program, sources, &options()));
        let (found, expected) = (shown(&found), shown(&expected));
        assert!(found == expected, "{what}: {found}\n!=\n{expected}");
    }
    expected
}

#[test]
fn repository_corpus_checks_identically() {
    let (_temp, targets) = corpus();
    let mut checked = 0;
    for target in &targets {
        let loaded = load_package(target);
        if let Some(program) = &loaded.program {
            same(program, &loaded.sources, &target.display().to_string());
            checked += 1;
        }
    }
    assert!(checked > 500, "{checked}");
}

fn parsed(source: &str) -> (Program, SourceMap) {
    let mut sources = SourceMap::new();
    let file = sources.add("src/main.rv", source);
    let result = parser::parse_file(file, source);
    assert!(result.diags.is_empty(), "{:?}", result.diags);
    (result.program, sources)
}

/// Moves, loops, clone advice and static texts, `bad` of them refused.
fn functions(count: usize, bad: bool) -> String {
    let mut source = String::from("struct P { name: String }\n");
    for i in 0..count {
        let again = if bad && i % 3 != 0 { "take(a);" } else { "" };
        source.push_str(&format!(
            "fn f{i}(s: String, n: i64) -> i64 {{\n\
             let a = s;\n\
             let p = P {{ name: String::from(\"x\") }};\n\
             let t = lit();\n\
             for k in 0..n {{ let q = P {{ name: String::from(t) }}; take(q.name); }}\n\
             take(a);\n\
             {again}\n\
             take(p.name);\n\
             n\n\
             }}\n"
        ));
    }
    source.push_str("fn lit() -> &str { \"a\" }\nfn take(s: String) {}\nfn main() {}\n");
    source
}

/// Small enough for Miri, which skips the larger comparisons here.
#[test]
fn a_small_program_checks_alike_on_two_threads() {
    let (program, sources) = parsed(&functions(2, true));
    let run = |workers| on(workers, || shown(&check(&program, &sources, &options())));
    assert_eq!(run(2), run(1));
}

#[test]
fn facts_and_binding_identities_are_the_same() {
    let (program, sources) = parsed(&functions(90, false));
    let result = same(&program, &sources, "accepted");
    let checked = result.checked.expect("accepted");
    assert!(checked.facts.own.bindings.len() > 90);
}

#[test]
fn errors_keep_their_order_and_the_file_budget() {
    for count in [4, 40, 200] {
        let (program, sources) = parsed(&functions(count, true));
        let result = same(&program, &sources, "refused");
        assert!(result.checked.is_none());
        let omitted = result
            .diags
            .iter()
            .any(crate::syntax::diag::DiagnosticBag::is_budget_marker);
        assert_eq!(omitted, count == 200);
    }
    // One function over its own bound, between others.
    let many = "take(a);\n".repeat(80);
    let source = format!("fn g(a: String) {{\n{many}}}\n{}", functions(10, true));
    let (program, sources) = parsed(&source);
    let result = same(&program, &sources, "bound");
    assert!(result.diags.iter().any(|d| d.code == "E-OWN-LIMIT"));
}

#[test]
fn reused_bodies_are_skipped_alike() {
    let (program, sources) = parsed(&functions(60, false));
    let (_, driver) = check_reusing(&program, &sources, &options(), Default::default());
    let reuse = || {
        program
            .root
            .items
            .iter()
            .filter(|item| matches!(item.kind, ItemKind::Fn(_)))
            .map(|item| item.id)
            .step_by(2)
            .map(|id: NodeId| {
                let body = crate::facts::ReusedBody {
                    direct: driver.direct_effects[&id].clone(),
                    edges: driver.call_graph.get(&id).cloned().unwrap_or_default(),
                    used_imports: Vec::new(),
                    static_str: driver.static_str_fns.contains(&id),
                };
                (id, body)
            })
            .collect()
    };
    let run = |workers| {
        on(workers, || {
            shown(&check_reusing(&program, &sources, &options(), reuse()).0)
        })
    };
    assert_eq!(run(4), run(1));
}
