//! DSP timing campaign on a simulated cadence, for the JIT runner and the
//! native ABI 3 hosts. Timing tests are `ignored`: they are run by hand, one at
//! a time, in release:
//!
//! `cargo test --release -p ravum-lang-cli --test dsp_realtime_measures -- --ignored --nocapture --test-threads=1`
//!
//! `RV_SECS` sets the seconds per paced series (default 2), `RV_LOAD` the
//! number of busy threads running beside the measured one (default 0).
//! Each result is one JSON line, durations in nanoseconds. No device, no
//! real-time priority: nothing here qualifies hard real-time.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ravum_dsp_harness::pacing::{run_paced, Stats};
use ravum_dsp_harness::{
    allocations_on_this_thread, deallocations_on_this_thread, reset_thread_counters,
};
use ravum_lang_ir::compile_source;
use ravum_lang_jit::hot::{HotEngine, RtRunner};
use ravum_patch_host::{prepare_block3, Block3Host, Block3Module};

const BLOCKS: [usize; 6] = [32, 64, 128, 256, 512, 1024];
const RATES: [u32; 4] = [44_100, 48_000, 96_000, 192_000];
const REPEATS: usize = 200;

/// Gain then first-order IIR; `extra` adds fields, `migrate` a conversion.
fn iir(gain: &str, extra: (&str, &str), migrate: &str) -> String {
    let (field, value) = extra;
    format!(
        "struct State {{ y: f32{field} }}\n{migrate}\n\
         fn init() -> State effects() {{ return State {{ y: 0.0{value} }}; }}\n\
         fn process_sample(state: &mut State, input: f32) -> f32 effects() {{\n    \
         let a: f32 = 0.8;\n    let b: f32 = 0.2;\n    \
         state.y = a * state.y + b * (input * {gain});\n    return state.y;\n}}\n\
         fn main() -> () effects() {{}}\n"
    )
}

/// A 64-tap moving average over a shifted line.
fn fir64() -> String {
    "struct State { z: [f32; 64] }\n\
     fn init() -> State effects() { return State { z: [0.0; 64] }; }\n\
     fn process_sample(state: &mut State, input: f32) -> f32 effects() {\n    \
     let mut carry: f32 = input;\n    let mut sum: f32 = 0.0;\n    \
     for i in 0usize..64usize {\n        let next: f32 = state.z[i];\n        \
     state.z[i] = carry;\n        sum = sum + carry;\n        carry = next;\n    }\n    \
     return sum * 0.015625;\n}\nfn main() -> () effects() {}\n"
        .to_string()
}

/// A state of `len` floats of which each sample reads one.
fn line(len: usize, extra: (&str, &str), migrate: &str) -> String {
    let (field, value) = extra;
    format!(
        "struct State {{ line: [f32; {len}]{field} }}\n{migrate}\n\
         fn init() -> State effects() {{ return State {{ line: [0.5; {len}]{value} }}; }}\n\
         fn process_sample(state: &mut State, input: f32) -> f32 effects() {{\n    \
         return input * state.line[0];\n}}\nfn main() -> () effects() {{}}\n"
    )
}

/// The two schemas of a migration pair; each migrates from the other.
fn pair(source: impl Fn((&str, &str), &str) -> String, carried: &str) -> [String; 2] {
    let fields = carried.split(':').next().unwrap();
    let narrow = format!(
        "struct Old {{ {carried}, n: u32 }}\n\
         fn migrate(old: Old) -> State {{ return State {{ {fields}: old.{fields} }}; }}"
    );
    let wide = format!(
        "struct Old {{ {carried} }}\n\
         fn migrate(old: Old) -> State {{ return State {{ {fields}: old.{fields}, n: 0u32 }}; }}"
    );
    [
        source(("", ""), &narrow),
        source((", n: u32", ", n: 0u32"), &wide),
    ]
}

fn seconds() -> f64 {
    std::env::var("RV_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2.0)
}

fn signal(n: usize) -> Vec<f32> {
    (0..n).map(|i| 0.5 * ((i as f32) * 0.0576).sin()).collect()
}

/// Busy threads for the loaded condition; stopped on drop.
struct Load(Arc<AtomicBool>, Vec<std::thread::JoinHandle<()>>);

impl Load {
    fn start() -> Load {
        let count: usize = std::env::var("RV_LOAD")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let stop = Arc::new(AtomicBool::new(false));
        let threads = (0..count)
            .map(|_| {
                let stop = stop.clone();
                std::thread::spawn(move || {
                    let mut x = 1u64;
                    while !stop.load(Ordering::Relaxed) {
                        x = std::hint::black_box(x.wrapping_mul(6364136223846793005) + 1);
                    }
                })
            })
            .collect();
        report_load("start", count);
        Load(stop, threads)
    }
}

impl Drop for Load {
    fn drop(&mut self) {
        report_load("end", self.1.len());
        self.0.store(true, Ordering::Relaxed);
        for t in self.1.drain(..) {
            let _ = t.join();
        }
    }
}

fn report_load(at: &str, busy: usize) {
    let average = fs::read_to_string("/proc/loadavg").unwrap_or_default();
    println!(
        "{{\"kind\":\"load\",\"at\":\"{at}\",\"busy_threads\":{busy},\"loadavg\":\"{}\"}}",
        average.trim()
    );
}

/// `block` frames at `rate` for [`seconds`], on the deadline grid.
fn paced(label: &str, block: usize, rate: u32, mut process: impl FnMut(&[f32], &mut [f32])) {
    let period = Duration::from_nanos(block as u64 * 1_000_000_000 / u64::from(rate));
    let blocks = (seconds() / period.as_secs_f64()) as u64;
    let input = signal(block);
    let mut output = vec![0.0f32; block];
    let r = run_paced(blocks, period, |_| {
        process(&input, &mut output);
        std::hint::black_box(&output);
    });
    println!(
        "{{\"kind\":\"paced\",\"path\":\"{label}\",\"block\":{block},\"rate\":{rate},\
         \"period\":{},\"processing\":{},\"lateness\":{},\"completion\":{},\
         \"worst_margin\":{},\"overruns\":{},\"allocations\":{},\"deallocations\":{}}}",
        period.as_nanos(),
        r.processing.json(),
        r.lateness.json(),
        r.completion.json(),
        r.worst_margin_ns(period),
        r.overruns,
        r.allocations,
        r.deallocations
    );
}

fn start(source: &str) -> (HotEngine, RtRunner) {
    HotEngine::start(&compile_source(source).unwrap(), "process_sample").unwrap()
}

/// One block as a host runs it: safepoint, then one call per sample.
fn jit_block(runner: &mut RtRunner, input: &[f32], output: &mut [f32]) {
    runner.poll();
    for (o, &x) in output.iter_mut().zip(input) {
        *o = runner.process_sample(x);
    }
}

/// Duration and allocator operations of one call on this thread.
fn timed<T>(call: impl FnOnce() -> T) -> (T, u64, u64, u64) {
    reset_thread_counters();
    let started = Instant::now();
    let value = call();
    let ns = started.elapsed().as_nanos() as u64;
    (
        value,
        ns,
        allocations_on_this_thread(),
        deallocations_on_this_thread(),
    )
}

#[test]
#[ignore = "timing: run alone in release"]
fn jit_paced_blocks() {
    let _load = Load::start();
    for (name, source) in [
        ("jit/iir", iir("2.0", ("", ""), "")),
        ("jit/fir64", fir64()),
    ] {
        let (_engine, mut runner) = start(&source);
        for block in BLOCKS {
            for rate in RATES {
                paced(name, block, rate, |i, o| jit_block(&mut runner, i, o));
            }
        }
    }
}

/// Alternate between two sources, timing the editor update and the safepoint.
/// `continuous` checks the IIR output bit for bit across every replacement.
fn jit_replacements(label: &str, sources: &[String; 2], migrates: bool, continuous: bool) {
    let modules = [
        compile_source(&sources[0]).unwrap(),
        compile_source(&sources[1]).unwrap(),
    ];
    let (mut engine, mut runner) = HotEngine::start(&modules[0], "process_sample").unwrap();
    let input = signal(64);
    let mut output = [0.0f32; 64];
    let mut reference = 0.0f32;
    let (mut editor, mut safepoint) = (Vec::new(), Vec::new());
    let (mut allocations, mut frees, mut diverged) = (0, 0, 0u64);
    for k in 0..REPEATS {
        jit_block(&mut runner, &input, &mut output);
        if continuous {
            for (&x, &y) in input.iter().zip(&output) {
                reference = 0.8 * reference + 0.2 * x;
                diverged += u64::from(reference.to_bits() != y.to_bits());
            }
        }
        let started = Instant::now();
        let update = engine.update(&modules[(k + 1) % 2]).expect("accepted");
        editor.push(started.elapsed().as_nanos() as u64);
        assert_eq!(update.migration_pending, migrates);
        let (event, ns, a, d) = timed(|| runner.poll_event());
        assert!(event.adopted && event.migrated == migrates, "{event:?}");
        safepoint.push(ns);
        allocations += a;
        frees += d;
        engine.collect_migration().unwrap();
    }
    println!(
        "{{\"kind\":\"replacement\",\"path\":\"{label}\",\"editor_update\":{},\"safepoint\":{},\
         \"allocations\":{allocations},\"deallocations\":{frees},\"diverged_samples\":{},\
         \"live_modules\":{}}}",
        Stats::of(&editor).json(),
        Stats::of(&safepoint).json(),
        if continuous { diverged as i64 } else { -1 },
        engine.live_modules()
    );
}

#[test]
#[ignore = "timing: run alone in release"]
fn jit_replacement_cost() {
    let _load = Load::start();
    // Two texts of the same computation, so the output stays comparable.
    let same = [iir("1.0", ("", ""), ""), iir("(1.0 * 1.0)", ("", ""), "")];
    jit_replacements("jit/same-schema", &same, false, true);
    let small = pair(|extra, m| iir("1.0", extra, m), "y: f32");
    jit_replacements("jit/migrate-1-word", &small, true, true);
    for len in [1024, 4000] {
        let large = pair(
            |extra, m| line(len, extra, m),
            &format!("line: [f32; {len}]"),
        );
        jit_replacements(&format!("jit/migrate-{len}-f32"), &large, true, false);
    }
}

/// The two ways a replacement ends on the audio thread with a trap: a looping
/// `process_sample` (rollback) and a looping `migrate` (refusal).
#[test]
#[ignore = "timing: run alone in release"]
fn jit_fault_cost_on_the_audio_thread() {
    let _load = Load::start();
    let good = compile_source(&iir("1.0", ("", ""), "")).unwrap();
    let spin = "let mut k: u64 = 0u64;\n    while k < 100000000u64 { k = k + 1u64; }\n    ";
    let looping = iir("1.0", ("", ""), "")
        .replace("let a: f32 = 0.8;\n", &format!("{spin}let a: f32 = 0.8;\n"));
    let looping = compile_source(&looping).unwrap();
    let migrate = format!(
        "struct Old {{ y: f32 }}\nfn migrate(old: Old) -> State {{\n    {spin}\
         return State {{ y: old.y, n: 0u32 }};\n}}"
    );
    let refused = compile_source(&iir("1.0", (", n: u32", ", n: 0u32"), &migrate)).unwrap();
    let (mut engine, mut runner) = HotEngine::start(&good, "process_sample").unwrap();
    let (mut rollback, mut refusal) = (Vec::new(), Vec::new());
    let (mut allocations, mut frees) = (0, 0);
    for _ in 0..REPEATS {
        engine.update(&looping).unwrap();
        assert!(runner.poll());
        let (y, ns, a, d) = timed(|| runner.process_sample(0.5));
        assert!(y.is_finite());
        rollback.push(ns);
        allocations += a;
        frees += d;
        engine.collect();
        engine.update(&refused).unwrap();
        let (event, ns, a, d) = timed(|| runner.poll_event());
        assert!(event.refused, "{event:?}");
        refusal.push(ns);
        allocations += a;
        frees += d;
        engine.collect_migration().expect_err("refused");
    }
    println!(
        "{{\"kind\":\"fault\",\"path\":\"jit\",\"rollback_call\":{},\"refused_migrate_poll\":{},\
         \"allocations\":{allocations},\"deallocations\":{frees}}}",
        Stats::of(&rollback).json(),
        Stats::of(&refusal).json()
    );
}

/// Block time against state size: the runner saves the state before each call.
#[test]
#[ignore = "timing: run alone in release"]
fn jit_state_size_cost() {
    let _load = Load::start();
    for len in [1, 256, 1024, 4000] {
        let (_engine, mut runner) = start(&line(len, ("", ""), ""));
        let input = signal(64);
        let mut output = [0.0f32; 64];
        let samples: Vec<u64> = (0..500)
            .map(|_| timed(|| jit_block(&mut runner, &input, &mut output)).1)
            .collect();
        println!(
            "{{\"kind\":\"state_size\",\"path\":\"jit\",\"state_bytes\":{},\"block\":64,\
             \"processing\":{}}}",
            len * 4,
            Stats::of(&samples).json()
        );
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ravum-dsp-measure-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    dir
}

/// `ravum-lang build --release --emit dsp-block` of `source`; without
/// `--release` the block is built at `opt-level=0`.
fn build(name: &str, source: &str) -> PathBuf {
    let package = scratch(name);
    fs::write(
        package.join("ravum.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n"),
    )
    .unwrap();
    fs::write(package.join("src/main.rv"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(["build", "--release", "--emit", "dsp-block", "."])
        .current_dir(&package)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    PathBuf::from(
        stdout
            .lines()
            .find_map(|l| l.strip_prefix("built: "))
            .expect("built: line")
            .trim(),
    )
}

fn load(path: &Path) -> Arc<Block3Module> {
    prepare_block3(path).unwrap()
}

#[test]
#[ignore = "timing: run alone in release"]
fn native_paced_blocks() {
    let modules = [
        ("native/iir", load(&build("iir", &iir("2.0", ("", ""), "")))),
        ("native/fir64", load(&build("fir", &fir64()))),
    ];
    let _load = Load::start();
    for (name, module) in modules {
        let mut host = Block3Host::new(module).unwrap();
        for block in BLOCKS {
            for rate in RATES {
                paced(name, block, rate, |i, o| {
                    host.process(i, o);
                });
            }
        }
    }
}

/// `Block3Host::replace` on the caller's thread, alternating two modules.
fn native_replace(label: &str, sources: &[String; 2], names: [&str; 2]) {
    let modules = [
        load(&build(names[0], &sources[0])),
        load(&build(names[1], &sources[1])),
    ];
    let mut host = Block3Host::new(modules[0].clone()).unwrap();
    let samples: Vec<u64> = (0..REPEATS)
        .map(|k| {
            let next = modules[(k + 1) % 2].clone();
            let started = Instant::now();
            drop(host.replace(next).expect("accepted"));
            started.elapsed().as_nanos() as u64
        })
        .collect();
    println!(
        "{{\"kind\":\"replacement\",\"path\":\"{label}\",\"state_bytes\":{},\"replace\":{}}}",
        modules[0].layout().size,
        Stats::of(&samples).json()
    );
}

/// A crossfaded replacement: blocks during the fade, and the largest step of
/// the output during the fade against the largest step before it.
fn native_crossfade(first: &Path, second: &Path) {
    let modules = [load(first), load(second)];
    let mut host = Block3Host::new(modules[0].clone()).unwrap();
    let input = signal(256 * 64);
    let mut output = vec![0.0f32; input.len()];
    let (mut replace, mut steady, mut fading) = (Vec::new(), Vec::new(), Vec::new());
    let (mut allocations, mut frees) = (0, 0);
    let (mut fade_step, mut steady_step) = (0.0f32, 0.0f32);
    for k in 0..REPEATS {
        let mut last = 0.0f32;
        for (b, (i, o)) in input.chunks(64).zip(output.chunks_mut(64)).enumerate() {
            if b == 128 {
                let next = modules[(k + 1) % 2].clone();
                let started = Instant::now();
                host.replace_with_fade(next, 256).expect("accepted");
                replace.push(started.elapsed().as_nanos() as u64);
            }
            let in_fade = host.fade_remaining() > 0;
            let (_, ns, a, d) = timed(|| host.process(i, o));
            allocations += a;
            frees += d;
            for &y in o.iter() {
                let step = (y - last).abs();
                if in_fade {
                    fade_step = fade_step.max(step);
                } else if b > 32 {
                    steady_step = steady_step.max(step);
                }
                last = y;
            }
            if in_fade { &mut fading } else { &mut steady }.push(ns);
        }
        assert!(
            host.collect(),
            "the finished fade is released by the caller"
        );
    }
    println!(
        "{{\"kind\":\"crossfade\",\"path\":\"native/iir\",\"frames\":256,\"block\":64,\
         \"replace\":{},\"steady_block\":{},\"fade_block\":{},\"allocations\":{allocations},\
         \"deallocations\":{frees},\"max_step_fade\":{fade_step},\"max_step_steady\":{steady_step}}}",
        Stats::of(&replace).json(),
        Stats::of(&steady).json(),
        Stats::of(&fading).json()
    );
}

#[test]
#[ignore = "timing: run alone in release"]
fn native_replacement_cost() {
    let gain2 = build("gaintwo", &iir("2.0", ("", ""), ""));
    let gain1 = build("gainone", &iir("1.0", ("", ""), ""));
    let _load = Load::start();
    let same = [iir("2.0", ("", ""), ""), iir("1.0", ("", ""), "")];
    native_replace("native/same-schema", &same, ["samea", "sameb"]);
    let small = pair(|extra, m| iir("1.0", extra, m), "y: f32");
    native_replace("native/migrate-1-word", &small, ["smalla", "smallb"]);
    let large = pair(|extra, m| line(144_000, extra, m), "line: [f32; 144000]");
    native_replace("native/migrate-144000-f32", &large, ["largea", "largeb"]);
    native_crossfade(&gain2, &gain1);
}
