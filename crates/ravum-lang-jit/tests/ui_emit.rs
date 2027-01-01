//! RFC-STD-UI / IR v1.14: renderer-neutral UI commands agree across engines.

use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run, run_with_output, DEFAULT_STEPS};
use ravum_lang_ir::ir::{Inst, Ty, UiOp};
use ravum_lang_jit::{compile, DEFAULT_FUEL};

const SOURCE: &str = r#"use std::io;
use std::ui;
fn main() -> () effects(io, ui, alloc) {
    let root = ui::node(1);
    let same = ui::node(1);
    io::println(&(same == root).to_string());
    ui::emit_begin(root);
    ui::emit_dir(root, 1);
    ui::emit_len(root, 0, 1, 240.0);
    ui::emit_style(root, 0, 8.0);
    ui::emit_style(root, 4, 1.0);
    let label = String::from("é");
    ui::emit_text(root, label.as_str());
    let child = ui::node(2);
    ui::emit_begin(child);
    ui::emit_text(child, "猫");
    ui::emit_end(child);
    ui::emit_end(root);
    io::print(&ui::snapshot());
    let stale = ui::node(3);
    io::println(&ui::retire(stale).to_string());
    io::println(&ui::retire(stale).to_string());
    let fresh = ui::node(3);
    io::println(&(fresh == stale).to_string());
}
"#;

const EXPECTED: &str = concat!(
    "true\n",
    "ui-events-v2\n",
    "begin 1\n",
    "dir 1 1\n",
    "len 1 0 1 43700000\n",
    "style 1 0 41000000\n",
    "style 1 4 3f800000\n",
    "text 1 2 \"é\"\n",
    "begin 2\n",
    "text 2 3 \"猫\"\n",
    "end 2\n",
    "end 1\n",
    "true\nfalse\nfalse\n",
);

#[test]
fn ui_commands_and_generational_ids_agree() {
    let ir = compile_source(SOURCE).unwrap();
    let ir = ravum_lang_ir::Module::from_json(&ir.to_json()).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(interpreted.render(), "value () ()");
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(iout, nout);
    assert_eq!(nout.stdout, EXPECTED);
    assert_eq!(iout.ui.events().len(), 10);
    assert!(!iout.ui.is_empty());
}

#[test]
fn malformed_ui_ir_is_rejected_by_every_consumer() {
    let mut ir = compile_source(SOURCE).unwrap();
    let (fi, bi, ii) = ir
        .functions
        .iter()
        .enumerate()
        .find_map(|(fi, f)| {
            f.blocks.iter().enumerate().find_map(|(bi, b)| {
                b.insts
                    .iter()
                    .position(|i| matches!(i, Inst::UiEmit { op: UiOp::Text, .. }))
                    .map(|ii| (fi, bi, ii))
            })
        })
        .unwrap();
    let wide = ir.functions[fi].locals.len() as u32;
    ir.functions[fi].locals.push(Ty::I64);
    let Inst::UiEmit { id, .. } = ir.functions[fi].blocks[bi].insts[ii] else {
        unreachable!()
    };
    ir.functions[fi].blocks[bi].insts[ii] = Inst::UiEmit {
        op: UiOp::Text,
        id,
        a: Some(wide),
        b: None,
        c: None,
    };
    assert!(ir.validate().unwrap_err().contains("mistyped UI emitter"));
    assert!(ravum_lang_ir::Module::from_json(&ir.to_json()).is_err());
    assert!(run(&ir, "main", DEFAULT_STEPS)
        .render()
        .contains("invalid IR"));
    assert!(compile(&ir).is_err());
}

#[test]
fn ui_errors_are_the_same_panic_on_both_engines() {
    for (src, message) in [
        (
            "use std::ui; fn main() -> () effects(ui, alloc) { let id = ui::node(1); ui::emit_begin(id); ui::emit_end(id); ui::emit_text(id, \"late\"); }",
            "ui: no current node",
        ),
        (
            "use std::ui; fn main() -> () effects(ui, alloc) { let id = ui::node(1); ui::emit_begin(id); }",
            "ui: unbalanced UI event stack",
        ),
        (
            "use std::ui; fn main() -> () effects(ui, alloc) { let id = ui::node(1); ui::emit_begin(id); ui::emit_dir(id, 9); }",
            "ui: invalid UI direction",
        ),
        (
            "use std::ui; fn main() -> () effects(ui, alloc) { let id = ui::node(1); let _retired = ui::retire(id); ui::emit_begin(id); }",
            "ui: stale node handle",
        ),
    ] {
        let ir = compile_source(src).unwrap();
        let expected = format!("panic: {message}");
        assert_eq!(run(&ir, "main", DEFAULT_STEPS).render(), expected);
        assert_eq!(compile(&ir).unwrap().run("main", DEFAULT_FUEL).render(), expected);
    }
}

#[test]
fn direct_consumers_refuse_an_old_ir_version() {
    let mut ir = compile_source(SOURCE).unwrap();
    ir.version = "ravum-ir-1.13".into();
    assert!(ir
        .validate()
        .unwrap_err()
        .contains("unsupported IR version"));
    assert!(ravum_lang_ir::Module::from_json(&ir.to_json()).is_err());
    assert!(run(&ir, "main", DEFAULT_STEPS)
        .render()
        .contains("invalid IR: unsupported IR version"));
    assert!(compile(&ir).is_err());
}

#[test]
fn real_time_engine_refuses_ui_commands() {
    let ir = compile_source(
        r#"use std::ui;
fn gain(x: f32) -> f32 { return x; }
fn view() -> () effects(ui, alloc) {
    let id = ui::node(1);
    ui::emit_begin(id);
    ui::emit_end(id);
}"#,
    )
    .unwrap();
    match ravum_lang_jit::hot::HotEngine::start(&ir, "gain") {
        Err(ravum_lang_jit::hot::Refusal::Invalid(detail)) => {
            assert!(detail.contains("INV-05"), "{detail}");
        }
        _ => panic!("UI commands must be refused in a real-time module"),
    }
}

const REGISTRY_V2: &str = r#"use std::io;
use std::ui;
fn main() -> () effects(io, ui, alloc) {
    let root = ui::node(1);
    ui::emit_begin(root);
    ui::emit_style(root, 9, 2.0);
    ui::emit_style(root, 10, 6.0);
    ui::emit_style(root, 11, 0.5);
    ui::emit_style_u32(root, 6, 4278190335);
    ui::emit_style_u32(root, 7, 0);
    ui::emit_style_u32(root, 8, 4294967295);
    ui::emit_style3(root, 22, 1.5, 0.5, 0.0);
    ui::emit_style3(root, 23, 45.0, 0.0, 0.0);
    ui::emit_cursor(root, 4);
    ui::emit_end(root);
    io::print(&ui::snapshot());
}
"#;

#[test]
fn registry_v2_agrees_across_engines() {
    let ir = compile_source(REGISTRY_V2).unwrap();
    let ir = ravum_lang_ir::Module::from_json(&ir.to_json()).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(iout, nout);
    assert_eq!(
        nout.stdout,
        concat!(
            "ui-events-v2\n",
            "begin 1\n",
            "style 1 9 40000000\n",
            "style 1 10 40c00000\n",
            "style 1 11 3f000000\n",
            "style_u32 1 6 ff0000ff\n",
            "style_u32 1 7 00000000\n",
            "style_u32 1 8 ffffffff\n",
            "style3 1 22 3fc00000 3f000000 00000000\n",
            "style3 1 23 42340000 00000000 00000000\n",
            "cursor 1 4\n",
            "end 1\n",
        )
    );
}

#[test]
fn registry_v2_refusals_are_the_same_panic_on_both_engines() {
    for (src, message) in [
        (
            "use std::ui; fn main() -> () effects(ui, alloc) { let id = ui::node(1); ui::emit_begin(id); ui::emit_style(id, 9, -1.0); }",
            "ui: invalid UI numeric value",
        ),
        (
            "use std::ui; fn main() -> () effects(ui, alloc) { let id = ui::node(1); ui::emit_begin(id); ui::emit_style(id, 11, 1.5); }",
            "ui: invalid UI numeric value",
        ),
        (
            "use std::ui; fn main() -> () effects(ui, alloc) { let id = ui::node(1); ui::emit_begin(id); ui::emit_style(id, 25, 1.0); }",
            "ui: invalid UI style property",
        ),
        (
            "use std::ui; fn main() -> () effects(ui, alloc) { let id = ui::node(1); ui::emit_begin(id); ui::emit_style_u32(id, 0, 1); }",
            "ui: invalid UI style property",
        ),
        (
            "use std::ui; fn main() -> () effects(ui, alloc) { let id = ui::node(1); ui::emit_begin(id); ui::emit_cursor(id, 16); }",
            "ui: invalid UI unsigned argument",
        ),
        (
            "use std::ui; fn main() -> () effects(ui, alloc) { let id = ui::node(1); ui::emit_begin(id); ui::emit_style3(id, 24, 2000000.0, 0.0, 0.0); }",
            "ui: invalid UI numeric value",
        ),
    ] {
        let ir = compile_source(src).unwrap();
        let (interpreted, _) = run_with_output(&ir, "main", DEFAULT_STEPS);
        let (native, _) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
        assert_eq!(native.render(), interpreted.render(), "{src}");
        assert!(
            interpreted.render().contains(message),
            "{} did not report {message}",
            interpreted.render()
        );
    }
}
