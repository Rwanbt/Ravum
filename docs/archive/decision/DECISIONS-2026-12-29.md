# Décisions du responsable — 2026-12-29

Elles ne ratifient aucun ADR ni ne changent l'état d'un gate.

| ID | Décision | Suite |
|---|---|---|
| DEC-1229-1 | Dans une constante, un `<<` en `i128` / `u128` qui perd des bits est **refusé** (`E-TYP-CONST`), comme pour les largeurs plus petites : le résultat doit valoir exactement gauche × 2^quantité dans le type. L'exécution est inchangée. **Breaking** : des constantes 128 bits acceptées auparavant sont refusées | Code, tests, spec (G-5.12), [RFC-CONST-SHIFT-BITS](../../rfc/RFC-CONST-SHIFT-BITS.md) (`ACCEPTED`) |
