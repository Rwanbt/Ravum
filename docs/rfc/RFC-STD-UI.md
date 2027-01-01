# RFC-STD-UI — Interface de vue typée pour `std::ui`

Statut : **PROPOSED**. Aucune adoption d'ensemble, aucun ADR ratifié, aucune
dépendance ajoutée. Les quatre choix de syntaxe, d'identité, d'effets et de
moteur sont validés par le responsable (UI-D22 à UI-D25,
[`DECISIONS-2026-11-29-UI.md`](../archive/decision/DECISIONS-2026-11-29-UI.md)) ;
l'intégration normative dans la spec reste à valider.
Références : [`PLAN.md`](../archive/ui/PLAN.md) U2/U3,
[`RFC-UI-LANG-1`](RFC-UI-LANG-1.md) (emprunts bornés, `Map`, texte),
[`RFC-UI-LANG-2`](RFC-UI-LANG-2.md) (handles), `ui-core` et `ui-shell` dans
`bench/ui-candidates` (hors du cœur du langage).

## 1. Problème

Une application UI a besoin de décrire une vue, recevoir des messages et
mettre à jour un état. Aujourd’hui cette description vit dans le code Rust de
l’hôte (`ui-core`), et un programme Ravum ne peut ni décrire la vue, ni
recevoir les événements, sans sortir du langage. Le moteur de développement
doit pouvoir charger une fonction `view` modifiée sans redémarrer le
processus, tandis que la publication `rustc` doit produire le même arbre
sans générer de code à l’exécution.

## 2. Principe

- Le cœur du langage ne dépend pas de l’UI. `std::ui` est un module std
  optionnel, derrière `use std::ui`, comme `std::io`.
- Une vue est une **valeur de données typée**, pas une closure : un arbre de
  nœuds avec des identifiants stables et des messages par valeur.
- `view` est déterministe : effet `alloc` autorisé pour construire l’arbre,
  aucun `io`, horloge, aléa ni réseau. Le profil `pure` existant n’est pas
  affaibli (UI-D18).
- `update` est la seule fonction qui modifie le modèle. Les effets sont des
  commandes valeur, rejouables, jamais exécutées par `view`.
- Même contrat dans les deux voies : la sortie de `view` (arbre sérialisé,
  identifiants inclus) doit être identique octet pour octet entre `rustc`,
  l’interpréteur IR et le JIT.

## 3. Première tranche d’API (surface Core 1.0)

```rv
// Identifiant stable, alloué par le runtime, jamais fabricable par l'user.
opaque type NodeId;

pub fn node(key: u64) -> NodeId effects(ui, alloc);
pub fn retire(id: NodeId) -> bool effects(ui, alloc);

// Intrinsèques de la vue : le JIT remplit directement la file ui-core.
pub fn emit_begin(id: NodeId) effects(ui, alloc);
pub fn emit_dir(id: NodeId, dir: u32) effects(ui, alloc);
pub fn emit_len(id: NodeId, prop: u32, kind: u32, value: f32) effects(ui, alloc);
pub fn emit_style(id: NodeId, prop: u32, value: f32) effects(ui, alloc);
pub fn emit_text(id: NodeId, s: &str) effects(ui, alloc);
pub fn emit_end(id: NodeId) effects(ui, alloc);

// Sérialisation déterministe de la file, pour les oracles et Verify.
pub fn snapshot() -> String effects(ui, alloc);
```

`ui::emit` est un appel de fonction builtin du module `std::ui` (UI-D22) :
aucun nouveau mot-clé ni forme syntaxique n'est ajouté au langage.

`NodeId` est un handle générationnel opaque (UI-D23). `node(key)` est
idempotent tant que la clé est vivante ; `retire` invalide l'ancien handle et
la prochaine allocation de la même clé utilise une génération supérieure.
Les propriétés sont des `u32` issus d’un registre versionné, pas des
chaînes : aucun style implicite, aucune dépendance à un moteur de rendu.

| Registre v1 | Valeurs |
|---|---|
| `dir` | `0 = Row`, `1 = Column` |
| `len.prop` | `0 = width`, `1 = height` |
| `len.kind` | `0 = Auto`, `1 = Fixed`, `2 = Fill` |
| `style.prop` | `0 = padding`, `1 = gap`, `2 = offset_x`, `3 = offset_y`, `4 = scroll`, `5 = focusable` |

Les longueurs, paddings et gaps doivent être finis et positifs ou nuls ;
les offsets doivent être finis. `scroll` et `focusable` utilisent les bits
de `0.0` ou `1.0`. Toute autre valeur est refusée avec un message fixe.

## 4. Contrat d’exécution

### Voie publication (`rustc`)

Le code généré appelle un adaptateur `ui-core` en Rust. `ui::node_*` devient
un appel à une file d’événements typée, consommée par `ui-core` pour
construire un `Desc`. Aucun JIT, aucun code généré à l’exécution. La sortie
est l’arbre sérialisé (identifiants, texte, propriétés, ordre des enfants).

### Voie développement (IR + JIT)

Chaque `ui::emit` est une instruction IR additive, avec un opcode hôte dédié
dans le JIT, qui dépose un événement dans la même file `ui-core`. Le moteur
JIT et l’interpréteur doivent produire le même arbre sérialisé que la voie
publication. Le remplacement d’une fonction `view` ne reconstruit que les
nœuds dont l’identifiant a changé, via `ui-core::patch`. INV-05 : aucune de
ces intrinsèques n’est utilisable depuis une entrée temps réel.

### État et rechargement

`Model` suit les règles du contrat de rechargement (`reload.md`) : champs
scalaires et texte, pas de `Map`/`Arena` dans l’état échangé (HR-1.6). Un
changement de schéma sans `migrate` est refusé ; l’ancienne version reste
active (fail-closed).

## 5. Prototype visé

Un seul processus : `ui-shell` héberge le moteur JIT et `ui-core`. La
fenêtre affiche un compteur ; modifier `view` ou `update` dans le fichier
source recompile uniquement la fonction modifiée et applique le patch dans
la même fenêtre, sans perte de focus ni de défilement. Ce prototype est une
preuve d’architecture, pas un produit : il reste dans `bench/ui-candidates`.

## 6. Ce que cette RFC ne fait pas

- Aucun renderer n’est imposé (wgpu/Vello reste le choix du banc U1-B).
- Aucun changement au profil `pure`, à `assert`, ni aux E/S hôte.
- Aucun ADR, aucune ratification, aucun passage dans `spec/language/` avant
  décision du responsable.
- Ne traite ni U4 (plugins), U5 (jetons), U6 (responsive), U7 (motion), U8
  (Verify complet), ni le mobile.

## 7. Décisions enregistrées (UI-D22 à UI-D25)

1. Syntaxe : `ui::emit`, sans nouveau mot-clé.
2. Identité : `NodeId` est un handle générationnel opaque.
3. Effets : `view` garde `alloc`, sans devenir `pure`.
4. Moteur : intrinsèques IR/JIT autorisées après validation, avec refus INV-05.

L'adoption d'ensemble de la RFC et son intégration normative dans la spec
restent des décisions du responsable.
