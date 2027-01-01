# Baseline de l'étage d'affichage — 2026-11-29

Statut : **TESTED (baseline locale)**, pas `PASS`, pas `PROVED`. Ces chiffres ne
sont ni un seuil, ni une garantie de production, ni une qualification
multi-plateforme.

## Objet

`docs/archive/ui/PLAN.md` §7 (UI-D9) exige des seuils fixés **à partir d'une baseline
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

Fixer les seuils de `docs/archive/ui/PLAN.md` §7 à partir de ces chiffres (par exemple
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

## Production des événements par le moteur de développement (2026-12-01)

Second volet UI-D9 : ce que coûte au moteur JIT de **produire** la vue, puis
de la **consommer**. `ui-baseline --jit` compile une vue Ravum de 120 nœuds
(registre v2), exécute son entrée et chronomètre deux étapes séparées, sur
3 exécutions consécutives (100 échantillons chacune) :

| Étape | p50 | p95 | p99 |
|---|---|---|---|
| production (JIT + runtime partagé) | 51,6–52,3 µs | 58,2–64,0 µs | 62,0–79,1 µs |
| consommation (`EventToDesc`) | 28,4–28,6 µs | 29,0–37,0 µs | 35,2–44,1 µs |

La mesure refuse de publier un chiffre si la vue obtenue n'a pas exactement
120 feuilles, ou si le programme s'arrête : une mesure vide n'est pas un zéro.

**Aucun seuil n'est fixé pour ce volet** : il appartient au responsable. Ce
qui est publié ici est un chiffre reproductible, pas une borne.

### Dispersion, et un dépassement observé

Sur une exécution lancée pendant une compilation, `v1/validée` a atteint
**263,5 µs de p95**, au-delà du seuil de 250 µs, alors que trois exécutions
sur machine au repos donnent 190,8–197,0 µs. Autrement dit : le seuil est tenu
sur une machine calme et peut être franchi sous charge. Je ne l'ai **pas**
élargi — ce serait affaiblir un contrat — et je le signale au responsable :
soit la borne reste un contrôle « machine au repos », soit elle doit être
rediscutée avec une marge explicite.

## Protocole « machine au repos » (décision D4, 2026-12-06)

Le responsable a tranché : le seuil reste **250 µs** (et 400 µs pour le
patch), vérifié sur **machine au repos** ; une mesure sous charge est publiée
à titre **informatif**, jamais comptée comme réussite ni comme échec.

`ui-baseline` l'applique lui-même : il relève la charge (`/proc/loadavg`, sur
1 minute) **avant et après** la mesure.

| État avant / après | Code de sortie | Sens |
|---|---|---|
| au repos / au repos, seuils tenus | `0` | mesure de référence dans les seuils |
| au repos / au repos, un seuil dépassé | `1` | mesure de référence hors seuil |
| chargée ou inconnue (avant **ou** après) | `2` | **informative** : ni réussite ni échec |

Critère « au repos » : charge ≤ **0,25 × CPU logiques** (4,0 sur la machine
de référence à 16 vCPU). Ce nombre, choisi par l'agent, a été **confirmé par le
responsable le 2026-12-08** ([D8](../decision/DECISIONS-2026-12-08.md)) ; les seuils de temps, eux, n'ont pas bougé. Un
état illisible (plateforme sans `/proc/loadavg`) n'est jamais « au repos »
(fail-closed) : sur Windows/macOS le banc ne rend que des mesures
informatives tant qu'une lecture de charge n'y est pas ajoutée.

Mesures du 2026-12-06 (Ryzen 7 2700, 16 vCPU, 400 échantillons), binaire
`--release` identique :

| Exécution | Charge avant/après | v1/validée p95 | v2/validée p95 | v1/patch p95 | v2/patch p95 | Code |
|---|---|---|---|---|---|---|
| juste après une compilation | 5,85 / 5,85 (chargée) | 235,0 µs | **276,8 µs** (> 250) | 303,2 µs | 294,4 µs | `2` informative |
| après retour au calme | 2,78 / 2,78 (repos) | 189,2 µs | 209,9 µs | 249,9 µs | 251,7 µs | `0` |

Le dépassement sous charge (276,8 µs) est conservé ici comme information ; il
n'est pas un échec du seuil, et le seuil n'a pas été élargi.
