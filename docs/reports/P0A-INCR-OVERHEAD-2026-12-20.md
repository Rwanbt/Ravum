# P0A-INCR-OVERHEAD — surcoût fixe du chemin incrémental (2026-12-20)

> **Document de mesure, pas une revendication.** Chiffres locaux, liés au SHA,
> à la machine et aux commandes ci-dessous. Aucun gate n'est marqué `PASS`.
> Dépend du banc de la PR #314 (`feat/check-timings`).

## 1. Identités

| Élément | Valeur |
|---|---|
| SHA de base (avant) | `51f8a87` (`feat/check-timings`, PR #314) ; chiffres « avant » = rapport `P0A-LANG-TIMINGS-2026-12-20.md` (SHA `609cdc4` + banc, code produit identique) |
| SHA mesuré (après) | `51f8a87` + le patch de cette branche (arbre de travail, `perf/incremental-overhead`) |
| Machine | Linux x86-64, AMD Ryzen 7 2700 (16 threads), 32 Go |
| Toolchain | `rustc 1.95.0 (59807616e 2026-04-14)`, `release` |
| D8 | charge 1 min avant **3,85**, après **3,47** ; seuil 0,25 × 16 = 4,0 → au repos aux deux relevés. **Réserve** : d'autres agents compilaient sur la machine ; marge faible, pas d'isolation CPU. |

Commande : `CARGO_TARGET_DIR=$PWD/target scripts/lang-edit-latency.sh 30 3`.

## 2. Diagnostic

`perf` est interdit sur l'hôte (`perf_event_paranoid`) : instrumentation
temporaire (`Instant` par étape de `check_package`, retirée avant commit),
corpus 36k, édition du banc :

| Étape | Avant | Après |
|---|---|---|
| copie des textes + empreintes de **tous** les fichiers | ~145 ms | ~5 ms |
| planification | ~5 ms | ~4 ms |
| `check_reusing` (sémantique hors corps réutilisés) | ~35–55 ms | ~32 ms |
| `Facts::merge_reused` | **~390–420 ms** | ~20 ms |
| état suivant (clone des faits, caches) | ~11–23 ms | ~11 ms |

Causes :
1. `fingerprint_source` était recalculé pour chaque fichier à chaque édition,
   même inchangé.
2. Le prédicat `keep` passé à `merge_reused` parcourait linéairement les
   7 154 intervalles réutilisés pour **chaque** nœud des faits : O(nœuds × corps).

## 3. Correctifs (`crates/ravum-lang-incr/src/package.rs`)

- Un fichier dont le texte est identique au précédent reprend son empreinte
  précédente (une empreinte ne dépend que du texte).
- Les intervalles réutilisés sont triés et fusionnés (`merged_ranges`), puis
  l'appartenance est testée par recherche dichotomique (`in_ranges`). Même
  ensemble de nœuds conservés ; test unitaire comparant au balayage linéaire.

Aucune règle de réutilisation, aucun repli fail-closed, aucun test ni seuil
modifié.

## 4. Résultats (ms, 30 mesures + 3 de chauffe)

| Corpus | lsp p95 avant → **après** | session p95 avant → après | check p50 avant → après | full p95 (réf.) | réutilisés / revérifiés |
|---|---|---|---|---|---|
| 1 021 l. | 11,9 → **9,4** | 9,4 → 5,2 | 6,3 → 2,0 | 6,2 | 172 / 4 |
| 5 106 l. | 75,6 → **46,2** | 62,5 → 31,3 | 39,9 → 10,2 | 36,1 | 896 / 5 |
| 36 606 l. | 753,3 → **167,0** | 736,6 → 104,5 | 653,0 → 71,3 | 143,9 | 7 154 / 47 |

`full_fallbacks = 0` partout. La session incrémentale est désormais **plus
rapide** que la revérification complète à toutes les tailles (36k : 104,5 vs
143,9 ms p95).

## 5. Équivalence (INV-03 / INV-07)

- `cargo test -p ravum-lang-incr -p ravum-lang-lsp` (dont
  `tests/package_cold_warm.rs` : diagnostics **et** faits identiques au
  contrôle complet) : vert ; tests `--ignored` de ces crates : verts.
- `cargo clippy ... -D warnings`, `cargo fmt` : propres.
- `ravum-conformance run --verify-build` : 854 cas, **852 PASS / 0 FAIL /
  2 SKIP / 0 NOT_RUN**, build 328/328, `build_verified: true`.

## 6. Reste par rapport à la cible P0-A (p95 < 50 ms)

- 1k : sous la cible (9,4 ms). 5k : **sous la cible** (46,2 ms, marge faible).
- 36k : **au-dessus** (167 ms, ×3,3). Restants mesurés : chargement ~29 ms
  (lecture de tous les fichiers), `check_reusing` ~32 ms (résolution,
  signatures, effets/propriété au niveau paquet), `merge_reused` ~20 ms et
  clone des faits ~11 ms (proportionnels à la taille du paquet), et
  ~47 ms propres au serveur LSP (index + diagnostics publiés, hors
  `check_package`). Pistes non traitées ici : faits partagés (`Arc`/delta)
  au lieu de copie, chargement incrémental des seuls fichiers modifiés,
  index LSP incrémental.

Verdict : P0-A **non atteinte** à 36k lignes ; `MEASURED`, ni `PASS` ni `PROVED`.
