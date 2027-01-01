# Décisions du responsable — 2026-12-20

Source : réponse du responsable dans la session de l'agent, le 2026-12-20.
L'agent consigne ; il ne décide pas.

| Id | Question | Décision |
|---|---|---|
| DEC-1220-1 | Types opaques du runtime (`Future`, `Sender`, `TcpListener`…) dans l'IR | **Admis** dans l'IR via des handles opaques gérés par la table d'opérations hôte (cohérent D1a) ; **refusés sous `effects(rt)`** |
| DEC-1220-2 | Tranches `[T]` dans l'IR/JIT | **Lot dédié** aux tranches `[T]` dans l'IR/JIT |
| DEC-1220-3 | Calendrier de l'audit humain externe (T4/T10/T12/T15) | L'audit humain externe n'aura lieu **qu'à la toute fin du projet** ; d'ici là, le dossier d'audit est préparé |

Aucun gate ne change de statut du fait de ces décisions. Le modèle de menace
qui accompagne le dossier d'audit : [`THREAT_MODEL.md`](../../security/THREAT_MODEL.md).