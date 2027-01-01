# T14/T15 — Parsing numérique strict

Le responsable a choisi de conserver le contrat STD-7.2–7.5 et de corriger la
voie de publication avant d'étendre l'IR/JIT. Base : `dev` @ `b226b1a`.
Les gates T14/T15 restent `PARTIAL` ; aucun ADR n'est ratifié ici.

## Impact observable

Les fonctions et les méthodes de parsing n'enlèvent plus les blancs en bordure.
Les entrées `1.`, `.5` et les nombres dont la conversion flottante déborde vers
l'infini rendent `Err`. Les littéraux textuels `inf`, `infinity` et `nan`
restent acceptés indépendamment de la casse ; le sous-dépassement et le zéro
signé conservent la conversion de la voie de publication. Les applications
qui veulent tolérer les blancs doivent appeler `trim()` explicitement.

Le code généré embarque le même source de parsing que le moteur de
développement, sans nouvelle dépendance. Les sondes structurelles du codegen
gardent leurs programmes et vérifient désormais les appels aux helpers stricts,
plutôt que les anciennes formes Rust émises directement avec `.trim()`.

## Vérification locale (Linux, rustc 1.95.0)

- Sonde `ravum-lang run` : les blancs, `1.`, `.5` et les deux signes de
  débordement flottant donnent `Err` ; les bornes `i64`, les valeurs spéciales
  et le sous-dépassement gardent le résultat attendu.
- Test de grammaire `ravum-lang-sema` : succès, y compris blancs Unicode,
  formes d'exposant invalides et conservation du bit de signe du zéro.
- Trois suites ciblées de `ravum-lang-codegen` : 140 tests sans échec.
- Oracle CLI : les trois moteurs produisent exactement les mêmes octets, y
  compris pour le message de débordement flottant.
- Recensement IR : **122 → 124/161** programmes abaissés ; `ir_corpus_oracle`
  exécuté sans divergence.
- Conformance avec `--verify-build` : **851 cas**, 849 réussis, 0 échec,
  2 ignorés (Windows), 326/326 du périmètre de build couverts.
- Suites IR/JIT : 109 réussis, 0 échec, 5 ignorés. Suite CLI et Clippy
  workspace `--all-targets -- -D warnings` : exit 0.
- IR 1.12 : `StrParse` fournit le statut, le scalaire et le handle du message
  d'erreur. Les deux moteurs refusent l'IR mal typée et le parsing en temps réel.
