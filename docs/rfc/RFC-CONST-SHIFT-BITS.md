# RFC-CONST-SHIFT-BITS — Bits perdus par `<<` dans une constante

**Statut : `PROPOSED`** · 2026-12-29 · question ouverte, aucun changement demandé
tant qu'elle n'est pas tranchée.

G-5.12 refuse un « débordement » dans un `const_expr`, sans dire si des bits
perdus par `<<` en sont un. À l'exécution, seul un décalage d'au moins la
largeur panique (EXPR-3.3) ; les bits sortants sont perdus.

Comportement actuel, conservé :

| Constante | Bits perdus |
|---|---|
| `i8`…`i64`, `u8`…`u64` | refusé (`E-TYP-CONST`) |
| `i128` | accepté, même valeur qu'à l'exécution |
| `u128`, bit 127 du résultat nul | accepté, même valeur qu'à l'exécution |
| `u128`, bit 127 du résultat à 1 | refusé |

**Question** : des bits perdus par `<<` dans une constante sont-ils un
débordement (refus pour toutes les largeurs) ou la valeur d'exécution (acceptée
pour toutes les largeurs) ?
