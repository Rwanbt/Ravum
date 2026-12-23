use super::*;

fn error_cases() -> [(UiError, u32, &'static str); 19] {
    [
        (UiError::InvalidHandle, 1, "ui: invalid node handle"),
        (UiError::StaleHandle, 2, "ui: stale node handle"),
        (UiError::ArenaFull, 3, "ui: node arena is full"),
        (
            UiError::GenerationExhausted,
            4,
            "ui: node generation is exhausted",
        ),
        (UiError::EventLimit, 5, "ui: event limit exceeded"),
        (UiError::TextLimit, 6, "ui: text limit exceeded"),
        (UiError::NoCurrentNode, 7, "ui: no current node"),
        (
            UiError::NotCurrentNode,
            8,
            "ui: event target is not the current node",
        ),
        (
            UiError::RootAlreadyActive,
            9,
            "ui: a root node is already active",
        ),
        (UiError::NodeAlreadyOpen, 10, "ui: node is already open"),
        (
            UiError::UnbalancedStack,
            11,
            "ui: unbalanced UI event stack",
        ),
        (UiError::InvalidDirection, 12, "ui: invalid UI direction"),
        (
            UiError::InvalidLengthProperty,
            13,
            "ui: invalid UI length property",
        ),
        (UiError::InvalidLengthKind, 14, "ui: invalid UI length kind"),
        (
            UiError::InvalidStyleProperty,
            15,
            "ui: invalid UI style property",
        ),
        (
            UiError::InvalidNumericValue,
            16,
            "ui: invalid UI numeric value",
        ),
        (UiError::SnapshotLimit, 17, "ui: snapshot limit exceeded"),
        (UiError::InvalidColorValue, 18, "ui: invalid UI color value"),
        (
            UiError::InvalidUnsignedArgument,
            19,
            "ui: invalid UI unsigned argument",
        ),
    ]
}

#[test]
fn errors_have_fixed_codes_and_messages() {
    for (error, code, message) in error_cases() {
        assert_eq!(error.code(), code);
        assert_eq!(error.message(), message);
        assert_eq!(error.to_string(), message);
        assert_eq!(UiError::from_code(code), Some(message));
    }
    assert_eq!(UiError::from_code(0), None);
    assert_eq!(UiError::from_code(20), None);
    assert_eq!(UiError::from_code(u32::MAX), None);
}

#[test]
fn handles_pack_the_arena_slot_and_generation() {
    let mut queue = UiQueue::new();
    let first = queue.node(42).unwrap();
    assert_eq!(first >> RV_UI_ARENA_SHIFT, RV_UI_ARENA_ID);
    assert_eq!((first >> RV_UI_SLOT_SHIFT) & RV_UI_SLOT_MASK, 0);
    assert_eq!(first & RV_UI_GENERATION_MASK, 0);
    assert_eq!(queue.node(42), Ok(first), "a live key is idempotent");
    let second = queue.node(43).unwrap();
    assert_eq!((second >> RV_UI_SLOT_SHIFT) & RV_UI_SLOT_MASK, 1);

    assert_eq!(queue.retire(first), Ok(true));
    assert_eq!(queue.retire(first), Ok(false));
    assert_eq!(queue.retire(u64::MAX), Ok(false));
    let reused = queue.node(44).unwrap();
    assert_eq!((reused >> RV_UI_SLOT_SHIFT) & RV_UI_SLOT_MASK, 0);
    assert_eq!(reused & RV_UI_GENERATION_MASK, 1);
    assert_eq!(queue.dir(first, 0), Err(UiError::StaleHandle));
}

#[test]
fn free_slots_are_reused_in_smallest_index_order() {
    let mut queue = UiQueue::new();
    let handles: Vec<u64> = (0..3).map(|key| queue.node(key).unwrap()).collect();
    assert_eq!(queue.retire(handles[2]), Ok(true));
    assert_eq!(queue.retire(handles[0]), Ok(true));
    let first = queue.node(10).unwrap();
    let second = queue.node(11).unwrap();
    assert_eq!((first >> RV_UI_SLOT_SHIFT) & RV_UI_SLOT_MASK, 0);
    assert_eq!((second >> RV_UI_SLOT_SHIFT) & RV_UI_SLOT_MASK, 2);
    assert_eq!(first & RV_UI_GENERATION_MASK, 1);
    assert_eq!(second & RV_UI_GENERATION_MASK, 1);
}

#[test]
fn maximum_generation_is_never_reused() {
    let mut queue = UiQueue::new();
    let handle = UiQueue::pack(0, RV_UI_GENERATION_MAX);
    queue.slots.push(UiSlot {
        generation: RV_UI_GENERATION_MAX,
        key: Some(7),
    });
    queue.live.insert(7, handle);
    assert_eq!(queue.retire(handle), Ok(true));
    assert!(!queue.free.contains(&0));
    let next = queue.node(8).unwrap();
    assert_eq!((next >> RV_UI_SLOT_SHIFT) & RV_UI_SLOT_MASK, 1);

    queue.slots.push(UiSlot {
        generation: RV_UI_GENERATION_MAX,
        key: None,
    });
    queue.free.insert(2);
    queue.slots.push(UiSlot {
        generation: 0,
        key: None,
    });
    queue.free.insert(3);
    let reused = queue.node(9).unwrap();
    assert_eq!((reused >> RV_UI_SLOT_SHIFT) & RV_UI_SLOT_MASK, 3);
    assert!(!queue.free.contains(&2), "retired slot stays retired");
    assert_eq!(
        queue.node(10).unwrap() >> RV_UI_SLOT_SHIFT & RV_UI_SLOT_MASK,
        4
    );
}

#[test]
fn slot_limit_is_exact_and_invalid_handles_are_refused() {
    let mut queue = UiQueue::new();
    let maximum = UiQueue::pack(RV_UI_SLOT_MAX, RV_UI_GENERATION_MAX);
    assert_eq!(queue.dir(maximum, 0), Err(UiError::StaleHandle));
    assert_eq!(queue.dir(0, 0), Err(UiError::InvalidHandle));

    queue.slots.reserve(RV_UI_SLOT_MAX as usize + 1);
    queue.slots.resize(
        RV_UI_SLOT_MAX as usize + 1,
        UiSlot {
            generation: RV_UI_GENERATION_MAX,
            key: None,
        },
    );
    assert_eq!(queue.node(1), Err(UiError::ArenaFull));
}

#[test]
fn stack_validation_is_fail_closed() {
    let mut queue = UiQueue::new();
    let root = queue.node(1).unwrap();
    let child = queue.node(2).unwrap();
    let other = queue.node(3).unwrap();

    assert_eq!(queue.finish(), Ok(()));
    assert_eq!(queue.snapshot().unwrap(), "ui-events-v2\n");
    assert_eq!(queue.dir(root, 0), Err(UiError::NoCurrentNode));
    assert_eq!(queue.begin(root), Ok(()));
    assert_eq!(queue.begin(root), Err(UiError::NodeAlreadyOpen));
    assert_eq!(queue.begin(child), Ok(()));
    assert_eq!(queue.end(root), Err(UiError::NotCurrentNode));
    assert_eq!(queue.style(root, 0, 1.0), Err(UiError::NotCurrentNode));
    assert_eq!(queue.text(root, "x"), Err(UiError::NotCurrentNode));
    assert_eq!(queue.finish(), Err(UiError::UnbalancedStack));
    assert_eq!(queue.snapshot(), Err(UiError::UnbalancedStack));
    assert_eq!(queue.end(child), Ok(()));
    assert_eq!(queue.end(root), Ok(()));
    assert_eq!(queue.finish(), Ok(()));
    assert_eq!(queue.begin(other), Err(UiError::RootAlreadyActive));
}

#[test]
fn snapshot_is_canonical_and_uses_float_bits_and_utf8_byte_lengths() {
    let mut queue = UiQueue::new();
    let root = queue.node(7).unwrap();
    let child = queue.node(8).unwrap();
    queue.begin(root).unwrap();
    queue.dir(root, 0).unwrap();
    queue.len(root, 1, 2, 1.5).unwrap();
    queue.style(root, 3, -0.0).unwrap();
    queue.text(root, "é\n\"").unwrap();
    queue.begin(child).unwrap();
    queue.style(child, 4, 1.0).unwrap();
    queue.style(child, 5, 0.0).unwrap();
    queue.end(child).unwrap();
    queue.end(root).unwrap();

    assert_eq!(
        queue.snapshot().unwrap(),
        concat!(
            "ui-events-v2\n",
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
    assert_eq!(
        queue.clone(),
        queue,
        "queues and events have total equality"
    );
}

#[test]
fn direction_length_and_style_registries_are_closed() {
    let mut queue = UiQueue::new();
    let node = queue.node(1).unwrap();
    queue.begin(node).unwrap();
    assert_eq!(queue.dir(node, 2), Err(UiError::InvalidDirection));
    assert_eq!(
        queue.len(node, 2, 0, 0.0),
        Err(UiError::InvalidLengthProperty)
    );
    assert_eq!(queue.len(node, 0, 3, 0.0), Err(UiError::InvalidLengthKind));
    assert_eq!(
        queue.style(node, 6, 0.0),
        Err(UiError::InvalidStyleProperty)
    );
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0] {
        assert_eq!(
            queue.len(node, 0, 0, value),
            Err(UiError::InvalidNumericValue)
        );
        assert_eq!(
            queue.style(node, 0, value),
            Err(UiError::InvalidNumericValue)
        );
        assert_eq!(
            queue.style(node, 1, value),
            Err(UiError::InvalidNumericValue)
        );
    }
    for prop in [2, 3] {
        assert_eq!(queue.style(node, prop, -4.0), Ok(()));
        assert_eq!(
            queue.style(node, prop, f32::NAN),
            Err(UiError::InvalidNumericValue)
        );
    }
    for prop in [4, 5] {
        assert_eq!(queue.style(node, prop, 0.0), Ok(()));
        assert_eq!(queue.style(node, prop, 1.0), Ok(()));
        assert_eq!(
            queue.style(node, prop, -0.0),
            Err(UiError::InvalidNumericValue)
        );
        assert_eq!(
            queue.style(node, prop, 2.0),
            Err(UiError::InvalidNumericValue)
        );
    }
    assert!(queue
        .events()
        .iter()
        .all(|event| !matches!(event, UiEvent::Dir { .. })));
}

#[test]
fn event_and_text_limits_are_exact() {
    let mut queue = UiQueue::new();
    let node = queue.node(1).unwrap();
    queue.begin(node).unwrap();
    for _ in 0..RV_UI_MAX_EVENTS - 1 {
        queue.dir(node, 0).unwrap();
    }
    assert_eq!(queue.events().len(), RV_UI_MAX_EVENTS);
    assert_eq!(queue.dir(node, 0), Err(UiError::EventLimit));
    queue.clear();

    let node = queue.node(1).unwrap();
    queue.begin(node).unwrap();
    queue.text_bytes = RV_UI_MAX_TEXT_BYTES - 3;
    assert_eq!(queue.text(node, "abc"), Ok(()));
    assert_eq!(queue.text_bytes, RV_UI_MAX_TEXT_BYTES);
    assert_eq!(queue.text(node, "x"), Err(UiError::TextLimit));
    let events = queue.take_events();
    assert_eq!(events.len(), 2);
    assert_eq!(queue.text_bytes, 0);
    assert!(queue.is_empty());
}

#[test]
fn snapshot_limit_counts_debug_expansion_without_building_it() {
    let mut queue = UiQueue::new();
    let node = queue.node(1).unwrap();
    queue.begin(node).unwrap();
    queue.text(node, "'\u{1}é😀").unwrap();
    queue.end(node).unwrap();
    let expected = "ui-events-v2\nbegin 1\ntext 1 8 \"'\\u{1}é😀\"\nend 1\n";
    let charge = expected.len() + RV_UI_SNAPSHOT_HEAP_OVERHEAD;
    assert_eq!(queue.snapshot_with_limit(expected.len()).unwrap(), expected);
    assert_eq!(queue.snapshot_bytes, charge);
    assert_eq!(queue.snapshot_count, 1);
    assert_eq!(
        queue.snapshot_with_limit(expected.len() - 1),
        Err(UiError::SnapshotLimit)
    );
    assert!(queue
        .snapshot_with_limit(expected.len() - 1)
        .unwrap_err()
        .to_string()
        .starts_with("ui:"));

    queue.snapshot_bytes = RV_UI_MAX_TOTAL_SNAPSHOT_BYTES - charge + 1;
    assert_eq!(queue.snapshot(), Err(UiError::SnapshotLimit));
    queue.reset();
    assert_eq!(queue.snapshot().unwrap(), "ui-events-v2\n");
    queue.reset();

    for _ in 0..RV_UI_MAX_SNAPSHOTS {
        assert!(queue.snapshot().is_ok());
    }
    assert_eq!(queue.snapshot_count, RV_UI_MAX_SNAPSHOTS);
    assert_eq!(queue.snapshot(), Err(UiError::SnapshotLimit));
    queue.reset();
    assert_eq!(queue.snapshot().unwrap(), "ui-events-v2\n");
}

#[test]
fn clear_and_reset_keep_vector_capacity() {
    let mut queue = UiQueue::new();
    let node = queue.node(1).unwrap();
    queue.begin(node).unwrap();
    queue.text(node, "retained allocation").unwrap();
    let slot_capacity = queue.slots.capacity();
    let event_capacity = queue.events.capacity();
    let stack_capacity = queue.stack.capacity();
    queue.clear();
    assert_eq!(queue.slots.capacity(), slot_capacity);
    assert_eq!(queue.events.capacity(), event_capacity);
    assert_eq!(queue.stack.capacity(), stack_capacity);
    assert!(queue.slots.is_empty());
    assert!(queue.live.is_empty());
    assert!(queue.free.is_empty());
    assert!(queue.events.is_empty());
    assert!(queue.stack.is_empty());
    assert!(queue.open.is_empty());
    assert!(!queue.root_active);
    assert_eq!(queue.text_bytes, 0);
    assert_eq!(queue.finish(), Ok(()));

    let node = queue.node(1).unwrap();
    queue.begin(node).unwrap();
    queue.reset();
    assert_eq!(queue.finish(), Ok(()));
    assert_eq!(queue.snapshot().unwrap(), "ui-events-v2\n");
}

#[test]
fn registry_v2_properties_are_typed_and_bounded() {
    let mut queue = UiQueue::new();
    let h = queue.node(7).unwrap();
    queue.begin(h).unwrap();
    // f32 properties keep their v1 meaning and bounds.
    assert_eq!(queue.style(h, 9, 2.0), Ok(()));
    assert_eq!(queue.style(h, 10, 6.0), Ok(()));
    assert_eq!(queue.style(h, 0, -1.0), Err(UiError::InvalidNumericValue));
    assert_eq!(
        queue.style(h, 10, f32::INFINITY),
        Err(UiError::InvalidNumericValue)
    );
    // Opacity and tint are in [0, 1]; the rest is refused.
    assert_eq!(queue.style(h, 11, 1.5), Err(UiError::InvalidNumericValue));
    assert_eq!(queue.style(h, 11, 0.5), Ok(()));
    assert_eq!(queue.style(h, 21, 0.25), Ok(()));
    // Booleans stay bit-exact (`text_wrap` is the v2 boolean).
    assert_eq!(queue.style(h, 20, 2.0), Err(UiError::InvalidNumericValue));
    assert_eq!(queue.style(h, 20, 1.0), Ok(()));
    // z_index and the alignments accept any finite value, negative included.
    for prop in [14, 16, 17, 18] {
        assert_eq!(queue.style(h, prop, -3.0), Ok(()), "{prop}");
        assert_eq!(
            queue.style(h, prop, f32::NAN),
            Err(UiError::InvalidNumericValue),
            "{prop}"
        );
    }
    // Beyond the registry: constant failure, never a silent drop.
    assert_eq!(queue.style(h, 25, 1.0), Err(UiError::InvalidStyleProperty));
    assert_eq!(
        queue.style_u32(h, 0, 0xff00_00ff),
        Err(UiError::InvalidStyleProperty)
    );
    assert_eq!(
        queue.style3(h, 9, 1.0, 1.0, 1.0),
        Err(UiError::InvalidStyleProperty)
    );
    // Colours are u32 for the colour properties only.
    assert_eq!(queue.style_u32(h, 6, 0x1122_33ff), Ok(()));
    assert_eq!(queue.style_u32(h, 7, 0x0000_0000), Ok(()));
    assert_eq!(queue.style_u32(h, 8, 0xffff_ffff), Ok(()));
    // Transformations are three finite, bounded f32.
    assert_eq!(queue.style3(h, 22, 2.0, 2.0, 0.0), Ok(()));
    assert_eq!(queue.style3(h, 23, 45.0, 0.0, 0.0), Ok(()));
    assert_eq!(
        queue.style3(h, 23, f32::NAN, 0.0, 0.0),
        Err(UiError::InvalidNumericValue)
    );
    assert_eq!(
        queue.style3(h, 23, 2.0e6, 0.0, 0.0),
        Err(UiError::InvalidNumericValue)
    );
    // Cursors are a small closed set.
    assert_eq!(queue.cursor(h, 2), Ok(()));
    assert_eq!(queue.cursor(h, 16), Err(UiError::InvalidUnsignedArgument));
    // A style on a node that is not current is still refused.
    let other = queue.node(8).unwrap();
    assert_eq!(queue.style(other, 9, 1.0), Err(UiError::NotCurrentNode));
    queue.end(h).unwrap();
}

#[test]
fn registry_v2_snapshot_is_canonical() {
    let mut queue = UiQueue::new();
    let h = queue.node(3).unwrap();
    queue.begin(h).unwrap();
    queue.style_u32(h, 6, 0x1122_33ff).unwrap();
    queue.style3(h, 24, 1.5, -2.0, 0.0).unwrap();
    queue.cursor(h, 4).unwrap();
    queue.end(h).unwrap();
    assert_eq!(
        queue.snapshot().unwrap(),
        "ui-events-v2\n\
         begin 3\n\
         style_u32 3 6 112233ff\n\
         style3 3 24 3fc00000 c0000000 00000000\n\
         cursor 3 4\n\
         end 3\n"
    );
}
