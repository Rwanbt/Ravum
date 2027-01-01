# Verdict de build (`<artefact>.verdict.json`)

> Statut : DRAFT Core 1.0, `schema_version` 1. Inspiré de
> `NAME.verdict.axioms` (Rattle) : le fichier énumère ce que le build
> **suppose**, pas ce qu'il prouve. Il n'établit aucun gate et aucun `PROVED`.

Chaque `ravum-lang build` réussi publie, à côté de l'artefact et de son
manifeste `<artefact>.build.json`, un fichier `<artefact>.verdict.json`
(par exemple `.ravum/bin/hello.verdict.json`). Il est écrit **atomiquement**
(fichier temporaire voisin puis `rename`), après l'artefact : un build en échec
ou périmé laisse le verdict précédent intact. Les autres commandes qui publient
un artefact par le même pipeline (`run`, `test`, `watch`) l'écrivent aussi.

## Contenu

| Champ | Sens |
|---|---|
| `schema_version` | version du format (1) ; incrémentée à tout changement incompatible |
| `artifact` | nom de fichier de l'artefact |
| `build` | identité `sha256:`, digests sources/dépendances, crate, `release`, `opt_level` |
| `toolchain` | version de `ravum-lang`, générateur, `rustc --version` |
| `backend` | `kind: "rustc"` (voie B) et cible (`host` ou triple) |
| `effect_profile` | profil d'effets de l'analyse (`core`, `pure`, `rt`, `det`) |
| `assumptions.extern_functions` | chaque fonction `extern "C"` : chemin, symbole, ABI, bibliothèque, signature, position ; `kind: "assumption"`, `verification: "unverified"` |
| `assumptions.trusted_toolchain` | composants de confiance non vérifiés (`rustc`, éditeur de liens, std Rust) |
| `unsafe_sites` | chaque mot-clé `unsafe` des sources `.rv` chargées (position) ; `verification: "manual-audit-required"` |
| `contracts` | clauses `requires` / `ensures` / `invariant` (id stable T19), tests qui les atteignent ; `verification: "runtime-checked"` |
| `status` | `unproved-runtime-checked` (ni `extern` ni `unsafe`) ou `unproved-with-assumptions` ; **jamais** `proved` |
| `proved` | toujours `false` |

## Déterminisme

Aucun horodatage ; chemins relatifs à la racine du paquet ; listes triées. Deux
builds d'un même instantané (y compris depuis deux répertoires différents)
produisent un verdict identique octet pour octet (test
`crates/ravum-lang-cli/tests/build_verdict.rs`). L'horodatage reste dans
`<artefact>.build.json`.

## Limites

* Les sites `unsafe` sont relevés lexicalement (mot-clé `unsafe` des
  sources `.rv` du paquet et de ses dépendances chargées) : un site n'est pas
  une preuve d'innocuité, et le code Rust généré ou les bibliothèques natives
  ne sont pas inspectés.
* Une fonction `extern` listée n'est pas vérifiée : sa signature, sa
  sécurité mémoire et ses effets réels sont **supposés**.
* Un contrat `runtime-checked` est évalué à l'exécution ; `exercised_by`
  dit quels tests l'atteignent, pas qu'il est vrai.
* Le verdict ne remplace ni l'audit externe (T4) ni le Go/No-Go (T12).
