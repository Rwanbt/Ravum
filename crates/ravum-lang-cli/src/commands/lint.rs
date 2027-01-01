//! `ravum-lang lint` — checker warnings with explicit `--deny CODE` promotion.
//!
//! Only documented checker warnings (`W-*`) are reported. This command does not
//! invent heuristic rules that the frontend does not implement.

use ravum_lang_sema::Profile;
use std::path::Path;

use crate::json;
use crate::pipeline::{self, Frontend};
use crate::util;

/// What `--deny` accepts: the warning codes of `spec/language/diagnostics.md`,
/// or every warning.
const DENIABLE: [&str; 7] = [
    "all",
    "warnings",
    "W-CONC-DROPPED-HANDLE",
    "W-DEPRECATED",
    "W-OWN-UNUSED-VARIABLE",
    "W-RES-UNUSED-IMPORT",
    "W-TYP-CERTAIN-PANIC",
];

pub fn run(path: &Path, deny: &[String], json_output: bool) -> i32 {
    // A misspelt code would otherwise deny nothing and report success.
    if let Some(unknown) = deny.iter().find(|code| !DENIABLE.contains(&code.as_str())) {
        eprintln!(
            "error: unknown warning code `{unknown}` for `--deny`; expected one of {}",
            DENIABLE.join(", ")
        );
        return util::EXIT_USAGE;
    }
    let frontend = pipeline::analyze(path, Profile::Core, false);
    let denied = count_denied(&frontend, deny);
    let exit = if frontend.error_count() > 0 || denied > 0 {
        util::EXIT_FAIL
    } else {
        util::EXIT_OK
    };

    if json_output {
        let diagnostics = json::diagnostics(frontend.diags.as_slice(), &frontend.pkg.sources);
        json::print(&super::envelope(
            "lint",
            path,
            &frontend,
            Profile::Core,
            exit,
            diagnostics,
        ));
        return exit;
    }

    let rendered = pipeline::render_diags(&frontend);
    if !rendered.is_empty() {
        eprint!("{rendered}");
    }
    for code in deny {
        let matched = frontend
            .diags
            .iter()
            .filter(|diag| diag.code == *code)
            .count();
        if matched > 0 {
            eprintln!("denied: {matched} warning(s) with code `{code}`");
        }
    }
    println!(
        "lint: {} warning(s), {} error(s), {} denied warning(s){}",
        frontend.warning_count(),
        frontend.error_count(),
        denied,
        if deny.is_empty() {
            String::new()
        } else {
            format!(" (deny: {})", deny.join(", "))
        }
    );

    exit
}

fn count_denied(frontend: &Frontend, deny: &[String]) -> usize {
    if deny.is_empty() {
        return 0;
    }
    let deny_all = deny.iter().any(|code| code == "all" || code == "warnings");
    frontend
        .diags
        .iter()
        .filter(|diag| diag.severity == ravum_lang_syntax::diag::Severity::Warning)
        .filter(|diag| deny_all || deny.iter().any(|code| code == &diag.code))
        .count()
}
