//! Contrats du banc de baseline : le flux est valide pour les deux chemins, les
//! deux chemins produisent la même vue, et les quantiles se calculent sans
//! dépendre de l'ordre des échantillons.

use ui_baseline::{events, summarize, Channel, NODES};

/// The synthetic row is wider than the viewport by design (it measures the
/// stage, not a product layout): `verify` only looks at the numbers there.
fn geometry_findings(ui: &Ui) -> usize {
    ui.verify()
        .iter()
        .filter(|d| d.rule != ui_core::Rule::Overflow)
        .count()
}
use ui_core::{Desc, Ui};

fn apply(channel: Channel, stream: &[ravum_lang_ir::UiEvent]) -> Ui {
    let mut ui = Ui::new(Desc::text(0, "seed"), (1280.0, 720.0)).unwrap();
    match channel {
        Channel::Patch => {
            let root = ui_core::events::EventToDesc::from_events(stream.iter().cloned()).unwrap();
            ui.patch(ui.generation(), root).unwrap();
        }
        Channel::Validated => {
            let root = ui.validate_view_from_events(stream).unwrap();
            ui.patch_validated(ui.generation(), root).unwrap();
        }
    }
    ui
}

#[test]
fn both_channels_accept_the_same_stream_and_build_the_same_tree() {
    let stream = events(NODES, 7);
    // Negative control: a truncated stream is refused by the adapter, so the
    // baseline cannot silently measure an error path.
    assert!(
        ui_core::events::EventToDesc::from_events(stream[..stream.len() - 1].to_vec()).is_err()
    );

    let patched = apply(Channel::Patch, &stream);
    let validated = apply(Channel::Validated, &stream);
    assert_eq!(patched.generation(), validated.generation());
    assert_eq!(patched.rect(&[1, 1000]), validated.rect(&[1, 1000]),);
    assert_eq!(
        patched.find(&[1, 1000]).unwrap().text,
        validated.find(&[1, 1000]).unwrap().text
    );
    assert_eq!(
        patched.find(&[1, 1_000 + NODES - 1]).unwrap().key,
        1_000 + NODES - 1
    );
}

#[test]
fn a_stateful_measure_is_hidden_by_the_validated_channel() {
    // The display channel reads cached, validated sizes: a closure that turns
    // non-finite after the first answer cannot make the installed tree drift
    // from the validated one.
    let stream = events(NODES, 3);
    let calls = std::rc::Rc::new(std::cell::Cell::new(0u32));
    let counted = std::rc::Rc::clone(&calls);
    let mut ui = Ui::new(Desc::text(0, "seed"), (1280.0, 720.0)).unwrap();
    assert!(ui.set_measure(std::rc::Rc::new(move |text: &str| {
        counted.set(counted.get() + 1);
        (text.chars().count() as f32 * 8.0, 16.0)
    })));
    let root = ui.validate_view_from_events(&stream).unwrap();
    let measured = calls.get();
    ui.patch_validated(ui.generation(), root).unwrap();
    assert_eq!(calls.get(), measured, "the install never measures");
    assert_eq!(geometry_findings(&ui), 0);
}

#[test]
fn quantiles_are_order_independent_and_empty_series_are_zero() {
    let a = summarize(vec![5, 1, 3, 2, 4]);
    let b = summarize(vec![4, 2, 5, 1, 3]);
    assert_eq!(a, b);
    assert_eq!(a.min, 1);
    assert_eq!(a.max, 5);
    assert_eq!(a.p50, 3);
    assert_eq!(a.samples, 5);
    assert_eq!(a.mean(), 3);
    assert_eq!(summarize(Vec::new()), Default::default());
    assert_eq!(summarize(Vec::new()).mean(), 0);
}

#[test]
fn a_threshold_accepts_only_what_it_says_it_accepts() {
    use ui_baseline::{check_threshold, Summary};
    let s = |p95: u64| Summary {
        samples: 10,
        p95,
        ..Summary::default()
    };
    assert_eq!(check_threshold(&s(249_999), 250_000), Ok(1));
    assert_eq!(check_threshold(&s(250_000), 250_000), Ok(0));
    assert_eq!(check_threshold(&s(250_001), 250_000), Err(250_001));
    // An empty run proves nothing: it is a refusal, never a pass.
    assert_eq!(check_threshold(&Summary::default(), 250_000), Err(0));
}

#[test]
fn the_p95_the_threshold_uses_is_the_measured_one() {
    // Sorted samples 1..=100 µs: p95 must be 95 µs, not the mean or the max.
    let nanos: Vec<u64> = (1..=100).map(|i| i * 1_000).collect();
    let summary = ui_baseline::summarize(nanos);
    assert_eq!(summary.p95, 95_000);
    assert!(ui_baseline::check_threshold(&summary, ui_baseline::P95_VALIDATED_NS).is_ok());
}

#[test]
fn d4_only_a_machine_at_rest_before_and_after_gives_a_verdict() {
    use ui_baseline::{classify_load, exit_code, MachineState, REST_LOAD_PER_CPU};
    let rest = classify_load(1.0, 16);
    let busy = classify_load(9.0, 16);
    assert!(matches!(rest, MachineState::AtRest { .. }));
    assert!(matches!(busy, MachineState::Busy { .. }));
    // Boundary: exactly the limit is at rest, just above is busy.
    let limit = REST_LOAD_PER_CPU * 16.0;
    assert!(matches!(
        classify_load(limit, 16),
        MachineState::AtRest { .. }
    ));
    assert!(matches!(
        classify_load(limit + 1e-9, 16),
        MachineState::Busy { .. }
    ));
    // Reference runs keep the threshold verdict unchanged.
    assert_eq!(exit_code(rest, rest, false), 0);
    assert_eq!(exit_code(rest, rest, true), 1);
    // Load before OR after: informative, whatever the thresholds say.
    for (b, a) in [(busy, rest), (rest, busy), (busy, busy)] {
        assert_eq!(exit_code(b, a, false), 2);
        assert_eq!(exit_code(b, a, true), 2);
    }
    // Unknown is never "at rest" (fail-closed).
    let unknown = MachineState::Unknown;
    assert_eq!(exit_code(unknown, rest, false), 2);
    assert_eq!(exit_code(rest, unknown, true), 2);
}

#[test]
fn d4_an_unreadable_load_is_unknown_never_at_rest() {
    use ui_baseline::{classify_load, parse_loadavg, MachineState};
    assert_eq!(parse_loadavg("0.52 0.40 0.31 1/812 4242\n"), Some(0.52));
    for bad in ["", "   ", "abc 1 2", "-"] {
        assert_eq!(parse_loadavg(bad), None, "{bad:?}");
    }
    assert_eq!(classify_load(f64::NAN, 16), MachineState::Unknown);
    assert_eq!(classify_load(f64::INFINITY, 16), MachineState::Unknown);
    assert_eq!(classify_load(-1.0, 16), MachineState::Unknown);
    assert_eq!(classify_load(0.0, 0), MachineState::Unknown);
}
