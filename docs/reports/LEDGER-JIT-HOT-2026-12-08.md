# `ledger` sur le moteur de développement : remplacement à chaud mesuré (2026-12-08)

Statut : **`TESTED`** (mesure locale), T15 reste **`PARTIAL`**. Aucun `PASS`.

L'application d'essai `apps/ledger` reste **hors de `dev`** (branche
`ravum-app-ledger`). La mesure a été faite sur une copie temporaire, avec
deux changements **de l'application** (jamais versés dans `dev`) :

1. `report::parallel_total` utilise `math::sum_i64` (décision D6) au lieu de
   deux `thread::spawn` ;
2. une entrée de mesure `check()` qui traite `sample.journal`.

## Ce que l'objectif demandait, et ce qui est fait

| Exigence | Résultat |
|---|---|
| `ledger` tourne sur le JIT | **oui** : 58 fonctions compilées ; `main` s'exécute (usage + `exit 2` sans argument) ; `check()` produit le rapport **identique octet pour octet** à `sample.expected` (sortie de référence de la publication) |
| édition d'une ligne → seule la fonction modifiée est recompilée | **oui** : 6 éditions successives de `money::format`, chaque fois `1 recompiled (money::format), 57 reused` ; l'affichage bascule `1771.75` ↔ `1771,75` sans relancer le programme |
| temps d'une édition d'une ligne | analyse incrémentale **119,7–123,1 ms** + compilation JIT **28,2–29,0 ms** ≈ **150 ms** |
| comparaison : même édition via la voie `rustc` | reconstruction **824–855 ms** (3 mesures) |

Commandes (copie temporaire, binaire `ravum-lang` debug) :

```text
ravum-lang watch --backend jit --entry check --max-rebuilds 6 .
ravum-lang build .            # après chaque édition, pour la comparaison
```

Révisions : Ravum `3efc9b51494113961e0b3f5ce47bed2d4491122b` (intégration
locale de #304 et #306), copie de `ledger` issue de
`2506c892cfbba8b04038eb5b4b9ef7bf010e0f63`.

Machine : Ryzen 7 2700, 16 vCPU, Linux, `rustc 1.95.0`. Charge à une minute
observée en fin de campagne : 2,87 ; pas de relevé avant/après pour chaque
mesure. Les temps proviennent d'un compilateur Ravum **debug** : ils ne
préjugent ni des temps en release ni de leur rapport.

## Défauts de Ravum trouvés en chemin (corrigés, PR séparées)

- **Trou de sûreté** : `e.message` de l'`Error` du prélude était classé Copy
  par l'analyse de propriété ; un double déplacement était accepté et le
  compilateur debug refusait de générer `ledger` (#305).
- **Refus excessif du moteur à chaud** : une entrée à la demande (`main`,
  `check`) était refusée parce que le `State` du mode `step` contient un
  `Vec<String>` (#306).

## Campagne complémentaire : état borné conservé

Sur `dev` à `ee209a581d6fb83f9c9c3b6c3081a056e3dfc7c9`, un harnais local
`ledger_state_local` utilise `HotEngine` et une entrée non temps réel `HostCall`
sur la même révision de Ledger, hors `dev`. L’état encode dans trois `u64` la
séquence de lignes (jusqu’à neuf identifiants de quatre bits, limités aux lignes
du journal d’exemple), sa longueur et le compteur de refus saturant. Le journal
reconstruit passe par les fonctions normales de parsing, calcul et rendu.

Six éditions de `money::format` recompilent chacune une fonction et en
réutilisent 57. Le délai écriture → adoption mesuré dans le harnais est de
164,1–204,0 ms (il n'inclut pas la détection par le watcher CLI). Les trois
mots d’état restent identiques. Une source incomplète et un changement de
schéma sans migration laissent la génération saine, l’état et la sortie
intacts. Le harnais vérifie aussi le rapport attendu octet pour octet,
le rejet d'une ligne invalide, la limite de capacité et annuler/réajouter.
Il s'agit d'une observation locale, sans qualification temps réel.

## Limites

- L’entrée `check()` de la première campagne est sans état. La seconde
  préserve un état borné expérimental ; elle ne prend pas en charge l’état
  original `Vec<String>` de `step`, toujours refusé par le JIT à chaud.
- `watch --backend jit` ne transmet pas d'arguments au programme : `main` ne
  reçoit que son nom (d'où l'entrée `check()`).
- L'analyse incrémentale re-vérifie 44 corps sur 56 pour une édition dans
  `money.rv` (les dépendants du module) : c'est la part dominante (~80 %) du
  temps d'édition, piste d'amélioration.
