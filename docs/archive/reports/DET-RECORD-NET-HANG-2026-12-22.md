# `--profile det --record` : blocage avec threads et réseau

Date : 2026-12-22. Base : `dev` `a795936` + tests de parité (`9adf3ad`, HEAD
`fd625ed`). Linux x86_64. **Statut : option A retenue par le
responsable (DEC-1223-1, 2026-12-23) et implémentée ; voir la RFC §2.4. Le
reste de ce rapport décrit l’état avant correction.**

## Reproduction

```text
C=conformance/cases/run/http-loopback-server
timeout 40 ravum-lang run --profile det --seed 0 --record s.rvlog $C
```

- Graines 0 à 5 : code 124 (arrêt par `timeout`). Le journal ne contient que
  `net::listen` et `net::local_port`.
- Sans `det` : le programme réussit (code 0).
- `--profile det` sans `--record` : refus `E-EFF-PROFILE` (conforme à DET-1).
- Rejeu du journal interrompu : `replay diverged at #2: the journal has ended`,
  code 1. Le rejeu reste fail-closed et ne bloque pas.
- Rejeu complet de ce cas : `NOT_RUN` (aucun journal complet ne peut être produit).

## Cause

L'ordonnanceur (`rv_det`, `prelude.rs`) ne rend le tour qu'aux points
`spawn`, `send`, `recv`, `join` et fin de thread. Les appels réseau bloquants
(`rv_rec::call`) s'exécutent en gardant le tour.

État des deux threads du binaire publié (`/proc/<pid>/task/*/wchan`, graines 0 à 11) :

| Graines | Thread principal | Thread serveur |
|---|---|---|
| 0, 1, 3, 7, 11 | attend le tour (`futex_do_wait`) | bloqué dans `accept` (`inet_csk_accept`) |
| 2, 4, 5, 6, 8, 9, 10 | bloqué en lecture socket (`wait_woken`) | attend le tour |

Chaque thread attend l'autre. Cela contredit DET-6 (pas d'attente infinie).

## Pourquoi aucune correction dans la RFC acceptée

Rendre le tour pendant l'appel bloquant fait revenir le thread à un instant qui
dépend du réseau réel. Or DET-15 impose de rejouer l'ordonnancement depuis la
graine seule, et le journal `ravum-rvlog-1` ne porte ni thread ni point de
reprise : deux appels identiques de deux threads sont indiscernables au rejeu.
La sortie pourrait alors différer sans divergence détectée (DET-3, DET-11).

## Options à trancher

| Option | Effet | Coût |
|---|---|---|
| A (recommandée) | Les E/S deviennent des points d'ordonnancement ; le journal enregistre le thread et l'ordre d'achèvement | Amende DET-4, DET-13, DET-15 ; format `ravum-rvlog-2` |
| B | Sous `--record`, refuser un appel réseau bloquant quand un autre thread est prêt (`panic` explicite) | Restreint DET-9 ; refuse aussi un serveur à clients externes |
| C | Chien de garde temps réel : `panic` après N secondes | N à fixer ; résultat dépendant de l'horloge ; peut tuer un serveur légitime |

Aucun test de non-régression n'est ajouté : le seul assertable aujourd'hui
serait le blocage lui-même. Le test accompagnera l'option retenue (exécution
bornée dans le temps de ce cas, enregistrement puis rejeu).
