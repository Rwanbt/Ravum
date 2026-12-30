# Known limitations

Ravum is an experimental **Core 1.0 DRAFT**. There is no tagged release, no
signed artifact, no external audit and no stability or production-readiness
claim. This list covers what a user of a small service is likely to hit; the
exact language surface is in
[`spec/language/unsupported.md`](spec/language/unsupported.md).

## Running a program

- **No signal handling.** `SIGTERM`, `SIGINT` and Ctrl-C kill the process at
  once. Stop a service with a stop file (`examples/stop-file`).
- **No directory listing.** A program cannot enumerate a directory, so a
  file-based service works on fixed file names.
- **No file lock.** Nothing prevents two instances from using the same data.
- `fs::write_atomic` protects against the process being killed. Power loss is
  not tested; directories are not synchronised on Windows. ACLs and extended
  attributes of a replaced file are not kept (STD-3.12, STD-3.18).
- `fs::read_to_string` needs valid UTF-8 and reads at most 256 MiB.
- `time::sleep_ms` blocks the thread, including the async executor.
- A panic in any thread ends the whole process.

## Network

- TCP text and HTTP/1.1 in clear only: no TLS (use a reverse proxy), no UDP, no
  raw bytes, no HTTP/2 or keep-alive.
- No default timeout on `connect`, `accept` or raw reads and writes; set one
  (STD-17.10).

## Language

- No closures, traits, shared mutable state (`Mutex`, `Arc`) or `format!`.
- No implicit `&mut T` to `&T` conversion: write `&*r` (TYP-6.8, TYP-13.1). The
  diagnostic does not suggest it.
- No package registry: dependencies are local paths.

## Tooling

- `ravum-lang fmt` rewrites a return type followed by `effects(..)`, for example
  `Result<(), Error>` becomes `Result < (), Error >`, and joins a long
  signature on one line. The result still compiles.
- `build` needs `rustc 1.95.0` on the machine. `watch --backend jit` is a
  development backend, not a release one.
- Editing a running program keeps its state only with `watch --reload` or the
  JIT backend, under their documented restrictions.
- Installation is from a source checkout (`scripts/install.sh`,
  `scripts/install.ps1`). The usable target is Linux x86-64; other platforms are
  listed in
  [`PLATFORMS-MATRIX.md`](docs/qualification/PLATFORMS-MATRIX.md).

## Not yet shown

- No long-running service has been observed for days without loss or memory
  growth (lot 10 of the
  [usable 0.1 plan](docs/roadmap/USABLE-0.1-PLAN.md)).
