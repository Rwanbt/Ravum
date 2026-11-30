//! Prototype same-process : une source Ravum `view`/`update` tourne dans le
//! JIT Cranelift de la fenêtre, sans `rustc`, linker ou processus enfant.
//!
//! L'état vit dans `RtRunner` ; `ui-core` garde focus et défilement. Une vue
//! refusée laisse l'arbre actif et l'état hôte intacts.

use ravum_lang_ir::{compile_source, interp::RunOutcome, Module};
use ravum_lang_jit::hot::{HotEngine, RtRunner};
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
    ui::emit_style(root, 10, 10.0);
    ui::emit_style(root, 9, 1.0);
    ui::emit_style_u32(root, 6, 4286578688);
    ui::emit_style_u32(root, 7, 4279308561);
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
    active_ir: Module,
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
            active_ir: ir.clone(),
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
        let before = self.runner.state_words().to_vec();
        self.engine.collect();
        let report = self
            .engine
            .update(&ir)
            .map_err(|e| JitError::Update(e.to_string()))?;
        if report.migration_pending {
            if !self.runner.poll_event().snapshot {
                self.restore_session(&before)?;
                return Err(JitError::Update(
                    "la migration n'a pas pu capturer l'état au safepoint".into(),
                ));
            }
            if let Err(error) = self.engine.collect_migration() {
                self.restore_session(&before)?;
                return Err(JitError::Update(error.to_string()));
            }
        }
        if !self.runner.poll() {
            self.restore_session(&before)?;
            return Err(JitError::Update(
                "la version n'a pas pu être adoptée au safepoint".into(),
            ));
        }
        if let Err(error) = self.render(0, 0, 0.0) {
            self.restore_session(&before)?;
            return Err(error);
        }
        self.source = source.to_string();
        self.active_ir = ir;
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
        let before = self.runner.state_words().to_vec();
        let messages = self.engine.messages().to_vec();
        let (outcome, output) = self.runner.run_host_with_output(op, key, value, &messages);
        match outcome {
            RunOutcome::Value(_) => {}
            other => return Err(JitError::Run(other.render())),
        }
        // The display channel never measures: the view is validated (shape and
        // every text size) here, then installed with the cached sizes.
        self.ui.reset_pending_measures();
        let result = self
            .ui
            .validate_view_from_events(output.ui.events())
            .map_err(JitError::View)
            .and_then(|root| {
                self.ui
                    .patch_validated(self.ui.generation(), root)
                    .map(|_| ())
                    .map_err(|e| JitError::View(format!("{e:?}")))
            });
        let _ = self.ui.take_pending_measures();
        if result.is_err() {
            self.runner.restore_state_words(&before);
        }
        result
    }

    /// Rebuild the last accepted session after a candidate failed at runtime.
    /// This is editor-side work, never an audio/render callback.
    fn restore_session(&mut self, state: &[u64]) -> Result<(), JitError> {
        let (engine, mut runner) = HotEngine::start(&self.active_ir, "run")
            .map_err(|e| JitError::Update(format!("restauration: {e}")))?;
        runner.restore_state_words(state);
        let old_runner = std::mem::replace(&mut self.runner, runner);
        let old_engine = std::mem::replace(&mut self.engine, engine);
        drop(old_runner);
        drop(old_engine);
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

    fn duplicate_sibling_source() -> String {
        DEMO_SOURCE.replace(
            "    label(4, String::from(\"+\"), 48.0);",
            "    label(4, String::from(\"+\"), 48.0);\n    let duplicate: NodeId = ui::node(4);\n    ui::emit_begin(duplicate);\n    ui::emit_end(duplicate);",
        )
    }

    #[test]
    fn a_balanced_but_invalid_view_rolls_back_state_and_active_code() {
        let mut shell = JitShell::new((640.0, 480.0), DEMO_SOURCE).unwrap();
        shell.click(&[1, 4]).unwrap();
        let before = shell.ui.find(&[1, 3]).unwrap().text.clone();
        let generation = shell.runner.generation();

        assert!(shell.reload_source(&duplicate_sibling_source()).is_err());
        assert_eq!(shell.source(), DEMO_SOURCE);
        assert_eq!(shell.runner.state_words()[0] as i64, 1);
        assert_eq!(
            shell.ui.find(&[1, 3]).unwrap().text.as_ref(),
            before.as_ref()
        );
        assert!(shell.runner.generation() < generation + 2);

        shell.click(&[1, 4]).unwrap();
        assert_eq!(shell.runner.state_words()[0] as i64, 2);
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
