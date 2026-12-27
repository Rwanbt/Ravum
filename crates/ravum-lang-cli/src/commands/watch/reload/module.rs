//! One reloadable module process and its line protocol.

use super::{announce_stop, output};
use crate::commands::watch::stop_count;
use std::hash::{BuildHasher, RandomState};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

/// Prefix of a protocol reply on the module's standard output.
const REPLY: &str = "\u{1}rvr ";

/// A value the program cannot guess. Each command carries a new one and only a
/// reply bearing it is a reply: everything else is program output.
fn nonce() -> String {
    let word = |salt: u8| RandomState::new().hash_one(salt);
    format!("{:016x}{:016x}", word(0), word(1))
}

/// How often a wait for a reply looks for a forced stop and a dead process.
const TICK: Duration = Duration::from_millis(100);

/// Why a command did not produce its result.
pub(super) enum Failure {
    /// The module answered with a panic or an error; it keeps running.
    Refused(String),
    /// The module process is gone.
    Died(String),
    /// A second stop request arrived while the module was busy.
    Forced,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Refused(text) | Failure::Died(text) => f.write_str(text),
            Failure::Forced => f.write_str("forced stop"),
        }
    }
}

fn forward(text: String) -> Result<(), Failure> {
    if text.is_empty() {
        return Ok(());
    }
    output::stdout().send(text).map_err(|_| Failure::Forced)
}

/// A terminal Ctrl+C is for the host alone: it drains its events first.
fn isolate(command: &mut Command) {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    #[cfg(windows)]
    {
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        std::os::windows::process::CommandExt::creation_flags(command, CREATE_NEW_PROCESS_GROUP);
    }
}

/// One running module.
pub(super) struct Module {
    child: Child,
    input: ChildStdin,
    output: Receiver<String>,
    pub(super) binary: PathBuf,
    pub(super) digest: String,
    pub(super) old_digest: Option<String>,
}

impl Module {
    pub(super) fn spawn(root: &Path, binary: &Path) -> Result<Module, Failure> {
        let mut command = Command::new(binary);
        command
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        isolate(&mut command);
        let mut child = command.spawn().map_err(|error| {
            Failure::Died(format!("cannot start `{}`: {error}", binary.display()))
        })?;
        let (Some(input), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err(Failure::Died("no module pipes".to_string()));
        };
        // A thread reads the pipe so that a busy module never blocks the host.
        let (lines, output) = mpsc::sync_channel(64);
        std::thread::spawn(move || {
            let mut stdout = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                match stdout.read_line(&mut line) {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {}
                }
                if lines.send(line).is_err() {
                    return;
                }
            }
        });
        let mut module = Module {
            child,
            input,
            output,
            binary: binary.to_path_buf(),
            digest: String::new(),
            old_digest: None,
        };
        let reply = module.request("schema")?;
        let mut parts = reply.split(' ');
        match (parts.next(), parts.next(), parts.next()) {
            (Some("schema"), Some(digest), Some(old)) => {
                module.digest = digest.to_string();
                module.old_digest = (old != "-").then(|| old.to_string());
                Ok(module)
            }
            _ => Err(Failure::Died(format!(
                "unexpected reply to `schema`: {reply}"
            ))),
        }
    }

    /// Send one command and wait for its reply, forwarding program output.
    fn request(&mut self, command: &str) -> Result<String, Failure> {
        let nonce = nonce();
        let marker = format!("{REPLY}{nonce} ");
        writeln!(self.input, "{nonce} {command}")
            .and_then(|()| self.input.flush())
            .map_err(|error| Failure::Died(format!("the module stopped: {error}")))?;
        let exited = || Failure::Died("the module exited".to_string());
        let mut gone = false;
        loop {
            match self.output.recv_timeout(TICK) {
                Ok(line) => {
                    let complete = line.ends_with('\n');
                    let text = line.trim_end_matches(['\n', '\r']);
                    // Output without a newline precedes the reply on its line.
                    if let Some((printed, reply)) = text.split_once(&marker) {
                        forward(printed.to_string())?;
                        // A truncated reply is a death, never a state.
                        return complete.then(|| reply.to_string()).ok_or_else(exited);
                    }
                    forward(format!("{text}\n"))?;
                }
                Err(RecvTimeoutError::Disconnected) => return Err(exited()),
                Err(RecvTimeoutError::Timeout) => {
                    announce_stop();
                    if stop_count() >= 2 {
                        return Err(Failure::Forced);
                    }
                    // A process the program left behind may hold the pipe open.
                    if gone {
                        return Err(exited());
                    }
                    gone = matches!(self.child.try_wait(), Ok(Some(_)));
                }
            }
        }
    }

    /// Send a command that yields a state: `init`, `load`, `migrate`, `step`.
    /// The result is the canonical text of the state the module now holds.
    pub(super) fn state_after(&mut self, command: &str) -> Result<String, Failure> {
        let reply = self.request(command)?;
        match reply.strip_prefix("ok ") {
            Some(state) => Ok(state.to_string()),
            None => Err(Failure::Refused(reply)),
        }
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
