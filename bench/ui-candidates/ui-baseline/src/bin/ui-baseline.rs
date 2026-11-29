//! UI-D9, baseline locale : `cargo run --release -p ui-baseline`.
//!
//! Sortie : un tableau `chemin / nœuds / p50 / p95 / p99` en microsecondes,
//! sur la machine courante. Aucun seuil n'est vérifié ici : les seuils
//! (`docs/ui/PLAN.md` §7) se fixent à partir de ces chiffres, puis vivent dans
//! un test dédié qui, lui, échoue s'ils régressent.

use std::time::Instant;
use ui_baseline::{events, summarize, Channel};
use ui_core::{Desc, Ui};

const RUNS: usize = 400;
const WARMUP: usize = 40;
const VIEWPORT: (f32, f32) = (1280.0, 720.0);

fn time_channel(channel: Channel, nodes: u64) -> Vec<u64> {
    let mut ui = Ui::new(Desc::text(0, "Ravum"), VIEWPORT).unwrap();
    let mut samples = Vec::with_capacity(RUNS);
    for run in 0..(WARMUP + RUNS) {
        let stream = events(nodes, run as u64);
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
    println!("{}", ui_baseline::same_machine_note());
    println!(
        "{:<10} {:>8} {:>12} {:>12} {:>12}",
        "chemin", "nœuds", "p50 (µs)", "p95 (µs)", "p99 (µs)"
    );
    for channel in [Channel::Patch, Channel::Validated] {
        let summary = summarize(time_channel(channel, ui_baseline::NODES));
        let name = match channel {
            Channel::Patch => "patch",
            Channel::Validated => "validée",
        };
        println!(
            "{:<10} {:>8} {:>12.1} {:>12.1} {:>12.1}",
            name,
            ui_baseline::NODES,
            summary.p50 as f64 / 1000.0,
            summary.p95 as f64 / 1000.0,
            summary.p99 as f64 / 1000.0
        );
    }
}
