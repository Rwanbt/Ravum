//! UI-D9 : mesure de référence de l'étage « événements → vue affichable ».
//!
//! Ce banc ne revendique ni un chiffre de performance produit, ni un seuil :
//! il établit la **baseline** (machine, SHA, commande cités) à partir de
//! laquelle les seuils de `docs/archive/ui/PLAN.md` §7 se fixent, et il compare deux
//! chemins pour le **même** flux `std::ui` :
//!
//! - `ui_core::Ui::patch` : l'ancien chemin, qui revalide la forme, remesure
//!   chaque texte et rappelle la disposition ;
//! - `Ui::validate_view` + `Ui::patch_validated` : le chemin d'affichage, qui
//!   mesure chaque texte une seule fois, hors du chemin, puis installe.
//!
//! Le flux est synthétique et déterministe (largeur fixe, texte court) : la
//! mesure porte sur le coût de l'étage, pas sur la qualité du texte.

pub use ravum_lang_ir::UiEvent;

/// Nombre de nœuds d'une vue de la baseline (nœuds feuilles, texte compris).
pub const NODES: u64 = 120;

/// Quelle vue la mesure installe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// Vue v1 : aucune propriété d'apparence.
    Plain,
    /// Vue v2 : fond, couleur de texte, bordure, arrondi, opacité (registre
    /// v2 décidé en UI-D26, peint depuis #265).
    Dressed,
}

/// Où la mesure commence : les événements sont déjà produits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// `Ui::patch` sur un `Desc` construit par l'adaptateur transactionnel.
    Patch,
    /// `Ui::validate_view_from_events` puis `Ui::patch_validated`.
    Validated,
}

/// Flux `ui-events-v1` d'une vue à `nodes` feuilles sous une racine `Row`.
///
/// Chaque feuille porte un texte court et un style ; la racine porte la
/// direction, les longueurs et le rembourrage. Aucun identifiant ne réutilise
/// une clé encore ouverte, et l'empilement est équilibré.
pub fn events(nodes: u64, tag: u64) -> Vec<UiEvent> {
    events_with(nodes, tag, Profile::Plain)
}

/// Même flux, habillé selon `profile`. Chaque feuille v2 reçoit un fond, une
/// couleur de texte, une bordure et un arrondi : cinq événements de plus, ce
/// qui mesure le coût du registre v2 dans l'étage d'affichage.
pub fn events_with(nodes: u64, tag: u64, profile: Profile) -> Vec<UiEvent> {
    let mut out = Vec::with_capacity((nodes as usize) * 7 + 6);
    out.push(UiEvent::Begin { key: 1 });
    out.push(UiEvent::Dir { key: 1, dir: 1 });
    out.push(UiEvent::Len {
        key: 1,
        prop: 0,
        kind: 2,
        value_bits: 1.0f32.to_bits(),
    });
    out.push(UiEvent::Len {
        key: 1,
        prop: 1,
        kind: 2,
        value_bits: 1.0f32.to_bits(),
    });
    out.push(UiEvent::Style {
        key: 1,
        prop: 0,
        value_bits: 8.0f32.to_bits(),
    });
    for index in 0..nodes {
        let key = 1_000 + index;
        out.push(UiEvent::Begin { key });
        out.push(UiEvent::Len {
            key,
            prop: 0,
            kind: 1,
            value_bits: 64.0f32.to_bits(),
        });
        out.push(UiEvent::Len {
            key,
            prop: 1,
            kind: 1,
            value_bits: 32.0f32.to_bits(),
        });
        out.push(UiEvent::Style {
            key,
            prop: 0,
            value_bits: 4.0f32.to_bits(),
        });
        if profile == Profile::Dressed {
            out.push(UiEvent::StyleU32 {
                key,
                prop: 7,
                value: 0x1a1b_26ff,
            });
            out.push(UiEvent::StyleU32 {
                key,
                prop: 8,
                value: 0xd0d0_dcff,
            });
            out.push(UiEvent::StyleU32 {
                key,
                prop: 6,
                value: 0x3a3a_4aff,
            });
            out.push(UiEvent::Style {
                key,
                prop: 9,
                value_bits: 1.0f32.to_bits(),
            });
            out.push(UiEvent::Style {
                key,
                prop: 10,
                value_bits: 4.0f32.to_bits(),
            });
        }
        out.push(UiEvent::Text {
            key,
            text: format!("{index}-{tag}"),
        });
        out.push(UiEvent::End { key });
    }
    out.push(UiEvent::End { key: 1 });
    out
}

/// Enregistre les durées (nanosecondes) d'une exécution et les résume.
pub fn summarize(mut nanos: Vec<u64>) -> Summary {
    if nanos.is_empty() {
        return Summary::default();
    }
    nanos.sort_unstable();
    let pick = |q: f64| {
        let index = ((nanos.len() - 1) as f64 * q).round() as usize;
        nanos[index]
    };
    Summary {
        samples: nanos.len(),
        min: nanos[0],
        p50: pick(0.50),
        p95: pick(0.95),
        p99: pick(0.99),
        max: nanos[nanos.len() - 1],
        sum: nanos.iter().sum(),
    }
}

/// Quantiles d'une série de durées, en nanosecondes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    pub samples: usize,
    pub min: u64,
    pub p50: u64,
    pub p95: u64,
    pub p99: u64,
    pub max: u64,
    pub sum: u64,
}

impl Summary {
    /// Durée moyenne par échantillon, en nanosecondes.
    pub fn mean(&self) -> u64 {
        if self.samples == 0 {
            0
        } else {
            self.sum / self.samples as u64
        }
    }
}

/// Source Ravum d'une vue à `nodes` feuilles, au registre v2 : le JIT produit
/// lui-même les événements, comme une vraie vue d'application.
pub fn view_source(nodes: u64) -> String {
    let mut s = String::from("use std::ui;\n\nfn main() -> () effects(ui, alloc) {\n    let root = ui::node(1);\n    ui::emit_begin(root);\n    ui::emit_dir(root, 1);\n    ui::emit_len(root, 0, 2, 1.0);\n    ui::emit_len(root, 1, 1, 620.0);\n");
    for i in 0..nodes {
        let key = 10 + i;
        s.push_str(&format!(
            "    let n{i} = ui::node({key});\n    ui::emit_begin(n{i});\n    ui::emit_len(n{i}, 0, 2, 1.0);\n    ui::emit_len(n{i}, 1, 1, 4.0);\n    ui::emit_style(n{i}, 0, 2.0);\n    ui::emit_style_u32(n{i}, 7, 4294967295);\n    ui::emit_text(n{i}, \"l{i}\");\n    ui::emit_end(n{i});\n"
        ));
    }
    s.push_str("    ui::emit_end(root);\n}\n");
    s
}

/// Coût de la **production** des événements par le moteur de développement,
/// et de leur consommation par l'adaptateur (`EventToDesc`), pour la même vue.
///
/// Deux séries distinctes : `production` = JIT + runtime partagé ; `consume` =
/// la validation et la construction de l'arbre à partir des événements. Un
/// échec de compilation ou d'adaptation rend `Err` : mieux vaut refuser la
/// mesure que publier un chiffre faux.
pub fn time_jit(nodes: u64, runs: usize) -> Result<(Summary, Summary), String> {
    let src = view_source(nodes);
    let ir = ravum_lang_ir::compile_source(&src).map_err(|e| format!("lower: {e:?}"))?;
    let compiled = ravum_lang_jit::compile(&ir).map_err(|e| format!("jit: {e:?}"))?;
    let mut production = Vec::with_capacity(runs);
    let mut consume = Vec::with_capacity(runs);
    for _ in 0..runs {
        let t = std::time::Instant::now();
        let (outcome, out) = compiled.run_with_output("main", 1_000_000_000);
        production.push(t.elapsed().as_nanos() as u64);
        // `RunOutcome` n'est pas public : on vérifie le résultat par son
        // rendu textuel, qui distingue un arrêt d'une exécution normale.
        let rendered = format!("{outcome:?}");
        if rendered.contains("Panic") || rendered.contains("Fault") {
            return Err(format!("the view did not run: {rendered}"));
        }
        let t = std::time::Instant::now();
        let events = out.ui.events().to_vec();
        let desc = ui_core::events::EventToDesc::from_events(events)
            .map_err(|e| format!("adapt: {e:?}"))?;
        consume.push(t.elapsed().as_nanos() as u64);
        // La vue mesurée doit être celle qu'on croit : une racine et `nodes`
        // feuilles. Un arbre vide invaliderait le chiffre.
        if desc.children.len() as u64 != nodes {
            return Err(format!("{} leaves, expected {nodes}", desc.children.len()));
        }
    }
    Ok((summarize(production), summarize(consume)))
}

/// Seuils UI-D9 décidés par le responsable le 2026-11-30 : `p95` d'une vue de
/// **120 nœuds** sur la machine de référence, dans les deux canaux
/// d'affichage. Ce sont des bornes de **non-régression sur cette machine**,
/// pas une garantie de production ni une qualification temps réel.
/// Validation + correctif d'une vue de 120 nœuds, canal « validated » (p95).
pub const P95_VALIDATED_NS: u64 = 250_000;
/// Même vue, canal « patch » (p95) : plus large, il revalide puis corrige.
pub const P95_PATCH_NS: u64 = 400_000;

/// Verdict d'un seuil : les échantillons dépassent-ils la borne ?
///
/// Rend `Ok` avec la marge restante, ou `Err` avec le `p95` observé. Aucune
/// tolérance cachée : c'est le `p95` mesuré qui décide.
pub fn check_threshold(summary: &Summary, limit_ns: u64) -> Result<u64, u64> {
    if summary.samples == 0 {
        // Un échantillon vide ne prouve rien : on refuse plutôt que de passer.
        return Err(0);
    }
    if summary.p95 <= limit_ns {
        Ok(limit_ns - summary.p95)
    } else {
        Err(summary.p95)
    }
}

/// Hors du bruit de mesure : deux exécutions du même chemin sur la même
/// machine, dans le même processus. Sert au test de stabilité de la baseline,
/// jamais de preuve de performance produit.
pub fn same_machine_note() -> &'static str {
    "baseline locale ; ni seuil ni garantie de production"
}

/// Décision D4 du responsable (2026-12-06) : les seuils UI-D9 se vérifient
/// sur une **machine au repos** ; une mesure sous charge est publiée à titre
/// informatif, jamais comptée comme réussite ou échec. Critère d'application
/// (confirmé par le responsable le 2026-12-08, D8) : charge moyenne sur
/// 1 minute ≤ `REST_LOAD_PER_CPU` × nombre de CPU logiques, avant **et**
/// après la mesure.
pub const REST_LOAD_PER_CPU: f64 = 0.25;

/// État de la machine au moment d'une mesure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MachineState {
    AtRest {
        load1: f64,
        cpus: usize,
    },
    Busy {
        load1: f64,
        cpus: usize,
    },
    /// Charge illisible (plateforme sans `/proc/loadavg`, texte invalide) :
    /// jamais traité comme « au repos » (fail-closed).
    Unknown,
}

/// Classe une charge ; une charge non finie, négative ou 0 CPU est inconnue.
pub fn classify_load(load1: f64, cpus: usize) -> MachineState {
    if !load1.is_finite() || load1 < 0.0 || cpus == 0 {
        return MachineState::Unknown;
    }
    if load1 <= REST_LOAD_PER_CPU * cpus as f64 {
        MachineState::AtRest { load1, cpus }
    } else {
        MachineState::Busy { load1, cpus }
    }
}

/// Premier champ de `/proc/loadavg` (charge sur 1 minute).
pub fn parse_loadavg(text: &str) -> Option<f64> {
    text.split_whitespace().next()?.parse().ok()
}

/// État courant de cette machine.
pub fn machine_state() -> MachineState {
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    match std::fs::read_to_string("/proc/loadavg")
        .ok()
        .as_deref()
        .and_then(parse_loadavg)
    {
        Some(load1) => classify_load(load1, cpus),
        None => MachineState::Unknown,
    }
}

/// Code de sortie du banc : `0` mesure de référence dans les seuils, `1`
/// mesure de référence hors seuil, `2` mesure **informative** (machine non au
/// repos avant ou après, ou état inconnu) — ni réussite ni échec, quel que
/// soit le résultat des seuils.
pub fn exit_code(before: MachineState, after: MachineState, exceeded: bool) -> i32 {
    let reference = matches!(before, MachineState::AtRest { .. })
        && matches!(after, MachineState::AtRest { .. });
    match (reference, exceeded) {
        (false, _) => 2,
        (true, true) => 1,
        (true, false) => 0,
    }
}
