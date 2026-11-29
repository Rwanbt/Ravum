# Mesure du remplacement à chaud par fonction sur `ledger`

Base : `dev` @ `c183f05`. Linux x86-64, toolchain `ravum-lang 0.1.0`,
`rustc 1.95.0`. Cible : une **copie** de `apps/ledger` (branche
`ravum-app-ledger` @ `2506c89`), hors de `dev`, comme prescrit.

## Ce qui est mesuré, et ce qui ne l’est pas

La mesure porte sur le moteur de développement (IR + Cranelift), avec
`watch --backend jit`, qui recompile les seules fonctions modifiées et
remplace les corps aux points sûrs. Elle ne porte **pas** sur `watch
--reload` (voie rustc), déjà qualifié séparément dans
[`LEDGER-APP.md`](LEDGER-APP.md), ni sur une application temps réel.

L’application d’essai d’origine ne s’abaisse pas sur l’IR : son `main`
utilise `env`/`fs`/`process` (E/S hôte exclues par conception), `step`
utilise `thread::spawn` (exclu par conception) et `journal::parse` utilise
`lines()` (non abaissée). La copie de mesure conserve les quatre modules de
calcul tels quels, sauf deux adaptations explicites : `text.lines()` y est
écrit `text.split("\n")` (même découpage pour un journal sans CRLF) et la
somme parallèle est remplacée par une somme séquentielle de même résultat.
Son `main` est un pilote nulaire sans E/S hôte qui construit un journal en
mémoire et affiche le rapport. **Aucune de ces adaptations n’entre dans
`dev`.**

Le watch JIT n’exécute que des entrées nulaires ou DSP. Une entrée nulaire
ne conserve pas d’état applicatif entre deux exécutions : la conservation
de l’état entre versions est qualifiée par `dsp_hot.rs` et `hot_reload.rs`,
pas par cette mesure. Ici, seules les **fonctions inchangées sont
réutilisées** d’une version à l’autre.

## Commandes et résultats

Vérification initiale de la copie (`5 fichiers, 72 items, 51 fonctions,
21 tests, 0 erreur`), puis :

```text
ravum-lang watch <copie> --backend jit --max-rebuilds 3
[ravum] check: 0 bodies reused, 51 checked (full: first check)
[ravum] jit: 51 functions compiled (front 100.4 ms, total 726.2 ms)
```

Édition d’une seule ligne dans `main` (libellé `Marché` → `Market`) pendant
que le watch tourne :

```text
[ravum] change detected
[ravum] check: 14 bodies reused, 37 checked
[ravum] jit: 1 recompiled (main), 50 reused (front 121.3 ms, jit 26.1 ms)
```

Le rapport affiché passe de « plus grosse dépense : Marché (80.00) » à
« plus grosse dépense : Market (80.00) » : le nouveau corps est bien celui
qui est exécuté, sans reconstruire les 50 autres fonctions.

## Interprétation

Sur cette machine et ce commit, une édition d’une ligne coûte **26,1 ms de
compilation JIT** pour une fonction, avec 50 corps réutilisés. La phase
d’analyse incrémentale (`check`) a tout de même parcouru 37 corps : le coût
total d’une édition inclut cette phase, et les 121,3 ms affichées sont le
temps de la passe d’analyse, pas celui du JIT. Ces chiffres sont une
observation locale sur un SHA, un hôte et un jeu d’entrée donnés — aucune
maturité, certification ou borne temps réel n’est établie.
