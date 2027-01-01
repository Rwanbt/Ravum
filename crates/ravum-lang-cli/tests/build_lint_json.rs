//! `lint --json` and `build --json` (G6): the object of `check --json`
//! (`spec/language/diagnostics.md` §7), alone on stdout, with unchanged exit
//! codes and unchanged text output.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

const CLEAN: &str = "fn main() {}\n";
const WARNING: &str = "fn main() {\n    let unused = 1;\n}\n";
const ERROR: &str = "fn main() {\n    let x: i64 = true;\n}\n";

struct Package(PathBuf);

impl Package {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ravum-build-lint-json-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(dir.join("src")).expect("create package");
        fs::write(
            dir.join("ravum.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
        )
        .expect("write manifest");
        fs::write(dir.join("src/main.rv"), source).expect("write source");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn command(package: &Package, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ravum-lang"));
    command.args(args).current_dir(package.path());
    command
}

fn run(package: &Package, args: &[&str]) -> Output {
    command(package, args).output().expect("run ravum-lang")
}

fn object(output: &Output) -> Value {
    let stdout = String::from_utf8(output.stdout.clone()).expect("UTF-8 stdout");
    assert_eq!(stdout.lines().count(), 1, "one line: {stdout:?}");
    serde_json::from_str(&stdout).unwrap_or_else(|err| panic!("{err}: {stdout:?}"))
}

fn codes(value: &Value) -> Vec<&str> {
    value["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|d| d["code"].as_str().expect("code"))
        .collect()
}

fn keys(value: &Value) -> Vec<&String> {
    value.as_object().expect("object").keys().collect()
}

/// Same envelope, summary and diagnostic fields as `check --json`.
fn assert_same_shape_as_check(package: &Package, value: &Value, command: &str) {
    let check = object(&run(package, &["check", ".", "--json"]));
    assert_eq!(value["command"], command);
    assert_eq!(keys(value), keys(&check));
    assert_eq!(keys(&value["summary"]), keys(&check["summary"]));
    assert_eq!(value["diagnostics"], check["diagnostics"]);
}

#[test]
fn lint_json_reports_warnings_without_failing() {
    let package = Package::new(WARNING);
    let output = run(&package, &["lint", ".", "--json"]);
    assert_eq!(output.status.code(), Some(0));
    let value = object(&output);
    assert_eq!(value["status"], "success");
    assert_eq!(value["exit_code"], 0);
    assert_eq!(codes(&value), ["W-OWN-UNUSED-VARIABLE"]);
    assert_same_shape_as_check(&package, &value, "lint");
}

#[test]
fn lint_json_fails_on_denied_warning_and_on_error() {
    let package = Package::new(WARNING);
    let output = run(&package, &["lint", ".", "--deny", "all", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let value = object(&output);
    assert_eq!(value["success"], false);
    assert_eq!(value["exit_code"], 1);
    assert_eq!(value["diagnostics"][0]["severity"], "warning");

    let package = Package::new(ERROR);
    let output = run(&package, &["lint", ".", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let value = object(&output);
    assert_eq!(value["status"], "failure");
    assert_same_shape_as_check(&package, &value, "lint");
}

#[test]
fn usage_errors_keep_stdout_empty() {
    let package = Package::new(CLEAN);
    for args in [
        &["lint", ".", "--json", "--deny", "NOPE"][..],
        &["lint", ".", "--json", "--sarif"][..],
        &["build", ".", "--json", "--nope"][..],
    ] {
        let output = run(&package, args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(!output.stderr.is_empty(), "{args:?}");
    }
}

#[test]
fn text_output_is_unchanged_without_the_flag() {
    let package = Package::new(WARNING);
    let lint = run(&package, &["lint", "."]);
    assert_eq!(
        String::from_utf8_lossy(&lint.stdout),
        "lint: 1 warning(s), 0 error(s), 0 denied warning(s)\n"
    );
    let package = Package::new(ERROR);
    let build = run(&package, &["build", "."]);
    assert_eq!(build.status.code(), Some(1));
    assert!(build.stdout.is_empty());
    assert!(String::from_utf8_lossy(&build.stderr).contains("no artifact was produced"));
}

#[test]
fn build_json_reports_analysis_errors() {
    let package = Package::new(ERROR);
    let output = run(&package, &["build", ".", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let value = object(&output);
    assert_eq!(value["status"], "failure");
    assert_eq!(value["exit_code"], 1);
    assert_same_shape_as_check(&package, &value, "build");

    let output = run(&package, &["build", "absent", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(codes(&object(&output)), ["E-IO"]);
}

#[test]
fn build_json_reports_a_missing_rustc() {
    let package = Package::new(CLEAN);
    let output = command(&package, &["build", ".", "--json"])
        .env("RAVUM_RUSTC", package.path().join("no-rustc"))
        .output()
        .expect("run ravum-lang");
    assert_eq!(output.status.code(), Some(3));
    let value = object(&output);
    assert_eq!(value["exit_code"], 3);
    assert_eq!(codes(&value), ["E-BUILD"]);
}

#[cfg(unix)]
#[test]
fn build_json_escapes_a_rustc_failure_and_keeps_warnings() {
    use std::os::unix::fs::PermissionsExt;
    let package = Package::new(WARNING);
    let rustc = package.path().join("fake-rustc");
    fs::write(
        &rustc,
        "#!/bin/sh\n\
         case \"$*\" in *-vV*|*--version*) exec rustc \"$@\";; esac\n\
         printf 'error: \"quoted\" \\\\ back\\nsecond line\\n' >&2\nexit 1\n",
    )
    .expect("write fake rustc");
    fs::set_permissions(&rustc, fs::Permissions::from_mode(0o755)).expect("chmod");
    let output = command(&package, &["build", ".", "--json"])
        .env("RAVUM_RUSTC", &rustc)
        .output()
        .expect("run ravum-lang");
    assert_eq!(output.status.code(), Some(1));
    let value = object(&output);
    assert_eq!(codes(&value), ["W-OWN-UNUSED-VARIABLE", "E-BUILD"]);
    let message = value["diagnostics"][1]["message"]
        .as_str()
        .expect("message");
    assert!(
        message.contains("\"quoted\" \\ back\nsecond line"),
        "{message:?}"
    );
}

#[test]
fn build_json_reports_a_write_error() {
    let package = Package::new(CLEAN);
    fs::write(package.path().join("file"), "").expect("write file");
    let output = run(
        &package,
        &["build", ".", "--emit-rust", "file/x.rs", "--json"],
    );
    assert_eq!(output.status.code(), Some(1));
    let value = object(&output);
    assert_eq!(value["status"], "failure");
    assert_eq!(codes(&value), ["E-BUILD"]);
}

#[test]
fn build_json_success_moves_the_other_output_to_stderr() {
    let package = Package::new(CLEAN);
    let output = run(
        &package,
        &["build", ".", "--emit-ir", "--timings", "--json"],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let value = object(&output);
    assert_eq!(value["status"], "success");
    assert!(codes(&value).is_empty());
    assert!(value["timings"]["total_ms"].is_number());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("built: "), "{stderr}");
    assert!(stderr.contains("codegen="), "{stderr}");
}

// DIAG-7.5: tool failures quote machine paths; the JSON must not.

/// A package whose path holds a space, built with an explicit temporary
/// directory so that the assertion knows every private prefix.
fn private_package(source: &str) -> (Package, PathBuf) {
    let outer = Package::new(CLEAN);
    let project = outer.path().join("my project");
    fs::create_dir_all(project.join("src")).expect("create project");
    fs::create_dir_all(outer.path().join("tmp dir")).expect("create tmp");
    fs::copy(outer.path().join("ravum.toml"), project.join("ravum.toml")).expect("manifest");
    fs::write(project.join("src/main.rv"), source).expect("write source");
    (outer, project)
}

fn json_in(outer: &Package, project: &Path, args: &[&str], rustc: Option<&Path>) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ravum-lang"));
    command
        .args(args)
        .current_dir(project)
        .env("TMPDIR", outer.path().join("tmp dir"));
    if let Some(rustc) = rustc {
        command.env("RAVUM_RUSTC", rustc);
    }
    let output = command.output().expect("run ravum-lang");
    assert_ne!(output.status.code(), Some(0), "{output:?}");
    let value = object(&output);
    let stdout = portable_spelling(&String::from_utf8_lossy(&output.stdout));
    let canonical = fs::canonicalize(outer.path()).expect("canonical");
    for private in [
        Some(outer.path().display().to_string()),
        Some(canonical.display().to_string()),
        Some(std::env::temp_dir().display().to_string()),
        Some(env!("CARGO_MANIFEST_DIR").to_string()),
        std::env::var("HOME").ok(),
        std::env::var("USERPROFILE").ok(),
    ]
    .into_iter()
    .flatten()
    {
        let private = portable_spelling(private.trim_start_matches(r"\\?\"));
        assert!(!stdout.contains(&private), "{private} in {stdout}");
    }
    // `target.path` may be the project's own name, as for `check`; no message
    // may name it.
    for diagnostic in value["diagnostics"].as_array().expect("diagnostics") {
        let message = portable_spelling(diagnostic["message"].as_str().expect("message"));
        for name in ["my project", "tmp dir"] {
            assert!(!message.contains(name), "{name} in {message}");
        }
        if cfg!(unix) {
            for needle in [" /", "\"/", "`/", "=/", "-l/"] {
                assert!(!message.contains(needle), "{needle:?} in {message}");
            }
        }
    }
    value
}

/// Lower case with single `/` separators, however Windows wrote them.
fn portable_spelling(text: &str) -> String {
    let mut text = text.replace('\\', "/").to_lowercase();
    while text.contains("//") {
        text = text.replace("//", "/");
    }
    text
}

fn build_error(value: &Value) -> &str {
    assert_eq!(codes(value).last(), Some(&"E-BUILD"));
    let diagnostics = value["diagnostics"].as_array().expect("diagnostics");
    diagnostics.last().expect("one")["message"]
        .as_str()
        .expect("message")
}

const UNLINKABLE: &str = "extern \"C\" {\n    fn ravum_no_such_symbol(x: i32) -> i32;\n}\n\n\
     fn main() {\n    let _value = unsafe { ravum_no_such_symbol(1) };\n}\n";

#[test]
fn a_linker_failure_names_no_machine_path() {
    let (outer, project) = private_package(UNLINKABLE);
    for command in ["build", "run"] {
        let value = json_in(&outer, &project, &[command, ".", "--json"], None);
        let message = build_error(&value);
        assert!(message.contains("ravum_no_such_symbol"), "{message}");
        assert!(
            portable_spelling(message).contains(".ravum/build/"),
            "{message}"
        );
    }
    let test = format!("{UNLINKABLE}\ntest fn links() {{\n    main();\n}}\n");
    fs::write(project.join("src/main.rv"), test).expect("write source");
    let value = json_in(&outer, &project, &["test", ".", "--json"], None);
    assert!(build_error(&value).contains("ravum_no_such_symbol"));
}

#[test]
fn write_errors_name_the_package_relative_path() {
    for blocked in [".ravum", ".ravum/bin"] {
        for command in ["build", "run", "test"] {
            let (outer, project) = private_package(CLEAN);
            if let Some(parent) = Path::new(blocked).parent() {
                fs::create_dir_all(project.join(parent)).expect("parent");
            }
            fs::write(project.join(blocked), "").expect("block");
            let value = json_in(&outer, &project, &[command, ".", "--json"], None);
            let message = portable_spelling(build_error(&value));
            assert!(message.contains(&format!("`{blocked}`")), "{message}");
        }
    }
    let (outer, project) = private_package(CLEAN);
    fs::write(project.join("file"), "").expect("block");
    let target = project.join("file/x.rs");
    let args = [
        "build",
        ".",
        "--emit-rust",
        target.to_str().unwrap(),
        "--json",
    ];
    let value = json_in(&outer, &project, &args, None);
    assert!(build_error(&value).contains("x.rs"), "{value}");
}

#[cfg(unix)]
#[test]
fn an_emit_path_through_a_symlink_names_no_directory() {
    let (outer, project) = private_package(CLEAN);
    fs::write(project.join("file"), "").expect("block");
    let link = outer.path().join("my link");
    std::os::unix::fs::symlink(&project, &link).expect("symlink");
    let target = link.join("file/x.rs");
    let args = [
        "build",
        ".",
        "--emit-rust",
        target.to_str().unwrap(),
        "--json",
    ];
    let value = json_in(&outer, &project, &args, None);
    let message = build_error(&value);
    assert!(message.contains("`x.rs`"), "{message}");
    assert!(!message.contains("my link"), "{message}");
}

#[test]
fn a_missing_rustc_is_named_without_its_directory() {
    let (outer, project) = private_package(CLEAN);
    for command in ["build", "run", "test"] {
        let rustc = outer.path().join("no-such-rustc");
        let value = json_in(&outer, &project, &[command, ".", "--json"], Some(&rustc));
        assert!(build_error(&value).contains("`no-such-rustc`"), "{value}");
    }
}

#[test]
fn text_output_keeps_the_full_path() {
    let (_outer, project) = private_package(CLEAN);
    fs::write(project.join(".ravum"), "").expect("block");
    let output = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(["build", "."])
        .current_dir(&project)
        .output()
        .expect("run ravum-lang");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("my project"), "{stderr}");
}
