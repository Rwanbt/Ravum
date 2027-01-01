//! T13 step 3: incremental check of a **package** (several files) with
//! complete facts.
//!
//! The loader reuses the parse of a file whose text (and `FileId`) did not
//! change, so every `NodeId` of that file is the same as in the previous
//! check. A function body is not checked again when:
//! * the previous check of it is cached and its ids are stable (below);
//! * every item its facts refer to (call targets, resolved items, user types)
//!   is a prelude type or has a stable id;
//! * none of its identifiers names an item of an edited file whose
//!   interface changed, appeared or disappeared, nor an item whose signature
//!   or definition leads to such a name (name-based, conservative).
//!
//! Its facts are copied from the previous check ([`Facts::merge_reused`]):
//! the result is a complete `CheckedProgram`, usable by every consumer
//! (codegen, JIT, LSP). `tests/package_cold_warm.rs` checks, over generated
//! multi-file packages and many edits, that the diagnostics **and the
//! facts** equal those of a full check.
//!
//! Ids are stable in an unchanged file, in an edited file whose tokens are
//! the same (comments and layout only: the spans of the reused facts are
//! moved, and a body with a diagnostic there is checked again), and, in any
//! other edited file, up to the last item before the first changed byte.
//!
//! "The previous check" is the last one that succeeded: a rejected version
//! leaves it in place, so correcting the source costs what differs from the
//! last accepted one.
//!
//! Fail-closed: a full check when there is no previous complete check, when
//! a fingerprint cannot be planned or a structural item (`use`, `mod`)
//! changed, when an error lies outside every function, or when a
//! `&'static str` status changed.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ravum_lang_sema::check::check_reusing_owned;
use ravum_lang_sema::facts::{
    CallTarget, Effect, EffectSet, Facts, MethodTarget, Resolution, ReusedBody,
};
use ravum_lang_sema::syntax::ast::{Item, ItemKind, NodeId, Program};
use ravum_lang_sema::syntax::diag::{Diagnostic, DiagnosticBag, Severity, DIAGNOSTIC_BUDGET};
use ravum_lang_sema::syntax::source::SourceMap;
use ravum_lang_sema::syntax::token::{Token, TokenKind};
use ravum_lang_sema::syntax::{lexer, Span};
use ravum_lang_sema::{CheckOptions, CheckResult, CheckedProgram, Type};

use crate::{fingerprint_source, FileFingerprints, ItemClass, ItemInfo};

fn file_of(id: NodeId) -> u32 {
    (id >> 32) as u32
}

#[derive(Debug, Clone)]
struct FnCache {
    diags: Vec<Diagnostic>,
    direct: EffectSet,
    callees: Vec<NodeId>,
    used_imports: Vec<String>,
    static_str: bool,
    /// The body passes its type parameters on (TYP-11.8): never reused.
    generic_link: bool,
    identifiers: Option<BTreeSet<String>>,
    /// Per file the function's facts refer to, the largest node id referred
    /// to there (T13: reuse inside an edited file needs it in the prefix).
    refs: BTreeMap<u32, NodeId>,
}

/// What the next check of the same package reuses: the last successful one.
pub struct PackageState {
    texts: BTreeMap<u32, String>,
    fingerprints: BTreeMap<u32, Arc<FileFingerprints>>,
    /// The previous complete facts, when this state keeps them
    /// ([`check_package`], or after a rejected check);
    /// [`check_package_with_facts`] otherwise leaves them to the caller.
    facts: Option<Facts>,
    /// Identity of the completed check, also held by its facts.
    snapshot: Option<Arc<()>>,
    options: CheckOptions,
    fns: BTreeMap<NodeId, Arc<FnCache>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageStats {
    pub checked_bodies: usize,
    pub reused_bodies: usize,
    /// Of `reused_bodies`, those of an edited file (before its first change).
    pub reused_in_edited_files: usize,
    pub full: Option<String>,
}

/// Function items (any nesting) with their file and span, and every item id
/// per file (for the node ranges).
fn collect(
    items: &[Item],
    fns: &mut Vec<(NodeId, Span)>,
    ids: &mut BTreeMap<u32, Vec<NodeId>>,
    all: &mut Vec<(NodeId, Span)>,
) {
    for item in items {
        ids.entry(file_of(item.id)).or_default().push(item.id);
        all.push((item.id, item.span));
        match &item.kind {
            ItemKind::Fn(_) => fns.push((item.id, item.span)),
            ItemKind::Impl(imp) => collect(&imp.items, fns, ids, all),
            ItemKind::Mod(m) => collect(&m.items, fns, ids, all),
            _ => {}
        }
    }
}

/// Node range `[lo, hi]` (inclusive) of item `id`: the parser numbers nodes
/// in reading order and gives an item its id after its children, so its
/// nodes follow the previous item of its file (or start the file).
fn range_of(id: NodeId, ids: &BTreeMap<u32, Vec<NodeId>>) -> (NodeId, NodeId) {
    let file = file_of(id);
    let lo = ids
        .get(&file)
        .and_then(|v| v.partition_point(|x| *x < id).checked_sub(1).map(|i| v[i]))
        .map(|prev| prev + 1)
        .unwrap_or((file as u64) << 32);
    (lo, id)
}

/// Per referred file, the largest node id that the facts of the nodes in
/// `[lo, hi]` refer to (a local counts as the function itself).
fn refs_of(f: &Facts, (lo, hi): (NodeId, NodeId)) -> BTreeMap<u32, NodeId> {
    let mut ids: BTreeSet<NodeId> = BTreeSet::new();
    let mut files = BTreeSet::new();
    let r = lo..=hi;
    for (_, t) in f
        .expr_types
        .range(r.clone())
        .chain(f.pat_types.range(r.clone()))
        .chain(f.type_nodes.range(r.clone()))
    {
        type_ids(t, &mut ids);
    }
    for (_, res) in f.resolutions.range(r.clone()) {
        match res {
            Resolution::Item { item } => {
                ids.insert(*item);
            }
            Resolution::Variant { enum_item, .. } => {
                ids.insert(*enum_item);
            }
            Resolution::Local { decl, .. } => {
                files.insert(decl.file);
            }
            _ => {}
        }
    }
    for (_, c) in f.calls.range(r.clone()) {
        match c {
            CallTarget::UserFn { item } => {
                ids.insert(*item);
            }
            CallTarget::VariantCtor { enum_item, .. } => {
                ids.insert(*enum_item);
            }
            _ => {}
        }
    }
    for (_, m) in f.methods.range(r) {
        if let MethodTarget::User { item } = m {
            ids.insert(*item);
        }
    }
    let mut out: BTreeMap<u32, NodeId> = BTreeMap::new();
    for file in files {
        // A local is declared in the function itself, or (defensively) at
        // the largest id of its file.
        let m = if file == file_of(hi) { hi } else { NodeId::MAX };
        out.insert(file, m);
    }
    // Prelude types have fixed ids outside every file: they never move.
    for id in ids.into_iter().filter(|id| file_of(*id) != u32::MAX) {
        let e = out.entry(file_of(id)).or_insert(id);
        *e = (*e).max(id);
    }
    out
}

/// The significant tokens of a file (no comments).
fn tokens(file: u32, text: &str) -> Vec<Token> {
    let (mut t, _) = lexer::lex(file, text, false);
    t.retain(|t| !matches!(t.kind, TokenKind::Comment(_)));
    t
}

/// An edited file holding the same tokens as before: where its spans went.
struct Moved {
    old: Vec<Token>,
    new: Vec<Token>,
}

impl Moved {
    fn between(file: u32, old: &str, new: &str) -> Option<Moved> {
        let (old, new) = (tokens(file, old), tokens(file, new));
        let same = old.len() == new.len() && old.iter().zip(&new).all(|(a, b)| a.kind == b.kind);
        same.then_some(Moved { old, new })
    }

    fn span(&self, s: Span) -> Span {
        let first = self.old.partition_point(|t| t.span.start < s.start);
        let last = self.old.partition_point(|t| t.span.end < s.end);
        match (self.old.get(first), self.old.get(last)) {
            (Some(a), Some(b)) if a.span.start == s.start && b.span.end == s.end => Span {
                file: s.file,
                start: self.new[first].span.start,
                end: self.new[last].span.end,
            },
            // Facts hold token-aligned spans; anything else is not moved.
            _ => s,
        }
    }
}

fn type_ids(t: &Type, out: &mut BTreeSet<NodeId>) {
    match t {
        Type::Nominal { def, args, .. } => {
            out.insert(*def);
            for a in args {
                type_ids(a, out);
            }
        }
        Type::Ref { inner, .. }
        | Type::Slice(inner)
        | Type::Vec(inner)
        | Type::Option(inner)
        | Type::Array { elem: inner, .. } => type_ids(inner, out),
        Type::Tuple(items) => items.iter().for_each(|i| type_ids(i, out)),
        Type::Result(a, b) => {
            type_ids(a, out);
            type_ids(b, out);
        }
        _ => {}
    }
}

/// Names of items whose interface differs between two fingerprints of a
/// file (added, removed or changed); `None` when not plannable.
fn changed_names(
    old: Option<&FileFingerprints>,
    new: &FileFingerprints,
) -> Option<BTreeSet<String>> {
    if new.unplannable.is_some() || old.is_some_and(|o| o.unplannable.is_some()) {
        return None;
    }
    let mut out = BTreeSet::new();
    let empty = BTreeMap::new();
    let old_items = old.map(|o| &o.items).unwrap_or(&empty);
    for (k, n) in &new.items {
        match old_items.get(k) {
            Some(o) if o.interface == n.interface => {}
            Some(o) if !o.variants.is_empty() || !n.variants.is_empty() => {
                out.insert(n.name.clone());
                out.extend(o.variants.iter().chain(&n.variants).cloned());
            }
            Some(o) if o.class == ItemClass::Structural || n.class == ItemClass::Structural => {
                return None
            }
            _ => {
                if n.class == ItemClass::Structural {
                    return None;
                }
                out.insert(n.name.clone());
                out.extend(n.variants.iter().cloned());
            }
        }
    }
    for (k, o) in old_items {
        if !new.items.contains_key(k) {
            if o.class == ItemClass::Structural {
                return None;
            }
            out.insert(o.name.clone());
            out.extend(o.variants.iter().cloned());
        }
    }
    Some(out)
}

/// Add to `names`, to the fixpoint, every item of the package whose signature
/// or definition mentions one of them: a body reaches a changed type through
/// an item it names (`g() -> S`, `S { t: T }`) without writing that type.
fn propagate(names: &mut BTreeSet<String>, files: &BTreeMap<u32, Arc<FileFingerprints>>) {
    // Identifier -> the items whose signature or definition mentions it.
    let mut users: BTreeMap<&str, Vec<&ItemInfo>> = BTreeMap::new();
    for item in files.values().flat_map(|f| f.items.values()) {
        for r in &item.type_refs {
            users.entry(r).or_default().push(item);
        }
    }
    let mut pending: Vec<String> = names.iter().cloned().collect();
    while let Some(name) = pending.pop() {
        for item in users.get(name.as_str()).into_iter().flatten() {
            for n in std::iter::once(&item.name).chain(&item.variants) {
                if names.insert(n.clone()) {
                    pending.push(n.clone());
                }
            }
        }
    }
}

/// Sorted, disjoint union of inclusive node ranges.
fn merged_ranges(ranges: impl Iterator<Item = (NodeId, NodeId)>) -> Vec<(NodeId, NodeId)> {
    let mut v: Vec<(NodeId, NodeId)> = ranges.collect();
    v.sort_unstable();
    let mut out: Vec<(NodeId, NodeId)> = Vec::with_capacity(v.len());
    for (lo, hi) in v {
        match out.last_mut() {
            Some(last) if lo <= last.1.saturating_add(1) => last.1 = last.1.max(hi),
            _ => out.push((lo, hi)),
        }
    }
    out
}

/// Whether `n` lies in one of the sorted, disjoint `ranges` (binary search).
#[cfg(test)]
fn in_ranges(ranges: &[(NodeId, NodeId)], n: NodeId) -> bool {
    let i = ranges.partition_point(|(lo, _)| *lo <= n);
    i > 0 && n <= ranges[i - 1].1
}

fn inside(outer: Span, s: Span) -> bool {
    outer.file == s.file && outer.start <= s.start && s.end <= outer.end
}

/// Check the loaded package `program`, reusing `prev` where sound.
pub fn check_package(
    prev: Option<&PackageState>,
    program: &Program,
    sources: &SourceMap,
    options: &CheckOptions,
) -> (CheckResult, PackageState, PackageStats) {
    let old = prev.and_then(|p| p.facts.clone());
    let (result, mut state, stats, _) =
        check_package_with_facts(prev, old, program.clone(), sources, options);
    if let Some(c) = &result.checked {
        state.facts = Some(c.facts.clone());
    }
    (result, state, stats)
}

/// A warm check whose facts are held once, for a caller that checks an owned
/// program again and again (`watch --backend jit`): they are moved into the
/// next check instead of copied, and handed back by [`RetainedCheck::keep`].
/// Facts not handed back only make the next check a complete one.
#[derive(Default)]
pub struct RetainedCheck {
    state: Option<PackageState>,
    facts: Option<Facts>,
    reused: usize,
}

impl RetainedCheck {
    pub fn check(
        &mut self,
        program: Program,
        sources: &SourceMap,
        options: &CheckOptions,
    ) -> (CheckResult, PackageStats) {
        // After a rejected check the state holds them.
        let facts = self
            .facts
            .take()
            .or_else(|| self.state.as_mut().and_then(|s| s.facts.take()));
        let (result, state, stats, _) =
            check_package_with_facts(self.state.as_ref(), facts, program, sources, options);
        self.state = Some(state);
        self.reused = stats.reused_bodies;
        (result, stats)
    }

    /// Give back the facts of the last successful check once consumed.
    pub fn keep(&mut self, facts: Facts) {
        self.facts = Some(facts);
    }

    /// Bodies the last check took from the previous one.
    pub fn reused_bodies(&self) -> usize {
        self.reused
    }

    /// Whether a previous check left something to start from.
    pub fn is_warm(&self) -> bool {
        self.state.is_some()
    }
}

/// [`check_package`] where the caller keeps the facts (P0-A): `prev_facts`
/// are the facts of the check that produced `prev`, moved in, and the
/// returned state does not copy the new ones. Facts whose size stamp does
/// not match `prev` are refused and the check is complete. The program is
/// moved in (no copy of the AST) and handed back when the result has no
/// `CheckedProgram` to hold it.
pub fn check_package_with_facts(
    prev: Option<&PackageState>,
    prev_facts: Option<Facts>,
    program: Program,
    sources: &SourceMap,
    options: &CheckOptions,
) -> (CheckResult, PackageState, PackageStats, Option<Program>) {
    let matches = |facts: &Facts| {
        prev.and_then(|p| p.snapshot.as_ref())
            .is_some_and(|id| Arc::ptr_eq(id, &facts.snapshot_identity()))
    };
    // After a rejected check the state itself holds the facts.
    let prev_facts = prev_facts
        .filter(matches)
        .or_else(|| prev.and_then(|p| p.facts.clone()).filter(matches));
    let mut moved: BTreeMap<u32, Moved> = BTreeMap::new();
    let mut fns = Vec::new();
    let mut ids = BTreeMap::new();
    let mut all_items = Vec::new();
    collect(&program.root.items, &mut fns, &mut ids, &mut all_items);
    // `collect` visits enclosing items before their children, but parser
    // IDs are assigned in the opposite order.
    for file_ids in ids.values_mut() {
        file_ids.sort_unstable();
    }
    let files: BTreeSet<u32> = fns
        .iter()
        .map(|(id, _)| file_of(*id))
        .chain(ids.keys().copied())
        .collect();
    let texts: BTreeMap<u32, String> = files
        .iter()
        .filter_map(|f| sources.file(*f).map(|sf| (*f, sf.text.to_string())))
        .collect();
    // A fingerprint depends on the text only: an unchanged file keeps the
    // previous one instead of being fingerprinted again.
    let fingerprints: BTreeMap<u32, Arc<FileFingerprints>> = texts
        .iter()
        .map(|(f, t)| {
            let old = prev
                .filter(|p| p.texts.get(f) == Some(t))
                .and_then(|p| p.fingerprints.get(f));
            (
                *f,
                old.cloned()
                    .unwrap_or_else(|| Arc::new(fingerprint_source(t))),
            )
        })
        .collect();

    let mut full: Option<String> = None;
    let mut reuse: BTreeMap<NodeId, ReusedBody> = BTreeMap::new();
    match prev {
        None => full = Some("first check".into()),
        Some(p) if p.options.profile != options.profile || p.options.edition != options.edition => {
            full = Some("check options changed".into());
        }
        Some(_) if options.profile == ravum_lang_sema::Profile::Rt => {
            // Trap checking runs before the cached body facts are merged.
            full = Some("real-time trap check requires fresh body facts".into());
        }
        Some(p) if p.snapshot.is_none() => full = Some("no successful previous check".into()),
        Some(_) if prev_facts.is_none() => full = Some("previous facts unavailable".into()),
        Some(p) => {
            let unchanged: BTreeSet<u32> = texts
                .iter()
                .filter(|(f, t)| p.texts.get(f) == Some(*t))
                .map(|(f, _)| *f)
                .collect();
            let mut names = BTreeSet::new();
            let mut plannable = true;
            for (f, fp) in &fingerprints {
                if unchanged.contains(f) {
                    continue;
                }
                match changed_names(p.fingerprints.get(f).map(Arc::as_ref), fp) {
                    Some(n) => names.extend(n),
                    None => plannable = false,
                }
            }
            for (f, fp) in &p.fingerprints {
                if !fingerprints.contains_key(f) {
                    names.extend(fp.items.values().map(|i| i.name.clone()));
                }
            }
            propagate(&mut names, &fingerprints);
            // T13: in an edited file, the nodes of the items that end before
            // the first changed byte keep their ids and spans (the parser
            // numbers in reading order): `bound[f]` is the largest such
            // item id. A file with nothing before the change has no bound.
            let mut bound: BTreeMap<u32, NodeId> = BTreeMap::new();
            for (f, t) in &texts {
                if unchanged.contains(f) {
                    continue;
                }
                let Some(old) = p.texts.get(f) else { continue };
                if let Some(m) = Moved::between(*f, old, t) {
                    moved.insert(*f, m);
                    continue;
                }
                let prefix = old
                    .bytes()
                    .zip(t.bytes())
                    .take_while(|(a, b)| a == b)
                    .count() as u32;
                // Margin of one byte: a token touching the change could lex
                // differently.
                if let Some(b) = all_items
                    .iter()
                    .filter(|(id, s)| file_of(*id) == *f && s.end < prefix)
                    .map(|(id, _)| *id)
                    .max()
                {
                    bound.insert(*f, b);
                }
            }
            let stable = |id: NodeId| {
                let f = file_of(id);
                unchanged.contains(&f)
                    || moved.contains_key(&f)
                    || bound.get(&f).is_some_and(|b| id <= *b)
            };
            if !plannable {
                full = Some("an edited file cannot be planned".into());
            } else {
                for (id, _) in &fns {
                    if !stable(*id) {
                        continue;
                    }
                    let Some(c) = p.fns.get(id) else { continue };
                    // The effects pass validates spawn targets before reused
                    // body facts are merged. Recheck potential spawners.
                    if c.direct.contains(Effect::Thread) || c.generic_link {
                        continue;
                    }
                    if !c.refs.iter().all(|(f, m)| {
                        unchanged.contains(f)
                            || moved.contains_key(f)
                            || bound.get(f).is_some_and(|b| m <= b)
                    }) || !c.callees.iter().all(|x| stable(*x))
                    {
                        continue;
                    }
                    // Its diagnostics are not relocated.
                    if c.diags.iter().any(|d| {
                        moved.contains_key(&d.span.file)
                            || d.notes
                                .iter()
                                .any(|n| n.span.is_some_and(|s| moved.contains_key(&s.file)))
                    }) {
                        continue;
                    }
                    // The stable-id check guarantees the old body
                    // tokens, including its identifier set, did not change.
                    let Some(idents) = &c.identifiers else {
                        continue;
                    };
                    if idents.iter().any(|n| names.contains(n)) {
                        continue;
                    }
                    reuse.insert(
                        *id,
                        ReusedBody {
                            direct: c.direct.clone(),
                            edges: c.callees.clone(),
                            used_imports: c.used_imports.clone(),
                            static_str: c.static_str,
                        },
                    );
                }
            }
        }
    }

    let mut reused: BTreeSet<NodeId> = reuse.keys().copied().collect();
    let run = |program: Program, reuse: BTreeMap<NodeId, ReusedBody>| {
        check_reusing_owned(program, sources, options, reuse)
    };
    let (mut result, mut df, mut back) = run(program, reuse);
    let outside = |r: &CheckResult| {
        r.diags
            .iter()
            .any(|d| d.severity == Severity::Error && !fns.iter().any(|(_, s)| inside(*s, d.span)))
    };
    let static_changed = |df: &ravum_lang_sema::check::DriverFacts| {
        prev.is_some_and(|p| {
            fns.iter().any(|(id, _)| {
                !reused.contains(id)
                    && p.fns
                        .get(id)
                        .is_some_and(|c| c.static_str != df.static_str_fns.contains(id))
            })
        })
    };
    let generic_transfer = !df.generic_transfer_fns.is_empty();
    // Which diagnostics a file's budget keeps depends on the order they
    // arrive in, which only a full check reproduces.
    let over_budget = |r: &CheckResult, reused: &BTreeSet<NodeId>| {
        let mut per_file: BTreeMap<_, usize> = BTreeMap::new();
        let cached = reused
            .iter()
            .filter_map(|id| prev.and_then(|p| p.fns.get(id)))
            .flat_map(|c| c.diags.iter());
        for d in r.diags.iter().chain(cached) {
            *per_file.entry(d.span.file).or_default() += 1;
        }
        r.diags.iter().any(DiagnosticBag::is_budget_marker)
            || per_file.values().any(|n| *n > DIAGNOSTIC_BUDGET)
    };
    if !reused.is_empty()
        && (outside(&result)
            || static_changed(&df)
            || generic_transfer
            || over_budget(&result, &reused))
    {
        full = Some("package-wide stop, changed `&'static str` status or a generic channel".into());
        reused.clear();
        if let Some(program) = back
            .take()
            .or_else(|| result.checked.take().map(|c| c.program))
        {
            (result, df, back) = run(program, BTreeMap::new());
        }
    }

    // Diagnostics of the reused bodies (their file is unchanged: same spans).
    let prev_fns = prev.map(|p| &p.fns);
    let mut diags = result.diags.into_vec();
    for id in reused.iter() {
        diags.extend(
            prev_fns.expect("reuse implies a cache")[id]
                .diags
                .iter()
                .cloned(),
        );
    }
    diags.sort_by(|a, b| {
        (a.span.file, a.span.start, &a.code, &a.message).cmp(&(
            b.span.file,
            b.span.start,
            &b.code,
            &b.message,
        ))
    });
    let omitted = diags.iter().any(DiagnosticBag::is_budget_marker);
    let mut bag = DiagnosticBag::new();
    for d in diags.iter().cloned() {
        bag.push(d);
    }

    // Complete the facts with the reused bodies'.
    let mut checked: Option<CheckedProgram> = result.checked;
    let mut prev_facts = prev_facts;
    if let Some(c) = checked.as_mut() {
        if !reused.is_empty() {
            let mut old = prev_facts.take().expect("reuse implies previous facts");
            if !moved.is_empty() {
                old.relocate_spans(|s| moved.get(&s.file).map_or(s, |m| m.span(s)));
            }
            let ranges = merged_ranges(reused.iter().map(|id| range_of(*id, &ids)));
            c.facts.merge_reused_owned(old, &ranges);
        }
        c.facts.reuse_bodies.clear();
    }

    let reused_in_edited_files = reused
        .iter()
        .filter(|id| prev.is_some_and(|p| p.texts.get(&file_of(**id)) != texts.get(&file_of(**id))))
        .count();

    let stats = PackageStats {
        checked_bodies: fns.len() - reused.len(),
        reused_bodies: reused.len(),
        reused_in_edited_files,
        full,
    };

    // A rejected version leaves the last successful one in place.
    if checked.is_none() {
        if let (Some(p), Some(facts)) = (
            prev.filter(|p| {
                p.options.profile == options.profile && p.options.edition == options.edition
            }),
            prev_facts,
        ) {
            let kept = PackageState {
                texts: p.texts.clone(),
                fingerprints: p.fingerprints.clone(),
                facts: Some(facts),
                snapshot: p.snapshot.clone(),
                options: p.options.clone(),
                fns: p.fns.clone(),
            };
            let result = CheckResult {
                checked,
                diags: bag,
            };
            return (result, kept, stats, back);
        }
    }

    // The next state.
    let mut state = PackageState {
        texts,
        fingerprints,
        facts: None,
        snapshot: checked.as_ref().map(|c| c.facts.snapshot_identity()),
        options: options.clone(),
        fns: BTreeMap::new(),
    };
    if let Some(c) = &checked {
        for (id, span) in &fns {
            if let Some(old) = reused
                .get(id)
                .and_then(|id| prev_fns.and_then(|m| m.get(id)))
            {
                state.fns.insert(*id, old.clone());
                continue;
            }
            // Never reused: its requirement must be seen at every check.
            if df.generic_transfer_fns.contains(id) {
                continue;
            }
            let Some(direct) = df.direct_effects.get(id) else {
                continue;
            };
            // Its diagnostics may be incomplete.
            if omitted {
                continue;
            }
            let mine: Vec<Diagnostic> = diags
                .iter()
                .filter(|d| inside(*span, d.span))
                .cloned()
                .collect();
            state.fns.insert(
                *id,
                Arc::new(FnCache {
                    identifiers: state.fingerprints.get(&file_of(*id)).and_then(|fp| {
                        fp.items
                            .values()
                            .find(|item| item.span.start == span.start && item.span.end == span.end)
                            .map(|item| item.refs.iter().cloned().collect())
                    }),
                    diags: mine,
                    direct: direct.clone(),
                    callees: df.call_graph.get(id).cloned().unwrap_or_default(),
                    used_imports: df.fn_used_imports.get(id).cloned().unwrap_or_default(),
                    static_str: df.static_str_fns.contains(id),
                    generic_link: df.generic_link_fns.contains(id),
                    refs: refs_of(&c.facts, range_of(*id, &ids)),
                }),
            );
        }
    }
    // Added last, over the complete facts, and never cached per function.
    if let Some(c) = &checked {
        ravum_lang_sema::certain_faults::warn(c, &mut bag);
    }
    (
        CheckResult {
            checked,
            diags: bag,
        },
        state,
        stats,
        back,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_merged_and_searched_like_a_linear_scan() {
        let raw = [(10, 12), (0, 3), (4, 5), (20, 20), (11, 15), (30, 40)];
        let ranges = merged_ranges(raw.iter().copied());
        assert_eq!(ranges, vec![(0, 5), (10, 15), (20, 20), (30, 40)]);
        for n in 0..50 {
            let linear = raw.iter().any(|(lo, hi)| n >= *lo && n <= *hi);
            assert_eq!(in_ranges(&ranges, n), linear, "node {n}");
        }
        assert!(!in_ranges(&[], 0));
        let top = merged_ranges([(NodeId::MAX - 1, NodeId::MAX)].into_iter());
        assert!(in_ranges(&top, NodeId::MAX) && !in_ranges(&top, 0));
    }
}
