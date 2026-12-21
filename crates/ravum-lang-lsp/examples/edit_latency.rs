//! Edit-to-diagnostic latency bench for the Ravum language (P0-A measurement).
//!
//! For one generated package (`tools/gen_scale_corpus.py`), it edits the body
//! of one function of a middle module `RUNS` times and measures:
//!
//! * `session`: the incremental checker driven directly
//!   (`load_package_with_parse_cache` + `ravum_lang_incr::package::check_package`),
//!   split into `load` and `check`, with the reused/re-checked body counts;
//! * `full`: the same edit checked without any previous state (baseline);
//! * `lsp`: `Server::handle(textDocument/didChange)` until the
//!   handler returns (in process: JSON-RPC framing and stdio transport are
//!   not counted). The full analysis runs on every change; the server only
//!   re-publishes diagnostics that changed, so a valid edit publishes nothing.
//!
//! Every edit keeps the package valid; an analysis that reports an error
//! aborts the bench (a fast wrong answer is not a measurement).
//!
//! Usage:
//!   cargo run --release -p ravum-lang-lsp --example edit_latency -- <pkg> [runs] [warmup]
//!
//! Output: one JSON object on stdout (milliseconds, nearest-rank percentiles).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ravum_lang_lsp::analysis::override_key;
use ravum_lang_lsp::Server;
use ravum_lang_sema::check;
use ravum_lang_sema::facts::CheckOptions;
use ravum_lang_sema::loader::{load_package_with_parse_cache, LoadOptions, ParseCache};
use ravum_lang_sema::Profile;
use serde_json::{json, Value};

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn pct(values: &[f64], p: usize) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let rank = (p * sorted.len()).div_ceil(100).max(1) - 1;
    (sorted[rank.min(sorted.len() - 1)] * 1000.0).round() / 1000.0
}

fn summary(values: &[f64]) -> Value {
    json!({ "p50": pct(values, 50), "p95": pct(values, 95), "max": pct(values, 100), "n": values.len() })
}

fn options(overrides: BTreeMap<PathBuf, String>) -> LoadOptions {
    LoadOptions {
        locked: false,
        overrides,
        file_ids: None,
    }
}

fn check_options() -> CheckOptions {
    CheckOptions {
        profile: Profile::Core,
        edition: ravum_lang_syntax::LANGUAGE_EDITION.to_string(),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let root = PathBuf::from(
        args.get(1)
            .expect("usage: edit_latency <pkg> [runs] [warmup]"),
    );
    let runs: usize = args.get(2).map_or(30, |s| s.parse().expect("runs"));
    let warmup: usize = args.get(3).map_or(3, |s| s.parse().expect("warmup"));
    let root = root.canonicalize().expect("package root");

    let modules = std::fs::read_dir(root.join("src"))
        .expect("src/")
        .filter_map(|e| e.ok())
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.starts_with('m') && name != "main.rv"
        })
        .count();
    let k = modules / 2;
    let file = root.join(format!("src/m{k}.rv"));
    let original = std::fs::read_to_string(&file).expect("edited module");
    let anchor = format!(
        "pub fn f{k}_1(x: i32) -> i32 {{\n    let value = f{k}_0(x) + 1;\n    return value + {k};"
    );
    assert!(
        original.contains(&anchor),
        "unexpected corpus shape in {}",
        file.display()
    );
    let edit = |i: usize| {
        original.replacen(
            &anchor,
            &format!("pub fn f{k}_1(x: i32) -> i32 {{\n    let value = f{k}_0(x) + 1;\n    return value + {};", 4 + i % 97),
            1,
        )
    };
    let lines: usize = std::fs::read_dir(root.join("src"))
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| {
            std::fs::read_to_string(e.path())
                .unwrap_or_default()
                .lines()
                .count()
        })
        .sum();
    let key = override_key(&file);

    // --- session: incremental checker driven directly ---
    let mut cache = ParseCache::default();
    let mut state = None;
    let (mut load, mut chk, mut total) = (Vec::new(), Vec::new(), Vec::new());
    let (mut reused, mut checked) = (Vec::new(), Vec::new());
    let mut fallbacks = 0usize;
    for i in 0..warmup + runs {
        let overrides: BTreeMap<_, _> = [(key.clone(), edit(i))].into_iter().collect();
        let t0 = Instant::now();
        let pkg = load_package_with_parse_cache(&root, &options(overrides), &mut cache);
        let t_load = ms(t0);
        assert!(!pkg.diags.has_errors(), "load diagnostics on a valid edit");
        let program = pkg.program.as_ref().expect("program");
        let t1 = Instant::now();
        let (result, next, stats) = ravum_lang_incr::package::check_package(
            state.as_ref(),
            program,
            &pkg.sources,
            &check_options(),
        );
        let t_check = ms(t1);
        let t_total = ms(t0);
        assert!(
            !result.diags.has_errors(),
            "check diagnostics on a valid edit"
        );
        state = Some(next);
        if i >= warmup {
            load.push(t_load);
            chk.push(t_check);
            total.push(t_total);
            reused.push(stats.reused_bodies);
            checked.push(stats.checked_bodies);
            fallbacks += usize::from(stats.full.is_some());
        }
    }

    // --- full: same edits, no previous state ---
    let mut full = Vec::new();
    let mut cache = ParseCache::default();
    for i in 0..warmup + runs {
        let overrides: BTreeMap<_, _> = [(key.clone(), edit(i))].into_iter().collect();
        let t0 = Instant::now();
        let pkg = load_package_with_parse_cache(&root, &options(overrides), &mut cache);
        let result = check(
            pkg.program.as_ref().expect("program"),
            &pkg.sources,
            &check_options(),
        );
        let t = ms(t0);
        assert!(!result.diags.has_errors());
        if i >= warmup {
            full.push(t);
        }
    }

    // --- lsp: didChange -> publishDiagnostics, in process ---
    let uri = ravum_lang_lsp::paths::path_to_uri(&file);
    let root_uri = ravum_lang_lsp::paths::path_to_uri(&root);
    let mut server = Server::new();
    server.handle(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"rootUri":root_uri,"capabilities":{}}}));
    server.handle(&json!({"jsonrpc":"2.0","method":"initialized","params":{}}));
    let open = server.handle(&json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"ravum","version":0,"text":original}}}));
    assert!(!open.is_empty(), "didOpen published nothing (uri mapping?)");
    let mut lsp = Vec::new();
    for i in 0..warmup + runs {
        let msg = json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{
            "textDocument":{"uri":uri,"version":i + 1},
            "contentChanges":[{"text":edit(i)}]}});
        let t0 = Instant::now();
        let out = server.handle(&msg);
        let t = ms(t0);
        // Released after the reply, as `Server::run` does (not timed).
        server.idle();
        let errors = out
            .iter()
            .filter(|m| m["method"] == "textDocument/publishDiagnostics")
            .flat_map(|m| {
                m["params"]["diagnostics"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
            })
            .filter(|d| d["severity"] == 1)
            .count();
        assert_eq!(errors, 0, "LSP reported errors on a valid edit");
        if i >= warmup {
            lsp.push(t);
        }
    }

    let report = json!({
        "package": root.display().to_string(),
        "rv_lines": lines,
        "modules": modules,
        "edited_file": file.strip_prefix(&root).unwrap_or(Path::new("?")).display().to_string(),
        "runs": runs,
        "warmup": warmup,
        "session": {
            "load_ms": summary(&load),
            "check_ms": summary(&chk),
            "total_ms": summary(&total),
            "reused_bodies_min": reused.iter().min(),
            "checked_bodies_max": checked.iter().max(),
            "full_fallbacks": fallbacks,
        },
        "full_ms": summary(&full),
        "lsp_did_change_ms": summary(&lsp),
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}
