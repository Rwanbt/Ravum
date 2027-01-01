# T14/T15 — Motifs de chaîne dans `match`

Base de travail : `dev` @ `917a164`. T14/T15 restent `PARTIAL`.

L'abaissement compare le contenu du texte au littéral via les opérations IR
existantes `HeapText` et `StrEq`, sans changer le format IR. Le chemin
utilise le tas du moteur de développement et ne doit pas être utilisé par une
entrée temps réel. Aucune normalisation Unicode n'est effectuée.

L'ancien programme de refus est conservé et vérifie désormais le résultat
`1`. L'oracle CLI compare les octets des trois moteurs pour le motif vide,
les caractères multioctets, le texte emprunté à une chaîne possédée et deux
non-correspondances (forme Unicode décomposée et suffixe supplémentaire).
Un `match` texte sans branche de repli reste refusé.

Vérifications ciblées réussies sur Linux, rustc 1.95.0 :
`cargo test -p ravum-lang-cli --test jit_string_patterns_rustc` (3 tests,
dont refus du moteur temps réel sous INV-05) et
`cargo test -p ravum-lang-ir --test oracle string_literal_patterns_compare_text_contents`.
Suites IR/JIT/CLI (dont `ir_corpus_oracle`) et Clippy `-D warnings` réussis.
Recensement : 124/161. Conformance : 849 réussis, 0 échec, 2 ignorés
(Windows) ; 326/326 du périmètre build couverts.
