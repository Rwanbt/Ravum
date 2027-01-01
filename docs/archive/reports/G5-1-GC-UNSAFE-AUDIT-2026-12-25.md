# G5.1 — Audit du GC et des sites `unsafe` ; dossier de ratification de RFC-IR-HEAP-RECLAIM

- **Date** : 2026-12-25. **SHA audité** : `592b4b8` (`dev`). Linux.
- **Nature** : lecture du code, plus deux sondes sans compilation (§2.5, §3.3).
- **Ce document ne ratifie rien** et ne change aucun statut. Ce n'est pas un audit externe.
- **Branche concurrente** : `fix/jit-fuel-watch` (`923ff71`, non fusionnée) ajoute des commentaires `SAFETY` dans `ravum-lang-jit`, le lint `undocumented_unsafe_blocks = "deny"` et un job ASan. Ces points ne sont pas refaits ici ; les numéros de ligne du JIT changeront à la fusion.

> **Statut depuis (2026-12-26)** : la branche citée ci-dessus est fusionnée dans `dev` (PR #378) : `undocumented_unsafe_blocks = "deny"` sur le JIT et workflow `asan`. Les résultats de ce workflow n'ont pas été relus ici. D1 reste ouvert.

## 1. Résumé

| Point | Résultat |
|---|---|
| GC absent du natif et du temps réel | Établi par le code (§2.4) |
| Racines, handles périmés, cycles | Aucun défaut mémoire trouvé par relecture |
| Croissance | Une observation plate (§2.5) ; qualification `NOT_RUN` |
| Pauses | `NOT_RUN`, aucune instrumentation |
| Inventaire `unsafe` | Défauts D1 à D4 (§4) : l'outil et le document sont incomplets |
| Miri, sanitizers | Miri ne couvre aucun site `unsafe` ; ASan absent de `592b4b8` |

## 2. GC (tas d'exécution de l'interpréteur et du JIT)

Code : `crates/ravum-lang-ir/src/heap.rs` (`Heap::collect`, ligne 335).

### 2.1 Racines

| Racine | Interpréteur | JIT |
|---|---|---|
| Locales de la fonction et des appelants | `interp.rs:631` (`collect`) | zone de racines par fil (`lib.rs:2403`, `lib.rs:2410`) |
| Emplacements de pile | `stack_words(mem, sp)` | trame dans la zone de racines (`enter_frame`) |
| Fibres suspendues | `parked` | `tops` + zone de chaque fil |
| Arguments d'une fibre pas encore démarrée | `interp.rs:718-723` | `pending` |
| Tâches en file, résultats de fils terminés | oui | oui |
| Files des canaux | `handles.rs:267` (`retained_words`) | même hôte |
| Opérandes de l'instruction courante | locales | `extra` de `collect_if_due` |

Différence à connaître : l'interpréteur balaie **tous** les mots ; le JIT ne copie que les locales `Obj` et entières 64 bits des fonctions qui ont un emplacement de pile ou une locale `Obj` (`lib.rs:101`, `lib.rs:627`). Une fonction qui ne tiendrait un handle que dans des locales entières ne serait pas lue. Aucun programme de ce type n'a été construit ; la sûreté repose sur une propriété du lowering qui n'est ni énoncée ni vérifiée par `Module::validate`.

### 2.2 Handles périmés, cycles, récupération

- Handle = `génération << 32 | emplacement + 1`. Une libération incrémente la génération ; un handle périmé donne `fault: invalid object handle`, jamais un autre objet ni un accès mémoire invalide (`heap.rs`, `get`/`get_mut`, code sûr). Un emplacement à la dernière génération est retiré.
- Balayage prudent : un entier égal à un handle vivant retient l'objet (rétention, pas corruption).
- Cycles : marquage-balayage avec bits de marque et pile explicite ; un cycle inatteignable est libéré, un cycle ne fait ni boucler ni déborder la pile. Aucun test ne construit un cycle explicitement (à ajouter si le langage permet d'en construire un via `Arena`/`Vec`).
- Table des clés 128 bits : purgée des vecteurs libérés, elle ne les retient pas.

### 2.3 Limites et pauses

- `HEAP_LIMIT` = 256 Mio **comptés** (`heap.rs:21`) ; seuil minimal 1 Mio. Le compte est une estimation : le RSS réel peut le dépasser (nœuds de `BTreeMap`, table d'objets qui garde son pic).
- Pas de collecte à l'intérieur d'une instruction.
- JIT : zone de racines de 2 Mio par fil (`ROOT_UNITS`) ; dépassement = `call depth limit`. La limite de l'interpréteur est différente : des programmes à grandes trames peuvent diverger entre moteurs (non mesuré).
- La pause est stop-the-world et proportionnelle aux objets et aux mots racines. Aucune borne.

### 2.4 Absence du natif et du temps réel

| Affirmation | Preuve |
|---|---|
| La publication native n'a pas ce GC | `crates/ravum-lang-codegen/Cargo.toml` : dépendances `syntax` et `sema` seulement, pas `ravum-lang-ir` (où vit `Heap`) |
| Entrée temps réel : tout module touchant le tas ou l'E/S est refusé | `hot.rs:689-715` ; liste exhaustive sans joker dans `ir.rs:992` (`touches_heap_or_io`) |
| Aucune instrumentation de racines en temps réel | `hot.rs:768` passe `!is_real_time()` ; `lib.rs:627` |
| `State` hébergé sans handle de tas | `hot.rs:98-108` (`require_state`) |
| Blocs DSP natifs : état scalaire | `crates/ravum-lang-sema/src/reload.rs`, `opaque_dsp_field` |

Tests : `arena_parity.rs:77`, `ui_emit.rs:144`, `number_parse.rs:79`, `handle_ops.rs:240`, `sum_host_op.rs:132`, `dsp_hot.rs:179` (aucune allocation sur le fil temps réel). Aucun n'a été rejoué pour ce rapport.

Limite : « temps réel » désigne les entrées `DspF32`, `F32ToF32`, etc. (`hot.rs:93`). Les entrées `Nullary` et `HostCall` sont du code côté éditeur et utilisent le GC.

### 2.5 Observation de croissance (pas une qualification)

Binaire release existant d'un build antérieur (`4e184f3`, pas le SHA audité), machine chargée, verrou partagé. Boucle allouant une `String` par tour :

| Tours | RSS max (Kio) | CPU utilisateur (s) |
|---|---|---|
| 100 000 | 10 432 | 0,03 |
| 1 000 000 | 10 548 | 0,21 |
| 10 000 000 | 10 564 | 2,07 |

Aucun temps ici n'est une mesure de performance.

### 2.6 Mesures à faire (`NOT_RUN`)

Créer `<dir>/ravum.toml` (`[package]`, `name`, `version`, `edition = "core-1.0"`) et `<dir>/src/main.rv` :

```rust
use std::io;

fn main() -> () effects(io, alloc) {
    let mut total: i64 = 0;
    for i in 0..10000000 {
        let s: String = i.to_string();
        total += s.len() as i64;
    }
    io::println(total.to_string().as_str());
}
```

1. **Croissance sur le SHA final** (rester sous `DEFAULT_FUEL` = 1e9) :
   `/usr/bin/time -v timeout 60 target/release/ravum-lang watch <dir> --backend jit --entry main`
   avec 1e5, 1e6, 1e7, 1e8 tours, puis une variante gardant un ensemble vivant d'environ 100 Mio.
2. **Pauses** (root requis) :
   `CARGO_PROFILE_RELEASE_STRIP=false CARGO_PROFILE_RELEASE_DEBUG=1 CARGO_BUILD_JOBS=3 cargo build --release -p ravum-lang-cli`
   puis `nm -C target/release/ravum-lang | grep 'Heap::collect'`, et
   `sudo bpftrace -e 'uprobe:target/release/ravum-lang:<symbole> { @t[tid]=nsecs } uretprobe:target/release/ravum-lang:<symbole> /@t[tid]/ { @us=hist((nsecs-@t[tid])/1000); delete(@t[tid]) }' -c 'target/release/ravum-lang watch <dir> --backend jit --entry main'`.
   Si le symbole est absent (fonction intégrée en ligne), une instrumentation est nécessaire avant toute mesure.
3. **Interpréteur** : pas de commande CLI ; les points 1 et 2 ne couvrent que le JIT. Il faut un harnais de test.
4. **Racines sous stress** (rapide, à rejouer sur le SHA final) :
   `cargo test -p ravum-lang-jit --test heap_reclaim --test heap_reclaim_stress` et `cargo test -p ravum-lang-ir --test heap_collect --test heap_precharge`.
5. **Longue durée sous hot reload** : RSS de `watch --backend jit` après 10 000 remplacements. La table des messages et les tables de schémas de `HotEngine` sont hors GC ; leur croissance n'est pas mesurée.

## 3. Sites `unsafe`

### 3.1 Code produit

Tests et benchmarks exclus. « Résiduel » est mon appréciation, non un résultat.

| Sites | Justification et invariant / précondition | Tests | Risque résiduel |
|---|---|---|---|
| `jit/src/lib.rs` `call`, `call1`, `call2`, `call4` (`transmute`) | Exécuter le code Cranelift. Pointeur d'un module finalisé et vivant, signature IR vérifiée, `Ctx` `repr(C)` exclusif | `differential.rs`, `ir_corpus_oracle.rs`, `hot_swap.rs`, `dsp_hot.rs` | **Élevé** : un défaut de lowering donne un comportement indéfini. Le code généré n'est couvert par aucun argument mémoire |
| `lib.rs` fonctions hôtes `rv_print*`, `rv_heap`, `rv_i128_*` (`&mut *ctx`, sink, `texts.add`) | `ctx` = contexte exclusif de l'appel ; `ctx.out` nul ou sink vivant ; index de texte borné | `print.rs`, `i128.rs`, tests de tas | Moyen |
| `lib.rs` `rv_host_call`, `rv_spawn/join/task*/timeout`, `switch`, `run_fiber` | Sink partagé entre fils OS, sérialisé par le tour du `Relay` ; aucune référence gardée à travers une commutation ; arguments initialisés | `hot_threads.rs`, `host_call.rs` | **Élevé** : l'exclusivité est une discipline manuelle, non vérifiée par le type |
| `lib.rs` `erase_host` (`transmute` de durée de vie) | Pointeur utilisé seulement pendant que `run_with_host` emprunte l'hôte | `host_call.rs` | Moyen ; absent de l'inventaire |
| Code généré écrivant dans la zone de racines | Trame réservée et comparée à `roots_end` avant accès ; zone jamais redimensionnée | `heap_reclaim*.rs` | Moyen |
| `jit/src/hot.rs` `take`, `reclaim` (`Box::from_raw`) | Pointeurs issus de `into_raw`, sortis par `swap` atomique | `hot_swap.rs:273` | Faible à moyen |
| `hot.rs` `free_module` | Aucune version vivante ne pointe dans le module (`oldest_held`) | `hot_swap.rs:273` | Moyen : un test n'exclut pas une course |
| `hot.rs` `instruction_barrier` (`asm` `isb`, aarch64) | Barrière sans accès mémoire | aucun dédié | Faible ; absent de l'inventaire |
| `patch-host/src/slot.rs` (`ArcSlot`) | Lecteurs comptés ; l'écrivain attend zéro avant de libérer ; `Send/Sync` bornés à `T: Send+Sync` | 4 tests du module (`slot.rs:186-356`) | Faible à moyen ; `store` tourne en attente active |
| `patch-host` chargement : `reclaimer.rs`, `host.rs`, `block.rs`, `block3.rs` (symboles, appels C, `CStr`) | L'artefact vient de notre chaîne de build ; portes ABI/manifeste/schéma avant appel | `block_host.rs`, `rt_lifecycle.rs`, `crossfade.rs`, `opaque_block.rs` | **Élevé si l'artefact est hostile** : du code natif arbitraire s'exécute. C'est la TCB |
| `block3.rs` `StateBuffer` (alloc, copie, dealloc) | Layout validé, tampons distincts, propriétaire unique | tests DSP ABI 3 | Faible à moyen |
| `opaque_block/live.rs` (`UnsafeCell`, `unsafe impl Sync`) | Un seul exécuteur audio ; `ready`/`adopted` en Release/Acquire ; mise à jour refusée tant que la précédente n'est pas adoptée | `opaque_dsp_block.rs` | Moyen : protocole non vérifié par modèle ; l'unicité de l'exécuteur est tenue par `&mut self` |
| `cli/src/commands/watch.rs` `mod signal` | FFI `signal(2)` / Win32 ; le gestionnaire ne fait qu'un `store` atomique | `run_interrupt.rs` (SIGTERM sur `run`) | Faible |
| `daemon/src/sysinfo.rs`, `ravum-cli/src/metrics.rs`, `daemon-bench`, `ravum-jitter`, `ravum-audio-probe` | FFI Win32 de mesure, `cfg(windows)` | compilation Windows | Faible ; 4 blocs de `sysinfo.rs` sans commentaire local |
| `dsp-harness/src/alloc.rs`, `evidence.rs` | Allocateur compteur délégué à `System` ; chargement d'un artefact de confiance | tests DSP | Faible |

Les tests et exemples contiennent en plus des allocateurs compteurs (`GlobalAlloc`) et des appels `libc`/`cpuid`, hors produit.

### 3.2 Code généré (voie de publication)

| Site | Invariant | Tests | Résiduel |
|---|---|---|---|
| Wrapper `extern "C"` (`codegen/src/emit/mod.rs:896-1022`) : un bloc `unsafe` par fonction, fichier en `deny(unsafe_code)` | Signature limitée au sous-ensemble FFI ; la justesse de la déclaration est la responsabilité de l'auteur du programme | `backend_audit.rs` section 16, `ffi-*` | La bibliothèque C est dans la TCB ; `CStr::from_ptr` suppose une chaîne terminée par NUL |
| DSP ABI 2 (`emitter_reload.rs:209-300`) | Pointeurs non nuls ; l'hôte garantit longueurs et non-recouvrement | `dsp3_block.rs`, tests DSP | Recouvrement entrée/sortie non vérifié |
| DSP ABI 3 (`emitter_reload.rs:305-385`) | Layout validé ; `migrate` écrit dans un tampon neuf ; état scalaire | `opaque_block.rs`, `opaque_dsp_block.rs` | `ravum_process_block` ne teste pas la nullité ; contrat hôte |

Sans `extern` ni bloc DSP, le fichier généré porte `forbid(unsafe_code)`.

### 3.3 Sonde de l'outil

En appelant `tools/unsafe_audit.py::audit` avec un `ravum-lang-jit/src/lib.rs` fictif contenant `#![allow(unsafe_code)]`, la règle le signale ; mais `main` ne lui fournit jamais ce fichier, car `LANGUAGE_CRATES` ne liste que cinq crates.

## 4. Défauts et constats

| # | Gravité | Constat | Preuve |
|---|---|---|---|
| D1 | Moyenne (garde-fou) | `unsafe_audit.py` ne balaie ni `jit`, ni `ir`, ni `incr`, ni `audio`, ni `patch-host`. Un nouveau `#[allow(unsafe_code)]` dans le JIT passe en CI. Sortie actuelle : `PASS` | `tools/unsafe_audit.py`, `LANGUAGE_CRATES` |
| D2 | Moyenne (document faux) | L'inventaire affirme que `ravum-lang-incr` porte `forbid(unsafe_code)` : aucun attribut n'existe (aucun `unsafe` non plus) | `docs/ffi/UNSAFE-INVENTORY.md` §2 ; `crates/ravum-lang-incr/src/lib.rs` |
| D3 | Faible (document faux) | `mod exec` est dit « seul `#![allow(unsafe_code)]` du crate » ; `hot.rs` `mod raw` en a un second | `hot.rs:1523` |
| D4 | Faible (document incomplet) | Absents ou mal situés : `erase_host`, `rv_i128_divrem`, `rv_i128_from_float`, `instruction_barrier`, `slot.rs`, `reclaimer.rs`, `host.rs`, `block.rs` ; `StateBuffer`/`migrate_state` sont dans `block3.rs`, pas `opaque_block.rs` | §3.1 |
| R1 | Faible (latent, non atteint) | `rv_timeout` déréférence `ctx.out` via `fibers()` sans tester zéro, contrairement aux autres fonctions hôtes. Inatteignable aujourd'hui : le temps réel refuse `TimeoutEnter` et les autres chemins attachent un sink | `lib.rs:3034`, `lib.rs:3209` |
| R2 | Faible (latent, sans reproducteur) | Dans `rv_host_call`, les handles de résultat sont alloués avant la commutation qui suit `std::sync::send` et ne sont dans aucune racine. Ces deux opérations rendent `bool`/`()` ; seul un message d'erreur pourrait être libéré, ce qui donnerait un fault (pas un accès invalide) | `lib.rs:2832` |

Aucun défaut de sûreté mémoire reproductible n'a été trouvé. Corrections proposées, non faites ici (hors périmètre d'écriture) : étendre l'outil (D1), ajouter `forbid` à `incr` (D2), mettre l'inventaire à jour (D3, D4), tester `ctx.out != 0` (R1).

Vérifications dynamiques absentes : le job Miri de `linux-qual.yml` ne couvre que `syntax` et `sema`, qui n'ont aucun `unsafe` ; `tsan.yml` vise la publication native, pas le JIT. `NOT_RUN`, à tenter :
`cargo +nightly miri test -p ravum-patch-host --lib slot` et `cargo +nightly miri test -p ravum-lang-ir --test heap_collect`.

## 5. Dossier de ratification — RFC-IR-HEAP-RECLAIM (`PROPOSED`)

**Décision demandée au responsable** : ratifier, ratifier sous conditions, ou renvoyer.

| Affirmation de la RFC | État au `592b4b8` |
|---|---|
| Aucun changement de langage, d'IR ni de version | Cohérent avec le code lu ; non vérifié par comparaison d'IR |
| Portée : interpréteur et JIT, publication inchangée | Établi (§2.4) |
| Collecte entre deux instructions, seuil et plafond | Conforme (`heap.rs:335-370`) |
| Racines listées | Conformes (§2.1) |
| Temps réel compilé sans | Établi (§2.4) |
| Handle périmé = fault | Conforme ; test `heap_collect.rs` |
| Critère par fonction, résistant au hot swap | Conforme ; test `heap_reclaim.rs:17` ; hypothèse sur le lowering non énoncée (§2.1) |
| « Aucune nouvelle règle `unsafe` » | Partiel : la zone de racines écrite par le code généré est une nouvelle surface (inventaire 7h) |

**Preuves disponibles** : `TESTED` (stress à chaque allocation, six graines, deux moteurs) ; non rejoué ici. **Absentes** : preuve, audit externe, fuzzing dédié au GC avec programmes générés, mesure des pauses, longue durée, ASan/TSan sur le JIT.

**Pour** : mémoire bornée par l'ensemble vivant au lieu du total alloué ; échec fail-closed ; aucun coût natif ni temps réel. Alternative « drop en fin de portée » : un oubli de copie donne un use-after-free logique ; aucune mesure ne justifie de la reprendre.

**Contre** : pauses non bornées en développement ; surface `unsafe` accrue ; divergence possible de la limite de tas avec la publication native.

**Recommandation** : ratifiable comme mécanisme du moteur de développement **sous conditions** : (1) énoncer, et de préférence vérifier dans `Module::validate`, l'invariant du lowering du §2.1 ; (2) exécuter les mesures 1, 2 et 5 du §2.6 ; (3) corriger D1 ; (4) passer le job ASan de la branche concurrente sur `heap_reclaim*`. La ratification ne vaudrait ni preuve de sûreté ni garantie de latence.

## 6. Limites de ce rapport

Relecture par un seul agent. Les fichiers volumineux ont été lus par zones autour des sites. `ravum-audio-probe.rs` (FFI Windows) a été inventorié, pas relu bloc par bloc. Aucun test ni compilation lancé. Les dépendances externes ne sont pas auditées.