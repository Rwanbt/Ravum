# T14/T15 — Bornes des tableaux fixes

Base : `dev` @ `917a164`. T14/T15 restent `PARTIAL`.

V2-G8 est déjà implémentée dans cette base : le lowering émet
`Term::TrapBounds` sur la branche hors bornes, l'interpréteur et le JIT
le consomment et le validateur contrôle ses deux opérandes. Le présent lot
ne change ni le format IR ni le comportement des backends.

Sur Linux, avec rustc 1.95.0, le nouvel oracle CLI vérifie l'émission du
terminateur et compare les octets de stdout des trois moteurs : dernier
indice valide, indice égal à la longueur et indice maximal sur 64 bits.
Sur les deux échecs, il compare également le message de panique complet
et vérifie que l'exécution s'arrête après la première ligne. Le test
existant de refus d'un terminateur mal typé est conservé.

Commande ciblée : `cargo test -p ravum-lang-cli --test jit_array_bounds_rustc` :
1 test réussi, 0 échec. Recensement inchangé : 124/161. Suites IR/JIT/CLI
et `ir_corpus_oracle` réussis ; Clippy `-D warnings` sans échec.
Conformance : 849 réussis, 0 échec, 2 ignorés (Windows), build 326/326.
