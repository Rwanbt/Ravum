# Un fichier Rust par module — 29 décembre 2026

**Mesures locales et indicatives**, sur machine partagée (charge moyenne 4 à 5).
Base `e432e8ce`, comparée à la branche `perf/split-generated-modules`.

`rustc` compile désormais un fichier par module Ravum
(`.ravum/build/<identité>/gen/rvm_root/m<n>.rs`) au lieu d'un fichier unique.
Ces fichiers sont découpés dans le texte déjà généré, sans nouvelle émission.
`.ravum/gen/main.rs` et `--emit-rust` restent complets et identiques à l'octet.

## Mesures

Linux, rustc 1.95.0, debug, `.ravum` supprimé avant chaque essai, ordre alterné
AB/BA, verrou exclusif. Médianes du temps mural (ms).

| Projet | Lignes Ravum | Commande | n par côté | Avant | Après |
|---|---:|---|---:|---:|---:|
| 1k | 1 140 | build | 16 | 503 | 497 |
| Ledger (`2506c892`) | — | build | 12 | 835 | 835 |
| 10k | 9 834 | build | 10 | 1 107 | 1 068 |
| 100k, 260 modules | 98 286 | build | 4 | 16 230 | 7 660 |
| 1k | 1 140 | test | 6 | 566 | 560 |
| 10k | 9 834 | test | 6 | 1 312 | 1 254 |
| 100k, 260 modules | 98 286 | test | 2 | 19 287 | 9 754 |

À 100k, `rustc` passe d'environ 13,4 s à 4,7 s. Sorties et codes identiques dans
chaque série. Aucune perte visible sur les petits projets, donc aucun seuil. La
taille de `.ravum` après un build ne change pas (écart inférieur à 1 %).
Un gros module unique ne gagne rien : le découpage suit les modules.

## Garanties

- L'identité couvre les sources et la version du générateur (augmentée), dont
  les fichiers sont une fonction déterministe. Le manifeste et le verdict portent
  cette identité, pas une empreinte de chaque fichier généré.
- Chaque build réécrit tous les fichiers. Rien de ce qui se trouve dans `.ravum`
  n'est réutilisé ; un fichier ajouté n'est pas lu, un lien n'est pas suivi.
- Les noms sont numérotés : `case` et `Case` ne se confondent pas sous Windows.
- Tests : `split_modules.rs` (modules édités, supprimés, abîmés ou plantés, liens,
  builds concurrents, reproductibilité, release, test).

## Incrémental rustc : non activé, décision H-9

Aujourd'hui `RAVUM_INCREMENTAL=1` ne réutilise aucun objet : la source change de
chemin à chaque édition, et le chemin `-o` à chaque build. Vérifié avec `rustc`
seul : même `-o`, 87 objets réutilisés sur 87 ; autre nom ou autre dossier, 0.

Avec des chemins stables, `rustc` lie les objets du cache **sans vérifier leur
contenu**. Essai : dans le cache, un texte remplacé dans un `.o` ; même source,
mêmes chemins ; l'exécutable affiche le texte modifié. Un projet peut livrer son
propre `.ravum` : l'activer par défaut à cet endroit ferait exécuter du code
absent des sources. C'est une confiance nouvelle, à décider par le responsable.

Gain possible, relevé par le diagnostic préalable et non remesuré ici : 1,7 à
2,2 s de `rustc` après édition à 100k, 6,1 s à froid. À traiter aussi : verrou sur
les chemins stables, taille du cache, reproductibilité des binaires.

## Reproductibilité selon la plateforme

- Linux : deux builds du même instantané donnent le même exécutable.
- macOS : seuls le code et les données sont comparés. La table de débogage nomme
  les objets de `out/<pid>-<n>/`, donc l'UUID et la signature changent aussi.
  Le fichier unique a le même défaut : constaté sous Linux en compilant Ledger
  pour `aarch64-apple-darwin` (lien par `ld64.lld`), objets identiques mais
  exécutables différents, avec et sans découpage.
- Windows : non comparé (horodatage de l'éditeur de liens).

## Non vérifié

- Mesures de temps sous Windows et macOS : `NOT_RUN`.
- `wasm32-wasip1` : `NOT_RUN` (cible absente). Les sources découpées du projet 10k
  compilent pour `wasm32-unknown-unknown`, sans exécution.
