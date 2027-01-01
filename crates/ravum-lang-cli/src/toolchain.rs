//! How the toolchain starts `rustc`.
//!
//! A project directory is untrusted input. `rustup` picks a toolchain from the
//! `rust-toolchain(.toml)` files above the current directory, and such a file
//! may name any local directory as the toolchain. `rustc` is therefore started
//! from a system directory: the choice stays with the user (`RAVUM_RUSTC`,
//! `RUSTUP_TOOLCHAIN`, `rustup default`). Every path handed to it must be
//! absolute.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The compiler the user chose, as written.
pub fn rustc_command() -> String {
    std::env::var("RAVUM_RUSTC").unwrap_or_else(|_| "rustc".to_string())
}

/// A ready-to-configure `rustc` invocation.
pub fn rustc_process() -> Command {
    let mut command = Command::new(absolute_program(&rustc_command()));
    command.current_dir(neutral_directory());
    command
}

/// A relative path (not a bare name searched on `PATH`) is relative to the
/// user's current directory, not to the one `rustc` starts in.
fn absolute_program(program: &str) -> PathBuf {
    let path = Path::new(program);
    if path.is_relative() && path.components().count() > 1 {
        if let Ok(cwd) = std::env::current_dir() {
            return cwd.join(path);
        }
    }
    path.to_path_buf()
}

/// A directory no project can write to.
fn neutral_directory() -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from)
    } else {
        PathBuf::from("/")
    }
}
