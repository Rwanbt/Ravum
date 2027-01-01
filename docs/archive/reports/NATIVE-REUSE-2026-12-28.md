# Réutilisation native entre commandes — 2026-12-28

**Exploratoire, hors G2.** Les 18 commandes tracées (une séquence par projet)
invoquent chacune `rustc --version`, `rustc --edition …` et `rust-lld` une fois
(hors relais rustup et recherches PATH infructueuses). Même sans édition,
`run` reconstruit le programme et `test` reconstruit le runner.

Médianes murales de la seconde commande, ms, 5 séquences sans strace.
**REJECTED_LOAD : 0/15 séquences sous le plafond de 1 cœur extérieur**
(1,46–2,02). Chiffres descriptifs uniquement. Dernière colonne : sous-durée
`rustc` du deuxième build, lien inclus, pas un gain mesuré.

| Projet | build→build | build→run | build→test | test→test | rustc du rebuild |
|---|---:|---:|---:|---:|---:|
| hello | 400,6 | 422,7 | 421,1 | 405,1 | 361,1 |
| fib | 400,2 | 417,4 | 413,6 | 416,7 | 370,6 |
| Ledger | 783,5 | 812,9 | 860,3 | 826,3 | 720,8 |

Séquence dans une copie neuve : build, build, run, build, test, test.
Sur les 18 séquences, à chemin constant, identité du manifeste, SHA-256 du
Rust généré et du binaire identiques pour les trois transitions sauf
build→test (tous trois différents 18/18). `main.rs`/`bin` et `tests.rs`/`tests`
ont des points d'entrée distincts. Hello et fib exécutent zéro test, Ledger
21 réussis à chaque passage. Sorties des programmes vérifiées, Ledger sort
avec le code 1 attendu sur `sample.journal`.

## Décision

Pour valider seulement l'exécution, lancer directement `run` au lieu de
`build && run` évite une compilation (premier build médian : 401, 406,
776 ms respectivement). Ne pas supprimer un build exigé par un contrat.
Pour un second build identique, la part potentiellement évitable du backend
est de 361 à 721 ms avant coût de vérification. Pour build→test, zéro lien
éliminable par simple réemploi du binaire. Toujours rejouer les tests.

Pas de raccourci sur `.ravum` : `pipeline.rs::build_identity` décrit la
source, les dépendances, le mode, la cible et des versions déclarées, pas
les octets de rustc, du linker, du sysroot ni tout leur environnement.
Même un hash de sortie stocké à côté serait remplaçable avec le binaire.
`toolchain.rs` traite le projet comme non fiable ; `tests/damaged_cache.rs`
exige la reconstruction après dommage. Le verrou de rétention ne garantit
pas que le chemin contrôlé sera celui exécuté (`commands/run.rs`).
`RAVUM_INCREMENTAL=1` est optionnel, hors release/tests, et ne saute pas
l'invocation. ADR-013 (proposé) concerne les preuves, pas une autorisation
de réutiliser un exécutable.

Pour partager entre processus il faudrait une provenance hors projet,
un contexte de compilation fermé et vérifiable, et une copie privée
immuable jusqu'à l'exécution, avec reconstruction au moindre doute.
Préférer d'abord la commande unique ; aucune accélération de cache revendiquée.

## Reproduction

Linux 7.0.0-44-generic, Ryzen 7 2700, rustc 1.95.0 (59807616e), cible hôte
debug. Sources `5074314637d703e33e4b434c67719fc4161804ad`, Ledger
`2506c892cfbba8b04038eb5b4b9ef7bf010e0f63`. CLI release de la campagne
cold-combined à `af720d9d` (diff limité aux mesures et à la documentation),
SHA-256 `93fe5f766c3ecfef01503fa96826b2e88fc8bc18c6353f54d7b939d56561a96c`.
Verrou par défaut devloop sous TMPDIR ; chemin personnalisé de la campagne
précédente non documenté. Résultats bruts locaux dans `target/reuse.jsonl`.

```sh
export TMPDIR=/var/tmp
unset RAVUM_INCREMENTAL RAVUM_RUSTC
mkdir -p target
python3 -B benchmarks/devloop/reuse_probe.py "$CLI" /var/tmp/ravum-devloop.lock >target/reuse.jsonl
```
