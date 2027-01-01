# Décisions du responsable — 2026-12-26

Elles ne ratifient aucun ADR ni ne changent l'état d'un gate.

| ID | Décision | Suite |
|---|---|---|
| DEC-1226-1 | Perdre des mises à jour d'état pendant la migration d'un remplacement à chaud n'est **pas** acceptable. Là où une migration sans perte ne peut pas être garantie, la migration à chaud est refusée et l'ancienne version continue avec son état (un refus n'est pas une perte). **Remplace DEC-1225-3** et l'acceptation inscrite dans HR-1.9 | Code, spec (HR-1.9, DSP-1.9), [RFC-LOSSLESS-MIGRATION](../../rfc/RFC-LOSSLESS-MIGRATION.md) (`PROPOSED`) |
| DEC-1226-2 | Une requête au daemon est bornée à 16 Mio (ligne JSON, TCP et stdin) | Code et test |
| DEC-1226-3 | Le code de diagnostic `E-HR-STATE-HEAP` (PR #386) est confirmé | Registre inchangé |
| DEC-1226-4 | Les mesures de référence avec des agents IA sont faites avec une IA locale | Banc G2 |
