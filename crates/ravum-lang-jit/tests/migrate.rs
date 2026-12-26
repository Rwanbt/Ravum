//! HR-1.7 on the native backend (decision of 2026-11-19: migration on the
//! editor side). A changed `State` with a `migrate(old: T) -> State` whose
//! `T` has the current schema is accepted; the runner runs `migrate` at its
//! next safepoint, into preallocated buffers (no allocation), so no update is
//! lost (HR-1.9).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

use ravum_lang_ir::compile_source;
use ravum_lang_jit::hot::{HotEngine, Refusal, RtRunner};

struct Counting;
static RT_ALLOCS: AtomicU64 = AtomicU64::new(0);
static RT_FREES: AtomicU64 = AtomicU64::new(0);
thread_local! {
    static IN_RT: Cell<bool> = const { Cell::new(false) };
}
// SAFETY: every method forwards to `System`; counting allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if IN_RT.with(|f| f.get()) {
            RT_ALLOCS.fetch_add(1, SeqCst);
        }
        // SAFETY: same contract as this method's, forwarded to `System`.
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if IN_RT.with(|f| f.get()) {
            RT_FREES.fetch_add(1, SeqCst);
        }
        // SAFETY: `p` comes from `System.alloc` above with this layout.
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static GLOBAL: Counting = Counting;

const V1: &str = "struct State {\n    z1: f32,\n    z2: f32,\n}\n\n\
fn init() -> State effects() {\n    return State { z1: 0.0, z2: 0.0 };\n}\n\n\
fn process_sample(state: &mut State, input: f32) -> f32 effects() {\n    let y = 0.2 * input + state.z1;\n    state.z1 = 0.4 * input + 0.5 * y + state.z2;\n    state.z2 = 0.2 * input - 0.25 * y;\n    return y;\n}\n";

/// V2 adds a gain to the state; `migrate` takes V1's schema (`Before` has
/// the same shape as V1's `State`: schemas name types by rank, HR-1.1).
fn v2(migrate_body: &str, extra: &str) -> String {
    format!(
        "struct Before {{\n    z1: f32,\n    z2: f32,\n}}\n\nstruct State {{\n    z1: f32,\n    z2: f32,\n    gain: f32,\n}}\n\n\
fn init() -> State effects() {{\n    return State {{ z1: 0.0, z2: 0.0, gain: 1.0 }};\n}}\n\n\
fn migrate(old: Before) -> State effects() {{\n    {migrate_body}\n}}\n\n\
fn process_sample(state: &mut State, input: f32) -> f32 effects() {{\n    {extra}let y = 0.2 * input + state.z1;\n    state.z1 = 0.4 * input + 0.5 * y + state.z2;\n    state.z2 = 0.2 * input - 0.25 * y;\n    return y * state.gain;\n}}\n"
    )
}

const MIGRATE: &str = "return State { z1: old.z1, z2: old.z2, gain: 3.0 };";

fn signal(n: usize) -> Vec<f32> {
    let mut s: u32 = 0x0bad_5eed;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s % 2000) as f32 / 1000.0 - 1.0
        })
        .collect()
}

/// The filter in Rust; from sample `at` on, the output is multiplied by 3.
fn reference(x: &[f32], at: usize) -> Vec<f32> {
    let (mut z1, mut z2) = (0.0f32, 0.0f32);
    x.iter()
        .enumerate()
        .map(|(n, v)| {
            let y = 0.2 * v + z1;
            z1 = 0.4 * v + 0.5 * y + z2;
            z2 = 0.2 * v - 0.25 * y;
            if n >= at {
                y * 3.0
            } else {
                y
            }
        })
        .collect()
}

#[test]
fn a_migrated_state_continues_exactly_when_no_sample_runs_in_between() {
    let (mut engine, mut rt) =
        HotEngine::start(&compile_source(V1).unwrap(), "process_sample").unwrap();
    let x = signal(3000);
    let mut out = Vec::new();
    for (n, v) in x.iter().enumerate() {
        if n == 1000 {
            let r = engine
                .update(&compile_source(&v2(MIGRATE, "")).unwrap())
                .unwrap();
            assert!(r.migration_pending);
            let ev = rt.poll_event();
            assert!(ev.migrated && ev.adopted, "{ev:?}");
            engine.collect_migration().unwrap();
        }
        out.push(rt.process_sample(*v));
    }
    let bits = |v: &[f32]| v.iter().map(|f| f.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&out), bits(&reference(&x, 1000)));
    // The state is now V2's: 3 words of f32 fit in 2 u64 words.
    assert_eq!(rt.state_words().len(), 2);
}

#[test]
fn a_migrate_from_another_schema_is_refused() {
    let (mut engine, mut rt) =
        HotEngine::start(&compile_source(V1).unwrap(), "process_sample").unwrap();
    // `Before` gains a field: its schema is no longer the current one.
    let src = v2(MIGRATE, "").replacen(
        "struct Before {\n    z1: f32,\n    z2: f32,\n}",
        "struct Before {\n    z1: f32,\n    z2: f32,\n    z3: f32,\n}",
        1,
    );
    match engine.update(&compile_source(&src).unwrap()) {
        Err(Refusal::StateSchemaChanged { .. }) => {}
        other => panic!("expected StateSchemaChanged, got {other:?}"),
    }
    assert!(!rt.poll());
    assert!(!engine.migration_pending());
}

#[test]
fn a_trapping_migrate_refuses_the_module_and_the_block_continues() {
    let (mut engine, mut rt) =
        HotEngine::start(&compile_source(V1).unwrap(), "process_sample").unwrap();
    let x = signal(600);
    let mut out = Vec::new();
    for (n, v) in x.iter().enumerate() {
        if n == 200 {
            let bad = v2("let d: i32 = 0;\n    let k: i32 = 1 / d;\n    return State { z1: old.z1, z2: old.z2, gain: 3.0 };", "");
            engine.update(&compile_source(&bad).unwrap()).unwrap();
            let ev = rt.poll_event();
            assert!(ev.refused && !ev.adopted, "{ev:?}");
            assert!(!engine.migration_pending());
            match engine.collect_migration() {
                Err(Refusal::Invalid(m)) => assert!(m.contains("division by zero"), "{m}"),
                other => panic!("expected a refusal, got {other:?}"),
            }
            assert!(!rt.poll(), "nothing may be published");
        }
        out.push(rt.process_sample(*v));
    }
    assert_eq!(out, reference(&x, usize::MAX));
    // The engine is usable again: a correct migration then goes through.
    engine
        .update(&compile_source(&v2(MIGRATE, "")).unwrap())
        .unwrap();
    assert!(rt.poll_event().migrated);
    engine.collect_migration().unwrap();
}

#[test]
fn a_trap_after_migration_rolls_back_to_the_old_schema_and_state() {
    let (mut engine, mut rt) =
        HotEngine::start(&compile_source(V1).unwrap(), "process_sample").unwrap();
    let x = signal(800);
    let mut out = Vec::new();
    for (n, v) in x.iter().enumerate() {
        if n == 400 {
            // V2's process_sample divides by zero: the runner must return to
            // V1 *and* to V1's state, as it was at adoption.
            let bad = v2(MIGRATE, "let d: i32 = 0;\n    let k: i32 = 1 / d;\n    ");
            engine.update(&compile_source(&bad).unwrap()).unwrap();
            assert!(rt.poll_event().migrated);
            engine.collect_migration().unwrap();
        }
        out.push(rt.process_sample(*v));
    }
    assert_eq!(out, reference(&x, usize::MAX));
    assert_eq!(rt.state_words().len(), 1, "back on V1's buffers");
}

#[test]
fn migration_on_a_real_time_thread_allocates_nothing() {
    let (mut engine, mut rt) =
        HotEngine::start(&compile_source(V1).unwrap(), "process_sample").unwrap();
    let mailbox = engine.mailbox().clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_rt = stop.clone();
    let audio = std::thread::spawn(move || {
        let input = signal(64);
        let mut buf = [0.0f32; 64];
        let (mut snaps, mut adopted) = (0u32, 0u32);
        IN_RT.with(|f| f.set(true));
        while !stop_rt.load(SeqCst) {
            let ev = rt.poll_event();
            snaps += ev.migrated as u32;
            adopted += ev.adopted as u32;
            for (o, i) in buf.iter_mut().zip(&input) {
                *o = rt.process_sample(*i);
            }
            std::thread::sleep(Duration::from_micros(1333));
        }
        IN_RT.with(|f| f.set(false));
        (rt, snaps, adopted)
    });
    let r = engine
        .update(&compile_source(&v2(MIGRATE, "")).unwrap())
        .unwrap();
    while engine.migration_pending() {
        engine.collect_migration().unwrap();
        std::thread::yield_now();
    }
    while mailbox.active_generation.load(SeqCst) != r.generation {
        std::thread::yield_now();
    }
    std::thread::sleep(Duration::from_millis(20));
    engine.collect();
    stop.store(true, SeqCst);
    let (rt, snaps, adopted) = audio.join().unwrap();
    assert_eq!((snaps, adopted), (1, 1));
    assert_eq!(rt.state_words().len(), 2);
    assert_eq!(
        RT_ALLOCS.load(SeqCst),
        0,
        "allocation on the real-time thread"
    );
    assert_eq!(RT_FREES.load(SeqCst), 0, "free on the real-time thread");
}

#[test]
fn stale_migration_keeps_the_active_state_and_can_be_retried() {
    let (mut engine, mut rt) =
        HotEngine::start(&compile_source(V1).unwrap(), "process_sample").unwrap();
    let next = compile_source(&v2(MIGRATE, "")).unwrap();
    rt.process_sample(1.0);
    let original = rt.state_words().to_vec();

    let refusal = engine.update_if(&next, || false).unwrap_err();
    assert!(refusal
        .to_string()
        .contains("source changed during compilation"));
    assert!(!engine.migration_pending());
    assert!(!rt.poll());
    assert_eq!(rt.state_words(), original);

    assert!(engine.update_if(&next, || true).unwrap().migration_pending);
    assert!(engine.migration_pending());
    assert!(rt.poll());
    assert!(!engine.migration_pending());
    assert_eq!(rt.state_words().len(), 2);
}

/// A trap after a migration brings the runner back to the old state. The next
/// module of the *new* schema must not run on it without migrating again.
#[test]
fn after_rolling_back_a_migration_the_new_schema_never_runs_on_the_old_state() {
    let (mut engine, mut rt) =
        HotEngine::start(&compile_source(V1).unwrap(), "process_sample").unwrap();
    rt.process_sample(1.0);
    let trapping = compile_source(&v2(
        MIGRATE,
        "let z: i32 = 0;\n    let q = 1 / z;\n    drop(q);\n    ",
    ))
    .unwrap();
    assert!(engine.update(&trapping).unwrap().migration_pending);
    assert!(rt.poll());
    engine.collect_migration().unwrap();
    rt.process_sample(1.0);
    assert_eq!(rt.generation(), 1, "trapped and rolled back");
    let old_words = rt.state_words().len();
    assert_eq!(old_words, 1);

    let fixed = compile_source(&v2(MIGRATE, "")).unwrap();
    let report = engine.update(&fixed);
    let adopted = rt.poll();
    println!(
        "report {report:?} adopted {adopted} words {}",
        rt.state_words().len()
    );
    assert!(
        !adopted || rt.state_words().len() == 2,
        "code of the new schema adopted on the old {old_words}-word state"
    );
}

/// Two migrations before the runner reaches a safepoint: the snapshot it
/// sends is of the schema it runs, not of the one still in the mailbox.
#[test]
fn a_snapshot_of_another_schema_is_never_given_to_migrate() {
    let (mut engine, mut rt) =
        HotEngine::start(&compile_source(V1).unwrap(), "process_sample").unwrap();
    assert!(
        engine
            .update(&compile_source(&v2(MIGRATE, "")).unwrap())
            .unwrap()
            .migration_pending
    );
    // Published, not adopted.
    let v3 = v2(MIGRATE, "")
        .replacen(
            "struct Before {\n    z1: f32,\n    z2: f32,\n}",
            "struct Before {\n    z1: f32,\n    z2: f32,\n    gain: f32,\n}",
            1,
        )
        .replacen(
            "    gain: f32,\n}\n\nfn init",
            "    gain: f32,\n    extra: f32,\n}\n\nfn init",
            1,
        )
        .replacen("gain: 1.0 }", "gain: 1.0, extra: 0.0 }", 1)
        .replacen("gain: 3.0 }", "gain: old.gain, extra: 7.0 }", 1);
    let r = engine.update(&compile_source(&v3).unwrap());
    assert!(r.is_err(), "one schema change at a time: {r:?}");
    let ev = rt.poll_event();
    let c = engine.collect_migration();
    assert!(ev.migrated && c.is_ok(), "{ev:?} {c:?}");
    assert_eq!(f32::from_bits(rt.state_words()[1] as u32), 3.0);
}

/// H2: the exchange on the mailbox orders a withdrawal and an adoption.
#[test]
fn a_withdrawn_version_is_never_adopted_and_an_adopted_one_is_not_withdrawn() {
    let (mut engine, mut rt) =
        HotEngine::start(&compile_source(V1).unwrap(), "process_sample").unwrap();
    let edit = |k: &str| compile_source(&V1.replace("0.2 * input + state.z1", k)).unwrap();
    assert!(!engine.withdraw(), "nothing published");

    // Withdrawal first: the runner never sees generation 2.
    engine.update(&edit("0.3 * input + state.z1")).unwrap();
    assert!(engine.withdraw());
    assert!(!rt.poll());
    assert_eq!(rt.generation(), 1);

    // Adoption first: generation 3 is active, there is nothing to withdraw.
    engine.update(&edit("0.4 * input + state.z1")).unwrap();
    assert!(rt.poll());
    assert!(!engine.withdraw());
    assert_eq!(rt.generation(), 3);

    // Code first compiled for a withdrawn version is still valid when reused.
    engine.update(&edit("0.5 * input + state.z1")).unwrap();
    assert!(engine.withdraw());
    engine.collect();
    let again = engine.update(&edit("0.5 * input + state.z1")).unwrap();
    assert!(again.recompiled.is_empty(), "{again:?}");
    engine.collect();
    assert!(rt.poll());
    engine.collect();
    let state = f32::from_bits(rt.state_words()[0] as u32);
    assert_eq!(rt.process_sample(1.0), 0.5 + state);
}

#[test]
fn a_withdrawn_migration_can_be_followed_by_a_valid_one() {
    let (mut engine, mut rt) =
        HotEngine::start(&compile_source(V1).unwrap(), "process_sample").unwrap();
    let next = compile_source(&v2(MIGRATE, "")).unwrap();

    // Before the runner reaches a safepoint: `migrate` never runs.
    engine.update(&next).unwrap();
    assert!(engine.withdraw());
    assert!(!engine.migration_pending());
    assert!(!rt.poll());
    engine.collect_migration().unwrap();
    assert_eq!((rt.generation(), rt.state_words().len()), (1, 1));

    let same_schema = V1.replace("0.2 * input + state.z1", "0.3 * input + state.z1");
    let r = engine
        .update(&compile_source(&same_schema).unwrap())
        .unwrap();
    assert!(!r.migration_pending);
    assert!(rt.poll());
    assert!(engine.update(&next).unwrap().migration_pending);
    assert!(rt.poll_event().migrated);
    assert_eq!(rt.state_words().len(), 2);
}

/// Updates, migrations both ways, withdrawals and trapping versions, against
/// a runner on its own thread.
#[test]
fn concurrent_withdrawals_never_leak_into_the_runner() {
    let (mut engine, mut rt) =
        HotEngine::start(&compile_source(V1).unwrap(), "process_sample").unwrap();
    let back = V1
        .replacen("struct State {", "struct Before {\n    z1: f32,\n    z2: f32,\n    gain: f32,\n}\n\nstruct State {", 1)
        .replacen("fn process_sample", "fn migrate(old: Before) -> State effects() {\n    return State { z1: old.z1, z2: old.z2 };\n}\n\nfn process_sample", 1);
    let trap = "let z: i32 = 0;\n    let q = 1 / z;\n    drop(q);\n    ";
    let modules: Vec<_> = [
        V1.to_string(),
        V1.replace("0.2 * input + state.z1", "0.3 * input + state.z1"),
        back,
        v2(MIGRATE, ""),
        v2(MIGRATE, trap),
    ]
    .iter()
    .map(|s| compile_source(s).unwrap())
    .collect();

    let stop = Arc::new(AtomicBool::new(false));
    let seen = stop.clone();
    let adoptions = Arc::new(AtomicU64::new(0));
    let count = adoptions.clone();
    let (allocs, frees) = (RT_ALLOCS.load(SeqCst), RT_FREES.load(SeqCst));
    let audio = std::thread::spawn(move || {
        let mut adopted: Vec<u64> = Vec::with_capacity(1 << 16);
        let (mut bad, mut pause) = (0u64, 0u64);
        while !seen.load(SeqCst) {
            IN_RT.with(|f| f.set(true));
            if rt.poll() && adopted.len() < adopted.capacity() {
                adopted.push(rt.generation());
                count.fetch_add(1, SeqCst);
            }
            rt.process_sample(0.5);
            // A migrated state always carries the gain `migrate` wrote.
            let words = rt.state_words();
            if words.len() == 2 && f32::from_bits(words[1] as u32) != 3.0 {
                bad += 1;
            }
            IN_RT.with(|f| f.set(false));
            // Between two callbacks: lets the editor win some exchanges.
            pause = pause % 7 + 1;
            std::thread::sleep(Duration::from_micros(40 * pause));
        }
        (adopted, bad)
    });

    let mut rng = 0x2545_f491u32;
    let mut step = |n: u32| {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        rng % n
    };
    let (mut withdrawn, mut accepted, mut refused) = (Vec::new(), 0, 0);
    // Until both orders were really seen: how many attempts that takes
    // depends on the timer resolution and load of the machine.
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    let mut attempts = 0;
    while attempts < 1500 || withdrawn.len() <= 50 || adoptions.load(SeqCst) <= 50 {
        if std::time::Instant::now() > deadline {
            break; // the assertions below report what is missing
        }
        attempts += 1;
        match engine.update(&modules[step(modules.len() as u32) as usize]) {
            Ok(r) => {
                accepted += 1;
                if step(3) == 0 {
                    std::thread::sleep(Duration::from_micros(step(200) as u64));
                }
                let _ = engine.collect_migration();
                if step(2) == 0 && engine.withdraw() {
                    withdrawn.push(r.generation);
                }
            }
            Err(_) => {
                refused += 1;
                let _ = engine.collect_migration();
                // Usually a snapshot the runner has not sent yet.
                std::thread::sleep(Duration::from_micros(50));
            }
        }
    }
    stop.store(true, SeqCst);
    let (adopted, bad) = audio.join().unwrap();
    println!(
        "accepted {accepted} refused {refused} withdrawn {} adopted {}",
        withdrawn.len(),
        adopted.len()
    );
    assert_eq!(bad, 0, "a state of the wrong schema was run");
    assert!(
        withdrawn.len() > 50 && adopted.len() > 50,
        "both orders happen"
    );
    assert!(withdrawn.iter().all(|g| !adopted.contains(g)));
    assert_eq!(
        RT_ALLOCS.load(SeqCst) - allocs,
        0,
        "allocations on the audio side"
    );
    assert_eq!(RT_FREES.load(SeqCst) - frees, 0, "frees on the audio side");
}

/// An unadopted migration keeps its own call table: an update that would give
/// it another helper (here with another signature) is refused.
#[test]
fn an_unadopted_migration_is_never_given_another_call_table() {
    let (mut engine, mut rt) =
        HotEngine::start(&compile_source(V1).unwrap(), "process_sample").unwrap();
    let with = |signature: &str, body: &str, call: &str| {
        let src = v2(
            &format!("return State {{ z1: old.z1, z2: old.z2, gain: {call} }};"),
            "",
        )
        .replacen(
            "fn init",
            &format!("fn pick{signature} -> f32 effects() {{ {body} }}\n\nfn init"),
            1,
        );
        compile_source(&src).unwrap()
    };
    let second = with("(x: f32)", "return x + 3.0;", "pick(3.0)");
    let third = with("(x: f64, y: f64)", "return 100.0;", "pick(0.0, 0.0)");
    assert!(engine.update(&second).unwrap().migration_pending);
    match engine.update(&third) {
        Err(Refusal::Invalid(m)) => assert!(m.contains("not adopted yet"), "{m}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert!(rt.poll());
    engine.collect_migration().unwrap();
    assert_eq!(f32::from_bits(rt.state_words()[1] as u32), 6.0);
}

/// `migrate` runs on the audio thread: a frame or a call chain over the stack
/// budget is refused at update, before any of it can run.
#[test]
fn a_migrate_over_the_stack_budget_is_refused_at_update() {
    let (mut engine, mut rt) =
        HotEngine::start(&compile_source(V1).unwrap(), "process_sample").unwrap();
    let arrays: String = (0..40)
        .map(|i| format!("let a{i}: [f32; 4000] = [old.z1; 4000];\n    "))
        .collect();
    let sum: Vec<String> = (0..40).map(|i| format!("a{i}[{i}]")).collect();
    let huge = v2(
        &format!(
            "{arrays}return State {{ z1: old.z1, z2: old.z2, gain: {} }};",
            sum.join(" + ")
        ),
        "",
    );
    let deep = v2(MIGRATE, "").replacen("z2: old.z2, gain: 3.0", "z2: old.z2, gain: down(3)", 1)
        .replacen(
            "fn init",
            "fn down(n: i32) -> f32 effects() { if n == 0 { return 3.0; } return down(n - 1); }\n\nfn init",
            1,
        );
    // The runner is on a small audio-like thread; updates stay on this one.
    let poll = |mut rt: RtRunner| {
        std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || {
                let event = rt.poll_event();
                rt.process_sample(1.0);
                (rt, event)
            })
            .unwrap()
            .join()
            .unwrap()
    };
    for src in [huge, deep] {
        match engine.update(&compile_source(&src).unwrap()) {
            Err(Refusal::Invalid(m)) => assert!(m.contains("stack"), "{m}"),
            other => panic!("expected a refusal, got {other:?}"),
        }
        let (back, event) = poll(rt);
        rt = back;
        assert!(!event.adopted && !event.refused);
    }
    engine
        .update(&compile_source(&v2(MIGRATE, "")).unwrap())
        .unwrap();
    assert!(poll(rt).1.migrated);
}
