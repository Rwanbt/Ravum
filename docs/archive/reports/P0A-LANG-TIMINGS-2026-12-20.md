# P0A-LANG-TIMINGS — latence édition → diagnostic d'un programme `.rv` (2026-12-20)

> **Document de mesure, pas une revendication.** Chiffres locaux, liés au SHA,
> à la machine et aux commandes ci-dessous. Aucun gate n'est marqué `PASS` ;
> le registre `docs/roadmap/CORE-1.0-GATE-MATRIX.md` reste la référence.

## 1. Identités

| Élément | Valeur |
|---|---|
| SHA mesuré | `609cdc47444aff1b863399e82b615362a50b0c22` (`origin/dev`) + le banc de cette PR (aucun code produit modifié) |
| Machine | Linux 7.0.0-44-generic x86-64, AMD Ryzen 7 2700 (8 cœurs / 16 threads), 32 Go RAM |
| Toolchain | `rustc 1.95.0 (59807616e 2026-04-14)`, profil `release` |
| Critère D8 | charge 1 min avant **2,37**, après **2,45** ; seuil 0,25 × 16 = 4,0 → **au repos** (relevé `/proc/loadavg`) |
| Réserve | d'autres agents compilaient sur la machine pendant la session ; D8 est respecté aux deux relevés mais pas garanti entre eux. La campagne CLI (§4) a été relevée à 3,47 (toujours < 4,0). |

Commandes exactes :

```bash
export CARGO_TARGET_DIR=$PWD/target
scripts/lang-edit-latency.sh 30 3          # 30 mesures + 3 de chauffe, par corpus
cargo build --release --jobs 2 -p ravum-lang-cli --bin ravum-lang
target/release/ravum-lang check target/lang-edit-latency/scale-36k --json --timings   # ×11, 1ʳᵉ écartée
```

Corpus (`tools/gen_scale_corpus.py`, déterministes) : `--preset 1000` (1 021
lignes `.rv`, 35 modules), `--preset 5000` (5 106 lignes, 150 modules),
`--modules 150 --fns 48` (36 606 lignes, 150 modules). Sortie brute :
`target/lang-edit-latency/report.json` (non versionnée).

## 2. Ce qui est mesuré

Le banc (`crates/ravum-lang-lsp/examples/edit_latency.rs`) modifie **le corps**
de `f{K}_1` dans le module du milieu (`return value + N;`, N change à chaque
édition, signature inchangée, paquet toujours valide — toute erreur interrompt
le banc). Trois chemins, en processus :

- **session** : `load_package_with_parse_cache` + `ravum_lang_incr::package::check_package`
  avec l'état précédent (chemin incrémental T13) ;
- **full** : la même édition, vérifiée sans état (référence non incrémentale) ;
- **lsp** : `Server::handle(textDocument/didChange)` jusqu'au retour du
  gestionnaire (analyse complète + index + calcul des diagnostics à publier).
  Le transport JSON-RPC/stdio, le client et l'affichage **ne sont pas** comptés.

Percentiles au rang le plus proche (30 valeurs ⇒ p95 = 29ᵉ).

## 3. Résultats (ms)

| Corpus | lsp p50 | **lsp p95** | session p50 | session p95 | dont load p50 | dont check p50 | full p50 | full p95 | corps réutilisés / revérifiés |
|---|---|---|---|---|---|---|---|---|---|
| 1 021 l. | 10,7 | **11,9** | 9,1 | 9,4 | 2,8 | 6,3 | 5,1 | 5,3 | 172 / 4 |
| 5 106 l. | 68,0 | **75,6** | 58,8 | 62,5 | 19,0 | 39,9 | 34,4 | 36,9 | 896 / 5 |
| 36 606 l. | 703,6 | **753,3** | 686,3 | 736,6 | 32,5 | 653,0 | 145,2 | 167,9 | 7 154 / 47 |

Aucun repli « full » de la session incrémentale (`full_fallbacks = 0`).

## 4. `ravum-lang check --timings --json` par phase (processus complet, 10 mesures)

`--timings` existait déjà (`scripts/lang-timings.ps1`, `docs/archive/reports/LANG-TIMINGS.md`) ;
il est réutilisé, pas dupliqué. p50 (p95), ms :

| Corpus | load | parse | resolve | typeck | effects | own | total |
|---|---|---|---|---|---|---|---|
| 1 021 l. | 4,2 (9,4) | 2,8 (6,1) | 0,5 (1,5) | 1,8 (2,8) | 0,2 (0,2) | 0,8 (0,9) | 10,4 (19,4) |
| 5 106 l. | 26,4 (40,4) | 13,7 (20,4) | 2,4 (2,6) | 9,2 (10,3) | 1,1 (1,5) | 4,2 (4,9) | 56,6 (79,3) |
| 36 606 l. | 55,6 (60,5) | 78,3 (84,6) | 15,2 (17,6) | 68,6 (76,5) | 9,8 (11,7) | 31,6 (35,9) | 263,2 (283,6) |

`check` n'est pas incrémental (pas de compteur de corps réutilisés) ; aucune
phase `traps` distincte n'est exposée par `--timings`.

## 5. Comparaison honnête à la cible P0-A « diagnostic p95 < 50 ms »

- **~1k lignes : sous la cible** (lsp p95 11,9 ms) sur ce corpus synthétique.
- **~5k lignes : au-dessus** (lsp p95 75,6 ms).
- **~36k lignes : très au-dessus** (lsp p95 753 ms, ×15).
- **Constat défavorable principal** : le chemin incrémental est **plus lent**
  que la revérification complète à toutes les tailles (×1,8 à 1k, ×1,7 à 5k,
  **×4,7 à 36k** : 653 ms de `check_package` contre 145 ms de `full` au total).
  Seuls 47 corps sur 7 201 sont revérifiés, donc le coût est le surcoût fixe de
  l'incrémental (empreintes, copie des textes, réutilisation des faits), pas la
  revérification. Le serveur LSP emprunte ce chemin : c'est le premier levier
  pour P0-A, à instruire dans une issue dédiée (non corrigé ici).

Verdict : **P0-A non atteinte** pour un programme `.rv` au-delà de ~1k lignes ;
mesurée, `MEASURED` — ni `PASS` ni `PROVED`.

## 6. Limites

- Corpus synthétiques (chaînes d'appels régulières), pas un projet réel.
- Une machine, une session ; pas d'isolation CPU, charge relevée seulement
  avant/après.
- Latence LSP en processus : sans transport, sans client, sans debounce.
- Une seule forme d'édition (corps d'une fonction) ; une édition de signature
  ou d'en-tête de module n'est pas mesurée.