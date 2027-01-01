# IR : `extern "C"` déclaré et jamais appelé (lot 1, RFC-IR-NATIVE-HOST)

Date : 2026-12-22. Base : `a795936` plus la mesure de parité de la branche.
Linux, une seule machine, chargée par d'autres travaux.

## Changement

`crates/ravum-lang-ir/src/lower.rs` seulement ; aucun `unsafe`, aucune
instruction IR ajoutée, `IR_VERSION` inchangée.

- Un bloc `extern` est ignoré ; son nom de bibliothèque n'est ni chargé ni
  résolu par l'IR.
- `CHandle` est un mot `usize` ; `ffi::null` vaut 0, `ffi::is_null` compare à 0.
- Un appel à une fonction `extern` est refusé en nommant le symbole. Un bloc
  `unsafe` reste refusé.
- Portée du refus, inchangée : `lower_for` (boucle `watch`) remplace une
  fonction hors d'atteinte de l'entrée par un arrêt portant la raison et refuse
  le module si elle est atteinte ; `lower` (strict) refuse tout le module.

## Preuves (`TESTED`)

- `cargo test -p ravum-lang-jit --test extern_declared` : 4/4 (interpréteur et
  JIT d'accord ; refus atteint ; appel hors d'atteinte ; `State` avec
  `CHandle` refusé).
- `watch_jit_accepts_extern_declarations_and_refuses_a_new_extern_call` :
  l'édition qui ajoute un appel est refusée ; une déclaration modifiée mais
  jamais appelée est adoptée.
- `cargo test -p ravum-lang-cli --test three_engine_parity parity -- --exact
  --ignored --nocapture` : **167/167**, 3 refusés (`extern-in-dependency`,
  `ffi-abs`, `ffi-width-boundary`), chacun par le nom du symbole.

## Limites

- La publication `rustc` lie les bibliothèques de `[native]` ; l'IR ne le fait
  pas. Une erreur d'édition de liens n'apparaît donc qu'à la publication.
- Autres OS non mesurés ; les lots 2 à 4 ne sont pas faits.
