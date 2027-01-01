# Ravum Core 1.0 — Rechargement à chaud avec préservation d'état

> **Statut : DRAFT — CANDIDATE, non ratifiée.**
> **Version : `core-1.0-draft.1`** · **Date : 2026-11-19** · **Portée : Ravum Core 1.0** · **Source de conception : [`RFC-E11-HOT-RELOAD`](../../docs/rfc/RFC-E11-HOT-RELOAD.md) (`PROPOSED`), modèle fixé par [D-19-5](../../docs/archive/decision/DECISIONS-2026-11-19.md).**
>
> Ce document décrit `ravum-lang watch --reload`. Il ne promet ni migration
> arbitraire, ni remplacement de fonctions au milieu d'un appel, ni
> préservation de threads, de connexions ou de handles : l'état préservé est
> **une valeur déclarée**, de type fixé.

## 1. Programme rechargeable

Un programme rechargeable déclare, dans son **module racine** :

```rv
struct State { count: i64 }

fn init() -> State effects() { State { count: 0 } }
fn step(state: State, line: String) -> State effects() { State { count: state.count + 1 } }
// optionnel :
fn migrate(old: Before) -> State effects() { ... }

fn main() -> () effects() { ... }   // exigé comme pour tout binaire ; non appelé par l'hôte
```

| ID | Règle | Niveau |
|---|---|---|
| HR-1.1 | Le **schéma d'état** est le type `State` développé : pour chaque type utilisateur atteint, dans l'ordre de première apparition (`#0` est `State`), sa forme (`struct` ou `enum`), les noms de ses champs et de ses variantes dans l'ordre de déclaration et le type de chaque composant. Les types utilisateur sont désignés par leur rang, pas par leur nom. Son digest est le SHA-256 de ce texte canonique ; il est inscrit dans le module construit. | MUST |
| HR-1.2 | Un remplacement de module n'a lieu **qu'entre deux** appels de `step`, jamais pendant : l'hôte traite les événements et les remplacements l'un après l'autre. | MUST |
| HR-1.3 | Un module dont le digest diffère de celui du module courant est **refusé**, sauf si sa fonction `migrate` prend exactement le schéma courant (HR-1.7) ; l'ancien module continue, sans conversion implicite. | MUST |
| HR-1.4 | Un module qui ne se construit pas (diagnostic, contrat, `rustc`) ou ne démarre pas est refusé ; l'ancien module continue (fail-closed). | MUST |
| HR-1.5 | Une panique dans `step` laisse l'état d'avant l'appel. Si un module précédent peut lire cet état, l'hôte y revient et lui rejoue l'événement ; si aucun ne le peut, ou s'il échoue aussi, l'événement est **gardé** et rejoué après la prochaine correction (HR-1.10). Il n'est jamais abandonné (DEC-1227-1). | MUST |
| HR-1.6 | `State` et les types qu'il contient sont des structs ou des enums utilisateur **non génériques**, composés de scalaires, `String`, `Vec`, `Option`, `Result`, tuples et tableaux de taille fixe (`E-HR-STATE-TYPE`). Une référence ou une ressource (`TcpListener`, `TcpStream`, `JoinHandle`, canaux, `CHandle`, requêtes HTTP) est refusée (`E-HR-STATE-RESOURCE`). | MUST |
| HR-1.7 | `fn migrate(old: T) -> State`, optionnelle, prend un autre type utilisateur `T`. Le module qui la déclare est accepté quand le schéma de `T` égale le schéma courant : l'état courant est lu comme un `T` et converti. Une panique dans `migrate` refuse le module. | MUST |
| HR-1.8 | `init`, `step` et `migrate` ont exactement les signatures ci-dessus (`E-HR-ENTRY`). `ravum-lang check --reload` vérifie ce contrat sans construire. | MUST |
| HR-1.9 | **Aucune mise à jour perdue** (DEC-1226-1). Une migration à chaud lit l'état et installe le nouvel état **entre deux appels**, sans qu'aucun appel puisse avoir lieu entre les deux. JIT (`watch --backend jit` et hôtes de `ravum-lang-jit`) : `migrate` s'exécute au point sûr, sur le fil du runner, dans le budget de carburant ; une faute ou un budget épuisé refuse la version et l'ancienne continue avec son état. Un `migrate` récursif ou dont la chaîne d'appels demande plus de 256 Kio de pile (entrée temps réel ; 1 Mio pour `HostCall`), ou plus que le budget de pile du runner, est refusé avant d'être exécuté ; le fil du runner doit avoir cette pile libre. Tant qu'une migration publiée n'est ni adoptée ni refusée, toute nouvelle mise à jour est refusée. Une version migrée n'est ramenée à l'ancien schéma (HR-1.5) que si aucun de ses appels n'a réussi ; ensuite une faute garde la version et l'état. `ravum-patch-host` : une migration à chaud (`OpaqueRunner`) est **refusée** (`LiveStateMigrationRefused`) ; on migre appareil arrêté. Ailleurs, le remplacement a lieu entre deux `step` (HR-1.2). Un refus n'est pas une perte. | MUST |
| HR-1.10 | **Aucun événement ni aucune mise à jour perdus** par `watch --reload` (DEC-1227-1). L'hôte garde une copie de l'état, rendue par le module après chaque `init`, `load`, `migrate` et `step` réussi ; l'état ne change que par cette réponse, donc un événement n'est jamais appliqué deux fois. Si le processus module meurt, il est redémarré avec cette copie et l'événement en cours lui est rejoué une fois (ou le module précédent le reçoit, HR-1.5) ; s'il échoue encore, il est gardé : pas de boucle de redémarrage. Tant qu'un événement est gardé, les suivants attendent derrière lui, dans l'ordre ; la file est bornée (1 024 événements lus d'avance) et l'hôte cesse alors de lire son entrée, sans rien jeter. La correction suivante le rejoue ; si elle change le schéma, l'état est migré avant le rejeu, et une version qui ne sait pas le migrer est refusée, état et événements gardés. **Les effets externes** (sortie, fichiers, réseau) faits par `step` avant l'échec **peuvent se répéter** au rejeu ; l'hôte écrit un message à chaque rejeu. La garantie vaut tant que le processus hôte vit : un hôte tué repart de `init`. | MUST |
| HR-1.11 | Ctrl+C (ou SIGTERM) : l'hôte ne lit plus de nouvelle entrée, traite les événements déjà lus puis sort. Une ligne d'entrée inachevée n'est pas attendue : l'hôte annonce le nombre d'octets non traités et sort avec un code non nul. Un second signal force la sortie, même pendant un appel qui ne rend pas la main, pendant une construction ou quand le consommateur de la sortie ne lit plus, et annonce le nombre d'événements non traités. Si un événement est gardé pendant ce vidage, ou quand l'entrée se ferme, l'hôte annonce le nombre d'événements non traités et l'état, et sort avec un code non nul. Les modules sont lancés hors du groupe de processus de l'hôte, pour qu'un Ctrl+C du terminal ne les tue pas ; sous Unix, SIGHUP et SIGQUIT forcent la sortie (un SIGHUP ignoré par le parent le reste), et un module dont l'hôte a été tué s'arrête de lui-même. Un arrêt laisse un bref silence (200 ms) de l'entrée avant de conclure que rien n'est en file. | MUST |
| HR-1.12 | Une réponse du module porte la valeur imprévisible jointe à la commande : toute autre ligne est la sortie du programme, quel que soit son contenu. La sortie du programme est vidée sur tous les chemins de sortie, y compris un démarrage qui échoue ; ce qui n'a pas pu être livré est annoncé. Une sortie standard fermée par son consommateur ne tue pas l'hôte : il l'annonce une fois, continue les événements, rend l'état sur la sortie d'erreur et sort avec un code non nul. Un consommateur qui ne lit plus retient l'hôte (rien n'est jeté) sans empêcher HR-1.11. | MUST |

**Carburant temps réel du JIT** (`watch --backend jit` et hôtes de
`ravum-lang-jit`, DEC-1225-10). L'unité est une instruction IR : l'entrée d'une
fonction est facturée de la fonction entière, chaque arête retour du corps de la
boucle ; les copies de tableaux et d'agrégats sont déroulées, donc payées à leur
taille ; les opérations coûteuses pèsent plus (`%` flottant 500, `sin`/`cos`/`tan`
200, `/` et `%` sur 128 bits 128, autres libm 64, conversions flottant et 128
bits 48, `*` sur 128 bits et division entière 32). Le budget par défaut est de 1 000 000 unités par
tentative, deux tentatives au plus par appel (la version précédente rejoue après
retour arrière). C'est une borne de travail, **pas** une borne de temps ; un code
légitime qui la dépasse est refusé comme une boucle sans fin, sauf si l'hôte
relève le budget. Hors temps réel, rien ne change (une unité par entrée et par
arête retour).

**Développement d'un bloc DSP.** `watch --backend jit` active une version que
`check --dsp-block` refuserait, et affiche ces refus en avertissements ; seuls
`check --dsp-block` et `build --emit dsp-block` font autorité.

## 2. Transport de l'état

| ID | Règle | Niveau |
|---|---|---|
| HR-2.1 | L'état traverse un remplacement sous sa **forme canonique** : une ligne de texte, champs dans l'ordre du schéma, produite par l'ancien module et relue par le nouveau. Les flottants y sont écrits par leurs bits : la relecture est exacte. | MUST |
| HR-2.2 | Chaque module est un processus séparé ; aucun pointeur ni disposition mémoire n'est partagé entre deux modules, et l'hôte n'exécute aucun code `unsafe` ni chargement dynamique pour un remplacement. | MUST |
| HR-2.3 | Chaque ligne de l'entrée standard de l'hôte est un événement, passé à `step` comme `line`. Quand l'entrée se ferme et que tout événement lu a été traité, l'hôte écrit `reload: final state <forme canonique>` sur sa sortie d'erreur et s'arrête avec le code 0 (sinon HR-1.11). Les messages de l'hôte vont sur la sortie d'erreur ; la sortie standard est celle du programme. **Aucun ordre n'est garanti entre les deux flux.** Une ligne de sortie de plus de 64 Kio est transmise en plusieurs morceaux, sans rien perdre. | MUST |
| HR-2.4 | Une ligne d'événement a au plus 16 777 216 octets (STD-2.10). Au-delà, ou si elle n'est pas en UTF-8, l'hôte le signale sur sa sortie d'erreur, ne lit plus rien, traite ce qui précède, annonce la ligne rejetée, le nombre d'événements traités et l'état, et sort avec un code non nul. | MUST |

## 3. Bloc DSP (RFC-E11-DSP-BLOCK)

`ravum-lang build --emit dsp-block` construit un `cdylib` chargé par l'hôte de
blocs (`ravum-patch-host`, ABI DSP 2, export `ravum_process_block`) :

```rv
struct State { z1: f32, z2: f32 }

fn process_sample(state: &mut State, input: f32) -> f32 effects() {
    let y: f32 = 0.1 * input + 0.9 * state.z1;
    state.z1 = y;
    y
}
```

| ID | Règle | Niveau |
|---|---|---|
| DSP-1.1 | `--emit dsp-block` vérifie le programme sous le profil `rt` depuis `process_sample` (pas d'allocation, pas d'effet hors `rt`) ; il n'accepte ni `--rt-entry` ni `--target` (exit 2). `ravum-lang check --dsp-block` fait la même vérification sans construire. | MUST |
| DSP-1.2 | L'état est exactement l'état possédé par l'hôte : `struct State { z1: f32, z2: f32 }`, vérifié par son schéma HR-1.1 (`E-DSP-STATE-TYPE`). `process_sample` a exactement la signature `fn(state: &mut State, input: f32) -> f32` (`E-DSP-ENTRY`). L'état initial est celui de l'hôte (zéros). | MUST |
| DSP-1.7 | ABI 3 ([`RFC-DSP-ABI-2`](../../docs/rfc/RFC-DSP-ABI-2.md), `ACCEPTED`) : un état autre que `{ z1: f32, z2: f32 }` est accepté s'il ne contient que `f32`, `f64`, `i32`, `u32`, `bool`, des tableaux de taille fixe et des structs non génériques de ces types (sinon `E-DSP-STATE-TYPE`), et si le module déclare `fn init() -> State` (sinon `E-DSP-ENTRY`). Le `cdylib` exporte alors `ravum_abi_version` = 3, `ravum_state_layout` (`{ size, align }` du `State` `#[repr(C)]`), `ravum_state_init` et `ravum_process_block` sur un tampon d'état opaque. Une `fn migrate(old: OldState) -> State` optionnelle (`OldState` : type d'état ABI 3 autre que `State`, sinon `E-DSP-ENTRY`) exporte `ravum_state_migrate_from` (digest de `OldState`) et `ravum_state_migrate` : l'hôte accepte un module d'un autre schéma seulement s'il migre depuis le schéma courant, et migre sur son propre thread (DSP3-5). L'état `{ z1, z2 }` garde l'ABI 2, inchangée (DSP3-8). | MUST |
| DSP-1.3 | Le seul `unsafe` du bloc est le module généré `rv_dsp_abi`, sous un `#[allow(unsafe_code)]` local dans un fichier `#![deny(unsafe_code)]` ; il est décrit dans `docs/ffi/SAFETY.md` §8 et n'est jamais écrit par l'utilisateur. | MUST |
| DSP-1.4 | Le bloc exporte `ravum_state_schema`, le digest HR-1.1 de son état. Un hôte construit avec `ExpectedAbi::dsp_with_state_schema()` refuse un module dont le digest diffère (`RejectReason::StateSchemaChanged`) ou qui n'en exporte pas (`MissingExport`), sans l'appeler ; l'ancien bloc continue. | MUST |
| DSP-1.5 | Le bloc appelle `process_sample` une fois par échantillon, dans l'ordre, pour toute taille de bloc donnée par l'hôte ; l'état est relu de l'hôte au début du bloc et lui est rendu à la fin. | MUST |
| DSP-1.8 | **Contrat de l'hôte** (DEC-1225-1). `rt` refuse la récursion et borne la pile de `process_sample` à 256 Kio (EFF-4.13, EFF-4.14), mais **ne garantit pas la terminaison** : l'hôte borne ou surveille le temps d'un appel et fournit au moins 256 Kio de pile libre. `init` et `migrate` (EFF-4.15) s'appellent hors du fil audio (`ravum_state_init` au chargement, `ravum_state_migrate` au remplacement), sur un fil avec **au moins 4 Mio de pile libre** ; un fil Rust ordinaire n'en a que 2. `ravum-patch-host` les exécute sur un fil qu'il crée pour cela. La taille d'état acceptée est donnée par DSP-1.9. | MUST |
| DSP-1.9 | **Taille d'état** (DEC-1225-14). `ravum-patch-host` accepte un état ABI 3 d'au plus 4 194 304 octets. Le rappel audio n'alloue, ne libère ni ne migre jamais l'état. Une migration **à chaud** (`OpaqueRunner`) est refusée (HR-1.9) ; un remplacement à schéma égal ne copie rien ; `Block3Host` et `OpaqueBlock` migrent hors du rappel, sur le fil de l'appelant, avec un accès exclusif. | MUST |

## 4. Écarts avec la RFC

- l'événement est une ligne de texte (`String`), pas un enum `Event` fourni
  par l'hôte : un enum hôte demanderait une variante de prélude que le
  vérificateur ne connaît pas, pour un gain nul (la fin d'entrée remplace `Stop`) ;
- le module est un **processus** et non un `cdylib` chargé (§3 de la RFC) :
  c'est ce qui rend HR-2.2 vrai sans `unsafe` ;
- l'état d'avant chaque `step` est copié (`clone`) dans le module, pour que
  HR-1.5 tienne à tout moment, pas seulement au premier événement ; après chaque
  succès, le module écrit aussi l'état à l'hôte (HR-1.10), pour un coût
  proportionnel à la taille de l'état à chaque événement ;
- bloc DSP : l'état n'est pas une struct `.rv` libre mais l'état `{ z1, z2 }`
  que l'hôte possède déjà (ABI DSP 2 inchangée, DSP-1.2) ; l'élargir demande
  une nouvelle version d'ABI, donc une ratification ;
- bloc DSP : une fonction par échantillon (`process_sample`) au lieu de
  `process(&mut State, &[f32; 64], &mut [f32; 64])` : aucune taille de bloc
  n'est fixée à la compilation, donc rien à refuser (la RFC DSP-1.5 devient
  sans objet).

## 5. Qualification

`crates/ravum-lang-cli/tests/hot_reload.rs` : 10 000 événements avec 20
éditions compatibles (état final exact), schéma changé refusé, `migrate`,
panique dans `step` revenue à l'ancien module sans perte, édition qui ne
compile pas. `crates/ravum-lang-cli/tests/hot_reload_no_loss.rs` (HR-1.10,
HR-1.11) : événement gardé et rejoué, ordre, application unique, mort du
processus à l'activation et plus tard, file pleine, fin d'entrée, arrêt et
second arrêt (les cas avec signaux sont exécutés sous Unix seulement).
Conformance : `types/reload-*`.

`crates/ravum-lang-cli/tests/dsp_block.rs` : le bloc `.rv` égale bit à bit un
filtre de référence Rust sur 10 signaux ; 10 000 blocs avec 20 remplacements
compatibles, état porté à travers chacun, **0** allocation et **0**
désallocation mesurées sur le callback ; module au schéma différent ou sans
schéma refusé par l'hôte. Conformance : `types/dsp-block-*`,
`effects/dsp-block-allocation-refused`.
