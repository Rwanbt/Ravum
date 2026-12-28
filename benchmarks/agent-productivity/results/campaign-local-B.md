# G2 — campagne 3 sur modèle local (`local-A`) : syntaxe tolérante et notes de diagnostic

Préenregistrée dans [`PROTOCOL.md`](../PROTOCOL.md) (commit `4ba74ee7`, antérieur au premier essai).
Compilateur de `3b5c401b`, comparé à la [campagne 2](campaign-local-A.md). Données :
[`campaign-local-B.jsonl`](campaign-local-B.jsonl) — 160 essais sur 160, 0 erreur d'infrastructure,
aucune réponse tronquée. Échanges bruts et identité du modèle hors dépôt.

## Contrôles de comparabilité

- `run.py`, runner, tâches et notes identiques (`git diff 8da0a86d`) ; même moteur, mêmes paramètres.
- Rejeu avant la campagne des 18 requêtes Rust de la répétition 0 : réponses et nombres de tokens
  identiques (18/18). Les 80 essais Rust de la campagne 2 servent donc de référence, non relancés.
- Les 160 premières requêtes et réponses Ravum sont identiques à celles de la campagne 2 : les écarts
  ne viennent que de ce que le compilateur a accepté ou répondu ensuite.

## Résultat principal (préenregistré)

| Condition | Succès avant | Succès après | Écart [bootstrap 95 %] |
|---|---|---|---|
| `ravum-nodoc` | 44/80 | 54/80 | **+12,5 points** [+6,2 ; +18,8] |
| `ravum-compact` | 51/80 | 55/80 | +5,0 points [−1,3 ; +11,3] : pas de conclusion |

**Tout le gain vient de t5** (migration de comptes) : `nodoc` 0/10 → 10/10, `compact` 1/10 → 5/10.
Sur les sept autres tâches, le nombre de succès est le même avant et après, tâche par tâche.

| Tâche (succès sur 10) | `nodoc` avant → après | `compact` avant → après | Rust |
|---|---|---|---|
| t1 cart-defect | 10 → 10 | 10 → 10 | 10 |
| t2 order-refund | 10 → 10 | 10 → 10 | 10 |
| t3 ledger-undo | 2 → 2 | 0 → 0 | 10 |
| t4 stock-types | 10 → 10 | 10 → 10 | 10 |
| t5 account-migration | 0 → 10 | 1 → 5 | 10 |
| t6 parallel-chunks | 1 → 1 | 1 → 1 | 1 |
| t7 booking-regression | 10 → 10 | 10 → 10 | 10 |
| t8 calculator-ops | 1 → 1 | 9 → 9 | 3 |

## Secondaires (préenregistrés)

| Par succès, tous essais | Cycles | Tokens entrée | Tokens sortie | Temps |
|---|---|---|---|---|
| `nodoc` avant → après | 6,4 → 4,5 | 16 986 → 10 556 | 4 413 → 3 084 | 213 → 159 s |
| `compact` avant → après | 4,8 → 4,2 | 15 031 → 12 630 | 3 315 → 2 862 | 159 → 156 s |
| `rust` (campagne 2) | 2,7 | 4 971 | 1 459 | 93 s |

Face à Rust (64/80) : `nodoc` −12,5 points [−18,8 ; −6,2] (avant −25,0), `compact` −11,2 points
[−18,7 ; −5,0] (avant −16,2). **Ravum reste derrière Rust** en succès et en coût cumulé. Le critère
principal de la campagne 2 (rapport de coût par succès) reste `NA` : `compact` n'a aucun succès sur
t3. `nodoc` a désormais un succès par tâche, mais `run.py report` rend aussi `NA` car des tirages
du bootstrap n'en ont aucun.

Cycles repartis d'un diagnostic contenant le code (diagnostics renvoyés au modèle ; celui du dernier
cycle n'est pas compté) :

| Code | `nodoc` avant → après | `compact` avant → après |
|---|---|---|
| `E-TYP-STATEMENT-VALUE` | 2 → 0 | 18 → 0 |
| `E-PARSE-EXPECTED` | 2 → 1 | 8 → 0 |
| `E-RES-UNKNOWN` | 51 → 3 | 14 → 5 |
| `E-OWN-USE-AFTER-MOVE` (non préenregistré) | 50 → 12 | 47 → 30 |

## Lecture

- La nouvelle syntaxe supprime les refus visés. Sur t3 (`compact`), cela ne change pas le résultat :
  toujours 0/10.
- Sur t5, les premières réponses, identiques, appelaient `to_string` sur un texte, alors refusé. La
  part respective de la syntaxe et des notes de diagnostic dans le gain n'est pas mesurée.

## Limites

- Celles préenregistrées : sessions différentes (temps indicatifs), changements du compilateur non
  séparables, et surtout **syntaxe choisie après lecture des échecs de ces mêmes tâches**. Le gain,
  concentré sur une tâche, ne dit rien d'autres programmes.
- Répétitions peu indépendantes (température 0,2) : un 0/10 → 10/10 décrit une tâche, pas dix
  observations ; les intervalles sont trop étroits.
- Un seul petit modèle local, raisonnement désactivé ; notes compactes non mises à jour.
