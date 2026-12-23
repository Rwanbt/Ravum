# T12 — Dogfooding par un agent (2026-12-22)

> **Ceci est une exécution par un agent, pas le Go/No-Go humain.** Elle ne ferme
> pas la gate T12, ne revendique aucune maturité et ne vaut que pour la machine,
> le binaire et le SHA ci-dessous.

## Contexte

- SHA testé : `fd625ed` (branche `test/dogfood`), binaire `target/debug/ravum-lang` (0.1.0).
- Linux 7.0.0-44-generic x86-64, `rustc 1.95.0`.
- Sources utilisées : `docs/guide/`, `spec/language/`, `examples/`, aide du CLI.
  Le code de `crates/` n'a pas été lu. Le compilateur n'a pas été modifié.
- `NOT_RUN` : profil release, WASM, LSP, `--profile det`, Ctrl+C sur `watch`,
  bloc DSP, FFI, `migrate` et panique dans `step` sous `watch --reload`.

## Applications (`examples-dogfood/`)

| Application | Sujet |
|---|---|
| `todo` | CLI, arguments, fichiers |
| `log-stats` | traitement de données, `Map` |
| `order-machine` | machine à états |
| `matrix` | calcul `f64`, `impl`, générique |
| `calc` | analyseur récursif |
| `scene-tree` | `Arena`/`Handle` |
| `workers` | threads et canaux |
| `http-service` | serveur et client HTTP locaux |
| `async-echo` | `async`, E/S asynchrones, délai |
| `counter-reload` | `watch --reload` |
| `pricing` | cible de `watch --backend jit` |
| `inventory/` | paquet multi-module + dépendance locale |

Après contournements : `fmt`, `build`, `check --locked` et `test` passent sur les
12 (`http-service` et `async-echo` n'ont pas de `test fn` : 0 test). `run` a été
exercé sur les 12.

**JIT contre publication** : `pricing` donne la même sortie avant et après
édition par `watch --run` et `watch --backend jit`. Pour les autres applications,
la sortie JIT initiale correspond à `run` ; les sorties après édition reflètent
l'édition mais n'ont pas été recomparées à une publication. `workers` est refusé
par le JIT (F8). `counter-reload` n'a pas de sortie sous JIT (`main` vide).
`watch --reload` : état final exact après une édition compatible, et changement
de schéma refusé avec l'ancien module conservé. Aucune divergence observée dans
ce périmètre.

## Constats, par gravité

Les reproductions sont des fichiers autonomes sauf mention.

### F1 — Critique (bug) : `check` accepte, `build` échoue avec une erreur `rustc`

Un `struct` ou `enum` utilisateur contenant `Sender`, `JoinHandle`,
`TcpListener` (ou `Vec<JoinHandle<()>>`) passe `check` avec 0 erreur puis casse
le Rust généré (`E0277`/`E0369` : `derive(Debug, Clone, PartialEq)`).

```rv
use std::sync;
struct Job { out: Sender<i64> }
fn main() {
    let ch: Channel<i64> = sync::channel();
    let j = Job { out: sync::sender(&ch) };
    let _s = sync::send(&j.out, 1);
}
```

`STD-18.1` autorise explicitement des champs dans les types nominaux
transférables. Contournement : passer un tuple à `thread::spawn` (voir `workers`).

### F2 — Majeur (bug) : `watch --backend jit` ignore les dépendances d'un paquet à un seul fichier

```sh
cp -r examples/package-demo /tmp/pd && cd /tmp/pd/app
ravum-lang run .                          # 42, 40
ravum-lang watch . --backend jit          # E-RES-UNKNOWN: unknown import path `util::clamp`
```

Le JIT annonce `watching ./src/main.rv` (mode fichier, manifeste ignoré) au lieu
de `watching package .`. L'exemple du dépôt est donc inutilisable sous JIT. Même
résultat avec un chemin explicite et avec un paquet minimal `app1` → `lib1`.

### F3 — Majeur (bug) : `loop` sans `break` typé `()` au lieu de diverger

```rv
fn f() -> i64 {
    loop {
        return 1;
    }
}
fn main() { let _x = f(); }
```

Deux `E-TYP-MISMATCH` (« returns `()` »), placés sur l'accolade de la signature,
sans mention de `loop`. `EXPR-6.2` dit qu'un tel `loop` diverge ; `EXPR-5.11`/
`EXPR-6.7` disent qu'il vaut `()` : la spec est à trancher. Contournement :
`while true` suivi d'une valeur de queue inatteignable.

### F4 — Moyen (bug) : premier chargement JIT d'un paquet multi-module refusé

Paquet `init` + `src/x.rv` (`pub fn f() -> i64 { 1 }`) + `mod x;` dans `main.rv`,
puis `ravum-lang watch . --backend jit` :

```text
[ravum] refused: invalid IR: source changed during compilation
[ravum] check: 2 bodies reused, 0 checked
[ravum] jit: 2 functions compiled
```

Aucune source n'est modifiée. La seconde tentative réussit seule. Reproduit 3/3
sur `inventory/app`, avec ou sans `ravum.lock`. Le message « invalid IR »
ressemble à une erreur interne.

### F5 — Moyen (bug/doc) : `&'static str` annoncé par la spec, refusé

```rv
fn f() -> &'static str { "a" }
struct S { s: &'static str }
fn main() {}
```

`E-UNSUPPORTED-TOKEN: lifetime parameters ('a) are not supported`.
`types.md` `TYP-6.3` (et `TYP-6.4`, `STD-18.1`) le dit nommable, retournable et
utilisable en champ ; `TYP-6.2` et `grammar.md` `G-5.6` disent l'inverse.

### F6 — Moyen (doc) : le guide de démarrage est périmé

`docs/guide/GETTING-STARTED.md` §1, §9.2 et §10.1 annoncent threads, réseau et
`async` refusés. Ils fonctionnent (`workers`, `http-service`, `async-echo`). Le
guide ne montre rien de ces API, ni `Map`, `Arena`, `--reload`, `--backend jit`.
Un nouvel utilisateur renonce à des fonctions existantes. `concurrency.md` §2
(en-tête) dit aussi la phase 2 `async` non implémentée, contre son §6.

### F7 — Mineur (doc) : l'aide de `watch` omet ses modes

`ravum-lang help watch` n'indique que `[--run] [--release]` et « pas de
remplacement à chaud, aucun état préservé ». `--backend jit`, `--entry` et
`--reload` (présents dans `--help` général) n'y figurent pas.

### F8 — Limite du langage/backend : `Vec<JoinHandle<()>>` hors JIT

`workers` : `not supported by the jit backend: opaque runtime handle inside
Vec<JoinHandle<()>>`. Message clair, mais il ajoute « previous version kept »
alors qu'aucune version n'a jamais été chargée.

### F9 — Mineur (bug) : `--entry` inconnu annoncé comme erreur interne

`ravum-lang watch e.rv --backend jit --entry nope` →
`internal lowering error: missing checker fact: entry 'nope'`. Une faute de
frappe devrait produire un diagnostic utilisateur.

### F10 — Mineur (doc) : exemples « POSITIF » de la spec qui ne compilent pas

| Bloc | Erreur |
|---|---|
| `ownership.md` l.395 | `let n = 1; … n = 2;` → `E-OWN-IMMUTABLE` |
| `concurrency.md` l.20 | `use std::io;` / `use std::thread;` absents |
| `grammar.md` l.537 | `use std::math;` / `use std::io;` absents |
| `stdlib.md` l.815 (§19) | `use std::http;` absent (fragment) |

À l'inverse, `stdlib.md` §6 donne `math::sin(x)` en exemple **négatif**
(« non fournie ») alors que la même section la déclare et qu'elle compile.
Autre écart : `unsupported.md` §2 annonce `E-PARSE-UNEXPECTED` pour `println!`,
le CLI émet `E-UNSUPPORTED-MACRO` (plus clair).

Les autres blocs échouant en isolation dépendent d'un contexte non fourni
(`Point`, modules voisins) et ne sont pas comptés.

### F11 — Limites du langage rencontrées (ergonomie)

- `[T; N]` n'a pas de `len()` ; sur `0..a.len()` un second diagnostic en cascade
  affiche `i32 vs <error>`.
- Pas d'inférence d'un littéral entier depuis son usage : `for i in 0..3 { v[i] }`
  et `f([1, 2, 3][i])` pour `f(i64)` donnent `E-TYP-INDEX`/`E-TYP-MISMATCH`
  (la note `as usize` aide).
- Un overflow à l'exécution (`panic: attempt to add with overflow`) ne donne ni
  fichier ni ligne, contrairement à `assert_eq`.

### F12 — Mineur : sortie de `watch`

Les lignes `[ravum] …` vont sur stdout, mêlées à la sortie du programme. Le JIT
ajoute `[ravum] main() -> value () ()`, peu lisible.
## Reprise du 23 décembre — édition et comparaison à la publication

**TESTED** sur `dd90cfd3eea155be29b411e4d0b451a72b8c0534`, Linux x86_64,
rustc 1.95.0, CLI release produite par `bash scripts/repro-build.sh`.
L’essai initial reste décrit ci-dessus. Il s’agit d’un essai par agent.

Sur une copie temporaire de chaque application, exécuter `ravum-lang run PATH`,
puis `ravum-lang watch PATH --backend jit --max-rebuilds 1`. À la première
valeur de main, remplacer atomiquement `src/main.rv` par sa version éditée.
Après la seconde valeur, relancer `ravum-lang run PATH` sur les sources éditées.
Comparer stdout du programme aux deux sorties JIT en séparant les lignes de
suivi de la CLI (notamment `[ravum] change detected`). Pas d’arguments à main.

Les 11 programmes acceptés ont chacun changé de sortie et correspondaient
à la publication avant et après édition (22 comparaisons). Éditions :

| Application | Première occurrence remplacée |
|---|---|
| pricing | `total(250,` → `total(260,` |
| async-echo | `ping\n` → `pong\n` |
| calc | `2 + 3 *` → `4 + 3 *` |
| counter-reload | importer `std::io` et afficher `edited` dans main |
| http-service | `"hi"` → `"welcome"` |
| inventory/app | `12, 400` → `13, 400` |
| log-stats | `WARN /b 250` → `WARN /b 350` |
| matrix | `0, 0, 1.0` → `0, 0, 2.0` |
| order-machine | `"created"` → `"new"` |
| scene-tree | `"hand"` → `"finger"` |
| todo | `usage: todo` → `usage: tasks` |

`workers` reste refusé au premier chargement (`Vec<JoinHandle<()>>`) :
aucune comparaison JIT pour cette application. Ces mesures concernent
stdout de main, pas la migration d’état, les fichiers ou les performances.
