# Décisions du responsable — 2026-12-26

Elle ne ratifie aucun ADR ni ne change l'état d'un gate.

| ID | Décision | Suite |
|---|---|---|
| DEC-1226-1 | Perdre des mises à jour d'état pendant la migration d'un remplacement à chaud n'est **pas** acceptable. Là où une migration sans perte ne peut pas être garantie, la migration à chaud est refusée et l'ancienne version continue avec son état (un refus n'est pas une perte). **Remplace DEC-1225-3** et l'acceptation inscrite dans HR-1.9 | Code, spec (HR-1.9, DSP-1.9), [RFC-LOSSLESS-MIGRATION](../rfc/RFC-LOSSLESS-MIGRATION.md) (`PROPOSED`) |
