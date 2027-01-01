# G6 — Inventaire des diagnostics (2026-12-25)

Aucun code produit modifié. Aucune ratification, aucun gate déclaré.

## Méthode

- SHA : `592b4b8` (`dev`). `rustc 1.95.0`, Linux 7.0.0-44, 16 threads.
- Binaire : `CARGO_BUILD_JOBS=3 flock -s <verrou> cargo build --release -p ravum-lang-cli`.
- Corpus : `g6-diagnostics-corpus/` (12 fichiers, 2 paquets ; `faults.json` liste les fautes injectées). Hors `conformance/`.
- Reproduction : `python3 docs/archive/reports/g6-diagnostics-corpus/measure.py target/release/ravum-lang`
- Données brutes (messages, tailles, scénarios LSP) : `g6-diagnostics-corpus/baseline-592b4b8.json`.
- Les « tokens » sont une **estimation** (octets / 4). Aucun modèle n'a été appelé. Aucun temps mesuré.

Ci-dessous, `NN` désigne `ravum-lang check docs/reports/g6-diagnostics-corpus/NN_*.rv` (ajouter `--json` ou `--sarif`).

## 1. Surfaces et formats existants

| Surface | Format | Contenu | Absent |
|---|---|---|---|
| `check`, `run`, `test`, `doctor` `--json` | enveloppe `schema_version: 1` | code, sévérité, phase, message, position (octets, ligne/colonne, UTF-16), notes en texte, `dependencies_digest` ; `contracts` pour `check` | empreinte des sources, symbole, attendu/observé structurés, `rule_id`, `feature_id`, `help`, `related` ; `labels` toujours `[]` |
| `check --sarif` | SARIF 2.1.0 | code, niveau, message, ligne/colonne | **notes**, phase, position secondaire |
| LSP `publishDiagnostics` | LSP | plage, sévérité, code, message (notes concaténées), `data.path` | `relatedInformation`, `version`, phase, position des notes |
| texte (`check`, `run`, `build`, `lint`, `watch`) | humain | extrait, caret, notes avec position | — |
| `watch --backend jit` | `fichier:l:c: CODE: message` | erreurs seulement | notes, extrait, avertissements (`commands/watch_jit.rs`) |
| `lint`, `build` | texte seul | `lint --json` et `build --json` sortent en code 2 (`unknown option`) | JSON |
| Daemon (ligne Rust, `ravum-protocol/src/diagnostics.rs`) | `DiagnosticSet` | **`source_snapshot_id`**, `is_current_for` | concerne les diagnostics `rustc`, pas ceux du langage |

`spec/language/diagnostics.md` (DRAFT) mentionne `labels`, `help`, `rule_id`, `feature_id`, `related`, `node_id` (§1, §7.1) : ils ne sont pas émis. La part obligatoire de ces champs est à trancher.

## 2. Constats

### 2.1 LSP et snapshot obsolète

| Id | Constat | Reproducteur (`measure.py`, `lsp_scenarios`) |
|---|---|---|
| L1 | **Diagnostics périmés jamais effacés** pour un fichier non ouvert. `publish()` ne vise que les fichiers ayant des diagnostics et les documents ouverts (`ravum-lang-lsp/src/server.rs`). | `A2` : `util.rv` fautif et fermé, corrigé sur disque, `didChangeWatchedFiles` : `check` sort 0, aucune publication pour `util.rv`. `A` : même chose en retirant `mod util;`. |
| L2 | Après une édition qui laisse la liste identique, **rien n'est publié** : le client ne peut pas savoir que la version 2 est analysée. | `B` : 1 publication en v1, 0 en v2. |
| L3 | Aucune `version` dans `publishDiagnostics` ; le JSON CLI n'a pas d'empreinte des sources. Un résultat ne peut pas être rattaché à un snapshot. | `B` (`publish_has_version_field: false`) ; `05 --json`. |

### 2.2 Différences CLI / LSP

- Sur les 14 cas, **mêmes codes dans le même ordre**, y compris manifeste (`pkg_bad_edition`) et `main` absent (10).
- L4 : la position secondaire (« premier déplacement ») est dans la note CLI (`06_use_after_move.rv:3:13`), absente en LSP et SARIF (`C`).
- Différences de périmètre lues dans le code : le LSP analyse toujours le profil `core` ; les codes `E-HR-*` et `E-DSP-*` n'y apparaissent pas (`check --reload`, `--dsp-block`).
- Lu dans le code, sans reproducteur : le LSP ne déduplique pas et trie sans le message (`analysis.rs`), contrairement à `DiagnosticBag::sort`.

### 2.3 Cascades, redondances, masquage

| Id | Cas | Constat |
|---|---|---|
| C1 | 03 | 1 parenthèse manquante → **6** `E-PARSE-EXPECTED`, plusieurs à la même colonne (1:13 ×2, 1:20 ×3). Pas de resynchronisation du parseur. |
| C2 | 01 | Chaîne non fermée → `E-LEX-STRING` **puis** `E-PARSE-EXPECTED` induit à 3:1. À confronter à DIAG-4.2. |
| R1 | 05, 08, `pkg_module_error` | `E-TYP-MISMATCH` **et** `E-TYP-RETURN` sur la même plage, même information. |
| R2 | 12 | Un type inexistant → 4 `E-RES-UNKNOWN`, sans regroupement. |
| R3 | 07 | Une cause (`println` sous `effects()`) → 3 `E-EFF-UNDECLARED`. Les trois signatures sont bien à modifier : regroupement souhaitable, pas suppression. |
| M1 | 09 | Une erreur hors fonction **masque** l'erreur de type indépendante : 1 faute signalée sur 2 (arrêt volontaire, `check.rs`). |

### 2.4 Ambiguïté et utilité

- A1 : les messages d'ownership sont **en français**, les autres en anglais (06 ; `own/checker_a.rs`, `own/checker_b.rs`).
- A2 : `E-EFF-UNDECLARED` pointe le début de la fonction et le message ne nomme pas l'effet manquant ; il faut lire les notes (07), que SARIF supprime.
- A3 : 04 (`unknown name `ad``) ne propose pas `add`.
- A4 : attendu/observé n'existent que dans le texte du message (05, 11).
- `E-IO`, `E-TOOL`, `E-BUILD` sont émis sans ligne au registre §3 ; `tools/registry_audit.py` les traite comme codes d'outillage et passe (`ravum-lang check absent --json` → `E-IO`, phase `tool`).

### 2.5 Instabilité

Aucune observée : sortie `--json` identique sur 5 exécutions pour les 14 cas. `NOT_RUN` : Windows/macOS, stabilité sous éditions aléatoires, oracle LSP incrémental/froid (existant, non relancé).

### 2.6 Taille (baseline)

| Total, 14 cas (31 diagnostics, 18 fautes) | Octets |
|---|---|
| texte (stdout + stderr) | 6 916 |
| `--json` | 20 732 (≈ 5 178 tokens estimés) |
| dont tableaux `diagnostics` | 11 752 |
| `--sarif` | 10 850 |
| LSP (tableaux `diagnostics`) | 7 838 |

- 43 % du JSON est de l'enveloppe et du `summary` (empreinte vide répétée deux fois, `effects`, etc.).
- Chaque diagnostic répète la position : sur 06, champs plats 81 octets + `primary` 149, sur 435. Les champs plats sont un contrat de compatibilité (`json_schema_v1_fields.rs`, `json.rs`) : ne pas les retirer en v1.
- En succès, `summary` liste les effets de toutes les fonctions : 455/831 octets (`calculator`), 616/994 (`dsp-gain-iir`). La croissance avec la taille du projet n'a pas été mesurée.

## 3. Améliorations priorisées

| P | Action | Vise | Compatibilité |
|---|---|---|---|
| 1 | LSP : publier `[]` pour tout URI du paquet précédemment diagnostiqué et désormais sain | L1 | correctif |
| 2 | LSP : ajouter `version` et republier à chaque nouvelle version | L2, L3 | additif |
| 3 | Parseur : resynchronisation, un diagnostic par position, pas de parse induit après erreur lexicale | C1, C2 | sorties attendues à vérifier |
| 4 | Ne garder qu'un des deux codes `E-TYP-MISMATCH`/`E-TYP-RETURN` | R1 | change des codes attendus : ne pas affaiblir de test  ; décision requise |
| 5 | Positions secondaires structurées : `labels` (JSON), `relatedInformation` (LSP), `relatedLocations` (SARIF) | L4 | additif |
| 6 | Messages d'ownership dans la langue des autres | A1 | message non contractuel (DIAG-1.2) |
| 7 | `source_digest` dans l'enveloppe (reprendre l'idée `source_snapshot_id` du protocole) | L3 | additif v1 |
| 8 | Champs optionnels `expected`/`found`/`symbol` ; effet manquant dans le message ; suggestion de nom marquée `unverified` | A2–A4 | additif |
| 9 | Regroupement des causes communes (`related`) | R2, R3 | additif |
| 10 | Option de sortie compacte et diff entre deux snapshots (ajoutés / retirés / inchangés) | taille | opt-in ; à prototyper après 7 |
| — | Masquage M1 : mesurer d'abord sa fréquence | M1 | risque d'augmenter la cascade |

## 4. Plan de mesure avant / après

Même corpus, même commande, SHA base et candidat ; publier les deux JSON.

| Métrique | Base `592b4b8` | Critère |
|---|---|---|
| diagnostics / fautes | 31 / 18 | baisse sans perdre de faute |
| fautes signalées au premier passage (proxy des tentatives ; relevé manuel) | 17 / 18 | jamais en baisse |
| octets texte / JSON / LSP | 6 916 / 20 732 / 7 838 | tout champ ajouté publie son surcoût |
| scénarios LSP A, A2 (effacement) | échec | publication `[]` |
| scénario B (publication v2) | 0 | 1, avec `version: 2` |
| positions secondaires en LSP / SARIF (06) | 0 / 0 | 1 / 1 |
| déterminisme (5 runs) | 14/14 | 14/14 |

**Tentatives, temps de correction, suggestions invalides : `NOT_RUN`** (exigent un modèle, protocole G2). Les mesurer avec ces 14 programmes : boucle `check --json` → correction → `check`, mêmes modèle et budget avant/après, plusieurs répétitions, succès jugé par un fichier corrigé attendu non visible de l'agent (à écrire avant l'essai). Ajouter un corpus tenu à l'écart pour éviter d'optimiser pour ces 14 cas.

## 5. Suite : bornes et cascades (base `b762653`)

L1 à L4 (hors SARIF `relatedLocations`) étaient déjà corrigés. Ce lot traite la
taille de sortie, `-32700`, C1 (partiellement), C2, A2, les notes SARIF et l'écart
de tri et de déduplication entre CLI et LSP.

Programmes erronés générés (octets, texte / `--json` / SARIF), binaires release :

| Programme | Avant | Après |
|---|---|---|
| 500 noms inconnus | 13 081 / 36 724 / 24 197 | 13 066 / 36 709 / 24 182, « 400 more » |
| 5 000 erreurs sur une ligne | 10 480 889 / 36 238 / 23 981 | 35 437 / 36 224 / 23 967 |
| identifiant de 100 000 caractères | 300 246 / 100 983 / 100 424 | 1 634 / 1 992 / 1 433 |

Corpus des 14 cas (`measure.py`) : 31 → 27 diagnostics pour 18 fautes injectées ;
texte 6 916 → 6 312, `--json` 20 732 → 19 248, SARIF 10 850 → 9 993 octets.

Restent ouverts : R1 (décision requise), R2, R3, A1, A3, A4, M1, champs
`labels`/`source_digest`, `--json` pour `lint` et `build`. Aucune borne globale
sur un paquet (100 par fichier). DIAG-1.7 fait du marqueur une erreur : plus de
100 avertissements dans un fichier font échouer la vérification (inchangé, à
trancher dans la spécification si ce n'est pas voulu).

## Limites

- Corpus petit, écrit par l'auteur de l'inventaire ; il n'estime aucune fréquence réelle.
- Phases couvertes par reproducteur : lex, parse, modules, resolve, types, ownership, effects. `reload`, `codegen`, contrats, `rt`, `dsp` : **non inventoriés par reproducteur**.
- Daemon : lecture du code seulement.