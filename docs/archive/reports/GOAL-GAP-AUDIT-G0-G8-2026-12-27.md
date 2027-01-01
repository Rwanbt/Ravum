# Audit des écarts G0 à G8 et remplacement ciblé (G4.2)

- **Date** : 2026-12-27. **Base** : `dev` `daf6e08`. Linux x86-64, rustc 1.95.0.
- **Méthode** : relecture des rapports, des tests et d'une partie du code. Les
  mesures citées gardent le SHA de leur rapport et ne sont pas rejouées.
  Rejoués ici : `must_audit.py --strict` (949/949, 0 testable non rattaché) et les
  tests de la section 2. Aucun gate n'est déclaré.

**FAIT** : livré avec preuve dans `dev` (dans les limites du rapport cité).
**PARTIEL**. **NON FAIT**. **ATTENTE** : décision du responsable ou matériel.
Les noms courts renvoient aux rapports de `docs/archive/reports/`.

## 1. État par élément

| Élément | État | Preuve ou manque |
|---|---|---|
| G0 état de référence, matrice des preuves, risques, documentation | FAIT | `G0-BASELINE` (SHA `592b4b8`) |
| G0 mesures sur le SHA courant | PARTIEL | parité des trois moteurs, recensement IR, mutation, différentiel long, fuzzing long, couverture « code produit » : non rejoués sur `dev` |
| G0 T2 et `must_audit` bloquant | FAIT | `gate-contracts.yml`, `tools/tests` |
| G0 registre distinguant statut, validité, SHA | PARTIEL | fait dans `G0-BASELINE` §3, pas dans la matrice des gates |
| G1 harnais et données brutes | FAIT | `benchmarks/devloop/` |
| G1 baseline qualifiante | ATTENTE | la baseline est indicative (machine chargée) ; il faut une machine au repos |
| G1 corpus réseau, UI, concurrent ; temps par étape | NON FAIT | `G1` « Instrumentation », « NOT_RUN » |
| G1 contrôle de non-régression en CI | PARTIEL | `timings_gate.py --devloop` non branché |
| G2 protocole, harnais, pilote Ravum contre Rust | FAIT | `benchmarks/agent-productivity/results/pilot-local-A.md` (45 essais, aucun avantage mesuré) |
| G2 Go, TypeScript, jeu retenu, campagne complète | NON FAIT | absents de `dev` |
| G2 comparaison multiagents | NON FAIT | chiffres historiques seulement |
| G3 causes d'invalidation, corrections, oracle | FAIT | `G3`, `package_cold_warm.rs` |
| G3 cible Ledger p95 ≤ 100 ms | NON FAIT | 153 ms avant les corrections, non remesuré |
| G3 diagnostic p95 50 ms à 36k | ATTENTE | ambition reportée en 1.1 (DEC-1223-13) |
| G4.1 matrice des capacités | PARTIEL | `G4-1` : nombreuses cases « NT », non rejouée après ses corrections |
| G4.2 remplacement ciblé (1.0) | FAIT pour le JIT, PARTIEL en natif | section 2 |
| G4.2 remplacement pendant une exécution | NON FAIT | prototype 1.1 |
| G4.3 migration sans perte | FAIT | `RFC-LOSSLESS-MIGRATION` (`PROPOSED`), DEC-1226-1 |
| G4.4 état riche sous JIT | PARTIEL | prototype désactivé (`RFC-JIT-HEAP-STATE`) ; ressources longues et handles générationnels non étudiés |
| G4.5 résilience | FAIT sous Linux | `G4-5`, DEC-1227-1 ; Windows, macOS, disque plein : non exécutés |
| G5.1 inventaire `unsafe`, dossier GC | FAIT | `G5-1`, `G5-2` §1 |
| G5.1 pauses et croissance longue du GC | NON FAIT | `G5-1` §2.6 |
| G5.1 ratification RFC-IR-HEAP-RECLAIM | ATTENTE | décision ; aucun audit externe |
| G5.2 entrées hostiles, caches, arrêts brutaux | PARTIEL | `G5-2` ; limites réseau, vrai disque plein, fuzzing : non couverts |
| G5.3 déterminisme | FAIT sous Linux | `G5-3-4` |
| G5.4 sobriété | PARTIEL | `G5-3-4` ; machine de 16 Go non testée |
| G5.4 croissance de `.ravum/build/` | ATTENTE | éviction à décider |
| G6 inventaire, correctifs LSP, bornes, cascades | FAIT | `G6` §5, tests de diagnostics |
| G6 champs structurés, diff entre deux snapshots, `--json` pour `lint`/`build` | NON FAIT | `G6` §3 et §5 |
| G6 effet mesuré sur les tentatives et les tokens | NON FAIT | `G6` §4 |
| G6 fusion `E-TYP-MISMATCH`/`E-TYP-RETURN` | ATTENTE | change des codes attendus |
| G7 mesures sur cadence simulée, `init`/`migrate` sous `rt` | FAIT (indicatif) | `DSP-REALTIME-MEASURES` |
| G7 périphérique réel | ATTENTE | matériel |
| G7 budget de calcul statique | ATTENTE | `RFC-STATIC-WORK-BUDGET` (`PROPOSED`) |
| G8 inventaire et statuts, défaut `rt` | FAIT | `G8` |
| G8 analyses légères (constantes, bornes, contrats) | NON FAIT | la partie « information seule » ne demande pas de décision ; les refus, oui |
| G8 SMT, model checking, cache de preuves | NON FAIT | non prototypé |
| G8 verdicts de `ravum-proof` (`Deterministic`, `DISPROVED`) | ATTENTE | schéma de preuve |

## 2. G4.2 — remplacement ciblé

Périmètre : moteur à chaud (`HotEngine`, utilisé par `watch --backend jit` et par
les hôtes de `ravum-lang-jit`). Statut : `TESTED`.

| Propriété | Preuve |
|---|---|
| Corps modifié : seul recompilé | `hot_swap.rs`, `dsp_hot.rs`, `host_call.rs`, `watch_jit.rs` |
| Fonction ajoutée ou retirée : elle et son appelant ; rajout à l'identique réutilisé | `targeted_replacement.rs` |
| Signature changée : la fonction et ses appelants directs ; les appelants indirects, non recompilés, atteignent le nouveau code par la table d'appels | `targeted_replacement.rs` |
| Layout changé : les fonctions dont l'IR voit le layout ; celles qui passent une référence sont réutilisées | `targeted_replacement.rs` |
| Schéma de `State` changé : refus, ou `migrate` | `dsp_hot.rs`, `migrate.rs` |
| Ancienne version complète tant qu'elle n'est pas remplacée, et après retour arrière avec une autre signature | `targeted_replacement.rs`, `hot_swap.rs` |
| Publication atomique : 200 éditions concurrentes, jamais deux versions dans un appel | `targeted_replacement.rs` |
| Code retiré libéré, jamais tant qu'il peut s'exécuter | `hot_swap.rs`, `hot_endurance.rs` |

Aucun défaut trouvé ; le code produit n'est pas modifié.

Limites :

- **Natif** (`build`, `watch`, `watch --reload`) : `rustc` recompile le programme
  entier (un seul crate) ; la compilation incrémentale de `rustc` reste
  optionnelle (`RAVUM_INCREMENTAL`), faute de gain mesuré. `ravum-patch-host`
  remplace un bloc entier.
- Seul le code machine du JIT est ciblé : l'abaissement IR porte sur tout le
  module à chaque mise à jour.
- Une édition qui déplace des lignes recompile les fonctions dont un piège porte
  sa position source.
- `UpdateReport::recompiled` compare à la dernière version construite, y compris
  si elle a été retirée ou si sa migration a été refusée.
- `aarch64` et macOS : non exécutés ici.

## 3. Reste pour G9

Préalables : SHA stabilisé ; prototypes (état avec tas sous JIT) hors des
garanties 1.0.

1. Rejouer sur ce SHA : format, Clippy, dépendances, tests, conformance avec
   build, parité des trois moteurs, recensement IR, oracles différentiels et
   incrémentaux, déterminisme, robustesse, rechargement et migration, DSP,
   fuzzing, mutation ciblée, couverture du code produit (objectif 100 %),
   `must_audit`, reproductibilité, CI Linux, Windows et macOS.
2. Mesures qualifiantes au repos : G1 (dont Ledger en release) et latence LSP.
3. G2 : campagne complète, ou la déclarer non exécutée avec ses raisons.
4. Écarts « NON FAIT » et « PARTIEL » ci-dessus : traiter ou porter tels quels
   dans la matrice finale.
5. Relecture indépendante des preuves et des affirmations publiques.
6. Décisions ou matériel : ratifications (GC, RFC), audit externe (souhaitable),
   périphérique audio, éviction du cache, codes de diagnostic, clé de signature,
   Go/No-Go.
