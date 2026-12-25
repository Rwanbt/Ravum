//! Filesystem isolation of the compiler (Linux Landlock).
//!
//! `include!`, `include_str!` and `#[path]` are resolved by `rustc`, so the
//! only barrier is what the compiler process may open. Landlock restricts a
//! thread and everything it spawns: `rustc` is started from a short-lived
//! restricted thread, and the daemon itself keeps its access.

use serde::Serialize;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// What the kernel actually enforces on the compiler's filesystem access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Enforcement {
    Enforced,
    /// An older Landlock ABI: some rights (e.g. truncation) are not controlled.
    Partial,
    None,
}

/// Reported in the startup line so nobody has to assume a sandbox exists.
#[derive(Debug, Clone, Serialize)]
pub struct SandboxStatus {
    pub filesystem: Enforcement,
    pub required: bool,
    pub detail: String,
}

/// A compiler that can run restricted: the program to start and what it needs.
#[derive(Debug, Clone)]
pub(crate) struct Isolation {
    rustc: PathBuf,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    toolchain_paths: Vec<PathBuf>,
}

impl Isolation {
    /// Proves that the restricted compiler starts; the error says why not.
    pub(crate) fn probe(rustc: &Path) -> Result<(Self, Enforcement), String> {
        if !cfg!(target_os = "linux") {
            return Err("filesystem isolation is only implemented on Linux".to_owned());
        }
        let isolation = Self::locate(rustc)?;
        let mut command = crate::toolchain::rustc_process(&isolation.rustc);
        command
            .arg("-vV")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let (mut child, level) = isolation
            .spawn(command, &[], &[])
            .map_err(|error| format!("cannot start a restricted compiler: {error}"))?;
        let status = child
            .wait()
            .map_err(|error| format!("cannot wait for the restricted compiler: {error}"))?;
        if level == Enforcement::None {
            return Err("the kernel does not provide Landlock".to_owned());
        }
        if !status.success() {
            return Err(format!(
                "{} does not run under the restrictions ({status})",
                isolation.rustc.display()
            ));
        }
        Ok((isolation, level))
    }

    /// A `rustup` proxy would need the whole of `~/.rustup` and `~/.cargo`, so
    /// the toolchain's own `rustc` is run instead. Any other program (a plain
    /// compiler or a wrapper) is run as configured.
    fn locate(rustc: &Path) -> Result<Self, String> {
        let output = crate::toolchain::rustc_process(rustc)
            .args(["--print", "sysroot"])
            .output()
            .map_err(|error| format!("cannot query the sysroot: {error}"))?;
        let sysroot = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
        if !output.status.success() || !sysroot.is_absolute() {
            return Err("the compiler reported no usable sysroot".to_owned());
        }
        let program = find_program(rustc)
            .ok_or_else(|| format!("cannot locate {} on PATH", rustc.display()))?;
        let direct = sysroot.join("bin").join("rustc");
        let is_proxy = program.with_file_name("rustup").exists();
        let mut toolchain_paths = vec![sysroot.join("bin"), sysroot.join("lib")];
        let rustc = if is_proxy && direct.is_file() {
            direct
        } else {
            toolchain_paths.push(program.clone());
            program
        };
        Ok(Self {
            rustc,
            toolchain_paths,
        })
    }

    pub(crate) fn rustc(&self) -> &Path {
        &self.rustc
    }

    /// Spawns `command` able to read the toolchain, the system libraries and
    /// `read`, and to write only below `write` (which must exist).
    #[cfg(target_os = "linux")]
    pub(crate) fn spawn(
        &self,
        mut command: Command,
        read: &[&Path],
        write: &[&Path],
    ) -> io::Result<(Child, Enforcement)> {
        const SYSTEM: [&str; 5] = [
            "/usr/lib",
            "/usr/lib64",
            "/lib",
            "/lib64",
            "/etc/ld.so.cache",
        ];
        let mut readable: Vec<&Path> = SYSTEM.iter().map(Path::new).collect();
        readable.extend(self.toolchain_paths.iter().map(PathBuf::as_path));
        readable.extend_from_slice(read);
        let mut writable = write.to_vec();
        writable.push(Path::new("/dev/null"));
        std::thread::scope(|scope| {
            scope
                .spawn(move || {
                    let level = restrict_this_thread(&readable, &writable)?;
                    command.spawn().map(|child| (child, level))
                })
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("sandbox thread panicked")))
        })
    }

    #[cfg(not(target_os = "linux"))]
    pub(crate) fn spawn(
        &self,
        _command: Command,
        _read: &[&Path],
        _write: &[&Path],
    ) -> io::Result<(Child, Enforcement)> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

#[cfg(target_os = "linux")]
fn restrict_this_thread(read: &[&Path], write: &[&Path]) -> io::Result<Enforcement> {
    use landlock::{
        path_beneath_rules, Access, AccessFs, Ruleset, RulesetAttr, RulesetCreatedAttr,
        RulesetStatus, ABI,
    };
    let abi = ABI::V3;
    let status = Ruleset::default()
        .handle_access(AccessFs::from_all(abi))
        .and_then(|ruleset| ruleset.create())
        .and_then(|ruleset| ruleset.add_rules(path_beneath_rules(read, AccessFs::from_read(abi))))
        .and_then(|ruleset| ruleset.add_rules(path_beneath_rules(write, AccessFs::from_all(abi))))
        .and_then(|ruleset| ruleset.restrict_self())
        .map_err(io::Error::other)?;
    Ok(match status.ruleset {
        RulesetStatus::FullyEnforced => Enforcement::Enforced,
        RulesetStatus::PartiallyEnforced => Enforcement::Partial,
        RulesetStatus::NotEnforced => Enforcement::None,
    })
}

/// The file `Command::new(program)` would start.
fn find_program(program: &Path) -> Option<PathBuf> {
    if program.components().count() > 1 {
        return std::path::absolute(program)
            .ok()
            .filter(|path| path.is_file());
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|directory| directory.join(program))
        .find(|candidate| candidate.is_file())
}
