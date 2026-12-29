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
        &["`break` or `return`"],
    );
    // The vector it goes to can be written: no clone is proposed.
    no_clone_advice(
        "loop-no-clone",
        &replace_in_loop("accounts[i] = account;"),
        MOVED,
    );
    builds(
        "loop-return",
        &replace_in_loop("accounts[i] = account;\n            return;"),
    );
    builds(
        "loop-break",
        &replace_in_loop("accounts[i] = account;\n            break;"),
    );
}

/// `break` leaves one loop only: it is not proposed for a move made in two.
#[test]
fn no_break_for_a_move_in_nested_loops() {
    for (tag, loops) in [
        ("nested", "while i < 2 {\n        while i < 1 {\n            drop(s);\n            i = i + 1;\n        }\n        i = i + 1;\n    }"),
        ("for-in-while", "while i < 2 {\n        for _j in 0usize..2usize {\n            drop(s);\n        }\n        i = i + 1;\n    }"),
    ] {
        let source = format!(
            "fn main() {{\n    let s = String::from(\"a\");\n    let mut i = 0;\n    {loops}\n}}\n"
        );
        let output = Package::new(tag, &source).run(&["check", "--json"]);
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.contains(MOVED), "{tag}: {text}");
        assert!(!text.contains("break"), "{tag}: {text}");
    }
}

#[test]
fn use_after_a_move_outside_a_loop() {
    let program = |moved: &str| {
        format!(
            "use std::io;\nfn main() {{\n    let s = String::from(\"a\");\n    let t = {moved};\n    \
             io::println(&s);\n    io::println(&t);\n}}\n"
        )
    };
    refused(
        "once",
        &program("s"),
        "E-OWN-USE-AFTER-MOVE",
        &["moved here", "independent copies"],
    );
    remedied("once-fix", &program, "s", "s.clone()", MOVED);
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
    builds(&format!("{tag}-applied"), &program(fix));
}

/// The program is refused with `code` and no note proposes a clone.
fn no_clone_advice(tag: &str, source: &str, code: &str) {
    let output = Package::new(tag, source).run(&["check", "--json"]);
    let object: Value = serde_json::from_slice(&output.stdout).expect("one JSON object");
    let diagnostics = object["diagnostics"].as_array().expect("diagnostics");
    let found: Vec<&Value> = diagnostics.iter().filter(|d| d["code"] == code).collect();
    assert!(!found.is_empty(), "{tag}: no {code} in {object}");
    for diagnostic in found {
        assert!(
            !diagnostic["notes"]
                .to_string()
                .contains(".clone()` at the move"),
            "{tag}: {diagnostic}"
        );
    }
}

const MOVED: &str = "E-OWN-USE-AFTER-MOVE";

/// A program whose `main` allocates, moves `v` in `statement` and reads it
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

const TEXT: &str = "String::from(\"a\")";
const READ: &str = "let _n = v.len();";
const BOXED: &str = "struct Boxed {\n    v: String,\n}";

#[test]
fn remedy_for_each_read_only_destination() {
    let cases = [
        ("let", "", "let _t = MOVED;", READ),
        ("chain", "", "let t = MOVED;\n    let _u = t;", READ),
        ("field-value", BOXED, "let _b = Boxed { v: MOVED };", READ),
        ("tuple-value", "", "let _p = (MOVED, 1);", READ),
        ("drop", "", "drop(MOVED);", READ),
    ];
    for (tag, items, statement, after) in cases {
        let program = moved_then_used(items, TEXT, statement, after);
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

/// A clone would make two values where one of them is written afterwards: the
/// update would be lost in the other.
#[test]
fn no_remedy_when_a_copy_could_be_written() {
    const ITEMS: &str = "struct C {\n    n: i64,\n    t: String,\n}\n\
        impl C {\n    fn bump(&mut self) {\n        self.n = self.n + 1;\n    }\n}\n\
        fn add(mut v: String) {\n    v.push('x');\n}\n\
        fn edit(v: &mut String) {\n    v.push('x');\n}";
    const C: &str = "C { n: 0, t: String::from(\"a\") }";
    let cases = [
        // The destination can write it.
        ("mut-parameter", TEXT, "add(v);", READ),
        (
            "container",
            C,
            "let mut all: Vec<C> = Vec::new();\n    all.push(v);",
            "let _n = v.n;",
        ),
        (
            "mut-binding",
            TEXT,
            "let mut t = v;\n    t.push('x');",
            READ,
        ),
        (
            "later-mut-binding",
            TEXT,
            "let t = v;\n    let mut u = t;\n    u.push('x');",
            READ,
        ),
        (
            "wrapped-then-mut",
            C,
            "let b = (v, 1);\n    let mut c = b;\n    c.0.n = 5;",
            "let _n = v.n;",
        ),
        (
            "assigned",
            TEXT,
            "let mut t = String::new();\n    t = v;\n    t.push('x');",
            READ,
        ),
        (
            "match-mut",
            "Some(String::from(\"a\"))",
            "match v {\n        Some(mut t) => t.push('x'),\n        None => {}\n    }",
            "let _b = v.is_some();",
        ),
        (
            "argument",
            TEXT,
            "add(v);\n    let mut w = String::new();\n    edit(&mut w);",
            READ,
        ),
        // The source is written afterwards.
        (
            "field-write",
            C,
            "let mut all: Vec<C> = Vec::new();\n    all.push(v);",
            "v.n = 5;",
        ),
        ("method-write", TEXT, "let _t = v;", "v.push('x');"),
        ("mut-method", C, "let _t = v;", "v.bump();"),
        ("mut-borrow", TEXT, "let _t = v;", "edit(&mut v);"),
        ("moved-on", TEXT, "let _t = v;", "add(v);"),
        (
            "moved-to-mut",
            TEXT,
            "let _t = v;",
            "let mut w = v;\n    w.push('x');",
        ),
    ];
    for (tag, value, statement, after) in cases {
        let source = format!(
            "{ITEMS}\nfn main() {{\n    let mut v = {value};\n    {statement}\n    {after}\n}}\n"
        );
        let output = Package::new(tag, &source).run(&["check", "--json"]);
        let object: Value = serde_json::from_slice(&output.stdout).expect("one JSON object");
        let found: Vec<&Value> = object["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .iter()
            .filter(|d| d["code"].as_str().is_some_and(|c| c.starts_with("E-OWN-")))
            .collect();
        assert!(!found.is_empty(), "{tag}: {object}");
        assert!(
            !object.to_string().contains("at the move, instead"),
            "{tag}: {object}"
        );
    }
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

/// Without a clone remedy the move note only says what holds in every case:
/// cloning at the later use leaves the program refused.
#[test]
fn a_clone_at_the_later_use_does_not_undo_the_move() {
    const SAID: &str = "a `.clone()` at the later use does not undo it";
    let cases = [
        // The later use is in `USE`.
        ("branches", "if v.len() > 0 {\n        keep(v);\n    } else {\n        keep(v);\n    }\n    keep(USE);"),
        ("two-moves", "keep(v);\n    keep(v);\n    keep(USE);"),
        ("conditional", "let mut i = 0;\n    while i < 2 {\n        if i == 1 {\n            keep(v);\n            break;\n        }\n        i = i + 1;\n    }\n    keep(USE);"),
        ("loop", "let mut i = 0;\n    while i < 2 {\n        let _n = USE.len();\n        keep(v);\n        i = i + 1;\n    }"),
    ];
    for (tag, body) in cases {
        for (kind, used) in [("plain", "v"), ("cloned", "v.clone()")] {
            let source = format!(
                "fn keep(s: String) {{\n    let _n = s.len();\n}}\n\
                 fn main() {{\n    let v = String::from(\"a\");\n    {}\n}}\n",
                body.replace("USE", used)
            );
            let output = Package::new(&format!("{tag}-{kind}"), &source).run(&["check", "--json"]);
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(!output.status.success(), "{tag}: {text}");
            assert!(text.contains(SAID), "{tag}: {text}");
        }
    }
}

/// A move met again by the next iteration is its own later use: a clone there
/// does fix it, so nothing is said against it.
#[test]
fn a_move_repeated_by_a_loop_says_nothing_against_cloning_there() {
    let source = "fn main() {\n    let v = String::from(\"a\");\n    let mut i = 0;\n    \
                  while i < 2 {\n        drop(v);\n        i = i + 1;\n    }\n}\n";
    let output = Package::new("same-site", source).run(&["check", "--json"]);
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains(MOVED), "{text}");
    assert!(!text.contains("does not undo"), "{text}");
}
