---
name: ravum
description: Écrire, corriger et vérifier du code Ravum Core 1.0 (.rv) — diagnostics de ravum-lang check, table Vu/Cause/Écrire, exemples seen/write. Utiliser dès qu'on écrit un fichier .rv, qu'on corrige un code E-*/W-* affiché par le compilateur, ou qu'on maintient skills/ravum.
---

# Skill Ravum — Core 1.0 (DRAFT)

Ce skill donne la boucle de correction pour du code **Ravum Core 1.0**, le
sous-ensemble DRAFT fusionné dans `main` (voir `AGENTS.md` du dépôt). Il ne
change aucune règle du mandat : ni ADR accepté, ni test désactivé, ni diagnostic
affaibli.

## Boucle source → diagnostic → correction

1. Écrire le fichier `.rv`.
2. Vérifier : `ravum-lang check fichier.rv` (code de sortie `1` si erreur
   `error`, `0` si seul un `warning`). Localement :
   `cargo run -p ravum-lang-cli -- check fichier.rv`.
3. Lister les codes sans bruit : `ravum-lang check fichier.rv --json`, champ
   `diagnostics[].code` (le **message** n'est pas stable, le **code** l'est —
   DIAG-1.2).
4. Chercher le code dans la table
   [`references/errors.md`](references/errors.md) : colonnes **Vu** (code +
   phase + arguments éventuels de `check`), **Cause**, **Écrire** (correction
   + lien vers l'exemple).
5. Ouvrir l'exemple associé : `references/examples/<CODE>/seen.rv` est le
   programme qui **doit émettre** le code ; `write.rv` est la correction qui
   **doit passer** `check` sans aucun diagnostic.
6. Appliquer la correction, relancer l'étape 2 jusqu'à zéro erreur.

Exemple rapide :

```text
E-RES-UNKNOWN (resolve) → nom non qualifié → chemin avec "::" :
io::println(...) au lieu de io.println(...)
```

## Garde-fous (ne pas contourner)

- **DIAG-1.5** : une erreur n'est jamais rétrogradée en avertissement. Aucune
  option, attribut ou variable d'environnement ne sert à obtenir du vert.
- **DIAG-1.6** : la liste des avertissements est fermée
  (`W-RES-UNUSED-IMPORT`, `W-OWN-UNUSED-VARIABLE`, `W-DEPRECATED`). Un
  `W-` inconnu du registre est un bug à signaler, pas à ignorer.
- Préfixer un nom par `_` supprime `W-OWN-UNUSED-VARIABLE` (DIAG-1.9) ;
  c'est la seule façon légitime de taire cet avertissement.
- Les profils `--profile pure` et `--profile rt` interdisent des effets
  (`E-EFF-PROFILE`) : ne pas retirer la vérification pour la faire passer.
- Si la source est incomplète ou le correctif incompatible : conserver la
  version saine (fail-closed), ne pas tronquer le fichier.

## Entretien du skill (régénération et preuves)

- `references/errors.md` est **généré** : ne pas l'éditer à la main.
  Régénérer avec `python tools/gen_error_table.py` après toute modification
  de `spec/language/diagnostics.md` §3 (causes) ou de
  `references/error_fixes.json` (corrections).
- Fraîcheur vérifiée en CI : `python tools/gen_error_table.py --check` sort 1
  si la table committée diffère, et
  `python3 -m unittest discover -s tools/tests` compare la table committée au
  rendu régénéré (job `gate-contracts.yml`).
- Compilation des exemples en CI : `cargo test -p ravum-lang-cli --test
  skill_error_examples` — chaque `seen.rv` doit émettre son code et chaque
  `write.rv` doit passer `check` proprement.
- Ajouter un code à la table = ajouter l'entrée dans `error_fixes.json` +
  le couple d'exemples + régénérer. Un code absent de
  `spec/language/diagnostics.md` §3 fait échouer la génération.

## Sources (ordre de lecture)

1. `AGENTS.md` du dépôt (mandat) puis `docs/architecture/STATUS.md`.
2. `spec/language/diagnostics.md` : §2 sévérités/codes de sortie, §3 registre
   canonique, §4 ordre des phases.
3. `spec/language/unsupported.md` pour les codes `E-UNSUPPORTED-*`.
4. `README.md` §Commandes pour la CLI complète.

Portée honnête : ce skill décrit des outils et des exemples localisés ; il ne
prouve aucunement la correction du compilateur. Les preuves sont celles des
tests cités, liées au SHA du commit.
