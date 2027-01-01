# G2 — pilote sur modèle local (`local-A`), 2026-12-26

Données brutes : [`pilot-local-A.jsonl`](pilot-local-A.jsonl) (45 essais sur 45 prévus, 0 erreur
d'infrastructure, aucune réponse tronquée). Protocole et amendement : [`PROTOCOL.md`](../PROTOCOL.md).
Commit du harnais : `aba8114`. Les échanges bruts et l'identité du modèle sont hors dépôt.

## Par condition (totaux sur 15 essais)

| Condition | Succès | Cycles | Tokens entrée | Tokens sortie | Temps total (indicatif) |
|---|---|---|---|---|---|
| `ravum-nodoc` | 7/15 | 25 | 38 875 | 14 510 | 508 s |
| `ravum-doc` | 6/15 | 16 | 603 610 | 8 463 | 1 808 s |
| `rust` | 10/15 | 15 | 8 390 | 6 056 | 193 s |

## Par tâche (succès)

| Tâche | `ravum-nodoc` | `ravum-doc` | `rust` |
|---|---|---|---|
| t1 défaut logique | 5/5 | 5/5 | 5/5 |
| t2 évolution d'un état | 0/5 | 0/5 | 0/5 |
| t3 fonctionnalité | 2/5 | 1/5 | 5/5 |

Intervalles de Wilson à 95 % : 5/5 = 0,57–1 ; 0/5 = 0–0,43 ; 1/5 = 0,04–0,62 ; 2/5 = 0,12–0,77.

## Sortie de `run.py report` (médiane [quartiles])

```text
runs 45/45, infra errors 0
t1-cart-defect ravum-doc: success 5/5 wilson95=(0.566, 1.0) cycles=1.00[1.00,1.00] total_s=105.83[101.93,106.01] model_s=103.65[100.22,103.76] build_s=0.95[0.73,1.08] input=37586.00[37586.00,37586.00] output=347.00[343.00,347.00]
t1-cart-defect ravum-nodoc: success 5/5 wilson95=(0.566, 1.0) cycles=1.00[1.00,1.00] total_s=13.28[12.57,13.32] model_s=10.88[10.70,11.06] build_s=1.01[0.81,1.03] input=561.00[561.00,561.00] output=347.00[347.00,347.00]
t1-cart-defect rust: success 5/5 wilson95=(0.566, 1.0) cycles=1.00[1.00,1.00] total_s=8.77[8.59,8.88] model_s=7.85[7.83,8.02] build_s=0.27[0.27,0.27] input=465.00[465.00,465.00] output=253.00[253.00,253.00]
t2-order-refund ravum-doc: success 0/5 wilson95=(-0.0, 0.434) cycles=1.00[1.00,1.00] total_s=120.01[119.21,121.14] model_s=118.15[117.45,119.12] build_s=0.87[0.86,0.88] input=37803.00[37803.00,37803.00] output=676.00[676.00,676.00]
t2-order-refund ravum-nodoc: success 0/5 wilson95=(-0.0, 0.434) cycles=1.00[1.00,1.00] total_s=21.98[21.60,22.59] model_s=20.01[19.93,20.35] build_s=0.88[0.76,1.02] input=778.00[778.00,778.00] output=676.00[676.00,677.00]
t2-order-refund rust: success 0/5 wilson95=(-0.0, 0.434) cycles=1.00[1.00,1.00] total_s=18.06[17.65,18.11] model_s=17.29[16.91,17.35] build_s=0.29[0.29,0.33] input=686.00[686.00,686.00] output=586.00[586.00,586.00]
t3-ledger-undo ravum-doc: success 1/5 wilson95=(0.036, 0.624) cycles=1.00[1.00,1.00] total_s=117.14[114.47,117.34] model_s=114.05[111.83,114.84] build_s=1.13[0.84,1.16] input=37668.00[37668.00,37668.00] output=568.00[568.00,568.00]
t3-ledger-undo ravum-nodoc: success 2/5 wilson95=(0.118, 0.769) cycles=2.00[2.00,3.00] total_s=39.15[37.08,65.50] model_s=36.72[35.26,62.92] build_s=1.01[0.80,1.08] input=1944.00[1940.00,4932.00] output=1136.00[1128.00,2134.00]
t3-ledger-undo rust: success 5/5 wilson95=(0.566, 1.0) cycles=1.00[1.00,1.00] total_s=12.11[11.94,12.16] model_s=11.41[11.24,11.45] build_s=0.26[0.25,0.27] input=527.00[527.00,527.00] output=380.00[373.00,380.00]
ravum-doc/rust input: NA (missing values or a task without success)
ravum-doc/rust output: NA (missing values or a task without success)
ravum-doc/rust total_s: NA (missing values or a task without success)
ravum-doc/rust cycles: NA (missing values or a task without success)
ravum-nodoc/rust input: NA (missing values or a task without success)
ravum-nodoc/rust output: NA (missing values or a task without success)
ravum-nodoc/rust total_s: NA (missing values or a task without success)
ravum-nodoc/rust cycles: NA (missing values or a task without success)
```

## Lecture

- **Critère principal : `NA`.** t2 n'a aucun succès, dans aucune condition : le coût par succès
  n'est pas défini. Aucune conclusion Ravum contre Rust sur les tokens ou le temps.
- t2 : dans les trois réponses inspectées (une par condition, répétition 0), une commande expédiée
  devient annulable, contre la règle « les autres transitions sont inchangées ». L'unique exemple
  visible ne le détecte pas, la boucle s'arrête, les cas cachés échouent. Les autres répétitions n'ont pas
  été relues ; ces lectures viennent des échanges bruts gardés hors dépôt. La tâche n'a pas discriminé les conditions.
- t3 est la seule tâche où les succès diffèrent (Rust 5/5, Ravum 2/5 et 1/5) ; les intervalles de Rust
  recouvrent ceux des deux conditions Ravum. Parmi les diagnostics Ravum renvoyés au modèle :
  comparaison `&String == &text`, champ lu sur un `Option`, `let` en position d'expression,
  type non inféré.
- Dans ces essais, la documentation multiplie les tokens d'entrée et le temps sans gain de succès
  observé.

## Menaces pour la validité

- Un seul petit modèle local à poids ouverts, raisonnement désactivé : rien ne se transpose à un
  autre modèle ou réglage.
- Ravum lui est inconnu, Rust non ; Ravum n'a pas la concaténation `String + &str` (voir
  `PROTOCOL.md`).
- 3 tâches courtes, écrites par les auteurs de Ravum, publiques ; N = 5.
- Arrêt au premier succès des exemples visibles (un à quelques cas) : le succès mesure surtout la
  première réponse correcte sur des règles non illustrées.
- Temps indicatifs : machine et carte graphique partagées avec d'autres travaux ; compilateur Ravum
  et Cargo en profil dev. RAM et CPU du serveur de modèle non mesurés.
- N a été réduit à 5 avant le premier essai par prudence sur la durée ; la campagne a finalement
  pris environ 42 minutes. N n'a pas été étendu après lecture des résultats.

Suite possible (nouvelle campagne, pas une retouche de celle-ci) : jeu retenu hors dépôt, plus de
tâches, exemples visibles revus pour t2, N = 10.
