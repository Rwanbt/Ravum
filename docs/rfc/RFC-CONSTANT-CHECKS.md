# RFC-CONSTANT-CHECKS — Échecs certains détectés avant l'exécution

**Statut : `ACCEPTED` pour l'étape 1** (avertissement, DEC-1229-2,
2026-12-29) · **étape 2 (refus) : `PROPOSED`, non implémentée** · G8 (analyses
légères) · ADR liés : 004, 040.

## Étape 1 — avertissement

`W-TYP-CERTAIN-PANIC` (DIAG-1.11) : division ou reste par zéro, débordement
arithmétique ou de décalage, indice hors bornes d'un tableau, `requires` faux,
sur des opérandes constants. `check` et `lint` l'affichent, le serveur LSP le
publie, et les rapports `--json` le contiennent. Comme tout avertissement,
`build`, `run` et `test` ne l'affichent pas en mode texte.

- Aucun changement d'acceptation, de `status` ni de code de sortie. Seul
  `lint --deny W-TYP-CERTAIN-PANIC` (ou `--deny all`) en fait un échec.
- Aucune suppression locale : Core 1.0 n'a pas d'attribut, et `let _x = 1 / 0`
  avertit aussi (le préfixe `_` ne vise que la variable inutilisée).
- Aucun avertissement tant que le programme a une erreur.
- Budget (DIAG-1.7) : il n'occupe que les places libres et les cède à tout autre
  diagnostic ; l'excédent est omis sans compte.

**`check --facts`** complète `--json` : le tableau `facts` donne la forme
structurée des mêmes avertissements (`kind`, `function`, même `span`, même
message). En texte, l'option n'ajoute plus rien : la ligne `fact:` doublait
l'avertissement. `kind` : `division_by_zero`, `remainder_by_zero`,
`arithmetic_overflow`, `shift_overflow`, `index_out_of_bounds`,
`requires_false`.

## Ce que l'avertissement affirme

Évaluer cette expression panique toujours, et aucune branche de la fonction ne la
contourne. Une opération antérieure peut arrêter l'exécution avant (panic,
sortie, appel qui ne revient pas), et rien ne dit que la fonction est appelée.
Détails et formes ignorées : `crates/ravum-lang-sema/src/certain_faults.rs`.

Constantes suivies : littéraux, `const`, `let` immuables. L'initialiseur d'un
`const` est réévalué par la passe : `!`, cast, valeur hors du type ou au-delà de
`i128::MAX`, et tout ce qui en dérive, restent inconnus. Non suivis : `mut`,
casts, flottants, valeurs de retour, branches conditionnelles, corps de boucle,
`async fn`, `requires` de méthodes.

## Déjà refusé avant cette RFC

Constantes `const` en erreur (`E-TYP-CONST`), littéral hors bornes
(`E-TYP-LITERAL-RANGE`), indice de tuple (`E-TYP-FIELD`), décalage négatif
(`E-TYP-SHIFT`), traps sous `rt` (RFC-RT-TRAPS-1).

## Étape 2 — refus (non ratifiée)

Elle refuserait des programmes aujourd'hui acceptés, y compris du code jamais
exécuté : le panic à l'exécution est conforme à EXPR-3.1/3.2/7.6. Critère
**proposé** pour la soumettre au responsable, à confirmer ou modifier :

1. au moins **90 jours** et **une version publiée** avec l'avertissement actif
   par défaut ;
2. **zéro** faux positif (programme averti qui atteint l'expression sans
   paniquer sur un des moteurs) connu pendant les 90 derniers jours ; chaque
   faux positif remet le délai à zéro ;
3. un test différentiel d'au moins **10 000 programmes générés** avec fautes
   constantes, `rustc`, interpréteur et JIT, sans désaccord ;
4. sur les `.rv` du dépôt et les applications d'essai, chaque avertissement est
   une panique voulue et identifiée.

## Coût

Le travail est borné (DIAG-1.11). Le parcours visite chaque expression un nombre
fixe de fois. Seules les clauses `requires` sont réévaluées à chaque appel : 256
unités par appel, puis silence, à l'identique en vérification complète ou
incrémentale. Les messages ne sont construits que pour les 100 premières fautes
de chaque fichier, donc `facts` s'arrête là aussi.

La passe parcourt chaque corps d'un programme sans erreur, y compris les corps
réutilisés par la vérification incrémentale : ses avertissements ne sont pas mis
en cache. Mesures : message du commit.

## Falsification

Un programme averti qui atteint l'expression sans paniquer, sur un des moteurs,
est un défaut de l'analyse.
