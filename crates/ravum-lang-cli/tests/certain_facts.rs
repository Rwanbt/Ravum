//! `W-TYP-CERTAIN-PANIC` and `check --facts`: a warning that changes no exit
//! code, and every reported program really fails.

use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Source(PathBuf);

impl Source {
    fn new(name: &str, text: &str) -> Self {
        let path = std::env::temp_dir().join(format!("rv-{name}-{}.rv", std::process::id()));
        fs::write(&path, text).expect("write source");
        Self(path)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
            .args(args)
            .arg(&self.0)
            .output()
            .expect("run ravum-lang")
    }

    fn json(&self, args: &[&str]) -> (i32, Value) {
        let output = self.run(args);
        let value = serde_json::from_slice(&output.stdout).expect("one JSON object");
        (output.status.code().expect("exit code"), value)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn facts_are_additive_and_change_nothing_else() {
    let source = Source::new("facts-add", "fn main() {\n    let _a = 1 / 0;\n}\n");
    let (plain_code, plain) = source.json(&["check", "--json"]);
    let (code, mut with) = source.json(&["check", "--json", "--facts"]);
    assert_eq!((plain_code, code), (0, 0));
    assert!(plain.get("facts").is_none());
    let facts = with.as_object_mut().unwrap().remove("facts").unwrap();
    assert_eq!(with, plain);
    assert_eq!(facts[0]["kind"], "division_by_zero");
    assert_eq!(facts[0]["function"], "main");
    assert_eq!(facts[0]["primary"]["start_line"], 2);
    assert_eq!(plain["diagnostics"][0]["code"], "W-TYP-CERTAIN-PANIC");
    assert_eq!(facts[0]["primary"], plain["diagnostics"][0]["primary"]);
    assert_eq!(facts[0]["message"], plain["diagnostics"][0]["message"]);
    let text = source.run(&["check"]);
    let with_facts = source.run(&["check", "--facts"]);
    assert_eq!(text.status.code(), Some(0));
    assert_eq!(text, with_facts);
    let shown = String::from_utf8_lossy(&text.stderr);
    assert_eq!(shown.matches("W-TYP-CERTAIN-PANIC").count(), 1, "{shown}");
}

#[test]
fn only_lint_deny_turns_the_warning_into_a_failure() {
    let source = Source::new("facts-deny", "fn main() {\n    let _a = 1 / 0;\n}\n");
    // `build`, `run` and `test` print no warning in text mode, whatever its code.
    let (code, built) = source.json(&["build", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(built["diagnostics"][0]["code"], "W-TYP-CERTAIN-PANIC");
    for command in ["check", "lint"] {
        let output = source.run(&[command]);
        assert_eq!(output.status.code(), Some(0), "{command}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("warning[W-TYP-CERTAIN-PANIC]"),
            "{command}"
        );
    }
    for code in ["W-TYP-CERTAIN-PANIC", "all"] {
        let output = source.run(&["lint", "--deny", code]);
        assert_eq!(output.status.code(), Some(1), "{code}");
    }
}

#[test]
fn a_failed_check_has_no_facts() {
    let source = Source::new("facts-err", "fn main() {\n    let _a: bool = 1 / 0;\n}\n");
    let (code, value) = source.json(&["check", "--json", "--facts"]);
    assert_eq!(code, 1);
    assert!(value.get("facts").is_none());
}

#[test]
fn sarif_and_facts_are_exclusive() {
    let source = Source::new("facts-sarif", "fn main() {}\n");
    let output = source.run(&["check", "--sarif", "--facts"]);
    assert_eq!(output.status.code(), Some(2));
}

/// The oracle of the claim: each reported program panics when run.
#[test]
fn every_reported_program_panics() {
    let programs = [
        "fn main() { let _a = 1 / 0; }",
        "fn main() { let z = 0; let _a = 7 % z; }",
        "fn main() { let mut x = 4; x /= 0; }",
        "fn main() { let _a = 127i8 + 1i8; }",
        "fn main() { let _a: usize = 0 - 1; }",
        "fn main() { let m: i8 = -128; let _a = -m; }",
        "fn main() { let m: i8 = -128; let _a = m % -1; }",
        "fn main() { let _a = 1i32 << 32u32; }",
        "fn main() { let a: [i64; 2] = [1, 2]; let _b = a[5]; }",
        "fn f(n: i64) -> i64 effects() requires n > 0 { return n; }\nfn main() { let _a = f(-1); }",
    ];
    for (i, program) in programs.iter().enumerate() {
        let source = Source::new(&format!("facts-run{i}"), program);
        let (code, value) = source.json(&["check", "--json", "--facts"]);
        assert_eq!(code, 0, "{program}");
        assert_eq!(
            value["facts"].as_array().map(Vec::len),
            Some(1),
            "{program}"
        );
        let run = source.run(&["run"]);
        assert_eq!(run.status.code(), Some(1), "{program}");
        assert!(
            String::from_utf8_lossy(&run.stderr).contains("panic"),
            "{program}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
}
