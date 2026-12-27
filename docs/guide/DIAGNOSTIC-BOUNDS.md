# Diagnostic output bounds

Descriptive page; the normative rules are in `spec/language/diagnostics.md`.
Nothing is left out without being counted.

| Where | Bound | What is said |
|---|---|---|
| `ravum-lang` (CLI, LSP), per file | 100 diagnostics; an error takes the place of a stored warning | `E-PARSE-TOO-LARGE`: `N more not reported (E errors, W warnings)` |
| One message or note | 1000 characters, the middle is cut | `... (N more characters) ...` |
| Notes of one diagnostic | 20 | `N more notes not shown` |
| Source line in text output | 200 characters around the position | `...` |
| `ravum check` text output (Rust line) | 100 lines, errors first | omitted errors and warnings; `--json` lists all |
| `ravum-daemon` report | 100 diagnostics, errors first; a message is cut at 4096 bytes | `diagnostics-omitted`: omitted errors and warnings |

When a file is over its budget, an error replaces a stored warning, which is
then counted with the omitted ones.

A message or note is cut only above 1064 characters.

There is no bound over all the files of a package.
