# Compilation native froide — effet cumulé de #408 et #409, 28 décembre 2026

**REJECTED_LOAD — résultats descriptifs uniquement.** `af720d9d` termine
avant `0fc83425` dans les 48 paires. Les six séries dépassent la limite
Devloop de 1 cœur extérieur. **Aucune paire admissible** pour une conclusion
à charge contrôlée. Les chiffres ci-dessous décrivent toutes les observations,
sans additionner les gains de campagnes distinctes ni sélectionner les meilleurs essais.

| Programme | Base → dev, médianes murales (ms) | Réduction | Gain médian par paire (ms) | CPU cumulé médian (ms) | rustc médian (ms) | Cœurs extérieurs, essais 1 / 2 |
|---|---:|---:|---:|---:|---:|---:|
| Hello | 585,71 → 393,76 | 32,77 % | 199,43 | 713 → 498 | 546 → 362 | 1,90 / 1,64 |
| Fibonacci | 556,59 → 387,04 | 30,46 % | 173,41 | 686 → 500 | 524 → 355 | 1,66 / 1,47 |
| Ledger | 933,15 → 786,67 | 15,70 % | 150,66 | 1 583 → 1 378 | 872 → 725 | 1,70 / 1,55 |

Réduction = 1 − médiane(dev) / médiane(base). Le gain apparié est la médiane
des différences base − dev. La diminution se concentre dans `rustc`, lien
inclus. Pour ces programmes sans UI ni appels réseau, le générateur émet
69 951 octets de moins dans chaque cas. Le temps CPU agrégé des processus
peut dépasser le temps mural. Ces mesures ne couvrent ni les programmes
utilisant ces runtimes, ni la boucle complète de correction, ni un cache
de pages froid.

## Protocole et vérifications

- Linux 7.0.0-44-generic, Ryzen 7 2700, 16 CPU logiques, rustc 1.95.0,
  Cargo 1.95.0, Python 3.14.4. Deux CLI release ; `build --timings` sans
  `--release` produit des exécutables debug (opt-level 0, debuginfo 2,
  overflow-checks on, sans incrémental). Même toolchain et même Cargo.lock.
- Sources identiques : `examples/hello` et `examples/fib` de dev, inchangés
  depuis la base ; `apps/ledger` de `2506c892`, sans adaptation.
  Seules les deux PR séparent les révisions comparées.
- Par programme : 8 paires AB, BA en alternance, répétées une fois en cas de
  surcharge. Chaque série tient le verrou exclusif, avec une recherche de
  calme de 60 s maximum (fenêtres de 5 s). Cœurs extérieurs estimés par
  (CPU occupé système − CPU du pilote et de ses enfants) / durée de série,
  via les compteurs Devloop. Le verrou coordonne les travaux participants,
  sans isoler la machine. `load1_before` est la charge moyenne sur une minute,
  pas le critère de rejet. Cette comparaison dédiée ne constitue pas un gate G1.
- Chronométrage externe du processus de build uniquement, depuis une copie
  neuve sans `.ravum`. Copie, verrou, attente et exécution de contrôle hors
  temps mural. `other_ms` = temps mural − total interne ; les phases sont
  arrondies indépendamment. Les 96 exécutables donnent le stdout attendu
  octet pour octet et un stderr vide : salutation, Fibonacci de 0 à 10
  (sortie 0), ou `sample.journal` → `sample.expected` (sortie 1 attendue).
- Après les deux rejets de Hello, reprise sur Fibonacci et Ledger avec les
  mêmes binaires et la même fonction de mesure. Le script final poursuit
  automatiquement après un double rejet. Les observations des deux lots
  sont concaténées dans l'ordre et les métadonnées communes vérifiées.

[Données anonymisées](../../../benchmarks/devloop/cold-2026-12-28/) :
`raw.jsonl` (clé programme, essai, paire, révision), `meta.json` et
`summary.csv` (descriptif par essai, `accepted=False` pour tous).
Pour recalculer la synthèse sans compiler :

```bash
(cd benchmarks/devloop && python3 -B -c "from cold_pairs import summarize, Path; summarize(Path('cold-2026-12-28'))")
```

## Reproduction (Linux, depuis la racine du dépôt)

Utiliser un clone de confiance contenant les trois objets Git de `meta.json`,
y compris la branche Ledger. Définir `LOCK` sur le verrou commun à tous les
travaux de la machine. Le répertoire de résultats doit être nouveau.

```bash
set -eu
: "${LOCK:?verrou partagé de la machine}"
export TMPDIR=/var/tmp
unset RAVUM_INCREMENTAL RAVUM_RUSTC
mkdir -p target
work=$(mktemp -d "$PWD/target/cold.XXXXXXXX")
build() {
  mkdir "$work/$1"
  git archive "$2" | tar -xC "$work/$1"
  (cd "$work/$1"
   export CARGO_TARGET_DIR="$PWD/target"
   flock -s "$LOCK" cargo build --locked --release -p ravum-lang-cli --bin ravum-lang)
}
build base 0fc834256cab7e2677a429d6056848cdbd10884d
build dev af720d9d5a165da535af39c5d5f7871dd8f37d1f
python3 -B benchmarks/devloop/cold_pairs.py \
  --base "$work/base/target/release/ravum-lang" \
  --dev "$work/dev/target/release/ravum-lang" \
  --lock "$LOCK" --out "$work/results"
cat "$work/results/summary.csv"
```

La campagne initiale a construit `dev` dans le checkout propre de `af720d9d`
et la base dans une archive Git, avec des cibles Cargo séparées. Les SHA-256
des exécutables identifient les binaires mesurés ; les chemins de construction
peuvent modifier ces empreintes. Le script attend les deux exécutables fournis
dans l'ordre indiqué et ne déduit pas leur révision à partir du binaire.
