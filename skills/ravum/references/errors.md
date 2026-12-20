# Diagnostics fréquents et correction

<!-- GÉNÉRÉ par `python tools/gen_error_table.py` : ne pas éditer à la main.
     Source des causes : `spec/language/diagnostics.md` §3 ; corrections :
     `skills/ravum/references/error_fixes.json`. -->

Cherchez le code affiché par `ravum-lang check` (champ `code` en `--json`).
Chaque ligne a un exemple qui émet le code (`seen.rv`) et sa correction
(`write.rv`), compilés en CI par
`crates/ravum-lang-cli/tests/skill_error_examples.rs`. Le registre complet est
`spec/language/diagnostics.md` §3.

| Vu | Cause | Écrire |
|---|---|---|
| `E-UNSUPPORTED-MACRO` (parse) | `nom!(...)` / `macro_rules!` | `io::println("…")` avec `use std::io;` : pas de macro. [exemple](examples/E-UNSUPPORTED-MACRO/write.rv) |
| `E-RES-UNKNOWN` (resolve) | nom, module, fonction, méthode, champ de module, variante non qualifiée d'un enum utilisateur, `str` seul, `io.println` (point), méthode (builtin ou utilisateur) nommée sans appel (`p.m` au lieu de `p.m()`) | Chemin avec `::` : `io::println`, pas `io.println`. [exemple](examples/E-RES-UNKNOWN/write.rv) |
| `E-UNSUPPORTED-CLOSURE` (parse) | `\|x\| e` | Une fonction nommée, ou une boucle `for` à la place de l'adaptateur. [exemple](examples/E-UNSUPPORTED-CLOSURE/write.rv) |
| `E-UNSUPPORTED-TRAIT` (parse) | `trait`, borne `T: X`, `dyn T` | Méthodes inhérentes (`impl S { … }`) ou un `enum` des variantes ; pas de trait. [exemple](examples/E-UNSUPPORTED-TRAIT/write.rv) |
| `E-UNSUPPORTED-ATTR` (parse) | attribut `#[...]` / `#![...]` | Retirer l'attribut ; `test fn nom()` pour un test. [exemple](examples/E-UNSUPPORTED-ATTR/write.rv) |
| `E-UNSUPPORTED-TUPLE-STRUCT` (parse) | struct tuple (`struct S(...)`) refusée | Struct à champs nommés : `struct Meters { value: f64 }`. [exemple](examples/E-UNSUPPORTED-TUPLE-STRUCT/write.rv) |
| `E-TYP-IF-NO-ELSE` (types) | `if` sans `else` utilisé en valeur | Donner un `else` à tout `if` utilisé comme valeur. [exemple](examples/E-TYP-IF-NO-ELSE/write.rv) |
| `E-TYP-MISMATCH` (types) | types incompatibles (opérandes, branches, arguments, retour, affectation) | Conversion explicite `as` : pas de promotion implicite entre entiers. [exemple](examples/E-TYP-MISMATCH/write.rv) |
| `E-TYP-NONEXHAUSTIVE` (types) | `match` non exhaustif (enum, `bool`, `Option`, `Result`) | Couvrir chaque variante, ou finir par `_ =>`. [exemple](examples/E-TYP-NONEXHAUSTIVE/write.rv) |
| `E-TYP-EQ` (types) | `==`/`!=` sur un type non comparable (agrégat, `Option`, `Result`, `T`), `assert_eq` invalide | Comparer par `match`/`is_some()` : `==` ne vaut que sur les scalaires et le texte. [exemple](examples/E-TYP-EQ/write.rv) |
| `E-OWN-USE-AFTER-MOVE` (ownership) | usage d'une place déplacée | Emprunter (`&s`) au lieu de déplacer, ou `.clone()` explicite. [exemple](examples/E-OWN-USE-AFTER-MOVE/write.rv) |
| `E-OWN-IMMUTABLE` (ownership) | affectation d'une place immuable (méthode `&mut self` sur temporaire incluse) | Déclarer `let mut` la place modifiée. [exemple](examples/E-OWN-IMMUTABLE/write.rv) |
| `E-OWN-REF-ESCAPE` (ownership) | référence stockée, retournée, mise en champ/collection | Rendre une valeur possédée (`String`), pas une référence : pas de durées de vie. [exemple](examples/E-OWN-REF-ESCAPE/write.rv) |
| `E-EFF-UNDECLARED` (effects) | effet inféré absent de la déclaration majorante | Ajouter l'effet manquant à `effects(...)`, ou ôter `effects(...)` pour l'inférence. [exemple](examples/E-EFF-UNDECLARED/write.rv) |
| `E-EFF-PROFILE` (effects, `--profile pure`) | effet interdit par le profil `pure` ou `rt` | Sous `--profile pure`, garder l'entrée sans effet : calcul seul, aucun `io`/`alloc`/`assert`. [exemple](examples/E-EFF-PROFILE/write.rv) |
| `E-CON-EFFECT` (effects) | une clause `requires`/`ensures`/`invariant` a un effet (CON-2) | Une clause ne lit que des valeurs pures ; sortir l'effet de la clause. [exemple](examples/E-CON-EFFECT/write.rv) |
| `E-CON-NONCOPY` (types) | une clause lit un paramètre ou un `result` non `Copy` (CON-3) | Les clauses ne lisent que des `Copy` : passer la longueur, pas la `String`. [exemple](examples/E-CON-NONCOPY/write.rv) |
| `W-OWN-UNUSED-VARIABLE` (ownership) | variable liée jamais utilisée (y compris `mut` inutile), sauf un nom commençant par `_` (DIAG-1.9) | Utiliser la variable, ou la préfixer par `_`. [exemple](examples/W-OWN-UNUSED-VARIABLE/write.rv) |
