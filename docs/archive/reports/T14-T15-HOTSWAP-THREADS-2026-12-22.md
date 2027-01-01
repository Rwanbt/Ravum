# T14/T15 — Hot swap des modules avec fils et tâches (IRS-6, sous-ensemble)

État : `TESTED` local, Linux x86-64. Aucun `PROVED`, aucun audit externe.
T14/T15 restent `PARTIAL`.

## Ce qui est accepté

Entrée sans argument (`main`, `check`, dont `watch --backend jit`) avec
`thread::spawn`/`join`, canaux, `task::block_on`/`spawn`/`timeout`. Ordre des
fils : graine 0.

Règle d'adoption : entre deux exécutions de l'entrée.

- Une exécution emprunte le `RtRunner` (`&mut`) et `poll` aussi : l'adoption
  pendant une exécution est impossible par typage.
- Tous les fils sont joints avant le retour (`std::thread::scope`), y compris
  après une panique ou une faute : aucune pile suspendue ne survit.
- Une version publiée pendant l'exécution attend. Le code des versions tenues
  par le runner n'est pas libéré.

Aucune pile ne traverse une adoption : le cas « édition qui change le type
d'une pile suspendue » ne peut pas se produire.

Correctif lié : la forme canonique d'une fonction renomme aussi les cibles de
`spawn` en slots stables. Sans cela, renommer la cible laissait l'ancien
appelant lancer l'ancien code (vérifié : le test échoue sans le correctif).

## Ce qui est refusé

- Entrées temps réel (`fn(f32)`, `fn(f64)`, `process_sample`) et UI
  (`host_call`) avec fils ou tâches : refus nommant IRS-5/IRS-6 et la
  fonction ; l'ancienne version reste active.
- Adoption pendant une exécution.

## Décision demandée au responsable

IRS-6 parle d'adopter quand tous les fils sont suspendus à un point de
commutation. Un programme qui ne rend jamais la main (boucle serveur) n'est
donc pas couvert. Le couvrir demande de choisir :

1. s'en tenir à l'adoption entre exécutions (état actuel) ;
2. permettre l'adoption au point de commutation : les piles natives gardent
   l'ancien code et ses adresses de retour, les nouveaux appels prennent la
   nouvelle table. Il faut alors définir la compatibilité de chaque pile
   suspendue (signatures et types de tous les cadres actifs, refus sinon),
   retenir les modules tant qu'une pile les référence, et dire si le mélange
   d'ancien et de nouveau code dans un même fil est admis par « le code d'un
   fil en cours n'est jamais remplacé sous lui » ;
3. transformer les fonctions suspensives en machines à états (option 2 de la
   RFC §2.3).

## Tests

`crates/ravum-lang-jit/tests/hot_threads.rs` : échange entre exécutions ;
deux versions publiées pendant que des fils sont suspendus (l'exécution finit
entièrement sur l'ancien code, puis la dernière est adoptée) ; cible de
`spawn` renommée ; apparition et disparition de fils et de tâches ; panique
dans un fil puis échange ; refus des entrées temps réel et UI.

Trois tests qui exigeaient le refus total ont été remplacés, puisque ce refus
est levé pour ces entrées : `ir_threads_rustc`, `ir_tasks_rustc`, `watch_jit`.

## Limites

- Sous `watch`, une entrée qui ne rend pas la main bloque aussi la boucle de
  surveillance, comme sans fils. Avant, un tel programme avec fils était
  refusé ; il est maintenant exécuté.
- RAM, CPU et latence (lot 5 de la RFC) : non mesurés.
- Non vérifié sur aarch64, macOS ni Windows.
