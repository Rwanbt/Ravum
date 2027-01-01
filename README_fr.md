![Ravum](https://raw.githubusercontent.com/Rwanbt/Ravum/main/assets/ravum-banner.jpg)

# Ravum

[English](README.md)

**Ravum est un langage de programmation universel expérimental, conçu pour le
développement continu.**

Son ambition : réduire le temps total entre une idée et un logiciel vérifié qui
fonctionne, que le code soit écrit par un humain ou par une IA. Le programme est
analysé, compilé, vérifié et mis à jour pendant qu'on l'écrit, sans sacrifier les
performances natives, la sûreté mémoire ni le temps réel.

> **Statut : projet de recherche expérimental.** Aucune version publiée, aucune
> promesse de stabilité, aucun audit externe. Ne pas l'utiliser en production.

## La vision

Aujourd'hui, écrire, compiler, tester, prouver et déployer sont des étapes
séparées. Ravum cherche à en faire un seul flux continu, dans un seul langage, du
service web au traitement audio.

| Objectif | Où en est la recherche |
|---|---|
| **Développement continu** | Diagnostics pendant l'édition, compilation ciblée, rechargement à chaud avec migration de l'état |
| **Performance native, sans ramasse-miettes imposé** | Binaires natifs par `rustc`, JIT pour le développement |
| **Sûreté mémoire par défaut** | Possession et emprunts vérifiés, code non sûr isolé et inventorié |
| **Contrats et preuves honnêtes** | Contrats vérifiés à l'exécution ; preuve générale à construire |
| **Conçu pour les humains et les IA** | Diagnostics structurés, productivité des agents mesurée face à Rust |
| **Temps réel** | Profil `rt` et banc d'essai audio ; pas de garantie stricte |
| **Universalité** | Natif, WASI, HTTP, SQLite et audio explorés ; mobile, embarqué et GPU à venir |
| **Sobriété** | Visée : rester fluide sur une machine de 16 Go ; à qualifier |
| **Temps total jusqu'au logiciel vérifié** | L'objectif qui guide les autres ; gain pas encore démontré |

Ces objectifs sont détaillés dans la
[charte du projet](docs/architecture/PROJECT_INVARIANTS.md).

## Résultats de la recherche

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

## Licence

[MIT](LICENSE-MIT) ou [Apache-2.0](LICENSE-APACHE), à votre choix. Les programmes
écrits en Ravum n'héritent pas de la licence du compilateur.
