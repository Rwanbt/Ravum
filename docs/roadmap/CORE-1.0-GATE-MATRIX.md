# Ravum Core 1.0 — registre unique des gates T0–T12

> **Registre de suivi, pas un certificat.** Un seul tableau fait foi pour l'état
> des gates. Aucun `PASS` n'y est écrit sans preuve exécutée, liée à un SHA et
> reproductible par la commande citée.
>
> États autorisés : `PASS`, `PARTIAL`, `FAIL`, `BLOCKED`, `NOT_RUN`.
> `SKIP` et `NOT_RUN` ne sont **jamais** convertis en `PASS`. Un `BLOCKED`
> n'est jamais converti automatiquement en `PASS`.

## État courant

**23 décembre 2026 — [qualification Linux de la PR #342](../reports/T10-2026-12-23.md)** :
sur `691fa74`, 2 694 tests workspace réussis, 0 échec, 20 ignorés ;
conformance 860 PASS / 0 FAIL / 2 SKIP, 334/334 builds couverts.
Parité 194/194 sur les programmes abaissés, 4 refus explicites.
Sur `dd90cfd` : 2 698 tests réussis, différentiel long 30 000 programmes sans
divergence, p95 d’édition 3,6 / 24,3 / 81,8 ms à 1k / 5k / 36k lignes.
Questions ouvertes : [`DECISIONS_REQUIRED.md`](../../DECISIONS_REQUIRED.md).
T10 reste `PARTIAL`. Les mesures E1 ci-dessous sont historiques.

### Archive E1 — 15 novembre 2026

**Mesure du 2026-11-15 (E1, branche `goal/production-plan-2026-11-15`, fusionnée
dans `dev` = `228abee`, Windows 11 x64, `rustc 1.95.0`), rejouée par la CI des
trois OS (8/8 runs verts)** :

> **Conformance E1 (`run --verify-build`)** :
> **503 cas : 502 PASS / 0 FAIL / 1 SKIP**,
> `perimeter=222/222`, `verified=124`, `implicit=98`, `failed=0`, `build_verified: true`.

| Mesure | Résultat E1 |
|---|---|
| Conformance (`cargo run -p ravum-conformance -- run --verify-build`) | **503 cas : 502 PASS / 0 FAIL / 1 SKIP / 0 NOT_RUN**, exit 0 ; `perimeter=222/222`, `verified=124`, `implicit=98`, `build_verified: true` |
| Workspace (`cargo test --workspace --no-fail-fast`) | **124 suites, 1740 passés / 0 échec / 8 ignorés**, exit 0 |
| Traçabilité FeatureId (`features_coverage.py --strict`) | **188/188** règles tracées, **188/188** satisfaites (1 exemption `F-META-006` approuvée) |
| Traçabilité MUST (`must_audit.py`) | **811** énoncés, **467** mappés, **344** non mappés (dette D10) |
| Registre des codes (`registry_audit.py`) | **108** déclarés, **126** émis, **0** hors registre, **0** jamais émis |
| Oracle différentiel rapide | **3 graines × 200 programmes, 0 divergence** ; la campagne nominale 3 × 2 000 reste l'étape E7 |

Aucun gate n'est promu `PASS` par E1 : T2 reste `PARTIAL` (dénominateur MUST,
D10), T4/T12 restent `BLOCKED` (audit externe, Go/No-Go humains).

**Sections datées = archives.** Les anciennes sections `§0 bis` à `§0 decies` et
`§1 bis` à `§1 sexies`, qui portaient les chiffres **de leur passe** (et que deux
relecteurs externes avaient prises pour l'état du HEAD), sont déplacées telles
quelles dans
[`docs/roadmap/archive/CORE-1.0-GATE-MATRIX-ARCHIVE.md`](archive/CORE-1.0-GATE-MATRIX-ARCHIVE.md).
Seul le présent fichier fait foi pour l'état courant, avec
[`LANGUAGE-CORE-STATUS.md`](../reports/LANGUAGE-CORE-STATUS.md) pour le détail des
commandes.

## 0. Base de référence

| Élément | Valeur |
|---|---|
| `main` (référence documentaire, pas une preuve de maturité) | `2f79a63` — fusion sans tag ni release (PR #101 → `dev` `a2b8db5`, PR #104 → `main` `94f3ac4`) |
| `dev` (branche d'intégration) | `228abee` — après E1 (fermeture divergence `check → build`) et E2 (garde-fous Clippy/deny/Dependabot/CODEOWNERS/CHANGELOG/MSRV) |
| Branche de travail E1/E2 | `goal/production-plan-2026-11-15`, fusionnée dans `dev` |
| Toolchain testée | `rustc 1.95.0`, `cargo 1.95.0` ; `rust-version = "1.95.0"` |
| Licence | `MIT OR Apache-2.0`, 23/23 membres du workspace |
| CI `dev` | **8/8 runs verts** sur `228abee` (Linux, macOS, Windows evidence, MVP, coverage, contracts, docs, VS Code) |

> **Demande de décision finale E10 :** [`E10-FINAL-DECISION-REQUEST-2026-11-19.md`](../decision/E10-FINAL-DECISION-REQUEST-2026-11-19.md).

## 2. Matrice

> **V1 (2026-11-19, responsable)** : D2 exige tous les points d'architecture prévus implémentés et validés ; A2 et A3 annulés ; gates T13–T19 ajoutés — [DECISIONS-2026-11-19](../decision/DECISIONS-2026-11-19-V1.md).

| Gate | État | Ce qui est prouvé | Ce qui manque / échoue | Blocage |
|---|---|---|---|---|
| T0 | `PASS` | Corpus de sécurité du socle vert (overlays, publication Git, reprise après crash, journal, concurrence, symlinks, chemins hostiles) | — | — |
| T1 | `PASS (V2)` | Voies A et B réelles (`check→build→run`), parité A/B mesurée ; **choix ratifié le 2026-11-24 (V2-G7)** : voie B = backend de référence, voie C (IR + JIT Cranelift) = moteur de développement vérifié par oracle (`ir_corpus_oracle`) | Voie C ne couvre pas tout le langage (recensement L2, T14) ; pas de parité A/B/C exhaustive | `DECISIONS-2026-11-23-V2.md` (V2-G7) |
| T2 | `PASS (V2)` | **2026-11-23 (`PASS (V2)`, décision du responsable du 2026-11-23)** : 880 MUST, 0 testable sans FeatureId, 63 déclaratives par nature (non-garanties, procédures, définitions : tri V2-M1 accepté le 2026-11-21) ; `features_coverage.py --strict` 248/248, aucune exemption (F-META-006 révoquée) ; `must_audit.py` sans aucun défaut (deux lignes de tableau corrigées : MACH-4.2, EXPR-9.4) ; conformance 0 FAIL, 2 cas Windows exécutés par la CI Windows. **2026-11-22 (V2, PR #203, `TESTED`, non `PASS`) : MUST 880, 0 testable sans FeatureId ; 63 déclaratives (`tools/must_declarative.txt`, tri accepté par le responsable) ; `features_coverage.py --strict` 248/248.** **2026-11-19 (E10) : FeatureIds 244/244, MUST 876 dont 95 sans FeatureId (`must_audit.py`).** Mesure antérieure du même jour : **FeatureIds 236/236 sans exemption (F-META-006 révoquée, l'interpréteur de référence existe), MUST 720/817, 97 sans FeatureId ; comparaison différentielle oracle ↔ backend : 54/54 accords** (lots `lexical.md`, `grammar.md`, `diagnostics.md`, `compatibility.md`, `abi.md`, `modules.md`, `concurrency.md`, `stdlib.md`, `effects.md`, `ownership.md`, `features.md`, `unsupported.md`, `types.md` et `expressions.md`). Mesure antérieure : **FeatureIds : 188/188** tracés et satisfaits au critère strict (187 par cas + 1 exemption vérifiée) ; 108 codes enregistrés / 126 émis / 0 hors registre ; contrat `check → build` **mesuré et bloquant** (`--verify-build` : périmètre **222/222**, vérifiés 124, implicites 98, échoués 0), **aucune forme ouverte connue** (divergence `power-array-move-write-region-nested` fermée le 2026-11-15, `RFC-OWN-ARRAY-ELEMENTS.md`) | — (les 63 déclaratives ne peuvent échouer par construction ; elles restent listées dans `tools/must_declarative.txt`) | — |
| T3 | `PASS` | Lexer/parser/AST réels, **1129 tests**, fuzz complet rejoué (2 campagnes, 0 échec), Miri Linux rejoué en CI (164 tests, 0 échec) + Miri Windows partiel, formateur idempotent, 8 défauts frontend corrigés | — (divergences de codes restantes traitées sous T2/D8 ; plus aucun code hors registre) | — |
| T4 | `PARTIAL` | Typechecker, borrow checker, cas adversariaux internes ; **2026-12-20** : [modèle de menace](../security/THREAT_MODEL.md) | Aucun audit externe réalisé ; il est souhaitable, non bloquant ([DEC-1223-10](../decision/DECISIONS-2026-12-23.md)). Reste à juger les preuves internes | Décision du responsable |
| T5 | `PASS` | Binaires natifs réels Windows (smoke 43 PASS) et Linux (CI) ; WASI exécuté ; `build` publie une identité déterministe et un artefact atomique | ABI stable non revendiquée ; sanitizers non exécutés | — |
| T6 | `PASS (V2)` | **2026-11-23 (`PASS (V2)`, décision du responsable du 2026-11-23)** : tests RFC-ASYNC-NET-1 complets : ANET-T1 (`async_connect_helper.rs`), ANET-T2 (`http_notes.rs`, serveur bloquant = serveur asynchrone octet pour octet), ANET-T3 (`run/l7b-async-http-100-clients`), ANET-T4 (`run/l7b-async-http-limits-are-err`), ANET-T5 (`async_net_timeout.rs`), ANET-T6 (`run/l7b-async-client-errors-are-err`, `effects/connect-async-refused-under-{pure,rt}`), ANET-T7 (corpus TSan). **2026-11-22 (V2, PR #203, `TESTED`) : `connect_async` sur thread auxiliaire, `get_async`/`post_async` HTTP (RFC-ASYNC-NET-1 ACCEPTED) ; point 4 (`mio`/`polling`) non décidé, sommeil de 1 ms conservé.** Stdlib core/io/fs/string/vec/math + FFI minimale scalaire (C-FFI-1 à 10 approuvés) ; threads et canaux (STD-18), TCP (STD-17), HTTP/1.1 (STD-19), bibliothèques natives et SQLite ; TSan bloquant sur le corpus concurrent (`.github/workflows/tsan.yml`, std reconstruite avec TSan) | `connect_async` sur thread auxiliaire du runtime (amendement V2-N2) ; attente de l'exécuteur : sommeil ≤ 1 ms (ANET-4, `poll`/`epoll` non décidé) | — |
| T7 | `PASS` | CLI complète ; LSP réel (11 tests client) ; harnais VS Code stabilisé ; 10/10 au repos, 10/10 sous charge, job CI `vscode-e2e` vert | Flakiness E2E ordinaire d'une suite Electron ; Windows/macOS non couverts par ce job | — |
| T8 | `PASS (V2)` | **2026-11-23 (`PASS (V2)`, décision du responsable du 2026-11-23)** : ABI DSP 3 (RFC-DSP-ABI-2 ACCEPTED, état opaque déclaré par le module, au-delà de `{ z1, z2 }`) ; `examples/dsp-gain-iir` joué par le JIT (`ravum-lang-audio`) et par l'hôte natif (`dsp3_block.rs`, vraie source de l'exemple) ; fondu de 256 trames mesuré et vérifié au bit près sur un bloc `.rv`, 0 allocation dans `process()`. `watch` fail-closed ; overlays/snapshots ; oracle cold vs warm ; `watch --reload` avec préservation d'état ([`reload.md`](../../spec/language/reload.md), 6 tests « 0 perte » dans `crates/ravum-lang-cli/tests/hot_reload.rs`) ; bloc DSP `.rv` chargé par l'hôte (`build --emit dsp-block`, différentiel bit à bit, 0 allocation au callback sur 10 000 blocs et 20 remplacements, `tests/dsp_block.rs`) | Perception du raccord et durée du rappel sur périphérique réel non mesurées (hors ligne, WAV) | — |
| T9 | `PASS (V2)` | **2026-11-23 (`PASS (V2)`, décision du responsable du 2026-11-23)** : E2E navigateur (`scripts/e2e-browser/notes.mjs`, Chromium réel, 11/11 vérifications dont un contrôle négatif sans serveur) lancé sur chaque PR (`.github/workflows/e2e-browser.yml`) ; `dsp-gain-iir` branché sur les deux hôtes (voir T8). 10 verticales `.rv` exécutées, dont `examples/file-store` ; HTTP + SQLite (`packages/http-notes`, Linux, macOS, Windows) ; bloc DSP `.rv` dans l'hôte réel (`tests/dsp_block.rs`) | Un seul navigateur (Chromium) ; ni sécurité HTTP ni charge | — |
| T10 | `PARTIAL` | [Campagne du 23 décembre](../reports/T10-2026-12-23.md) : 2 694 tests workspace réussis ; 860 PASS en conformance ; fuzz, Miri et mutation ciblée | 428 lignes produit non couvertes ; candidat final à requalifier | Audit externe |
| T11 | `PARTIAL` | Installateur rejoué en CI ; SBOM déterministe ; provenance émise/vérifiée ; licence réconciliée ; build bit-à-bit ; mécanisme de signature OpenSSH qualifié | Aucune clé de projet ni ancre de confiance ; reproductibilité inter-machines limitée | Décision humaine D9 (custody de clé) |
| T12 | `BLOCKED` | Dossier de RC interne, PR, rapports, matrice | Go/No-Go du responsable (essais indépendants souhaitables, non bloquants, DEC-1223-10) | Décision humaine |
| T13 | `PASS (V1)` | **`PASS (V1)` par décision du responsable (V1-G2, 2026-11-20) : preuves `TESTED`, aucun audit externe.** **Étape 3 (2026-11-20)** : paquet multi-fichiers avec **faits complets** (`Facts::merge_reused`, `NodeId` stables par fichier inchangé) et **LSP branché** (`Analysis::run_incremental`) : 81 éditions, diagnostics et faits identiques à une vérification complète — [rapport](../reports/T13-STEP3-PACKAGE-INCREMENTAL.md) ; **Étape 2 (2026-11-19)** : vérification incrémentale par fonction (`ravum-lang-incr::driver`) : corps inchangés non revérifiés, diagnostics identiques à une vérification complète sur **3 348 éditions + 3 348 retours, 0 divergence** ; 36 000 lignes : 262 → 169 ms pour une fonction modifiée — [rapport](../reports/T13-STEP2-INCREMENTAL-CHECKER.md) ; Parsing mis en cache par fichier ; **DIAG-1.4 conforme (décision V1-D1, 2026-11-19)** : une erreur de résolution/typage n'arrête plus effets/ownership que dans sa fonction (constat F1 levé ; une erreur hors fonction arrête encore tout) ; **étape 1 (2026-11-19)** : planificateur d'invalidation fail-closed `ravum-lang-incr`, oracle 3 048 mutations / 0 plan non sûr, constat F1 (barrière de phase globale) — [rapport](../reports/T13-STEP1-INVALIDATION-PLANNER.md)  ; **Étape 4 (2026-11-20)** : corps du **fichier édité** réutilisés avant son premier changement (ids stables du préfixe), oracle 117 éditions identiques (diagnostics et faits), 84 corps réutilisés dans des fichiers édités ; **`watch` branché** (`IncrementalSession`, test de bout en bout : 1 corps revérifié après l'édition) — [rapport](../reports/T13-STEP3-PACKAGE-INCREMENTAL.md) §Étape 4 | **`watch --backend jit` branché aussi** (fichier unique, FileId 0 ; bug de débordement de `range_of` trouvé et corrigé, oracle dédié). Hors périmètre V1 (définition V1-T2) : réutiliser les corps situés **après** le premier changement (renumérotation des faits) ; après une vérification en erreur, la suivante est complète ; gain mesuré modeste | Revue humaine |
| T14 | `PARTIAL` | **2026-12-20 (décisions du responsable, aucun statut changé)** : types opaques du runtime admis dans l'IR via des handles de la table hôte, refusés sous `effects(rt)` (DEC-1220-1) ; lot dédié aux tranches `[T]` (DEC-1220-2) — [décisions](../decision/DECISIONS-2026-12-20.md) ; **2026-12-20 (`TESTED`, `Vec::as_slice` partiel)** : IR/JIT/interpréteur gardent le handle emprunté, `slice::len`/`is_empty`/indexation bornée ; recensement **143 → 145/163** ; puis spécialisation des arguments `&[T; N] → &[T]` sans copie (**146/163**, DSP hors ligne) — [rapport](../reports/T14-SLICES-2026-12-20.md) ; **2026-12-08 (`TESTED`, `math::sum_i64`, D6)** : somme exacte `&Vec<i64> -> i128` (STD-6.9) — publication parallèle (threads à portée limitée) ; en développement, `HostOpCall` typé `Vec<i64> -> i128` dans `ravum-std-host-2`, aucun thread dans l'IR (D6, PR #310 ; le résultat ne dépend ni de l'hôte ni du découpage) ; trois moteurs octet pour octet, y compris au-delà de `i64` et 300 000 valeurs ; **2026-12-08 (correction de sûreté, propriété)** : le champ `message` de l'`Error` du prélude était lu par l'analyse de propriété comme de type inconnu, donc Copy — un **double déplacement de `e.message` était accepté** et le compilateur de débogage refusait de générer `ledger` ; corrigé (`own/state.rs::field_type`, même règle que le typage) ; deux cas de conformance (compile-fail `E-OWN-DOUBLE-MOVE`, run-pass dont une fonction jamais appelée), vérifiés rouges sans la correction ; conformance **854 / 852 pass** ; **2026-12-06 (décisions du responsable)** : ADR-010 **ratifié** (`ACCEPTED`, preuves mesurées jointes à l'ADR) — condition nécessaire de T14 levée, **pas suffisante** ; UI-D30 tranché (table d'opérations seul mécanisme, threads option 1, table par application), `assert_eq` option A, libm admise sans garantie bit à bit — [décisions](../decision/DECISIONS-2026-12-06.md) ; **2026-12-07 (`TESTED`, `process::exit`)** : IR **1.22**, terminateur `Term::Exit(i32)` → `RunOutcome::Exit` ; trois moteurs : même sortie arrêtée au même point, statut POSIX 8 bits de la voie `rustc` (STD-5.4 : 256 → 0, -1 → 255) ; refusé dans une entrée temps réel (INV-05) ; recensement **139 → 140/162** ; **2026-12-06 (`TESTED`, hôte standard)** : `std::env`/`std::fs`/`io::read_line` abaissés vers la table `ravum-std-host-1` ; interpréteur + `StdHost` = `rustc` octet pour octet ; JIT refuse nominativement (lot c) ; recensement **131 → 139/162** — [rapport](../reports/T14-STD-HOST-2026-12-06.md) ; **2026-12-06 (`TESTED`, `assert_eq` D2)** : abaissé sans nouvelle instruction (note + `TrapLocated`), texte STD-8.3 identique sur les trois moteurs ; **défaut `rustc` corrigé** (format `Debug` au lieu de §12) ; recensement **130 → 131/162** — [rapport](../reports/T14-ASSERT-EQ-D2-2026-12-06.md) ; **2026-12-06 (`TESTED`, libm D5)** : IR **1.21**, `sin`/`cos`/`tan`/`exp`/`ln`/`log10`/`pow`/`powf` admises sans garantie bit à bit (MACH-5.4 amendée) — interpréteur = JIT bit à bit (évaluation unique), `rustc` à ≤ 4 ULP déclarés (0 mesuré) ; recensement **127 → 130/162** — [rapport](../reports/T14-LIBM-D5-2026-12-06.md) ; **2026-12-06 (`TESTED`, appels hôte lot a)** : IR 1.20, table d'opérations hôte + `HostOpCall` (interpréteur seulement, JIT refuse nominativement) — PR #294 ; **2026-12-01 (défaut voie `rustc`, STD-6.5)** : sur l’égalité `+0.0`/`-0.0`, la voie de publication rend le récepteur (`min(+0,-0) = +0`, `max(-0,+0) = -0`) alors que STD-6.5 (MUST) exige `-0`/`+0` ; l’interpréteur et le JIT sont conformes — `f64::min`/`max` restent refusés par l’IR (STD-12.3) tant que la parité n’est pas rétablie, les deux corrections devant être livrées ensemble — [constats](../reports/SPEC-FINDINGS-2026-12-01.md) ; **2026-12-01 (constats spec)** : `math::pow`/`sin`/`cos`/`f64::powf` sont fournis par la voie `rustc` (STD-6.6, MUST) et refusés par l’IR (MACH-5.4) — asymétrie publication/développement à documenter dans la spec ; l’exemple NÉGATIF de §6 utilise `math::sin`, pourtant listé comme fourni ; `for k in &m` est accepté par le vérificateur et refusé par l’IR alors que STD-20.4 ne définit que `(k, v)` — trois décisions du responsable, aucun statut changé — [constats](../reports/SPEC-FINDINGS-2026-12-01.md) ; **2026-12-01 (`TESTED`, `Vec::clear`)** : IR **1.19**, `HeapOp::VecClear` (STD-10.3, MUST jusqu’ici refusée par l’IR) — vidage en place, longueur 0, **aucun effet `alloc`** revendiqué et module avec entrée temps réel toujours refusé (INV-05) ; oracle interpréteur/JIT/`rustc` octet pour octet (clone antérieur intact, double `clear`, vecteur vide) ; recensement inchangé à **127/162** ; fossé trouvé par sondage systématique des API non hôte de la spec — [rapport](../reports/T14-VEC-CLEAR-2026-12-01.md) ; **2026-12-01 (`TESTED`, `to_lowercase`/`to_uppercase`)** : IR **1.18**, `HeapOp::StrToLower`/`StrToUpper` (STD-9.6, exigence MUST jusqu’ici refusée par l’IR alors que le vérificateur et la voie `rustc` la fournissaient) ; oracle interpréteur/JIT/`rustc` octet pour octet (`ß` → `SS`, `µ` → `Μ`, `İ` → `i` + point combinant, sigma final, `é😀`), récepteur inchangé (STD-9.1) ; recensement inchangé à **127/162** (aucun cas du corpus) ; test existant `string_methods_outside_the_ir_are_unsupported` **conservé avec une exigence augmentée** (liste fermée STD-9.11 épinglée) — [rapport](../reports/T14-TEXT-CASE-2026-12-01.md) ; **2026-12-01 (tableau des décisions)** : les 35 refus restants sont classés par décision qui les débloque (UI-D30 = 26, `assert_eq` = 1, périmètre `[f64]` = 2, `extern` = 3, libm = 3) — [tableau](../reports/T14-T15-DECISION-BOARD-2026-12-01.md) ; **2026-12-01 (`TESTED`, `lines`)** : `String::lines` / `str::lines` s’abaissent via `StrSplit` + parcours + `VecPop`, règle CR exacte de `str::lines` (un `\r` final sans saut de ligne appartient à la ligne) — **aucune instruction ni version d’IR ajoutée** ; oracle interpréteur/JIT/`rustc` octet pour octet (texte vide, `\n` seul, CRLF, ligne vide interne, Unicode) ; recensement inchangé à **127/162** (le cas du corpus refuse désormais plus loin, sur `std::fs::exists`, E/S hôte par conception) — [rapport](../reports/T14-LINES-2026-12-01.md) ; **2026-12-01 (`TESTED`, `contains`)** : `String::contains` / `str::contains` s’abaissent via l’opcode de recherche partagé `StrFind` — **aucune instruction ni version d’IR ajoutée** ; oracle interpréteur/JIT/`rustc` octet pour octet (aiguille vide, absente, Unicode, plus longue que la botte, aiguille à l’exécution) ; recensement inchangé à **127/162** car le seul cas du corpus qui l’utilisait refuse désormais plus loin, sur `String::lines()` — [rapport](../reports/T14-CONTAINS-2026-12-01.md) ; **2026-12-01 (`TESTED`, emprunts de texte)** : `Vec<&str>` / `Vec<&String>`, payload d’enum `&str` et emprunt d’emprunt (`match &s { y => *y }`) s’abaissent — un mot-handle n’est jamais une adresse (deux endroits de `lower.rs`, aucune instruction ni version d’IR ajoutée) ; recensement **126 → 127/162**, oracle interpréteur/JIT octet pour octet, invariant structurel « aucun `Load`/`Store` à travers un handle », index hors bornes qui déclenche un trap — [rapport](../reports/T14-STATIC-TEXT-BORROWS-2026-12-01.md) ; **2026-11-30 (`TESTED`, `assert` localisé)** : IR **1.17**, `Term::TrapLocated { kind, file, line, col }` — les coordonnées voyagent dans le module, publication / interpréteur / JIT impriment le texte STD-8.1 identique (`panic: assertion failed: file:line:col`), oracle trois moteurs ; la publication corrige au passage une divergence spec/implémentation de longue date (`assertion failed at file:line`) désormais conforme à STD-8.1/8.3 ; recensement **125 → 126/162** — [PR #274](https://github.com/Rwanbt/Ravum/pull/274) ; **2026-11-29 (`TESTED`, `trim`)** : IR 1.13, sans mutation du récepteur et oracle trois moteurs — [rapport](../reports/T14-TRIM-2026-11-29.md) ; **2026-11-29 (`TESTED`, motifs de chaîne)** : comparaison du contenu dans `match` — [rapport](../reports/T14-STRING-PATTERNS-2026-11-29.md) ; **2026-11-29 (`TESTED`, bornes fixes)** : terminateur `TrapBounds` (V2-G8), oracle ciblé à trois moteurs — [rapport](../reports/T14-ARRAY-BOUNDS-2026-11-29.md) ; **2026-11-29 (`TESTED`, tableaux d’agrégats dans `Vec`)** : projections imbriquées et indices dynamiques vérifiés — [rapport](../reports/T14-VEC-ARRAY-AGGREGATES-2026-11-29.md) ; **2026-11-29 (`TESTED`, bornes fixes)** : terminateur `TrapBounds` (V2-G8), oracle ciblé à trois moteurs — [rapport](../reports/T14-ARRAY-BOUNDS-2026-11-29.md) ; **2026-11-29 (`TESTED`, parsing strict)** : IR **1.12**, `parse_i64`/`parse_f64` selon STD-7, recensement **122 → 124/161** — [rapport](../reports/T14-STRICT-PARSING-2026-11-29.md) ; **2026-11-28 (`TESTED`, lot `replace`)**: IR **1.11**, `String::replace`/`str::replace`, occurrences non chevauchantes et motif vide Unicode, validation/refus temps réel, recensement **121 → 122/161**, oracle rustc octet pour octet — [rapport](../reports/T14-REPLACE-2026-11-28.md) ; **2026-11-28 (`TESTED`, lot `i128/u128`)** : IR **1.10**, scalaires/agrégats fixes 128 bits, opérations/casts/impression exacts, validation typée renforcée, refus explicites des mots de tas larges ; recensement **120 → 121/161**, différentiel **4 658 programmes / 296 traps / 0 divergence** et oracle rustc octet pour octet — [rapport](../reports/T14-I128-2026-11-28.md) ; **2026-11-28 (`TESTED`)** : IR 1.9 (`char`), `Option::ok_or`/`Result::ok`/`err`, modules, abaissement **par point d'entrée** (`lower_for` : seul ce que l'entrée atteint doit être couvert, refus nommant la fonction), `watch --backend jit` sur paquets à modules (recompilation des seules fonctions modifiées) ; recensement 116 → 120/161 — [rapport](../reports/T14-COVERAGE-2026-11-28.md) ; **2026-11-23 (`TESTED`)** : `for` sur `Vec`, `Result`/`Error`/`unwrap`, `main -> Result`, références vers scalaires, enums non `Copy` et génériques, `Vec` d'enums, `&mut v[i]`, `clone` de `Vec` de structs, tableaux dans un élément ; oracle `ir_corpus_oracle` (interpréteur = JIT = sortie attendue de la voie `rustc` sur tout programme abaissé) — [rapport](../reports/V2-L2-ir-corpus.md) ; **2026-11-19** : IR **v1.1** (`ravum-ir-1.1`) : scalaires + mémoire explicite (`Ptr`, emplacements de pile, `Load`/`Store`, `PtrAdd`) pour structs/tuples/tableaux `Copy`, `&`/`&mut` vers la mémoire, retours d'agrégats par adresse, bornes vérifiées ; schéma de `struct State` = `reload::schema` (HR-1.1) ; **2 consommateurs** (interpréteur, JIT) ; machine indépendante : corpus **44/59 identiques**, **300/300** programmes agrégats générés identiques, 0 divergence ; **IR v1.2** (`ravum-ir-1.2`) : méthodes `abs`, `wrapping_*`, `saturating_*`, `f64::{abs,sqrt,floor,ceil}`, **8 058/8 058** programmes aux bornes identiques à la machine ; enums `Copy`, `Option`, `match`, `checked_*` (**3 775** + **614** programmes identiques à la machine, 614 à champs nommés natif = interpréteur) ; `io::print*` de littéraux et de scalaires (sortie identique à la voie `rustc`) ; `math::*` STD-6.3/6.5 (817 programmes) et `Option::is_some/is_none/unwrap_or` ; méthodes utilisateur (`impl` non générique, identiques à la voie `rustc`), `const` ; 2ᵉ bug de la machine corrigé (motif `IDENT`, G-6.38/G-6.41) ; **IR v1.3** : `Result`, `?`, fonctions génériques (monomorphisation), `String` et `Vec<T>` sur un tas d'exécution (sortie identique à `rustc`) ; corpus **55/61** ; bug de la machine corrigé (`saturating_sub` non signé) — [rapport](../reports/T14-T15-IR-AND-JIT.md)  ; **2026-11-23** (`TESTED`) : structs génériques et `Vec` de structs/tuples (interpréteur = JIT = voie `rustc`) — [rapport](../reports/V2-L2-ir-corpus.md) | Ni E/S hôte dans l'IR (par conception), ni mots de tas 128 bits (`Vec`/`Map`/`Arena`), ni État DSP exigeant un alignement > 8, ni constantes sémantiques `u128` au-dessus de `i128::MAX`, libm, certaines méthodes de chaîne ; ni tableau d'agrégats dans un élément de `Vec` ; `assert_eq` (il demande de convertir un scalaire en texte dans l'IR, capacité qui n'existe pas encore — décision attendue) ; tas libéré en fin d'exécution ; ADR-010 ratifié le 2026-12-06 mais T14 reste `PARTIAL` | Implémentation (V1) |
| T15 | `PASS (V3)` | **2026-12-23 (`PASS (V3)`, DEC-1223-11)** : trois critères re-mesurés, preuves `TESTED`, sans audit externe ([rapport](../reports/T15-QUALIFICATION-2026-12-23.md)) ; limites : réseau, délais et hot swap non couverts par des programmes générés, certaines combinaisons refusées par le JIT, `unsafe` non audité ; **2026-12-20 (`TESTED`, `Vec::as_slice` partiel)** : JIT/interpréteur concordent sur valeur et trap hors bornes ; build conformance Rust vérifié (**328/328**) ; puis parité sur les tableaux transmis par emprunt et leur trap hors bornes — [rapport](../reports/T14-SLICES-2026-12-20.md) ; **2026-12-08 (`TESTED`, `ledger` sur le JIT)** : copie hors `dev` (`parallel_total` → `math::sum_i64`, entrée de mesure `check()`) — 58 fonctions compilées, rapport identique octet pour octet à `sample.expected` ; 6 éditions d'une ligne de `money::format` : **1 fonction recompilée, 57 réutilisées**, ≈ 150 ms (analyse 120–123 ms + JIT 28–29 ms) contre 824–855 ms de reconstruction `rustc` (compilateur debug, charge observée seulement en fin de campagne) ; campagne complémentaire `HostCall` : état borné conservé sur 6 éditions, 1 fonction recompilée / 57 réutilisées, 164–204 ms écriture→adoption hors watcher ; état original `Vec<String>` non pris en charge — [rapport](../reports/LEDGER-JIT-HOT-2026-12-08.md) ; **2026-12-07 (`TESTED`, hôte au moteur à chaud)** : une entrée à la demande (`main`, `check`) exécute les opérations hôte avec l'hôte de l'éditeur (`RtRunner::run_nullary_with_host`, table vérifiée avant exécution) ; `watch --backend jit` fournit l'hôte standard (une édition atteignant `env::args` s'exécute au lieu d'être refusée) ; entrées temps réel/UI : refus nominatif maintenu (INV-05) — PR suivante de #299 ; **2026-12-06 (`TESTED`, opérations hôte au JIT)** : `HostOpCall` compilé par Cranelift, `Compiled::run_with_host` (même contrat que l'interpréteur) ; trois moteurs octet pour octet sur `std::env`/`std::fs` ; moteur à chaud encore sans hôte (refus nominatif) — [rapport](../reports/T15-HOST-OPS-JIT-2026-12-06.md) ; **2026-12-01 (`TESTED`, `Vec::clear`)** : interpréteur = JIT = voie `rustc` (IR 1.19) ; refus conservatif INV-05 vérifié quand le module touche le tas — [rapport](../reports/T14-VEC-CLEAR-2026-12-01.md) ; **2026-12-01 (`TESTED`, `to_lowercase`/`to_uppercase`)** : interpréteur = JIT = voie `rustc` sur les mappings de casse (IR 1.18, deux opérations de tas additives) — [rapport](../reports/T14-TEXT-CASE-2026-12-01.md) ; **2026-12-01 (`TESTED`, `lines`)** : interpréteur = JIT = voie `rustc` sur `lines` (aucune instruction nouvelle, IR 1.17 inchangée) — [rapport](../reports/T14-LINES-2026-12-01.md) ; **2026-12-01 (`TESTED`, `contains`)** : interpréteur = JIT = voie `rustc` sur `contains` (opcode partagé, aucune instruction nouvelle, IR 1.17 inchangée) — [rapport](../reports/T14-CONTAINS-2026-12-01.md) ; **2026-12-01 (`TESTED`, emprunts de texte)** : interpréteur = JIT octet pour octet sur `Vec<&str>`, payload d’enum `&str` et `match &s { y => *y }` ; refus fail-closed d’un `Load` à travers un handle, trap hors bornes dans les deux moteurs — [rapport](../reports/T14-STATIC-TEXT-BORROWS-2026-12-01.md) ; **2026-11-29 (`TESTED`, `trim`)** : opcode de tas partagé et refus temps réel — [rapport](../reports/T14-TRIM-2026-11-29.md) ; **2026-11-29 (`TESTED`, motifs de chaîne)** : oracle à trois moteurs sur les motifs vides et Unicode — [rapport](../reports/T14-STRING-PATTERNS-2026-11-29.md) ; **2026-11-29 (`TESTED`, bornes fixes)** : parité JIT/interpréteur/rustc pour les accès limites et le diagnostic hors bornes — [rapport](../reports/T14-ARRAY-BOUNDS-2026-11-29.md) ; **2026-11-29 (`TESTED`, tableaux d’agrégats dans `Vec`)** : oracle rustc/interpréteur/JIT et recopie après emprunt — [rapport](../reports/T14-VEC-ARRAY-AGGREGATES-2026-11-29.md) ; **2026-11-29 (`TESTED`, bornes fixes)** : parité JIT/interpréteur/rustc pour les accès limites et le diagnostic hors bornes — [rapport](../reports/T14-ARRAY-BOUNDS-2026-11-29.md) ; **2026-11-29 (`TESTED`, parsing strict)** : oracle publication/interpréteur/JIT octet pour octet, IR mal typée et temps réel refusés — [rapport](../reports/T14-STRICT-PARSING-2026-11-29.md) ; **2026-11-28 (`TESTED`, lot `replace`)**: opcode hôte 71, tas partagé, refus fail-closed et oracle rustc — [rapport](../reports/T14-REPLACE-2026-11-28.md) ; **2026-11-28 (`TESTED`, lot `i128/u128`)** : ABI paire 64 bits, constantes/zéros/traps 128 bits, helpers hôtes exacts pour multiplication/division/conversions, retours larges ; **4 658 programmes / 296 traps / 0 divergence** — [rapport](../reports/T14-I128-2026-11-28.md) ; **2026-11-19** : backend natif Cranelift 0.116 en processus (`ravum-lang-jit`) ; oracle différentiel 1 805 programmes générés + 42 du corpus, 0 divergence (natif = interpréteur = machine) ; build 100 fonctions ~17 ms vs ~370 ms par `rustc` (≈ ×21), 800 fonctions ~150 ms vs ~725 ms (≈ ×4,8) — [rapport](../reports/T14-T15-IR-AND-JIT.md) | Même sous-ensemble que T14 ; licence Cranelift décidée V1-L1 ; sites `unsafe` #7/7b/7c/7d/7e non audités par un humain ; pas de validation de traduction formelle (ADR-018) | Audit externe souhaitable, non bloquant |
| T16 | `PASS (V1)` | **`PASS (V1)` par décision du responsable (V1-G2, 2026-11-20) : preuves `TESTED`, aucun audit externe.** **2026-11-19** : hot swap **par fonction** en processus sur le backend natif (`ravum-lang-jit::hot`) : table d'indirection, seule la fonction modifiée est recompilée, publication à un point sûr par boîte aux lettres atomique, refus fail-closed (signature d'entrée), retour à la version précédente sur trap (HR-1.5) ; 20 éditions sous un thread « audio » (blocs de 64 à 48 kHz) : **0 allocation / 0 libération** au thread temps réel, édition→activation **p95 ≈ 2,9 ms** (release), code ancien récupéré (≤ 3 modules) — [rapport](../reports/T16-NATIVE-HOT-SWAP.md). Côté `rustc` : `RFC-E11-HOT-RELOAD`/`RFC-E11-DSP-BLOCK` (autre session) | **Bloc DSP avec état** (`struct State`, `init`, `process_sample(&mut State, f32)`) : sortie bit à bit = interpréteur = Rust de référence, état conservé au remplacement, schéma changé refusé (HR-1.3), écriture partielle annulée sur trap (HR-1.5), 0 alloc, p95 ≈ 1,4 ms — [rapport](../reports/T16-NATIVE-HOT-SWAP.md) §7. **`migrate` (HR-1.7) côté éditeur** (décision V1-M1) : état migré bit à bit, trap dans `migrate` → refus, retour arrière vers l'ancien schéma, 0 alloc au thread temps réel, écart instantané→adoption mesuré 1 bloc (§9). **Hôte audio** (V1-A1, 2026-11-20) : crate `ravum-lang-audio`, trait `Processor` (implémenté par `RtRunner`, point sûr = début de bloc), hôte **WAV** hors ligne testé (sortie = appels par échantillon, version publiée entre deux blocs adoptée au bloc suivant, trap rattrapé, **0 allocation** dans `process`, contrôle négatif), hôte **`cpal`** derrière la feature `cpal` (désactivée par défaut) **`TESTED` sur périphérique réel (V1-A2)** : flux f32 stéréo à 44,1 kHz, deux notes entendues sans craquement ni coupure perceptibles, générations 1 → 2 observées, 0 allocation Rust dans `RtRunner::process` sur 746 blocs — [rapport](../reports/V1-AUDIO-HOST.md). Restent : CLI : `ravum-lang watch --backend jit` (§8 du rapport) ; sites `unsafe` #7b/#8/#9 : **revue interne** (2026-11-20, `UNSAFE-INVENTORY.md`) et test adversarial publication/libération concurrentes (0 valeur invalide, aucun crash), **pas d'audit externe** ; **budget temps réel** (§10 du rapport) : coût par appel borné (`RT_FUEL`, carburant aux entrées de fonction, garde de pile), édition qui boucle 2,34 s → ≤ 0,45 ms, 160 000 blocs mesurés : travail max 174 µs pour 1,333 ms d'échéance, 0 dépassement dû au code ; l'ordonnancement RT de l'OS reste hors de Ravum (non revendiqué) ; **priorité RT du thread de rappel** (V1-A3) : feature `rt-priority` (désactivée par défaut, MPL-2.0 autorisée V1-L2), promotion unique au premier rappel, `CpalHost::rt_status()` — **`TESTED`** sur périphérique Linux : `cpal_alsa_out` observé en `SCHED_RR` priorité 10 au repos et sous charge (TS avec `cpal` seul), deux essais sous charge sans craquement ni coupure perceptible, aucune garantie hard-RT ([rapport](../reports/V1-AUDIO-HOST.md#priorité-temps-réel-feature-rt-priority-v1-a3)) | Implémentation (V1) |
| T17 | `PASS (V2)` | **2026-11-23 (`PASS (V2)`, décision du responsable du 2026-11-23)** : profil `det` complet : ordonnancement par seed, interblocage arrêté avec sa seed, `test --seeds`, `--record`/`--replay` des E/S réseau (formes async comprises), divergence refusée (`det_run.rs`). **2026-11-22 (V2, PR #203, `TESTED`) : profil `det`/DetIo (RFC-DETERMINISTIC-PROFILE-1 ACCEPTED) : `--record`/`--replay` journalisent le réseau, formes async comprises ; en-tête lié à l'identité de build (DET-13 amendée) ; divergence détectée et refusée (`crates/ravum-lang-cli/tests/det_run.rs`).** **2026-11-19 étape 1** : replay déterministe d'une session de hot swap sur le backend natif (`ravum-lang-jit::replay`) : session réelle sur thread temps réel (20 éditions, dont un trap avec retour arrière) rejouée **bit à bit**, **101/101** digests identiques, refus identiques au direct — [rapport](../reports/T17-STEP1-HOT-SESSION-REPLAY.md) | — | — |
| T18 | `PASS (V1)` | **`PASS (V1)` par décision du responsable (V1-G1, 2026-11-20) : vérifié à l'exécution, preuves `TESTED`, aucune preuve statique, aucun audit externe.** **2026-11-19** : contrats `requires`/`ensures` **vérifiés à l'exécution** ([RFC-CONTRACTS-1](../rfc/RFC-CONTRACTS-1.md), `PROPOSED`, décision V1-C1) sur la voie `rustc` **et** le JIT : même message `contract violated: requires|ensures <clause>`, sortie identique ; `ensures` lit les paramètres à l'entrée ; refus CON-1/2/3/7 testés ; 6 cas de conformance ; statut `TESTED`, aucun `PROVED` ; RFC-CONTRACTS-1 **ratifiée** (V1-C2) ; **2026-11-20** : **invariants de struct** `struct S { .. } invariant <expr>` ([RFC-INVARIANTS-1](../rfc/RFC-INVARIANTS-1.md), **ratifiée** V1-C5, décision V1-C4) vérifiés à chaque littéral et à la sortie de chaque méthode `&mut self`, voie `rustc` et JIT (même message, oracle), refus `rt`/générique/nom réservé ; **écritures de champ hors méthodes refusées** (`E-CON-FIELD-WRITE`, INV-9, V1-C6) ; 9 cas de conformance ; `TESTED` | Aucune preuve statique (hors V1, décision V1-C1) ; JIT limité aux structs `Copy` ; clauses limitées aux paramètres `Copy` | Revue humaine |
| T19 | `PASS (V1)` | **`PASS (V1)` par décision du responsable (V1-G1, 2026-11-20) : vérifié à l'exécution, preuves `TESTED`, aucune preuve statique, aucun audit externe.** Diagnostics JSON à codes stables ; **2026-11-19** : chaîne **contrat → test → échec** : `check --json` liste chaque clause avec un id stable sans numéro de ligne (`div#requires.0`, ADR-040), sa position, les `test fn` qui l'atteignent (graphe d'appels) et `verification: runtime-checked` ; `test --json` donne le message d'échec et `violated_contracts` (toutes les clauses candidates, aucune devinée) ; champs additifs, `schema_version` inchangé ; **`check --sarif`** (SARIF 2.1.0 : un résultat par diagnostic, règles = codes stables, contrats dans le sac de propriétés) ; **2026-11-20** : **contre-exemple observé** (non minimisé) dans le message de violation (amendement 1 de RFC-CONTRACTS-1, V1-C3) : `contract violated: requires b != 0 (a = 1, b = 0)`, valeurs scalaires et chaînes, même texte sur `rustc`, JIT et interpréteur (IR v1.4 `Stream::Note`) ; texte de clause normalisé par jetons (stable sous `fmt`) ; invariants listés `S#invariant.n` ; **SARIF validé contre le schéma officiel OASIS 2.1.0** (vendu, sha256 `c3b4bb2d…`) : 0 erreur avec et sans diagnostics d'erreur, contrôle négatif rejeté (`python3 tools/sarif/validate.py`) | Pas de lien vers des preuves (aucune preuve statique) ni vers le binaire ; contre-exemple observé, non minimisé — accepté comme suffisant (V1-C7) | Implémentation (V1) |

## 3. Détail par gate

### T0 — Fondations et sécurité du socle — `PASS`

Inchangé. Suites `overlay`, `git_publication`, `git_publication_crash`,
`journal_durability`, `cycle_integration`, `merge_strategies`,
`transient_verification` vertes, plus le scénario
`publication → snapshot → même fichier → publication`.

### T1 — Architecture du compilateur et bootstrap — `PARTIAL`

Voie B réellement utilisée par `build`/`run`/`test` ; voie A opérationnelle ;
parité A/B antérieure `MATCH` sur 4 programmes. **La voie C (backend natif
direct) est hors périmètre 1.0** (décision A3) : le gate est évalué sur « voies A
et B comparées, B retenue pour 1.0 ». Le verdict reste `PARTIAL` : ce changement
de formulation ne prouve rien de nouveau. Décision humaine D2.

### T2 — Spécification formelle — `PARTIAL` (dénominateur MUST ouvert)

Le tableau de la §2 fait foi : `PARTIAL`, parce que le critère `188/188`
FeatureIds ne mesure pas les **811 énoncés MUST** (467 atteignables, 344 non
mappés) — c'est la décision humaine **D10**, pas un défaut de tests. Passe de
traçabilité complète dans
[`docs/qualification/T2-FINDINGS.md`](../qualification/T2-FINDINGS.md).

- **188/188** règles tracées vers un cas ou une exemption déclarée et
  structurellement vérifiée ; **1 règle non testable** (`F-META-006`), exemptée
  dans [`tools/coverage_exemptions.json`](../../tools/coverage_exemptions.json)
  avec raison, référence normative, approbateur, date et condition de réexamen.
- **Aucun cas n'échoue** : les codes émis hors registre ont été alignés sur
  `diagnostics.md` §3 ; les codes légitimes ont été enregistrés, pas remplacés.
- **Aucun cas assoupli** : `expect_codes` vient de la spec, jamais de la sortie
  du compilateur.

### T3 — Frontend — `PASS`

Lexer/parser/AST réels, récupération, garde-fous, formateur idempotent, corpus
négatif, interfaces LSP effectives. Fuzz complet rejoué (249 054 entrées lexer /
parser, 100 000 itérations sema, 0 échec). Miri rejoué en CI Linux. Aucun code
hors registre ne subsiste.

### T4 — Sécurité mémoire, ownership, effets — `BLOCKED`

Le contrat exige un **auditeur humain indépendant**. Un audit mené par un autre
agent reste un audit interne. Dossier prêt pour l'auditeur :
[`docs/audit/AUDIT-BRIEF.md`](../audit/AUDIT-BRIEF.md).

### T5 — Codegen, ABI, exécution native — `PASS`

Binaires natifs réels Windows (smoke 43 PASS) et Linux (CI). Portée : Windows
x86-64 + Linux x86-64 sur le corpus et les exemples. Non revendiqué : ABI stable,
macOS, ARM, sanitizers.

### T6 — Runtime, stdlib, FFI — `PARTIAL`

`core/io/fs/string/vec/math`, FFI minimale scalaire (`extern "C"`, `unsafe`,
primitifs, effets `ffi`/`unsafe`, refus hors `unsafe`) ; frontière C-FFI-1 à
C-FFI-10 approuvée (D7, S4). Threads, réseau, async, temps réel dur explicitement
`UNSUPPORTED`.

### T7 — Environnement de développement — `PASS`

Extension réelle `tools/vscode-ravum`, LSP en stdio, 10 tests d'intégration dans
un VS Code réel, harnais stabilisé (budgets 300 s/180 s, barrière de
disponibilité LSP), 10/10 au repos et sous charge, job CI `vscode-e2e` vert.
Risque résiduel : flakiness E2E ordinaire, pas de couverture Windows/macOS du job.

### T8 — Compilation continue et hot reload — `PARTIAL`

`watch` recompile et redémarre ; pas de préservation d'état ; contrat
d'invalidation mesuré (36 éditions incrémentales). Le bloc DSP est reporté à la
1.1 (A2). T8 reste `PARTIAL`.

### T9 — Applications réelles `.rv` — `PARTIAL`

10 verticales exécutées, plus le service HTTP + SQLite `packages/http-notes`
(2026-11-19, D-19-8 ; `crates/ravum-lang-cli/tests/http_notes.rs`, Linux,
macOS et Windows). Bloc DSP `.rv` dans l'hôte réel : `tests/dsp_block.rs` ;
le vertical `examples/dsp-gain-iir` n'y est pas encore branché.

### T10 — Qualification intensive et audits — `PARTIAL`

Voir la [qualification du 23 décembre](../reports/T10-2026-12-23.md) pour les commandes, les SHA et les exclusions. La qualification du candidat final et l’audit externe restent ouverts.

### T11 — Performance, distribution, supply chain — `PARTIAL`

SBOM SPDX-2.3 reproductible, checksums, manifeste de provenance, licence
réconciliée, build bit-à-bit mesuré, reproductibilité sur deux runners
`ubuntu-latest` (même image, même toolchain), contrat d'installateur Linux,
mécanisme de signature OpenSSH qualifié. **Aucune clé de projet ni ancre de
confiance** : la custody reste D9. T11 reste `PARTIAL`.

### T12 — Dogfood, audit final, RC — `BLOCKED`

Dossier de RC interne complet. Absents : dogfooding par des agents n'ayant pas
développé le compilateur, et Go/No-Go humain. Verdict plafonné à
`CORE_RC_CANDIDATE`, jamais `RELEASED`.

## 4. Décisions humaines restantes

| ID | Sujet | État |
|---|---|---|
| D1 | Licence | **RÉSOLUE** : `MIT OR Apache-2.0` |
| D2 | Ratification des ADR / choix du backend | **PARTIELLE** : cible **production ready** actée ; ADR-001, 003, 010 et 017 `ACCEPTED` par le responsable, les autres `PROPOSED` |
| D3 | Fusion dans `main` et publication | **RÉSOLUE (2026-11-12)** : fusion sans release (PR #101 → `dev` `a2b8db5`, PR #104 → `main` `94f3ac4`) ; **aucun tag, aucune release, aucune signature** |
| D4 | Audit externe (T4/T10/T12) | **TRANCHÉE (2026-12-23)** : souhaitable, non bloquant (DEC-1223-10) ; aucun audit réalisé |
| D5 | Périmètre Tier 1 | **PARTIELLE** : Windows local + Linux CI ; macOS CI Tier 2 ajouté et vert |
| D6 | Périmètre des fonctionnalités universelles | **RÉSOLUE (2026-11-11)** : toute extension est une version 1.x ; A2/A3 (2026-11-14) précisent le périmètre 1.0 |
| D7 | Ratification de la frontière `unsafe`/FFI | **APPROUVÉE pour la frontière scalaire (2026-11-14, S4)** : `SAFETY.md` C-FFI-1 à 10 ; l'audit externe (D4) reste requis |
| D8 | Arbitrage des codes de diagnostic | **RÉSOLUE** : « tout code absent est interdit » |
| D9 | Custody de la clé de signature | **REPORTÉE** : procédure proposée [`KEY-CUSTODY.md`](../release/KEY-CUSTODY.md) |
| D10 | Dénominateur de la traçabilité MUST | **RÉSOLUE (2026-11-14, S5)** : objectif 100 % du code produit + mutation ciblée ; les 344 MUST non mappés sont une **dette tracée**, pas un blocage ; T2 reste `PARTIAL` |
| D12 | Disposition des divergences `check → build` | **RÉSOLUE (option (a))** : abaissement général par place, sans amendement de règle |
| D13 | Provenance de `&'static str` à travers les agrégats | **RÉSOLUE et IMPLÉMENTÉE (2026-11-12)** : la preuve (`RFC-D13-STATICITY.md` §6) |

## 5. Règles de mise à jour

- Un changement d'état exige une commande, une sortie et un SHA.
- Un test ignoré ou non exécuté n'est jamais compté comme réussi.
- Un `SKIP` lié à l'OS est exécuté sur l'autre plateforme avant d'être coché.
- Aucun `PASS` obtenu en modifiant la définition du gate.
- **Une exemption de couverture n'est valide que si elle est machine-lisible,
  justifiée, normativement référencée et révisable** (`tools/coverage_exemptions.json`,
  validé par `features_coverage.py --strict` et la CI). Une phrase dans un rapport
  n'exempte rien.
- **Un gate peut régresser** : une information nouvelle qui dégrade un état est un
  progrès de mesure, pas une régression de qualité.
- **Les sections datées sont des archives** : elles vont dans
  `docs/roadmap/archive/`, pas dans ce registre.
