# `std::ui` — file d’événements partagée (2026-11-29)

Base : `dev` @ `6157b67` (décisions UI-D22–UI-D25). Statut : `TESTED` sur
Linux x86-64, rustc 1.95.0. La RFC reste **PROPOSED** ; aucun gate n'est
déclaré `PASS`.

## Périmètre

- Sémantique : `NodeId` opaque, copiable et comparable ; effet `ui`, interdit
  par les profils `pure` et `rt` ; builtins `node`, `retire`, `emit_begin`,
  `emit_dir`, `emit_len`, `emit_style`, `emit_text`, `emit_end`, `snapshot`.
- Runtime partagé : `UiQueue` bornée (1 000 000 événements, 64 Mio de texte,
  2^20 emplacements, générations 24 bits), validation de l'imbrication et des
  valeurs, handles générationnels, snapshot déterministe.
- Publication : le même source Rust est embarqué dans le prélude ; file
  thread-local remise à zéro au début de `main` et de chaque test, puis
  validée à la fin.
- IR v1.14 : `UiNode`, `UiRetire`, `UiEmit`, `UiSnapshot`, validation typée
  exhaustive, toutes marquées comme accès tas/E/S.
- JIT : opcodes hôtes 74–82 sur l'ABI de tas existante, erreurs UI mappées à
  des panics aux messages fixes, file incluse dans la sortie d’exécution.

## Preuves ciblées

- `cargo test -p ravum-lang-jit --test ui_emit` : 4 tests réussis — parité
  interpréteur/JIT, handles périmés, IR mal typée, refus temps réel.
- `cargo test -p ravum-lang-cli --test jit_ui_rustc` : snapshot identique
  octet pour octet entre `ravum-lang run`, l’interpréteur et le JIT.
- `cargo test -p ravum-lang-codegen --test std_ui` : 5 tests réussis —
  snapshot, panic handle périmé, finish de `main`, reset/finish des tests.
- Tests du runtime partagé : limites, registre, validation numérique,
  générations et snapshot. La revue adverse a ajouté le refus transitif de
  `ui` dans `thread::spawn`, la reprise d'allocation après une place génération
  épuisée, le contrôle de version par `Module::validate` et un plafond de
  snapshot de 128 Mio calculé avant allocation, doublé d’un budget cumulé de
  128 Mio par transaction (taille + 96 octets de surcoût tas/conteneur) et de
  1024 appels maximum pour préserver la parité de limite du tas IR.

## Limites

Le prototype visuel `ui-shell` n’est pas encore intégré. Le runtime UI est un
flux de commandes renderer-neutre ; l’adaptation vers `ui-core::Desc`, les
entrées hôte et le remplacement à chaud de `view`/`update` restent à faire.
Aucune E/S hôte nouvelle, aucune dépendance nouvelle, aucun ADR ratifié.
