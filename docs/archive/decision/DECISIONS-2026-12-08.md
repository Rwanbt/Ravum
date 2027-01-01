# Décisions du responsable — 2026-12-08

Source : réponse du responsable dans la session de l'agent, le 2026-12-08.
L'agent consigne ; il ne décide pas.

| Id | Question | Décision |
|---|---|---|
| D6 | Opération hôte standard « somme parallèle » pour `ledger` (option D1b) : somme d'une liste d'entiers `i64` rendue en `i128`, parallélisme géré par l'hôte, aucun thread dans l'IR | **Oui** |
| D7 | Fusion de la PR #293 (décisions du 2026-12-06, ADR-010 `ACCEPTED`, garde-fou de documentation resserré) | **Autorisée** — à fusionner par l'agent |
| D8 | Critère « machine au repos » du banc UI-D9 (D4) : charge moyenne sur 1 minute ≤ 0,25 × CPU logiques, avant et après la mesure | **Confirmé** |

Aucun gate ne passe `PASS` du fait de ces décisions.
