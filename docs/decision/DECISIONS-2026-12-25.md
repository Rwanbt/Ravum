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

## Ajout du même jour — isolation du compilateur du daemon

| ID | Décision | Suite |
|---|---|---|
| DEC-1225-9 | Isoler le compilateur de `ravum-daemon` : environnement réduit à une liste d'autorisation pour tout `rustc` lancé ; sous Linux, accès fichiers restreint par Landlock. Sans Landlock, le daemon démarre et le signale ; un mode strict refuse. macOS et Windows ne sont pas isolés au niveau fichiers | Code et documentation ([`THREAT_MODEL.md`](../security/THREAT_MODEL.md) §6.1) |

## DEC-1225-13 — exception de doublon `syn@2.0.119`

Le responsable autorise, dans `deny.toml`, le doublon de la version exacte
`syn@2.0.119`, amenée par `enumflags2_derive` (dépendance de `landlock`,
isolation du daemon, DEC-1225-9). Composant de compilation seulement ; toute
autre version dupliquée reste refusée.
