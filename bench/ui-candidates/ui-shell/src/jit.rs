//! Prototype same-process : une source Ravum `view`/`update` tourne dans le
//! JIT Cranelift de la fenêtre, sans `rustc`, linker ou processus enfant.
//!
//! L'état vit dans `RtRunner` ; `ui-core` garde focus et défilement. Une vue
//! refusée laisse l'arbre actif et l'état hôte intacts.

use ravum_lang_ir::{compile_source, interp::RunOutcome};
use ravum_lang_jit::hot::{HotEngine, RtRunner};
use ui_core::events::EventToDesc;
use ui_core::{Desc, Ui};

/// Source de démonstration : un compteur et deux boutons. `update` et `view`
/// sont des fonctions distinctes : le JIT ne recompile que celle qui change.
pub const DEMO_SOURCE: &str = r#"use std::ui;
struct State { count: i64 }
fn init() -> State effects(alloc) { State { count: 0 } }
fn update(state: &mut State, op: u64, key: u64, value: f32) -> () effects(alloc) {
    drop(value);
    if op == 1 && key == 4 { state.count += 1; }
    if op == 1 && key == 5 { state.count -= 1; }
}
fn label(key: u64, text: String, width: f32) -> () effects(ui, alloc) {
    let node: NodeId = ui::node(key);
    ui::emit_begin(node);
    ui::emit_len(node, 0, 1, width);
    ui::emit_len(node, 1, 1, 32.0);
    ui::emit_style(node, 0, 8.0);
    ui::emit_style(node, 5, 1.0);
    ui::emit_text(node, text.as_str());
    ui::emit_end(node);
}
fn view(state: &State) -> () effects(ui, alloc) {
    let root: NodeId = ui::node(1);
    ui::emit_begin(root);
    ui::emit_dir(root, 0);
    ui::emit_len(root, 0, 2, 1.0);
    ui::emit_len(root, 1, 2, 1.0);
    ui::emit_style(root, 0, 12.0);
    label(4, String::from("+"), 48.0);
    label(5, String::from("-"), 48.0);
    let mut text = String::from("compteur : ");
    text.push_str(&state.count.to_string());
    label(3, text, 240.0);
    ui::emit_end(root);
}
fn run(state: &mut State, op: u64, key: u64, value: f32) -> () effects(ui, alloc) {
    update(state, op, key, value);
    view(&*state);
}
"#;

/// Erreur de compilation, de publication ou d'exécution d'une version.
#[derive(Debug)]
pub enum JitError {
    Source(String),
    Start(String),
    Update(String),
    Run(String),
    View(String),
}

impl std::fmt::Display for JitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Source(e) => write!(f, "source refusée : {e}"),
            Self::Start(e) => write!(f, "démarrage JIT refusé : {e}"),
            Self::Update(e) => write!(f, "version refusée : {e}"),
            Self::Run(e) => write!(f, "exécution JIT : {e}"),
            Self::View(e) => write!(f, "vue refusée : {e}"),
        }
    }
}

/// Une session JIT/UI dans le processus de la fenêtre.
pub struct JitShell {
    engine: HotEngine,
    runner: RtRunner,
    ui: Ui,
    source: String,
    last_report: Option<String>,
}

impl JitShell {
    pub fn new(viewport: (f32, f32), source: &str) -> Result<Self, JitError> {
        let ir = compile_source(source).map_err(|e| JitError::Source(format!("{e:?}")))?;
        let (engine, runner) =
            HotEngine::start(&ir, "run").map_err(|e| JitError::Start(e.to_string()))?;
        let mut shell = Self {
            engine,
            runner,
            ui: Ui::new(Desc::text(0, "Ravum JIT"), viewport)
                .map_err(|e| JitError::View(format!("{e:?}")))?,
            source: source.to_string(),
            last_report: None,
        };
        shell.render(0, 0, 0.0)?;
        Ok(shell)
    }

    pub fn ui(&self) -> &Ui {
        &self.ui
    }

    pub fn ui_mut(&mut self) -> &mut Ui {
        &mut self.ui
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn last_report(&self) -> Option<&str> {
        self.last_report.as_deref()
    }

    /// Remplace la source après compilation et publication réussies. Un refus
    /// conserve la version active, l'état et l'arbre.
    pub fn reload_source(&mut self, source: &str) -> Result<String, JitError> {
        let ir = compile_source(source).map_err(|e| JitError::Source(format!("{e:?}")))?;
        let report = self
            .engine
            .update(&ir)
            .map_err(|e| JitError::Update(e.to_string()))?;
        if !self.runner.poll() {
            return Err(JitError::Update(
                "la version n'a pas pu être adoptée au safepoint".into(),
            ));
        }
        self.source = source.to_string();
        self.render(0, 0, 0.0)?;
        let text = format!(
            "génération {} : {} recompilée(s), {} réutilisée(s), {:?}",
            report.generation,
            report.recompiled.len(),
            report.reused,
            report.compile_time
        );
        self.last_report = Some(text.clone());
        Ok(text)
    }

    /// Traduit un clic `ui-core` en opération Ravum, exécute `run`, puis
    /// remplace l'arbre seulement si la vue complète est valide.
    pub fn click(&mut self, path: &[u64]) -> Result<bool, JitError> {
        let Some(key) = path.iter().rev().find(|key| matches!(**key, 4 | 5)) else {
            return Ok(false);
        };
        self.render(1, *key, 0.0)?;
        Ok(true)
    }

    fn render(&mut self, op: u64, key: u64, value: f32) -> Result<(), JitError> {
        let messages = self.engine.messages().to_vec();
        let (outcome, output) = self.runner.run_host_with_output(op, key, value, &messages);
        match outcome {
            RunOutcome::Value(_) => {}
            other => return Err(JitError::Run(other.render())),
        }
        let root = EventToDesc::from_events(output.ui.events().iter().cloned())
            .map_err(|e| JitError::View(format!("{e:?}")))?;
        let generation = self.ui.generation();
        self.ui
            .patch(generation, root)
            .map_err(|e| JitError::View(format!("{e:?}")))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_process_counter_and_hot_swap() {
        let mut shell = JitShell::new((640.0, 480.0), DEMO_SOURCE).unwrap();
        assert_eq!(shell.runner.state_words()[0] as i64, 0);
        assert!(shell.ui.find(&[1, 3]).is_some());

        shell.click(&[1, 4]).unwrap();
        assert_eq!(shell.runner.state_words()[0] as i64, 1);
        shell.click(&[1, 5]).unwrap();
        assert_eq!(shell.runner.state_words()[0] as i64, 0);

        let changed = DEMO_SOURCE.replace("String::from(\"+\")", "String::from(\"plus\")");
        let report = shell.reload_source(&changed).unwrap();
        assert!(report.contains("1 recompilée(s)"), "{report}");
        assert_eq!(
            shell.ui.find(&[1, 4]).unwrap().text.as_deref(),
            Some("plus")
        );
    }

    #[test]
    fn rejected_source_keeps_the_active_version_and_state() {
        let mut shell = JitShell::new((640.0, 480.0), DEMO_SOURCE).unwrap();
        shell.click(&[1, 4]).unwrap();
        let before = shell.ui.find(&[1, 3]).unwrap().text.clone();
        assert!(shell
            .reload_source("fn run(state: &mut State) -> () {")
            .is_err());
        assert_eq!(shell.runner.state_words()[0] as i64, 1);
        assert_eq!(
            shell.ui.find(&[1, 3]).unwrap().text.as_ref(),
            before.as_ref()
        );
    }
}
