# Décisions du responsable — 2026-12-06

Source : réponse du responsable dans la session de l'agent, le 2026-12-06, au
[tableau des décisions](../reports/T14-T15-DECISION-BOARD-2026-12-01.md) et à
l'exposé détaillé qui l'accompagnait. L'agent consigne ; il ne décide pas.

| Id | Question | Décision du responsable |
|---|---|---|
| D1a | UI-D30 : la table d'opérations hôte est-elle le **seul** mécanisme d'accès au système depuis l'IR/JIT (aucune FFI directe) ? | **Oui** |
| D1b | UI-D30 : `thread::spawn` | **Option 1** : aucun thread dans l'IR ; si une application le justifie, une opération hôte de haut niveau (ex. somme parallèle) dont l'hôte gère le parallélisme |
| D1c | UI-D30 : portée de la table | **Par application** : une seule table, versionnée avec l'hôte |
| D2 | `assert_eq` dans l'IR | **A** : deux instructions de formatage dédiées aux messages d'assertion, formatage partagé avec le runtime |
| D3 | ADR-010 | **Ratifié** — passe à `ACCEPTED` (voir l'ADR, section « Preuves mesurées ») |
| D4 | Seuil UI-D9 250 µs | **Machine au repos** : seuil inchangé (250 µs p95), mesure de référence sur machine non chargée ; la mesure sous charge est publiée à titre informatif, jamais comme `PASS`/`FAIL` |
| D5 | EFF-2.7 / MACH-5.4 (libm) | **Admises dans l'IR sans garantie bit à bit** : `sin`, `cos`, `tan`, `exp`, `ln`, `log10`, `pow`/`powf` deviennent abaissables ; MACH-5.4 sera amendée pour dire « admises, non vérifiées bit à bit » ; l'oracle les compare avec une tolérance déclarée, toutes les autres opérations restent comparées à l'identique |

## Hors de ces décisions (non tranché, rien n'est changé)

- Constats de spec : exemple NÉGATIF de `stdlib.md` §6 (`math::sin`) et
  `for k in &m` (STD-20.4) — pas de réponse explicite ; statu quo, aucun
  changement de vérificateur.
- Types opaques (`Future`, `Sender`, `TcpListener`) : périmètre Core 1.0 non
  tranché ; ils restent refusés par l'IR.
- `extern` : reste hors de l'IR (conséquence de D1a).
- Tranches `[T]` : lot dédié, non planifié.

## Effets sur les gates

- **Aucun gate ne passe `PASS`** du fait de ces décisions. T14 et T15 restent
  `PARTIAL` : la ratification d'ADR-010 lève une condition **nécessaire** de
  T14, pas suffisante (35 refus subsistent, dont 26 à lever par D1).
- D5 n'est pas encore implémentée : l'amendement de MACH-5.4 et l'abaissement
  sont livrés ensemble dans un lot dédié, avec l'oracle à tolérance déclarée.

## Ordre d'exécution annoncé

1. D1 (UI-D30) en lots séparés, chacun avec oracle trois moteurs : table +
   validation typée ; refus sous `effects(rt)` ; instruction IR + version ;
   voie `rustc` ; `ledger` sur le JIT (hors `dev`).
2. D2 (`assert_eq`, option A).
3. D5 (libm + amendement MACH-5.4).
4. D4 : mise à jour du protocole de mesure UI-D9.
