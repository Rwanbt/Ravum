# Les 42 ADR, expliquées une par une — 2026-12-23

> **Ce document n'accepte rien.** Il ne change aucun ADR et aucun statut. Les
> « avis » sont ceux d'un agent ; seule votre décision, écrite dans
> `docs/archive/decision/`, peut ratifier.

Un **ADR** est une fiche de décision d'architecture : un choix important, écrit
pour être accepté ou refusé. `PROPOSED` = proposé, pas décidé. `ACCEPTED` =
ratifié par vous.

**Base de lecture** : texte intégral des 42 ADR, décisions de `docs/archive/decision/`,
[registre des gates](../../roadmap/CORE-1.0-GATE-MATRIX.md) (les **gates** T0–T19
sont les points de contrôle du projet), code, spec et tests présents à
`40d261e`. Les tests n'ont pas été relancés pour ce document : les résultats
cités viennent des rapports, chacun lié à son propre commit et à sa machine.
`TESTED` (essayé sur des cas) n'est pas `PROVED` (démontré pour tous les cas).
Aucun audit externe n'a eu lieu. « Rien » veut dire : je n'ai rien trouvé.

L'ancienne
[proposition D2 du 18 novembre](D2-RATIFICATION-PROPOSAL-2026-11-18.md) est
périmée ; ses verdicts ne sont pas repris.

> **Depuis la rédaction** : ADR-001, 003 et 017 sont acceptés (DEC-1223-9) et la
> revue indépendante devient souhaitable et non bloquante (DEC-1223-10). Les fiches ci-dessous
> gardent l'état d'avant ces décisions.

## Les quatre avis

| Avis | Sens | Nombre |
|---|---|---:|
| **accepter** | le choix est fait et appliqué ; il reste à le formaliser | 3 |
| **garder proposé** | bonne direction, mais il manque des preuves ou des morceaux | 23 |
| **reporter** | pas utile ou pas commencé ; à revoir plus tard | 7 |
| **à réécrire** | le texte est dépassé ou contredit par le code ou une décision plus récente | 8 |
| *déjà accepté* | ADR-010, ratifié le 2026-12-06 | 1 |

## À savoir avant de signer

1. **Règle de ratification** ([registre des ADR](../../adr/README.md)) : passer à
   `ACCEPTED` demande une revue explicite, le commit exact et l'impact écrit ;
   « une décision de langage ou sécurité exige une revue indépendante ».
2. **Forme** : chaque ADR exige des résultats mesurés ajoutés dans sa fiche
   avant acceptation (comme ADR-010). Le script `tools/validate_repo_docs.py`
   refuse un `ACCEPTED` sans décision écrite portant la mention « Ratifié ».
3. **« Reporter » a un prix** : votre définition de « prêt pour la production »
   ([V1](DECISIONS-2026-11-19-V1.md)) exige que tous les points d'architecture
   **prévus** soient faits et validés. Reporter un ADR, c'est donc dire qu'il
   n'est pas « prévu » pour la 1.0. Écrivez-le.

## Tableau de synthèse

| Lot | ADR | Sujet en clair | Avis |
|---|---|---|---|
| 1 | 001 | Écrire le compilateur en Rust | accepter |
| 1 | 003 | Erreurs visibles, pas d'exceptions cachées | accepter |
| 1 | 010 | Représentations internes du code | *déjà accepté* |
| 1 | 017 | Publier en produisant du Rust | accepter |
| 2 | 013 | Mémoriser les preuves | reporter |
| 2 | 015 | Solveurs de preuve externes | reporter |
| 2 | 035 | Certificats de preuve | reporter |
| 2 | 039 | Vérifier que l'optimisation ne change rien | reporter |
| 3 | 023 | Runtime minimal et embarqué | reporter |
| 3 | 026 | Bases de données vérifiées | reporter |
| 3 | 036 | Cartes graphiques (GPU) | reporter |
| 3 | 000 | Un langage « universel » | garder proposé |
| 3 | 038 | Ordre des plateformes | garder proposé |
| 4 | 041 | Gouvernance du projet | garder proposé |
| 4 | 030 | Retrouver d'où vient un binaire | garder proposé |
| 4 | 033 | Pas d'envoi de données | garder proposé |
| 4 | 031 | Étapes de contrôle automatiques | à réécrire |
| 4 | 032 | Objectifs de vitesse | à réécrire |
| 5 | 002 | Sûreté mémoire sans ramasse-miettes | garder proposé |
| 5 | 007 | Règles de calcul | garder proposé |
| 5 | 004 | Contrats écrits dans le code | garder proposé |
| 5 | 009 | Code non vérifié et appels au C | garder proposé |
| 5 | 011 | Lire du code incomplet | garder proposé |
| 5 | 014 | Vocabulaire honnête des résultats | garder proposé |
| 6 | 012 | Ne recalculer que ce qui a changé | garder proposé |
| 6 | 019 | Service en arrière-plan | garder proposé |
| 6 | 020 | Compiler pendant la frappe | garder proposé |
| 6 | 027 | Réponses lisibles par les machines | garder proposé |
| 6 | 040 | Diagnostics structurés et discrets | garder proposé |
| 6 | 034 | Confort dans l'éditeur | garder proposé |
| 6 | 028 | Une IA ne baisse pas les exigences | garder proposé |
| 7 | 021 | Remplacer du code sans redémarrer | garder proposé |
| 7 | 022 | Conserver l'état lors d'un remplacement | garder proposé |
| 7 | 024 | Audio : changer le code sans coupure | garder proposé |
| 7 | 016 | Rejouer les bogues à l'identique | garder proposé |
| 7 | 029 | Sécurité de la construction | garder proposé |
| 8 | 005 | Déclarer ce qu'une fonction a le droit de faire | à réécrire |
| 8 | 006 | Niveaux de temps réel | à réécrire |
| 8 | 008 | Tâches en parallèle | à réécrire |
| 8 | 018 | Moteurs de code machine | à réécrire |
| 8 | 025 | Interface web | à réécrire |
| 8 | 037 | Paquets et extensions | à réécrire |

---

## Lot 1 — Les choix déjà faits (le plus simple)

Ces choix sont déjà dans le code. La question est seulement : les rendre officiels ?

### [ADR-001 — Compilateur en Rust](../../adr/ADR-001-implementation-initiale-du-compilateur-en-rust.md)
- **Le problème** : le compilateur est critique et lit du code qui peut être malveillant. Dans quel langage l'écrire ?
- **Ce que l'ADR propose** : Rust sûr, avec `unsafe` (code que Rust ne vérifie pas) rare et audité.
- **Ce qui existe aujourd'hui** : tous les composants sont en Rust (`crates/`) ; essais aléatoires et Miri (détecteur d'erreurs mémoire) dans le [rapport T10](../reports/T10-2026-12-23.md) ; sites `unsafe` listés dans l'[inventaire](../../ffi/UNSAFE-INVENTORY.md) et contrôlés par `tools/unsafe_audit.py`.
- **Si tu acceptes** : presque aucun coût ; changer de langage voudrait dire tout réécrire.
- **Avis** : **accepter** — choix appliqué partout et mesuré.
- **Manque** : ajouter les mesures dans l'ADR (mémoire de pointe seulement approchée) ; les sites `unsafe` du moteur de développement ne sont pas audités par un humain.

### [ADR-003 — Erreurs et arrêts](../../adr/ADR-003-erreurs-panic-et-defaillance-a-lexecution.md)
- **Le problème** : il faut distinguer un échec normal (fichier absent) d'un arrêt brutal du programme.
- **Ce que l'ADR propose** : les erreurs sont des valeurs (`Result`, `Option`), pas d'exceptions cachées, et pas de `panic` (arrêt brutal) en mode temps réel.
- **Ce qui existe aujourd'hui** : `Result` et `?` dans [`types.md`](../../../spec/language/types.md) et [`expressions.md`](../../../spec/language/expressions.md) ; le profil `rt` refuse `panic` ([`effects.md`](../../../spec/language/effects.md), [RFC-RT-TRAPS](../../rfc/RFC-RT-TRAPS.md), approuvée) ; tests `crates/ravum-lang-cli/tests/traps_release.rs`.
- **Si tu acceptes** : ne jamais ajouter d'exceptions ; signatures parfois plus longues.
- **Avis** : **accepter** — appliqué et couvert par des tests.
- **Manque** : c'est une décision de langage, donc la règle demande une revue indépendante (aucune faite) ; le profil « strict » cité par l'ADR n'existe pas (`rt` et `pure` existent, et `pure` peut encore s'arrêter sur une erreur de calcul).

### [ADR-010 — Représentations internes](../../adr/ADR-010-frontend-et-ir-semantique-multi-niveaux.md)
- **Le problème** : une seule forme interne ne convient pas à la fois à l'éditeur, aux vérifications et à la production de code.
- **Ce que l'ADR propose** : plusieurs **IR** (formes intermédiaires du programme) successives.
- **Ce qui existe aujourd'hui** : `crates/ravum-lang-ir`, `crates/ravum-lang-sema` ; preuves mesurées dans l'ADR.
- **Si tu acceptes** : déjà fait ([décision D3 du 6 décembre](DECISIONS-2026-12-06.md)).
- **Avis** : **déjà accepté** — aucune action.
- **Manque** : écarts écrits dans l'ADR (pas de MIR séparé, lien entre les deux voies testé et non prouvé). Il a été ratifié sans revue indépendante mentionnée.

### [ADR-017 — Publier en produisant du Rust](../../adr/ADR-017-codegen-initial-rust-sur-comme-backend-de-confiance-limite.md)
- **Le problème** : fabriquer soi-même du code machine est long et risqué.
- **Ce que l'ADR propose** : traduire Ravum en Rust sûr, puis laisser `rustc` (le compilateur Rust) produire le binaire.
- **Ce qui existe aujourd'hui** : `crates/ravum-lang-codegen` ; 30 000 programmes aléatoires acceptés, tous compilables et au même comportement avec ou sans optimisation ([rapport T10](../reports/T10-2026-12-23.md), `crates/ravum-lang-codegen/tests/differential_oracle.rs`) ; comparaison avec une machine de référence sur un corpus plus petit (`crates/ravum-lang-cli/tests/core_machine_differential.rs`) ; gate T1 : cette voie retenue comme référence ([V2-G7](DECISIONS-2026-11-23-V2.md)).
- **Si tu acceptes** : la version publiée dépend de `rustc` ; vous officialisez V2-G7.
- **Avis** : **accepter** — vous avez déjà tranché sur le fond.
- **Manque** : ajouter les mesures dans l'ADR ; le Rust produit n'est pas entièrement « sûr » (les appels au C utilisent `unsafe`) ; aucune preuve que la traduction conserve le sens.

---

## Lot 2 — Preuves formelles : pas commencé

Vous avez décidé des contrats vérifiés à l'exécution, sans preuve mathématique en V1 ([V1-C1](DECISIONS-2026-11-19-V1.md)). Ces quatre ADR peuvent attendre.

### [ADR-013 — Cache de preuves](../../adr/ADR-013-cache-de-preuves-et-identite-de-contexte.md)
- **Le problème** : une preuve réutilisée après un changement serait fausse.
- **Ce que l'ADR propose** : identifier chaque preuve par une empreinte de tout ce dont elle dépend.
- **Ce qui existe aujourd'hui** : pour la plateforme Rust seulement (l'autre ligne du projet, pas le langage) : `crates/ravum-proof/src/obligation.rs`. Pour le langage : rien.
- **Si tu acceptes** : obligation de maintenir et d'attaquer ce cache.
- **Avis** : **reporter** — le langage n'a pas de preuves à mettre en cache.
- **Manque** : des preuves ; un essai changeant chaque élément du contexte, pour le langage.

### [ADR-015 — Solveurs de preuve](../../adr/ADR-015-solveurs-et-moteurs-de-verification.md)
- **Le problème** : aucun outil de preuve ne sait tout faire.
- **Ce que l'ADR propose** : une interface commune vers plusieurs **solveurs** (programmes qui cherchent une preuve : Z3, Kani…).
- **Ce qui existe aujourd'hui** : un vérificateur qui énumère un petit nombre de cas et un adaptateur Kani qui répond « non pris en charge » (`crates/ravum-proof/src/verifier.rs`), côté plateforme Rust. Aucun solveur branché.
- **Si tu acceptes** : intégrer et maintenir au moins deux outils lourds.
- **Avis** : **reporter** — contraire au périmètre V1 sans preuve statique.
- **Manque** : tout.

### [ADR-035 — Certificats de preuve](../../adr/ADR-035-certificats-de-preuve-et-trusted-computing-base.md)
- **Le problème** : « c'est prouvé » veut dire « si l'on fait confiance à l'outil ».
- **Ce que l'ADR propose** : publier la **base de confiance** (ce qu'on croit sans vérifier) et, plus tard, des certificats vérifiables par un petit programme.
- **Ce qui existe aujourd'hui** : la base de confiance est décrite dans le [modèle de menace](../../security/THREAT_MODEL.md) §2. Certificats : rien.
- **Si tu acceptes** : travail de recherche.
- **Avis** : **reporter** — sans preuves, pas de certificats.
- **Manque** : certificats, contrôleur indépendant, essais de falsification.

### [ADR-039 — Contrôler les optimisations](../../adr/ADR-039-validation-de-loptimisation-et-compatibilite-de-versions.md)
- **Le problème** : accélérer un programme peut changer son résultat.
- **Ce que l'ADR propose** : comparer les résultats et valider chaque traduction sur les parties critiques, et refuser en cas de doute.
- **Ce qui existe aujourd'hui** : comparaison des trois moteurs (`crates/ravum-lang-cli/tests/three_engine_parity.rs`). Validation de traduction : rien ([modèle de menace](../../security/THREAT_MODEL.md), trou H8). Ravum n'a pas d'optimiseur à lui.
- **Si tu acceptes** : un chantier de recherche.
- **Avis** : **reporter** — les comparaisons actuelles suffisent comme filet, sans être une preuve.
- **Manque** : validation de traduction, refus en cas de doute ; la « compatibilité de versions » du titre n'est pas traitée par le texte.

---

## Lot 3 — L'ambition universelle

Embarqué, web, bases de données, GPU : la spec en déclare une partie « non pris en charge » ([`unsupported.md`](../../../spec/language/unsupported.md)).

### [ADR-023 — Runtime minimal](../../adr/ADR-023-runtime-minimal-et-profils-sans-runtime.md)
- **Le problème** : un microcontrôleur ne peut pas embarquer ce qu'embarque un serveur.
- **Ce que l'ADR propose** : un **runtime** (code d'appui livré avec le programme) en couches, jusqu'à `no_std` (sans bibliothèque système).
- **Ce qui existe aujourd'hui** : rien pour le langage ; l'embarqué est déclaré non pris en charge. Un essai `no_std` existe côté plateforme Rust (`crates/ravum-dsp-harness/tests/dsp_stress.rs`).
- **Si tu acceptes** : une matrice de cibles bien plus large à tester.
- **Avis** : **reporter** — non commencé et absent du périmètre élargi du 18 novembre.
- **Manque** : tout.

### [ADR-026 — Bases de données](../../adr/ADR-026-schemas-et-migrations-de-bases-de-donnees.md)
- **Le problème** : une requête juste sur votre base de travail peut casser en production.
- **Ce que l'ADR propose** : SQL vérifié à la compilation, schémas versionnés, migrations compatibles.
- **Ce qui existe aujourd'hui** : un paquet SQLite (`packages/sqlite`) et un service `packages/http-notes`, sans vérification du SQL. Des migrations sont testées dans l'application témoin Rust (`apps/ravum-todo`). PostgreSQL : rien.
- **Si tu acceptes** : écrire un analyseur SQL par base.
- **Avis** : **reporter** — SQLite est décidé, pas cette vérification.
- **Manque** : contrôle statique, PostgreSQL, essais de migration pour le langage.

### [ADR-036 — GPU](../../adr/ADR-036-interop-gpu-et-accelerateurs-specialises.md)
- **Le problème** : une carte graphique ne suit pas les mêmes règles mémoire que le processeur.
- **Ce que l'ADR propose** : des extensions optionnelles, sans GPU obligatoire.
- **Ce qui existe aujourd'hui** : rien ; GPU déclaré non pris en charge.
- **Si tu acceptes** : un nouveau domaine entier.
- **Avis** : **reporter** — aucun besoin exprimé dans les décisions récentes.
- **Manque** : tout.

### [ADR-000 — Périmètre universel](../../adr/ADR-000-perimetre-universel-et-garanties-conditionnelles.md)
- **Le problème** : un langage ne peut pas tout garantir partout sans conditions.
- **Ce que l'ADR propose** : un cœur commun, des profils par cible, et des garanties toujours liées à un périmètre.
- **Ce qui existe aujourd'hui** : profils `core`, `pure`, `rt`, `det` ([`effects.md`](../../../spec/language/effects.md)) ; serveurs (`packages/http-notes`), audio (`examples/dsp-gain-iir`). Audio `no_std` : rien.
- **Si tu acceptes** : vous vous engagez sur l'universalité comme but, avec des promesses limitées.
- **Avis** : **garder proposé** — le principe est suivi, sa preuve exigée (audio `no_std` + serveur web) n'existe pas.
- **Manque** : le programme `no_std`, la matrice de cibles par profil.

### [ADR-038 — Ordre des plateformes](../../adr/ADR-038-ordre-des-plateformes-et-cout-de-portabilite.md)
- **Le problème** : viser toutes les machines à la fois multiplie les tests.
- **Ce que l'ADR propose** : Linux et Windows x86-64 et WASM (format exécutable portable) d'abord, puis macOS/ARM, mobile, embarqué.
- **Ce qui existe aujourd'hui** : CI (tests automatiques en ligne) Linux, Windows, macOS ; `wasm32-wasip1` (WASM hors navigateur) ; [matrice des plateformes](../../qualification/PLATFORMS-MATRIX.md). WASM dans le navigateur, mobile : non pris en charge.
- **Si tu acceptes** : l'ordre devient officiel.
- **Avis** : **garder proposé** — à préciser : « WASM » veut dire WASI seulement.
- **Manque** : essai sur machines réelles hors CI pour toutes les cibles, paquet publié reproductible.

---

## Lot 4 — Le projet lui-même

Gouvernance, traçabilité, vie privée, contrôles et vitesse : peu de langage, surtout de l'organisation.

### [ADR-041 — Gouvernance](../../adr/ADR-041-gouvernance-open-source-et-gestion-des-changements.md)
- **Le problème** : des humains et des IA modifient un outil auquel on doit se fier.
- **Ce que l'ADR propose** : ADR/RFC (demande d'avis avant un gros changement), petites PR revues, branche protégée, licences contrôlées.
- **Ce qui existe aujourd'hui** : `.github/CODEOWNERS`, `deny.toml`, `LICENSE-MIT`, `LICENSE-APACHE`, `docs/rfc/` ; protection de branches sans approbation obligatoire ([état](../../architecture/STATUS.md)).
- **Si tu acceptes** : un coût administratif permanent.
- **Avis** : **garder proposé** — il manque le relecteur indépendant.
- **Manque** : relecteur indépendant sur le code critique, essai de la protection de `main`.

### [ADR-030 — Provenance des binaires](../../adr/ADR-030-reproductibilite-provenance-et-artefacts.md)
- **Le problème** : sans lien entre un binaire et ses sources, on ne peut rien auditer.
- **Ce que l'ADR propose** : versions figées, commit exact, **SBOM** (liste des composants), attestation d'origine.
- **Ce qui existe aujourd'hui** : toolchain figée (`rust-toolchain.toml`), [reproductibilité](../../qualification/REPRODUCIBILITY.md), `.github/workflows/reproducibility.yml`, [SBOM](../../release/SBOM.md), [provenance](../../release/PROVENANCE.md) non signée.
- **Si tu acceptes** : garder ces contrôles à chaque version ; signer un jour (clé à garder, décision D9 ouverte).
- **Avis** : **garder proposé** — sans signature, l'origine n'est pas vérifiable.
- **Manque** : clé de signature, deux machines réellement différentes avec rapport d'écarts.

### [ADR-033 — Données et confidentialité](../../adr/ADR-033-telemetrie-confidentialite-et-donnees-locales.md)
- **Le problème** : le code et les diagnostics peuvent être confidentiels.
- **Ce que l'ADR propose** : tout reste local ; rien n'est envoyé sans votre accord.
- **Ce qui existe aujourd'hui** : je n'ai trouvé aucune bibliothèque d'envoi de données dans les `Cargo.toml`. Test ou politique écrite : rien.
- **Si tu acceptes** : promesse facile à tenir, à tester.
- **Avis** : **garder proposé** — la promesse n'est pas vérifiée ; c'est l'un des moins chers à boucler.
- **Manque** : test « zéro trafic réseau », contrôle des secrets dans les journaux, règle d'effacement.

### [ADR-031 — Étapes de contrôle](../../adr/ADR-031-ci-en-gates-et-qualification-exacte-au-sha.md)
- **Le problème** : « ça compile » ne prouve pas que c'est livrable.
- **Ce que l'ADR propose** : cinq gates T0 à T4, liées au commit exact ; refus si une exigence est rouge.
- **Ce qui existe aujourd'hui** : `.github/workflows/` et le [registre](../../roadmap/CORE-1.0-GATE-MATRIX.md), qui a vingt gates T0–T19.
- **Si tu acceptes** tel quel : deux numérotations contradictoires.
- **Avis** : **à réécrire** — ses T0–T4 n'ont plus le même sens que celles du registre ; l'audit, prévu en T4, est repoussé à la fin du projet ([DEC-1220-3](DECISIONS-2026-12-20.md)).
- **Manque** : reprendre la liste réelle des gates.

### [ADR-032 — Objectifs de vitesse](../../adr/ADR-032-performance-et-budgets-de-construction.md)
- **Le problème** : « instantané » doit se mesurer.
- **Ce que l'ADR propose** : seuils p95 (95 % des cas plus rapides) : diagnostic < 50 ms, petite interface < 150 ms, petite fonction < 500 ms.
- **Ce qui existe aujourd'hui** : sur une machine et des programmes synthétiques, 3,6 ms à 1 000 lignes, 24,3 ms à 5 000, 81,8 ms à 36 000 ([rapport T10](../reports/T10-2026-12-23.md)).
- **Si tu acceptes** tel quel : « < 50 ms » sans taille de programme, non tenu à 36 000 lignes.
- **Avis** : **à réécrire** — votre décision [S8](DECISIONS-2026-11-14.md) a fixé d'autres seuils selon la taille.
- **Manque** : seuils S8 dans le texte, mémoire et processeur, comparaison avec d'autres outils.

---

## Lot 5 — Le cœur du langage

Ce que le langage garantit à celui qui écrit le code. La règle demande ici une revue indépendante.

### [ADR-002 — Modèle mémoire](../../adr/ADR-002-modele-memoire-ownership-emprunts-et-regions.md)
- **Le problème** : être sûr et rapide sans **ramasse-miettes** (nettoyage automatique de la mémoire).
- **Ce que l'ADR propose** : l'**ownership** (chaque valeur a un propriétaire) et les emprunts, avec arènes (réserves de mémoire) optionnelles.
- **Ce qui existe aujourd'hui** : [`ownership.md`](../../../spec/language/ownership.md), cas `conformance/cases/ownership`, arènes ([`stdlib.md`](../../../spec/language/stdlib.md) §21).
- **Si tu acceptes** : c'est l'identité du langage ; revenir dessus casserait les programmes.
- **Avis** : **garder proposé** — très testé, mais un vrai défaut a encore été trouvé le 8 décembre (double déplacement accepté, voir T14 au registre) et l'audit (gate T4) est bloquant.
- **Manque** : audit humain ; « régions » et références partagées explicites absentes.

### [ADR-007 — Calculs](../../adr/ADR-007-arithmetique-entiers-flottants-et-fast-math.md)
- **Le problème** : un dépassement ou une optimisation des nombres à virgule peut changer un résultat.
- **Ce que l'ADR propose** : dépassement d'entier détecté ; variantes explicites ; norme IEEE stricte ; calcul approché seulement sur demande.
- **Ce qui existe aujourd'hui** : arrêt sur dépassement et méthodes `wrapping_*`/`saturating_*` ([`expressions.md`](../../../spec/language/expressions.md)) ; 8 fonctions mathématiques admises avec écart toléré entre moteurs ([D5](DECISIONS-2026-12-06.md)). Mode approché : rien.
- **Si tu acceptes** : promettre un mode approché qui n'existe pas.
- **Avis** : **garder proposé** — la moitié stricte est faite.
- **Manque** : mode approché, essais sur plusieurs processeurs, limites d'erreur.

### [ADR-004 — Contrats](../../adr/ADR-004-contrats-raffinements-et-invariants.md)
- **Le problème** : un programme sans erreur mémoire peut quand même faire faux.
- **Ce que l'ADR propose** : écrire des **contrats** (`requires` avant, `ensures` après, `invariant` toujours vrai) et des types restreints.
- **Ce qui existe aujourd'hui** : contrats vérifiés à l'exécution ([RFC-CONTRACTS-1](../../rfc/RFC-CONTRACTS-1.md), [RFC-INVARIANTS-1](../../rfc/RFC-INVARIANTS-1.md), ratifiées ; gate T18). Types raffinés : rien.
- **Si tu acceptes** : inclut les types raffinés, à construire.
- **Avis** : **garder proposé** — une moitié est faite et `TESTED`.
- **Manque** : types raffinés, détection des contrats vides ou impossibles ([modèle de menace](../../security/THREAT_MODEL.md), H3).

### [ADR-009 — `unsafe` et appels au C](../../adr/ADR-009-frontieres-unsafe-ffi-et-code-de-confiance.md)
- **Le problème** : appeler du C sort des garanties du langage.
- **Ce que l'ADR propose** : isoler, justifier, lister et faire revoir tout code non vérifié.
- **Ce qui existe aujourd'hui** : [contrat FFI](../../ffi/SAFETY.md) (**FFI** : appel de code d'un autre langage) approuvé ([S4](DECISIONS-2026-11-14.md)), [inventaire](../../ffi/UNSAFE-INVENTORY.md), bibliothèques natives épinglées par empreinte ([`modules.md`](../../../spec/language/modules.md) §5.1).
- **Si tu acceptes** : revue obligatoire à chaque nouveau site.
- **Avis** : **garder proposé** — S4 n'a approuvé que la frontière des nombres simples.
- **Manque** : revue externe, outils de détection mémoire sur le code natif.

### [ADR-011 — Code incomplet](../../adr/ADR-011-syntaxe-progressive-et-parsing-dedition.md)
- **Le problème** : pendant la frappe, le code est souvent faux.
- **Ce que l'ADR propose** : un **parseur** (lecteur de la syntaxe) tolérant, et ne jamais exécuter du code invalide.
- **Ce qui existe aujourd'hui** : récupération d'erreurs et essais aléatoires (`crates/ravum-lang-syntax/tests/fuzz_lex_parse.rs`), fichiers non sauvegardés suivis par le serveur d'éditeur (`crates/ravum-lang-lsp`).
- **Si tu acceptes** : garder ce comportement.
- **Avis** : **garder proposé** — il manque l'essai que l'ADR exige.
- **Manque** : essais d'édition à chaque position et de frappe interrompue (je n'en ai pas trouvé).

### [ADR-014 — Statuts de preuve](../../adr/ADR-014-protocole-de-preuve-statuts-et-confiance.md)
- **Le problème** : « testé », « compilé » et « prouvé » ne valent pas pareil.
- **Ce que l'ADR propose** : sept statuts (`PROVED`, `TESTED`, `UNKNOWN`…), chacun avec ses hypothèses.
- **Ce qui existe aujourd'hui** : la règle est suivie dans les documents (invariant INV-01) ; côté plateforme Rust, des résultats distincts (`crates/ravum-proof/src/verifier.rs`) ; côté langage, les contrats s'annoncent « vérifiés à l'exécution ».
- **Si tu acceptes** : imposer les sept statuts et leurs métadonnées partout.
- **Avis** : **garder proposé** — le principe est bon, le protocole complet n'existe pas dans le langage.
- **Manque** : statuts complets, essais de panne du moteur.

---

## Lot 6 — Compiler vite, et parler aux outils

Le temps entre une modification et une réponse utile, pour vous, l'éditeur et les agents.

### [ADR-012 — Compilation incrémentale](../../adr/ADR-012-compilation-incrementale-a-requetes.md)
- **Le problème** : tout recalculer à chaque frappe est trop lent.
- **Ce que l'ADR propose** : un graphe de dépendances (« façon Salsa », une bibliothèque Rust) pour ne refaire que le nécessaire.
- **Ce qui existe aujourd'hui** : `crates/ravum-lang-incr` (sans Salsa), comparé à la vérification complète (`crates/ravum-lang-incr/tests/oracle.rs`), gate T13.
- **Si tu acceptes** : un cache faux serait un défaut grave à traquer en continu.
- **Avis** : **garder proposé** — le résultat marche, l'attaque du cache reste incomplète ([modèle de menace](../../security/THREAT_MODEL.md), H1).
- **Manque** : mesures de mémoire, campagne adverse dédiée.

### [ADR-019 — Service permanent](../../adr/ADR-019-daemon-permanent-isolation-et-budgets.md)
- **Le problème** : un compilateur toujours actif peut étouffer le PC.
- **Ce que l'ADR propose** : un **daemon** (programme en arrière-plan) par projet, avec limites de mémoire et de processeur.
- **Ce qui existe aujourd'hui** : `crates/ravum-daemon`, côté plateforme Rust : annulation, limites sur les entrées, nettoyage du cache. Le langage utilise `watch` et le serveur d'éditeur, sans daemon.
- **Si tu acceptes** : décider si le langage a aussi son daemon.
- **Avis** : **garder proposé** — fait pour une seule des deux lignes.
- **Manque** : plafonds RAM/CPU (je n'en ai pas trouvé), stress multi-projets.

### [ADR-020 — Compiler à la frappe](../../adr/ADR-020-compilations-a-la-frappe-et-source-incomplete.md)
- **Le problème** : l'aperçu doit suivre l'éditeur, pas le fichier sauvegardé.
- **Ce que l'ADR propose** : des **overlays** (copies en mémoire du texte en cours) versionnés ; ne jamais activer un code invalide.
- **Ce qui existe aujourd'hui** : `crates/ravum-lang-lsp`, `watch` (`crates/ravum-lang-cli/tests/watch_continuity.rs`), overlays côté daemon Rust (`crates/ravum-daemon`).
- **Si tu acceptes** : activation à partir de texte non sauvegardé, à construire pour le langage.
- **Avis** : **garder proposé** — diagnostics oui, activation depuis l'éditeur non démontrée.
- **Manque** : essais d'éditions concurrentes humain + IA pour le langage.

### [ADR-027 — API pour les agents](../../adr/ADR-027-api-machine-pour-les-agents-et-les-ide.md)
- **Le problème** : du texte libre coûte cher à lire pour une IA.
- **Ce que l'ADR propose** : des réponses structurées (**JSON/SARIF**, formats lisibles par programme), avec des liens code → contrat → test → binaire.
- **Ce qui existe aujourd'hui** : `check --json`, `--sarif`, `test --json`, gate T19 (`crates/ravum-lang-cli/tests/json_schema_v1_fields.rs`, `tools/sarif/`).
- **Si tu acceptes** : ne plus casser ces formats.
- **Avis** : **garder proposé** — le lien vers le binaire et les preuves manque.
- **Manque** : ces liens, réduction du contre-exemple (vous l'avez jugée inutile en V1, [V1-C7](DECISIONS-2026-11-19-V1.md)), essais avec d'autres clients.

### [ADR-040 — Diagnostics et discrétion](../../adr/ADR-040-diagnostics-structures-audit-et-confidentialite-du-retour-ia.md)
- **Le problème** : des rapports bavards ralentissent l'IA et peuvent divulguer des secrets.
- **Ce que l'ADR propose** : identifiants stables, formats versionnés, contre-exemple, secrets masqués.
- **Ce qui existe aujourd'hui** : [`diagnostics.md`](../../../spec/language/diagnostics.md), JSON et SARIF. Masquage des secrets : rien.
- **Si tu acceptes** : promettre de masquer les secrets.
- **Avis** : **garder proposé** — le message d'un contrat violé affiche les valeurs, y compris les textes ([V1-C3](DECISIONS-2026-11-19-V1.md)), ce qui peut exposer un secret.
- **Manque** : règle de masquage et son test.

### [ADR-034 — Éditeur et débogage](../../adr/ADR-034-ergonomie-lsp-debug-et-navigation-des-preuves.md)
- **Le problème** : trop de messages rendent l'éditeur pénible.
- **Ce que l'ADR propose** : **LSP** (protocole standard éditeur ↔ compilateur), erreurs triées, débogueur et vue des contrats.
- **Ce qui existe aujourd'hui** : `crates/ravum-lang-lsp`, `tools/vscode-ravum`, gate T7. Débogueur et vue des contrats : rien.
- **Si tu acceptes** : un débogueur à construire.
- **Avis** : **garder proposé** — seule la partie éditeur existe.
- **Manque** : débogueur, essais d'usage et d'accessibilité.

### [ADR-028 — Autorité des contrats](../../adr/ADR-028-autorite-des-contrats-et-changement-ia-verifie.md)
- **Le problème** : une IA peut obtenir du vert en affaiblissant la règle.
- **Ce que l'ADR propose** : des contrats verrouillés ; l'IA propose, seul un humain accepte.
- **Ce qui existe aujourd'hui** : une règle écrite (`AGENTS.md`, `.github/CODEOWNERS`, invariant INV-02). Blocage par l'outil : rien.
- **Si tu acceptes** : construire la détection d'un affaiblissement.
- **Avis** : **garder proposé** — c'est une consigne, pas encore une garantie.
- **Manque** : comparaison du sens des contrats, essais d'agent tricheur.

---

## Lot 7 — Code remplacé à chaud, audio, sécurité

La partie la plus technique : changer un programme qui tourne, et ne pas se faire piéger.

### [ADR-021 — Remplacement à chaud](../../adr/ADR-021-hot-swap-atomique-et-versionnement-du-code.md)
- **Le problème** : on ne peut pas retirer une fonction en cours d'utilisation.
- **Ce que l'ADR propose** : basculer d'un coup à un point sûr (**hot swap**), garder l'ancien code tant qu'il sert, refuser au moindre doute.
- **Ce qui existe aujourd'hui** : `crates/ravum-lang-jit/src/hot.rs`, `crates/ravum-patch-host`, [rapport T16](../reports/T16-NATIVE-HOT-SWAP.md).
- **Si tu acceptes** : maintenir du code `unsafe` délicat.
- **Avis** : **garder proposé** — ses sites `unsafe` ne sont pas audités, et le texte doit intégrer vos limites de 1.0.
- **Manque** : audit, limite [DEC-1223-7](DECISIONS-2026-12-23.md) (pour la 1.0, remplacement seulement entre deux exécutions ; le reste en 1.1) à écrire dans l'ADR.

### [ADR-022 — Conserver l'état](../../adr/ADR-022-migration-detat-rollback-et-effets-irreversibles.md)
- **Le problème** : si la forme des données change, l'état en mémoire ne convient plus.
- **Ce que l'ADR propose** : migration explicite ou refus, retour arrière ; un envoi réseau ne s'annule pas, il se compense.
- **Ce qui existe aujourd'hui** : `migrate` ([`reload.md`](../../../spec/language/reload.md), `crates/ravum-lang-jit/tests/migrate.rs`), refus et retour arrière. Compensation : rien.
- **Si tu acceptes** : concevoir la compensation.
- **Avis** : **garder proposé** — la partie mémoire est faite, pas les effets externes.
- **Manque** : compensation, chaînes de montée et descente de version.

### [ADR-024 — Fil audio](../../adr/ADR-024-thread-audio-et-bascule-dsp-aux-frontieres-de-bloc.md)
- **Le problème** : le fil audio ne doit jamais attendre, sinon on entend une coupure.
- **Ce que l'ADR propose** : préparer ailleurs, basculer entre deux blocs, sans verrou.
- **Ce qui existe aujourd'hui** : `crates/ravum-lang-audio`, `examples/dsp-gain-iir`, essai sur un vrai périphérique Linux ([hôte audio](../reports/V1-AUDIO-HOST.md)) ; aucune allocation mémoire mesurée sur le code Rust du rappel.
- **Si tu acceptes** : la règle « rien de lent sur le fil audio » devient un engagement (déjà dans votre mandat).
- **Avis** : **garder proposé** — proche, mais les décrochages (**xruns**) et le pire cas ne sont pas mesurés.
- **Manque** : xruns, analyse du pire temps, Windows/macOS sur périphérique. Aucune garantie temps réel stricte.

### [ADR-016 — Rejouer les bogues](../../adr/ADR-016-model-checking-fuzzing-et-simulation-deterministe.md)
- **Le problème** : un bogue entre tâches parallèles disparaît quand on le cherche.
- **Ce que l'ADR propose** : horloge, hasard et réseau simulés, rejeu avec la même **graine** (nombre de départ), essais aléatoires, exploration systématique.
- **Ce qui existe aujourd'hui** : profil `det` avec enregistrement et rejeu ([RFC](../../rfc/RFC-DETERMINISTIC-PROFILE-1.md), acceptée ; `crates/ravum-lang-cli/tests/det_run.rs`), rejeu du remplacement à chaud (gate T17). Exploration systématique : rien.
- **Si tu acceptes** : ajouter un « model checker ».
- **Avis** : **garder proposé** — presque tout, sauf l'exploration systématique.
- **Manque** : model checking, matrice de pannes.

### [ADR-029 — Sécurité de la construction](../../adr/ADR-029-security-by-default-et-sandbox-du-build.md)
- **Le problème** : une dépendance peut voler des secrets pendant la compilation.
- **Ce que l'ADR propose** : permissions explicites, **sandbox** (bac à sable), suivi des secrets.
- **Ce qui existe aujourd'hui** : pas de scripts de build, de macros ni de plugins en `.rv` ; chemins confinés et bibliothèques épinglées ([`modules.md`](../../../spec/language/modules.md)). La spec dit qu'il n'y a **aucun** bac à sable à l'exécution ([`effects.md`](../../../spec/language/effects.md) §6).
- **Si tu acceptes** : construire une isolation par système d'exploitation.
- **Avis** : **garder proposé** — surface réduite, mais pas de sandbox.
- **Manque** : isolation, suivi des secrets, fixtures malveillantes.

---

## Lot 8 — Les textes à réécrire

Ici, le projet a pris une autre route que le texte. Les accepter tels quels serait promettre l'inverse de ce qui existe.

### [ADR-005 — Effets et capacités](../../adr/ADR-005-systeme-deffets-et-capacites.md)
- **Le problème** : savoir ce qu'une fonction peut toucher (fichiers, réseau, secrets).
- **Ce que l'ADR propose** : **effets** (ce que fait une fonction) déduits, et **capacités** (droits accordés) avec niveaux d'autorité.
- **Ce qui existe aujourd'hui** : douze effets déclarés et vérifiés ([`effects.md`](../../../spec/language/effects.md)).
- **Si tu acceptes** tel quel : promettre des droits fins qui n'existent pas.
- **Avis** : **à réécrire** — EFF-1.1 exclut toute capacité paramétrée ou niveau de détail.
- **Manque** : choisir « effets seuls » ou concevoir les capacités ; essai de fuite de secret.

### [ADR-006 — Temps réel](../../adr/ADR-006-classes-temps-reel-et-certification-de-delai.md)
- **Le problème** : l'audio et un système certifié n'ont pas les mêmes exigences.
- **Ce que l'ADR propose** : trois classes (`rt_safe`, `rt_bounded`, `hard_rt` avec pire temps certifié).
- **Ce qui existe aujourd'hui** : un seul profil `rt`, expérimental, plus un budget de travail dans le moteur de développement (`crates/ravum-lang-jit/tests/rt_budget.rs`). `hard_rt` : non pris en charge.
- **Si tu acceptes** tel quel : promettre trois classes, dont une certification.
- **Avis** : **à réécrire** — l'ADR rejette justement l'annotation unique que le langage a.
- **Manque** : les classes réellement voulues ; pire temps (rien).

### [ADR-008 — Concurrence](../../adr/ADR-008-concurrence-synchronisation-et-annulation.md)
- **Le problème** : faire plusieurs choses à la fois sans corrompre la mémoire.
- **Ce que l'ADR propose** : tâches structurées, canaux **bornés** (file de taille limitée), annulation, frein quand la file est pleine.
- **Ce qui existe aujourd'hui** : threads, canaux, `async` ([`concurrency.md`](../../../spec/language/concurrency.md), [`stdlib.md`](../../../spec/language/stdlib.md) §18) ; essais de courses de données (`.github/workflows/tsan.yml`).
- **Si tu acceptes** tel quel : promettre des files bornées et l'annulation.
- **Avis** : **à réécrire** — `send` ne bloque jamais (file non bornée, STD-18.8) et le langage n'a pas d'annulation (CONC-3.3) ; dans le moteur de développement les fils s'exécutent à tour de rôle ([DEC-1221-1](DECISIONS-2026-12-21.md)).
- **Manque** : décider bornes et annulation.

### [ADR-018 — Cranelift et LLVM](../../adr/ADR-018-backends-natifs-cranelift-et-llvm.md)
- **Le problème** : compiler vite en développement, optimiser en livraison.
- **Ce que l'ADR propose** : comparer Rust, Cranelift et LLVM (deux fabricants de code machine) ; n'adopter un moteur direct qu'avec preuve de justesse et gain mesuré.
- **Ce qui existe aujourd'hui** : Cranelift en développement (`crates/ravum-lang-jit`, gate T15, gain de compilation mesuré : [rapport](../reports/T14-T15-IR-AND-JIT.md)) ; `rustc` pour publier.
- **Si tu acceptes** tel quel : Cranelift serait en faute, faute de validation de traduction.
- **Avis** : **à réécrire** — écrire la décision réelle ([V1](DECISIONS-2026-11-19-V1.md), [V2-G7](DECISIONS-2026-11-23-V2.md)) : Cranelift pour développer, justesse seulement comparée par tests.
- **Manque** : comparaison LLVM directe, audit.

### [ADR-025 — Web](../../adr/ADR-025-frontend-full-stack-et-composants-webassembly.md)
- **Le problème** : partager les types entre interface et serveur sans mêler les droits.
- **Ce que l'ADR propose** : composants WASM/JavaScript, rendu côté serveur, sécurité web.
- **Ce qui existe aujourd'hui** : `std::ui` (interface décrite comme des données, [RFC-STD-UI](../../rfc/RFC-STD-UI.md), encore `PROPOSED`) et un serveur `.rv` testé dans un navigateur (`scripts/e2e-browser/notes.mjs`). WASM navigateur : non pris en charge.
- **Si tu acceptes** tel quel : lancer une autre voie que `std::ui`.
- **Avis** : **à réécrire** — la route prise est différente.
- **Manque** : choisir la voie ; essais XSS/CSRF (attaques web), plusieurs navigateurs.

### [ADR-037 — Paquets et macros](../../adr/ADR-037-gestion-des-paquets-plugins-macros-et-ecosysteme.md)
- **Le problème** : réutiliser du code sans lui donner tous les droits.
- **Ce que l'ADR propose** : paquets signables, macros (code qui écrit du code) déclaratives d'abord, interface stable entre composants.
- **Ce qui existe aujourd'hui** : dépendances locales, `ravum.lock` ([`modules.md`](../../../spec/language/modules.md)), bibliothèques natives ([D-19-4](DECISIONS-2026-11-19.md)). Signature, registre : rien.
- **Si tu acceptes** tel quel : promettre des macros que la spec refuse.
- **Avis** : **à réécrire** — `unsupported.md` refuse toutes les macros et MOD-6.5 les plugins.
- **Manque** : signature, compatibilité de versions, dépendances hostiles.

---

## Contradictions trouvées

1. **RFC-D2 P2.3 (« pas d'IR ») est dépassé.** La [RFC-D2](../../rfc/RFC-D2-REFERENCE-BACKEND-CONTRACT.md) est encore `PROPOSED` ; ADR-010 (accepté) et T14 ([V1](DECISIONS-2026-11-19-V1.md)) demandent une IR, qui existe. **Ne ratifiez pas RFC-D2 telle quelle.**
2. **RFC-D2 P2.1** met le backend direct hors 1.0 ; V1 a annulé cela (A3). La gate T1 est pourtant `PASS` avec « choix ratifié » (V2-G7).
3. **Statut d'ADR-010** : accepté dans sa fiche, mais `PROPOSED` ou « tous PROPOSED » dans [le registre des ADR](../../adr/README.md), `AGENTS.md`, [DECISIONS_REQUIRED](../DECISIONS_REQUIRED.md), [STATUS](../../architecture/STATUS.md) et le §4 du registre des gates.
4. **Registre des gates** : le tableau dit T1 `PASS (V2)` et T2 `PASS (V2)`, les paragraphes « Détail par gate » disent encore `PARTIAL` (même chose pour T6, T8, T9).
5. **ADR-031** numérote les gates autrement que le registre.
6. **ADR-008** (files bornées, annulation) contre STD-18.8 et CONC-3.3.
7. **ADR-006** (trois classes) contre le profil `rt` unique ; **ADR-005** (capacités) contre EFF-1.1.
8. **ADR-037** (macros) contre la spec qui les refuse.
9. **ADR-018** exige une validation de traduction que Cranelift, pourtant adopté, n'a pas.
10. **ADR-040** (masquer les secrets) contre V1-C3 (afficher les valeurs).
11. **ADR-032** et **S8** n'ont pas les mêmes seuils ; [STATUS](../../architecture/STATUS.md) dit encore la cible non atteinte au-delà de 1 000 lignes, alors que T10 mesure 24,3 ms à 5 000.
12. **V1** (tout le prévu fait avant production) contre le report de sept ADR : à trancher par écrit.
13. Les liens du tableau de `docs/adr/README.md` pointent vers `docs/adr/docs/adr/…` et ne fonctionnent pas.

## Si vous voulez avancer vite

Commencez par le lot 1 (001, 003, 017), puis actez par écrit les reports des
lots 2 et 3. Pour chaque ADR accepté, il faudra : une décision écrite avec
« Ratifié », les mesures ajoutées à la fiche avec le commit, et la mise à jour
des listes qui disent « tous `PROPOSED` ».
