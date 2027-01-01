# Audit des écarts G0 à G8 — actualisation

- **Date** : 2026-12-28. **Base** : `dev` `33f426a2`. Linux x86-64, rustc 1.95.0.
- Remplace comme état courant
  [l'audit du 27 décembre](GOAL-GAP-AUDIT-G0-G8-2026-12-27.md), conservé
  (base `daf6e08`). Priorité : temps modification → validation.
- **Méthode** : lecture des rapports, du code et des tests. Les mesures citées
  gardent le SHA de leur rapport. Aucun modèle appelé, aucune campagne lourde,
  aucun gate déclaré.
- **CI** : les 9 workflows de `dd2b7e77` (avant la fusion de #416) sont verts.
  Sur `33f426a2`, à la rédaction, contrats, documentation, TSan, VS Code,
  couverture et Windows sont verts ; Linux, macOS et MVP sont en cours.
- **Rejoué ici** (compilateur debug, machine partagée) : tests
  `build_lint_json` (14), `diagnostic_guidance` (5), `discard_syntax` (3),
  `watch_retention` (1), `targeted_replacement` (4), `test_delta.py` (10) ;
  `must_audit.py --strict` (952/952, 0 testable non rattaché) ;
  `agent-productivity/run.py verify` ; corpus G6 `measure.py` ; sondes
  `check`, `build` et `watch --reload` citées plus bas.

Une mesure `REJECTED_LOAD` ou « indicative » ne qualifie rien : elle n'est
citée que pour orienter.

## 1. Faisable maintenant

Sans décision du responsable, sans matériel et sans machine au repos. Tailles :
**S** un mécanisme local, **M** plusieurs fichiers ou un harnais, **L**
conception nécessaire. Aucune taille n'est une durée mesurée.

| Ordre | Chantier | Taille | Pourquoi |
|---:|---|:---:|---|
| 1 | Boucle JIT : remesurer par étape à 1k, 5k et 36k (`RAVUM_WATCH_TIMINGS`), puis n'abaisser en IR que ce qui a changé | S puis L | `lower_for_session` reprend tout le module. Plus grande étape de calcul sur Ledger (p50 12 ms, p95 22 ms, indicatif) ; environ 220 ms à 36k avant `9a545edf` (abaissement rendu linéaire), non remesuré depuis |
| 2 | Latence CI du dépôt : exécution du workspace sur macOS (découpage, cache), sans retirer de contrôle | M | PR #399 à #402 : 2 254 à 2 743 s jusqu'au dernier job de la combinaison PR/push (#400 non terminée) ; le job macOS finit dernier sur les PR 399, 401 et 402 ([devloop](../../../benchmarks/devloop/README.md)). Effet de `c13ce8f2` non remesuré |
| 3 | Build natif : continuer à n'émettre que le runtime utilisé | M | `rustc` domine `build`, `run`, `test` et `watch --reload`. #408 et #409 retirent 69 951 octets générés ; gains de temps observés mais `REJECTED_LOAD` ([build froid](COLD-BUILD-2026-12-28.md)) |
| 4 | Diagnostics qui évitent un cycle : nom proche pour `E-RES-UNKNOWN` (`ad` → `add`, rien aujourd'hui), messages d'ownership restants en français, conseil après déplacement | S chacun | `E-OWN-USE-AFTER-MOVE` reste le refus répété le plus visible des campagnes G2 (30 cycles en condition `compact`, campagne 3). Messages non contractuels (DIAG-1.2) ; effet sur les cycles à mesurer |
| 5 | Invalidation : noms des corps revérifiés et raison, sous interrupteur ; identifiants stables quand des nœuds sont ajoutés ou retirés | S puis L | Fausses invalidations non listables ; une édition qui change le nombre de nœuds invalide la suite du fichier ([G3](G3-INCREMENTAL-INVALIDATION-2026-12-26.md)) |
| 6 | Harnais G1 : corpus réseau, UI, concurrent ; scénario de migration acceptée ; brancher `timings_gate.py --devloop` en contrôle non bloquant | M | `NOT_RUN` dans `devloop.py` ; aucune régression de la boucle n'est détectée en CI |
| 7 | Rejouer sur un SHA stable de `dev` : parité des trois moteurs, recensement IR (tous deux `#[ignore]`), mutation et différentiel long (planifiés sur `main`, à lancer sur `dev`) | S à lancer, M à trier | Preuves de validation périmées, préalable G9. La mutation a tourné sur la PR de synchronisation (#400), pas sur la tête actuelle |
| 8 | Diagnostics structurés additifs : remplir `labels` (toujours vide), `relatedLocations` SARIF, `source_digest` ; porter le diff entre deux snapshots de l'étude au produit | M | Contexte sans relire le dépôt ; surcoût en octets à publier |
| 9 | `check --json` : « faits » de constantes, sans refus (`1 / 0` et `a[5]` sur `[i64; 2]` passent sous `core`) | M | G8 P1 à P3 en information seule ; les refuser demanderait une décision |
| 10 | Rejouer la matrice G4.1 et tester les cases « NT » | M | Base `a2bd670`, antérieure à ses propres corrections |
| 11 | GC : temps de collecte des racines, maps, arenas, graphes, fils, exécutions longues (indicatif) | S à M | Complète le dossier de ratification |
| 12 | Robustesse : fuzzing long, limites réseau, disque plein réel (si un système de fichiers borné est disponible sans privilège), tests de reprise sous Windows | M | `NOT_RUN` dans [G5.2](G5-2-ROBUSTNESS-2026-12-26.md) et [G4.5](G4-5-RESILIENCE-2026-12-27.md) |
| 13 | Prototypes 1.1 : remplacement pendant une exécution ; ressources longues par handles générationnels ; analyse bornée (G8) | L | Non commencés ; désactivés par défaut et RFC `PROPOSED` requises |

## 2. Blocages

| Nature | Élément | Ce qui manque |
|---|---|---|
| Machine au repos | Baseline G1 qualifiante, Ledger p95, latence LSP, build froid, coût de publication | Toutes les séries récentes sont indicatives ou `REJECTED_LOAD` |
| Décision | Réutilisation native vérifiée ([RFC](../../rfc/RFC-NATIVE-REUSE.md) `PROPOSED`) | Modèle de menace, sorties à préserver, budgets ; contexte non fermé et manifeste non reproductible ([banc à blanc](VERIFIED-REUSE-2026-12-28.md), 0 réemploi) |
| Décision | Fusion `E-TYP-MISMATCH`/`E-TYP-RETURN` | Change des codes attendus ; doublon encore présent sur le corpus G6 |
| Décision | Analyses G8 qui refusent un programme ; budget statique ; verdicts de `ravum-proof` | Changement normatif ou de schéma |
| Décision | Ratification des RFC (GC, migration sans perte, état avec tas, budget de travail) | Responsable |
| Décision | DEC-1225-12 (récursion profonde hors `rt`), non implémentée | Choix d'une option face au coût mesuré (H-8) |
| Essais de modèle | G2 Go, TypeScript, multiagents ; effet des diagnostics sur les cycles | Tâches et harnais préparables (L) ; l'exécution demande une campagne sur modèle, hors de cet audit |
| Matériel | Périphérique audio réel ; machine de 16 Go | `NOT_RUN` |
| Accès, humain | Audit externe (souhaitable, non bloquant), clé de signature, Go/No-Go | Responsable ou tiers |

## 3. État par élément

**FAIT** : livré avec preuve dans `dev`, dans les limites du rapport cité.
**PARTIEL**, **NON FAIT**, **ATTENTE** (décision, matériel ou machine).

| Élément | État | Preuve ou manque |
|---|---|---|
| G0 état de référence, risques | FAIT | [G0](G0-BASELINE-2026-12-25.md) (SHA `592b4b8`) ; certains risques traités depuis (R-1, profil `rt`) |
| G0 mesures sur le SHA courant | PARTIEL | Parité, recensement, différentiel long, fuzzing long, couverture « code produit » : non rejoués |
| G0 T2, `must_audit` bloquant | FAIT | `gate-contracts.yml` ; rejoué, 952/952 |
| G0 registre statut / validité / SHA | PARTIEL | `G0` §3 ; la matrice des gates reste à `592b4b8` |
| G1 harnais, données brutes | FAIT | `benchmarks/devloop/` |
| G1 temps par étape | PARTIEL | JIT seulement (`RAVUM_WATCH_TIMINGS`, lu par `devloop.py`) ; le texte `NOT_RUN` du harnais n'est pas à jour |
| G1 baseline qualifiante | ATTENTE | Machine au repos |
| G1 corpus réseau, UI, concurrent ; contrôle en CI | NON FAIT | `devloop.py` ; aucun workflow n'appelle `--devloop` |
| G1 boucle native et CI mesurées | PARTIEL | [réemploi](NATIVE-REUSE-2026-12-28.md) (`REJECTED_LOAD`), `ci_loop.py` (échantillon de 4 PR) |
| G2 protocole, harnais, Ravum contre Rust | FAIT | Pilote et campagnes [2](../../../benchmarks/agent-productivity/results/campaign-local-A.md), [3](../../../benchmarks/agent-productivity/results/campaign-local-B.md), [4](../../../benchmarks/agent-productivity/results/campaign-local-C/REPORT.md) |
| G2 avantage de Ravum | Non démontré | C2 et C3 : Ravum derrière Rust. C4 (jeu retenu, 180 essais) : critère principal `NA`, +5 points de succès venant d'une seule tâche ; un seul petit modèle local |
| G2 Go, TypeScript, multiagents, application active, régression par tests | NON FAIT | `PROTOCOL.md` ; aucun runner ni tâche |
| G3 causes, corrections, oracle | FAIT | [G3](G3-INCREMENTAL-INVALIDATION-2026-12-26.md), `package_cold_warm.rs` ; `9a545edf` garde l'état après une erreur de chargement |
| G3 Ledger p95 ≤ 100 ms | PARTIEL | 64 à 80 ms sur quatre scénarios, [indicatif](G5-1-GC-PAUSES-AND-WATCH-LATENCY-2026-12-27.md) (maximum 128 ms) ; non qualifié |
| G3 abaissement incrémental | NON FAIT | Module entier |
| G3 diagnostic p95 50 ms à 36k | ATTENTE | 1.1 (DEC-1223-13) |
| G4.1 matrice | PARTIEL | [G4-1](G4-1-CAPABILITY-MATRIX-2026-12-26.md) non rejouée. Vérifié ici : tuple à 7 éléments sous `watch --reload` et tuple à 13 à `build` passent (D1, D2) |
| G4.2 remplacement ciblé | FAIT (JIT), PARTIEL (natif) | `targeted_replacement.rs` ; limites de l'audit du 27 §2 inchangées |
| G4.2 remplacement pendant une exécution | NON FAIT | 1.1 |
| G4.3 migration sans perte | FAIT | `migrate_lossless.rs`, DEC-1226-1 ; RFC `PROPOSED` |
| G4.4 état riche sous JIT | PARTIEL | Prototype désactivé, refus `E-HR-STATE-HEAP` ; ressources longues non étudiées |
| G4.5 résilience | PARTIEL | [G4-5](G4-5-RESILIENCE-2026-12-27.md) (Linux ; une partie des tests est `cfg(unix)` ou Linux) ; disque plein, campagne élargie : non exécutés |
| G5.1 inventaire `unsafe`, dossier GC | FAIT | `unsafe_audit.py`, [G5-2](G5-2-ROBUSTNESS-2026-12-26.md) §1 |
| G5.1 pauses et longue durée | PARTIEL | Mesurées, indicatives ; racines non comptées |
| G5.2 entrées hostiles | PARTIEL | Requête daemon bornée (DEC-1226-2), LSP `-32700` et sorties bornées corrigés ; réseau, disque plein, fuzzing restent |
| G5.3 déterminisme | FAIT sous Linux | [G5-3-4](G5-3-4-DETERMINISM-SOBRIETY-2026-12-27.md) |
| G5.4 sobriété | PARTIEL | Même rapport ; 16 Go non testé |
| G5.4 croissance de `.ravum/build/` sous `watch` | FAIT | DEC-1227-4, `retention.rs`, `watch_retention.rs` |
| G6 correctifs LSP, bornes, cascades | FAIT | [G6](G6-DIAGNOSTICS-INVENTORY-2026-12-25.md) §5 |
| G6 `--json` pour `lint` et `build` | FAIT | #416, `build_lint_json.rs` |
| G6 remèdes dans les diagnostics | PARTIEL | #399, `diagnostic_guidance.rs` ; pas de nom proche |
| G6 champs structurés | NON FAIT | `labels` vide, pas de `source_digest` ni d'attendu/observé |
| G6 diff entre deux snapshots | PARTIEL | [Étude](../../../benchmarks/diagnostic-delta/README.md), hors produit |
| G6 effet sur tentatives et tokens | NON FAIT | C3 mêle syntaxe et notes : part non séparable |
| G7 cadence simulée, `init`/`migrate` sous `rt` | FAIT (indicatif) | [DSP](DSP-REALTIME-MEASURES-2026-12-27.md) |
| G7 périphérique réel | ATTENTE | Matériel |
| G7 budget de calcul statique | ATTENTE | [RFC](../../rfc/RFC-STATIC-WORK-BUDGET.md) `PROPOSED` |
| G8 inventaire, défaut `rt` | FAIT | [G8](G8-VERIFICATION-INVENTORY-2026-12-25.md) |
| G8 analyses légères, SMT, cache de preuves | NON FAIT | Sonde : `requires` contradictoires et `1 / 0` passent sous `core` |

## Limites

Audit par échantillon : tous les tests cités n'ont pas été rejoués, ni les
journaux CI relus. G9 n'est pas couvert.
