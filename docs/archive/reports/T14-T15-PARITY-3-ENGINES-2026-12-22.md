# T14/T15 — parité des trois moteurs sur le corpus `run-pass`

État `TESTED` local, Linux x86-64, rustc 1.95.0, sources
`a7959367783a62a8d52da94181cf00adbaea00ab` + le comparateur.

Commande :
`cargo test -p ravum-lang-cli --test three_engine_parity parity -- --exact --ignored --nocapture`

Publication Rust, interpréteur IR et JIT, chacun dans son processus et son
dossier, avec les arguments et l'entrée du cas. Comparés : sortie standard, code
de fin, fichiers créés ou modifiés.

**166/166 identiques** (dont 6 multi-fichiers ou avec dépendance). Les 160
mono-fichiers l'étaient déjà sur deux passages. Quatre programmes `extern`, sur
170 `run-pass`, sont refusés par l'IR et hors mesure (D1a).

## Limites

- Seul le mode `run-pass`.
- La sortie d'erreur n'est pas comparée ; `run-fail` n'est pas couvert.
- Une seule graine (0). `--profile det` pour les programmes à fils sans
  réseau ; les autres tournent en profil normal.
- Un accord sur ce corpus n'est pas une preuve d'équivalence.
