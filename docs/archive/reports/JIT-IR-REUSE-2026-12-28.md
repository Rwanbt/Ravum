# Traduction incrémentale en IR : recomposeur d'essai

> **Status: prototype not merged.** The recomposer and its tests described here
> are kept outside this repository history (local commit 9c9f8502). Nothing in
> the product reuses lowered IR. Figures below are indicative.

- **Date** : 2026-12-28. **Base** : `dev` `dc995175`. Linux x86-64, 16 cœurs,
  rustc 1.95.0.
- **Statut** : **non activé**. Aucune commande n'appelle
  `lower_checked_reusing` ; seuls les tests et la mesure le font.
- **Verdict** : utile surtout vers 36k lignes ; pas d'activation recommandée
  pour l'instant (voir la fin).

## Dépendances d'une fonction IR

| Dépendance | Couverte par |
|---|---|
| Corps de la fonction | octets du corps |
| Signatures, types, génériques (déclaration et corps), constantes, contrats, invariants et leur texte, `use`, modules, `State`, `extern` | tous les octets des sources hors des corps |
| Numéros (`FuncId`) des fonctions ordinaires, ordre des `async fn` (étiquettes des futurs) | idem : la liste et l'ordre des fonctions ne peuvent pas changer sans eux |
| Présence de `task::timeout` dans un corps quelconque (change toutes les attentes) | drapeau global |
| Instances génériques, clones profonds, fonctions synthétisées (numéro selon l'ordre de première demande, rang dans le nom) | la fonction qui en demande n'est jamais réemployée |
| Positions source écrites dans l'IR (`assert`, `assert_eq`) | position du corps (fichier, ligne, colonne) ; position hors du corps : jamais réemployée |
| Faits du vérificateur sur ses nœuds | les lignes ci-dessus (inférence locale au corps) |

Les chaînes et messages sont inscrits dans les instructions. Le langage n'a pas
de fermetures. Les passes sur tout le module (réécriture des appels bloquants
avec des fils, enveloppe de `main`, disposition de `State`, bouchons hors
d'atteinte, validation) sont rejouées à chaque recomposition. Un découpage qui
ne correspond pas aux sources ne réemploie rien.

Conséquence : toute modification hors d'un corps de fonction ordinaire
(signature, type, constante, ajout, suppression ou réordonnancement, commentaire
entre deux fonctions, corps générique) retraduit tout.

## Preuves

`crates/ravum-lang-ir/tests/recompose.rs` compare le module recomposé au module
frais, en entier, ou le même refus :

- 960 éditions déterministes générées (12 graines), avec et sans points
  d'entrée : littéraux, corps, ajout, suppression, réordonnancement, constantes,
  champs, invariants, génériques, `async`, `task::timeout`, lignes insérées ;
- les 13 fichiers de `examples/`, jusqu'à 60 éditions chacun (lignes insérées,
  chiffres changés) ;
- un paquet de trois fichiers.

Fautes injectées, une à une : sans la position, le corps, le reste des sources,
le drapeau `timeout` ou le refus des instances, au moins un test échoue. La
garde « position hors du corps » n'est exercée par aucun test : aucun programme
connu ne la déclenche.

## Mesure (indicative)

`measure_recomposition` en release, verrou exclusif, charge 3 à 5, alternance
de l'ordre, trois séries de 40 traductions par variante. Étape `lower` seule,
p50 en ms (p95 entre parenthèses), édition d'un littéral ou d'une chaîne :

| Paquet | Fraîche | Recomposée | Fonctions réemployées |
|---|---:|---:|---:|
| 1k | 1,17–1,21 (1,6–2,3) | 0,23–0,25 (0,3–1,2) | 175 / 176 |
| 5k | 6,6–7,1 (8,1–9,7) | 1,3–1,5 (1,8–2,7) | 900 / 901 |
| 36k | 53–55 (59–67) | 17,6–18,2 (21–26) | 7 200 / 7 201 |
| Ledger | 5,8–5,9 (6,1–7,5) | 1,3 (1,4–2,3) | 51 / 56 |

**Sans réemploi** (une fonction ajoutée, 36k, une série) : 62 ms contre 51,
soit **+12 ms** (copie des fonctions et des sources pour le cache).

Les corpus `scale-*` n'ont ni génériques ni `assert` : leur taux de réemploi est
le cas favorable. Sur les séquences générées, riches en génériques et clones,
les éditions de littéraux réemploient 78 % des fonctions. La mémoire du cache
(une copie des fonctions et des sources) n'est pas mesurée.

## Faut-il l'activer ?

- **36k** : environ 36 ms de moins sur l'étape, à rapporter aux 172 ms de la
  reconstruction ([mesure précédente](JIT-WATCH-STAGES-2026-12-28.md), autre
  série : ordre de grandeur, environ 20 %).
- **Ledger** : environ 4,5 ms sur une quarantaine. **1k** : moins de 1 ms.
- **Coût** : +12 ms à 36k quand l'édition sort d'un corps, et surtout un risque
  durable. Toute nouvelle entrée globale de `lower.rs` devrait être ajoutée à la
  clé ; rien ne le force à la compilation, et une omission activerait du code
  périmé.

Recommandation : garder le recomposeur sous test sans l'activer tant que les
paquets réels restent de la taille de Ledger. Avant une activation : décision du
responsable, mesure sur la boucle entière, et mode de contrôle comparant
recomposée et fraîche sur des sessions réelles.
