![Ravum](https://raw.githubusercontent.com/Rwanbt/Ravum/main/assets/ravum-banner.jpg)

# Ravum

[English](README.md)

Ravum est un langage de programmation de recherche autour d'une question :
**jusqu'où peut-on modifier un programme en marche sans l'arrêter, sans perdre
son état et sans activer du code non vérifié ?**

C'est un langage à typage statique, fondé sur la possession (*ownership*), avec
des effets déclarés et sans ramasse-miettes imposé dans les programmes natifs. Le
compilateur, un JIT, un interpréteur, un serveur de langage et un lanceur de
tests sont dans ce dépôt.

> **Statut : projet de recherche, expérimental, développement ralenti.** Aucune
> version publiée, aucune promesse de stabilité, aucun audit externe. Ne pas
> l'utiliser en production. Aucune grande fonction nouvelle n'est prévue ; le
> code, les tests et les mesures sont publiés pour que d'autres puissent
> réutiliser les idées.

## Ce qui mérite un coup d'œil

- **Un rechargement à chaud qui ne perd pas de mise à jour.** Une nouvelle
  version est adoptée entre deux appels, jamais pendant. Si le type de l'état a
  changé, une fonction `migrate` le convertit. Une version qui ne compile pas, ne
  migre pas ou ne démarre pas est refusée, et l'ancienne continue avec son état.
  Un événement qui fait paniquer `step` est rejoué sur la version précédente, ou
  gardé jusqu'à la correction suivante. Cela vaut tant que le processus hôte vit ;
  les effets externes peuvent se répéter. ([règles](spec/language/reload.md))
- **Un profil temps réel.** `--profile rt` refuse à la compilation les
  allocations, les appels bloquants, la récursion, les paniques non écartées
  et les chaînes d'appels qui dépassent un budget de pile, pour les fonctions
  audio. Il ne borne pas les boucles et ne garantit pas un temps réel strict. ([effets](spec/language/effects.md))
- **Trois moteurs comparés entre eux.** Le natif (par `rustc`), le JIT
  (Cranelift) et un interpréteur de référence exécutent les mêmes programmes et
  doivent être d'accord.
- **Des exécutions déterministes.** `--profile det` choisit l'ordre des threads à
  partir d'une graine et utilise une horloge virtuelle. Il sait aussi enregistrer
  les entrées d'une exécution, puis les rejouer.
- **Des règles reliées aux tests.** La spécification numérote ses règles, et un
  outil liste chaque règle testable absente de la table des fonctions, qui
  renvoie aux tests.

## Exemple

[`examples-dogfood/counter-reload`](examples-dogfood/counter-reload) compte les
lignes et les mots lus sur l'entrée standard :

```rust
struct State { lines: i64, words: i64 }

fn init() -> State { State { lines: 0, words: 0 } }

fn step(state: State, line: String) -> State {
    let mut words = state.words;
    for w in line.split(" ") {
        if !w.is_empty() { words += 1; }
    }
    State { lines: state.lines + 1, words: words }
}

fn main() {}
```

```bash
ravum-lang watch --reload examples-dogfood/counter-reload
```

Tapez quelques lignes, modifiez `step`, enregistrez : le nouveau code continue
avec les anciens compteurs.

## Démarrage rapide

Linux x86-64 est la cible principale. Il faut Rust `1.95.0` (`rustup` lit
`rust-toolchain.toml`).
`rustc` est aussi nécessaire à l'usage : la compilation native passe par lui.

```bash
cargo build -p ravum-lang-cli --bin ravum-lang
./target/debug/ravum-lang doctor
./target/debug/ravum-lang run examples/hello
```

Lisez ensuite [Écrire un service](docs/guide/WRITE-A-SERVICE.md), vérifié en CI.
[L'installation](docs/release/INSTALL.md) couvre Windows et l'installation pour
un utilisateur ; les plateformes sont dans la
[matrice](docs/qualification/PLATFORMS-MATRIX.md).

## État mesuré

| Quoi | Résultat | Où |
|---|---|---|
| Tests du dépôt | 3 089 réussis, 0 échec, 33 ignorés | `110d5802`, Linux |
| Corpus de conformité, avec compilation native | 956 réussis, 0 échec, 2 sautés (propres à Windows) | `110d5802`, Linux |
| Accord des trois moteurs | 205 programmes sur 205 ; 3 autres refusés par l'IR | `c08800e` |
| De l'enregistrement à l'activation, JIT, application d'essai | p95 de 71 ms pour un corps de fonction | [rapport](docs/archive/reports/G5-1-GC-PAUSES-AND-WATCH-LATENCY-2026-12-27.md) |
| Petit modèle d'IA local, 8 tâches | 54/80 en Ravum (55/80 avec des notes sur le langage), **64/80 en Rust** | [rapport](benchmarks/agent-productivity/results/campaign-local-B.md) |

Les durées viennent d'une seule machine de bureau partagée et sont indicatives.
La dernière ligne est un résultat négatif : sur ces tâches, Ravum était derrière
Rust, en réussite et en coût. Une
[campagne suivante](benchmarks/agent-productivity/results/campaign-local-C/REPORT.md),
sur six autres tâches, n'a pas permis de conclure sur le coût.

## Limites

- Les contrats sont vérifiés à l'exécution. Il n'y a pas de moteur de preuve
  général.
- `test` ne réutilise ses résultats que si tous les tests sont purs et que rien
  n'a changé ; il ne choisit pas les tests concernés par une modification.
- Pas de TLS, de gestion des signaux, de fermetures, de traits ni de registre de
  paquets.
- Le rechargement à chaud du JIT ne garde l'état que pour les blocs audio (DSP),
  sans `String` ni `Vec`. Celui du natif accepte les deux.

La liste complète est dans [KNOWN-LIMITATIONS.md](KNOWN-LIMITATIONS.md) et
[`unsupported.md`](spec/language/unsupported.md).

## Dépôt

| Chemin | Contenu |
|---|---|
| `crates/ravum-lang-*` | Le langage : analyse, vérification, génération de code, IR, JIT, CLI, LSP |
| autres `crates/ravum-*` | Une expérience distincte : outils de développement continu pour du code Rust existant |
| `spec/language/` | Spécification du langage (brouillon) |
| `conformance/` | Programmes à accepter ou à refuser |
| `examples/`, `examples-dogfood/`, `packages/` | Programmes et paquets |
| `benchmarks/`, `evidence/` | Protocoles et résultats bruts |
| [`docs/`](docs/README.md) | Guides, architecture, qualification, archives |

```text
.rv -> syntaxe -> noms -> types -> effets -> possession -> Rust -> rustc -> natif
                                                        \-> IR -> JIT ou interpréteur
```

## Contribuer

Les rapports de bugs avec un petit programme sont bienvenus. Voir
[CONTRIBUTING.md](CONTRIBUTING.md) et [SECURITY.md](SECURITY.md).

Ravum a été conçu et dirigé par une seule personne, et la plus grande partie de
son code a été écrite avec des agents de programmation IA. L'historique Git le
montre.

## Licence

[MIT](LICENSE-MIT) ou [Apache-2.0](LICENSE-APACHE), à votre choix. Les programmes
écrits en Ravum n'héritent pas de la licence du compilateur.
