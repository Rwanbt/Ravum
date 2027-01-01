//! DEC-1227-3: what `expr;` and `let _` accept and still refuse.

use ravum_lang_sema::syntax::{parser, source::SourceMap, LANGUAGE_EDITION};
use ravum_lang_sema::{check, CheckOptions, CheckResult, Profile};

fn run_at(src: &str, path: &str) -> CheckResult {
    let mut sources = SourceMap::new();
    let file = sources.add(path, src);
    let parsed = parser::parse_file(file, src);
    let parse_codes: Vec<String> = parsed.diags.iter().map(|d| d.code.clone()).collect();
    assert!(
        parsed.diags.is_empty(),
        "contract case is not syntactically valid: {parse_codes:?}\n--- source ---\n{src}"
    );
    let options = CheckOptions {
        profile: Profile::Core,
        edition: LANGUAGE_EDITION.to_string(),
    };
    check(&parsed.program, &sources, &options)
}

fn codes(body: &str) -> Vec<String> {
    let source = format!("{PRELUDE}{body}");
    let result = run_at(&source, "src/lib.rv");
    result.diags.iter().map(|d| d.code.clone()).collect()
}

const PRELUDE: &str = "struct Report { outcome: Result<i64, String> }\n\
    fn fallible() -> Result<i64, String> effects(alloc) { Result::Ok(1) }\n\
    async fn later() { }\n";

fn refused(body: &str, code: &str) {
    assert_eq!(codes(body), [code], "{body}");
}

fn accepted(body: &str) {
    assert_eq!(codes(body), Vec::<String>::new(), "{body}");
}

#[test]
fn a_statement_never_loses_an_error_silently() {
    for body in [
        "fn f() effects(alloc) { fallible(); }",
        "fn f() effects(alloc) { Option::Some(fallible()); }",
        "fn f() effects(alloc) { (1, fallible()); }",
        "fn f() effects(alloc) { [fallible()]; }",
        "fn f() effects(alloc) { Report { outcome: fallible() }; }",
        "fn f() effects(alloc) { Error::new(\"x\"); }",
        "fn f(r: Result<i64, String>) { r; }",
        "fn f(v: Vec<Result<i64, String>>) { v; }",
        "fn f<T>(x: T) { x; }",
        "fn f() effects(async, alloc) { later(); }",
    ] {
        refused(body, "E-TYP-STATEMENT-VALUE");
    }
}

#[test]
fn a_statement_discards_other_values() {
    accepted("fn f() { 1 + 2; true; \"x\"; { 5 }; if true { 1 } else { 2 }; }");
    accepted("fn f(mut v: Vec<i64>) effects(alloc) { v.pop(); v.len(); v; }");
    accepted("fn f(r: &Result<i64, String>) { r; }");
}

/// Without `;` a block must be `()`: rustc refuses it in the generated code.
#[test]
fn a_block_without_semicolon_is_unit() {
    for body in [
        "fn f() { { 1 } let _x = 1; }",
        "fn f() { if true { 1 } else { 2 } let _x = 1; }",
        "fn f() { match true { true => 1, false => 2 } let _x = 1; }",
    ] {
        refused(body, "E-TYP-STATEMENT-VALUE");
    }
}

#[test]
fn let_wildcard_discards_a_result_explicitly() {
    accepted("fn f() effects(alloc) { let _ = fallible(); }");
    accepted("fn f(r: Result<i64, String>) { let _ = r; let _ = r; }");
    accepted("fn f(s: String) -> usize { let _ = s; let _: usize = s.len(); s.len() }");
    accepted("fn take(s: String) { } fn f(s: String) { let _ = s; take(s); }");
}

#[test]
fn moves_still_follow_the_rules() {
    refused(
        "fn f(s: String) -> usize { s; s.len() }",
        "E-OWN-USE-AFTER-MOVE",
    );
    refused(
        "fn f(s: String) -> usize { let _ = { s }; s.len() }",
        "E-OWN-USE-AFTER-MOVE",
    );
    refused(
        "fn take(s: String) { } fn f(s: String) { take(s); let _ = s; }",
        "E-OWN-USE-AFTER-MOVE",
    );
}

#[test]
fn wildcard_needs_a_value_and_tuples_stay_refused() {
    refused("fn f() { let _: i64; }", "E-PARSE-EXPECTED");
    refused("fn f() { let (a, b) = (1, 2); }", "E-PARSE-EXPECTED");
}

#[test]
fn text_copies_allocate() {
    accepted("fn f(s: &str) -> String effects(alloc) { s.to_string() }");
    accepted("fn f(s: &String) -> String effects(alloc) { s.to_string() }");
    refused(
        "fn f(s: &str) -> String effects() { s.to_string() }",
        "E-EFF-UNDECLARED",
    );
    refused(
        "fn f(s: &str) -> String effects(alloc) { s.to_owned() }",
        "E-RES-UNKNOWN",
    );
}

#[test]
fn discard_uses_the_final_element_type() {
    refused("fn f(r: Result<i64, String>) effects(alloc) { let mut v = Vec::new(); v.pop(); v.push(r); }", "E-TYP-STATEMENT-VALUE");
    accepted("fn f(r: i64) effects(alloc) { let mut v = Vec::new(); v.pop(); v.push(r); }");
}

#[test]
fn flat_nominals_do_not_consume_the_depth_budget() {
    let mut source = String::new();
    let mut fields = String::new();
    for i in 0..101 {
        source.push_str(&format!("struct S{i} {{ x: i64 }}\n"));
        fields.push_str(&format!("s{i}: S{i}, "));
    }
    accepted(&format!(
        "{source}struct Wide {{ {fields} }} fn f(w: Wide) {{ w; }}"
    ));
}
