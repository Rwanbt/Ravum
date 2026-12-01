# T14/T15 — tableau des décisions en attente (2026-12-01)

Statut global : T14 **`PARTIAL`**, T15 **`PARTIAL`**. Aucun gate n'est `PASS`,
aucun n'est `PROVED`. Ce document ne ratifie rien : il liste, pour chaque
décision qui appartient au responsable, **ce qu'elle débloque exactement** et
ce que je ferai dès qu'elle sera prise.

Mesures de référence, sur `dev` au commit `34a4822` :

- recensement IR : **127/162** programmes `run-pass` s'abaissent
  (`cargo test -p ravum-lang-jit --test ir_refusal_census -- --ignored --nocapture`) ;
- conformance : `total=852 pass=850 fail=0 skip=2 not_run=0` ;
- oracle trois moteurs : vert sur tout programme abaissé (`ir_corpus_oracle`)
  et, pour les méthodes de texte, de bout en bout via le binaire réel.

Les 35 refus restants se répartissent ainsi — **aucun n'est un « reste à
faire » que je puisse traiter seul** :

| Cause | Programmes | Débloqué par |
|---|---|---|
| E/S hôte (`env`, `fs`, `net`, `io::read_line`, `process::exit`) | 15 | décision **UI-D30** |
| Types opaques du runtime (`Future`, `Sender`, `TcpListener`) | 11 | décision **UI-D30** (et périmètre Core 1.0) |
| `extern` (FFI) | 3 | hors périmètre, ou décision explicite |
| libm (`math::cos`, `math::pow`, `f64::powf`) | 3 | **MACH-5.4** (refus par conception) — à confirmer |
| `assert_eq` | 1 | décision **`assert_eq` A/B/C** |
| type `[f64]` (tranches) | 2 | décision de périmètre (hors liste de mission ; un essai antérieur avait fait **régresser** le recensement 125 → 118 et a été entièrement annulé) |

## 1. UI-D30 — appels hôte typés (le plus gros gain)

**Ce qui est bloqué** : 26 programmes sur 35, et surtout faire tourner
`apps/ledger` sur le moteur JIT (`main` avec `env`/`fs`, `step` avec
`thread::spawn`).

**Ce qu'il me faut** (trois questions du §66-72 de
[`HOST-CALLS-PROPOSAL-2026-11-30.md`](../design/HOST-CALLS-PROPOSAL-2026-11-30.md)) :

1. la table d'opérations est-elle le **seul** mécanisme (aucune FFI directe) ?
   — je recommande **oui** ;
2. `thread` : option 1 (aucun thread dans l'IR, opération `parallel_sum` si le
   besoin applicatif le justifie), option 2 (l'hôte gère le parallélisme,
   l'IR reste séquentiel), ou refus assumé ? — je recommande **option 1** ;
3. table déclarée **par application** ou par module ? — je recommande **par
   application** (une seule table, versionnée avec l'hôte).

**Ce que je ferai ensuite**, en lots séparés et chacun avec son oracle :

- (a) table d'opérations + `HostCall` validé (id, arité, types), erreurs en
  `Result`, refus explicites (id inconnu, mauvais type) ;
- (b) refus sous `effects(rt)` (INV-05 préservée par construction) ;
- (c) instruction IR `HostOpCall` avec incrément de version d'IR, interpréteur
  et JIT, puis **oracle trois moteurs** sur des opérations factices ;
- (d) publication `rustc` : appel d'une fonction générée par l'hôte, même
  contrat — pas de FFI ouverte ;
- (e) `ledger` sur le JIT hors `dev`, mesure du remplacement à chaud par
  fonction à l'appui.

## 2. `assert_eq` (A / B / C)

**Ce qui est bloqué** : 1 programme, et la couverture T14 des assertions
d'égalité.

- **A** : deux instructions de formatage dans l'IR (§12 formatage une seule
  fois dans le runtime partagé) — je recommande A ;
- **B** : conversion scalaire → texte dans l'IR (capacité nouvelle, plus
  large) ;
- **C** : laisser `assert_eq` hors IR (statu quo documenté).

Le texte d'`assert` est déjà conforme à STD-8.1 sur les trois moteurs
(`panic: assertion failed: <fichier>:<ligne>:<colonne>`), donc ce choix ne
rouvre pas cette question.

## 3. ADR-010

**Ce qui est bloqué** : T14 ne peut pas passer `PASS` sans ratification, quel
que soit le nombre de programmes couverts. Aucun agent ne peut signer à votre
place.

## 4. Seuil de performance UI-D9 (250 µs / 400 µs)

Une exécution sous charge a mesuré **263,5 µs** en p95 sur le chemin validé
(seuil 250 µs), sur une machine occupée ; les mesures au repos donnent
182–197 µs. Le seuil **n'a pas été élargi**. Deux options vous appartiennent :

- « machine au repos » : la mesure de référence impose une machine non
  chargée, et le dépassement sous charge est documenté comme tel ;
- marge explicite : fixer un nouveau seuil (décision chiffrée, pas un
  ajustement pour obtenir du vert).

## 5. EFF-2.7 vs MACH-5.4

Contradiction non tranchée entre deux règles du registre sur le périmètre des
effets. Tant qu'elle n'est pas tranchée, je n'ajoute **aucun** effet nouveau et
je conserve les refus existants (fail-closed).

## Ce qui reste vrai en attendant

- Aucun gate n'est `PASS` ; T14/T15 restent `PARTIAL` et le resteront tant que
  ces décisions ne sont pas prises.
- Rien n'a été affaibli pour obtenir du vert : ni test, ni seuil, ni contrat.
- Les refus restants sont **nominatifs** : l'IR nomme la fonction et la
  construction qu'il ne couvre pas, et garde l'ancienne version saine.
