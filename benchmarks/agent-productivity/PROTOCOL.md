# Protocole G2 — fixé le 2026-12-26, avant tout essai

Toute modification après le premier essai réel est datée ici et invalide la comparaison avec les
essais antérieurs (le rapport porte le SHA-256 du harnais).

## Amendement 2026-12-26, avant le premier essai réel

Décision du responsable : les mesures de référence utilisent un modèle local à poids ouverts, servi
sur la boucle locale par un serveur compatible OpenAI (`runners/openai_local.py`).

- **Répétitions du pilote : 5 par cellule (45 essais), au lieu de 10** : trop lent sur cette machine
  (≈ 480 tok/s en lecture et 26 à 42 tok/s en écriture, mesurés hors tâches). N n'est pas modifié
  ensuite.
- Réglages identiques pour les trois conditions : température 0,2, graine = numéro de répétition,
  top-p 0,95, top-k 20, min-p 0, 8 192 tokens de sortie au plus, fenêtre de 65 536, raisonnement
  désactivé, sans cache de prompt ni décodage spéculatif.
- Le harnais prend le verrou machine (`G2_LOCK`, partagé) pour chaque appel modèle et chaque
  compilation ; son attente est retirée des temps et enregistrée (`lock_wait_s`).

## Question

À modèle et budget égaux, produire un programme qui passe des tests cachés coûte-t-il moins de
tokens et de temps en Ravum qu'en Rust ? Aucun avantage n'est supposé. Les −25 % de tokens et
−30 % de temps sont des hypothèses.

## Conditions

| Condition | Contexte donné au modèle |
|---|---|
| `ravum-nodoc` | énoncé, source, diagnostics |
| `ravum-doc` | idem + guide de démarrage, spec de la bibliothèque standard, skill Ravum et table des erreurs (≈ 113 ko) |
| `rust` | énoncé, source, diagnostics |

La documentation est envoyée à chaque appel et comptée dans les tokens d'entrée. Le coût de sa
rédaction et de son entretien n'est pas mesuré.

## Tâches

Programmes en ligne de commande ; l'oracle est `(arguments) -> (stdout, code de sortie)`, identique
dans les deux langages. Pilote : défaut logique (`t1`), erreur de typage après évolution d'un modèle
d'état (`t2`), fonctionnalité à fonctions dépendantes (`t3`). Énoncé identique ; les sources de
départ portent le même défaut. Une tâche n'est admise que si `run.py verify` passe.

Non couvert par le pilote : violation de contrat, refactorisation, application active,
régression détectée par les tests en tant que tâche propre, multiagents (espace partagé contre
worktrees), Go et TypeScript.

## Équité

Même modèle, version, réglages, outils (aucun : le harnais mène la boucle), machine et budget.
Boucle : réponse → fichiers complets écrits → compilation + exemples visibles → diagnostics rendus
tels quels. Arrêt d'un essai au premier : exemples visibles réussis, 6 cycles, 900 s, 300 000 tokens
entrée+sortie. Le plafond de tokens est choisi pour ne pas contraindre `ravum-doc`.

## Tests d'acceptation

`hidden.json` n'est jamais copié dans l'espace de travail ni montré. La notation reconstruit à partir
de l'état initial et des seuls fichiers `src/*.rv` / `src/*.rs` : manifestes, dépendances et tests ne
sont pas modifiables. Compilation et exécution sous `bwrap` : racine en liste blanche en lecture
seule, écriture limitée au dossier temporaire de l'essai (à la compilation), sans réseau ; dépôt et
tâches absents. Le harnais s'arrête sans `bwrap` ou si son auto-test échoue. Le runner n'est pas
isolé et ne reçoit pas l'emplacement des tâches ; un runner ayant accès au disque doit être isolé
par l'opérateur.

Limite : dépôt public, donc tâches, tests et références du pilote peuvent être connus d'un modèle
futur ou lus par un agent ayant accès au disque. Le pilote valide l'outillage. **La campagne doit
utiliser un jeu retenu hors dépôt** (`--tasks`), gelé par son SHA-256 ; les sessions interactives
tournent sans accès au dépôt ni à ce jeu.

## Mesures

Par essai : succès (tous les tests), cas cachés en échec (défauts résiduels), cycles, appels modèle,
tokens entrée / sortie / cache / raisonnement tels que rendus par le runner, temps modèle,
compilation, tests, total, premier résultat valide, résultat vérifié, CPU des processus fils,
pic RSS (borne supérieure cumulée, pas par essai). Appels outils : 0 par construction en mode chat.
Coût en argent : `null` tant qu'aucun tarif n'est fixé. Indisponible ≠ zéro.
CPU et RAM d'un modèle local servi par un démon ne sont pas mesurés.

## Plan et statistiques

- 10 répétitions par cellule tâche × condition ; ordre aléatoire à graine publiée.
- N fixé avant le lancement ; aucun arrêt anticipé ni ajout après lecture des résultats.
- Tous les essais sont publiés. Une erreur d'infrastructure est enregistrée (`infra_error`) ; elle
  n'est relancée que dans un fichier séparé, motif écrit, au plus 5 % du plan, sinon campagne rejetée.
- Par cellule : taux de succès avec intervalle de Wilson à 95 %, médiane et quartiles.
- Critère principal : rapport Ravum/Rust de la moyenne géométrique par tâche du coût par succès
  (somme sur tous les essais, échecs compris, divisée par le nombre de succès), pour les tokens et le
  temps ; intervalle bootstrap à 95 % (5 000 tirages, graine 0). Intervalle contenant 1 : pas de
  conclusion. Une tâche sans succès : `NA`, signalée comme telle.
- Trois tâches ne permettent aucune généralisation aux tâches, seulement une description.

## Biais connus

- Connaissance préalable : Rust est dans l'entraînement, Ravum non. D'où les deux conditions Ravum.
- Tâches écrites par les auteurs de Ravum, petites, en un fichier : ni favorables ni représentatives
  par construction ; la campagne demande un auteur ou un relecteur indépendant.
- Ravum sans concaténation `String + &str` : les références ont dû être corrigées pour cela ; les
  énoncés ne le signalent pas.
- Compilateur `ravum-lang` en profil debug, Rust compilé par `cargo` en profil dev : les temps de
  compilation ne comparent pas deux toolchains optimisés.
- L'identifiant du modèle, sa version et ses réglages sont conservés hors dépôt ; le dépôt ne porte
  qu'un libellé neutre.

## Campagne 2 — préenregistrée avant tout essai de cette campagne (commit dédié)

Elle remplace, pour ses essais, le plan du pilote ; les deux ne sont pas comparables (tâches et
conditions modifiées **après** lecture du pilote, avant tout essai de la campagne 2).

**Tâches** (8, un fichier chacune, mêmes programmes et mêmes règles dans les deux langages) :
`t1` défaut logique, `t2` évolution d'un modèle d'état, `t3` fonctionnalité, `t4` réparation d'erreurs
de type, `t5` migration de données, `t6` concurrence (threads et canal : interblocage, lot perdu),
`t7` régression après refactorisation, `t8` fonctionnalité sur pile. Au moins un exemple visible par
règle susceptible d'être mal appliquée ; `mutants.json` en donne la preuve : pour chaque tâche, trois
à quatre violations plausibles, appliquées à la référence de chaque langage, compilent et échouent sur
les exemples visibles (`run.py verify`). La couverture des mutants n'est pas exhaustive. `t2` : le
pilote s'arrêtait sur un exemple unique qui ne distinguait pas la règle violée ; les exemples couvrent
désormais chaque transition. Là où Ravum exige une écriture que Rust n'exige pas (`&*x`), le code de
départ la porte déjà, pour que les erreurs à réparer soient les mêmes.

**Conditions** (3) : `ravum-nodoc`, `ravum-compact` (notes d'environ 2 ko, [`ravum-notes.md`](ravum-notes.md),
envoyées à chaque appel), `rust`. `ravum-doc` (≈ 113 ko) est abandonnée : au pilote elle multipliait les
tokens d'entrée et le temps sans gain de succès, et elle ne tient pas dans le budget. Les notes sont
générales (différences de syntaxe et de bibliothèque avec Rust, vérifiées contre le compilateur),
mais leur auteur connaissait les tâches : biais possible en faveur de `ravum-compact`.

**Plan** : 8 × 3 × N = 10, soit **240 essais**, ordre aléatoire de graine 2. Durée estimée 2 à 4 h.
N, tâches, notes, réglages du modèle et boucle ne changent plus ; les réglages sont ceux du pilote.
Aucun arrêt anticipé. Si la campagne est interrompue, le résultat publié est le partiel, déclaré tel.

**Critères** : principal, comme ci-dessus (coût par succès, `ravum-nodoc`/`rust` et
`ravum-compact`/`rust`, tokens et temps ; `NA` si une tâche n'a aucun succès). Secondaires, définis
d'avance : écart de taux de succès (moyenne sur les tâches, bootstrap stratifié), et coût cumulé de
tous les essais divisé par le nombre de succès, par condition (descriptif, sans intervalle). Les
intervalles ne sont pas corrigés pour les comparaisons multiples. Aucune conclusion au-delà de ces
tâches et de ce modèle.

## Campagne 3 — syntaxe tolérante et notes de diagnostic (préenregistrée avant tout essai)

**Question.** Le compilateur du commit `3b5c401b` (abandon de valeur vérifié, `let _`, `to_string` sur
un texte, notes de remède dans les diagnostics) change-t-il le succès et le coût Ravum mesurés à la
campagne 2 ?

**Inchangé** : les 8 tâches, `ravum-notes.md` (les notes ne mentionnent pas la nouvelle syntaxe),
`run.py`, le runner, la boucle, les budgets, le modèle, le moteur, les paramètres du serveur, la graine
du modèle (= répétition). Le harnais est lancé par une enveloppe hors dépôt qui appelle les fonctions
de `run.py` sans les modifier et permet seulement la reprise après interruption. L'empreinte
`harness_sha256` diffère de celle de la campagne 2 parce qu'elle couvre ce fichier ; l'identité du
code, des tâches et des notes se vérifie par `git diff 8da0a86d`.

**Plan.** `ravum-nodoc` et `ravum-compact`, N = 10, soit 160 essais, graine d'ordre 2 (l'ordre diffère
de la campagne 2, qui mélangeait trois conditions). Rust n'est pas touché par le changement : les 80
essais Rust de la campagne 2 servent de référence **si** le rejeu, avant la campagne, de toutes les
requêtes Rust enregistrées de la répétition 0 rend des réponses et des nombres de tokens identiques.
Au moindre écart, la condition `rust` est relancée (240 essais). N, tâches et notes ne changent plus ;
aucun arrêt anticipé, aucun ajout après lecture.

**Mesures, définies d'avance.** Principal : écart de taux de succès campagne 3 − campagne 2, par
condition Ravum (moyenne sur les tâches, bootstrap stratifié à 95 %, graine 0). Secondaires : succès par
tâche ; cycles, tokens et temps par succès (tous essais confondus) ; critère de la campagne 2 face à
Rust (`NA` si une tâche n'a aucun succès) ; nombre de cycles refusés par `E-TYP-STATEMENT-VALUE`,
`E-PARSE-EXPECTED` et `E-RES-UNKNOWN` avant et après ; part des premières réponses identiques à celles
de la campagne 2 (à requête identique, contrôle du moteur).

**Limites de la comparaison, déclarées d'avance.**

- Pas la même session : pas d'ordre entrelacé avec la campagne 2 ; charge de la machine et de la carte
  graphique différentes. Les temps sont indicatifs ; succès, cycles et tokens sont moins sensibles.
- Le changement mesuré est un bloc : syntaxe, notes de diagnostic et les autres changements du
  compilateur entre `8da0a86d` et `3b5c401b` ne sont pas séparables.
- La syntaxe a été choisie **après** lecture des échecs de la campagne 2 sur ces mêmes tâches : le
  résultat ne dit rien sur d'autres tâches (surajustement possible).
- Les limites de la campagne 2 demeurent (un petit modèle, répétitions peu indépendantes).
