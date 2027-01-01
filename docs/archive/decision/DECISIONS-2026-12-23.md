# Décisions du responsable — 2026-12-23

Réponses données en session aux questions P-1 à P-8 de
[`docs/archive/DECISIONS_REQUIRED.md`](../DECISIONS_REQUIRED.md). Pour chacune, le
responsable a retenu l'option recommandée. Aucune ne ratifie un ADR, D2, D4,
D9 ni T12.

| ID | Décision | Suite |
|---|---|---|
| DEC-1223-1 (P-1) | Corriger le blocage de `run --profile det --record` : les appels réseau deviennent des points de commutation et le journal enregistre l'ordre. Nouveau format de journal, DET-4/13/15 amendées | Code |
| DEC-1223-2 (P-2) | Une `loop` sans `break` a le type `!` | Code et spec |
| DEC-1223-3 (P-3) | `&'static str` n'est pas écrivable par l'utilisateur : la spec s'aligne sur le checker | Spec |
| DEC-1223-4 (P-4) | `check` refuse le transfert d'une `Future` entre fils ; exception ajoutée à STD-18.1 | Code et spec |
| DEC-1223-5 (P-5) | `check` refuse un type récursif à expansion infinie (`E-TYP-RECURSIVE`) | Code et spec |
| DEC-1223-6 (P-6) | Mettre à jour les passages périmés de la spec (async, fils dans l'IR, `println!`, hot reload) | Spec |
| DEC-1223-7 (P-7) | Pour 1.0, remplacement à chaud entre deux exécutions seulement ; IRS-6 complet reporté en 1.1 | Documentation |
| DEC-1223-8 (P-8) | Pour 1.0, la FFI reste au lot 1 : déclarations acceptées, appels refusés par l'IR et le JIT ; la RFC reste `PROPOSED` au-delà | Documentation |

## Après lecture des fiches ADR

| ID | Décision |
|---|---|
| DEC-1223-9 | ADR-001 : **Ratifié**, passe à `ACCEPTED` |
| DEC-1223-9 | ADR-003 : **Ratifié**, passe à `ACCEPTED` |
| DEC-1223-9 | ADR-017 : **Ratifié**, passe à `ACCEPTED` |
| DEC-1223-10 | L'audit externe est **souhaitable**, pas obligatoire : ni lui ni une relecture indépendante ne conditionnent l'avancement |

DEC-1223-10 précise DEC-1220-3 et la partie « audits » de V2-G3, et remplace
l'exigence de revue indépendante du registre des ADR. Motif donné par le
responsable : ne pas dépendre d'autres personnes pour avancer. L'audit n'est pas
écarté et reste souhaité. Aucun audit n'a été réalisé : les preuves restent
`TESTED`, le code `unsafe` n'a été relu par aucun humain et ces limites doivent
rester publiées. Cette décision ne change à elle seule le statut d'aucun gate en
`PASS`.

## Après la requalification de T15

| ID | Décision | Suite |
|---|---|---|
| DEC-1223-11 | T15 passe à `PASS (V3)` sur preuves `TESTED`, sans audit externe ([rapport](../reports/T15-QUALIFICATION-2026-12-23.md)) | Matrice mise à jour |
| DEC-1223-12 | Corriger les cas non couverts signalés par ce rapport | Code et tests |
| DEC-1223-13 | L'optimisation de la latence d'édition (ambition de 50 ms à 36 000 lignes) est reportée en 1.1 | Cibles S8 inchangées |
| DEC-1223-14 | La limite de 40 minutes des contrôles Windows n'est pas relevée | Tests répartis (PR #357) |
| DEC-1224-1 (24 décembre) | T14 passe à `PASS (V3)` sur preuves `TESTED`, sans audit externe : IR versionnée (1.29), sérialisable, consommée par l'interpréteur et le JIT | Matrice mise à jour |
| DEC-1224-2 (24 décembre) | La mémoire du JIT, libérée seulement en fin d'exécution, est à corriger avant la 1.0 | Code |
