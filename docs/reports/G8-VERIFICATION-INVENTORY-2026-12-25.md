# G8 — Inventaire de la vérification (contrats, effets, preuves, TCB)

**2026-12-25 · source `592b4b8` (`dev`) · lecture de code, aucune compilation.**
Aucun gate, ADR ou RFC n'est modifié. ADR-004/013/014/015/035/039 restent `PROPOSED`.

Méthode : lecture des sources citées. Contrôles `check`/`run` avec un binaire préexistant (build de `df6cd49`, `ravum-lang-sema/src` identique à `592b4b8`, provenance du build non vérifiée).

## 0. Défaut trouvé : le profil `rt` accepte deux programmes qui paniquent

> **Statut depuis (2026-12-26)** : corrigé dans `dev` (PR #376, test `ravum-lang-ir/tests/rt_index_oracle.rs`). Les deux programmes ci-dessous sont désormais refusés par `check --profile rt` (`E-EFF-PROFILE`, revérifié). La suite de cette section, la ligne `rt` : traps du §1 et la priorité P0 du §4 décrivent `592b4b8`.

Reproduits : `check --profile rt` sort en 0, `run` s'arrête sur `panic: index out of bounds: the len is 4 but the index is 10`. Contraire à RFC-RT-TRAPS-1.

```rv
// 1. un bras de match relie la variable de boucle
fn f() -> i64 effects() {
    let a: [i64; 4] = [1, 2, 3, 4];
    let n: usize = 10;
    let mut s: i64 = 0;
    for i in 0usize..4 { match n { i => { s = a[i]; } } }
    return s;
}
fn main() effects() { let _x = f(); }
```

```rv
// 2. la variable de boucle `mut` est modifiée par &mut
fn bump(x: &mut usize) effects() { *x = 10; }
fn main() effects() {
    let a: [i64; 4] = [1, 2, 3, 4];
    let mut s: i64 = 0;
    for mut i in 0usize..4 { bump(&mut i); s = a[i]; }
}
```

Causes : `crates/ravum-lang-sema/src/traps.rs:681` (le scan ne regarde pas les motifs des bras) ; `traps.rs:420` et `:453` (`mut` ignoré, `&mut i` non compté comme réaffectation). À vérifier par la même occasion (`NOT_RUN`) : la borne `0..a.len()` quand un motif relie `a` ou que `&mut a` est passé.

Correction proposée (avec deux tests négatifs) : refuser la forme reconnue si un motif relie `i` ou `a`, ou si `&mut i` / `&mut a` apparaît dans le corps. Conforme à la RFC existante : pas de décision normative.

## 1. Inventaire et statut

`TESTED` = des tests existent, sur les seuls cas exécutés ; je ne les ai pas rejoués. **`PROVED` : aucune propriété d'un programme Ravum `.rv`.**

| Élément | Où (`crates/`) | Statut | Limite |
|---|---|---|---|
| `requires`/`ensures` | `ravum-lang-sema/src/typeck/core.rs:897-941`, `ravum-lang-ir/src/lower.rs:2049-2063`, `ravum-lang-codegen/src/emit/emitter_items.rs:168` | `TESTED` (mécanisme) ; la clause d'un programme est `UNKNOWN` tant qu'elle n'est pas exécutée | runtime seulement ; clause contradictoire acceptée sans diagnostic (observé) |
| `invariant` de struct | `ravum-lang-ir/src/lower.rs:2167`, RFC-INVARIANTS-1 | idem | mêmes limites |
| Pureté des clauses (CON-2), refus sous `rt` (CON-7) | `ravum-lang-sema/src/effects.rs:128-170` | `TESTED` | |
| Lien contrat → tests | `ravum-lang-sema/src/contracts.rs` (`runtime-checked`) | `TESTED` | `exercised_by` = atteignabilité statique, ni exécution de la clause ni couverture |
| Effets (inférence, majorant) | `ravum-lang-sema/src/effects.rs:51`, `:624` | `TESTED` | complétude du graphe d'appels `ASSUMED` ; traps intrinsèques hors effets (EFF-6.4) |
| Capacités | les 12 groupes d'effets ; table d'opérations hôte | capacités paramétrées `UNSUPPORTED` (EFF-1.1) ; aucun bac à sable (EFF-6.1) | |
| `rt` : traps | `ravum-lang-sema/src/traps.rs:124`, `:390-468` | **réfuté** pour l'indexation en boucle (§0) ; le reste `TESTED` | |
| `rt` : récursion, pile 256 Kio / 4 Mio | `ravum-lang-sema/src/rtstack.rs:23-28`, `:47` | `TESTED` | que l'estimation couvre la pile réelle : `ASSUMED` |
| `rt` : temps d'exécution, WCET | — | `UNSUPPORTED` | terminaison à la charge de l'hôte (DEC-1225) |
| Constantes (évaluation, débordement) | `ravum-lang-sema/src/typeck/consts.rs:60`, `:235` | `TESTED` | `const` seulement : `1 / 0` dans un corps passe `check` sous `core`, panique à `run` (observé) |
| Bornes d'analyse | `ravum-lang-sema/src/own.rs:87` (point fixe 16), `types.rs:18-27`, `loader.rs:69-82` | `TESTED` | bornes du compilateur, pas des programmes |
| Budgets d'exécution | `ravum-lang-ir/src/interp.rs:85-86`, `ravum-lang-jit/src/lib.rs:116`, `hot.rs:335`, `ravum-core-machine/src/eval.rs:9` | `TESTED` | épuisement = non concluant ; fuel ≠ temps |
| Machine abstraite (noyau pur) | `ravum-core-machine/src/lib.rs:65` | `TESTED` sur corpus fini (MACH-8.5) | oracle de résultats, ni typage ni ownership ; libm refusée |
| Parité interpréteur / JIT / `rustc` | matrice T14/T15, THREAT_MODEL §1 | `TESTED` sur le sous-ensemble abaissé | pas de validation de traduction (ADR-039, H8) |
| Ownership (OWN-10.4) | `spec/language/ownership.md` | `ASSUMED` (argument non prouvé) | |
| Preuve statique des contrats, SMT, model checking | RFC-CONTRACTS-1 §6 | `UNSUPPORTED` | |
| `ravum-proof` | `ravum-proof/` | voir §2 | ligne « plateforme Rust » seulement (patches `f64 -> f64`), sans lien avec le langage |
| Activation sans preuve | `ravum-patch-host/src/block.rs:268` | `ASSUMED` | |
| Preuves du pipeline Rust | `ravum-coordinator/src/pipeline.rs:548`, `ravum-dsp-harness/src/evidence.rs:120` | `TESTED` | |

`TIMEOUT` : prévu par `ravum-proof` ; aucune occurrence mesurée ici.

`STALE` (textes) : l'en-tête de `spec/language/effects.md` dit `NOT_IMPLEMENTED` ; il annonce 12 groupes, `features.md:187` en annonce 9 ; la matrice T18 dit RFC-CONTRACTS-1 `PROPOSED`, la RFC dit `ACCEPTED` ; THREAT_MODEL décrit `609cdc4`.

## 2. `ravum-proof` : écarts avec ADR-013/014/035

- `Proved` vaut « tous les points d'un domaine fini déclaré ont été exécutés » (`verifier.rs:128`). Pour `Deterministic` (`verifier.rs:147`), deux appels égaux ne prouvent pas le déterminisme : ce verdict devrait être `TESTED`.
- Un contre-exemple est enregistré `Tested` + `passed=false` (`broker.rs:147`). L'enum (`ravum-protocol/src/evidence.rs:14`) n'a ni `DISPROVED` ni `UNSUPPORTED` (ADR-014) ; `Unsupported` devient `Unknown` (`broker.rs:152`).
- La clé de cache couvre source, build, artefact, hypothèses, outil et version (`obligation.rs:134`). La version d'outil est celle du crate (`verifier.rs:77`) : un vérificateur modifié sans changer de version réutilise d'anciens verdicts (risque déduit du code, non reproduit).
- Le ledger n'est ni signé ni chaîné (`ledger.rs:56`, `:121`) : une ligne ajoutée à la main est crue. Aucun certificat ni checker indépendant (ADR-035 non satisfait).
- `KaniVerifier` ne revendique jamais de preuve : aucun générateur de harnais.

## 3. Hypothèses et TCB

`docs/security/THREAT_MODEL.md` §2 liste : `rustc`, Cranelift, `syntax`/`sema`, codegen, loader, runtime JIT et opérations hôte, sites `unsafe` (non audités par un humain), cache incrémental, CI non signée. À ajouter :

- la passe `rt` (`traps.rs`, `rtstack.rs`) et l'inférence d'effets, sans oracle indépendant (§0 le montre) ;
- la libm (D5) et le code C lié (C-FFI-10) ;
- pour `ravum-proof` : chargeur natif, harnais, système de fichiers du ledger ;
- OS et matériel.

## 4. Analyses légères proposées (déterministes, sans solveur)

Coût relatif S/M/L, estimé à la lecture, non mesuré. « Refus » = rejeter un programme aujourd'hui accepté, ou nouvel avertissement (liste fermée, DIAG-1.6) : **décision normative**. « Fait » = information ajoutée à `check --json`, sans changer l'acceptation.

| P | Analyse | Coût | Valeur | Invalidation incrémentale | Décision normative |
|---|---|---|---|---|---|
| P0 | Corriger §0 + tests adverses sur les formes reconnues | S | sûreté `rt` | corps | non |
| P1 | Propagation de constantes locales (base commune) | S–M | débloque P2–P4 | corps + valeurs des `const` utilisées | non |
| P2 | Division/reste par zéro, décalage, débordement constants | S | diagnostic avant exécution | corps + `const` | oui si refus (MACH-5.1 et les tests du codegen admettent le panic à l'exécution) |
| P3 | Index hors bornes sur tableaux de longueur connue | S | idem | corps + types | oui si refus |
| P4 | Intervalles (branches, `for`) pour décharger des traps | M | supprime des faux refus `rt` | corps ; résumés d'appel → propagation transitive | oui : élargit RFC-RT-TRAPS-1 |
| P5 | `requires`/`ensures` évalués sur arguments constants ; clause toujours fausse | M | attrape H3 et des appels faux | **appelant à revérifier quand la clause change** (CON-8) ; dépendance appelant → clause → `const` | oui si refus ; non en « fait » |
| P6 | Bornes de boucles (`for` littéral, motifs `while` simples) | M | base des budgets | corps + `const` | non en « fait » ; oui pour l'exiger sous `rt` |
| P7 | Budget statique de fuel (bornes × graphe d'appels) | L | complète fuel/pile ; jamais un temps | résumés transitifs par fonction | oui (garantie nouvelle, RFC ; DEC-1225 laisse la terminaison à l'hôte) |

Règles communes : une analyse qui ne sait pas répond `UNKNOWN` et ne supprime **aucun** contrôle runtime (ADR-004). Un résultat lie empreinte du corps, interfaces et clauses lues, `const`, profil et version de l'analyse. Avant P5, tester que modifier la seule clause d'un appelé revérifie ses appelants (empreintes : `ravum-lang-incr/src/lib.rs:311`, `:377` ; `ravum-lang-sema/src/facts.rs:865`) : `NOT_REVIEWED` ici. Oracle : incrémental = analyse froide.

Ordre conseillé : P0, P1, puis P2/P3/P5 d'abord en « faits » (mesurer leur utilité avant toute décision), P4 ensuite. SMT, model checking borné et cache de preuves : après cela, prototype optionnel, hors boucle rapide, et après correction des écarts du §2.

## 5. Décisions à porter au responsable

1. P2/P3/P5 : erreur à la compilation, ou information seule ?
2. P4/P6/P7 : élargir `rt` par intervalles ; vouloir un budget statique ?
3. `ravum-proof` : requalifier `Deterministic` en `TESTED`, ajouter `DISPROVED`/`UNSUPPORTED` (schéma de preuve).

## 6. Non fait

Tests existants non rejoués ; `ravum-proof` non exécuté ; interpréteur et JIT non exécutés sur §0 ; RFC-INVARIANTS-1 lue en partie.
