# RFC-LOSSLESS-MIGRATION — migration d'état à chaud sans mise à jour perdue

- **Statut : `PROPOSED`** (la décision DEC-1226-1 fixe l'exigence, pas ce mécanisme).
- Date : 2026-12-26.

## Problème

Le JIT à chaud et `ravum-patch-host` (`OpaqueRunner`) copiaient l'état, migraient
la copie hors du rappel pendant que l'ancienne version continuait, puis
adoptaient le résultat : toutes les mises à jour faites entre les deux étaient
perdues. Reproduit par un compteur : 11 au lieu de 111 sur les deux chemins.

## Inventaire des chemins

| Chemin | Avant | Après |
|---|---|---|
| JIT `HotEngine`, bloc DSP | perte | `migrate` au point sûr, sur le runner |
| JIT `HotEngine`, `HostCall` (dont tas expérimental) | perte | idem |
| `ravum-patch-host` `OpaqueEditor`/`OpaqueRunner` | perte | migration à chaud **refusée** |
| `OpaqueBlock::replace`, `Block3Host::replace(_with_fade)` | sans perte (accès exclusif) | inchangé |
| `BlockHost` (ABI 2) | pas de migration | inchangé |
| `watch --reload` | sans perte (entre deux événements) | inchangé, test ajouté |
| `watch --backend jit` | sans perte en pratique (aucun échantillon entre copie et adoption) | chemin JIT ci-dessus |
| interpréteur, `PatchHost` (`f64 -> f64`) | pas d'état migré | sans objet |

## Options

| Option | Latence / pause | Coût et limites | Choix |
|---|---|---|---|
| Point sûr : `migrate` sur le runner | pause = un `migrate`, borné par le carburant | exige un `migrate` borné, sans allocation ni E/S | **retenue (JIT)** |
| Pause et migration hors rappel | pas de rappel pendant la migration (silence) | des blocs ne sont pas traités : des entrées sont perdues | offerte seulement appareil arrêté (`into_block`) |
| Journal et rejeu | adoption différée, rattrapage sous trafic | journal borné à préallouer, sémantique du rejeu par le nouveau code, fin de rattrapage sur le rappel | écartée |
| Copie versionnée, adoption si aucun appel entre-temps | aucune pause | sous un flux continu, toujours refusée | écartée |
| Refus | aucune | la migration à chaud n'existe plus sur ce chemin | **retenue (natif)** |

## Mécanisme JIT

La version publiée porte l'adresse de `migrate` et des tampons préalloués.
`RtRunner::poll`, entre deux appels, copie l'état dans son tampon de secours,
exécute `migrate` vers le nouveau tampon puis bascule. Une entrée temps réel n'a
aucune instruction de tas, d'E/S ou d'hôte : aucune allocation ni verrou. Le
travail est borné par le carburant du runner (`RT_FUEL` par défaut) et l'état
par `MAX_MIGRATION_WORDS` (4 096 mots). Faute, carburant épuisé ou schéma qui
ne correspond plus : version refusée, état intact.

Après une migration, le retour arrière vers l'ancien schéma (HR-1.5) n'est
possible que tant qu'aucun appel n'a réussi ; ensuite l'ancien état est périmé.
Une faute plus tardive rend `0.0` et garde l'état ; une édition corrigée à
schéma égal le reprend.

## Ce qui reste refusé

- migration à chaud d'un module natif (`OpaqueRunner`), quel que soit son état ;
- `migrate` qui dépasse le carburant ou fait une faute ;
- état de plus de 4 096 mots pour une migration JIT ;
- un second changement de schéma tant que le premier n'est pas adopté.

## Limites

- Le temps d'un `migrate` s'ajoute au bloc où il a lieu. Le carburant borne le
  travail, **pas** le temps ; aucune mesure de pause n'a été faite (`NOT_RUN`).
- Autoriser le natif demanderait de vérifier `migrate` sous `rt` (allocation,
  boucles bornées), que rien ne fait aujourd'hui (EFF-4.15) et une nouvelle
  exportation d'ABI.
- Tas expérimental (`HostCall`, hors temps réel) : `migrate` alloue dans `poll`.
