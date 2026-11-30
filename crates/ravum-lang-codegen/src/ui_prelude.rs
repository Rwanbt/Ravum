// --- std::ui runtime wrappers (UI-D22..UI-D25) ---

thread_local! {
    static RV_UI_QUEUE: std::cell::RefCell<UiQueue> = std::cell::RefCell::new(UiQueue::new());
}

/// Opaque generational node handle. Ravum cannot read or manufacture its field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeId(u64);

fn rv_ui_error(error: UiError) -> ! {
    panic!("{}", error)
}

pub fn rv_ui_reset() {
    RV_UI_QUEUE.with(|queue| queue.borrow_mut().reset());
}

pub fn rv_ui_finish() {
    RV_UI_QUEUE
        .with(|queue| queue.borrow_mut().finish())
        .unwrap_or_else(|error| rv_ui_error(error));
}

pub fn rv_ui_node(key: u64) -> NodeId {
    NodeId(RV_UI_QUEUE.with(|queue| queue.borrow_mut().node(key)).unwrap_or_else(|error| rv_ui_error(error)))
}

pub fn rv_ui_retire(id: NodeId) -> bool {
    RV_UI_QUEUE
        .with(|queue| queue.borrow_mut().retire(id.0))
        .unwrap_or_else(|error| rv_ui_error(error))
}

pub fn rv_ui_emit_begin(id: NodeId) {
    RV_UI_QUEUE
        .with(|queue| queue.borrow_mut().begin(id.0))
        .unwrap_or_else(|error| rv_ui_error(error));
}

pub fn rv_ui_emit_dir(id: NodeId, dir: u32) {
    RV_UI_QUEUE
        .with(|queue| queue.borrow_mut().dir(id.0, dir))
        .unwrap_or_else(|error| rv_ui_error(error));
}

pub fn rv_ui_emit_len(id: NodeId, prop: u32, kind: u32, value: f32) {
    RV_UI_QUEUE
        .with(|queue| queue.borrow_mut().len(id.0, prop, kind, value))
        .unwrap_or_else(|error| rv_ui_error(error));
}

pub fn rv_ui_emit_style(id: NodeId, prop: u32, value: f32) {
    RV_UI_QUEUE
        .with(|queue| queue.borrow_mut().style(id.0, prop, value))
        .unwrap_or_else(|error| rv_ui_error(error));
}
pub fn rv_ui_emit_style_u32(id: NodeId, prop: u32, value: u32) {
    RV_UI_QUEUE
        .with(|queue| queue.borrow_mut().style_u32(id.0, prop, value))
        .unwrap_or_else(|error| rv_ui_error(error));
}

pub fn rv_ui_emit_style3(id: NodeId, prop: u32, a: f32, b: f32, c: f32) {
    RV_UI_QUEUE
        .with(|queue| queue.borrow_mut().style3(id.0, prop, a, b, c))
        .unwrap_or_else(|error| rv_ui_error(error));
}

pub fn rv_ui_emit_cursor(id: NodeId, kind: u32) {
    RV_UI_QUEUE
        .with(|queue| queue.borrow_mut().cursor(id.0, kind))
        .unwrap_or_else(|error| rv_ui_error(error));
}

pub fn rv_ui_emit_text(id: NodeId, text: &str) {
    RV_UI_QUEUE
        .with(|queue| queue.borrow_mut().text(id.0, text))
        .unwrap_or_else(|error| rv_ui_error(error));
}

pub fn rv_ui_emit_end(id: NodeId) {
    RV_UI_QUEUE
        .with(|queue| queue.borrow_mut().end(id.0))
        .unwrap_or_else(|error| rv_ui_error(error));
}

pub fn rv_ui_snapshot() -> String {
    RV_UI_QUEUE
        .with(|queue| queue.borrow_mut().snapshot())
        .unwrap_or_else(|error| rv_ui_error(error))
}
