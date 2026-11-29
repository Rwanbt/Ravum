use ravum_lang_sema::builtins::{
    builtin_fn, is_ui_node_id_type, prelude_opaque_name, ui_node_id_type, PRELUDE_UI_NODE_ID_DEF,
};
use ravum_lang_sema::facts::{CheckOptions, Effect, Profile};
use ravum_lang_sema::{check, syntax};
use ravum_lang_syntax::ast::NodeId;
use ravum_lang_syntax::parser::parse_file;
use ravum_lang_syntax::source::SourceMap;

fn run(source: &str, profile: Profile) -> ravum_lang_sema::facts::CheckResult {
    let mut sources = SourceMap::new();
    let file = sources.add("main.rv", source);
    let parsed = parse_file(file, source);
    assert!(
        !parsed.diags.has_errors(),
        "{}",
        parsed.diags.render(&sources)
    );
    check(
        &parsed.program,
        &sources,
        &CheckOptions {
            profile,
            edition: syntax::LANGUAGE_EDITION.to_string(),
        },
    )
}

fn errors(result: &ravum_lang_sema::facts::CheckResult) -> Vec<String> {
    let mut codes: Vec<String> = result
        .diags
        .iter()
        .filter(|diag| diag.severity == syntax::diag::Severity::Error)
        .map(|diag| diag.code.clone())
        .collect();
    codes.sort();
    codes.dedup();
    codes
}

const FULL_UI: &str = r#"
use std::ui;

fn main() effects(ui, alloc) {
    let id: NodeId = ui::node(1);
    let same: NodeId = ui::node(1);
    let copied: NodeId = id;
    let equal: bool = id == same;
    let different: bool = id != copied;
    ui::emit_begin(id);
    ui::emit_dir(id, 0);
    ui::emit_len(id, 0, 1, 12.0);
    ui::emit_style(id, 4, 1.0);
    ui::emit_text(id, "hello");
    ui::emit_end(id);
    let retired: bool = ui::retire(copied);
    let snapshot: String = ui::snapshot();
    drop(equal);
    drop(different);
    drop(retired);
    drop(snapshot);
}
"#;

#[test]
fn ui_builtin_signatures_are_exact() {
    let cases: &[(&str, &[&str], &str)] = &[
        ("node", &["u64"], "NodeId"),
        ("retire", &["NodeId"], "bool"),
        ("emit_begin", &["NodeId"], "()"),
        ("emit_dir", &["NodeId", "u32"], "()"),
        ("emit_len", &["NodeId", "u32", "u32", "f32"], "()"),
        ("emit_style", &["NodeId", "u32", "f32"], "()"),
        ("emit_text", &["NodeId", "&str"], "()"),
        ("emit_end", &["NodeId"], "()"),
        ("snapshot", &[], "String"),
    ];
    for (name, params, ret) in cases {
        let path = format!("std::ui::{name}");
        let sig = builtin_fn(&path).unwrap_or_else(|| panic!("missing {path}"));
        assert_eq!(sig.params, *params, "{path}");
        assert_eq!(sig.ret, *ret, "{path}");
        assert_eq!(sig.effects, &[Effect::Ui, Effect::Alloc], "{path}");
    }
}

#[test]
fn node_id_is_the_reserved_opaque_copy_value() {
    assert_eq!(PRELUDE_UI_NODE_ID_DEF, NodeId::MAX - 14);
    assert_eq!(prelude_opaque_name(PRELUDE_UI_NODE_ID_DEF), Some("NodeId"));
    assert_eq!(ui_node_id_type().to_string(), "NodeId");
    assert!(is_ui_node_id_type(&ui_node_id_type()));
    assert!(!is_ui_node_id_type(&ravum_lang_sema::Type::U64));
    let accepted = run(FULL_UI, Profile::Core);
    assert!(errors(&accepted).is_empty(), "{:?}", errors(&accepted));
}

#[test]
fn ui_is_forbidden_in_pure_and_rt_but_allowed_in_core() {
    for profile in [Profile::Pure, Profile::Rt] {
        let result = run(FULL_UI, profile);
        assert_eq!(errors(&result), vec!["E-EFF-PROFILE"]);
        assert!(result
            .diags
            .render(&SourceMap::new())
            .contains("effect `ui`"));
    }
    assert!(errors(&run(FULL_UI, Profile::Core)).is_empty());
}

#[test]
fn ui_effect_must_be_declared() {
    let source = FULL_UI.replace("effects(ui, alloc)", "effects(alloc)");
    let result = run(&source, Profile::Core);
    assert_eq!(errors(&result), vec!["E-EFF-UNDECLARED"]);
    assert!(result
        .diags
        .render(&SourceMap::new())
        .contains("missing declared effect(s): ui"));
}

#[test]
fn node_id_rejects_forgery_arithmetic_order_and_field_access() {
    let cases = [
        ("let id: NodeId = NodeId(1);", "E-TYP-CALL"),
        (
            "let id: NodeId = ui::node(1); let x = id + 1;",
            "E-TYP-MISMATCH",
        ),
        (
            "let id: NodeId = ui::node(1); let x = id < id;",
            "E-TYP-CMP",
        ),
        ("let id: NodeId = ui::node(1); let x = id.0;", "E-TYP-FIELD"),
    ];
    for (body, code) in cases {
        let source = format!("use std::ui;\nfn main() effects(ui, alloc) {{ {body} }}");
        let result = run(&source, Profile::Core);
        assert!(
            errors(&result).contains(&code.to_string()),
            "{body}: {:?}",
            errors(&result)
        );
    }
    let conflict = run(
        "use std::ui;\nstruct NodeId {}\nfn main() {}",
        Profile::Core,
    );
    assert_eq!(errors(&conflict), vec!["E-RES-CONFLICT"]);
}

#[test]
fn node_id_supports_assert_eq_without_becoming_ordered() {
    let source = r#"
use std::ui;
fn main() effects(ui, alloc, panic) {
    let id: NodeId = ui::node(1);
    assert_eq(id, id);
}
"#;
    assert!(errors(&run(source, Profile::Core)).is_empty());
}

#[test]
fn node_id_cannot_cross_a_thread_boundary() {
    let direct = r#"
use std::ui;
use std::thread;
fn worker(id: NodeId) -> NodeId effects(ui, alloc) { id }
fn main() effects(ui, alloc, thread) {
    let id: NodeId = ui::node(1);
    let handle: JoinHandle<NodeId> = thread::spawn(worker, id);
    drop(handle);
}
"#;
    let nested = r#"
use std::ui;
use std::thread;
struct Bundle { id: NodeId }
fn worker(bundle: Bundle) -> Bundle effects(ui, alloc) { bundle }
fn main() effects(ui, alloc, thread) {
    let id: NodeId = ui::node(1);
    let handle: JoinHandle<Bundle> = thread::spawn(worker, Bundle { id: id });
    drop(handle);
}
"#;
    let channel = r#"
use std::ui;
use std::sync;
struct Bundle { id: NodeId }
fn main() effects(ui, alloc, thread) {
    let id: NodeId = ui::node(1);
    let channel: Channel<Bundle> = sync::channel();
    let sender: Sender<Bundle> = sync::sender(&channel);
    drop(sender);
}
"#;
    let local_ui = r#"
use std::ui;
use std::thread;
fn leaf() -> () effects(ui, alloc) {
    let id: NodeId = ui::node(1);
    ui::emit_begin(id);
    ui::emit_end(id);
}
fn worker(key: u64) -> u64 effects(ui, alloc) { leaf(); key }
fn main() effects(ui, alloc, thread) {
    let handle: JoinHandle<u64> = thread::spawn(worker, 1);
    drop(handle);
}
"#;
    for source in [direct, nested, channel, local_ui] {
        assert_eq!(
            errors(&run(source, Profile::Core)),
            vec!["E-CONC-NOT-TRANSFERABLE"]
        );
    }
}

#[test]
fn ui_arguments_are_strictly_typed() {
    let source = r#"
use std::ui;
fn main() effects(ui, alloc) {
    let id: NodeId = ui::node(1u32);
    ui::emit_begin(1u64);
    ui::emit_dir(id, 0u64);
    ui::emit_len(id, 0, 1, 1.0f64);
}
"#;
    assert_eq!(errors(&run(source, Profile::Core)), vec!["E-TYP-MISMATCH"]);
}
