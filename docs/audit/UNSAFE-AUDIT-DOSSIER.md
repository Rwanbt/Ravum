# Dossier pour l'audit externe des sites `unsafe` (D4/R13)

| Champ | Valeur |
|---|---|
| Objet | Préparer un audit **externe et indépendant** des sites `unsafe` du langage Ravum Core 1.0 (crates `ravum-lang-*`) |
| Statut | **Dossier préparé par l'agent, audit NON réalisé.** Une revue de l'agent n'est pas un audit. À commander par le responsable (décision D4/R13). |
| Source | branche `claude/trusting-cerf-4hhv5a`, à partir de `0345cd7` (2026-11-20) |
| Toolchain | rustc 1.95.0, Cranelift 0.116, Linux x86_64 (mesures) ; Ubuntu 26.04 + PipeWire pour l'essai `cpal` |
| Inventaire faisant foi | [`docs/ffi/UNSAFE-INVENTORY.md`](../ffi/UNSAFE-INVENTORY.md) (contrôlé par `tools/unsafe_audit.py` en CI) |

## 1. Périmètre demandé à l'auditeur

| Priorité | Site | Emplacement | Nature |
|---|---|---|---|
| **P1** | #7, #7b, #7c | `crates/ravum-lang-jit/src/lib.rs` `mod exec::{call, call1, call2}` (~l. 1160–1190) | `transmute` d'une adresse de code Cranelift en `extern "C" fn` puis appel |
| **P1** | #8 | `crates/ravum-lang-jit/src/hot.rs` `mod raw::{take, reclaim}` (~l. 990–1007) | `Box::from_raw` sur des pointeurs passés par `AtomicPtr` entre thread éditeur et thread temps réel |
| **P1** | #9 | idem `raw::free_module` (~l. 1010) | `JITModule::free_memory` : libération de code machine pendant que le thread temps réel tourne |
| P2 | #7d | `lib.rs` `exec::{rv_print, rv_heap, OutputSink::text}` (~l. 1210–1310) | fonctions hôtes appelées par le code compilé : `&mut *ctx`, `&mut *(ctx.out as *mut OutputSink)`, `*texts.add(i)` |
| **P1** | #7g (2026-12-22) | `lib.rs` `exec::{switch, fault, relay_of, start, rv_spawn, rv_join, fibers, task_round, rv_task, rv_task_spawn, run_fiber, deadlines, task_yield, suspend, rv_timeout}`, boucle d'attente de `rv_host_call` | plusieurs threads OS accèdent tour à tour au même `OutputSink` ; `call1` sur un adaptateur de fil |
| P2 | #7e, #7f | `lib.rs` `exec::{rv_i128_mul, rv_host_call}` | emprunts de `ctx`, arguments lus et mot haut écrit dans le slot de l'appelant |
| P3 | #1–#6 | `crates/ravum-lang-cli/src/commands/watch.rs` `mod signal` | `SetConsoleCtrlHandler` / `signal(2)` (gestion de Ctrl-C) |
| hors code | code **généré** par Cranelift | — | repose sur la validation de l'IR, le vérificateur Cranelift et l'oracle différentiel (voir §4) |
| hors code | code Rust **généré** pour un `extern "C"` / bloc DSP | `ravum-lang-codegen` | un seul `#[allow(unsafe_code)]` par programme (`SAFETY.md` §2, §8) |
| **P1** | ABI DSP 3 | `ravum-patch-host/src/opaque_block.rs` et `opaque_block/live.rs`, module `rv_dsp_abi` généré, `ravum-dsp-harness/src/evidence.rs` | contrats des pointeurs et des digests, layout C imbriqué, transfert des tampons entre threads sans libération audio, publication conditionnée par l’initialisation, interception des traps de migration dans la bibliothèque d’origine |

Tous les autres crates du langage portent `#![forbid(unsafe_code)]`
(`syntax`, `sema`, `codegen`, `lsp`, `ir`, `incr`, `audio`) ou
`#![deny(unsafe_code)]` avec les seules exceptions listées (`cli`, `jit`).
Ajout du 2026-11-20 (V2-L5b) : l'hôte de blocs ABI 3
(`crates/ravum-patch-host/src/block3.rs` : chargement de symboles,
allocation et libération du tampon d'état, appels `init`/`process`) et le
module généré correspondant ; justifications : `docs/ffi/SAFETY.md` §9.
Priorité proposée : P1 (mémoire possédée par l'hôte, écrite par du code natif).

Dépendances tierces avec du code `unsafe` interne, hors périmètre de cet
audit : `cpal` et `audio_thread_priority` (features `cpal`/`rt-priority`,
désactivées par défaut) ; `ravum-lang-audio` lui-même reste
`forbid(unsafe_code)`.
Les tests (`tests/*.rs`) contiennent quelques `unsafe` de banc d'essai
(allocateurs compteurs, `clock_gettime`) : hors périmètre produit.

## 2. Invariants à vérifier (hypothèses de sûreté)

**#7/#7b/#7c — appel de code JIT.**
1. `code` provient de `JITModule::get_finalized_function` d'un module
   finalisé et vivant pendant l'appel (`&Compiled`, ou `Version` tenue par
   le `RtRunner`, cf. #9).
2. La signature transmutée est exactement celle déclarée à Cranelift :
   `(*mut Ctx) -> R`, `(A, *mut Ctx) -> R`, `(A, B, *mut Ctx) -> R` ; `R`/`A`/`B`
   choisis d'après l'IR (`EntryKind::of`, `cl_ty`). `update` refuse une
   version dont la signature d'entrée diffère (`Refusal::EntrySignature`).
3. `Ctx` est `#[repr(C)]` ; le code compilé n'accède qu'aux décalages
   0, 4, 8, 16, 24, 32, 40, 48 ; `arm()` positionne `stack_floor` avant chaque
   appel (garde de pile).
4. Le tampon d'état DSP (`call2`) : `Box<[u64]>` aligné sur 8, taille ≥
   `StateInfo::size`, emprunté exclusivement pendant l'appel ; accès à
   décalages de champs fixes ou par index vérifié.

**#8 — transfert de `Box<Version>`.**
5. Tout pointeur non nul d'un emplacement (`pending`, `retired`) vient de
   `Box::into_raw` et en sort par `swap` (un seul côté le reprend).
6. Le runner ne place une version dans `retired` que si l'emplacement est
   vide (garde de `poll_event`) : au plus une version en transit.

**#9 — libération de code machine.**
7. `collect` (éditeur) ne libère un module que si aucune version de
   génération ≥ `oldest_held` ne le référence.
8. Le runner publie en **un seul mot**, `oldest_held`, la plus ancienne
   génération qu'il détient, après avoir lâché les plus anciennes ; ce mot ne
   décroît jamais, donc une lecture tardive conserve trop de code. **Point à
   vérifier en priorité** (ordonnancement `SeqCst`, adoption / retour arrière
   / retrait par `withdraw` / migration HR-1.7). Historique : l'ancienne
   lecture séparée de deux générations libérait du code en cours d'exécution
   (corrigé dans #329). Une version d'un autre schéma d'état, sans tampons
   propres, n'est jamais adoptée.
9. Le runner n'exécute du code que dans `process_*`, sur son thread, via
   `current`/`previous` ; une version retirée n'est plus exécutée.

**#7d — fonctions hôtes.** 10. `ctx.out` vaut 0 ou l'adresse d'un
`OutputSink` vivant sur la pile de l'appelant pendant tout l'appel ; un
module contenant `Print`/tas est refusé pour une entrée temps réel (INV-05).

**#7g — fils.** 11. Aucun fil du relais ne survit à l'appel : `std::thread::scope`
les joint avant le retour, et le sink vit hors de cette portée. 12. Un fil
ne touche le sink qu'entre la prise et la remise du tour du `Relay`, et ne
garde aucune référence pendant une commutation. 13. Après un refus du relais
(`CODE_RELAY`), il ne le touche plus. 14. Aucune adresse de pile ne passe
d'un fil à l'autre (`Module::validate`). 15. Jamais sur une entrée temps réel
ni UI ; sous hot swap, les fils sont joints avant le point d'adoption (IRS-6). 16. Hôte v6 : vérifier que les emprunts du
sink et de la tranche d'arguments finissent avant `rv_task` dans
`rv_host_call`, y compris en cas d'abandon. Les auxiliaires TCP et HTTP
peuvent survivre à l'appel mais ne reçoivent aucun pointeur JIT.

## 3. Preuves existantes (toutes `TESTED`, aucune `PROVED`)

| Preuve | Commande | Ce qu'elle montre |
|---|---|---|
| inventaire = code | `python3 tools/unsafe_audit.py` | forme de l'inventaire (attributs, `allow` locaux) |
| oracle différentiel | `cargo test -p ravum-lang-jit --test differential` | code JIT = interpréteur de référence = machine indépendante sur un corpus |
| hot swap sous thread temps réel | `cargo test -p ravum-lang-jit --test hot_swap` | 20 éditions, 0 allocation/libération sur le thread RT ; `concurrent_publish_and_collect_never_runs_freed_code` : 300 publications sans attente + `collect` à chaque fois, runner en boucle serrée, 1 version sur 7 qui trappe : 0 valeur invalide, aucun crash |
| budget temps réel, garde de pile | `cargo test -p ravum-lang-jit --test rt_budget` | appel borné (`RT_FUEL`), garde de pile sur threads de 512 KiB / 2 MiB |
| état DSP, migrate | `--test dsp_hot`, `--test migrate` | écritures partielles annulées sur trap, migration bit à bit |
| retrait et retour arrière concurrents | `--test migrate` (`concurrent_withdrawals_never_leak_into_the_runner`) | aucun candidat retiré n'est adopté, aucun état du mauvais schéma, 0 allocation et 0 libération côté audio |
| fils | `cargo test -p ravum-lang-cli --test ir_threads_rustc` | publication, interpréteur et JIT identiques ; panique, interblocage, limite de fils |
| replay | `--test replay` | session rejouée bit à bit |
| essai réel `cpal` | `docs/reports/V1-AUDIO-HOST.md` | lecture sur périphérique, 0 allocation Rust dans `process` |

## 4. Limites connues des preuves

- Un test ne prouve pas l'absence de course ; aucun modèle formel des
  entrelacements (#9). Outils non utilisés : **Miri** (n'exécute pas de code
  JIT), **loom** (pas de modèle de la boîte aux lettres), **TSan/ASan**
  (toolchain nightly requise).
- Le code généré par Cranelift est fait confiance via son vérificateur
  (actif en debug) ; pas de vérification indépendante en release.
- Sites #1–#6 testés seulement par `watch_continuity.rs` (Unix).

## 5. Questions ouvertes pour l'auditeur

1. L'argument de #9 tient-il pour **tous** les entrelacements, y compris
   `collect` pendant `collect_migration` et une publication refusée ?
   Faut-il une époque/hazard pointer plutôt que la paire de générations ?
2. `SeqCst` partout : suffisant et nécessaire ? Une relaxation est-elle sûre ?
3. Le garde de pile (`get_stack_pointer` comparé à `stack_floor`) couvre-t-il
   les trames des appels hôtes (`rv_heap`) et les `stack_slot` Cranelift ?
4. Les `transmute` de pointeurs de fonction respectent-ils l'ABI
   `extern "C"` de Cranelift (`CallConv::triple_default`) sur toutes les
   cibles visées (x86_64, aarch64, Windows) ?
5. #7g : l'alternance par mutex suffit-elle à ordonner les accès au sink,
   y compris sur les chemins d'arrêt (panique, interblocage, échec de
   création d'un fil) ? Un handle forgé ou consommé est-il toujours refusé ?
6. Recommandations pour outiller : modèle `loom` de la boîte aux lettres,
   exécution sous TSan en CI nightly.

## 6. Livrable attendu de l'audit

Pour chaque site : verdict (sûr / sûr sous hypothèses / non sûr), hypothèses
retenues, défauts trouvés avec scénario, recommandations. Le registre
`CORE-1.0-GATE-MATRIX.md` ne mentionnera un audit qu'après réception de ce
livrable signé.
