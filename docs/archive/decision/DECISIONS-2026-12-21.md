# Décisions du responsable — 2026-12-21

Source : réponse du responsable (« Oui ») dans la session de l'agent, le
2026-12-21, aux recommandations présentées pour
[`RFC-IR-DET-SCHEDULER`](../../rfc/RFC-IR-DET-SCHEDULER.md) §7. L'agent consigne ;
il ne décide pas.

| Id | Question | Décision du responsable |
|---|---|---|
| DEC-1221-1 | Remplacer D1b ([DECISIONS-2026-12-06](DECISIONS-2026-12-06.md)) par IRS-1 à IRS-8 | **Oui.** Les threads et les tâches entrent dans l'IR et le JIT, exécutés à tour de rôle par un ordonnanceur hôte aligné sur le profil `det`. Pas de parallélisme réel dans l'IR. D1a (pas de FFI directe) et D1c restent inchangées. |
| DEC-1221-2 | Option JIT du premier lot | **Relais par jeton** : un thread OS par fil Ravum, un seul avance à la fois, sans nouveau `unsafe`. |
| DEC-1221-3 | Plafond de fils par programme | **256**, avec un refus explicite au-delà. Le rapport mesure la RAM et le CPU. |
| DEC-1221-4 | Ordre des lots | **Les threads d'abord** (lots 1 et 2), puis les `Future` (lot 3). |
| DEC-1221-5 | Priorité | **P0-A d'abord** (p95 < 50 ms à 36k lignes), puis le lot 1 de l'ordonnanceur. |

Ce qui ne change pas : `effects(rt)` refuse toujours `thread` et `async`
(IRS-5). La publication rustc reste la référence d'exécution et de
performance. Une exécution IR ne prouve rien pour les autres graines
(IRS-8). Aucun audit externe avant la fin du projet (DEC-1220-3).