# Décisions du responsable — 2026-11-30 (`std::ui` v2, designer, état hôte)

Décisions données en conversation le 2026-11-30, enregistrées sans
interprétation ajoutée. Elles complètent [`RFC-STD-UI`](../../rfc/RFC-STD-UI.md),
qui reste **PROPOSED**.

- **UI-D26 — Registre d'événements v2, le plus complet possible** : le
  protocole `std::ui` passe en **v2** avec bump explicite (un consommateur v1
  refuse v2 et inversement, fail-closed). Le registre couvre, en plus de
  `dir`, `len.prop` {largeur, hauteur}, `len.kind` {Auto, Fixed, Fill} et
  `style.prop` {rembourrage, écart, décalage x/y, défilement, focalisable} :
  largeur de bordure, arrondi, couleur de bordure, couleur de fond, couleur
  de texte, opacité, largeur, flou et couleur d'ombre, visibilité, indice
  d'empilement, alignement sur la ligne et sur l'autre axe, mode de
  justification du texte, transformation 2D et curseur. Les valeurs `f32`
  restent transportées en bits (aucune interpolation) et chaque propriété est
  bornée ou refusée par les trois consommateurs (publication `rustc`,
  interpréteur, JIT).
  Composition, non interprétée : **les jetons, thèmes et descriptions de
  couleurs restent en U5** (non décidés). Cette décision ne tranche donc pas
  la façon dont une couleur est nommée, héritée ou vérifiée par le Design
  Contract ; elle transporte des valeurs brutes.
- **UI-D27 — Designer UI** : le lot designer peut donc impliquer le registre
  v2 (bordure, arrondi, couleurs), et non le minimum v1.
- **UI-D28 — État hôte** : option **A2** de
  [`HEAP-STATE-PROPOSAL-2026-11-29`](../design/HEAP-STATE-PROPOSAL-2026-11-29.md).
  Un `State` hôte reste **sans handle** ; les textes durables passent par une
  API de stockage explicite, sérialisable et migrable. La dite API est une
  nouvelle entrée `std` et demande donc sa propre décision avant d'être
  écrite : aucun code de stockage n'est ajouté sur la seule base de cette
  ligne.
