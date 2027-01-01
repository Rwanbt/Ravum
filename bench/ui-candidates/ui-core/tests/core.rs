use ui_core::*;

fn st() -> Style {
    Style::default()
}

fn fixed(w: f32, h: f32) -> Style {
    Style {
        width: Len::Fixed(w),
        height: Len::Fixed(h),
        ..st()
    }
}

/// Application de qualification 0 (PLAN §6) : compteur et liste de tâches.
struct App {
    count: i64,
    tasks: Vec<(u64, String)>,
    label: String,
}

impl App {
    fn view(&self) -> Desc {
        let rows: Vec<Desc> = self
            .tasks
            .iter()
            .map(|(k, t)| {
                Desc::new(
                    *k,
                    Style {
                        dir: Dir::Row,
                        height: Len::Fixed(20.0),
                        width: Len::Fill(1.0),
                        focusable: true,
                        ..st()
                    },
                )
                .with(vec![Desc::text(1, t)])
            })
            .collect();
        Desc::new(
            1,
            Style {
                dir: Dir::Column,
                width: Len::Fixed(400.0),
                height: Len::Fixed(300.0),
                padding: 4.0,
                gap: 4.0,
                ..st()
            },
        )
        .with(vec![
            Desc::new(
                10,
                Style {
                    dir: Dir::Row,
                    height: Len::Fixed(24.0),
                    width: Len::Fill(1.0),
                    gap: 4.0,
                    ..st()
                },
            )
            .with(vec![
                Desc::new(
                    11,
                    Style {
                        focusable: true,
                        ..fixed(40.0, 24.0)
                    },
                )
                .with(vec![Desc::text(1, "+")]),
                Desc::new(
                    12,
                    Style {
                        width: Len::Fill(1.0),
                        height: Len::Fixed(24.0),
                        ..st()
                    },
                )
                .with(vec![Desc::text(
                    1,
                    &format!("{}: {}", self.label, self.count),
                )]),
            ]),
            Desc::new(
                20,
                Style {
                    dir: Dir::Column,
                    scroll: true,
                    width: Len::Fill(1.0),
                    height: Len::Fill(1.0),
                    gap: 2.0,
                    ..st()
                },
            )
            .with(rows),
        ])
    }
}

fn app(n: u64) -> App {
    App {
        count: 0,
        tasks: (0..n).map(|k| (100 + k, format!("task {k}"))).collect(),
        label: "count".into(),
    }
}

#[test]
fn layout_places_fixed_fill_and_padding() {
    let ui = Ui::new(app(3).view(), (800.0, 600.0)).unwrap();
    assert_eq!(
        ui.rect(&[1]).unwrap(),
        Rect {
            x: 0.0,
            y: 0.0,
            w: 800.0,
            h: 600.0
        }
    );
    assert_eq!(
        ui.rect(&[1, 10, 11]).unwrap(),
        Rect {
            x: 4.0,
            y: 4.0,
            w: 40.0,
            h: 24.0
        }
    );
    // Fill : le reste de la rangée après le bouton et l'écart.
    assert_eq!(ui.rect(&[1, 10, 12]).unwrap().w, 800.0 - 8.0 - 40.0 - 4.0);
    // La liste prend le reste de la colonne.
    assert_eq!(ui.rect(&[1, 20]).unwrap().h, 600.0 - 8.0 - 24.0 - 4.0);
    assert_eq!(ui.rect(&[1, 20, 101]).unwrap().y, 4.0 + 24.0 + 4.0 + 22.0);
    assert!(ui.verify().is_empty(), "{:?}", ui.verify());
}

#[test]
fn keyed_patch_keeps_identity_focus_and_scroll() {
    let mut a = app(40);
    let mut ui = Ui::new(a.view(), (400.0, 300.0)).unwrap();
    let r = ui.rect(&[1, 20, 105]).unwrap();
    ui.dispatch(&Event::Click {
        x: r.x + 1.0,
        y: r.y + 1.0,
    });
    assert_eq!(ui.focus(), Some(&vec![1, 20, 105]));
    let l = ui.rect(&[1, 20]).unwrap();
    ui.dispatch(&Event::Scroll {
        x: l.x + 5.0,
        y: l.y + 5.0,
        dy: 50.0,
    });
    assert_eq!(ui.state(&[1, 20]).unwrap().scroll, 50.0);

    a.tasks.insert(10, (999, "new".into()));
    a.tasks.remove(0);
    let stats = ui.patch(ui.generation(), a.view()).unwrap();
    assert_eq!((stats.created, stats.removed), (2, 2)); // la ligne et son texte
    assert_eq!(ui.focus(), Some(&vec![1, 20, 105]));
    assert_eq!(ui.state(&[1, 20]).unwrap().scroll, 50.0);

    // Retirer la ligne qui a le focus retire le focus, pas un autre nœud.
    a.tasks.retain(|(k, _)| *k != 105);
    ui.patch(ui.generation(), a.view()).unwrap();
    assert_eq!(ui.focus(), None);
    assert!(ui.state(&[1, 20, 105]).is_none());
}

#[test]
fn overlapping_hits_follow_paint_order_not_key_order() {
    let ui = Ui::new(
        Desc::new(
            1,
            Style {
                dir: Dir::Row,
                ..st()
            },
        )
        .with(vec![
            Desc::new(9, fixed(100.0, 100.0)),
            Desc::new(
                1,
                Style {
                    offset: (-100.0, 0.0),
                    ..fixed(100.0, 100.0)
                },
            ),
        ]),
        (100.0, 100.0),
    )
    .unwrap();
    assert_eq!(ui.hit(10.0, 10.0), Some(vec![1, 1]));
}

#[test]
fn nonfinite_scroll_and_overflowing_geometry_are_refused() {
    let mut ui = Ui::new(app(40).view(), (400.0, 300.0)).unwrap();
    let list = ui.rect(&[1, 20]).unwrap();
    ui.dispatch(&Event::Scroll {
        x: list.x + 5.0,
        y: list.y + 5.0,
        dy: f32::NAN,
    });
    assert_eq!(ui.state(&[1, 20]).unwrap().scroll, 0.0);

    let mut huge = app(1).view();
    huge.children[0].children[0].style.width = Len::Fill(f32::MAX);
    assert!(matches!(
        ui.patch(ui.generation(), huge),
        Err(PatchError::InvalidSize { .. })
    ));
}

#[test]
fn broken_patches_are_refused_and_the_tree_is_kept() {
    let a = app(3);
    let mut ui = Ui::new(a.view(), (400.0, 300.0)).unwrap();
    let g = ui.generation();
    let before = ui.rects().clone();

    let mut dup = a.view();
    dup.children[1].children.push(Desc::text(100, "dup"));
    assert_eq!(
        ui.patch(g, dup),
        Err(PatchError::DuplicateKey {
            parent: vec![1, 20],
            key: 100
        })
    );

    for bad in [f32::NAN, -1.0, f32::INFINITY] {
        let mut v = a.view();
        v.children[0].children[0].style.width = Len::Fixed(bad);
        assert_eq!(
            ui.patch(g, v),
            Err(PatchError::InvalidSize {
                path: vec![1, 10, 11]
            })
        );
    }
    let mut v = a.view();
    v.children[0].style.offset = (f32::NAN, 0.0);
    assert!(matches!(
        ui.patch(g, v),
        Err(PatchError::InvalidSize { .. })
    ));

    assert_eq!(ui.generation(), g);
    assert_eq!(ui.rects(), &before);

    // Patch périmé : construit sur une génération déjà dépassée.
    ui.patch(g, a.view()).unwrap();
    assert_eq!(
        ui.patch(g, a.view()),
        Err(PatchError::Stale {
            expected: g + 1,
            got: g
        })
    );
    assert!(Ui::new(Desc::new(1, fixed(-3.0, 1.0)), (1.0, 1.0)).is_err());
}

#[test]
fn verify_flags_overflow_out_of_container_and_overlap() {
    let tree = |kids: Vec<Desc>| {
        Desc::new(
            1,
            Style {
                dir: Dir::Row,
                ..fixed(100.0, 20.0)
            },
        )
        .with(kids)
    };

    let ok = Ui::new(
        tree(vec![
            Desc::new(2, fixed(40.0, 20.0)).with(vec![Desc::text(1, "abc")])
        ]),
        (100.0, 20.0),
    )
    .unwrap();
    assert!(ok.verify().is_empty());

    let over = Ui::new(
        tree(vec![
            Desc::new(2, fixed(16.0, 20.0)).with(vec![Desc::text(1, "abc")])
        ]),
        (100.0, 20.0),
    )
    .unwrap();
    assert_eq!(
        over.verify(),
        vec![Diagnostic {
            rule: Rule::Overflow,
            path: vec![1, 2, 1],
            other: None
        }]
    );

    let out = Ui::new(
        tree(vec![
            Desc::new(2, fixed(60.0, 20.0)),
            Desc::new(3, fixed(60.0, 20.0)),
        ]),
        (100.0, 20.0),
    )
    .unwrap();
    assert_eq!(
        out.verify(),
        vec![Diagnostic {
            rule: Rule::OutOfContainer,
            path: vec![1, 3],
            other: None
        }]
    );

    let lap = Ui::new(
        tree(vec![
            Desc::new(2, fixed(30.0, 20.0)),
            Desc::new(
                3,
                Style {
                    offset: (-10.0, 0.0),
                    ..fixed(30.0, 20.0)
                },
            ),
        ]),
        (100.0, 20.0),
    )
    .unwrap();
    assert_eq!(
        lap.verify(),
        vec![Diagnostic {
            rule: Rule::Overlap,
            path: vec![1, 2],
            other: Some(vec![1, 3])
        }]
    );

    // Un conteneur défilant peut dépasser dans son axe principal.
    let ui = Ui::new(app(100).view(), (400.0, 300.0)).unwrap();
    assert!(ui.verify().is_empty(), "{:?}", ui.verify());
    // Mais pas sans défilement.
    let mut v = app(100).view();
    v.children[1].style.scroll = false;
    let ui = Ui::new(v, (400.0, 300.0)).unwrap();
    assert!(ui.verify().iter().all(|d| d.rule == Rule::OutOfContainer) && !ui.verify().is_empty());
}

#[test]
fn verify_is_deterministic() {
    let mut v = app(200).view();
    v.children[1].style.scroll = false;
    v.children[0].children[0].style.offset = (500.0, 3.0);
    let first = Ui::new(v.clone(), (400.0, 300.0)).unwrap().verify();
    assert!(!first.is_empty());
    for _ in 0..20 {
        assert_eq!(Ui::new(v.clone(), (400.0, 300.0)).unwrap().verify(), first);
    }
}

#[test]
fn clipped_children_are_not_hit() {
    let ui_app = app(100);
    let mut ui = Ui::new(ui_app.view(), (400.0, 300.0)).unwrap();
    let far = ui.rect(&[1, 20, 199]).unwrap();
    assert!(far.y > 300.0);
    ui.dispatch(&Event::Click {
        x: far.x + 1.0,
        y: 299.0,
    });
    assert!(ui.take_clicks().iter().all(|p| p != &vec![1, 20, 199]));
}

/// U3 : 10 000 événements et 20 éditions sans perte d'état ni d'événement.
#[test]
fn ten_thousand_events_and_twenty_edits_lose_nothing() {
    let mut a = app(30);
    let mut ui = Ui::new(a.view(), (400.0, 300.0)).unwrap();
    let plus = ui.rect(&[1, 10, 11]).unwrap();
    let list = ui.rect(&[1, 20]).unwrap();
    ui.dispatch(&Event::Scroll {
        x: list.x + 2.0,
        y: list.y + 2.0,
        dy: 30.0,
    });
    let mut expected = 0i64;
    let mut seed = 0x2545_f491_u64;
    for i in 0..10_000u32 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        if seed.is_multiple_of(3) {
            ui.dispatch(&Event::Click {
                x: plus.x + 2.0,
                y: plus.y + 2.0,
            });
            expected += 1;
        } else {
            ui.dispatch(&Event::Click {
                x: 300.0,
                y: plus.y + 2.0,
            });
        }
        for p in ui.take_clicks() {
            if p.starts_with(&[1, 10, 11]) {
                a.count += 1;
            }
        }
        if i % 500 == 499 {
            // Édition : texte, structure (une tâche en plus) et style.
            a.label = format!("n{}", i / 500);
            a.tasks.push((1000 + i as u64, format!("t{i}")));
            ui.patch(ui.generation(), a.view()).unwrap();
            assert_eq!(ui.focus(), Some(&vec![1, 10, 11]));
            assert_eq!(ui.state(&[1, 20]).unwrap().scroll, 30.0);
        }
    }
    assert_eq!(a.count, expected);
    assert!(expected > 3000);
    assert_eq!(ui.generation(), 21);
    assert!(ui.verify().is_empty());
}

#[test]
fn focus_cycles_in_tree_order() {
    let mut ui = Ui::new(app(2).view(), (400.0, 300.0)).unwrap();
    let order: Vec<Path> = (0..4)
        .map(|_| {
            ui.dispatch(&Event::FocusNext);
            ui.focus().unwrap().clone()
        })
        .collect();
    assert_eq!(
        order,
        vec![
            vec![1, 10, 11],
            vec![1, 20, 100],
            vec![1, 20, 101],
            vec![1, 10, 11]
        ]
    );
}

#[test]
fn a_stack_measure_drives_layout_and_verify() {
    let d = Desc::new(1, fixed(100.0, 40.0)).with(vec![Desc::text(2, "abcdef")]);
    // The root takes the viewport: make it the 100 × 40 box.
    let mut ui = Ui::new(d.clone(), (100.0, 40.0)).unwrap();
    // Monospace: 6 × 8 = 48 px (auto width = measured width), fits.
    assert_eq!(ui.rect(&[1, 2]).unwrap().w, 48.0);
    assert!(ui.verify().is_empty());
    // A wider font: 6 × 20 = 120 px > 100: the same tree now overflows.
    assert!(ui.set_measure(std::rc::Rc::new(|t: &str| (
        t.chars().count() as f32 * 20.0,
        18.0
    ))));
    assert_eq!(ui.rect(&[1, 2]).unwrap().w, 120.0);
    assert_eq!(ui.verify().len(), 1, "{:?}", ui.verify());
    // Auto height follows the measured line height.
    let auto = Desc::new(
        1,
        Style {
            width: Len::Fixed(300.0),
            ..Style::default()
        },
    )
    .with(vec![Desc::text(2, "abc")]);
    let g = ui.generation();
    ui.patch(g, auto).unwrap();
    assert_eq!(ui.rect(&[1, 2]).unwrap().h, 18.0);
}

#[test]
fn a_bad_measure_is_refused_and_changes_nothing() {
    let d = Desc::new(1, fixed(100.0, 40.0)).with(vec![Desc::text(2, "abc")]);
    let mut ui = Ui::new(d, (200.0, 100.0)).unwrap();
    let before = ui.rects().clone();
    for bad in [f32::NAN, f32::INFINITY, -1.0] {
        assert!(!ui.set_measure(std::rc::Rc::new(move |_: &str| (bad, 16.0))));
        assert!(!ui.set_measure(std::rc::Rc::new(move |_: &str| (8.0, bad))));
    }
    assert_eq!(ui.rects(), &before);
    // A measure that breaks only on some text: refused when that text
    // arrives by patch, and the active tree stays.
    assert!(ui.set_measure(std::rc::Rc::new(|t: &str| if t == "boom" {
        (f32::NAN, 16.0)
    } else {
        (8.0, 16.0)
    })));
    let g = ui.generation();
    let bad = Desc::new(1, fixed(100.0, 40.0)).with(vec![Desc::text(2, "boom")]);
    assert_eq!(
        ui.patch(g, bad),
        Err(PatchError::InvalidSize { path: vec![1, 2] })
    );
    assert_eq!(ui.generation(), g);
    assert_eq!(ui.find(&[1, 2]).unwrap().text.as_deref(), Some("abc"));
}

#[test]
fn a_stateful_measure_cannot_pass_validation_then_break_layout() {
    let mut ui = Ui::new(app(2).view(), (400.0, 300.0)).unwrap();
    let flip = std::cell::Cell::new(0u32);
    let naive = std::rc::Rc::new(move |t: &str| {
        let n = flip.get();
        flip.set(n + 1);
        // First answer is valid, every later one is NaN.
        if n == 0 {
            (t.chars().count() as f32 * 8.0, 16.0)
        } else {
            (f32::NAN, 16.0)
        }
    });
    assert!(!ui.set_measure(naive));
    assert!(ui.rect(&[1]).is_some(), "the active layout is untouched");
}

#[test]
fn patch_validated_skips_measurement_but_still_refuses_a_stale_base() {
    let mut ui = Ui::new(app(2).view(), (400.0, 300.0)).unwrap();
    let root = app(3).view();
    let seen = std::rc::Rc::new(std::cell::Cell::new(0u32));
    let counted = std::rc::Rc::clone(&seen);
    let watchful = std::rc::Rc::new(move |text: &str| {
        counted.set(counted.get() + 1);
        (text.chars().count() as f32 * 8.0, 16.0)
    });
    assert!(ui.set_measure(watchful));
    // Validation (editor thread) measures each text once and caches it; the
    // install path that follows reuses those sizes and measures nothing.
    let before = seen.get();
    ui.validate_view(&root).unwrap();
    let checked = seen.get();
    assert!(checked > before, "validation measures every distinct text");
    assert!(ui.take_pending_measures() > 0);
    let generation = ui.generation();
    let stats = ui.patch_validated(generation, root).unwrap();
    assert!(stats.kept > 0);
    assert_eq!(
        seen.get(),
        checked,
        "the install path itself never measures"
    );
    assert_eq!(ui.take_pending_measures(), 0);
    assert!(matches!(
        ui.patch_validated(generation, app(4).view()),
        Err(PatchError::Stale { .. })
    ));
}

#[test]
fn alignment_moves_children_inside_the_free_space() {
    use ui_core::Align;
    let mk = |align_main: Align, align_cross: Align| {
        let child = Desc::new(
            2,
            Style {
                width: Len::Fixed(20.0),
                height: Len::Fixed(10.0),
                ..Style::default()
            },
        );
        let target = Desc::new(
            1,
            Style {
                dir: Dir::Row,
                width: Len::Fixed(200.0),
                height: Len::Fixed(200.0),
                look: Look {
                    align_main,
                    align_cross,
                    ..Look::default()
                },
                ..Style::default()
            },
        )
        .with(vec![child]);
        let root = Desc::new(0, Style::default()).with(vec![target]);
        let ui = Ui::new(root, (200.0, 200.0)).unwrap();
        ui.rect(&[0, 1, 2]).unwrap()
    };
    let start = mk(Align::Start, Align::Start);
    let center = mk(Align::Center, Align::Center);
    let end = mk(Align::End, Align::End);
    assert_eq!((start.x, start.y), (0.0, 0.0));
    assert_eq!((center.x, center.y), (90.0, 95.0));
    assert_eq!((end.x, end.y), (180.0, 190.0));
}

#[test]
fn a_scrolling_container_keeps_its_content_at_the_start() {
    use ui_core::Align;
    let tall = Desc::new(
        2,
        Style {
            width: Len::Fixed(20.0),
            height: Len::Fixed(400.0),
            ..Style::default()
        },
    );
    let target = Desc::new(
        1,
        Style {
            height: Len::Fixed(100.0),
            scroll: true,
            look: Look {
                align_main: Align::End,
                ..Look::default()
            },
            ..Style::default()
        },
    )
    .with(vec![tall]);
    let root = Desc::new(0, Style::default()).with(vec![target]);
    let ui = Ui::new(root, (200.0, 200.0)).unwrap();
    assert_eq!(
        ui.rect(&[0, 1, 2]).unwrap().y,
        0.0,
        "content starts at the top"
    );
}

#[test]
fn ellipsis_and_wrap_change_the_painted_text_not_the_box() {
    let mut text = Desc::new(
        2,
        Style {
            width: Len::Fixed(40.0),
            height: Len::Fixed(16.0),
            look: Look {
                ellipsis: true,
                ..Look::default()
            },
            ..Style::default()
        },
    );
    text.text = Some("un texte bien trop long".to_string());
    let root = Desc::new(0, Style::default())
        .with(vec![Desc::new(1, Style::default()).with(vec![text.clone()])]);
    let ui = Ui::new(root, (200.0, 200.0)).unwrap();
    let painted = ui.painted_text(&text).unwrap();
    assert!(painted.ends_with('\u{2026}'), "{painted}");
    assert!(!painted.contains("long"), "{painted}");
    assert_eq!(
        ui.rect(&[0, 1, 2]).unwrap().w,
        40.0,
        "shaping never moves the box"
    );

    let mut wrapped = text.clone();
    wrapped.style.look.ellipsis = false;
    wrapped.style.look.wrap = true;
    let painted = ui.painted_text(&wrapped).unwrap();
    assert!(painted.contains('\n'), "{painted}");
    assert!(painted.contains("long"), "{painted}");
    let root = Desc::new(0, Style::default()).with(vec![
        Desc::new(1, Style::default()).with(vec![wrapped.clone()])
    ]);
    let ui = Ui::new(root, (200.0, 200.0)).unwrap();
    assert_eq!(ui.rect(&[0, 1, 2]).unwrap().w, 40.0);
}

#[test]
fn a_hidden_node_keeps_its_place_but_paints_and_reacts_to_nothing() {
    let boxed = |key: u64, visible: bool| {
        Desc::new(
            key,
            Style {
                width: Len::Fixed(50.0),
                height: Len::Fixed(20.0),
                look: Look {
                    visible,
                    ..Look::default()
                },
                ..Style::default()
            },
        )
    };
    let row = Desc::new(
        1,
        Style {
            dir: Dir::Row,
            width: Len::Fixed(200.0),
            height: Len::Fixed(40.0),
            ..Style::default()
        },
    )
    .with(vec![boxed(2, false), boxed(3, true)]);
    let root = Desc::new(0, Style::default()).with(vec![row]);
    let mut ui = Ui::new(root, (200.0, 200.0)).unwrap();
    // The hidden node keeps its slot: the visible sibling does not move.
    let hidden = ui.rect(&[0, 1, 2]).unwrap();
    let visible = ui.rect(&[0, 1, 3]).unwrap();
    assert_eq!((hidden.x, hidden.w), (0.0, 50.0));
    assert_eq!(visible.x, 50.0);
    // It never receives a click, even at its own centre.
    // The click lands on the nearest painted ancestor (the row), never on the
    // hidden box.
    assert_eq!(ui.hit(25.0, 10.0), Some(vec![0, 1]));
    assert_eq!(ui.hit(75.0, 10.0), Some(vec![0, 1, 3]));
    assert!(!ui.painted(&[0, 1, 2]));
    assert!(ui.painted(&[0, 1, 3]));
    // Focus never lands on it either.
    ui.dispatch(&ui_core::Event::FocusNext);
    assert!(ui.focus().is_none(), "a hidden node is not focusable");
}

#[test]
fn hiding_a_node_hides_its_whole_subtree() {
    let child = Desc::new(
        3,
        Style {
            width: Len::Fixed(10.0),
            height: Len::Fixed(10.0),
            ..Style::default()
        },
    );
    let group = Desc::new(
        2,
        Style {
            width: Len::Fixed(40.0),
            height: Len::Fixed(40.0),
            look: Look {
                visible: false,
                ..Look::default()
            },
            ..Style::default()
        },
    )
    .with(vec![child]);
    let root = Desc::new(0, Style::default()).with(vec![group]);
    let ui = Ui::new(root, (200.0, 200.0)).unwrap();
    assert_eq!(
        ui.hit(5.0, 5.0),
        Some(vec![0]),
        "a click under a hidden group lands on the painted root"
    );
    assert!(!ui.painted(&[0, 2, 3]));
}

#[test]
fn verify_does_not_judge_content_that_is_not_painted() {
    // Same shape as `verify_flags_overflow_out_of_container_and_overlap`: a
    // 16px box holding "abc" overflows; hidden, the same box is not judged.
    let tree = |visible: bool| {
        let leaf = Desc::new(
            2,
            Style {
                width: Len::Fixed(16.0),
                height: Len::Fixed(20.0),
                look: Look {
                    visible,
                    ..Look::default()
                },
                ..Style::default()
            },
        );
        Desc::new(1, Style::default()).with(vec![leaf.with(vec![Desc::text(1, "abc")])])
    };
    let hidden = Ui::new(tree(false), (100.0, 20.0)).unwrap();
    assert!(hidden.verify().is_empty(), "{:?}", hidden.verify());
    let shown = Ui::new(tree(true), (100.0, 20.0)).unwrap();
    assert!(
        !shown.verify().is_empty(),
        "the same box, painted, overflows"
    );
}

#[test]
fn a_translate_moves_the_paint_and_the_click_together() {
    let leaf = Desc::new(
        2,
        Style {
            width: Len::Fixed(20.0),
            height: Len::Fixed(20.0),
            translate: (30.0, 10.0),
            ..Style::default()
        },
    );
    let root = Desc::new(0, Style::default()).with(vec![leaf]);
    let ui = Ui::new(root, (200.0, 200.0)).unwrap();
    // Layout is untouched: the node keeps its slot at the origin.
    assert_eq!(ui.rect(&[0, 2]).unwrap().x, 0.0);
    // Paint and hit use the same transformed rectangle.
    let seen = ui.visual(&[0, 2]).unwrap();
    assert_eq!((seen.x, seen.y), (30.0, 10.0));
    assert_eq!(ui.hit(35.0, 15.0), Some(vec![0, 2]));
    assert_eq!(
        ui.hit(5.0, 5.0),
        Some(vec![0]),
        "the vacated slot is the root"
    );
}

#[test]
fn a_scale_transforms_paint_and_hit_about_the_centre() {
    let leaf = Desc::new(
        2,
        Style {
            width: Len::Fixed(40.0),
            height: Len::Fixed(40.0),
            scale: (2.0, 2.0),
            ..Style::default()
        },
    );
    let root = Desc::new(0, Style::default()).with(vec![leaf]);
    let ui = Ui::new(root, (200.0, 200.0)).unwrap();
    let seen = ui.visual(&[0, 2]).unwrap();
    // Centre (20,20) is a fixed point; the box doubles around it.
    assert_eq!((seen.x, seen.y, seen.w, seen.h), (-20.0, -20.0, 80.0, 80.0));
    assert_eq!(ui.hit(50.0, 50.0), Some(vec![0, 2]), "inside the grown box");
    assert_eq!(ui.hit(70.0, 70.0), Some(vec![0]), "outside it");
}

#[test]
fn nested_transforms_compose_and_stay_consistent_with_the_click() {
    let inner = Desc::new(
        3,
        Style {
            width: Len::Fixed(10.0),
            height: Len::Fixed(10.0),
            translate: (5.0, 5.0),
            ..Style::default()
        },
    );
    let outer = Desc::new(
        2,
        Style {
            width: Len::Fixed(50.0),
            height: Len::Fixed(50.0),
            translate: (20.0, 20.0),
            scale: (2.0, 2.0),
            ..Style::default()
        },
    )
    .with(vec![inner]);
    let root = Desc::new(0, Style::default()).with(vec![outer]);
    let ui = Ui::new(root, (400.0, 400.0)).unwrap();
    let seen = ui.visual(&[0, 2, 3]).unwrap();
    // The deepest box sits where it is drawn, and clicking there hits it.
    assert_eq!(ui.hit(seen.x + 1.0, seen.y + 1.0), Some(vec![0, 2, 3]));
    assert!(seen.w > 10.0, "the parent's scale applies: {seen:?}");
}

#[test]
fn z_index_reorders_siblings_only() {
    // Both children land on the same slot, so only the paint order decides:
    // the second one is pulled back onto the first.
    let boxed = |key: u64, z: i32, dy: f32| {
        Desc::new(
            key,
            Style {
                width: Len::Fixed(40.0),
                height: Len::Fixed(40.0),
                offset: (0.0, dy),
                z_index: z,
                ..Style::default()
            },
        )
    };
    // Two overlapping siblings: the later one wins unless z_index says otherwise.
    let root = Desc::new(0, Style::default()).with(vec![boxed(1, 0, 0.0), boxed(2, 0, -40.0)]);
    let ui = Ui::new(root, (200.0, 200.0)).unwrap();
    assert_eq!(ui.hit(10.0, 10.0), Some(vec![0, 2]), "declaration order");
    let root = Desc::new(0, Style::default()).with(vec![boxed(1, 5, 0.0), boxed(2, 0, -40.0)]);
    let ui = Ui::new(root, (200.0, 200.0)).unwrap();
    assert_eq!(ui.hit(10.0, 10.0), Some(vec![0, 1]), "z_index 5 is on top");
}

#[test]
fn z_index_cannot_lift_a_child_above_its_uncle() {
    // A raised grandchild inside the first subtree must not steal the click
    // from the second subtree, which is painted later (UI-D33).
    let grandchild = Desc::new(
        3,
        Style {
            width: Len::Fixed(60.0),
            height: Len::Fixed(60.0),
            z_index: 99,
            ..Style::default()
        },
    );
    let first = Desc::new(1, Style::default()).with(vec![grandchild]);
    let second = Desc::new(
        2,
        Style {
            width: Len::Fixed(60.0),
            height: Len::Fixed(60.0),
            offset: (0.0, -60.0),
            ..Style::default()
        },
    );
    let root = Desc::new(0, Style::default()).with(vec![first, second]);
    let ui = Ui::new(root, (200.0, 200.0)).unwrap();
    assert_eq!(
        ui.hit(10.0, 10.0),
        Some(vec![0, 2]),
        "z_index stops at the parent"
    );
}

#[test]
fn the_cursor_follows_the_hovered_node_and_never_moves_anything() {
    let button = Desc::new(
        2,
        Style {
            width: Len::Fixed(40.0),
            height: Len::Fixed(20.0),
            cursor: Some(Cursor::Pointer),
            ..Style::default()
        },
    );
    let label = Desc::new(
        3,
        Style {
            width: Len::Fixed(10.0),
            height: Len::Fixed(10.0),
            ..Style::default()
        },
    );
    let panel = Desc::new(
        1,
        Style {
            width: Len::Fixed(100.0),
            height: Len::Fixed(100.0),
            cursor: Some(Cursor::Text),
            ..Style::default()
        },
    )
    .with(vec![button.with(vec![label])]);
    let root = Desc::new(0, Style::default()).with(vec![panel]);
    let ui = Ui::new(root, (200.0, 200.0)).unwrap();
    // The button wins inside its box; its child inherits it.
    assert_eq!(ui.cursor_at(10.0, 10.0), Some(Cursor::Pointer));
    // Outside the button the panel's own cursor applies.
    assert_eq!(ui.cursor_at(80.0, 80.0), Some(Cursor::Text));
    // Geometry is untouched by cursors.
    assert_eq!(ui.rect(&[0, 1, 2]).unwrap().w, 40.0);
    // No cursor anywhere: the host keeps its arrow rather than guessing.
    let bare = Ui::new(
        Desc::new(0, Style::default()).with(vec![Desc::new(
            1,
            Style {
                width: Len::Fixed(10.0),
                height: Len::Fixed(10.0),
                ..Style::default()
            },
        )]),
        (100.0, 100.0),
    )
    .unwrap();
    assert_eq!(bare.cursor_at(5.0, 5.0), None);
}

#[test]
fn a_hidden_node_never_proposes_its_cursor() {
    // UI-D33 × `style.prop` 15 : un nœud masqué ne reçoit aucun clic, donc son
    // curseur ne doit pas non plus apparaître au survol. C'est le genre de
    // combinaison que deux lots séparés peuvent laisser incohérente.
    let hidden = Desc::new(
        1,
        Style {
            width: Len::Fixed(50.0),
            height: Len::Fixed(50.0),
            cursor: Some(Cursor::Pointer),
            look: Look {
                visible: false,
                ..Look::default()
            },
            ..Style::default()
        },
    );
    let root = Desc::new(0, Style::default()).with(vec![hidden]);
    let ui = Ui::new(root, (200.0, 200.0)).unwrap();
    assert_eq!(
        ui.hit(10.0, 10.0),
        Some(vec![0]),
        "the click lands on the root"
    );
    assert_eq!(
        ui.cursor_at(10.0, 10.0),
        None,
        "no pointer shape from a hidden node"
    );
}

#[test]
fn z_index_never_moves_anything() {
    // L'ordre de peinture ne doit pas influencer la disposition : deux frères
    // de même taille restent à leurs places, quel que soit leur z_index.
    let boxed = |key: u64, z: i32| {
        Desc::new(
            key,
            Style {
                width: Len::Fixed(30.0),
                height: Len::Fixed(10.0),
                z_index: z,
                ..Style::default()
            },
        )
    };
    let root = Desc::new(0, Style::default()).with(vec![boxed(1, 9), boxed(2, -9)]);
    let ui = Ui::new(root, (200.0, 200.0)).unwrap();
    assert_eq!(ui.rect(&[0, 1]).unwrap().y, 0.0);
    assert_eq!(
        ui.rect(&[0, 2]).unwrap().y,
        10.0,
        "declaration order in the layout"
    );
}
