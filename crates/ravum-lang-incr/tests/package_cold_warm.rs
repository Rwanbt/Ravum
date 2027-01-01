//! T13 step 3 oracle: on multi-file packages, an incremental package check
//! (`package::check_package`) gives the same diagnostics **and the same
//! facts** as a full check, edit after edit (bodies, signatures, renames,
//! errors), including the way back from a warm state.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ravum_lang_incr::package::{
    check_package, check_package_with_facts, PackageState, RetainedCheck,
};
use ravum_lang_sema::facts::Facts;
use ravum_lang_sema::loader::{load_package_with_parse_cache, LoadOptions, ParseCache};
use ravum_lang_sema::syntax::FileId;
use ravum_lang_sema::{check, CheckOptions, Profile};

fn options() -> CheckOptions {
    CheckOptions {
        profile: Profile::Core,
        edition: ravum_lang_sema::syntax::LANGUAGE_EDITION.to_string(),
    }
}

/// A generated package: `main.rv` and three modules that call one another.
fn package(seed: u32) -> BTreeMap<&'static str, String> {
    let k = seed % 7;
    let mut files = BTreeMap::new();
    files.insert(
        "main.rv",
        format!(
            "use std::io;\nmod geo;\nmod calc;\nmod text;\n\nfn main() -> () effects(io, alloc) {{\n    let p = geo::Point {{ x: {k}, y: 2 }};\n    let n = calc::total(p.x, p.y);\n    let s = text::label(n);\n    io::println(&s);\n    io::println(&geo::norm(p).to_string());\n}}\n\nfn local(a: i64) -> i64 effects() {{\n    return a + {k};\n}}\n"
        ),
    );
    files.insert(
        "geo.rv",
        format!(
            "pub struct Point {{\n    pub x: i64,\n    pub y: i64,\n}}\n\npub enum Shape {{\n    Dot,\n    Line(i64),\n}}\n\npub fn norm(p: Point) -> i64 effects() {{\n    return p.x * p.x + p.y * p.y + {k};\n}}\n\npub fn kind(s: Shape) -> i64 effects() {{\n    return match s {{\n        Shape::Dot => 0,\n        Shape::Line(n) => n,\n    }};\n}}\n\nfn unused_helper(x: i64) -> i64 effects() {{\n    let tmp = x * 2;\n    return x;\n}}\n"
        ),
    );
    files.insert(
        "calc.rv",
        format!(
            "use crate::geo;\n\npub fn total(a: i64, b: i64) -> i64 effects() {{\n    let mut acc: i64 = 0;\n    let mut i: i64 = 0;\n    while i < b {{\n        acc = acc + a;\n        i = i + 1;\n    }}\n    return acc + double(a) + geo::kind(geo::Shape::Line({k}));\n}}\n\npub fn double(x: i64) -> i64 effects() {{\n    return x * 2;\n}}\n"
        ),
    );
    files.insert(
        "text.rv",
        "pub fn label(n: i64) -> String effects(alloc) {\n    let mut s = String::from(\"n=\");\n    s.push_str(&n.to_string());\n    return s;\n}\n\nfn keep(m: Map<i64, i64>) -> Map<i64, i64> effects() {\n    let held = m;\n    return held;\n}\n".to_string(),
    );
    files
}

/// `(what, file, new text)` edits of one package.
fn edits(files: &BTreeMap<&'static str, String>) -> Vec<(String, &'static str, String)> {
    let mut out = Vec::new();
    for (name, text) in files {
        for (i, (at, _)) in text.match_indices(" effects(").enumerate() {
            let Some(brace) = text[at..].find("{\n") else {
                continue;
            };
            let pos = at + brace + 2;
            for (kind, stmt) in [
                ("body-ok", "    let probe: i64 = 0;\n"),
                ("body-error", "    let probe: i64 = true;\n"),
                (
                    "body-move",
                    "    let s0 = String::new();\n    let s1 = s0;\n    let s2 = s0;\n",
                ),
            ] {
                let mut t = text.clone();
                t.insert_str(pos, stmt);
                out.push((format!("{name} fn#{i} {kind}"), *name, t));
            }
        }
        // Interface edits: a signature change and a rename seen by callers.
        if let Some(t) = text.find("pub fn double(x: i64) -> i64").map(|_| {
            text.replace(
                "pub fn double(x: i64) -> i64",
                "pub fn double(x: i32) -> i64",
            )
        }) {
            out.push((format!("{name} signature"), *name, t));
        }
        if text.contains("pub fn norm(") {
            out.push((
                format!("{name} rename"),
                *name,
                text.replace("pub fn norm(", "pub fn norm2("),
            ));
        }
        // Prefix edits: an item appended (everything before is reusable),
        // one prepended (every id of the file shifts: nothing reusable), and
        // an appended item shadowing nothing but calling earlier ones.
        out.push((
            format!("{name} append"),
            *name,
            format!("{text}\nfn appended(q: i64) -> i64 effects() {{\n    return q;\n}}\n"),
        ));
        out.push((
            format!("{name} prepend"),
            *name,
            format!("fn prepended(q: i64) -> i64 effects() {{\n    return q;\n}}\n\n{text}"),
        ));
        out.push((
            format!("{name} append-bad"),
            *name,
            format!("{text}\nfn appended(q: i64) -> bool effects() {{\n    return q;\n}}\n"),
        ));
        if text.contains("pub y: i64") {
            out.push((
                format!("{name} field"),
                *name,
                text.replace("pub y: i64", "pub y: i32"),
            ));
        }
    }
    out
}

struct Loaded {
    program: Option<ravum_lang_sema::syntax::ast::Program>,
    sources: ravum_lang_sema::syntax::source::SourceMap,
    load_errors: bool,
}

fn load(
    root: &Path,
    files: &BTreeMap<&'static str, String>,
    cache: &mut ParseCache,
    ids: &mut BTreeMap<PathBuf, FileId>,
) -> Loaded {
    let src = std::fs::canonicalize(root.join("src")).unwrap();
    let overrides = files
        .iter()
        .map(|(n, t)| (src.join(n), t.clone()))
        .collect();
    let pkg = load_package_with_parse_cache(
        root,
        &LoadOptions {
            locked: false,
            overrides,
            file_ids: Some(ids.clone()),
        },
        cache,
    );
    for (p, id) in &pkg.file_ids {
        ids.insert(p.clone(), *id);
    }
    Loaded {
        load_errors: pkg.diags.has_errors(),
        program: pkg.program,
        sources: pkg.sources,
    }
}

/// Facts with binding identities replaced by their (span, name): the only
/// numbering that depends on check order.
fn norm_facts(f: &Facts) -> String {
    let mut f = f.clone();
    let by_id: BTreeMap<_, _> = f
        .own
        .bindings
        .iter()
        .map(|(k, v)| (*v, k.clone()))
        .collect();
    let named: BTreeMap<_, _> = f
        .own
        .binding_identity
        .iter()
        .map(|(n, id)| (*n, by_id.get(id).cloned()))
        .collect();
    f.own.binding_identity.clear();
    f.own.bindings.clear();
    f.reuse_bodies.clear();
    format!("{f:?} {named:?}")
}

fn norm_diags(r: &ravum_lang_sema::CheckResult) -> Vec<String> {
    let mut v: Vec<String> = r.diags.iter().map(|d| format!("{d:?}")).collect();
    v.sort();
    v
}

#[test]
fn package_check_equals_full_check_with_complete_facts() {
    let base_dir = std::env::temp_dir().join(format!("rv-incr-pkg-{}", std::process::id()));
    let (mut edits_n, mut reused, mut checked, mut facts_compared) = (0, 0, 0, 0);
    let mut reused_edited = 0;
    let mut failures = Vec::new();
    for seed in 0..3u32 {
        let root = base_dir.join(format!("p{seed}"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("ravum.toml"),
            "[package]\nname = \"incrpkg\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
        )
        .unwrap();
        let base = package(seed);
        for (n, t) in &base {
            std::fs::write(root.join("src").join(n), t).unwrap();
        }
        let mut ids = BTreeMap::new();
        let mut cache = ParseCache::default();
        let b = load(&root, &base, &mut cache, &mut ids);
        assert!(!b.load_errors, "base package must load");
        let program = b.program.as_ref().unwrap();
        let (r0, s0, _) = check_package(None, program, &b.sources, &options());
        assert!(
            r0.checked.is_some(),
            "base must check: {:?}",
            norm_diags(&r0)
        );

        for (what, file, text) in edits(&base) {
            edits_n += 1;
            let mut files = base.clone();
            files.insert(file, text);
            // Warm: from the base state, with the session's parse cache.
            let w = load(&root, &files, &mut cache, &mut ids);
            let Some(wp) = w.program.as_ref() else {
                failures.push(format!("{what}: did not load"));
                continue;
            };
            let (warm, s1, stats) = check_package(Some(&s0), wp, &w.sources, &options());
            reused += stats.reused_bodies;
            reused_edited += stats.reused_in_edited_files;
            checked += stats.checked_bodies;
            // Cold: same file ids, fresh parse cache, full check.
            let mut cold_cache = ParseCache::default();
            let c = load(&root, &files, &mut cold_cache, &mut ids);
            let cold = check(c.program.as_ref().unwrap(), &c.sources, &options());
            if norm_diags(&warm) != norm_diags(&cold) {
                failures.push(format!(
                    "{what}: diagnostics differ\n  warm {:?}\n  cold {:?}",
                    norm_diags(&warm),
                    norm_diags(&cold)
                ));
                continue;
            }
            match (&warm.checked, &cold.checked) {
                (Some(a), Some(b)) => {
                    facts_compared += 1;
                    if norm_facts(&a.facts) != norm_facts(&b.facts) {
                        let fields = field_diff(&a.facts, &b.facts);
                        failures.push(format!("{what}: facts differ ({stats:?}) in {fields}"));
                        continue;
                    }
                }
                (None, None) => {}
                _ => {
                    failures.push(format!("{what}: one check succeeded, not the other"));
                    continue;
                }
            }
            // Back to the base from the warm state.
            let back = load(&root, &base, &mut cache, &mut ids);
            let (r2, _, _) = check_package(
                Some(&s1),
                back.program.as_ref().unwrap(),
                &back.sources,
                &options(),
            );
            if norm_diags(&r2) != norm_diags(&r0)
                || r2.checked.as_ref().map(|c| norm_facts(&c.facts))
                    != r0.checked.as_ref().map(|c| norm_facts(&c.facts))
            {
                failures.push(format!("{what}: revert differs from the base check"));
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }
    eprintln!(
        "T13 step 3 package cold=warm: edits={edits_n} facts compared={facts_compared} bodies reused={reused} (in edited files: {reused_edited}) checked={checked}"
    );
    assert!(
        failures.is_empty(),
        "{} unsound incremental package checks:\n{}",
        failures.len(),
        failures
            .iter()
            .take(6)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(edits_n >= 50, "edits: {edits_n}");
    assert!(facts_compared >= 20, "facts compared: {facts_compared}");
    assert!(reused > 0, "nothing reused");
    // T13: functions before the first change of an edited file are reused.
    assert!(reused_edited > 0, "nothing reused inside an edited file");
}

/// Long edit sequences on one warm state: comment and layout edits, valid
/// edits, rejected ones, returns to the last accepted text and to the base.
/// Every step equals a full check, whether the state keeps the facts
/// (`watch`) or the caller moves them in (language server).
#[test]
fn edit_sequences_with_rejections_and_comments_equal_full_checks() {
    let root = std::env::temp_dir().join(format!("rv-incr-seq-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("ravum.toml"),
        "[package]\nname = \"incrpkg\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    let (mut rejected, mut recovered, mut moved_reuse) = (0, 0, 0);
    for seed in 0..6u64 {
        let mut state_of_seed = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = move |n: usize| {
            state_of_seed ^= state_of_seed << 13;
            state_of_seed ^= state_of_seed >> 7;
            state_of_seed ^= state_of_seed << 17;
            (state_of_seed % n as u64) as usize
        };
        let base = package(seed as u32);
        for (n, t) in &base {
            std::fs::write(root.join("src").join(n), t).unwrap();
        }
        let (mut ids, mut cache) = (BTreeMap::new(), ParseCache::default());
        let mut accepted = base.clone();
        let mut kept = None;
        let mut owned: (Option<PackageState>, Option<Facts>) = (None, None);
        let mut retained = RetainedCheck::default();
        let mut last_rejected = false;
        for step in 0..40 {
            let mut files = accepted.clone();
            let what = if step == 0 {
                "first".to_string()
            } else {
                match next(8) {
                    0 => {
                        files = base.clone();
                        "base".to_string()
                    }
                    1 => "last accepted".to_string(),
                    2..=4 => {
                        let name = *files.keys().nth(next(files.len())).unwrap();
                        let text = files.get_mut(name).unwrap();
                        let lines: Vec<usize> = std::iter::once(0)
                            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
                            .collect();
                        for _ in 0..=next(3) {
                            let at = lines[next(lines.len())].min(text.len());
                            let at = text[..at].rfind('\n').map_or(0, |i| i + 1);
                            text.insert_str(at, ["// é note\n", "\n\n", "/* c */ "][next(3)]);
                        }
                        format!("comment {name}")
                    }
                    _ => {
                        let mut all = edits(&accepted);
                        if all.is_empty() {
                            continue;
                        }
                        let (what, file, text) = all.swap_remove(next(all.len()));
                        files.insert(file, text);
                        what
                    }
                }
            };
            let warm_in = load(&root, &files, &mut cache, &mut ids);
            let program = warm_in.program.as_ref().expect("edits parse");
            let cold_in = load(&root, &files, &mut ParseCache::default(), &mut ids);
            let cold = check(
                cold_in.program.as_ref().unwrap(),
                &cold_in.sources,
                &options(),
            );
            let (warm, state, stats) =
                check_package(kept.as_ref(), program, &warm_in.sources, &options());
            kept = Some(state);
            let (lsp, state, _, _) = check_package_with_facts(
                owned.0.as_ref(),
                owned.1.take(),
                program.clone(),
                &warm_in.sources,
                &options(),
            );
            owned.0 = Some(state);
            let (held, held_stats) = retained.check(program.clone(), &warm_in.sources, &options());
            assert_eq!(held_stats, stats, "seed {seed} step {step} {what}");
            for (mode, got) in [
                ("kept facts", &warm),
                ("moved facts", &lsp),
                ("retained facts", &held),
            ] {
                let at = format!("seed {seed} step {step} {what} ({mode}, {stats:?})");
                assert_eq!(norm_diags(got), norm_diags(&cold), "{at}");
                assert_eq!(
                    got.checked.as_ref().map(|c| norm_facts(&c.facts)),
                    cold.checked.as_ref().map(|c| norm_facts(&c.facts)),
                    "{at}: facts"
                );
            }
            owned.1 = lsp.checked.map(|c| c.facts);
            if let Some(c) = held.checked {
                retained.keep(c.facts);
            }
            if warm.checked.is_some() {
                recovered += usize::from(last_rejected && stats.reused_bodies > 0);
                moved_reuse += usize::from(what.starts_with("comment") && stats.full.is_none());
                accepted = files;
            } else {
                rejected += 1;
            }
            last_rejected = warm.checked.is_none();
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    eprintln!("sequences: rejected={rejected} recovered={recovered} comments={moved_reuse}");
    assert!(rejected >= 10 && recovered >= 5 && moved_reuse >= 20);
}

/// Correcting a rejected edit, and editing only comments, check what changed.
#[test]
fn a_correction_and_a_comment_reuse_the_other_bodies() {
    use ravum_lang_sema::syntax::{parser::parse_file, source::SourceMap};
    // `a` is last: the bodies before an edit keep their ids.
    let base = "fn b(x: Map<i64, i64>) -> Map<i64, i64> effects() {\n    return x;\n}\n\nfn c() -> i64 effects() {\n    return 3;\n}\n\nfn a(x: i64) -> i64 effects() {\n    return x + 1;\n}\n";
    let run = |src: &str, prev| {
        let mut sources = SourceMap::new();
        let file = sources.add("src/lib.rv", src);
        let parsed = parse_file(file, src);
        check_package(prev, &parsed.program, &sources, &options())
    };
    let (_, first, _) = run(base, None);
    let (bad, kept, _) = run(&base.replace("x + 1", "x + missing"), Some(&first));
    assert!(bad.checked.is_none());
    let (good, _, stats) = run(&base.replace("x + 1", "x + 2"), Some(&kept));
    assert!(good.checked.is_some());
    assert_eq!(stats.checked_bodies, 1, "{stats:?}");
    // A leading comment moves every span; a prelude type pins no body.
    let (noted, _, stats) = run(&format!("// note\n{base}"), Some(&first));
    assert!(noted.checked.is_some());
    assert_eq!(stats.checked_bodies, 0, "{stats:?}");
}

/// A package whose types reach `main.rv` through functions, fields, variants
/// and methods, so that `main.rv` uses them without writing their names.
/// `ty[0]` is the field of `b::T`, `ty[1]` the payload of `b::E`.
fn typed_package(ty: [usize; 2], map: bool) -> BTreeMap<&'static str, String> {
    const TYPES: [(&str, &str); 4] = [
        ("i64", "1"),
        ("String", "String::new()"),
        ("Vec<i64>", "Vec::new()"),
        ("bool", "true"),
    ];
    let ((t, tv), (e, ev)) = (TYPES[ty[0]], TYPES[ty[1]]);
    let map = if map {
        "    let mp: Map<i64, i64> = Map::new();\n"
    } else {
        ""
    };
    let mut main =
        "mod a;\nmod b;\n\nfn main() -> () effects(alloc) {\n    twice();\n}\n".to_string();
    for (name, body) in [
        ("twice", "    let v = a::g();\n    let w = v;\n    let z = v;\n"),
        ("cloned", "    let v = a::g();\n    let w = v.clone();\n"),
        ("field", "    let v = a::g();\n    let w = v.t;\n    let z = v.t;\n"),
        ("method", "    let v = a::g();\n    let w = v.inner();\n    let z = w;\n    let y = w;\n"),
        ("variant", "    match b::me() {\n        b::E::V(n) => {\n            let m = n;\n            let k = n;\n        }\n        b::E::N => {}\n    }\n"),
        ("whole", "    let v = b::me();\n    let w = v;\n    let z = v;\n"),
    ] {
        main.push_str(&format!("\nfn {name}() -> () {{\n{map}{body}}}\n"));
    }
    BTreeMap::from([
        ("main.rv", main),
        (
            "a.rv",
            "use crate::b;\n\npub struct S {\n    pub t: b::T,\n}\n\nimpl S {\n    pub fn inner(self) -> b::T effects() {\n        return self.t;\n    }\n}\n\npub fn g() -> S effects(alloc) {\n    return S { t: b::mk() };\n}\n".to_string(),
        ),
        (
            "b.rv",
            format!("pub struct T {{\n    pub x: {t},\n}}\n\npub enum E {{\n    V({e}),\n    N,\n}}\n\npub fn mk() -> T effects(alloc) {{\n    return T {{ x: {tv} }};\n}}\n\npub fn me() -> E effects(alloc) {{\n    return E::V({ev});\n}}\n"),
        ),
    ])
}

/// Changing a type changes what bodies that never write it may do (copy or
/// move, effects of `clone`): chains of such edits equal full checks.
#[test]
fn type_changes_seen_through_other_items_equal_full_checks() {
    let root = std::env::temp_dir().join(format!("rv-incr-types-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("ravum.toml"),
        "[package]\nname = \"incrpkg\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    let (mut steps, mut refused, mut reused) = (0, 0, 0);
    for map in [false, true] {
        let base = typed_package([0, 0], map);
        for (n, t) in &base {
            std::fs::write(root.join("src").join(n), t).unwrap();
        }
        let (mut ids, mut cache) = (BTreeMap::new(), ParseCache::default());
        let mut state = None;
        // The base, then every single and double type change from each
        // accepted state reached on the way.
        let mut sequence = vec![[0, 0]];
        for i in 0..4 {
            for j in 0..4 {
                sequence.extend([[i, j], [0, 0], [i, 0], [i, j], [0, j]]);
            }
        }
        for ty in sequence {
            let files = typed_package(ty, map);
            let warm_in = load(&root, &files, &mut cache, &mut ids);
            let cold_in = load(&root, &files, &mut ParseCache::default(), &mut ids);
            let (warm, next, stats) = check_package(
                state.as_ref(),
                warm_in.program.as_ref().unwrap(),
                &warm_in.sources,
                &options(),
            );
            let cold = check(
                cold_in.program.as_ref().unwrap(),
                &cold_in.sources,
                &options(),
            );
            let at = format!("types {ty:?} map={map} ({stats:?})");
            assert_eq!(norm_diags(&warm), norm_diags(&cold), "{at}");
            assert_eq!(
                warm.checked.as_ref().map(|c| norm_facts(&c.facts)),
                cold.checked.as_ref().map(|c| norm_facts(&c.facts)),
                "{at}: facts"
            );
            if steps == 0 || state.is_none() {
                assert!(cold.checked.is_some(), "base: {:?}", norm_diags(&cold));
            }
            steps += 1;
            refused += usize::from(cold.checked.is_none());
            reused += stats.reused_bodies;
            state = Some(next);
        }
        assert!(refused > 0);
    }
    let _ = std::fs::remove_dir_all(&root);
    eprintln!("type edits: steps={steps} refused={refused} reused={reused}");
}

/// The two counter-examples of the review: a type reached through another
/// item turns a copy into a move, and changes the effects of a `clone`.
#[test]
fn a_type_change_reaches_bodies_that_do_not_name_it() {
    let root = std::env::temp_dir().join(format!("rv-incr-reach-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("ravum.toml"),
        "[package]\nname = \"incrpkg\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    for map in [false, true] {
        for body in [
            "    let w = v;\n    let z = v;\n",
            "    let w = v.clone();\n",
        ] {
            let files = |ty| {
                let mut files = typed_package([ty, 0], map);
                let main = files.get_mut("main.rv").unwrap();
                main.truncate(main.find("\nfn twice").unwrap());
                let held = if map {
                    "    let mp: Map<i64, i64> = Map::new();\n"
                } else {
                    ""
                };
                main.push_str(&format!(
                    "\nfn twice() -> () {{\n{held}    let v = a::g();\n{body}}}\n"
                ));
                files
            };
            let base = files(0);
            for (n, t) in &base {
                std::fs::write(root.join("src").join(n), t).unwrap();
            }
            let (mut ids, mut cache) = (BTreeMap::new(), ParseCache::default());
            let first = load(&root, &base, &mut cache, &mut ids);
            let (r0, state, _) = check_package(
                None,
                first.program.as_ref().unwrap(),
                &first.sources,
                &options(),
            );
            assert!(r0.checked.is_some(), "{:?}", norm_diags(&r0));
            let edited = load(&root, &files(1), &mut cache, &mut ids);
            let program = edited.program.as_ref().unwrap();
            let (warm, _, stats) =
                check_package(Some(&state), program, &edited.sources, &options());
            let cold = check(program, &edited.sources, &options());
            assert_eq!(
                norm_diags(&warm),
                norm_diags(&cold),
                "{map} {body} {stats:?}"
            );
            assert_eq!(
                warm.checked.as_ref().map(|c| norm_facts(&c.facts)),
                cold.checked.as_ref().map(|c| norm_facts(&c.facts)),
                "{map} {body} {stats:?}"
            );
            assert_eq!(cold.checked.is_none(), body.contains("let z"), "{body}");
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// Names (and a sample) of the `Facts` fields that differ.
fn field_diff(a: &Facts, b: &Facts) -> String {
    let mut out = Vec::new();
    macro_rules! f {
        ($($x:ident).+) => {
            if format!("{:?}", a.$($x).+) != format!("{:?}", b.$($x).+) {
                let (sa, sb) = (format!("{:?}", a.$($x).+), format!("{:?}", b.$($x).+));
                let at = sa.chars().zip(sb.chars()).take_while(|(x, y)| x == y).count();
                out.push(format!("{} @{at}: warm `{}` cold `{}`", stringify!($($x).+),
                    sa.chars().skip(at.saturating_sub(40)).take(160).collect::<String>(),
                    sb.chars().skip(at.saturating_sub(40)).take(160).collect::<String>()));
            }
        };
    }
    f!(expr_types);
    f!(type_nodes);
    f!(pat_types);
    f!(resolutions);
    f!(calls);
    f!(methods);
    f!(fn_sigs);
    f!(effects);
    f!(direct_effects);
    f!(call_graph);
    f!(fn_used_imports);
    f!(static_str_fns);
    f!(own.use_kind);
    f!(own.place);
    f!(own.copy_type);
    f!(own.owned_position);
    f!(own.consumed);
    f!(own.element_reinit);
    f!(item_paths);
    out.join("; ")
}

/// The single-file case of `watch --backend jit`: FileId 0 (its first item's
/// node range starts at id 0), edits at the start, middle and end; the
/// incremental check equals a full check (diagnostics and facts), and the
/// bodies before the change are reused.
#[test]
fn single_file_with_file_id_zero_equals_a_full_check() {
    use ravum_lang_sema::syntax::parser::parse_file;
    use ravum_lang_sema::syntax::source::SourceMap;
    let base = "fn a(x: i64) -> i64 effects() {\n    return x + 1;\n}\n\nfn b(x: i64) -> i64 effects() {\n    return a(x) * 2;\n}\n\nfn c(x: i64) -> i64 effects() {\n    return b(x) - a(x);\n}\n\nfn check() -> i64 effects() {\n    return c(3);\n}\n";
    let run = |src: &str, prev| {
        let mut sources = SourceMap::new();
        let id = sources.add("src/lib.rv", src);
        assert_eq!(id, 0);
        let parsed = parse_file(id, src);
        let warm = check_package(prev, &parsed.program, &sources, &options());
        let cold = check(&parsed.program, &sources, &options());
        (warm, cold)
    };
    let ((r0, s0, _), _) = run(base, None);
    assert!(r0.checked.is_some());
    let mut reused = 0;
    for (what, from, to) in [
        ("start", "return x + 1;", "return x + 5;"),
        ("middle", "return a(x) * 2;", "return a(x) * 3;"),
        ("end", "return c(3);", "return c(4);"),
        ("error", "return c(3);", "return true;"),
    ] {
        let src = base.replace(from, to);
        let ((warm, _, st), cold) = run(&src, Some(&s0));
        reused += st.reused_bodies;
        assert_eq!(norm_diags(&warm), norm_diags(&cold), "{what}");
        assert_eq!(
            warm.checked.as_ref().map(|c| norm_facts(&c.facts)),
            cold.checked.as_ref().map(|c| norm_facts(&c.facts)),
            "{what}: facts"
        );
    }
    // `end`: a, b, c are before the change; `middle`: a.
    assert!(reused >= 4, "reused {reused}");
}

/// `W-TYP-CERTAIN-PANIC` reads callee clauses and constants from other items: a
/// warm check gives the same warnings as a full one, including for reused
/// callers.
#[test]
fn certain_faults_of_a_warm_check_equal_a_full_one() {
    use ravum_lang_sema::certain_faults::certain_faults;
    use ravum_lang_sema::syntax::{parser::parse_file, source::SourceMap};

    let base = "fn a() -> i64 effects() {\n    return 1 / D;\n}\n\nfn b() -> i64 effects() {\n    return half(3);\n}\n\nfn c(v: [i64; 4]) -> i64 effects() {\n    return v[3];\n}\n\nconst D: i64 = 1;\n\nfn half(n: i64) -> i64 effects()\n    requires n > 0\n{\n    return n / 2;\n}\n";
    let run = |src: &str, prev| {
        let mut sources = SourceMap::new();
        let id = sources.add("src/lib.rv", src);
        let parsed = parse_file(id, src);
        let (warm, state, stats) = check_package(prev, &parsed.program, &sources, &options());
        let cold = check(&parsed.program, &sources, &options());
        let shown = |d: &ravum_lang_sema::syntax::diag::DiagnosticBag| {
            d.iter()
                .map(|d| (d.code.clone(), d.span, d.message.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(&warm.diags), shown(&cold.diags), "{src}");
        let warm = certain_faults(&warm.checked.expect("warm check"));
        assert_eq!(warm, certain_faults(&cold.checked.expect("cold check")));
        (warm.len(), state, stats)
    };
    let (found, state, _) = run(base, None);
    assert_eq!(found, 0);
    let mut reused = 0;
    for (from, to, expected) in [
        ("const D: i64 = 1;", "const D: i64 = 0;", 1),
        ("requires n > 0", "requires n > 5", 1),
        ("[i64; 4]", "[i64; 3]", 1),
        ("return v[3];", "return v[1] / 0;", 1),
    ] {
        let (found, _, stats) = run(&base.replace(from, to), Some(&state));
        assert_eq!(found, expected, "{to}");
        reused += stats.reused_bodies;
    }
    assert!(reused > 0, "no body was reused");

    // Past the budget of its call, a false clause stays silent, warm or cold.
    let long = "    requires n > 0\n".repeat(100) + "    requires n > 5\n";
    let (found, _, _) = run(&base.replace("    requires n > 0\n", &long), Some(&state));
    assert_eq!(found, 0);
}

#[test]
fn same_size_facts_from_another_check_are_not_reused() {
    use ravum_lang_sema::syntax::{parser::parse_file, source::SourceMap};

    let source = "fn value() -> i64 { return 1; }";
    let mut sources = SourceMap::new();
    let file = sources.add("src/lib.rv", source);
    let parsed = parse_file(file, source);
    let (first, state, _, _) =
        check_package_with_facts(None, None, parsed.program.clone(), &sources, &options());
    let first = first.checked.unwrap();
    let foreign = check(&parsed.program, &sources, &options())
        .checked
        .unwrap();
    assert_eq!(norm_facts(&first.facts), norm_facts(&foreign.facts));

    let (result, _, stats, _) = check_package_with_facts(
        Some(&state),
        Some(foreign.facts),
        parsed.program,
        &sources,
        &options(),
    );
    assert_eq!(stats.full.as_deref(), Some("previous facts unavailable"));
    assert_eq!(stats.reused_bodies, 0);
    assert_eq!(
        norm_facts(&result.checked.unwrap().facts),
        norm_facts(&first.facts)
    );
}

#[test]
fn same_source_rechecks_spawn_targets_and_real_time_bodies() {
    use ravum_lang_sema::syntax::{parser::parse_file, source::SourceMap};

    let thread_source = r#"
use std::thread;
fn worker(value: i64) -> i64 { return value; }
fn run_worker() -> i64 {
    let child: JoinHandle<i64> = thread::spawn(worker, 7);
    return thread::join(child);
}
"#;
    let mut sources = SourceMap::new();
    let file = sources.add("src/lib.rv", thread_source);
    let parsed = parse_file(file, thread_source);
    let (cold, state, _) = check_package(None, &parsed.program, &sources, &options());
    assert_eq!(cold.checked.as_ref().unwrap().facts.spawn_targets.len(), 1);
    let (warm, _, stats) = check_package(Some(&state), &parsed.program, &sources, &options());
    assert_eq!(stats.checked_bodies, 1, "the spawning body must be checked");
    assert_eq!(
        warm.checked.unwrap().facts.spawn_targets,
        cold.checked.unwrap().facts.spawn_targets
    );

    let mut rt = options();
    rt.profile = ravum_lang_sema::Profile::Rt;
    let rt_source = "fn identity(x: i64) -> i64 { return x; }";
    let mut sources = SourceMap::new();
    let file = sources.add("src/lib.rv", rt_source);
    let parsed = parse_file(file, rt_source);
    let (first, state, _) = check_package(None, &parsed.program, &sources, &rt);
    assert!(first.checked.is_some());
    let (warm, _, stats) = check_package(Some(&state), &parsed.program, &sources, &rt);
    assert!(warm.checked.is_some());
    assert_eq!(stats.reused_bodies, 0);
    assert_eq!(
        stats.full.as_deref(),
        Some("real-time trap check requires fresh body facts")
    );
}

#[test]
fn changing_check_profile_forces_a_complete_check() {
    use ravum_lang_sema::syntax::{parser::parse_file, source::SourceMap};
    let text = "fn identity(x: i64) -> i64 { return x; }";
    let mut sources = SourceMap::new();
    let file = sources.add("src/lib.rv", text);
    let parsed = parse_file(file, text);
    let (first, state, _) = check_package(None, &parsed.program, &sources, &options());
    assert!(first.checked.is_some());

    let mut next = options();
    next.profile = ravum_lang_sema::Profile::Pure;
    let (warm, _, stats) = check_package(Some(&state), &parsed.program, &sources, &next);
    let cold = check(&parsed.program, &sources, &next);
    assert_eq!(stats.full.as_deref(), Some("check options changed"));
    assert_eq!(stats.reused_bodies, 0);
    assert_eq!(norm_diags(&warm), norm_diags(&cold));
    assert_eq!(
        warm.checked.as_ref().map(|c| norm_facts(&c.facts)),
        cold.checked.as_ref().map(|c| norm_facts(&c.facts))
    );
}

/// TYP-11.8 reads the links of every body: a reused one must not hide an
/// endless instantiation that an edit closes elsewhere.
#[test]
fn an_edit_closing_a_generic_recursion_is_seen_through_unchanged_bodies() {
    use ravum_lang_incr::driver::{check_cold, check_incremental};
    use ravum_lang_sema::syntax::{parser::parse_file, source::SourceMap};

    let parse = |text: &str| {
        let mut sources = SourceMap::new();
        let file = sources.add("src/lib.rv", text);
        (parse_file(file, text).program, sources)
    };
    let codes = |diags: &[ravum_lang_sema::syntax::Diagnostic]| {
        diags.iter().map(|d| d.code.clone()).collect::<Vec<_>>()
    };
    let before =
        "fn f<T>(x: T, n: i64) -> i64 { if n > 0 { return h(Some(x), n - 1); } return n; }\n\
                  fn h<T>(x: T, n: i64) -> i64 { return g(x, n); }\n\
                  fn g<T>(x: T, n: i64) -> i64 { return n; }\n";
    let after = before.replace("{ return n; }\n", "{ return f(x, n); }\n");

    let (program, sources) = parse(before);
    let (first, state, _) = check_package(None, &program, &sources, &options());
    assert!(
        first.checked.is_some(),
        "{:?}",
        codes(first.diags.as_slice())
    );
    let (program, sources) = parse(&after);
    let (warm, _, _) = check_package(Some(&state), &program, &sources, &options());
    assert!(codes(warm.diags.as_slice()).contains(&"E-TYP-RECURSIVE".to_string()));

    let (_, cache, _) = check_incremental(None, before);
    let (diags, _, _) = check_incremental(Some(&cache), &after);
    assert_eq!(codes(&diags), codes(&check_cold(&after)));
    assert!(codes(&diags).contains(&"E-TYP-RECURSIVE".to_string()));
}

/// EFF-4.13: the incremental path (also the language server's) reports a
/// recursion that an edit introduces under `rt`.
#[test]
fn an_edit_introducing_recursion_is_refused_incrementally_under_rt() {
    use ravum_lang_sema::syntax::{parser::parse_file, source::SourceMap};
    let parse = |text: &str| {
        let mut sources = SourceMap::new();
        let file = sources.add("src/lib.rv", text);
        (parse_file(file, text).program, sources)
    };
    let mut rt = options();
    rt.profile = Profile::Rt;
    let before = "fn a(x: i64) -> i64 { return b(x); }\nfn b(x: i64) -> i64 { return x; }\n";
    let after = before.replace("{ return x; }", "{ return a(x); }");
    let (program, sources) = parse(before);
    let (first, state, _) = check_package(None, &program, &sources, &rt);
    assert!(first.checked.is_some());
    let (program, sources) = parse(&after);
    let (warm, _, _) = check_package(Some(&state), &program, &sources, &rt);
    assert!(warm.diags.iter().any(|d| d.code == "E-RT-RECURSION"));
}

/// Cached and new diagnostics together can pass a file's budget: the warm
/// check must keep the same ones as a full check, with the same count.
#[test]
fn a_file_over_its_diagnostic_budget_equals_a_full_check() {
    let root = std::env::temp_dir().join(format!("rv-incr-budget-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("ravum.toml"),
        "[package]\nname = \"budget\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    let body: String = (0..90)
        .map(|i| format!("fn f{i}() -> () effects() {{\n    let v = {i};\n}}\n"))
        .collect();
    let base = BTreeMap::from([(
        "main.rv",
        format!("fn main() -> () effects() {{\n}}\n{body}"),
    )]);
    std::fs::write(root.join("src/main.rv"), &base["main.rv"]).unwrap();
    let mut ids = BTreeMap::new();
    let mut cache = ParseCache::default();
    let b = load(&root, &base, &mut cache, &mut ids);
    let (r0, state, _) = check_package(None, b.program.as_ref().unwrap(), &b.sources, &options());
    assert!(r0.checked.is_some());

    let more: String = (0..30).map(|i| format!("    let w{i} = 0;\n")).collect();
    let files = BTreeMap::from([(
        "main.rv",
        format!(
            "{}fn extra() -> () effects() {{\n{more}}}\n",
            base["main.rv"]
        ),
    )]);
    let w = load(&root, &files, &mut cache, &mut ids);
    let program = w.program.as_ref().unwrap();
    let (warm, _, _) = check_package(Some(&state), program, &w.sources, &options());
    let cold = check(program, &w.sources, &options());
    assert_eq!(norm_diags(&warm), norm_diags(&cold));
    assert_eq!(warm.diags.reported(), 101 + 20);
    let _ = std::fs::remove_dir_all(&root);
}

/// The clone remedy of a move diagnostic depends on the moved type and on the
/// function's own effects: a warm check prints the same note as a full one.
#[test]
fn a_move_remedy_equals_a_full_check_after_each_edit() {
    use ravum_lang_sema::syntax::{parser::parse_file, source::SourceMap};
    let base = "struct Inner {\n    t: String,\n}\nstruct S {\n    i: Inner,\n}\n\
                fn twice() {\n    let v = S { i: Inner { t: String::from(\"a\") } };\n    \
                let _a = v;\n    let _b = v;\n}\n\
                fn other() -> i64 {\n    return 1;\n}\n";
    let edits = [
        ("base", base.to_string(), true),
        ("other body", base.replace("return 1;", "return 2;"), true),
        (
            "component becomes a resource",
            base.replace("t: String,", "t: Channel<i64>,")
                .replace("String::from(\"a\")", "sync::channel()")
                .replace("struct Inner", "use std::sync;\nstruct Inner"),
            false,
        ),
        (
            "a user clone appears",
            format!("{base}impl S {{\n    fn clone(&self) -> i64 {{\n        1\n    }}\n}}\n"),
            false,
        ),
        ("back", base.to_string(), true),
    ];
    let mut state = None;
    for (what, text, advised) in edits {
        let mut sources = SourceMap::new();
        let file = sources.add("src/lib.rv", &text);
        let program = parse_file(file, &text).program;
        let (warm, next, _) = check_package(state.as_ref(), &program, &sources, &options());
        let cold = check(&program, &sources, &options());
        assert_eq!(norm_diags(&warm), norm_diags(&cold), "{what}");
        let notes = format!("{:?}", norm_diags(&cold));
        assert_eq!(notes.contains("v.clone()"), advised, "{what}: {notes}");
        state = Some(next);
    }
}

/// `W-CONC-DROPPED-HANDLE` reads the type of a call to another item: a warm
/// check warns like a full one, including in reused bodies.
#[test]
fn dropped_handles_of_a_warm_check_equal_a_full_one() {
    use ravum_lang_sema::syntax::diag::DROPPED_HANDLE_CODE;
    use ravum_lang_sema::syntax::{parser::parse_file, source::SourceMap};

    let base = "use std::thread;\n\nfn work(n: i64) -> i64 effects() {\n    return n;\n}\n\nfn a() -> () effects(thread, alloc) {\n    thread::spawn(work, 1);\n}\n\nfn b() -> () effects(thread, alloc) {\n    for i in 0i64..2 {\n        let h = start(i);\n    }\n}\n\nfn start(n: i64) -> JoinHandle<i64> effects(thread, alloc) {\n    return thread::spawn(work, n);\n}\n";
    let run = |src: &str, prev| {
        let mut sources = SourceMap::new();
        let id = sources.add("src/lib.rv", src);
        let parsed = parse_file(id, src);
        let (warm, state, stats) = check_package(prev, &parsed.program, &sources, &options());
        let cold = check(&parsed.program, &sources, &options());
        assert_eq!(norm_diags(&warm), norm_diags(&cold), "{src}");
        let warned = warm
            .diags
            .iter()
            .filter(|d| d.code == DROPPED_HANDLE_CODE)
            .count();
        (warned, state, stats)
    };
    let (warned, state, _) = run(base, None);
    assert_eq!(warned, 2);
    let (warned, _, stats) = run(
        &base.replace("spawn(work, n)", "spawn(work, n + 1)"),
        Some(&state),
    );
    assert_eq!(warned, 2);
    assert!(stats.reused_bodies > 0, "no body was reused");
}
