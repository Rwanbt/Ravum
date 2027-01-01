# ADR-001 — Implémentation initiale du compilateur en Rust

- **Statut** : `ACCEPTED` — ratifié par le responsable le 2026-12-23 ([décision DEC-1223-9](../archive/decision/DECISIONS-2026-12-23.md)).
- **Date de proposition** : 2026-10-23.
- **Décideur** : le responsable du projet.
- **Dépendances** : ADR-000.
- **Impact** : architecture du compilateur, profil cible, sécurité et/ou expérience développeur selon le domaine.

## Contexte et problème

Le compilateur est un composant critique, exposé à du code adversarial, et doit rester maintenable.

## Décision proposée

Implémenter le frontend, service, runtime de développement et outils en Rust sûr, avec `unsafe` exceptionnel, audité et instrumenté.

## Alternatives à comparer / écarter

C++ ; OCaml ; Zig ; code compiler généré majoritairement par IA sans revue.

## Conséquences et compromis

+ Écosystème, sûreté et portabilité. - Compilation du compilateur parfois lente ; borrows complexes.

## Preuves à produire avant acceptation

Parser fuzzé avec corpus hostile, Miri sur noyau, profiling pic RAM/CPU, cross-platform CI.

**Critère d'acceptation** : expérience reproductible, SHA + plateforme + toolchain + résultats + limites documentées, sans fail critique inexpliquée. Mettre à jour l'ADR avec chiffres mesurés avant le passage à `ACCEPTED`.

## Preuves mesurées (avant ratification)

Linux x86_64, `rustc 1.95.0` ; mesures liées au commit cité
([rapport T10](../archive/reports/T10-2026-12-23.md)).

| Preuve exigée | Résultat |
|---|---|
| Parseur sur entrées hostiles | `caba0bf` : 200 000 itérations de syntaxe et 100 000 sémantiques, 0 échec |
| Miri | `caba0bf` : syntax et sema, 0 échec |
| CI multiplateforme | tests sur Linux, macOS et Windows à chaque PR |

Limites acceptées : le pic de mémoire n'est qu'approché ; les sites `unsafe`
n'ont été relus par aucun humain.

Aucun `PROVED` ni audit externe n'est revendiqué.

## Échec, repli et conditions de réouverture

Rust constitue un blocage mesuré de productivité/performance impossible à contourner.

Si la preuve échoue : statut maintenu `PROPOSED` ou `REJECTED`, preuve jointe, alternative expérimentée ; **ne pas dégrader les contrats exigés** pour faire passer l'essai.

## Questions ouvertes

- Quelles hypothèses sont confiées à des outils ou runtimes tiers ?
- Quels cas limites doivent produire `UNSUPPORTED`/`UNKNOWN` plutôt qu'un succès ?
- Quelles mesures sur plateforme de référence pourraient réfuter ce choix ?
- Quels compromis de maintenance et d'ergonomie devront être revus à T1/T2 ?

## Historique

- 2026-10-23 — Proposition initiale à discuter.
- 2026-12-23 — Preuves mesurées ajoutées ; ratifié par le responsable (`ACCEPTED`).
