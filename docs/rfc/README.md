# RFC — propositions non ratifiées

Ce répertoire contient les **propositions d'ingénierie** qui ne sont ni des ADR, ni des décisions. Une RFC décrit un problème, des invariants, des alternatives et des critères de falsification ; elle ne vaut pas autorisation d'implémenter.

> **Statuts mis à jour le 2026-11-14** (décisions du responsable, texte
> intégral : [`docs/archive/decision/DECISIONS-2026-11-14.md`](../archive/decision/DECISIONS-2026-11-14.md)) :
> `RFC-RT-TRAPS-1` (S3), `RFC-OWN-FACTS-1` (A1) et `RFC-DEV-TOOLS-1` (A4)
> passent `ACCEPTED` ; `RFC-RV-DSP-BLOCK-1` (A2) et
> `RFC-BACKEND-NATIF-VOIE-C` (A3) passent `DEFERRED` ; `RFC-NODE-ID-1` : le
> modèle d'identité est approuvé (S2) mais la règle de cache §4 reste
> `PENDING_HUMAN_APPROVAL`. `RFC-D2`, `RFC-D7-FFI-EFFECTS` et les RFC `P2-*`
> restent `PROPOSED`.

## Règles

1. **Aucun numéro ADR n'est attribué ici.** Les identifiants `ADR-000…ADR-041` restent réservés aux textes existants (`docs/adr/`). Une RFC ratifiée devra être portée par un ADR distinct, référençant les ADR concernés.
2. **Statut par défaut : `PROPOSED`.** Seul le mainteneur peut passer une RFC à `ACCEPTED`, `REJECTED`, `SUPERSEDED` ou `DEFERRED`. Un agent ne peut jamais clore une RFC.
3. **Aucune mesure inventée.** Une RFC qui cite des chiffres doit déclarer s'il s'agit de cibles de conception ou de résultats mesurés, avec SHA, toolchain et environnement.
4. **Un prototype n'est pas une preuve.** L'existence d'un code expérimental ne ratifie rien.
5. **Nommage** : `RFC-<SUJET-EN-MAJUSCULES>.md` ; pas de numérotation séquentielle tant qu'un registre stable n'est pas décidé.

## Index

| RFC | Sujet | Statut | Date | Prototype | ADR liés |
|---|---|---|---|---|---|
| [RFC-SHARED-WORKSPACE-MULTIAGENT](RFC-SHARED-WORKSPACE-MULTIAGENT.md) | Coordination multi-agents sur un espace partagé : snapshots immuables, overlays, ChangeProposals, niveaux de fusion, écrivain Git unique | `PROPOSED` | 2026-11-08 | COLLAB-1 partiel (`ravum-workspace-coordinator`) | 008, 012, 021, 022, 027, 041 |
| [RFC-BACKEND-NATIF-VOIE-C](RFC-BACKEND-NATIF-VOIE-C.md) | Backend natif (voie C) : options, coût, oracle de parité A/B/C, critère de réouverture | `DEFERRED` (hors 1.0, 2026-11-14) | 2026-11-10 | aucun (voie C absente) | 000, 001 |
| [RFC-PERIMETRE-UNIVERSEL-D6](RFC-PERIMETRE-UNIVERSEL-D6.md) | Périmètre « universel » : réseau bloquant, async déterministe, threads, hot-state | `PROPOSED` | 2026-11-10 | aucun (surface refusée par le langage) | 000, 002, 041 |
| [RFC-D2-REFERENCE-BACKEND-CONTRACT](RFC-D2-REFERENCE-BACKEND-CONTRACT.md) | D2 : contrat `source → frontend → CheckedProgram → émission → binaire`, voie B pour Core 1.0, voie C future, pas d'IR ; métriques mesurées | `PROPOSED` · `PENDING_HUMAN_APPROVAL` | 2026-11-11 | voie B en place (contrat de lowering à pinner) | 001, 010, 017 |
| [RFC-D-COERCE-1-MATRIX](RFC-D-COERCE-1-MATRIX.md) | D-COERCE-1 : coercition `String → &str`, matrice accepté/refusé, texte normatif et migration `examples/stats` | `PROPOSED` · `PENDING_HUMAN_APPROVAL` | 2026-11-11 | aucun prototype ; le texte normatif proposé est TYP-8.5/TYP-13.1 | 002 |
| [RFC-D7-FFI-EFFECTS](RFC-D7-FFI-EFFECTS.md) | D7 : frontière `unsafe`/FFI, inventaire réel, effets, contrats manquants (ABI, ressources, unwinding, callbacks), tests négatifs | `PROPOSED` · frontière scalaire approuvée (S4, 2026-11-14) via `SAFETY.md` | 2026-11-11 | FFI scalaire→scalaire seulement | 005, 009 |
| [RFC-P2-RUNTIME-CAPABILITIES](RFC-P2-RUNTIME-CAPABILITIES.md) | P2-A : runtime modulaire, capacités optionnelles, effets typés, profils ; matrice d'état réelle par capacité | `PROPOSED` | 2026-11-11 | aucun (prélude généré existant) | 005, 023 |
| [RFC-P2-VERTICALS-BLOCKERS](RFC-P2-VERTICALS-BLOCKERS.md) | P2-B/C/D/E : blocages exacts TCP, HTTP, SQLite, verticale full-stack ; preuve de liaison native, tests hermétiques | `PROPOSED` | 2026-11-11 | `examples/file-store` (magasin fichier, PAS SQL) | 023, 025, 026 |
| [RFC-P2-EXPERIMENTAL-SURFACE](RFC-P2-EXPERIMENTAL-SURFACE.md) | P2-GATE : contrat d'isolation d'une surface expérimentale non activée par défaut (15 MUST, fail-closed) | `PROPOSED` — rien n'est activé | 2026-11-11 | aucun | 023, 029 |
| [RFC-P2-CONTINUOUS-COMPILATION](RFC-P2-CONTINUOUS-COMPILATION.md) | P2-F : compilation continue — snapshots, cache valide, invalidation, annulation, rejet des résultats obsolètes, activation/rollback | `PROPOSED` — conception seulement | 2026-11-11 | P0-B (identité/ publication atomique) et P0-C (watch fail-closed) en place | 012, 020, 021, 022 |
| [RFC-D13-STATICITY](RFC-D13-STATICITY.md) | D13 : preuve déterministe de la staticité de `&str` (règle d'origine + règle de stockage) ; rend `a[1]` retournable sans hypothèse | `PROPOSED` — décision du responsable attendue | 2026-11-11 | conformance 456 cas, `E-OWN-REF-ESCAPE` outillé | — |
| [RFC-OWN-ARRAY-ELEMENTS](RFC-OWN-ARRAY-ELEMENTS.md) | Moves d'éléments de tableau abaissés à l'accès (motifs Rust), suppression de `MovePlanner` ; règles `OWN-5.11` et `OWN-5.12` | `ACCEPTED` sous délégation (2026-11-15) | 2026-11-15 | 16 cas de conformance ajoutés ; sondage de 32 programmes, `T2-FINDINGS.md` §29 | — |
| [RFC-OWN-FACTS](RFC-OWN-FACTS.md) | `own.rs` source unique des faits d'usage : `Facts.own`, comparaison debug, retrait de `MovePlanner` | `ACCEPTED` (2026-11-14) | 2026-11-13 | étapes A/B implémentées (garde de places en debug) ; étape C `NOT_RUN` (autorisée) | — |
| [RFC-RT-TRAPS](RFC-RT-TRAPS.md) | Fermer les traps implicites du profil `rt` : index, division, arithmétique, formes explicites | `ACCEPTED` (2026-11-14) | 2026-11-13 | gate `rt` + `wrapping_*`/`saturating_*`/`checked_*` ; 13 tests, 5 cas de conformance | — |
| [RFC-CONSTANT-CHECKS](RFC-CONSTANT-CHECKS.md) | Échecs certains (constantes) avant l'exécution : avertissement `W-TYP-CERTAIN-PANIC` ; refus (étape 2) non ratifié | `ACCEPTED` étape 1 (DEC-1229-2) | 2026-12-29 | `W-TYP-CERTAIN-PANIC`, `check --facts` | 004, 040 |
| [RFC-NODE-ID](RFC-NODE-ID.md) | Identité des nœuds : ce qui est déjà vrai par fichier, et la règle de cache qui manque | `PROPOSED` · modèle d'identité approuvé (2026-11-14) ; cache §4 `PENDING_HUMAN_APPROVAL` | 2026-11-13 | règle déjà respectée (2 tests de stabilité) | — |
| [RFC-LOSSLESS-MIGRATION](RFC-LOSSLESS-MIGRATION.md) | Migration d'état à chaud sans mise à jour perdue : point sûr sur le runner (JIT), refus (natif) | `PROPOSED` · exigence fixée par DEC-1226-1 | 2026-12-26 | JIT et `ravum-patch-host`, tests compteur | 021, 022, 024 |
| [RFC-STATIC-WORK-BUDGET](RFC-STATIC-WORK-BUDGET.md) | Budget de travail vérifié avant publication pour `process_sample` et `migrate` sous le JIT | `PROPOSED` | 2026-12-27 | aucun | 006, 024 |
| [RFC-RV-DSP-BLOCK](RFC-RV-DSP-BLOCK.md) | `ravum-lang build --emit dsp-block` : relier le langage au hot swap DSP | `DEFERRED` (1.1, 2026-11-14) | 2026-11-13 | aucun (ABI/protocole non implémentés) | — |
| [RFC-DEV-TOOLS](RFC-DEV-TOOLS.md) | Installation locale des outils de vérification Miri et `cargo-mutants` (déjà utilisés en CI) | `ACCEPTED` (2026-11-14) | 2026-11-14 | aucun (demande d'outils ; rien installé) | — |
| [RFC-E11-CONCURRENCY](RFC-E11-CONCURRENCY.md) | E11 : threads + canaux (« transférable = sans référence »), `async` déterministe en phase 2, TSan bloquant | `PROPOSED` | 2026-11-19 | aucun | — |
| [RFC-E11-NET-HTTP](RFC-E11-NET-HTTP.md) | E11 : effet `net` activé, `std::net` TCP texte, HTTP/1.1 en bibliothèque, sans TLS | `PROPOSED` | 2026-11-19 | aucun | 023 |
| [RFC-E11-SQLITE](RFC-E11-SQLITE.md) | E11 : dépendances natives générales (`[native]`, digest, `-L`/`-l`, D7 élargi), puis `std::sqlite` en `.rv` (D-19-4) | `PROPOSED` | 2026-11-19 | `ravum-store` (Rust) | 023, 025 |
| [RFC-E11-HOT-RELOAD](RFC-E11-HOT-RELOAD.md) | E11 : modèle `init`/`step`, digest de schéma d'état, remplacement entre deux étapes, refus fail-closed | `PROPOSED` | 2026-11-19 | `ravum-patch-host` (ABI DSP) | 012, 020 |
| [RFC-E11-DSP-BLOCK](RFC-E11-DSP-BLOCK.md) | E11 : réouverture du bloc DSP (A2 annulée par D-18-2), profil `rt`, digest commun au hot reload | `PROPOSED` | 2026-11-19 | `ravum-patch-host`, `examples/dsp-gain-iir` | — |
| [RFC-IR-DET-SCHEDULER](RFC-IR-DET-SCHEDULER.md) | Threads et tâches dans l'IR/JIT, exécutés à tour de rôle par un ordonnanceur hôte aligné sur le profil `det` ; remplace D1b | `ACCEPTED` (2026-12-21, DEC-1221) | 2026-12-21 | aucun | 010 |
| [RFC-JIT-HEAP-STATE](RFC-JIT-HEAP-STATE.md) | `State` avec `String`/`Vec` sous le JIT à chaud ; prototype désactivé par défaut | `PROPOSED` | — | aucun | — |
| [RFC-IR-NATIVE-HOST](RFC-IR-NATIVE-HOST.md) | `extern "C"` dans l’IR/JIT comme opération hôte désactivée par défaut ; toucherait D1a | `PROPOSED` | 2026-12-22 | aucun | 010 |
| [RFC-STD-UI](RFC-STD-UI.md) | Vue typée `std::ui`, handles générationnels et flux d’événements partagé publication/IR/JIT | `PROPOSED` (UI-D22–UI-D25) | 2026-11-29 | runtime et file d’événements ; prototype visuel à venir | — |

## Relation avec les autres documents

- Décisions d'architecture existantes : [`../adr/README.md`](../adr/README.md)
- Invariants projet (P0, INV) : [`../architecture/PROJECT_INVARIANTS.md`](../architecture/PROJECT_INVARIANTS.md)
- Réalité actuelle : [`../architecture/STATUS.md`](../architecture/STATUS.md)
- Revue multi-IA non ratifiée : [`../reviews/2026-11-08-consolidation.md`](../archive/reviews/2026-11-08-consolidation.md)

Une RFC ne modifie ni les ADR, ni les invariants, ni la roadmap. Elle propose ; elle n'engage rien.
| [RFC-CONTRACTS-1](RFC-CONTRACTS-1.md) | Contrats `requires`/`ensures` vérifiés à l'exécution | `ACCEPTED` (2026-11-20) | 2026-11-19 | voie `rustc` + JIT, 6 cas de conformance | — |
| [RFC-CONST-SHIFT-BITS](RFC-CONST-SHIFT-BITS.md) | Bits perdus par `<<` dans une constante : débordement ou valeur d'exécution | `ACCEPTED` (2026-12-29, DEC-1229-1) | 2026-12-29 | refus appliqué | — |
