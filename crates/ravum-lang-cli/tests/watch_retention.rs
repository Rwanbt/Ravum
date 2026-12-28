//! DEC-1227-4: a watch session keeps the last 5 build directories it created
//! and touches no other one.

use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

struct Session(Child, PathBuf);

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = fs::remove_dir_all(&self.1);
    }
}

fn builds(root: &Path) -> BTreeSet<String> {
    fs::read_dir(root.join(".ravum/build"))
        .expect("read .ravum/build")
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect()
}

fn source(root: &Path, version: u32) {
    let text = format!("use std::io;\nfn main() {{\n    io::println(\"v{version}\");\n}}\n");
    fs::write(root.join("src/main.rv"), text).expect("write main.rv");
}

fn cli(root: &Path, args: &[&str]) {
    let status = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(args)
        .arg(root)
        .stdout(Stdio::null())
        .status()
        .expect("run ravum-lang");
    assert!(status.success(), "{args:?} failed");
}

#[test]
fn watch_keeps_its_last_five_build_directories_and_no_one_elses() {
    if Command::new("rustc").arg("--version").output().is_err() {
        eprintln!("SKIP: rustc is not available");
        return;
    }
    let root = std::env::temp_dir().join(format!("ravum-watch-retention-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    cli(&root, &["init"]);

    // Built before the session: the initial watch build finds it.
    source(&root, 0);
    cli(&root, &["build"]);
    let mut foreign = builds(&root);
    foreign.insert("0000000000000000".to_string());
    fs::create_dir_all(root.join(".ravum/build/0000000000000000/out/0-0")).unwrap();

    let child = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(["watch", ".", "--max-rebuilds", "8"])
        .current_dir(&root)
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn watch");
    let mut session = Session(child, root.clone());
    let (sender, lines) = mpsc::channel();
    let stdout = session.0.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let built = || {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if lines.recv_timeout(left).expect("no `build ok`") == "[ravum] build ok" {
                return;
            }
        }
    };
    built();

    let mut own = Vec::new();
    for version in 1..=8 {
        let before = builds(&root);
        source(&root, version);
        built();
        let new: Vec<String> = builds(&root).difference(&before).cloned().collect();
        assert_eq!(new.len(), 1, "one new directory per version: {new:?}");
        own.push(new[0].clone());
        if version == 1 {
            // Another process now uses a directory of the session.
            cli(&root, &["build"]);
            foreign.insert(new[0].clone());
        }
    }
    assert!(session.0.wait().expect("wait").success());

    let mut expected = foreign;
    expected.extend(own.iter().skip(own.len() - 5).cloned());
    assert_eq!(builds(&root), expected);
}
