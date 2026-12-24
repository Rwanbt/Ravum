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
    command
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
