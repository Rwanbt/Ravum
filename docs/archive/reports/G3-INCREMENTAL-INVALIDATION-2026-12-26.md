# G3 — Invalidation incrémentale : causes et corrections (2026-12-26)

> Mesures **indicatives** (machine non isolée, une exécution, sonde temporaire
> non versionnée). Statut : `TESTED`. Aucun gate n'est déclaré.

Base : `dev` `697e07d`. Baseline d'origine : `G1-DEV-LOOP-BASELINE-2026-12-26`.

## Causes et corrections (`crates/ravum-lang-incr/src/package.rs`)

| Cause | Emplacement d'origine | Correction |
|---|---|---|
| Un refus remplaçait l'état par un état sans instantané : la correction revérifiait tout | `check_package_with_facts`, construction de l'état suivant et cas « previous check had errors » | un refus conserve le dernier état **accepté** (textes, empreintes, faits, cache) |
| Les types du prélude (`Map`, `Error`...) ont un identifiant hors de tout fichier, jamais jugé stable : 40 des 56 corps de Ledger n'étaient **jamais** réutilisés | `refs_of` | ces identifiants sont ignorés (ils sont constants ; leurs noms sont réservés, `E-RES-CONFLICT`) |
| Un commentaire décale le texte : la règle du préfixe invalidait la suite du fichier | calcul de `bound` | un fichier aux mêmes jetons garde ses identifiants ; les positions des faits réutilisés sont déplacées (`Facts::relocate_spans`) ; un corps avec diagnostic est revérifié |

### Trouvé en relecture : types atteints par un autre élément

La règle par noms ne regardait que les noms écrits dans le corps : `f` utilise
`a::g() -> S`, le champ `b::T` de `S` passe de `i64` à `String`, et les faits
périmés « `S` est copiable » restaient réutilisés (double déplacement accepté,
effets de `clone` faux). Le défaut existait sur `dev` ; la réutilisation des
corps à types du prélude l'élargissait. Correction (`propagate`) : les noms
changés se propagent jusqu'au point fixe à tout élément dont la signature (avec
l'en-tête `impl`) ou la définition les mentionne ; les variantes d'un `enum`
changé comptent aussi. Deux tests reproduisent le refus manqué, avec et sans
`Map`, et un troisième enchaîne des changements de types entre fichiers
(diagnostics et faits égaux au contrôle à froid) ; les deux échouent si la
propagation est désactivée.

Inchangé : profil `rt` sans réutilisation, corps qui créent un fil, liens de
récursion générique, arrêt global, `use`/`mod` modifiés.

## Corps revérifiés

| Édition (Ledger, 56 corps) | Avant | Après |
|---|---|---|
| commentaire | 41 | 1 |
| dernier corps d'un fichier | 41–42 | 2 |
| fonction invalide ajoutée en fin de fichier | 42–43 | 3 |
| correction | 56 | 2 |

Ces nombres sont identiques après la correction de relecture. À 36k, l'ajout
d'un champ à un type d'un module revérifie 49 corps.

| Corpus 36k (7201 corps), corps modifié | Avant (G1) | Après |
|---|---|---|
| correction après refus | 7201 | 49 |
| durée de `check_package` à la correction | non isolée ; front 488 ms | environ 60 à 66 ms |

## Coût fixe à 36k (commentaire, 0 corps revérifié) — non corrigé

Instrumentation temporaire de `watch --backend jit` en release, front d'environ
360 à 390 ms : chargement 55 ms, **contrôle 65 à 70 ms**, **abaissement IR
(`lower_for_session`) environ 220 ms**, libérations environ 20 ms. La part
dominante est dans `ravum-lang-ir` (hors de cette zone) : abaisser seulement ce
qui a changé y est le prochain travail.

## Oracle

`tests/package_cold_warm.rs` compare diagnostics et faits (types, résolutions,
effets, appels, ownership) à un contrôle complet à froid. Ajout : six séquences
de 40 éditions enchaînées (commentaires, éditions valides, refus, retour au
dernier texte accepté et à la base), avec faits gardés (`watch`) et faits
déplacés (serveur de langage). Vérifié que l'oracle échoue si le déplacement
des positions est désactivé. L'IR n'est pas comparée directement : elle est
dérivée des faits, comparés en entier.

## Limites

- Une erreur d'**analyse syntaxique** ou de chargement remet encore l'état à
  zéro dans `watch --backend jit` (`watch_jit.rs`, `*state = None`) : hors zone.
- Une édition qui ajoute ou retire des nœuds invalide toujours la suite du même
  fichier (identifiants séquentiels).
- `driver.rs` (mono-fichier, hors chemins produit) n'est pas modifié.
