# T14/T15 — ressources temporaires dans match (#324)

État TESTED local, Linux x86_64, Rust 1.95.0, base f18191c + diff #324.
DEC-1220-1, ADR-010. Modèle : exécution séquentielle, table hôte typée,
programme accepté par le vérificateur de propriété. Les ports de test
utilisent la boucle locale IPv4 et des ports éphémères.

Pour un appel temporaire, seul le bras sélectionné enregistre le propriétaire.
Si aucun motif ne capture la ressource, le temporaire en reste propriétaire.
Un déplacement désarme la libération précédente. Les sorties de boucle
libèrent seulement les propriétaires introduits depuis l'entrée dans la
boucle ; un retour libère tous les propriétaires actifs en ordre inverse.

- `cargo test -p ravum-lang-cli --test ir_handles_rustc` : 4 tests réussis.
  Publication Rust, interpréteur et JIT : fermeture observable après retour,
  continue et break, déplacement vers une variable locale, drop explicite.
  Refus des résultats nommés dans match, des emprunts temporaires non gérés
  et des nouvelles ressources créées directement par un let interne.
- `cargo test -p ravum-lang-jit --test ir_refusal_census -- --ignored --nocapture` :
  146/163. Le prochain refus de http-loopback-server concerne read_request.

T14/T15 restent PARTIAL. Aucun support général des Future ni du parallélisme
ne découle de ce test. Aucun changement de format IR.
