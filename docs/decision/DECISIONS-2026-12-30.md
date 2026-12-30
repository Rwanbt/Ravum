# Décisions du responsable — 2026-12-30

Elles ne ratifient aucun ADR ni ne changent l'état d'un gate.

| ID | Décision | Suite |
|---|---|---|
| DEC-1230-1 | Exception à STD-18.6, **uniquement pour un test en échec** (`ravum-lang test`) : un `JoinHandle` détruit par le déroulement du test n'attend pas son thread, qui peut continuer jusqu'à la fin du processus de test. Ailleurs, `watch --reload` compris, le comportement ne change pas | Code, tests, spec (STD-18.6), CHANGELOG |
| DEC-1230-2 | Pour la 0.1, l'arrêt propre passe par un **fichier d'arrêt** que le service surveille (`fs::exists` et `time::sleep_ms`). Aucun `unsafe` ni dépendance ajoutés ; les signaux (`SIGTERM`, `SIGINT`, Ctrl-C) sont reportés après la 0.1 et continuent de tuer le processus | `examples/stop-file`, test, STD-23.7 |
| DEC-1230-3 | `Vec::sort` accepte aussi le texte (`String`, `&str`), dans l'ordre des octets UTF-8 (celui des points de code), sans locale, stable. Les opérateurs `< <= > >=` restent refusés sur le texte (TYP-7.4 inchangé) | Code, tests, STD-10.14, CHANGELOG |
