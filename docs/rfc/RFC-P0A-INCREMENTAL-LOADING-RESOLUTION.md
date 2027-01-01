# P0-A — chargement et résolution incrémentaux

Statut : proposition technique, à valider. Base : PR #316, `1deb697`.
Sur le corpus de 36 606 lignes, le p95 édition → diagnostic est de 92,9 ms
(30 mesures + 3 échauffements, Linux x86-64, Rust 1.95.0, D8 au repos).
La cible de 50 ms à 36k est une ambition supplémentaire, pas un seuil S8
ratifié. Le seuil S8 est inférieur à 50 ms jusqu'à 1 000 lignes et au plus
150 ms à 5 110 lignes, en release, avec contrôle de linéarité en CI. Les médianes de
phases instrumentées ne s'additionnent pas pour prédire le p95.

## Étape 1 — séparer le chargement de la validation des chemins

Partager les arbres analysés par fichier en lecture seule. La construction
du graphe de modules et les contrôles de chemins restent exécutés à chaque
chargement tant que leur invalidation n'est pas démontrée. Réutiliser un
arbre seulement si ses octets et son `FileId` coïncident ; une clé de cache
seule ne constitue pas cette preuve. Conserver les diagnostics de syntaxe
avec l'arbre. Une édition qui change `mod`, le manifeste, les dépendances
ou le graphe invalide les données d'assemblage concernées.

Le lockfile garde son contrat actuel. Aucun changement de digest ni
suppression de vérification. Mesurer séparément assemblage, validation et
lecture pour décider si un cache de graphe est encore nécessaire.

## Étape 2 — réutiliser la résolution des corps

Réutiliser les faits de résolution au même niveau que le plan T13 des
corps. Le premier lot garde globale la construction des déclarations et
signatures. Pour ignorer la résolution d'un corps, vérifier aussi les
dépendances de contexte : module, imports, visibles et candidats de
résolution (y compris les recherches sans résultat). Un nouveau candidat,
un changement d'identité ou une dépendance inconnue force la revérification.
Les effets transitifs restent vérifiés sur le graphe courant.

La transmission des faits doit lier l'état au résultat exact qui l'a
produit. Le nombre d'entrées de quelques tables ne permet pas de reconnaître
leur provenance. Le chemin actuel du serveur les associe par paquet ; un
futur cache partagé devra porter l'identité de son propre snapshot.

## Critères de passage

- Oracle complet après éditions successives : diagnostics, faits et
  navigation équivalents à froid. Cas négatifs : fichier supprimé, module
  ajouté, import masqué, mauvais programme de même taille, erreur corrigée,
  changement externe entre deux éditions.
- Mesurer p95 sur 1k/5k/36k, y compris les transitions valide → invalide →
  valide, et la mémoire résidente après des éditions prolongées sur la
  machine de référence 16 Go. Mesurer aussi la latence du premier survol,
  puisque l'index y est maintenant construit à la demande.
- Garder le repli complet et mesurer sa fréquence. L'ambition supplémentaire de
  p95 < 50 ms à 36k n'est pas un seuil S8 ; aucun gate n'est promu sur la foi d'un prototype.