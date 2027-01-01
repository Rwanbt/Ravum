# RFC-CONST-SHIFT-BITS — Bits perdus par `<<` dans une constante

**Statut : `ACCEPTED`** · 2026-12-29 · tranchée par le responsable :
des bits perdus sont un débordement, à toutes les largeurs
([DEC-1229-1](../archive/decision/DECISIONS-2026-12-29.md)). Appliqué (G-5.12).

G-5.12 refuse un « débordement » dans un `const_expr`, sans dire si des bits
perdus par `<<` en sont un. À l'exécution, seul un décalage d'au moins la
largeur panique (EXPR-3.3) ; les bits sortants sont perdus.

Comportement avant la décision :

| Constante | Bits perdus |
|---|---|
| `i8`…`i64`, `u8`…`u64` | refusé (`E-TYP-CONST`) |
| `i128` | accepté, même valeur qu'à l'exécution |
| `u128`, bit 127 du résultat nul | accepté, même valeur qu'à l'exécution |
| `u128`, bit 127 du résultat à 1 | refusé |

**Question** : des bits perdus par `<<` dans une constante sont-ils un
débordement (refus pour toutes les largeurs) ou la valeur d'exécution (acceptée
pour toutes les largeurs) ?

**Réponse** : un débordement. Depuis DEC-1229-1, le résultat doit valoir
exactement gauche × 2^quantité dans le type : `1 << 127u32` reste accepté en
`u128`, `-1 << 127u32` en `i128` ; `1 << 127u32` en `i128` est refusé.
L'exécution est inchangée.
