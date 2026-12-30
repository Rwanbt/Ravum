//! A panic names the Ravum line it comes from, the same in the published
//! program, the interpreter and the JIT. In each source below the expected line
//! is the one that ends with `// HERE`.

use ravum_lang_ir::interp::{run_with_host_seeded, Output, RunOutcome, StdHost, DEFAULT_STEPS};
use ravum_lang_ir::{compile_source, Module};
use std::path::PathBuf;
use std::process::Command;

const MANIFEST: &str = "[package]\nname = \"lines\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n";
const EFFECTS: &str = "effects(io, alloc, panic, thread, async, nondet)";

struct Package(PathBuf);

impl Package {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!("rv-panic-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("ravum.toml"), MANIFEST).unwrap();
        for (file, text) in files {
            std::fs::write(dir.join(file), text).unwrap();
        }
        Package(dir)
    }

    /// Exit code, stdout, stderr.
    fn ravum(&self, args: &[&str]) -> (i32, String, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
            .args(args)
            .arg(&self.0)
            .output()
            .unwrap();
        let text = |b| String::from_utf8(b).unwrap();
        (
            out.status.code().unwrap(),
            text(out.stdout),
            text(out.stderr),
        )
    }

    /// What `run` prints from the panic on, after checking the exit code.
    fn panic_of(&self, args: &[&str]) -> String {
        let (code, stdout, stderr) = self.ravum(args);
        assert_eq!(code, 1, "{stdout}{stderr}");
        let at = stderr
            .find("panic: ")
            .unwrap_or_else(|| panic!("no panic: {stderr}"));
        assert!(!stderr[at..].contains(self.0.to_str().unwrap()), "{stderr}");
        stderr[at..].to_string()
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn marked_line(source: &str) -> usize {
    let at = source.lines().position(|l| l.ends_with("// HERE"));
    at.expect("a marked line") + 1
}

fn engines(ir: &Module) -> [(RunOutcome, Output); 2] {
    let host = || StdHost::new(vec!["lines".into()]);
    let jit = ravum_lang_jit::compile(ir).unwrap();
    [
        run_with_host_seeded(ir, "main", DEFAULT_STEPS, &mut host(), 0),
        jit.run_with_host_seeded("main", DEFAULT_STEPS, &mut host(), 0),
    ]
}

/// (name, message, items, body of `main`).
const CASES: &[(&str, &str, &str, &str)] = &[
    ("next-line-operand", "division by zero", "", "\n    let z: i64 = 0;\n    let r = 1 +\n        10 / z; // HERE"),
    ("next-line-negate", "attempt to negate with overflow", "fn f(a: i32) -> i32 {\n    1 +\n        -a // HERE\n}", "\n    let n = f(-2147483648);"),
    ("next-line-cast", "division by zero", "", "\n    let z: i64 = 0;\n    let r =\n        (7 / z) // HERE\n        as i32;"),
    ("next-line-condition", "division by zero", "", "\n    let z: i64 = 0;\n    while true &&\n        1 / z > 0 { // HERE\n    }"),
    ("next-line-receiver", "division by zero", "", "\n    let z: i64 = 0;\n    let r = 1 + (\n        5 / z // HERE\n    ).wrapping_add(1);"),
    ("next-line-text", "division by zero", "", "\n    let z: i64 = 0;\n    io::println(\n        &(1 / z).to_string()); // HERE"),
    ("next-line-assert-eq", "division by zero", "", "\n    let z: i64 = 0;\n    assert_eq(\n        1,\n        1 / z); // HERE"),
    ("next-line-index", "attempt to add with overflow", "fn f(a: usize) -> i64 {\n    let v: [i64; 2] = [1, 2];\n    v[\n        a + 1 // HERE\n    ]\n}", "\n    let n = f(18446744073709551615);"),
    ("ensures-operand", "division by zero", "fn f(z: i64) -> i64\n    ensures result >\n        10 / z // HERE\n{\n    1\n}", "\n    let n = f(0);"),
    ("ensures-two-lines", "contract violated: ensures result > 10 (z = 0, result = 1)", "fn f(z: i64) -> i64\n    ensures result > // HERE\n        10\n{\n    1\n}", "\n    let n = f(0);"),
    ("abs-reference", "attempt to negate with overflow", "fn f(x: &i32) -> i32 {\n    x.abs() // HERE\n}", "\n    let m: i32 = -2147483648;\n    let a = f(&5);\n    let n = f(&m);"),
    ("abs-exclusive", "attempt to negate with overflow", "fn f(x: &mut i64) -> i64 {\n    x.abs() // HERE\n}", "\n    let mut m: i64 = -9223372036854775808;\n    let n = f(&mut m);"),
    ("abs-element", "attempt to negate with overflow", "fn f(v: &Vec<i32>) -> i32 {\n    let mut s = 0;\n    for y in v {\n        s += y.abs(); // HERE\n    }\n    s\n}", "\n    let m: i32 = -2147483648;\n    let mut v: Vec<i32> = Vec::new();\n    v.push(3);\n    v.push(m);\n    let n = f(&v);"),
    ("index", "index out of bounds: the len is 1 but the index is 3", "", "
    let mut v: Vec<i64> = Vec::new();
    v.push(1);
    let i: usize = 3;

    io::println(&v[i].to_string()); // HERE"),
    ("array", "index out of bounds: the len is 2 but the index is 5",
     "fn at(a: [i64; 2], i: usize) -> i64 {\n    a[i] // HERE\n}", "
    let n = at([1, 2], 5);"),
    ("overflow", "attempt to add with overflow",
     "fn next(x: i32) -> i32 {\n    x + 1 // HERE\n}", "
    let n = 1
        * 2
        + next(2147483647);"),
    ("compound", "attempt to subtract with overflow", "", "
    let mut n: u8 = 1;
    while n < 200 {
        n -= 1; // HERE
    }"),
    ("negate", "attempt to negate with overflow",
     "fn neg(x: i32) -> i32 {\n    -x // HERE\n}", "
    let n = neg(-2147483648);"),
    ("abs", "attempt to negate with overflow",
     "fn size(x: i32) -> i32 {\n    x.abs() // HERE\n}", "
    let n = size(-2147483648);"),
    ("divide", "division by zero",
     "fn div(a: i64, b: i64) -> i64 {\n    if b > 10 {\n        return 0;\n    }\n    a / b // HERE\n}", "
    let n = div(1, 0);"),
    ("remainder", "remainder by zero",
     "fn rem(a: i64, b: i64) -> i64 {\n    a % b // HERE\n}", "
    let n = rem(1, 0);"),
    ("shift", "shift out of range",
     "fn shl(a: u8, b: u32) -> u8 {\n    a << b // HERE\n}", "
    let n = shl(1, 8);"),
    ("multi-line-call", "division by zero",
     "fn div(a: i64, b: i64) -> i64 {\n    a / b\n}\nfn sum(a: i64, b: i64, c: i64) -> i64 {\n    a + b + c\n}", "
    let z: i64 = 0;
    let n = sum(
        div(4, 2),
        7 / z, // HERE
        div(1, 1),
    );"),
    ("chain", "called Option::unwrap on None", "", "
    let mut v: Vec<i64> = Vec::new();
    let n = v
        .pop()
        .unwrap(); // HERE"),
    ("result", "called Result::unwrap on an Err value", "", "
    let n = string::parse_i64(\"x\").unwrap(); // HERE"),
    ("else-if", "division by zero", "", "
    let z: i64 = 0;
    if z > 1 {
        io::println(\"a\");
    } else if 1 / z > 0 { // HERE
        io::println(\"b\");
    }"),
    ("match-arm", "attempt to multiply with overflow",
     "fn pick(o: Option<i32>) -> i32 {\n    match o {\n        Option::Some(n) => n * 2, // HERE\n        Option::None => 0,\n    }\n}", "
    let n = pick(Option::Some(2000000000));"),
    ("panic", "no way", "", "
    io::println(\"before\");
    panic(\"no way\"); // HERE"),
    ("text", "substring out of range", "", "
    let s = String::from(\"abc\");
    let t = s.substring(2, 9); // HERE"),
    ("split", "empty separator", "", "
    let s = String::from(\"abc\");
    let t = s.split(\"\"); // HERE"),
    ("thread", "division by zero",
     "fn work(z: i64) -> i64 {\n    1 / z // HERE\n}", "
    let t = thread::spawn(work, 0);
    let n = thread::join(t);"),
    ("task", "attempt to add with overflow",
     "async fn job(x: i32) -> i32 {\n    let y = x;\n    y + 1 // HERE\n}", "
    let n = task::block_on(job(2147483647));"),
    ("invariant-literal", "contract violated: invariant self.n > 0 (self.n = 0)",
     "struct Count {\n    n: i64,\n}\n    invariant self.n > 0\n\nfn make(n: i64) -> Count {\n    Count { n: n } // HERE\n}", "
    let c = make(0);"),
    ("requires", "contract violated: requires b != 0 (a = 1, b = 0)",
     "fn div(a: i64, b: i64) -> i64\n    requires a > 0\n    requires b != 0 // HERE\n{\n    a / b\n}", "
    let n = div(1, 0);"),
    ("ensures", "contract violated: ensures result > 5 (a = 1, result = 2)",
     "fn twice(a: i64) -> i64\n    ensures result > 5 // HERE\n{\n    let b = a;\n    a + b\n}", "
    let n = twice(1);"),
    ("body-after-requires", "attempt to add with overflow",
     "fn inc(a: i32) -> i32\n    requires a > 0\n{\n    a + 1 // HERE\n}", "
    let n = inc(2147483647);"),
];

fn program(items: &str, body: &str) -> String {
    let uses = [
        ("io", "io::"),
        ("thread", "thread::"),
        ("task", "task::"),
        ("string", "string::"),
    ];
    let uses: String = uses
        .iter()
        .filter(|(_, used)| items.contains(used) || body.contains(used))
        .map(|(module, _)| format!("use std::{module};\n"))
        .collect();
    format!("{uses}{items}\nfn main() -> () {EFFECTS} {{{body}\n}}\n")
}

#[test]
fn every_engine_names_the_same_line() {
    let mut wrong = Vec::new();
    for (name, message, items, body) in CASES {
        let source = program(items, body);
        let expected = format!(
            "panic: {message}\n  --> src/main.rv:{}\n",
            marked_line(&source)
        );
        let package = Package::new(name, &[("src/main.rv", &source)]);
        let mut seen = vec![("published", package.panic_of(&["run"]))];
        match compile_source(&source) {
            Ok(ir) => {
                for (engine, (outcome, output)) in ["interpreter", "jit"].iter().zip(engines(&ir)) {
                    let stop = output.render_stop(&outcome);
                    let stop = stop.replace("src/lib.rv", "src/main.rv");
                    seen.push((engine, format!("{stop}\n")));
                }
            }
            // The IR refuses `abs` on a reference: published program only.
            Err(e) => assert!(name.starts_with("abs-"), "{name}: {e:?}\n{source}"),
        }
        for (engine, stop) in seen {
            if stop != expected {
                wrong.push(format!("{name}, {engine}: {stop}instead of {expected}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A message that already holds its place, a normal exit and a stop of the
/// runtime itself get no second line.
#[test]
fn nothing_is_added_without_a_line_to_tell() {
    let assert_case = program("", "\n    let a = 1;\n    assert(a == 2);");
    let exit = "use std::process;\nfn main() -> () effects(io) {\n    process::exit(1);\n}\n";
    let error = "fn main() -> Result<(), Error> effects(alloc) {\n    return Result::Err(Error::new(\"bad\"));\n}\n";
    for (name, source, expected) in [
        (
            "assert",
            assert_case.as_str(),
            "panic: assertion failed: src/main.rv:4:5\n",
        ),
        ("exit", exit, ""),
        ("error", error, "error: bad\n"),
    ] {
        let package = Package::new(name, &[("src/main.rv", source)]);
        let (code, _, stderr) = package.ravum(&["run"]);
        assert_eq!(code, 1);
        assert!(!stderr.contains("  --> "), "{stderr}");
        assert!(stderr.ends_with(expected), "{stderr}");
        for (outcome, output) in engines(&compile_source(source).unwrap()) {
            assert_eq!(output.panic_at, None, "{}", outcome.render());
        }
    }
}

const PICK: &str = "// A module of its own.\n\npub fn pick(v: &Vec<i64>, i: usize) -> i64 {\n    v[i] // HERE\n}\n";

/// Items before, between and after nested modules, in every build mode; the
/// same sources give the same bytes.
#[test]
fn modules_and_release_builds() {
    let main = "mod a;\n\nfn first(v: &Vec<i64>) -> i64 {\n    v[7]\n}\n\nmod b;\n\nfn last(v: &Vec<i64>) -> i64 {\n    v[8]\n}\n\nfn main() -> () effects(io, alloc) {\n    let v: Vec<i64> = Vec::new();\n    CALL;\n}\n";
    let main = main.replace(
        "mod b;",
        "mod inner {\n    pub fn deep(v: &Vec<i64>) -> i64 {\n        v[9]\n    }\n}\n\nmod b;",
    );
    for (call, place) in [
        ("a::pick(&v, 0)", "src/a.rv:4"),
        ("b::pick(&v, 0)", "src/b.rv:4"),
        ("first(&v)", "src/main.rv:4"),
        ("inner::deep(&v)", "src/main.rv:9"),
        ("last(&v)", "src/main.rv:16"),
    ] {
        let source = main.replace("CALL", &format!("let n = {call}"));
        let files = [
            ("src/main.rv", source.as_str()),
            ("src/a.rv", PICK),
            ("src/b.rv", PICK),
        ];
        let package = Package::new("modules", &files);
        let binary = package
            .0
            .join(".ravum/bin")
            .join(format!("lines{}", std::env::consts::EXE_SUFFIX));
        let mut builds = Vec::new();
        for args in [&["build"][..], &["build", "--release"], &["build"]] {
            let (code, _, stderr) = package.ravum(args);
            assert_eq!(code, 0, "{stderr}");
            let out = Command::new(&binary).output().unwrap();
            let stop = String::from_utf8(out.stderr).unwrap();
            assert_eq!(out.status.code(), Some(1));
            assert!(
                stop.ends_with(&format!("\n  --> {place}\n")),
                "{call} {args:?}: {stop}"
            );
            let generated = package.0.join(".ravum/gen/main.rs");
            builds.push([binary.clone(), generated].map(|f| std::fs::read(f).unwrap()));
        }
        let ([first, first_rust], [second, second_rust]) = (&builds[0], &builds[2]);
        assert!(first_rust.windows(12).any(|w| w == b"__rv_lines_0"));
        assert!(first_rust == second_rust, "two generated programs differ");
        // Elsewhere the linker writes the time (MSVC) or the paths of its
        // object files (macOS) in the file: `split_modules.rs` compares the
        // code and data of a macOS program, line tables included.
        if cfg!(target_os = "linux") {
            assert!(first == second, "two debug builds differ");
        }
    }
}

#[test]
fn the_test_runner_names_the_line_of_each_failure() {
    let source = "use std::thread;

fn work(z: i64) -> i64 {
    1 / z
}

test fn passes() {
    assert(true);
}

test fn index() {
    let v: Vec<i64> = Vec::new();
    let n = v[2];
}

test fn on_a_thread() effects(thread, alloc) {
    let t = thread::spawn(work, 0);
    let n = thread::join(t);
}

test fn asserts() {
    assert(1 == 2);
}

fn main() -> () {
}
";
    let package = Package::new("tests", &[("src/main.rv", source)]);
    let (code, stdout, stderr) = package.ravum(&["test"]);
    assert_eq!(code, 1, "{stdout}{stderr}");
    for expected in [
        "    panicked: index out of bounds: the len is 0 but the index is 2\n      --> src/main.rv:13\n",
        "    panicked: division by zero\n      --> src/main.rv:4\n",
        "    panicked: assertion failed: src/main.rv:22:5\n",
    ] {
        assert!(stdout.contains(expected), "{stdout}{stderr}");
    }
    assert_eq!(stdout.matches("--> ").count(), 2, "{stdout}");

    let (_, stdout, _) = package.ravum(&["test", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let tests = json["summary"]["tests"].as_array().unwrap();
    let of = |name: &str| tests.iter().find(|t| t["name"] == name).unwrap();
    assert_eq!(of("index")["location"], "src/main.rv:13");
    assert_eq!(of("on_a_thread")["location"], "src/main.rv:4");
    assert_eq!(of("on_a_thread")["message"], "division by zero");
    assert!(of("asserts").get("location").is_none());
    assert!(of("passes").get("location").is_none());
}

/// An edit that only moves a function recompiles nothing, and the line of its
/// panic follows.
#[test]
fn moved_code_is_reused_with_its_new_line() {
    use ravum_lang_jit::hot::HotEngine;
    let source = program(
        "fn div(a: i64, b: i64) -> i64 {\n    a / b // HERE\n}",
        "\n    let n = div(1, 0);",
    );
    let moved = format!("// One.\n// Two.\n{source}");
    let ir = compile_source(&source).unwrap();
    let (mut engine, mut runner) = HotEngine::start(&ir, "main").unwrap();
    let (_, output) = runner.run_nullary_with_output(engine.messages());
    assert_eq!(output.panic_at.unwrap().line as usize, marked_line(&source));

    let report = engine.update(&compile_source(&moved).unwrap()).unwrap();
    assert_eq!(report.recompiled, Vec::<String>::new());
    runner.poll();
    let (outcome, output) = runner.run_nullary_with_output(engine.messages());
    assert_eq!(outcome.render(), "panic: division by zero");
    assert_eq!(output.panic_at.unwrap().line as usize, marked_line(&moved));
}

#[test]
fn watch_shows_the_line_under_the_real_file_name() {
    let source = program("", "\n    let z: i64 = 0;\n    let n = 1 / z; // HERE");
    let package = Package::new("watch", &[("src/main.rv", &source)]);
    let (_, stdout, stderr) = package.ravum(&["watch", "--backend", "jit", "--max-rebuilds", "0"]);
    let shown = format!(
        "main() -> panic: division by zero\n  --> src/main.rv:{}\n",
        marked_line(&source)
    );
    assert!(
        format!("{stdout}{stderr}").contains(&shown),
        "{stdout}{stderr}"
    );
}

/// Two threads that panic with the same message: the line is the one of the
/// thread joined, also through a second thread, whatever the order they stop in.
#[test]
fn the_line_is_the_one_of_the_joined_thread() {
    let mut source = String::from(
        "use std::thread;\n
fn one(z: i64) -> i64 {
    1 / z
}

fn two(z: i64) -> i64 {
    2 / z
}

fn through(z: i64) -> i64 effects(thread, alloc) {
    thread::join(thread::spawn(two, z))
}
",
    );
    let mut expected = Vec::new();
    for n in 0..24 {
        let (joined, line) = [("a", 4), ("b", 8), ("c", 8)][n % 3];
        expected.push(format!("      --> src/main.rv:{line}"));
        source.push_str(&format!(
            "\ntest fn t{n}() effects(thread, alloc) {{\n    let a = thread::spawn(one, 0);\n    let b = thread::spawn(two, 0);\n    let c = thread::spawn(through, 0);\n    let n = thread::join({joined});\n}}\n"
        ));
    }
    source.push_str("\nfn main() -> () {\n}\n");
    let package = Package::new("joined", &[("src/main.rv", &source)]);
    for _ in 0..10 {
        let (_, stdout, stderr) = package.ravum(&["test"]);
        let seen: Vec<&str> = stdout.lines().filter(|l| l.contains("--> ")).collect();
        assert_eq!(seen, expected, "{stdout}{stderr}");
    }
}
