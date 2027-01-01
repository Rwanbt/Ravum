//! Channels of other elements than `i64`, and tuples of channel ends given to a
//! thread: publication, interpreter and JIT print the same bytes for a seed.

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host_seeded, RunOutcome, StdHost, DEFAULT_STEPS};

/// (exit status, stdout, stderr) of `run --profile det --seed <seed>`.
fn publication(tag: &str, source: &str, seed: u64) -> (i32, String, String) {
    let dir = std::env::temp_dir().join(format!("rv-chan-{tag}-{seed}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"chan\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(["run", "--profile", "det", "--seed", &seed.to_string()])
        .arg(&dir)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Both in-process engines, which must agree.
fn engines(source: &str, seed: u64) -> (RunOutcome, String) {
    let ir = compile_source(source).unwrap();
    let host = || StdHost::new(vec!["chan".into()]);
    let (r, out) = run_with_host_seeded(&ir, "main", DEFAULT_STEPS, &mut host(), seed);
    let jit = ravum_lang_jit::compile(&ir).unwrap();
    let (rj, outj) = jit.run_with_host_seeded("main", DEFAULT_STEPS, &mut host(), seed);
    assert_eq!(rj.render(), r.render(), "jit, seed {seed}");
    assert_eq!(outj.stdout, out.stdout, "jit, seed {seed}");
    (r, out.stdout)
}

fn same_as_publication(tag: &str, source: &str, seeds: u64) -> String {
    let mut first = String::new();
    for seed in 0..seeds {
        let (code, stdout, stderr) = publication(tag, source, seed);
        assert_eq!(code, 0, "{stderr}");
        let (r, text) = engines(source, seed);
        assert!(matches!(r, RunOutcome::Value(_)), "{tag}: {}", r.render());
        assert_eq!(text, stdout, "{tag}, seed {seed}");
        if seed == 0 {
            first = text;
        }
    }
    first
}

/// A thread sends two values, then drops its sender: `main` must see the
/// channel closed.
fn round_trip(ty: &str, a: &str, b: &str) -> String {
    let show = if ty == "String" {
        "io::println(v.as_str())"
    } else {
        "io::println(v.to_string().as_str())"
    };
    format!(
        "use std::io;\nuse std::sync;\nuse std::thread;\n\
         fn work(out: Sender<{ty}>) -> () effects(thread, alloc) {{\n    \
         let a: bool = sync::send(&out, {a});\n    let b: bool = sync::send(&out, {b});\n    \
         drop(a);\n    drop(b);\n}}\n\
         fn main() -> () effects(io, thread, alloc) {{\n    \
         let c: Channel<{ty}> = sync::channel();\n    let tx: Sender<{ty}> = sync::sender(&c);\n    \
         let rx: Receiver<{ty}> = sync::receiver(c);\n    \
         let t: JoinHandle<()> = thread::spawn(work, tx);\n    let mut open: bool = true;\n    \
         while open {{\n        match sync::recv(&rx) {{\n            Some(v) => {{ {show}; }}\n            \
         None => {{ open = false; }}\n        }}\n    }}\n    thread::join(t);\n}}\n"
    )
}

#[test]
fn every_one_word_element_crosses_a_channel() {
    for (ty, a, b) in [
        ("i8", "-7", "127"),
        ("u8", "250", "0"),
        ("i16", "-300", "300"),
        ("u16", "65535", "1"),
        ("i32", "-2000000000", "5"),
        ("u32", "4000000000", "2"),
        ("u64", "18000000000000000000", "3"),
        ("usize", "12", "13"),
        ("isize", "-12", "13"),
        ("f32", "1.5", "-0.25"),
        ("f64", "-0.1", "100000000000000000000.0"),
        ("bool", "true", "false"),
        ("char", "'é'", "'z'"),
        ("String", "String::from(\"é one\")", "String::from(\"\")"),
    ] {
        same_as_publication(ty, &round_trip(ty, a, b), 1);
    }
}

#[test]
fn an_arena_handle_travels_in_a_message() {
    let source = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../conformance/cases/run/arena-handle-in-message/src/main.rv"
    ))
    .unwrap();
    assert_eq!(same_as_publication("arena", &source, 4), "true\nfalse\ny\n");
}

/// Each worker owns the ends of its tuple: the channels close only if the
/// three engines drop them at the same places.
const TUPLES: &str = r#"use std::io;
use std::sync;
use std::thread;

fn matched(job: (Sender<String>, i64)) -> () effects(io, thread, alloc) {
    match job {
        (tx, id) => {
            let sent: bool = sync::send(&tx, id.to_string());
            io::println(sent.to_string().as_str());
        }
    }
    io::println("matched ends");
}

fn kept(job: (Sender<String>, i64, Sender<i64>)) -> () effects(io, thread, alloc) {
    let sent: bool = sync::send(&job.0, String::from("kept"));
    let other: bool = sync::send(&job.2, job.1);
    io::println(sent.to_string().as_str());
    io::println(other.to_string().as_str());
}

fn pipe(ends: (Receiver<i64>, Sender<i64>)) -> () effects(thread, alloc) {
    match ends {
        (input, output) => {
            let mut open: bool = true;
            while open {
                match sync::recv(&input) {
                    Some(v) => { let sent: bool = sync::send(&output, v * 10); drop(sent); }
                    None => { open = false; }
                }
            }
            drop(open);
        }
    }
}

fn main() -> () effects(io, thread, alloc) {
    let words: Channel<String> = sync::channel();
    let numbers: Channel<i64> = sync::channel();
    let out: Channel<i64> = sync::channel();
    let a: JoinHandle<()> = thread::spawn(matched, (sync::sender(&words), 1));
    let both: (Sender<String>, i64, Sender<i64>) =
        (sync::sender(&words), 2, sync::sender(&numbers));
    let b: JoinHandle<()> = thread::spawn(kept, both);
    let tx: Sender<i64> = sync::sender(&out);
    let p: JoinHandle<()> = thread::spawn(pipe, (sync::receiver(numbers), tx));
    let words_in: Receiver<String> = sync::receiver(words);
    let out_in: Receiver<i64> = sync::receiver(out);
    let mut open: bool = true;
    while open {
        match sync::recv(&words_in) {
            Some(s) => io::println(s.as_str()),
            None => { open = false; }
        }
    }
    let mut more: bool = true;
    while more {
        match sync::recv(&out_in) {
            Some(n) => io::println(n.to_string().as_str()),
            None => { more = false; }
        }
    }
    thread::join(a);
    thread::join(b);
    thread::join(p);
    io::println("done");
}
"#;

#[test]
fn tuples_of_channel_ends_move_to_threads_like_the_publication() {
    let text = same_as_publication("tuples", TUPLES, 8);
    assert!(text.ends_with("20\ndone\n"), "{text}");
}

fn refused(source: &str) -> String {
    match compile_source(source) {
        Err(ravum_lang_ir::CompileError::Lower(e)) => e.to_string(),
        other => panic!("accepted or rejected otherwise: {other:?}"),
    }
}

#[test]
fn elements_that_are_not_one_owned_word_are_refused_by_name() {
    for ty in [
        "(i64, i64)",
        "Vec<i64>",
        "i128",
        "u128",
        "Sender<i64>",
        "Option<i64>",
    ] {
        let source = format!(
            "use std::sync;\nfn main() -> () effects(thread, alloc) {{\n    \
             let c: Channel<{ty}> = sync::channel();\n    drop(c);\n}}\n"
        );
        let e = refused(&source);
        assert!(e.contains("a channel carries"), "{ty}: {e}");
    }
}

#[test]
fn tuples_that_would_lose_an_owner_are_refused_by_name() {
    let program = |body: &str| {
        format!(
            "use std::sync;\nuse std::thread;\n{body}\n\
             fn main() -> () effects(thread, alloc) {{\n    let c: Channel<i64> = sync::channel();\n    \
             let t: JoinHandle<()> = thread::spawn(w, (sync::sender(&c), 1));\n    drop(t);\n}}\n"
        )
    };
    let e = refused(&program(
        "fn w(p: (Sender<i64>, i64)) -> () effects(thread) {\n    \
         match p { (_, n) => drop(n) }\n}",
    ));
    assert!(e.contains("bind every channel end"), "{e}");
    let e = refused(&program(
        "fn w(p: (Sender<i64>, i64)) -> () effects(thread) {\n    drop(p.0);\n}",
    ));
    assert!(e.contains("moved out of a tuple"), "{e}");
    let e = refused(
        "use std::sync;\nfn main() -> () effects(thread, alloc) {\n    \
         let c: Channel<i64> = sync::channel();\n    let mut a: Sender<i64> = sync::sender(&c);\n    \
         let b: Sender<i64> = sync::sender(&c);\n    a = b;\n    drop(a);\n}\n",
    );
    assert!(e.contains("assignment of a host handle"), "{e}");
}
