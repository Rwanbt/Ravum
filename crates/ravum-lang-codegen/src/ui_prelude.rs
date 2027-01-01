// --- std::ui runtime wrappers (UI-D22..UI-D25) ---

thread_local! {
    static RV_UI_QUEUE: std::cell::RefCell<UiQueue> = std::cell::RefCell::new(UiQueue::new());
}

/// A refused operation stops the program at the call that asked for it.
#[track_caller]
fn rv_ui_done<T>(result: Result<T, UiError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{}", error),
    }
}

pub fn rv_ui_reset() {
    RV_UI_QUEUE.with(|queue| queue.borrow_mut().reset());
}

pub fn rv_ui_finish() {
    rv_ui_done(RV_UI_QUEUE.with(|queue| queue.borrow_mut().finish()));
}

#[track_caller]
pub fn rv_ui_node(key: u64) -> NodeId {
    NodeId(rv_ui_done(RV_UI_QUEUE.with(|queue| queue.borrow_mut().node(key))))
}

#[track_caller]
pub fn rv_ui_retire(id: NodeId) -> bool {
    rv_ui_done(RV_UI_QUEUE.with(|queue| queue.borrow_mut().retire(id.0)))
}

#[track_caller]
pub fn rv_ui_emit_begin(id: NodeId) {
    rv_ui_done(RV_UI_QUEUE.with(|queue| queue.borrow_mut().begin(id.0)));
}

#[track_caller]
pub fn rv_ui_emit_dir(id: NodeId, dir: u32) {
    rv_ui_done(RV_UI_QUEUE.with(|queue| queue.borrow_mut().dir(id.0, dir)));
}

#[track_caller]
pub fn rv_ui_emit_len(id: NodeId, prop: u32, kind: u32, value: f32) {
    rv_ui_done(RV_UI_QUEUE.with(|queue| queue.borrow_mut().len(id.0, prop, kind, value)));
}

#[track_caller]
pub fn rv_ui_emit_style(id: NodeId, prop: u32, value: f32) {
    rv_ui_done(RV_UI_QUEUE.with(|queue| queue.borrow_mut().style(id.0, prop, value)));
}
#[track_caller]
pub fn rv_ui_emit_style_u32(id: NodeId, prop: u32, value: u32) {
    rv_ui_done(RV_UI_QUEUE.with(|queue| queue.borrow_mut().style_u32(id.0, prop, value)));
}

#[track_caller]
pub fn rv_ui_emit_style3(id: NodeId, prop: u32, a: f32, b: f32, c: f32) {
    rv_ui_done(RV_UI_QUEUE.with(|queue| queue.borrow_mut().style3(id.0, prop, a, b, c)));
}

#[track_caller]
pub fn rv_ui_emit_cursor(id: NodeId, kind: u32) {
    rv_ui_done(RV_UI_QUEUE.with(|queue| queue.borrow_mut().cursor(id.0, kind)));
}

#[track_caller]
pub fn rv_ui_emit_text(id: NodeId, text: &str) {
    rv_ui_done(RV_UI_QUEUE.with(|queue| queue.borrow_mut().text(id.0, text)));
}

#[track_caller]
pub fn rv_ui_emit_end(id: NodeId) {
    rv_ui_done(RV_UI_QUEUE.with(|queue| queue.borrow_mut().end(id.0)));
}

#[track_caller]
pub fn rv_ui_snapshot() -> String {
    rv_ui_done(RV_UI_QUEUE.with(|queue| queue.borrow_mut().snapshot()))
}
