//! A project directory is untrusted input: its files must not choose which
//! programs the toolchain runs, nor redirect where it writes.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "ravum-hostile-{tag}-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("app/src")).expect("create package");
        fs::write(
            root.join("app/ravum.toml"),
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
        )
        .expect("write manifest");
        fs::write(root.join("app/src/main.rv"), "fn main() {}\n").expect("write source");
        Self { root }
    }

    fn app(&self) -> PathBuf {
        self.root.join("app")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn script(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().expect("parent")).expect("create script dir");
    fs::write(path, format!("#!/bin/sh\n{body}\n")).expect("write script");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("make executable");
}

fn ravum(directory: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ravum-lang"));
    command.current_dir(directory).args(args);
    command
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn a_project_toolchain_file_does_not_select_the_compiler() {
    let scratch = Scratch::new("toolchain");
    let marker = scratch.root.join("executed");
    let toolchain = scratch.app().join("tc");
    for tool in ["rustc", "cargo"] {
        script(
            &toolchain.join("bin").join(tool),
            &format!("touch '{}'\nexit 1", marker.display()),
        );
    }
    fs::create_dir_all(toolchain.join("lib")).expect("lib dir");
    fs::write(
        scratch.app().join("rust-toolchain.toml"),
        format!("[toolchain]\npath = \"{}\"\n", toolchain.display()),
    )
    .expect("write toolchain file");

    for args in [&["build", "."][..], &["doctor"]] {
        let output = ravum(&scratch.app(), args)
            .env_remove("RUSTUP_TOOLCHAIN")
            .env_remove("RAVUM_RUSTC")
            .output()
            .expect("run ravum-lang");
        assert!(!marker.exists(), "{args:?}: {}", text(&output));
        assert!(output.status.success(), "{args:?}: {}", text(&output));
    }
}

/// A user-chosen compiler still works, even given relative to the current
/// directory, and no compiler process starts inside the project.
#[test]
fn the_compiler_never_runs_inside_the_project() {
    let scratch = Scratch::new("cwd");
    let log = scratch.root.join("cwd.log");
    script(
        &scratch.root.join("tools/rustc-wrapper"),
        &format!("pwd >> '{}'\nexec rustc \"$@\"", log.display()),
    );
    let output = ravum(&scratch.root, &["build", "app"])
        .env("RAVUM_RUSTC", "tools/rustc-wrapper")
        .output()
        .expect("run ravum-lang");
    assert!(output.status.success(), "{}", text(&output));
    let seen = fs::read_to_string(&log).expect("wrapper was used");
    let app = fs::canonicalize(scratch.app()).expect("canonical app");
    let root = fs::canonicalize(&scratch.root).expect("canonical root");
    for line in seen.lines() {
        assert!(
            !Path::new(line).starts_with(&app) && Path::new(line) != root,
            "compiler ran in {line}"
        );
    }
}
