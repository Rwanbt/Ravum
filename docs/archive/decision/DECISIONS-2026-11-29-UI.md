# Décisions du responsable — 2026-11-29 (`std::ui`)

Décisions données en conversation le 2026-11-29, enregistrées sans
interprétation ajoutée. Elles complètent [`RFC-STD-UI`](../../rfc/RFC-STD-UI.md)
sans en ratifier l'ensemble : la RFC reste **PROPOSED**.

- **UI-D22 — Syntaxe d'émission** : utiliser `ui::emit`, et non un nouveau
  mot-clé `fnemit`. Les intrinsèques restent des appels de fonctions builtins
  du module `std::ui`.
- **UI-D23 — Identité des nœuds** : `NodeId` est un **handle générationnel
  opaque**. Une clé périmée est refusée par le runtime, jamais réutilisée
  silencieusement.
- **UI-D24 — Effets de `view`** : `view` conserve l'effet `alloc` pour
  construire l'arbre, sans `io`, horloge, aléa ni réseau. Le profil `pure`
  existant n'est pas affaibli.
- **UI-D25 — IR et JIT** : l'ajout des intrinsèques `ui::emit` à l'IR et au
  JIT est autorisé après validation des trois points précédents, avec tests
  différentiels et refus sous INV-05.
