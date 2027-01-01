# Conception proposée — un `State` hôte qui garde des handles de tas

Statut : **PROPOSED**. Ce document ne ratifie rien et n'est pas un ADR : il
propose une conception au responsable, avec les alternatives et les coûts
mesurés. Aucun code de production n'est modifié par ce document.

## Problème

Depuis l'IR v1.15, une entrée hôte (`init`, `step`, `run`, `migrate`) refuse un
`struct State` qui contient `String`, `Vec`, `Map` ou un type qui en porte un
(`StateInfo::has_heap_handles`). Le refus est correct : dans le JIT, le tas est
un `Heap` créé **par appel** (`exec::OutputSink::new` côté JIT, `Interp` côté
interpréteur). Un handle rangé dans `State` désigne un objet du tas de l'appel
en cours ; au retour, ce tas est détruit et le handle suivant pointe sur un
objet inexistant (au mieux un fault `invalid object handle`, au pire un objet
d'un autre appel).

Une UI réelle a besoin de chaînes durables : un texte saisi, une liste de
tâches, un nom d'utilisateur. Sans conception, ces données n'ont pas de place
dans `State`.

## Prérequis : la propriété des handles (REVIEWED 2026-11-29)

Lu : `spec/language/ownership.md` (OWN-1 à OWN-6), `spec/language/reload.md`.

Ce que le contrat garantit aujourd'hui, et qui cadre la conception :

- OWN-2.2 : `String` et `Vec<T>` sont **mobiles** ; OWN-6.1 interdit de stocker
  une référence non `&'static`, mais **rien n'interdit de stocker une valeur
  `String` mobile dans un champ**. La propriété du texte est donc portée par la
  valeur, pas par une référence : un `State { last: String }` est un contrat
  valide, que seul l'exécution hôte refuse aujourd'hui (IR v1.15).
- OWN-6.14 : `clone` est une copie **profonde**, aucun objet du tas n'est
  partagé. Un `State` cloné n'a donc pas d'alias avec l'original ; le coût est
  une recopie, pas un partage.
- OWN-5.3/5.5 : déplacer un champ de struct est suivi par champ ; déplacer un
  élément de `Vec` est interdit. Un `State` dont un champ a été déplacé n'est
  plus utilisable entièrement (`E-OWN-PARTIAL-MOVE`), ce qui protège la
  cohérence du tampon.
- **Il n'y a pas de règle de durée de vie de handle** : le langage ne dit rien
  sur le tas qui héberge un objet. C'est le point absent, et donc le vrai sujet
  de conception — pas l'aliasing, que les règles ci-dessus couvrent.

Conclusion du prérequis : le langage autorise un `State` porteur de handles ;
le refus actuel est une limite **d'exécution** (un tas par appel), pas de
sémantique. Les alternatives ci-dessous portent donc sur l'exécution.

## Alternatives

### A1 — Tas de session (le tas survit à l'appel)

`State` garde les handles ; le tas qui les a créés reste vivant tant que la
session vit.

- Coût : un `Heap` par session au lieu d'un par appel ; consommation qui
  grandit avec l'historique sauf si l'on ajoute une politique de récupération
  (pas de ramasse-miettes dans le langage aujourd'hui : un `String` remplacé
  par un `step` resterait vivant, donc fuite par construction).
- Avantage : aucun changement de langage, aucune API visible.

### A2 — `State` sérialisable seulement

`State` reste un `struct` sans handle, et les données durables passent par une
API explicite de stockage de texte (`store::set`/`store::get`), côté hôte.

- Coût : une API `std` nouvelle, donc une décision de conception `std` ; pas de
  `String` naturel dans `State`.
- Avantage : pas de handle dans un tampon brut, tout reste contrôlable par
  l'hôte et migrable (les textes se sérialisent).

### A3 — `State` interdit aux handles, mais un seul `String` de travail autorisé

`State` ne garde rien de durable ; `step` peut construire des `String` dans son
appel et les rendre via la vue.

- Coût : beaucoup de résolutions de texte dans la vue ; pas de liste durable.
- Avantage : garde la migration d'état (`migrate`, HR-1.7) conforme, car les
  textes ne font pas partie du schéma migré.

## Point dur commun : la migration

`migrate(old: Old) -> State` (HR-1.7) est une transaction : l'ancien schéma est
lu dans un tampon brut, le nouveau est écrit. Un `State` qui contient des
handles rend cette transaction non sérialisable : on ne peut pas copier un
handle d'un schéma à un autre sans le recréer. Toute solution qui autorise les
handles dans `State` doit donc dire **comment** `migrate` traite les champs à
handle : recréer par sérialisation (`String::from`), interdire leur présence,
ou refuser toute migration d'un état porteur de handles.

## Ce que je propose

1. Le prérequis de propriété est fait (ci-dessus) : il ne bloque pas le choix,
   aucun changement de règle OWN n'est nécessaire.
2. Aucun code de production avant votre décision : le refus actuel reste en
   place (fail-closed, IR v1.15).
3. Si vous choisissez A1, je propose d'exiger qu'un `State` portable de A1
   **n'autorise la migration que si** ses champs à handle peuvent être
   reconstruits par une fonction dédiée (`fn migrate_text`) que vous auriez
   décidée. Si vous choisissez A2, la fonction de stockage est une nouvelle
   entrée de la std, donc une décision `std` séparée.

## Questions au responsable

1. A1, A2 ou A3 ?
2. Si A1 : la fuite par construction (pas de ramasse-miettes) est-elle
   acceptable pour le MVP, ou faut-il une récupération par session ?
3. Si migration : des textes dans `State` sont-ils dans le périmètre de
   `migrate`, ou hors schéma ?
