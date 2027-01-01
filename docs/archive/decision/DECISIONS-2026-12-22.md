# Décisions du responsable — 2026-12-22

Source : réponse du responsable (« Oui continue ») dans la session de l'agent,
le 2026-12-22, aux deux questions posées après la fusion de #327. L'agent
consigne ; il ne décide pas.

| Id | Question | Décision du responsable |
|---|---|---|
| DEC-1222-1 | Étendre à Windows la détection des machines virtuelles du test de budget temps réel (`rt_budget.rs`, V2-G10) | **Oui.** Dans une machine virtuelle Windows, le verdict temporel devient `INCONCLUSIVE`, comme sous Linux et macOS ; le carburant et la médiane restent bloquants. Une machine physique garde toutes les assertions, y compris avec Hyper-V actif (partition racine). |
| DEC-1222-2 | Fusionner #313, #315, #317, #321, #322 et #328 dans `dev` | **Oui**, une par une, chacune sur CI verte. |

Origine de DEC-1222-1 : CI de #325, un bloc sur 20 000 à 5,1 ms de temps CPU
(médiane 11 µs), à carburant identique et loin d'un remplacement de code, sur un
serveur Windows que le test ne reconnaissait pas comme virtuel. Aucun seuil n'est
modifié et un verdict `INCONCLUSIVE` n'est jamais un `PASS`.