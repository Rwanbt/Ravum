//! Strict allow-list of the `rustc` flags a caller may add to an analysis.
//!
//! Only flags that change diagnostics or conditional compilation are accepted.
//! Anything that names a file, a directory, a tool or a loadable library is
//! refused, as is anything unknown: the daemon owns every input and output path.

use crate::error::{DaemonError, Result};

/// `(short, long)` lint-level options.
const LINT_OPTIONS: [(&str, &str); 4] = [
    ("-A", "--allow"),
    ("-W", "--warn"),
    ("-D", "--deny"),
    ("-F", "--forbid"),
];

/// `-C` keys that only tune how the unit is checked.
const CODEGEN_KEYS: [&str; 5] = [
    "debug-assertions",
    "debuginfo",
    "opt-level",
    "overflow-checks",
    "panic",
];

#[derive(Clone, Copy)]
enum Value {
    Lint,
    LintCap,
    Cfg,
    CheckCfg,
    Codegen,
    Target,
}

pub(crate) fn validate(flags: &[String]) -> Result<()> {
    let mut remaining = flags.iter();
    while let Some(flag) = remaining.next() {
        let accepted = match split(flag) {
            Some((kind, Some(value))) => is_valid(kind, value),
            Some((kind, None)) => remaining.next().is_some_and(|value| is_valid(kind, value)),
            None => false,
        };
        if !accepted {
            return Err(DaemonError::invalid(format!(
                "build flag {flag:?} is not in the daemon allow-list"
            )));
        }
    }
    Ok(())
}

/// The option kind of `flag` and its value when joined to it.
fn split(flag: &str) -> Option<(Value, Option<&str>)> {
    let long = [
        ("--cap-lints", Value::LintCap),
        ("--cfg", Value::Cfg),
        ("--check-cfg", Value::CheckCfg),
        ("--target", Value::Target),
    ]
    .into_iter()
    .chain(LINT_OPTIONS.iter().map(|(_, name)| (*name, Value::Lint)));
    for (name, kind) in long {
        if flag == name {
            return Some((kind, None));
        }
        if let Some(value) = flag
            .strip_prefix(name)
            .and_then(|rest| rest.strip_prefix('='))
        {
            return Some((kind, Some(value)));
        }
    }
    let short = LINT_OPTIONS
        .iter()
        .map(|(name, _)| (*name, Value::Lint))
        .chain([("-C", Value::Codegen)]);
    for (name, kind) in short {
        if let Some(value) = flag.strip_prefix(name) {
            return Some((kind, (!value.is_empty()).then_some(value)));
        }
    }
    None
}

fn is_valid(kind: Value, value: &str) -> bool {
    let word = |text: &str, extra: &str| {
        !text.is_empty()
            && text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || extra.contains(c))
    };
    match kind {
        Value::Lint => word(value, "-:"),
        Value::LintCap => matches!(value, "allow" | "warn" | "deny" | "forbid"),
        Value::Cfg => word(value.split('=').next().unwrap_or_default(), ""),
        Value::CheckCfg => value.starts_with("cfg("),
        Value::Codegen => value.split_once('=').is_some_and(|(key, setting)| {
            CODEGEN_KEYS.contains(&key) && setting.chars().all(|c| c.is_ascii_alphanumeric())
        }),
        // A built-in triple only: a path or `.json` file is a target spec to load.
        Value::Target => word(value, "-"),
    }
}
