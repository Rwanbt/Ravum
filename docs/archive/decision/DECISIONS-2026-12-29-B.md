# Décisions du responsable — 2026-12-29 (B)

> Fichier distinct de celui de DEC-1229-1, préparé en parallèle.

## DEC-1229-2 — Fautes certaines : avertir, puis refuser

**Question** ([RFC-CONSTANT-CHECKS](../../rfc/RFC-CONSTANT-CHECKS.md)) : sous
`core`, que faire d'une opération qui panique à coup sûr ?

**Décision du responsable :** « avertir puis refuser ».

- **Étape 1 (cette décision)** : les fautes certaines deviennent un
  avertissement visible par défaut, `W-TYP-CERTAIN-PANIC` (DIAG-1.11), ajouté à
  la liste fermée de DIAG-1.6. Aucun programme n'est refusé et aucun code de
  sortie ne change ; `lint --deny` (option existante) peut le traiter en échec.
- **Étape 2 (refus)** : **non implémentée**. Elle demande une décision distincte
  après une période sans faux positif.
