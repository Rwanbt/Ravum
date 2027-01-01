# Ravum Core 1.0 — Table exhaustive des fonctionnalités refusées (`UNSUPPORTED`)

> **Statut : DRAFT — CANDIDATE, non ratifiée.**
> **Version : `core-1.0-draft.1`** · **Date : 2026-11-09** · **Portée : Ravum Core 1.0** · **Base : `dev` @ `5408d9b`** · **Source de conception : `docs/architecture/RAVUM-CORE-DESIGN.md` §5 (liste explicite), §3 (surface).**
>
> Ce document est une **candidate**. Il **ne ratifie aucun ADR**. Aucune implémentation n'est revendiquée (`NOT_IMPLEMENTED`).
> Règle directrice : **aucune fonctionnalité n'est refusée en silence**. Chaque ligne a un code de diagnostic (ou une absence explicite de commande/API), une phase de détection, et une alternative en Core 1.0. Les codes sont ceux de [`diagnostics.md`](diagnostics.md) ; un code `reserved` est marqué `(R)`.

## 1. Pourquoi une table exhaustive

Le design §5 énumère les limites de l'itération. Une liste en prose se perd dans l'implémentation : un backend peut accepter « par accident » une forme non prévue. Cette table est la **liste de fermeture** : elle est référencée par [`features.md`](features.md) et par la conformance négative (T4). Tout test de refus doit citer une ligne de cette table.

| ID | Règle | Niveau |
|---|---|---|
| UNS-0.1 | Toute fonctionnalité absente de la surface Core 1.0 **MUST** figurer ici ou être `E-RES-UNKNOWN` par absence d'API. | MUST |
| UNS-0.2 | Une forme refusée **MUST** produire un diagnostic, jamais un comportement de secours, une inférence silencieuse, ni une exécution partielle. | MUST |
| UNS-0.3 | Une fonctionnalité listée ici **MUST NOT** être acceptée par le backend « parce que `rustc` l'accepte ». Le checker est l'autorité (design §1). | MUST |
| UNS-0.4 | Le message du diagnostic **MUST** nommer la fonctionnalité et renvoyer à ce document (au moins par le code). | SHOULD |

## 2. Items, types et déclarations

| Fonctionnalité | Forme refusée | Code | Phase | Alternative Core 1.0 |
|---|---|---|---|---|
| Traits | `trait T { ... }` | `E-UNSUPPORTED-TRAIT` | parse | `struct`/`enum` + `impl` inhérent |
| Bornes de type | `fn f<T: Ord>(...)` | `E-UNSUPPORTED-BOUNDS` | parse | génériques sans bornes |
| `where` | `fn f<T>(...) where T: X` | `E-UNSUPPORTED-WHERE` | parse | aucune |
| Identifiants Unicode | `let café = 1;` | `E-UNSUPPORTED-IDENT` | lex | identifiant ASCII (LEX-4.2) ; l'Unicode reste permis dans les littéraux (§8) |
| `impl Trait` | `fn f() -> impl T` | `E-UNSUPPORTED-IMPL-TRAIT` | parse | type concret ou générique |
| Objets-trait | `Box<dyn T>`, `dyn T` | `E-RES-UNKNOWN` (`dyn` est un identifiant valide, Q-LEX-1) | types | enum fermé |
| HRTB | `for<'a> fn(...)` | `E-UNSUPPORTED-TRAIT` | parse | aucune |
| GAT / types associés | `type Item;` | `E-UNSUPPORTED-TRAIT` | parse | aucune |
| `impl Drop` | `impl Drop for T { fn drop(...) }` | `E-UNSUPPORTED-DROP-IMPL` (R) | parse | destruction structurelle ; `drop(x)` |
| `static` | `static X: i32 = 1;` | `E-UNSUPPORTED-STATIC` | parse | `const` |
| Alias de type | `type A = B;` | `E-UNSUPPORTED-TYPE-ALIAS` | parse | répéter le type (`type` est réservé) |
| `union` | `union U { ... }` | `E-PARSE-EXPECTED` | parse | `struct` + `enum` |
| Const generics | `struct A<const N: usize>` | `E-PARSE-EXPECTED` | parse | tableau `[T; N]` littéral |
| Variadiques | `fn f(x: i32, ...)` | `E-PARSE-EXPECTED` | parse | `Vec<T>` explicite |
| Paramètres de type par défaut | `struct S<T = i32>` | `E-PARSE-EXPECTED` | parse | explicite à chaque usage |
| `#[...]`, `#![...]` | attributs, `derive`, `repr`, `allow` | `E-UNSUPPORTED-ATTR` | parse | aucune (pas de métadonnées) |
| Macros déclaratives | `macro_rules! m { ... }` | `E-UNSUPPORTED-MACRO` | parse | fonction |
| Macros procédurales | `#[proc_macro]` | `E-UNSUPPORTED-MACRO` | parse | aucune |
| Invocations de macro | `println!(...)`, `vec![...]` | `E-UNSUPPORTED-MACRO` | parse | fonctions `std` |
| `impl` sur type étranger | `impl i32 { ... }` | `E-RES-IMPL-SELF-TYPE` | resolve | fonction libre |
| Types récursifs infinis | `struct N { next: Option<N> }`, `struct N<T> { kids: Vec<N<Vec<T>>> }` (TYP-10.9), `fn f<T>(x: T) { f(Some(x)) }` (TYP-11.8) | `E-TYP-RECURSIVE` | types | `Vec<T>` (indirection interne) |
| `str` seul | `fn f(s: str)` | `E-RES-UNKNOWN` | resolve | `&str` |
| `Box<T>`, `Rc<T>`, `Cell<T>` | toute utilisation | `E-RES-UNKNOWN` | resolve | `String`/`Vec`/types nominaux |
| Type `!` nommé en retour non divergent | `fn f() -> !` avec corps qui termine | `E-TYP-RETURN` | types | `!` réservé à `exit`/`panic` |

```rv
// NÉGATIF (cumul) — E-UNSUPPORTED-TRAIT, E-UNSUPPORTED-WHERE, E-UNSUPPORTED-ATTR
trait Affichable { fn affiche(&self) -> String; }
fn f<T>(x: T) -> T where T: Affichable { return x; }
#[derive(Debug)]
struct P { x: i32 }
```

## 3. Instructions et expressions

| Fonctionnalité | Forme refusée | Code | Phase | Alternative Core 1.0 |
|---|---|---|---|---|
| Closures | `|x| x + 1` | `E-UNSUPPORTED-CLOSURE` | parse | fonction nommée ; pas de capture |
| `move` | `move |x| ...`, item `move` | `E-UNSUPPORTED-MOVE` | parse | aucune |
| bloc `async`, méthode `async` | `async { }`, `impl S { async fn f(self) }` | `E-UNSUPPORTED-ASYNC` | parse | `async fn` libre et `.await` acceptés depuis D-19-9 |
| `unsafe fn` | `unsafe fn f() {}` | `E-UNSUPPORTED-UNSAFE` | parse | bloc `unsafe { }` + `extern "C"` |
| Pointeurs bruts | `*const T`, `*mut T`, `&raw` | `E-UNSUPPORTED-UNSAFE` | parse | références `&T`/`&mut T` |
| Décalage de pointeur | `ptr.offset(n)` | `E-RES-UNKNOWN` | resolve | indexation |
| `transmute` | `transmute(a)`, `as` interdit entre agrégats | `E-TYP-CAST` | types | aucune |
| `extern "C" fn` avec corps | `extern "C" fn f() {}` | `E-UNSUPPORTED-EXTERN` | parse | `extern "C" { ... }` |
| ABI non-C | `extern "system"`, `extern "Rust"` | `E-UNSUPPORTED-ABI` | parse | `extern "C"` |
| FFI composée | `fn f(s: String, r: &str)` dans `extern` | `E-FFI-TYPE` | resolve | primitives FFI-sûres |
| `#[no_mangle]`, `#[link]` | attributs FFI | `E-UNSUPPORTED-ATTR` | parse | aucune |
| Ranges hors `for` | `let r = 0..n;`, `..=`, `&v[1..2]`, `..base` | `E-UNSUPPORTED-RANGE` | parse | `for i in a..b` uniquement |

| `break` avec valeur | `break e;` | `E-PARSE-EXPECTED` | parse | `loop` + variable mutable |
| Étiquettes de boucle | `'outer: loop {}`, `break 'outer;` | `E-UNSUPPORTED-TOKEN` | parse | sortie par condition / `return` |
| Turbofish | `f::<i32>(x)`, `Vec::<i32>::new()` | `E-PARSE-UNEXPECTED` | parse | annotation `let v: Vec<i32>` |
| Shorthand de champ en expression | `P { x }` (expression) | `E-PARSE-EXPECTED` | parse | `P { x: x }` |
| Mise à jour de struct | `P { x: 1, ..old }` | `E-UNSUPPORTED-RANGE` | parse | affecter les champs |
| Pattern de `let` | `let (a, b) = t;` | `E-PARSE-EXPECTED` | parse | `match` |
| Pattern de paramètre | `fn f((a, b): (i32, i32))` | `E-PARSE-EXPECTED` | parse | paramètres séparés / `match` |
| UFCS | `Type::methode(recv, ...)` | `E-RES-UNKNOWN` (EXPR-7.8) | resolve | `recv.methode(...)` |
| Appel de module avec point | `io.println("x")` | `E-RES-UNKNOWN` | resolve | `io::println("x")` |
| `+` sur `String` | `a + b` (texte) | `E-TYP-EQ`/`E-TYP-MISMATCH` | types | `push_str` |
| Surcharge d'opérateurs | `impl Add for T` | `E-UNSUPPORTED-TRAIT` | parse | méthodes nommées |
| Cast de conversion texte | `s as i64`, `x as String` | `E-TYP-CAST` | types | `std::string::parse_*`, `to_string` |
| Indexation de `String` | `s[0]` | `E-TYP-INDEX` | types | `lines`, `contains`, `as_str` |

```rv
// NÉGATIF (cumul) — E-UNSUPPORTED-RANGE, E-RES-UNKNOWN (point)
fn f(v: Vec<i32>) {
    let r = 0..3;
    let mut n = 1;
    n += 1; // les affectations composées sont supportées (EXPR-9.4)
    io.println("x");
}
```

## 4. Patterns et exhaustivité

| Fonctionnalité | Forme refusée | Code | Phase | Alternative Core 1.0 |
|---|---|---|---|---|
| Pattern de référence | `ref x`, `&x` en pattern | `E-UNSUPPORTED-TOKEN` | parse | capture par valeur (`match` consomme) |
| Pattern ou | `1 | 2 => ...` | `E-UNSUPPORTED-TOKEN` | parse | deux bras |
| Garde de pattern | `n if n > 0 => ...` | `E-UNSUPPORTED-TOKEN` | parse | `if` dans le corps |
| `@` (binding) | `x @ 1..=5` | `E-LEX-CHAR` + `E-PARSE-EXPECTED` ([`grammar.md`](grammar.md) G-6.23) | lex/parse | bras séparés |
| Pattern de plage | `1..=5 => ...` | `E-UNSUPPORTED-RANGE-PAT` | parse | `_` + `if` |
| Pattern de struct | `Point { x, y }` | `E-PARSE-EXPECTED` | parse | accès de champ / méthode |
| Reste de tuple | `(a, ..)` | `E-UNSUPPORTED-REST-PAT` | parse | tuple complet |
| `match` sur `String` | `match s { "a" => ... }` avec `s: String` | `E-TYP-EQ` | types | `match s.as_str()` |

> Les patterns de **littéraux flottants** sont **acceptés** (sémantique `==`, `NaN` ne correspond jamais ; `-0.0` correspond à `0.0`). Voir [`grammar.md`](grammar.md) G-6.36.

## 5. Effets, concurrence, temps réel

| Fonctionnalité | Forme refusée | Code | Phase | Alternative Core 1.0 |
|---|---|---|---|---|
| Réseau hors TCP texte | UDP, TLS (`https://`), HTTP/2, keep-alive, octets bruts | `E-RES-UNKNOWN` (ou `Err` à l'exécution pour `https://`) | resolve | `std::net` TCP texte bloquant et `std::http` HTTP/1.1 en clair ([`stdlib.md`](stdlib.md) §17, §19) ; délais : `net::connect_timeout`, `net::set_timeout`, `task::timeout` (STD-17.10) |
| Atomiques | `AtomicUsize`, `Ordering::*` | `E-RES-UNKNOWN` | resolve | canaux `std::sync` ([`stdlib.md`](stdlib.md) §18) |
| Synchronisation | `Mutex`, `RwLock`, `Condvar`, `Arc` | `E-RES-UNKNOWN` | resolve | canaux `std::sync` ([`stdlib.md`](stdlib.md) §18) |
| Closure dans `spawn` | `thread::spawn(\|\| ...)` | `E-UNSUPPORTED-CLOSURE` | parse | `thread::spawn(fonction, argument)` |
| Annulation / attente bornée d'un canal | `select`, `recv_timeout` | `E-RES-UNKNOWN` | resolve | `task::timeout` pour les opérations asynchrones ; aucune pour `sync::recv` |
| Hard-RT certifié | profil `hard_rt`, WCET | `E-PARSE-EXPECTED` (profil inconnu → exit `2`) | CLI | `rt` **expérimental**, non certifié |
| Thread audio / callback | API hôte, `process` audio | `E-RES-UNKNOWN` | resolve | hors périmètre |
| Remplacement à chaud pendant une exécution | adoption d'une édition tant que le programme ne rend pas la main (boucle sans fin) | l'ancienne version continue (DEC-1223-7) | outil (`watch --backend jit`) | `watch --reload` ([`reload.md`](reload.md)) pour les programmes à `State`/`step` |
| Chargement de module par le programme | API de plugin, `dlopen` | `E-RES-UNKNOWN` | resolve | dépendances `path` |
| Profil `total` / terminaison garantie | `@total`, preuve de variant | `E-UNSUPPORTED-ATTR` | parse | aucune garantie |

> Le groupe d'effet `rt` est **déclarable** mais sans sémantique ([`effects.md`](effects.md) EFF-1.1, Q-EFF-3) : il ne certifie rien.

## 6. Modules, packages, écosystème

| Fonctionnalité | Forme refusée | Code | Phase | Alternative Core 1.0 |
|---|---|---|---|---|
| Import glob | `use a::*;` | `E-UNSUPPORTED-TOKEN` | parse | imports nommés |
| Alias d'import | `use a as b;` | `E-UNSUPPORTED-TOKEN` | parse | nom d'origine |
| Ré-export | `pub use ...;` | `E-UNSUPPORTED-TOKEN` | parse | `pub` sur l'item d'origine |
| Import de variante | `use Option::Some;` | `E-RES-UNKNOWN` | resolve | qualifier à l'usage |
| Import groupé | `use std::io::{print, println};` | `E-PARSE-UNEXPECTED` | parse | un `use` par nom/module |
| `extern crate` | `extern crate foo;` | `E-UNSUPPORTED-EXTERN` | parse | `use foo::...` |
| Bibliothèque du même package | binaire important `src/lib.rv` | `E-MOD-BOTH-ROOTS` (les deux racines sont refusées) ; `E-RES-UNKNOWN` si le module importé n'existe pas | modules/resolve | deux packages, ou dépendance locale |
| Dépendance distante | `git`, `registry`, `version` seule | `E-MOD-DEPENDENCY` (R) | modules | `path` local |
| Registre public de packages | publication, téléchargement | `UNSUPPORTED` (aucune commande) | CLI | chemins locaux |
| Plages de versions | `^1.2`, `~1`, `>=1` | `E-MOD-DEPENDENCY` (R) | modules | version exacte, chemin |
| Multi-version d'un package | deux versions du même nom | `E-MOD-DEPENDENCY` (R) | modules | une seule version |
| Build script | `build.rs`, `[build]` | `E-MOD-BUILD-SCRIPT` (R) | modules | aucune exécution à l'import |
| Plugins de compilateur | extension du compilateur | `E-UNSUPPORTED-MACRO` | parse | aucune |
| Liens symboliques | dépendance/module via symlink | `E-MOD-PATH` | modules | chemin réel |
| Noms réservés Windows | `CON`, `NUL`, `COM1`… dans un chemin | `E-MOD-RESERVED-NAME` | modules | nom de chemin portable |
| Chemins absolus | `path = "C:\\x"` | `E-MOD-PATH-ESCAPE` | modules | chemin relatif au manifeste |

## 7. Plateformes et outillage

| Fonctionnalité | Forme refusée / état | Manifestation | Alternative Core 1.0 |
|---|---|---|---|
| WASM navigateur / composant | cible `wasm32-unknown-unknown`, export WASM, bindings JS | `UNSUPPORTED` (cible refusée par le CLI, exit 2) | natif ; `wasm32-wasip1` supporté séparément (`build`/`run` via Node WASI) |
| GPU / accélérateurs | kernels, `gpu` effect | `UNSUPPORTED` (design §5) | CPU |
| Mobile | cibles iOS/Android | `UNSUPPORTED` | desktop |
| Embarqué / `no_std` | runtime absent | `UNSUPPORTED` (design §5) | runtime `std` |
| Hard-RT certifié | WCET, plateforme qualifiée | `UNSUPPORTED` | `rt` expérimental |
| LSP complet (au-delà du sous-ensemble) | code actions, sémantique de tokens, signature help, workspace edits | non implémentés ; le serveur `lsp` existe (LSP 3.17 : cycle de vie, diagnostics, hover, définition, références, rename, complétion, symboles, formatage) | `check --json` pour l'analyse hors LSP |
| IR propre (`--emit-ir`) | IR stable et contractuelle | non exposée : `--emit-ir` imprime un dump de faits de typage de débogage, non stable (ABI-4.9) | `--emit-rust` pour l'audit du code généré |
| Débogueur intégré | DAP, breakpoints | `UNSUPPORTED` | journaux |
| Formateur configurable | options `fmt` | partiel (LF + indentation) | `fmt` par défaut |
| Couverture / profilage | instrumentation | `UNSUPPORTED` | mesures externes |
| Télémétrie réseau | envoi de données | `UNSUPPORTED` (privacy by default) | aucune |
| Publication / signature | releases, checksums | hors périmètre spec | — |
| Binaire auto-hébergé | compilateur en Ravum | non prévu | `rustc` + binaire Rust |

## 8. Ce qui n'est **pas** refusé (précisions)

Ces éléments sont souvent supposés `UNSUPPORTED` à tort :

| Élément | Statut réel |
|---|---|
| `!` (type Never) | **supporté**, coercible vers tout type (TYP-1.6) |
| Génériques sans bornes | supporté (monomorphisation) |
| `Option`/`Result` + `?` | supporté |
| Textes Unicode dans les **littéraux** | supporté (UTF-8) |
| `for` sur `a..b` **et** sur `Vec<T>` | supporté (G-6.24) |
| `&[T]` via coercition `&[T; N]` | supporté |
| Patterns de littéraux flottants | supporté |
| `test fn` avec `-> Result<(), Error>` | supporté (G-3.6) |
| `drop(x)` | supporté (intrinsèque) |
| Bloc `unsafe { ... }` | supporté, effet `unsafe` ; appels `extern` autorisés à l'intérieur (FFI-1..7) |
| `extern "C" { fn f(x: i32) -> i32; }` | supporté (primitives FFI-sûres uniquement), effet `ffi` |
| `pub` sur une variante d'enum | accepté sans effet (G-4.2) |
| `//!` et `///` | acceptés (trivia, `doc`) |

## 9. Procédure pour proposer une extension

| ID | Règle | Niveau |
|---|---|---|
| UNS-9.1 | Une extension **MUST** être proposée comme RFC/ADR (jamais acceptée par un agent). | MUST |
| UNS-9.2 | La proposition **MUST** préciser : syntaxe, règle de typage, règle d'ownership, effets, impact sur `features.md`, tests positifs **et** négatifs, statut de compatibilité. | MUST |
| UNS-9.3 | Une fonctionnalité `UNSUPPORTED` qui devient supportée **MUST** être retirée de cette table **et** ajoutée à [`features.md`](features.md) avec un `FeatureId` et un cas de conformance. | MUST |
| UNS-9.4 | Une fonctionnalité **MUST NOT** être activée « temporairement » ou « en interne » : le checker est unique. | MUST |
| UNS-9.5 | La compatibilité de l'extension est régie par [`compatibility.md`](compatibility.md) §2. | MUST |

## 10. Questions ouvertes

- **Q-UNS-1 (résolue par le Lead)** — Tous les codes nécessaires sont désormais canoniques (`E-MOD-MANIFEST/DEPENDENCY/BUILD-SCRIPT/LOCK/BOTH-ROOTS/PATH-ESCAPE/RESERVED-NAME`, `E-OWN-IMMUTABLE`, `E-TYP-RECURSIVE/CONST`, `E-UNSUPPORTED-DROP-IMPL`) ; `E-RES-VISIBILITY` est remplacé par `E-RES-PRIVATE`. Aucun code réservé.
- **Q-UNS-2 (résolue par le Lead)** — `static` et `type` sont **réservés** (`E-UNSUPPORTED-TOKEN` à l'usage) ; `ref`, `dyn` sont des **identifiants valides** : `dyn T` → `E-RES-UNKNOWN`, `ref x` en pattern → `E-PARSE-EXPECTED`. `await` est un mot-clé depuis D-19-9 (2026-11-19).
- **Q-UNS-3** — Les fonctionnalités de plateforme (GPU, mobile, `no_std`, WASM navigateur) n'ont **aucun** code de diagnostic : elles sont absentes du CLI, ou refusées comme cible (`wasm32-unknown-unknown` → exit 2). `wasm32-wasip1` est supporté et n'est donc pas concerné. Faut-il une sous-commande `ravum-lang targets` listant explicitement `UNSUPPORTED` pour éviter l'ambiguïté « ça n'existe pas » vs « ce n'est pas fait » ?
- **Q-UNS-4** — `impl Trait`, `dyn`, `where` sont refusés avec des codes distincts ; `Box`/`Rc` avec `E-RES-UNKNOWN`. Cette granularité hétérogène est-elle acceptable pour les agents qui réparent ? Recommandation : oui, mais le message doit toujours nommer la fonctionnalité.
- **Q-UNS-5 (résolue, DEC-1223-6/7)** — Le remplacement à chaud est une fonction de l'outil, pas du langage : [`reload.md`](reload.md) décrit `watch --reload`. En 1.0, `watch --backend jit` remplace le code entre deux exécutions ; l'adoption aux points de suspension (IRS-6 complet) est reportée en 1.1.
