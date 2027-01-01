# Reprise des succès de `test` — 31 décembre 2026

Lot 5 de [USABLE-0.1-PLAN](../roadmap/USABLE-0.1-PLAN.md), première marche.
**Mesures locales et indicatives** (Linux, rustc 1.95.0, 16 fils, charge ~3).

## Ce qui est repris

Le verdict entier, si tous les tests sont purs et que rien n'a changé ; il n'y a
**pas de sélection par test** : toute modification (même un commentaire) rejoue
tout.

- Pur : aucun effet inféré hors `alloc` et `panic`, et programme sans `unsafe`,
  `extern` ni bibliothèque native. Un seul test impur : rien n'est repris.
- Clé : identité de build (toutes les sources, dépendances, cible, `rustc`,
  générateur) et exécutable `ravum-lang` (chemin, taille, date).
- Enregistré après un succès complet sans `--filter` ni `det`. L'entrée est
  effacée **avant** toute exécution réelle (`--all`, `--filter`, `det`, cache
  désactivé, CI) : une exécution qui échoue ou est tuée ne laisse rien à
  reprendre. Effacement impossible : rien n'est exécuté (code 3).
- Au plus 256 entrées ; la plus ancienne part.
- Une entrée par projet dans `<cache utilisateur>/tests/`, mêmes contrôles
  d'accès que DEC-1230-4 ; jamais en CI ; `--all`, `RAVUM_TEST_CACHE=0`,
  `RAVUM_INCREMENTAL=0`, `cache clean --user`. Windows : aucun cache.
- Affichage `cached (not executed)` ; JSON : statut `cached`, `summary.cached`,
  `total` et `passed` à 0. Sur une reprise, `.ravum/bin/*-tests` n'est pas reconstruit.

## Limites

Une exécution faite avec un autre `RAVUM_CACHE_DIR`, `XDG_CACHE_HOME` ou `HOME`
n'efface pas l'entrée du cache habituel. Un programme lancé sous le même compte peut écrire une entrée et produire un faux
vert (même risque accepté que H-9). Ne sont pas dans la clé : l'éditeur de liens,
les bibliothèques système et la taille de pile (`RUST_MIN_STACK`).

## Mesures

Médianes de 5 essais, sources inchangées, en ms (`test --all` → `test`).

| Projet | Lignes | Avant | Repris |
|---|---:|---:|---:|
| task-tracker | 260 | 289 | 36 |
| synthétique | 1 100 | 319 | 44 |
| synthétique | 9 800 | 595 | 155 |
| synthétique | 105 000 | 2 749 | 718 |

## Pourquoi pas la sélection par test

Exécuter le binaire prend 6 à 15 ms (1 à 3 % de la commande) ; le reste est
l'analyse et `rustc`. Tant que le binaire doit être reconstruit après une
modification, sauter des tests ne rapporte presque rien ici. Options :

| Option | Gain estimé après modification | Coût et risque |
|---|---|---|
| Sélection par test, binaire reconstruit | ≤ 15 ms (tests courts) ; utile seulement si les tests purs sont lents | clé par graphe d'appels, types, constantes, contrats : risque de faux vert |
| Ne pas reconstruire si aucun test n'est atteint | tout `rustc`, soit la majorité du temps, mais seulement pour les modifications hors des tests | même clé par atteinte, même risque |
| Ignorer commentaires et mise en forme dans la clé | idem pour ces seules modifications | les lignes des messages de panique changent ; faible intérêt |

Aucune n'est faite.
