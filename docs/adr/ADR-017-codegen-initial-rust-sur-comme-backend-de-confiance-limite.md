# ADR-017 — Codegen initial : Rust sûr comme backend de confiance limité

- **Statut** : `ACCEPTED` — ratifié par le responsable le 2026-12-23 ([décision DEC-1223-9](../archive/decision/DECISIONS-2026-12-23.md)).
- **Date de proposition** : 2026-10-23.
- **Décideur** : le responsable du projet.
- **Dépendances** : ADR-010, ADR-012.
- **Impact** : architecture du compilateur, profil cible, sécurité et/ou expérience développeur selon le domaine.

## Contexte et problème

La création immédiate d’un backend machine et d’un borrow checker complet multiplie les risques de sémantique.

## Décision proposée

Produire du Rust sûr dans la première chaîne exécutable ; `rustc` est un validateur secondaire ; effectuer vérifications sémantiques propres ; backend direct différé.

## Alternatives à comparer / écarter

Direct LLVM dès le premier jour ; seulement transpilateur sans IR ; compiler via C non typé.

## Conséquences et compromis

+ Livraison expérimentale rapide, outillage mature. - Overhead de transpilation et double-compilation possible.

## Preuves à produire avant acceptation

Différentiels oracle entre évaluateur de référence, Rust généré et règles du langage ; mesurer builds froid/chaud.

**Critère d'acceptation** : expérience reproductible, SHA + plateforme + toolchain + résultats + limites documentées, sans fail critique inexpliquée. Mettre à jour l'ADR avec chiffres mesurés avant le passage à `ACCEPTED`.

## Preuves mesurées (avant ratification)

Linux x86_64, `rustc 1.95.0`, commit `dd90cfd`
([rapport T10](../archive/reports/T10-2026-12-23.md)).

| Preuve exigée | Résultat |
|---|---|
| Différentiel sur le Rust généré | 30 000 programmes aléatoires, 0 divergence |
| Trois moteurs sur le corpus | 195/195, 4 refus explicites |
| Temps de construction | comparaison avec le JIT dans [T14-T15](../archive/reports/T14-T15-IR-AND-JIT.md) |

Limites acceptées : les appels C produisent du Rust `unsafe` ; la traduction est
testée, pas prouvée.

Aucun `PROVED` ni audit externe n'est revendiqué.

## Échec, repli et conditions de réouverture

Le pont Rust impose un coût structurel contraire aux SLA malgré cache, ou bloque des caractéristiques nécessaires.

Si la preuve échoue : statut maintenu `PROPOSED` ou `REJECTED`, preuve jointe, alternative expérimentée ; **ne pas dégrader les contrats exigés** pour faire passer l'essai.

## Questions ouvertes

- Quelles hypothèses sont confiées à des outils ou runtimes tiers ?
- Quels cas limites doivent produire `UNSUPPORTED`/`UNKNOWN` plutôt qu'un succès ?
- Quelles mesures sur plateforme de référence pourraient réfuter ce choix ?
- Quels compromis de maintenance et d'ergonomie devront être revus à T1/T2 ?

## Historique

- 2026-10-23 — Proposition initiale à discuter.
- 2026-12-23 — Preuves mesurées ajoutées ; ratifié par le responsable (`ACCEPTED`).
