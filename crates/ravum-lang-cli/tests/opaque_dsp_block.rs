use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use ravum_dsp_harness::{
    allocations_on_this_thread, deallocations_on_this_thread, reset_thread_counter,
};
use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_dsp, DEFAULT_STEPS};
use ravum_lang_jit::hot::HotEngine;
use ravum_patch_host::{prepare_opaque_block, OpaqueBlock, OpaqueEditor, PreparedOpaqueBlock};
use ravum_protocol::{BuildContextId, BuildOutput, DiagnosticSet, RejectReason, SnapshotId};

const FRAMES: usize = 64;
const SOURCE: &str = r#"
struct Filter { gain: f32, enabled: bool }
struct State { taps: [f32; 4], filter: Filter }
fn init() -> State effects() {
    return State { taps: [1.0, 0.0, 0.0, 0.0], filter: Filter { gain: 0.5, enabled: true } };
}
fn process_sample(state: &mut State, input: f32) -> f32 effects() {
    let y: f32 = INPUT_GAIN * input * state.filter.gain + state.taps[0] * 0.5;
    state.taps[0] = y;
    return y;
}
fn main() -> () effects() {}
"#;

fn project(name: &str, source: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("ravum-dsp3-{}-{name}", std::process::id()));
    fs::create_dir_all(path.join("src")).unwrap();
    fs::write(
        path.join("ravum.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n"),
    )
    .unwrap();
    fs::write(path.join("src/main.rv"), source).unwrap();
    path
}

fn cli(path: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(arguments)
        .current_dir(path)
        .output()
        .unwrap()
}

fn build(name: &str, source: &str) -> BuildOutput {
    let package = project(name, source);
    let output = cli(&package, &["build", "--emit", "dsp-block", "."]);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        output.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let path = stdout
        .lines()
        .find_map(|line| line.strip_prefix("built: "))
        .unwrap();
    let meta: serde_json::Value =
        serde_json::from_slice(&fs::read(format!("{path}.build.json")).unwrap()).unwrap();
    let snapshot = SnapshotId::new(meta["source_digest"].as_str().unwrap());
    BuildOutput {
        schema_version: 1,
        artifact_path: path.into(),
        artifact_id: load_path(Path::new(path)).artifact_id.clone(),
        source_snapshot_id: snapshot.clone(),
        build_context_id: BuildContextId::new(meta["identity"].as_str().unwrap()),
        tool: "rustc".into(),
        tool_version: meta["rustc"].as_str().unwrap().into(),
        target: "host".into(),
        flags: vec!["--emit=dsp-block".into()],
        build_ms: 0,
        cached_build: false,
        diagnostics: DiagnosticSet {
            schema_version: 1,
            source_snapshot_id: snapshot,
            tool: "ravum-lang".into(),
            tool_version: env!("CARGO_PKG_VERSION").into(),
            diagnostics: Vec::new(),
        },
    }
}

fn load(build: &BuildOutput) -> PreparedOpaqueBlock {
    load_path(Path::new(&build.artifact_path))
}

fn load_path(path: &Path) -> PreparedOpaqueBlock {
    // SAFETY: this is the trusted compiler's artifact built from our fixture.
    unsafe { prepare_opaque_block(path) }.unwrap()
}

fn evidence(build: &BuildOutput) -> Result<ravum_protocol::EvidenceRecord, RejectReason> {
    // SAFETY: build is produced by the trusted compiler from a test fixture.
    unsafe { ravum_dsp_harness::evidence::opaque_block_evidence(build) }
}

fn update(editor: &mut OpaqueEditor, build: &BuildOutput) -> Result<(), RejectReason> {
    let evidence = evidence(build)?;
    editor.update(
        load(build),
        build,
        Some(&evidence),
        &build.source_snapshot_id,
    )
}

#[test]
fn opaque_state_matches_jit_and_interpreter_bit_for_bit() {
    let source = SOURCE.replace("INPUT_GAIN", "1.0f32");
    let module = compile_source(&source).unwrap();
    let artifact = build("opaque-signals", &source);
    for seed in 0..10 {
        let input = std::array::from_fn::<_, FRAMES, _>(|i| {
            (((i * 17 + seed * 7) % 31) as f32 - 15.0) / 16.0
        });
        let mut block = OpaqueBlock::start(load(&artifact)).unwrap();
        let (_engine, mut jit) = HotEngine::start(&module, "process_sample").unwrap();
        let interpreted = run_dsp(
            &module,
            Some("init"),
            "process_sample",
            &input,
            DEFAULT_STEPS,
        )
        .unwrap();
        let mut native = [0.0; FRAMES];
        assert_eq!(block.process(&input, &mut native), FRAMES);
        for ((sample, native), interpreted) in input.into_iter().zip(native).zip(interpreted) {
            assert_eq!(native.to_bits(), interpreted.to_bits(), "signal {seed}");
            assert_eq!(
                native.to_bits(),
                jit.process_sample(sample).to_bits(),
                "signal {seed}"
            );
        }
    }
}

#[test]
fn same_digest_swaps_keep_state_without_callback_allocation() {
    let v1 = SOURCE.replace("INPUT_GAIN", "1.0f32");
    let v2 = SOURCE.replace("INPUT_GAIN", "2.0f32");
    let first = build("opaque-swap-first", &v1);
    let second = build("opaque-swap-second", &v2);
    let active = load(&first);
    let digest = active.schema().to_owned();
    let layout = active.layout();
    let (mut editor, mut runner) = OpaqueBlock::start(active).unwrap().split();
    let input = [0.125; FRAMES];
    let mut output = [0.0; FRAMES];
    let mut expected = 1.0f32;
    let mut gain = 1.0f32;
    for index in 0..10_000 {
        if index != 0 && index % 480 == 0 {
            let build = if gain == 1.0 { &second } else { &first };
            let next = load(build);
            assert_eq!(next.schema(), digest);
            assert_eq!(next.layout(), layout);
            update(&mut editor, build).unwrap();
            gain = if gain == 1.0 { 2.0 } else { 1.0 };
        }
        reset_thread_counter();
        let frames = runner.process(&input, &mut output);
        let allocations = allocations_on_this_thread();
        let frees = deallocations_on_this_thread();
        assert_eq!((frames, allocations, frees), (FRAMES, 0, 0));
        for value in output {
            expected = gain * input[0] * 0.5 + expected * 0.5;
            assert_eq!(value.to_bits(), expected.to_bits());
        }
    }
}

#[test]
fn heap_owning_opaque_state_is_rejected_by_the_checker() {
    let source = SOURCE
        .replace("INPUT_GAIN", "1.0f32")
        .replace("taps: [f32; 4]", "taps: [f32; 4], text: String")
        .replace(
            "taps: [1.0, 0.0, 0.0, 0.0]",
            "taps: [1.0, 0.0, 0.0, 0.0], text: String::new()",
        )
        .replace(
            "fn init() -> State effects()",
            "fn init() -> State effects(alloc)",
        );
    let package = project("opaque-heap", &source);
    let output = cli(&package, &["check", "--dsp-block", "."]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("E-DSP-STATE-TYPE"));
}

#[test]
fn migration_adopts_new_state_or_preserves_the_active_block_on_trap() {
    let original = SOURCE.replace("INPUT_GAIN", "1.0f32");
    let upgrade = original
        .replace(
            "taps: [f32; 4], filter: Filter",
            "taps: [f32; 4], filter: Filter, offset: f32",
        )
        .replace("enabled: true } }", "enabled: true }, offset: 0.0 }")
        .replace("return y;", "return y + state.offset;");
    let from = "struct OldState { taps: [f32; 4], filter: Filter }";
    let trapping = format!(
        r#"{upgrade}
{from}
fn migrate(old: OldState) -> State effects(panic) {{ panic("test migration trap") }}
"#
    );
    let migrated = format!(
        r#"{upgrade}
{from}
fn migrate(old: OldState) -> State effects() {{
    return State {{ taps: old.taps, filter: old.filter, offset: 1.0 }};
}}
"#
    );

    let initial = build("opaque-migrate-original", &original);
    let block = OpaqueBlock::start(load(&initial)).unwrap();
    let (mut editor, mut runner) = block.split();
    let trap = build("opaque-migrate-trap", &trapping);
    let good = build("opaque-migrate-success", &migrated);

    let mut render = |sample: f32| {
        let mut out = [0.0];
        reset_thread_counter();
        let frames = runner.process(&[sample], &mut out);
        assert_eq!(
            (
                frames,
                allocations_on_this_thread(),
                deallocations_on_this_thread()
            ),
            (1, 0, 0)
        );
        out[0]
    };

    // HR-1.9: refused while running; the old block and its state go on.
    assert_eq!(render(1.0), 1.0);
    for artifact in [&trap, &good] {
        assert!(matches!(
            update(&mut editor, artifact),
            Err(RejectReason::LiveStateMigrationRefused { .. })
        ));
    }
    let initial_evidence = evidence(&initial).unwrap();
    assert!(matches!(
        editor.update(
            load(&initial),
            &initial,
            Some(&initial_evidence),
            &SnapshotId::new("stale")
        ),
        Err(RejectReason::StaleBuild { .. })
    ));
    assert_eq!(render(0.0), 0.5);
    assert_eq!(render(0.0), 0.25);

    // Device stopped: exclusive migration, a trap keeping the state.
    let mut block = runner.into_block();
    let replace = |block: &mut OpaqueBlock, artifact: &BuildOutput| {
        let proof = evidence(artifact).unwrap();
        block.replace(
            load(artifact),
            artifact,
            Some(&proof),
            &artifact.source_snapshot_id,
        )
    };
    assert!(matches!(
        replace(&mut block, &trap),
        Err(RejectReason::StateMigrationFailed)
    ));
    let mut out = [0.0];
    block.process(&[0.0], &mut out);
    assert_eq!(out[0], 0.125);
    replace(&mut block, &good).unwrap();
    block.process(&[0.0], &mut out);
    assert_eq!(out[0], 1.0625);
}

/// A block holding `len` samples; with `migrate`, one that migrates from it.
fn large(len: usize, gain: &str) -> String {
    // `rt` wants a literal index, not `len - 1`.
    format!(
        "struct State {{ line: [f32; {len}] }}\n\
         fn init() -> State effects() {{ return State {{ line: [0.5; {len}] }}; }}\n\
         fn process_sample(state: &mut State, input: f32) -> f32 effects() {{\n    \
         return state.line[{}] * {gain};\n}}\nfn main() -> () effects() {{}}\n",
        len - 1
    )
}

fn grown(len: usize, migrate: bool) -> String {
    let from = format!(
        "struct Old {{ line: [f32; {len}] }}\n\
         fn migrate(old: Old) -> State {{ return State {{ line: old.line, n: 1u32 }}; }}\n"
    );
    format!(
        "{}struct State {{ line: [f32; {len}], n: u32 }}\n\
         fn init() -> State effects() {{ return State {{ line: [0.5; {len}], n: 0u32 }}; }}\n\
         fn process_sample(state: &mut State, input: f32) -> f32 effects() {{ return input; }}\n\
         fn main() -> () effects() {{}}\n",
        if migrate { from } else { String::new() }
    )
}

/// HR-1.9: whatever the state size, a live block is never migrated; a state
/// over 64 KiB still swaps live when its schema is unchanged.
#[test]
fn a_live_migration_is_refused_and_a_same_schema_swap_keeps_a_large_state() {
    let first = build("opaque-bound-past", &large(16_385, "1.0"));
    let same = build("opaque-bound-past-same", &large(16_385, "2.0"));
    let next = build("opaque-bound-past-next", &grown(16_385, true));
    let unmigrated = build("opaque-bound-past-none", &grown(16_385, false));
    let (mut editor, mut runner) = OpaqueBlock::start(load(&first)).unwrap().split();
    update(&mut editor, &same).unwrap();
    assert!(matches!(
        update(&mut editor, &next),
        Err(RejectReason::LiveStateMigrationRefused { .. })
    ));
    // Without a matching `migrate`, the schema is the reason.
    assert!(matches!(
        update(&mut editor, &unmigrated),
        Err(RejectReason::StateSchemaChanged { .. })
    ));
    let mut output = [0.0; FRAMES];
    reset_thread_counter();
    runner.process(&[0.0; FRAMES], &mut output);
    assert_eq!(
        (allocations_on_this_thread(), deallocations_on_this_thread()),
        (0, 0)
    );
    assert_eq!(output, [1.0; FRAMES]);
}

#[test]
fn same_digest_implies_the_same_c_layout_for_generated_states() {
    for count in [1, 2, 5, 9] {
        let source = SOURCE
            .replace("taps: [f32; 4], filter: Filter", &format!("taps: [f32; 4], filter: Filter, counter: u32, enabled: bool, padding: [u32; {count}]"))
            .replace("enabled: true } }", &format!("enabled: true }}, counter: 0u32, enabled: false, padding: [0u32; {count}] }}"));
        let first = load(&build(
            &format!("opaque-layout-first-{count}"),
            &source.replace("INPUT_GAIN", "1.0f32"),
        ));
        let second = load(&build(
            &format!("opaque-layout-second-{count}"),
            &source.replace("INPUT_GAIN", "2.0f32"),
        ));
        assert_eq!(first.schema(), second.schema());
        assert_eq!(first.layout(), second.layout());
        assert_eq!(first.layout().size, 32 + 4 * count);
        assert_eq!(first.layout().align, 4);
    }
}

#[test]
fn trapping_initializer_is_rejected_before_native_codegen() {
    let source = SOURCE.replace("INPUT_GAIN", "1.0f32").replace(
        "return State { taps: [1.0",
        "let zero: i32 = 0; let bad: i32 = 1 / zero; return State { taps: [bad as f32",
    );
    let package = project("opaque-init-trap", &source);
    let output = cli(&package, &["check", "--dsp-block", "."]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("E-EFF-PROFILE"));
}
