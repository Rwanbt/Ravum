# Décisions du responsable — 2026-12-30

Elles ne ratifient aucun ADR ni ne changent l'état d'un gate.

| ID | Décision | Suite |
|---|---|---|
| DEC-1230-1 | Exception à STD-18.6, **uniquement pour un test en échec** (`ravum-lang test`) : un `JoinHandle` détruit par le déroulement du test n'attend pas son thread, qui peut continuer jusqu'à la fin du processus de test. Ailleurs, `watch --reload` compris, le comportement ne change pas | Code, tests, spec (STD-18.6), CHANGELOG |
