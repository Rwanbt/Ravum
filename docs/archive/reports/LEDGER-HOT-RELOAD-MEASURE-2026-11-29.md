# Mesure du remplacement à chaud par fonction sur `ledger`

Base : `dev` @ `c183f05`. Linux x86-64, toolchain `ravum-lang 0.1.0`,
`rustc 1.95.0`. Cible : une **copie** de `apps/ledger` (branche
`ravum-app-ledger` @ `2506c89`), hors de `dev`, comme prescrit.

## Ce qui est mesuré, et ce qui ne l’est pas

La mesure porte sur le moteur de développement (IR + Cranelift), avec
`watch --backend jit`, qui recompile les seules fonctions modifiées et
remplace les corps aux points sûrs. Elle ne porte **pas** sur `watch
--reload` (voie rustc), déjà qualifié séparément dans
`LEDGER-APP.md` (absent du dépôt), ni sur une application temps réel.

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

## Suivi du 2026-11-30

Reprise de l’objectif 2 de la mission (édition d’une ligne, état conservé) et
de l’état réel du dépôt à cette date :

- **Ce qui est déjà qualifié, et où.** La réutilisation par fonction est
  vérifiée par des tests, pas seulement observée : `hot_reload.rs` et
  `dsp_hot.rs` figent « seules les fonctions modifiées sont recompilées », et
  la conservation d’état entre versions est couverte par
  `hot_call.rs` (entrée hôte `init`/`run`, pas de re-`init` au changement de
  version) et par les tests de migration (`migrate`). Cette mesure reste un
  **instantané** de coût, pas une borne.
- **Ce qui n’existe pas encore.** Une entrée hôte qui garde un `String` entre
  deux éditions : l’IR v1.15 refuse un `State` porteur de handles (le tas est
  créé par appel). Le texte durable dans l’état est donc **de la conception**,
  pas du réglage : c’est l’option A2 (stockage explicite) retenue en UI-D28,
  dont l’API doit encore être décidée.
- **Pourquoi aucun nouveau chiffre n’est publié ici.** La copie de mesure vit
  sur la branche `ravum-app-ledger` et suppose des adaptations locales
  (`text.lines()` → `text.split("\n")`, somme parallèle → séquentielle)
  décrites plus haut. Elles sont hors `dev` et n’ont pas été refaites sur
  l’état actuel de `dev` : la suite de ce lot dépend de la décision A2.
- **Ce qui a été fait à sa place, et pourquoi.** Le coût de l’étage
  d’affichage — l’autre chemin « édition → image » de la mission — a été
  mesuré sur des vues `std::ui` synthétiques et publié avec sa dispersion
  ([`UI-BASELINE-2026-11-29.md`](UI-BASELINE-2026-11-29.md)). C’est un chiffre
  reproductible et versionné, pas une estimation de `ledger`.

Décision attendue : API de stockage durable de l’état (UI-D28), sans laquelle
un `ledger` sur le moteur JIT ne peut pas garder un libellé saisi d’une
édition à l’autre.
