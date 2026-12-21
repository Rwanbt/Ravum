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

## 7. Suite du 2026-12-21 — chemin LSP (même banc, 30 mesures + 3 de chauffe)

SHA de base `00de1dc` + diff de cette suite ; rustc 1.95.0 ; Linux x86-64,
16 CPU ; D8 : charge 2,58 / 2,55 (seuil 4,0) → au repos. Corpus sur NTFS
(`/mnt/stockage`). Contrôle sur tmpfs : le système de fichiers pèse
environ 5 ms à 36k.

Instrumentation temporaire, retirée avant commit. À 36k, médiane LSP
d'environ 147 ms : chargement 31, vérification 83 (dont fusion 20, clone
de l'état 11, clone de l'AST 8), index 12, destruction de l'analyse
précédente 21.

Correctifs :
- **Destruction différée** (`Server::idle`) : l'analyse et l'état remplacés
  sont libérés sur le même thread, après l'écriture de la réponse. Essai
  écarté : un thread de libération dédié faisait passer le chargement de
  30 à 92 ms (contention de l'allocateur).
- **Index LSP paresseux** : construit au premier survol ou à la première
  navigation, jamais pour les diagnostics.
- **Faits transmis par valeur** (`check_package_with_facts`) : le serveur
  transmet les faits de l'analyse précédente au lieu d'en garder une copie.
  Une empreinte de taille refuse des faits étrangers ; dans ce cas, le
  vérificateur repasse en contrôle complet. `Facts::merge_reused_owned`
  retire les intervalles non réutilisés et insère les faits nouveaux dans
  les anciens, sans reconstruction : fusion de 20 à 9 ms.
- **AST passé par valeur** (`check_reusing_owned`) : le programme n'est plus
  cloné par le vérificateur, et il est rendu s'il n'y a pas de
  `CheckedProgram`.

| Corpus | lsp p50 | lsp p95 (#316 → **maintenant**) | session p95 | full p95 |
|---|---|---|---|---|
| 1k | 4,6 | 9,4 → **4,8** | 7,7 | 5,9 |
| 5k | 25,9 | 46,2 → **28,6** | 29,7 | 34,6 |
| 36k | 87,0 | 167,0 → **92,9** | 110,8 | 158,2 |

Équivalence :
- `merge_reused_owned` équivaut à `merge_reused` sur 5 jeux d'intervalles
  (test unitaire).
- `package_cold_warm` (≥ 50 éditions, faits complets) passe par le nouveau
  chemin : vert.
- Nouveau test serveur `server_facts_handoff_equals_full_analysis_across_edits` :
  `didChange` successifs, diagnostics et faits identiques à une analyse
  complète. Deux corps sont réutilisés par édition, vérifié par trace
  temporaire.
- Suites sema/incr/lsp/cli : vertes, ainsi que les `--ignored` d'incr/lsp.
  Le seul échec, `digest_refuses_reserved_windows_names_inside_nested_sources`,
  vient de l'environnement : NTFS refuse les noms réservés de Windows. Le
  test est vert avec `TMPDIR=/dev/shm` (344/344).
- Clippy `-D warnings` et fmt : propres.
- Conformance `--verify-build` : 852 PASS / 0 FAIL / 2 SKIP / 0 NOT_RUN,
  build 328/328.

Reste à 36k (environ 87 ms en médiane), d'après les mesures instrumentées :
chargement d'environ 33 ms, dont 10 ms de clone du cache d'analyse et 5 ms
d'empreinte SHA du paquet exigée par le lockfile. Les phases globales au
paquet coûtent environ 20 ms : résolution 8,5, effets 5, monde 3. Les textes
et le plan coûtent environ 10 ms.

Passer sous 50 ms demande un chargement et une résolution vraiment
incrémentaux. C'est un changement d'architecture qui n'est pas commencé ici.

Verdict : P0-A **atteinte à 1k et 5k, non atteinte à 36k** (92,9 ms) ;
`MEASURED`, ni `PASS` ni `PROVED`.