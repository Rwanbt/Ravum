# Ravum Core 1.0 — état du langage (état courant + annexe historique)

> **Document de situation, pas un certificat.** Chaque chiffre est lié à une
> commande exécutée sur une machine et un SHA. Le registre canonique des gates
> est [`docs/roadmap/CORE-1.0-GATE-MATRIX.md`](../../roadmap/CORE-1.0-GATE-MATRIX.md) ;
> les chiffres de référence et les seuils de non-régression sont dans
> [`GOAL-BASELINE.md`](GOAL-BASELINE.md). Aucun `PROVED`, aucune maturité
> « production » n'est revendiquée.
>
> **Dernière mesure : 2026-11-15**, branche `goal/production-plan-2026-11-15`
> (E1, fermeture de la divergence `check → build`), Windows 11 x64,
> `rustc 1.95.0`. Les lignes workspace, conformance et MUST ont été rejouées
> dans cette passe ; la couverture et la mutation restent celles du 2026-11-14
> (campagne de fermeture) et ne sont pas rejouées ici. Les lignes smoke, Miri
> et LSP sans mention contraire datent des mesures T9/T3. Les chiffres de la
> **phase 0** (`c931fdf`) restent dans [`GOAL-BASELINE.md`](GOAL-BASELINE.md).
> L'historique des passes (du 2026-11-09 au 2026-11-14) est déplacé **tel quel**
> en annexe (§2) ; il n'a pas été réécrit et ses chiffres sont ceux de leur
> passe, pas ceux du HEAD.

## 1. État courant

### 1.1 Ce que dit la mesure (état au 2026-11-14)

| Mesure | Commande | Résultat exact |
|---|---|---|
| Workspace | `cargo test --workspace --no-fail-fast` | **124 groupes `test result` : 1 740 passés / 0 échec / 8 ignorés**, exit 0 |
| Workspace `--release` | `cargo test --workspace --all-targets --release -- --test-threads=2` | **non rejoué depuis le round 17** (`ed60f72`) : 100 groupes, 1 603 passés / 0 échec / 5 ignorés (2 tests debug-only) |
| `ravum-lang-sema` | `cargo test -p ravum-lang-sema own::tests::` | **74 tests de la passe** : 74 passés / 0 échec ; le crate complet est couvert par la ligne Workspace |
| Conformance | `cargo run -p ravum-conformance -- run --verify-build` | **503 cas : 502 PASS / 0 FAIL / 1 SKIP / 0 NOT_RUN** ; `build: perimeter=222 covered=222 verified=124 implicit=98 failed=0` ; `build_verified: true` ; exit 0 |
| Traçabilité MUST | `python tools/must_audit.py` | **811 MUST, 467 mappés, 344 non mappés** ; 188/188 FeatureIds |
| Smoke des exemples | `pwsh -File scripts/lang-smoke.ps1 -SkipBuild` | **43 PASS / 0 FAIL / 0 NOT_RUN**, exit 0 |
| Registre des codes | `python tools/registry_audit.py` | **108 enregistrés / 126 émis / 0 hors registre / 0 jamais émis**, exit 0 |
| Traçabilité stricte | `python tools/features_coverage.py --strict` | **188/188** règles satisfaites, 1 exemption justifiée (`F-META-006`), exit 0 |
| Contrats Python | `python -m unittest discover -s tools/tests` | **60 tests OK**, exit 0 |
| Formatage | `cargo fmt --all -- --check` | exit 0 |

**Note de comptage.** Les rapports antérieurs annoncent « 113 suites » pour le
workspace. La commande ci-dessus produit **102** groupes `test result` (un par
binaire de test, +1 depuis l'ajout des 25 tests loader) ; la phase 0 en
produisait 94 pour 1 574 tests. La méthode qui donne 113 n'est pas reproduite ;
l'écart est consigné dans `GOAL-BASELINE.md` §4.2 et aucun chiffre n'est
recopié sans sa commande.

### 1.3 Preuves ajoutées depuis la phase 0 (session GOAL)

| Preuve | Résultat | Détail |
|---|---|---|
| Oracle différentiel | **6 000 programmes nominaux (3 × 2 000), 0 divergence** ; cumul **46 200** exécutions de gabarits (nominal 30 000 + 6 000 + garde de places) | [`GOAL-CLOSING-CAMPAIGN-2026-11-14.md`](GOAL-CLOSING-CAMPAIGN-2026-11-14.md) §2 |
| Couverture sema+codegen | **90,44 / 89,88** ; produit **88,55 %** (1 557/13 598) ; `loader.rs` **83,46/86,70** (+4,61/+4,51 par 25 tests) ; seuils tenus (exit 0) | [`COVERAGE-100-OBJECTIVE.md`](../../qualification/COVERAGE-100-OBJECTIVE.md) §6 |
| Fuzz long | syntaxe 249 054 entrées / 0 échec ; sema **100 000 / 0 échec, 4 327/s** (rejoué à HEAD, `1b76926`) | [`FUZZ-MIRI-SEMA.md`](../../qualification/FUZZ-MIRI-SEMA.md) |
| LSP | analyse p95 **1,362 ms** (cache) ; bout en bout p95 **2,826 ms** (2 fichiers), **337,6 ms** debug et **163,5 ms** release à 5 110 lignes — cible 50 ms non tenue à cette échelle | [`LSP.md`](../../qualification/LSP.md) §7 |
| Miri | rejoué **vert en CI Linux** sur `e58ed35` (syntax + sema, 9 min 23) ; Windows partiel ; local absent | rapport `GOAL-CONSOLIDATION-2-REPORT.md` §7 |
| Mutation | rejouée en CI le 2026-11-14 (run 43622868110) : **219 / 180 / 30 / 9**, dont la première campagne `emit.rs` (36/30/6) ; 24 survivants historiques triés + 6 nouveaux triés (§12) | [`MUTATION-EQUIVALENCE.md`](../../qualification/MUTATION-EQUIVALENCE.md) §12 |
| Reproductibilité | Deux runners **distincts**, même digest `9b7f16cc…cdf` (run 43622599083) ; local Windows ≠ Linux reste documenté | [`REPRODUCIBILITY.md`](../../qualification/REPRODUCIBILITY.md) §« deux runners » |
| Performance | Alarme CI `check` verte, plafonds `p50 max(100 ms, ×3)` / `p95 max(500 ms, ×3)` (runs 43622599048 puis 43629691517 après correction) | [`PERFORMANCE.md`](../../qualification/PERFORMANCE.md) §5 |
| Sécurité `unsafe` | `forbid` sur 4 crates, `deny` + 2 `allow` inventoriés sur le CLI ; `tools/unsafe_audit.py` en CI (7 tests) | [`UNSAFE-INVENTORY.md`](../../ffi/UNSAFE-INVENTORY.md) |
| Qualification Linux | 7 jobs verts sur `878e212` (workspace, conformance, smoke, Miri, fuzz, installateur, wasm32) ; contrat installateur élargi ajouté le 2026-11-14 (CI) | rapport §4.5 et [`INSTALL-LINUX.md`](../../release/INSTALL-LINUX.md) |

Aucun de ces résultats n'est un `PROVED` ; ils sont liés à leur SHA et à leur
machine (ou au runner CI pour Linux/Miri/mutation).

### 1.2 Composants (état réel, sans chiffre non mesuré)

- `crates/ravum-lang-syntax` : lexer, AST, parser récursif descendant avec
  récupération, formateur. `NodeId` est un **`u64`** : 32 bits hauts `FileId`
  + 32 bits bas compteur **par fichier** (`parser.rs`), plafond 65 536 fichiers
  (T4, contrat non ratifié) ; les identifiants restent stables par fichier
  (vérifié en phase 6 du GOAL).
- `crates/ravum-lang-sema` : résolution de modules/visibilité, table builtins,
  typechecker, exhaustivité, effets transitifs et profils `core`/`pure`/`rt`,
  borrow checker conservateur (init, moves, move partiel, prêts, non-échappement,
  drop, provenance `&'static str`), faits typés (`CheckedProgram`), `OwnFacts`
  (usages et places, RFC-OWN-FACTS-1 ; positions possédées, consommations et
  identités de liaison, RFC-OWN-FACTS-2) et gate de traps du profil `rt`
  (RFC-RT-TRAPS-1).
- `crates/ravum-lang-codegen` : un fichier Rust autonome et auditable par
  programme, prélude sûr, `#![forbid(unsafe_code)]` **sans** `extern`, et
  `#![deny(unsafe_code)]` + `#[allow(unsafe_code)]` local au wrapper généré
  **avec** `extern` (FFI scalaire expérimentale) ; garde de cohérence des faits
  d'ownership en debug (étape B, projections comparées à la syntaxe).
- `crates/ravum-lang-cli` : `ravum-lang` (`init`, `check`, `build`, `run`,
  `watch`/`dev`, `test`, `fmt`, `lint`, `doc`, `cache`, `doctor`, `lsp`), loader
  de packages, JSON versionné (`schema_version: 1`), codes de sortie stables.
- `crates/ravum-lang-lsp` : serveur LSP réel sur stdio (diagnostics, hover,
  definition, references, rename, completion, symboles, formatage), partiel.
- `tools/conformance` + `conformance/` : harnais indépendant (std only) et
  corpus déclaratif, dont la vérification `check ⇒ build`.
- `spec/language/` : spécification **DRAFT**, non ratifiée ; les ADR restent
  `PROPOSED`.
- `examples/` : dix verticales `.rv` (dont FFI et DSP hors-ligne).

### 1.3 Gates (selon le registre, non re-mesurés dans cette phase)

Le registre du 2026-11-13 donne **4 PASS / 7 PARTIAL / 2 BLOCKED**. Les deux
`BLOCKED` sont **humains** : T4 (audit externe du borrow checker) et T12
(Go/No-Go). Aucun agent ne peut les lever. Les états et leurs preuves vivent
dans [`CORE-1.0-GATE-MATRIX.md`](../../roadmap/CORE-1.0-GATE-MATRIX.md) §2.

### 1.4 Limites structurelles à ne pas oublier

- La sûreté mémoire du code émis repose sur **`rustc` sous `forbid(unsafe_code)`**
  (voie B), pas sur une preuve formelle Ravum. Conséquence : Ravum ne peut pas
  accepter un programme que `rustc` refuse sur cette voie (voir design §1 mis à
  jour).
- Le modèle d'emprunt est volontairement conservateur (pas de références
  stockées/retournées en général, pas de lifetimes explicites).
- La FFI est scalaire et **expérimentale** ; les bibliothèques C appelées ne sont
  pas prouvées. Le profil `pure` la refuse.
- Le profil `pure` ne suit pas les traps intrinsèques (overflow, division, index) ;
  le profil `rt` ne les exclut pas encore (phase 5 du GOAL).
- Pas de backend natif direct (Cranelift gelé), pas de traits/closures/async/
  threads, hot reload du langage = redémarrage (pas encore de bloc DSP `.rv`).
- Une seule machine locale (Windows) ; Linux dépend de la CI, les autres cibles
  ne sont pas annoncées.

---

## 2. Annexe — historique des passes (déplacé tel quel, non mis à jour)

> Les sections ci-dessous sont reproduites **telles quelles** ; leurs chiffres sont ceux de leur passe. Le corps original commence par la mention « snapshot de travail ».

# Ravum Core 1.0 — état réel du langage (snapshot de travail)

> **Mise à jour lot couverture 1 — 2026-11-13.** Aucune ligne du compilateur
> changée : **neuf éléments de code mort supprimés** (aucun appelant vérifié par
> recherche sur tout le dépôt), tests de contrat ajoutés sur `facts.rs` et
> `builtins::type_from_str`, et **la façon de compter l'écart de couverture
> corrigée** — 201 des lignes « non couvertes » étaient du code de test, et cinq
> des « cibles » annoncées n'avaient aucun appelant. Mesures : **113 suites,
> 1574 passés / 0 échec / 2 ignorés** ; couverture **89,08 % lignes / 88,39 %
> régions** (sema + codegen), **86,41 % du seul code produit** (1 715 lignes
> restantes) ; `facts.rs` **100/100**, `builtins.rs` **100/98,42**,
> `types.rs` 100/98,10 ; **cinq seuils relevés, aucun abaissé**. Conformance
> **471 cas, 470 PASS / 0 FAIL / 1 SKIP**, build **202/202** (121 vérifiés,
> 81 implicites). D7 reste `OPEN`, `T2` reste `PARTIAL` (D10), gates
> **4 PASS / 7 PARTIAL / 2 BLOCKED**. Le bloc passe 11 ci-dessous est historique.

> **Mise à jour passe 11 — 2026-11-13.** Huit cas de conformance FFI ajoutés
> (RFC-D7 §5) sans toucher au compilateur : `rt` + FFI et propagation
> transitive des effets (**EFF-4.7**, **EFF-2.9**, jusqu'ici non testés),
> `char` et `&i32` refusés à la frontière, `bool` admis (compile-pass), `i64`
> traversant réellement via `llabs`, `extern` dans un `impl` refusé, pointeur
> brut refusé **dans** un bloc `unsafe`. Mesures : **471 cas, 470 PASS / 0 FAIL
> / 1 SKIP**, build **202/202** (121 vérifiés, 81 implicites, 0 échec),
> `build_verified: true`. Couverture re-mesurée : **88,54 % lignes / 87,81 %
> régions**, plan par fonction corrigé (`PRODUCTION-READINESS.md` §7 bis).
> D7 reste `OPEN`, `T2` reste `PARTIAL` (D10), gates **4 PASS / 7 PARTIAL /
> 2 BLOCKED**. Le bloc passe 10 ci-dessous est historique.

> **Mise à jour passe 10 — 2026-11-12.** **D13 implémentée** : `return a[1]`,
> `let s = a[1]`, `c.text`, payload de `match`, `Option::unwrap`, `str::as_str`
> statique et les copies locales à travers un appel sont acceptés **par
> preuve** (règle d'origine + règle de stockage,
> [`RFC-D13-STATICITY.md`](../../rfc/RFC-D13-STATICITY.md) §6) ; `String::as_str()`
> reste refusé. Deux divergences backend fermées : un `&str` imbriqué dans un
> paramètre est émis `&'static str` (sinon `rustc` `E0310` sur `return a[1]`),
> et `str::as_str` est abaissé en identité. Mesures : **113 suites,
> 1562 passés / 0 échec / 2 ignorés** ; conformance **463 cas, 462 PASS /
> 0 FAIL / 1 SKIP**, build vérifié **200/200** (120 vérifiés, 80 implicites,
> 0 échec), `build_verified: true`. Exemption `F-META-006` approuvée par le
> responsable (2026-11-12, réexamen 2027-02-12) : **188/188** reste valide.
> Couverture, reproductibilité, SBOM et mutation **non re-mesurés** dans cette
> passe. Registre **108 codes / 126 émis**, **MUST 463/807** (T2 `PARTIAL`,
> D10). Gates : **4 PASS / 7 PARTIAL / 2 BLOCKED**. **Aucune forme ouverte
> connue.**

> **Mise à jour passe 9 — 2026-11-11, commit `21cf7d4`.** Les **deux dernières
> variantes `check`-pass / `build`-fail connues** sont **fermées** : descentes de
> projection dans deux branches distinctes d'un `if`/`else`, et deux descentes
> dans un même bloc imbriqué. Le planificateur ancre désormais le déstructurage
> sur la plus ancienne instruction du bloc du binder qui contient une descente,
> au lieu d'exiger des instructions directes. **Aucune forme ouverte connue**
> (contre 2 à la passe 8) — `P0-A` est vert **sur son périmètre mesuré**, pas
> l'invariant général. Mesures : **113 suites, 1537 passés / 0 échec /
> 2 ignorés** ; conformance **456 cas, 455 PASS / 0 FAIL / 1 SKIP**, build
> vérifié **195/195** (120 vérifiés, 75 implicites, 0 échec),
> `build_verified: true` ; couverture, reproductibilité, SBOM et mutation
> **non re-mesurés** dans cette passe (aucune n'est affectée, aucune n'est
> revendiquée). Registre **108 codes / 126 émis**, FeatureIds **188/188**,
> **MUST 463/807** (T2 reste `PARTIAL`, D10). Gates : **4 PASS / 7 PARTIAL /
> 2 BLOCKED** (T4/T12 exigent l'audit externe et le Go/No-Go humains).
> **CI passe 9** : **14/14 verts sur `7665244`** (7 `push` + 7 `pull_request`), dont
> la CI Windows de qualification (`43087652812` : `cases=456`, `perimeter=195`,
> `verified=120`, `implicit=75`, `build_verified=True`). Le code mesuré est
> `21cf7d4` ; les commits de documentation ne changent rien aux chiffres.

> **Mise à jour passe 8 — 2026-11-11, commit `7696e2a`.** Les **six dernières
> formes `check`-pass / `build`-fail connues** sont fermées sauf deux variantes
> bruyantes : index dynamique imbriqué, racine non-place (`make()[i]`,
> `a[0].0[1]`, `self.items[0]`), plusieurs accès dans un bras de `match` en
> expression, récepteur builtin *by value* (`a[0].unwrap()`), descentes multiples
> sur des éléments différents, base relue après la descente. Il restait
> **deux variantes** (`E0508` bruyant, jamais de valeur fausse) : descentes dans
> deux branches distinctes, et deux descentes dans un même bloc imbriqué —
> **fermées en passe 9**. Mesures : **113 suites,
> 1536 passés / 0 échec / 2 ignorés** ; conformance **453 cas, 452 PASS / 0 FAIL
> / 1 SKIP**, build vérifié **192/192** (120 vérifiés, 72 implicites, 0 échec),
> `build_verified: true` ; couverture sema re-mesurée **88,94 % lignes / 88,46 %
> régions** (seuils tenus, aucun abaissé) ; reproductibilité bit-à-bit **PASS**
> (`847DF0D1…` en local, `C281A035…` sur le runner — le digest est propre à
> l'environnement) ; registre **108 codes / 126 émis / 0 écart** ; FeatureIds
> **188/188** ; **MUST 463/807** (T2 `PARTIAL`). Les cinq preuves lourdes
> (conformance Windows, repro, SBOM, provenance, installateur) sont désormais
> **rejouées par la CI** (`qualification-evidence.yml`, runs `43064500916` /
> `43064513146`, `success`). Côté documentation, une quarantaine d'affirmations
> fausses ont été corrigées dans `spec/` et `docs/`. Gates : **4 PASS / 7 PARTIAL
> / 2 BLOCKED** (T4/T12 exigent l'audit externe et le Go/No-Go humains).

> **Mise à jour passe 7 — 2026-11-11, commit `c6b4537`.** La CI, qui n'avait
> jamais tourné sur ces commits, est **verte 12/12** (Linux qualification, Windows
> build/tests/démos, gate contracts, coverage, impact, VS Code). Elle a révélé
> trois défauts d'honnêteté de **nos propres tests** — `cargo fmt` jamais exécuté,
> contrat d'`exit code` écrit depuis l'observation Windows seule (POSIX tronque à
> 8 bits avant le parent), course `try_wait`/`kill` dans le test de build
> interrompu — tous corrigés. Côté langage, **cinq formes `check`-pass /
> `build`-fail sont fermées** : chaîne d'index imbriquée `a[0][1]`, tableau derrière
> un champ/tuple `h.items[0]`/`t.0[0]`, liaison masquée par shadowing, récepteur
> `self` par valeur sur un élément (`a[0].take()`), payload de tableau dans un bras
> de `match` — cette dernière étant une régression interceptée par sondage
> systématique **avant** intégration. Mesures : **113 suites, 1530 passés / 0 échec
> / 2 ignorés** ; conformance **448 cas, 447 PASS / 0 FAIL / 1 SKIP**, build vérifié
> **187/187** (120 vérifiés, 67 implicites, 0 échec), `build_verified: true` ;
> sondage round-3 **47 programmes × 11 axes, 0 divergence** ; smoke **43/0/0** ;
> registre **108 codes / 126 émis / 0 écart** ; FeatureIds **188/188** ; **MUST
> 463/807** (T2 `PARTIAL`) ; **P0-A reste `PARTIAL`** : quatre formes de move
> restent ouvertes, bruyantes (E0508) et documentées. Gates : **4 PASS / 7 PARTIAL
> / 2 BLOCKED** (T4/T12 exigent l'audit externe et le Go/No-Go humains). Le corps
> et le tableau de gates ci-dessous restent l'instantané du **2026-11-09**
> (`1b7b4f1`) : le registre canonique est
> [`CORE-1.0-GATE-MATRIX.md`](../../roadmap/CORE-1.0-GATE-MATRIX.md).

> **Document de situation, pas un certificat.** Chaque chiffre est lié à une
> commande exécutée sur cette machine. Le registre canonique des gates est
> [`docs/roadmap/CORE-1.0-GATE-MATRIX.md`](../../roadmap/CORE-1.0-GATE-MATRIX.md).
> Aucun `PROVED`, aucune maturité « production ».
> Dernière mesure : 2026-11-09 (passe T2 de traçabilité + session VS Code),
> Windows 11 x86-64, rustc 1.95.0, branche `feat/lang-core-1.0-rc` @ `1b7b4f1`.
> Tests workspace : **1020 passés / 0 échec / 2 ignorés / 82 suites**. Smoke des
> exemples : **31 PASS / 0 FAIL** (`scripts/lang-smoke.ps1 -SkipBuild`, rejoué après les correctifs).
> Conformance : **269 cas, 252 PASS / 16 FAIL / 1 SKIP** — les 16 échecs restants
> sont des divergences spec ↔ implémentation, documentées et non assouplies
> ([`docs/qualification/T2-FINDINGS.md`](../../qualification/T2-FINDINGS.md)) ; six
> défauts frontend ont été corrigés dans le compilateur pendant la passe, et un cas neuf verrouille `min(-0.0, +0.0) = -0.0`.
> **T2 reste `FAIL`** (arbitrage humain D8 requis) et **T3 repasse à `PARTIAL`**.
> Licence : **`MIT OR Apache-2.0`** sur les 23 membres (SBOM reproductible à
> époque fixée : digest `21ee4d00…526db` sur deux runs identiques).
> **Serveur LSP réel** : 10 tests client bout en bout
> ([`docs/qualification/LSP.md`](../../qualification/LSP.md)), et **session VS Code
> réelle 10/10** ([`docs/qualification/VSCODE.md`](../../qualification/VSCODE.md)).
> **Linux rejoué sur le SHA final** (`c43dafd`, run
> [42692673526](https://github.com/Rwanbt/Ravum/actions/runs/42692673526)) :
> workspace **82 suites / 1015 PASS / 0 FAIL / 4 ignorés**, conformance
> **107 cas / 105 PASS / 0 FAIL / 2 SKIP** (cas Windows), smoke, installateur,
> WASI et **Miri (159 tests)** verts ; TSan explicitement `NOT_APPLICABLE`.

## 1. Ce qui fonctionne réellement (vérifié)

| Capacité | Commande | Résultat observé |
|---|---|---|
| Version/édition | `ravum-lang --version` | `ravum-lang 0.1.0 (edition core-1.0-draft.1)` |
| Diagnostic outillage | `ravum-lang doctor` | rustc 1.95.0 détecté, `parser=ready, checker=ready, codegen=ready`, verdict `ready` |
| Création de projet | `ravum-lang init <dir>` | `ravum.toml`, `src/main.rv`, `.gitignore` |
| Analyse | `ravum-lang check examples/hello --json` | exit 0, JSON `schema_version:1`, effets inférés (`main: io`) |
| Compilation native | `ravum-lang build examples/hello` | `.ravum/gen/main.rs` + `.ravum/bin/hello.exe` |
| Exécution | `ravum-lang run examples/hello` | `hello, ravum`, exit 0 |
| Récursion/casts | `ravum-lang build/run examples/fib` | `0 1 1 2 3 5 8 13 21 34 55` |
| Args + f64 + Result + `?` | `calculator 5 + 3` | `8` |
| Fichier + lignes + parse | `stats sample.txt` | `2.5` |
| Formatter | `ravum-lang fmt --check examples/hello` | 0 fichier à reformater, exit 0 |
| Échec typé JSON | `check --json` sur type mismatch | exit 1 + `E-TYP-MISMATCH` |
| Tests unitaires | `ravum-lang test examples/tests-demo` | `3 passed; 0 failed` (dont un test `-> Result`) |
| Conformance | `cargo run -p ravum-conformance -- run` | 107 cas, 106 PASS / 0 FAIL / 1 SKIP (voir §3) |
| FFI minimale | `ravum-lang run examples/ffi-abs` | `extern "C"` + `unsafe { }`, `abs(-42)` → `42` |
| Hot reload | `ravum-lang watch --run` | rebuild + redémarrage sur modification (v1→v2), échec non fatal |
| Cible WASM | `ravum-lang run --target wasm32-wasip1 examples/hello` | `hello, ravum` via Node WASI preview1 |
| **Serveur LSP** | `ravum-lang lsp` | JSON-RPC sur stdio ; diagnostics, hover, definition, references, rename, completion, symboles, formatage (**9 tests client réels**) |
| M5 | `scripts/m5-bench.ps1` | A/B parité MATCH sur 4 programmes, B +12 à +31 % de compilation, C `NOT_IMPLEMENTED` |

## 2. Composants livrés dans cette itération

- `crates/ravum-lang-syntax` : lexer, AST + `NodeId` globaux, parser récursif
  descendant (récupération, garde-fous profondeur/tokens), formateur idempotent
  préservant commentaires et lignes vides. **69 tests** ; fuzzing déterministe
  (249 054 entrées, 0 invariant violé après correctifs FZ-1/FZ-2).
- `crates/ravum-lang-sema` : résolution de modules/visibilité, table builtins
  (stdlib), typechecker, exhaustivité `match`, inférence d'effets transitive,
  profils `core`/`pure`/`rt`, **borrow checker conservateur** (init, moves,
  move partiel suivi, conflits de prêts, non-échappement, drop, provenance
  `&'static str` interprocédurale). **133 tests unitaires + 85 tests d'audit
  adversarial actifs + 5 tests FFI**.
- `crates/ravum-lang-codegen` : fichier Rust autonome et auditable
  (`#![forbid(unsafe_code)]` sans `extern`, `#![deny(unsafe_code)]` + allow
  local des wrappers avec FFI), prélude safe, runner de tests, déterminisme.
  **29 tests unitaires + 21 tests d'audit backend** (dont exécutions rustc
  réelles).
- `crates/ravum-lang-lsp` : **serveur de langage réel** (JSON-RPC 2.0 sur
  stdio, base protocol LSP, synchronisation incrémentale, diagnostics sur buffers
  non sauvegardés, hover, definition, references, rename, completion, document
  et workspace symbols, formatage). Le loader accepte des **overlays en mémoire**
  (`LoadOptions::overrides`) : le buffer est analysé sans jamais écrire le
  fichier de l'utilisateur. **9 tests client bout en bout** + tests unitaires de
  positions UTF-16 / URI / changements incrémentaux.
- `crates/ravum-lang-cli` : `ravum-lang` (`init`, `check`, `build`, `run`,
  `watch`/`dev`, `test`, `fmt`, `lint`, `doc`, `cache`, `doctor`, `lsp`,
  `--version`), cible `wasm32-wasip1`, loader de packages (`ravum.toml`,
  modules, lockfile/hash, dépendances locales, chemins validés), JSON stable.
  **57 tests** (14 unitaires + 43 intégration).
- `tools/conformance` + `conformance/` : harnais indépendant (std only) et
  **107 cas** déclaratifs (`compile-pass`, `compile-fail` à codes exacts,
  `run-pass`, `run-fail`, `fmt`, `cli`, sécurité, FFI, ownership).
- `spec/language/` : 15 documents DRAFT, mis à jour pour la frontière FFI
  (`extern "C"`, `unsafe`, effets `unsafe`/`ffi`, codes `E-FFI-TYPE`,
  `E-UNSAFE-CONTEXT`, `E-UNSUPPORTED-ABI`).
- `examples/` : hello, fib, calculator, file-tool, stats, dsp-gain-iir,
  package-demo (util+app), tests-demo, **ffi-abs**.
- Outillage de qualification : `scripts/install.{ps1,sh}` + manifeste SHA-256,
  `tools/sbom/sbom.mjs` (SPDX-2.3, 63 composants, déterministe),
  `scripts/lang-smoke.{ps1,sh}`, `.github/workflows/linux-qual.yml`,
  `docs/qualification/`, `docs/audit/`, `docs/release/`.

## 3. Conformance — chiffres bruts et honnêtes

Dernière exécution complète :
`cargo run -p ravum-conformance -- run --json target/conformance-final.json` →
**107 cas : 106 PASS, 0 FAIL, 1 SKIP, 0 NOT_RUN** (exit 0 ; le seul non-pass
est le cas Unix `skip_on: windows`, inapplicable sur l'hôte Windows).

Aucun FAIL n'est masqué. Le SKIP est un cas de sécurité dépendant des
privilèges de symlink, explicitement marqué `skip_on: windows` ; il sera
exécuté par le job Linux.

## 4. Tests, fuzz, Miri, audits (preuves liées à cet état)

| Campagne | Commande | Résultat exact |
|---|---|---|
| Workspace complet | `cargo test --workspace --all-targets -- --test-threads=2` | **1018 passés / 0 échec / 2 ignorés / 82 suites** (2026-11-09) |
| Client LSP bout en bout | `cargo test -p ravum-lang-cli --test lsp_client` | **9 passés / 0 échec** (initialize, diagnostics buffer non sauvegardé, édition incrémentale, hover, definition, references, rename, symboles/completion/formatage, méthode inconnue) |
| Conformance | `cargo run -p ravum-conformance -- run --json target/conformance-after-lsp.json` | **107 cas : 106 PASS, 0 FAIL, 1 SKIP** |
| Smoke | `pwsh -File scripts/lang-smoke.ps1 -SkipBuild` | **31 PASS / 0 FAIL / 0 NOT_RUN** |
| SBOM | `pwsh -File scripts/sbom.ps1` | 64 paquets, 170 relations, 23/23 membres `MIT OR Apache-2.0` |
| Fuzz lexer/parser (**antérieur**) | `RAVUM_FUZZ_COLLECT=1 RAVUM_FUZZ_ITERS=200000 cargo test -p ravum-lang-syntax --test fuzz_lex_parse -- --ignored` | 249 054 entrées, 5 216 641 tokens, **0 échec** — à rejouer sur le SHA final |
| Fuzz frontend sema (**antérieur**) | `RAVUM_FUZZ_ITERS=100000 cargo test -p ravum-lang-sema --test fuzz_check -- --ignored` | 120 300 itérations cumulées, **0 panic / 0 diagnostic vide / 0 non-déterminisme** — à rejouer |
| Miri (**antérieur**) | `MIRIFLAGS=-Zmiri-disable-isolation cargo +nightly miri test -p ravum-lang-syntax -p ravum-lang-sema --lib --tests` | **153 tests PASS** — à rejouer |
| Audit borrow checker (**antérieur**) | `cargo test -p ravum-lang-sema --test own_audit` | **85 passés / 0 échec** |
| Audit backend (**antérieur**) | `cargo test -p ravum-lang-codegen --test backend_audit` | **21 passés** |
| Installateur (**antérieur**) | `scripts/install.ps1 -Prefix <tmp>` | install/uninstall réels, hash manifeste = hash binaire |
| SBOM (**antérieur**) | `scripts/sbom.ps1` / `sbom.sh` | SPDX-2.3, déterministe, SHA-256 identique entre runs |

Les lignes marquées **antérieur** ne sont pas des preuves de cette session : elles
restent liées à un SHA plus ancien et doivent être rejouées avant tout `PASS`
(voir la [matrice](../../roadmap/CORE-1.0-GATE-MATRIX.md)).

## 5. Gates (état honnête)

| Gate | État | Preuve / limite |
|---|---|---|
| T0 | **PASS** | baseline 511/0/80 sur `5408d9b` ; 4 défauts P0 corrigés, 208 tests ; workspace final 993/0 |
| T1 | **PARTIAL** | chaîne B réelle (`check→build→run`) ; M5 A/B mesuré et parité MATCH ; **C `NOT_IMPLEMENTED`**, décision non ratifiée |
| T2 | **PARTIAL** | spec DRAFT 15 fichiers + conformance 106/107 (1 skip OS) ; `features.md` : 188 règles dont 99 tracées vers un cas, **92 sans référence de test** ; aucun PASS revendiqué |
| T3 | **PARTIAL** | 69 tests syntaxe, corpus négatif ; interfaces LSP livrées et testées ; fuzz/Miri à rejouer sur le SHA final |
| T4 | **PARTIAL** | typechecker + borrow checker testés (133 + 85 cas), finding CRITICAL corrigé ; **pas d'audit externe**, pas de preuve formelle |
| T5 | **PASS** | binaires natifs réels **Windows** (smoke 31 PASS) et **Linux** (CI verte sur le même SHA) ; FFI `abs` exécutée ; WASI vert ; pas d'ABI stable revendiquée |
| T6 | **PARTIAL** | stdlib core/io/fs/string/vec/math + **FFI minimale** (`extern "C"`, primitives, `unsafe`) ; threads/net/async `UNSUPPORTED` |
| T7 | **PARTIAL** | CLI complète (`watch` inclus), WASM WASI preview1, **serveur LSP réel** (9 tests client) ; manque une session VS Code réelle |
| T8 | **PARTIAL** | hot reload = rebuild + redémarrage (pas de préservation d'état) ; collaboration/overlays non qualifiés ici |
| T9 | **PARTIAL** | 9 verticales `.rv` exécutées (dont FFI et WASM) ; HTTP/SQLite/GPU `NOT_RUN`/`UNSUPPORTED` |
| T10 | **PARTIAL** | fuzz + Miri + audits internes exécutés sur Windows **et** Linux ; **TSan `NOT_RUN`/`NOT_APPLICABLE`**, audit externe absent |
| T11 | **PARTIAL** | installateur, SBOM régénéré, provenance, checksums, **licence `MIT OR Apache-2.0` sur 23/23 membres** ; **pas de signature**, **pas de build bit-à-bit** |
| T12 | **PARTIAL** | PR/rapports/décisions prêts ; dogfood indépendant et Go/No-Go humain absents |

## 6. Limites structurelles à ne pas oublier

- Le backend de référence est **B** (Rust généré) : la sûreté mémoire du code
  safe est déléguée à un sous-ensemble Rust vérifié *après* le checker Ravum, pas
  prouvée formellement par Ravum.
- Le modèle d'emprunt est volontairement conservateur : pas de références
  stockées/retournées en général, pas de lifetimes explicites.
- Le **LSP est fonctionnel mais partiel** : pas de code actions, pas de
  semantic tokens, pas de signature help ; `references`/`rename` sur une locale
  refusés en cas de shadowing ; **aucune session VS Code réelle** exécutée
  (preuve = client LSP sur tubes). Voir
  [`docs/qualification/LSP.md`](../../qualification/LSP.md).
- La FFI est **expérimentale** : primitives seulement, `unsafe` obligatoire,
  aucune garantie sur la bibliothèque C appelée ; le profil `pure` la refuse.
- Le profil `pure` ne suit pas les traps intrinsèques (overflow, division, index).
- Aucun backend natif direct (Cranelift/LLVM) ; WASM limité à WASI preview1
  sans preopen ; hot reload sans préservation d'état.
- Un seul OS testé localement (Windows) ; Linux dépend du run CI, les autres
  cibles ne sont pas annoncées.
- Aucune ratification d'ADR, aucune release, aucun audit externe. La licence est
  en revanche tranchée (`MIT OR Apache-2.0`).

## 7. Reproduction

```powershell
cargo build -p ravum-lang-cli --bin ravum-lang
target\debug\ravum-lang.exe check examples\hello --json
target\debug\ravum-lang.exe build examples\hello
target\debug\ravum-lang.exe run examples\hello
target\debug\ravum-lang.exe run examples\ffi-abs
target\debug\ravum-lang.exe run --target wasm32-wasip1 examples\hello
target\debug\ravum-lang.exe lsp
pwsh -File scripts\lang-smoke.ps1 -SkipBuild
cargo run -p ravum-conformance -- run --json target/conformance-report.json
cargo test --workspace --all-targets -- --test-threads=2
cargo test -p ravum-lang-cli --test lsp_client
pwsh -File scripts\sbom.ps1
python tools\validate_repo_docs.py
```







