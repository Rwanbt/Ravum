//! T16 real-time budget: one real-time call is bounded by `RT_FUEL` (IR
//! instructions, charged at function entries and loop back-edges), so a spinning or exploding edit costs
//! less than one audio block before the rollback; and the per-block
//! processing time, swaps included, is measured against its deadline.
//!
//! What this establishes (`TESTED`, this host): a **bounded cost per call**
//! (fuel) and the work of every block, in CPU time, far below its deadline.
//! What it cannot establish: that the OS runs the audio thread in time — a
//! wall-clock miss while the thread was preempted is counted and reported,
//! never hidden; it needs an RT scheduler (e.g. `SCHED_FIFO`/PREEMPT_RT),
//! which is the host's responsibility.

use std::time::{Duration, Instant};

use ravum_lang_ir::compile_source;
use ravum_lang_jit::hot::{HotEngine, RT_FUEL};

/// Fuel of `OK`: a constant, a multiplication and the return.
const OK_FUEL: u64 = 3;
/// More than the charge of one turn of a small spinning loop.
const SPIN_STEP: u64 = 16;

/// A trapping attempt leaves less than one charge of its budget unused.
fn assert_exhausted(used: u64, budget: u64) {
    assert_exhausted_by(used, budget, SPIN_STEP);
}

fn assert_exhausted_by(used: u64, budget: u64, charge: u64) {
    assert!(
        used <= budget && used > budget - charge,
        "used {used} of {budget}"
    );
}

const BLOCK: usize = 64;
/// 64 frames at 48 kHz.
const DEADLINE: Duration = Duration::from_micros(1333);
/// CPU time consumed by the calling thread (Unix: `CLOCK_THREAD_CPUTIME_ID`).
#[cfg(unix)]
fn thread_cpu() -> Duration {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid out-pointer for the call's duration.
    let r = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    assert_eq!(r, 0);
    Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)
}

/// CPU time consumed by the calling thread (Windows). `GetThreadTimes`
/// advances by scheduler quanta (~15.6 ms), far coarser than one 1.33 ms
/// block, so a block would read 0 or 15.6 ms. `QueryThreadCycleTime` counts
/// the thread's own cycles exactly; they are converted to time with a rate
/// calibrated once against the monotonic clock while this thread spins (no
/// preemption expected over 30 ms on a busy core; a preempted calibration
/// only makes the rate lower, i.e. the measured CPU time longer: stricter).
#[cfg(windows)]
fn thread_cpu() -> Duration {
    extern "system" {
        fn GetCurrentThread() -> *mut core::ffi::c_void;
        fn QueryThreadCycleTime(thread: *mut core::ffi::c_void, cycles: *mut u64) -> i32;
    }
    fn cycles() -> u64 {
        let mut c = 0u64;
        // SAFETY: the pseudo-handle of the current thread is always valid,
        // and `c` is a valid out-pointer for the call's duration.
        let ok = unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut c) };
        assert_ne!(ok, 0, "QueryThreadCycleTime failed");
        c
    }
    static RATE: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    let rate = *RATE.get_or_init(|| {
        let (t0, c0) = (Instant::now(), cycles());
        while t0.elapsed() < Duration::from_millis(30) {
            std::hint::spin_loop();
        }
        let (dt, dc) = (t0.elapsed(), cycles() - c0);
        dc as f64 / dt.as_nanos() as f64
    });
    Duration::from_nanos((cycles() as f64 / rate) as u64)
}

/// V2-G10: `Some(true)` only when the host is positively identified as a
/// virtual machine (macOS `kern.hv_vmm_present`, Linux `hypervisor` CPU
/// flag); `Some(false)` when identified as physical; `None` when it cannot
/// be told, which the caller treats like a physical machine (no exemption).
fn virtualized() -> Option<bool> {
    #[cfg(target_os = "macos")]
    {
        let mut v: i32 = -1;
        let mut len = std::mem::size_of::<i32>();
        // SAFETY: valid NUL-terminated name, out-pointer and length for an
        // `int` sysctl; no new value is written.
        let r = unsafe {
            libc::sysctlbyname(
                c"kern.hv_vmm_present".as_ptr(),
                (&mut v as *mut i32).cast(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        return if r == 0 { Some(v == 1) } else { None };
    }
    #[cfg(target_os = "linux")]
    {
        return std::fs::read_to_string("/proc/cpuinfo").ok().map(|c| {
            c.lines()
                .any(|l| l.starts_with("flags") && l.split_whitespace().any(|f| f == "hypervisor"))
        });
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        return Some(cpuid_guest());
    }
    #[allow(unreachable_code)]
    None
}

/// Whether the CPU reports that this system is a **guest** of a hypervisor.
///
/// The "hypervisor present" bit alone is not enough: a physical Windows with
/// Hyper-V enabled runs in the root partition and sees the bit too. Only the
/// root partition may create partitions (Hyper-V TLFS, leaf 0x40000003,
/// EBX bit 0), so it counts as physical and keeps the blocking assertions.
#[cfg(target_arch = "x86_64")]
fn cpuid_guest() -> bool {
    #[allow(unused_unsafe)]
    // SAFETY: `cpuid` exists on every x86-64 CPU and only reads registers.
    let leaf = |n: u32| unsafe { std::arch::x86_64::__cpuid(n) };
    guest_from_cpuid(leaf(1).ecx, || {
        let v = leaf(0x4000_0000);
        (v.eax, [v.ebx, v.ecx, v.edx], leaf(0x4000_0003).ebx)
    })
}

/// `hv` gives (highest hypervisor leaf, vendor id, partition privileges); it
/// is read only when the hypervisor bit is set.
#[cfg(target_arch = "x86_64")]
fn guest_from_cpuid(leaf1_ecx: u32, hv: impl FnOnce() -> (u32, [u32; 3], u32)) -> bool {
    const HYPERVISOR_PRESENT: u32 = 1 << 31;
    const CREATE_PARTITIONS: u32 = 1;
    if leaf1_ecx & HYPERVISOR_PRESENT == 0 {
        return false;
    }
    let (max, vendor, privileges) = hv();
    let word = |b: &[u8; 4]| u32::from_le_bytes(*b);
    let hyper_v = vendor == [word(b"Micr"), word(b"osof"), word(b"t Hv")];
    let root = hyper_v && max >= 0x4000_0003 && privileges & CREATE_PARTITIONS != 0;
    !root
}

#[cfg(target_arch = "x86_64")]
#[test]
fn a_physical_host_is_never_taken_for_a_guest() {
    let ms = [0x7263_694d, 0x666f_736f, 0x7648_2074];
    let kvm = [0x4b4d_564b, 0x564b_4d56, 0x4d];
    let bit = 1 << 31;
    let guest = |ecx, max, vendor, priv_| guest_from_cpuid(ecx, || (max, vendor, priv_));
    assert!(!guest_from_cpuid(0, || panic!("read without a hypervisor")));
    assert!(!guest(bit, 0x4000_000b, ms, 0x2bb9_3fff), "root partition");
    assert!(guest(bit, 0x4000_000b, ms, 0x003b_8030), "Hyper-V guest");
    assert!(guest(bit, 0x4000_0001, kvm, 0xffff_ffff), "KVM guest");
    // The real CPU agrees with the kernel's own flag where we can read it.
    #[cfg(target_os = "linux")]
    assert_eq!(Some(cpuid_guest()), virtualized());
}

/// Diagnostic only (no assertion depends on it): whether the host is a
/// virtual machine and its load. In a VM, time the hypervisor takes the vCPU
/// away while this thread runs is charged to the thread's CPU clock, so a
/// block can read as "working" past its deadline without doing more work.
#[cfg(unix)]
fn host_note() -> String {
    let mut note = format!(
        " vm={}",
        match virtualized() {
            Some(true) => "1",
            Some(false) => "0",
            None => "?",
        }
    );
    let mut l = [0f64; 3];
    // SAFETY: `l` has room for the 3 averages requested.
    if unsafe { libc::getloadavg(l.as_mut_ptr(), 3) } == 3 {
        note.push_str(&format!(" load={:.2}/{:.2}/{:.2}", l[0], l[1], l[2]));
    }
    note
}

/// Windows: no VM or load diagnostic (the cycle counter is used for CPU).
#[cfg(not(unix))]
fn host_note() -> String {
    String::new()
}

const OK: &str = "fn gain(x: f32) -> f32 effects() {\n    return x * 0.5;\n}\n";

fn worst_sample(bad: &str) -> (Duration, f32) {
    let (mut e, mut rt) = HotEngine::start(&compile_source(OK).unwrap(), "gain").unwrap();
    assert_eq!(rt.fuel_budget(), RT_FUEL);
    e.update(&compile_source(bad).unwrap()).unwrap();
    rt.poll();
    // CPU time of the thread: the call's own cost, whatever the scheduler.
    let c = thread_cpu();
    let y = rt.process_f32(1.0);
    (thread_cpu() - c, y)
}

#[test]
fn a_spinning_edit_costs_less_than_one_block_then_rolls_back() {
    let spin = "fn gain(x: f32) -> f32 effects() {\n    let mut i: i64 = 0;\n    while i >= 0 {\n        i = i + 0;\n    }\n    return x;\n}\n";
    let (t, y) = worst_sample(spin);
    eprintln!("spin: {t:?}");
    assert_eq!(y, 0.5, "rolled back to the previous version");
    assert!(t < DEADLINE, "one call took {t:?}");
}

#[test]
fn an_exploding_recursion_is_bounded_by_the_fuel_not_only_the_depth() {
    // 2^depth calls without a single loop: bounded only since function
    // entries burn fuel.
    let bomb = "fn f(n: i64) -> i64 effects() {\n    if n > 1000000 {\n        return 0;\n    }\n    return f(n + 1) + f(n + 1);\n}\n\nfn gain(x: f32) -> f32 effects() {\n    let k = f(0);\n    return x + (k as f32);\n}\n";
    let (t, y) = worst_sample(bomb);
    eprintln!("bomb: {t:?}");
    assert_eq!(y, 0.5);
    assert!(t < DEADLINE, "one call took {t:?}");
}

#[test]
fn legitimate_dsp_loops_fit_the_budget() {
    // A 256-iteration inner loop per sample: far below RT_FUEL, no trap.
    let src = "fn gain(x: f32) -> f32 effects() {\n    let mut acc: f32 = 0.0;\n    let mut i: i64 = 0;\n    while i < 256 {\n        acc = acc + x * 0.001;\n        i = i + 1;\n    }\n    return acc;\n}\n";
    let (_e, mut rt) = HotEngine::start(&compile_source(src).unwrap(), "gain").unwrap();
    let y = rt.process_f32(1.0);
    assert!((y - 0.256).abs() < 1e-4, "{y}");
}

#[test]
fn block_processing_meets_its_deadline_across_hot_swaps() {
    let state = "struct State {\n    z: f32,\n}\n\nfn process_sample(state: &mut State, input: f32) -> f32 effects() {\n    let mut acc: f32 = 0.0;\n    let mut i: i64 = 0;\n    while i < 32 {\n        acc = acc + input * K;\n        i = i + 1;\n    }\n    state.z = state.z * 0.5 + acc;\n    return state.z;\n}\n";
    let v = |k: u32| compile_source(&state.replace("K", &format!("0.0{k}"))).unwrap();
    let (mut e, mut rt) = HotEngine::start(&v(1), "process_sample").unwrap();
    const BLOCKS: usize = 20_000;
    let mut times = Vec::with_capacity(BLOCKS);
    let mut cpu_times = Vec::with_capacity(BLOCKS);
    let mut preempted = 0usize;
    // V2-G9: the work of each block measured in fuel, independent of the
    // host's clock and load (a VM's steal time is charged to CPU time).
    let mut block_fuel = Vec::with_capacity(BLOCKS);
    let input = [0.25f32; BLOCK];
    let mut out = [0.0f32; BLOCK];
    for b in 0..BLOCKS {
        if b % 400 == 399 {
            // Editor side, outside the measured region.
            e.update(&v(1 + (b as u32 / 400) % 9)).unwrap();
            e.collect();
        }
        let t = Instant::now();
        let c = thread_cpu();
        rt.poll();
        let mut fuel = 0u64;
        for (o, &x) in out.iter_mut().zip(&input) {
            *o = rt.process_sample(x);
            fuel += rt.last_fuel_used();
        }
        let cpu = thread_cpu() - c;
        block_fuel.push(fuel);
        let d = t.elapsed();
        if d > DEADLINE {
            // Wall time over the deadline: either our work, or the OS ran
            // something else (preemption: CPU time stays low).
            eprintln!("wall miss at block {b}: wall {d:?}, cpu {cpu:?}");
            if cpu < DEADLINE {
                preempted += 1;
            }
        }
        times.push(d);
        cpu_times.push(cpu);
    }
    std::hint::black_box(out);
    times.sort();
    cpu_times.sort();
    let q = |v: &Vec<Duration>, p: f64| v[((v.len() - 1) as f64 * p) as usize];
    let wall_misses = times.iter().filter(|t| **t > DEADLINE).count();
    let cpu_misses = cpu_times.iter().filter(|t| **t > DEADLINE).count();
    eprintln!(
        "T16 deadline: blocks={BLOCKS} swaps={} cpu p50={:?} p99.9={:?} max={:?} | wall p50={:?} p99.9={:?} max={:?} | deadline={DEADLINE:?} cpu_misses={cpu_misses} wall_misses={wall_misses} (preempted {preempted}) |{}",
        BLOCKS / 400,
        q(&cpu_times, 0.5),
        q(&cpu_times, 0.999),
        cpu_times.last().unwrap(),
        q(&times, 0.5),
        q(&times, 0.999),
        times.last().unwrap(),
        host_note()
    );
    // Deterministic work bound (V2-G9): every block, swaps included, does
    // exactly the same work, and a whole block costs less fuel than the
    // budget of one single call.
    let first = block_fuel[0];
    assert!(first > 0, "the loop burns fuel");
    assert!(
        block_fuel.iter().all(|f| *f == first),
        "block work varied: {:?}..={:?}",
        block_fuel.iter().min(),
        block_fuel.iter().max()
    );
    assert!(first < RT_FUEL, "block fuel {first} >= one call's budget");
    eprintln!("T16 fuel: every block used {first} units (one call's budget: {RT_FUEL})");
    // V2-G10: temporal qualification is separate from the algorithmic
    // guarantees above (fuel, which stay blocking everywhere).
    let p50 = q(&cpu_times, 0.5);
    let p999 = q(&cpu_times, 0.999);
    // Machine-readable temporal evidence, parsed by
    // tools/qualification/rt_budget_physical.sh (never inferred from the
    // absence of a failure).
    let stats = format!(
        "cpu_ns p50={} p95={} p99={} p999={} max={} cpu_misses={cpu_misses} wall_misses={wall_misses} preempted={preempted}",
        p50.as_nanos(),
        q(&cpu_times, 0.95).as_nanos(),
        q(&cpu_times, 0.99).as_nanos(),
        p999.as_nanos(),
        cpu_times.last().unwrap().as_nanos()
    );
    match virtualized() {
        Some(true) => {
            // An identified virtual runner: the hypervisor's steal time is
            // charged to this thread's CPU clock, so a miss there cannot be
            // attributed to the work. The times are reported and the
            // temporal verdict is INCONCLUSIVE, never PASS. A regression
            // guard stays blocking on the median, which steal does not move.
            eprintln!("T16 temporal: INCONCLUSIVE (virtualized runner) {stats}");
            assert!(p50 < DEADLINE / 10, "regression: cpu p50 {p50:?}");
        }
        // A physical machine, or one that cannot be identified (never an
        // exemption): the timing assertions are blocking, unchanged.
        _ => {
            // The work itself: no block, swaps included, needs more CPU than
            // its deadline (with a 10x margin at p99.9).
            assert_eq!(cpu_misses, 0, "a block's own work exceeded its deadline");
            assert!(p999 < DEADLINE / 10, "cpu p99.9 {p999:?}");
            // A wall-clock miss is only acceptable when the thread was
            // preempted (non-RT scheduler): never when it was working.
            assert_eq!(wall_misses, preempted, "a wall miss without preemption");
            eprintln!("T16 temporal: PASS (host not identified as virtual) {stats}");
        }
    }
}

/// Stack margins. The reference interpreter recurses once per IR call: at
/// its depth limit it must fit a 1 MiB thread (half the Rust default), so a
/// grown `exec` frame is caught here rather than as a stack overflow abort
/// in another test. Compiled code with large frames recursing deeply must
/// trap (stack guard), never overflow the native stack.
#[test]
fn deep_recursion_fits_the_stack_or_traps() {
    let deep = "fn d(n: i64) -> i64 effects() {\n    if n <= 0 {\n        return 0;\n    }\n    let a: [i64; 8] = [n, n, n, n, n, n, n, n];\n    return d(n - 1) + a[3] - n + 1;\n}\n\nfn check() -> i64 effects() {\n    return d(600);\n}\n";
    let ir = compile_source(deep).unwrap();
    let ir2 = ir.clone();
    let interp = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || {
            ravum_lang_ir::interp::run_with_output(
                &ir2,
                "check",
                ravum_lang_ir::interp::DEFAULT_STEPS,
            )
            .0
            .render()
        })
        .unwrap()
        .join()
        .expect("the interpreter overflowed a 1 MiB stack at its depth limit");
    // 600 > MAX_DEPTH (512): a fault, reported, not a crash.
    assert!(interp.starts_with("fault"), "{interp}");

    // Large frames: 32 KiB of locals per call, 500 calls would need 16 MiB.
    let big = "fn b(n: i64) -> i64 effects() {\n    if n <= 0 {\n        return 0;\n    }\n    let a: [i64; 4096] = [n; 4096];\n    return b(n - 1) + a[100] - n;\n}\n\nfn check() -> i64 effects() {\n    return b(500);\n}\n";
    let ir = compile_source(big).unwrap();
    let native = std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            ravum_lang_jit::compile(&ir)
                .unwrap()
                .run("check", ravum_lang_jit::DEFAULT_FUEL)
                .render()
        })
        .unwrap()
        .join()
        .expect("compiled code overflowed the native stack");
    assert!(
        native.starts_with("fault"),
        "the stack guard trapped: {native}"
    );
}

/// A host with a small callback stack sets a smaller budget: compiled code
/// that would need more traps (and rolls back) on a 512 KiB thread instead
/// of overflowing it.
#[test]
fn a_small_stack_budget_protects_a_small_callback_thread() {
    let ok = "fn gain(x: f32) -> f32 effects() {\n    return x * 0.5;\n}\n";
    let deep = "fn b(n: i64) -> i64 effects() {\n    if n <= 0 {\n        return 0;\n    }\n    let a: [i64; 1024] = [n; 1024];\n    return b(n - 1) + a[10] - n;\n}\n\nfn gain(x: f32) -> f32 effects() {\n    return x + (b(400) as f32);\n}\n";
    let (mut e, mut rt) = HotEngine::start(&compile_source(ok).unwrap(), "gain").unwrap();
    rt.set_stack_budget(256 << 10);
    // The stack guard, not the fuel, must be what traps.
    rt.set_fuel_budget(1 << 30);
    e.update(&compile_source(deep).unwrap()).unwrap();
    // 400 frames of 8 KiB = 3.2 MiB: far beyond a 512 KiB thread.
    let y = std::thread::Builder::new()
        .stack_size(512 << 10)
        .spawn(move || {
            rt.poll();
            rt.process_f32(1.0)
        })
        .unwrap()
        .join()
        .expect("overflowed a 512 KiB callback thread");
    assert_eq!(y, 0.5, "trapped and rolled back");
}

/// DEC-1225-10: fuel counts the size of what runs, so a loop that copies a
/// large array traps long before its last turn.
#[test]
fn a_long_loop_of_large_copies_is_charged_by_size() {
    let copies = |turns: u32| {
        format!("fn gain(x: f32) -> f32 effects() {{\n    let a: [f32; 4096] = [x; 4096];\n    let mut acc: f32 = 0.0;\n    let mut i: i64 = 0;\n    while i < {turns} {{\n        let b = a;\n        acc = acc + b[0];\n        i = i + 1;\n    }}\n    return acc;\n}}\n")
    };
    let (t, y) = worst_sample(&copies(99_000));
    eprintln!("copies: {t:?}");
    assert_eq!(y, 0.5, "rolled back to the previous version");
    assert!(t < DEADLINE, "one call took {t:?}");

    let (_e, mut rt) = HotEngine::start(&compile_source(&copies(4)).unwrap(), "gain").unwrap();
    assert_eq!(rt.process_f32(1.0), 4.0);
    let used = rt.last_fuel_used();
    // Five copies of 4096 leaves, each at least a load and a store.
    assert!(used > 5 * 2 * 4096 && used < RT_FUEL / 4, "{used}");
}

/// DEC-1225-10: an operation run by a host helper is charged its own cost, so
/// a short loop of them traps. Each of these fits the budget at one unit per
/// instruction.
#[test]
fn a_loop_of_costly_operations_is_charged_by_cost() {
    let loops = [
        // Float remainder across the whole exponent range (`fmod`).
        (3_000, "let big: f32 = x * 3.0e38; let t: f32 = x * 1.0e-44; let mut a: f32 = 0.0;", "a = a + big % t;", "a"),
        // 128-bit division and remainder (`rv_i128_divrem`).
        (10_000, "let n: i128 = 170141183460469231731687303715884105000; let d: i128 = (x as i128) + 2; let mut a: i128 = 0;", "a = n / d; a = n % d;", "x"),
        // Trigonometry with argument reduction (libm).
        (8_000, "let big: f64 = (x as f64) * 1.0e300; let mut a: f64 = 0.0;", "a = math::sin(big);", "x"),
    ];
    for (turns, decl, op, result) in loops {
        let src = format!("use std::math;\nfn gain(x: f32) -> f32 effects() {{\n    {decl}\n    let mut i: i64 = 0;\n    while i < {turns} {{\n        {op}\n        i = i + 1;\n    }}\n    return {result};\n}}\n");
        let (mut e, mut rt) = HotEngine::start(&compile_source(OK).unwrap(), "gain").unwrap();
        e.update(&compile_source(&src).unwrap()).unwrap();
        rt.poll();
        assert_eq!(rt.process_f32(1.0), 0.5, "{op}: not rolled back");
        assert_exhausted_by(rt.last_fuel_used() - OK_FUEL, RT_FUEL, 600);
    }
}

/// V2-G9: a spinning entry burns one call's budget of fuel, whatever the
/// host's clock; a straight-line edit then burns its own size.
#[test]
fn a_rolled_back_call_counts_the_fuel_of_both_attempts() {
    // V2-G10: the work of a call is the trapping attempt plus its re-run.
    let spin = "fn gain(x: f32) -> f32 effects() {\n    let mut i: i64 = 0;\n    while i >= 0 {\n        i = i + 0;\n    }\n    return x;\n}\n";
    let (mut e, mut rt) = HotEngine::start(&compile_source(OK).unwrap(), "gain").unwrap();
    assert_eq!(rt.process_f32(1.0), 0.5);
    assert_eq!(rt.last_fuel_used(), OK_FUEL);
    e.update(&compile_source(spin).unwrap()).unwrap();
    rt.poll();
    assert_eq!(
        rt.process_f32(1.0),
        0.5,
        "rolled back to the previous version"
    );
    // Both attempts are counted.
    assert_exhausted(rt.last_fuel_used() - OK_FUEL, RT_FUEL);
}

#[test]
fn a_spinning_edit_burns_one_budget_of_fuel() {
    let spin = "fn gain(x: f32) -> f32 effects() {\n    let mut i: i64 = 0;\n    while i >= 0 {\n        i = i + 0;\n    }\n    return x;\n}\n";
    let (mut e, mut rt) = HotEngine::start(&compile_source(spin).unwrap(), "gain").unwrap();
    assert_eq!(rt.process_f32(1.0), 0.0, "nothing to roll back to");
    assert_exhausted(rt.last_fuel_used(), RT_FUEL);
    e.update(&compile_source(OK).unwrap()).unwrap();
    rt.poll();
    assert_eq!(rt.process_f32(1.0), 0.5);
    // No loop: the function entry is the whole charge.
    assert_eq!(rt.last_fuel_used(), OK_FUEL);
}

/// V2-G10: when the re-run after rollback traps too, the call is bounded by
/// two attempts (`RT_FUEL_MAX_PER_CALL`), outputs 0 and never retries again.
#[test]
fn a_call_whose_rerun_also_traps_is_bounded_by_two_attempts() {
    use ravum_lang_jit::hot::RT_FUEL_MAX_PER_CALL;
    let spin = |t: &str| {
        format!("fn gain(x: {t}) -> {t} effects() {{\n    let mut i: i64 = 0;\n    while i >= 0 {{\n        i = i + 0;\n    }}\n    return x;\n}}\n")
    };
    let spin2 = |t: &str| spin(t).replace("i + 0", "i + 0 + 0");
    for t in ["f32", "f64"] {
        let (mut e, mut rt) = HotEngine::start(&compile_source(&spin(t)).unwrap(), "gain").unwrap();
        e.update(&compile_source(&spin2(t)).unwrap()).unwrap();
        rt.poll();
        let y = if t == "f32" {
            rt.process_f32(1.0) as f64
        } else {
            rt.process_f64(1.0)
        };
        assert_eq!(y, 0.0, "{t}: both attempts trapped");
        // Two attempts, no third.
        let used = rt.last_fuel_used();
        assert!(
            used <= RT_FUEL_MAX_PER_CALL && used > RT_FUEL_MAX_PER_CALL - 2 * SPIN_STEP,
            "{t}: {used}"
        );
        assert_eq!(RT_FUEL_MAX_PER_CALL, 2 * RT_FUEL);
    }
}

/// V2-G10 with state (HR-1.5): both attempts trap, the state is the one
/// before the call, and the fuel is the sum of the two attempts.
#[test]
fn a_dsp_call_whose_rerun_also_traps_keeps_its_state() {
    let src = |extra: &str| {
        format!("struct State {{\n    z: f32,\n}}\n\nfn process_sample(state: &mut State, input: f32) -> f32 effects() {{\n    state.z = state.z + 1.0;\n    let mut i: i64 = 0;\n    while i >= 0 {{\n        i = i + 0{extra};\n    }}\n    return state.z;\n}}\n")
    };
    let (mut e, mut rt) =
        HotEngine::start(&compile_source(&src("")).unwrap(), "process_sample").unwrap();
    let before = rt.state_words().to_vec();
    e.update(&compile_source(&src(" + 0")).unwrap()).unwrap();
    rt.poll();
    assert_eq!(rt.process_sample(0.5), 0.0);
    assert_eq!(
        rt.state_words(),
        &before[..],
        "state restored after both traps"
    );
    let used = rt.last_fuel_used();
    assert!(
        used <= 2 * RT_FUEL && used > 2 * (RT_FUEL - SPIN_STEP),
        "{used}"
    );
}

/// `set_fuel_budget` refuses a budget whose two-attempt total cannot be
/// represented (checked on the host side, outside the audio callback).
#[test]
#[should_panic(expected = "the total of two attempts must fit a u64")]
fn a_fuel_budget_whose_total_overflows_is_refused() {
    let (_e, mut rt) = HotEngine::start(&compile_source(OK).unwrap(), "gain").unwrap();
    rt.set_fuel_budget(u64::MAX / 2 + 1);
}
