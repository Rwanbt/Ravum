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
         let mut i: usize = 0;\n    while i < accounts.len() {{\n        \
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
        &["`break` or `return`", "move `account.clone()` instead"],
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
