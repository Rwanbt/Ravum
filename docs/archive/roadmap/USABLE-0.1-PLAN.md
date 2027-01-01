# Plan vers un premier usage réel (0.1 expérimentale)

**Statut : approuvé par le responsable le 2026-12-29** (« on enchaîne tout de 1 à 11 »).
Ce plan n'accepte aucun ADR, n'affaiblit aucun seuil et ne déclare aucune maturité « production ».

## Cible

Un outil ou service interne sous Linux x86-64, écrit en Ravum, exploité sans perte de données.

## Constats de départ

- Compilation native : tout le code généré tient dans un seul fichier, dans un dossier qui change à chaque édition.
  Sur un projet généré d'environ 100 000 lignes, `rustc` prend environ 13 s ; les mêmes modules en fichiers
  séparés prennent environ 5 s, et environ 2 s après une édition avec un chemin stable (mesures indicatives).
- Les paniques d'indice ou de débordement n'indiquent ni fichier ni ligne.
- Un `JoinHandle` détruit attend son thread : « un thread par connexion » s'exécute en série sans avertissement clair.
- Pas d'horloge, d'attente, d'écriture de fichier atomique, d'arrêt propre, ni d'opérations usuelles sur `Vec`.

## Lots

| Lot | Contenu | Critère de fin |
|---|---|---|
| 1 | Un fichier généré par module, chemin stable, compilation incrémentale | 100k lignes : ≤ 8 s à froid, ≤ 5 s après édition (`rustc`) ; sorties identiques |
| 2 | Fichier et ligne Ravum dans les paniques | Indices, débordements, divisions, sur les trois moteurs |
| 3 | Avertissement quand des threads s'exécutent en série | Cas piégé signalé, usage correct silencieux |
| 4 | Vérification incrémentale entre commandes | ≤ 0,5 s à 100k après édition ; même résultat qu'à neuf |
| 5 | Ne rejouer que les tests concernés, tous au moindre doute | Cas pièges identiques à une exécution à neuf ; omissions affichées |
| 6 | Fichiers : écriture atomique et durable, renommer, supprimer, créer, ajouter | Coupure simulée : ancien ou nouveau contenu, jamais un mélange |
| 7 | Heure, attente, arrêt propre | Rejeu déterministe conservé |
| 8 | `Vec` : trier, insérer, supprimer, chercher | Parité des trois moteurs |
| 9 | Documentation à jour et tutoriel d'application | Tutoriel exécuté en CI |
| 10 | Application pilote : service de suivi de tâches avec sauvegarde | 7 jours sans perte ni croissance mémoire |
| 11 | Version 0.1 expérimentale | Installation sur machine vierge, limites connues publiées |

Les lots 3, 6, 7 et 8 étendent le langage et la bibliothèque standard : extension approuvée, chaque règle
nouvelle est écrite dans la spécification et testée.

Hors de la 0.1 : TLS intégré (proxy inverse), registre de bibliothèques, preuves formelles, SMT, auto-hébergement.

## Points restant à confirmer

- Lot 4 : modèle de confiance d'un cache lu entre deux commandes (voir `docs/rfc/RFC-NATIVE-REUSE.md`).
- Lot 11 : accord explicite au moment de publier le tag et les binaires.
