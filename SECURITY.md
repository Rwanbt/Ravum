# Security policy

Ravum is experimental. There is no supported release, no response time promise
and no external audit.

## Reporting a vulnerability

Use [private vulnerability reporting](https://github.com/Rwanbt/Ravum/security/advisories/new)
on GitHub. Do not put exploits, secrets or personal data in a public issue.

## Before you use it

- **Opening an unknown project is not harmless.** A project cannot choose the
  toolchain or redirect the writes of `ravum-lang`, but `run`, `test` and `watch`
  execute its program, and `[native]` links its native code.
- **The Rust analysis daemon compiles what it receives.** On Linux with Landlock,
  `rustc` can open only its toolchain, the system libraries, the
  analysed unit and its dependencies. Older kernels may enforce this only partly. macOS, Windows and kernels without Landlock **do not isolate files**:
  read the `sandbox` field of the start line, or pass `--require-sandbox`.
  Network and resources are not restricted.
- **The user build cache trusts your account.** Any program running under the
  same account can alter later development builds or fake a cached test success. Release and CI builds do not
  use it.

Details: [threat model](docs/security/THREAT_MODEL.md).

A security fix must not disable a test, a check or a refusal.
