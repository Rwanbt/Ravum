# Décisions du responsable — 2026-12-23

Réponses données en session aux questions P-1 à P-8 de
[`DECISIONS_REQUIRED.md`](../../DECISIONS_REQUIRED.md). Pour chacune, le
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
