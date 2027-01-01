# Décisions du responsable — 2026-11-30 (`assert`, E/S hôte, T14, UI)

Décisions données en conversation le 2026-11-30, enregistrées sans
interprétation ajoutée. Elles complètent les décisions du même jour
([`DECISIONS-2026-11-30-UI.md`](DECISIONS-2026-11-30-UI.md)). Les identifiants
`UI-D29` à `UI-D34` sont attribués ici pour que les lots puissent les citer ;
la RFC `std::ui` reste **PROPOSED**.

- **UI-D29 — `assert`/`assert_eq`, texte de panique** : on suit la
  recommandation « corriger le compilateur, pas la spec ». Le texte reste
  `panic: assertion failed: <fichier>:<ligne>:<colonne>` (STD-8.1) et le JIT
  porte une **table de spans** pour le produire. `assert`/`assert_eq` entrent
  dans l'IR une fois cette table en place.
- **UI-D30 — E/S hôte dans l'IR** : oui, on ajoute le **format d'appel hôte
  typé** (services host injectés, déclarés par l'hôte : opérations typées,
  jamais d'accès direct ni de `unsafe` dans le langage). C'est cette
  conception formalisée qui remplace l'exclusion actuelle des E/S hôte.
- **UI-D31 — ADR-010** : **non** pour l'instant. Le responsable corrige « les
  restes » (les refus de neutralisation IR) une fois `assert` livré, puis
  signera l'ADR depuis son autre poste. T14 reste `PARTIAL`.
- **UI-D32 — Slices `&[T]`** : on suit la recommandation ; la vue est un
  **couple explicite** (handle, offset, longueur), pas un dégrafage implicite
  vers le handle du `Vec`.
- **UI-D33 — `z_index`, transformations 2D, curseur** : `z_index` borné et
  **limité au parent** ; transformations appliquées **à la peinture et au
  hit-testing ensemble**, hit-testing sur la **boîte englobante**, rotations
  refusées pour les nœuds focalisables jusqu'à U6 ; curseur appliqué sans
  effet sur le layout.
- **UI-D34 — Designer, stockage durable, jetons, seuils** : sortie **`.rv`**
  pour le designer ; stockage **clé → texte par session** (A2), sérialisable,
  borné, `get` d'une clé absente **refusé** ; jetons nommés **option A**
  (résolution par l'hôte, nom inconnu refusé) ; seuils UI-D9 **p95 ≤ 250 µs**
  pour 120 nœuds sur la machine de référence, plus un seuil séparé pour la
  production des événements par le JIT.
