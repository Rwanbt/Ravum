# Politique de sécurité — étape de cadrage

**Ravum est un projet expérimental.** Il contient un compilateur Core 1.0 (statut DRAFT), un daemon d'analyse Rust et une extension d'éditeur ; aucune version n'est publiée, aucun SLA ni support de production n'est annoncé, aucun audit externe n'a eu lieu.

Éviter de publier des exploits actifs, secrets, tokens, fichiers utilisateurs ou informations personnelles dans les issues publiques. Signaler de manière responsable un problème de sécurité au mainteneur du dépôt par les mécanismes privés GitHub lorsqu'ils sont disponibles.

Une vulnérabilité de l'outillage expérimental ne doit pas être « corrigée » en désactivant un test, une preuve, un refus d'ABI ou une vérification de contrat.

## Ce qu'il faut savoir avant de s'en servir

- **Ouvrir un projet inconnu n'est pas anodin.** Les commandes `ravum-lang` ne laissent pas les fichiers d'un projet choisir la toolchain ni rediriger leurs écritures, mais `run`, `test` et `watch` exécutent le programme du projet, et `[native]` lie son code natif.
- **Le daemon d'analyse compile ce qu'on lui envoie.** `rustc` ne reçoit qu'une liste de variables d'environnement, et sous Linux avec Landlock il ne peut ouvrir que sa toolchain, les bibliothèques système et l'unité analysée. macOS, Windows et un noyau sans Landlock **n'isolent pas les fichiers** : lire le champ `sandbox` de la ligne de démarrage, ou imposer `--require-sandbox`. Ce n'est pas un bac à sable complet (réseau et ressources non restreints).

Le détail est dans [`docs/security/THREAT_MODEL.md`](docs/security/THREAT_MODEL.md) §6.

Les frontières `unsafe`, FFI, compilateurs et solveurs tiers sont des bases de confiance explicitement auditables. Les obligations de preuve ne deviennent pas `PROVED` parce qu'un scan ou un test a réussi.
