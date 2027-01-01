# RFC-NATIVE-REUSE — Réutiliser une compilation native vérifiée

**PROPOSED · 2026-12-28 · base `352bb12c`** — Étude, sans modification de
la CLI ni de la spécification. [Invariants](../architecture/PROJECT_INVARIANTS.md)
P0-A, D, H, I : mesurer le temps jusqu’au résultat validé, vérifications incluses.

Le [relevé du 28 décembre](../archive/reports/NATIVE-REUSE-2026-12-28.md) constate
une recompilation à chaque commande. Les 15 séquences chronométrées sont
`REJECTED_LOAD` : aucune estimation de gain. Si seule l’exécution compte,
`run` suffit déjà. Conserver tout `build` exigé et ses sorties.

## Choix proposé

| Modèle | Autorité et portée | Coût et limite |
| --- | --- | --- |
| Session de confiance | Un pilote conserve en mémoire la liaison entre requête et objet immuable produit par ses outils. Fin de session = oubli. | Amortit le travail dans une même boucle ; mémoire et démarrage du pilote. Deux CLI indépendantes ne partagent rien. |
| Cache interprocessus | Un service isolé authentifie les producteurs, publie et vérifie des objets hors projet, avec droits par utilisateur et domaine de confiance. | Couvre les CLI successives ; stockage, authentification, révocation, migrations, nettoyage et concurrence durables. Différé. |

**Premier essai :** banc Linux x86-64 hôte debug, hors CLI, une session,
un projet témoin autonome, une image d’outils figée, un seul objet.
Comparer deux builds frais à deux demandes identiques dont la seconde
matérialise une copie vérifiée. Aucune exécution depuis le cache. D’abord
calculer les correspondances à blanc et reconstruire comme oracle ;
n’essayer la copie que si les sorties et diagnostics sont reproductibles.
Exclure release, compilation incrémentale, extensions, FFI et outils personnalisés.

## Qu’est-ce qui peut correspondre ?

Refaire la validation du projet, du verrou et des contrats à chaque demande.
Une erreur reste une erreur. Seule l’étape native réussie est candidate.
Empreinter un encodage canonique versionné, typé et délimité :

- **Produit** : programme (`main.rs`, `bin`) pour build→build ou build→run
  si les actions natives coïncident ; runner (`tests.rs`, `tests`) pour
  test→test, avec inventaire, sélection compilée et harnais. Jamais
  build→test. Rejouer chaque exécution, tests compris, avec arguments,
  entrées et environnement d’exécution courants ; ne mémoriser aucun verdict.
- **Entrées** : instantané immuable effectivement compilé, chemins et octets
  des sources, manifestes, verrou, graphe résolu transitif (contenus,
  fonctionnalités, dépendances de test), Rust généré, runtime et objets liés.
- **Action** : octets de Ravum, rustc, wrappers, linker, sysroot, bibliothèques
  et outils transitifs ; hôte, cible, ABI, CPU et options, profil, édition,
  arguments ordonnés, répertoire courant, chemins de recherche et de sortie.
  Imposer un environnement minimal et en inclure toutes les valeurs et
  absences pertinentes. Fermer les accès implicites (configuration utilisateur,
  réseau, horloge, aléa, fichiers externes) ou refuser le réemploi.

`build_identity`, versions déclarées et dates de fichiers ne suffisent pas.
Toute variation, entrée inconnue ou politique révoquée impose une reconstruction.
[ADR-013](../adr/ADR-013-cache-de-preuves-et-identite-de-contexte.md)
traite des preuves et ne donne aucune autorité sur les exécutables.

## De la publication à l’usage

1. Traiter le dépôt, `.ravum` et les programmes lancés comme non fiables.
   Compiler dans un espace privé inaccessible à ces producteurs. L’autorité
   lie clé, empreinte et taille de chaque sortie, diagnostics, producteur et
   génération de politique. Pour un cache durable, authentifier cette liaison
   avec une clé hors de portée du projet ; ni hash voisin ni chemin ne font foi.
   Sans isolation des processus de même UID, exclure tout écrivain hostile
   de ce domaine ou désactiver le partage.
2. Sérialiser par clé, écrire en privé puis publier atomiquement après succès
   et contrôle de génération. Rejeter annulation, résultat périmé, écriture
   partielle ou conflit entre producteurs. Épingler l’objet pendant la lecture,
   borner la rétention, ignorer les temporaires après crash. Vérifier les
   octets copiés ; jamais de lien physique vers une sortie modifiable.
   Conserver la reconstruction après dommage et le refus du verrou invalide
   de [damaged_cache.rs](../../crates/ravum-lang-cli/tests/damaged_cache.rs).
3. Avant toute extension à run/test, vérifier puis exécuter **le même objet**
   sans rouvrir son chemin. Sous Linux, étudier un descripteur scellé contre
   écriture et redimensionnement puis `execveat` ; contrôler aussi chargeur,
   bibliothèques et injection dynamique sans changer la sémantique du lancement.
   Un verrou de rétention seul ne protège pas de la substitution. Si les
   garanties manquent, abandonner le réemploi ; refuser tout lancement
   dont l’intégrité reste douteuse. Windows (partage des handles, DLL) et
   macOS (signature, dyld) exigent chacun une qualification distincte.

## Décisions et retrait

Le responsable doit valider le modèle de menace, le consommateur réel de
la session, les sorties observables à préserver et, avant mesure, les budgets
de mémoire, disque, surcoût à froid et gain minimal utile. Décider séparément
de l’exécution puis de la persistance et de son autorité.

Alterner témoin et essai, à chemin et charge contrôlés, sur hello puis fib.
Publier SHA, image, machine, commandes, répétitions et rejets, temps muraux
p50/p95 de la séquence complète, CPU, RSS pic, octets lus/écrits, coût de
vérification et invocations natives. Inclure démarrage, édition et échec
de correspondance. Avant extension, comparer sorties, codes et tests de
Ledger au frais ; muter chaque famille de clé, simuler corruption, substitution
après contrôle, concurrence, éviction et interruption.

Une fausse correspondance ou divergence bloque l’essai : invalider la
génération et revenir au chemin frais. Retirer le prototype si le bénéfice
net ne dépasse pas le seuil convenu, si les budgets sont dépassés ou si
aucun flux réel ne peut conserver la session. Expériences : **NOT_RUN**.
