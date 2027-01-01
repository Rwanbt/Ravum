# Temps réel DSP — mesures sur cadence simulée (G7)

- **SHA mesuré** : `537c50d2` (`dev`) plus les seuls ajouts de cette branche
  (`ravum-dsp-harness::pacing`, `tests/dsp_realtime_measures.rs`) ; aucun code
  produit modifié.
- **Machine** : AMD Ryzen 7 2700 (16 processeurs logiques), Linux 7.0, rustc
  1.95.0, gouverneur `schedutil`.
- **Statut : indicatif.** La machine était partagée (charge moyenne sur une
  minute : au repos 2,4 à 2,9 pour les séries JIT et 3,1 à 4,7 pour les séries
  natives `--release` ; sous charge jusqu'à 6,6 en JIT et 5,4 en natif) et le verrou de mesure exclusif n'a pas pu être obtenu. Ce ne
  sont pas des mesures au calme.
- **Périphérique audio réel : `NOT_RUN`.** Aucun pilote, aucune priorité temps
  réel, aucun XRUN. Un maximum observé n'est pas un WCET. Rien ici ne qualifie
  du hard real-time.
- Données brutes : [`benchmarks/dsp-realtime/results/`](../../../benchmarks/dsp-realtime/results/).

## Commandes

```text
cargo test -p ravum-dsp-harness -p ravum-lang-audio -p ravum-patch-host
cargo test -p ravum-lang-cli --test dsp_block --test dsp3_block --test opaque_dsp_block
cargo test -p ravum-lang-jit
cargo test --release -p ravum-lang-cli --test dsp_realtime_measures -- --ignored --nocapture --test-threads=1
```

`RV_SECS=1.5` par série cadencée. « Sous charge » : `RV_LOAD=4` et
`taskset -c 14,15`, soit le fil mesuré et quatre fils occupés sur deux
processeurs.

## Campagnes existantes

Les commandes ci-dessus passent (dont la campagne de stress de
`dsp_stress.rs`). La sonde `ravum-audio-probe` exige un périphérique Windows :
`NOT_RUN`. `ravum-jitter`, période 1 333 µs, 4 000 réveils : retard p50 64 µs,
p99 91 µs, max 127 µs, aucune période manquée (sortie brute non conservée).

## Temps de traitement par bloc

µs, moyenne / p95 / p99 / maximum ; quatre fréquences (44,1, 48, 96,
192 kHz) par ligne : la moyenne est moyennée, les autres valeurs sont les plus
hautes des quatre. « Dépassements » : blocs finis après leur période, retard de
réveil compris. `jit` est le runner JIT, `native` un bloc ABI 3 construit avec
`--release`. `iir` : gain et filtre d'ordre 1 ; `fir64` : moyenne sur 64 prises.

| Chemin | Bloc | Repos | Dépassements | Sous charge | Dépassements | Retard de réveil max, repos / charge |
|---|---:|---|---:|---|---:|---|
| jit/iir | 32 | 1,0 / 1,5 / 1,8 / 18 | 14/17817 | 0,5 / 0,8 / 1,0 / 6,8 | 25/17817 | 788 / 5198 µs |
| jit/iir | 64 | 2,0 / 3,6 / 15 / 22 | 3/8908 | 0,9 / 1,2 / 1,6 / 4,3 | 15/8908 | 3098 / 3617 µs |
| jit/iir | 128 | 3,6 / 5,4 / 6,3 / 17 | 0/4453 | 1,5 / 2,2 / 3,2 / 11 | 6/4453 | 154 / 3001 µs |
| jit/iir | 256 | 7,1 / 11 / 16 / 27 | 0/2226 | 2,8 / 3,7 / 5,3 / 49 | 3/2226 | 197 / 2957 µs |
| jit/iir | 512 | 14 / 19 / 27 / 29 | 0/1112 | 5,8 / 7,8 / 19 / 79 | 2/1112 | 108 / 3001 µs |
| jit/iir | 1024 | 27 / 42 / 57 / 57 | 0/555 | 12 / 23 / 32 / 36 | 0/555 | 97 / 2987 µs |
| jit/fir64 | 32 | 11 / 20 / 22 / 79 | 2/17817 | 5,0 / 6,8 / 8,8 / 39 | 70/17817 | 540 / 7499 µs |
| jit/fir64 | 64 | 22 / 36 / 43 / 159 | 0/8908 | 10,0 / 15 / 17 / 30 | 67/8908 | 635 / 5998 µs |
| jit/fir64 | 128 | 47 / 69 / 78 / 93 | 0/4453 | 20 / 27 / 34 / 37 | 58/4453 | 685 / 5981 µs |
| jit/fir64 | 256 | 99 / 159 / 174 / 448 | 0/2226 | 40 / 51 / 69 / 77 | 37/2226 | 346 / 4300 µs |
| jit/fir64 | 512 | 183 / 235 / 379 / 537 | 0/1112 | 81 / 111 / 137 / 143 | 18/1112 | 580 / 3970 µs |
| jit/fir64 | 1024 | 339 / 450 / 639 / 639 | 0/555 | 162 / 307 / 339 / 418 | 0/555 | 121 / 3327 µs |
| native/iir | 32 | 0,4 / 0,8 / 0,9 / 14 | 19/17817 | 0,2 / 0,3 / 0,4 / 1,0 | 16/17817 | 3324 / 4740 µs |
| native/iir | 64 | 0,7 / 1,1 / 1,1 / 14 | 0/8908 | 0,3 / 0,4 / 0,7 / 4,2 | 10/8908 | 169 / 5674 µs |
| native/iir | 128 | 1,5 / 9,2 / 11 / 16 | 0/4453 | 0,6 / 0,8 / 1,0 / 8,5 | 7/4453 | 103 / 3649 µs |
| native/iir | 256 | 2,6 / 3,4 / 3,6 / 5,7 | 0/2226 | 1,1 / 4,5 / 5,3 / 8,8 | 2/2226 | 325 / 2974 µs |
| native/iir | 512 | 4,4 / 6,1 / 6,5 / 6,6 | 0/1112 | 2,2 / 3,0 / 3,1 / 12 | 2/1112 | 355 / 2998 µs |
| native/iir | 1024 | 8,7 / 12 / 26 / 26 | 0/555 | 4,1 / 4,8 / 5,3 / 5,3 | 0/555 | 106 / 2929 µs |
| native/fir64 | 32 | 2,7 / 3,4 / 3,8 / 17 | 0/17817 | 1,2 / 1,5 / 1,7 / 11 | 24/17817 | 113 / 7335 µs |
| native/fir64 | 64 | 5,7 / 6,8 / 7,3 / 21 | 0/8908 | 2,4 / 3,0 / 3,2 / 13 | 26/8908 | 106 / 6000 µs |
| native/fir64 | 128 | 11 / 13 / 16 / 28 | 0/4453 | 4,7 / 6,2 / 6,9 / 8,5 | 16/4453 | 179 / 5881 µs |
| native/fir64 | 256 | 23 / 31 / 37 / 74 | 0/2226 | 9,5 / 11 / 12 / 64 | 12/2226 | 109 / 2992 µs |
| native/fir64 | 512 | 41 / 54 / 60 / 113 | 0/1112 | 18 / 22 / 23 / 23 | 4/1112 | 184 / 2985 µs |
| native/fir64 | 1024 | 83 / 107 / 128 / 128 | 0/555 | 38 / 44 / 50 / 50 | 0/555 | 1672 / 2920 µs |

- Aucune allocation ni désallocation comptée dans le rappel sur les 192 séries
  (JIT et natif `--release`), pour le runner JIT et le code côté hôte du chemin
  natif seulement : voir les limites.
- Dans ces 192 séries, aucun traitement seul n'a dépassé sa période : leurs
  dépassements viennent du réveil tardif d'un fil sans priorité temps réel
  (jusqu'à plusieurs ms). En `opt-level=0`, deux séries `native/fir64` l'ont
  dépassée par le traitement seul : 32 trames à 192 kHz au repos (267 µs pour
  167 µs) et 1 024 trames à 192 kHz sous charge (5,96 ms pour 5,33 ms).
- Le coût des appels à `Instant` n'est pas soustrait : les durées inférieures à
  la microseconde ne sont que des ordres de grandeur.
- La fréquence d'échantillonnage change la période, pas le coût par bloc.
- Les valeurs « sous charge » inférieures au repos tiennent vraisemblablement à
  la fréquence du processeur (`schedutil`) ; non vérifié.
- `build --emit dsp-block` sans `--release` compile en `opt-level=0` : `fir64`
  à 1 024 trames coûte alors environ 2 à 2,5 ms au lieu de 0,08 ms
  (`native-opt0-*.jsonl`). À utiliser avec `--release` pour toute mesure.

## Remplacement et migration

µs, p50 / p99 / max, 200 répétitions, repos puis charge.

| Opération | Fil | Repos | Sous charge |
|---|---|---|---|
| JIT, compilation d'un remplacement, même schéma | éditeur | 182 / 651 / 667 | 181 / 3 218 / 3 255 |
| JIT, point sûr, même schéma | audio | 0,08 / 0,22 / 0,24 | 0,08 / 0,17 / 0,26 |
| JIT, point sûr avec `migrate`, 1 mot | audio | 0,23 / 0,32 / 0,82 | 0,21 / 0,33 / 0,41 |
| JIT, point sûr avec `migrate`, 1 024 `f32` | audio | 5,4 / 9,6 / 10 | 6,1 / 10 / 12 |
| JIT, point sûr avec `migrate`, 4 000 `f32` | audio | 21 / 41 / 46 | 22 / 43 / 6 031 |
| JIT, compilation avec `migrate`, 4 000 `f32` | éditeur | 40 174 / 49 618 / 53 489 | 102 491 / 139 219 / 180 474 |
| JIT, boucle sans fin : piège, retour arrière, réexécution | audio | 241 / 668 / 671 | 240 / 6 242 / 9 268 |
| JIT, `migrate` sans fin : refus au point sûr | audio | 241 / 650 / 668 | 239 / 6 242 / 10 242 |
| Natif, `replace` avec migration, 1 mot | appelant | 99 / 151 / 308 | 58 / 4 001 / 4 757 |
| Natif, `replace` avec migration, 144 000 `f32` | appelant | 310 / 449 / 478 | 121 / 3 099 / 3 891 |
| Natif, bloc de 64 pendant un fondu de 256 trames | audio | 0,61 / 0,92 / 5,7 | 0,64 / 0,74 / 6,6 |

Coût par bloc du JIT selon l'état (bloc de 64, repos, p50 / p99) : 4 o 1,6 /
1,6 µs ; 1 Kio 4,5 / 4,5 µs ; 4 Kio 5,1 / 8,0 µs ; 16 000 o 19 / 31 µs. Le
runner copie l'état avant **chaque échantillon** pour pouvoir le restaurer ;
le coût croît donc avec l'état. Il reste borné parce que le JIT refuse un
agrégat de plus de 4 096 scalaires : une ligne à retard longue (144 000 `f32`)
passe en natif, pas sous le JIT.

Le coût d'adoption à chaud par `OpaqueRunner` (seul chemin natif à chaud, même
schéma) n'est pas mesuré ici : il demande un appel `unsafe` qui n'est pas ajouté
pour une mesure. `opaque_dsp_block.rs` couvre son absence d'allocation côté hôte.

## Continuité de l'état et fondu

- JIT : sortie identique bit à bit à la référence à travers 200 remplacements
  à même schéma et 200 migrations d'un mot, au repos et sous charge. La
  continuité des migrations de tableaux n'est pas vérifiée par cette campagne.
- JIT : aucun fondu (bascule à la frontière de bloc), inchangé.
- Natif, fondu de 256 trames (gain 2 ↔ 1) : plus grand saut 0,0518 pendant le
  fondu contre 0,0558 en régime établi.

## `init` et `migrate` : ce qui n'est pas vérifié sous `rt`

| Point | JIT à chaud | Bloc natif ABI 3 |
|---|---|---|
| Fil de `init` | éditeur | appelant (fil de préparation) |
| Fil de `migrate` | **audio, au point sûr** (HR-1.9, DEC-1226-1) | appelant, accès exclusif |
| Récursion, pile | refusées avant publication | refusées (EFF-4.15) |
| Tas, E/S, sortie de processus | refusés dans tout le module | non vérifiés pour `migrate` |
| Panique | piège à l'exécution, ancienne version gardée | `migrate` : attrapée, ancienne version gardée |
| Terminaison, durée | carburant (borne de travail, pas de temps) | **aucune borne** ; `replace` n'a pas de délai |

- Sous le JIT, seules la compilation et l'allocation sont hors rappel :
  l'exécution de `migrate` est dans le rappel par décision. La consigne
  « préparer toute migration hors du callback » vaut donc pour la préparation,
  pas pour l'exécution.
- Le budget de carburant par défaut ne tient pas dans les petits blocs : une
  faute a coûté environ 240 µs (p50) et jusqu'à 670 µs au repos, pour une
  période de 167 µs (32 trames à 192 kHz) ou 333 µs (64 trames à 192 kHz).
  Voir [`RFC-STATIC-WORK-BUDGET`](../../rfc/RFC-STATIC-WORK-BUDGET.md)
  (`PROPOSED`).
- En natif, `Block3Host` prend `&mut self` pour `process` comme pour
  `replace` : remplacer avec migration pendant qu'un périphérique tourne
  demande de l'arrêter ou de bloquer le rappel. Le seul chemin natif à chaud,
  `OpaqueRunner`, refuse la migration.

## Limites

Cadence simulée, machine partagée, une seule exécution par condition, séries de
1,5 s (64 blocs seulement pour 1 024 trames à 44,1 kHz : p99 = maximum), deux
charges de traitement petites. Les compteurs voient l'allocateur Rust, pas les
fautes de page. Une
bibliothèque `dsp-block` a son propre allocateur, que les compteurs de l'hôte ne
voient pas : ces mesures ne disent rien des allocations du code du bloc natif. Les blocages ne sont pas instrumentés ; aucune collecte n'existe
sur ces chemins (INV-05). Windows, macOS, aarch64 : `NOT_RUN`.
