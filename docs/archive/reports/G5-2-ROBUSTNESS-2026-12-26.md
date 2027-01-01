# G5.1 (suite) et G5.2 — Inventaire `unsafe` et entrées hostiles

- **Date** : 2026-12-26. **Base** : `dev` `20ec505`. Linux, compilateur debug. Aucune mesure de performance.

## 1. Inventaire `unsafe` (D1 à D4 de G5-1)

- D1 : `tools/unsafe_audit.py` compare désormais chaque fichier `.rs` du dépôt
  aux comptes du registre `UNSAFE-INVENTORY.md` §6, et verrouille les racines de
  `ir`, `incr`, `audio` et `jit`. Les contrôles antérieurs sont inchangés. Un
  test montre l'échec sur un fichier `unsafe` non listé.
- D2 : `forbid(unsafe_code)` ajouté à `ravum-lang-incr`. D3, D4 : texte corrigé,
  sites manquants ajoutés.
- Limite : un comptage ne juge pas la sûreté ; un remplacement à nombre constant passe.

## 2. Sondes d'entrées hostiles (binaire `ravum-lang`)

| Cas | Résultat observé |
|---|---|
| Sorties de `.ravum` tronquées, vidées, remplacées par du bruit, puis `build` | reconstruites, artefact exécutable |
| `ravum.lock` tronqué, non UTF-8, 2 Mo | refus `E-MOD-LOCK`, `E-UNSUPPORTED-TOKEN`, `E-LIMIT-FILE-SIZE` |
| `.ravum` fichier, cache ou paquet en lecture seule | refus avec chemin et cause |
| Écriture limitée (`RLIMIT_FSIZE`, substitut du disque plein) puis relance | refus explicite, puis succès |
| `SIGKILL` du groupe à 0,05 / 0,3 / 0,8 / 1,5 s puis relance | succès (instants non garantis à une étape précise) |
| Imbrications extrêmes, fichier de 9 Mo, NUL, UTF-8 invalide, type récursif, 30 000 fonctions | refus ou succès ; aucune panique ni blocage |
| LSP : en-têtes invalides, longueur énorme, corps tronqué, JSON invalide ou profond, paramètres absurdes | erreur explicite et arrêt, ou réponse ; aucune panique |

## 3. Défaut corrigé

LSP : une ligne d'en-tête sans fin était accumulée sans borne avant refus (200 Mo
acceptés lors de la sonde). Limite de 8 Kio ; test
`rpc::tests::a_header_line_without_end_is_refused_at_the_limit`, en échec avant.

Test ajouté : `ravum-lang-cli/tests/damaged_cache.rs`.

## 4. Constats non corrigés

- Diagnostics sur ligne très longue : chaque diagnostic recopie la ligne.
  200 Ko de parenthèses produisent 17,6 Mo de sortie ; 800 Ko en chaîne, 1,6 Mo.
  À traiter avec G6 (fenêtrer l'extrait).
- LSP : un corps JSON invalide arrête le serveur au lieu de répondre `-32700`.
- Daemon : après authentification (et sur stdin), la longueur d'une requête n'est
  pas bornée. Une limite dépend de la taille maximale des fichiers transmis :
  décision à prendre.

## 5. Non couvert (`NOT_RUN`)

`watch` et JIT (zone d'un autre agent), redémarrage du daemon et cache corrompu
(déjà testés dans `daemon_integration.rs`, non sondés ici), vrai disque plein,
limites réseau, Windows et macOS, fuzzing.
