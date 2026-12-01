# Baseline de l'étage d'affichage — 2026-11-29

Statut : **TESTED (baseline locale)**, pas `PASS`, pas `PROVED`. Ces chiffres ne
sont ni un seuil, ni une garantie de production, ni une qualification
multi-plateforme.

## Objet

`docs/ui/PLAN.md` §7 (UI-D9) exige des seuils fixés **à partir d'une baseline
et avant** les campagnes de qualification, « puis jamais affaiblis ». Ce rapport
fournit la première mesure publiée de l'étage « événements `std::ui` → vue
affichable » et la conserve comme référence versionnée.

## Environnement (fait partie de la preuve)

- Machine : 16 vCPU, AMD Ryzen 7 2700 Eight-Core Processor, Linux x86_64.
- Toolchain : `rustc 1.95.0 (59807616e 2026-04-14)`, Cranelift 0.116.1.
- Base : `dev` après la fusion de la PR #258 ; banc `bench/ui-candidates`
  (workspace séparé, UI-D8).
- Commande : `cd bench/ui-candidates && cargo run --release -p ui-baseline`.
- Charge : 400 échantillons après 40 tirages de chauffe, vue synthétique de
  120 nœuds feuilles (racine `Row`, largeur fixe, texte court), flux
  déterministe.

## Résultat

| chemin | nœuds | p50 | p95 | p99 |
|---|---|---|---|---|
| `Ui::patch` (ancien : revalidation + remesure + disposition) | 120 | 217,7 µs | 293,4 µs | 324,8 µs |
| `validate_view_from_events` + `patch_validated` (chemin d'affichage) | 120 | 168,3 µs | 177,3 µs | 202,4 µs |

Une seconde exécution sur la même machine donne 231,4 / 182,2 µs en p50 : la
dispersion inter-exécutions (≈ 6 %) est du même ordre que l'écart de queue
p95/p99, qui est donc le chiffre à retenir. L'écart de p95 (≈ 40 %) est
cohérent avec la suppression d'un second passage de disposition et d'une
remesure par texte.

## Contrats vérifiés par les tests (pas par les chiffres)

- `both_channels_accept_the_same_stream_and_build_the_same_tree` : les deux
  chemins acceptent le même flux et produisent la même arborescence, et un flux
  tronqué est refusé (contrôle négatif).
- `a_stateful_measure_is_hidden_by_the_validated_channel` : après validation,
  l'installation ne mesure plus rien (compteur de mesures nul).
- `quantiles_are_order_independent_and_empty_series_are_zero` : les quantiles ne
  dépendent pas de l'ordre des échantillons ; une série vide vaut zéro.

## Remesure après le registre v2 (2026-11-30)

Le registre v2 (#264) et sa peinture (#265, #266) ajoutent des événements par
nœud. Le banc mesure désormais deux profils sur le même flux : `v1` (aucune
apparence) et `v2` (fond, couleur de texte, bordure, arrondi, opacité par
feuille, soit cinq événements de plus par nœud).

Deux exécutions, même machine, même commande :

| exécution | chemin | p50 | p95 | p99 |
|---|---|---|---|---|
| 1 | v1/validée | 167,7 µs | 174,6 µs | 185,3 µs |
| 1 | v2/validée | 174,5 µs | 195,9 µs | 203,5 µs |
| 2 | v1/validée | 169,5 µs | 202,1 µs | 289,5 µs |
| 2 | v2/validée | 172,0 µs | 192,1 µs | 198,9 µs |

Lecture honnête : l'écart médian v1 → v2 est de 3 à 7 µs (≈ 2 à 4 %), du même
ordre que la dispersion entre deux exécutions (jusqu'à 100 µs en p99). Cette
remesure **ne démontre pas** un coût nul du registre v2 ; elle montre que le
chiffre de référence (p95 ≤ 250 µs pour 120 nœuds, si vous le fixez) reste
dans la même enveloppe avec l'apparence. Une campagne sur machine dédiée,
plusieurs milliers d'échantillons, serait nécessaire pour trancher un écart de
cet ordre.

Chemin `patch` (ancien) : 210,7/238,0/251,5 µs (v1) et 211,1/232,1/262,7 µs
(v2) — inchangé, comme prévu : il mesurait déjà tout.

## Ce que cette mesure ne dit pas

- Elle ne mesure **pas** la production des événements par le JIT, ni la
  peinture GPU, ni l'entrée → affichage de bout en bout ; seul l'étage
  intermédiaire est chronométré.
- Elle ne couvre pas Windows/macOS, ni un GPU, ni un affichage réel.
- Elle ne mesure pas encore le coût de l'allocation du `Desc` par rendu : le lot
  suivant (réutilisation par slot) s'évaluera contre ce tableau.
- La remesure v2 (ci-dessus) reste locale, avec la dispersion inter-exécutions :
  elle ne tranche pas un écart de quelques pour cent.

## Décision humaine attendue

Fixer les seuils de `docs/ui/PLAN.md` §7 à partir de ces chiffres (par exemple
p95 ≤ 250 µs pour 120 nœuds sur la machine de référence) : l'agent ne fixe pas
de seuil de performance, il fournit la baseline et la reproduit à l'identique.

## Seuils UI-D9 (décision du 2026-11-30)

Le responsable a fixé les bornes ; elles sont désormais dans le banc, pas dans
une conversation :

| Chemin (120 nœuds) | p95 mesuré | Seuil | Marge |
|---|---|---|---|
| v1/validée | 182,7 µs | **250 µs** | 67,3 µs |
| v2/validée | 187,1 µs | **250 µs** | 62,9 µs |
| v1/patch | 238,4 µs | **400 µs** | 161,6 µs |
| v2/patch | 234,4 µs | **400 µs** | 165,6 µs |

`ui-baseline` vérifie chaque seuil sur le `p95` réellement mesuré et **sort en
code 1** si l'un est dépassé ; un échantillon vide est un refus, jamais un
passage. Le second seuil demandé (production d'événements par le JIT) n'est
pas encore instrumenté : il viendra avec la mesure dédiée, et je ne le
déclare pas fixé.

Ces chiffres restent une mesure locale (Ryzen 7 2700, 16 vCPU, 400
échantillons) : un seuil de non-régression sur cette machine, pas une
qualification temps réel.
