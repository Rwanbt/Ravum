# Conception proposée — appels hôte typés dans l'IR (UI-D30)

Statut : **PROPOSED**. Décision `UI-D30` prise par le responsable le
2026-11-30 : « on ajoute le format typé » (services host injectés). Ce
document fixe les options d'implémentation ; il ne les tranche pas seul.

## Le problème

L'IR n'a aucune capacité d'E/S hôte. `HostCall` (livré) est une entrée
d'application (`init`/`run`) qui **appelle le langage**, pas l'inverse. Une
fonction qui appelle `fs`, `env`, `process`, `thread` ou `net` est refusée au
point d'entrée (`lower_for` nomme la fonction). C'est ce qui empêche `ledger`
(`main` avec `env`/`fs`, `step` avec `thread::spawn`) de tourner sur le JIT.

## Contrainte posée par UI-D30

Pas d'accès direct : le langage ne connaît ni `open`, ni `read`, ni un pointeur
de fichier. Tout passe par des **opérations typées déclarées par l'hôte**, et
l'IR n'exécute qu'une opération que l'hôte a enregistrée.

## Modèle proposé (un seul, pour éviter les variantes concurrentes)

1. **Table d'opérations** : l'hôte déclare, au démarrage du module, une liste
   `(id u32, nom, arité, types d'entrée, type de sortie)`. L'id est stable
   dans la session ; le nom est pour les messages d'erreur.
2. **Instruction IR `HostOpCall { op: u32, args: Vec<Local>, dst: Option<Local> }`**,
   validée par `Module::validate` : l'id doit exister dans la table, arité et
   types doivent correspondre. Un id inconnu à la *compilation* est un refus
   nommé ; un id inconnu à l'*exécution* (table absente) est un trap, jamais
   un retour silencieux.
3. **Erreurs** : l'opération renvoie `Result<T, Error>` (le type existe déjà
   dans le langage). Aucun `panic` implicite : un échec d'E/S est une valeur,
   donc le programme décide.
4. **Profil `rt`** : l'instruction est refusée sous `effects(rt)` — même règle
   que `panic`. INV-05 reste intacte par construction.
5. **Publication `rustc`** : une opération hôte devient un appel à une
   fonction générée par l'hôte (même table, même contrat), pas une FFI
   ouverte.

## Ce que ça débloque, et ce que ça ne débloque pas

- Débloque : `ledger` sur JIT (lecture d'arguments et de fichier, écriture
  finale) **une fois** `text.lines()` (déjà adapté) et la somme parallèle
  traités par une opération hôte `spawn` **ou** ramenés au séquentiel.
- Ne débloque pas : le réseau avec attentes non bornées, les threads avec
  mémoire partagée arbitraire (hors périmètre Core 1.0, restera refusé).

## Options sur le point délicat : `thread`

- **Option 1 (recommandée)** : pas de thread du tout dans l'IR ; une
  opération hôte `parallel_sum` de type `(Vec<f64>) -> f64` si le besoin
  applicatif le justifie. Coût : le langage ne dit pas « parallèle ».
- **Option 2** : `HostOpCall` sur une opération dont l'hôte gère lui-même le
  parallélisme ; l'IR reste séquentiel du point de vue du programme.
- **Option 3** : threads réels dans l'IR — hors périmètre, refusé.

## Coût estimé

| Élément | Volume |
|---|---|
| IR : 1 instruction + validation | ~150 lignes |
| Interpréteur + JIT : 1 chemin chacun | ~120 lignes |
| Table d'opérations (hôte, publication) | ~200 lignes |
| Tests : oracle 3 moteurs, refus (id inconnu, mauvais type, sous `rt`) | ~8 cas |

## Décisions attendues

1. Validez-vous la table d'opérations comme **seul** mécanisme (aucune FFI
   directe) ?
2. `thread` : option 1, 2 ou refus assumé ?
3. Les opérations sont-elles déclarées **par module** ou par application ?
   Je recommande par application (une seule table, versionnée avec l'hôte).
