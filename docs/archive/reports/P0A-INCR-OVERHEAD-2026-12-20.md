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
(disque local). Contrôle sur tmpfs : le système de fichiers pèse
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
  Un contrôle de taille déclenche un contrôle complet en cas de différence.
  Il ne garantit pas la provenance des faits : le serveur doit transmettre
  les faits du snapshot précédent du même paquet. `Facts::merge_reused_owned`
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
### Suivi : mémoire et recherche d'intervalles

Banc D8 au repos, 30 mesures + 3 de chauffe, `1deb697` + correctifs locaux :
p95 LSP **4,631 / 29,386 / 94,704 ms** (1k / 5k / 36k). Cette campagne
ne montre pas de gain de latence à 36k par rapport aux 92,931 ms précédents.
Le serveur conserve au plus une analyse et un état remplacés avant
libération, y compris si un intégrateur n'appelle pas `idle`.
Voir [la proposition de chargement et résolution incrémentaux](../../rfc/RFC-P0A-INCREMENTAL-LOADING-RESOLUTION.md).

### Mesures et garanties du deuxième lot

Sur la même base `1deb697`, avant publication, le banc D8 au repos avec
30 mesures et 3 échauffements donne **4,045 / 27,492 / 92,136 ms** au p95
(1k / 5k / 36k). La variation autour du résultat précédent ne change
pas le verdict à 36k. Dans une campagne intermédiaire de 100 éditions,
`/usr/bin/time` a relevé 277 888 Kio de RSS maximale pour l'exécutable
complet du banc (session, contrôle complet et LSP), p95 LSP 92,296 ms,
zéro repli complet. Ce pic ne mesure pas à lui seul la rétention du
serveur LSP isolé.

- Le cache syntaxique compare les octets et conserve la dernière version
  par `FileId`. Les clones partagent les corps immuables des fonctions.
- Les empreintes des fichiers inchangés et les métadonnées des corps
  réutilisés sont partagées. Le plan ne duplique plus ses faits d'entrée.
- La propagation d'effets parcourt les appels entrants concernés
  lorsqu'un ensemble d'effets croît ; la récursion a un test dédié.
- L'identité de provenance remplace le contrôle de taille pour associer
  les faits à leur état. Un changement de profil ou d'édition impose un
  contrôle complet. Un corps susceptible de lancer un fil est revérifié
  pour conserver la validation des cibles ; le profil `rt` reste complet
  tant que le contrôle des traps précède la fusion des faits réutilisés.

Validation ciblée : quatre oracles paquet, deux tests incrémentaux LSP,
neuf tests d'effets et 24 tests backend de refus. P0-A reste ouvert au
périmètre 36k.

## Rectification du périmètre S8 — 2026-12-21

Les affirmations précédentes présentant « p95 < 50 ms à 36k lignes »
comme un critère officiel de P0-A sont incorrectes. La décision humaine
S8, consignée dans [PRODUCTION-READINESS §11](../../roadmap/PRODUCTION-READINESS.md),
retient **p95 < 50 ms jusqu'à 1 000 lignes**, **p95 ≤ 150 ms à 5 110
lignes en release**, et un contrôle de linéarité en CI. Elle ne fixe pas
de seuil à 36k lignes. Le seuil général de l'ADR-032 est exploratoire et
l'ADR reste `PROPOSED`.

Le corpus synthétique 36 606 lignes est un **test de stress
supplémentaire**, pas un critère S8. Le p95 de **80,916 ms** mesuré sur
`dc8fc2d5de35598fa45adf22f59e656461485f31`, avec 30 mesures après
3 échauffements et D8 au repos, décrit le retour du handler LSP en
processus pour des éditions valides. Il ne comprend ni transport ni
affichage d'un diagnostic, et ne prouve pas une performance temps réel.
La formule « P0-A non atteinte à 36k » utilisée plus haut compare une
ambition interne de 50 ms, non un seuil ratifié. Elle ne modifie aucun
état de gate : S8 et R9 requièrent leurs propres preuves.
