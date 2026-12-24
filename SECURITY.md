# Politique de sécurité — étape de cadrage

**Ravum est un projet expérimental.** Il contient un compilateur Core 1.0 (statut DRAFT), un daemon d'analyse Rust et une extension d'éditeur ; aucune version n'est publiée, aucun SLA ni support de production n'est annoncé, aucun audit externe n'a eu lieu.

Éviter de publier des exploits actifs, secrets, tokens, fichiers utilisateurs ou informations personnelles dans les issues publiques. Signaler de manière responsable un problème de sécurité au mainteneur du dépôt par les mécanismes privés GitHub lorsqu'ils sont disponibles.

Une vulnérabilité de l'outillage expérimental ne doit pas être « corrigée » en désactivant un test, une preuve, un refus d'ABI ou une vérification de contrat.

## Ce qu'il faut savoir avant de s'en servir

- **Ouvrir un projet inconnu n'est pas anodin.** Les commandes `ravum-lang` ne laissent pas les fichiers d'un projet choisir la toolchain ni rediriger leurs écritures, mais `run`, `test` et `watch` exécutent le programme du projet, et `[native]` lie son code natif.
- **Le daemon d'analyse compile ce qu'on lui envoie** avec les droits de son processus. Il n'est pas un bac à sable.

Le détail est dans [`docs/security/THREAT_MODEL.md`](docs/security/THREAT_MODEL.md) §6.

Les frontières `unsafe`, FFI, compilateurs et solveurs tiers sont des bases de confiance explicitement auditables. Les obligations de preuve ne deviennent pas `PROVED` parce qu'un scan ou un test a réussi.
