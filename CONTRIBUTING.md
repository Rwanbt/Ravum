# Contributing to Ravum

Ravum is a research project whose development has slowed down. Bug reports are
welcome. Please open an issue before writing a large change: it may not be
reviewed quickly, or at all.

## Reporting a bug

Include the commit, your system, the output of `ravum-lang doctor`, the smallest
program that shows the problem, and what you expected. A program that `check`
accepts and `build` refuses is always a bug.

For a security problem, follow [SECURITY.md](SECURITY.md) instead.

## Changing the code

1. Branch from `dev` and open the pull request against `dev`. `main` is only
   updated from `dev`.
2. Keep the change small. Add tests for the new behaviour **and** for what must
   be refused.
3. Run the checks below.
4. Add user-visible changes to [CHANGELOG.md](CHANGELOG.md).

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --jobs 2 -- -D warnings
cargo deny check
cargo test --workspace --all-targets -- --test-threads=2
cargo run -p ravum-conformance -- run --verify-build
python3 tools/check_links.py
```

`cargo deny` must be installed first: `cargo install cargo-deny`.

The `mvp` and `perf-guard` checks must pass before a merge into `dev`.

## Rules

- Do not delete, skip or weaken a test, a threshold or a contract to get a green
  result.
- Publish a measurement with its command, commit, machine and limits.
- A test is not a proof. Do not write `PROVED` for something that was tested.
- A change to the language rules in `spec/language/` needs the maintainer's
  agreement. Start with an [RFC](docs/rfc/README.md). Architecture decisions
  ([ADR](docs/adr/README.md)) are accepted by the maintainer only.
- The same rules apply to people and to AI agents. Agents must also read
  [AGENTS.md](AGENTS.md).

## License of contributions

Contributions are published under `MIT OR Apache-2.0`. You keep your rights, and
you must be allowed to publish what you send. Name any third-party content and
its license.
