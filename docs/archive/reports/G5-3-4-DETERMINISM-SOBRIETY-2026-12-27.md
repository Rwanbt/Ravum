# G5.3 / G5.4 — Déterminisme et sobriété

- **Date** : 2026-12-27. **Base** : `dev` `b762653` ; les « après » sont le commit
  qui contient ce rapport.
- **Machine** : Linux 7.0.0-44, 16 fils, 30 Gio, rustc 1.95.0, partagée
  (charge 2,5 à 11). Durées et pourcentages indicatifs, une série par mesure.
- **Preuve** : `TESTED` / mesuré sur cette machine ; rien n'est `PROVED`.

## 1. Déterminisme (G5.3)

| Sujet | Tests existants |
|---|---|
| Record/replay (E/S, réseau, threads) | `det_run`, `det_net_threads` ; hot swap : `ravum-lang-jit/tests/replay.rs` |
| Graines, ordonnancement | `det_run`, `ir_threads_rustc`, `ir_channels_rustc`, `random_concurrency` |
| Délais, annulation, horloge virtuelle | `async_net_timeout`, `net_timeouts`, `ir_tasks_rustc`, `run_interrupt`, `watch_continuity` |
| Hot reload, migration | `migrate`, `migrate_lossless`, `replay`, `hot_endurance`, `random_hot_swap` |
| Collections, sorties du compilateur | `determinism_guard` (ni `HashMap` ni `HashSet`), `build_verdict`, `build_isolation`, `exec_determinism` |
| Parité des trois moteurs | `jit_*_rustc`, `ir_*_rustc`, `random_programs`, `three_engine_parity` (lancé à la main) |

Lacune trouvée : parmi les tests toujours exécutés, aucun ne comparait les
valeurs non finies, les conversions saturantes (EXPR-10.4), l'arrondi et `%`
sur les trois moteurs. Ajout : `jit_float_edges_rustc` (rustc debug et release,
interpréteur, Cranelift). Aucune divergence sur ses entrées.

Non couvert (`NOT_RUN`) : rejeu entre plateformes (non garanti, DET-7),
Windows et macOS pour cet ajout avant la CI.

## 2. Sobriété (G5.4)

Profil `release`. Paquets générés par `tools/gen_scale_corpus.py` :
966 lignes (40 modules × 4) et 6 606 lignes (150 × 8). CPU et RSS lus dans
`/proc` (processus surveillé et enfants terminés), repos mesuré sur 30 s ;
commandes ponctuelles avec `/usr/bin/time`.

### Commandes

| Commande | 966 l. : CPU, RSS max | 6 606 l. : CPU, RSS max |
|---|---|---|
| `check` | 0,01 s, 8 Mio | 0,06 s, 21 Mio |
| `build` | 0,80 s, 197 Mio | 1,23 s, 220 Mio |
| `build --release` | 1,70 s, 219 Mio | 2,26 s, 245 Mio |

### Au repos

| Processus | CPU | RSS |
|---|---|---|
| `watch` | 0,17 % / 0,53 % | 12 / 41 Mio |
| `watch --backend jit`, avant | 1,5 % / 5,8 % | 13 / 35 Mio |
| `watch --backend jit`, après | 0,43 % / 1,6 % | 13 / 35 Mio |
| `lsp`, document ouvert (6 606 l.) | 0,00 % | 31 Mio |
| `ravum-daemon` stdio | 0,00 % | 3,4 Mio |
| `ravum-daemon --listen`, avant | 0,43 %, 99 réveils/s | 3,4 Mio |
| `ravum-daemon --listen`, après | 0,00 %, 0 réveil/s | 3,4 Mio |

### En édition et en longue durée

| Boucle | CPU par édition | RSS |
|---|---|---|
| `watch`, 300 éditions, 966 l. | 0,84 s (surtout `rustc`) | stable à 12,6 Mio dès la 60ᵉ |
| `watch`, 30 éditions, 6 606 l. | 1,36 s | stable à 41 Mio |
| JIT, 2 000 éditions, 966 l. | 19 ms | 13,1 → 16,0 Mio, stable dès la 400ᵉ |
| `lsp`, 500 éditions, 966 l. | 5 ms | stable à 11,1 Mio |
| `lsp`, 200 éditions, 6 606 l. | 29 ms | stable à 35 Mio |

Quand chaque édition **ajoute** une fonction, la mémoire du JIT suit la taille
du programme (13 → 22 Mio pour 200 fonctions ajoutées à 966 lignes). Démarrage
du JIT : 40 ms (161 fonctions), 231 ms (1 201 fonctions).

## 3. Corrigé

1. `ravum-daemon --listen` scrutait `accept` toutes les 10 ms. `accept` est
   désormais bloquant ; `shutdown` réveille l'écoute (`tcp_multi_client`).
2. `watch --backend jit` résolvait deux fois le chemin canonique de chaque
   source toutes les 100 ms. Seuls les liens et les chemins hors de `src` sont
   résolus (test `package_files_are_canonical_and_listed_once`).

## 4. Constaté, non corrigé : croissance de `.ravum/build/`

`build/` garde un répertoire par identité de build : environ 192 Kio par
édition construite à 966 lignes (5,3 → 61 Mio en 300 éditions) et 486 Kio à
6 606 lignes. La croissance est linéaire et sans borne ; `cache clean` la
supprime. L'absence d'éviction automatique est le comportement documenté de
Core 1.0 (`crates/ravum-lang-cli/README.md`) : la changer relève de la
politique des ressources. Proposition : sous `watch`, ne garder que les N
derniers répertoires créés par la session, sans toucher à ceux qu'un build
concurrent utilise.

**Suite (DEC-1227-4)** : proposition approuvée et appliquée avec N = 5. La
croissance décrite ci-dessus est désormais bornée pour une session `watch` ;
les commandes ponctuelles n'évincent toujours rien.

## 5. Non mesuré (`NOT_RUN`)

Daemon en cours d'analyse (voir les bancs `ravum-daemon-bench` existants),
`watch --reload` (voir G4.5), limite mémoire imposée, machine de 16 Gio,
énergie, Windows et macOS.

## Reproduction

```text
cargo build --release -p ravum-lang-cli -p ravum-daemon
python3 tools/gen_scale_corpus.py --modules 40 --fns 4 --out <dir>
/usr/bin/time -v target/release/ravum-lang build <dir>
target/release/ravum-lang watch <dir> [--backend jit]   # puis éditer src/main.rv
cargo test -p ravum-lang-cli --test jit_float_edges_rustc
```
