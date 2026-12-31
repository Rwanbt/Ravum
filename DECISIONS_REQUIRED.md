# Décisions humaines indispensables — Ravum Core 1.0

> Ces décisions **n'appartiennent pas** aux agents. Ce dossier les rend explicites,
> avec recommandation, preuves disponibles, alternatives et conséquence d'une
> non-décision. Aucune n'est prise ici. Dernière mise à jour : 2026-11-14
> (vague 3 : décisions S1–S8 et A1–A5 du responsable enregistrées ; `D2`, `D4`,
> `D9`, `T12`, `D-2026-11-14-6` et `D-2026-11-14-7` restent ouvertes).

## Registre courant des décisions ouvertes — 2026-12-25

Seule liste à jour des questions qui attendent le responsable (SHA `592b4b8`).
Les sections suivantes sont l'historique. Une décision tranchée n'est pas
rouverte sans preuve nouvelle.

Depuis (2026-12-26) : `feat/net-timeouts` est fusionnée dans `dev` (PR #375) ; les
mesures de H-8 sont consignées dans
[`DECISIONS-2026-12-25.md`](docs/decision/DECISIONS-2026-12-25.md). DEC-1225-12
reste non implémentée. H-4 et H-5 : la limite d'état DSP est passée de 64 Kio à
4 Mio (DEC-1225-14, PR #377).

| ID | Problème | Décision existante | Options (pour / contre) | Mesures | Recommandation | Bloqué | Si reporté |
|---|---|---|---|---|---|---|---|
| H-1 (HR-1.9) | Migration à chaud sans mise à jour perdue | **Décidé** (DEC-1226-1) : aucune perte ; refus sinon. Mécanisme : [RFC-LOSSLESS-MIGRATION](docs/rfc/RFC-LOSSLESS-MIGRATION.md) `PROPOSED` | a) ratifier la RFC ; b) vérifier `migrate` sous `rt` pour rouvrir la migration à chaud native | pause d'un `migrate` non mesurée | (a) | ratification de la RFC | mécanisme fusionné sans décision normative |
| H-2 (RFC GC) | [`RFC-IR-HEAP-RECLAIM`](docs/rfc/RFC-IR-HEAP-RECLAIM.md) est implémentée mais `PROPOSED` | DEC-1224-2 : la mémoire du JIT doit être libérée avant 1.0 | a) ratifier (conforme au code, balayage conservateur) ; b) ratifier après mesures de pauses et de longue durée ; c) libération par durées de vie (déterministe, tout oubli = usage après libération) | pauses et croissance longue : non mesurées | (b) | ratification ; Go/No-Go | code fusionné sans décision normative |
| H-3 (état avec tas sous JIT) | `State` avec `String`/`Vec` refusé par le JIT à chaud | aucune ; [proposition](docs/design/HEAP-STATE-PROPOSAL-2026-11-29.md) `PROPOSED`, antérieure à la récupération du tas | A1 tas de session (naturel ; `migrate` des textes à définir) ; A2 stockage hôte explicite (contrôlable ; API `std` nouvelle) ; A3 rien de durable (sûr ; pas de liste persistante) | aucune | A1 en prototype désactivé par défaut, sur RFC | états riches sous JIT | refus actuel (fail-closed) |
| H-4 (temps réel) | Quelles garanties annoncer sous `rt` | DEC-1225-1, 5, 7 : pas de récursion, pile bornée ; boucles à la charge de l'hôte ; DSP3-3 : état ≤ 64 Kio | a) statu quo ; b) boucles statiquement bornées et budget (plus fort, restreint le langage) ; c) état DSP plus grand (délais longs, budget mémoire hôte). Aucune garantie hard-RT dans les trois cas | [T16](docs/reports/T16-NATIVE-HOT-SWAP.md) §10 ; maximum observé, pas un WCET | (a) pour 1.0 ; (b) et (c) sur mesures | RFC de toute garantie nouvelle | limites publiées |
| H-5 (ressources) | Pas de politique unique des limites (tas, pile, état, réseau, fichiers) | DEC-1225-2, 6, 7, 11 ; DSP3-3 ; `HEAP_LIMIT` ; pile de 256 Mio du binaire publié | a) valeurs fixes au cas par cas ; b) tableau normatif unique ; c) limites configurables (souple ; surface et parité en plus) | aucune mesure comparative | (b) sans changer de valeur | rien | valeurs dispersées |
| H-6 (D9, clé) | Aucune clé de signature ni ancre de confiance | D9 reportée ; [`KEY-CUSTODY.md`](docs/release/KEY-CUSTODY.md) | A poste du mainteneur ; B machine hors ligne ; C jeton matériel ; D service distant (détail dans le document) | mécanisme `sshsig` qualifié avec une clé de démonstration | B avec secours hors ligne | T11 ; release signée | aucune release signée |
| H-7 (T12, Go/No-Go) | Publier ou non une version candidate | DEC-1223-10 : audit externe non requis | a) No-Go tant que les mesures au SHA candidat manquent ; b) Go candidat interne avec limites listées ; c) Go production (non étayé : T10, T11 `PARTIAL`) | [baseline](docs/reports/G0-BASELINE-2026-12-25.md) | (a) | release, `main` | pas de release |
| H-8 (DEC-1225-12) | Récursion trop profonde hors `rt` : arrêt brutal du binaire publié | DEC-1225-12 : faute propre voulue ; **non implémentée**, seuil de coût de 5 % dépassé par l'essai | 1) contrôle en ligne sauf fonctions finissant par un appel en release (trou restant) ; 2) idem limité aux fonctions récursives ; 3) page de garde et signal (coût nul ; `unsafe` par système) ; 4) processus parent (ne couvre pas le binaire livré) ; 5) documenter | 1 à 4 % (en ligne, casse l'appel terminal), +50 % (hors ligne), ×19 en récursion terminale ; mesures du 25/12 sur machine chargée, consignées sur `feat/net-timeouts` (`5598e69`), pas dans `dev` | 2, après mesure ; sinon 5 | robustesse du binaire publié | EXPR-6.10 inchangée |
| H-9 (incrémental rustc) | Réutiliser l'état incrémental de `rustc` en debug : il lie des objets sans vérifier leur contenu | aucune ; `.ravum` est non fiable, rien n'y est réutilisé | a) ne pas l'activer ; b) cache par utilisateur hors du projet (un programme lancé sous le même compte peut l'altérer) ; c) dans `.ravum`, sur option explicite ; d) dans `.ravum` par défaut (un projet livré avec son cache choisit le code exécuté) | [relevé](docs/reports/SPLIT-MODULES-2026-12-29.md) | (b), après mesure ; jamais (d) — **décidé : (b), DEC-1230-4** ([mesures](docs/reports/USER-INCREMENTAL-CACHE-2026-12-30.md)) ; reste : Windows | builds répétés des grands projets | Windows : `rustc` complet à chaque build |

Petit reste, sans tâche bloquée : dépendance `mio`/`polling` (RFC-ASYNC-NET-1
point 4) ; ratification des ADR et RFC restés `PROPOSED` (D2).

## 0. Réponses du responsable — 2026-11-11 (soirée)

Les sections D1…D13 ci-dessous restent le **dossier d'instruction** (contexte,
options, preuves). Le tableau ci-dessous est l'**état des décisions** après les
arbitrages du 2026-11-11 ; la feuille de suite détaillée est
[`docs/decisions/ANSWER-SHEET-2026-11-11.md`](docs/decisions/ANSWER-SHEET-2026-11-11.md).

| ID | Réponse | Suite appliquée / attendue |
|---|---|---|
| **D2** | Cible **production ready**, pas MVP | `docs/roadmap/PRODUCTION-READINESS.md` (14 critères, état mesuré, plan) ; **ratification** du backend + socle normatif encore à signer |
| **D3** | **Fusion dans `main` autorisée**, aucune release | **Exécutée le 2026-11-12** : `dev` = `a2b8db5` (fusion de la PR #101), `main` = `94f3ac4` (fusion de la PR #104). Commits de fusion, aucun squash, **aucun tag, aucune release, aucune signature** ; rollback = `git revert -m 1 94f3ac4` |
| **D4** | Quatre revues LLM fournies le 2026-11-11 ; ne doit pas bloquer le code | **Triées et vérifiées** dans `docs/audit/2026-11-reviews/TRIAGE.md` : 16 constats, verdicts CONFIRMÉ / FAUX (preuve) / HISTORIQUE. Deux critiques déjà corrigées (code de sortie d'un crash, builds concurrents), une vraie (`F-META-006` auto-approuvée → marquée `PENDING_HUMAN_APPROVAL`). **Aucun blocage de code** ; un audit **humain** reste requis pour le label production |
| **D5** | Tests sur **Windows et Linux** ; puis « mets les runners `macos-latest` » | Tier 1 = Windows x86-64 + Linux x86-64 ; **`macos-qual.yml` ajouté** (`macos-latest`, Apple Silicon arm64 : tests workspace + conformance build-vérifiée), **Tier 2 non requis**. Promotion en Tier 1 après 30 jours de CI verte rattachée aux SHA |
| **D6** | OK — périmètre gelé | Périmètre écrit (`PRODUCTION-READINESS.md` §6) ; extension = 1.x |
| **D7** | « Rust prouve bien la mémoire, la solution existe » | **Modèle en 4 étages** (`PRODUCTION-READINESS.md` §5) : confinement `trusted`, effets déclarés sur l'`extern`, wrappers sûrs (`unsafe` encapsulable), isolation (processus/WASM) quand le contrat C n'est pas bornable. Même modèle que Rust : preuve locale + frontière contractuelle + isolation |
| **D9** | Sans intérêt avant la mise en production | **DIFFÉRÉE** : aucune clé générée, aucun mécanisme bloqué ; T11 reste `PARTIAL` sur ce seul point |
| **D10** | « Je vise une couverture de 100 % » | **Objectif 100 % lignes ET régions** inscrit dans `tools/coverage_thresholds.json` ; `coverage_report.py --gap` liste les lignes non couvertes : **11 fichiers, ~2 100 lignes** au départ. Deux métriques de traçabilité adoptées ; couverture étendue au codegen (87,04/86,05, seuils ajoutés) |
| **D11** | OK | **Appliqué** : `effects.md` 9→10, `features.md` FEAT-12.5 6→8, collisions `G-5.11`/`G-6.40` documentées (`Q-GRAM-11`) |
| **D13** | « Une preuve déterministe ? A/B me semblent bancales » | **Réponse : oui, et ce n'est ni A ni B.** `docs/rfc/RFC-D13-STATICITY.md` : règle d'origine (treillis littéral/copie/projection/agrégat) + règle de stockage déjà outillée ⇒ tout `&str` lu dans un agrégat est statique **par construction**. **Implémentée le 2026-11-12** (« 2- ok ») : `return a[1]`, `let s = a[1]`, champ de struct, payload de `match`, `Option::unwrap` acceptés ; `String::as_str()` toujours refusé. Preuves : 6 cas de conformance, 10 tests unitaires, 10 tests d'audit, 3 tests backend ; conformance **462 cas, 461 PASS / 0 FAIL / 1 SKIP**, `build_verified: true` |

### Réponses du responsable — 2026-11-14 (vague 3)

Décisions du responsable, **transmises le 2026-11-14** ; le texte intégral est
recopié mot pour mot dans
[`docs/decision/DECISIONS-2026-11-14.md`](docs/decision/DECISIONS-2026-11-14.md).
Elles font autorité ; elles ne ratifient ni `D2`, ni `D4`, ni `D9`, ni `T12`.

| ID | Décision | Suite appliquée |
|---|---|---|
| **S1** | `AGENTS.md` : révision du 2026-11-13 | **APPROUVÉE** — bandeau `PENDING_HUMAN_APPROVAL` retiré, renvoi vers le fichier d'enregistrement |
| **S2** | `NodeId = u64` (32 bits `FileId` + 32 bits index), plafond 65 536 fichiers ; `modules/file-limit` requalifié `compile-pass` | **APPROUVÉ** — fiche `D-2026-11-14-2` tranchée ; `RFC-NODE-ID` : le modèle d'identité est ratifié, la règle de cache §4 reste `PENDING_HUMAN_APPROVAL` |
| **S3** | `RFC-RT-TRAPS-1` et son amendement `--rt-entry` (portée par point d'entrée, deux formes d'indexation bornée) | **APPROUVÉS** — `RFC-RT-TRAPS` passe `ACCEPTED` ; fiches `RFC-RT-TRAPS-1` et `D-2026-11-14-3` tranchées |
| **S4** | `docs/ffi/SAFETY.md`, clauses C-FFI-1 à C-FFI-10, contrat de la frontière scalaire ; `i128`/`u128` retirés des types FFI admis ; C-FFI-4 hors contrat | **APPROUVÉ** — fiche `D7` tranchée pour la frontière scalaire ; l'audit externe (D4) reste requis |
| **S5** | Objectif de couverture : 100 % lignes et régions du **code produit**, hors modules `#[cfg(test)]` et hors chemins inatteignables documentés un par un ; mutation ciblée en seconde métrique ; 344 MUST non mappés = dette tracée | **APPROUVÉ** — fiche `D10` tranchée, objectif inscrit dans `PRODUCTION-READINESS.md` §11 |
| **S6** | Test de puissance T2 : inverse de chaque correctif historique, **exiger** qu'un test existant échoue, puis 3 graines × 2 000 programmes ; score sur 13 | **APPROUVÉ** — fiche `D-2026-11-14-1` tranchée (méthode durcie) |
| **S7** | Comparaison du Rust généré : identité après normalisation limitée aux motifs `__rv_root_<id>` et `rvm_ffi_<id>` ; toute autre différence = échec | **APPROUVÉ** — fiche `D-2026-11-14-4` tranchée |
| **S8** | Cible LSP : **REFUSÉ tel que proposé** ; cible retenue p95 < 50 ms jusqu'à 1 000 lignes, p95 ≤ 150 ms à 5 110 lignes en release, contrôle de linéarité en CI | **REFUSÉ** — fiche `D-2026-11-14-5` tranchée, cible écrite dans `PRODUCTION-READINESS.md` §11 |
| **A1** | `RFC-OWN-FACTS-1`, étape C comprise, aux conditions de l'agent E | **APPROUVÉE** — `RFC-OWN-FACTS` passe `ACCEPTED` ; fiche `RFC-OWN-FACTS-1` tranchée |
| **A2** | Bloc DSP (phase 8, `RFC-RV-DSP-BLOCK-1`) reporté à la 1.1, hors périmètre 1.0 ; ne pas l'implémenter | **REPORTÉ** — `RFC-RV-DSP-BLOCK` passe `DEFERRED` ; T8/T9 restent `PARTIAL` avec la mention — **ANNULÉE par V1 (2026-11-19)**, réintégrée au périmètre 1.0 |
| **A3** | Voie C hors 1.0 ; T1 évalué sur « voies A et B comparées, B retenue pour 1.0 » | **TRANCHÉ** — `RFC-BACKEND-NATIF-VOIE-C` passe `DEFERRED` ; fiche `D2-VOIE-C` tranchée — **ANNULÉE par V1 (2026-11-19)**, réintégrée au périmètre 1.0 |
| **A4** | `RFC-DEV-TOOLS-1` : `cargo-mutants` et Miri installables localement ; outils de développement, pas dépendances | **APPROUVÉE** — `RFC-DEV-TOOLS` passe `ACCEPTED` |
| **A5** | D11 : premier `rule_id` dupliqué inchangé, second renuméroté et consigné dans `Q-GRAM-11` ; barres verticales non échappées corrigées | **APPLIQUÉ** — `G-5.14` et `G-6.48` attribués, `grammar.md` corrigé |

**Non tranché au 2026-11-14** (aucune de ces décisions ne les couvre) : `D2`
(ratification du socle et de `RFC-D2`), `D4` (audit externe), `D9` (clé de
signature), `T12` (Go/No-Go), `D-2026-11-14-6` (clôture T6/T9) et
`D-2026-11-14-7` (politique de dépréciation et installateur Linux).

## D1 — Licence du code et gouvernance (#34) — **RÉSOLUE**

- **Décision appliquée** : **`MIT OR Apache-2.0`** (double licence, au choix du
  preneur). Fichiers [`LICENSE-MIT`](LICENSE-MIT) et
  [`LICENSE-APACHE`](LICENSE-APACHE) à la racine ; `license =
  "MIT OR Apache-2.0"` dans `[workspace.package]`, hérité par **les 23 membres**
  (`cargo metadata --locked`, SBOM régénéré : 23/23 `MIT OR Apache-2.0`).
- **Origine** : décision du responsable, appliquée sur `main` (`ca675497`) et
  `dev` (`fbaa506`, PR #103), puis répercutée sur la branche du langage (les 4
  crates `ravum-lang-*` et `ravum-conformance` n'avaient pas le champ).
- **Reste ouvert (outillage, pas décision)** : `THIRD-PARTY-NOTICES` dérivé du
  SBOM ; politique de contributions (DCO/CLA) ; marque « Ravum ».
- **Registre** : [`LICENSE-DECISION.md`](LICENSE-DECISION.md) (`DECIDED`).

## D2 — Ratification des ADR (000…041 + RFC de cette itération)

- **Recommandation** : ne ratifier que les ADR dont les tests de conformance
  prouvent la règle ; garder `PROPOSED` le reste.
- **Preuves** : `docs/adr/` (42 fichiers PROPOSED, ADR-000…ADR-041), `spec/language/` (DRAFT),
  `conformance/` (résultats réels).
- **Sans décision** : toute sémantique reste « candidate », jamais « stable ».

## D3 — Fusion dans `main` et publication de release

- **Recommandation** : aucune fusion `main` ni release stable avant audit
  indépendant et licence tranchée ; livrer une **release candidate interne non
  publiée** liée à un SHA, avec artefacts et checksums.
- **Preuves** : rapports T0-T11, `evidence/`, `docs/reports/LANGUAGE-CORE-STATUS.md`.
- **Sans décision** : `dev` reste la branche d'intégration ; aucun tag stable.

## D4 — Audit externe / revue indépendante de sécurité

**Tranchée le 2026-12-23 (DEC-1223-10)** : l'audit externe est souhaitable, pas
obligatoire, et ne bloque rien. Aucun audit n'a été réalisé. Le texte ci-dessous
est l'analyse antérieure à cette décision.

- **Recommandation** : mandater un audit humain du borrow checker, du codegen et
  du prélude avant toute promesse de « production-ready ».
- **Pourquoi** : un agent ne peut pas certifier seul l'absence de failles d'un
  compilateur inédit ; les tests ne couvrent qu'un corpus fini.
- **Sans décision** : verdict plafonné à `CORE_BETA` même si tous les gates
  locaux passent.

## D5 — Cibles Tier 1 et qualification Linux

- **Recommandation** : Windows x86-64 = testé localement ; Linux x86-64 =
  **qualifié** par un runner GitHub Actions `ubuntu-latest` sur le SHA de la PR
  (machine indépendante), run
  [42675213985](https://github.com/Rwanbt/Ravum/actions/runs/42675213985) :
  workspace, conformance, smoke, install, Miri, fuzz et WASM verts ; TSan
  `NOT_APPLICABLE` documenté. Le WSL local de la machine de développement est
  hors service (service non réactif, pas d'admin) : il n'est **pas** une preuve.
- **Preuves** : `.github/workflows/linux-qual.yml`,
  [`docs/qualification/LINUX-QUALIFICATION.md`](docs/qualification/LINUX-QUALIFICATION.md),
  artefact `conformance-report-linux`.
- **Limite** : une seule image (`ubuntu-latest`) et un seul run ; pas de
  reproductibilité multi-images ni de qualification ARM/macOS.
- **Sans décision** : annoncer Linux Tier 1 seulement pour l'image testée, pas
  comme support universel.

## D6 — Périmètre des fonctionnalités universelles (T8-T11)

- Trajectoire : Core 1.0 RC limité au sous-ensemble documenté. **FFI minimale**
  (`extern "C"` + `unsafe { }`, signatures primitives) est désormais supportée et
  testée ; hot reload et WASM/WASI sont qualifiés séparément ; threads,
  GPU/mobile, hard-RT restent `UNSUPPORTED`.
- **Sans décision** : pas d'extension de promesse au-delà de ce qui est prouvé
  par la conformance et la CI.

## D7 — Ratification de la frontière `unsafe`/FFI

- **Recommandation** : considérer la FFI Core 1.0 comme **expérimentale** tant que
  (a) l'audit interne du codegen n'est pas revu humainement, (b) aucun audit
  externe n'a couvert la frontière C, (c) la politique de sûreté mémoire des
  bibliothèques C appelées n'est pas écrite. Le profil `pure` la refuse déjà.
- **Preuves** : `docs/architecture/RAVUM-CORE-DESIGN.md` §3.7 bis, tests
  `crates/ravum-lang-sema/tests/ffi.rs`, cas `conformance/cases/run/ffi-abs`,
  `cases/types/ffi-bad-type`, `cases/types/ffi-outside-unsafe`.
- **Sans décision** : FFI utilisable en interne, jamais présentée comme certifiée
  mémoire, jamais dans un profil `pure`/`rt`.
- **Mise à jour du 2026-11-14 (S4) — frontière scalaire approuvée, audit non
  fait** : `docs/ffi/SAFETY.md` est **APPROUVÉ par le responsable, 2026-11-14**
  comme **contrat de la frontière scalaire** (clauses C-FFI-1 à C-FFI-10) ;
  `i128` et `u128` sont **retirés** des types FFI admis ; **C-FFI-4** déclare
  hors contrat une fonction C qui déroule, `longjmp`, lève un signal ou termine
  le processus (obligation de l'appelant, **non vérifiée**). Cela ne ratifie ni
  les ADR, ni `RFC-D7-FFI-EFFECTS` en tant que document, et ne remplace pas
  l'audit externe (`D4`). Enregistrement :
  [`docs/decision/DECISIONS-2026-11-14.md`](docs/decision/DECISIONS-2026-11-14.md).

## D8 — Codes de diagnostic hors spécification — **RÉSOLUE (auto-corrigée)**

- **Constat mesuré** (2026-11-09, `docs/qualification/T2-FINDINGS.md`) : la passe
  de traçabilité T2 a produit **268 cas** de conformance dont **30 échouent**
  parce que le compilateur ne fait pas ce que la spécification écrit. Dans
  **13 cas**, le code émis par le compilateur n'apparaît **dans aucun** document
  de `spec/language/` : `E-OWN-MOVE-BORROWED`, `E-OWN-MOVE-INDEXED`,
  `E-OWN-NOT-COPY`, `E-RES-IMPL-FOREIGN`, `E-RES-VARIANT-UNQUALIFIED`,
  `E-TYP-ARRAY-LEN`, `E-UNSUPPORTED-GLOB`, `E-UNSUPPORTED-LET-PATTERN`,
  `E-UNSUPPORTED-OR-PAT`, `E-UNSUPPORTED-REF-PAT`, `E-UNSUPPORTED-TRAIT-IMPL`,
  `E-UNSUPPORTED-TURBOFISH`, `E-UNSUPPORTED-TYPE`.
- **Correction** : la question ne se posait pas. `spec/language/diagnostics.md`
  §3 déclare : « La liste des codes ci-dessous est **canonique** : c'est celle
  que l'implémentation émet. **Tout code absent est interdit.** » (DIAG-1.1
  impose aussi que tout diagnostic porte un code de §3.) Les 13 codes fautifs
  violaient donc une règle déjà écrite ; ils ont été **remplacés par les codes
  enregistrés** que `features.md` exige déjà. **Mon classement initial en
  « décision humaine » était une erreur** : la spécification avait tranché.
- **Ce qu'une éventuelle décision humaine pourrait encore changer** (facultatif,
  non bloquant) : réintroduire des codes plus spécifiques en les **enregistrant**
  d'abord dans §3, ce qui donnerait des messages plus précis :

  - **(a) le nom émis gagne** : l'enregistrer dans `diagnostics.md` §3 (le code
    est plus spécifique) et mettre à jour la colonne `Pass / Fail` de
    `features.md` ;
  - **(b) le nom spécifié gagne** : renommer le code dans le compilateur et
    mettre à jour les tests qui l'assertent.
- **Pourquoi ce n'est pas une décision d'agent** : les deux options sont
  défendables, elles touchent une interface publique stable
  (`diagnostics.md` §3 se déclare registre canonique) et changent le contrat
  observable pour tout outil consommateur. Choisir revient à trancher un point
  d'API, pas à corriger un bug.
- **Conséquence d'une non-décision** : le corpus de conformance reste **rouge**
  (30 FAIL), le gate T2 reste `FAIL` et la CI de conformance reste rouge. C'est
  l'état exact, pas une régression : avant cette passe, les divergences existaient
  mais n'étaient pas mesurées.
- **Preuves** : `target/conformance-after-t2.json`,
  `python tools/triage_conformance.py target/conformance-after-t2.json`.

## D9 — Custody de la clé de signature de release

- **Constat** : le mécanisme de signature est implémenté et qualifié
  ([`docs/qualification/SIGNATURES.md`](docs/qualification/SIGNATURES.md)) :
  `scripts/attest-release.ps1` signe avec `ssh-keygen -Y sign` (Ed25519,
  namespace `ravum-release`) et **rejette** un artefact altéré d''un octet. Ce qui
  manque n''est pas le code, c''est l''**ancre de confiance**.
- **Question posée** : où vit la clé privée (secret CI, HSM, machine hors ligne),
  qui peut l''utiliser, et où est publié le fichier `allowed_signers` correspondant ?
- **Pourquoi ce n''est pas une décision d''agent** : une clé générée par l''agent
  qui signe, stockée à côté de l''artefact signé, n''atteste rien. Elle donnerait
  un `PASS` de forme et zéro garantie réelle — exactement ce que le mandat
  interdit.
- **Conséquence d''une non-décision** : T11 reste `PARTIAL` ; aucune release ne
  peut être présentée comme signée, ni la provenance comme vérifiable.

## D-COERCE-1 — Coercition implicite `String → &str` — **RÉSOLUE par conformité (2026-11-11)**

- **Constat mesuré** : `check` acceptait un `String` **possédé** là où `&str` est
  attendu (`takes(owned)`, `takes(line.trim())`), puis `rustc` échouait en E0308.
  TYP-8.5 (MUST) déclare les conversions texte explicites (`.as_str()`) et
  TYP-13.1 (MUST) n'admet que `&String → &str` : le `String` possédé n'est pas
  `&String`. L'implémentation violait donc deux MUST déjà ratifiés ; ce n'était
  pas une décision de langage ouverte.
- **Correction appliquée** : l'arm `String` possédé est retiré de `coerce` ;
  `&String → &str` et `&[T; N] → &[T]` restent. `examples/stats` et
  `conformance/cases/run/stats` migrent vers `trimmed.as_str()`, exactement ce
  que `stdlib.md` montre déjà. Un test qui documentait l'ancienne acceptation a
  été remplacé par un test de refus (aucun test supprimé).
- **Ce qui reste proposé** : le texte normatif et la matrice de 14 programmes
  ([`docs/rfc/RFC-D-COERCE-1-MATRIX.md`](docs/rfc/RFC-D-COERCE-1-MATRIX.md)),
  ainsi que la politique de migration pour du code utilisateur existant.
- **Preuve** : `cargo test -p ravum-lang-sema` 649 passés ; conformance
  `--verify-build` 424 cas, 0 FAIL ; seuls `examples/` et le corpus ont été
  balayés (433 paquets) et un seul programme a changé de verdict.

## D10 — Dénominateur de la traçabilité (FeatureIds vs MUST) — **RÉSOLUE (2026-11-14, S5)**

- **Constat mesuré (2026-11-11)** : `features_coverage.py --strict` donne
  **188/188** FeatureIds ; `tools/must_audit.py` compte **807 énoncés MUST**
  (805 ids uniques), dont **463/807** seulement sont atteignables par un
  FeatureId — **344** ne le sont pas. Détail :
  [`docs/qualification/MUST-TRACEABILITY.md`](docs/qualification/MUST-TRACEABILITY.md).
- **Pourquoi ce n'est pas une décision d'agent** : le seuil de T2 est un contrat
  de qualification. Le corriger revient à trancher ce que « traçabilité de la
  spécification » signifie. L'agent a seulement **mesuré** les deux métriques et
  reclassé T2 en `PARTIAL` sans changer le seuil.
- **Options** : (a) deux métriques officielles, avec obligation de traiter les
  344 ; (b) périmètre écrit qui exclut les 344 ; (c) traçabilité complète.
- **Conséquence d'une non-décision** : T2 reste `PARTIAL` ; la phrase
  « 188/188 règles tracées » doit être lue comme « 188/188 FeatureIds ».
- **Mise à jour du 2026-11-14 (S5) — objectif défini** : l'objectif officiel est
  **100 % des lignes et des régions du CODE PRODUIT**, hors modules
  `#[cfg(test)]` et hors **chemins inatteignables documentés un par un** ; la
  **mutation ciblée** devient la **seconde métrique** ; les **344 MUST non
  mappés** sont une **dette tracée**, pas un blocage. Le dénominateur MUST reste
  **807**. Voir [`PRODUCTION-READINESS.md`](docs/roadmap/PRODUCTION-READINESS.md)
  §11 et [`docs/decision/DECISIONS-2026-11-14.md`](docs/decision/DECISIONS-2026-11-14.md).
  Le verdict T2 reste `PARTIAL` tant qu'une commande de la vague ne prouve pas le
  contraire.

## D11 — Contradictions internes de spécification — **RÉSOLUE (2026-11-14, A5)**

| Point | Contradiction mesurée |
|---|---|
| `effects.md` EFF-1.1 | « les 9 groupes » alors que son propre tableau et `facts.rs` en comptent **10** |
| `features.md` FEAT-12.5 | énumère **6** lignes `experimental`, alors que **8** lignes du tableau le sont (`F-STD-031`, `F-META-006`) |
| `grammar.md` | deux règles distinctes portent le même `rule_id` : **G-5.11** et **G-6.40** |

- **Pourquoi une décision** : corriger un compte est non normatif, mais
  renuméroter un `rule_id` modifie un identifiant contractuel (Q-DIAG-4) et
  FEAT-12.5 est une liste MUST qui définit ce qui peut changer sans édition
  majeure. Un agent ne peut pas trancher.
- **Mise à jour du 2026-11-14 (A5) — renumérotation faite** : pour chaque
  `rule_id` dupliqué de `grammar.md`, la **première** règle garde son numéro, la
  **seconde** reçoit un numéro neuf inutilisé, consigné dans `Q-GRAM-11` :
  - `G-5.11` : la règle du **type `!`** (première, table des types) garde
    `G-5.11` ; la règle **`const_expr`** (table des constantes) devient
    **`G-5.14`** ;
  - `G-6.40` : la règle du **bloc `unsafe`** (première, table des expressions)
    garde `G-6.40` ; le **raccourci de champ `E::V { champ }`** (table des
    patterns) devient **`G-6.48`**.
  Dans `grammar.md`, les `|` non échappés des lignes de table `G-6.8`, `G-6.33`
  et `G-6.39` sont échappés. Les deux autres lignes fautives relevées par
  `tools/must_audit.py` (`core-machine.md:88`, `expressions.md:254`) sont hors du
  périmètre documentaire de la vague et restent signalées. Les citations
  `features.md` sont **réalignées** (autorisation de l'orchestrateur,
  2026-11-14) : `F-SYN-008` cite **`G-5.14`** (`const_expr`), `F-SYN-031` cite
  **`G-6.41` et `G-6.48`**, et **`G-6.40`** (bloc `unsafe`) est rattaché à
  **`F-EFF-009`** — corrigeant le faux positif historique qui traçait cet
  énoncé vers une feature de patterns. Mesure après réalignement :
  `python tools/must_audit.py` → **463/807**, **344** non mappés (voir
  `Q-GRAM-11`).

## D12 — Disposition des divergences `check → build` sur les moves de tableau — **RÉSOLUE (option (a), 2026-11-11)**

- **Formes initiales** : `a[0][1]` (chaîne d'index imbriquée) ; `h.items[0]` /
  `t.0[0]` (tableau derrière un champ/tuple) ; liaison de tableau masquée par un
  shadowing imbriqué. Chacune passait `check` et échouait à `build` avec E0508.
- **Contrat** : OWN-5.3/OWN-5.4 (MUST) autorisent le déplacement d'un élément.
- **Options** : (a) abaissement général des moves par place (correctif de fond) ;
  (b) refus au `check` — contredirait deux MUST, donc exigerait un amendement ;
  (c) statu quo documenté (E0508 bruyant, hors corpus, aucune miscompilation).
- **Décision appliquée : (a)**, sans amendement de règle. Le commit `0f73738`
  abaisse les trois formes **et** deux familles trouvées depuis par sondage
  systématique : récepteur `self` **par valeur** sur un élément (`a[0].take()`,
  F1) et payload de tableau dans un bras de `match` (F2, qui était une régression
  du correctif lui-même, interceptée avant intégration). Chaque forme a un test
  qui compile avec `rustc`, exécute le binaire et vérifie la valeur, plus un cas
  de corpus (`conformance/cases/run/array-move-*`). Détail :
  [`docs/qualification/T2-FINDINGS.md`](docs/qualification/T2-FINDINGS.md) §22.
- **Ce que la résolution ne couvre plus (mis à jour le 2026-11-11, passe 9)** :
  les quatre formes encore ouvertes au moment de la décision — index dynamique
  dans un tableau imbriqué, racine de chaîne qui n'est pas une place, plusieurs
  accès dans un bras de `match` en corps d'expression, récepteur *by value* d'une
  méthode builtin — ont été fermées par la passe 8 (`5268838`, `d693162`), et les
  **deux dernières** — descentes dans deux branches distinctes d'un `if`/`else`,
  deux descentes dans un même bloc imbriqué — par la passe 9 (`21cf7d4`). Le
  corpus est passé de 443 à **456 cas** et le périmètre build de 182 à **195**,
  sans qu'aucune règle MUST ne soit amendée. **Aucune forme `check`-pass /
  `build`-fail ouverte connue** ne reste : `P0-A` est vert **sur son périmètre
  mesuré** (l'invariant général reste une observation outillée, pas une preuve).
  Détail : `CONFORMANCE-BUILD-CONTRACT.md` §9-§9 ter, `T2-FINDINGS.md` §23-§24.

## D13 — Provenance de `&'static str` à travers les agrégats — **RÉSOLUE et IMPLÉMENTÉE (2026-11-12)**

> **Décision du responsable (2026-11-12) : « 2 - ok » → implémente.** La réponse
> retenue n'est ni A (hypothèse) ni B (refus conservateur) : c'est **prouver**.
> OWN-6.1/6.2 restent inchangées ; le vérificateur décide désormais la staticité
> par la **règle d'origine** (littéral, copie, projection d'agrégat, agrégat de
> statiques, appel dont tous les retours sont statiques), et la preuve tient
> parce que la **règle de stockage** (aucun `&str` emprunté ne peut entrer dans
> un agrégat) est déjà outillée à chaque site. Conséquences mesurées :
> `return a[1]`, `let s = a[1]`, `c.text`, payload de `match`, `Option::unwrap`
> et `str::as_str` sur un texte statique sont acceptés ; `String::as_str()`
> reste refusé. Détail : `docs/rfc/RFC-D13-STATICITY.md` §6. Dossier
> d'instruction ci-dessous, conservé tel quel.

- **Question** : `let s = a[1];` et `fn f(a: [&str; 2]) -> &str { return a[1]; }`
  passent-ils en Core 1.0 ? Aujourd'hui non : `E-OWN-REF-ESCAPE` (règle visée
  OWN-6.1), pour toutes les extractions d'un `&str` depuis un agrégat (tableau,
  `Vec`, champ de struct, payload d'enum, `Option<&str>.unwrap()`, binding de
  `match`). En revanche `a[1] == "x"` passe, `enum Label { Text(&str) }` et
  `Label::Text("x")` passent, et une copie de locale littérale
  (`let t = "x"; return t;`) passe.
- **Les deux lectures** :
  - **A — accepter** : TYP-6.3 (MUST) dit qu'un `&str` est `Copy`, stockable et
    retournable ; OWN-2.1/2.3 (une copie préserve la valeur) ; OWN-6.1/6.2
    interdisent tout stockage non statique, donc un `&str` présent dans un
    agrégat est nécessairement statique. Refuser contredirait TYP-6.3.
  - **B — refuser** : OWN-6.2 nomme l'exception « `&'static str` (littéral de
    chaîne) » et OWN-6.3 ne nomme que `as_str` ; aucune règle ne définit la
    provenance à travers un champ, un index ou un pattern. `ownership.md` §1
    revendique un modèle « conservateur par construction ». Le refus est sûr ;
    l'acceptation ferait de l'invariant « tout `&str` stocké est statique » une
    hypothèse portante de la sûreté, qu'une extension future (FFI, lifetimes)
    peut casser.
- **Périmètre enum (non tranché séparément)** : OWN-6.2 ne promet l'exception que
  pour un champ de **struct**, TYP-6.3 dit « champ ». L'implémentation accepte
  aussi la déclaration et le littéral d'un payload d'enum, mais refuse un payload
  non statique. Il faut trancher ce périmètre en même temps.
- **Impact mesuré (passe 7)** : aucune régression actuelle — 0 programme refusé
  dans les examples (9/9 exit 0) et conformance 0 FAIL. La question porte sur des
  programmes qu'un utilisateur écrirait naturellement, pas sur du code existant.
- **Recommandation de l'agent** : **B** pour Core 1.0 (garder le refus
  conservateur) et reformuler TYP-6.3/OWN-6.2 pour dire que la staticité ne se
  propage qu'aux littéraux et aux copies de locales, pas à travers les agrégats
  (limitation documentée, `Q-OWN`). Si l'ergonomie prime, choisir **A** impose de
  financer la provenance par constructeur (traçage de la staticité par agrégat)
  plus les tests de l'invariant — c'est un choix de modèle, pas un correctif
  d'implémentation.
- **Ce qu'un agent ne peut pas faire** : trancher. Aucun changement n'a été fait.

## En attente au 2026-12-23 — relevé après les PR #338 à #346

**Tranchées le 2026-12-23** par le responsable, selon la recommandation de
chaque ligne : [`DECISIONS-2026-12-23.md`](docs/decision/DECISIONS-2026-12-23.md).
Le tableau garde les constats d'avant ces décisions.

| ID | Question | Recommandation | Sans décision |
|---|---|---|---|
| P-1 | `run --profile det --record` bloque quand un appel réseau attend un autre fil ([analyse](docs/reports/DET-RECORD-NET-HANG-2026-12-22.md)) | Les appels réseau deviennent des points de commutation, avec un nouveau format de journal (DET-4/13/15) | Le blocage reste |
| P-2 | EXPR-6.2 dit qu'une `loop` sans `break` diverge ; EXPR-5.11 et 6.7 lui donnent le type `()` | Lui donner le type `!` | Une boucle qui ne sort que par `return` reste refusée |
| P-3 | TYP-6.3 permet de nommer `&'static str` ; TYP-6.2 et G-5.6 interdisent `'static` | Aligner TYP-6.3 sur le checker (non nommable) ou admettre cette seule forme | Contradiction dans la spec |
| P-4 | `thread::spawn` avec une `Future` passe `check` puis échoue au build (`Future` n'est pas `Send`). STD-18.1 ne l'exclut pas. Le refus `E-CONC-NOT-TRANSFERABLE` est prêt (branche `fix/opaque-handles-in-aggregates`, `4e6be8e`) mais non intégré | Ajouter l'exception à STD-18.1 et intégrer le refus | L'écart `check`/`build` reste |
| P-5 | `struct N<T> { kids: Vec<N<Vec<T>>> }` passe `check` puis échoue au build (`E0320`) | Refuser avec `E-TYP-RECURSIVE` et l'écrire dans la spec | L'écart `check`/`build` reste |
| P-6 | CONC-1.2 dit encore que `async`/`await` attend la phase 2 ; DET-8 décrit l'IR sans threads ; `unsupported.md` annonce `E-PARSE-UNEXPECTED` pour `println!` (la CLI émet `E-UNSUPPORTED-MACRO`) et le hot reload comme non pris en charge | Mettre la spec à jour | Documentation trompeuse |
| P-7 | IRS-6 : un programme qui ne rend jamais la main ne reçoit pas de remplacement à chaud | Garder le remplacement entre deux exécutions pour 1.0 | IRS-6 reste partiel |
| P-8 | FFI au-delà du lot 1 ([RFC-IR-NATIVE-HOST](docs/rfc/RFC-IR-NATIVE-HOST.md), questions 2 à 4) | Voir la RFC | Appels `extern` refusés par l'IR et le JIT |

Restent aussi ouverts : `D2` (ratification), `D9` (clé de signature) et `T12`
(Go/No-Go). `D4` a été tranchée le même jour (DEC-1223-10).

Limite connue sans décision attendue : le binaire publié exécute le code
utilisateur sur une pile de 256 Mio (hôtes 64 bits, hors programmes
`extern "C"` pour le fil principal) ; au-delà, le débordement arrête toujours
le processus au lieu d'être refusé proprement (EXPR-6.10 ne le spécifie pas).
