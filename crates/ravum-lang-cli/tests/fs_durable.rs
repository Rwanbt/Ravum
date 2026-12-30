//! STD-3.8..3.20: the durable file operations. Same output on the three
//! engines, replay without touching files, and no mixed content when the
//! process is killed while it replaces a file.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host, StdHost, DEFAULT_STEPS};

const OPERATIONS: &str = r#"use std::env;
use std::fs;
use std::io;

fn report(r: Result<(), Error>) {
    match r {
        Ok(_) => io::println("ok"),
        Err(e) => io::println(e.message.as_str()),
    }
}

fn at(name: &str) -> String effects(io, alloc) {
    let args = env::args();
    let mut path = args[1].clone();
    path.push_str(name);
    path
}

fn show(path: &str) effects(io, fs, alloc) {
    match fs::read_to_string(path) {
        Ok(t) => io::println(t.as_str()),
        Err(e) => io::println(e.message.as_str()),
    }
}

fn main() -> () effects(io, fs, alloc) {
    let dir = at("/d");
    report(fs::create_dir(dir.as_str()));
    report(fs::create_dir(dir.as_str()));
    let a = at("/d/a");
    let b = at("/d/b");
    report(fs::write_atomic(a.as_str(), "é😀\n"));
    report(fs::write_atomic(a.as_str(), "new\n"));
    report(fs::append_string(a.as_str(), "more"));
    show(a.as_str());
    report(fs::rename(a.as_str(), b.as_str()));
    show(b.as_str());
    report(fs::rename(a.as_str(), b.as_str()));
    report(fs::write_atomic(dir.as_str(), "x"));
    report(fs::append_string(dir.as_str(), "x"));
    let slash = at("/d/c/");
    report(fs::write_atomic(slash.as_str(), "x"));
    let deep = at("/none/x");
    report(fs::write_atomic(deep.as_str(), "x"));
    report(fs::remove_file(dir.as_str()));
    report(fs::remove_file(b.as_str()));
    report(fs::remove_file(b.as_str()));
    let kept = at("/d/kept");
    report(fs::write_atomic(kept.as_str(), "kept"));
}
"#;

fn package(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rv-durable-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("ravum.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n"),
    )
    .unwrap();
    fs::write(dir.join("src/main.rv"), source).unwrap();
    dir
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn run(pkg: &Path, flags: &[&str], work: &Path) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(pkg)
        .args(flags)
        .arg("--")
        .arg(work)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .replace(work.to_str().unwrap(), "<WORK>")
}

#[test]
fn three_engines_agree_and_leave_no_temporary_file() {
    let pkg = package("ops", OPERATIONS);
    let works: Vec<PathBuf> = ["rustc", "ir", "jit"].map(|n| pkg.join(n)).into();
    for work in &works {
        fs::create_dir_all(work).unwrap();
    }
    let reference = run(&pkg, &[], &works[0]);
    assert!(
        reference.starts_with("ok\ncannot create directory `<WORK>/d`: "),
        "{reference}"
    );
    assert!(
        reference.contains("new\nmore\nok\nnew\nmore\n"),
        "{reference}"
    );
    assert!(
        reference.contains("path ends with a separator"),
        "{reference}"
    );
    assert!(reference.contains("not a regular file"), "{reference}");

    let ir = compile_source(OPERATIONS).unwrap();
    let host = |work: &Path| StdHost::new(vec!["p".into(), work.to_str().unwrap().into()]);
    let (r, out) = run_with_host(&ir, "main", DEFAULT_STEPS, &mut host(&works[1]));
    assert_eq!(r.render(), "value () ()", "{}", out.stderr);
    assert_eq!(
        out.stdout.replace(works[1].to_str().unwrap(), "<WORK>"),
        reference,
        "interpreter"
    );
    let (r, out) = ravum_lang_jit::compile(&ir).unwrap().run_with_host(
        "main",
        ravum_lang_jit::DEFAULT_FUEL,
        &mut host(&works[2]),
    );
    assert_eq!(r.render(), "value () ()", "{}", out.stderr);
    assert_eq!(
        out.stdout.replace(works[2].to_str().unwrap(), "<WORK>"),
        reference,
        "JIT"
    );
    for work in &works {
        assert_eq!(entries(&work.join("d")), ["kept"]);
    }
    let _ = fs::remove_dir_all(&pkg);
}

#[test]
fn replay_returns_the_recorded_results_without_touching_files() {
    let pkg = package("replay", OPERATIONS);
    let work = pkg.join("work");
    fs::create_dir_all(&work).unwrap();
    let journal = pkg.join("journal");
    let journal = journal.to_str().unwrap();
    let recorded = run(&pkg, &["--profile", "det", "--record", journal], &work);
    fs::remove_dir_all(work.join("d")).unwrap();
    let replayed = run(&pkg, &["--profile", "det", "--replay", journal], &work);
    assert_eq!(recorded, replayed);
    assert!(!work.join("d").exists());
    let _ = fs::remove_dir_all(&pkg);
}

/// Replaces `args[1]` forever with 2^20 `a`, then 2^20 `b`.
const REPLACE_FOREVER: &str = r#"use std::env;
use std::fs;
use std::string;

fn filled(c: &str) -> String effects(alloc) {
    let mut s = string::from(c);
    let mut i = 0;
    while i < 20 {
        let copy = s.clone();
        s.push_str(copy.as_str());
        i = i + 1;
    }
    s
}

fn main() -> Result<(), Error> effects(io, fs, alloc, panic) {
    let args = env::args();
    let a = filled("a");
    let b = filled("b");
    let running: bool = true;
    while running {
        fs::write_atomic(args[1].as_str(), a.as_str())?;
        fs::write_atomic(args[1].as_str(), b.as_str())?;
    }
    Ok(())
}
"#;

fn built(pkg: &Path) -> PathBuf {
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("build")
        .arg(pkg)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix("built: "))
        .unwrap_or_else(|| panic!("no binary line in {text}"));
    PathBuf::from(line.trim())
}

#[test]
fn a_killed_process_leaves_the_old_or_the_new_content_never_a_mix() {
    const LEN: usize = 1 << 20;
    let pkg = package("kill", REPLACE_FOREVER);
    let program = built(&pkg);
    let work = pkg.join("work");
    fs::create_dir_all(&work).unwrap();
    let file = work.join("data");
    let mut seen = [0usize; 2];
    for round in 0..40u64 {
        let _ = fs::remove_file(&file);
        let mut child = Command::new(&program)
            .arg(&file)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let started = Instant::now();
        while !file.exists() {
            assert!(started.elapsed() < Duration::from_secs(60), "no write");
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_micros(round * 737));
        child.kill().unwrap();
        child.wait().unwrap();
        let data = fs::read(&file).unwrap();
        assert_eq!(data.len(), LEN, "round {round}: partial content");
        assert!(
            data.iter().all(|&x| x == data[0]),
            "round {round}: mixed content"
        );
        seen[usize::from(data[0] == b'b')] += 1;
    }
    assert!(seen[0] > 0 && seen[1] > 0, "one content only: {seen:?}");
    let _ = fs::remove_dir_all(&pkg);
}

#[cfg(unix)]
#[test]
fn links_are_kept_and_a_failed_write_changes_nothing() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    const WRITE: &str = r#"use std::env;
use std::fs;
use std::io;

fn main() -> () effects(io, fs, alloc) {
    let args = env::args();
    match fs::write_atomic(args[1].as_str(), args[2].as_str()) {
        Ok(_) => io::println("ok"),
        Err(e) => io::println(e.message.as_str()),
    }
}
"#;
    let pkg = package("unix", WRITE);
    let program = built(&pkg);
    let work = pkg.join("work");
    fs::create_dir_all(&work).unwrap();
    let real = work.join("real");
    let link = work.join("link");
    fs::write(&real, "old").unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
    symlink("real", &link).unwrap();
    let write = |path: &Path, text: &str| {
        let out = Command::new(&program).arg(path).arg(text).output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let mode = || fs::metadata(&real).unwrap().permissions().mode() & 0o7777;

    assert_eq!(write(&link, "new"), "ok\n");
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(fs::read_to_string(&real).unwrap(), "new");
    assert_eq!(mode(), 0o600);

    let dangling = work.join("dangling");
    symlink("nowhere", &dangling).unwrap();
    assert!(write(&dangling, "x").starts_with("cannot write file"));
    assert!(!work.join("nowhere").exists());

    // The write itself fails: the file size limit of the shell is one block.
    let out = Command::new("sh")
        .args(["-c", "trap '' XFSZ; ulimit -f 1; exec \"$0\" \"$1\" \"$2\""])
        .arg(&program)
        .arg(&real)
        .arg("z".repeat(64 * 1024))
        .output()
        .unwrap();
    let message = String::from_utf8(out.stdout).unwrap();
    assert!(message.starts_with("cannot write file"), "{message}");
    assert_eq!(fs::read_to_string(&real).unwrap(), "new");

    fs::set_permissions(&real, fs::Permissions::from_mode(0o400)).unwrap();
    assert!(write(&real, "x").contains("read-only"));
    assert_eq!(fs::read_to_string(&real).unwrap(), "new");
    assert_eq!(entries(&work), ["dangling", "link", "real"]);
    let _ = fs::remove_dir_all(&pkg);
}

/// STD-3.12: a replaced file never gets more access than it had.
#[cfg(unix)]
#[test]
fn a_replaced_file_never_gets_more_access() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let ir = compile_source(
        r#"use std::env;
use std::fs;
fn main() -> () effects(io, fs, alloc, panic) {
    let args = env::args();
    assert(fs::write_atomic(args[1].as_str(), "new").is_ok());
}
"#,
    )
    .unwrap();
    let work = package("access", "");
    let file = work.join("f");
    let replace = || {
        let mut host = StdHost::new(vec!["p".into(), file.to_str().unwrap().into()]);
        let (r, out) = run_with_host(&ir, "main", DEFAULT_STEPS, &mut host);
        assert_eq!(r.render(), "value () ()", "{}", out.stderr);
        fs::metadata(&file).unwrap()
    };
    let start = |mode: u32| {
        let _ = fs::remove_file(&file);
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
    };
    for (before, after) in [
        (0o6755, 0o755),
        (0o644, 0o644),
        (0o640, 0o600),
        (0o660, 0o600),
        (0o664, 0o644),
    ] {
        start(before);
        assert_eq!(replace().mode() & 0o7777, after, "from {before:o}");
    }

    let command = |program: &str, args: &[&str]| {
        let out = Command::new(program).args(args).arg(&file).output();
        out.ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    // Another group of this user, if there is one, is kept.
    start(0o640);
    let own = fs::metadata(&file).unwrap().gid();
    let groups = Command::new("id").arg("-G").output().unwrap();
    let other = String::from_utf8(groups.stdout)
        .unwrap()
        .split_whitespace()
        .map(|g| g.parse::<u32>().unwrap())
        .find(|&g| g != own);
    match other.filter(|g| command("chgrp", &[&g.to_string()]).is_some()) {
        Some(group) => assert_eq!(replace().gid(), group),
        None => eprintln!("SKIP: no second group"),
    }

    // The mask of an ACL reads as group rights: the group must not get them
    // when others do not have them.
    start(0o600);
    if command("setfacl", &["-m", "u:nobody:rw"]).is_some() {
        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o070, 0o060);
        assert_eq!(replace().mode() & 0o7777, 0o600);
    } else {
        eprintln!("SKIP: setfacl unavailable");
    }
    let _ = fs::remove_dir_all(&work);
}

#[cfg(unix)]
#[test]
fn a_lost_group_leaves_others_no_more_than_the_group_had() {
    use ravum_lang_codegen::durable_fs::rv_kept_mode;
    assert_eq!(rv_kept_mode(0o604, false), 0o600);
    assert_eq!(rv_kept_mode(0o640, false), 0o600);
    assert_eq!(rv_kept_mode(0o644, false), 0o644);
    assert_eq!(rv_kept_mode(0o604, true), 0o604);
}
