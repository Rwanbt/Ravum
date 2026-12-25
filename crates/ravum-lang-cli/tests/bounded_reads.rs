//! STD-2.10 / STD-3.7 (DEC-1225-6): a line of standard input past 16 MiB and a
//! file past 256 MiB are an `Err`, with the same text on the three engines. The
//! development engines run in a child process: they read its standard input.
#![cfg(unix)]

use std::io::Write;
use std::process::{Command, Stdio};

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host, StdHost, DEFAULT_STEPS};

const LINE: usize = 16 * 1024 * 1024;
const CHILD: &str = "RAVUM_BOUNDED_ENGINE";
const RESULT: &str = "RAVUM_BOUNDED_RESULT";
const SOURCE: &str = r#"use std::fs;
use std::io;

fn show(text: Result<String, Error>) -> () effects(io, alloc) {
    match text {
        Ok(t) => io::println(t.len().to_string().as_str()),
        Err(e) => io::println(e.message.as_str()),
    }
}

fn main() -> () effects(io, fs, alloc) {
    show(io::read_line());
    show(io::read_line());
    show(fs::read_to_string("/dev/zero"));
}
"#;

#[test]
fn engine_child() {
    let Ok(engine) = std::env::var(CHILD) else {
        return;
    };
    let ir = compile_source(SOURCE).unwrap();
    let mut host = StdHost::new(vec!["bounded".into()]);
    let (_, out) = if engine == "jit" {
        ravum_lang_jit::compile(&ir)
            .unwrap()
            .run_with_host("main", DEFAULT_STEPS, &mut host)
    } else {
        run_with_host(&ir, "main", DEFAULT_STEPS, &mut host)
    };
    std::fs::write(std::env::var(RESULT).unwrap(), out.stdout).unwrap();
}

/// Run `command` with a line at the limit, then one byte past it.
fn fed(mut command: Command) -> (bool, String) {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        for size in [LINE, LINE + 1] {
            let mut line = vec![b'a'; size];
            line.push(b'\n');
            // The reader may stop before the newline of a refused line.
            let _ = input.write_all(&line);
        }
    });
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    (out.status.success(), String::from_utf8(out.stdout).unwrap())
}

#[test]
fn long_lines_and_endless_files_are_errors_on_the_three_engines() {
    let dir = std::env::temp_dir().join(format!("rv-bounded-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"bounded\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), SOURCE).unwrap();
    let expected = "16777216\n\
        cannot read standard input: line longer than 16777216 bytes\n\
        cannot read file `/dev/zero`: file larger than 268435456 bytes\n";

    let mut publication = Command::new(env!("CARGO_BIN_EXE_ravum-lang"));
    publication.arg("run").arg(&dir);
    assert_eq!(
        fed(publication),
        (true, expected.to_string()),
        "publication"
    );
    for engine in ["interpreter", "jit"] {
        let result = dir.join(engine);
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", "engine_child"])
            .env(CHILD, engine)
            .env(RESULT, &result);
        assert!(fed(child).0, "{engine}");
        assert_eq!(
            std::fs::read_to_string(result).unwrap(),
            expected,
            "{engine}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
