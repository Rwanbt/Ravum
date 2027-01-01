# État de la mission au 2026-12-01

Bilan honnête de ce qui est **dans `dev`**, de ce qui est **mesuré**, et de ce
qui **attend une décision du responsable**. Aucun gate n'est déclaré `PASS` :
`T14` et `T15` restent `PARTIAL`.

## Fusionné (état vérifié de `dev`, `cd75578`)

| Lot | PR | Preuve |
|---|---|---|
| `assert` abaissé en **trap localisé** (IR 1.17) : coordonnées Ravum dans le module, texte STD-8.1 identique publication / interpréteur / JIT | #274 | oracle trois moteurs, recensement **125 → 126/162** |
| Registre T14 : lot consigné, **et** `assert_eq` nommé comme lacune avec sa raison | #275 | `validate_repo_docs.py` |
| Conceptions chiffrées : `assert_eq` (A/B/C) et appels hôte typés (UI-D30) | #276 | documents `PROPOSED` |
| **UI-D33** : `z_index` (entre frères), `scale` (par axe), `translate`, curseur — peinture et test de frappe indissociables | #277 | `ui-core` 68 tests, `ui-shell` 22 |
| **UI-D9** : seuils p95 vérifiés par le banc (exit 1 si dépassés, échantillon vide refusé) | #278 | `ui-baseline` 5 tests + mesure |
| **UI-D9 (2ᵉ volet)** : coût de production des événements par le JIT, mesuré sans seuil | #279 | production p50 51,6–52,3 µs ; consommation 28,4–28,6 µs |

## Chiffres à retenir (machine de référence, release)

- Affichage, 120 nœuds : validée **182–197 µs** p95, patch **233–246 µs** p95.
  Seuils : 250 µs et 400 µs.
- Moteur de développement : production **≈52 µs**, consommation **≈29 µs** (p50).
- Remplacement à chaud sur `ledger` : **26,1 ms** de compilation JIT pour une
  fonction éditée, 50 corps réutilisés (instantané 2026-11-29).

## Ce qui n'est pas fait, et pourquoi

- **`assert_eq` dans l'IR** : il exige de convertir un scalaire en texte, ce que
  l'IR ne sait pas faire. Option A (deux instructions, formatage §12 une seule
  fois) recommandée ; **décision du responsable**.
- **Rotation (`style.prop` 23)** : refusée, faute d'un peintre capable de la
  dessiner ; refuser vaut mieux qu'un no-op qui ferait divergier l'image et le
  clic.
- **E/S hôte** : conception écrite (table d'opérations typées, `Result`, refus
  sous `effects(rt)`), **non implémentée**.
- **État durable** (UI-D28/A2) : bloque la moitié « état conservé » de l'objectif
  `ledger`.
- **U5 jetons nommés** : option A retenue, **non implémentée** (registre v3).
- **`T14 PASS`** : exige la ratification d'ADR-010, qui appartient au responsable.

## Points de vigilance signalés pendant le travail

1. **Le seuil de 250 µs peut être franchi sous charge** (263,5 µs observé une
   fois, 190,8–197,0 µs au repos). La borne n'a **pas** été élargie.
2. **EFF-2.7 et MACH-5.4 se contredisent** : `sin`/`cos`/`exp`/`ln`/`log10` sont
   déclarés purs par l'une et hors noyau vérifiable par l'autre. Les corrections
   possibles n'appartiennent pas à un agent.
3. **Deux tests de publication figeaient** un texte d'assertion non conforme à
   STD-8.1 ; ils ont été mis à jour vers la spec, avec colonne vérifiée
   (exigence augmentée, jamais réduite).

## Prochaine étape recommandée

Par ordre d'impact, et chacun avec sa décision préalable :

1. `assert_eq` option A (achève l'axe assertions de T14).
2. E/S hôte typées (débloque `ledger` sur le moteur de développement).
3. État durable A2 (débloque le texte saisi et la conservation d'état).
4. U5 jetons nommés (thèmes réels, Verify exact).
