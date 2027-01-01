//! IRS-6 — hot swap of modules that start threads or tasks: a version is
//! adopted only between runs of the entry, when no fiber holds a stack.

use std::sync::mpsc::{channel, Receiver, Sender};

use ravum_lang_ir::compile_source;
use ravum_lang_ir::handles::IoCall;
use ravum_lang_ir::interp::{Host, HostVal, RunOutcome, StdHost};
use ravum_lang_ir::ir::HostTable;
use ravum_lang_jit::hot::{HotEngine, Refusal, RtRunner};

/// Two producer threads; `main` prints the sum of what they send.
const PRODUCERS: &str = r#"use std::io;
use std::sync;
use std::thread;

fn produce(out: Sender<i64>) -> () effects(thread) {
    for i in 0..5 {
        let sent: bool = sync::send(&out, (i as i64) * 10);
        drop(sent);
    }
}

fn main() -> () effects(io, thread, alloc) {
    let c: Channel<i64> = sync::channel();
    let tx: Sender<i64> = sync::sender(&c);
    let tx2: Sender<i64> = sync::clone_sender(&tx);
    let rx: Receiver<i64> = sync::receiver(c);
    let p: JoinHandle<()> = thread::spawn(produce, tx);
    let q: JoinHandle<()> = thread::spawn(produce, tx2);
    let mut sum: i64 = 0;
    let mut done: bool = false;
    while !done {
        match sync::recv(&rx) {
            Some(v) => { sum = sum + v; }
            None => { done = true; }
        }
    }
    drop(p);
    drop(q);
    io::println(sum.to_string().as_str());
}
"#;

fn module(source: &str) -> ravum_lang_ir::Module {
    compile_source(source).unwrap()
}

fn host() -> StdHost {
    StdHost::new(vec!["threads".into()])
}

fn run(
    engine: &HotEngine,
    rt: &mut RtRunner,
    host: &mut (dyn Host + Send),
) -> (RunOutcome, String) {
    let (r, out) = rt.run_nullary_with_host(engine.messages(), engine.host_ops(), host);
    (r, out.stdout)
}

fn printed(engine: &HotEngine, rt: &mut RtRunner) -> String {
    let (r, text) = run(engine, rt, &mut host());
    assert!(matches!(r, RunOutcome::Value(_)), "{}", r.render());
    text
}

/// Stops the run at its first `send`, from inside a producer thread, until
/// the editor side is done.
struct Pausing {
    inner: StdHost,
    pause: Option<(Sender<()>, Receiver<()>)>,
}

impl Pausing {
    fn at(&mut self, op: u32) {
        if self.inner.table().ops[op as usize].name != "std::sync::send" {
            return;
        }
        if let Some((suspended, resume)) = self.pause.take() {
            suspended.send(()).unwrap();
            resume.recv().unwrap();
        }
    }
}

impl Host for Pausing {
    fn retained_words(&self, root: &mut dyn FnMut(u64)) {
        self.inner.retained_words(root);
    }
    fn poll_call(
        &mut self,
        op: u32,
        args: &[HostVal],
        io: &mut IoCall,
    ) -> std::task::Poll<Result<HostVal, String>> {
        self.at(op);
        self.inner.poll_call(op, args, io)
    }
    fn table(&self) -> &HostTable {
        self.inner.table()
    }
    fn call(&mut self, op: u32, args: Vec<HostVal>) -> Result<HostVal, String> {
        self.at(op);
        self.inner.call(op, args)
    }
    fn take_fault(&mut self) -> Option<String> {
        self.inner.take_fault()
    }
    fn take_wait(&mut self) -> bool {
        self.inner.take_wait()
    }
}

#[test]
fn a_threaded_module_is_swapped_between_runs() {
    let (mut engine, mut rt) = HotEngine::start(&module(PRODUCERS), "main").unwrap();
    assert_eq!(printed(&engine, &mut rt), "200\n");

    let report = engine
        .update(&module(&PRODUCERS.replace("* 10", "* 100")))
        .unwrap();
    assert_eq!(report.recompiled, ["produce"]);
    assert!(rt.poll());
    assert_eq!(printed(&engine, &mut rt), "2000\n");
}

#[test]
fn a_version_published_while_threads_are_suspended_waits_for_the_run_to_end() {
    let (mut engine, mut rt) = HotEngine::start(&module(PRODUCERS), "main").unwrap();
    let (suspended, is_suspended) = channel();
    let (resume, resumed) = channel();
    let mut pausing = Pausing {
        inner: host(),
        pause: Some((suspended, resumed)),
    };
    let messages = engine.messages().to_vec();
    let table = engine.host_ops().cloned();
    let running = std::thread::spawn(move || {
        let (r, out) = rt.run_nullary_with_host(&messages, table.as_ref(), &mut pausing);
        assert!(matches!(r, RunOutcome::Value(_)), "{}", r.render());
        (rt, out.stdout)
    });
    is_suspended.recv().unwrap();
    // Two versions while the fibers hold stacks in generation 1: the second
    // replaces the first in the mailbox, and neither frees running code.
    for factor in ["* 100", "* 1000"] {
        engine
            .update(&module(&PRODUCERS.replace("* 10", factor)))
            .unwrap();
        engine.collect();
        assert_eq!(
            engine
                .mailbox()
                .active_generation
                .load(std::sync::atomic::Ordering::SeqCst),
            1
        );
    }
    resume.send(()).unwrap();
    let (mut rt, text) = running.join().unwrap();
    // Even the thread not yet started at publication ran the old code.
    assert_eq!(text, "200\n");
    assert_eq!(rt.generation(), 1);
    assert!(rt.poll());
    assert_eq!(rt.generation(), 3);
    assert_eq!(printed(&engine, &mut rt), "20000\n");
}

#[test]
fn a_renamed_spawn_target_is_not_left_behind() {
    let source = |name: &str, value: i64| {
        format!(
            "use std::io;\nuse std::thread;\nfn {name}(x: i64) -> i64 {{ return x + {value}; }}\n\
             fn main() -> () effects(io, thread, alloc) {{\n    \
             let h: JoinHandle<i64> = thread::spawn({name}, 0);\n    \
             io::println(thread::join(h).to_string().as_str());\n}}\n"
        )
    };
    let (mut engine, mut rt) = HotEngine::start(&module(&source("one", 1)), "main").unwrap();
    assert_eq!(printed(&engine, &mut rt), "1\n");
    engine.update(&module(&source("two", 2))).unwrap();
    assert!(rt.poll());
    assert_eq!(printed(&engine, &mut rt), "2\n");
}

#[test]
fn threads_and_tasks_come_and_go_across_versions() {
    let plain = "fn check() -> i64 effects() { return 1; }\n";
    let tasks = "use std::task;\nasync fn w() -> i64 effects(async) { task::yield_now().await; return 2; }\n\
                 fn check() -> i64 effects(async) { return task::block_on(w()); }\n";
    let thread = "use std::thread;\nfn w(x: i64) -> i64 { return x; }\n\
                  fn check() -> i64 effects(thread, alloc) {\n    \
                  let h: JoinHandle<i64> = thread::spawn(w, 3);\n    return thread::join(h);\n}\n";
    let (mut engine, mut rt) = HotEngine::start(&module(plain), "check").unwrap();
    for (source, value) in [(plain, "1"), (tasks, "2"), (thread, "3"), (plain, "1")] {
        engine.update(&module(source)).unwrap();
        rt.poll();
        engine.collect();
        let r = rt.run_nullary(engine.messages());
        assert_eq!(r.render(), format!("value i64 {value}"));
    }
}

#[test]
fn a_fault_in_a_thread_leaves_no_fiber_behind() {
    let source = |body: &str| {
        format!(
            "use std::thread;\nfn w(x: i64) -> i64 effects(panic) {{ {body} }}\n\
             fn check() -> i64 effects(thread, alloc, panic) {{\n    \
             let h: JoinHandle<i64> = thread::spawn(w, 3);\n    return thread::join(h);\n}}\n"
        )
    };
    let (mut engine, mut rt) =
        HotEngine::start(&module(&source("panic(\"boom\");")), "check").unwrap();
    assert_eq!(rt.run_nullary(engine.messages()).render(), "panic: boom");
    engine.update(&module(&source("return x;"))).unwrap();
    assert!(rt.poll());
    engine.collect();
    assert_eq!(rt.run_nullary(engine.messages()).render(), "value i64 3");
}

/// IRS-5: an entry called per sample has no scheduler.
#[test]
fn a_real_time_entry_refuses_threads_and_keeps_its_version() {
    let dsp = |extra: &str| {
        format!(
            "use std::thread;\nfn w(x: i64) -> i64 {{ return x; }}\n\
             fn process_sample(input: f32) -> f32 {{ {extra} return input * 0.5; }}\n"
        )
    };
    let threaded = module(&dsp(
        "let h: JoinHandle<i64> = thread::spawn(w, 1); drop(h);",
    ));
    let refused = |r: Refusal| {
        let text = r.to_string();
        assert!(
            text.contains("IRS-5/IRS-6") && text.contains("`process_sample`"),
            "{text}"
        );
    };
    refused(
        HotEngine::start(&threaded, "process_sample")
            .err()
            .expect("threads at start"),
    );
    let (mut engine, mut rt) = HotEngine::start(&module(&dsp("")), "process_sample").unwrap();
    refused(engine.update(&threaded).unwrap_err());
    assert!(!rt.poll());
    assert_eq!(rt.process_f32(2.0), 1.0);
}
/// The UI host-call entry has no scheduler either.
#[test]
fn a_ui_host_call_entry_refuses_threads() {
    let source = "use std::thread;\nstruct State { n: i64, }\nfn w(x: i64) -> i64 { return x; }\n\
                  fn host_call(state: &mut State, op: u64, key: u64, value: f32) -> () \
                  effects(thread, alloc) {\n    \
                  let h: JoinHandle<i64> = thread::spawn(w, 1);\n    state.n = thread::join(h);\n}\n";
    let e = HotEngine::start(&module(source), "host_call")
        .err()
        .expect("threads in a UI entry");
    assert!(e.to_string().contains("IRS-5/IRS-6"), "{e}");
}
