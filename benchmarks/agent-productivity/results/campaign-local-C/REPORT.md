# G2 — campagne 4, jeu retenu gelé, modèle local (`local-A`), 2026-12-28

Base `cef2fdda`, lot `2e3bc586…adf82`, préenregistrement `a5d01ab8…` (08:01:38+01:00, avant le premier appel).
180 essais sur 180, 0 erreur d'infrastructure, 0 réponse tronquée, 359 appels modèle et 359 échanges.
Une seule tranche (08:01:47 → 08:53:48) ; la reprise n'a donc pas servi.

## Résultat

**Critère principal : `NA`** pour les deux conditions Ravum (tokens et temps) : h1 n'a aucun succès,
dans aucune des trois conditions. Aucune conclusion sur le coût Ravum/Rust.

| Condition | Succès | dont au 1er cycle | Cycles | Tokens entrée | Tokens sortie | Temps total |
|---|---|---|---|---|---|---|
| `ravum-nodoc` | 50/60 | 47 | 113 | 96 631 | 24 322 | 971 s |
| `ravum-compact` | 50/60 | 47 | 113 | 174 265 | 24 401 | 1 126 s |
| `rust` | 47/60 | 43 | 133 | 118 564 | 26 874 | 1 024 s |

| Coût cumulé par succès (secondaire) | Cycles | Tokens entrée | Tokens sortie | Temps |
|---|---|---|---|---|
| `ravum-nodoc` | 2,3 | 1 933 | 486 | 19,4 s |
| `ravum-compact` | 2,3 | 3 485 | 488 | 22,5 s |
| `rust` | 2,8 | 2 523 | 572 | 21,8 s |

Écart de succès avec Rust (secondaire) : +5,0 points [+1,7 ; +10,0] pour chaque condition Ravum.
**Il vient entièrement de h5** ; les cinq autres tâches ont le même nombre de succès partout.
L'intervalle porte sur les répétitions de ces six tâches, pas sur des tâches nouvelles.

## Par tâche (succès sur 10 ; médianes cycles / tokens entrée / tokens sortie / temps)

| Tâche | `ravum-nodoc` | `ravum-compact` | `rust` |
|---|---|---|---|
| h1 | 0 — 6 / 7280 / 1231 / 52,9 s | 0 — 6 / 11420 / 1231 / 60,8 s | 0 — 6 / 6681 / 1059 / 44,2 s |
| h2 | 10 — 1 / 432 / 207 / 7,8 s | 10 — 1 / 1122 / 207 / 9,2 s | 10 — 1 / 403 / 180 / 6,3 s |
| h3 | 10 — 1 / 344 / 240 / 8,6 s | 10 — 1 / 1034 / 250 / 10,2 s | 10 — 1 / 319 / 204 / 6,8 s |
| h4 | 10 — 1 / 396 / 191 / 7,4 s | 10 — 1 / 1086 / 191 / 8,8 s | 10 — 1 / 367 / 146 / 5,5 s |
| h5 | 10 — 1 / 457 / 298 / 10,3 s | 10 — 1 / 1147 / 269 / 10,9 s | 7 — 2,5 / 1800 / 587 / 20,2 s |
| h6 | 10 — 1 / 502 / 196 / 7,8 s | 10 — 1 / 1192 / 196 / 9,1 s | 10 — 1 / 473 / 149 / 5,7 s |

Intervalles de Wilson 95 % : 10/10 [0,72 ; 1] ; 7/10 [0,40 ; 0,89] ; 0/10 [0 ; 0,28].

## Analyse post hoc (non préenregistrée, descriptive)

Rapport à Rust, moyenne géométrique par tâche du coût par succès, sans intervalle :

| Ensemble | Condition | Entrée | Sortie | Temps | Cycles |
|---|---|---|---|---|---|
| h2–h6 (sans h1) | `nodoc` | 0,71 | 0,90 | 0,94 | 0,77 |
| h2–h6 | `compact` | 1,84 | 0,91 | 1,11 | 0,78 |
| h2, h3, h4, h6 (10/10 partout) | `nodoc` | 1,07 | 1,22 | 1,29 | 1,00 |
| h2, h3, h4, h6 | `compact` | 3,03 | 1,28 | 1,59 | 1,05 |

Sur les tâches que tous réussissent, Ravum coûte plus de tokens et de temps que Rust. L'avantage
global apparent vient de h5.

Lecture des échecs (échanges relus partiellement) :
- h1 : sorties fausses, sans erreur de compilation ; dans les essais relus (Rust et `nodoc`), le modèle
  corrige le reste négatif mais laisse le quotient tronqué vers zéro. Échec commun, non discriminant.
- h5 Rust : fenêtre ou index faux, et des erreurs de type (`E0308`) sur certains cycles.
- Les notes compactes ne changent ni le nombre de succès ni le total des cycles (113), mais les cycles passent de 10 à 12 sur h3 et de 13 à 11 sur h5. Elles ajoutent des tokens d'entrée.

## Écarts au plan

1. Lot gelé en lecture seule, que `run.py` ne peut pas exécuter tel quel (il copie les permissions) :
   copie inscriptible, identique selon `TASKS.sha256`, passée à `--tasks`. Lot gelé inchangé (vérifié
   après). Mêmes 66 verdicts `verify` que le journal du lot. Un premier `verify` sur le lot a échoué
   pour cette raison, avant tout appel modèle.
2. Binaire Ravum reconstruit : empreinte différente de celle du manifeste du lot.
   Le même code compilé aux deux emplacements reproduit les deux empreintes : des chemins
   absolus de sources générées par Cranelift sont intégrés au binaire. Avec un préfixe de chemin
   normalisé, les deux compilations donnent la même empreinte. Sur 76 sources distinctes,
   les codes de retour, diagnostics, 74 exécutables produits et sorties testées sont identiques.
   Comparaison limitée à `build`, sous Linux avec rustc 1.95.0 ; ni JIT ni `watch` testés ici.
3. `TMPDIR=/var/tmp` (campagne 3 : `/tmp`).

## Limites

- Six petites CLI en un fichier, entiers valides, sans concurrence ni application réelle.
- Tâches faciles pour ce modèle (quatre réussies 10/10 partout) ou bloquante (h1) : peu discriminant.
- Auteur du lot informé des campagnes antérieures ; « indépendant » ne veut pas dire tiré au hasard.
- Un seul petit modèle local, raisonnement désactivé ; répétitions peu indépendantes (température 0,2,
  parfois une seule réponse distincte sur dix).
- Temps indicatifs : machine et carte graphique partagées, compilateurs en profil dev.
- Non comparable aux campagnes 2 et 3 (tâches différentes). Données et calculs relus indépendamment.

## Fichiers

`results-anonymised.jsonl` (sans prompts, ni chemins, ni identité du modèle ; tâches réduites à h1–h6),
`run-report.txt` (sortie de `run.py report`).
