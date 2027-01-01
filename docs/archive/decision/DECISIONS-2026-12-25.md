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

Le même jour, le responsable a demandé de corriger les deux manques laissés par
DEC-1225-1 et DEC-1225-2.

| ID | Décision | Suite |
|---|---|---|
| DEC-1225-5 | `init` et `migrate` d'un bloc DSP sont soumis à l'interdiction de récursion et à la borne de pile de `rt`, et à elles seules | Code et spec (EFF-4.15, DSP-1.8) |
| DEC-1225-6 | Les lectures d'entrée standard et de fichier entier sont bornées et rendent `Err`, à l'identique sur les trois moteurs : 16 Mio par ligne, 256 Mio par fichier | Code et spec (STD-2.10, STD-3.7, HR-2.4) |

Le responsable a ensuite accepté le rapport et ajouté :

| ID | Décision | Suite |
|---|---|---|
| DEC-1225-7 | `init` et `migrate` d'un bloc DSP ont leur propre borne de pile, 4 Mio ; `process_sample` garde 256 Kio. L'hôte les appelle sur un fil avec au moins 4 Mio libres. Remplace la borne de DEC-1225-5 | Code, hôte et spec (EFF-4.15, DSP-1.8) |
| DEC-1225-8 | `io::read_line` suit STD-2.8 : fin d'entrée sans octet → `Err("unexpected end of input")`, sur les trois moteurs. **Changement incompatible** | Code (STD-2.8) |

La limite d'état de 64 Kio de l'ABI DSP 3 (RFC-DSP-ABI-2 DSP3-3, `ACCEPTED`)
n'est pas modifiée : une ligne à retard de 3 s à 48 kHz passe la vérification,
mais `ravum-patch-host` refuse de la charger.

## Ajout du même jour — isolation du compilateur du daemon

| ID | Décision | Suite |
|---|---|---|
| DEC-1225-9 | Isoler le compilateur de `ravum-daemon` : environnement réduit à une liste d'autorisation pour tout `rustc` lancé ; sous Linux, accès fichiers restreint par Landlock. Sans Landlock, le daemon démarre et le signale ; un mode strict refuse. macOS et Windows ne sont pas isolés au niveau fichiers | Code et documentation ([`THREAT_MODEL.md`](../../security/THREAT_MODEL.md) §6.1) |

## DEC-1225-13 — exception de doublon `syn@2.0.119`

Le responsable autorise, dans `deny.toml`, le doublon de la version exacte
`syn@2.0.119`, amenée par `enumflags2_derive` (dépendance de `landlock`,
isolation du daemon, DEC-1225-9). Composant de compilation seulement ; toute
autre version dupliquée reste refusée.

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

Le responsable a ensuite décidé :

| ID | Décision | Suite |
|---|---|---|
| DEC-1225-14 | La limite d'état de `ravum-patch-host` (ABI DSP 3) passe de 64 Kio à 4 Mio, à condition que la copie, l'allocation, la migration et la destruction de l'état n'aient pas lieu dans le rappel audio | Code, amendement daté de RFC-DSP-ABI-2 DSP3-3, DSP-1.9 |

La vérification a trouvé une copie proportionnelle à l'état dans le rappel
audio : la prise d'instantané d'une migration à chaud (`OpaqueRunner::process`).
Aucune correction sans copie ne conserve le comportement (l'ancienne version
continue pendant la migration). Elle reste donc limitée à 64 Kio : au-delà, la
migration à chaud est refusée (`StateTooLargeForLiveMigration`) ; le
remplacement à schéma égal et la migration hors rappel (`Block3Host`,
`OpaqueBlock`) acceptent 4 Mio.

## DEC-1225-10 — carburant JIT par taille, avertissements `watch`, ASan

Acceptée par le responsable le 2026-12-25. Elle ne ratifie aucun ADR ni ne
change l'état d'un gate.

| ID | Décision | Suite |
|---|---|---|
| DEC-1225-10 | (a) Le carburant temps réel du JIT est facturé au coût statique des instructions IR, à l'entrée de fonction et à chaque arête retour ; budget `RT_FUEL` recalibré. (b) `watch --backend jit` sur une entrée DSP affiche en avertissements ce que `check --dsp-block` refuserait, sans refuser la version. (c) AddressSanitizer sur les tests JIT/IR, dans un job CI non bloquant pour chaque PR. (d) Chaque bloc `unsafe` de `ravum-lang-jit` porte un commentaire `// SAFETY:`, et `clippy::undocumented_unsafe_blocks` y est refusé | Code, CI et spec (HR-1.9, note) |
