//! Command implementations.

pub mod build;
pub mod cache;
pub mod check;
pub mod doc;
pub mod doctor;
pub mod fmt;
pub mod init;
pub mod lint;
pub mod lsp;
pub mod run;
pub mod test;
pub mod watch;
pub mod watch_jit;

use std::path::Path;

use crate::args::Command;
use crate::json;
use crate::pipeline::{self, Frontend};
use crate::util;
use ravum_lang_sema::loader::{CrateKind, LockfileState};
use ravum_lang_sema::Profile;

/// The `--json` object of `build` and `lint`: the fields of `check`, without
/// contracts.
fn envelope(
    command: &'static str,
    path: &Path,
    frontend: &Frontend,
    profile: Profile,
    exit_code: i32,
    diagnostics: Vec<json::JsonDiagnostic>,
) -> json::JsonEnvelope {
    let meta = json::ReportMeta {
        command,
        success: exit_code == util::EXIT_OK,
        exit_code,
        target_kind: if frontend.pkg.crate_kind == Some(CrateKind::File) {
            "file"
        } else {
            "package"
        },
        target_path: util::target_display(path),
        profile: Some(profile.name().to_string()),
        dependencies_digest: Some(frontend.pkg.dependencies_digest.clone()),
        lockfile_stale: match frontend.pkg.lockfile_state {
            LockfileState::Stale => Some(true),
            LockfileState::Created | LockfileState::Current => Some(false),
            _ => None,
        },
    };
    json::envelope(meta, diagnostics, pipeline::base_summary(frontend, profile))
}

pub fn dispatch(command: Command) -> i32 {
    match command {
        Command::Init { dir, lib, force } => init::run(&dir, lib, force),
        Command::Check {
            path,
            json,
            profile,
            locked,
            timings,
            rt_entry,
            reload,
            dsp_block,
            sarif,
            facts,
        } => check::run(
            &path,
            json,
            sarif,
            profile,
            locked,
            timings,
            rt_entry.as_deref(),
            reload,
            dsp_block,
            facts,
        ),
        Command::Build {
            path,
            release,
            emit_rust,
            emit_ir,
            target,
            timings,
            rt_entry,
            dsp_block,
            json,
        } => build::run(
            &path,
            release,
            emit_rust,
            emit_ir,
            target,
            timings,
            rt_entry.as_deref(),
            dsp_block,
            json,
        ),
        Command::Run {
            path,
            args,
            target,
            json,
            det_seed,
            journal,
        } => run::run(&path, &args, target, json, det_seed, journal.as_ref()),
        Command::Watch {
            path,
            run,
            release,
            max_rebuilds,
            reload,
            jit,
            entry,
        } => {
            if jit {
                watch_jit::run(&path, entry.as_deref(), max_rebuilds)
            } else if reload {
                watch::run_reload(&path, release)
            } else {
                watch::run(&path, run, release, max_rebuilds)
            }
        }
        Command::Test {
            path,
            filter,
            json,
            det_seeds,
            all,
        } => test::run(&path, filter.as_deref(), json, det_seeds, all),
        Command::Fmt { path, check } => fmt::run(&path, check),
        Command::Lint { path, deny, json } => lint::run(&path, &deny, json),
        Command::Doc { path, out } => doc::run(&path, out.as_deref()),
        Command::Cache { action, path, user } => cache::run(action, &path, user),
        Command::Doctor { json } => doctor::run(json),
        Command::Lsp => lsp::run(),
    }
}
