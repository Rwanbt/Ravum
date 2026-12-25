# Décisions du responsable — 2026-12-25

Le responsable a accepté les quatre recommandations issues de la revue interne du
24 décembre. Aucune ne ratifie un ADR, D2, D4, D9 ni T12, et aucune ne change
l'état d'un gate.

| ID | Décision | Suite |
|---|---|---|
| DEC-1225-1 | Le profil `rt` interdit la récursion (directe, mutuelle, méthodes, instances génériques, destruction ; refus si l'appelé est inconnu) et borne la pile à la compilation. La terminaison des boucles reste à la charge de l'hôte | Code et spec (EFF-4.13, EFF-4.14, EFF-6.3, DSP-1.8) |
| DEC-1225-2 | Les programmes réseau compilés ont une taille maximale de ligne (et de `read_exact`), rendue en `Err`, identique sur les trois moteurs : 16 Mio. Les délais configurables sont reportés à une version ultérieure, non implémentés | Code et spec (STD-17.9) |
| DEC-1225-3 | Le retour en arrière de l'état pendant une migration à chaud est accepté et documenté ; aucun changement de comportement | Spec (HR-1.9) |
| DEC-1225-4 | Autorisation de mettre à jour les seules lignes factuelles périmées d'`AGENTS.md` (statuts des ADR, audit externe, liste des gates) ; aucune obligation changée | Documentation |

## Acceptations complémentaires du même jour

| ID | Décision | Suite |
|---|---|---|
| DEC-1225-11 | Délais réseau : API explicite (`net::connect_timeout`, `net::set_timeout`) rendant `Err` à l'expiration ; défaut fixe pour `http::get`/`post` seulement (30 s) ; aucun défaut pour les connexions brutes ni `accept` ; connexion inutilisable après expiration ; identique sur les trois moteurs, enregistré et rejoué sous `det` | Code et spec (STD-17.10 à STD-17.12, STD-19.9) |
| DEC-1225-12 | Dans la publication, une récursion sans fin ou trop profonde hors `rt` finit par une faute propre, sans limiter la récursion profonde qui fonctionne | **Non implémentée** : voir ci-dessous |

### DEC-1225-12 — mesure et options (rien n'est implémenté)

Contrôle essayé sans `unsafe` : adresse d'une locale comparée à un plancher par
thread, à l'entrée de chaque fonction Ravum. Mesures locales (Linux x86-64,
`rustc -C opt-level=3`, temps CPU médian, machine chargée), branche issue de
`1c80b64` :

| Variante | Programme | Surcoût |
|---|---|---|
| Contrôle en ligne | `fib` récursif | 1 à 4 % ; mais supprime l'élimination des appels terminaux : `count(100 000 000)`, qui marche aujourd'hui en `--release`, finit en `stack overflow` |
| Contrôle hors ligne partout | `fib` récursif | environ +50 % |
| Hors ligne pour les fonctions finissant par un appel | récursion terminale, 10⁹ tours | environ 19 fois plus lent (2,03 s contre 0,11 s) |

Le seuil de 5 % fixé par le responsable est dépassé : la décision reste à prendre.

Options :

1. Contrôle en ligne partout sauf, en `--release`, dans les fonctions finissant
   par un appel (contrôlées en debug seulement). Coût attendu proche de la
   première ligne, non mesuré sous cette forme ; en `--release`, une récursion
   sans fin passant par ces fonctions sans devenir une boucle garde l'arrêt brut.
2. Comme 1, avec une analyse du graphe d'appels pour ne contrôler que les
   fonctions récursives : coût nul ailleurs, même trou.
3. Intercepter la faute de la page de garde (gestionnaire de signal et pile
   alternative) : coût nul à l'exécution, mais `unsafe` et code propre à chaque
   système dans le runtime publié.
4. Lancer le programme sous un processus parent qui traduit l'arrêt en message :
   ne couvre que `ravum-lang run`/`test`, pas le binaire livré.
5. Garder le comportement actuel et le documenter.
