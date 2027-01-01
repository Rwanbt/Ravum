//! `test` reuses a success only for pure tests on identical inputs; every other
//! case runs, and gives what a run without cache gives.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Space(PathBuf);

impl Drop for Space {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Space {
    fn new(tag: &str, main: &str) -> Self {
        // Not `TMPDIR`: the cache is refused below a directory others can write.
        let root = Path::new("/tmp").join(format!("ravum-test-reuse-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("project/src")).expect("create project");
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).expect("set mode");
        let space = Self(root);
        space.write("project/ravum.toml", &manifest("reuse", ""));
        space.write("project/src/main.rv", main);
        space
    }

    fn write(&self, relative: &str, text: &str) {
        let path = self.0.join(relative);
        fs::create_dir_all(path.parent().unwrap()).expect("create directory");
        fs::write(path, text).expect("write file");
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ravum-lang"));
        command
            .args(args)
            .current_dir(self.0.join("project"))
            .env("RAVUM_CACHE_DIR", self.0.join("cache"));
        for name in [
            "RAVUM_TEST_CACHE",
            "RAVUM_INCREMENTAL",
            "CI",
            "BUILDKITE",
            "CODEBUILD_BUILD_ID",
            "GITHUB_ACTIONS",
            "GITLAB_CI",
            "JENKINS_URL",
            "TEAMCITY_VERSION",
            "TF_BUILD",
        ] {
            command.env_remove(name);
        }
        command
    }

    fn run(&self, args: &[&str]) -> (Option<i32>, String) {
        outcome(self.command(args).output().expect("run ravum-lang"))
    }

    fn reused(&self) -> bool {
        let (code, text) = self.run(&["test"]);
        let reused = text.contains("cached (not executed)");
        if reused {
            assert_eq!(code, Some(0), "{text}");
            assert!(!text.contains(" ... ok"), "{text}");
        }
        reused
    }

    /// Run `test`, and require what a run without any cache reports.
    fn same_as_fresh(&self) -> String {
        let (code, text) = self.run(&["test"]);
        let fresh = outcome(
            self.command(&["test"])
                .env("RAVUM_TEST_CACHE", "0")
                // Its own cache: running removes the entry of the one it uses.
                .env("RAVUM_CACHE_DIR", self.0.join("fresh"))
                .output()
                .expect("run ravum-lang"),
        );
        assert_eq!(code, fresh.0, "{text}\n--- fresh ---\n{}", fresh.1);
        assert!(!fresh.1.contains("cached"), "{}", fresh.1);
        text
    }
}

fn outcome(output: Output) -> (Option<i32>, String) {
    (
        output.status.code(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
    )
}

fn manifest(name: &str, more: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n{more}")
}

const PURE: &str = "const LIMIT: i64 = 2;
struct P { x: i64 }
fn leaf() -> i64 { LIMIT }
fn mid() -> i64 { leaf() }
fn same<T>(value: T) -> T { value }
fn checked(n: i64) -> i64 ensures result >= 0 { n }
fn main() {}
test fn through_two_calls() { assert_eq(same(mid()), 2); }
test fn contract_and_struct() { let p = P { x: checked(1) }; assert_eq(p.x, 1); }
";

#[test]
fn pure_tests_are_reused_until_anything_they_reach_changes() {
    let space = Space::new("pure", PURE);
    assert!(!space.reused());
    assert!(space.reused());
    // `--all`, `--filter` and `det` always execute.
    for args in [
        &["test", "--all"][..],
        &["test", "--filter", "two"],
        &["test", "--profile", "det"],
    ] {
        let (code, text) = space.run(args);
        assert_eq!(code, Some(0), "{text}");
        assert!(!text.contains("cached"), "{text}");
    }
    assert!(!space.reused());
    let (code, json) = space.run(&["test", "--json"]);
    assert_eq!(code, Some(0), "{json}");
    for part in ["\"cached\"", "\"total\": 0", "\"passed\": 0"] {
        assert!(
            json.replace("\":", "\": ")
                .replace(":  ", ": ")
                .contains(part),
            "{json}"
        );
    }
    let edits = [
        ("const LIMIT: i64 = 2;", "const LIMIT: i64 = 3;"),
        (
            "fn leaf() -> i64 { LIMIT }",
            "fn leaf() -> i64 { LIMIT + 1 }",
        ),
        (
            "fn same<T>(value: T) -> T { value }",
            "fn same<T>(value: T) -> T { let v = value; v }",
        ),
        ("ensures result >= 0", "ensures result > 1"),
        ("struct P { x: i64 }", "struct P { x: i32 }"),
        ("assert_eq(p.x, 1)", "assert_eq(p.x, 9)"),
        (
            "fn main() {}",
            "fn main() {}\ntest fn added() { assert(false); }",
        ),
    ];
    for (from, to) in edits {
        space.write("project/src/main.rv", PURE);
        space.same_as_fresh();
        assert!(space.reused(), "{from}");
        space.write("project/src/main.rv", &PURE.replace(from, to));
        let text = space.same_as_fresh();
        assert!(!text.contains("cached"), "{to}: {text}");
    }
    // A failure is never recorded, and removes what was.
    assert!(!space.reused());
    assert!(!space.reused());
}

#[test]
fn a_dependency_change_runs_the_tests_again() {
    let space = Space::new(
        "dependency",
        "fn main() {}\ntest fn uses() { assert_eq(util::one(), 1); }\n",
    );
    space.write(
        "project/ravum.toml",
        &manifest("reuse", "[dependencies]\nutil = { path = \"../util\" }\n"),
    );
    space.write("util/ravum.toml", &manifest("util", ""));
    space.write("util/src/lib.rv", "pub fn one() -> i64 { 1 }\n");
    let text = space.same_as_fresh();
    assert!(space.reused(), "{text}");
    space.write("util/src/lib.rv", "pub fn one() -> i64 { 2 }\n");
    assert!(!space.same_as_fresh().contains("cached"));
}

#[test]
fn a_test_that_reaches_the_host_is_never_reused() {
    let bodies = [
        ("io", "use std::io;", "io::println(\"x\");"),
        (
            "env",
            "use std::env;",
            "let v = env::var(\"HOME\"); assert(v.is_ok());",
        ),
        (
            "fs",
            "use std::fs;",
            "let t = fs::read_to_string(\"ravum.toml\"); assert(t.is_ok());",
        ),
        ("time", "use std::time;", "assert(time::now_ms() > 0);"),
        (
            "thread",
            "use std::thread;",
            "let _h = thread::spawn(work, 0);",
        ),
    ];
    for (tag, imports, body) in bodies {
        // Reached through a call, beside a pure test.
        let space = Space::new(
            tag,
            &format!(
                "{imports}\nfn work(n: i64) {{}}\nfn host() {{ {body} }}\nfn main() {{}}\n\
                 test fn impure() {{ host(); }}\ntest fn pure() {{}}\n"
            ),
        );
        let (code, text) = space.run(&["test"]);
        assert_eq!(code, Some(0), "{tag}: {text}");
        assert!(!space.reused(), "{tag}");
    }
}

#[test]
fn foreign_or_unsafe_code_anywhere_disables_the_reuse() {
    let space = Space::new("unsafe", "fn main() { unsafe { } }\ntest fn pure() {}\n");
    let (code, text) = space.run(&["test"]);
    assert_eq!(code, Some(0), "{text}");
    space.write(
        "project/src/main.rv",
        "extern \"C\" { fn abs(x: i32) -> i32; }\nfn main() {}\ntest fn pure() {}\n",
    );
    let (code, text) = space.run(&["test"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(!space.reused());
}

/// A `rustc` whose compilations do `action`; `--version` stays the real one.
fn fake_rustc(space: &Space, action: &str) -> PathBuf {
    let path = space.0.join("rustc.sh");
    space.write(
        "rustc.sh",
        &format!("#!/bin/sh\n[ \"$1\" = --version ] && exec rustc --version\n{action}\n"),
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("set mode");
    path
}

#[test]
fn a_run_that_fails_or_is_killed_leaves_nothing_to_reuse() {
    let space = Space::new("forget", PURE);
    let not_executable = "rustc \"$@\" || exit 1\n\
        while [ $# -gt 0 ]; do [ \"$1\" = -o ] && chmod -x \"$2\"; shift; done";
    // Killed (SIGINT from its compiler), build failure, binary that cannot start.
    let actions = ["kill -INT $PPID", "exit 1", not_executable];
    let modes = [
        ("RAVUM_UNUSED", "", &["test", "--all"][..]),
        ("RAVUM_TEST_CACHE", "0", &["test"]),
        ("RAVUM_INCREMENTAL", "0", &["test"]),
        ("CI", "true", &["test"]),
        ("RAVUM_UNUSED", "", &["test", "--filter", "two"]),
    ];
    for action in actions {
        let rustc = fake_rustc(&space, action);
        for (name, value, args) in modes {
            space.same_as_fresh();
            assert!(space.run(&["test"]).1.contains("cached"));
            let failed = space
                .command(args)
                .env("RAVUM_RUSTC", &rustc)
                .env(name, value)
                .output()
                .unwrap();
            assert!(!failed.status.success(), "{action} {name} {args:?}");
            assert!(!space.reused(), "{action} {name} {args:?}");
        }
    }
    // The project cannot be written.
    assert!(space.reused());
    fs::remove_dir_all(space.0.join("project/.ravum")).unwrap();
    space.write("project/.ravum", "not a directory");
    let (code, text) = space.run(&["test", "--all"]);
    assert_ne!(code, Some(0), "{text}");
    fs::remove_file(space.0.join("project/.ravum")).unwrap();
    assert!(!space.reused());
}

#[test]
fn a_failure_started_inside_the_project_forgets_the_project() {
    let space = Space::new("inside", PURE);
    let rustc = fake_rustc(&space, "exit 1");
    for inside in ["src", "src/main.rv"] {
        space.same_as_fresh();
        assert!(space.run(&["test"]).1.contains("cached"));
        let failed = space
            .command(&["test", "--all", inside])
            .env("RAVUM_RUSTC", &rustc)
            .output()
            .unwrap();
        assert!(!failed.status.success(), "{inside}");
        assert!(!space.reused(), "{inside}");
    }
}

#[test]
fn an_entry_that_cannot_be_removed_stops_the_run() {
    let space = Space::new("stuck", PURE);
    assert!(!space.reused());
    let dir = space.0.join("cache/tests");
    let locked = |mode| fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
    locked(0o500);
    let (code, text) = space.run(&["test", "--all"]);
    space.write("project/src/main.rv", &format!("{PURE}// edited\n"));
    let changed = space.run(&["test"]);
    locked(0o700);
    for (code, text) in [(code, text), changed] {
        assert_eq!(code, Some(3), "{text}");
        assert!(text.contains("nothing was run"), "{text}");
        assert!(!text.contains(" ... "), "{text}");
    }
}

#[test]
fn ci_the_switch_and_cache_clean_run_the_tests() {
    let space = Space::new("off", PURE);
    for (name, value) in [("CI", "true"), ("RAVUM_TEST_CACHE", "0")] {
        for _ in 0..2 {
            let (code, text) = outcome(space.command(&["test"]).env(name, value).output().unwrap());
            assert_eq!(code, Some(0), "{text}");
            assert!(!text.contains("cached"), "{name}: {text}");
        }
        assert!(!space.0.join("cache/tests").exists(), "{name}");
    }
    assert!(!space.reused());
    assert!(space.reused());
    let (_, status) = space.run(&["cache", "status", "--user"]);
    assert!(status.contains("test results: 1 project(s)"), "{status}");
    let (code, text) = space.run(&["cache", "clean", "--user"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(!space.reused());
}
