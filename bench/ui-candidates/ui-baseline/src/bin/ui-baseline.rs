//! UI-D9, baseline locale : `cargo run --release -p ui-baseline`.
//!
//! Sortie : un tableau `chemin / nœuds / p50 / p95 / p99` en microsecondes,
//! sur la machine courante. Aucun seuil n'est vérifié ici : les seuils
//! (`docs/archive/ui/PLAN.md` §7) se fixent à partir de ces chiffres, puis vivent dans
//! un test dédié qui, lui, échoue s'ils régressent.

use std::time::Instant;
use ui_baseline::{events_with, summarize, Channel, Profile};
use ui_core::{Desc, Ui};

const RUNS: usize = 400;
const WARMUP: usize = 40;
const VIEWPORT: (f32, f32) = (1280.0, 720.0);

fn time_channel(channel: Channel, profile: Profile, nodes: u64) -> Vec<u64> {
    let mut ui = Ui::new(Desc::text(0, "Ravum"), VIEWPORT).unwrap();
    let mut samples = Vec::with_capacity(RUNS);
    for run in 0..(WARMUP + RUNS) {
        let stream = events_with(nodes, run as u64, profile);
        let start = Instant::now();
        let outcome = match channel {
            Channel::Patch => {
                let root = ui_core::events::EventToDesc::from_events(stream.iter().cloned())
                    .expect("flux valide");
                ui.patch(ui.generation(), root)
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}"))
            }
            Channel::Validated => ui.validate_view_from_events(&stream).and_then(|root| {
                ui.patch_validated(ui.generation(), root)
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}"))
            }),
        };
        let elapsed = start.elapsed().as_nanos() as u64;
        outcome.expect("vue acceptée");
        if run >= WARMUP {
            samples.push(elapsed);
        }
    }
    samples
}

fn main() {
    println!(
        "ui-baseline (UI-D9) — vues synthétiques, {} nœuds, {} échantillons après {} de chauffe",
        ui_baseline::NODES,
        RUNS,
        WARMUP
    );
    // Second volet UI-D9 : ce que coûte au moteur de développement de
    // **produire** les événements, puis de les consommer. Mesuré ici, sans
    // seuil : le chiffre se fixe avec le responsable.
    if std::env::args().any(|a| a == "--jit") {
        match ui_baseline::time_jit(ui_baseline::NODES, RUNS.min(100)) {
            Ok((production, consume)) => {
                println!();
                println!(
                    "moteur de développement (JIT), {} nœuds",
                    ui_baseline::NODES
                );
                println!(
                    "{:<14} {:>12} {:>12} {:>12}",
                    "étape", "p50 (µs)", "p95 (µs)", "p99 (µs)"
                );
                println!(
                    "{:<14} {:>12.1} {:>12.1} {:>12.1}",
                    "production",
                    production.p50 as f64 / 1000.0,
                    production.p95 as f64 / 1000.0,
                    production.p99 as f64 / 1000.0
                );
                println!(
                    "{:<14} {:>12.1} {:>12.1} {:>12.1}",
                    "consommation",
                    consume.p50 as f64 / 1000.0,
                    consume.p95 as f64 / 1000.0,
                    consume.p99 as f64 / 1000.0
                );
                println!("               aucun seuil fixé pour ce volet : chiffre à décider");
            }
            Err(e) => {
                eprintln!("mesure JIT impossible : {e}");
                std::process::exit(1);
            }
        }
    }
    let mut exceeded = false;
    // D4 (2026-12-06) : la charge est relevée avant et après la mesure.
    let before = ui_baseline::machine_state();
    println!("{}", ui_baseline::same_machine_note());
    println!(
        "{:<14} {:>8} {:>12} {:>12} {:>12}",
        "chemin", "nœuds", "p50 (µs)", "p95 (µs)", "p99 (µs)"
    );
    for profile in [Profile::Plain, Profile::Dressed] {
        for channel in [Channel::Patch, Channel::Validated] {
            let summary = summarize(time_channel(channel, profile, ui_baseline::NODES));
            let name = match (profile, channel) {
                (Profile::Plain, Channel::Patch) => "v1/patch",
                (Profile::Plain, Channel::Validated) => "v1/validée",
                (Profile::Dressed, Channel::Patch) => "v2/patch",
                (Profile::Dressed, Channel::Validated) => "v2/validée",
            };
            println!(
                "{:<14} {:>8} {:>12.1} {:>12.1} {:>12.1}",
                name,
                ui_baseline::NODES,
                summary.p50 as f64 / 1000.0,
                summary.p95 as f64 / 1000.0,
                summary.p99 as f64 / 1000.0
            );
            // UI-D9 : le seuil est vérifié sur place, avec le chiffre qui
            // décide affiché. Un dépassement rend le code de sortie non nul.
            let limit = match channel {
                Channel::Validated => ui_baseline::P95_VALIDATED_NS,
                Channel::Patch => ui_baseline::P95_PATCH_NS,
            };
            match ui_baseline::check_threshold(&summary, limit) {
                Ok(margin) => println!(
                    "               seuil p95 ≤ {:.1} µs : OK (marge {:.1} µs)",
                    limit as f64 / 1000.0,
                    margin as f64 / 1000.0
                ),
                Err(seen) => {
                    println!(
                        "               seuil p95 ≤ {:.1} µs : DÉPASSÉ ({:.1} µs)",
                        limit as f64 / 1000.0,
                        seen as f64 / 1000.0
                    );
                    exceeded = true;
                }
            }
        }
    }
    let after = ui_baseline::machine_state();
    println!("machine avant : {before:?} ; après : {after:?}");
    match ui_baseline::exit_code(before, after, exceeded) {
        0 => {}
        1 => {
            eprintln!(
                "au moins un seuil UI-D9 est dépassé sur machine au repos ; mesure locale, pas une qualification"
            );
            std::process::exit(1);
        }
        code => {
            eprintln!(
                "machine non au repos (ou état inconnu) : mesure INFORMATIVE (D4), ni réussite ni échec"
            );
            std::process::exit(code);
        }
    }
}
