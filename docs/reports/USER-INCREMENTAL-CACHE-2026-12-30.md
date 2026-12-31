# Cache incrémental `rustc` par utilisateur — 30 décembre 2026

Applique la décision DEC-1230-4 (H-9, option b). **Mesures locales et
indicatives**, Linux, rustc 1.95.0, debug, machine partagée (charge 4 à 7).

## Comportement

- Builds de développement (`build`, `run`, `test`, `watch` sans `--release`).
  Jamais en `--release`, jamais en CI : `CI`, `BUILDKITE`, `CODEBUILD_BUILD_ID`,
  `GITHUB_ACTIONS`, `GITLAB_CI`, `JENKINS_URL`, `TEAMCITY_VERSION` ou `TF_BUILD`
  défini (ni vide, ni `false`, ni `0`). Un autre service doit définir `CI`.
- Emplacement : `RAVUM_CACHE_DIR`, sinon `$XDG_CACHE_HOME/ravum`
  (`~/.cache/ravum`), `~/Library/Caches/ravum` sous macOS ; puis `incremental/`.
  Aucun fichier du projet ne le choisit.
- Une entrée par (chemin canonique du projet, `rustc`, générateur, cible, type de
  crate, options) : sources et `-o` à chemins stables, sous un verrou. Entrée
  occupée : build sans cache, sans attendre. Le verrou est aussi tenu par
  `rustc` si `ravum-lang` est tué.
- Plafond : `RAVUM_INCREMENTAL_MAX_MB` (2048), éviction de l'entrée la moins
  récemment utilisée ; une entrée plus grosse que le plafond n'est pas gardée.
- `RAVUM_INCREMENTAL=0` désactive ; `ravum-lang cache status|clean --user`.
  `cache clean` sans `--user` ne change pas.

Vérifications : crates du langage 2 439 réussis, 0 échec, 31 ignorés (cache
actif) ; conformance avec build 956 réussis, 2 `SKIP` ; perf-guard réussi ;
seuils de couverture (sema, génératrice) tenus ; clippy Linux et Windows (cible
croisée). Aucun test exécuté sous Windows ou macOS.

## Confiance

`rustc` lie les objets du cache **sans vérifier leur contenu**. Le cache est donc
utilisé seulement si, sinon build sans cache avec un avertissement :

- il est hors du projet (le paquet, ou le dossier d'un fichier compilé seul :
  un fichier seul placé à la racine du home n'a donc pas de cache), de tout dossier avec `ravum.toml` et de tout `.ravum` ;
- ses dossiers sont à l'utilisateur, en 0700, sans lien symbolique ;
- aucun dossier parent n'appartient à un tiers ou n'est modifiable par le groupe
  ou les autres (sauf bit collant).

Un home ou un `~/.cache` modifiable par le groupe (`umask 002`) est donc refusé.
Les ACL ne sont pas examinées.

**Reste accepté (option b)** : tout programme lancé sous le même compte, y compris
un programme Ravum construit depuis un projet non fiable et exécuté, peut altérer
le cache et donc les builds de développement suivants.

**Panne du cache** : si l'écriture des sources, `rustc` ou la copie du résultat
échoue avec le cache (dossier abîmé, non inscriptible, disque plein), l'entrée est
supprimée, un avertissement est affiché et le build recommence sans lui. Un
`incr/` seulement non inscriptible est ignoré par `rustc` lui-même. Un objet modifié mais valide est lié tel quel : rien
ne le détecte. Vider : `cache clean --user`.

**Windows** : droits d'accès non vérifiés (aucune API dans la bibliothèque
standard), donc **aucun cache**. Décision à prendre si le gain y est voulu.

## Ce qui change pour la reproductibilité

- `--release` et CI : commande `rustc`, manifeste et verdict inchangés.
- Debug avec cache : le binaire **peut différer en octets** d'un build neuf de la
  même identité (découpage en unités de code, chemins de débogage). Le
  comportement observé est identique sur les séquences testées. Le manifeste
  porte `"incremental": true` et le verdict ajoute le cache à
  `trusted_toolchain`. L'identité atteste les entrées, jamais les octets du
  binaire ; avec cache, elle n'atteste pas non plus le contenu des objets liés.
- Les informations de débogage désignent les sources dans le cache, qui
  disparaissent avec l'entrée. `.ravum/build/<identité>/gen` reste écrit.

## Mesures

Médianes en ms, `build`, même binaire avec `RAVUM_INCREMENTAL=0` (off) ou avec
cache (on), ordre alterné, verrou. « Premier » : ni `.ravum` ni cache.
« Après édition » : une fonction ajoutée.

| Projet | n | Premier off → on | `rustc` | Après édition off → on | `rustc` | Taille du cache |
|---|---:|---|---|---|---|---:|
| 1k | 8 | 490 → 620 | 427 → 560 | 501 → **274** | 435 → 203 | 20 Mo |
| 10k | 6 | 1 029 → 1 275 | 777 → 1 016 | 1 056 → **583** | 801 → 325 | 32 Mo |
| 100k | 4 | 7 306 → 8 259 | 4 518 → 5 479 | 7 213 → **4 441** | 4 415 → 1 563 | 150 Mo |
| Ledger | 6 | 831 → 1 079 | 766 → 1 006 | 853 → **351** | 784 → 274 | 35 Mo |

Le **premier** build d'un projet coûte 13 à 30 % de plus. Sorties et codes
identiques. Seule différence vue dans la suite : le message de panique par
défaut de Rust (threads, lanceur de tests) cite le fichier Rust généré, qui est
alors dans le cache au lieu de `.ravum/build/<identité>/gen`. Non mesuré : `test`, macOS (`NOT_RUN`), `wasm32-wasip1` (`NOT_RUN`).
