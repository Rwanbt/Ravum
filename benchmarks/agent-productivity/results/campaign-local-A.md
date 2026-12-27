# G2 — campagne 2 sur modèle local (`local-A`), 2026-12-27

Préenregistrée dans [`PROTOCOL.md`](../PROTOCOL.md) (commit `8da0a86d`, antérieur au premier essai).
Données : [`campaign-local-A.jsonl`](campaign-local-A.jsonl) — 240 essais sur 240, 0 erreur
d'infrastructure, aucune réponse tronquée. Échanges bruts et identité du modèle hors dépôt.

## Résultat

Avec ce modèle et ces tâches, **Ravum n'a apporté aucun gain** : taux de succès inférieur à Rust,
et coût plus élevé là où les trois conditions réussissent toujours.

| Condition | Succès | Cycles | Tokens entrée | Tokens sortie | Temps total |
|---|---|---|---|---|---|
| `ravum-nodoc` | 44/80 | 283 | 747 397 | 194 165 | 9 392 s |
| `ravum-compact` | 51/80 | 247 | 766 568 | 169 052 | 8 120 s |
| `rust` | 64/80 | 170 | 318 149 | 93 349 | 5 945 s |

Écart de taux de succès avec Rust (secondaire préenregistré) : `ravum-nodoc` −25,0 points
[−31,2 ; −18,8], `ravum-compact` −16,2 points [−22,5 ; −10,0] (bootstrap à 95 %).

**Critère principal (coût par succès) : `NA`** pour les deux conditions Ravum : une tâche sans
aucun succès chacune (t5 sans documentation, t3 avec les notes).

| Tâche | `ravum-nodoc` | `ravum-compact` | `rust` |
|---|---|---|---|
| t1 cart-defect | 10/10 | 10/10 | 10/10 |
| t2 order-refund | 10/10 | 10/10 | 10/10 |
| t3 ledger-undo | 2/10 | 0/10 | 10/10 |
| t4 stock-types | 10/10 | 10/10 | 10/10 |
| t5 account-migration | 0/10 | 1/10 | 10/10 |
| t6 parallel-chunks | 1/10 | 1/10 | 1/10 |
| t7 booking-regression | 10/10 | 10/10 | 10/10 |
| t8 calculator-ops | 1/10 | 9/10 | 3/10 |

## Analyse post hoc (non préenregistrée)

Sur les quatre tâches réussies 10/10 partout (t1, t2, t4, t7), rapport Ravum/Rust des moyenne géométrique, sur les tâches, des
moyennes arithmétiques de chaque tâche. Sélection faite après lecture des résultats : descriptif seulement.

| Rapport à Rust | Tokens entrée | Tokens sortie | Temps | Cycles |
|---|---|---|---|---|
| `ravum-nodoc` | 1,51 | 1,44 | 1,48 | 1,19 |
| `ravum-compact` | 2,57 | 1,49 | 1,66 | 1,22 |

## Lecture des échecs

Diagnostic du dernier cycle, ou sortie fausse ; les exemples cités viennent d'un essai relu par cellule.

- **t3** (Rust 10/10, Ravum 2/10 et 0/10) : surtout des sorties fausses ; dans l'essai relu, une
  opération refusée entre dans l'historique d'annulation.
- **t5** (Rust 10/10, Ravum 0/10 et 1/10) : « usage après déplacement » (19 échecs sur 19, accompagné
  sans notes d'un nom inconnu). Le code relu serait aussi refusé par rustc ; le modèle n'arrive pas
  à le corriger avec les moyens de Ravum.
- **t6** (1/10 partout) : interblocage, surtout des dépassements de délai, dans les deux langages.
  La tâche ne sépare pas les conditions.
- **t8** (`nodoc` 1/10, `compact` 9/10, Rust 3/10) : la division par zéro dépile avant de refuser.
  Seule tâche où les notes changent fortement le résultat et où Ravum dépasse Rust ; la cause de
  l'écart n'a pas été établie.
- Les notes compactes : +7 succès sur 80 (dont +8 sur t8), moins de cycles au total, mais plus de
  tokens d'entrée et aucun gain sur t3, t5, t6.

Refus propres à Ravum qui ont consommé des cycles (comptés à la relecture) : `"gold".to_string()`
refusé (`E-RES-UNKNOWN`) à la première réponse des 20 essais Ravum de t5 ; sur t3 avec les notes,
`ops.pop();` (`E-TYP-STATEMENT-VALUE`) puis `let _ = …` (`E-PARSE-EXPECTED`) dans 8 essais sur 10.

## Limites

- Un seul petit modèle local, raisonnement désactivé. Rien ne se transpose à un autre modèle.
- **Répétitions peu indépendantes** : à température 0,2, plusieurs cellules n'ont qu'une à trois
  réponses distinctes sur dix. Les intervalles sont trop étroits ; une cellule 10/10 ou 0/10 décrit
  surtout une tâche, pas dix observations.
- Aucun essai n'a réussi les exemples visibles puis échoué sur les cas cachés : le succès mesure
  « les exemples visibles en six cycles au plus », et les cas cachés n'ont rien ajouté ici.
- Huit tâches courtes, en un fichier, écrites par les auteurs de Ravum et publiques ; les notes
  compactes ont été rédigées par quelqu'un qui connaissait les tâches.
- Rust est connu du modèle, Ravum non. Compilateur Ravum et Cargo en profil dev.
- Durée réelle d'environ 6 h 30, au-delà des 2 à 4 h estimées (échecs à six cycles, délais de t6).
  N, tâches et réglages n'ont pas changé. Temps sur machine et carte graphique partagées : indicatifs.
- Go, TypeScript, multiagents et application active ne sont pas couverts.

## Sortie de `run.py report`

```text
runs 240/240, infra errors 0
t1-cart-defect ravum-compact: success 10/10 wilson95=(0.722, 1.0) cycles=1.00[1.00,1.00] total_s=12.08[12.02,12.09] model_s=10.39[10.38,10.42] build_s=0.66[0.64,0.67] input=1338.00[1338.00,1338.00] output=343.00[343.00,344.00]
t1-cart-defect ravum-nodoc: success 10/10 wilson95=(0.722, 1.0) cycles=1.00[1.00,1.00] total_s=10.72[10.67,10.82] model_s=9.09[9.03,9.12] build_s=0.67[0.65,0.69] input=648.00[648.00,648.00] output=343.00[343.00,346.00]
t1-cart-defect rust: success 10/10 wilson95=(0.722, 1.0) cycles=1.00[1.00,1.00] total_s=7.73[7.68,7.74] model_s=6.86[6.85,6.89] build_s=0.26[0.25,0.28] input=552.00[552.00,552.00] output=253.00[253.00,253.00]
t2-order-refund ravum-compact: success 10/10 wilson95=(0.722, 1.0) cycles=2.00[2.00,2.00] total_s=41.54[41.32,42.61] model_s=38.86[38.70,38.94] build_s=1.37[1.31,1.40] input=4030.00[4030.00,4030.00] output=1356.00[1356.00,1356.00]
t2-order-refund ravum-nodoc: success 10/10 wilson95=(0.722, 1.0) cycles=2.00[1.25,2.00] total_s=38.57[23.86,38.64] model_s=36.07[21.89,36.13] build_s=1.27[0.84,1.30] input=2650.00[1363.75,2650.75] output=1356.00[848.25,1356.00]
t2-order-refund rust: success 10/10 wilson95=(0.722, 1.0) cycles=1.00[1.00,1.00] total_s=15.99[15.97,16.04] model_s=15.07[15.04,15.09] build_s=0.27[0.26,0.27] input=843.00[843.00,843.00] output=588.00[588.00,588.00]
t3-ledger-undo ravum-compact: success 0/10 wilson95=(-0.0, 0.278) cycles=6.00[6.00,6.00] total_s=118.75[118.39,119.48] model_s=115.50[115.02,116.06] build_s=2.07[2.05,2.12] input=18410.00[18396.00,18411.00] output=3495.00[3482.00,3495.00]
t3-ledger-undo ravum-nodoc: success 2/10 wilson95=(0.057, 0.51) cycles=6.00[6.00,6.00] total_s=114.54[109.77,117.12] model_s=109.97[104.99,115.36] build_s=2.76[1.74,3.33] input=14437.50[14028.75,14778.00] output=3576.00[3418.00,3696.50]
t3-ledger-undo rust: success 10/10 wilson95=(0.722, 1.0) cycles=1.00[1.00,1.00] total_s=10.74[10.66,10.82] model_s=9.98[9.86,10.03] build_s=0.25[0.25,0.26] input=589.00[589.00,589.00] output=387.00[381.75,387.00]
t4-stock-types ravum-compact: success 10/10 wilson95=(0.722, 1.0) cycles=1.00[1.00,1.00] total_s=20.61[20.50,21.15] model_s=18.93[18.87,19.51] build_s=0.67[0.66,0.69] input=1690.00[1690.00,1690.00] output=685.00[685.00,685.00]
t4-stock-types ravum-nodoc: success 10/10 wilson95=(0.722, 1.0) cycles=1.00[1.00,1.00] total_s=18.66[18.51,18.73] model_s=17.01[16.87,17.03] build_s=0.70[0.68,0.72] input=1000.00[1000.00,1000.00] output=662.00[662.00,662.00]
t4-stock-types rust: success 10/10 wilson95=(0.722, 1.0) cycles=1.00[1.00,1.00] total_s=16.28[16.11,16.75] model_s=15.35[15.17,15.92] build_s=0.30[0.29,0.33] input=927.00[927.00,927.00] output=597.00[597.00,604.50]
t5-account-migration ravum-compact: success 1/10 wilson95=(0.018, 0.404) cycles=6.00[6.00,6.00] total_s=130.41[130.21,131.37] model_s=130.11[129.90,131.06] build_s=0.25[0.24,0.25] input=20881.00[20805.00,21281.75] output=3927.50[3912.00,3987.75]
t5-account-migration ravum-nodoc: success 0/10 wilson95=(-0.0, 0.278) cycles=6.00[6.00,6.00] total_s=126.22[124.83,126.62] model_s=125.89[124.51,126.29] build_s=0.26[0.24,0.27] input=18868.00[18301.50,18894.00] output=3898.50[3892.50,3908.00]
t5-account-migration rust: success 10/10 wilson95=(0.722, 1.0) cycles=1.00[1.00,1.00] total_s=13.99[13.78,14.08] model_s=13.12[12.92,13.21] build_s=0.28[0.28,0.29] input=670.00[670.00,670.00] output=522.00[518.00,522.00]
t6-parallel-chunks ravum-compact: success 1/10 wilson95=(0.018, 0.404) cycles=6.00[6.00,6.00] total_s=530.25[381.38,534.14] model_s=176.34[174.05,178.06] build_s=4.88[2.01,4.96] input=26598.00[25948.50,26855.00] output=5347.00[5280.00,5412.00]
t6-parallel-chunks ravum-nodoc: success 1/10 wilson95=(0.018, 0.404) cycles=6.00[6.00,6.00] total_s=525.79[525.61,525.84] model_s=169.66[169.54,170.06] build_s=4.96[4.88,4.98] input=22788.00[22788.00,22788.00] output=5412.00[5412.00,5412.00]
t6-parallel-chunks rust: success 1/10 wilson95=(0.018, 0.404) cycles=6.00[6.00,6.00] total_s=466.81[417.01,466.97] model_s=113.40[113.21,114.94] build_s=2.64[2.60,2.69] input=16566.00[16566.00,16611.00] output=3564.00[3564.00,3624.00]
t7-booking-regression ravum-compact: success 10/10 wilson95=(0.722, 1.0) cycles=1.00[1.00,1.00] total_s=21.78[21.69,22.16] model_s=20.00[19.98,20.48] build_s=0.68[0.65,0.68] input=1840.00[1840.00,1840.00] output=721.00[721.00,745.00]
t7-booking-regression ravum-nodoc: success 10/10 wilson95=(0.722, 1.0) cycles=1.00[1.00,1.00] total_s=20.30[20.27,20.68] model_s=18.65[18.54,18.90] build_s=0.67[0.65,0.69] input=1150.00[1150.00,1150.00] output=721.00[721.00,721.00]
t7-booking-regression rust: success 10/10 wilson95=(0.722, 1.0) cycles=1.00[1.00,1.00] total_s=16.22[16.19,16.27] model_s=15.31[15.30,15.34] build_s=0.28[0.27,0.29] input=998.00[998.00,998.00] output=588.00[588.00,588.00]
t8-calculator-ops ravum-compact: success 9/10 wilson95=(0.596, 0.982) cycles=2.00[2.00,2.00] total_s=37.09[36.56,37.18] model_s=35.31[34.66,35.45] build_s=0.71[0.68,0.80] input=3729.00[3729.00,3729.00] output=1234.00[1234.00,1235.50]
t8-calculator-ops ravum-nodoc: success 1/10 wilson95=(0.018, 0.404) cycles=6.00[6.00,6.00] total_s=117.93[116.46,120.04] model_s=111.84[110.78,116.54] build_s=3.91[2.49,4.15] input=14640.00[14610.00,14752.50] output=3612.00[3600.00,3657.00]
t8-calculator-ops rust: success 3/10 wilson95=(0.108, 0.603) cycles=6.00[4.50,6.00] total_s=103.07[75.25,103.70] model_s=100.48[73.22,101.06] build_s=1.44[1.05,1.46] input=14206.00[8773.00,14206.00] output=3225.00[2489.25,3225.00]
pooled ravum-compact: success 51/80 wilson95=(0.528, 0.734) input/success=15030.7 output/success=3314.7 total_s/success=159.2 cycles/success=4.8
pooled ravum-nodoc: success 44/80 wilson95=(0.441, 0.654) input/success=16986.3 output/success=4412.8 total_s/success=213.4 cycles/success=6.4
pooled rust: success 64/80 wilson95=(0.7, 0.873) input/success=4971.1 output/success=1458.6 total_s/success=92.9 cycles/success=2.7
ravum-compact/rust input: NA (missing values or a task without success)
ravum-compact/rust output: NA (missing values or a task without success)
ravum-compact/rust total_s: NA (missing values or a task without success)
ravum-compact/rust cycles: NA (missing values or a task without success)
ravum-compact-rust success rate: -0.162 ci95=[-0.225,-0.100]
ravum-nodoc/rust input: NA (missing values or a task without success)
ravum-nodoc/rust output: NA (missing values or a task without success)
ravum-nodoc/rust total_s: NA (missing values or a task without success)
ravum-nodoc/rust cycles: NA (missing values or a task without success)
ravum-nodoc-rust success rate: -0.250 ci95=[-0.312,-0.188]
```
