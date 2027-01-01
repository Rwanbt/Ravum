# ADR-010 — Frontend et IR sémantique multi-niveaux

- **Statut** : `ACCEPTED` — ratifié par le responsable le 2026-12-06 ([décision D3](../archive/decision/DECISIONS-2026-12-06.md)).
- **Date de proposition** : 2026-10-23.
- **Décideur** : le responsable du projet.
- **Dépendances** : ADR-002, ADR-003, ADR-004.
- **Impact** : architecture du compilateur, profil cible, sécurité et/ou expérience développeur selon le domaine.

## Contexte et problème

Syntaxe incomplète, ownership, preuves et backends ne doivent pas être forcés dans une IR monolithique.

## Décision proposée

CST lossless → HIR typée → MIR ownership/effets → IR de vérification et IR de génération liées par contrats de raffinement.

## Alternatives à comparer / écarter

AST unique mutable ; LLVM IR pour toutes les étapes ; compilateur par regexp/macros.

## Conséquences et compromis

+ Meilleure séparation sémantique/optimisation. - Complexité de mapping diagnostic et vérification de traduction.

## Preuves à produire avant acceptation

Tests de préservation de sémantique, round-trip parsing, source maps précis et differential testing avant/après lowering.

**Critère d'acceptation** : expérience reproductible, SHA + plateforme + toolchain + résultats + limites documentées, sans fail critique inexpliquée. Mettre à jour l'ADR avec chiffres mesurés avant le passage à `ACCEPTED`.

## Preuves mesurées (avant ratification)

Mesures locales, liées au commit et à la machine cités ; elles ne valent pas
au-delà. Commit `2ea7ab9` (`dev`), Linux 7.0.0 x86_64, `rustc 1.95.0`,
Cranelift 0.116.1, IR `ravum-ir-1.19`.

| Preuve exigée | Ce qui existe | Résultat |
|---|---|---|
| Préservation de sémantique / differential testing avant-après lowering | oracle trois moteurs (voie `rustc`, interpréteur IR, JIT) sur tout programme abaissé : `cargo test -p ravum-lang-jit --test ir_corpus_oracle` | vert ; **127/162** programmes `run-pass` abaissés (`ir_refusal_census`), les 35 autres **refusés nominativement**, jamais approximés |
| Refus fail-closed | `cargo test -p ravum-lang-ir --test oracle` (constructions non couvertes → `Unsupported`, JSON d'IR versionné et sans perte) | 7/7 |
| Round-trip parsing | formateur idempotent et préservant le sens sur le corpus et les exemples : `cargo test -p ravum-lang-syntax --lib fmt` | 21/21 |
| Source maps précis | diagnostics à empans (LSP) ; `Term::TrapLocated` (IR 1.17) : `panic: assertion failed: <fichier>:<ligne>:<colonne>` identique sur les trois moteurs | vert (PR #274) |
| Conformance globale | `ravum-conformance run` | `total=852 pass=850 fail=0 skip=2 not_run=0` |

**Écarts entre la décision proposée et l'implémentation, acceptés en connaissance de cause :**

- il n'existe pas de « MIR » matérialisé séparé : propriété et effets sont des
  *faits* calculés sur la HIR typée (`ravum-lang-sema`), consommés par la
  génération et par l'abaissement IR ;
- « IR de vérification » et « IR de génération » : l'IR `ravum-lang-ir` sert de
  référence exécutable (interpréteur) et de source du JIT ; la voie de
  publication génère du Rust depuis la HIR. Leur lien est **testé**
  (différentiel), pas **prouvé** (aucun contrat de raffinement formel) ;
- le round-trip de syntaxe est établi par l'idempotence du formateur, pas par
  une CST sans perte octet pour octet.

Aucun `PROVED` n'est revendiqué ; la ratification ne fait passer aucun gate à
`PASS` (T14 reste `PARTIAL`).

## Échec, repli et conditions de réouverture

La duplication des IR nuit fortement aux builds et au contrôle des preuves.

Si la preuve échoue : statut maintenu `PROPOSED` ou `REJECTED`, preuve jointe, alternative expérimentée ; **ne pas dégrader les contrats exigés** pour faire passer l'essai.

## Questions ouvertes

- Quelles hypothèses sont confiées à des outils ou runtimes tiers ?
- Quels cas limites doivent produire `UNSUPPORTED`/`UNKNOWN` plutôt qu'un succès ?
- Quelles mesures sur plateforme de référence pourraient réfuter ce choix ?
- Quels compromis de maintenance et d'ergonomie devront être revus à T1/T2 ?

## Historique

- 2026-10-23 — Proposition initiale à discuter.
- 2026-12-06 — Preuves mesurées ajoutées ; ratifié par le responsable (`ACCEPTED`).
