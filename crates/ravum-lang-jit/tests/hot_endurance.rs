//! Seeded resilience campaign of the hot-swap engine: events flow while
//! versions are published, refused, withdrawn, rolled back and migrated. A
//! Rust model checks every sample: no invalid version ever runs, and every
//! event is applied exactly once.
//!
//! Long campaign (100 000 events, 1 000 swaps per entry kind):
//! `cargo test --release -p ravum-lang-jit --test hot_endurance -- --ignored
//! --nocapture`. `RAVUM_ENDURANCE_SEED` changes the seed.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::RunOutcome;
use ravum_lang_ir::ir::Module;
use ravum_lang_jit::hot::{HotEngine, Refusal};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Edit {
    /// Another body, same schema.
    Compatible,
    /// The other schema, through `migrate`.
    Migrate,
    /// The other schema without `migrate`: refused.
    NoMigrate,
    /// `migrate` faults: refused at the safepoint.
    TrappingMigrate,
    /// Faults after writing the state: state restored.
    TrappingBody,
    /// Superseded while compiling.
    Stale,
    /// Published, then taken back before the safepoint.
    Withdrawn,
    /// Replaced by a later publication before the safepoint.
    Burst,
}

const EDITS: [Edit; 8] = [
    Edit::Compatible,
    Edit::Migrate,
    Edit::NoMigrate,
    Edit::TrappingMigrate,
    Edit::TrappingBody,
    Edit::Stale,
    Edit::Withdrawn,
    Edit::Burst,
];

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % n
    }
}

/// The DSP entry: `n` counts the calls, `sum` the inputs, and the output
/// names the version that ran.
const DSP: (&str, &str) = (
    "process_sample",
    "fn process_sample(state: &mut State, input: f32) -> f32 effects() {
    state.n = state.n + 1;
    state.sum = state.sum + (input as i64);
    TRAP
    return ((state.n % 1000) * 1000 + TAG) as f32;
}
",
);

/// The same event applied through the UI entry, which also checks its key.
const HOST: (&str, &str) = (
    "run",
    "fn run(state: &mut State, op: u64, key: u64, value: f32) -> () effects() {
    state.n = state.n + 1;
    state.sum = state.sum + (key as i64);
    TRAP
}
",
);

/// `wide` selects the schema; `from` adds a `migrate` from the other one.
fn module(entry: (&str, &str), wide: bool, from: bool, tag: i64, trap: [bool; 2]) -> Module {
    let fields = |wide: bool| {
        if wide {
            "n: i64, sum: i64, extra: i64"
        } else {
            "n: i64, sum: i64"
        }
    };
    let extra = if wide { ", extra: 7" } else { "" };
    let fault = |on: bool| {
        if on {
            "let zero: i64 = 0;\n    let stop: i64 = 1 / zero;"
        } else {
            ""
        }
    };
    let mut source = format!(
        "struct State {{ {} }}\nfn init() -> State effects() {{ \
         return State {{ n: 0, sum: 0{extra} }}; }}\n",
        fields(wide)
    );
    if from {
        source += &format!(
            "struct Before {{ {} }}\nfn migrate(old: Before) -> State effects() {{\n    {}\n    \
             return State {{ n: old.n, sum: old.sum{extra} }};\n}}\n",
            fields(!wide),
            fault(trap[0])
        );
    }
    source += &entry
        .1
        .replace("TRAP", fault(trap[1]))
        .replace("TAG", &tag.to_string());
    source += "fn main() -> () effects() {}\n";
    compile_source(&source).unwrap_or_else(|e| panic!("{e:?}\n{source}"))
}

#[derive(Clone, Copy)]
struct Active {
    wide: bool,
    tag: i64,
    traps: bool,
}

#[derive(Default, Debug)]
struct Stats {
    events: u64,
    swaps: u64,
    adopted: u64,
    migrated: u64,
    refused: u64,
    rolled_back: u64,
    faults: u64,
    withdrawn: u64,
    max_modules: usize,
}

/// Process resources (Linux): RSS in KiB, descriptors, threads, mappings.
fn resources() -> Option<[u64; 4]> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let field = |name: &str| -> Option<u64> {
        let line = status.lines().find(|l| l.starts_with(name))?;
        line.split_whitespace().nth(1)?.parse().ok()
    };
    Some([
        field("VmRSS:")?,
        std::fs::read_dir("/proc/self/fd").ok()?.count() as u64,
        field("Threads:")?,
        std::fs::read_to_string("/proc/self/maps")
            .ok()?
            .lines()
            .count() as u64,
    ])
}

/// One session of `swaps` edits with `per_swap` events each. Returns the
/// resources after a tenth of the session and at its end.
fn campaign(
    entry: (&'static str, &'static str),
    seed: u64,
    swaps: u64,
    per_swap: u64,
) -> (Stats, Option<[[u64; 4]; 2]>) {
    let dsp = entry == DSP;
    let mut rng = Rng(seed);
    let mut active = Active {
        wide: false,
        tag: 0,
        traps: false,
    };
    // What the runner returns to if `active` traps (DSP only).
    let mut previous: Option<Active> = None;
    let start = module(entry, false, false, 0, [false; 2]);
    let (mut engine, mut runner) = HotEngine::start(&start, entry.0).unwrap();
    let (mut n, mut sum, mut key) = (0i64, 0i64, 0u64);
    let mut stats = Stats::default();
    let mut warm = None;
    for swap in 1..=swaps {
        let edit = EDITS[rng.below(EDITS.len() as u64) as usize];
        let tag = (swap % 997 + 1) as i64;
        let other = !active.wide;
        let mut next = None;
        match edit {
            Edit::Compatible => {
                let m = module(entry, active.wide, false, tag, [false; 2]);
                assert!(!engine.update(&m).unwrap().migration_pending);
                next = Some((active.wide, false));
            }
            Edit::Migrate => {
                let m = module(entry, other, true, tag, [false; 2]);
                assert!(engine.update(&m).unwrap().migration_pending);
                next = Some((other, false));
            }
            Edit::NoMigrate => {
                let m = module(entry, other, false, tag, [false; 2]);
                assert!(matches!(
                    engine.update(&m),
                    Err(Refusal::StateSchemaChanged { .. })
                ));
                stats.refused += 1;
            }
            Edit::TrappingMigrate => {
                let m = module(entry, other, true, tag, [true, false]);
                assert!(engine.update(&m).unwrap().migration_pending);
                assert!(runner.poll_event().refused, "swap {swap}");
                assert!(engine.collect_migration().is_err());
                stats.refused += 1;
            }
            Edit::TrappingBody => {
                let wide = if rng.below(2) == 0 {
                    other
                } else {
                    active.wide
                };
                let m = module(entry, wide, wide != active.wide, tag, [false, true]);
                engine.update(&m).unwrap();
                next = Some((wide, true));
            }
            Edit::Stale => {
                let m = module(entry, active.wide, false, tag, [false; 2]);
                assert!(engine.update_if(&m, || false).is_err());
                stats.refused += 1;
            }
            Edit::Withdrawn => {
                let m = module(entry, other, true, tag, [false; 2]);
                engine.update(&m).unwrap();
                assert!(engine.withdraw());
                stats.withdrawn += 1;
            }
            Edit::Burst => {
                let first = module(entry, active.wide, false, 998, [false; 2]);
                engine.update(&first).unwrap();
                let m = module(entry, active.wide, false, tag, [false; 2]);
                engine.update(&m).unwrap();
                next = Some((active.wide, false));
            }
        }
        // Events still go to the old version until the safepoint.
        let safepoint = rng.below(per_swap);
        for at in 0..per_swap {
            if at == safepoint {
                let event = runner.poll_event();
                assert_eq!(event.adopted, next.is_some(), "swap {swap} {edit:?}");
                assert!(!event.refused);
                if let Some((wide, traps)) = next {
                    assert_eq!(event.migrated, wide != active.wide, "swap {swap}");
                    stats.adopted += 1;
                    stats.migrated += u64::from(event.migrated);
                    previous = Some(active);
                    active = Active { wide, tag, traps };
                }
                engine.collect_migration().unwrap();
            }
            key += 1;
            stats.events += 1;
            if dsp {
                if active.traps {
                    // The same sample runs again on the previous version.
                    if let Some(old) = previous.take() {
                        active = old;
                        stats.rolled_back += 1;
                    }
                }
                let input = (key % 7) as f32;
                let y = runner.process_sample(input);
                n += 1;
                sum += input as i64;
                assert_eq!(
                    y,
                    ((n % 1000) * 1000 + active.tag) as f32,
                    "swap {swap} {edit:?} event {key}"
                );
            } else {
                let (r, _) = runner.run_host_with_output(1, key, 0.0, engine.messages());
                if active.traps {
                    // Refused whole: the event is reported, not half applied.
                    assert!(!matches!(r, RunOutcome::Value(_)), "{r:?}");
                    stats.faults += 1;
                } else {
                    assert!(matches!(r, RunOutcome::Value(_)), "swap {swap}: {r:?}");
                    n += 1;
                    sum += key as i64;
                }
            }
            let words = runner.state_words();
            assert_eq!(
                (words[0] as i64, words[1] as i64),
                (n, sum),
                "swap {swap} {edit:?} event {key}: lost or doubled update"
            );
            assert_eq!(words.len(), if active.wide { 3 } else { 2 });
        }
        engine.collect();
        // Refused and rolled back versions keep their code until the runner
        // has moved past them; the total must not follow the session length.
        stats.max_modules = stats.max_modules.max(engine.live_modules());
        assert!(
            engine.live_modules() <= 32,
            "swap {swap}: {} modules",
            engine.live_modules()
        );
        stats.swaps += 1;
        if swap == swaps / 10 {
            warm = resources();
        }
    }
    let end = resources();
    (stats, warm.zip(end).map(|(a, b)| [a, b]))
}

fn seed() -> u64 {
    std::env::var("RAVUM_ENDURANCE_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20_261_227)
}

#[test]
fn every_edit_kind_keeps_each_event_applied_once() {
    for entry in [DSP, HOST] {
        let (stats, _) = campaign(entry, seed(), 60, 40);
        assert!(stats.adopted > 0 && stats.migrated > 0 && stats.refused > 0);
    }
}

#[test]
#[ignore = "long: exploratory endurance campaign"]
fn endurance_100k_events_1000_swaps() {
    for entry in [DSP, HOST] {
        let started = std::time::Instant::now();
        let (stats, resources) = campaign(entry, seed(), 1000, 100);
        eprintln!(
            "{}: {stats:?} in {:?}; [rss_kib, fds, threads, mmaps] at 10 % and 100 %: {resources:?}",
            entry.0,
            started.elapsed()
        );
        assert_eq!((stats.events, stats.swaps), (100_000, 1000));
        if let Some([warm, end]) = resources {
            assert!(end[1] <= warm[1], "descriptors grew: {warm:?} {end:?}");
            assert!(end[2] <= warm[2], "threads grew: {warm:?} {end:?}");
            assert!(end[3] <= warm[3] + 64, "mappings grew: {warm:?} {end:?}");
            assert!(end[0] <= warm[0] + 64 * 1024, "RSS grew: {warm:?} {end:?}");
        }
    }
}

/// The code of refused migrations is reclaimed once the runner has adopted two
/// later versions.
#[test]
fn refused_migrations_are_reclaimed_after_later_adoptions() {
    let (mut engine, mut runner) =
        HotEngine::start(&module(DSP, false, false, 0, [false; 2]), DSP.0).unwrap();
    for tag in 1..=20 {
        let broken = module(DSP, true, true, tag, [true, false]);
        engine.update(&broken).unwrap();
        assert!(runner.poll_event().refused);
        assert!(engine.collect_migration().is_err());
    }
    for tag in 1..=3 {
        engine
            .update(&module(DSP, false, false, tag, [false; 2]))
            .unwrap();
        assert!(runner.poll());
        engine.collect();
    }
    assert!(engine.live_modules() <= 6, "{}", engine.live_modules());
}
