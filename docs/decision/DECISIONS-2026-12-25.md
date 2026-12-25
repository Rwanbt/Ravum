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

Le même jour, le responsable a demandé de corriger les deux manques laissés par
DEC-1225-1 et DEC-1225-2.

| ID | Décision | Suite |
|---|---|---|
| DEC-1225-5 | `init` et `migrate` d'un bloc DSP sont soumis à l'interdiction de récursion et à la borne de pile de `rt`, et à elles seules | Code et spec (EFF-4.15, DSP-1.8) |
| DEC-1225-6 | Les lectures d'entrée standard et de fichier entier sont bornées et rendent `Err`, à l'identique sur les trois moteurs : 16 Mio par ligne, 256 Mio par fichier | Code et spec (STD-2.10, STD-3.7, HR-2.4) |
