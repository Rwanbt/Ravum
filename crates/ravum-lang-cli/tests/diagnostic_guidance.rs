//! Remedies printed by diagnostics: each one is applied here to the refused
//! program, and the result must build and run.

use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Package(PathBuf);

impl Package {
    fn new(tag: &str, source: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("ravum-diag-guidance-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).expect("create package");
        fs::write(
            root.join("ravum.toml"),
            "[package]\nname = \"diag\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
        )
        .expect("write manifest");
        fs::write(root.join("src/main.rv"), source).expect("write source");
        Self(root)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
            .args(args)
            .arg(".")
            .current_dir(&self.0)
            .output()
            .expect("run ravum-lang")
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The program is refused with `code`, and a note contains every `advice`.
fn refused(tag: &str, source: &str, code: &str, advice: &[&str]) {
    let output = Package::new(tag, source).run(&["check", "--json"]);
    let object: Value = serde_json::from_slice(&output.stdout).expect("one JSON object");
    let diagnostics = object["diagnostics"].as_array().expect("diagnostics");
    let found = diagnostics
        .iter()
        .find(|d| d["code"] == code)
        .unwrap_or_else(|| panic!("{tag}: no {code} in {object}"));
    let notes = found["notes"].to_string();
    for text in advice {
        assert!(notes.contains(text), "{tag}: {text:?} not in {found}");
    }
}

fn builds(tag: &str, source: &str) {
    let output = Package::new(&format!("{tag}-fixed"), source).run(&["build"]);
    assert!(
        output.status.success(),
        "{tag}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn to_owned_on_text() {
    let program = |value: &str| {
        format!("use std::io;\nfn main() {{\n    let t = {value};\n    io::println(&t);\n}}\n")
    };
    refused(
        "to-owned",
        &program("\"gold\".to_owned()"),
        "E-RES-UNKNOWN",
        &[".to_string()"],
    );
    builds("to-owned", &program("\"gold\".to_string()"));
}

#[test]
fn a_result_discarded_by_a_statement() {
    let program = |statement: &str| {
        format!(
            "fn parse() -> Result<i64, String> effects(alloc) {{\n    \
             Result::Err(\"no\".to_string())\n}}\n\
             fn main() {{\n    {statement}\n}}\n"
        )
    };
    refused(
        "result",
        &program("parse();"),
        "E-TYP-STATEMENT-VALUE",
        &["let _ = ...;"],
    );
    builds("result", &program("let _ = parse();"));
}

#[test]
fn tuple_let() {
    refused(
        "tuple",
        "fn main() {\n    let (a, b) = (1, 2);\n}\n",
        "E-PARSE-EXPECTED",
        &["bind the whole value to one name"],
    );
    builds(
        "tuple",
        "fn main() {\n    let pair = (1, 2);\n    let _sum = pair.0 + pair.1;\n}\n",
    );
}

fn replace_in_loop(assignment: &str) -> String {
    format!(
        "struct Account {{\n    name: String,\n}}\n\
         fn store(accounts: &mut Vec<Account>, account: Account) effects(alloc) {{\n    \
         let _key = account.name.to_string();\n    let mut i: usize = 0;\n    while i < accounts.len() {{\n        \
         if accounts[i].name == account.name {{\n            {assignment}\n        }}\n        \
         i = i + 1;\n    }}\n}}\n\
         fn main() {{\n    let mut all: Vec<Account> = Vec::new();\n    \
         store(&mut all, Account {{ name: String::from(\"a\") }});\n}}\n"
    )
}

#[test]
fn move_in_a_loop() {
    refused(
        "loop",
        &replace_in_loop("accounts[i] = account;"),
        "E-OWN-USE-AFTER-MOVE",
        &["`break` or `return`", "write `account.clone()` at the move"],
    );
    builds(
        "loop-return",
        &replace_in_loop("accounts[i] = account;\n            return;"),
    );
    builds(
        "loop-break",
        &replace_in_loop("accounts[i] = account;\n            break;"),
    );
    builds(
        "loop-clone",
        &replace_in_loop("accounts[i] = account.clone();"),
    );
}

#[test]
fn use_after_a_move_outside_a_loop() {
    let program = |moved: &str| {
        format!(
            "use std::io;\nfn take(s: String) {{\n    let _n = s.len();\n}}\n\
             fn main() {{\n    let s = String::from(\"a\");\n    take({moved});\n    \
             io::println(&s);\n}}\n"
        )
    };
    refused(
        "once",
        &program("s"),
        "E-OWN-USE-AFTER-MOVE",
        &["moved here", "s.clone()"],
    );
    builds("once", &program("s.clone()"));
}

/// The program is refused with `code`, the remedy names `fix`, and writing
/// `fix` in place of `moved` builds.
fn remedied(tag: &str, program: &dyn Fn(&str) -> String, moved: &str, fix: &str, code: &str) {
    refused(
        tag,
        &program(moved),
        code,
        &[&format!("write `{fix}` at the move")],
    );
    builds(tag, &program(fix));
}

/// The program is refused with `code` and no note proposes a clone.
fn no_clone_advice(tag: &str, source: &str, code: &str) {
    let output = Package::new(tag, source).run(&["check", "--json"]);
    let object: Value = serde_json::from_slice(&output.stdout).expect("one JSON object");
    let diagnostics = object["diagnostics"].as_array().expect("diagnostics");
    let found = diagnostics
        .iter()
        .find(|d| d["code"] == code)
        .unwrap_or_else(|| panic!("{tag}: no {code} in {object}"));
    assert!(!found["notes"].to_string().contains("clone"), "{found}");
}

const MOVED: &str = "E-OWN-USE-AFTER-MOVE";

/// A program whose `main` allocates, moves `value` in `statement` and reads it
/// again in `after`.
fn moved_then_used(
    items: &'static str,
    value: &'static str,
    statement: &'static str,
    after: &'static str,
) -> impl Fn(&str) -> String {
    move |moved: &str| {
        let statement = statement.replace("MOVED", moved);
        format!("{items}\nfn main() {{\n    let v = {value};\n    {statement}\n    {after}\n}}\n")
    }
}

#[test]
fn remedy_for_a_move_in_one_branch_of_a_loop() {
    let program = |moved: &str| {
        format!(
            "struct Account {{\n    name: String,\n}}\n\
             fn main() {{\n    let mut all: Vec<Account> = Vec::new();\n    \
             let account = Account {{ name: String::from(\"a\") }};\n    \
             let mut found = false;\n    let mut i: usize = 0;\n    \
             while i < all.len() {{\n        if all[i].name == account.name {{\n            \
             all[i] = {moved};\n            found = true;\n            break;\n        }}\n        \
             i = i + 1;\n    }}\n    if !found {{\n        all.push(account);\n    }}\n}}\n"
        )
    };
    remedied("branch", &program, "account", "account.clone()", MOVED);
    refused(
        "branch-note",
        &program("account"),
        MOVED,
        &["at this later use does not help"],
    );
}

#[test]
fn remedy_for_each_way_of_moving() {
    const TAKE: &str = "fn take(s: String) {\n    let _n = s.len();\n}";
    const BOXED: &str = "struct Boxed {\n    v: String,\n}";
    const WRAPPED: &str = "struct Wrapped {\n    text: String,\n}\n\
        impl Wrapped {\n    fn into_text(self) -> String {\n        self.text\n    }\n}";
    const TEXT: &str = "String::from(\"a\")";
    const READ: &str = "let _n = v.len();";
    let cases = [
        ("let", "", TEXT, "let _t = MOVED;", READ),
        ("argument", TAKE, TEXT, "take(MOVED);", READ),
        (
            "field-value",
            BOXED,
            TEXT,
            "let _b = Boxed { v: MOVED };",
            READ,
        ),
        ("drop", "", TEXT, "drop(MOVED);", READ),
        (
            "method",
            WRAPPED,
            "Wrapped { text: String::from(\"a\") }",
            "let _t = MOVED.into_text();",
            "let _n = v.text.len();",
        ),
        (
            "unwrap",
            "",
            "Some(String::from(\"a\"))",
            "let _t = MOVED.unwrap();",
            "let _b = v.is_some();",
        ),
        (
            "match",
            "",
            "Some(String::from(\"a\"))",
            "match MOVED {\n        Some(t) => drop(t),\n        None => {}\n    }",
            "let _b = v.is_some();",
        ),
    ];
    for (tag, items, value, statement, after) in cases {
        let program = moved_then_used(items, value, statement, after);
        remedied(tag, &program, "v", "v.clone()", MOVED);
    }
}

#[test]
fn remedy_for_each_clonable_type() {
    const PLAIN: &str = "struct S {\n    t: String,\n}";
    const CHOICE: &str = "enum E {\n    A(String),\n    B,\n}";
    const GENERIC: &str = "struct G<T> {\n    t: T,\n}";
    const TREE: &str = "struct Tree {\n    name: String,\n    kids: Vec<Tree>,\n}";
    let cases = [
        ("struct", PLAIN, "S { t: String::from(\"a\") }"),
        ("enum", CHOICE, "E::A(String::from(\"a\"))"),
        ("generic", GENERIC, "G { t: String::from(\"a\") }"),
        (
            "recursive",
            TREE,
            "Tree { name: String::from(\"a\"), kids: Vec::new() }",
        ),
        (
            "vec",
            "",
            "{ let mut xs: Vec<String> = Vec::new(); xs.push(String::from(\"a\")); xs }",
        ),
        ("tuple", "", "(String::from(\"a\"), 1)"),
        ("option", "", "Some(String::from(\"a\"))"),
    ];
    for (tag, items, value) in cases {
        let program = moved_then_used(items, value, "let _a = MOVED;", "let _b = v;");
        remedied(tag, &program, "v", "v.clone()", "E-OWN-DOUBLE-MOVE");
    }
}

#[test]
fn remedy_for_a_field_shorthand() {
    let program = |moved: &str| {
        format!(
            "struct S {{\n    name: String,\n}}\n\
             fn main() {{\n    let name = String::from(\"a\");\n    \
             let _s = S {{ {moved} }};\n    let _n = name.len();\n}}\n"
        )
    };
    remedied("shorthand", &program, "name", "name: name.clone()", MOVED);
}

#[test]
fn remedy_for_a_moved_field() {
    let program = |after: &'static str| {
        move |moved: &str| {
            format!(
                "struct S {{\n    name: String,\n}}\n\
                 fn read(s: &S) {{\n    let _n = s.name.len();\n}}\n\
                 fn main() {{\n    let s = S {{ name: String::from(\"a\") }};\n    \
                 let _t = {moved};\n    {after}\n}}\n"
            )
        }
    };
    remedied(
        "field",
        &program("let _n = s.name.len();"),
        "s.name",
        "s.name.clone()",
        MOVED,
    );
    remedied(
        "aggregate",
        &program("read(&s);"),
        "s.name",
        "s.name.clone()",
        "E-OWN-PARTIAL-MOVE",
    );
}

#[test]
fn no_remedy_when_the_clone_is_not_certain() {
    let cases = [
        // A resource has no `clone`.
        (
            "resource",
            "use std::sync;\nfn main() {\n    let c: Channel<i64> = sync::channel();\n    \
             let _a = c;\n    let _b = c;\n}\n",
            "E-OWN-DOUBLE-MOVE",
        ),
        (
            "type-parameter",
            "fn twice<T>(v: T) {\n    let _a = v;\n    let _b = v;\n}\nfn main() {}\n",
            "E-OWN-DOUBLE-MOVE",
        ),
        // A user `clone` wins and may return anything.
        (
            "user-clone",
            "struct S {\n    t: String,\n}\nimpl S {\n    fn clone(&self) -> i64 {\n        1\n    \
             }\n}\nfn main() {\n    let v = S { t: String::from(\"a\") };\n    \
             let _a = v;\n    let _b = v;\n}\n",
            "E-OWN-DOUBLE-MOVE",
        ),
        // `clone` would add `alloc` to a function that declares no effect.
        (
            "no-alloc",
            "fn twice(v: String) effects() {\n    let _a = v;\n    let _b = v;\n}\nfn main() {}\n",
            "E-OWN-DOUBLE-MOVE",
        ),
    ];
    for (tag, source, code) in cases {
        no_clone_advice(tag, source, code);
    }
}
