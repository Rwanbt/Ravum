//! Reclamation of the run heap: what is freed, what is kept, and that a
//! handle of a freed object can never read another one.

use ravum_lang_ir::heap::{Heap, HeapStop};
use ravum_lang_ir::ir::HeapOp;

const STALE: HeapStop = HeapStop::Fault("invalid object handle");

#[test]
fn a_freed_handle_faults_even_after_its_slot_is_reused() {
    let mut heap = Heap::default();
    let old = heap.text("old").unwrap();
    heap.collect([]);
    assert_eq!(heap.str(old), Err(STALE));
    let new = heap.text("new").unwrap();
    assert_eq!(new as u32, old as u32, "the slot is reused");
    assert_ne!(new, old);
    assert_eq!(heap.str(old), Err(STALE));
    assert_eq!(heap.op(HeapOp::StrPush, old, new), Err(STALE));
    assert_eq!(heap.str(new), Ok("new"));
    // A stale handle is no root either.
    heap.collect([old]);
    assert_eq!(heap.live_objects(), 0);
}

#[test]
fn a_small_integer_is_never_a_handle() {
    let mut heap = Heap::default();
    let text = heap.text("x").unwrap();
    heap.collect(0..1000);
    assert_eq!(heap.str(text), Err(STALE));
}

#[test]
fn what_a_reachable_object_names_is_kept() {
    let mut heap = Heap::default();
    let text = heap.text("kept").unwrap();
    let in_vec = heap.op(HeapOp::VecNew, 0, 0).unwrap();
    heap.op(HeapOp::VecPush, in_vec, text).unwrap();
    let map = heap.op(HeapOp::MapNew, 1, 0).unwrap();
    heap.map_insert(map, 1, in_vec).unwrap();
    let arena = heap.op(HeapOp::ArenaNew, 0, 0).unwrap();
    let key = heap.op(HeapOp::ArenaInsert, arena, map).unwrap();
    let dropped = heap.text("dropped").unwrap();
    heap.collect([arena]);
    assert_eq!(heap.str(text), Ok("kept"));
    assert_eq!(heap.str(dropped), Err(STALE));
    assert_eq!(heap.live_objects(), 4);
    // Removing the arena element makes the chain garbage.
    heap.map_remove(arena, key).unwrap();
    heap.collect([arena]);
    assert_eq!(heap.live_objects(), 1);
    assert_eq!(heap.str(text), Err(STALE));
}

#[test]
fn the_wide_key_table_does_not_keep_or_resurrect_keys() {
    let mut heap = Heap::default();
    let first = heap.wide_key(7).unwrap();
    assert_eq!(heap.wide_key(7).unwrap(), first);
    heap.collect([first]);
    assert_eq!(heap.wide_key(7).unwrap(), first);
    heap.collect([]);
    let second = heap.wide_key(7).unwrap();
    assert_ne!(second, first);
    assert_eq!(heap.op(HeapOp::VecLen, second, 0), Ok(2));
}

#[test]
fn collection_is_due_after_allocating_and_returns_the_bytes() {
    let mut heap = Heap::default();
    let empty = heap.bytes();
    while !heap.wants_collect() {
        heap.text(&"x".repeat(4096)).unwrap();
    }
    assert!(heap.bytes() < 2 << 20);
    heap.collect([]);
    assert_eq!((heap.bytes(), heap.live_objects()), (empty, 0));
}
