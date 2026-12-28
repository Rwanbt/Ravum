//! Nearest-name notes for unknown names, seen through `check --json`.

use serde_json::Value;
use std::fs;
use std::process::Command;

const HINT: &str = "a similar name exists here: `";

/// The notes of the errors of `source`.
fn notes(tag: &str, source: &str) -> String {
    let root = std::env::temp_dir().join(format!("ravum-suggest-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src")).expect("create package");
    fs::write(
        root.join("ravum.toml"),
        "[package]\nname = \"diag\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .expect("write manifest");
    fs::write(root.join("src/main.rv"), source).expect("write source");
    let output = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(["check", "--json", "."])
        .current_dir(&root)
        .output()
        .expect("run ravum-lang");
    let _ = fs::remove_dir_all(&root);
    let object: Value = serde_json::from_slice(&output.stdout).expect("one JSON object");
    let errors: Vec<&Value> = object["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["severity"] == "error")
        .collect();
    assert!(!errors.is_empty(), "{tag}: {object}");
    errors.iter().map(|d| d["notes"].to_string()).collect()
}

fn suggests(tag: &str, source: &str, name: &str) {
    let found = notes(tag, source);
    assert!(found.contains(&format!("{HINT}{name}`")), "{tag}: {found}");
}

fn silent(tag: &str, source: &str) {
    let found = notes(tag, source);
    assert!(!found.contains(HINT), "{tag}: {found}");
}

const POINT: &str = "struct Point { width: i32, height: i32 }\n\
    impl Point { fn area(&self) -> i32 { self.width * self.height } }\n";

#[test]
fn a_near_visible_name_is_proposed() {
    let cases = [
        (
            "local",
            "fn main() { let total = 1; let n = totl; let m = total; }",
            "total",
        ),
        (
            "constant",
            "const LIMIT: i32 = 3;\nfn main() { let n: i32 = LIMTI; }",
            "LIMIT",
        ),
        (
            "function",
            "fn length() -> i32 { 1 }\nfn main() { let n = lenght(); }",
            "length",
        ),
        (
            "module-item",
            "mod text { pub fn parse() {} }\nfn main() { text::pasre(); }",
            "parse",
        ),
        (
            "type",
            "struct Point { x: i32 }\nfn f(p: Piont) {}\nfn main() {}",
            "Point",
        ),
        ("prelude-type", "fn f(s: Strin) {}\nfn main() {}", "String"),
        (
            "variant",
            "enum Color { Green, Blue }\nfn main() { let c = Color::Gren; }",
            "Green",
        ),
    ];
    for (tag, source, name) in cases {
        suggests(tag, source, name);
    }
    for (tag, body, name) in [
        ("field", "let n = p.widht;", "width"),
        ("method", "let n = p.aera();", "area"),
    ] {
        let source = format!("{POINT}fn f(p: Point) {{ {body} }}\nfn main() {{}}");
        suggests(tag, &source, name);
    }
    suggests(
        "literal",
        &format!("{POINT}fn main() {{ let p = Point {{ heigth: 1, width: 1 }}; }}"),
        "height",
    );
    suggests(
        "builtin-method",
        "fn main() { let s = \"a\".to_string(); let n = s.lne(); }",
        "len",
    );
}

#[test]
fn nothing_is_proposed_when_unsure_or_not_visible() {
    let cases = [
        ("ambiguous", "fn cart() {}\nfn card() {}\nfn main() { carb(); }"),
        ("far", "fn length() {}\nfn main() { width(); }"),
        (
            "out-of-scope",
            "fn main() { if true { let total = 1; let _n = total; } let _m = totl; }",
        ),
        (
            "later",
            "fn main() { let _n = totl; let total = 1; let _m = total; }",
        ),
        (
            "private",
            "mod text { fn parse() {} pub fn run() { parse(); } }\nfn main() { text::pasre(); }",
        ),
        (
            "private-field",
            "mod m { pub struct S { secret: i32 } }\nfn f(s: m::S) { let n = s.secrte; }\nfn main() {}",
        ),
        (
            "not-callable",
            "const LIMIT: i32 = 3;\nfn main() { LIMTI(); }",
        ),
        (
            "function-as-module",
            "fn parse() {}\nfn main() { parsr::run(); }",
        ),
        ("other-type", "fn main() { let e = Error::nwe(); }"),
    ];
    for (tag, source) in cases {
        silent(tag, source);
    }
}

#[test]
fn searches_stop_after_twenty_unknown_names() {
    let calls: String = (0..25).map(|_| "lenght();\n").collect();
    let source = format!("fn length() {{}}\nfn main() {{\n{calls}}}");
    assert_eq!(notes("budget", &source).matches(HINT).count(), 20);
}

/// Each position only takes a name that can be written there.
#[test]
fn a_name_that_does_not_fit_the_position_is_not_proposed() {
    const ITEMS: &str = "enum Shape { Dot, Ring(i32), Boxed { side: i32 } }\n\
        impl Shape { fn circle() -> Shape { Shape::Dot } }\n\
        enum Color { Green }\n\
        impl Color { fn green() -> Color { Color::Green } }\n\
        struct Pixel { r: i32 }\n\
        const LIMIT: i32 = 3;\n\
        fn length() {}\n";
    let main = |body: &str| format!("{ITEMS}fn main() {{ {body} }}");
    let matching = |pattern: &str| {
        format!("{ITEMS}fn f(s: Shape) {{ match s {{ {pattern} => {{}}, _ => {{}} }} }}\nfn main() {{}}")
    };
    let cases = [
        ("assoc-in-pattern", matching("Shape::circl")),
        ("assoc-in-tuple-pattern", matching("Shape::circl(x)")),
        ("unit-as-tuple-pattern", matching("Shape::Do(x)")),
        ("tuple-as-unit-pattern", matching("Shape::Rin")),
        ("struct-as-tuple-pattern", matching("Shape::Boxd(x)")),
        ("function-in-pattern", matching("lenght(x)")),
        ("enum-literal", main("let c = Colr { r: 1 };")),
        ("prelude-literal", main("let c = Strin { r: 1 };")),
        (
            "unit-variant-literal",
            main("let c = Shape::Do { side: 1 };"),
        ),
        ("assoc-as-value", main("let c = Color::gren;")),
        ("tuple-variant-as-value", main("let c = Shape::Rin;")),
        ("struct-as-value", main("let c = Pixle;")),
        ("function-as-value", main("let c = lenght;")),
        ("constant-call", main("LIMTI();")),
        ("unit-variant-call", main("Shape::Do(1);")),
        ("struct-call", main("Pixle();")),
        ("struct-as-prefix", main("let c = Pixle::Green;")),
        (
            "impl-prelude",
            format!("impl Strin {{}}\n{ITEMS}fn main() {{}}"),
        ),
    ];
    for (tag, source) in cases {
        silent(tag, &source);
    }
    for (tag, source, name) in [
        ("tuple-pattern", matching("Shape::Rin(x)"), "Ring"),
        ("unit-pattern", matching("Shape::Dto"), "Dot"),
        (
            "variant-literal",
            main("let c = Shape::Boxd { side: 1 };"),
            "Boxed",
        ),
        ("struct-literal", main("let c = Pixle { r: 1 };"), "Pixel"),
        ("assoc-call", main("let c = Shape::circl();"), "circle"),
    ] {
        suggests(tag, &source, name);
    }
}
