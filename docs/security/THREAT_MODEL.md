# Modèle de menace — ce qu'un build Ravum garantit, et ce qu'il ne garantit pas

> **Statut : document de cadrage écrit par l'implémenteur (2026-12-20), source
> `dev` à `609cdc4`.** Ce n'est **pas** un audit, ni une preuve. Chaque
> affirmation renvoie à un fichier ou un rapport ; ce qui n'a pas été vérifié
> est marqué `NOT_REVIEWED`. Aucun statut de gate n'est modifié par ce
> document — le registre [`CORE-1.0-GATE-MATRIX.md`](../roadmap/CORE-1.0-GATE-MATRIX.md)
> fait foi. Forme inspirée du modèle de menace de Rattle (Anthropic), analysé
> comme donnée, sans reprise de code.

## 1. Ce qu'un build garantit — au niveau `TESTED`, jamais `PROVED`

| Propriété | Portée | Source |
|---|---|---|
| Un programme accepté par `check` est sûr en mémoire hors `unsafe`/`extern` explicites | voie `rustc` (publication) : le Rust émis hérite des garanties de `rustc` ; aucun `unsafe` émis hors `extern "C"` / bloc DSP | [`docs/ffi/SAFETY.md`](../ffi/SAFETY.md), [AUDIT-BRIEF](../archive/audit/AUDIT-BRIEF.md) §5 q.3 |
| Les profils d'effets (`core`/`pure`/`rt`/`det`) sont vérifiés statiquement ; une entrée temps réel qui alloue ou appelle l'hôte est refusée | vérificateur + IR (INV-05) | matrice T14/T15 |
| `requires`/`ensures`/`invariant` sont **vérifiés à l'exécution** (même message sur `rustc` et le JIT) | seulement les chemins exécutés | matrice T18 (`PASS (V1)`, aucune preuve statique) |
| Un artefact publié correspond aux sources lues | digest du snapshot relu avant `rename` ; build périmé ⇒ `BuildError::Stale`, ancien artefact conservé | `crates/ravum-lang-cli/src/pipeline.rs` (en-tête), `commands/watch.rs` (`MAX_STALE_REBUILDS`) |
| Interpréteur, JIT et voie `rustc` donnent la même sortie sur le sous-ensemble abaissé | corpus + programmes générés | matrice T14/T15 |

Un build **ne garantit pas** : l'absence de bug du compilateur, la correction
fonctionnelle (les contrats sont des tests à l'exécution), l'absence de course
(TSan observe un corpus), la sûreté du code natif lié par `[native]`, une ABI
stable, des performances, ni l'identité bit à bit de la libm (D5).

## 2. Base de confiance

Tout défaut dans un de ces composants peut invalider les garanties ci-dessus
sans qu'aucun test ne le signale.

| Composant | Rôle | Pourquoi on lui fait confiance | Vérifié par |
|---|---|---|---|
| `rustc` / toolchain (1.95.0 épinglée) | génère le binaire publié | outil externe | aucun contrôle propre |
| Cranelift 0.116 (`ravum-lang-jit`) | génère le code natif en développement | vérificateur Cranelift (actif en debug seulement) | oracle différentiel ; [UNSAFE-AUDIT-DOSSIER](../audit/UNSAFE-AUDIT-DOSSIER.md) §4 |
| Frontend `syntax`/`sema` | décide ce qui est accepté | spec DRAFT + conformance | fuzz, Miri, mutation, conformance |
| Codegen `ravum-lang-codegen` (`emit.rs`) | traduit en Rust | build vérifié bloquant | mutation : survivants restants (matrice T10 : couverture loin de 100 % sur `emit.rs`/`loader.rs`) |
| Loader (`ravum-lang-sema` `loader`) | lit paquets, `[native]` épinglé par digest | tests | idem T10 |
| Runtime JIT et table d'opérations hôte (`ravum-std-host-1/2`) | E/S en développement, seul accès système depuis l'IR (D1a) | table vérifiée avant exécution | trois moteurs octet pour octet ([T15-HOST-OPS-JIT](../archive/reports/T15-HOST-OPS-JIT-2026-12-06.md)) |
| Sites `unsafe` #1–#9 + ABI DSP 3 | appel du code JIT, échange RT | inventaire | tests seulement ; **non audités par un humain** |
| Cache incrémental (`ravum-lang-incr::package`, `Facts::merge_reused`) | réutilise des faits de corps inchangés | règles de réutilisation explicites | oracle « incrémental = complet » (81 éditions) |
| CI GitHub Actions | rejoue les preuves | — | non signée ; provenance non signée (D9) |

## 3. Trous connus

Chaque ligne a été relue dans le code ou le rapport cité le 2026-12-20.

| # | Trou | État vérifié | Source |
|---|---|---|---|
| H1 | **Cache incrémental** : un fait réutilisé à tort produirait un IR faux sans diagnostic. Réutilisation limitée (fichier inchangé, cache sans erreur, cibles dans des fichiers inchangés, interfaces stables) ; `merge_reused` déstructure `Facts` champ par champ ; **un défaut réel a déjà été trouvé** (`range_of` pour `FileId 0` débordait). Aucune campagne adverse dédiée. | `TESTED`, non audité | `crates/ravum-lang-sema/src/facts.rs` (`merge_reused`), `crates/ravum-lang-incr/src/package.rs`, [T13-STEP3](../archive/reports/T13-STEP3-PACKAGE-INCREMENTAL.md) |
| H2 | **Édition pendant le build** : voie `rustc` protégée par comparaison de digest et relance bornée (16) ; au-delà, build non publié. Comportement équivalent de `watch --backend jit` vis-à-vis d'une édition concurrente à la compilation Cranelift : `NOT_REVIEWED`. | partiel | `pipeline.rs`, `commands/watch.rs` |
| H3 | **Contrats qui disent moins qu'ils ne paraissent** : vérification seulement à l'exécution, donc un `requires` jamais atteint ou impossible ne signale rien ; clauses limitées aux paramètres `Copy`, JIT limité aux structs `Copy` ; aucun lint de contrat vide ou tautologique. | limite déclarée | matrice T18, [RFC-CONTRACTS-1](../rfc/RFC-CONTRACTS-1.md) |
| H4 | **FFI scalaire** : seuls `bool` et entiers ≤ 64 bits passent (`E-FFI-TYPE` sinon) ; le code natif appelé est hors de toute garantie ; `extern` reste hors de l'IR (D1a), donc absent du JIT. | conforme à la spec | `spec/language/abi.md`, `spec/language/features.md` F-META-025 |
| H5 | **Sites `unsafe` du JIT #7, #7b, #7c, #7d, #7e** (`transmute` d'adresses Cranelift, fonctions hôtes `&mut *ctx`) et #8/#9 (`Box::from_raw`, `free_memory` pendant que le thread RT tourne) : aucun modèle formel des entrelacements, Miri ne peut pas exécuter le code JIT, pas de `loom`. | `TESTED`, **non audité** (T15) | [UNSAFE-AUDIT-DOSSIER](../audit/UNSAFE-AUDIT-DOSSIER.md) §1, §4 |
| H6 | **libm non bit à bit (D5)** : `sin`/`cos`/`tan`/`exp`/`ln`/`log10`/`pow`/`powf` — interpréteur = JIT bit à bit, `rustc` à ≤ 4 ULP déclarés (0 mesuré sur une machine). Un résultat peut différer entre développement et publication. | décision du responsable | [T14-LIBM-D5](../archive/reports/T14-LIBM-D5-2026-12-06.md) |
| H7 | **Asymétrie publication/développement** : ce que l'IR refuse (types opaques du runtime, tranches `[T]`, `extern`…) n'est exécuté que par `rustc` ; l'oracle trois moteurs ne couvre donc que le sous-ensemble abaissé. Voir [DECISIONS-2026-12-20](../archive/decision/DECISIONS-2026-12-20.md). | limite déclarée | matrice T14 |
| H8 | **Pas de validation de traduction** (ADR-018) : ni l'IR, ni Cranelift, ni le Rust émis ne sont prouvés équivalents à la spec. | limite déclarée | matrice T15 |
| H9 | **CI et artefacts non signés** (D9) ; un job qui ne tourne qu'après fusion a déjà masqué un défaut (Miri bloqué sur `dev`). | limite déclarée | [AUDIT-BRIEF](../archive/audit/AUDIT-BRIEF.md) §4 |

## 4. Comment c'est testé (chiffres locaux, liés à un SHA, à rejouer)

| Méthode | Chiffre | Source |
|---|---|---|
| Conformance | 854 cas, 852 PASS (2026-12-08) | matrice T14 |
| Oracle trois moteurs (interpréteur / JIT / `rustc`) | 4 658 programmes, 296 traps, 0 divergence (lot `i128`) ; 6 000 programmes, 0 divergence (2026-11-18) | [T14-I128](../archive/reports/T14-I128-2026-11-28.md), AUDIT-BRIEF |
| Fuzz | lexer/parser 200 000 itérations, sema 100 000, 0 échec ; en CI : smoke seulement | AUDIT-BRIEF §3, matrice T3/T10 |
| Miri | CI Linux, `syntax` + `sema`, 164 tests, 0 échec ; **n'exécute pas le code JIT** | `.github/workflows/linux-qual.yml`, matrice T3 |
| TSan | workflow bloquant `tsan.yml` : corpus `run-pass` concurrent ×10, contrôle positif de course ; observation, pas preuve | `.github/workflows/tsan.yml` |
| Mutation ciblée | 219 mutants / 180 tués / 30 survivants triés / 9 non viables (dont `emit.rs` 36/30/6) | [CORE-1.0-FINAL-REPORT](../archive/reports/CORE-1.0-FINAL-REPORT.md) |
| Incrémental = complet | 81 éditions, diagnostics et faits identiques | [T13-STEP3](../archive/reports/T13-STEP3-PACKAGE-INCREMENTAL.md) |

Aucun de ces résultats n'est `PROVED`. Un audit par agent reste un audit
interne ; T4, T10, T12 et T15 attendent un audit humain externe, prévu en fin
de projet ([DEC-1220-3](../archive/decision/DECISIONS-2026-12-20.md)).

## 5. Pistes pour réduire les trous (non engagées)

Campagne adverse sur `merge_reused` (H1), test d'édition concurrente au JIT
(H2), lint de contrats vides (H3), modèle `loom` de la boîte aux lettres (H5),
verdict de build listant la base de confiance. Chacune demande un ticket.

## 6. Entrées non fiables : daemon, projet hostile, éditeur

Ajouté le 2026-12-24 après une revue interne (pas un audit). Portée `TESTED`
sur Linux ; les tests à liens symboliques sont Unix seulement.

### 6.1 `ravum-daemon`

| Sujet | Règle | Source |
|---|---|---|
| Transport TCP (`--listen`) | adresse de boucle locale seulement ; chaque connexion commence par le jeton aléatoire du démarrage (ligne `listening`) | `transport_auth.rs`, `tests/tcp_multi_client.rs` |
| Drapeaux `rustc` | liste d'autorisation stricte (lints, `cfg`, quelques `-C`, triplet `--target`), sur TCP, stdio et l'API | `flags.rs` |
| Mode stdio | pas de jeton : le processus parent est le seul client | binaire |

**Isolation du compilateur (DEC-1225-9).** Le code analysé est non fiable :
`include!`, `include_str!`, `include_bytes!`, `env!` et `#[path]` sont résolus par
`rustc`, et les diagnostics peuvent restituer ce qu'ils lisent.

| Plateforme | Variables | Fichiers |
|---|---|---|
| Linux avec Landlock | liste d'autorisation | lecture : `bin` et `lib` du sysroot, `/usr/lib*`, `/lib*`, `/etc/ld.so.cache`, sources de l'unité, dossiers des externs ; écriture : sortie et cache incrémental du contexte, `/dev/null` |
| Linux sans Landlock | liste d'autorisation | **non isolés** |
| macOS, Windows | liste d'autorisation | **non isolés** |

Variables transmises : `PATH`, `HOME`, `CARGO_HOME`, `RUSTUP_*`, `TMPDIR`, `TMP`,
`TEMP` et, sous Windows, les variables système ; `env!` peut donc lire celles-là.
Le champ `sandbox` de la ligne de démarrage (`ready` ou `listening`) donne l'état
réel : `enforced`, `partial` (ABI Landlock ancienne : la troncature n'est pas
contrôlée) ou `none` avec la raison. Par défaut le daemon démarre quand même ;
`--require-sandbox` (`require_sandbox` dans l'API) refuse de démarrer sur `none`.
Le repli sur `none` est décidé à l'ouverture ; une restriction qui échoue ensuite
fait échouer l'analyse. Source : `sandbox.rs`, `tests/sandbox.rs`.

**Non couvert** : le réseau et les autres ressources noyau ne sont pas restreints ;
Landlock n'empêche pas de savoir qu'un chemin existe ; les bibliothèques système
restent lisibles ; aucune limite de mémoire ou de disque. Un `rustc` configuré qui
n'est pas un proxy `rustup` est lancé tel quel, et s'il lui faut d'autres fichiers
(script enveloppe) le daemon tourne sans isolation, ce qu'il signale. Le processus
du daemon n'est pas isolé, et un verdict mis en cache sans isolation reste servi
depuis le même `--work-dir`. Sans isolation, qui possède le jeton (ou l'entrée
standard) doit être considéré comme pouvant lire les fichiers du daemon. Le jeton
circule en clair sur la boucle locale et sur la sortie standard : ne pas la
journaliser dans un fichier partagé.

### 6.2 Projet hostile ouvert avec `ravum-lang`

| Sujet | Règle |
|---|---|
| Choix du compilateur | `rustc` est lancé depuis un répertoire système : les `rust-toolchain(.toml)` du projet sont ignorés ; le choix vient de `RAVUM_RUSTC`, `RUSTUP_TOOLCHAIN` ou `rustup default`. `ravum-lang` ne lance pas `cargo`. |
| Écritures | fichiers temporaires à nom aléatoire, créés en exclusivité ; aucun lien symbolique suivi sous `.ravum/` |
| Noms de fichiers | les caractères de contrôle sont neutralisés dans le Rust généré |

**Non couvert** : exécuter le programme (`run`, `test`, `watch`, bloc DSP) et lier
une bibliothèque `[native]` exécute du code du projet ; les gestionnaires de
versions de `node` (voie wasm) qui lisent des fichiers de projet ; un autre
processus qui remplace un répertoire **pendant** la commande ; les outils de la
plateforme Rust (`ravum`, `ravum-daemon`, `cargo`) appliquent les conventions
de Rust, où un projet choisit sa toolchain et ses scripts de build.

### 6.3 Extension VS Code

Le serveur lancé vient de `ravum.server.path` (réglage de portée `machine`, qu'un
dossier ouvert ne peut pas définir), de `RAVUM_LSP_BIN`, ou d'une entrée absolue
de `PATH`. Aucun binaire du dossier ouvert n'est choisi automatiquement
(`test/unit/resolve.test.js`). Le serveur analyse les sources ouvertes sans les
exécuter ; sa robustesse face à des sources adverses relève du §3.

### 6.4 Réseau des programmes compilés

`http::get` et `http::post` refusent les caractères de contrôle dans l'URL sur les
trois moteurs. **Non couvert** : aucun délai réseau (connexion, lecture,
écriture) et aucune borne de `net::read_line` ; un pair silencieux ou bavard peut
bloquer ou faire croître un programme. Les fixer est une décision normative.

