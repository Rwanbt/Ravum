# Prototype UI same-process JIT — 2026-11-29

Statut : **TESTED sur Linux x86_64**, pas `PASS`, pas `PROVED`. La RFC
`std::ui` reste **PROPOSED** ; ce rapport n'accepte aucun ADR ni aucune gate.

## Objectif et périmètre

Démontrer qu'une fenêtre `ui-shell` peut héberger le moteur JIT Cranelift dans
le même processus, avec état hôte en mémoire, flux `std::ui` vers `ui-core` et
remplacement à chaud par fonction. Aucun processus `rustc`, linker ou enfant
n'est lancé à l'exécution. Le rendu reste winit/wgpu/Vello/Parley du banc.

- Branche : `ui-jit-prototype`.
- Base du lot : `f7ba07a` (lot `std::ui` corrigé), puis `c94135e`
  (adaptateur `UiEvent -> Desc`) et `0a90a19` (entrée `HostCall`).
- Outils : Rust/Cargo 1.95.0, Cranelift 0.116.1, Linux x86_64.
- GPU : celui de la session graphique ; aucun chiffre de performance n'est
  revendiqué.

## Implémentation

- `UiQueue` produit des `UiEvent` possédés ; `ui_core::events::EventToDesc`
  les convertit transactionnellement en `Desc`, en revalidant racine, pile,
  cible courante, clés de frères, registre v1 et valeurs numériques.
- `EntryKind::HostCall` reconnaît exactement
  `fn(state: &mut State, op: u64, key: u64, value: f32) -> ()`.
  Cette entrée n'est **pas** temps réel : elle utilise le fuel par défaut et
  autorise tas, E/S et UI.
- `RtRunner::run_host_with_output` crée un `OutputSink` neuf par appel, sauve
  l'état avant l'appel et le restaure pour tout outcome non-`Value`, y compris
  un UI non équilibré. Un panic Rust nettoie `ctx.out` et restaure l'état avant
  de remonter.
- `HotEngine` étend à `HostCall` les buffers d'état, `init`, le contrôle de
  schéma et la migration déjà utilisés par l'entrée DSP.
- `ui-shell --jit` exécute une démo compteur : `update` modifie `State`, `view`
  émet l'arbre, `run` les enchaîne. Un clic sur `+`/`-` est traduit en
  opération Ravum ; focus et défilement restent dans `ui-core`.
- `UI_SHELL_SOURCE` fournit la source initiale ; `UI_SHELL_SKIN` devient le
  fichier source surveillé en mode JIT. Une compilation/publication refusée
  conserve la version active. Une exécution refusée conserve l'état hôte et
  l'arbre actif.

## Preuves exécutées

Commandes depuis la racine du worktree :

- `cargo test -p ui-core --manifest-path bench/ui-candidates/Cargo.toml` :
  **55 tests passés, 0 échec** (dont 9 tests de l'adaptateur).
- `cargo test -p ui-shell --manifest-path bench/ui-candidates/Cargo.toml --lib` :
  **16 tests passés, 0 échec**, dont compteur, hot swap d'une seule fonction,
  source refusée sans changement d'état/arbre et vue équilibrée mais refusée
  par l'adaptateur avec restauration de l'état et de la version active.
- `cargo clippy -p ui-core -p ui-shell --manifest-path
  bench/ui-candidates/Cargo.toml --all-targets -- -D warnings` : vert.
- `rustfmt --edition 2021 --config skip_children=true --check` sur les quatre
  fichiers modifiés : vert. Le formatage global du banc révèle des écarts
  préexistants dans `headless` et `ui-core/hot` ; ils ne sont pas masqués par
  ce lot.
- `cargo build -p ui-shell --manifest-path bench/ui-candidates/Cargo.toml` :
  vert. L'hôte n'a pas `fontconfig.pc` ; les en-têtes/librairies de
  `libfontconfig-dev`, `libfreetype-dev`, `zlib1g-dev`, `libbz2-dev`,
  `libpng-dev`, `libbrotli-dev` et `libexpat1-dev` ont été extraits dans
  `/tmp` et utilisés via `PKG_CONFIG_PATH`/`LIBRARY_PATH`, sans installation
  système ni modification du dépôt.
- `UI_SHELL_EXIT_FRAMES=1 bench/ui-candidates/target/debug/ui-shell --jit` :
  **exit 0**, une frame réelle créée et rendue.
- Même commande sans `--jit` : **exit 0**, la coquille Rust existante reste
  fonctionnelle.
- Côté JIT : `cargo test -p ravum-lang-jit` et
  `cargo clippy -p ravum-lang-jit --all-targets -- -D warnings` : verts ;
  8 tests `HostCall` couvrent état/UI, rollback UI, trap après swap, recompile
  d'un helper seulement, fuel, ABI, schéma et migration, y compris le refus
  d'une signature de migration incorrecte avant l'appel natif.
- Revue adverse indépendante : les transactions de vue/reload, l'ABI de
  migration, la profondeur, l'ordre de peinture/hit-test, les débordements
  numériques et le défilement non fini ont été corrigés puis retestés.

## Durcissement de l'état hôte (PR #257, `2532603`)

Un audit adverse du prototype a trouvé cinq défauts ; ils sont corrigés et
couverts par des tests adversariaux dans le même rapport, sur la branche
`ui-host-state-safety` (PR #257) :

- **Forme brute ambiguë.** `HostCall` et `init` acceptaient n'importe quel
  `(Ptr, u64, u64, f32) -> ()` / `(Ptr) -> ()` : une entrée `&mut Big` recevait
  un tampon dimensionné sur un `State` sans rapport et écrivait hors bornes.
  L'IR 1.15 (`ravum-ir-1.15`) enregistre par fonction le paramètre dont le type
  vérifié est le `State` racine (`state_param`), le résultat caché
  (`state_result`) et la source de `migrate` (`migrate_param`) ; le JIT exige
  ces marques.
- **Handle pendant.** Un `State` contenant `String`/`Vec`/`Map` gardait un
  handle du tas de l'appel, libéré au retour. `StateInfo::has_heap_handles`
  (parcours des champs, variantes, arguments et agrégats) fait refuser une
  telle entrée hôte au lieu de l'exécuter sur un handle mort.
- **Migration publiée remplacée avant adoption.** `update` remplaçait la
  version en attente et perdait ses tampons d'état ; la nouvelle version
  gardait l'ancienne allocation. Elle reprend maintenant ces tampons.
- **Mesure étatique.** Une closure `Measure` pouvait répondre fini au contrôle
  puis `NaN` pendant la disposition, laissant un patch partiellement validé.
  Chaque texte doit répondre deux fois de suite, identiquement et fini.
- **Texte et enfants.** Un nœud portant les deux est refusé
  (`EventError::TextWithChildren`) : la disposition d'un texte n'atteint pas
  ses enfants.

Preuves : `cargo test -p ravum-lang-ir -p ravum-lang-jit -p ravum-lang-cli
-p ravum-lang-audio --tests` vert, `cargo clippy --workspace --all-targets --
-D warnings` vert, recensement `lowered 125/162`, oracle du corpus abaissé
vert, `ui-core` 55 et `ui-shell` 16 tests verts, `ui-shell --jit` une image
réelle avec code de sortie 0.

## Canal d'affichage sans mesure (PR #258, `ui-optimistic-state`)

Le chemin d'affichage du prototype faisait entrer du travail de rendu dans les
interactions : `patch` recalculait chaque taille de texte (`Measure` arbitraire)
et interpolait une racine échouée (`format!("{e:?}")` et `Debug` d'événements)
sur le chemin d'un clic. Un adaptateur d'affichage ne doit ni mesurer, ni
formater d'erreur, ni regénérer un `Desc` (exigence RFC-STD-UI §10 ; elle n'a
pas encore d'identifiant `UI-Dxx`, que le responsable lui attribuera).

- `ui_core::Ui::validate_view_from_events` convertit, valide la forme et mesure
  **chaque texte une seule fois**, en cache (`sizes`), hors du chemin
  d'affichage ; une mesure étatique qui répond différemment au second appel est
  encore refusée.
- `Ui::patch_validated` installe la vue validée sans mesurer ; il refuse une
  base périmée comme `patch`.
- `Ui::sized_text` sert la disposition depuis ce cache ; le compteur
  `take_pending_measures` prouve au test qu'une installation ne mesure rien.
- `JitShell::render` enchaîne exécution, validation hors chemin, installation
  validée, et vérifie en debug qu'aucune mesure n'a lieu pendant l'installation.

Preuves : `ui-core` 55 tests et `ui-shell` 16 tests verts, dont
`patch_validated_skips_measurement_but_still_refuses_a_stale_base` ; Clippy du
banc vert ; `UI_SHELL_EXIT_FRAMES=1 ui-shell --jit` : une image réelle, code de
sortie 0.

Limite : cet étage mesure zéro texte au rendu, mais il ne réduit pas encore
l'allocation du `Desc` ni la transcription des événements ; la réutilisation de
`Desc` par slot et la mesure hors ligne à l'édition restent le lot suivant.
Aucun chiffre de latence n'est revendiqué ici : la première baseline de cet
étage est publiée dans `docs/archive/reports/UI-BASELINE-2026-11-29.md`, et les seuils
de `docs/archive/ui/PLAN.md` §7 se fixent à partir d'elle, avant les campagnes.

## Apparence v2 peinte (branche `ui-core-appearance`)

Le registre v2 (#264) transportait bordure, arrondi, couleurs, opacité et
ombres, mais `ui-core` les validait sans les peindre. Ce lot les fait exister
dans l'image, sans toucher au placement :

- `ui_core::Style` gagne `look: Look` (fond, couleur de texte, bordure et sa
  largeur, arrondi, opacité). `Look::default()` garde l'apparence historique,
  donc aucune vue existante ne change.
- L'adaptateur remplit `look` depuis `style.prop` 6 (couleur de bordure),
  7 (fond), 8 (couleur de texte), 9 (largeur de bordure), 10 (arrondi),
  11 (opacité). Une largeur nulle retire la bordure au lieu de peindre un trait.
- `ui_shell::paint` émet `Op::Border` et transporte `background`, `opacity` et
  `radius` dans `Op::Fill`/`Op::Text` ; `radius` est borné à la moitié du plus
  petit côté de la boîte peinte.
- Le rendu Vello convertit la couleur brute `0xRRGGBBAA` en couleur à canal
  alpha multiplié par l'opacité de la boîte.
- La démo JIT publique utilise désormais une bordure, un arrondi et un fond.

Preuves : `ui-core` 57 tests (`registry_v2_appearance_reaches_the_painted_tree`,
`appearance_never_changes_geometry` : même rectangle et même hit qu'une vue
sans apparence), `ui-shell` 19 tests
(`explicit_colours_and_borders_reach_the_painter`,
`a_zero_width_border_paints_nothing`, `radius_is_clamped_to_the_painted_box`) ;
`UI_SHELL_EXIT_FRAMES=1 ui-shell --jit` et `ui-shell` : code de sortie 0.

Limites : ombres (`style.prop` 12/13), `z_index`, alignements, options de
texte (`text_align`, `ellipsis`, `text_wrap`), transformations 2D
(`scale`/`rotate`/`translate`) et forme du curseur sont **validés mais pas
encore peints** ; les jetons et thèmes restent en U5 ; la mesure de la
baseline UI-D9 doit être refaite après ce lot (elle ne couvre pas la peinture).

## Ombres, alignements et texte (branche `ui-core-text-shadows`)

Nouvelle étape du rendu v2, choisie pour ne **rien déplacer hors de la boîte**
du nœud :

- `Look` gagne `shadow` (props 12/13), `align_main` (16), `align_cross` (17),
  `text_align` (18), `ellipsis` (19) et `wrap` (20). Les alignements sont
  exacts (0/1/2), les booléens bit-exacts, une ombre nulle retire l'ombre.
- Le layout applique les alignements : le bloc d'enfants est centré ou aligné
  en fin sur l'axe principal, chaque enfant sur l'axe croisé. Un conteneur
  **défilant garde l'alignement de début**, sinon le défilement commencerait au
  milieu du contenu.
- `Ui::painted_text` replie par mots une largeur fixe (`text_wrap`) ou tronque
  avec `…` en avançant par `char` (jamais au milieu d'un caractère) ; le
  marqueur réserve `ELLIPSIS_WIDTH` dans la mesure, donc il n'est pas coupé. La
  largeur `Auto` d'un texte replié est calculée sur la mesure en cache : le
  rendu ne mesure toujours rien.
- `paint` émet `Op::Shadow` sous la boîte et glisse le texte selon
  `text_align` ; Vello peint l'ombre comme une boîte translucide décalée (le
  flou n'est pas encore calculé).

Preuves : `ui-core` 57 tests (`alignment_moves_children_inside_the_free_space`,
`a_scrolling_container_keeps_its_content_at_the_start`,
`ellipsis_and_wrap_change_the_painted_text_not_the_box`,
`registry_v2_shadows_alignment_and_text_options_reach_the_tree`), `ui-shell`
21 tests (`a_shadow_is_painted_under_its_box_only_when_declared`,
`centred_text_is_slid_inside_its_box_and_ellipsis_is_painted`) ; Clippy du banc
sans avertissement ; `UI_SHELL_EXIT_FRAMES=1 ui-shell --jit` : exit 0.

Limites : `z_index` (14), `visible` (15), `cursor_tint` (21), les
transformations 2D (22..=24) et la forme du curseur sont **validés mais non
appliqués** ; les transformations et `z_index` changeraient le placement ou
l'ordre de peinture, donc le hit-testing : ils attendent une décision
`UI-Dxx`. Le flou d'ombre est approché par un décalage net.

## Verify et la charte pour les couleurs v2 (branche `ui-design-contract`)

`docs/archive/ui/PLAN.md` §4 : « chaque capacité graphique arrive avec ses règles
Verify ». Le registre v2 a introduit des couleurs brutes ; l'audit de charte
(`design.off-charter`) ne regardait que les dimensions.

- `Tokens::allowed_colors` rassemble les couleurs de tous les thèmes au format
  brut `0xRRGGBBAA` (`tokens::rgba_word`) ; `audit` vérifie désormais aussi
  `background`, `text_color`, `border_color` et `border_width`, `radius`.
- Un nœud **sans** couleur peinte ne déclenche rien : l'audit ne pénalise pas
  l'absence, seulement une valeur hors charte.
- Le message d'un diagnostic de couleur affiche `#rrggbbaa` au lieu d'un `f32`
  réinterprété depuis les bits.
- L'empreinte figée du ruleset (`RULESET_LOCK`) est **inchangée** : aucune règle
  n'est ajoutée, modifiée, retirée ni repondérée, seul le périmètre audité
  s'étend.

Preuves : `ui-core` 59 tests, dont
`chart_colours_are_audited_with_the_same_determinism` (couleurs de tous les
thèmes admises, couleur hors charte et rayon hors échelle signalés,
déterminisme vérifié) et `a_charter_without_colours_accepts_unpainted_nodes_only` ;
Clippy et rustfmt du banc verts.

Limites : les jetons **nommés** (une vue qui cite `color.primary` plutôt que ses
octets) et les variantes/couleurs dérivées restent en U5, non décidés ; l'audit
compare donc des octets à des octets.

## Visibilité (branche `ui-visible-and-verify`)

`style.prop` 15 (`visible`) était validé sans effet. Il l'est désormais, selon
la règle qui ne déplace rien :

- `Look::visible` (défaut vrai) ; l'adaptateur applique la propriété bit-exacte.
- Un nœud masqué **garde sa place** dans le layout : aucun frère ne bouge.
- `Ui::hit` ignore un nœud masqué et tout son sous-arbre ; un clic à cet endroit
  tombe sur l'ancêtre peint le plus proche (comportement identique au clic sur
  un conteneur). `Ui::painted(path)` expose la règle.
- `paint` ne produit aucune opération pour un nœud masqué ni pour ses enfants.
- `Ui::verify` ne juge pas le contenu d'un sous-arbre masqué : un texte
  débordant sous un nœud invisible n'est pas une faute d'affichage. Il reste
  compté dans `rects()`, donc dans le score structurel.

Preuves : `ui-core` 61 tests dont `a_hidden_node_keeps_its_place_but_paints_and_
reacts_to_nothing`, `hiding_a_node_hides_its_whole_subtree`,
`verify_does_not_judge_content_that_is_not_painted`,
`the_visible_property_is_bit_exact_and_defaults_to_true` ; `ui-shell` 22 tests
dont `a_hidden_node_and_its_children_are_not_painted` ; Clippy et rustfmt du
banc verts ; `UI_SHELL_EXIT_FRAMES=1 ui-shell --jit` : exit 0.

Limites : le focus d'un élément masqué est refusé par le hit-testing, mais une
navigation clavier (`FocusNext`) traverse encore l'arbre complet : la règle de
focus pour les nœuds masqués fera partie d'un lot d'accessibilité, avec les
rôles et les états (plan §4).

## Intention de pointeur (branche `ui-pointer-intent`)

Le prototype traduisait un clic **avant** `dispatch`, avec deux chemins
parallèles (un `hit` direct vers Ravum, puis `dispatch`). Un seul chemin
remplace les deux :

- `dispatch` consomme le clic (focus, `take_clicks`) ; chaque cible consommée
  passe par `pointer_intent`, qui n'accepte qu'un nœud **existant et peint**
  (`Ui::painted`, donc hors nœud masqué — `style.prop` 15).
- L'intention (`PointerIntent { target, key, op }`) est la seule entrée de
  `JitShell::click` : aucune opération Ravum ne peut viser un nœud que le
  layout ne connaît pas.
- Le mode Rust (habillage) est inchangé.

Preuves : `ui-core` 61 tests et `ui-shell` 22 tests verts ; Clippy et rustfmt
du banc sans avertissement ; `ui-shell --jit` et `ui-shell` : exit 0.

Limites : l'intention ne couvre que le clic ; le survol, l'appui long et le
glisser-déposer rejoindront le même point d'entrée quand leur sémantique sera
décidée. Un clic sur un nœud masqué tombe sur son ancêtre peint : c'est le
comportement du hit-testing, pas une intention vers le nœud masqué.

## Transformations et ordre de peinture (branche `ui-d33-transforms`)

**UI-D33** appliqué dans `ui-core` : `style.prop` 14 (`z_index`) et 22/24
(`scale`, `translate`) ne sont plus seulement validés.

- `Ui::visual(path)` rend le rectangle **après** les transformations de la
  racine jusqu'au nœud ; le peintre d'`ui-shell` dessine celui-là.
- `Ui::hit` ramène le point dans l'espace **local** du nœud en défaisant les
  mêmes transformations (`local_point`), donc un clic ne peut pas désigner un
  autre nœud que celui qui est dessiné. Le test de frappe reste sur la boîte
  englobante, comme décidé.
- `z_index` départage **entre frères seulement** : le parcours d'attribution
  des rangs est un DFS par fratrie triée, et l'arbitrage du clic suit l'ordre
  de peinture — un enfant ne peut donc pas passer par-dessus un oncle.
- `scale` est une échelle **par axe** (STD-22.3 : `scale(a,b)`), bornée à 16 ;
  `translate` est un décalage, sans effet sur le layout.
- **Rotation (23) refusée** (valeur non nulle) tant que le peintre ne sait pas
  la dessiner : un no-op silencieux ferait diverger l'image et le clic, ce que
  UI-D33 interdit. C'est un refus explicite, jamais un affaiblissement.

Preuves : `ui-core` **66 tests** (25 core, 17 events, 6 hot, plus motion/
verify/tokens) et `ui-shell` 22 verts, dont
`a_translate_moves_the_paint_and_the_click_together`,
`a_scale_transforms_paint_and_hit_about_the_centre`,
`nested_transforms_compose_and_stay_consistent_with_the_click`,
`z_index_reorders_siblings_only`, `z_index_cannot_lift_a_child_above_its_uncle`,
`the_v2_transforms_reach_the_transform_model` (dont le refus de rotation),
`z_index_must_be_an_integer` ; Clippy et rustfmt propres ; `ui-shell --jit`
exit 0.

Limites : `rotate` reste refusé jusqu'à ce que le peintre sache tourner du
texte ; `z_index` ne franchit pas les niveaux (choix UI-D33).

### Curseur (`emit_cursor`)

- `Cursor` (16 formes, STD-22.3) est stocké dans le style ; `Ui::cursor_at`
  rend la forme du nœud survolé, ou celle de l'ancêtre le plus proche qui en
  déclare une, sinon `None` (l'hôte garde sa flèche : aucune forme devinée).
- `ui-shell` applique la forme à la fenêtre au survol, et seulement quand elle
  change (pas d'appel système par mouvement).
- Preuves : `the_cursor_follows_the_hovered_node_and_never_moves_anything`,
  `every_registered_cursor_kind_reaches_the_style` (dont `16` refusé).

## Limites et décisions humaines

- Le prototype ne qualifie ni Windows ni macOS, ni mobile, ni 60/120 FPS, ni
  un audit externe, ni une maturité production.
- `HostCall` est une API d'intégration non temps réel. Aucune allocation,
  compilation ou destruction n'est autorisée sur le thread audio ; `INV-05`
  reste intact.
- Les opérations utilisateur générales (`String`, `Vec`, `Map`) restent
  soumises à la limite de tas IR existante. Les allocations intrinsèques de
  `std::ui` sont bornées par le lot cœur.
- `update` est une fonction Ravum, mais la démo ne transporte pas encore des
  messages algébriques riches ni des commandes asynchrones.
- Le fichier surveillé est relu par polling à 250 ms, comme l'habillage existant.
- La source initiale est un texte intégré ; aucun plugin, token, Design
  Contract, surface audio/vidéo ou adaptateur Web n'est ajouté.
- Un `State` durable gardant des handles de tas reste un sujet de conception
  ouvert : aujourd'hui l'entrée hôte le refuse, et un futur `State` pourrait
  garder le tas vivant par session. Décision du responsable.
