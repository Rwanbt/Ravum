# Décisions du responsable — 2026-12-25

Le responsable a accepté les quatre recommandations issues de la revue interne du
24 décembre. Aucune ne ratifie un ADR, D2, D4, D9 ni T12, et aucune ne change
l'état d'un gate.

| ID | Décision | Suite |
|---|---|---|
| DEC-1225-1 | Le profil `rt` interdit la récursion (directe, mutuelle, méthodes, instances génériques, destruction ; refus si l'appelé est inconnu) et borne la pile à la compilation. La terminaison des boucles reste à la charge de l'hôte | Code et spec (EFF-4.13, EFF-4.14, EFF-6.3, DSP-1.8) |
| DEC-1225-2 | Les programmes réseau compilés ont une taille maximale de ligne (et de `read_exact`), rendue en `Err`, identique sur les trois moteurs : 16 Mio. Les délais configurables sont reportés à une version ultérieure, non implémentés | Code et spec (STD-17.9) |
| DEC-1225-3 | Le retour en arrière de l'état pendant une migration à chaud est accepté et documenté ; aucun changement de comportement | Spec (HR-1.9) |
| DEC-1225-4 | Autorisation de mettre à jour les seules lignes factuelles périmées d'`AGENTS.md` (statuts des ADR, audit externe, liste des gates) ; aucune obligation changée | Documentation |

## DEC-1225-10 — carburant JIT par taille, avertissements `watch`, ASan

Acceptée par le responsable le 2026-12-25. Elle ne ratifie aucun ADR ni ne
change l'état d'un gate.

| ID | Décision | Suite |
|---|---|---|
| DEC-1225-10 | (a) Le carburant temps réel du JIT est facturé au coût statique des instructions IR, à l'entrée de fonction et à chaque arête retour ; budget `RT_FUEL` recalibré. (b) `watch --backend jit` sur une entrée DSP affiche en avertissements ce que `check --dsp-block` refuserait, sans refuser la version. (c) AddressSanitizer sur les tests JIT/IR, dans un job CI non bloquant pour chaque PR. (d) Chaque bloc `unsafe` de `ravum-lang-jit` porte un commentaire `// SAFETY:`, et `clippy::undocumented_unsafe_blocks` y est refusé | Code, CI et spec (HR-1.9, note) |
