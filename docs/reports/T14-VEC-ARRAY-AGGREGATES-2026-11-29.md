# T14/T15 — Tableaux d’agrégats dans `Vec`

T14/T15 restent `PARTIAL`. Le format IR ne change pas. L'abaissement calcule
l'indice de feuille dans le vecteur de mots de l'élément. Il vérifie chaque
indice contre la longueur du tableau avant de le multiplier par le nombre de
feuilles d'un agrégat. La recopie après emprunt mutable utilise l'indice
calculé avant l'appel, même si l'appel modifie la variable d'indice.

Les deux anciens programmes de refus (tableaux de structures et de tuples)
sont conservés : leurs résultats sont maintenant comparés entre interpréteur
et JIT. Le refus des feuilles 128 bits reste couvert. Les tests ajoutés
couvrent les indices dynamiques imbriqués, les copies, la recopie après appel
et les indices hors bornes, dont un qui déborderait si multiplié avant contrôle.

Sur Linux avec rustc 1.95.0 : 18 tests ciblés JIT réussis. L'oracle CLI
compare la sortie octet pour octet et le message de panique complet entre
`ravum-lang run`, l'interpréteur et le JIT. Il vérifie que les champs voisins
restent inchangés et teste l'indice égal à la longueur et `usize::MAX`.
Base testée : `dev` @ `917a164`. Le recensement reste à 124/161.
Suites IR/JIT/CLI (dont `ir_corpus_oracle`) et Clippy `-D warnings` réussis.
Conformance avec `--verify-build` et `RAVUM_LANG` pointant vers le binaire
construit dans le target partagé : 849 réussis, 0 échec, 2 ignorés (Windows),
326/326 du périmètre build couverts.
