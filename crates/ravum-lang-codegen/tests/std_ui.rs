use ravum_lang_codegen::{generate, GenOptions};
use ravum_lang_sema::facts::{CheckOptions, CheckedProgram, Profile};
use ravum_lang_sema::reload::reload_contract;
use ravum_lang_sema::{check, syntax};
use ravum_lang_syntax::parser::parse_file;
use ravum_lang_syntax::source::SourceMap;
use std::sync::atomic::{AtomicU64, Ordering};

fn check_source(source: &str) -> CheckedProgram {
    let mut sources = SourceMap::new();
    let file = sources.add("main.rv", source);
    let parsed = parse_file(file, source);
    assert!(
        !parsed.diags.has_errors(),
        "{}",
        parsed.diags.render(&sources)
    );
    let result = check(
        &parsed.program,
        &sources,
        &CheckOptions {
            profile: Profile::Core,
            edition: syntax::LANGUAGE_EDITION.to_string(),
        },
    );
    assert!(
        !result.diags.has_errors(),
        "{}",
        result.diags.render(&sources)
    );
    result.checked.expect("checked program")
}

fn compile_source(source: &str, options: &GenOptions) -> String {
    generate(&check_source(source), options).expect("generated Rust")
}

struct RunOutput {
    stdout: String,
    stderr: String,
    code: i32,
}

fn rustc_run(rust: &str, label: &str) -> RunOutput {
    rustc_run_with_input(rust, label, "")
}

fn rustc_run_with_input(rust: &str, label: &str, input: &str) -> RunOutput {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "ravum-ui-e2e-{}-{label}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("program.rs");
    let binary = dir.join(if cfg!(windows) {
        "program.exe"
    } else {
        "program"
    });
    std::fs::write(&source, rust).unwrap();
    let rustc = std::env::var("RAVUM_RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let compiled = std::process::Command::new(rustc)
        .args([
            "--edition",
            "2021",
            "-C",
            "overflow-checks=on",
            "-A",
            "warnings",
        ])
        .arg("-o")
        .arg(&binary)
        .arg(&source)
        .output()
        .expect("rustc");
    assert!(
        compiled.status.success(),
        "{label}: {}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    use std::io::Write;
    let mut child = std::process::Command::new(&binary)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("generated binary");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let run = child.wait_with_output().expect("generated binary");
    let _ = std::fs::remove_dir_all(&dir);
    RunOutput {
        stdout: String::from_utf8_lossy(&run.stdout).to_string(),
        stderr: String::from_utf8_lossy(&run.stderr).to_string(),
        code: run.status.code().unwrap_or(-1),
    }
}

#[test]
fn publication_emits_the_canonical_snapshot_and_wrappers() {
    let source = r#"
use std::ui;
use std::io;

fn main() effects(ui, alloc, io) {
    let root: NodeId = ui::node(7);
    ui::emit_begin(root);
    ui::emit_dir(root, 0);
    ui::emit_len(root, 1, 2, 1.5);
    ui::emit_style(root, 3, -0.0);
    ui::emit_text(root, "é\n\"");
    let child: NodeId = ui::node(8);
    ui::emit_begin(child);
    ui::emit_style(child, 4, 1.0);
    ui::emit_style(child, 5, 0.0);
    ui::emit_end(child);
    ui::emit_end(root);
    let retired: bool = ui::retire(child);
    drop(retired);
    io::print(&ui::snapshot());
}
"#;
    let rust = compile_source(source, &GenOptions::default());
    for fragment in [
        "pub struct NodeId(u64);",
        "crate::rv_ui_node(7u64)",
        "crate::rv_ui_emit_begin(root)",
        "crate::rv_ui_emit_dir(root, 0u32)",
        "crate::rv_ui_emit_len(root, 1u32, 2u32, 1.5f32)",
        "crate::rv_ui_emit_style(child, 4u32, 1.0f32)",
        "crate::rv_ui_emit_text(root, \"é\\n\\\"\")",
        "crate::rv_ui_emit_end(root)",
        "crate::rv_ui_snapshot()",
        "crate::rv_ui_reset();",
        "crate::rv_ui_finish();",
    ] {
        assert!(rust.contains(fragment), "missing {fragment:?}");
    }
    let run = rustc_run(&rust, "snapshot");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stderr.is_empty(), "{}", run.stderr);
    assert_eq!(
        run.stdout,
        concat!(
            "ui-events-v1\n",
            "begin 7\n",
            "dir 7 0\n",
            "len 7 1 2 3fc00000\n",
            "style 7 3 80000000\n",
            "text 7 4 \"é\\n\\\"\"\n",
            "begin 8\n",
            "style 8 4 3f800000\n",
            "style 8 5 00000000\n",
            "end 8\n",
            "end 7\n",
        )
    );
}

#[test]
fn stale_handles_panic_with_the_fixed_ui_message() {
    let source = r#"
use std::ui;
fn main() effects(ui, alloc) {
    let stale: NodeId = ui::node(1);
    let retired: bool = ui::retire(stale);
    drop(retired);
    let live: NodeId = ui::node(2);
    drop(live);
    ui::emit_begin(stale);
}
"#;
    let run = rustc_run(&compile_source(source, &GenOptions::default()), "stale");
    assert_eq!(run.code, 1);
    assert_eq!(run.stderr, "panic: ui: stale node handle\n");
}

#[test]
fn generated_main_finish_rejects_an_unbalanced_tree() {
    let source = r#"
use std::ui;
fn main() effects(ui, alloc) {
    let root: NodeId = ui::node(1);
    ui::emit_begin(root);
}
"#;
    let run = rustc_run(
        &compile_source(source, &GenOptions::default()),
        "unbalanced",
    );
    assert_eq!(run.code, 1);
    assert_eq!(run.stderr, "panic: ui: unbalanced UI event stack\n");
}

#[test]
fn test_runner_resets_the_queue_between_tests() {
    let source = r#"
use std::ui;
test fn a_first() effects(ui, alloc) {
    let root: NodeId = ui::node(1);
    ui::emit_begin(root);
    ui::emit_end(root);
}
test fn b_second() effects(ui, alloc) {
    let root: NodeId = ui::node(1);
    ui::emit_begin(root);
    ui::emit_end(root);
}
fn main() {}
"#;
    let options = GenOptions {
        test_mode: true,
        ..Default::default()
    };
    let run = rustc_run(&compile_source(source, &options), "test-reset");
    assert_eq!(run.code, 0, "{}", run.stdout);
    assert!(run.stdout.contains("2 passed; 0 failed"), "{}", run.stdout);
}

#[test]
fn reload_transactions_reset_and_finish_the_ui_queue_per_event() {
    let source = r#"
use std::ui;
struct State { count: i64 }
fn init() -> State effects(alloc) { State { count: 0 } }
fn step(state: State, line: String) -> State effects(ui, alloc) {
    drop(line);
    let root: NodeId = ui::node(1);
    ui::emit_begin(root);
    ui::emit_end(root);
    State { count: state.count + 1 }
}
fn main() {}
"#;
    let checked = check_source(source);
    let contract = reload_contract(&checked).expect("reload contract");
    let rust = generate(
        &checked,
        &GenOptions {
            reload: Some(contract),
            ..Default::default()
        },
    )
    .unwrap();
    let run = rustc_run_with_input(&rust, "reload-ui", "init\nstep x\nstep x\nquit\n");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stderr.is_empty(), "{}", run.stderr);
    assert_eq!(
        run.stdout.matches("\u{1}rvr ok").count(),
        3,
        "{}",
        run.stdout
    );
    assert!(!run.stdout.contains("panic"), "{}", run.stdout);
}

#[test]
fn test_runner_finish_reports_unbalanced_tests() {
    let source = r#"
use std::ui;
test fn open_tree() effects(ui, alloc) {
    let root: NodeId = ui::node(1);
    ui::emit_begin(root);
}
fn main() {}
"#;
    let options = GenOptions {
        test_mode: true,
        ..Default::default()
    };
    let run = rustc_run(&compile_source(source, &options), "test-finish");
    assert_eq!(run.code, 1);
    assert!(
        run.stdout
            .contains("panicked: ui: unbalanced UI event stack"),
        "{}",
        run.stdout
    );
}
