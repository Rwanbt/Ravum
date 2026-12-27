//! A real `watch --reload` host driven by a test: events on its standard
//! input, edits on disk, messages read on its standard error.

#![allow(dead_code)]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

pub const WAIT: Duration = Duration::from_secs(240);

pub const COUNTER: &str = r#"struct State { count: i64 }

fn init() -> State effects(alloc) {
    State { count: 0 }
}

fn step(state: State, line: String) -> State effects(alloc) {
    drop(line);
    State { count: state.count + 1 }
}

fn main() -> () effects(alloc) {
    drop(step(init(), String::from("x")));
}
"#;

pub struct Session {
    pub root: PathBuf,
    pub child: Child,
    pub input: Option<ChildStdin>,
    pub messages: Receiver<String>,
    pub log: Vec<String>,
    pub edits: usize,
}

impl Session {
    pub fn start(tag: &str, source: &str) -> Session {
        Session::start_with(tag, source, &[])
    }

    pub fn start_with(tag: &str, source: &str, envs: &[(&str, &str)]) -> Session {
        let root =
            std::env::temp_dir().join(format!("ravum-hot-reload-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("ravum.toml"),
            "[package]\nname = \"counter\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
        )
        .unwrap();
        fs::write(root.join("src/main.rv"), source).unwrap();
        Session::open(root, envs)
    }

    /// Start a host on an existing package.
    pub fn open(root: PathBuf, envs: &[(&str, &str)]) -> Session {
        Session::open_with_stdout(root, envs, Stdio::null())
    }

    pub fn open_with_stdout(root: PathBuf, envs: &[(&str, &str)], stdout: Stdio) -> Session {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
            .args(["watch", "--reload", "."])
            .current_dir(&root)
            .envs(envs.iter().copied())
            .stdin(Stdio::piped())
            .stdout(stdout)
            .stderr(Stdio::piped())
            .spawn()
            .expect("start ravum-lang watch --reload");
        let input = child.stdin.take();
        let stderr = child.stderr.take().unwrap();
        let (tx, messages) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        let mut session = Session {
            root,
            child,
            input,
            messages,
            log: Vec::new(),
            edits: 0,
        };
        session.wait_for("reload: started");
        session
    }

    pub fn wait_for(&mut self, needle: &str) -> String {
        loop {
            match self.messages.recv_timeout(WAIT) {
                Ok(line) => {
                    self.log.push(line.clone());
                    if line.contains(needle) {
                        return line;
                    }
                }
                Err(_) => panic!("`{needle}` never came; host said:\n{}", self.log.join("\n")),
            }
        }
    }

    /// SIGKILL the host: no cleanup runs. The package stays on disk.
    pub fn crash(mut self) -> PathBuf {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
        self.root.clone()
    }

    /// Module copies the running host keeps on disk.
    pub fn module_copies(&self) -> usize {
        let dir = self
            .root
            .join(".ravum/watch")
            .join(format!("reload-{}", self.child.id()));
        fs::read_dir(dir).unwrap().count()
    }

    pub fn events(&mut self, count: usize, text: &str) {
        let input = self.input.as_mut().unwrap();
        for _ in 0..count {
            writeln!(input, "{text}").unwrap();
        }
        input.flush().unwrap();
    }

    /// Replace the source. A trailing comment that grows with each edit makes
    /// the size differ, so the poller sees the change even within one mtime tick.
    pub fn edit(&mut self, source: &str) {
        self.edits += 1;
        let text = format!("{source}// edit {}\n", "#".repeat(self.edits));
        fs::write(self.root.join("src/main.rv"), text).unwrap();
    }

    /// Close the input and return every message with the exit code.
    pub fn close(mut self) -> (String, Option<i32>) {
        drop(self.input.take());
        self.ended()
    }

    /// Wait for the host to exit on its own.
    pub fn ended(mut self) -> (String, Option<i32>) {
        while let Ok(line) = self.messages.recv_timeout(WAIT) {
            self.log.push(line);
        }
        let status = self.child.wait().unwrap();
        let _ = fs::remove_dir_all(&self.root);
        (self.log.join("\n"), status.code())
    }

    pub fn finish(mut self) -> String {
        drop(self.input.take());
        let line = self.wait_for("reload: final state");
        let status = self.child.wait().unwrap();
        assert!(
            status.success(),
            "host exit {status:?}; log:\n{}",
            self.log.join("\n")
        );
        let _ = fs::remove_dir_all(&self.root);
        line.split("final state ").nth(1).unwrap().to_string()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A `rustc` that takes `seconds` more, so that something happens during a
/// build.
#[cfg(unix)]
pub fn slow_rustc(tag: &str, seconds: u64) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let shim = std::env::temp_dir().join(format!("ravum-slow-{tag}-{}", std::process::id()));
    fs::write(
        &shim,
        format!("#!/bin/sh\nsleep {seconds}\nexec rustc \"$@\"\n"),
    )
    .unwrap();
    fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).unwrap();
    shim
}
