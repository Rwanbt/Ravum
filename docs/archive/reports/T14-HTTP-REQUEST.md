# T14/T15 — serveur HTTP bloquant (#326)

TESTED local, Linux x86_64, rustc 1.95.0, base 8667916 + diff #326.
DEC-1220-1, ADR-010, STD-19.1 à 19.5 et 19.7. Modèle : programme vérifié,
hôte séquentiel, boucle locale IPv4 disponible, profil hors temps réel.

IR 1.24 ajoute HttpRequest ; la table ravum-std-host-4 conserve les indices
v3. La compatibilité de ce préfixe ne rend pas les anciens formats IR
acceptables par un consommateur qui exige la version courante. Le préambule
Rust et l’hôte compilent le même parseur et le même format de réponse.
Chaque remplissage du tampon vérifie les attentes impossibles ; seuls les
octets consommés sont comptés. Un interblocage local reste une faute hôte,
une erreur de protocole devient Err.

Validation initiale :
- cargo test -p ravum-lang-ir -p ravum-lang-jit -p ravum-lang-cli -p ravum-lang-codegen --no-fail-fast : 678 succès, 10 ignorés.
- cargo run -p ravum-conformance -- run --verify-build --toolchain target/debug/ravum-lang :
  854 cas, 852 PASS, 0 FAIL, 2 SKIP, 0 NOT_RUN. Build : 136 vérifiés
  explicitement et 192 implicitement, 328 couverts.
- ir_handles_rustc : méthode, chemin, en-tête présent ou absent, corps UTF-8,
  requête invalide, rejet du saut de ligne dans le type de contenu, statut 201.
  Interpréteur et JIT : corps local incomplet sans producteur.
- ir_refusal_census : 146/163. http-loopback-server atteint désormais
  std::thread::spawn. Le client HTTP et les Future restent hors périmètre.

T14 et T15 restent PARTIAL. Aucun audit externe ni qualification de production.

Après contrôle supplémentaire du type réel de chaque objet et séparation
des connexions de test : fmt et Clippy OK ; ravum-lang-ir --lib (4/4),
ir_handles_rustc (5/5), handle_ops (5/5). Cas négatifs : type falsifié,
handle libéré, ligne trop longue, 101 en-têtes, corps annoncé supérieur
à 16 Mio et Transfer-Encoding non pris en charge.

## Client bloquant (STD-19.6, STD-19.7)

`http::get` et `http::post` utilisent le même `rv_http_send` que la publication.
Seule la connexion est injectée. Le client reçoit un `HttpResponse`
(handle 0xA7) avec `status` et `response_body`. Une connexion vers un listener
du même programme est refusée comme interblocage : aucun serveur ne
s'exécute pendant l'attente de la réponse. Les variantes asynchrones
restent refusées (`Future`).

Tests : `ir_handles_rustc` 6/6. Ils couvrent la connexion refusée, le refus
de HTTPS et le refus d'un appel vers soi-même. Interpréteur et JIT
concordent. Recensement : 146 → 147/163 (`http-client-errors-are-err`).
Suites IR/JIT/CLI/codegen : 679 succès, 10 ignorés ; conformance 852 PASS / 0 FAIL / 2 SKIP, build 328/328.
Les serveurs externes ne sont pas couverts par les tests. Un serveur
externe silencieux bloque le client, comme dans la publication.
