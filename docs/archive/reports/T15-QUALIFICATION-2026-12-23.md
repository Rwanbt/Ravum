# T15 — requalification du backend de développement (2026-12-23)

Demande du responsable : valider T15. Ce rapport **re-mesure** les trois
critères. Il **ne change aucun statut** dans la matrice (T15 reste `PARTIAL`).
État des preuves : `TESTED`. Aucun `PROVED`, aucun audit humain ou externe.

## Contexte

| | |
|---|---|
| Source | `40d261e83cc41f325c63d7d5101c91e412524088` (`qual/t15` = `dev` + commits de tests) ; générateur concurrent ajouté ensuite en `5a3d453` (test seul) |
| Machine | AMD Ryzen 7 2700, 16 fils, 31 Gio, Linux 7.0.0-44 x86-64 |
| Outils | rustc 1.95.0 (59807616e), Cranelift 0.116 |
| Charge | charge à 1 min entre 1,2 et 2,5 pendant les mesures de temps ; jusqu'à ≈ 6 pendant les campagnes différentielles (non chronométrées) |

`TMPDIR/TMP/TEMP=/var/tmp/t15-qual`, `CARGO_TARGET_DIR=$PWD/target`,
`CARGO_BUILD_JOBS=6`.

## Critère 1 — backend de développement direct : **tenu** (sur le sous-ensemble accepté)

`ravum-lang-jit` compile l'IR en mémoire avec Cranelift ; `ravum-lang watch
--backend jit` l'utilise sans appeler `rustc`.

Couverture du corpus : recensement `ir_refusal_census` **169/172** programmes
abaissés ; parité **201** abaissés, **4** refusés. Refus nommés (jamais
approximés) rencontrés :

- appels `extern` (`abs`, `llabs`) ;
- type `Future` à côté de threads ;
- `task::*` dans un programme qui a aussi threads, canaux ou sockets ;
- `Channel<i64>` lié dans un bloc interne (accepté au niveau d'une fonction).

Les deux derniers ont été trouvés en écrivant le générateur ci-dessous : la voie
`rustc` accepte ces programmes, la voie JIT les refuse.

## Critère 2 — 0 divergence contre la voie B : **tenu** sur ce qui a été exercé

**Aucune divergence observée** (sortie, code de fin, traps). Cela n'établit pas
l'équivalence.

### Contre `rustc` (voie B)

| Oracle | Volume | Comparé | Résultat |
|---|---|---|---|
| `random_programs_campaign`, graines 0, 1 000 000, 2 000 000 | 6 000 programmes, tous exécutés par les trois moteurs | sortie, classe de fin (ok / panic) | 0 divergence, 0 plantage, 0 refus |
| `random_concurrency_campaign` (**nouveau**), graines 0..1500 | 1 500 programmes (870 sorties 0, 449 sorties 1, le reste `process::exit`) ; ordonnancement `det`, graine = graine % 7 | sortie, code de fin, message de panic | 0 divergence, 0 refus |
| `arena_fuzz_long` | 300 programmes | sortie, verdict | 0 divergence |
| `ownership_fuzz_long` | 600 générés, 201 acceptés, 399 refusés par le vérificateur | sortie, panic | 0 échec |
| `three_engine_parity` | **201/201** cas (26 `run-fail`, 6 multi-fichiers) | sortie, stderr, code, fichiers | identiques |
| `ravum-lang-cli` complet, release (`jit_*_rustc`, `ir_*_rustc`, `watch_jit`, `core_machine_differential`, …) | 331 tests, 6 ignorés (mesures et campagnes) | selon le test | 331 passés, 0 échec |

### Contre l'interpréteur et la machine de référence (pas `rustc`)

`cargo test -p ravum-lang-ir -p ravum-lang-jit` (debug, vérificateur Cranelift
actif) : **217 passés, 0 échec, 5 ignorés**. Volumes affichés : 1 805
programmes scalaires (131 traps), 600 agrégats (340 traps), 8 058 méthodes,
3 775 `checked_*`, 614 + 614 enums, 817 `math::*`, 4 658 en 128 bits
(296 traps), 59 programmes du corpus machine, 143 + 20 cas du corpus.

### Ce que les générateurs couvrent, et ne couvrent pas

| Générateur | Couvre | Ne couvre pas |
|---|---|---|
| `differential.rs`, `methods`/`enums`/`i128` | arithmétique, casts, agrégats, enums, traps | tas, concurrence, E/S |
| `random_programs` | modules, imports, noms en collision, `i64`, structs, méthodes, récursion bornée ; programmes petits (≈ 33 lignes survivantes, ≈ 7 lignes de sortie) | génériques, tas, traps, concurrence |
| `arena_fuzz`, `ownership_fuzz` | `Arena`, `Vec`, `Map`, `String`, emprunts | concurrence, génériques utilisateur |
| `random_concurrency` (nouveau) | threads (joints ou abandonnés), canaux à plusieurs producteurs, `Sender`/`JoinHandle` dans `Vec` et struct, tâches `async` avec `yield`, `impl<T>` sur `i64` et `String`, traps injectés, `process::exit` | **réseau** (refusé par `det`), `timeout`, handles `TcpListener`/`TcpStream`/HTTP, canaux d'autre chose que `i64`, blocage mutuel, hot swap |

Réseau, `timeout` et handles réseau ne sont couverts que par des programmes
écrits à la main (`ir_threads_net_rustc`, `ir_handles_rustc`, `async_net_*`,
`ir_tasks_rustc`). Les contrats, flottants formatés et `extern` ne sont pas
générés. Le hot swap n'a pas d'oracle génératif contre `rustc` : tests écrits
(`hot_swap`, `hot_threads`, `hot_text_methods`, `dsp_hot`, `migrate`,
`replay`, `watch_jit`).

### Échec observé : budget temps réel (`rt_budget`), lié à T16

En release, `a_spinning_edit_costs_less_than_one_block_then_rolls_back` exige
un coût CPU < 1 333 µs et mesure ici **0,44 à 1,6 ms** :

- premier passage complet : **échec** (1,386 ms) ;
- seul, 20 fois : 1 échec ;
- fichier complet, 10 fois : 5 échecs (1,36 à 1,62 ms).

En debug le test est passé (un passage). Le repli lui-même est correct
(`y = 0,5`) ; c'est le **délai** qui n'est pas tenu de façon stable sur cette
machine. Seuil non modifié, test non ignoré. Ce n'est pas une divergence avec
`rustc`, mais c'est un test rouge intermittent du moteur JIT à traiter.

## Critère 3 — gain de temps mesuré : **tenu**

Binaire `ravum-lang` **release** ; la voie `rustc` construit en debug (boucle de
développement). Script : `scripts/t15-bench.py` (la version versionnée ne
diffère de celle exécutée que par les chemins configurables). p50 / p95 en ms ;
10 départs à froid, 20 éditions ; édition d'une ligne dans `main`, temps
jusqu'à l'apparition de la nouvelle sortie.

### À froid (processus neuf, sans cache, jusqu'à la première sortie, sans sondage)

| Corpus (lignes) | `rustc` (`run`) | JIT | Gain p50 |
|---|---|---|---|
| synth100 (1 207) | 685 / 725 | 51 / 59 | ×13 |
| synth800 (9 607) | 1202 / 1227 | 220 / 229 | ×5,5 |
| ledger (1 113) | 983 / 1026 | 53 / 77 | ×19 |
| todo (271) | 648 / 672 | 15 / 22 | ×42 |
| log-report (110) | 629 / 684 | 8 / 16 | ×77 |
| calc (124) | 611 / 641 | 7 / 18 | ×83 |
| matrix (78) | 613 / 627 | 6 / 12 | ×100 |
| workers (59, threads) | 790 / 822 | 18 / 24 | ×45 |

Côté JIT, « à froid » est `watch --backend jit` (il n'y a pas de `run` JIT).

### Édition → résultat

| Corpus | `rustc`, `run` relancé (sans sondage) | `rustc`, `watch --run` | JIT, `watch` | Gain p50 (`watch`) |
|---|---|---|---|---|
| synth100 | 698 / 730 | 845 / 967 | 90 / 123 | ×9 |
| synth800 | 1181 / 1234 | 1303 / 1469 | 177 / 210 | ×7 |
| ledger | 947 / 981 | 1111 / 1236 | 108 / 151 | ×10 |
| todo | 656 / 700 | 803 / 861 | 59 / 107 | ×14 |
| log-report | 645 / 669 | 832 / 885 | 55 / 100 | ×15 |
| calc | 621 / 664 | 770 / 879 | 69 / 93 | ×11 |
| matrix | 615 / 645 | 786 / 869 | 63 / 95 | ×12 |
| workers | 798 / 826 | 946 / 1055 | 83 / 112 | ×11 |

Les deux boucles `watch` ne sondent pas à la même fréquence (`rustc` 250 ms,
JIT 100 ms) : une partie du gain `watch` vient de là. La colonne sans sondage et
le tableau à froid confirment le gain sans ce biais.

Compilation seule (`jit_build_time`, meilleur de 5) : 100 fonctions, front
6,3 ms + JIT 20,8 ms ; 800 fonctions, front 65 ms + JIT 164 ms. En édition à
chaud sur 800 fonctions, une seule fonction est recompilée (2,5 ms) et le front
(114 ms) domine.

Limites : une machine, Linux seul, huit corpus, édition de `main` seulement,
pas de mesure mémoire ni de qualité du code produit ; `ledger`, `todo` et `log-report`
s'arrêtent après le message d'usage (aucun argument) : seul le temps de
compilation et de démarrage est mesuré.

## Sites `unsafe` du JIT : **non audités par un humain**

`python3 tools/unsafe_audit.py` : `PASS` (le code correspond à l'inventaire ;
ce n'est pas un audit). Détail dans
[`UNSAFE-INVENTORY.md`](../../ffi/UNSAFE-INVENTORY.md) ; #7b, #8, #9 ont eu une
revue **interne** par un agent seulement.

| # | Lieu | Objet |
|---|---|---|
| 7 | `lib.rs`, `exec::call` | `transmute` du code généré et appel |
| 7b, 7c | `exec::call1`, `call2` | entrées DSP et `migrate` |
| 7d | `rv_print`, `rv_print128`, `rv_heap` | pointeurs de contexte, sortie, textes |
| 7e | `rv_i128_mul` | contexte |
| 7f | `rv_host_call` | arguments et résultat d'appel hôte |
| 7g | threads, tâches, `timeout` | accès au même environnement depuis plusieurs fils |
| 8 | `hot.rs`, `raw::{take, reclaim}` | `Box::from_raw` |
| 9 | `hot.rs`, `raw::free_module` | libération du code machine |

`call4` (entrée HostCall) a la même forme que #7b mais n'est pas nommé dans
l'inventaire : à ajouter. La sûreté du **code généré** n'est pas couverte par
ces arguments (validation de l'IR, vérificateur en debug, oracles). Pas de
validation de traduction (ADR-018, toujours `PROPOSED`).

## Verdict

| Critère | Verdict |
|---|---|
| 1. Backend direct | **tenu** sur le sous-ensemble accepté ; refus listés |
| 2. 0 divergence contre la voie B | **tenu** sur les volumes ci-dessus ; réseau, `timeout` et hot swap sans oracle génératif |
| 3. Gain mesuré | **tenu** (×5,5 à ×100 à froid, ×7 à ×15 en `watch`) |

Avant un passage de statut, restent à décider par le responsable : le test
`rt_budget` intermittent, l'audit humain des sites `unsafe` (V2-G3 le place en
dernier), et si les refus ci-dessus sont acceptables. ADR-018 demande aussi des
mesures de mémoire, taille et latence, non faites ici.

## Commandes

```
cargo test -p ravum-lang-ir -p ravum-lang-jit --no-fail-fast -- --nocapture
cargo test --release -p ravum-lang-jit --no-fail-fast
cargo test --release -p ravum-lang-cli --no-fail-fast -- --nocapture
cargo test --release -p ravum-lang-jit --test ownership_fuzz --test arena_fuzz -- --ignored --nocapture
cargo test --release -p ravum-lang-cli --test three_engine_parity parity -- --exact --ignored --nocapture
RAVUM_RANDOM_COUNT=2000 RAVUM_RANDOM_SEED=<0|1000000|2000000> RAVUM_RANDOM_BUDGET_SECS=3600 \
  cargo test --release -p ravum-lang-cli --test random_programs random_programs_campaign -- --ignored
RAVUM_CONC_COUNT=1500 cargo test --release -p ravum-lang-cli --test random_concurrency \
  random_concurrency_campaign -- --ignored --nocapture
RV_N=800 cargo test --release -p ravum-lang-jit --test differential jit_build_time -- --ignored --nocapture
python3 scripts/t15-bench.py
```

## Addendum : cas non couverts corrigés (DEC-1223-12, IR 1.28)

Le corps du rapport décrit l'état mesuré avant ce lot. Désormais acceptés, sur
preuves `TESTED` (`ir_mixed_rustc`, `random_concurrency`) :

- `task::*` avec threads, canaux et sockets (une tâche occupe son fil : un
  appel bloquant retient les autres tâches, comme dans la publication) ;
- extrémités de canal et `JoinHandle` passées à `task::spawn` ;
- handle lié dans un bloc interne, libéré à la fin du bloc ;
- `Future` conservée (variable, champ) puis `.await`.

Restent refusés : appels `extern` (DEC-1223-8) ; `Future` conservée d'une
`async fn` générique ou recevant un agrégat, une référence ou un handle ;
`block_on`, `spawn` ou `timeout` sur une `Future` conservée. La représentation
d'une `Future` conservée est un mot du tas propre à l'IR, pas une opération de
la table hôte (DEC-1220-1 admettait cette dernière forme).
