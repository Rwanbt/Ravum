//! An operation whose result would pass the heap limit faults before building
//! it: these results are far larger than any machine's memory, or would leave
//! objects behind if built part by part.

use ravum_lang_ir::heap::{Heap, HeapStop, HEAP_LIMIT};
use ravum_lang_ir::ir::HeapOp;

const MIB: usize = 1 << 20;

fn limit() -> HeapStop {
    HeapStop::Fault("heap limit")
}

#[test]
fn a_replace_of_a_tebibyte_is_a_fault() {
    let mut heap = Heap::default();
    let text = heap.text(&"a".repeat(MIB)).unwrap();
    let from = heap.text("a").unwrap();
    let to = heap.text(&"b".repeat(MIB)).unwrap();
    let live = heap.live_objects();
    assert_eq!(heap.str_replace(text, from, to), Err(limit()));
    assert_eq!(heap.live_objects(), live);
}

#[test]
fn a_join_of_a_tebibyte_is_a_fault() {
    let mut heap = Heap::default();
    let part = heap.text(&"a".repeat(MIB)).unwrap();
    let parts = heap.op(HeapOp::VecNew, 0, 0).unwrap();
    for _ in 0..MIB {
        heap.op(HeapOp::VecPush, parts, part).unwrap();
    }
    let sep = heap.text("").unwrap();
    assert_eq!(heap.op(HeapOp::StrJoin, parts, sep), Err(limit()));
}

#[test]
fn a_split_past_the_limit_builds_no_part() {
    let mut heap = Heap::default();
    let text = heap.text(&",".repeat(HEAP_LIMIT / 32)).unwrap();
    let sep = heap.text(",").unwrap();
    let live = heap.live_objects();
    assert_eq!(heap.op(HeapOp::StrSplit, text, sep), Err(limit()));
    assert_eq!(heap.live_objects(), live);
}

#[test]
fn results_within_the_limit_are_unchanged() {
    let mut heap = Heap::default();
    let text = heap.text("a,é,").unwrap();
    let sep = heap.text(",").unwrap();
    let to = heap.text(" + ").unwrap();
    let replaced = heap.str_replace(text, sep, to).unwrap();
    assert_eq!(heap.str(replaced).unwrap(), "a + é + ");
    let empty = heap.text("").unwrap();
    let spread = heap.str_replace(sep, empty, to).unwrap();
    assert_eq!(heap.str(spread).unwrap(), " + , + ");
    let parts = heap.op(HeapOp::StrSplit, text, sep).unwrap();
    let joined = heap.op(HeapOp::StrJoin, parts, to).unwrap();
    assert_eq!(heap.str(joined).unwrap(), "a + é + ");
}
