# T15 — opérations hôte exécutées par le JIT (UI-D30, lot c), 2026-12-06

Statut : **`TESTED`** (lot), T15 reste **`PARTIAL`**.

## Ce qui a été fait
- `HostOpCall` est compilé par Cranelift : arguments rangés en mots dans un
  tableau de pile, un appel `rv_host_call(ctx, op, args, n)` ; `ok` et le
  message reviennent par `Ctx::scratch`/`scratch2`, la valeur en retour.
- `Compiled::run_with_host` : même contrat que l'interpréteur — table de
  l'hôte égale à celle du module **avant la première instruction**, sinon
  refus ; `run_with_output` sans hôte sur un module à hôte → refus ; un hôte
  qui renvoie un mauvais type → `fault` (nouveau code d'arrêt
  `CODE_HOST_FAULT`) ; poignée invalide → `fault`.
- Le seul `unsafe` nouveau (effacement de durée de vie du pointeur d'hôte) est
  dans le module `exec`, conformément à la règle du crate, avec son argument
  de sûreté : le pointeur n'est utilisé que pendant `run_with_host`, qui garde
  l'hôte emprunté.
- Le moteur à chaud (`HotEngine`) n'a pas encore d'hôte : il **refuse** encore
  ces modules en nommant l'opération.

## Preuves (Linux x86_64, rustc 1.95.0)
- `ravum-lang-jit/tests/host_ops_refused.rs` (5 tests) : JIT = interpréteur
  octet pour octet **et mêmes appels hôte** (texte Unicode, vecteur
  d'arguments, scalaires) ; échec de l'hôte = même valeur ; hôte menteur →
  `fault` sur les deux, rien d'imprimé ; sans hôte / table différente →
  refus, hôte jamais appelé ; moteur à chaud → refus nominatif.
- `ravum-lang-cli/tests/ir_std_host_rustc.rs` : désormais **trois moteurs**
  — `ravum-lang run`, interpréteur + `StdHost`, JIT + `StdHost` impriment les
  mêmes octets (fichiers réellement écrits et relus par chacun).
- `ir_corpus_oracle` : les programmes du corpus qui appellent l'hôte tournent
  maintenant sur interpréteur **et** JIT (répertoires séparés) et doivent
  concorder.
- Recensement 139/162 (inchangé : il mesure l'abaissement) ; conformance
  `total=852 pass=850 fail=0 skip=2 not_run=0` ; clippy `-D warnings`, `fmt`
  propres.

## Tests existants modifiés (changements attendus, exigence augmentée)
- `host_ops_refused.rs` : le refus du JIT devient une exécution vérifiée ; le
  refus reste exigé pour le moteur à chaud.
- `ir_std_host_rustc.rs` et `ir_corpus_oracle.rs` : le JIT passe d'un refus
  exigé à une exécution qui doit égaler les deux autres moteurs.

## Limites
Moteur à chaud sans hôte (édition à chaud de `ledger` : lot suivant) ; voie
`rustc` sur la même table (lot d) ; `process::exit`, `net`, `thread` refusés.
