# Inventaire `unsafe` du langage Ravum Core 1.0 (D7, outillé le 2026-11-14)

> **Statut : inventaire factuel, `PENDING_HUMAN_APPROVAL` pour D7.** Ce document
> ne ratifie rien : il enregistre **tous** les sites `unsafe` des crates du
> langage et la façon dont le compilateur les borne. La ratification D7 et
> l'audit externe (D4/R13) restent des décisions humaines.
> Contrat de frontière : [`SAFETY.md`](SAFETY.md). Mesure de l'écart :
> [`PRODUCTION-READINESS.md`](../roadmap/PRODUCTION-READINESS.md) R5/D7.

## 1. Pourquoi un inventaire, et ce qu'il change

`SAFETY.md` §4 (programme D7, étage 1) demande que `unsafe` n'existe que dans des
modules audités et listés, avec une comparaison en CI. Jusqu'au 2026-11-14 cette
règle était une **intention** : rien, dans le compilateur, n'empêchait d'ajouter
un `unsafe` dans `sema` ou `codegen`.

Deux verrous sont désormais en place, et ils sont de nature différente :

1. **Le compilateur Rust** (`#![forbid(unsafe_code)]` / `#![deny(unsafe_code)]`)
   rend l'ajout d'un `unsafe` non listé **impossible à compiler** dans les
   crates concernés. C'est la seule garantie mécanique, et elle porte sur le
   code présent dans ces crates.
2. **`tools/unsafe_audit.py`** vérifie la *forme* de l'inventaire que le lint ne
   peut pas vérifier : les cinq racines portent l'attribut attendu, aucun
   `#![allow(unsafe_code)]` global n'existe, et les seuls
   `#[allow(unsafe_code)]` locaux sont les deux variantes du module de signaux
   du CLI. Le script tourne dans `gate-contracts.yml` et a ses propres tests.

## 2. Les sites, exhaustivement

| # | Site | Code | Pourquoi `unsafe` | Argument de sûreté |
|---|---|---|---|---|
| 1 | `crates/ravum-lang-cli/src/commands/watch.rs`, `mod signal` (Windows) | `unsafe extern "system" { fn SetConsoleCtrlHandler(...) }` | API Win32 sans crate externe | signature reproduite à l'identique (`HandlerRoutine = unsafe extern "system" fn(u32) -> i32`) ; installation best-effort |
| 2 | idem | `unsafe extern "system" fn handler(_control_type: u32) -> i32` | callback exigé par Win32 | ne fait que `STOP.store(true, SeqCst)` puis retourne `1` ; aucune allocation, aucun verrou, aucune panique |
| 3 | idem | `unsafe { SetConsoleCtrlHandler(Some(handler), 1) }` | appel de l'API | pointeur vers une fonction `extern "system"` de durée de vie statique ; valeur de retour ignorée (best-effort) |
| 4 | `crates/ravum-lang-cli/src/commands/watch.rs`, `mod signal` (Unix) | `unsafe extern "C" { fn signal(sig: i32, handler: usize) -> usize; }` | `signal(2)` sans crate externe | `SIGINT` (2) et `SIGTERM` (15) sont installées (SIGTERM : décision V2-K1, utilisé aussi par `run`) ; pointeur passé en `usize` selon l'ABI de la plateforme |
| 5 | idem | `unsafe extern "C" fn handler(_sig: i32)` | callback exigé par `signal(2)` | ne fait que `STOP.store` et `STOPS.fetch_add` ; travail async-signal-safe uniquement |
| 6 | idem | `unsafe { signal(2, handler as usize) }` | appel de l'API | pointeur de fonction valide ; résultat ignoré (best-effort) |
| 6a | idem | `unsafe extern "C" fn forced(_sig: i32)` (`watch --reload`, DEC-1227-1) | callback exigé par `signal(2)` | ne fait que `STOP.store` et `STOPS.fetch_add` ; travail async-signal-safe uniquement |
| 6b | idem | `unsafe { signal(sig, forced as usize) }` et, si l'ancien traitement était `SIG_IGN`, `signal(sig, SIG_IGN)` | appel de l'API | `SIGHUP` (1) et `SIGQUIT` (3) ; un signal ignoré par le parent (`nohup`) est rétabli |

Aucun autre site `unsafe` n'existe dans `ravum-lang-syntax`, `ravum-lang-sema`,
`ravum-lang-codegen`, `ravum-lang-lsp` ni dans le reste de `ravum-lang-cli` : ces
quatre crates portent `#![forbid(unsafe_code)]`, le CLI porte
`#![deny(unsafe_code)]` et les deux `#[allow(unsafe_code)]` ci-dessus.

### Ajout du 2026-11-19 — backend JIT (T15, V1) — **audit humain requis**

| # | Site | Code | Pourquoi `unsafe` | Argument de sûreté |
|---|---|---|---|---|
| 7 | `crates/ravum-lang-jit/src/lib.rs`, `mod exec` (un des deux `#![allow(unsafe_code)]` du crate, avec `mod raw` de `hot.rs` ; le crate porte `#![deny(unsafe_code)]`) | `unsafe { std::mem::transmute::<*const u8, extern "C" fn(*mut Ctx) -> R>(code) }` puis appel | exécuter le code machine produit par Cranelift | `code` vient de `JITModule::get_finalized_function` pour une fonction déclarée avec la signature `(*mut Ctx) -> R` ; `R` est choisi d'après le type de retour déclaré ; pour un retour large, l'appel vise un adaptateur JIT `(*mut Ctx) -> u64` qui passe par la table courante et publie le mot haut dans `scratch`, sans `I128` dans l'ABI hôte ; le module est finalisé et vit pendant l'appel (`&Compiled`) ; `Ctx` est `#[repr(C)]` (décalages 0 à 80 : code, profondeur, carburant, table, sortie, scratch, `stack_floor`, `stack_budget`, fil, `roots_top`, `roots_end`) ; le code compilé lit/écrit 0..48 et 72..80 (voir #7h), `stack_budget` n'est lu que par `exec::arm` ; `arm` fixe `stack_floor` avant chaque appel (garde de pile, 2026-11-20) |

`ravum-lang-ir`, `ravum-lang-incr` et `ravum-lang-audio` (bibliothèque seulement : son exemple et ses tests contiennent de l'`unsafe`, voir §6) portent `#![forbid(unsafe_code)]`. Le code
**généré** par Cranelift n'est pas couvert par cet argument : sa sûreté repose
sur la validation de l'IR (`Module::validate`), le vérificateur Cranelift (actif
en debug) et l'oracle différentiel (`crates/ravum-lang-jit/tests/differential.rs`).
Statut : `TESTED`, non audité (D4).

### Ajout du 2026-11-19 — hot swap natif (T16, V1) — **audit humain requis**

| # | Site | Code | Pourquoi `unsafe` | Argument de sûreté |
|---|---|---|---|---|
| 7b | `crates/ravum-lang-jit/src/lib.rs`, `mod exec::call1` | `transmute::<*const u8, extern "C" fn(A, *mut Ctx) -> R>` | appeler l'entrée `fn(f32)->f32` / `fn(f64)->f64` | même argument que #7 ; `A`/`R` fixés par `EntryKind`, vérifié sur la signature IR avant toute publication |
| 8 | `crates/ravum-lang-jit/src/hot.rs`, `mod raw::{take, reclaim}` | `Box::from_raw` | rendre une `Box<Version>` passée par la boîte aux lettres atomique | chaque pointeur non nul vient de `Box::into_raw` et sort de son emplacement par un `swap` atomique : un seul côté le reprend |
| 9 | idem, `raw::free_module` | `JITModule::free_memory` | libérer le code machine d'anciennes versions | appelé seulement pour un module qu'aucune version vivante ne référence ; une version cesse d'être vivante quand le thread temps réel publie dans un seul mot croissant (`oldest_held`) qu'il n'en tient plus d'aussi ancienne ; il n'exécute du code que dans `process_*` et `run_*`, via la version qu'il tient, sur son thread ou sur des fils joints avant le retour (IRS-6) |
| 7c | `crates/ravum-lang-jit/src/lib.rs`, `mod exec::call2` (IR v1.1, DSP) | `transmute::<*const u8, extern "C" fn(A, B, *mut Ctx) -> R>` | appeler `process_sample(&mut State, f32)` | même argument que #7 ; l'état est un tampon `Box<[u64]>` possédé par le `RtRunner`, aligné sur 8, de taille ≥ `StateInfo::size`, emprunté exclusivement pendant l'appel ; le code n'y accède qu'à des décalages de champs fixes ou via un index vérifié ; **aussi** `migrate(out, old)` (HR-1.7, côté éditeur) : `out` et `old` sont deux tampons `Box<[u64]>` alloués par l'éditeur, de la taille de `State` et de `T`, empruntés exclusivement pendant l'appel |
| 7c′ | `crates/ravum-lang-jit/src/lib.rs`, `mod exec::call4` | `transmute::<*const u8, extern "C" fn(A, B, C, D, *mut Ctx) -> R>` | appeler une entrée temps réel à tampon d'état et trois scalaires | même argument que #7c : tampon d'au moins `StateInfo::size` octets, signature IR vérifiée par `hot::EntryKind` avant appel (argument repris du commentaire du code, non audité par un humain) |
| 7d | `crates/ravum-lang-jit/src/lib.rs`, `mod exec::rv_print` (IR v1.2), `rv_print128` (IR v1.10) et `exec::rv_heap` (IR v1.3, `String`/`Vec`, même argument ; le tas vit dans l'`OutputSink` de l'exécution) | `&mut *ctx`, `&mut *(ctx.out as *mut OutputSink)`, `*texts.add(i)` | fonctions hôtes appelées par le code compilé pour `Inst::Print`/`Heap` | `ctx` est le `&mut Ctx` exclusif de l'appel en cours (cf. #7) ; `ctx.out` vaut 0 (rien n'est écrit) ou l'adresse d'un `OutputSink` sur la pile de l'appelant (`run_with_output`, `run_nullary_with_output`), vivant pendant tout l'appel et non touché ailleurs ; `texts`/`n` empruntent la table des messages pour la même durée et l'index est comparé à `n` ; jamais exécutée sur le thread temps réel (un module contenant `Print` est refusé pour une entrée temps réel, INV-05) |
| 7e | `crates/ravum-lang-jit/src/lib.rs`, `mod exec::rv_i128_mul` (IR v1.10) | `&mut *ctx` | résultat et drapeau d'overflow d'une multiplication 128 bits que Cranelift 0.116 n'abaisse pas nativement | `ctx` est le `&mut Ctx` exclusif de l'appel en cours (cf. #7) ; `scratch` (mot haut) et `scratch2` (débordement) sont écrits, immédiatement relus par le code appelant ; opérations Rust `checked_mul`/`wrapping_mul`, aucune allocation ni blocage ; ABI hôte limitée à des mots 64 bits ; utilisable sur une entrée temps réel |
| 7f | `crates/ravum-lang-jit/src/lib.rs`, `mod exec::rv_host_call` (D6) | emprunts de `ctx` et `OutputSink`, `from_raw_parts`, `args.write(high)` | transférer les arguments et le résultat exact d’un `HostOpCall` | Mêmes garanties que #7d pour `ctx` et le sink. Le générateur réserve un slot de pile aligné sur 8 d’au moins un mot, même pour zéro argument. Les `n` mots lus sont initialisés ; l’emprunt de lecture est terminé avant l’écriture du mot haut du résultat dans le premier mot du slot. Le mot bas est le retour ABI `u64` ; le JIT recompose le `i128`. Hors des entrées RT et du rendu UI. |
| 7g | `crates/ravum-lang-jit/src/lib.rs`, `mod exec::{switch, fault, relay_of, start, rv_spawn, rv_join, fibers, task_round, rv_task, rv_task_spawn, run_fiber, deadlines, task_yield, suspend, rv_timeout}` et la boucle d'attente de `rv_host_call` (IR v1.25, DEC-1221) | emprunts de `ctx` et de l'`OutputSink` depuis plusieurs threads OS, `from_raw_parts` sur les arguments, `high.write`, appel `call1::<usize, u64>` d'un adaptateur de fil | exécuter `thread::spawn`/`join` avec une pile native par fil | L'`OutputSink` vit sur la pile de l'appelant de `run_entry` (`Compiled::run_inner` ou `RtRunner::run_nullary_*`), hors de la portée `std::thread::scope` qui joint tous les fils avant son retour : aucun fil ne lui survit. Un seul fil détient le tour du `Relay` ; il ne touche le sink qu'entre la prise et la remise du tour, ne garde aucune référence pendant une commutation, et le mutex du relais ordonne les accès successifs. Après un refus du relais (`CODE_RELAY`), un fil ne touche plus le sink ; le fil d'entrée ne le relit qu'après l'arrêt. Chaque fil a son propre `Ctx`. L'adaptateur est généré par ce module avec la signature `(*const u64, *mut Ctx) -> u64` ; les mots d'arguments sont copiés avant le retour de `rv_spawn`. `high` est un mot aligné du slot de l'appelant. Les valeurs transmises sont des scalaires ou des handles de tas, jamais une adresse de pile (`Module::validate`). IR v1.26 (tâches) : la file des tâches vit dans le même sink, sous la même règle ; `fibers()`, `queues()` et `deadlines()` rendent une référence qui emprunte le `Ctx` du fil : le compilateur refuse de la conserver à travers une commutation (`switch`, `suspend`, qui prennent `&mut Ctx`). La boucle d'attente de `rv_host_call` réutilise le relais déjà copié au lieu de relire le sink pendant qu'elle l'emprunte. Hôte v6 : après `Pending`, seuls les arguments possédés et la continuation locale restent vivants ; aucun emprunt du sink ni de la tranche d’arguments à travers `rv_task`. Jamais atteint sur une entrée temps réel ni UI : le hot swap n'y accepte ni threads ni tâches (IRS-5). Sous hot swap (entrée sans argument), tous les fils sont joints avant le retour de l'exécution, qui emprunte le runner : aucune version n'est adoptée ni libérée tant qu'une pile est suspendue (IRS-6). |
| 7h | `crates/ravum-lang-jit/src/lib.rs`, `mod exec` (`collect_if_due`, `publish_roots`, `start`, `run_fiber`, `rv_host_call`) et zone de racines écrite par le code compilé (DEC-1224-2) | `&**host`, emprunts de l'`OutputSink`, `from_raw_parts` sur les arguments ; le code généré écrit à partir de `Ctx::roots_top` | récupérer le tas pendant l'exécution (RFC-IR-HEAP-RECLAIM) | Pointeur hôte : même invariant que `host_call` (emprunté pour toute l'exécution, emprunt partagé non conservé). Sink : règle de #7g. La zone de racines est un `Vec<u128>` par fil, possédé par le sink, posé par `attach` avant tout appel et jamais redimensionné ni libéré pendant que son fil s'exécute ; chaque fonction instrumentée réserve sa trame, compare à `roots_end` et s'arrête (limite de profondeur) avant tout accès au-delà ; sans `attach`, `roots_top = roots_end = 0` et elle s'arrête de même. Code temps réel non instrumenté. |

### Sites ajoutés à l'inventaire le 2026-12-26 (G5.1, D4) — **audit humain requis**

> Lignes relevées par relecture ; elles décrivent l'argument porté par le code,
> sans l'établir.

| # | Site | Pourquoi `unsafe` | Argument et limite |
|---|---|---|---|
| 10 | `ravum-lang-jit/src/lib.rs`, `exec::erase_host` | `transmute` de durée de vie du pointeur vers l'hôte | le pointeur n'est utilisé que pendant que `run_with_host` emprunte l'hôte |
| 11 | idem, `exec::rv_i128_divrem`, `exec::rv_i128_from_float` | `&mut *ctx` | même argument que #7e |
| 12 | `ravum-lang-jit/src/hot.rs`, `raw::instruction_barrier` | `asm!("isb")` (aarch64) | barrière sans accès mémoire ; aucun test dédié |
| 13 | `ravum-patch-host/src/slot.rs` (`ArcSlot`) | pointeur partagé atomique, `Send`/`Sync` manuels | lecteurs comptés, l'écrivain attend zéro avant de libérer ; `T: Send + Sync` ; `store` attend activement |
| 14 | `ravum-patch-host/src/{reclaimer,host,block,block3}.rs` | chargement d'artefacts natifs, symboles et appels C, `CStr` | portes ABI, manifeste et schéma avant appel ; un artefact hostile exécute du code arbitraire (TCB) |
| 15 | `ravum-daemon/src/sysinfo.rs`, `ravum-cli/src/metrics.rs`, `ravum-daemon-bench`, `ravum-jitter`, `ravum-audio-probe` | FFI Win32 de mesure (`cfg(windows)`) | sorties locales correctement dimensionnées ; certains blocs de `sysinfo.rs` n'ont pas de commentaire local |
| 16 | `ravum-dsp-harness/src/{alloc,evidence}.rs` | allocateur compteur délégué à `System` ; chargement d'un artefact de confiance | la provenance de l'artefact est à la charge de l'appelant |
| 17 | tests, exemples, `bench/`, `fixtures/dsp/` | allocateurs compteurs, appels C, blocs DSP d'essai | hors produit ; comptés au §6 |

## 3. Ce que l'inventaire ne couvre pas

### ABI DSP 3 (L5b)

| Site | Opérations et garanties exigées |
|---|---|
| `crates/ravum-patch-host/src/opaque_block.rs` | Chargement de symboles et appels C d’un artefact natif de confiance. Les portes ABI et manifeste précèdent la résolution du bloc. Les digests sont copiés tant que la bibliothèque vit. Les métadonnées seules ne rendent pas sûr un artefact hostile. |
| `crates/ravum-patch-host/src/block3.rs`, `StateBuffer` | Allocation et libération selon le layout contrôlé. Chaque tampon a un propriétaire, et `Send` ne déplace que cet état scalaire sans emprunt. Les tampons restent vivants pendant les appels et sont libérés hors du traitement. |
| `crates/ravum-patch-host/src/block3.rs`, `migrate_state` | Copie brute vers un tampon séparé de même disposition. Le digest source est comparé avant la migration. La nouvelle zone ne devient active qu’après confirmation de l’initialisation par le module. |
| `crates/ravum-lang-codegen/src/emit/emitter_reload.rs`, module généré `rv_dsp_abi` | Références temporaires sur l’état `repr(C)` et sur des tranches non superposées de `frames` éléments. La migration consomme une copie alignée et écrit dans une nouvelle zone. La panique est interceptée dans le module qui l’a produite. |
| `crates/ravum-dsp-harness/src/evidence.rs`, `opaque_block_evidence` | Le caller garantit la provenance de l’artefact exécutable. Le chargement vérifie l’identité du binaire avant d’exercer le traitement. |

- **Le code généré.** `ravum-lang-codegen` produit un fichier Rust qui porte
  `#![forbid(unsafe_code)]` ; pour un programme avec `extern "C"`, l'en-tête
  passe à `#![deny(unsafe_code)]` et **un seul** `#[allow(unsafe_code)]`
  encadre le wrapper `rvm_ffi_wrap_<id>`. Ce n'est pas un site `unsafe` du
  compilateur, mais c'est un `unsafe` du **produit** : il est couvert par les
  tests backend (un seul `unsafe`, `link_name` correct) et par
  [`SAFETY.md`](SAFETY.md) §2. Un **bloc DSP** (`build --emit dsp-block`,
  RFC-E11-DSP-BLOCK DSP-1.3) porte de même `#![deny(unsafe_code)]` et un seul
  `#[allow(unsafe_code)]`, sur le module généré `rv_dsp_abi` : il convertit les
  pointeurs de bloc de l'hôte en tranches, recopie l'état hôte (`z1`, `z2`)
  dans `State` et retour ; voir [`SAFETY.md`](SAFETY.md) §8.
- **La bibliothèque C appelée.** Elle n'est pas compilée par Ravum ; aucun
  inventaire ne peut la borner. C'est la phrase TCB de `SAFETY.md` §1.
- **Les dépendances.** L'inventaire porte sur les crates du langage, pas sur
  `serde`/`serde_json` ; leur `unsafe` éventuel n'est pas audité ici.
- **L'audit externe.** Un inventaire outillé n'est pas une revue humaine
  indépendante : D4/R13 restent `BLOCKED`.

## 4. Vérification

```
python tools/unsafe_audit.py
  unsafe inventory (D7): ...
  unsafe_audit: PASS — the code matches the audited inventory

python -m unittest discover -s tools/tests -p "test_unsafe_audit.py" -v
```

Les deux commandes tournent aussi en CI : le script dans `gate-contracts.yml`,
les tests dans `tools/tests`.

## 5. Mise à jour de l'inventaire

Tout nouveau `unsafe` exige, dans la même modification : (a) un argument de
sûreté écrit sur le site (`// SAFETY:`), (b) une ligne dans le tableau §2,
(c) la mise à jour des comptes du registre §6 (et de `ALLOWED_LOCAL_ALLOWS`
pour un `allow` du CLI), (d) un test qui échoue si le site disparaît. Élargir
`ALLOWED_LOCAL_ALLOWS` sans revue revient à affaiblir D7 : le script échoue
délibérément dans ce cas.

## Revue interne des sites #7b, #8, #9 (2026-11-20)

> Revue **interne** par l'agent de développement, **pas un audit externe**
> (D4/R13 restent des décisions humaines). Preuve : `TESTED`.

- **#7b `call1`** : le `transmute` vers `extern "C" fn(A, *mut Ctx) -> R`
  n'est atteint que par `process_f32`/`process_f64`, qui commencent par
  `assert_eq!(self.kind, …)` ; `EntryKind` est calculé une fois au
  démarrage depuis la signature IR et `update` refuse toute version dont la
  signature d'entrée diffère (`Refusal::EntrySignature`, testé). Le pointeur
  vient de la table de la version tenue par le runner (code vivant, cf. #9).
- **#8 `take`/`reclaim`** : chaque pointeur non nul d'un emplacement
  (`pending`, `retired`) provient de `Box::into_raw` et en sort par un
  `swap` atomique ; aucun autre chemin ne lit l'emplacement pour en faire
  une `Box`. Le runner ne retire une version (`retired`) qu'après que
  l'éditeur a vidé l'emplacement précédent (garde de `poll_event`) : au plus
  une version en transit, jamais deux propriétaires.
- **#9 `free_module`** : `collect` libère un module seulement si aucune
  version de génération ≥ `min(active, previous)` ne le référence. Le runner
  publie `previous_generation` **avant** `active_generation` (adoption) et,
  au retour arrière, échange deux générations déjà tenues : toute lecture
  concurrente de la paire par `collect` donne une borne ≤ à la plus vieille
  génération réellement tenue (analyse des entrelacements : adoption, retour
  arrière, publication non adoptée). Une version retirée n'est plus
  exécutée : le runner n'exécute du code que dans `process_*`, sur son
  thread, via `current`/`previous`.

Test adversarial ajouté :
`hot_swap.rs::concurrent_publish_and_collect_never_runs_freed_code` —
300 publications sans attente, `collect` après chacune, runner en boucle
serrée, 1 version sur 7 qui trappe (retour arrière effectif vérifié) :
**0 valeur hors des versions publiées, aucun crash** (debug : ~3·10⁵ appels
par exécution, 3 exécutions ; release : ~1,2·10⁶ appels), modules vivants
bornés (≤ 4 : courante, précédente, publication non adoptée, module de base).

Limites : un test ne prouve pas l'absence de course ; pas de Miri (le code
JIT n'est pas exécutable sous Miri) ni de sanitizer (toolchain stable).

## 6. Registre exhaustif par fichier (contrôlé par `tools/unsafe_audit.py`)

Tous les fichiers `.rs` du dépôt sont balayés (hors répertoires de build
`target/` et répertoires cachés ; un fichier non `.rs` amené par `include!` ou
`#[path]` ne le serait pas). « unsafe » compte le mot-clé hors commentaires et chaînes ;
« allow » les `allow`/`expect`/`warn` de `unsafe_code` ; « émis » les mentions
du mot dans les chaînes du backend (code généré, attributs, tests et liste de
mots réservés). Un fichier absent ou un compte différent, dans un sens ou dans
l'autre, fait échouer le contrôle. Un compte exact ne dit rien de la sûreté du
site, et un remplacement à nombre constant passe : la revue reste nécessaire.

| Fichier | unsafe | allow | émis |
|---|---|---|---|
| `bench/ui-candidates/render-cpu/src/main.rs` | 7 | 0 | 0 |
| `bench/ui-candidates/round3/modular/src/main.rs` | 1 | 0 | 0 |
| `bench/ui-candidates/ui-core/tests/surfaces.rs` | 5 | 0 | 0 |
| `crates/ravum-cli/src/metrics.rs` | 1 | 0 | 0 |
| `crates/ravum-daemon/src/bin/ravum-daemon-bench/batch.rs` | 2 | 0 | 0 |
| `crates/ravum-daemon/src/bin/ravum-daemon-bench/grouping.rs` | 2 | 0 | 0 |
| `crates/ravum-daemon/src/sysinfo.rs` | 6 | 0 | 0 |
| `crates/ravum-dsp-harness/src/alloc.rs` | 9 | 0 | 0 |
| `crates/ravum-dsp-harness/src/bin/ravum-audio-probe.rs` | 88 | 0 | 0 |
| `crates/ravum-dsp-harness/src/bin/ravum-jitter.rs` | 2 | 0 | 0 |
| `crates/ravum-dsp-harness/src/evidence.rs` | 2 | 0 | 0 |
| `crates/ravum-dsp-harness/tests/dsp_stress.rs` | 2 | 0 | 0 |
| `crates/ravum-lang-audio/examples/play.rs` | 5 | 0 | 0 |
| `crates/ravum-lang-audio/tests/dsp_gain_iir.rs` | 5 | 0 | 0 |
| `crates/ravum-lang-audio/tests/wav.rs` | 6 | 0 | 0 |
| `crates/ravum-lang-cli/src/commands/watch.rs` | 9 | 2 | 0 |
| `crates/ravum-lang-cli/tests/dsp3_block.rs` | 5 | 0 | 0 |
| `crates/ravum-lang-cli/tests/opaque_dsp_block.rs` | 2 | 0 | 0 |
| `crates/ravum-lang-codegen/src/emit/emitter_reload.rs` | 0 | 0 | 10 |
| `crates/ravum-lang-codegen/src/emit/mod.rs` | 0 | 0 | 2 |
| `crates/ravum-lang-codegen/src/emit/names.rs` | 0 | 0 | 1 |
| `crates/ravum-lang-codegen/src/emit/tests.rs` | 0 | 0 | 5 |
| `crates/ravum-lang-codegen/src/emit/tests/path_walk_contracts.rs` | 0 | 0 | 1 |
| `crates/ravum-lang-codegen/src/emit/tests/programs_e.rs` | 0 | 0 | 1 |
| `crates/ravum-lang-codegen/src/prelude.rs` | 0 | 0 | 5 |
| `crates/ravum-lang-jit/src/hot.rs` | 4 | 1 | 0 |
| `crates/ravum-lang-jit/src/lib.rs` | 45 | 1 | 0 |
| `crates/ravum-lang-jit/tests/dsp_hot.rs` | 5 | 0 | 0 |
| `crates/ravum-lang-jit/tests/hot_swap.rs` | 5 | 0 | 0 |
| `crates/ravum-lang-jit/tests/migrate.rs` | 5 | 0 | 0 |
| `crates/ravum-lang-jit/tests/rt_budget.rs` | 5 | 0 | 0 |
| `crates/ravum-patch-host/src/block.rs` | 7 | 0 | 0 |
| `crates/ravum-patch-host/src/block3.rs` | 26 | 0 | 0 |
| `crates/ravum-patch-host/src/host.rs` | 10 | 0 | 0 |
| `crates/ravum-patch-host/src/opaque_block.rs` | 1 | 0 | 0 |
| `crates/ravum-patch-host/src/reclaimer.rs` | 3 | 0 | 0 |
| `crates/ravum-patch-host/src/slot.rs` | 6 | 0 | 0 |
| `crates/ravum-patch-host/tests/opaque_block.rs` | 2 | 0 | 0 |
| `fixtures/dsp/abi_mismatch.rs` | 2 | 0 | 0 |
| `fixtures/dsp/gain_v1.rs` | 2 | 0 | 0 |
| `fixtures/dsp/gain_v2.rs` | 2 | 0 | 0 |
| `fixtures/dsp/iir_v1.rs` | 3 | 0 | 0 |
| `fixtures/dsp/iir_v2.rs` | 3 | 0 | 0 |
