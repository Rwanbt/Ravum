# G4.1 — Matrice des capacités d'état par mode (2026-12-26)

> Statut : `TESTED` sur le périmètre décrit, `NT` ailleurs. Aucun gate n'est
> déclaré. Une seule machine (Linux x86-64, rustc 1.95.0), une exécution.
> Base : `dev` `a2bd670`, binaire `ravum-lang` en release.

## État depuis (2026-12-26)

La matrice ci-dessous reste celle de `a2bd670` ; elle n'est pas rejouée.

- **D1** et **D2** : corrigés par la PR #384 (`dev` `20ec505`).
- **D3** : corrigé sur la branche `feat/jit-heap-state` (refus
  `E-HR-STATE-HEAP`, qui dit que `State` contient des handles de tas).
- Sur la même branche, un prototype `PROPOSED`, désactivé par défaut
  ([`RFC-JIT-HEAP-STATE`](../../rfc/RFC-JIT-HEAP-STATE.md)), garde `String` et
  `Vec` sous l'entrée `HostCall` du JIT. Sans le drapeau, les cases R de la
  colonne UI restent vraies ; les colonnes JIT (temps réel) et W-JIT ne changent
  pas. Preuve : `crates/ravum-lang-jit/tests/heap_state.rs`.

## Lecture

- **S** supporté ; **R** refusé avec diagnostic ; **P** partiel ; **D** défaut
  (voir plus bas) ; **NT** non testé ; **NA** sans objet. Aucune case n'est
  classée « expérimental » : aucun chemin de rechargement n'est derrière un
  drapeau expérimental.
- Un support dans l'IR ne vaut pas support au rechargement : chaque colonne est
  prouvée séparément.

| Colonne | Mode | Preuve |
|---|---|---|
| Publi. | publication native ordinaire (`build`), sans rechargement | M |
| Interp. | interpréteur IR (`run_dsp`), aucun rechargement | L |
| JIT | `HotEngine`, entrée `process_sample`, remplacement d'une fonction (bibliothèque) | L |
| Migr. | idem avec `fn migrate` (champ ajouté) | L |
| UI | `HotEngine`, entrée `HostCall` (bibliothèque ; pas de commande CLI propre) | L |
| Reload | `watch --reload` : édition compatible, puis édition avec `migrate` | M |
| W-JIT | `watch --backend jit` (CLI), entrée gardant un `State` hôte | T1, M |
| DSP | `build --emit dsp-block` | M |

**M** = [`g41-probes/matrix.py`](g41-probes/matrix.py), **L** =
[`g41-probes/jit_interp_probe.rs`](g41-probes/jit_interp_probe.rs) ; sorties dans
[`g41-probes/results.txt`](g41-probes/results.txt). Dans Reload, S signifie : état final identique avec et sans édition
du code de `step`, puis état conservé par `migrate`.

## Matrice

| Type d'état | Publi. | Interp. | JIT | Migr. | UI | Reload | W-JIT | DSP |
|---|---|---|---|---|---|---|---|---|
| Scalaires `f32`, `f64`, `i32`, `u32`, `bool` | S | NT¹ | NT¹ | NT¹ | NT¹ | S² | P³ (`f32`) | S |
| Autres scalaires (`i8`, `i64`, `u64`, `i128`, `char`…) | S¹ | S¹ | S¹ | S¹ | S¹ | S² | NT | R (`i64`, `u8`) |
| Struct de scalaires | S | S | S | S | S | S | NT | P⁴ |
| Enum à charges scalaires | S | S | S | S | S | S | NT | R |
| Enum avec `String` | S | P⁵ | R | NA | R | S | NT | R |
| `Option<i64>`, `Result<i64,i32>` | S | S | S | S | S | S | NT | R |
| `Option<String>`, `Result<i64,String>` | S | P⁵ | R | NA | R | S | NT | R |
| Tuple de scalaires, 1 à 6 éléments | S | S | S | S | S | S | NT | R |
| Tuple de 7 à 12 éléments | S⁶ | NT | NT | NT | NT | **D1** | NT | NT |
| Tuple de 13 éléments ou plus | **D2** | NT | NT | NT | NT | **D1** | NT | NT |
| Tuple avec `String` | S | P⁵ | R | NA | R | S | NT | R |
| Tableau de scalaires | S | S | S | S | S | S | NT | S (`[f32;N]`)⁴ |
| Tableau de structs | S | S | S | S | S | S | NT | R⁷ |
| `String` | S | S | R | NA | R | S | R | R |
| `Vec` de scalaires | S | P⁵ | R | NA | R | S | NT | R |
| `Vec<String>` | S | P⁵ | R | NA | R | S | NT | R |
| `Vec` de structs | S | P⁵ | R | NA | R | S | NT | R |
| Imbriqué (`Vec<Option<(i64,[String;2])>>`) | S | P⁵ | R | NA | R | S | NT | R |
| Récursif (`struct N { k: Vec<N> }`) | S | P⁵ | R | NA | R | S | NT | R |
| `Map<K,V>` | S | R⁸ | R⁸ | NA | R⁸ | R | NT | R |
| `Arena<T>` | S | R⁸ | R⁸ | NA | R⁸ | R | NT | R |
| Struct générique `G<T>` | S | R⁸ | R⁸ | NA | R⁸ | R | NT | R |
| Référence (`&str`) | NT | NT | NT | NA | NT | R | NT | NT |
| Handles (`JoinHandle`) | S | R⁸ | R⁸ | NA | R⁸ | R | NT | R |
| Handles (`Sender`, `Receiver`, `Channel`, `CHandle`) | NT | NT | NT | NA | NT | R | NT | NT |
| Ressources (`TcpListener`) | S | R⁸ | R⁸ | NA | R⁸ | R | NT | R |
| Ressources (`TcpStream`, `HttpRequest`) | NT | NT | NT | NA | NT | R | NT | NT |
| État partagé entre fils | NA | NA | NA | NA | NA | NA | NA | NA |
| État concurrent (entrée qui crée des fils) | NA | NT | R⁹ | NA | R⁹ | NT | NT | NT |
| Volumineux : `[i64;5000]` | S | R¹⁰ | R¹⁰ | NA | R¹⁰ | S | NT | NT |
| Volumineux : `[i128;3000]` (6000 mots) | NT | S | S | R¹¹ | S | NT | NT | NT |
| Volumineux : `[f32;20000]` | NT | NT | NT | NT | NT | NT | NT | S¹² |
| Volumineux : `String` de 27 Mo | NT | NT | NA | NA | NA | S¹³ | NA | NA |

Il n'existe pas de type de partage (`Arc`, `Mutex`) dans le langage.

1. `Interp.`/`JIT`/`UI` sont prouvés sur `i64` et sur le 7-tuple
   `(i8,u64,i128,f32,f64,bool,char)` ; les cinq scalaires de la première ligne
   n'y sont pas sondés un à un, hors champ compteur `i32`.
2. Chaque scalaire sondé seul : démarrage, un événement et forme canonique (M,
   « single types »). L'édition à chaud est prouvée pour `i64` et pour des
   structs/tableaux, pas pour chaque scalaire.
3. T1 : `watch_jit_drives_a_dsp_block_and_refuses_a_state_schema_change`,
   `watch_jit_migrates_a_wider_state_with_migrate`
   (`crates/ravum-lang-cli/tests/watch_jit.rs`), états à champs `f32` seuls.
4. La construction est sondée (M). Le remplacement à chaud du bloc est testé
   pour des champs `f32`, des tableaux de `f32`, un struct imbriqué et un `u32`
   (`dsp_block.rs`, `dsp3_block.rs`, `opaque_dsp_block.rs`) ; `i32`, `f64` et
   `bool` à chaud : NT. Le refus de `i64` et `u8` suit DSP-1.7.
5. L'interpréteur exécute deux appels avec ce `State`, sans relire le contenu du
   tas entre deux appels. La relecture n'est prouvée que pour `String` (L,
   `interpreter_reads_heap_state_across_calls`).
6. Vérifié à 12 éléments dans un champ de struct ; le cas 7 à 11 n'est pas sondé
   séparément.
7. Refusé par `E-DSP-STATE-TYPE` sur un tableau de structs à champ `i64` ; un
   tableau de structs `f32` n'est pas sondé.
8. Refus à l'abaissement IR (`` `State` has no canonical schema ``), sans code de
   diagnostic ; le module entier n'est pas abaissé.
9. `hot_threads.rs` : `a_real_time_entry_refuses_threads_and_keeps_its_version`,
   `a_ui_host_call_entry_refuses_threads`. Les fils sous entrée sans `State`
   (`main`) sont supportés par le même fichier.
10. `aggregate with more than 4096 scalars` (abaissement IR).
11. `state larger than 4096 words cannot be migrated` ; l'édition sans
    `migrate` passe.
12. Construit ; la migration à chaud au-delà de 64 Kio est refusée (DSP-1.9,
    `a_live_migration_is_accepted_at_64_kib_and_refused_one_sample_past_it`).
13. Trois événements de 9 Mo, une édition, état de 27 000 007 octets conservé.
    La limite HR-2.4 porte sur la ligne d'événement, pas sur l'état.

## Tests existants relancés

Tous verts sur ce SHA (release) : `ravum-lang-jit` `dsp_hot` 5, `hot_swap` 6,
`migrate` 12, `host_call` 11, `hot_threads` 7 ; `ravum-lang-cli` `hot_reload` 8,
`watch_jit` 12, `dsp_block` 5, `dsp3_block` 9, `opaque_dsp_block` 7 ;
`ravum-lang-codegen` `emit_constructs` 43. Les tests CLI écrivent leurs paquets
dans le répertoire temporaire : avec un quota `/tmp` atteint, ils échouent en
`QuotaExceeded` (relancés avec un autre `TMPDIR`).

## Défauts trouvés (non corrigés ici)

### D1 — `watch --reload` échoue dans `rustc` pour un tuple de plus de 6 éléments

`check --reload` accepte (HR-1.6 n'impose pas de limite), puis :

```rust
struct State { v: (i64,i64,i64,i64,i64,i64,i64) }
fn init() -> State effects() { State { v: (1,1,1,1,1,1,1) } }
fn step(state: State, line: String) -> State effects() { state }
fn main() -> () effects() { }
```

`ravum-lang watch --reload` sort avec le code 1 et
`error[E0277]: the trait bound (...): RvCanon is not satisfied`. Cause :
`rv_canon_tuple!` s'arrête à 6 (`crates/ravum-lang-codegen/src/prelude.rs`).

### D2 — Un tuple de 13 éléments dans un struct passe `check`, échoue à `build`

Indépendant du rechargement :

```rust
struct S { v: (i64,i64,i64,i64,i64,i64,i64,i64,i64,i64,i64,i64,i64) }
fn main() -> () effects() {
    let _s: S = S { v: (1,1,1,1,1,1,1,1,1,1,1,1,1) };
}
```

`check` : 0 erreur ; `build` : `error[E0277]` de `rustc` (`Debug` non implémenté
par la bibliothèque Rust au-delà de 12). Il faut soit une limite diagnostiquée
par le vérificateur (changement de spécification), soit une génération qui ne
dépend pas des dérivations.

### D3 — Message de refus JIT trompeur

```text
[ravum] refused: entry `process_sample: host-owned `State` contains a run-heap handle` changed signature; no version active
```

La signature n'a pas changé : `Refusal::EntrySignature` sert aussi à l'état avec
tas et s'affiche « changed signature » (`crates/ravum-lang-jit/src/hot.rs`). Pas
de code stable.

## Observation (sans effet observable démontré)

Avec `Result<i64,i32>`, les mots d'état bruts après `Err(3)` en entrée
`process_sample` ne valent pas `3` mais `3` plus un résidu dans les 32 bits
de bourrage, variable d'une exécution à l'autre (`132538395787267`, puis
`140054588555267`). Le langage ne les lit pas et `replay` compare les
sorties, pas les mots ; à traiter avant toute comparaison ou empreinte d'état
octet par octet.

## Lacunes à traiter en premier

1. **D1** : petit correctif (arités 7 à 12) et refus diagnostiqué au-delà.
2. **D2** : publication native qui échoue après un `check` propre.
3. **D3** et les refus sans code (notes 8, 10, 11) : diagnostics exploitables.
4. **État avec tas sous JIT et UI** (`String`, `Vec`, `Option<String>`…) : le
   plus grand écart avec `watch --reload` (G4.4).
5. Couverture manquante : `watch --backend jit` en CLI n'a de preuve que pour des
   états `f32` ; `migrate` JIT sur tableaux et enums n'est prouvé que par la
   sonde L ; DSP à chaud avec `i32`, `f64`, `bool`.

## Reproduction

```sh
cargo build --release -p ravum-lang-cli
RAVUM=$PWD/target/release/ravum-lang G41_WORK=<répertoire> \
  python3 docs/archive/reports/g41-probes/matrix.py
cp docs/archive/reports/g41-probes/jit_interp_probe.rs crates/ravum-lang-jit/tests/
G41_DIR=<répertoire>/jit cargo test --release -p ravum-lang-jit \
  --test jit_interp_probe -- --nocapture
```

La sonde bibliothèque est à retirer de `tests/` après usage.