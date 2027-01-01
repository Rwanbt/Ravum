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

## Suite du 2026-12-22 — retrait d'un candidat et défauts de sûreté

État `TESTED` local, Linux x86-64, rustc 1.95.0, base `a0969f5` + diff.

### Trois défauts corrigés dans `hot.rs`

1. **Code d'un schéma exécuté sur l'état d'un autre.** Après une migration
   annulée par un retour arrière (HR-1.5), l'éditeur gardait le nouveau
   schéma comme référence. L'édition suivante était adoptée sans migration
   sur l'ancien état, plus petit : accès hors limites. Reproduit à coup sûr.
2. **`migrate` appliqué au mauvais snapshot.** Une seconde migration demandée
   avant l'adoption de la première recevait l'état du schéma d'origine.
   Reproduit à coup sûr.
3. **Code libéré pendant son exécution.** `collect` lisait la génération
   active puis la précédente ; un retour arrière entre les deux lectures les
   échange, et le code en cours d'exécution était libéré. Un plantage
   spontané a été observé une fois (noyau : `segfault ... error 14`, adresse
   d'instruction égale à l'adresse fautive). Il n'est pas réapparu en 160
   exécutions sans modification, 80 par moteur. Avec une pause de 300 µs
   ajoutée dans la fenêtre : ancien moteur 29 échecs sur 40, dont 21
   erreurs de segmentation ; moteur corrigé, même pause après sa lecture, 0
   échec sur 40. Le défaut existe dans `dev` (`be6afdb`).

### Mécanisme

- Chaque version porte l'identifiant de son schéma. Le runner le compare à
  celui de l'état courant avant d'adopter et refuse en cas d'écart ; le
  snapshot porte le schéma réellement exécuté, vérifié avant `migrate`.
- Le runner publie en un seul mot la plus ancienne génération qu'il détient.
  Elle ne décroît jamais : une lecture tardive conserve trop de code.
- `HotEngine::withdraw` reprend le candidat publié ou la migration en cours.
  L'échange atomique de la boîte ordonne retrait et adoption : retiré
  d'abord, le candidat n'est jamais vu ; adopté d'abord, il reste actif et la
  nouvelle révision devient l'édition suivante.
- Côté audio : une comparaison d'entiers et des écritures atomiques. Ni
  verrou, ni allocation, ni libération (compteurs à zéro dans le test
  concurrent).

### Limites

- `watch` n'appelait pas `withdraw` à cette date (voir la suite ci-dessous).
- Une écriture disque que l'hôte n'a pas observée reste hors du contrat.
- Les tests concurrents observent des entrelacements ; ils ne prouvent pas
  leur absence de défaut. Aucune mesure sur aarch64.
## Suite — `watch --backend jit` consomme `withdraw`

État `TESTED` local, Linux x86-64.

Après publication (`update_if`, ou `collect_migration_if` pour une migration)
et avant le point d'adoption, `watch` relit les sources. Si elles ont changé
(y compris une dépendance `path`), il retire le candidat, garde la version
active et recompile le nouvel instantané.

Tests (`watch_jit/snapshot_tests.rs`) : dépendance cassée après publication
(le candidat n'atteint jamais le runner), dépendance modifiée mais valide
(seule la dernière est exécutée), édition après publication d'une migration.
Avec le retrait désactivé, les deux nouveaux tests échouent (candidat adopté).

Limites : l'injection passe par le point d'accroche du test, dans le processus,
pas par le binaire. Une écriture après la dernière relecture reste possible
(fenêtre décrite plus haut). `watch` publie et adopte sur le même thread ;
aucun hôte du dépôt n'a encore de thread audio séparé qui consomme `withdraw`.
