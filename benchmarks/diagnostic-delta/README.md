# G6 — Diagnostic delta study (TESTED locally)

P0-A, ADR-040 (PROPOSED). Source b4edc12026a9a2c008fa79e55f4d82bd973c88b3,
Linux x86_64, Ryzen 7 2700, rustc 1.95.0 debug, Python 3.14.4.
From checkout root, with a fresh output directory:

```sh
export TMPDIR=/var/tmp CARGO_TARGET_DIR="$PWD/target"
lock="${MACHINE_LOCK:-$TMPDIR/ravum-bench.lock}"
flock -s "$lock" cargo build --locked -p ravum-lang-cli -j 3
flock -s "$lock" python3 -B benchmarks/diagnostic-delta/test_delta.py
flock -s "$lock" python3 -B benchmarks/diagnostic-delta/measure.py target/debug/ravum-lang target/study5
```

Public examples copied as standalone files (editing packages invalidates
their lockfiles). UTF-8 bytes: raw CLI stdout before and after, compact
after.diagnostics alone, compact delta including references and source hashes.
Median µs per validated comparison over nine batches of 1,000 on parsed
objects; excludes CLI, file I/O, source hashing and final serialization.

| Edit | Before | After | List | Delta | µs |
|---|---:|---:|---:|---:|---:|
| hello: replace print with unknown call |715|1307|678|507|62.12|
| hello: remove one of two identical calls |1645|1307|678|487|127.72|
| fib: prepend newline with two bad calls |1307|1307|680|446|99.41|
| fib: rename second bad call |1307|1306|679|471|101.73|
| fib: restore increment |1307|813|2|356|63.88|

The view saves 171–234 bytes against these nonempty lists by omitting
full spans and reusing prior messages. It costs 354 extra bytes against
an empty list. This is a navigation view, not lossless compression:
retrieving full output costs more. No model, token count, repair time,
attempt or suggestion evaluation.

## Reading a comparison

Each case keeps both sources and exact stdout. In delta.json, `full` and
`sources` are ordered before/after (relative paths and SHA-256 respectively).
Indices are zero-based in the corresponding full diagnostics array.
`new` indexes after, `not_observed` indexes before, pairs are [before, after].
`current` lists every after occurrence in order; `details` repeats messages
and notes for new and ambiguous findings. Follow `full` for spans and context.

Match exact file and non-location fields. Ignore only trailing same-file
` (file:line:column)` coordinates in notes for grouping (CLI json.rs).
This textual heuristic can conflate literal suffixes. A unique match with
changed primary or note coordinates is moved; repeated matches retain
both index lists as ambiguous. Shifting 50 identical ownership conflicts
by one line thus leaves all 50 visible with their original after notes.
Other text changes can yield a new and an unobserved finding.

Absence never establishes repair. `possible_masking` maps after error phases
to later unobserved phases in DIAG §4 order (e.g. parse → types), across
the target. This signals risk, not causality or actual execution order.
Even an empty map cannot establish coverage: sema/check.rs catches panics
on partial facts and can omit type checking results or later ownership,
effects and RT diagnostics without a JSON marker. Trust fresh local CLI
captures; v1 cannot authenticate freshness or detect silent omissions.

## Refused bounds (source above)

- Loader: E-LIMIT-FILE-SIZE (8 MiB inputs, 1 MiB lock), E-LIMIT-FILES
  (4096 package files or source ID capacity), E-MOD-PATH-ESCAPE
  (dependency graph/path depth 8).
- Syntax: E-PARSE-DEPTH (256), E-PARSE-TOO-LARGE (300,000 tokens,
  2,000,000 nodes or 100 diagnostics/file). Reject explicit clipping
  markers in messages and notes (diag.rs: 1000-character content budget
  plus marker room, 20 notes plus omission marker). Text rendering's
  200-character source excerpt bound does not apply to JSON.
- Sema: E-TYP-DEPTH (100), E-TYP-SIZE (1000 nodes), E-TYP-NONEXHAUSTIVE
  (coverage work budget 1,000,000), E-OWN-LIMIT (50 diagnostics/function,
  depth 1024 or fixpoint limit 16), E-RT-STACK (chain or instance limits).
  Shared codes such as E-TYP-NONEXHAUSTIVE, E-MOD-PATH-ESCAPE and E-RT-STACK
  are refused even for ordinary violations; messages are not contractual.

10 tests passed including real CLI captures (60 conflicts hit E-OWN-LIMIT,
lex/parse versus types); multi-file paths use synthetic package data.
11 temporary mutations detected: truncate current/details, drop ambiguous
details, bypass totals, three file-count checks, labels, status, limit
codes or note normalization. Set MACHINE_LOCK to the shared lock when applicable.
