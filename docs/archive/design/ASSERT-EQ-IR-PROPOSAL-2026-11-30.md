# Conception proposée — `assert_eq` dans l'IR (T14, STD-8.3)

Statut : **PROPOSED**. Aucune décision n'est prise ici, aucun code n'est
engagé. Ce document chiffre les options pour que le responsable tranche.

## Le problème, en une phrase

STD-8.3 exige que l'échec de `assert_eq` imprime
`panic: assertion failed: <file>:<line>:<col>: left = <a>, right = <b>`,
où `<a>` et `<b>` suivent les règles de formatage §12 ; l'IR sait déjà
comparer deux valeurs et s'arrêter, mais **ne sait pas produire ce texte** :
il n'a aucune instruction qui convertit un scalaire en texte pour construire
une chaîne.

## Ce qui existe déjà (vérifié dans le dépôt, 2026-11-30)

| Élément | État |
|---|---|
| `Term::TrapLocated` + `Term::located_message` (IR 1.17) | livré, texte STD-8.1 identique sur les trois moteurs |
| Abaissement de `assert(cond)` | livré (`lower.rs`) |
| Comparaison `==` sur les types admis (TYP-7.3) | livrée (`BinOp::Eq`) |
| Conversions **vers l'affichage** (`io::println` d'un scalaire) | livrées, mais elles écrivent vers un flux, pas vers une chaîne |
| Conversion scalaire → `String` dans l'IR | **absent** |

Le `left = …, right = …` n'est donc pas un détail : c'est une **capacité de
mise en forme** que l'IR n'a jamais eue.

## Options

### A. Deux instructions IR additives (`StrFromInt`, `StrFromFloat`)

- Coût : +2 instructions, +2 chemins dans l'interpréteur (formatage §12
  réutilisé du chemin `println`), +2 chemins au JIT (appel à des aides du
  runtime commun, comme les autres conversions).
- Surface de test : un oracle à trois moteurs par type (entiers signés/non
  signés, `f32`/`f64` — attention : §12 impose `to_string`, pas l'affichage
  Rust), plus les cas adverses (`i64::MIN`, `-0.0`, `NaN`, `inf`).
- Compatibilité : version IR 1.18, additive ; les modules existants restent
  valides.
- Risque : la mise en forme devient une primitive du langage. Toute évolution
  de §12 touche l'IR.

### B. Une seule instruction IR `FmtScalar(Ty)` polymorphe

- Coût : +1 instruction, mais chaque backend doit décider du format à partir
  du type — donc la règle §12 est dupliquée par backend, exactement ce que
  `TrapLocated` vient d'éviter pour les coordonnées.
- Risque : divergence silencieuse inter-moteurs sur les flottants. **À
  écarter** pour la même raison que l'option B des jetons (§`TOKENS-U5`).

### C. Ne pas abaisser `assert_eq` (statut actuel) et le documenter

- Coût : nul.
- Conséquence : le refus reste dans le recensement (126/162) avec sa raison,
  désormais écrite dans le registre T14 (PR #275). Un programme qui utilise
  `assert_eq` ne tourne pas sur le moteur de développement, alors que `run`
  et la publication le compilent.
- Risque : c'est la seule assertion que les tests d'application écrivent
  naturellement (`assert_eq(reste, 0)`), donc un trou visible sur `ledger`.

## Recommandation

**A**, avec la règle §12 implémentée **une seule fois** dans le runtime
commun (`ravum_lang_sema`), les deux instructions ne faisant que l'appeler —
c'est le modèle qui a réussi pour `ui_runtime` et pour les traps localisés.
Le coût est de deux opcodes et d'un oracle ; le gain est qu'aucune assertion
standard ne casse le moteur de développement.

## Ce qui reste à décider par le responsable

1. A, B (écartée) ou C ?
2. Si A : les deux instructions portent-elles un `Ty` explicite (validation
   typée dans `Module::validate`) ? Je recommande oui.
3. Si A : la version IR passe à 1.18 et `TrapLocKind` gagne une variante
   `AssertEq { left, right }` — acceptez-vous l'extension de cette énumération ?
