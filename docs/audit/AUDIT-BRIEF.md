# Brief d'audit externe — ce qu'un auditeur indépendant doit attaquer

> **Prompt opérationnel** prêt à transmettre à un agent externe (Claude Code,
> Codex CLI, agent outillé) : [`AUDIT-PROMPT.md`](AUDIT-PROMPT.md). Il fixe la
> cible (SHA), les règles absolues, les méthodes d'attaque, le format du
> livrable et le barème de sévérité ; ce brief-ci décrit le périmètre et les
> preuves existantes.

> **Modèle de menace** (base de confiance, trous connus, méthodes de test) :
> [`../security/THREAT_MODEL.md`](../security/THREAT_MODEL.md). Calendrier :
> audit humain externe en fin de projet ([DEC-1220-3](../decision/DECISIONS-2026-12-20.md)).

> **Statut : document de cadrage, écrit par l'implémenteur.** Il n'est **pas** un
> audit : il dit ce qu'un auditeur doit faire pour que `T4`, `T10` et `T12`
> puissent sortir de `BLOCKED`. Il est donc à lire comme une **cible**, pas comme
> une preuve — et l'auditeur doit suspecter les zones qu'il désigne, pas les
> croire.

> **Chiffres courants au 2026-11-18 (`dev` à `a930046`, Linux x86_64, rustc
> 1.95.0), à rejouer et à ne pas croire sur parole** : conformance **503 cas
> (501 PASS / 0 FAIL / 2 SKIP)**, périmètre build **222/222**,
> `build_verified: true` ; tests des cinq crates `ravum-lang-*` **1 561 passés /
> 0 échec** ; traçabilité **188/188** ; couverture produit sema+codegen
> **100,00 % sur 13 222 lignes, 0 exemption** ; oracle différentiel **6 000
> programmes, 0 divergence** ; test de puissance T2 **13/13** ; CI `dev` 35/35
> verts (+1 `SKIP` TSan `NOT_APPLICABLE`). Ce qui reste non prouvé : 344 MUST
> sans FeatureId, 198 mutants survivants d'`emit` non analysés.

> **Chiffres du 2026-11-14 (`goal/consolidation-2`), historiques — à ne
> pas croire sur parole** : conformance **484 cas (483 PASS / 0 FAIL / 1 SKIP)**,
> périmètre build **207/207**, `build_verified: true` ; suite workspace
> **1 634 passés / 0 échec / 7 ignorés** ; traçabilité **188/188** ; codes
> **108 déclarés / 126 émis / 0 hors registre** ; couverture sema+codegen
> **89,79 % lignes / 89,23 % régions**, seuils tenus. Le tableau §3 ci-dessous
> est daté « passe 5 » : ses chiffres sont **historiques**, pas l'état courant.

## 1. Pourquoi ce document existe

Les gates `T4` (sécurité mémoire, ownership, effets), `T10` (qualification et
audits) et `T12` (dogfood et Go/No-Go) exigent un **audit humain indépendant**.
Un audit mené par un agent, même un autre agent, reste un audit interne. Tant que
personne n'a ouvert ce dossier, ces trois gates restent `BLOCKED`, quel que soit
le nombre de tests verts.

Le reste est fait : conformance, tests workspace, campagnes de fuzz rejouées,
Miri, repro-bilité bit-à-bit, manifeste de provenance (les chiffres de la
passe 5 sont dans §3, les chiffres courants dans l'encadré ci-dessus). Ce dossier
existe pour que l'auditeur n'ait pas à refaire ce travail, et puisse consacrer
son temps à ce qui n'a **pas** été prouvé.

## 2. Périmètre exact

| Inclus | Exclu |
|---|---|
| `crates/ravum-lang-{syntax,sema,codegen,cli,lsp}` | l'orchestration de collaboration (`ravum-collab-*`, `ravum-unit-graph`) |
| le code Rust émis par la voie B et son exécution | la voie C (n'existe pas) |
| la frontière `unsafe`/FFI telle que spécifiée | macOS, ARM, ABI stable |
| le corpus `conformance/cases/` et ses limites | la performance temps réel |

## 3. Ce qui est déjà prouvé — et ne demande pas d'audit

| Élément | Commande | Résultat attendu |
|---|---|---|
| Suite workspace (passe 5) | `cargo test --workspace --all-targets` | 89 suites, 1405 passés, 0 échec, 2 ignorés |
| Conformance (passe 5) | `cargo run -p ravum-conformance -- run` | 386 cas, 385 PASS / 0 FAIL / 1 SKIP |
| Traçabilité des règles | `python tools/features_coverage.py --strict` | 187/187 règles testables |
| Codes de diagnostic (passe 5) | `python tools/registry_audit.py` | 108 codes, 0 hors registre, 0 jamais émis |
| Fuzz lexer/parser | `RAVUM_FUZZ_ITERS=200000 cargo test -p ravum-lang-syntax --test fuzz_lex_parse -- --ignored` | 0 échec |
| Fuzz sema | `RAVUM_FUZZ_ITERS=100000 cargo test -p ravum-lang-sema --test fuzz_check fuzz_check_long -- --ignored` | 0 échec |
| Miri | job CI *Linux qualification* | 159 tests, 0 échec |
| Reproductibilité | `pwsh -File scripts/repro-check.ps1` | deux binaires identiques |
| Provenance | `pwsh -File scripts/provenance.ps1 -Verify` | PASS (non signé : D9) |

Un audit qui se contente de rejouer ces commandes ne prouve rien de neuf.

## 4. Où attaquer — liste dérivée des défauts réellement trouvés

Chaque ligne ci-dessous est un endroit où **l'implémentation était fausse il y a
peu** et a été corrigée. La probabilité qu'un défaut voisin subsiste est élevée :
c'est là qu'il faut chercher.

| Défaut corrigé | Classe de risque à sonder |
|---|---|
| `assert_eq` comparait sans exiger un type comparable (`E-TYP-EQ`) | **autres builtins qui ne vérifient pas leur contrat** : `println` (format), `panic`, `to_string`, `min`/`max` sur types hétérogènes |
| `Vec<T>::clone` accepté pour `T` mobile | **autres méthodes qui supposent `Copy`** sans le vérifier (`sort`, `contains`, `resize`, …) |
| `&mut self` appelé sur une place immuable | **règles d'ownership non vérifiées ailleurs** : réassignation d'un champ via une référence partagée, méthodes sur temporaires |
| `mut` sur un paramètre accepté puis ignoré | **modificateurs acceptés et ignorés** : `pub` sur variante, `mut` sur motif, attributs |
| plages `0..3` hors `for` reclassées en erreur de type | **erreurs de phase** : diagnostics émis par la mauvaise phase (`E-TYP-*` là où la spec attend `E-PARSE-*`) |
| `size_of::<i32>()` attendu en `E-RES-UNKNOWN` mais inatteignable | **exigences de spec inatteignables** : chercher les règles dont le code exigé ne peut pas être produit |
| 17 codes émis hors du registre §3 | **contrat de diagnostic** : `python tools/registry_audit.py` en trouve encore un (`W-TYP-UNREACHABLE`, interdit par DIAG-1.6) |
| `'a` produisait quatre diagnostics en cascade | **reprise après erreur** : toute construction non supportée produit-elle un seul code ? |
| `r"…"` produisait deux tokens | **frontière lexer/parser** : les formes non supportées sont-elles reconnues assez tôt ? |
| E6 (2026-11-17/18) : une trentaine de divergences `check` → `build` trouvées en écrivant des tests de couverture (prêts oubliés dans un bloc, analyse d'ownership abandonnée au-delà de 256 niveaux, liaison nommée comme une constante, génériques explicites ignorés…) | **le contrat `check ⇒ build` sur les formes rares** : imbrication profonde, noms qui masquent un item, chemins à plusieurs segments |
| Un type refusé ou inconnu produisait une cascade (`E-TYP-MISMATCH` ×99, faux `E-TYP-AMBIGUOUS`) | **reprise après erreur du typeur** : chaque diagnostic d'origine doit rester seul |
| Un test de 20 000 maillons bloquait Miri sur `dev` (CI non déclenchée sur les PR) | **les jobs qui ne tournent qu'après fusion** : ce que la CI d'une PR ne voit pas |
| `W-OWN-UNUSED-VARIABLE` est déclaré par DIAG-1.6 et **jamais émis** | **capacités annoncées et absentes** : vérifier chaque ligne du registre §3 et chaque warning de DIAG-1.6 contre une émission réelle |

## 5. Questions auxquelles l'auditeur doit répondre

1. Existe-t-il un programme **accepté** par `check` qui produit du Rust émis
   invalide, ou un comportement différent de la spécification ?
2. Existe-t-il un programme **refusé** alors que la spécification l'autorise ?
3. La frontière `unsafe`/FFI (ADR-009, D7) est-elle correctement isolée : le
   code émis hors `extern "C"` contient-il `unsafe`, `transmute` ou un pointeur
   brut ?
4. Les diagnostics sont-ils **déterministes** (même entrée ⇒ même liste, même
   ordre) et toujours munis d'un code du registre ?
5. Le borrow checker refuse-t-il ce qu'il doit refuser sur des cas **absents du
   corpus** ? (`crates/ravum-lang-sema/tests/own_audit.rs` en contient 85 : en
   écrire de nouveaux, pas rejouer ceux-là.)

## 6. Format attendu du rendu

Un finding = programme minimal + commande + sortie observée + règle de spec
citée (`spec/language/<fichier>.md#<ancre>`) + sévérité (`critical`, `high`,
`medium`, `low`). Un finding sans programme reproductible n'est pas un finding.

Les défauts trouvés devront devenir des cas de conformance **avant** d'être
corrigés, pour que la régression soit permanente.

## 7. Ce que l'auditeur ne trouvera pas ici

- Aucune garantie ABI stable, aucun support macOS/ARM.
- Aucune preuve de performance (les chiffres de `PERFORMANCE.md` sont des
  observations, pas des garanties).
- Aucune signature de release : le manifeste de provenance est **non signé**
  (décision D9 non prise).
- Aucune preuve d'absence de bug : le corpus est fini, le fuzz est déterministe,
  et l'absence d'échec n'est pas l'absence de défaut.
