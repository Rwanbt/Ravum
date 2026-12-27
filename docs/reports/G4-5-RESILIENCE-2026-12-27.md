# G4.5 — Résilience du rechargement à chaud

- **Date** : 2026-12-27. **Base** : `dev` `ee613b1`. **Code mesuré** : `0e1e014`
  (campagne native) ; campagne JIT sur `c8b5392`, sans changement du JIT ensuite.
- **Machine** : Linux 7.0.0, 16 fils, 30 Gio, rustc 1.95.0, machine partagée.
  Les durées sont indicatives.

## 1. Inventaire

| Scénario | Tests avant | Ajouts |
|---|---|---|
| Compilation invalide | `hot_reload`, `watch_jit`, `watch_continuity` | — |
| Artefact ou build périmé | `watch_continuity`, `update_if` (`migrate.rs`) ; rien pour `watch --reload` | build périmé jamais activé |
| Migration invalide ou fautive | `migrate.rs`, `heap_state.rs` | `migrate` qui panique sous `--reload` |
| Panic, trap, module qui meurt | `hot_reload`, `hot_swap`, `dsp_hot` | arrêt du processus juste après activation |
| Schéma incompatible | `hot_reload`, `dsp_hot`, `watch_jit` | — |
| Épuisement contrôlé (carburant, pile) | `rt_budget`, `migrate.rs` | — |
| Éditions rapides | `hot_swap` (publication concurrente) | rafale sous `--reload`, événements en attente |
| Crash avant et après activation, redémarrage | aucun pour le rechargement | hôte tué puis relancé |
| Rollback | `hot_swap`, `dsp_hot`, `migrate.rs` | — |
| Fuites, ressources dupliquées | `heap_state`, `rt_lifecycle` | copies de modules, modules JIT refusés récupérés |
| Événement appliqué deux fois | `hot_reload` (état final exact) | oracle par événement (`hot_endurance.rs`) |

La campagne de 10 000 événements et 20 remplacements
(`twenty_compatible_edits_lose_no_event`) est conservée.

## 2. Défauts corrigés (`watch --reload`)

1. Un build dont les sources avaient changé pendant la compilation était
   activé, `migrate` compris. Il est désormais écarté.
2. Une copie de binaire restait sur disque à chaque remplacement ou refus,
   jusqu'à la sortie. Seules les copies encore utilisables sont gardées.
3. Avec des éditions enchaînées, l'hôte ne traitait qu'un événement par build ;
   la file, non bornée, grossissait (environ 6 Kio de RSS par remplacement).
   Aucun événement n'était perdu. La file est bornée à 1 024 lignes et un
   intervalle de scrutation sépare deux builds.

Les tests de 1 et 2 échouent sans la correction, comme celui de 3.

## 3. Campagnes exploratoires (ignorées par défaut)

```text
cargo test --release -p ravum-lang-jit --test hot_endurance -- --include-ignored --nocapture --test-threads=1
cargo test --release -p ravum-lang-cli --test hot_reload -- --ignored --nocapture
```

### JIT (`hot_endurance.rs`)

Pour chacune des deux entrées (DSP, `HostCall`) : 100 000 événements et
1 000 éditions tirées parmi compatible, migration, schéma refusé, `migrate`
fautif, corps fautif, périmée, retirée, rafale. Les 1 000 sont des tentatives :
environ 500 sont adoptées (494 à 510), 182 à 199 avec migration. Graines
20261227, 1 et 2 ; la graine se change par `RAVUM_ENDURANCE_SEED`.

À chaque événement, l'état est comparé à un modèle Rust (et la sortie DSP nomme
la version exécutée) : aucune activation invalide, aucune mise à jour perdue ou
doublée. Entre 10 % et 100 % de la session : 5 descripteurs et 2 fils
constants ; mappings 44 à 46 ; RSS en hausse d'au plus 232 Kio. Au plus
26 modules JIT vivants (borne testée : 32).

### Native (`watch --reload`)

100 000 événements, 1 000 remplacements (un `rustc` chacun, un sur cinq avec
migration), état final exact, 971 s.

| Remplacement | 1 | 100 | 300 à 1 000 |
|---|---|---|---|
| RSS hôte (Kio) | 7 224 | 7 504 | 7 528 (constant) |

Fils 3, descripteurs 8 ou 9, mappings 47, copies de modules 2. La mémoire des
processus modules n'est pas mesurée. L'état final vérifie le compte total, pas
l'ordre des événements.

## 4. Limites constatées, non corrigées

- Un hôte tué repart de `init` : la copie de l'état (HR-1.10) est en mémoire de l'hôte.
- Un hôte tué laisse son répertoire `.ravum/watch/reload-<pid>`.
- Des éditions plus rapides que le build, sans pause, retardent indéfiniment
  l'activation (comme `watch`).
- JIT : le code d'une version refusée ou retirée reste chargé jusqu'à ce que le
  runner ait adopté deux versions plus récentes. Cent `migrate` fautifs
  d'affilée ont donné 101 modules, récupérés ensuite.

**Corrigé après cette campagne** (DEC-1227-1, HR-1.10, HR-1.11,
`hot_reload_no_loss.rs`) : la mort d'un module après son premier événement
arrêtait l'hôte et perdait l'état ; un événement pouvait être abandonné (après
un échange avec migration, ou après une seconde panique) ; Ctrl+C abandonnait
la file.

Coût de la copie d'état, par événement (Linux x86-64, 16 cœurs, `rustc`
1.95.0, `watch --reload --release`, médiane de 5 passes, événements lus d'un
tube, charge concurrente sur la machine ; avant = `b762653`) :

| `State` | Avant | Après |
|---|---|---|
| un `i64` | 22 µs | 31 µs |
| `Vec<i64>` de 100 | 23 µs | 31 µs |
| `Vec<i64>` de 10 000 | 31 µs | 0,49 ms |
| `Vec<i64>` de 100 000 | 73 µs | 4,2 ms |

Le coût est linéaire en la taille du texte canonique de l'état.

Une relecture a ensuite reproduit et fait corriger : une sortie de programme
prise pour une réponse du module (état forgé), une sortie standard fermée ou
bloquée qui tuait ou retenait l'hôte, un module en boucle survivant à
SIGHUP/SIGQUIT, un second Ctrl+C ignoré pendant une construction, une ligne
d'entrée rejetée rendant un succès, et une ligne lue mais non encore comptée à
la fin d'un vidage (HR-1.11, HR-1.12). Sous Unix chaque module se réveille deux
fois par seconde pour vérifier que son hôte vit ; sous Windows il n'y a pas
cette protection.

**Autres chemins, non modifiés.** `watch --backend jit` en ligne de commande
n'a pas de flux d'événements. Dans l'hôte du JIT (`RtRunner::process_sample`),
un échantillon qui trappe est rejoué par la version précédente ; s'il échoue
aussi ou s'il n'y en a pas, la sortie vaut 0,0, l'état est inchangé et
l'échantillon est abandonné. Dans `ravum-patch-host`, une panique dans un bloc
compilé traverse une frontière `extern "C"` et arrête le processus hôte : état
et échantillons sont perdus (lu dans le code, non exécuté).

## 5. Non couvert (`NOT_RUN`)

Windows et macOS (les tests à `rustc` lent sont `cfg(unix)`, la mesure native
est Linux), coupure d'alimentation, disque plein pendant un remplacement,
`ravum-patch-host` en campagne longue.
