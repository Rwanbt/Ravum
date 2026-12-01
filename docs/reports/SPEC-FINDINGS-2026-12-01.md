# Deux écarts trouvés en sondant la spec contre l'implémentation (2026-12-01)

Statut : **constats**. Aucun code, aucun statut de gate modifié. Ce document ne
tranche rien : les deux points demandent une décision du responsable.

Méthode : plutôt que d'attendre, j'ai compilé des programmes exerçant
**systématiquement** les API non hôte de `spec/language/stdlib.md` (sections 6,
7, 10, 11, 12, 20) et comparé trois choses : ce que le vérificateur accepte, ce
que la voie `rustc` fournit, ce que l'IR abaisse. C'est ainsi que `contains`
(#283), `lines` (#284), `to_lowercase`/`to_uppercase` (#288) et `Vec::clear`
(#289) ont été trouvés — tous des MUST de la spec refusés par l'IR.

## 1. Commentaire contradictoire dans la section 6 (`std::math`)

`spec/language/stdlib.md` §6 liste **comme fournies** :

```rv
pub fn pow(a: f64, b: f64) -> f64
pub fn sin(x: f64) -> f64
pub fn cos(x: f64) -> f64
...
```

et STD-6.6 les déclare **MUST** (« suivent l'implémentation `libm` de la
plateforme, précision non garantie »). Le premier bloc POSITIF du même
paragraphe utilise `math::pow(2.0, 10.0)`.

Mais le bloc NÉGATIF du même paragraphe dit :

```rv
// NÉGATIF — E-RES-UNKNOWN (non fournie)
fn f(x: f64) -> f64 { return math::sin(x); }
```

`sin` est listé comme fourni **et** donné comme exemple de fonction non
fournie. L'un des deux est faux. La liste normative (et STD-6.6) dit
« fournie » ; l'exemple suggère le contraire.

**Ce que je recommande** : corriger l'exemple NÉGATIF pour utiliser une
fonction réellement absente (STD-6.7 : `asin`, `acos`, `atan2`, `log2`,
`powi`, `hypot`, `cbrt`, `trunc`, `signum`, `copysign`…), par exemple
`math::asin(x)` ou `math::log2(x)`. La liste fournie ne bouge pas.

**Décision attendue** : la spec est normative, je ne la modifie pas seul.

## 2. `math::pow` / `sin` / `cos` : la spec les fournit, l'IR les refuse

Constat mesuré, pas une opinion :

| Voie | `math::pow`, `math::sin`, `math::cos`, `f64::powf` |
|---|---|
| vérificateur | acceptés (spec STD-6.6) |
| `ravum-lang run` (rustc) | fournis, résultat selon la `libm` de la plateforme |
| IR / JIT | **refusés** (`builtin std::math::pow`, `f64::powf`) |

Ce n'est pas une contradiction *interne* : la règle V2-G7 fait de `rustc` la
référence de publication et de l'IR/JIT le moteur de développement, qui couvre
un sous-ensemble. Mais la conséquence pratique est asymétrique : un programme
qui utilise `math::pow` **fonctionne en publication et refuse en
développement**. Aujourd'hui c'est assumé par MACH-5.4 (l'IR n'embarque pas de
`libm`) et le refus est nominatif, donc fail-closed — mais cela devrait être
**écrit dans la spec** (une ligne du type : « ces fonctions ne sont pas
couvertes par le moteur IR/JIT, qui refuse la fonction atteinte »), et le
registre devrait le dire sur la ligne T14.

**Décision attendue** : soit documenter l'écart dans STD-6.6 comme ci-dessus,
soit rouvrir MACH-5.4 (embarquer une `libm` bit-reproductible dans l'IR — coût
et licence à évaluer, hors de ma portée sans accord).

## 3. `for k in &m` : le vérificateur accepte, l'IR refuse

La spec STD-20.4 ne définit que `for (k, v) in &m` / `&mut m`, et ces deux
formes **s'abaissent déjà** (vérifié). Mais `for k in &m` (une seule liaison)
est **accepté par le vérificateur** : l'élément d'une table est typé comme le
couple `(&K, &V)`, donc `k` reçoit ce couple de références. L'IR le refuse
(`for` pattern over a map), ce qui est fail-closed et sans danger, mais c'est
un programme accepté qui n'a aucune chance de tourner sur le moteur de
développement.

**Ce que je recommande** : soit le vérificateur refuse ce cas explicitement
(`E-OWN-REF-ESCAPE` : une liaison qui stocke un couple de références), soit la
spec documente la forme unique `(k, v)` et le vérificateur l'impose. Je
préfère la première : elle est cohérente avec OWN-6 (aucune référence
stockable) et rend le refus antérieur et nommé.

**Décision attendue** : toucher au vérificateur change la surface acceptée du
langage ; cela vous revient.

## Ce que ces constats ne changent pas

Aucun gate n'est `PASS` ; T14/T15 restent `PARTIAL` ; les 35 refus restants du
recensement gardent leur classement (UI-D30 = 26, `assert_eq` = 1, `[f64]` = 2,
`extern` = 3, libm = 3) et rien n'a été affaibli pour obtenir du vert.
