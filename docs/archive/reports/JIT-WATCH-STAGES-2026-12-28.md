# Boucle JIT : temps par étape et copies retirées de la vérification

- **Date** : 2026-12-28. **Base** : `dev` `334f6438`. Linux x86-64, 16 cœurs,
  rustc 1.95.0, binaire release.
- **Statut** : mesures **indicatives** (machine partagée, charge 2,6 à 3,7,
  verrou de mesure exclusif). Aucun gate déclaré.

## Protocole

`watch --backend jit` avec `RAVUM_WATCH_TIMINGS=1` ; alternativement une
édition d'un littéral dans une fonction du milieu et son retour. Corpus
`tools/gen_scale_corpus.py` (1k, 5k, 36k, tailles de `devloop.py`) et Ledger
(`origin/ravum-app-ledger`, édition d'une chaîne, entrée `check`). Huit
alternances avant/après par taille, 160 éditions par binaire. La détection du
changement (poll) n'est pas comprise.

Binaire « avant » : `334f6438`, arbre propre. Binaire « après » : arbre alors
non commité, dont le code produit est celui de `c6e949ca`. Les données brutes
et le script de mesure ne sont pas archivés (dossier temporaire supprimé) :
seuls les résumés ci-dessous subsistent.

## Mesures (p50 / p95, ms)

| Taille | Binaire | load | check | lower | publish | total |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1k | avant | 13,2/15,3 | 5,0/6,9 | 3,4/4,4 | 3,1/4,2 | 25,6/30,8 |
| 1k | après | 13,8/16,1 | 4,2/5,5 | 3,2/4,4 | 2,6/3,7 | 25,2/29,6 |
| 5k | avant | 29,7/52,4 | 10,4/13,6 | 8,0/9,9 | 5,6/7,8 | 58,3/78,7 |
| 5k | après | 33,8/53,4 | 7,5/11,0 | 6,7/9,6 | 4,2/5,2 | 60,0/73,9 |
| 36k | avant | 34,8/38,8 | 74,5/83,4 | 56,2/65,7 | 30,5/35,4 | 198,8/222,1 |
| 36k | après | 35,4/40,0 | 60,3/67,3 | 51,2/56,5 | 23,1/27,4 | 172,1/187,7 |
| Ledger | avant | 8,9/11,2 | 9,9/20,3 | 10,1/18,9 | 6,9/9,4 | 40,4/57,4 |
| Ledger | après | 8,9/10,7 | 9,4/17,6 | 9,5/18,8 | 7,7/11,4 | 38,5/55,0 |

`adopt` et `run` (inchangés) sont compris dans le total.

- **36k** : total −27 ms en médiane (−13 %), `check` −14 ms. `lower` et
  `publish`, dont le code ne change pas, baissent aussi. Explication probable,
  déduite du code et non mesurée : les étapes incluent des destructions, et
  celles des anciennes copies (état précédent dans `lower`, programme et faits
  dans `publish`) sont supprimées ou déplacées vers `check`.
- **1k, 5k, Ledger** : pas de gain mesurable sur le total.

## Cause

L'étape dominante à 36k est la vérification, pas l'abaissement en IR. Sur les
7 201 corps, 49 sont revérifiés, mais une instrumentation temporaire donnait :
copie du programme et des faits précédents 14 ms, vérification 49 ms, copie
des nouveaux faits 10 ms. L'abaissement prenait 48 ms, dont 43 pour
réabaisser toutes les fonctions ; la compilation JIT 18 ms.

## Changement

`watch --backend jit` passe par `RetainedCheck` : le programme et les faits
sont déplacés dans la vérification suivante au lieu d'être copiés (comme le
serveur de langage). Si les faits ne sont pas rendus ou ne correspondent pas à
l'état, la vérification est complète. Les règles de réemploi ne changent pas.

Preuves : `package_cold_warm.rs` compare ce mode à une vérification complète
(diagnostics et faits) sur ses séquences avec refus et retours ;
`warm_ir_equals_cold_ir_across_syntax_errors_and_refusals` compare l'IR tiède
et fraîche avec ajout et suppression de fonctions, types et génériques. Ce
dernier test était sans effet : ses programmes (`T: Copy`) étaient tous
refusés. Il exige maintenant 11 versions acceptées sur 16, dont au moins 4
avec des corps réemployés.

## Suite, non faite (taille L)

1. **Abaissement incrémental.** Un cache par fonction doit invalider sur : les
   identifiants de fonction (ordre des fonctions puis instances génériques),
   les dispositions des types, les constantes, les contrats et invariants, les
   positions source inscrites dans l'IR (une ligne ajoutée les déplace), les
   messages, les clones et la table d'hôte. Première tranche proposée : mesurer
   ces dépendances et comparer en test une IR recomposée à l'IR fraîche, sans
   l'activer.
2. **`publish`** (23 ms à 36k) : forme canonique et comparaison de toutes les
   fonctions.
3. **`load`** (35 ms à 36k) et les passes globales de `check`.
