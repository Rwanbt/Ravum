//! The `.clone()` remedy of the move diagnostics: when it is printed, and when
//! it is withheld. That the printed rewrite builds is checked end to end in
//! `ravum-lang-cli/tests/diagnostic_guidance.rs`.

use ravum_lang_sema::syntax::parser;
use ravum_lang_sema::syntax::source::SourceMap;
use ravum_lang_sema::{check, CheckOptions, Profile};

const REMEDY: &str = "at the move, instead of";
const LATER: &str = "does not undo it";

/// The notes of every ownership error of `src`.
fn move_notes(src: &str) -> String {
    let mut sources = SourceMap::new();
    let file = sources.add("src/lib.rv", src);
    let parsed = parser::parse_file(file, src);
    assert!(parsed.diags.is_empty(), "{}", parsed.diags.render(&sources));
    let options = CheckOptions {
        profile: Profile::Core,
        edition: ravum_lang_sema::syntax::LANGUAGE_EDITION.to_string(),
    };
    let result = check(&parsed.program, &sources, &options);
    let notes: Vec<String> = result
        .diags
        .iter()
        .filter(|d| d.code.starts_with("E-OWN-"))
        .flat_map(|d| d.notes.iter().map(|n| n.message.clone()))
        .collect();
    assert!(!notes.is_empty(), "{}", result.diags.render(&sources));
    notes.join("\n")
}

fn advised(src: &str, rewrite: &str) {
    let notes = move_notes(src);
    assert!(
        notes.contains(&format!("write `{rewrite}` {REMEDY}")),
        "{notes}"
    );
}

fn withheld(src: &str) {
    let notes = move_notes(src);
    assert!(!notes.contains(REMEDY), "{notes}");
    assert!(notes.contains(LATER), "{notes}");
}

#[test]
fn a_field_shorthand_is_rewritten_with_its_field_name() {
    advised(
        "struct S { name: String }\n\
         fn f() { let name = String::from(\"a\"); let _s = S { name }; let _n = name.len(); }\n",
        "name: name.clone()",
    );
}

#[test]
fn two_moves_into_one_binding_are_judged_by_that_binding() {
    let program = |binding: &str| {
        format!(
            "struct S {{ a: String, b: String }}\n\
             fn f() {{ let s = S {{ a: String::from(\"a\"), b: String::from(\"b\") }};\n\
             let {binding} = (s.a, s.b); let _n = s.a.len(); }}\n"
        )
    };
    advised(&program("_p"), "s.a.clone()");
    withheld(&program("mut _p"));
}

#[test]
fn a_type_without_a_structural_clone_gets_none() {
    // An array.
    withheld("fn f() { let v = [String::from(\"a\")]; let _a = v; let _b = v; }\n");
    // A type parameter.
    withheld("fn f<T>(v: T) { let _a = v; let _b = v; }\n");
}

#[test]
fn an_element_moved_out_of_an_array_gets_none() {
    withheld("fn f() { let v = [String::from(\"a\")]; let _a = v[0]; let _b = v[0]; }\n");
}

#[test]
fn a_resource_gets_none() {
    withheld(
        "use std::sync;\nfn f() { let c: Channel<i64> = sync::channel(); let _a = c; let _b = c; }\n",
    );
}

#[test]
fn a_user_method_named_clone_withholds_it() {
    let program = |receiver: &str| {
        format!(
            "struct S {{ t: String }}\nimpl S {{ fn clone({receiver}) -> i64 {{ return 1; }} }}\n\
             fn f() {{ let v = S {{ t: String::from(\"a\") }}; let _a = v; let _b = v; }}\n"
        )
    };
    withheld(&program("&self"));
    // Without a receiver it is no method: `v.clone()` stays the structural one.
    advised(&program(""), "v.clone()");
}

#[test]
fn a_clone_that_allocates_nothing_needs_no_allocation_in_the_function() {
    // A generic struct is moved whatever its argument.
    advised(
        "struct G<T> { t: T }\n\
         fn f(g: G<i64>) effects() { let _a = g; let _b = g; }\n",
        "g.clone()",
    );
    // A `String` clone allocates and `f` does not: withheld.
    withheld("fn f(s: String) effects() { let _a = s; let _b = s; }\n");
}
