use ravum_lang_ir::{UiError, UiEvent, UiQueue};
use ui_core::events::{EventError, EventToDesc};
use ui_core::{Desc, Dir, Len, Look, Rect, Style, Ui, MAX_UI_DEPTH, MAX_UI_EXTENT};

fn begin(key: u64) -> UiEvent {
    UiEvent::Begin { key }
}

fn end(key: u64) -> UiEvent {
    UiEvent::End { key }
}

fn dir(key: u64, value: u32) -> UiEvent {
    UiEvent::Dir { key, dir: value }
}

fn len(key: u64, prop: u32, kind: u32, value: f32) -> UiEvent {
    UiEvent::Len {
        key,
        prop,
        kind,
        value_bits: value.to_bits(),
    }
}

fn style(key: u64, prop: u32, value: f32) -> UiEvent {
    UiEvent::Style {
        key,
        prop,
        value_bits: value.to_bits(),
    }
}

fn text(key: u64, value: &str) -> UiEvent {
    UiEvent::Text {
        key,
        text: value.to_owned(),
    }
}

#[test]
fn golden_nested_tree_from_the_real_queue() {
    let mut queue = UiQueue::new();
    let root = queue.node(1).unwrap();
    let row = queue.node(2).unwrap();
    let label = queue.node(3).unwrap();
    let empty = queue.node(4).unwrap();

    queue.begin(root).unwrap();
    queue.dir(root, 1).unwrap();
    queue.len(root, 0, 1, 320.0).unwrap();
    queue.len(root, 1, 2, 1.5).unwrap();
    queue.style(root, 0, 8.0).unwrap();
    queue.style(root, 1, 4.0).unwrap();
    queue.style(root, 2, -2.0).unwrap();
    queue.style(root, 3, 3.0).unwrap();
    queue.style(root, 4, 1.0).unwrap();
    queue.style(root, 5, 1.0).unwrap();

    queue.begin(row).unwrap();
    queue.dir(row, 0).unwrap();
    queue.len(row, 0, 2, 2.0).unwrap();
    queue.style(row, 1, 2.0).unwrap();
    queue.style(row, 3, -1.0).unwrap();
    queue.begin(label).unwrap();
    queue.len(label, 0, 1, 40.0).unwrap();
    queue.len(label, 1, 1, 16.0).unwrap();
    queue.text(label, "é猫").unwrap();
    queue.end(label).unwrap();
    queue.end(row).unwrap();

    queue.begin(empty).unwrap();
    queue.len(empty, 0, 1, 0.0).unwrap();
    queue.len(empty, 1, 1, 0.0).unwrap();
    queue.text(empty, "").unwrap();
    queue.end(empty).unwrap();
    queue.end(root).unwrap();
    queue.finish().unwrap();

    let actual = EventToDesc::from_events(queue.take_events()).unwrap();
    let expected = Desc::new(
        1,
        Style {
            dir: Dir::Column,
            width: Len::Fixed(320.0),
            height: Len::Fill(1.5),
            padding: 8.0,
            gap: 4.0,
            scroll: true,
            focusable: true,
            offset: (-2.0, 3.0),
            z_index: 0,
            cursor: None,
            translate: (0.0, 0.0),
            scale: (1.0, 1.0),
            look: Default::default(),
        },
    )
    .with(vec![
        Desc::new(
            2,
            Style {
                dir: Dir::Row,
                width: Len::Fill(2.0),
                height: Len::Auto,
                padding: 0.0,
                gap: 2.0,
                scroll: false,
                focusable: false,
                offset: (0.0, -1.0),
                z_index: 0,
                cursor: None,
                translate: (0.0, 0.0),
                scale: (1.0, 1.0),
                look: Default::default(),
            },
        )
        .with(vec![Desc {
            key: 3,
            style: Style {
                width: Len::Fixed(40.0),
                height: Len::Fixed(16.0),
                ..Style::default()
            },
            text: Some("é猫".to_owned()),
            children: Vec::new(),
        }]),
        Desc {
            key: 4,
            style: Style {
                width: Len::Fixed(0.0),
                height: Len::Fixed(0.0),
                ..Style::default()
            },
            text: Some(String::new()),
            children: Vec::new(),
        },
    ]);
    assert_eq!(actual, expected);
}

#[test]
fn registry_v1_maps_every_style_property_and_length_kind() {
    let desc = EventToDesc::from_events([
        begin(10),
        dir(10, 0),
        len(10, 0, 0, 17.0), // Auto ignores, but still validates, its value.
        len(10, 1, 1, 20.0),
        len(10, 0, 2, 2.0), // Last write to width wins.
        style(10, 0, 3.0),
        style(10, 1, 4.0),
        style(10, 2, -5.0),
        style(10, 3, 6.0),
        style(10, 4, 1.0),
        style(10, 5, 0.0),
        end(10),
    ])
    .unwrap();
    assert_eq!(
        desc,
        Desc::new(
            10,
            Style {
                dir: Dir::Row,
                width: Len::Fill(2.0),
                height: Len::Fixed(20.0),
                padding: 3.0,
                gap: 4.0,
                scroll: true,
                focusable: false,
                offset: (-5.0, 6.0),
                z_index: 0,
                cursor: None,
                translate: (0.0, 0.0),
                scale: (1.0, 1.0),
                look: Default::default(),
            },
        )
    );

    for (kind, expected) in [(0, Len::Auto), (1, Len::Fixed(7.0)), (2, Len::Fill(7.0))] {
        for prop in 0..=1 {
            let desc =
                EventToDesc::from_events([begin(1), len(1, prop, kind, 7.0), end(1)]).unwrap();
            let actual = if prop == 0 {
                desc.style.width
            } else {
                desc.style.height
            };
            assert_eq!(actual, expected, "prop={prop}, kind={kind}");
        }
    }

    let signed_zero = EventToDesc::from_events([
        begin(1),
        len(1, 0, 1, -0.0),
        style(1, 0, -0.0),
        style(1, 1, -0.0),
        end(1),
    ])
    .unwrap();
    assert_eq!(signed_zero.style.width, Len::Fixed(-0.0));
    let Len::Fixed(width) = signed_zero.style.width else {
        unreachable!()
    };
    assert_eq!(width.to_bits(), (-0.0f32).to_bits());
    assert_eq!(signed_zero.style.padding.to_bits(), (-0.0f32).to_bits());
    assert_eq!(signed_zero.style.gap.to_bits(), (-0.0f32).to_bits());
}

#[test]
fn duplicate_sibling_keys_are_refused_at_every_depth() {
    assert_eq!(
        EventToDesc::from_events([begin(1), begin(2), end(2), begin(2), end(2), end(1),]),
        Err(EventError::DuplicateKey { parent: 1, key: 2 })
    );
    assert_eq!(
        EventToDesc::from_events([
            begin(1),
            begin(2),
            begin(3),
            end(3),
            begin(3),
            end(3),
            end(2),
            end(1),
        ]),
        Err(EventError::DuplicateKey { parent: 2, key: 3 })
    );
}

#[test]
fn depth_and_extent_are_bounded_before_recursive_layout() {
    let mut deep: Vec<UiEvent> = (0..=MAX_UI_DEPTH).map(|key| begin(key as u64)).collect();
    deep.extend((0..=MAX_UI_DEPTH).rev().map(|key| end(key as u64)));
    assert_eq!(
        EventToDesc::from_events(deep),
        Err(EventError::DepthLimit {
            depth: MAX_UI_DEPTH + 1
        })
    );
    assert_eq!(
        EventToDesc::from_events([begin(1), len(1, 0, 2, MAX_UI_EXTENT * 2.0), end(1),]),
        Err(EventError::InvalidNumericValue {
            key: 1,
            value_bits: (MAX_UI_EXTENT * 2.0).to_bits(),
        })
    );
}

#[test]
fn malformed_nesting_and_targets_fail_closed() {
    for (events, expected) in [
        (vec![], EventError::MissingRoot),
        (vec![text(1, "orphan")], EventError::NoCurrentNode),
        (
            vec![begin(1), dir(2, 0), end(1)],
            EventError::NotCurrentNode {
                expected: 1,
                got: 2,
            },
        ),
        (
            vec![begin(1), dir(2, 99), end(1)],
            EventError::NotCurrentNode {
                expected: 1,
                got: 2,
            },
        ),
        (
            vec![begin(1), begin(2), end(1), end(2)],
            EventError::NotCurrentNode {
                expected: 2,
                got: 1,
            },
        ),
        (vec![end(1)], EventError::UnexpectedEnd { key: 1 }),
        (vec![begin(1)], EventError::UnbalancedStack { key: 1 }),
        (
            vec![begin(1), end(1), begin(2), end(2)],
            EventError::MultipleRoots { key: 2 },
        ),
        (
            vec![begin(1), begin(1), end(1), end(1)],
            EventError::NodeAlreadyOpen { key: 1 },
        ),
        (
            vec![begin(1), end(1), text(1, "late")],
            EventError::NoCurrentNode,
        ),
    ] {
        assert_eq!(EventToDesc::from_events(events), Err(expected));
    }
}

#[test]
fn unknown_registry_values_are_refused() {
    for (event, expected) in [
        (dir(1, 2), EventError::UnknownDirection { key: 1, value: 2 }),
        (
            len(1, 2, 1, 1.0),
            EventError::UnknownLengthProperty { key: 1, value: 2 },
        ),
        (
            len(1, 0, 3, 1.0),
            EventError::UnknownLengthKind { key: 1, value: 3 },
        ),
        (
            style(1, 6, 1.0),
            EventError::UnknownStyleProperty { key: 1, value: 6 },
        ),
    ] {
        assert_eq!(
            EventToDesc::from_events([begin(1), event, end(1)]),
            Err(expected)
        );
    }
}

#[test]
fn nonfinite_negative_and_nonbinary_values_are_refused() {
    for (event, value_bits) in [
        (len(1, 0, 1, -1.0), (-1.0f32).to_bits()),
        (len(1, 1, 2, f32::NAN), f32::NAN.to_bits()),
        // Auto still carries a length value and must satisfy the same rule.
        (len(1, 0, 0, f32::INFINITY), f32::INFINITY.to_bits()),
        (style(1, 0, -1.0), (-1.0f32).to_bits()),
        (style(1, 1, f32::NAN), f32::NAN.to_bits()),
        (style(1, 2, f32::INFINITY), f32::INFINITY.to_bits()),
        (style(1, 3, f32::NEG_INFINITY), f32::NEG_INFINITY.to_bits()),
        (style(1, 4, -0.0), (-0.0f32).to_bits()),
        (style(1, 5, 0.5), 0.5f32.to_bits()),
        (style(1, 4, f32::NAN), f32::NAN.to_bits()),
        (style(1, 5, 2.0), 2.0f32.to_bits()),
    ] {
        assert_eq!(
            EventToDesc::from_events([begin(1), event, end(1)]),
            Err(EventError::InvalidNumericValue { key: 1, value_bits })
        );
    }
}

#[test]
fn a_refused_event_does_not_mutate_the_candidate() {
    let mut builder = EventToDesc::new();
    builder.push(begin(1)).unwrap();
    assert_eq!(
        builder.push(style(1, 0, -1.0)),
        Err(EventError::InvalidNumericValue {
            key: 1,
            value_bits: (-1.0f32).to_bits(),
        })
    );
    builder.push(style(1, 0, 9.0)).unwrap();
    builder.push(text(1, "first")).unwrap();
    builder.push(text(1, "last")).unwrap();
    builder.push(end(1)).unwrap();
    assert_eq!(
        builder.finish().unwrap(),
        Desc {
            key: 1,
            style: Style {
                padding: 9.0,
                ..Style::default()
            },
            text: Some("last".to_owned()),
            children: Vec::new(),
        }
    );
}

#[test]
fn stale_handles_are_rejected_by_the_queue_before_adaptation() {
    let mut queue = UiQueue::new();
    let stale = queue.node(7).unwrap();
    assert_eq!(queue.retire(stale), Ok(true));
    assert_eq!(queue.begin(stale), Err(UiError::StaleHandle));
    let events = queue.take_events();
    assert!(events.is_empty());

    // UiEvent carries keys, not generation handles; the adapter therefore
    // requires a non-empty validated stream and cannot resurrect this handle.
    assert_eq!(
        EventToDesc::from_events(events),
        Err(EventError::MissingRoot)
    );
}

#[test]
fn a_text_node_may_not_also_have_children() {
    assert_eq!(
        EventToDesc::from_events([begin(1), begin(2), end(2), text(1, "late"), end(1),]),
        Err(EventError::TextWithChildren { key: 1 })
    );
}

#[test]
fn registry_v2_events_are_validated_defensively() {
    // The v2 properties the adapter accepts today, and nothing further.
    for prop in [9u32, 10, 11, 12, 13] {
        assert!(
            EventToDesc::from_events([begin(1), style(1, prop, 1.0), end(1)]).is_ok(),
            "style prop {prop}"
        );
    }
    assert!(EventToDesc::from_events([begin(1), style(1, 10, -1.0), end(1)]).is_err());
    assert!(EventToDesc::from_events([begin(1), style(1, 11, 1.5), end(1)]).is_err());
    assert!(EventToDesc::from_events([begin(1), style(1, 25, 1.0), end(1)]).is_err());
    // A colour is only valid on a colour property.
    assert!(EventToDesc::from_events([
        begin(1),
        UiEvent::StyleU32 {
            key: 1,
            prop: 9,
            value: 1
        },
        end(1)
    ])
    .is_err());
    assert!(EventToDesc::from_events([
        begin(1),
        UiEvent::StyleU32 {
            key: 1,
            prop: 6,
            value: 0xff00_00ff
        },
        end(1)
    ])
    .is_ok());
    // Transformations: bounded, finite, registered.
    assert!(EventToDesc::from_events([
        begin(1),
        UiEvent::Style3 {
            key: 1,
            prop: 22,
            bits: [1.0f32.to_bits(), 1.0f32.to_bits(), 0]
        },
        end(1)
    ])
    .is_ok());
    assert!(EventToDesc::from_events([
        begin(1),
        UiEvent::Style3 {
            key: 1,
            prop: 22,
            bits: [f32::NAN.to_bits(), 1.0f32.to_bits(), 0]
        },
        end(1)
    ])
    .is_err());
    // Cursors: a closed set.
    assert!(
        EventToDesc::from_events([begin(1), UiEvent::Cursor { key: 1, kind: 2 }, end(1)]).is_ok()
    );
    assert!(
        EventToDesc::from_events([begin(1), UiEvent::Cursor { key: 1, kind: 16 }, end(1)]).is_err()
    );
}

#[test]
fn registry_v2_appearance_reaches_the_painted_tree() {
    let desc = EventToDesc::from_events([
        begin(1),
        style(1, 11, 0.5),
        style(1, 10, 6.0),
        UiEvent::StyleU32 {
            key: 1,
            prop: 7,
            value: 0x1020_3080,
        },
        UiEvent::StyleU32 {
            key: 1,
            prop: 6,
            value: 0xff00_00ff,
        },
        style(1, 9, 2.0),
        text(1, "x"),
        end(1),
    ])
    .unwrap();
    let look = &desc.style.look;
    assert_eq!(look.background, Some(0x1020_3080));
    assert_eq!(look.border, Some((0xff00_00ff, 2.0)));
    assert_eq!(look.opacity, 0.5);
    assert_eq!(look.radius, 6.0);
    // A zero width removes the border instead of painting a hairline.
    let empty = EventToDesc::from_events([begin(1), style(1, 9, 0.0), end(1)]).unwrap();
    assert_eq!(empty.style.look.border, None);
}

#[test]
fn appearance_never_changes_geometry() {
    let plain = EventToDesc::from_events([begin(1), style(1, 0, 8.0), end(1)]).unwrap();
    let dressed = EventToDesc::from_events([
        begin(1),
        style(1, 0, 8.0),
        style(1, 11, 0.25),
        style(1, 10, 40.0),
        UiEvent::StyleU32 {
            key: 1,
            prop: 7,
            value: 0xffff_ffff,
        },
        end(1),
    ])
    .unwrap();
    let mut a = Ui::new(
        Desc::new(0, Style::default()).with(vec![plain]),
        (200.0, 200.0),
    )
    .unwrap();
    let mut b = Ui::new(
        Desc::new(0, Style::default()).with(vec![dressed]),
        (200.0, 200.0),
    )
    .unwrap();
    assert_eq!(a.rect(&[1]), b.rect(&[1]));
    a.dispatch(&ui_core::Event::Click { x: 10.0, y: 10.0 });
    b.dispatch(&ui_core::Event::Click { x: 10.0, y: 10.0 });
    assert_eq!(a.hit(10.0, 10.0), b.hit(10.0, 10.0));
    // Radius is clamped to the painted box, never beyond half its small side.
    let look = Look {
        radius: 500.0,
        ..Look::default()
    };
    let rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 40.0,
        h: 16.0,
    };
    assert_eq!(look.radius(&rect), 8.0);
}

#[test]
fn registry_v2_shadows_alignment_and_text_options_reach_the_tree() {
    let desc = EventToDesc::from_events([
        begin(1),
        style(1, 12, 3.0),
        style(1, 13, 2.0),
        style(1, 16, 1.0),
        style(1, 17, 2.0),
        style(1, 18, 1.0),
        style(1, 19, 1.0),
        style(1, 20, 0.0),
        end(1),
    ])
    .unwrap();
    let look = &desc.style.look;
    assert_eq!(look.shadow, Some((3.0, 2.0)));
    assert_eq!(look.align_main, ui_core::Align::Center);
    assert_eq!(look.align_cross, ui_core::Align::End);
    assert_eq!(look.text_align, ui_core::Align::Center);
    assert!(look.ellipsis && !look.wrap);
    // A zero shadow removes it instead of painting an invisible box.
    let none = EventToDesc::from_events([begin(1), style(1, 12, 0.0), end(1)]).unwrap();
    assert_eq!(none.style.look.shadow, None);
    // Alignments are exact: anything but 0, 1 or 2 is refused.
    for bad in [3.0f32, -1.0, 0.5] {
        assert!(EventToDesc::from_events([begin(1), style(1, 16, bad), end(1)]).is_err());
    }
    // The text options are bit-exact booleans.
    assert!(EventToDesc::from_events([begin(1), style(1, 19, 0.5), end(1)]).is_err());
}

#[test]
fn the_visible_property_is_bit_exact_and_defaults_to_true() {
    let shown = EventToDesc::from_events([begin(1), end(1)]).unwrap();
    assert!(shown.style.look.visible);
    let hidden = EventToDesc::from_events([begin(1), style(1, 15, 0.0), end(1)]).unwrap();
    assert!(!hidden.style.look.visible);
    let back =
        EventToDesc::from_events([begin(1), style(1, 15, 0.0), style(1, 15, 1.0), end(1)]).unwrap();
    assert!(back.style.look.visible);
    assert!(EventToDesc::from_events([begin(1), style(1, 15, 0.5), end(1)]).is_err());
}

#[test]
fn the_v2_transforms_reach_the_transform_model() {
    let two = |prop: u32, a: f32, b: f32| UiEvent::Style3 {
        key: 1,
        prop,
        bits: [a.to_bits(), b.to_bits(), 0.0f32.to_bits()],
    };
    let scaled = EventToDesc::from_events([begin(1), two(22, 2.0, 3.0), end(1)]).unwrap();
    assert_eq!(scaled.style.scale, (2.0, 3.0));
    let moved = EventToDesc::from_events([begin(1), two(24, -4.0, 8.0), end(1)]).unwrap();
    assert_eq!(moved.style.translate, (-4.0, 8.0));
    // A rotation cannot be painted yet, and a silent no-op would make the
    // image disagree with the click: it is refused (fail-closed).
    assert!(EventToDesc::from_events([begin(1), two(23, 45.0, 0.0), end(1)]).is_err());
    assert!(EventToDesc::from_events([begin(1), two(22, 99.0, 1.0), end(1)]).is_err());
    // `c` is reserved.
    assert!(EventToDesc::from_events([
        begin(1),
        UiEvent::Style3 {
            key: 1,
            prop: 24,
            bits: [1.0f32.to_bits(), 1.0f32.to_bits(), 1.0f32.to_bits()],
        },
        end(1)
    ])
    .is_err());
}

#[test]
fn z_index_must_be_an_integer() {
    let style = |v: f32| UiEvent::Style {
        key: 1,
        prop: 14,
        value_bits: v.to_bits(),
    };
    let layered = EventToDesc::from_events([begin(1), style(-3.0), end(1)]).unwrap();
    assert_eq!(layered.style.z_index, -3);
    assert!(EventToDesc::from_events([begin(1), style(1.5), end(1)]).is_err());
}

#[test]
fn every_registered_cursor_kind_reaches_the_style() {
    let with = |kind: u32| {
        EventToDesc::from_events([begin(1), UiEvent::Cursor { key: 1, kind }, end(1)])
            .map(|d| d.style.cursor)
    };
    assert_eq!(with(0).unwrap(), Some(ui_core::Cursor::Default));
    assert_eq!(with(2).unwrap(), Some(ui_core::Cursor::Text));
    assert_eq!(with(9).unwrap(), Some(ui_core::Cursor::Grabbing));
    assert_eq!(with(15).unwrap(), Some(ui_core::Cursor::Zoom));
    assert!(with(16).is_err(), "hors registre : refusé, pas la flèche");
}
