# Changelog

All notable changes to Ravum are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Conventional Commits](https://www.conventionalcommits.org/). There is no
released version yet: every entry below is part of the DRAFT Core 1.0 work.

## [Unreleased]

### Added
- `ravum-lang test` no longer rebuilds or reruns anything when every test is
  pure and nothing changed since they all passed: each is listed as
  `cached (not executed)` (JSON status `cached`, `total` 0). Any change runs
  everything. Per user, outside projects, Unix, never in CI. `test --all`,
  `RAVUM_TEST_CACHE=0`, `cache clean --user`.
- A tutorial, `docs/guide/WRITE-A-SERVICE.md`, with `examples/task-tracker`
  (checked by the test suite), and `KNOWN-LIMITATIONS.md`.
- `Vec`: `sort` (stable, NaN last), `insert`, `remove` and `contains`
  (STD-10.9..10.14, DEC-1229-3); `sort` also orders text by its UTF-8 bytes
  (DEC-1230-3). STD-10.8 no longer lists them as absent.
  IR `ravum-ir-1.30`.
- `std::time`: `now_ms`, `monotonic_ms` and `sleep_ms` (STD-23, effect
  `nondet`). Virtual under `det`, recorded and replayed with
  `--record`/`--replay`. `sleep_ms` blocks the thread, executor included.
  Standard host table `ravum-std-host-9`. CONC-1.2 and STD-18.9 no longer
  exclude a wait. Signals are still not observable: a service stops through
  a stop file (`examples/stop-file`, DEC-1230-2).
- `std::fs`: `write_atomic`, `append_string`, `rename`, `remove_file` and
  `create_dir` (STD-3.8..3.20, DEC-1229-3). Directory synchronisation is Unix
  only; power loss is not tested. A replaced file never gets more access than
  before: on Unix set-id bits are dropped and the group keeps only the rights
  others also had. Standard host table `ravum-std-host-8`.

### Changed
- Repository clean-up: short README in English and French, English
  contribution and security pages, dated reports, decisions and plans moved to
  `docs/archive/`, agent prompts removed. CI now checks every relative link in
  Markdown files (`tools/check_links.py`). The 0.1 plan is suspended.
- Ownership is checked on up to 8 threads from 256 functions on, with the same
  diagnostics and facts; `RAVUM_JOBS` and memory limits apply.
- The files of a package are parsed on up to 8 threads when there is at least
  64 KiB of source. File ids, node ids, diagnostics and limits are unchanged.
  `RAVUM_JOBS` bounds the threads (`1` starts none); none is started under a
  memory limit (`ulimit -v` or `-d`, Linux), where they made `check` abort.
  Reference package: `benchmarks/check-100k/`.
- `build`, `run` and `test` give `rustc` one file per module instead of one
  large file: about half the time on a 260-module, 98,000-line project, no
  measured change on small ones. `.ravum/gen/main.rs` and `--emit-rust` are
  unchanged; `rustc` messages name `gen/rvm_root/m<n>.rs`.
- **Breaking** (DEC-1229-1, G-5.12): in a constant, an `i128`/`u128` `<<` that
  loses bits is now `E-TYP-CONST`, as for smaller widths. Run time is unchanged.
- `watch` keeps only the last 5 `.ravum/build/` directories its session created,
  plus the running and rollback ones (DEC-1227-4).

### Security
- `ravum-daemon` refuses a request line longer than 16 MiB (DEC-1226-2).

### Added
- `test` ends, with the failure message and line, when a thread of a test
  panics (it could wait forever, with or without `--profile det`), and fails
  a test whose unjoined thread panicked (it passed). In a failing test a
  thread may then run until the end of the test process (DEC-1230-1).
  `watch --reload` is unchanged.
- `W-CONC-DROPPED-HANDLE` (DIAG-1.12, DEC-1229-3): a warning for a
  `JoinHandle` dropped as soon as it is made (`thread::spawn(..);`, or bound by
  the last statement of a loop body), which makes the code run in series.
- `examples/kv-server`: a server with state, a fixed pool of threads and
  channels.
- `W-TYP-CERTAIN-PANIC` (DIAG-1.11, DEC-1229-2): a warning, on by default, for
  an operation on constants that always panics (division by zero, overflow,
  array index out of bounds, false `requires`). Nothing is refused and no exit
  code changes; `lint --deny` can fail on it. `check --facts --json` gives the
  same findings in structured form.
- An unknown variable, function, type, variant, field or method gets a note
  naming the one similar name usable there, when there is exactly one.
  Ownership diagnostics are now in English.
- `.to_string()` on `str` and `String` (effect `alloc`); `expr;` discards a
  value that cannot hold an error; `let _ = expr;` as in Rust (DEC-1227-3).
- Experimental, off by default (RFC-JIT-HEAP-STATE, `PROPOSED`):
  `HotEngine::start_experimental_heap_state` lets a JIT `HostCall` `State`
  keep `String`/`Vec` across calls, hot swaps and migrations.
- LSP: `publishDiagnostics` carries the `version` of an open document (published
  again for each analysed version) and positioned notes as
  `relatedInformation`.
- `net::connect_timeout`, `net::connect_timeout_async` and `net::set_timeout`;
  an expired connection is unusable (STD-17.10 to STD-17.12, DEC-1225-11).

### Changed
- **Breaking** (DEC-1227-1, HR-1.10, HR-1.11): `watch --reload` loses no event.
  A failing event is kept and replayed after a fix (its external effects may
  repeat), a dead module is restarted with its state, Ctrl+C drains the queue
  and a second one forces the exit (SIGHUP and SIGQUIT force it at once).
  Program output can no longer be taken for a module reply, and a closed or
  unread standard output no longer kills or blocks the host. The host exits
  with a non-zero code when events are left unprocessed, an input line is
  rejected or output is not delivered.
- Diagnostic output is bounded and says what it left out: the per-file budget
  marker (`E-PARSE-TOO-LARGE`) gives the number of diagnostics not reported, a
  message or note is cut at 1000 characters, a diagnostic keeps 20 notes, the
  text output shows at most 200 characters of a source line, a daemon report
  holds 100 diagnostics plus a `diagnostics-omitted` note, and `ravum check`
  prints at most 100. Errors are kept before warnings, and the number of each
  left out is given (`docs/guide/DIAGNOSTIC-BOUNDS.md`).
- Fewer repeated parse errors: one per position, none induced by an
  unterminated string.
- `E-EFF-UNDECLARED` names the missing effects in its message; SARIF messages
  carry the notes; the LSP orders and deduplicates like the CLI.
- Fixed: the language server stopped on a body that is not JSON; it now answers
  `-32700` and keeps serving.
- Fixed: the daemon could panic when cutting a long compiler output inside a
  multi-byte character.
- `tools/unsafe_audit.py` checks every Rust file against a counted registry in
  `UNSAFE-INVENTORY.md`; a new unlisted `unsafe` site fails CI in any crate.
- Fixed: the language server buffered an endless header line without limit; it
  is now refused after 8 KiB.
- Fixed: `watch --backend jit` could attribute the `check --dsp-block` warnings
  of a just-saved edit to the version that was already active.
- Lowering to IR no longer scans every call of the program once per function:
  it was quadratic (about 250 ms to 50 ms for 7 200 functions, indicative).
- Fixed: `watch --backend jit` kept no incremental check state after a syntax
  or load error, so the next save checked everything again.
- Fixed: tuples wider than `std` or the reload prelude handle were accepted by
  `check` and then failed in `rustc`: 13 or more elements inside a struct or
  enum (`build`), 7 or more elements in a reload `State` (`watch --reload`).
- Fixed: the JIT refused a host entry whose `State` holds run-heap handles
  with "changed signature". It now says what is refused and why
  (`Refusal::HeapState`, new code `E-HR-STATE-HEAP`).
- Fixed: LSP diagnostics of a file that is not open were never cleared, even
  once fixed on disk or removed from the package.
- Incremental check of a package (`watch`, language server) re-checks less
  after common edits: bodies that use a prelude type (`Map`, `Error`, ...) are
  no longer checked again on every change; correcting a rejected edit starts
  from the last accepted version instead of checking everything; an edit of
  comments or layout only keeps the bodies of the edited file. The result is
  unchanged: same diagnostics and facts as a full check.
- Fixed: the incremental check could accept a program a full check refuses
  (double move, wrong effects of `clone`) after a type changed that a body
  reaches through another item without naming it.
- JIT real-time fuel is charged by size (DEC-1225-10): IR instructions at each
  function entry and loop back-edge, so large array copies are paid for, and
  costly operations (float `%`, 128-bit division, libm, ...) weigh more than
  one instruction.
  `RT_FUEL` goes from 100 000 checks to 1 000 000 instructions, and
  `set_fuel_budget` takes instructions. **Breaking** for hosts that set their
  own budget and for entries doing more than that per call.
- AddressSanitizer runs on the IR and JIT tests (`asan` workflow: scheduled and
  on changes to those crates). Every `unsafe` block of `ravum-lang-jit` states
  its safety argument (`clippy::undocumented_unsafe_blocks` is denied).
- Fixed: the JIT panicked (`TryFromIntError`, seen under AddressSanitizer) when
  a program with threads got two code allocations more than 2 GiB apart.
- `watch --backend jit` on a DSP block prints what `check --dsp-block` would
  refuse as warnings; the version still runs.
- `http::get` / `post` (and async forms) give up after a fixed 30 s (STD-19.9).
- Profile `rt` refuses recursion, types that hold themselves and calls it cannot
  resolve (`E-RT-RECURSION`), and a call chain whose estimated stack passes
  256 KiB (`E-RT-STACK`). Loop termination stays the host's responsibility.
  **Breaking** for `rt` code that relied on either.
- `net::read_line` / `read_exact` (and their async forms) return `Err` past
  16 MiB, on all three engines (STD-17.9).
- DSP `init` and `migrate` are checked for recursion and a 4 MiB stack bound
  (`E-RT-RECURSION`, `E-RT-STACK`, EFF-4.15); `ravum-patch-host` runs them on a
  thread sized for it.
- `ravum-patch-host` accepts a DSP state of up to 4 MiB (was 64 KiB).
- **Breaking**: `io::read_line` returns `Err("unexpected end of input")` when
  the input has ended, as STD-2.8 says, instead of `Ok("")`.
- `io::read_line` returns `Err` past a 16 MiB line, and `fs::read_to_string`
  past a 256 MiB file, on all three engines (STD-2.10, STD-3.7).
  `watch --reload` ends its event stream on such a line (HR-2.4).
- **Breaking** (DEC-1226-1, HR-1.9): a live state migration loses no update.
  The JIT now runs `migrate` on the runner at its safepoint, within its fuel
  budget (`PollEvent { adopted, migrated, refused }`; `collect_migration_if` is
  gone; `MAX_SNAPSHOT_WORDS` is `MAX_MIGRATION_WORDS`; session logs are
  `ravum-hot-session-2`). A migrated version is no longer rolled back to the
  older schema once a call of it has succeeded. An update is refused while a
  migration is not adopted yet, and so is a `migrate` that is recursive or
  needs more than 256 KiB of stack on a real-time entry
  (`MIGRATE_RT_STACK_LIMIT`).
- **Breaking**: `ravum-patch-host` refuses a live migration
  (`LiveStateMigrationRefused`); migrate with the device stopped
  (`OpaqueRunner::into_block`, `OpaqueBlock::replace`). `OpaqueUpdate`,
  `finish_migration`, `cancel_migration`, `StateUpdateInFlight` and
  `StateTooLargeForLiveMigration` are removed.

### Security
- `ravum-daemon` starts `rustc` with an allow-list of environment variables, so
  `env!` no longer reads the daemon's secrets. On Linux, Landlock limits the
  files `rustc` can open to its toolchain, system libraries, the unit and its
  externs. The startup line reports what is enforced (`sandbox`), and
  `--require-sandbox` refuses to start without it. macOS and Windows are not
  filesystem-sandboxed. Cached verdicts of earlier versions are recomputed.
  **Breaking** for units reading outside their sources or needing other
  variables, and for code building `DaemonConfig` or `DriverOptions` literally.
- `ravum-daemon --listen` accepts loopback addresses only, and every connection
  starts with `{"cmd":"auth","token":…}`, using the token of the `listening`
  line. **Breaking** for TCP clients.
- The daemon accepts only allow-listed build flags (lint levels, `--cfg`,
  `--check-cfg`, `--cap-lints`, a few `-C` keys, a `--target` triple).
  **Breaking** for callers passing other flags.
- `ravum-lang` ignores a project's `rust-toolchain(.toml)` and `rustup`
  per-directory overrides: choose a compiler with `rustup default`,
  `RUSTUP_TOOLCHAIN` or `RAVUM_RUSTC`.
- Temporary files are created exclusively under random names, and linked
  directories under `.ravum/` are refused.
- The VS Code extension no longer starts a `ravum-lang` found in the opened
  folder; its server settings are machine-scoped.
- `http::get` / `http::post` return `Err` for a URL with control characters.
- Control characters of a file name no longer reach the generated Rust.

### Known issues
- `run --profile det --record` never terminates when one thread blocks in a
  network call that another thread must satisfy (for example the
  `http-loopback-server` conformance case): the blocking call keeps the
  deterministic turn. Not fixed: it needs an owner decision
  (`docs/archive/reports/DET-RECORD-NET-HANG-2026-12-22.md`).

### Fixed
- `fmt`: a generic return type stays glued before `effects`, `requires` or
  `ensures` (`Result<(), Error>`); line breaks written inside a `fn` signature
  are kept (layout choice, no new normative rule); `.. =` is no longer merged
  into `..=`.
- Profile `rt` accepted programs that panic with `index out of bounds`. The
  bounded-loop rule compared names, so a `match` arm binding named like the
  loop variable (or like the measured slice), and a `for mut i` variable
  changed through `&mut i`, kept the proof. The index and the slice must now be
  the loop's own bindings, never assigned or borrowed `&mut` in the body
  (RFC-RT-TRAPS-1 rule unchanged).
- An incremental check could miss `E-TYP-RECURSIVE` (endless generic
  instantiation) when an unchanged body took part in the cycle.
- `ravum-daemon` starts `rustc` outside its current directory, so a project's
  `rust-toolchain(.toml)` no longer chooses the compiler.
- LSP rename refuses a new name already used in an edited file (duplicate,
  shadowing, capture).
- A generic function can no longer send a reference or a `Future` through a
  channel (STD-18.1).
- The array byte limit counts the fields of named types, and comparing through
  a reference (`*r == "a"`) is no longer refused as a move.
- Diagnostics of a file in the current directory show `u.rv`, not `.u.rv`.
- The HTTP parser rejects a message with several `Content-Length` headers.
- The JIT scheduler accessors borrow the call context instead of returning
  unbounded references.
- `lint --deny` with an unknown warning code is a usage error instead of a
  silent success.
- `check` refuses `-(-2147483648)` and its other widths (TYP-13.10) and arrays of
  more than 2 147 483 647 bytes (TYP-5.9); both used to fail only at run time.
  The `somme` example of the types specification is corrected (TYP-13.4).
- Profile `rt` accepted builtins that can panic or allocate: integer `abs`,
  `math::sum_i64` and `Arena::remove` are now `E-EFF-PROFILE` (EFF-4.12).
- The checker no longer takes exponential time or memory on doubling tuple
  types, wide struct chains under `clone()`, or crafted `match` arms. Types of
  more than 1000 components are refused (`E-TYP-SIZE`, TYP-1.8); a `match`
  whose coverage cannot be decided within a work bound needs a `_` arm.
- `clone()` was accepted on `W<W<TcpStream>>` (a resource behind a repeated
  generic struct).
- Views (`as_str`, `as_slice`, `Map`/`Arena` access) keep their loan while their
  value is used, and an index expression can no longer modify the base it
  indexes (OWN-3.18, OWN-3.19). `check` accepted these; the generated Rust did
  not compile. `v[v.len() - 1] = e` on a `Vec` is now refused by `check`.
- IR interpreter and JIT: an operation whose result would pass the heap limit
  (`replace`, `join`, `split`, `chars`, clones, case conversions) faults
  `heap limit` before building it instead of aborting the process.
- Hot swap: a version rolled back after a trap can no longer become current
  again. Without another version to return to, the running one stays.
- `watch --backend jit --entry process_sample` drives the DSP block instead of
  panicking; an entry with other parameters is refused.
- `build --emit dsp-block` on a library package produces a `cdylib`, not an
  `rlib` under the same name.
- A non-UTF-8 program argument panics with `non-UTF-8 argument` (STD-4.2).
  `ravum-lang` no longer panics on a non-UTF-8 argument or when its output
  cannot be written.
- `run --profile det --record` writes a journal for a program with no input.
- `help` with an unknown command name is a usage error (exit 2).
- The IR interpreter and the JIT free heap values during a run (DEC-1224-2): a
  loop allocating one `String` or `Vec` per iteration now stays at a few MiB
  instead of growing until `fault: heap limit`
  (`docs/rfc/RFC-IR-HEAP-RECLAIM.md`). An application `Host` must now
  implement `retained_words`.
- The JIT's `io::print` of an invalid string handle now stops with a fault
  instead of printing nothing.

### Added
- The IR interpreter and the JIT lower `i128`/`u128` in heap containers:
  `Vec` (and borrowed slices of it), `Map` keys and values, `Arena`, and
  aggregates holding them (IR `ravum-ir-1.29`: new operation `WideKey`, map
  kinds 3 and 4). A 128-bit element is stored like an aggregate, one word vector
  per element, so it uses more of the run heap limit than a 64-bit one.
- A DSP or hot-swapped `State` may hold `i128`/`u128`: the host buffers are
  16-byte aligned, including across `migrate`.
- The IR interpreter and the JIT lower methods and associated functions of
  generic `impl<T>` blocks, as the published build does.
- The IR interpreter and the JIT lower host handles held by structs, enums,
  tuples, arrays, `Option` and `Result`, and by `Vec` (`push`, `pop`, `len`,
  `for`), dropping each one exactly once (DEC-1220-1). Such a struct can be
  moved to a thread like a tuple. Still refused by name: a handle moved out of a
  field or element, a match arm taking only some handles, putting a handle in a
  `Map`, an `Arena` or a `Vec` of aggregates, other container methods, and an
  early exit while a handle is between owners (including `break`/`?` out of a
  `for` that consumes a vector of handles).

### Changed
- Published programs run `main`, tests and `thread::spawn` workers on a
  256 MiB stack on 64-bit hosts (address space reserved, pages committed as
  used; platform default if the reservation is refused). Recursion, `clone`
  and drop of a 200000-level structure aborted with a stack overflow and now
  finish. No depth limit is added: an exhausted stack still aborts with
  "has overflowed its stack" (now after about 265 MB of memory for plain
  recursion, more with deep data). Unchanged: programs with `extern "C"`
  blocks keep the OS main thread, `watch --reload`, DSP libraries, wasm and
  32-bit targets, and the 512-call limit of the IR interpreter and JIT.
- DEC-1223-2: a `loop` without a `break` of its own has type `!` and is accepted
  wherever a value is expected (for example one left only through `return`).
  Loops with `break`, `while` and `for` keep type `()`.

### Fixed
- A channel whose element type is inferred from a later `send` now refuses an
  `Arena` or a `NodeId`, as the annotated form does (STD-21.13, STD-22.7).
- A channel whose element type is a reference inferred from a later `send` is
  refused (`E-CONC-NOT-TRANSFERABLE`, CONC-4.1), like the annotated form;
  `check` accepted it and `build` could fail (E0597).
- `check` refuses generic recursion with ever larger type arguments
  (`fn f<T>(x: T) { f(Some(x)) }`, TYP-11.8) with `E-TYP-RECURSIVE`; `rustc`
  hit its recursion limit when such a function was instantiated. Such a
  function that nothing called used to build and is now refused too.
- `break`/`continue` in a `while` condition (it targets the enclosing loop) passed
  `check` and failed `build` (E0590); the generated Rust now labels that loop.
- A generic struct field instantiated with a `Copy` type (`c.value` with
  `c: C<bool>`) is `Copy` for the ownership check: reading it in `if`, `while`,
  `match`, `&&`, `||`, `!` or a `let` passed `check` and failed `build`, and
  reading it twice was wrongly refused (`E-OWN-DOUBLE-MOVE`).
- `run --profile det --record` no longer hangs on multithreaded network
  programs (DEC-1223-1): blocking `net`/`http` calls release the turn and the
  journal records which thread resumes when. New journal format
  `ravum-rvlog-2`; `ravum-rvlog-1` journals are refused (exit 2), record them
  again. `*_async` network operations are refused under `--record`/`--replay`
  while several threads run. DET-4, DET-13 and DET-15 amended.
- DEC-1223-5: `check` refuses infinitely expanding recursive types
  (`struct N<T> { kids: Vec<N<Vec<T>>> }`, also mutual and through enums) with
  `E-TYP-RECURSIVE`; `rustc` rejected them before (E0320).
- DEC-1223-4: `check` refuses a `Future`, directly or nested, as a
  `thread::spawn` parameter or result and as a channel element
  (`E-CONC-NOT-TRANSFERABLE`). `rustc` rejected the `spawn` forms (`Send`); a
  channel of futures used on one thread used to build and is now refused.
- `watch --backend jit` reports `no version active` on a first rejected load
  and reserves `previous version kept` for an existing session.
- Generic calls share inferred types across arguments and the result. An
  unconstrained `Tag<T>` now reports `E-TYP-AMBIGUOUS` instead of leaking the
  callee's type parameter into generated Rust (E0425).
- IR: an unhandled `Err` from `main` ends the run with exit code 1 in the
  interpreter and the JIT, as published (it printed `error: …` and returned
  normally). `watch --backend jit` now shows `main() -> exit 1`.
- IR: a call of type `!` coerces to any type (`let x: i32 = stop();` failed to
  lower with an internal `mistyped copy`).
- Published programs word their arithmetic panics as the spec does:
  `division by zero`, `remainder by zero`, `shift out of range` (EXPR-3.2,
  core-machine §5) instead of rustc's texts. A program's own `panic` message
  is unchanged.
- `watch --backend jit` loads a package that declares dependencies as a
  package even with a single source file (also when the dependency is added
  during the session), so dependency edits are recompiled.
- `watch --backend jit` no longer refuses the first load of a multi-module
  package with "source changed during compilation".
- An unknown `--entry` is reported as such instead of an internal lowering
  error, and `help watch` lists `--reload`, `--backend jit` and `--entry`.
- Getting-started guide and spec examples: threads, network and `async` are no
  longer described as refused; examples that did not compile were corrected.
- A generic function (or a function of a generic `impl`) with a type parameter
  that no parameter or result type names (`fn g<T>() -> i64`) now builds as
  `check` says, in the publication, the interpreter and the JIT: no `rustc`
  E0282.
- `clone` of a recursive type (`struct N { kids: Vec<N> }`, through a
  `Vec`, `Map` or `Arena`) no longer overflows the stack of `watch --backend
  jit` and of the IR interpreter: each recursive type is cloned by a function
  of its own. A structure deeper than the 512-call limit is the fault
  `call depth limit` there; a generic type that nests a new instance of itself
  at every level is refused by name.
- A struct or enum with a type parameter no field holds (unused, used only
  recursively, or only through `Handle<T>`) now builds as `check` says: no
  `rustc` E0392, and `Copy` and `clone` no longer depend on that argument.
- A struct or enum holding a runtime handle (`Sender`, `Receiver`, `Channel`,
  `JoinHandle`, `TcpListener`, `TcpStream`, `HttpRequest`, `HttpResponse`,
  `Future`), at any depth, now builds: its Rust type derives no `Debug`,
  `Clone` or `PartialEq`. `check` had accepted it and `rustc` rejected it.
- `watch --backend jit` withdraws a published candidate (`HotEngine::withdraw`)
  when a source or path dependency changes before the runner adopts it,
  instead of adopting code built from a superseded text.
- Loopback TCP reads in the development host distinguish pending bytes and
  connection close from a single-threaded deadlock, including on delayed
  delivery. A live local peer with no outstanding bytes still faults.

### Added
- The IR and the JIT accept a program that declares `extern "C"` functions
  without calling them (`CHandle`, `ffi::null`, `ffi::is_null`), lot 1 of
  RFC-IR-NATIVE-HOST (167/167 lowered run-pass cases agree on the three
  engines; 3 refused). No native code runs: a reachable extern call is still
  refused, by name (D1a), and a `State` holding a `CHandle` stays refused.
- The IR runs threads with blocking `std::net`/`std::http`: a socket that is
  not ready gives the turn away, and a round where nothing moves sleeps
  instead of spending the step budget (160/163; only `extern` is refused).
  Socket deadlocks between threads end on the budget, not with a diagnosis.
- IR channels carry scalars of at most 64 bits, `String` and arena
  `Handle`s, and a thread can take a tuple holding channel ends (159/163).
  Assigning a host handle, previously lowered into a runtime fault, is now
  refused.
- Hot swap accepts modules that use threads or tasks when the entry takes no
  argument (`watch --backend jit`): a new version is adopted between two runs,
  when no fiber holds a stack (IRS-6, subset). Real-time and UI entries still
  refuse them by name; adoption during a run is not supported. Spawn targets
  are tracked by stable slot, so a renamed target is recompiled.
- IR 1.26 runs `task::block_on`, `task::spawn`, `task::yield_now` and
  `.await` of an `async fn` with the publication's FIFO order in the
  interpreter and the JIT. Standard host v6 adds directly awaited TCP and
  HTTP operations. IR 1.27 adds `task::timeout` on a virtual clock: a cancelled future releases its handles. Stored futures are refused by name.
- IR 1.25 and standard host v5 run `thread::spawn`/`join` and `i64` channels
  between threads under the deterministic scheduler: for a seed, the
  interpreter and the JIT print the same bytes as `run --profile det`
  (151/163). Aggregate values across threads and threads with blocking
  sockets are refused by name. T14/T15 stay `PARTIAL`.
- IR 1.24 and standard host v4 support blocking HTTP request parsing,
  request accessors and responses. The interpreter and JIT share the
  publication parser and preserve the v3 operation indices. The blocking
  `http::get`/`http::post` client is shared too; a request to a listener of
  the same single-threaded run faults as a deadlock (147/163).
- IR: match arms can own temporary host handles and move them into local
  bindings. Scope exits release live owners in reverse declaration order.
- IR slice support for `Vec::as_slice()` keeps the borrowed vector handle
  shared across function calls; `slice::len`, `slice::is_empty` and indexing
  use the existing checked heap operations in the interpreter and JIT. T14
  census: 143/163 → 145/163.
- Fixed arrays now pass to borrowed slice parameters without copying.
  Specialization preserves array bounds through calls, including the offline
  DSP example (146/163). T14/T15 stay `PARTIAL`.
- IR v1.23 adds typed opaque host handles for `std::sync` channels and
  blocking TCP, backed by generation-checked host slots that are not
  reindexed. The interpreter and JIT reject absent hosts, real-time calls,
  forged/released or wrong-kind handles, and waits that cannot complete in
  the single-threaded IR. `Future` and `std::thread::spawn` remain refused by
  name. Local census at `609cdc4`: 141/163 lowered; after this change:
  143/163 on the same corpus. T14 and T15 remain `PARTIAL`.
### Performance
- `ravum-lang-incr` package check: the incremental path is no longer slower
  than a full re-check. Unchanged files reuse their previous fingerprint
  instead of being fingerprinted again, and `Facts::merge_reused` tests node
  membership by binary search over merged reused ranges instead of a linear
  scan per node (quadratic). 36k lines: `check_package` p50 653 → 71 ms,
  LSP `didChange` p95 753 → 167 ms; 5k: 75.6 → 46.2 ms. Equivalence oracles
  unchanged and green. Report `docs/archive/reports/P0A-INCR-OVERHEAD-2026-12-20.md`.

### Added
- A deterministic, bounded random `.rv` multi-module pruning oracle for the
  CLI: it blanks rejected source lines, then compares rustc, the IR interpreter
  and JIT, tracking engine refusals separately from crashes and divergences.
  Six fixed seeds run as a CI smoke; the 2,000-program campaign remains an
  explicit local measurement and does not claim exhaustive conformance.
- T10 coverage tests pin the loader's public crate/native kind names and the
  code generator's directional, closed FFI type classification, including
  rejected return/parameter combinations and non-ABI-safe types.
- Agent skill `skills/ravum/`: `SKILL.md` documents the source → diagnostic →
  correction loop for Core 1.0, and `references/errors.md` is a generated
  **Vu / Cause / Écrire** table (18 rows) built by `tools/gen_error_table.py`
  from the canonical registry `spec/language/diagnostics.md` §3 and the curated
  fixes `references/error_fixes.json`. Every row carries a `seen.rv` that must
  emit its code and a `write.rv` that must pass `check` with zero diagnostics,
  compiled by `crates/ravum-lang-cli/tests/skill_error_examples.rs`. Freshness
  is enforced in CI: `tools/tests/test_error_table.py` (gate-contracts job)
  fails when the committed table drifts from the registry, and
  `python tools/gen_error_table.py --check` does the same locally.
- `ravum-lang build` publishes a **build verdict** `<artifact>.verdict.json`
  (`schema_version` 1) next to the manifest, written atomically: build
  identity, toolchain, backend, effect profile, `extern` functions as
  *unverified assumptions*, `unsafe` sites, and `requires`/`ensures`/
  `invariant` contracts as `runtime-checked`. Deterministic (no timestamp,
  relative paths); the status is never `proved`. See
  `docs/guide/BUILD-VERDICT.md`.
- P0-A language latency bench: `ravum-lang-lsp` example `edit_latency` and
  `scripts/lang-edit-latency.sh` measure p50/p95 of a function-body edit via
  the incremental session, a full re-check and the in-process LSP `didChange`
  on generated 1k/5k/36k-line packages, with the D8 load criterion. Report
  `docs/archive/reports/P0A-LANG-TIMINGS-2026-12-20.md`: P0-A (< 50 ms p95) is met at
  1k lines only; the incremental checker is slower than a full re-check.
- IR v1.17 lowers `assert(cond)` to a **located trap**
  (`TrapLocated`, UI-D29): the IR carries the Ravum `file:line:col` of the
  call, so the publication, the interpreter and the JIT print the identical
  STD-8.1 text `panic: assertion failed: file:line:col` — never the backend's
  own locations. The publication's `assert`/`assert_eq` prelude now prints the
  spec text too (`left = …, right = …` for `assert_eq`), which also corrects a
  long-standing spec/implementation divergence the tests had frozen.
  Recensement: 126/162.
- IR v1.16 implements the `std::ui` **registry v2** (UI-D26): `style.prop` 9..=24
  (border, radius, opacity, shadow, stacking, visibility, alignment, text
  options, cursor tint) on `ui::emit_style`, `ui::emit_style_u32` for RGBA
  colours (props 6..=8), `ui::emit_style3` for 2D transforms (22..=24) and
  `ui::emit_cursor`. The snapshot header becomes `ui-events-v2`; publication,
  interpreter and JIT share the same validation and produce byte-identical
  streams, with malformed IR and out-of-registry properties refused.
- IR v1.15 makes host-owned state safe to erase: each function records which
  `Ptr` parameter (if any) is the checked `State`, which pointer is the
  `migrate` source, whether the hidden result is a `State`, and
  `StateInfo` records whether the state holds a run-heap handle. The
  development JIT now refuses a host entry whose pointer is not proven to be
  `State`, refuses a `State` that keeps heap handles across calls, and keeps a
  published migration's state buffers when a newer version replaces it before
  adoption. Both previously ran with the wrong ABI or a dangling allocation.
- IR v1.14 adds the PROPOSED `std::ui` event stream (`NodeId`, `ui::node`,
  `ui::retire`, `ui::emit_*`, `ui::snapshot`) to the publication backend,
  interpreter and development JIT. The queue is bounded and generational,
  snapshots are deterministic, malformed IR is refused, and UI commands are
  forbidden under the real-time profile (UI-D22–UI-D25).
- IR v1.11 adds `String::replace` / `str::replace` to the interpreter and
  development JIT, including overlapping, empty and Unicode patterns, with
  malformed-IR and real-time refusals.
- IR v1.10 and the development JIT support exact `i128`/`u128` scalars,
  parameters, returns, references, fixed aggregates, checked/wrapping/
  saturating arithmetic, shifts, casts and printing. Wide heap-container
  words remain explicitly refused rather than truncated; differential and
  rustc-path oracles cover the new boundary cases.
- `packages/sqlite` builds on Windows with MSVC (`tools/build_sqlite_native.py`,
  `vswhere` + `vcvars64.bat`, `/Brepro`); the SQLite and HTTP + SQLite
  end-to-end tests run on Windows CI.
- Asynchronous TCP: `net::accept_async`, `net::connect_async`,
  `net::read_line_async`, `net::write_str_async` (CONC-6.7). They share the
  socket instead of borrowing it, never block the executor, and read the same
  buffer as the blocking functions (RFC-E11-CONCURRENCY phase 2b).
- `async fn`, `expr.await` and `std::task` (`block_on`, `spawn`,
  `yield_now`): a single-threaded FIFO executor in the runtime prelude, the
  `async` effect, `Future<T>`, and the codes `E-CONC-AWAIT-OUTSIDE` and
  `E-CONC-REF-ACROSS-AWAIT` (RFC-E11-CONCURRENCY phase 2a, D-19-9, F-STD-039).
  **Breaking:** `await` is now a reserved keyword.
- ThreadSanitizer as a blocking workflow (`.github/workflows/tsan.yml`,
  `tools/tsan_run.py`): every concurrent `run-pass` case is built with
  `-Zsanitizer=thread` and run 10 times, with a positive control that must be
  reported; replaces the disabled `NOT_APPLICABLE` job (RFC-E11-CONCURRENCY §5).
- `ravum-lang build --emit dsp-block`: a `.rv` DSP block built as a `cdylib`
  for the block host (DSP ABI 2, unchanged), checked under the `rt` profile
  from `process_sample`, exporting its state schema digest
  (`ravum_state_schema`) that the host checks with
  `ExpectedAbi::dsp_with_state_schema()` (RFC-E11-DSP-BLOCK, F-META-034).
  `check --dsp-block`; codes `E-DSP-ENTRY`, `E-DSP-STATE-TYPE`.
- `ravum-lang watch --reload`: hot reload with state preservation
  (RFC-E11-HOT-RELOAD, D-19-5, `spec/language/reload.md`, F-META-033). A
  program declares `State`, `init`, `step` and optionally `migrate`; each stdin
  line is one event. A swap happens only between two events, a changed state
  schema is refused unless `migrate` takes it, a panic in `step` reverts to the
  previous module and replays the event, a broken build changes nothing. Each
  module is a separate process; the state crosses a swap as canonical text.
  `ravum-lang check --reload` checks the contract (`E-HR-ENTRY`,
  `E-HR-STATE-TYPE`, `E-HR-STATE-RESOURCE`).
- `std::http`: HTTP/1.1 in clear text over `std::net`, server side
  (`read_request`, accessors, `respond`) and client side (`get`, `post`), with
  fixed size limits; `https://` is an `Err` (no TLS). `packages/http-notes` is
  the HTTP + SQLite vertical for T9, run in a Unix test (RFC-E11-NET-HTTP §4,
  D-19-8, F-STD-038).
- `packages/sqlite`: SQLite 3.54.1 as a Ravum package (D-19-7) over a small C
  adapter, built from the amalgamation pinned through `Cargo.lock` by
  `tools/build_sqlite_native.py`; prepared-statement parameters only, every
  error an `Err`. `packages/sqlite-notes` runs in a Unix test. A dependency may
  now declare `[native]` for its own `extern` blocks (MOD-5.20 revised).
- FFI boundary for native libraries (RFC-E11-SQLITE NAT-3.3): an opaque,
  `Copy` `CHandle` (`ffi::null`, `ffi::is_null`), `&str` parameters passed as
  pointer + length, and `Option<String>` returns copied from a C string
  (`None` when NULL or not UTF-8). ABI-3.4 is widened under D-19-4
  (F-FFI-004).
- Native libraries: a `[native]` manifest section pins a pre-built static or
  dynamic library by SHA-256; `extern "C" from "<name>"` links to it through
  `rustc -L native=`/`-l`; the digests enter the build identity; five new
  diagnostics (`E-MOD-NATIVE*`, `E-FFI-UNKNOWN-LIB`). First step of
  RFC-E11-SQLITE (D-19-4); no SQLite binding yet.
- `std::thread` and `std::sync`: `thread::spawn(function, argument)`, `join`,
  and channels (`channel`, `sender`, `clone_sender`, `receiver`, `send`,
  `recv`) over opaque prelude types; new `thread` effect; structural
  transferability (no reference crosses a thread) with `E-CONC-SPAWN-TARGET`
  and `E-CONC-NOT-TRANSFERABLE` (RFC-E11-CONCURRENCY phase 1, F-STD-037).
  `concurrency.md` is revised accordingly.
- `std::net`: blocking text TCP (`listen`, `local_port`, `accept`, `connect`,
  `read_line`, `read_exact`, `write_str`), opaque prelude types `TcpListener`
  and `TcpStream`; the `net` effect is now producible and is refused under the
  `pure` and `rt` profiles (RFC-E11-NET-HTTP, F-STD-036). `async` stays refused.
- Five `PROPOSED` RFCs for the widened 1.0 scope (D-18-2, step E11):
  concurrency, TCP/HTTP, SQLite, hot reload with state preservation, DSP
  block (`docs/rfc/RFC-E11-*.md`). Nothing is implemented yet.

- Reference interpreter of the pure core (`crates/ravum-core-machine`, `core-machine.md`): its own lexer, parser and evaluator, no dependency, a 59-program corpus covering obligations O1 to O10, and a differential test that builds and runs 54 of them with `ravum-lang` and compares the results (54 agree). FeatureId F-META-032; the F-META-006 coverage exemption is revoked, strict coverage is 236/236 with no exemption.

- Backend fidelity contract (T2, `abi.md`, `concurrency.md`): FeatureId F-META-031, three `run/*` cases (primitive bounds, left-to-right calls, no fused multiply-add or reassociation) and a test that no `rt` report claims certification.

- Edition contract (T2, `compatibility.md`): FeatureId F-META-030, two `cli/*` cases showing that `--version` and `spec_version` say draft, and a test that a changed source is rebuilt rather than served from an earlier build (COMPAT-4.5).

- Types and expressions contract (T2, `types.md`, `expressions.md`): FeatureIds F-TYP-028 and F-EXPR-019 and ten cases (one type per `if`, `as` limited, total, left-chained and identity; shift amounts, `i128` overflow, panic under `run` and `test`, no `catch_unwind`).

- Feature table contract (T2, `features.md`, `unsupported.md`): FeatureId F-META-029 and `tools/tests/test_feature_table.py`, which checks that every `unsupported` row has a listed code and a negative case, every cited code is registered, the `experimental` rows match FEAT-12.5 and no case expects an unregistered code. `unsupported.md` now lists Unicode identifiers (`E-UNSUPPORTED-IDENT`), which F-UNS-011 already refused.

- Ownership contract (T2, `ownership.md`): FeatureIds F-OWN-017 to F-OWN-019 and 13 `ownership/*` cases (moves through loops, branches, arguments and `match`; place mutability; phase order and the per-function budget). OWN-11.3 now names `E-OWN-LIMIT`, the code the compiler emits.

- Effects contract (T2, `effects.md`): FeatureId F-EFF-010 and five `effects/*` cases (unknown profile, inferred effects in JSON, no effect waiver, `String::new` is alloc, profile report).

- Standard library contract (T2, `stdlib.md`): FeatureIds F-STD-033 to F-STD-035 and 14 `types/std-*` cases. STD-12.6 no longer forbids the explicit integer forms that RFC-RT-TRAPS added; STD-12.7 lists them.

- Concurrency contract as of Core 1.0 (T2, `concurrency.md`): FeatureId F-META-028, five `unsupported/*` cases and an execution determinism test. It describes the state before the E11 concurrency RFC.
- Modules contract (T2, `modules.md`): FeatureIds F-MOD-014 to F-MOD-016 and 12 conformance cases (module file resolution, manifest and dependency graph, use of a dependency). MOD-8.5 now names `E-MOD-DUPLICATE`, as the registry does.

- ABI contract (T2, `abi.md`): FeatureIds F-META-024 to F-META-027 citing the existing backend audits and FFI cases, two cases on the emitted Rust file, and a test that refuses any `rustc_*` crate in `Cargo.lock` (ABI-2.7).

- Compatibility contract (T2, `compatibility.md`): FeatureIds F-META-019 to F-META-023, 6 conformance cases, `tests/compat_contract.rs` (digest follows a dependency path, an invalid lockfile is left untouched) and append-only snapshots of rule ids and feature ids. COMPAT-3.6 now names `W-DEPRECATED` and COMPAT-4.2 `E-MOD-DUPLICATE`, as the registry does.
- `run --json` (DIAG-8.1, D-18-5): one JSON object on stdout with the program's exit code, `summary.executed` and `summary.program_exit_code`; the program's own stdout goes to stderr.

- Diagnostics contract (T2, `diagnostics.md`): FeatureIds F-META-009 to F-META-017, 13 conformance cases, `tests/diagnostics_contract.rs` (byte-identical runs, per-phase order, no colour, no absolute path, one-line JSON) and an append-only snapshot of published diagnostic codes (`tools/diagnostic_codes.snapshot`).

- Core 1.0 DRAFT compiler and toolchain under `crates/ravum-lang-*`:
  `check`, `build`, `run`, `watch`, `test`, `fmt`, `lint`, `doc`, `cache`,
  `doctor` and an LSP 3.17 server.
- Declarative conformance corpus with a blocking `check => build` contract
  (`ravum-conformance run --verify-build`).
- Native Windows/Linux and `wasm32-wasip1` targets; a documented scalar C FFI.
- Experimental Rust platform crates (`ravum-*`), explicitly outside the Core 1.0
  promise.
- Supply-chain and governance guard-rails: blocking Clippy, `cargo-deny`,
  weekly Dependabot updates, `CODEOWNERS` and this changelog.
- `W-DEPRECATED` (DIAG-1.10): a use of a deprecated standard-library path is
  reported with its version and replacement and stays valid. The register is
  empty in Core 1.0.
- DIAG-1.9: a binding whose name starts with `_` is never reported unused.

### Fixed
- Hot swap: code of one state schema can no longer run on the state of another
  after a rollback or two queued migrations, and machine code still executing is
  no longer freed when a rollback races the editor's collection.
  `HotEngine::withdraw` takes back a version the runner has not adopted.
- `let s: &[T] = &array;` is refused with `E-OWN-REF-ESCAPE`, as
  `spec/language/types.md` Q-TYP-2 and F-TYP-009 require, instead of
  `E-TYP-MISMATCH` (the array view exists only as an argument or receiver).
  A view with another element type stays `E-TYP-MISMATCH`. Two new
  conformance cases.
- `ravum-lang fmt` keeps a `// comment` that follows code on the same line
  at the end of that line, instead of moving it to the next line, where it
  described the wrong code. Comments on their own line are unchanged.
- The safe wrapper of an `extern` function declared in a dependency is now
  called at its own module path; it was called at the crate root and the
  generated Rust did not compile.

- `mod Foo;` no longer resolves `src/foo.rv` on case-insensitive file systems (macOS, Windows): a module file must carry exactly the module's name, so the verdict no longer depends on the OS (MOD-2.6, MOD-1.6).
- Loader messages no longer contain absolute machine paths (DIAG-6.8, DIAG-7.5): `module `b` not found: neither `/tmp/…/src/b.rv` …` now reads `src/b.rv`, and a sibling dependency is shown as `../lib/…`. The rewrite is done once, when the diagnostics leave the loader, so it covers all of its ~60 messages.

- An operand already in error no longer produces a second `E-TYP-MISMATCH` through a binary operator (`y + 1` with `y` unknown reported `<error>`; DIAG-4.2).

- Lexer conformance to `lexical.md` (found by the T2 lexical cases): a lone
  `CR`, VT, FF, NEL, U+2028/U+2029 and C0 controls were accepted as blanks
  (now `E-UNSUPPORTED-TOKEN`); `"\xFF"` was accepted (now `E-LEX-ESCAPE`); a
  `\u{D800}` surrogate is `E-LEX-CHAR`; `b'x'`, `r#"…"#` and `1e_10` produced
  parse cascades or the wrong code; an unterminated `'a` was read as a
  lifetime; a malformed escape no longer adds a second diagnostic.
- Parser conformance to `grammar.md` (found by the T2 grammar cases): `pub
  impl` and `pub extern` were accepted (now `E-PARSE-EXPECTED`); a token that
  cannot start an item is `E-PARSE-EXPECTED`; a match guard is
  `E-UNSUPPORTED-TOKEN` and an empty arm `E-PARSE-EXPECTED`; an item nested in
  a function body, `-> {` and a refused `?` no longer produce cascades.
- Diagnostic columns counted UTF-8 bytes; they now count UTF-16 code units
  (DIAG-5.2, DIAG-5.6, LEX-9.3), in JSON and in `file:line:col`.

### Changed

- `core-machine.md` §5 (D-19-2): `MIN % -1` is a trap, like `MIN / -1`; it used to say `0`, which the backend never did.
- **Breaking (D-19-1):** a shift amount must be provably non-negative at compile time. An unsigned amount, or a constant of literals with a non-negative value, is accepted; any other signed amount, a variable included, is now `E-TYP-SHIFT` instead of compiling and panicking at run time. Applies to `<<`, `>>`, `<<=` and `>>=`.

- Array-element moves are lowered at each access instead of being hoisted by a
  planner. `MovePlanner` is removed; `rustc` now checks every access, so a
  checker/backend disagreement becomes a compile error rather than a stale
  value.
- `rust-version` now names the toolchain actually tested (`1.95.0`).
- The backend no longer re-derives ownership decisions (RFC-OWN-FACTS-2, steps
  C2–C5). The checker publishes `owned_position`, `consumed` and
  `binding_identity`; the emitter reads them, and its own copy/move classifier
  (`is_copy_type`, `is_owned_position`, `consumed_by_checker`) is removed.
  Generated Rust is byte-identical on the examples and the conformance corpus.

### Fixed
- The safe wrapper of an `extern` function declared in a dependency is now
  called at its own module path; it was called at the crate root and the
  generated Rust did not compile.

- `run/power-array-move-write-region-nested`: `check` accepted the program but
  `build` emitted a plain `a[0]`/`a[1]` and `rustc` rejected it with `E0508`.
  The case remains in the corpus and now passes.
- Two array parameters of one function are distinct bindings for the
  array-element lowering: moving `a[0]` no longer lowers reads of an unrelated
  parameter `b` as if `b` were partially moved.
- `OWN-5.11`/`OWN-5.12`: element re-initialisation and non-literal indexes are
  now expressed with rules the backend can preserve exactly.

### Security

- `cargo-deny` rejects unknown registries, unknown Git sources, duplicate
  dependency versions and licenses outside the approved set.
- The generated Rust keeps `#![forbid(unsafe_code)]`; the only audited `unsafe`
  is the scalar FFI wrapper.
