# G1 — Boucle de développement continu : harnais et première baseline (2026-12-26)

> **Baseline indicative, non qualifiante.** Elle a été mesurée sous charge de
> bureau (navigateur, shell graphique, clients d'agents). Charge étrangère par
> tranche : **1,47 à 1,71 cœur** sur 16 ; `load1` en début de tranche : 1,70 à
> 4,00. Le seuil strict du harnais (1 cœur) est relevé à 2,5 **en ligne de
> commande** ; `meta.json`, chaque ligne de `raw.jsonl.gz` et `summary.csv`
> portent `max_foreign` et `qualifying: false`. **Aucune comparaison avec les
> seuils ratifiés S8 n'est faite**, et aucun gate n'est déclaré.
> Statut : `TESTED` (mesure locale).

## Reproduction

- SHA mesuré : `0a7c7ab4856dac6e9984a85bad52eb72871e0448` (branche
  `bench/dev-loop-harness`, antérieur au commit unique livré ; crates identiques
  à `dev` `03d709b`, `dev` a avancé depuis). Seuls le chemin de verrou par défaut
  et le contrôle `--devloop` diffèrent dans la livraison.
- Ledger : `2506c892cfbba8b04038eb5b4b9ef7bf010e0f63`, lu par `git archive`,
  avec une entrée `check()` ajoutée à la copie temporaire. Jamais fusionné.
- Ryzen 7 2700 (16 CPU logiques), 32 Go, Linux 7.0.0-44, gouverneur
  `schedutil`, `rustc 1.95.0`, sans `RUSTFLAGS`, graine 1.
- Données : [`benchmarks/devloop/baseline-2026-12-26/`](../../../benchmarks/devloop/baseline-2026-12-26/).

```bash
python3 benchmarks/devloop/devloop.py --max-foreign 2.5   # cette baseline
python3 benchmarks/devloop/devloop.py                     # run qualifiant
```

**Pour un run qualifiant** : machine au repos (session graphique fermée ou
machine dédiée, aucun agent, navigateur ni compilation), seuil par défaut de
1 cœur, `qualifying: true` dans `meta.json`. Le premier essai au seuil strict
sur ce poste a été rejeté (1,34 à 1,84 cœur étrangers). Recommandé en plus :
gouverneur `performance`.

## Résultats

10 670 lignes brutes, aucune erreur du harnais. Sortie observée vérifiée sur
8 160 éditions : **0 divergence**. **0 mise à jour perdue**. 100/100 candidats
qui paniquent annulés ; 100/100 changements de schéma sans `migrate` refusés
(JIT DSP), et refus également en natif. État riche natif : 70 événements
envoyés, 70 comptés, en debug et en release.

### Sauvegarde → activation, `watch --backend jit`, édition d'un corps (ms)

Le compilateur est en release sauf mention. Inclut la scrutation de 100 ms.

| Corpus | n | p50 | p95 | p99 | max | dont front p50 | dont JIT p50 |
|---|---|---|---|---|---|---|---|
| 1k | 100 | 81 | 127 | 136 | 138 | 26 | 4 |
| 1k, compilateur debug | 100 | 120 | 159 | 166 | 174 | 49 | 16 |
| 5k | 100 | 109 | 171 | 179 | 197 | 47 | 6 |
| 36k | 40 | 417 | 471 | — | 485 | 346 | 20 |
| Ledger | 100 | 108 | 153 | 156 | 160 | 51 | 2 |
| Ledger, compilateur debug | 100 | 183 | 232 | 255 | 272 | 93 | 34 |
| dépendance (`package-demo`) | 100 | 58 | 104 | 109 | 111 | 9 | 1 |
| bloc DSP (état simple) | 100 | 53 | 96 | 101 | 101 | 1 | 1 |

**Activation** : délai entre la sauvegarde et la ligne `[ravum] jit: … recompiled`,
imprimée après l'adoption de la nouvelle version par l'exécuteur. L'observation du
comportement (ligne de résultat de l'entrée) suit de moins de 5 ms (p50 ; Ledger
en debug : 4,1 ms).
Les autres scénarios (commentaire, littéral, ajout/retrait de fonction,
signature, champ de type, générique, contrat, effet déclaré) restent dans la
même bande par corpus : voir `summary.csv`.

### Autres boucles (p50 / p95 ms)

| Mesure | 1k | 5k | 36k | Ledger |
|---|---|---|---|---|
| JIT : source invalide → refus | 74 / 120 | 96 / 149 | 179 / 220 | 86 / 126 |
| JIT : correction → activation | 80 / 137 | 145 / 205 | 571 / 637 | 102 / 148 |
| JIT : démarrage à froid de l'hôte (n=21) | 46 / 57 | 174 / 194 | 1218 / 1264 | 121 / 132 |
| JIT : 5 sauvegardes à 10 ms → dernière active (n=30) | 49 / 85 | 91 / 123 | 510 / 922 | — |
| LSP stdio : erreur introduite → diagnostic (n=100) | 4,1 / 4,5 | 25,6 / 27,3 | 74,6 / 82,0 | — |
| LSP stdio : erreur corrigée → diagnostic (n=100) | 6,2 / 6,5 | 40,5 / 43,7 | 192,6 / 211,0 | — |
| `check` à froid, processus complet (n=60) | 16 / 25 | 72 / 80 | 332 / 363 | 20 / 26 |
| `build` après édition, programme debug | 681 / 737 | 1013 / 1092 | 2293 / — (n=5) | 958 / 1008 |
| `build` après édition, programme release | 1006 / 1042 | 1357 / 1406 | 3001 / — (n=5) | 1861 / 1929 |

L'édition mesurée pour `build` ajoute une fonction **non utilisée** : elle ne change
pas le comportement du programme.

`watch --reload` natif, état riche (n=30) : corps → appliqué **888 / 1005 ms**
(debug), **1496 / 1653 ms** (release) ; source invalide → refus 55 / 256 ms et
51 / 262 ms.

Ressources : pic RSS de l’hôte JIT (compilateur release) 13–19 Mo (1k), 29–38 Mo (5k), 148–173 Mo
(36k) ; LSP à 36k : 161 Mo. Artefacts natifs : 5,0 à 7,9 Mo. Le CPU par
édition est dans `summary.csv` (`cpu_ms`, résolution 10 ms).

## Goulots, par ordre d'effet

| # | Goulot | Preuve | Classe |
|---|---|---|---|
| 1 | Coût fixe du front proportionnel au paquet dans `watch` JIT | 36k : un commentaire coûte 338 ms de front avec **0 corps revérifié**, contre 346 ms pour un corps (49 revérifiés) | analyse / abaissement (G3) |
| 2 | Revérification complète après un refus | la correction revérifie 176/176, 901/901, 7201/7201 corps ; 36k : front 488 ms contre 346 ms | invalidation (G3) |
| 3 | Scrutation de 100 ms | 1k : 81 ms mur pour environ 30 ms de calcul ; domine tous les petits corpus | architecture du watch |
| 4 | Voie native : `rustc` | reload 0,9–1,5 s et `build` 0,7–3 s contre 0,05–0,4 s en JIT | backend |
| 5 | Sur-invalidation sur Ledger | un commentaire revérifie 42 corps sur 57 (0 recompilé), un corps 45 | invalidation (G3) |
| 6 | Correction d'erreur plus lente dans le LSP | 36k : 193 ms contre 75 ms ; cause probable identique au n° 2, non vérifiée | analyse |
| 7 | Compilateur en debug | Ledger : démarrage 3,3 s contre 0,12 s ; édition d'une constante : JIT 240 ms contre 9 ms | profil, sans action produit |

## Instrumentation à demander (aucun crate modifié)

1. `watch` : temps par étape (snapshot, chargement, parsing, résolution,
   typage, effets, ownership, invalidation, abaissement IR, validation,
   publication, adoption), de préférence en JSON. Nécessaire pour départager
   les causes du goulot n° 1.
2. Noms des corps revérifiés et raison, pour mesurer les fausses invalidations.
3. Phases `contracts`, `ir` et `codegen` dans `--timings`.
4. Signal d'annulation d'un travail obsolète.

## NOT_RUN

- Détail par étape de la boucle : non exposé par le produit.
- Annulation d'un travail obsolète : les rafales tiennent dans une seule
  période de scrutation (une activation sur 120 rafales) ; l'annulation en cours
  de compilation **n'est pas exercée**.
- Liste exacte des fonctions invalidées à tort.
- Corpus service réseau local, UI avec état, traitement concurrent.
- Latence d'une migration acceptée ; continuité numérique de l'état DSP (seule
  la ligne de résumé est lue).
- État riche sous JIT (refusé par conception) ; prototypes 1.1.
- Indisponibilité et redémarrage par `watch --run` natif.
- Périphérique audio réel ; Windows ; macOS ; cache disque (le JIT n'en a pas).
- Contrôle de non-régression en CI : `timings_gate.py --devloop` existe (p95
  > 10 % confirmé sur deux paires) mais n'est pas branché en CI.

## Limites

- Un seul run, une machine, une charge de fond non contrôlée.
- Sans préchauffage non enregistré : Ledger, dépendance, DSP, `watch --reload` et
  `check` à froid. En ont un : les corpus `scale-*` sous JIT, les démarrages de
  l'hôte sur `scale-*` et Ledger, et le LSP ; la première `build` est rapportée à part.
- Les corpus `scale-*` sont synthétiques ; `main` n'atteint qu'environ une
  fonction par module, donc la part JIT du démarrage est sous-représentée par
  rapport à un programme qui atteint tout son code.
- p95 à partir de 20 échantillons, p99 à partir de 100 ; à n=100 le p99 est la
  deuxième plus grande valeur.
- Les échantillons d'un scénario sont consécutifs, sans alternance entre
  scénarios.