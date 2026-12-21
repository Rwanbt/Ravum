# H2 — Fraîcheur d'une migration JIT

État `TESTED` partiel : PR #318, commit `2d04887`. Le watcher compile
un snapshot, recompare les sources en fin de compilation, puis recompare
après `migrate` avant de publier le candidat. Une édition injectée au
second contrôle laisse la génération et les échantillons de l'ancienne
version inchangés. Le runner n'effectue ni lecture de fichiers, ni
allocation, ni migration. Tests locaux : `snapshot_tests` 3/3,
`migrate` 6/6, `replay` 3/3, `rt_budget` 11/11, `watch_jit` 7/7.

## Fenêtre restante

Une écriture externe peut arriver après la dernière lecture et avant
l'échange de la boîte du runner. Le contrôle par relecture ne peut pas
rendre atomiques deux opérations sur des systèmes distincts (fichiers
externes et mémoire du processus). Les tests actuels ne ferment pas
cette fenêtre.

Pour un contrat vérifiable, distinguer la révision **enregistrée par
l'hôte** des octets que le système de fichiers n'a pas encore signalés.
Sur le thread éditeur, sérialiser l'enregistrement de la nouvelle
révision et l'autorisation de publier. Si l'invalidation précède la
prise atomique, retirer par échange le candidat encore en attente.
Si la prise précède l'invalidation, traiter la nouvelle révision
comme une édition suivante. Le point d'adoption reste la prise de la
boîte existante. Ne pas relire le disque ni introduire de verrou dans
le callback.

Avant d'implémenter cette transaction, il faut préserver le modèle de
propriété : retirer un candidat migré doit aussi restaurer le schéma
éditeur à celui réellement adopté, et conserver ses modules compilés
tant qu'un autre candidat les référence. Tester les deux ordres
d'échange, la migration refusée suivie d'une migration valide, et
l'absence d'allocation/libération côté runner. Les écritures externes
non observées restent une limite du watcher et non un état prouvé.