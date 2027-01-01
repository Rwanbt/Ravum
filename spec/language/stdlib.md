# Ravum Core 1.0 — Prélude et bibliothèque standard (API exacte)

> **Statut : DRAFT — CANDIDATE, non ratifiée.**
> **Version : `core-1.0-draft.1`** · **Date : 2026-11-09** · **Portée : Ravum Core 1.0** · **Base : `dev` @ `5408d9b`** · **Source de conception : `docs/architecture/RAVUM-CORE-DESIGN.md` §3.8.** Les signatures ci-dessous intègrent les décisions du Lead (2026-11-09) ; elles sont **normatives**.
>
> Ce document est une **candidate**. Il **ne ratifie aucun ADR** et ne certifie pas la
> conformité de l'implémentation. Les fonctions décrites ci-dessous **sont implémentées et
> exercées** sur le sous-ensemble Core 1.0 (cas `cases/run/*` et `features.md` F-STD-*) ;
> leur état exact est tenu par la conformance, pas par ce document.
> Effets : [`effects.md`](effects.md) ; types : [`types.md`](types.md) ; codes : [`diagnostics.md`](diagnostics.md) ; exemples réels : `examples/` (hello, fib, calculator, file-tool, stats, dsp-gain-iir, package-demo, tests-demo).

## 1. Prélude, imports, règles générales

### 1.1 Prélude (disponible sans `use`)

| Catégorie | Noms |
|---|---|
| Types primitifs | `i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 isize usize f32 f64 bool char ()`, `!` (Never) |
| Types du prélude | `String`, `Vec<T>`, `Option<T>`, `Result<T, E>`, `Error`, `TcpListener`, `TcpStream` (opaques, §17), `JoinHandle<T>`, `Channel<T>`, `Sender<T>`, `Receiver<T>` (opaques, §18), `CHandle` ([`abi.md`](abi.md) ABI-3.6), `HttpRequest`, `HttpResponse` (opaques, §19), `Future<T>` ([`concurrency.md`](concurrency.md) §6) |
| Constructeurs | `Some`, `None`, `Ok`, `Err` (qualifiés ou non, [`types.md`](types.md) TYP-10.2) |
| Intrinsèques | `assert`, `assert_eq`, `panic`, `drop` |

### 1.2 Modules (toujours importés par `use`)

| Module | Import | Contenu |
|---|---|---|
| `std::io` | `use std::io;` | `print`, `println`, `eprintln`, `read_line` |
| `std::fs` | `use std::fs;` | `read_to_string`, `write_string`, `exists`, `write_atomic`, `append_string`, `rename`, `remove_file`, `create_dir` |
| `std::net` | `use std::net;` | `listen`, `local_port`, `accept`, `connect`, `read_line`, `read_exact`, `write_str` (§17) ; `accept_async`, `connect_async`, `read_line_async`, `read_exact_async`, `write_str_async` ([`concurrency.md`](concurrency.md) CONC-6.7) |
| `std::task` | `task::…` | `block_on`, `spawn`, `yield_now`, `timeout` ([`concurrency.md`](concurrency.md) §6) |
| `std::http` | `use std::http;` | `read_request`, `method`, `path`, `header`, `body`, `respond`, `get`, `post`, `status`, `response_body`, `read_request_async`, `respond_async`, `get_async`, `post_async` (§19) |
| `std::thread` | `use std::thread;` | `spawn`, `join` (§18) |
| `std::sync` | `use std::sync;` | `channel`, `sender`, `clone_sender`, `receiver`, `send`, `recv` (§18) |
| `std::env` | `use std::env;` | `args`, `var` |
| `std::process` | `use std::process;` | `exit` |
| `std::math` | `use std::math;` | `abs`, `sqrt`, `floor`, `ceil`, `round`, `pow`, `min`, `max` (f64) |
| `std::string` | `use std::string;` | `from`, `parse_i64`, `parse_f64` |
| `std::time` | `use std::time;` | `now_ms`, `monotonic_ms`, `sleep_ms` (§23) |
| `std::panic` | `use std::panic;` | `panic`, `assert`, `assert_eq` (ré-exposés par le prélude) |

| ID | Règle | Niveau |
|---|---|---|
| STD-1.1 | Aucun **module** n'est dans le prélude : `io::println` exige `use std::io;`. Écrire `io.println(...)` (point) est `E-RES-UNKNOWN` : il n'y a pas d'appel de méthode sur un module ([`modules.md`](modules.md) MOD-6.7, [`unsupported.md`](unsupported.md)). | MUST |
| STD-1.2 | `std` est fourni par le compilateur : non déclarable, non verrouillé, non remplaçable, non versionné par l'utilisateur ([`modules.md`](modules.md) §8.3). | MUST |
| STD-1.3 | Cette liste est **fermée** : tout nom non listé ici est `E-RES-UNKNOWN`. Aucune fonction `std` n'est variadique, n'a de paramètre nommé ou par défaut, ni de fermeture. | MUST |
| STD-1.4 | Les signatures sont **normatives** (nom, ordre, types, retour, effets). Un écart est un défaut de conformité. | MUST |
| STD-1.5 | Les méthodes listées sont **inhérentes** ; aucun `impl` utilisateur sur les types du prélude (`E-RES-IMPL-SELF-TYPE`). | MUST |
| STD-1.6 | Deux ajustements implicites seulement, en **argument ou récepteur** : `&[T; N] → &[T]` et `&String → &str` ([`types.md`](types.md) TYP-13.1). Aucune autre conversion implicite. | MUST |
| STD-1.7 | Les messages d'erreur (champ `message` d'`Error`) sont **illustratifs et non stables** ; seul le fait de rendre `Result::Err` est normatif (Q-STD-5). | MUST |
| STD-1.8 | Toute fonction `alloc` **MUST** être considérée allouante même si un chemin donné n'alloue pas (granularité fonction, EFF-2.5). | MUST |

```rv
// POSITIF
use std::io;
use std::math;

fn main() {
    io::println("hello, ravum");
    let x = math::sqrt(2.0);
}

// NÉGATIF — E-RES-UNKNOWN (forme point interdite)
use std::io;
fn main2() { io.println("hello"); }
// NÉGATIF — E-RES-UNKNOWN (module non importé)
fn main3() { io::println("hello"); }
```

## 2. `std::io`

```rv
pub fn print(s: &str)    effects(io)
pub fn println(s: &str)  effects(io)
pub fn eprintln(s: &str) effects(io)
pub fn read_line() -> Result<String, Error> effects(io, alloc)
```

| ID | Sémantique | Niveau |
|---|---|---|
| STD-2.1 | `print(s)` écrit les **octets UTF-8** de `s` sur stdout : aucun ajout, aucun formatage, aucune traduction de fin de ligne. | MUST |
| STD-2.2 | `println(s)` écrit `s` puis **un seul** octet `0x0A` (`\n`), **jamais** `\r\n`, y compris sous Windows. | MUST |
| STD-2.3 | `eprintln(s)` écrit `s` + `0x0A` sur stderr. Il n'existe pas de `eprint`. | MUST |
| STD-2.4 | Aucune interpolation : `println("a = {}", n)` est un appel à **deux** arguments pour un paramètre → `E-TYP-ARITY`. Convertir avec `to_string()` ou [`std::string`](#7-stdstring). | MUST |
| STD-2.5 | Erreur d'écriture (`EPIPE`, disque plein, descripteur fermé) → **panic** (`panic: failed printing to stdout`), non modélisé comme effet (`effects.md` EFF-6.4). | MUST |
| STD-2.6 | Pas de fonction `flush`. Le tampon de stdout peut être vidé par ligne (terminal) ou à la sortie ; aucun ordre relatif stdout/stderr n'est spécifié. | MUST |
| STD-2.7 | `read_line()` lit jusqu'à `\n` **inclus** et rend la ligne **sans** terminateur (`\n` retiré ; `\r\n` : les deux retirés). | MUST |
| STD-2.8 | EOF **sans aucun octet** → `Err(Error::new("unexpected end of input"))` ; EOF après des octets → `Ok(ligne)`. Identique sur la publication, l'interpréteur et le JIT (DEC-1225-8) ; il n'existe pas de `read_line` asynchrone. Octets non UTF-8 → `Err` (aucun remplacement). | MUST |
| STD-2.9 | `read_line()` alloue toujours un nouveau `String`, jamais réutilisé. | MUST |
| STD-2.10 | **Taille maximale** (DEC-1225-6) : `read_line()` accepte une ligne d'au plus 16 777 216 octets (16 Mio), `\n` final non compté. Au-delà : `Err`, sans garder la suite en mémoire, identique sur la publication, l'interpréteur et le JIT. La position de lecture n'est ensuite plus spécifiée. | MUST |

```rv
// POSITIF
use std::io;

fn main() -> Result<(), Error> {
    io::println("entrez un nombre :");
    let l = io::read_line()?;
    io::println(l.trim().as_str());
    return Ok(());
}
```

```rv
// NÉGATIF — E-TYP-ARITY
fn f(n: i64) { io::println("n = {}", n); }
// NÉGATIF — E-EFF-PROFILE (io sous `pure`)
fn main() { io::println("x"); }
```

## 3. `std::fs`

```rv
pub fn read_to_string(path: &str) -> Result<String, Error> effects(fs, alloc)
pub fn write_string(path: &str, contents: &str) -> Result<(), Error> effects(fs)
pub fn exists(path: &str) -> bool effects(fs)
pub fn write_atomic(path: &str, contents: &str) -> Result<(), Error> effects(fs)
pub fn append_string(path: &str, contents: &str) -> Result<(), Error> effects(fs)
pub fn rename(from: &str, to: &str) -> Result<(), Error> effects(fs)
pub fn remove_file(path: &str) -> Result<(), Error> effects(fs)
pub fn create_dir(path: &str) -> Result<(), Error> effects(fs)
```

| ID | Sémantique | Niveau |
|---|---|---|
| STD-3.1 | Chemins = chaînes UTF-8 interprétées par l'OS ; **aucune** normalisation, aucune restriction d'accès (`../x`, absolus, symlinks acceptés à l'exécution). | MUST |
| STD-3.2 | `read_to_string` lit **tout** le fichier et exige de l'**UTF-8 strict** ; aucune conversion de fin de ligne (`\r\n` conservé). | MUST |
| STD-3.3 | `write_string` **crée ou tronque**, puis écrit les octets UTF-8. Aucun répertoire intermédiaire n'est créé. | MUST |
| STD-3.4 | `write_string` **n'est pas atomique** : pas de fichier temporaire, pas de `rename`, pas de `fsync`. Une erreur peut laisser un fichier **partiel ou vide** ; aucune garantie de durabilité. | MUST |
| STD-3.5 | `exists` rend `true` si un fichier **ou** répertoire existe, `false` sinon, **y compris** sur erreur d'accès (permission refusée → `false`). Limitation assumée (Q-STD-2). | MUST |
| STD-3.6 | Aucun mode d'ouverture, réglage de permission, verrou ni lecture partielle. L'ajout en fin passe par `append_string` seul (STD-3.14). | MUST |
| STD-3.7 | **Taille maximale** (DEC-1225-6) : `read_to_string` lit au plus 268 435 456 octets (256 Mio) ; au-delà : `Err`, identique sur les trois moteurs. La borne porte sur les octets lus, donc aussi sur un tube ou un périphérique ; rien n'est alloué d'avance au-delà de la taille déclarée d'un fichier ordinaire. La limite de tas des moteurs (256 Mio) reste applicable au programme entier. | MUST |
| STD-3.8 | `write_atomic(path, contents)` remplace le **contenu entier** du fichier : fichier temporaire `.rvtmp-*` dans le **même répertoire**, écriture, synchronisation du fichier, `rename` sur `path`, puis synchronisation du répertoire (Unix). Un fichier absent est créé ; aucun répertoire intermédiaire ne l'est. | MUST |
| STD-3.9 | Pendant et après `write_atomic`, y compris si le processus est tué, `path` contient **l'ancien contenu entier ou le nouveau entier** (ou reste absent s'il l'était), jamais un mélange ni un préfixe. | MUST |
| STD-3.10 | Sur `Err` de `write_atomic`, le temporaire est supprimé (au mieux). Un `Err` avant le `rename` laisse l'ancien contenu ; un `Err` de la synchronisation du répertoire, après le `rename`, laisse le **nouveau** contenu, dont la durabilité n'est pas acquise. Un processus tué peut laisser un fichier `.rvtmp-*`, que rien ne supprime automatiquement. | MUST |
| STD-3.11 | `write_atomic` et `append_string` **suivent** un lien symbolique final (le lien est conservé, sa cible est écrite) ; un lien pendant est `Err`. `rename` et `remove_file` agissent sur le **lien lui-même**. | MUST |
| STD-3.12 | Le fichier qui remplace un autre n'accorde **pas plus d'accès** que lui (hors la limite ci-dessous). Unix : droits du propriétaire conservés ; `setuid`, `setgid` et `sticky` retirés ; le groupe ne garde que les droits que les autres avaient aussi (`644` reste `644`, `640` et `660` deviennent `600`), car une ACL n'est pas détectable avec `std` et son masque apparaît comme droits du groupe. Le groupe propriétaire est conservé si le système le permet, sinon les autres ne gardent eux aussi que les droits communs au groupe et aux autres. Le propriétaire devient l'utilisateur du processus. Ne sont **pas** conservés : ACL, attributs étendus, liens physiques (les autres noms gardent l'ancien contenu). **Limite :** une restriction portée par la seule ACL est perdue, quand elle donne au groupe propriétaire (ou à un utilisateur ou groupe nommé) moins de droits qu'aux autres : il peut alors gagner des droits que les autres avaient. Sous Windows, le nouveau fichier reçoit l'ACL héritée du répertoire, pas celle du fichier remplacé. Ne pas utiliser `write_atomic` sur un fichier protégé par une telle ACL. Un nouveau fichier reçoit les permissions par défaut du processus. | MUST |
| STD-3.13 | `write_atomic` et `append_string` rendent `Err` sans rien modifier si `path` finit par un séparateur, désigne autre chose qu'un fichier ordinaire (répertoire, tube, périphérique) ou un fichier en lecture seule (aucun droit d'écriture). | MUST |
| STD-3.14 | `append_string(path, contents)` crée le fichier s'il manque, ajoute les octets UTF-8 en fin, synchronise le fichier puis le répertoire (Unix). Le contenu antérieur n'est jamais réécrit. L'ajout **n'est pas atomique** : une interruption ou un `Err` peut laisser un **préfixe** de `contents`. | MUST |
| STD-3.15 | `rename(from, to)` renomme en une opération du système ; un fichier existant à `to` est remplacé. D'un système de fichiers à un autre : `Err`, sans copie. Le cas d'un répertoire existant à `to` dépend de la plateforme. Sous Unix, les répertoires de `to` puis de `from` sont synchronisés. | MUST |
| STD-3.16 | `remove_file(path)` supprime un fichier ; absent ou répertoire : `Err`. `create_dir(path)` crée **un seul** niveau ; déjà existant ou parent absent : `Err`. Sous Unix, le répertoire parent est synchronisé. | MUST |
| STD-3.17 | Aucun verrou : des `write_atomic` concurrents sur un même chemin laissent le contenu **entier de l'un d'eux** (le dernier `rename`) ; une lecture puis écriture concurrente peut perdre une mise à jour ; des `append_string` concurrents peuvent entrelacer leurs octets. | MUST |
| STD-3.18 | **Garanties par plateforme.** Linux : STD-3.8–3.16, sous réserve que le système de fichiers et le matériel honorent `fsync`. macOS : la synchronisation utilise `F_FULLFSYNC` ; non mesuré. Windows : le fichier est synchronisé, mais **aucun répertoire** ne l'est : après une coupure de courant, un `rename`, une création ou une suppression réussis peuvent être perdus (STD-3.9 reste le comportement visé face à l'arrêt du processus, non mesuré) ; un fichier ouvert par un autre programme peut faire échouer le remplacement (`Err`). Unix : chaque opération ouvre le répertoire concerné pour le synchroniser ; un répertoire non lisible (écriture et traversée seules) donne `Err` sans rien modifier. Systèmes de fichiers réseau : aucune garantie. | MUST |
| STD-3.19 | La résistance à une **coupure de courant** repose sur l'ordre des synchronisations ; elle n'est **pas testée** (seul l'arrêt brutal du processus l'est). Un `Err` de STD-3.15–3.16 peut suivre un changement déjà fait mais non durable. | MUST |
| STD-3.20 | Les trois moteurs exécutent le même code et rendent les mêmes `Err`. `--profile det` refuse ces opérations (effet `fs`) ; `--record`/`--replay` les journalisent comme `write_string` et ne les exécutent pas au rejeu (DET-12). Sous `wasm32-wasip1`, sans répertoire préouvert, elles rendent `Err` comme les autres `fs::*`. | MUST |

```rv
// POSITIF
use std::fs;
use std::io;

fn main() -> Result<(), Error> {
    if !fs::exists("out.txt") {
        fs::write_string("out.txt", "bonjour\n")?;
    }
    let s = fs::read_to_string("out.txt")?;
    io::println(s.as_str());
    return Ok(());
}
```

```rv
// NÉGATIF — E-TYP-ARITY (argument manquant)
fn f() { fs::write_string("x"); }
// NÉGATIF — E-EFF-PROFILE (fs sous `rt`)
fn g() effects() { let b = fs::exists("x"); }
```

## 4. `std::env`

```rv
pub fn args() -> Vec<String> effects(io, alloc)
pub fn var(name: &str) -> Result<String, Error> effects(io, alloc)
```

| ID | Sémantique | Niveau |
|---|---|---|
| STD-4.1 | `args()[0]` est le nom du programme tel qu'invoqué ; `args()[1..]` les arguments dans l'ordre. Le `Vec` est neuf à chaque appel. | MUST |
| STD-4.2 | Un argument non UTF-8 provoque `panic: non-UTF-8 argument` (pas de remplacement, pas de perte silencieuse — Q-STD-3). | MUST |
| STD-4.3 | `var(name)` rend la valeur de la variable d'environnement `name`, ou `Err` si absente (ou non UTF-8). Variable vide `""` valide → `Ok("")`. | MUST |
| STD-4.4 | Le groupe d'effet de `args`/`var` est `io` + `alloc` (aucun groupe `env`/`process` n'existe ; Q-EFF-5). | MUST |
| STD-4.5 | Aucune écriture d'environnement, aucun `current_dir`, aucun `var_os`. | MUST |

```rv
// POSITIF
use std::env;
use std::io;

fn main() {
    let a = env::args();
    if a.len() > 1 { io::println(a[1].as_str()); }
    match env::var("RAVUM_MODE") {
        Result::Ok(v) => io::println(v.as_str()),
        Result::Err(e) => io::eprintln(e.message.as_str()),
    }
}
```

## 5. `std::process`

```rv
pub fn exit(code: i32) -> ! effects(io)
```

| ID | Sémantique | Niveau |
|---|---|---|
| STD-5.1 | Termine immédiatement le processus ; type de retour `!` (Never), utilisable comme expression de tout type. | MUST |
| STD-5.2 | Aucun destructeur n'est exécuté, aucune valeur n'est détruite : l'ordre de drop (OWN-8) est ignoré. | MUST |
| STD-5.3 | Les tampons sont vidés au mieux (*best effort*), sans garantie. | MUST |
| STD-5.4 | Le code effectif dépend de la plateforme (POSIX : 8 bits ; Windows : 32 bits) : `exit(256)` → `0` sous POSIX. Comportement **spécifié comme dépendant de la plateforme**. | MUST |
| STD-5.5 | `exit(1)` est indistinguable d'un panic pour un script ([`diagnostics.md`](diagnostics.md) §8). | MUST |

```rv
// POSITIF
use std::process;

fn main() {
    process::exit(3);
}
```

## 6. `std::math` (f64 uniquement)

```rv
pub fn abs(x: f64) -> f64
pub fn sqrt(x: f64) -> f64
pub fn floor(x: f64) -> f64
pub fn ceil(x: f64) -> f64
pub fn round(x: f64) -> f64
pub fn pow(a: f64, b: f64) -> f64
pub fn sin(x: f64) -> f64
pub fn cos(x: f64) -> f64
pub fn tan(x: f64) -> f64
pub fn exp(x: f64) -> f64
pub fn ln(x: f64) -> f64
pub fn log10(x: f64) -> f64
pub fn min(a: f64, b: f64) -> f64
pub fn max(a: f64, b: f64) -> f64
```
Toutes `effects()` (pures).

| ID | Sémantique | Niveau |
|---|---|---|
| STD-6.1 | Aucune variante `f32` : convertir par `as` (TYP-13.2), avec perte documentée. | MUST |
| STD-6.2 | `sqrt` est **correctement arrondi** IEEE-754 : `sqrt(-0.0) = -0.0`, `sqrt(x < 0) = NaN`, `sqrt(+inf) = +inf`. | MUST |
| STD-6.3 | `floor`, `ceil` sont **exacts** ; `round` arrondit à l'entier le plus proche, **égalité loin de zéro** (`0.5 → 1.0`, `-0.5 → -1.0`) ; `-0.0` est préservé par `floor`/`ceil`/`round`. | MUST |
| STD-6.4 | `abs(-0.0) = +0.0`, `abs(NaN) = NaN`, `abs(±inf) = +inf`. | MUST |
| STD-6.5 | `min`/`max` : si un opérande est `NaN`, l'autre est rendu ; si les deux sont `NaN`, `NaN` ; `min(-0.0, +0.0) = -0.0`, `max(-0.0, +0.0) = +0.0`. | MUST |
| STD-6.6 | `pow(a,b)`, `sin`, `cos`, `tan`, `exp`, `ln`, `log10` suivent l'implémentation `libm` de la plateforme : **précision non garantie**, non correctement arrondis, dépendants du CPU/OS. Ils sont **exclus des tests bit-exacts** (Q-STD-4) ; les cas de conformance n'assertent que des valeurs exactement représentables ou des tolérances explicites. | MUST |
| STD-6.7 | Ne sont **pas** fournies : `asin`, `acos`, `atan`, `atan2`, `log2`, `powi`, `hypot`, `sinh`, `cosh`, `tanh`, `cbrt`, `trunc`, `signum`, `copysign`, `is_nan`, `is_finite`, `is_infinite`, `NAN`, `INFINITY`, `PI`, `E`. `NaN` s'obtient par `0.0/0.0`, `+inf` par `1.0/0.0`. | MUST |
| STD-6.8 | Les fonctions trigonométriques et exponentielles existent donc dès Core 1.0, mais **sans garantie de précision** : un résultat dépendant de la `libm` ne doit jamais être asserté bit-à-bit. Les cas DSP déterministes (`+`, `*`) restent la référence des tests. | MUST |
| STD-6.9 | `sum_i64(values: &Vec<i64>) -> i128` (décision D6 du 2026-12-08) : somme **exacte** des valeurs, pure, sans dépassement possible (moins de 2⁶⁴ valeurs `i64` tiennent dans un `i128`) ; vide → `0`. En développement, l’interpréteur et le JIT passent par l’opération typée de la table hôte standard, sans repli local en l’absence d’hôte compatible. L’hôte et le runtime de publication peuvent paralléliser le calcul (aucun thread dans l’IR, D1b) sans changer le résultat exact. | MUST |

```rv
// POSITIF
use std::math;
use std::io;

fn main() {
    io::println(math::sqrt(2.0).to_string().as_str());
    let lo = math::min(-0.0, 0.0);          // -0.0
    let rounded = math::round(-0.5);        // -1.0
    let p = math::pow(2.0, 10.0);           // 1024.0 (précision libm, non bit-exacte)
}
```

```rv
// NÉGATIF — E-RES-UNKNOWN (non fournie)
fn f(x: f64) -> f64 { return math::atan(x); }
// NÉGATIF — E-RES-UNKNOWN (pas de constante PI)
fn g() -> f64 { return math::PI; }
```

## 7. `std::string`

```rv
pub fn from(s: &str) -> String effects(alloc)
pub fn parse_i64(s: &str) -> Result<i64, Error> effects(alloc)
pub fn parse_f64(s: &str) -> Result<f64, Error> effects(alloc)
pub fn join(parts: &Vec<String>, sep: &str) -> String effects(alloc)   // RFC-UI-LANG-1 P4
```

| ID | Sémantique | Niveau |
|---|---|---|
| STD-7.1 | `string::from(s)` ≡ `String::from(s)` : copie possédée du texte. | MUST |
| STD-7.2 | `parse_i64` : la chaîne est consommée **entièrement** ; aucun blanc en tête/queue ; signe `+`/`-` optionnel ; au moins un chiffre décimal ; aucun `_`, aucun préfixe de base, aucun suffixe ; **dépassement = `Err`** (pas de saturation). | MUST |
| STD-7.3 | `parse_f64` : signe optionnel ; mantisse avec partie entière **et/ou** fractionnaire (au moins un chiffre) ; exposant `e`/`E` optionnel ; accepte **insensible à la casse** `inf`, `infinity`, `nan`. Refuse `1.` et `.5`. Dépassement vers `±inf` = `Err` ; sous-dépassement vers `0` accepté. | MUST |
| STD-7.4 | Chaîne vide → `Err`. Aucun remplacement, aucune réparation. | MUST |
| STD-7.5 | Le `Error` ne porte **aucun code** : seule `message` existe, et son texte n'est pas stable (STD-1.7). Un programme ne peut pas distinguer « format invalide » de « dépassement » de façon stable (Q-STD-5). | MUST |
| STD-7.6 | Les conversions *vers* texte sont les méthodes `to_string()` des primitives (§12), pas des fonctions de module. | MUST |
| STD-7.7 | `join(parts, sep)` (RFC-UI-LANG-1 P4) rend un `String` neuf : les éléments de `parts` dans l'ordre, séparés par `sep` ; `parts` vide donne `""` ; un seul élément est copié sans `sep`. `parts` est emprunté, jamais consommé. | MUST |

```rv
// POSITIF
use std::string;
use std::io;

fn main() -> Result<(), Error> {
    let n = string::parse_i64("-42")?;
    let x = string::parse_f64("1.5e-3")?;
    io::println(n.to_string().as_str());
    io::println(x.to_string().as_str());
    let s = string::from("ravum");
    return Ok(());
}
```

```rv
// NÉGATIF — E-TYP-MISMATCH (String au lieu de &str ; pas de coercition String → &str par valeur)
fn f(s: String) -> Result<i64, Error> { return string::parse_i64(s); }
```

## 8. `std::panic` et intrinsèques

```rv
pub fn panic(msg: &str) -> ! effects(panic)
pub fn assert(cond: bool) effects(panic)

// Intrinsèque (forme de surface) : deux arguments évalués par valeur, comparés par égalité intégrée.
pub fn assert_eq(a: T, b: T) effects(panic)
// ABI interne : les deux opérandes sont matérialisés puis passés par référence (&T, &T).
```

| ID | Sémantique | Niveau |
|---|---|---|
| STD-8.1 | `assert(false)` panic : `panic: assertion failed: <file>:<line>:<col>` (coordonnées **Ravum**, pas Rust). Message sur stderr, code de sortie `1`, aucune trace de pile. | MUST |
| STD-8.2 | `assert_eq(a, b)` : arguments **par valeur** (la signature interne `assert_eq<T>(&T, &T)` est un détail d'ABI, pas la syntaxe d'appel). Types admis : tous les entiers, `f32`/`f64`, `bool`, `char`, et le **texte** (`String`, `&str`, mélange) — mêmes règles que `==` (TYP-7.3). Sinon `E-TYP-EQ`. | MUST |
| STD-8.3 | Échec de `assert_eq` : `panic: assertion failed: <file>:<line>:<col>: left = <a>, right = <b>`. Les scalaires sont formatés selon §12 ; le texte est inséré brut ; les flottants suivent la règle `to_string` de §12. | MUST |
| STD-8.4 | `panic(msg)` : `panic: <msg>` sur stderr, code `1`, type `!`. | MUST |
| STD-8.5 | `assert`, `assert_eq`, `panic` sont les **seules** sources de panic par appel explicite ; leur effet est `panic` et contamine les appelants. Les traps intrinsèques (overflow, division par zéro, index, décalage) ne sont **pas** suivis (EFF-6.4). | MUST |
| STD-8.6 | `assert(msg)` à deux arguments (message) **n'existe pas** en Core 1.0 : `assert(bool)` seulement (Q-STD-8). | MUST |
| STD-8.7 | Il n'existe ni `debug_assert`, `assert_ne`, `todo`, `unimplemented`, `unreachable`, `dbg`, ni `catch_unwind`. | MUST |

```rv
// POSITIF
use std::panic;

test fn addition_works() {
    assert_eq(1 + 1, 2);
    assert(true);
    assert_eq("ravum".to_uppercase(), "RAVUM");
}

// NÉGATIF — E-TYP-EQ (assert_eq sur un type non comparable)
fn f() { let a: Vec<i32> = Vec::new(); let b: Vec<i32> = Vec::new(); assert_eq(a, b); }
// NÉGATIF — E-PARSE-UNEXPECTED (turbofish, G-5.9), et non E-TYP-EQ
fn f2() { assert_eq(Vec::<i32>::new(), Vec::<i32>::new()); }
// NÉGATIF — E-TYP-ARITY
fn g() { assert_eq(1); }
```

## 9. Méthodes de texte : `String` et `&str` (`Type::Str`)

Les méthodes suivantes existent **à l'identique** sur `String` et sur `&str` (texte non possédé, [`types.md`](types.md) TYP-6.3), sauf `as_str` (spécifique à `String`) et les constructeurs.

```rv
impl String {
    pub fn new() -> String effects(alloc)
    pub fn from(s: &str) -> String effects(alloc)
    pub fn as_str(&self) -> &str effects()
}

impl String /* et Str */ {
    pub fn len(&self) -> usize effects()
    pub fn is_empty(&self) -> bool effects()
    pub fn push_str(&mut self, s: &str) effects(alloc)
    pub fn push(&mut self, c: char) effects(alloc)
    pub fn clone(&self) -> String effects(alloc)
    pub fn to_string(&self) -> String effects(alloc)
    pub fn trim(&self) -> String effects(alloc)
    pub fn to_uppercase(&self) -> String effects(alloc)
    pub fn to_lowercase(&self) -> String effects(alloc)
    pub fn contains(&self, pat: &str) -> bool effects()
    pub fn replace(&self, from: &str, to: &str) -> String effects(alloc)
    pub fn lines(&self) -> Vec<String> effects(alloc)
    pub fn starts_with(&self, pat: &str) -> bool effects()
    pub fn ends_with(&self, pat: &str) -> bool effects()
    pub fn parse_i64(&self) -> Result<i64, Error> effects(alloc)
    pub fn parse_f64(&self) -> Result<f64, Error> effects(alloc)
    // RFC-UI-LANG-1 P4 : positions en octets UTF-8, comme len()
    pub fn find(&self, pat: &str) -> Option<usize> effects()
    pub fn split(&self, sep: &str) -> Vec<String> effects(alloc)
    pub fn strip_prefix(&self, pat: &str) -> Option<String> effects(alloc)
    pub fn strip_suffix(&self, pat: &str) -> Option<String> effects(alloc)
    pub fn substring(&self, start: usize, end: usize) -> String effects(alloc)
    pub fn chars(&self) -> Vec<char> effects(alloc)
    pub fn is_char_boundary(&self, i: usize) -> bool effects()
}
```

| ID | Sémantique | Niveau |
|---|---|---|
| STD-9.1 | **Toutes les opérations texte rendent un `String` possédé** (`trim`, `to_uppercase`, `to_lowercase`, `replace`, `lines`). C'est le prix du modèle sans lifetimes : aucune référence n'est stockée ([`ownership.md`](ownership.md) OWN-6). **Coût** : une allocation par appel ; à documenter dans les guides et à mesurer (aucun chiffre n'est publié ici). | MUST |
| STD-9.2 | `len()` = nombre d'**octets** UTF-8 (pas de caractères, pas de graphèmes). `is_empty()` ⇔ `len() == 0`. | MUST |
| STD-9.3 | `as_str()` rend une `&str` empruntée : **non stockable, non retournable**, utilisable dans l'instruction (argument, comparaison, récepteur) — OWN-6. | MUST |
| STD-9.4 | `push(c)` ajoute l'encodage UTF-8 de `c` ; `push_str(s)` ajoute les octets de `s`. Le résultat est **toujours** de l'UTF-8 valide. | MUST |
| STD-9.5 | `trim()` retire les blancs Unicode en tête et en queue (mêmes blancs que `char::is_whitespace` de Rust) et rend une copie. | MUST |
| STD-9.6 | `to_uppercase`/`to_lowercase` suivent le mapping Unicode simple de Rust ; la longueur en octets peut changer. | MUST |
| STD-9.7 | `contains`/`starts_with`/`ends_with` comparent des **octets** UTF-8 (recherche de sous-séquence), sans normalisation. | MUST |
| STD-9.8 | `replace(from, to)` remplace **toutes** les occurrences non chevauchantes de `from` ; `from` vide insère `to` entre chaque caractère (même comportement que Rust `str::replace`). | MUST |
| STD-9.9 | `lines()` découpe sur `\n` (et `\r\n`), **sans** le terminateur ; une dernière ligne vide après un `\n` final n'est **pas** produite ; rend `Vec<String>` possédé. | MUST |
| STD-9.10 | `parse_i64`/`parse_f64` sont les méthodes équivalentes à [`std::string`](#7-stdstring) : mêmes règles exactes. | MUST |
| STD-9.11 | **Aucune autre méthode** n'existe que celles de ce paragraphe (liste fermée, amendée par RFC-UI-LANG-1 P4 qui ajoute `find`, `split`, `strip_prefix`, `strip_suffix`, `substring`, `chars`, `is_char_boundary` ; `join` est une fonction de `std::string`, STD-7.7) : pas de `bytes`, `char_indices`, `to_owned`, `insert`, `remove`, `rfind`, `char_at`, `repeat`, `clear`, `with_capacity`, `truncate`, `pop`, `as_bytes`. Utilisation → `E-RES-UNKNOWN`. | MUST |
| STD-9.12 | Un `String` n'est **pas** indexable (`s[0]` → `E-TYP-INDEX`) et n'a **pas** d'itérateur. | MUST |
| STD-9.13 | `find(pat)` rend `Some(i)`, `i` l'indice en **octets** du début de la première occurrence de `pat` (comparaison d'octets, STD-9.7), ou `None`. `pat` vide rend `Some(0)`. Jamais d'indice sentinelle. | MUST |
| STD-9.14 | `split(sep)` rend les morceaux entre les occurrences non chevauchantes de `sep`, dans l'ordre, **chaînes vides comprises** : `"a,,b"` donne `["a", "", "b"]`, `""` donne `[""]`, `",a,"` donne `["", "a", ""]`. Un `sep` vide **panique** avec le texte `empty separator` (écart volontaire avec Rust, qui coupe entre chaque caractère ; `chars()` couvre ce besoin). | MUST |
| STD-9.15 | `strip_prefix(pat)` rend `Some` d'une copie du texte sans le préfixe `pat` s'il commence par `pat` (STD-9.7), sinon `None` ; `strip_suffix` de même pour le suffixe. `pat` vide rend `Some` d'une copie entière. | MUST |
| STD-9.16 | `substring(start, end)` rend une copie des octets `start..end`. Panique avec `substring out of range` si `start > end` ou `end > len()`, et avec `substring not on a char boundary` si une borne n'est pas une frontière de caractère (STD-9.18). Jamais de résultat partiel, jamais d'UTF-8 invalide. | MUST |
| STD-9.17 | `chars()` rend les **points de code** Unicode du texte, dans l'ordre (ni graphèmes, ni normalisation) ; `chars().len()` peut différer de `len()`. | MUST |
| STD-9.18 | `is_char_boundary(i)` vaut `true` si `i == 0`, si `i == len()`, ou si l'octet `i` commence un caractère UTF-8 ; `false` pour `i > len()` (jamais de panic). | MUST |
| STD-9.19 | Les positions rendues par `find` et `len` sont des frontières de caractère : `substring(0, i)` après `find` ne panique jamais. Les opérations P4 rendent des copies possédées (STD-9.1) ; les deux voies d'exécution (rustc, IR/JIT) donnent le même résultat et les mêmes panics. | MUST |
| STD-9.20 | `to_string()` sur `str` et `String` rend une copie possédée, avec la sémantique de `String::from` / `clone` (effet `alloc`, DEC-1227-3). Ce n'est pas un trait générique : un type utilisateur ou un conteneur ne l'a pas. | MUST |

```rv
// POSITIF (tiré de examples/stats et tests-demo)
use std::string;
use std::io;

fn main() -> Result<(), Error> {
    let text = String::from("1.0\n2.0\n3.0\n");
    let lines = text.lines();                 // Vec<String> possédé
    let mut sum = 0.0;
    let mut count = 0;
    for line in lines {
        let trimmed = line.trim();            // String possédé
        if trimmed.is_empty() { continue; }
        sum += string::parse_f64(trimmed.as_str())?;
        count += 1;
    }
    io::println((sum / (count as f64)).to_string().as_str());
    return Ok(());
}

test fn strings_work() {
    let s = String::from("ravum");
    assert_eq(s.len(), 5);
    assert(s.starts_with("ra"));
    assert_eq(s.to_uppercase(), "RAVUM");     // String vs &str : égalité texte
}
```

```rv
// NÉGATIF — E-RES-UNKNOWN (méthode non fournie, STD-9.11)
fn f(s: String) -> usize { return s.char_indices().len(); }
// NÉGATIF — E-TYP-INDEX
fn g(s: String) -> u8 { return s[0]; }
```

## 10. `Vec<T>`

```rv
impl<T> Vec<T> {
    pub fn new() -> Vec<T> effects(alloc)
    pub fn with_capacity(n: usize) -> Vec<T> effects(alloc)
    pub fn len(&self) -> usize effects()
    pub fn is_empty(&self) -> bool effects()
    pub fn push(&mut self, x: T) effects(alloc)
    pub fn pop(&mut self) -> Option<T> effects()
    pub fn clear(&mut self) effects()
    pub fn sort(&mut self) effects(alloc)          // T : entier, f32, f64, char, String, &str (STD-10.9, 10.14)
    pub fn insert(&mut self, i: usize, x: T) effects(alloc)
    pub fn remove(&mut self, i: usize) -> T effects()
    pub fn contains(&self, x: &T) -> bool effects() // T : entier, f32, f64, bool, char, String (STD-10.12)
    pub fn clone(&self) -> Vec<T> effects(alloc)   // disponible seulement si T est clonable (OWN-6.14)
    pub fn as_slice(&self) -> &[T] effects()       // vue &[T] utilisable dans l'instruction
}

impl<T> [T] /* via &[T] */ {
    pub fn len(&self) -> usize effects()
    pub fn is_empty(&self) -> bool effects()
}
```

| ID | Sémantique | Niveau |
|---|---|---|
| STD-10.1 | `new()` crée un vecteur vide ; `T` doit être inféré du contexte (`E-TYP-AMBIGUOUS` sinon, TYP-13.4). | MUST |
| STD-10.2 | `with_capacity(n)` crée un vecteur vide avec une capacité **au moins** `n` (aucune garantie exacte, aucune observable). | MUST |
| STD-10.3 | `push(x)` ajoute `x` en fin (déplacement si mobile) ; `pop()` retire et rend le dernier élément ou `None` ; `clear()` retire tout (`len() == 0`), détruit les éléments mobiles, sans effet `alloc`. | MUST |
| STD-10.4 | `clone()` n'est disponible que si `T` est **clonable** ([`ownership.md`](ownership.md) OWN-6.14 : règle structurelle, pas une borne de trait) ; sinon `E-RES-UNKNOWN`. La copie est profonde : aucun objet du tas n'est partagé entre l'original et la copie. | MUST |
| STD-10.5 | `v[i]` exige `i: usize`, panic si `i >= len` ; lire un `T` non-`Copy` en valeur est `E-OWN-PARTIAL-MOVE` ([`types.md`](types.md) TYP-9.3). | MUST |
| STD-10.6 | `&[T]` offre `len`, `is_empty` et `s[i]` (lecture, panic hors bornes) ; obtenue par coercition `&[T; N] → &[T]` en argument. | MUST |
| STD-10.7 | `as_slice()` rend une `&[T]` empruntée, utilisable dans l'instruction (argument, indexation, `len`) et **non stockable** (OWN-6). C'est le **seul** moyen d'obtenir une `&[T]` depuis un `Vec` ; il n'existe **aucune** coercition `&Vec<T> → &[T]`. | MUST |
| STD-10.8 | **Aucune autre méthode** : pas de `get`, `retain`, `iter`, `map`, `filter`, `sort_by`, `binary_search`, `extend`, `truncate`, `resize`, `reverse`, `dedup`, `first`, `last` (`E-RES-UNKNOWN`). Amendé par DEC-1229-3 (lot 8) : `sort`, `insert`, `remove` et `contains` sortent de cette liste (STD-10.9 à STD-10.13). | MUST |
| STD-10.9 | `sort()` trie en place, par ordre croissant et de façon **stable**. `T` est un entier, `f32`, `f64`, `char` (les types de `<`, TYP-7.4), `String` ou `&str` (STD-10.14) ; sinon `E-TYP-CMP` (`bool`, `&String`, agrégats). Flottants : `-0.0` et `0.0` sont égaux et gardent leur ordre relatif ; **tout NaN**, quel que soit son signe, est placé après tous les nombres, les NaN gardant leur ordre relatif. Effet `alloc`. Coût O(n log n) comparaisons et au plus O(n) mémoire temporaire. | MUST |
| STD-10.10 | `insert(i, x)` place `x` (déplacé si mobile) à l'indice `i`, les éléments d'indice `>= i` reculant d'un rang dans le même ordre ; `i == len` ajoute en fin. `i > len` : panic `index out of bounds: the len is {len} but the index is {i}`, avec fichier et ligne Ravum ; le vecteur n'est alors plus observable. Effet `alloc`. Coût O(len - i), capacité amortie comme `push`. | MUST |
| STD-10.11 | `remove(i)` retire l'élément d'indice `i` et le **rend** (déplacé, jamais cloné) ; les suivants avancent d'un rang dans le même ordre. `i >= len` : même panic que STD-10.10. Aucun effet déclaré (trap d'indice, EFF-6.4). Coût O(len - i). | MUST |
| STD-10.12 | `contains(x)` rend `true` si un élément est égal à `*x` au sens de `==` (TYP-7.3) : un NaN n'est jamais trouvé, `-0.0` trouve `0.0`. `T` est un entier, `f32`, `f64`, `bool`, `char` ou `String` ; sinon `E-TYP-EQ`. Ni déplacement ni effet. Coût : parcours linéaire. | MUST |
| STD-10.13 | `sort`, `insert` et `remove` prennent `&mut self` : ils agissent sur la place désignée (variable, champ, élément), jamais sur une copie, et sont refusés pendant un emprunt du vecteur (OWN-6.13, `E-OWN-BORROW-CONFLICT`) ; comme pour `push`, un argument ne peut pas relire le vecteur (`let n = v.len(); v.insert(n, x)`). Sous `rt`, les trois sont `E-EFF-PROFILE` (allocation ou trap) et `contains` est permis. Les moteurs donnent la même sortie et le même panic ; comme pour `push` et `pop`, l'interpréteur et le JIT refusent explicitement, à la compilation, ce qu'ils ne savent pas abaisser (vecteur de ressources hôtes). | MUST |
| STD-10.14 | Sur `Vec<String>` et `Vec<&str>`, `sort` ordonne les textes par leurs **octets UTF-8**, ce qui est l'ordre des points de code : un préfixe précède le texte plus long, les majuscules ASCII précèdent les minuscules, sans locale, casse repliée ni normalisation (`é` précomposé et décomposé sont des textes différents). Les textes sont réordonnés, jamais copiés. O(n log n) comparaisons, chacune au plus linéaire en la longueur du plus court des deux. TYP-7.4 est inchangé : `< <= > >=` restent refusés sur le texte (DEC-1230-3). | MUST |

```rv
// POSITIF (tiré de examples/dsp-gain-iir)
fn gain(samples: &[f64], g: f64) -> Vec<f64> {
    let mut out = Vec::with_capacity(samples.len());
    let mut i: usize = 0;
    while i < samples.len() {
        out.push(samples[i] * g);
        i += 1;
    }
    out
}

fn main() {
    let input = [1.0, 0.5, -0.25, 0.0];
    let boosted = gain(&input, 2.0);      // &[f64; 4] -> &[f64]
    let n = boosted.len();
}
```

```rv
// NÉGATIF — E-RES-UNKNOWN (clone d'un Vec de ressources, OWN-6.14)
fn f(v: Vec<Sender<i64>>) -> Vec<Sender<i64>> { return v.clone(); }
// NÉGATIF — E-RES-UNKNOWN (méthode absente)
fn g(v: Vec<i32>) -> Option<i32> { return v.get(0); }
// NÉGATIF — E-TYP-CMP (pas d'ordre sur `bool`, STD-10.9)
fn h(v: &mut Vec<bool>) { v.sort(); }
```

## 11. `Option<T>` et `Result<T, E>`

```rv
impl<T> Option<T> {
    pub fn is_some(&self) -> bool effects()
    pub fn is_none(&self) -> bool effects()
    pub fn unwrap(self) -> T effects(panic)
    pub fn unwrap_or(self, default: T) -> T effects()
    pub fn ok_or<E>(self, err: E) -> Result<T, E> effects()
}

impl<T, E> Result<T, E> {
    pub fn is_ok(&self) -> bool effects()
    pub fn is_err(&self) -> bool effects()
    pub fn unwrap(self) -> T effects(panic)
    pub fn unwrap_or(self, default: T) -> T effects()
    pub fn ok(self) -> Option<T> effects()
    pub fn err(self) -> Option<E> effects()
}
```

| ID | Sémantique | Niveau |
|---|---|---|
| STD-11.1 | Les prédicats (`is_*`) ne déplacent rien, n'ont aucun effet. | MUST |
| STD-11.2 | `Option::unwrap` sur `None` : `panic: called Option::unwrap on None`. `Result::unwrap` sur `Err` : `panic: called Result::unwrap on an Err value` (contenu non formaté). | MUST |
| STD-11.3 | `unwrap_or(self, d)` rend `T` ou `d` (déplacé) ; `ok_or(self, e)` convertit `Option` en `Result` ; `ok`/`err` projettent `Result` en `Option`. Tous consomment le receveur. | MUST |
| STD-11.4 | Aucune autre méthode : pas de `map`, `and_then`, `or_else`, `expect`, `take`, `replace`, `iter`, `collect`. Un `match` ou `?` est requis. | MUST |
| STD-11.5 | `?` n'est pas une méthode : voir [`expressions.md`](expressions.md) §8. | MUST |

```rv
// POSITIF
fn f(o: Option<i32>) -> i32 { return o.unwrap_or(0); }
fn g(r: Result<i32, Error>) -> Option<i32> { return r.ok(); }
fn h(o: Option<i32>) -> Result<i32, Error> { return o.ok_or(Error::new("vide")); }
```

## 12. Primitives : `to_string`, `f64`, entiers signés

```rv
// Méthodes sur chaque primitive (entiers, isize/usize, f32, f64, bool, char)
pub fn to_string(&self) -> String effects(alloc)

impl f64 {
    pub fn abs(self) -> f64 effects()
    pub fn sqrt(self) -> f64 effects()
    pub fn floor(self) -> f64 effects()
    pub fn ceil(self) -> f64 effects()
    pub fn round(self) -> f64 effects()
    pub fn powf(self, y: f64) -> f64 effects()
    pub fn min(self, other: f64) -> f64 effects()
    pub fn max(self, other: f64) -> f64 effects()
}

// Entiers signés uniquement : i8 i16 i32 i64 i128 isize
pub fn abs(self) -> Self effects()
```

| ID | Sémantique | Niveau |
|---|---|---|
| STD-12.1 | `to_string()` : entiers en décimal (signe `-` si négatif, aucun `+`, aucun zéro de tête sauf `0`, aucun séparateur) ; `bool` → `"true"`/`"false"` ; `char` → le caractère seul, sans guillemets. | MUST |
| STD-12.2 | `f32`/`f64::to_string()` = **`Display` de Rust** : plus courte représentation décimale qui, relue, redonne exactement la valeur ; `NaN` → `"NaN"`, `+inf` → `"inf"`, `-inf` → `"-inf"`, `-0.0` → `"-0"`, `0.0` → `"0"`. Cette règle est **déterministe** et fait partie de la spécification (Q-STD-4). | MUST |
| STD-12.3 | Les méthodes `f64` sont équivalentes aux fonctions `math` (§6), sauf `powf(y)` qui correspond à `math::pow(self, y)` — **précision non garantie** (libm). | MUST |
| STD-12.4 | `abs()` sur un entier signé égale la valeur absolue ; sur `MIN` (`i8::MIN` … `i128::MIN`), elle **déborde** → panic contrôlé (trap intrinsèque, non suivi comme effet). | MUST |
| STD-12.5 | `u8…u128`, `usize`, `bool`, `char` n'ont **pas** de méthode `abs()` (`E-RES-UNKNOWN`). | MUST |
| STD-12.6 | Aucune autre méthode primitive que celles de ce paragraphe et de STD-12.7 : pas de `pow`, `count_ones`, `clamp`, `is_nan`, `to_bits`, `from_bits`, `parse` (utiliser `std::string`). | MUST |
| STD-12.7 | Sur tout type entier, les formes arithmétiques explicites de [RFC-RT-TRAPS](../../docs/rfc/RFC-RT-TRAPS.md) (`ACCEPTED` 2026-11-14) : `wrapping_add/sub/mul/neg` et `saturating_add/sub/mul/neg` rendent le type de l'opérande ; `checked_add/sub/mul/div/rem/neg` rendent `Option<T>` (`None` sur débordement ou division par zéro). Ce sont les seules formes admises dans le profil `rt` (EFF-4). | MUST |

```rv
// POSITIF
fn f(x: f64, n: i64) -> String {
    let a = x.abs().sqrt();               // méthode f64
    let b = n.abs();                      // entier signé
    let mut s = a.to_string();            // astuce : construire par mutation
    s.push_str(" unit");
    return s;
}
```

```rv
// NÉGATIF — E-TYP-EQ / opérateur absent : `+` sur String n'existe pas
fn h(a: String, b: String) -> String { return a + b; }
// NÉGATIF — E-RES-UNKNOWN (abs sur non signé)
fn i(x: u32) -> u32 { return x.abs(); }
```

## 13. `Error`

```rv
pub struct Error { pub message: String }

impl Error {
    pub fn new(message: &str) -> Error effects(alloc)
}
```

| ID | Sémantique | Niveau |
|---|---|---|
| STD-13.1 | Struct ordinaire du prélude, un champ **public** `message: String` ; mobile, non `Copy`. | MUST |
| STD-13.2 | `Error::new(s)` **copie** `s` dans un `String` possédé. | MUST |
| STD-13.3 | Aucun trait `Display`/`Debug` utilisateur ; l'affichage de `Error` est **intégré au runtime**. Aucun `impl` utilisateur sur `Error`. | MUST |
| STD-13.4 | Aucune source, aucun code, aucune catégorie, aucune chaîne de causalité, aucun `From` (pas de traits). | MUST |
| STD-13.5 | `Error` n'est pas comparable (`==` interdit) ; comparer `e.message.as_str()`. | MUST |

### 13.1 Affichage intégré

| Contexte | Sortie | Statut |
|---|---|---|
| `main() -> Result<(), Error>` rendant `Err(e)` | `error: <message>` sur **stderr**, code `1` | MUST |
| `?` dans `main` | idem | MUST |
| `io::println(e.message.as_str())` | texte + `\n` sur stdout | MUST |
| `Ok(())` dans `main` | rien, code `0` | MUST |

| ID | Sémantique | Niveau |
|---|---|---|
| STD-13.6 | Le préfixe est **exactement** `error: ` (minuscules, deux-points, une espace), suivi du message et d'un `\n`. Aucune trace de pile, aucun numéro de ligne. | MUST |

```rv
// POSITIF
use std::fs;
use std::io;

fn main() -> Result<(), Error> {
    let s = fs::read_to_string("absent.txt")?;   // affiche : error: <message>, code 1
    io::println(s.as_str());
    return Ok(());
}

fn g() {
    let e = Error::new("boum");
    io::eprintln(e.message.as_str());
}
```

```rv
// NÉGATIF — E-TYP-TRY (main ne rend pas Result)
fn main() { let s = fs::read_to_string("x")?; }
```

## 14. Ce qui n'existe pas (liste fermée)

| Catégorie | Absent | Code |
|---|---|---|
| Formatage | `format!`, `println!`, `{}`, `Debug`, `Display` | `E-PARSE-UNEXPECTED` (macro) / `E-RES-UNKNOWN` |
| Collections | `HashMap`, `HashSet`, `BTreeMap`, itérateurs | `E-RES-UNKNOWN` |
| E/S riches | `File`, `BufReader`, `stdin()`, `stdout()`, `flush` | `E-RES-UNKNOWN` |
| Processus | `Command`, `spawn`, `current_dir`, `env::set_var` | `E-RES-UNKNOWN` |
| Temps | `Instant`, `Duration`, `SystemTime`, `thread::sleep` (voir §23) | `E-RES-UNKNOWN` |
| État partagé | `Mutex`, `RwLock`, `Arc`, atomiques (threads et canaux : §18) | `E-RES-UNKNOWN` |
| Réseau | `UdpSocket`, TLS, octets bruts, DNS asynchrone (TCP texte et délais : §17) | `E-RES-UNKNOWN` |
| Math étendue | `asin`, `acos`, `atan`, `atan2`, `log2`, `hypot`, `PI` | `E-RES-UNKNOWN` |
| Conversions | `From`/`Into`, `to_string` universel, `parse` générique | `E-RES-UNKNOWN` |
| Panic | `catch_unwind`, `Result` de panic, `assert!` avec message | `E-RES-UNKNOWN` |
| Comparaison | `PartialEq`/`Ord` sur agrégats | `E-TYP-EQ` / `E-TYP-CMP` |
| Appel de module | `io.println(...)` (point) | `E-RES-UNKNOWN` |

## 15. Encodage, tampons, atomicité — récapitulatif

| Aspect | Règle |
|---|---|
| Encodage texte | UTF-8 strict partout ; aucune normalisation Unicode ; aucun BOM écrit |
| Fin de ligne écrite | `\n` (`0x0A`) seulement, jamais `\r\n` |
| Lecture fichier | UTF-8 strict ; `\r\n` conservé tel quel dans le `String` |
| Écriture fichier | `write_string` non atomique, non durable, sans répertoire intermédiaire ; `write_atomic` et `append_string` sont durables dans les limites de STD-3.18–3.19 |
| stdout/stderr | flux indépendants, ordre relatif non spécifié, aucun `flush` |
| stdin | ligne seulement, `\n`/`\r\n` retiré, EOF = `Err` |
| Nombres | `to_string` déterministe (Display Rust) ; `pow`/`powf` non garantis |
| Erreurs | `message` non stable, aucun code |
| Allocations | toute opération texte rend un `String` possédé (une allocation) |

## 16. Questions ouvertes

- **Q-STD-1 (résolue par le Lead)** — Forme normative `io::println` ; `io.println` non supporté (`E-RES-UNKNOWN`) et listé dans [`unsupported.md`](unsupported.md) ; les exemples ont été corrigés.
- **Q-STD-2 (bloquante)** — `fs::exists` rend `bool` et avale les erreurs (STD-3.5) : impossible de distinguer « absent » de « permission refusée ». Le design impose `bool`. Recommandation : documenter la limitation et interdire son usage pour une décision de sécurité ; ne pas ajouter `try_exists` sans décision.
- **Q-STD-3** — `env::args` panic sur un argument non UTF-8. Alternative : `args_os()` (nouveau type) — non retenu. À ratifier.
- **Q-STD-4 (bloquante pour la conformance)** — `to_string` flottant et `parse_f64` doivent être **identiques** entre implémentation de référence et oracle indépendant. La règle « plus courte représentation qui round-trip » (STD-12.2) doit être validée sur un corpus de valeurs limites (`2^53`, dénormaux, `1e308`, `-0.0`, `NaN`) avant d'être dite stable. `pow`/`powf` restent **hors** de la conformance bit-exacte.
- **Q-STD-5 (tranchée)** — `Error` reste `{ message: String }` : **aucun code/kind**. Limite documentée et **non bloquante** : la classification d'erreur n'est pas stable, un programme ne peut pas distinguer programmatiquement « absent » de « permission refusée » ni « format invalide » de « dépassement ». Ne jamais s'appuyer sur `message`.
- **Q-STD-6 (résolue par le Lead)** — `std::math` fournit `sin`, `cos`, `tan`, `exp`, `ln`, `log10` en plus de `abs/sqrt/floor/ceil/round/pow/min/max`. Précision **non garantie** (libm) : ces fonctions sont exclues des tests bit-exacts ; les tests de conformance utilisent des tolérances ou des valeurs exactes.
- **Q-STD-7** — `Vec<T>::clone` conditionné à `T: Copy` (STD-10.4) est une règle structurelle spéciale, non exprimable sans bornes. **Résolue** par RFC-UI-LANG-1 P5 (principe ratifié, UI-D11) : la condition devient « `T` clonable » (OWN-6.14).
- **Q-STD-8** — `assert(bool)` sans message (STD-8.6) : la liste du Lead ne prévoit pas de second argument. Un message est souhaitable pour les tests ; à ajouter ou non.
- **Q-STD-9** — `String::new()` et `String::from()` sont des ajouts minimaux nécessaires (construction) absents de la liste exacte du Lead ; `string::from` les couvre fonctionnellement. À ratifier.
- **Q-STD-10** — Les opérations texte possédées coûtent une allocation par appel (`trim`, `lines`, `replace`). Aucun chiffre n'est publié ; une mesure réelle est nécessaire avant toute affirmation de performance.

## 17. `std::net` (TCP texte bloquant)

Source : [`RFC-E11-NET-HTTP`](../../docs/rfc/RFC-E11-NET-HTTP.md) §3
(`PROPOSED`, décision D-18-2). `TcpListener` et `TcpStream` sont des types
**opaques** du prélude : ni champ, ni méthode, ni constructeur littéral ; ils
ne sont pas `Copy`, et leur destruction ferme la socket.

```rv
pub fn listen(addr: &str) -> Result<TcpListener, Error> effects(net, alloc)
pub fn local_port(listener: &TcpListener) -> u16 effects(net)
pub fn accept(listener: &TcpListener) -> Result<TcpStream, Error> effects(net, alloc)
pub fn connect(addr: &str) -> Result<TcpStream, Error> effects(net, alloc)
pub fn read_line(stream: &mut TcpStream) -> Result<Option<String>, Error> effects(net, alloc)
pub fn read_exact(stream: &mut TcpStream, count: usize) -> Result<String, Error> effects(net, alloc)
pub fn write_str(stream: &mut TcpStream, text: &str) -> Result<(), Error> effects(net, alloc)
pub fn connect_timeout(addr: &str, millis: u64) -> Result<TcpStream, Error> effects(net, alloc)
pub fn connect_timeout_async(addr: &str, millis: u64) -> Future<Result<TcpStream, Error>> effects(net, async, alloc)
pub fn set_timeout(stream: &mut TcpStream, millis: u64) -> Result<(), Error> effects(net, alloc)
pub fn read_exact_async(stream: &mut TcpStream, count: usize) -> Future<Result<String, Error>> effects(net, async, alloc)
```

| ID | Sémantique | Niveau |
|---|---|---|
| STD-17.1 | Toute fonction de `std::net` porte l'effet `net` ; `net` est interdit au point d'entrée des profils `pure` et `rt` (`E-EFF-PROFILE`, [`effects.md`](effects.md) EFF-4). | MUST |
| STD-17.2 | `listen("127.0.0.1:0")` choisit un port éphémère ; `local_port` le rend (tests hermétiques). | MUST |
| STD-17.3 | Toute erreur système (adresse invalide, port occupé, connexion refusée ou réinitialisée) rend `Err(Error)`, jamais une panique. | MUST |
| STD-17.4 | Les octets reçus sont du **texte UTF-8 strict** : un octet invalide rend `Err`, jamais une substitution. | MUST |
| STD-17.5 | `read_line` rend `Ok(None)` à la fin du flux, sinon la ligne **sans** son `\n` final ni un `\r` qui le précède. | MUST |
| STD-17.6 | `read_exact(s, n)` et `read_exact_async(s, n).await` lisent exactement `n` octets ; une fin de flux avant `n` octets rend `Err`. | MUST |
| STD-17.7 | `write_str` écrit tous les octets UTF-8 puis vide le tampon, ou rend `Err`. | MUST |
| STD-17.8 | Les formes synchrones sont **bloquantes**. `task::timeout` peut borner une opération asynchrone. Il n’y a ni TLS, ni UDP, ni octets bruts en 1.0. | MUST |
| STD-17.9 | **Taille maximale** (DEC-1225-2) : `read_line` et `read_line_async` acceptent une ligne d'au plus 16 777 216 octets (16 Mio), `\n` final non compté ; `read_exact` et `read_exact_async` un `count` d'au plus 16 777 216. Au-delà : `Err`, sans allocation de la taille demandée, identique sur la publication, l'interpréteur et le JIT. Après une ligne trop longue, la position de lecture de la connexion n'est plus spécifiée : la fermer. Les délais sont définis par STD-17.10 à STD-17.12. | MUST |
| STD-17.10 | **Délais explicites** (DEC-1225-11) : `connect_timeout(addr, ms)` (résolution de nom comprise) et `connect_timeout_async` rendent `Err` après `ms` millisecondes. `set_timeout(&mut s, ms)` borne ensuite **chaque opération entière** sur la connexion (`read_line`, `read_exact`, `write_str`, leurs formes asynchrones à compter du premier tour, `http::read_request` et `respond`), et non chaque appel système : un pair qui envoie octet par octet expire aussi. `ms = 0` rend `Err`. Il n'existe **aucun délai par défaut** pour `connect`, `accept` et les lectures et écritures brutes ; `accept` se borne par `task::timeout`. | MUST |
| STD-17.11 | Après une expiration, la connexion est fermée et **inutilisable** : toute opération suivante, `set_timeout` comprise, rend `Err`. Les messages sont `…: timed out` puis `…: the connection is unusable after a timeout`, identiques sur la publication, l'interpréteur et le JIT. Sous les moteurs de développement, une lecture avec délai dont le pair appartient au même programme expire au lieu d'être signalée comme interblocage. | MUST |
| STD-17.12 | Profil `det` : le résultat de chaque opération, `Err` d'expiration comprise, est enregistré par `--record` et rejoué par `--replay` sans attendre. Sans rejeu, l'expiration dépend de l'horloge. | MUST |

```rv
// POSITIF — échange sur la boucle locale, un seul processus
use std::io;
use std::net;

fn main() -> Result<(), Error> effects(io, net, alloc) {
    let listener: TcpListener = net::listen("127.0.0.1:0")?;
    let mut addr: String = String::from("127.0.0.1:");
    addr.push_str(net::local_port(&listener).to_string().as_str());
    let mut client: TcpStream = net::connect(addr.as_str())?;
    let mut server: TcpStream = net::accept(&listener)?;
    net::write_str(&mut client, "ping\n")?;
    let got: Option<String> = net::read_line(&mut server)?;
    io::println(got.unwrap_or(String::from("")).as_str());
    return Ok(());
}
```

```rv
// NÉGATIF — E-EFF-PROFILE (net sous `pure`)
fn main() -> () effects(net, alloc) { let r = net::listen("127.0.0.1:0"); drop(r); }
```

## 18. `std::thread` et `std::sync` (threads et canaux)

Source : [`RFC-E11-CONCURRENCY`](../../docs/rfc/RFC-E11-CONCURRENCY.md) phase 1
(`PROPOSED`, décisions D-18-2 et D-19-3). Ravum n'a ni closure, ni trait
`Send`, ni état mutable partagé : un thread reçoit **une** valeur déplacée et
communique par canaux. `JoinHandle<T>`, `Channel<T>`, `Sender<T>` et
`Receiver<T>` sont des types **opaques** du prélude, non `Copy`.

```rv
pub fn spawn(worker: <fonction libre>, arg: A) -> JoinHandle<R> effects(thread, alloc)  // forme spéciale, STD-18.2
pub fn join<T>(handle: JoinHandle<T>) -> T effects(thread)
pub fn channel<T>() -> Channel<T> effects(thread, alloc)
pub fn sender<T>(channel: &Channel<T>) -> Sender<T> effects(thread)
pub fn clone_sender<T>(sender: &Sender<T>) -> Sender<T> effects(thread)
pub fn receiver<T>(channel: Channel<T>) -> Receiver<T> effects(thread)
pub fn send<T>(sender: &Sender<T>, value: T) -> bool effects(thread)
pub fn recv<T>(receiver: &Receiver<T>) -> Option<T> effects(thread)
```

| ID | Sémantique | Niveau |
|---|---|---|
| STD-18.1 | Un type est **transférable** s'il ne contient aucune référence (`&T`, `&mut T`, `&str`, tranche) hors des champs de types nominaux, qui ne peuvent porter que `&'static str` ([`types.md`](types.md) TYP-6.3). Une `Future` n'est **jamais** transférable (DEC-1223-4) : un type qui en contient une (directement, en argument de type, ou dans un champ ou une variante d'un type utilisateur) ne l'est pas non plus. Le paramètre et le résultat d'un `spawn`, et l'élément d'un canal, doivent être transférables ; sinon `E-CONC-NOT-TRANSFERABLE`. | MUST |
| STD-18.2 | `thread::spawn(f, arg)` exige que `f` **nomme** une fonction libre non générique, non `extern`, d'exactement un paramètre ; sinon `E-CONC-SPAWN-TARGET`. Aucune fonction n'est une valeur ailleurs (EXPR, `E-TYP-CALL`). | MUST |
| STD-18.3 | `arg` est **déplacé** dans le thread : toute utilisation ultérieure est `E-OWN-USE-AFTER-MOVE`. | MUST |
| STD-18.4 | Les effets de `f` sont ceux de l'appelant de `spawn`, en plus de `thread` et `alloc` ([`effects.md`](effects.md) §2). | MUST |
| STD-18.5 | Une panique dans n'importe quel thread termine le **processus** avec `panic: <message>` et le code `1`, comme une panique de `main`. | MUST |
| STD-18.6 | `join` attend la fin du thread et rend son résultat. Un `JoinHandle` détruit sans `join` attend la fin du thread : aucun thread ne survit à son handle. Seule exception (DEC-1230-1), sous `test` uniquement : un handle détruit par le déroulement d’un test en échec n’attend pas (l’attente pourrait ne jamais finir) ; son thread peut continuer jusqu’à la fin du processus de test. La panique d’un thread dont le handle est détruit sans `join` fait échouer le test. Un handle détruit aussitôt créé est signalé par `W-CONC-DROPPED-HANDLE` ([`diagnostics.md`](diagnostics.md) DIAG-1.12). | MUST |
| STD-18.7 | `receiver` consomme le canal. `recv` bloque jusqu'à une valeur, ou rend `None` quand tous les `Sender` obtenus du canal sont détruits. Les valeurs d'un même `Sender` arrivent dans l'ordre d'envoi. | MUST |
| STD-18.8 | `send` rend `false` si le `Receiver` est détruit, `true` sinon ; il ne bloque pas. | MUST |
| STD-18.9 | Pas d'état mutable partagé (`Mutex`, `Arc`, atomiques), pas de timeout ni de `thread::sleep` en 1.0 (attente : `time::sleep_ms`, §23) ; l'ordre d'exécution entre threads n'est pas spécifié. | MUST |

```rv
// POSITIF
use std::io;
use std::thread;

fn sum_to(n: i64) -> i64 effects() {
    let mut total: i64 = 0;
    for i in 0..n { total = total + (i as i64); }
    return total;
}

fn main() -> () effects(io, thread, alloc) {
    let a: JoinHandle<i64> = thread::spawn(sum_to, 1000);
    let b: JoinHandle<i64> = thread::spawn(sum_to, 10);
    io::println((thread::join(a) + thread::join(b)).to_string().as_str());
}
```

```rv
// NÉGATIF — E-CONC-NOT-TRANSFERABLE (référence passée à un thread)
fn show(s: &String) -> usize effects() { return s.len(); }
fn main() -> () effects(thread, alloc) {
    let t: String = String::from("x");
    let h: JoinHandle<usize> = thread::spawn(show, &t);
}
// NÉGATIF — E-CONC-SPAWN-TARGET (une variable n'est pas une fonction)
fn main2() -> () effects(thread, alloc) { let x: i64 = 3; let h: JoinHandle<i64> = thread::spawn(x, 1); }
```

## 19. `std::http` (HTTP/1.1 en clair)

Source : [`RFC-E11-NET-HTTP`](../../docs/rfc/RFC-E11-NET-HTTP.md) §4
(`PROPOSED`, décisions D-18-2 et D-19-8). HTTP est une bibliothèque sur
`std::net`, implémentée dans le runtime : quand cette décision a été prise, le
texte de Ravum n'avait ni `split`, ni recherche, ni sous-chaîne (STD-9.11
avant RFC-UI-LANG-1 P4), donc un analyseur écrit en `.rv` n'était pas
possible ; le runtime garde l'analyseur. `HttpRequest` et `HttpResponse` sont des types
**opaques** du prélude, lus par des fonctions d'accès.

```rv
pub fn read_request(stream: &mut TcpStream) -> Result<HttpRequest, Error> effects(net, alloc)
pub fn read_request_async(stream: &mut TcpStream) -> Future<Result<HttpRequest, Error>> effects(net, async, alloc)
pub fn method(request: &HttpRequest) -> String effects(alloc)
pub fn path(request: &HttpRequest) -> String effects(alloc)
pub fn header(request: &HttpRequest, name: &str) -> Option<String> effects(alloc)
pub fn body(request: &HttpRequest) -> String effects(alloc)
pub fn respond(stream: &mut TcpStream, status: u16, content_type: &str, body: &str) -> Result<(), Error> effects(net, alloc)
pub fn respond_async(stream: &mut TcpStream, status: u16, content_type: &str, body: &str) -> Future<Result<(), Error>> effects(net, async, alloc)   // CONC-6.8
pub fn get_async(url: &str) -> Future<Result<HttpResponse, Error>> effects(net, async, alloc)   // CONC-6.8
pub fn post_async(url: &str, content_type: &str, body: &str) -> Future<Result<HttpResponse, Error>> effects(net, async, alloc)   // CONC-6.8
pub fn get(url: &str) -> Result<HttpResponse, Error> effects(net, alloc)
pub fn post(url: &str, content_type: &str, body: &str) -> Result<HttpResponse, Error> effects(net, alloc)
pub fn status(response: &HttpResponse) -> u16
pub fn response_body(response: &HttpResponse) -> String effects(alloc)
```

| ID | Sémantique | Niveau |
|---|---|---|
| STD-19.1 | `read_request`, `respond`, `get` et `post` portent l'effet `net` ; il est interdit au point d'entrée de `pure` et de `rt`. | MUST |
| STD-19.2 | `read_request` et `read_request_async` lisent une ligne `MÉTHODE /chemin HTTP/1.1` (ou `HTTP/1.0`), les en-têtes jusqu'à la ligne vide, puis un corps de `Content-Length` octets (0 sans en-tête). Une ligne ou un chemin malformé, une autre version, ou `Transfer-Encoding` (dont `chunked`), ou plusieurs en-têtes `Content-Length`, rendent `Err`. | MUST |
| STD-19.3 | Limites fixes : une ligne ≤ 8 KiB, au plus 100 en-têtes, un corps ≤ 16 MiB ; au-delà, `Err`. Les octets de la ligne, des en-têtes et du corps doivent être de l'UTF-8 strict, sinon `Err`. | MUST |
| STD-19.4 | `header(request, nom)` compare les noms sans tenir compte de la casse ASCII et rend la valeur sans blancs en tête ni en queue, ou `None`. | MUST |
| STD-19.5 | `respond` et `respond_async` écrivent une seule réponse complète : ligne de statut, `Content-Type`, `Content-Length`, `Connection: close`, puis le corps. Un statut hors de `100..=999` ou un `content_type` contenant `\r` ou `\n` rend `Err` (pas d'injection d'en-tête). | MUST |
| STD-19.6 | `get` et `post` n'acceptent que `http://hôte[:port]/chemin` (port 80 par défaut), envoient `Connection: close` et lisent le corps par `Content-Length`, ou jusqu'à la fermeture. `https://` rend `Err` : il n'y a pas de TLS en 1.0. Une URL contenant un caractère de contrôle rend `Err` avant toute connexion. | MUST |
| STD-19.7 | Toute erreur de connexion, de lecture ou de format est `Err`, jamais une panique. | MUST |
| STD-19.8 | Une connexion par requête : ni keep-alive, ni pipelining, ni HTTP/2, ni TLS, ni compression. Un serveur Ravum 1.0 est destiné à la boucle locale et au réseau local. | MUST |
| STD-19.9 | `get`, `post` et leurs formes asynchrones ont un **délai fixe de 30 secondes** pour l'ensemble de la requête (résolution, connexion, envoi, réponse), puis rendent `Err` (DEC-1225-11). Il n'est pas configurable en 1.0. Exception des moteurs de développement : `get`/`post` **bloquants** vers un écouteur du même programme y restent une faute d'interblocage. | MUST |

```rv
// POSITIF — répondre à une requête
use std::http;

fn handle(stream: &mut TcpStream) -> Result<(), Error> effects(net, alloc) {
    let request: HttpRequest = http::read_request(stream)?;
    let mut text: String = http::method(&request);
    text.push_str(" ");
    text.push_str(http::path(&request).as_str());
    return http::respond(stream, 200, "text/plain", text.as_str());
}
```

```rv
// NÉGATIF — E-EFF-PROFILE (http sous `pure`)
fn main() -> () effects(net, alloc) { let r = http::get("http://127.0.0.1:1/"); drop(r); }
```

## 20. `Map<K, V>` (table ordonnée, RFC-UI-LANG-1 P3)

Type du prélude, sans `use` :

```rv
impl Map<K, V> {
    pub fn new() -> Map<K, V> effects(alloc)
    pub fn len(&self) -> usize effects()
    pub fn is_empty(&self) -> bool effects()
    pub fn insert(&mut self, k: K, v: V) -> Option<V> effects(alloc)
    pub fn remove(&mut self, k: &K) -> Option<V> effects()
    pub fn contains_key(&self, k: &K) -> bool effects()
    pub fn get(&self, k: &K) -> Option<&V> effects()          // vue d'instruction (OWN-6.8)
    pub fn get_mut(&mut self, k: &K) -> Option<&mut V> effects()  // vue d'instruction
}
```

| ID | Règle | Niveau |
|---|---|---|
| STD-20.1 | Les clés sont d'un type entier, `bool`, `char` ou `String`. Tout autre `K` (flottant, struct, tuple, référence, paramètre de type) est `E-TYP-MISMATCH` dès l'écriture du type `Map<K, V>`. | MUST |
| STD-20.2 | **Ordre total des clés**, fixé par la spec et non par une bibliothèque : ordre numérique des entiers, `false < true`, ordre des points de code pour `char`, ordre lexicographique des octets UTF-8 pour `String`. L'égalité des clés est l'égalité de valeur (de contenu pour le texte). | MUST |
| STD-20.3 | `get` / `get_mut` rendent une **vue d'instruction** `Option<&V>` / `Option<&mut V>` (OWN-6.8). Elle peut être l'objet d'un `match`, dont les liaisons sont des emprunts bornés au bras, pendant lequel la table reste empruntée (partagée pour `get`, exclusive pour `get_mut`). Elle peut aussi être testée (`is_some`) ou lue par déréférencement explicite d'un `V` `Copy` (`*m.get(&k).unwrap_or(&0)`). La stocker (`let`, champ, élément) ou la retourner est `E-OWN-REF-ESCAPE`. Une écriture à travers une vue `get_mut` modifie la valeur de la table. | MUST |
| STD-20.4 | `for (k, v) in &m` / `for (k, v) in &mut m` parcourt la table dans l'**ordre croissant des clés**. `k: &K` n'est jamais modifiable ; `v: &V` ou `&mut V` suit l'emprunt. La table reste empruntée pendant toute la boucle (OWN-6.13) : `insert`, `remove` ou un autre accès dans le corps est `E-OWN-BORROW-CONFLICT`. | MUST |
| STD-20.5 | `insert` remplace la valeur d'une clé présente et rend l'ancienne (`Some`), sinon `None`. `remove` d'une clé absente rend `None` sans panic. Il n'y a pas d'indexation `m[k]`. | MUST |
| STD-20.6 | Complexité exigée : `insert`, `remove`, `contains_key`, `get`, `get_mut` en O(log n), `len` en O(1), un parcours en O(n) au total. | MUST |
| STD-20.7 | `clone()` (OWN-6.14) est disponible si `K` et `V` sont clonables : copie profonde, aucun objet du tas partagé. | MUST |
| STD-20.8 | Une valeur `Map` n'est pas comparable (`==` est `E-TYP-EQ`) et n'a pas de `to_string`. | MUST |

> **Compatibilité.** `Map` devient un nom de type réservé du prélude. Un
> programme Core 1.0 qui définissait son propre type `Map` est désormais en
> conflit. Aucun programme du dépôt ni de la conformance n'en définit.

```rv
// POSITIF
fn count(words: &Vec<String>) -> Map<String, i64> effects(alloc) {
    let mut m: Map<String, i64> = Map::new();
    for w in words {
        let n = match m.get(w) { Some(c) => *c, None => 0 };
        let _old = m.insert(w.clone(), n + 1);
    }
    m
}
// NÉGATIF — E-OWN-REF-ESCAPE (vue stockée)
fn f(m: &Map<i64, i64>) -> i64 { let o = m.get(&1i64); 0 }
// NÉGATIF — E-TYP-MISMATCH (clé flottante)
fn g() { let m: Map<f64, i64> = Map::new(); }
```

## 21. `Arena<T>` et `Handle<T>` (handles typés générationnels, RFC-UI-LANG-2)

Types du prélude, sans `use` ([`RFC-UI-LANG-2`](../../docs/rfc/RFC-UI-LANG-2.md),
acceptée par le responsable, UI-D20) :

```rv
impl Arena<T> {
    pub fn new() -> Arena<T> effects(alloc)
    pub fn len(&self) -> usize effects()
    pub fn is_empty(&self) -> bool effects()
    pub fn insert(&mut self, x: T) -> Handle<T> effects(alloc)
    pub fn contains(&self, h: Handle<T>) -> bool effects()
    pub fn get(&self, h: Handle<T>) -> Option<&T> effects()              // vue d'instruction (OWN-6.8)
    pub fn get_mut(&mut self, h: Handle<T>) -> Option<&mut T> effects()  // vue d'instruction
    pub fn remove(&mut self, h: Handle<T>) -> Option<T> effects()
}
```

| ID | Règle | Niveau |
|---|---|---|
| STD-21.1 | `Arena` et `Handle` sont des noms de types réservés du prélude, chacun à **un** argument de type (`Arena<i64, i64>` est `E-TYP-ARITY`). `Arena::new` et `insert` ont l'effet `alloc`. Ces méthodes sont la liste fermée : toute autre (dont `to_string`) est `E-RES-UNKNOWN`. | MUST |
| STD-21.2 | `Handle<T>` est un type **valeur** `Copy` et opaque (HDL-1) : un identifiant d'arène, un indice de place et une génération. Il est stockable partout (variable, champ, `Vec`, valeur ou clé de `Map`) et transmissible. Il n'a pas de champ accessible (`E-TYP-FIELD`), pas d'arithmétique (`E-TYP-MISMATCH`) ni d'opérateur d'ordre `< <= > >=` (`E-TYP-CMP`). `==` et `!=` comparent les trois composants. Un `Handle<A>` passé à une `Arena<B>` est `E-TYP-MISMATCH`. | MUST |
| STD-21.3 | `get`, `get_mut`, `contains` et `remove` rendent `None` / `false` pour un handle **périmé** (sa place a été libérée, ou réutilisée depuis) ou **étranger** (créé par une autre arène, y compris un clone) : jamais un autre élément, jamais de panic (HDL-2). | MUST |
| STD-21.4 | `remove` d'un handle valide rend l'élément, libère sa place et incrémente sa génération. Une place dont la génération atteint `2^24 - 1` est **retirée** : elle n'est plus jamais réutilisée, si bien qu'aucun handle ancien ne redevient valide (HDL-3). | MUST |
| STD-21.5 | Réutilisation **déterministe** (HDL-4) : `insert` prend la place libre de plus petit indice, sinon ajoute une place à la fin. Les identifiants d'arène sont attribués par un compteur du run, dans l'ordre de création (`Arena::new` et `clone`). Un programme donne les mêmes handles à chaque exécution, dans chaque voie. | MUST |
| STD-21.6 | `for (h, x) in &a` / `for (h, x) in &mut a` parcourt les éléments vivants dans l'**ordre croissant des indices de place** (HDL-5) ; `h: Handle<T>` est une copie, `x` un emprunt borné `&T` / `&mut T`. L'arène reste empruntée pendant toute la boucle : `insert`, `remove` ou un autre accès exclusif dans le corps est `E-OWN-BORROW-CONFLICT`. | MUST |
| STD-21.7 | `get` / `get_mut` rendent une **vue d'instruction** (HDL-6, comme STD-20.3) : objet d'un `match` dont les liaisons sont bornées au bras, pendant lequel l'arène reste empruntée (partagée pour `get`, exclusive pour `get_mut` ; un `insert` dans le bras est `E-OWN-BORROW-CONFLICT`). La stocker ou la retourner est `E-OWN-REF-ESCAPE`. Une écriture à travers `get_mut` modifie l'élément de l'arène. | MUST |
| STD-21.8 | `clone()` (OWN-6.14) d'une `Arena<T>` est disponible si `T` est clonable : copie profonde qui garde places et générations mais reçoit un **nouvel** identifiant d'arène (HDL-7, UI-D20) ; les handles de l'original y sont étrangers (STD-21.3). Une `Arena` n'est pas comparable (`==` est `E-TYP-EQ`) et n'a pas de `to_string`. | MUST |
| STD-21.9 | Limites, communes aux deux voies : au plus `2^20 - 1` arènes créées par run, au-delà `panic: too many arenas in this run` ; au plus `2^20` places par arène, au-delà `panic: arena is full`. | MUST |
| STD-21.10 | Une valeur `Arena` touche le tas : elle est refusée sous les profils `pure` et `rt` (`E-EFF-PROFILE`) et dans un module temps réel (INV-05), comme `Vec` et `Map` (HDL-8). | MUST |
| STD-21.11 | `Handle<T>` est une clé de `Map` (HDL-9, UI-D20) : l'ordre des clés est l'ordre lexicographique sur (identifiant d'arène, indice de place, génération). Cet ordre n'est exposé que par le parcours d'une `Map`. | MUST |
| STD-21.12 | Voies : la voie B (rustc) et la voie C (IR v1.8, interpréteur et JIT) implémentent §21 avec les **mêmes** handles et les mêmes limites ; un même programme y donne la même sortie (parité B/C vérifiée par différentiel). Comme tout programme `std::thread`, un programme qui envoie des handles entre threads reste sur la voie B. | MUST |
| STD-21.13 | Une `Arena` ne traverse jamais les threads (RFC-UI-LANG-2 §7) : un paramètre ou un résultat de `thread::spawn`, ou le type d'un canal, qui contient une `Arena` (directement, en argument de type, ou dans un champ ou une variante d'un type utilisateur) est `E-CONC-NOT-TRANSFERABLE`. Un `Handle<T>`, lui, traverse les threads comme toute valeur. | MUST |

> **Compatibilité.** `Arena` et `Handle` deviennent des noms de types
> réservés du prélude. Aucun programme du dépôt ni de la conformance n'en
> définit.

```rv
// POSITIF
struct Node { name: String, parent: Option<Handle<Node>> }
fn tree() -> usize effects(alloc) {
    let mut a: Arena<Node> = Arena::new();
    let root = a.insert(Node { name: String::from("root"), parent: None });
    let _c = a.insert(Node { name: String::from("child"), parent: Some(root) });
    let gone = a.remove(root);
    drop(gone);
    if a.contains(root) { 0 } else { a.len() }   // 1 : `root` est périmé
}
// NÉGATIF — E-OWN-REF-ESCAPE (vue stockée)
fn f(a: &Arena<i64>, h: Handle<i64>) -> i64 { let o = a.get(h); 0 }
// NÉGATIF — E-TYP-CMP (pas d'ordre sur un handle)
fn g(h: Handle<i64>, k: Handle<i64>) -> bool { h < k }
```

## 22. `std::ui` (flux de vue, RFC-STD-UI)

Module optionnel, importé par `use std::ui`. La RFC reste **PROPOSED** ;
cette section décrit la première tranche autorisée par UI-D22–UI-D25.

```rv
opaque type NodeId;

pub fn node(key: u64) -> NodeId effects(ui, alloc)
pub fn retire(id: NodeId) -> bool effects(ui, alloc)
pub fn emit_begin(id: NodeId) effects(ui, alloc)
pub fn emit_dir(id: NodeId, dir: u32) effects(ui, alloc)
pub fn emit_len(id: NodeId, prop: u32, kind: u32, value: f32) effects(ui, alloc)
pub fn emit_style(id: NodeId, prop: u32, value: f32) effects(ui, alloc)
pub fn emit_style_u32(id: NodeId, prop: u32, value: u32) effects(ui, alloc)
pub fn emit_style3(id: NodeId, prop: u32, a: f32, b: f32, c: f32) effects(ui, alloc)
pub fn emit_cursor(id: NodeId, kind: u32) effects(ui, alloc)
pub fn emit_text(id: NodeId, s: &str) effects(ui, alloc)
pub fn emit_end(id: NodeId) effects(ui, alloc)
pub fn snapshot() -> String effects(ui, alloc)
```

| ID | Règle | Niveau |
|---|---|---|
| STD-22.1 | `NodeId` est un handle générationnel opaque, `Copy`, comparable uniquement par `==`/`!=`. `node(key)` est idempotent tant que la clé est vivante. `retire` invalide l'ancien handle ; une réallocation de la même clé utilise une génération supérieure. | MUST |
| STD-22.2 | `emit_begin`/`emit_end` délimitent un arbre à une racine. Style et texte ne s'appliquent qu'au nœud courant. Une imbrication invalide, un handle périmé ou une valeur de registre inconnue est un panic au message fixe. | MUST |
| STD-22.3 | Registre v2 (UI-D26) : `dir` 0=Row/1=Column ; `len.prop` 0=width/1=height ; `len.kind` 0=Auto/1=Fixed/2=Fill. `style.prop` (troisième argument `f32`) : 0=padding, 1=gap, 2=offset_x, 3=offset_y, 4=scroll, 5=focusable, 9=border_width, 10=radius, 11=opacity, 12=shadow_width, 13=shadow_blur, 14=z_index, 15=visible, 16=align_main, 17=align_cross, 18=text_align, 19=ellipsis, 20=text_wrap, 21=cursor_tint. `emit_style_u32` porte les couleurs RGBA (`0xRRGGBBAA`) : `style.prop` 6=border_color, 7=background, 8=text_color ; toute autre propriété y est refusée. `emit_style3(id, prop, a, b, c)` porte les transformations 2D : 22=scale(`a`,`b`), 23=rotate(`a` en degrés), 24=translate(`a`,`b`) ; `c` doit être 0.0 (refus sinon), une valeur hors `±1e6` est refusée. `emit_cursor(id, kind)` admet `0..=15`. Longueurs, padding, gap, border_width, radius, shadow_width et shadow_blur sont finis et ≥0 ; offsets, z_index et alignements finis ; opacity et cursor_tint dans `[0,1]` ; booléens égaux aux bits de 0.0 ou 1.0. Toute propriété hors registre, toute couleur sur une propriété `f32` et toute propriété `f32` sur `emit_style_u32` sont refusées avec un message fixe. | MUST |
| STD-22.4 | La file est bornée à 1 000 000 événements, 64 Mio de texte, 2^20 emplacements et des générations 24 bits. `snapshot` rend le flux canonique versionné `ui-events-v2` (en-tête exact ; un consommateur refuse tout autre en-tête au lieu de deviner), les événements `style_u32`, `style3` et `cursor` s'écrivant `style_u32 <clé> <prop> <8 hex>`, `style3 <clé> <prop> <8 hex> <8 hex> <8 hex>` et `cursor <clé> <kind>`. Le flux avec clés décimales, flottants en bits hexadécimaux et texte UTF-8 échappé ; sa taille est plafonnée à 128 Mio ; le cumul comptable des snapshots rendus par transaction est plafonné à 128 Mio, chaque appel réservant sa taille plus 96 octets de surcoût tas/conteneur, et 1024 appels sont admis par transaction. Ces limites sont calculées avant allocation, au-delà `panic: ui: snapshot limit exceeded`. | MUST |
| STD-22.5 | `ui` est interdit par `pure` et `rt`. Toute instruction UI touche le tas et est refusée dans un module temps réel (INV-05). | MUST |
| STD-22.6 | La publication rustc, l'interpréteur IR v1.16 et le JIT exécutent le même runtime partagé et produisent le même snapshot octet pour octet. | MUST |
| STD-22.7 | `NodeId` appartient à la file du run et ne traverse pas `thread::spawn` ni un canal (`E-CONC-NOT-TRANSFERABLE`). Une cible de `thread::spawn` dont la fermeture transitive contient l'effet `ui` est également refusée, même si elle crée ses propres nœuds localement. | MUST |

## 23. `std::time` (horloges et attente)

```rv
pub fn now_ms() -> u64       effects(nondet)
pub fn monotonic_ms() -> u64 effects(nondet)
pub fn sleep_ms(ms: u64)     effects(nondet)
```

| ID | Sémantique | Niveau |
|---|---|---|
| STD-23.1 | `now_ms()` rend les millisecondes écoulées depuis 1970-01-01T00:00:00Z selon l'horloge murale du système (`0` si elle est réglée avant). Elle peut avancer ou reculer. | MUST |
| STD-23.2 | `monotonic_ms()` rend une durée en millisecondes qui ne recule jamais dans un processus. Son origine n'est pas spécifiée : seules les différences ont un sens. | MUST |
| STD-23.3 | `sleep_ms(ms)` bloque le thread appelant au moins `ms` millisecondes. **Dans un `async fn`, il bloque aussi l'exécuteur** : aucune autre tâche n'avance pendant l'attente ; le temps attendu compte dans un `task::timeout` englobant, évalué au retour. Il n'existe pas d'attente asynchrone. | MUST |
| STD-23.4 | Les trois fonctions portent l'effet `nondet` : `pure` les refuse (`E-EFF-PROFILE`), et `rt` les refuse aussi (`E-EFF-PROFILE`, EFF-4.12). | MUST |
| STD-23.5 | Sous `det` **sans journal**, l'horloge est virtuelle (DET-2) : `now_ms` et `monotonic_ms` lisent la même horloge, qui part de `0` ; `sleep_ms` l'avance de `ms` et rend la main sans attendre. `sleep_ms` n'est **pas** un point d'ordonnancement : une boucle qui attend un autre thread en dormant ne lui cède pas la main (utiliser `recv` ou `join`). | MUST |
| STD-23.6 | Avec `run --profile det --record F`, les horloges réelles sont lues, `sleep_ms` attend réellement, et les trois appels sont journalisés (comme les autres entrées, DET-9) ; `--replay F` rend les valeurs journalisées sans lire d'horloge ni attendre, et arrête le programme à la première divergence (DET-11). Dans les deux cas `sleep_ms` avance aussi l'horloge virtuelle de `task::timeout`. | MUST |
| STD-23.7 | La publication rustc (native et `wasm32-wasip1`), l'interpréteur IR et le JIT fournissent les trois fonctions. Aucun arrêt demandé (`SIGTERM`, `SIGINT`, Ctrl-C) n'est observable : ces signaux terminent le processus. | MUST |

```rv
// POSITIF
use std::time;

fn main() effects(nondet) {
    let start = time::monotonic_ms();
    time::sleep_ms(10);
    let elapsed = time::monotonic_ms() - start;
}

// NÉGATIF — E-EFF-UNDECLARED
fn f() effects() { time::sleep_ms(1); }
```
