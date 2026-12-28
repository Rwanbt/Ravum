//! `ravum-lang build` — check, generate Rust, compile with rustc.
//!
//! With `--json`, stdout carries exactly one JSON object (DIAG-7.1); what the
//! command otherwise prints on stdout goes to stderr.

use ravum_lang_sema::Profile;
use std::path::{Path, PathBuf};

use crate::json;
use crate::pipeline::{
    self, AnalysisTimings, BuildError, BuildOptions, BuildTarget, BuildTimings, Frontend,
};
use crate::portable;
use crate::util;

#[allow(clippy::too_many_arguments)] // one parameter per CLI flag, passed through unchanged
pub fn run(
    path: &Path,
    release: bool,
    emit_rust: Option<PathBuf>,
    emit_ir: bool,
    target: BuildTarget,
    request_timings: bool,
    rt_entry: Option<&str>,
    dsp_block: bool,
    json_output: bool,
) -> i32 {
    let line = |text: String| {
        if json_output {
            eprintln!("{text}");
        } else {
            println!("{text}");
        }
    };
    // `build` has no `--profile` flag: without `--rt-entry` it keeps the
    // historical Core analysis; with `--rt-entry` (T6) the analysis applies the
    // `rt` rules to the functions reachable from that entry, then the same
    // codegen runs.
    let profile = if rt_entry.is_some() {
        Profile::Rt
    } else {
        Profile::Core
    };
    let (frontend, analysis, dsp) = if dsp_block {
        let (frontend, dsp) = pipeline::analyze_dsp(path, false);
        (frontend, AnalysisTimings::default(), dsp)
    } else if request_timings {
        let (frontend, analysis) =
            pipeline::analyze_entry_with_timings(path, profile, false, rt_entry);
        (frontend, analysis, None)
    } else {
        (
            pipeline::analyze_with_entry(path, profile, false, rt_entry),
            AnalysisTimings::default(),
            None,
        )
    };
    if !frontend.success() {
        if !json_output {
            eprint!("{}", pipeline::render_diags(&frontend));
            util::err(format!(
                "build: {} error(s); no artifact was produced",
                frontend.error_count()
            ));
        }
        if request_timings {
            line(timings_line(&analysis, &BuildTimings::default()));
        }
        if json_output {
            let diagnostics = json::diagnostics(frontend.diags.as_slice(), &frontend.pkg.sources);
            report(
                path,
                &frontend,
                profile,
                util::EXIT_FAIL,
                diagnostics,
                request_timings.then_some(&analysis),
            );
        }
        return util::EXIT_FAIL;
    }

    if emit_ir {
        let dump = pipeline::ir_dump(&frontend);
        if json_output {
            eprint!("{dump}");
        } else {
            print!("{dump}");
        }
    }

    let options = BuildOptions {
        release,
        test_mode: false,
        emit_rust,
        target,
        reload: None,
        dsp,
    };
    let mut build_timings = BuildTimings::default();
    let result = pipeline::compile_program_with_timings(&frontend, &options, &mut build_timings);
    let (exit, diagnostics) = match result {
        Ok(artifacts) => {
            // The documented user-facing paths come first (`.ravum/gen/main.rs`,
            // `.ravum/bin/<name>`), then the build identity that produced them and
            // the manifest a caller can use to verify artifact ↔ sources.
            line(format!(
                "generated: {}",
                util::pretty_path(&artifacts.generated)
            ));
            line(format!("built: {}", util::pretty_path(&artifacts.binary)));
            line(format!("identity: {}", artifacts.identity.digest));
            for native in &frontend.pkg.natives {
                line(format!(
                    "native: {} ({} {}) {}",
                    native.name,
                    native.kind.name(),
                    native.lib,
                    native.digest
                ));
            }
            line(format!(
                "manifest: {}",
                util::pretty_path(&artifacts.manifest)
            ));
            line(format!(
                "verdict: {}",
                util::pretty_path(&artifacts.verdict)
            ));
            line(format!(
                "isolated: {}",
                util::pretty_path(&artifacts.build_dir)
            ));
            if request_timings {
                line(timings_line(&analysis, &build_timings));
            }
            (util::EXIT_OK, Vec::new())
        }
        Err(error) => {
            if request_timings {
                line(timings_line(&analysis, &build_timings));
            }
            error.print();
            (
                error.exit_code(),
                vec![json::synthetic(
                    "E-BUILD",
                    "error",
                    portable::message(&failure(&error, &options), &frontend.root()),
                )],
            )
        }
    };
    if json_output {
        // A successful build keeps the checker's warnings.
        let mut all = json::diagnostics(frontend.diags.as_slice(), &frontend.pkg.sources);
        all.extend(diagnostics);
        report(
            path,
            &frontend,
            profile,
            exit,
            all,
            request_timings.then_some(&analysis),
        );
    }
    exit
}

/// The error text, with the user's absolute `--emit-rust` path shown as targets
/// are: it may spell the package directory another way (symlink, short name).
fn failure(error: &BuildError, options: &BuildOptions) -> String {
    let message = error.message();
    match &options.emit_rust {
        Some(path) if path.is_absolute() => {
            message.replace(&path.display().to_string(), &util::target_display(path))
        }
        _ => message,
    }
}

/// `timings` carries the analysis phases, as for `check`; `codegen` and `rustc`
/// are only on the text line.
fn report(
    path: &Path,
    frontend: &Frontend,
    profile: Profile,
    exit: i32,
    diagnostics: Vec<json::JsonDiagnostic>,
    timings: Option<&AnalysisTimings>,
) {
    let mut envelope = super::envelope("build", path, frontend, profile, exit, diagnostics);
    envelope.timings = timings.map(AnalysisTimings::json);
    json::print(&envelope);
}

fn timings_line(analysis: &AnalysisTimings, build: &BuildTimings) -> String {
    let total = analysis.total() + build.codegen + build.rustc;
    format!(
        "timings: load={:.3}ms parse={:.3}ms resolve={:.3}ms typeck={:.3}ms \
         effects={:.3}ms own={:.3}ms codegen={:.3}ms rustc={:.3}ms total={:.3}ms",
        pipeline::ms(analysis.load),
        pipeline::ms(analysis.parse),
        pipeline::ms(analysis.resolve),
        pipeline::ms(analysis.typeck),
        pipeline::ms(analysis.effects),
        pipeline::ms(analysis.own),
        pipeline::ms(build.codegen),
        pipeline::ms(build.rustc),
        pipeline::ms(total),
    )
}
