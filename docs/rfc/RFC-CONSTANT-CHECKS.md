# RFC-CONSTANT-CHECKS — Échecs certains détectés avant l'exécution

**Statut : `PROPOSED`** · 2026-12-29 · G8 (analyses légères) · ADR liés : 004, 040.

## Ce qui existe sans décision

`check --facts` (option, information seule) ajoute à la sortie un tableau
`facts` (`--json`) ou des lignes `fact:` (texte). Aucun code `E-*`/`W-*`
nouveau, aucun changement d'acceptation, de `status`, de `summary` ni de code
de sortie ; sans l'option, la sortie est inchangée. Champ JSON additif
(DIAG-9.3).

`kind` : `division_by_zero`, `remainder_by_zero`, `arithmetic_overflow`,
`shift_overflow`, `index_out_of_bounds`, `requires_false`.

**Ce qu'un fait affirme** : évaluer cette expression panique toujours, et aucune
branche de la fonction ne la contourne. Une opération antérieure peut arrêter
l'exécution avant (panic, sortie, appel qui ne revient pas), et rien ne dit que
la fonction est appelée. Détails et formes ignorées :
`crates/ravum-lang-sema/src/certain_faults.rs`.

Constantes suivies : littéraux, `const`, `let` immuables. L'initialiseur d'un
`const` est réévalué par la passe : `!`, cast, valeur hors du type ou au-delà de
`i128::MAX`, et tout ce qui en dérive, restent inconnus. Non suivis : `mut`,
casts, flottants, valeurs de retour, branches conditionnelles, corps de boucle,
`async fn`, `requires` de méthodes.

## Déjà refusé avant cette RFC

Constantes `const` en erreur (`E-TYP-CONST`), littéral hors bornes
(`E-TYP-LITERAL-RANGE`), indice de tuple (`E-TYP-FIELD`), décalage négatif
(`E-TYP-SHIFT`), traps sous `rt` (RFC-RT-TRAPS-1).

## Question au responsable

Sous `core`, une opération qui panique à coup sûr doit-elle :

1. **rester un fait** sur demande (état actuel) ;
2. **devenir un avertissement** visible par défaut : un nouveau code `W-*`, donc
   une révision de la liste fermée DIAG-1.6 ; verdict et code de sortie
   inchangés ;
3. **devenir une erreur** : des programmes aujourd'hui acceptés seraient refusés
   (changement normatif ; le panic à l'exécution est aujourd'hui conforme à
   EXPR-3.1/3.2/7.6) ?

Recommandation : **2**, après un usage de `--facts` sans faux positif constaté.
Le refus (3) frapperait aussi du code jamais exécuté.

## Coût mesuré

2026-12-29, base `0fc57b8c`, release, Linux x86-64, machine chargée
(charge ≈ 4,5), médianes de 21 `check --json` avec/sans `--facts`. Indicatif.

| Entrée | sans | avec |
|---|---|---|
| 18 000 lignes, 1 800 fonctions | 2 496 ms | 2 543 ms (+2 %, dans le bruit) |
| cas défavorable : 550 chaînes de 250 additions constantes | 324 ms | 460 ms (+42 %) |

## Falsification

Un programme signalé qui atteint l'expression sans paniquer, sur un des moteurs,
est un défaut de l'analyse.
