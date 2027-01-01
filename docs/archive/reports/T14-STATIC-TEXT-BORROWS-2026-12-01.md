# T14/T15 — emprunts de texte dans un `Vec` et emprunt d'emprunt (2026-12-01)

Statut : **`TESTED`** sur cette machine et ce commit seulement. T14/T15 restent
`PARTIAL` ; aucun gate n'est `PASS`, aucun n'est `PROVED`.

## Ce qui change

Un emprunt de texte (`&str`, `&String`, `&Vec<T>`) est **un seul mot** dans
l'IR (`Ty::Obj`), pas une adresse. Deux endroits de l'abaissement traitaient
pourtant ce mot comme une adresse, ce qui faisait refuser — ou produisait un
module invalide pour — un programme pourtant accepté par le vérificateur.
Aucune instruction, aucun type et aucune version d'IR ne changent : le
correctif ne touche que `crates/ravum-lang-ir/src/lower.rs`.

1. **`vec_elem`** refusait tout `Vec` d'éléments empruntés
   (`Vec` of aggregates or references) alors que l'élément est un mot de tas.
   Il accepte désormais un élément emprunté dont le mot n'est ni `Ptr` ni large
   (`Vec<&str>`, `Vec<&String>`), et refuse toujours un emprunt vers la mémoire
   (`Vec` of references to memory).
2. **`place`, arm `Unary::Deref`** : `*y` où `y: &&str` construisait
   `Place::Mem { addr: <handle> }` — un chargement à travers le handle.
   Un mot-handle n'est jamais une adresse : le déréférencement rend le mot
   lui-même.
Les deux correctifs sont indépendants : le premier débloque `Vec<&str>` et
`Vec<&String>`, le second `match &s { y => *y }` (et `match &mut m`).

## Preuves (toutes exécutées sur ce commit)

| Commande | Résultat |
|---|---|
| `cargo test -p ravum-lang-jit --test ir_refusal_census -- --ignored --nocapture` | `lowered 127/162` (avant : `126/162`) |
| `cargo test -p ravum-lang-jit --test ir_corpus_oracle` | ok (interpréteur = JIT = sortie attendue de la voie `rustc`) |
| `cargo test -p ravum-lang-ir -p ravum-lang-jit -p ravum-lang-cli` | toutes les suites vertes, aucun échec |
| `cargo run -p ravum-conformance -- run --toolchain <target>/debug/ravum-lang` | `total=852 pass=850 fail=0 skip=2 not_run=0` |
| `cargo clippy -p ravum-lang-ir -p ravum-lang-jit -p ravum-lang-cli --all-targets -- -D warnings` | propre |
| `cargo test -p ravum-lang-jit --test static_text_borrows` | 3/3 |

Le programme du corpus qui motivait le lot,
`conformance/cases/run/static-text-through-bounded-binding`, s'abaisse
désormais et imprime `a\nb\nx\nlit\n` comme la voie `rustc` (via
`ir_corpus_oracle`).

## Tests ajoutés — `crates/ravum-lang-jit/tests/static_text_borrows.rs`

1. `static_text_borrows_agree_with_the_interpreter` (positif) : payload d'enum
   `T::A(&str)`, `Vec<&str>` construit par `push`, `for` sur `&Vec<&str>`,
   indexation par fonction (`&Vec<&str>`, `usize`), `match &s { y => *y }` sur
   `&str`, `match &mut m { z => *z }`, `Vec<&str>` vide, `Vec<&String>` —
   interpréteur et JIT donnent **octet pour octet** la sortie attendue
   (`a b x y lit mut none borrowed`).
2. `no_instruction_addresses_a_handle` (adversarial, structurel) : dans tout le
   module, aucun `Load`/`Store` ne peut prendre un local `Obj` comme adresse —
   c'est exactement l'invariant que `Module::validate` refuse ; le test vérifie
   aussi que les éléments sont bien poussés comme des mots (`VecPush` depuis un
   local `Obj`).
3. `out_of_range_index_traps` (négatif) : un index hors bornes sur un
   `Vec<&str>` déclenche `index out of bounds` dans les deux moteurs — jamais un
   handle errant, jamais un silence.

## Limites et ce qui reste refusé

- `Vec<&i64>` (emprunt vers la mémoire) est refusé **par le vérificateur**
  (`E-RES-UNKNOWN`), donc le refus IR correspondant est une garde défensive,
  pas un chemin atteignable depuis une source acceptée.
- `Vec<&str>::clone()` est refusé par le vérificateur (`E-RES-UNKNOWN`, « clone
  the value it points to ») : ce n'est pas couvert par ce lot.
- La version d'IR reste **1.17** : aucune instruction ajoutée, donc aucune
  migration de module.
- Le recensement passe de **126 à 127/162** ; les 35 refus restants sont ceux
  du registre (E/S hôte par conception, libm, `extern`, types opaques du
  runtime, `assert_eq` en attente de décision, `[f64]`).
- Rien ici ne modifie un seuil, un contrat ni un test existant.
