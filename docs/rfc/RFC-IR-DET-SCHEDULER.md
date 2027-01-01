# RFC-IR-DET-SCHEDULER — Threads et tâches dans l'IR, exécutés à tour de rôle

| Champ | Valeur |
|---|---|
| Identifiant | `RFC-IR-DET-SCHEDULER` (numéro d'ADR attribué seulement après acceptation) |
| Statut | **ACCEPTED** par le responsable le 2026-12-21 (DEC-1221-1 à 5, [`DECISIONS-2026-12-21.md`](../archive/decision/DECISIONS-2026-12-21.md)). Lot 1 implémenté ([rapport](../archive/reports/T14-T15-THREADS-2026-12-22.md)) ; lots 2 à 5 à faire. |
| Date | 2026-12-21 |
| Auteur | agent de développement |
| Limite 1.0 | DEC-1223-7 (2026-12-23) : remplacement entre deux exécutions seulement ; IRS-6 complet reporté en 1.1 |
| Remplace | D1b ([DECISIONS-2026-12-06](../archive/decision/DECISIONS-2026-12-06.md)), seulement si elle est acceptée. D1a et D1c sont inchangées. |
| Portée | `ravum-lang-ir` (IR, interpréteur, hôte), `ravum-lang-jit`, table hôte standard, oracles T14/T15 |
| Ne touche pas | la sémantique du langage (`concurrency.md`), la publication rustc, le profil `rt` |

## 1. Problème

Seize programmes du corpus restent refusés par l'IR (recensement de
`feat/http-request`, 147/163). Treize relèvent de la concurrence : 5
`thread::spawn`, 1 `Sender` passé à un thread, 7 `Future`. Les trois autres
sont des `extern` (D1a). D1b exclut tout thread de l'IR. Conséquence : un
programme concurrent ne peut pas bénéficier du hot swap, de la boucle
d'édition rapide ni de l'oracle à trois moteurs. T14/T15 restent `PARTIAL`
pour cette famille.

Le profil `det` ([RFC-DETERMINISTIC-PROFILE-1](RFC-DETERMINISTIC-PROFILE-1.md),
DET-4/DET-6/DET-8) définit déjà, côté publication, un ordonnanceur : un seul
thread exécute à la fois, la commutation a lieu aux points de
synchronisation, l'ordre est dérivé d'une graine, et un interblocage arrête le
programme au lieu d'attendre. DET-8 constate que l'IR « n'a ni threads ni
horloge ». Cette RFC propose de donner à l'IR **le même ordonnanceur**, et
rien de plus.

## 2. Proposition

### 2.1 Modèle

L'IR reste séquentiel : **à tout instant, un seul fil d'exécution avance**.
`thread::spawn`, les canaux, `join`, `async fn`, `.await` et `std::task`
deviennent des opérations de l'hôte, qui choisit le fil suivant. Il n'y a pas
de parallélisme réel. CONC-1.5 (aucun état mutable partagé) et CONC-2.1
(absence de course par construction) restent les garanties du langage ;
l'ordonnanceur n'en ajoute ni n'en retire.

### 2.2 Règles proposées

| ID | Règle | Niveau |
|---|---|---|
| IRS-1 | Un module IR qui utilise `thread`/`async` déclare l'ordonnanceur dans sa table hôte versionnée (D1c). Un hôte sans ordonnanceur refuse le module **avant** l'exécution (fail-closed). | MUST |
| IRS-2 | Les points de commutation sont exactement ceux de DET-4 (`spawn`, `send`, `recv`, `join`, fin de thread) et, pour les tâches, `.await` sur un futur non prêt et `yield_now`. Aucune préemption entre deux points. | MUST |
| IRS-3 | Pour une graine `k`, l'ordre choisi est **celui de la publication** `run --profile det --seed k`. La sortie octet à octet et le code de sortie des trois moteurs doivent coïncider. C'est l'oracle (§4). | MUST |
| IRS-4 | Aucun fil prêt et aucun futur réveillable : faute hôte `deadlock`, jamais une valeur inventée (DET-6, DEC-1220-1). | MUST |
| IRS-5 | `effects(rt)` refuse toujours `thread` et `async` (CONC-3.1, INV-05). Aucun travail d'ordonnancement sur le callback audio. | MUST |
| IRS-6 | Hot swap : une migration n'est adoptée que lorsque **tous** les fils sont suspendus à un point de commutation. Le code d'un fil en cours n'est jamais remplacé sous lui. Une édition qui change le type d'une pile suspendue (variables locales d'un `async fn`, état d'un thread) est refusée, et l'ancienne version reste active. | MUST |
| IRS-7 | Les E/S `net`/`http` restent celles de la table hôte. Sous l'ordonnanceur, une lecture locale non prête **rend la main** au lieu d'être déclarée interblocage. L'interblocage n'est constaté qu'à IRS-4. | MUST |
| IRS-8 | Un rapport déclare graine(s), moteur, table hôte et statut (`TESTED`). Aucun rapport ne vaut `PROVED` ni preuve d'absence d'interblocage pour d'autres graines. | MUST |

### 2.3 Implémentation envisagée

- **Interpréteur** : les cadres d'appel sont déjà des données ; un fil est une
  pile de cadres. Commuter revient à changer de pile.
- **JIT** : une pile native par fil n'est pas portable sans `unsafe` dans
  l'hôte. Deux options, à trancher en revue technique, pas ici :
  1. **Relais** : chaque fil Ravum est un thread OS, mais un jeton unique
     (mutex + variable de condition) n'en laisse avancer qu'un. C'est le
     mécanisme de `rv_det` dans la publication ; il demande peu de code et
     aucun `unsafe` nouveau. Il coûte un thread OS par fil (plafond déclaré).
  2. **Transformation en machine à états** des fonctions qui peuvent
     suspendre (comme `async` en Rust) : aucun thread OS, mais un gros
     chantier dans l'abaissement IR.

  L'option 1 est recommandée pour un premier lot, avec un plafond de fils
  (refus explicite au-delà) et la mesure RAM/CPU exigée par la mission.
- **Hôte** : file des fils prêts, canaux génériques au-delà d'`i64`, `Future`
  comme handle opaque typé (DEC-1220-1), horloge virtuelle (DET-2) pour
  `timeout`.

## 3. Lots

1. Ordonnanceur hôte + `thread::spawn`/`join`, canaux `i64` existants.
   Cibles : `thread-channel-sum`, `thread-spawn-join`, `thread-four-producers`,
   `thread-unjoined-handle-waits`, `thread-panic-ends-process`.
2. Canaux d'autres types (`Handle<T>` d'arène, tuples) :
   `arena-handle-in-message`.
3. `Future`, `task::block_on`/`spawn`/`yield_now`, E/S asynchrones et
   horloge virtuelle : les 7 cas `async-*`/`l7b-*`.
4. Serveur HTTP concurrent : `http-loopback-server`.
5. Hot swap avec fils suspendus (IRS-6), mesure de RAM, CPU et latence.

Chaque lot : tests positifs et négatifs, recensement, rapport, PR vers `dev`
sans fusion automatique.

## 4. Tests exigés

- Oracle à trois moteurs pour les graines `0..N` (`N` fixé dans le rapport) :
  publication `--profile det --seed k`, interpréteur, JIT. Même sortie, même
  code de sortie.
- Négatifs : interblocage (IRS-4) avec message identique ; hôte sans
  ordonnanceur (IRS-1) ; `rt` + `thread` refusé (IRS-5) ; plafond de fils ;
  migration refusée pendant qu'un fil est en cours (IRS-6) ; handle de
  `Future` libéré ou falsifié.
- Non-régression : les 147 programmes déjà acceptés restent identiques ;
  conformance `--verify-build` sans échec.

## 5. Alternatives écartées

- **Garder D1b** : 13 programmes restent définitivement hors IR. C'est
  cohérent, mais la boucle rapide et le hot swap ne servent alors pas aux
  programmes concurrents.
- **Threads natifs libres dans le JIT** : plus fidèle au parallélisme réel,
  mais l'interpréteur ne peut pas le reproduire (fin de l'oracle à trois
  moteurs), le hot swap sous threads concurrents demande un protocole de
  quiescence non spécifié, et il faut un runtime concurrent audité.
- **Opérations hôte de haut niveau seulement** (esprit de D6) : utile cas par
  cas, mais ne couvre pas un programme arbitraire qui utilise canaux et
  threads.

## 6. Limites assumées

- Aucun parallélisme réel dans l'IR : un programme limité par le CPU n'y
  gagne rien. La publication rustc reste la cible de performance.
- Une exécution IR montre **un** ordre par graine. Les bugs qui n'apparaissent
  que dans d'autres entrelacements, possibles hors `det` (CONC-2.7), ne sont
  pas couverts.
- Un fil qui boucle sans point de commutation bloque les autres. Le
  carburant (`DEFAULT_FUEL`/`DEFAULT_STEPS`) borne l'exécution comme
  aujourd'hui.

## 7. Questions au responsable

1. Accepter le principe (remplacement de D1b par IRS-1 à IRS-8) ?
2. Option JIT du premier lot : relais par jeton (recommandé) ou machine à
   états ?
3. Plafond de fils par programme pour le lot 1 (proposition : 256) ?
4. Ordre des lots (§3) : threads d'abord, ou `Future` d'abord ?
## 8. Décisions du responsable (2026-12-21)

1. Principe accepté : D1b remplacée par IRS-1 à IRS-8 (DEC-1221-1).
2. JIT : relais par jeton (DEC-1221-2).
3. Plafond : 256 fils (DEC-1221-3).
4. Ordre : threads, puis `Future` (DEC-1221-4). P0-A passe avant le lot 1 (DEC-1221-5).
