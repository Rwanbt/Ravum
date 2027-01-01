//! How the daemon starts `rustc`.
//!
//! `rustup` picks a toolchain from the `rust-toolchain(.toml)` files above the
//! current directory, and such a file may name any local directory as the
//! toolchain. The daemon is often started inside a project, so `rustc` is
//! started from a system directory instead (same rule as `ravum-lang`). Every
//! path handed to it must be absolute.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A ready-to-configure invocation of the compiler the caller chose.
pub(crate) fn rustc_process(rustc: &Path) -> Command {
    let mut command = Command::new(absolute_program(rustc));
    command.current_dir(neutral_directory());
    // `env!` reads the compiler's environment: nothing else is inherited.
    command.env_clear();
    command.envs(std::env::vars_os().filter(|(name, _)| name.to_str().is_some_and(is_allowed)));
    command
}

fn is_allowed(name: &str) -> bool {
    const ALLOWED: [&str; 6] = ["PATH", "HOME", "CARGO_HOME", "TMPDIR", "TMP", "TEMP"];
    const WINDOWS: [&str; 16] = [
        "SYSTEMROOT",
        "SYSTEMDRIVE",
        "WINDIR",
        "COMSPEC",
        "PATHEXT",
        "USERPROFILE",
        "HOMEDRIVE",
        "HOMEPATH",
        "APPDATA",
        "LOCALAPPDATA",
        "PROGRAMDATA",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "PROGRAMW6432",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
    ];
    // Windows variable names are case-insensitive.
    let name = if cfg!(windows) {
        name.to_ascii_uppercase()
    } else {
        name.to_owned()
    };
    ALLOWED.contains(&name.as_str())
        || name.starts_with("RUSTUP_")
        || (cfg!(windows) && WINDOWS.contains(&name.as_str()))
}

/// A bare name stays searched on `PATH`; a relative path is relative to the
/// caller's current directory, not to the one `rustc` starts in.
fn absolute_program(program: &Path) -> PathBuf {
    if program.is_relative() && program.components().count() > 1 {
        if let Ok(cwd) = std::env::current_dir() {
            return cwd.join(program);
        }
    }
    program.to_path_buf()
}

/// A directory no project can write to.
fn neutral_directory() -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from)
    } else {
        PathBuf::from("/")
    }
}
