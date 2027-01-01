//! Build verdict: `<artifact>.verdict.json`, the trusted base of one build.
//!
//! Inspired by Rattle's `NAME.verdict.axioms`: the file lists what the build
//! *assumes* instead of what it proves. Honest status (ADR-040, AGENTS.md):
//! `extern` functions are unverified assumptions, `unsafe` sites are audited
//! by hand only, contracts are `runtime-checked`, and `status` is never
//! `proved`. The text is deterministic (no timestamp, paths relative to the
//! package root, sorted lists), so two builds of one snapshot produce the same
//! bytes.

use ravum_lang_sema::facts::CheckedProgram;
use ravum_lang_syntax::ast::ItemKind;
use ravum_lang_syntax::{Kw, SourceMap, TokenKind};
use serde_json::{json, Value};

use crate::pipeline::{BuildIdentity, BuildOptions, Frontend};

/// Version of the verdict format. Bump it on any incompatible change.
pub const VERDICT_SCHEMA_VERSION: u32 = 1;

/// Global status. There is deliberately no `proved` value.
pub const STATUS_WITH_ASSUMPTIONS: &str = "unproved-with-assumptions";
pub const STATUS_RUNTIME_CHECKED: &str = "unproved-runtime-checked";

fn relative(root: &str, path: &str) -> String {
    let root = root.trim_end_matches(['/', '\\']);
    path.strip_prefix(root)
        .map(|rest| rest.trim_start_matches(['/', '\\']))
        .unwrap_or(path)
        .replace('\\', "/")
}

fn location(sources: &SourceMap, root: &str, file: u32, offset: u32) -> Value {
    match sources.file(file) {
        Some(source) => {
            let (line, column) = source.line_col(offset);
            json!({ "file": relative(root, &source.path), "line": line, "column": column })
        }
        None => json!({ "file": null, "line": null, "column": null }),
    }
}

fn extern_assumptions(checked: &CheckedProgram, sources: &SourceMap, root: &str) -> Vec<Value> {
    let mut items = Vec::new();
    ravum_lang_syntax::ast::walk_items(&checked.program.root, &mut items);
    let mut out = Vec::new();
    for item in items {
        let ItemKind::Extern(block) = &item.kind else {
            continue;
        };
        for function in &block.fns {
            let sig = checked.facts.fn_sigs.get(&function.id);
            let path = sig
                .map(|s| s.rust_path.trim_start_matches("crate::").to_string())
                .unwrap_or_else(|| function.name.name.clone());
            let symbol = checked
                .facts
                .extern_symbols
                .get(&function.id)
                .cloned()
                .unwrap_or_else(|| function.name.name.clone());
            let signature = sig.map(|s| {
                let params = s
                    .params
                    .iter()
                    .map(|p| format!("{}: {}", p.name, p.ty))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("fn({params}) -> {}", s.ret)
            });
            out.push((
                path.clone(),
                json!({
                    "function": path,
                    "symbol": symbol,
                    "abi": block.abi.name,
                    "library": block.lib.as_ref().map(|lib| lib.name.clone()),
                    "signature": signature,
                    "location": location(sources, root, function.span.file, function.span.start),
                    "kind": "assumption",
                    "verification": "unverified",
                }),
            ));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.into_iter().map(|(_, value)| value).collect()
}

fn unsafe_sites(sources: &SourceMap, root: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut files: Vec<_> = sources.files().iter().collect();
    files.sort_by_key(|a| relative(root, &a.path));
    for source in files {
        if !source.path.ends_with(".rv") {
            continue;
        }
        let (tokens, _) = ravum_lang_syntax::lexer::lex(source.id, &source.text, false);
        for token in tokens {
            if token.kind == TokenKind::Kw(Kw::Unsafe) {
                out.push(json!({
                    "location": location(sources, root, source.id, token.span.start),
                    "verification": "manual-audit-required",
                }));
            }
        }
    }
    out
}

fn contracts(checked: &CheckedProgram, sources: &SourceMap, root: &str) -> Vec<Value> {
    let mut facts = ravum_lang_sema::contracts::contract_facts(checked);
    facts.sort_by(|a, b| a.id.cmp(&b.id));
    facts
        .into_iter()
        .map(|fact| {
            json!({
                "id": fact.id,
                "kind": fact.kind,
                "text": fact.text,
                "location": location(sources, root, fact.file, fact.start),
                "exercised_by": fact.exercised_by,
                "verification": fact.verification,
            })
        })
        .collect()
}

/// Deterministic verdict text for one published artifact.
pub fn verdict_json(
    frontend: &Frontend,
    identity: &BuildIdentity,
    options: &BuildOptions,
    artifact: &str,
    incremental: bool,
) -> String {
    let sources = &frontend.pkg.sources;
    let root = frontend.pkg.root_dir.as_str();
    let (profile, externs, contracts) = match &frontend.checked {
        Some(checked) => (
            checked.profile.name(),
            extern_assumptions(checked, sources, root),
            contracts(checked, sources, root),
        ),
        None => ("unknown", Vec::new(), Vec::new()),
    };
    let unsafe_sites = unsafe_sites(sources, root);
    let status = if externs.is_empty() && unsafe_sites.is_empty() {
        STATUS_RUNTIME_CHECKED
    } else {
        STATUS_WITH_ASSUMPTIONS
    };
    let mut trusted = vec!["rustc", "linker", "rust std"];
    if incremental {
        trusted.push("per-user rustc incremental cache");
    }
    let verdict = json!({
        "schema_version": VERDICT_SCHEMA_VERSION,
        "artifact": artifact,
        "build": {
            "identity": identity.digest,
            "source_digest": identity.source_digest,
            "dependencies_digest": identity.dependencies_digest,
            "crate_name": identity.crate_name,
            "crate_kind": identity.crate_kind,
            "release": options.release,
            "opt_level": identity.opt_level,
        },
        "toolchain": {
            "ravum_lang": env!("CARGO_PKG_VERSION"),
            "generator": identity.generator,
            "rustc": identity.rustc,
        },
        "backend": {
            "kind": "rustc",
            "target": identity.target,
        },
        "effect_profile": profile,
        "assumptions": {
            "extern_functions": externs,
            "trusted_toolchain": trusted,
        },
        "unsafe_sites": unsafe_sites,
        "contracts": contracts,
        "status": status,
        "proved": false,
        "note": "No property of this artifact is statically proved; extern functions \
                 and unsafe sites are unverified assumptions, contracts are checked at \
                 run time only.",
    });
    let mut text = serde_json::to_string_pretty(&verdict)
        .unwrap_or_else(|_| format!("{{\"schema_version\":{VERDICT_SCHEMA_VERSION}}}"));
    text.push('\n');
    text
}
