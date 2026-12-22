//! RFC-IR-DET-SCHEDULER, lot 1 (DEC-1221): threads in the IR. For a seed, the
//! interpreter orders the threads exactly like the publication under
//! `run --profile det --seed <seed>` (IRS-3): same bytes, same exit status.

use std::process::Command;

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_host_seeded, RunOutcome, StdHost, DEFAULT_STEPS};

/// Three threads and `main` print between synchronisation points: the text
/// depends on the order the scheduler chooses.
const ORDER: &str = r#"use std::io;
use std::sync;
use std::thread;

fn work(out: Sender<i64>) -> i64 effects(io, thread, alloc) {
    let mut sent: i64 = 0;
    for i in 0..4 {
        io::println("tick");
        if sync::send(&out, i as i64) { sent = sent + 1; }
        io::println(sent.to_string().as_str());
    }
    return sent;
}

fn name(text: String) -> String effects(io, alloc) {
    io::println(text.as_str());
    let mut reply: String = String::from("hello ");
    reply.push_str(text.as_str());
    return reply;
}

fn nested(n: i64) -> i64 effects(io, thread, alloc) {
    if n == 0 { return 1; }
    let child: JoinHandle<i64> = thread::spawn(nested, n - 1);
    io::println(n.to_string().as_str());
    return thread::join(child) + n;
}

fn main() -> () effects(io, thread, alloc) {
    let c: Channel<i64> = sync::channel();
    let tx: Sender<i64> = sync::sender(&c);
    let rx: Receiver<i64> = sync::receiver(c);
    let a: JoinHandle<i64> = thread::spawn(work, sync::clone_sender(&tx));
    let b: JoinHandle<i64> = thread::spawn(work, tx);
    let t: JoinHandle<String> = thread::spawn(name, String::from("thread"));
    let n: JoinHandle<i64> = thread::spawn(nested, 3);
    let mut open: bool = true;
    while open {
        match sync::recv(&rx) {
            Some(v) => {
                io::println("got");
                io::println(v.to_string().as_str());
            }
            None => { open = false; }
        }
    }
    io::println(thread::join(t).as_str());
    io::println(thread::join(n).to_string().as_str());
    drop(a);
    io::println(thread::join(b).to_string().as_str());
}
"#;

fn corpus(name: &str) -> String {
    let p = format!(
        "{}/../../conformance/cases/run/{name}/src/main.rv",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(p).unwrap()
}

/// (exit status, stdout, stderr) of the publication, for each seed.
fn publication(tag: &str, source: &str, seeds: u64) -> Vec<(i32, String, String)> {
    let dir = std::env::temp_dir().join(format!("rv-threads-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"threads\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), source).unwrap();
    let runs = (0..seeds)
        .map(|seed| {
            let out = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
                .args(["run", "--profile", "det", "--seed", &seed.to_string()])
                .arg(&dir)
                .output()
                .unwrap();
            (
                out.status.code().unwrap_or(-1),
                String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n"),
                String::from_utf8_lossy(&out.stderr).into_owned(),
            )
        })
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    runs
}

/// Both in-process engines, which must agree before anything is compared
/// with the publication.
fn engines(source: &str, seed: u64, budget: u64) -> (RunOutcome, String) {
    let ir = compile_source(source).unwrap();
    let host = || StdHost::new(vec!["threads".into()]);
    let (r, out) = run_with_host_seeded(&ir, "main", budget, &mut host(), seed);
    let jit = ravum_lang_jit::compile(&ir).unwrap();
    let (rj, outj) = jit.run_with_host_seeded("main", budget, &mut host(), seed);
    assert_eq!(rj.render(), r.render(), "jit, seed {seed}");
    assert_eq!(outj.stdout, out.stdout, "jit, seed {seed}");
    (r, out.stdout)
}

fn interpreter(source: &str, seed: u64) -> (RunOutcome, String) {
    engines(source, seed, DEFAULT_STEPS)
}

#[test]
fn every_scalar_crosses_threads_and_the_fuel_is_shared() {
    for (ty, value) in [
        ("i8", "-7"),
        ("u8", "250"),
        ("i16", "-300"),
        ("u32", "4000000000"),
        ("i64", "-5000000000"),
        ("u64", "18000000000000000000"),
        ("f32", "1.5"),
        ("f64", "-0.1"),
        ("bool", "true"),
        ("i128", "-170000000000000000000000000000000000000"),
        ("u128", "340000000000000000000000000000000000000"),
    ] {
        let source = format!(
            "use std::io;\nuse std::thread;\nfn same(x: {ty}) -> {ty} {{ return x; }}\n\
             fn main() -> () effects(io, thread, alloc) {{\n    let v: {ty} = {value};\n    \
             let h: JoinHandle<{ty}> = thread::spawn(same, v);\n    \
             io::println(thread::join(h).to_string().as_str());\n}}\n"
        );
        let (r, text) = interpreter(&source, 0);
        assert!(matches!(r, RunOutcome::Value(_)), "{ty}: {}", r.render());
        assert_eq!(text, format!("{value}\n"), "{ty}");
    }
    let endless = "use std::thread;\nfn spin(n: i64) -> i64 {\n    let mut x: i64 = n;\n    \
                   while x < 2 { x = 1; }\n    return x;\n}\nfn main() -> () effects(thread, alloc) {\n    \
                   let h: JoinHandle<i64> = thread::spawn(spin, 1);\n    drop(h);\n}\n";
    let (r, _) = engines(endless, 0, 100_000);
    assert_eq!(r, RunOutcome::Diverge);
}

#[test]
fn the_hot_engine_runs_threads_like_the_interpreter() {
    let source = corpus("thread-spawn-join");
    let ir = compile_source(&source).unwrap();
    let (engine, mut rt) = ravum_lang_jit::hot::HotEngine::start(&ir, "main").unwrap();
    let mut host = StdHost::new(vec!["threads".into()]);
    let (r, out) = rt.run_nullary_with_host(engine.messages(), engine.host_ops(), &mut host);
    let (expected, text) = interpreter(&source, 0);
    assert_eq!(r.render(), expected.render());
    assert_eq!(out.stdout, text);
}

#[test]
fn every_seed_orders_the_threads_like_the_publication() {
    let runs = publication("order", ORDER, 12);
    let mut texts = std::collections::BTreeSet::new();
    for (seed, (code, stdout, stderr)) in runs.iter().enumerate() {
        assert_eq!(*code, 0, "{stderr}");
        let (r, text) = interpreter(ORDER, seed as u64);
        assert!(
            matches!(r, RunOutcome::Value(_)),
            "seed {seed}: {}",
            r.render()
        );
        assert_eq!(&text, stdout, "seed {seed}");
        texts.insert(text);
    }
    // Otherwise the comparison would not see the scheduler at all.
    assert!(texts.len() > 6, "only {} distinct orders", texts.len());
}

#[test]
fn the_corpus_threads_match_the_publication() {
    for name in [
        "thread-spawn-join",
        "thread-unjoined-handle-waits",
        "thread-channel-sum",
        "thread-four-producers",
    ] {
        let source = corpus(name);
        for (seed, (code, stdout, stderr)) in publication(name, &source, 3).iter().enumerate() {
            assert_eq!(*code, 0, "{name}: {stderr}");
            let (r, text) = interpreter(&source, seed as u64);
            assert!(matches!(r, RunOutcome::Value(_)), "{name}: {}", r.render());
            assert_eq!(&text, stdout, "{name}, seed {seed}");
        }
    }
}

#[test]
fn a_panic_in_any_thread_ends_the_program() {
    let source = corpus("thread-panic-ends-process");
    let (code, stdout, stderr) = publication("panic", &source, 1).remove(0);
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert!(stderr.contains("panic: worker failed"), "{stderr}");
    let (r, text) = interpreter(&source, 0);
    assert_eq!(
        (r.render(), text),
        ("panic: worker failed".into(), String::new())
    );
}

#[test]
fn a_deadlock_between_threads_is_a_fault_with_its_seed_for_every_seed() {
    // The worker and `main` each wait for the other's message.
    let source = r#"use std::io;
use std::sync;
use std::thread;
fn wait(rx: Receiver<i64>) -> () effects(thread) {
    match sync::recv(&rx) { Some(v) => drop(v), None => {} }
}
fn main() -> () effects(io, thread, alloc) {
    let c: Channel<i64> = sync::channel();
    let tx: Sender<i64> = sync::sender(&c);
    let h: JoinHandle<()> = thread::spawn(wait, sync::receiver(c));
    io::println("before");
    thread::join(h);
    drop(tx);
}
"#;
    let runs = publication("deadlock", source, 4);
    for (seed, (code, stdout, stderr)) in runs.iter().enumerate() {
        assert_eq!(*code, 1);
        assert!(
            stderr.contains(&format!("deadlock (det, seed={seed})")),
            "{stderr}"
        );
        let (r, text) = interpreter(source, seed as u64);
        assert_eq!(&text, stdout);
        assert_eq!(
            r.render(),
            format!("fault: deadlock (seed={seed}): `thread::join` would wait forever: every thread waits")
        );
    }
}

#[test]
fn the_thread_limit_and_the_uncovered_shapes_are_refused_by_name() {
    let many = |n: u32| {
        format!(
            "use std::thread;\nfn w(n: i64) -> i64 {{ return n; }}\n\
             fn make(n: i64) -> i64 effects(thread, alloc) {{\n    if n == 0 {{ return 0; }}\n    \
             let h: JoinHandle<i64> = thread::spawn(w, 1);\n    let rest: i64 = make(n - 1);\n    \
             return thread::join(h) + rest;\n}}\n\
             fn main() -> () effects(thread, alloc) {{\n    drop(make({n}));\n}}\n"
        )
    };
    let (r, _) = interpreter(&many(255), 0);
    assert!(matches!(r, RunOutcome::Value(_)), "{}", r.render());
    let (r, _) = interpreter(&many(256), 0);
    assert_eq!(
        r.render(),
        "fault: more than 255 threads whose handle is not consumed"
    );

    // All of them alive at once, each waiting for the next.
    let chain = "use std::thread;\nfn make(n: i64) -> i64 effects(thread, alloc) {\n    if n == 0 { return 0; }\n    let h: JoinHandle<i64> = thread::spawn(make, n - 1);\n    return thread::join(h) + 1;\n}\nfn main() -> () effects(thread, alloc) {\n    drop(make(255));\n}\n";
    let (r, _) = interpreter(chain, 0);
    assert!(matches!(r, RunOutcome::Value(_)), "{}", r.render());

    let refused = |source: &str| match compile_source(source) {
        Err(ravum_lang_ir::CompileError::Lower(e)) => e.to_string(),
        other => panic!("accepted or rejected otherwise: {other:?}"),
    };
    let e = refused("use std::thread;\nfn w(p: (i64, i64)) -> i64 { return 1; }\nfn main() -> () effects(thread, alloc) {\n    let h: JoinHandle<i64> = thread::spawn(w, (1, 2));\n    drop(h);\n}\n");
    assert!(e.contains("aggregate argument"), "{e}");
    let e = refused("use std::thread;\nfn w(n: i64) -> (i64, i64) { return (n, n); }\nfn main() -> () effects(thread, alloc) {\n    let h: JoinHandle<(i64, i64)> = thread::spawn(w, 1);\n    drop(h);\n}\n");
    assert!(e.contains("only scalar and heap results"), "{e}");
    let e = refused(&corpus("http-loopback-server"));
    assert!(e.contains("IRS-7"), "{e}");
}

/// IRS-1: a host that does not run a scheduler is refused before the first
/// instruction, by both engines; a module cannot hide its threads either.
#[test]
fn a_host_without_a_scheduler_is_refused_before_running() {
    use ravum_lang_ir::interp::{Host, HostVal};
    use ravum_lang_ir::ir::{std_host_table, HostTable};
    struct NoScheduler(HostTable);
    impl Host for NoScheduler {
        fn table(&self) -> &HostTable {
            &self.0
        }
        fn call(&mut self, _: u32, _: Vec<HostVal>) -> Result<HostVal, String> {
            panic!("called before the refusal")
        }
    }
    let mut ir = compile_source(&corpus("thread-spawn-join")).unwrap();
    let mut table = std_host_table();
    table.scheduler = false;
    let mut host = NoScheduler(table);
    let (r, out) = run_with_host_seeded(&ir, "main", DEFAULT_STEPS, &mut host, 0);
    assert!(r.render().contains("host table mismatch"), "{}", r.render());
    assert_eq!(out.stdout, "");
    let jit = ravum_lang_jit::compile(&ir).unwrap();
    let (r, out) = jit.run_with_host_seeded("main", DEFAULT_STEPS, &mut host, 0);
    assert!(r.render().contains("host table mismatch"), "{}", r.render());
    assert_eq!(out.stdout, "");

    ir.host.as_mut().unwrap().scheduler = false;
    let e = ir.validate().unwrap_err();
    assert!(e.contains("without a scheduler"), "{e}");
}
