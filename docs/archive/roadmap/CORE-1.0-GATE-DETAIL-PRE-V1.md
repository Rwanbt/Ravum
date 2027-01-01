# Ravum Core 1.0 — détail par gate, texte antérieur aux décisions V1/V2 (archive)

> **Archive, périmée.** Texte retiré de la matrice le 2026-12-24 car il
> contredisait son tableau §2 (états, voie C, A2/A3 annulés par V1-Q1, threads,
> réseau, async, hot reload). Seul le
> [registre courant](../../roadmap/CORE-1.0-GATE-MATRIX.md) fait foi.

## Détail par gate

### T0 — Fondations et sécurité du socle — `PASS`

Inchangé. Suites `overlay`, `git_publication`, `git_publication_crash`,
`journal_durability`, `cycle_integration`, `merge_strategies`,
`transient_verification` vertes, plus le scénario
`publication → snapshot → même fichier → publication`.

### T1 — Architecture du compilateur et bootstrap — `PARTIAL`

Voie B réellement utilisée par `build`/`run`/`test` ; voie A opérationnelle ;
parité A/B antérieure `MATCH` sur 4 programmes. **La voie C (backend natif
direct) est hors périmètre 1.0** (décision A3) : le gate est évalué sur « voies A
et B comparées, B retenue pour 1.0 ». Le verdict reste `PARTIAL` : ce changement
de formulation ne prouve rien de nouveau. Décision humaine D2.

### T2 — Spécification formelle — `PARTIAL` (dénominateur MUST ouvert)

Le tableau de la §2 fait foi : `PARTIAL`, parce que le critère `188/188`
FeatureIds ne mesure pas les **811 énoncés MUST** (467 atteignables, 344 non
mappés) — c'est la décision humaine **D10**, pas un défaut de tests. Passe de
traçabilité complète dans
[`docs/qualification/T2-FINDINGS.md`](../../qualification/T2-FINDINGS.md).

- **188/188** règles tracées vers un cas ou une exemption déclarée et
  structurellement vérifiée ; **1 règle non testable** (`F-META-006`), exemptée
  dans [`tools/coverage_exemptions.json`](../../../tools/coverage_exemptions.json)
  avec raison, référence normative, approbateur, date et condition de réexamen.
- **Aucun cas n'échoue** : les codes émis hors registre ont été alignés sur
  `diagnostics.md` §3 ; les codes légitimes ont été enregistrés, pas remplacés.
- **Aucun cas assoupli** : `expect_codes` vient de la spec, jamais de la sortie
  du compilateur.

### T3 — Frontend — `PASS`

Lexer/parser/AST réels, récupération, garde-fous, formateur idempotent, corpus
négatif, interfaces LSP effectives. Fuzz complet rejoué (249 054 entrées lexer /
parser, 100 000 itérations sema, 0 échec). Miri rejoué en CI Linux. Aucun code
hors registre ne subsiste.

### T4 — Sécurité mémoire, ownership, effets — `BLOCKED`

Le contrat exige un **auditeur humain indépendant**. Un audit mené par un autre
agent reste un audit interne. Dossier prêt pour l'auditeur :
[`docs/archive/audit/AUDIT-BRIEF.md`](../audit/AUDIT-BRIEF.md).

### T5 — Codegen, ABI, exécution native — `PASS`

Binaires natifs réels Windows (smoke 43 PASS) et Linux (CI). Portée : Windows
x86-64 + Linux x86-64 sur le corpus et les exemples. Non revendiqué : ABI stable,
macOS, ARM, sanitizers.

### T6 — Runtime, stdlib, FFI — `PARTIAL`

`core/io/fs/string/vec/math`, FFI minimale scalaire (`extern "C"`, `unsafe`,
primitifs, effets `ffi`/`unsafe`, refus hors `unsafe`) ; frontière C-FFI-1 à
C-FFI-10 approuvée (D7, S4). Threads, réseau, async, temps réel dur explicitement
`UNSUPPORTED`.

### T7 — Environnement de développement — `PASS`

Extension réelle `tools/vscode-ravum`, LSP en stdio, 10 tests d'intégration dans
un VS Code réel, harnais stabilisé (budgets 300 s/180 s, barrière de
disponibilité LSP), 10/10 au repos et sous charge, job CI `vscode-e2e` vert.
Risque résiduel : flakiness E2E ordinaire, pas de couverture Windows/macOS du job.

### T8 — Compilation continue et hot reload — `PARTIAL`

`watch` recompile et redémarre ; pas de préservation d'état ; contrat
d'invalidation mesuré (36 éditions incrémentales). Le bloc DSP est reporté à la
1.1 (A2). T8 reste `PARTIAL`.

### T9 — Applications réelles `.rv` — `PARTIAL`

10 verticales exécutées, plus le service HTTP + SQLite `packages/http-notes`
(2026-11-19, D-19-8 ; `crates/ravum-lang-cli/tests/http_notes.rs`, Linux,
macOS et Windows). Bloc DSP `.rv` dans l'hôte réel : `tests/dsp_block.rs` ;
le vertical `examples/dsp-gain-iir` n'y est pas encore branché.

### T10 — Qualification intensive et audits — `PARTIAL`

Voir la [qualification du 23 décembre](../reports/T10-2026-12-23.md) pour les commandes, les SHA et les exclusions. La qualification du candidat final et l’audit externe restent ouverts.

### T11 — Performance, distribution, supply chain — `PARTIAL`

SBOM SPDX-2.3 reproductible, checksums, manifeste de provenance, licence
réconciliée, build bit-à-bit mesuré, reproductibilité sur deux runners
`ubuntu-latest` (même image, même toolchain), contrat d'installateur Linux,
mécanisme de signature OpenSSH qualifié. **Aucune clé de projet ni ancre de
confiance** : la custody reste D9. T11 reste `PARTIAL`.

### T12 — Dogfood, audit final, RC — `BLOCKED`

Dossier de RC interne complet. Absents : dogfooding par des agents n'ayant pas
développé le compilateur, et Go/No-Go humain. Verdict plafonné à
`CORE_RC_CANDIDATE`, jamais `RELEASED`.
