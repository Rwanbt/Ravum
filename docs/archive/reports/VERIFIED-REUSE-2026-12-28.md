# Réutilisation native vérifiée — banc à blanc du 28 décembre 2026

**Décision : rester à blanc.** [RFC-NATIVE-REUSE](../../rfc/RFC-NATIVE-REUSE.md)
toujours PROPOSED ; aucun changement de CLI ou de spécification. Deux
obstacles indépendants : contexte non fermé et sortie non reproductible.
Le manifeste publié lit l’horloge dans
[build_manifest](../../../crates/ravum-lang-cli/src/pipeline.rs#L1266).
Même si seul `built_at_unix_ms` change, la comparaison stricte refuse.
Aucune copie, exécution ou persistance de l’objet candidat. Le banc ne
fournit aucun chemin pour sauter la compilation.

## Résultats descriptifs — REJECTED_LOAD

0/80 sessions sous le plafond de 1 cœur extérieur (minimum estimé 1,999).
Même en retranchant en plus tout le CPU natif GNU time, aucune ne passe.
**0/40 paires qualifiantes**. Chiffres sur toutes les observations, p50/p95
par rang supérieur, 20 sessions par ligne. Temps en ms ; charge en cœurs.

| Projet / mode | D1 | D2 | Total | Charge | RSS pilote Mio |
| --- | ---: | ---: | ---: | ---: | ---: |
| Hello témoin | 439,5/478,6 | 387,0/423,3 | 845,2/912,5 | 2,80/3,41 | 24,35/24,43 |
| Hello à blanc | 922,2/942,7 | 874,4/940,6 | 1808,7/1863,6 | 2,25/2,74 | 29,44/29,59 |
| Fib témoin | 434,3/470,6 | 399,3/448,5 | 852,2/879,2 | 3,02/3,99 | 24,32/24,43 |
| Fib à blanc | 924,2/970,2 | 892,9/912,6 | 1830,2/1872,8 | 2,27/3,14 | 29,40/29,51 |

- **Zéro réemploi incorrect :** 160 builds frais, 40 clés candidates,
  40 refus, 160 empreintes de manifeste distinctes. Par projet, mêmes
  diagnostics, code généré, verdict, binaire et autres champs du manifeste.
  Aucun réemploi tenté : la sûreté d’une copie reste non testée.
- **Gain D2 ≥ 80 % : non mesurable** sans copie. **Surcoût D1 ≤ 5 % :
  non démontré** ; le banc à blanc dépasse largement ce budget en descriptif.
  Les préparatifs D2 seuls prennent environ 485 ms en médiane avec empreinte
  des outils, contre moins de 1 ms côté témoin. Lectures logiques médianes
  par session : 1442 contre 11 Mio. CPU natif médian par demande : 0,47–0,49 s.
- **Supplément ≤ 128 Mio : non qualifié**. Écart maximal apparié des pics
  du pilote +5396 Kio ; pics natifs par demande archivés séparément. Ni
  somme simultanée de l’arbre ni mémoire tmpfs mesurées par ces pics.
- Avant de réexaminer la copie : décider si le manifeste doit être produit
  à neuf hors de l’objet, disposer d’une image immuable attestée amortissable,
  mesurer l’arbre entier et obtenir une machine calme. Ne pas promouvoir
  ce prototype en l’état.

## Protocole et limites

Base `4f20d1662abf2255ca5306a9cdaa94bdf1da078d`, banc
`verified_reuse.py` SHA-256 `2cb83e71b46c96c128417065cfb56c13582f7a13c4fdcdca927a8d191cbffa98`.
Ubuntu 26.04.1, Linux 7.0.0-44-generic x86-64, Ryzen 7 2700 (16 CPU logiques),
Python 3.14.4, bubblewrap 0.11.1, gcc 15.2, rustc 1.95.0 (59807616e).
CLI release SHA-256 `9483eac68e1721dcc30af426e5405c52d04c9173155978c3651ea8702f30c79b`,
cible hôte debug. Commandes à la racine, sur un checkout propre :

```sh
flock -s /var/tmp/ravum-devloop.lock cargo build --locked --release -p ravum-lang-cli -j 4
python3 tools/validate_repo_docs.py
cd benchmarks/devloop
python3 -B -m unittest test_verified_reuse
python3 -IB verified_reuse.py > /tmp/verified-new.jsonl
python3 -IB summarize_verified.py /tmp/verified-new.jsonl
python3 -IB summarize_verified.py verified-2026-12-28/raw.jsonl
```

- 20 tours Hello puis Fib, ordre témoin/essai inversé à chaque tour.
  Verrou machine exclusif par session de deux demandes, hors attente.
  Chaque session démarre un pilote isolé (`python -IB`) ; chaque demande
  reconstruit avec la CLI inchangée dans un nouveau bac à chemin constant.
  Le témoin fait aussi la capture des entrées et empreinte les sorties.
  L’essai ajoute le hachage des outils par demande et une entrée privée,
  sérialisée par verrou, invalidée avant reconstruction. La comparaison
  garde temporairement les octets frais à côté de l’unique entrée.
- D1 inclut le lancement Python ; D1 et D2 incluent capture, vérifications,
  lancement du bac, compilation, publication CLI, lecture, nettoyage et
  décision. Total mural externe jusqu’à sortie du pilote, sérialisation
  comprise. Résolution initiale du sysroot et analyse intersessions hors
  tranche. Aucun temps de copie de cache mesuré.
- Trois fichiers autorisés par exemple, SHA-256 combiné épinglé, aucun
  ajout ni lien symbolique. Écritures temporaires sous `/dev/shm`, réseau
  isolé, environnement réduit, sources et outils montés en lecture seule.
  La clé candidate couvre produit, profil, cible, commande, environnement,
  entrées et empreinte partielle des outils (CLI, rustc, bibliothèques Rust,
  linker, gcc et certains objets système). Le Rust généré est contrôlé après
  reconstruction, pas disponible comme entrée préalable. Les montages ne
  figent pas l’hôte, la fermeture transitive n’est pas attestée et le temps,
  l’aléa et /proc restent observables. Hypothèse : hôte et pilote de confiance.
- [Compteurs anonymisés](../../../benchmarks/devloop/verified-2026-12-28/raw.jsonl) :
  `outputs` = taille et SHA-256 de stdout, stderr, Rust, manifeste brut,
  binaire, verdict. Code zéro exigé. `fields` explique seulement le refus
  (JSON sans horodatage) ; la décision compare **tous** les octets.
  `match` désigne la clé candidate, jamais une autorisation.
  Charge extérieure = max(0, ticks occupés / Hz − CPU propre) / durée.
  CPU propre par getrusage pilote de campagne et enfants récoltés ;
  descendants du bac potentiellement sous-comptés, donc charge extérieure
  possiblement surestimée. Temps CPU natif GNU time séparé, non additionné.
  rchar/wchar sont des compteurs logiques /proc/self/io, pas le trafic
  physique ni une couverture garantie de tous les descendants.
- Tests synthétiques : égalité avec oracle obligatoire, divergence de chaque
  sortie, changement de clé, corruption, interruption et concurrence ;
  mutations réelles des trois fichiers, ajout, lien et cache préexistant.
  Ces tests ne qualifient ni un système hostile ni un cache exécutable.

## Suivi après #413 — oracle de publication

Le générateur privé du manifeste accepte désormais un instant injecté ;
la CLI utilise toujours l’horloge réelle. Un test compare tous les octets à
une référence fixe avec bibliothèque native synthétique. Ce contrôle unitaire
ne démontre ni la reproductibilité de deux builds réels ni la sûreté du
réemploi. Les mesures et refus ci-dessus restent ceux de la campagne initiale.
