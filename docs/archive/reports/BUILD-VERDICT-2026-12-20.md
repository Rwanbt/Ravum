# Verdict de build — rapport 2026-12-20

**Objectif.** Faire émettre par `ravum-lang build` un fichier
`<artefact>.verdict.json` (base de confiance), inspiré de `NAME.verdict.axioms`
de Rattle. **Aucun gate n'est déclaré PASS ; aucune propriété n'est PROVED.**

**Périmètre.** `crates/ravum-lang-cli` uniquement (nouveau module
`src/verdict.rs`, publication dans `pipeline.rs`, ligne `verdict:` dans
`build`). Aucun changement du compilateur sémantique ni du Rust généré.
Invariants/ADR touchés : P0-B (publication atomique, identité déterministe),
ADR-040 (contrats `runtime-checked`, jamais `PROVED`), effets `ffi`/`unsafe`.

**Source.** Base `origin/dev` @ `609cdc4` ; branche `feat/build-verdict`.

## Format (schema_version 1)

Voir `docs/guide/BUILD-VERDICT.md`. Statut global :
`unproved-runtime-checked` ou `unproved-with-assumptions` ; `proved: false`.

## Tests

`crates/ravum-lang-cli/tests/build_verdict.rs` (5 tests, binaire réel) :
* négatif : sans `extern` → `extern_functions` et `unsafe_sites` vides ;
* positif : `extern "C" { fn abs }` → hypothèse `unverified` (ligne 3) et site `unsafe` (ligne 7) ;
* contrats `requires`/`ensures` → `runtime-checked` ;
* déterminisme octet pour octet : deux builds, et deux répertoires différents ;
* build en échec → verdict précédent intact, aucun fichier `.tmp-` restant.

`tests/build_isolation.rs` : la liste exacte des fichiers publiés inclut
désormais `<artefact>.verdict.json` (contrat étendu ; la vérification
« aucun fichier temporaire » est conservée).

## Commandes et résultats (machine locale)

```
CARGO_TARGET_DIR=<wt>/target
cargo fmt --all -- --check                                        # OK
cargo clippy -p ravum-lang-cli --all-targets --jobs 2 -- -D warnings  # OK
cargo test -p ravum-lang-cli --no-fail-fast --jobs 2 -- --test-threads=2
  # 251 passed, 0 failed, 3 ignored (préexistants)
cargo run -p ravum-conformance -- run --verify-build
  # total=854 pass=852 fail=0 skip=2 not_run=0 ; build_verified: true
```

Machine : AMD Ryzen 7 2700 (16 threads), 30 Go RAM (partagée avec d'autres
agents), Linux 7.0.0-44-generic, rustc 1.95.0 (59807616e 2026-04-14).
Ces mesures ne valent que pour ce SHA, cette machine et ces commandes.

## Limites

* Sites `unsafe` relevés lexicalement dans les `.rv` chargés ; Rust généré et
  bibliothèques natives non inspectés.
* Les `extern` sont des hypothèses non vérifiées ; aucune vérification de
  signature côté C.
* Le verdict est aussi écrit par `run`/`test`/`watch` (même pipeline).
* Le verdict n'alimente aucun gate automatiquement ; T4/T11/T12 restent des
  décisions humaines. Pas de `statut par gate` dans le fichier (volontaire :
  le registre `CORE-1.0-GATE-MATRIX.md` fait foi).
* `SKIP` = 2 en conformance (dont `security/reserved-windows-name`), jamais PASS.
