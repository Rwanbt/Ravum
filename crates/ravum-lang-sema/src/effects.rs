//! Inférence et vérification des effets.
//!
//! Les effets sont calculés **bottom-up** pour chaque fonction (effets directs
//! des appels builtin et des constructions allouantes), puis composés sur le
//! graphe d'appels jusqu'à point fixe (récursion et appels mutuels compris).
//! Une déclaration `effects(...)` est un **majorant** : tout effet inféré absent
//! de la déclaration est `E-EFF-UNDECLARED`.
//!
//! Profils : `core` ne restreint rien ; `pure` et `rt` interdisent les effets
//! listés par [`Profile::forbidden`] à la fonction d'entrée. Par défaut
//! l'entrée est `main` (ou chaque test pour une bibliothèque) ; pour `rt`, un
//! appelant peut désigner une **fonction de traitement** (`--rt-entry`) et les
//! règles ne s'appliquent alors qu'à ses fonctions atteignables (RFC-RT-TRAPS-1,
//! amendement T6). Le diagnostic `E-EFF-PROFILE` porte une note avec la chaîne
//! d'appel et la fonction fautive.
//!
//! Limite documentée : ceci est une analyse **statique de capacités**, pas un
//! bac à sable. Elle ne prouve pas l'absence d'effets non modélisés (timeouts,
//! signaux, panics intrinsèques) et ne restreint pas l'exécution.

use crate::builtins;
use crate::facts::{Effect, EffectSet, Facts, MethodTarget, Profile};
use ravum_lang_syntax::ast::NodeId;
use ravum_lang_syntax::ast::{
    Block, Expr, ExprKind, FnItem, ItemKind, MatchArm, Program, StmtKind,
};
use ravum_lang_syntax::diag::DiagnosticBag;
use ravum_lang_syntax::span::Span;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Effets directs d'une fonction, ses arêtes d'appel et les sources des effets
/// (pour les notes de profil).
#[derive(Default, Clone)]
struct FnEffects {
    direct: EffectSet,
    sources: Vec<(Effect, String)>,
    edges: Vec<NodeId>,
    /// RFC-INVARIANTS-1: struct → its synthetic invariant methods. A struct
    /// literal is a call of each (INV-2), an edge of the call graph.
    invariants: std::rc::Rc<BTreeMap<NodeId, Vec<NodeId>>>,
}

/// Compose les effets de toutes les fonctions, vérifie les bornes déclarées et
/// le profil. Met à jour `FnSig::effects` et `Facts::effects`, et renvoie le
/// graphe d'appels (`NodeId` de fonction -> ids appelés) pour que le contrôle
/// des traps puisse appliquer la même atteignabilité.
///
/// `rt_entry` remplace l'entrée du profil `rt` (T6, `--rt-entry`) : les effets
/// interdits ne sont cherchés que depuis cette fonction. Il est ignoré par
/// `core`, et `None` conserve le comportement historique (`main`/tests).
pub fn infer_and_check(
    program: &Program,
    facts: &mut Facts,
    profile: Profile,
    rt_entry: Option<NodeId>,
    diags: &mut DiagnosticBag,
) -> BTreeMap<NodeId, Vec<NodeId>> {
    let fns = collect_fns(program);
    let (invariants, inv_methods) = invariant_methods(program, facts);
    let invariants = std::rc::Rc::new(invariants);
    let mut direct: BTreeMap<NodeId, FnEffects> = BTreeMap::new();
    for (id, f) in &fns {
        if let Some(r) = facts.reuse_bodies.get(id) {
            // T13 step 2: the body is unchanged; its direct effects and calls
            // are the previous check's.
            direct.insert(
                *id,
                FnEffects {
                    direct: r.direct.clone(),
                    sources: Vec::new(),
                    edges: r.edges.clone(),
                    invariants: invariants.clone(),
                },
            );
            continue;
        }
        let mut effects = FnEffects {
            invariants: invariants.clone(),
            ..FnEffects::default()
        };
        if f.is_async {
            // CONC-6.4: an `async fn` carries the `async` effect.
            effects.direct.insert(Effect::Async);
            effects
                .sources
                .push((Effect::Async, "`async fn`".to_string()));
        }
        walk_block(&f.body, facts, &mut effects);
        direct.insert(*id, effects);
    }
    // INV-3: a `&mut self` method of a struct with invariants calls them on
    // exit. Recomputed from the program each time (never cached), deduped.
    for (method, def) in &inv_methods {
        if let (Some(e), Some(ms)) = (direct.get_mut(method), invariants.get(def)) {
            e.edges.extend(ms.iter().copied());
        }
    }
    for e in direct.values_mut() {
        e.edges.sort_unstable();
        e.edges.dedup();
    }
    for (id, e) in &direct {
        facts.direct_effects.insert(*id, e.direct.clone());
    }
    let composed = compose_effects(&direct);
    // STD-22.7: a spawned OS thread owns a separate thread-local UI queue.
    // Forbid UI effects on the target transitively, even when it creates its
    // own NodeId locally and no handle crosses the boundary.
    for (&_call, &target) in &facts.spawn_targets {
        if composed
            .get(&target)
            .is_some_and(|set| set.contains(Effect::Ui))
        {
            let (name, span) = fns
                .get(&target)
                .map(|f| (f.name.name.as_str(), f.span))
                .unwrap_or(("thread::spawn target", Span::dummy()));
            diags.push(ravum_lang_syntax::diag::Diagnostic::error(
                "E-CONC-NOT-TRANSFERABLE",
                span,
                format!(
                    "thread::spawn target `{name}` has effect `ui` and cannot cross threads (STD-22.7)"
                ),
            ));
        }
    }

    // RFC-CONTRACTS-1 CON-2: a clause is pure (its own effects and those of
    // the functions it calls); CON-7: no clause in profile `rt`, where a
    // violation would be an implicit trap (RFC-RT-TRAPS-1).
    for f in fns.values() {
        // RFC-INVARIANTS-1 INV-5: no `invariant` in profile `rt` either.
        if profile == Profile::Rt
            && f.name
                .name
                .starts_with(ravum_lang_syntax::ast::INVARIANT_METHOD_PREFIX)
        {
            diags.push(ravum_lang_syntax::diag::Diagnostic::error(
                "E-EFF-PROFILE",
                f.span,
                "`invariant` clauses are not allowed in profile `rt`: a violation is a trap (INV-5)"
                    .to_string(),
            ));
        }
        for c in &f.contracts {
            if profile == Profile::Rt {
                diags.push(ravum_lang_syntax::diag::Diagnostic::error(
                    "E-EFF-PROFILE",
                    c.span,
                    "contract clauses are not allowed in profile `rt`: a violation is a trap (CON-7)"
                        .to_string(),
                ));
                continue;
            }
            let mut ce = FnEffects::default();
            walk_expr(&c.expr, facts, &mut ce);
            let mut set = ce.direct.clone();
            for callee in &ce.edges {
                if let Some(callee_set) = composed.get(callee) {
                    set.extend(callee_set);
                }
            }
            if !set.effects.is_empty() {
                let names = set.names();
                diags.push(ravum_lang_syntax::diag::Diagnostic::error(
                    "E-CON-EFFECT",
                    c.span,
                    format!(
                        "a contract clause must be pure; it has effects {} (CON-2)",
                        names.join(", ")
                    ),
                ));
            }
        }
    }
    for (id, set) in &composed {
        facts.effects.insert(*id, set.clone());
        if let Some(sig) = facts.fn_sigs.get_mut(id) {
            sig.effects = set.clone();
        }
    }

    // Bornes déclarées : la déclaration est un majorant.
    let declared: Vec<(NodeId, String, EffectSet, Span)> = fns
        .iter()
        .filter_map(|(id, f)| {
            let sig = facts.fn_sigs.get(id)?;
            let decl = sig.declared_effects.clone()?;
            Some((*id, sig.name.clone(), decl, f.span))
        })
        .collect();
    for (id, name, decl, span) in declared {
        let inference = composed.get(&id).cloned().unwrap_or_default();
        let missing = inference.difference(&decl);
        if !missing.is_empty() {
            let names: Vec<&str> = missing.iter().map(|e| e.name()).collect();
            diags.push(
                ravum_lang_syntax::diag::Diagnostic::error(
                    "E-EFF-UNDECLARED",
                    span,
                    format!(
                        "function `{name}` has inferred effects not covered by its declaration: {}",
                        names.join(", ")
                    ),
                )
                .with_note(
                    format!("missing declared effect(s): {}", names.join(", ")),
                    None,
                )
                .with_note(format!("inferred: {}", inference.display()), None),
            );
        }
    }

    // Graphe d'appels (`NodeId` -> ids appelés), réutilisé tel quel par le
    // contrôle des traps en profil `rt`.
    let graph: BTreeMap<NodeId, Vec<NodeId>> = direct
        .iter()
        .map(|(id, effects)| (*id, effects.edges.clone()))
        .collect();

    // Profil : effet interdit atteint depuis l'entrée.
    let Some(forbidden) = profile.forbidden() else {
        return graph;
    };
    let entries: Vec<(NodeId, String)> = match rt_entry {
        Some(entry) => {
            if !direct.contains_key(&entry) {
                diags.push(ravum_lang_syntax::diag::Diagnostic::error(
                    "E-EFF-PROFILE",
                    Span::dummy(),
                    "the `rt` entry point is not a function of this program; refusing to \
                         check an empty reachable set",
                ));
                return graph;
            }
            vec![(
                entry,
                facts
                    .fn_sigs
                    .get(&entry)
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| format!("fn#{entry}")),
            )]
        }
        None => match facts.main_fn {
            Some(main) => vec![(
                main,
                facts
                    .fn_sigs
                    .get(&main)
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| "main".to_string()),
            )],
            None => facts
                .test_fns
                .iter()
                .map(|id| {
                    (
                        *id,
                        facts
                            .fn_sigs
                            .get(id)
                            .map(|s| s.name.clone())
                            .unwrap_or_else(|| "<test>".to_string()),
                    )
                })
                .collect(),
        },
    };
    // An entry that is not a function of the program (a stray `rt_entry` id
    // from a library caller) has no effect to look for.
    for (entry, entry_name) in entries
        .into_iter()
        .filter(|(id, _)| direct.contains_key(id))
    {
        if let Some((chain, effect, source)) =
            find_violation(entry, &forbidden, profile.forbidden_calls(), &direct, facts)
        {
            let span = fns.get(&entry).map(|f| f.span).unwrap_or(Span::dummy());
            let chain_text: Vec<String> = chain
                .iter()
                .map(|id| {
                    facts
                        .fn_sigs
                        .get(id)
                        .map(|s| s.name.clone())
                        .unwrap_or_else(|| format!("fn#{id}"))
                })
                .collect();
            diags.push(
                ravum_lang_syntax::diag::Diagnostic::error(
                    "E-EFF-PROFILE",
                    span,
                    if forbidden.contains(effect) {
                        format!(
                            "profile `{}` forbids effect `{}` reachable from `{entry_name}`",
                            profile.name(),
                            effect.name()
                        )
                    } else {
                        format!(
                            "profile `{}` forbids reading an input it cannot replay \
                             ({source}) reachable from `{entry_name}` (DET-1)",
                            profile.name()
                        )
                    },
                )
                .with_note(format!("call chain: {}", chain_text.join(" -> ")), None)
                .with_note(format!("offending call: {source}"), None),
            );
        }
    }
    graph
}

/// Functions reachable from `entry` through the call graph (`entry` included).
pub fn reachable_from(graph: &BTreeMap<NodeId, Vec<NodeId>>, entry: NodeId) -> BTreeSet<NodeId> {
    let mut reached: BTreeSet<NodeId> = BTreeSet::new();
    let mut queue: VecDeque<NodeId> = VecDeque::new();
    queue.push_back(entry);
    while let Some(node) = queue.pop_front() {
        if !reached.insert(node) {
            continue;
        }
        if let Some(callees) = graph.get(&node) {
            for callee in callees {
                if graph.contains_key(callee) {
                    queue.push_back(*callee);
                }
            }
        }
    }
    reached
}

/// (struct → invariant methods, `&mut self` method → struct).
type InvariantMethods = (BTreeMap<NodeId, Vec<NodeId>>, Vec<(NodeId, NodeId)>);

/// RFC-INVARIANTS-1: struct → its synthetic invariant methods (clause
/// order), and each `&mut self` method of such a struct → the struct.
fn invariant_methods(program: &Program, facts: &Facts) -> InvariantMethods {
    let mut inv: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
    let mut exclusive = Vec::new();
    let mut items = Vec::new();
    ravum_lang_syntax::ast::walk_items(&program.root, &mut items);
    for item in items {
        let ItemKind::Impl(imp) = &item.kind else {
            continue;
        };
        let Some(crate::types::Type::Nominal { def, .. }) = facts.type_nodes.get(&imp.self_ty.id)
        else {
            continue;
        };
        for (member, f) in imp.methods() {
            if f.name
                .name
                .starts_with(ravum_lang_syntax::ast::INVARIANT_METHOD_PREFIX)
            {
                inv.entry(*def).or_default().push(member.id);
            } else if f.params.iter().any(|p| {
                matches!(
                    p.kind,
                    ravum_lang_syntax::ast::ParamKind::Receiver(
                        ravum_lang_syntax::ast::Receiver::Exclusive
                    )
                )
            }) {
                exclusive.push((member.id, *def));
            }
        }
    }
    (inv, exclusive)
}

fn collect_fns(program: &Program) -> BTreeMap<NodeId, &FnItem> {
    let mut out = BTreeMap::new();
    collect_module_fns(&program.root, &mut out);
    out
}

fn collect_module_fns<'a>(
    module: &'a ravum_lang_syntax::ast::Module,
    out: &mut BTreeMap<NodeId, &'a FnItem>,
) {
    for item in &module.items {
        match &item.kind {
            ItemKind::Fn(f) => {
                out.insert(item.id, f);
            }
            ItemKind::Mod(inner) => collect_module_fns(inner, out),
            ItemKind::Impl(imp) => {
                for (member, f) in imp.methods() {
                    out.insert(member.id, f);
                }
            }
            _ => {}
        }
    }
}

fn walk_block(block: &Block, facts: &Facts, out: &mut FnEffects) {
    for stmt in &block.stmts {
        match &stmt.kind {
            StmtKind::Let(lets) => {
                if let Some(init) = &lets.init {
                    walk_expr(init, facts, out);
                }
            }
            StmtKind::Expr { expr, .. } => walk_expr(expr, facts, out),
        }
    }
    if let Some(tail) = &block.tail {
        walk_expr(tail, facts, out);
    }
}

fn walk_expr(expr: &Expr, facts: &Facts, out: &mut FnEffects) {
    match &expr.kind {
        ExprKind::Call { callee, args } => {
            match facts.calls.get(&expr.id) {
                Some(crate::facts::CallTarget::UserFn { item }) => {
                    if facts
                        .fn_sigs
                        .get(item)
                        .map(|signature| signature.is_extern)
                        .unwrap_or(false)
                    {
                        out.direct.insert(Effect::Ffi);
                        out.sources
                            .push((Effect::Ffi, format!("extern call (item #{item})")));
                        out.direct.insert(Effect::Unsafe);
                        out.sources
                            .push((Effect::Unsafe, format!("extern call (item #{item})")));
                    } else {
                        out.edges.push(*item);
                    }
                }
                Some(crate::facts::CallTarget::BuiltinFn { path }) => {
                    add_builtin_path(path, out);
                    if let Some(worker) = facts.spawn_targets.get(&expr.id) {
                        out.edges.push(*worker);
                    }
                }
                Some(crate::facts::CallTarget::VariantCtor { .. })
                | Some(crate::facts::CallTarget::Error)
                | None => {}
            }
            walk_expr(callee, facts, out);
            for arg in args {
                walk_expr(arg, facts, out);
            }
        }
        ExprKind::MethodCall { receiver, args, .. } => {
            match facts.methods.get(&expr.id) {
                Some(MethodTarget::User { item }) => out.edges.push(*item),
                Some(MethodTarget::Builtin { path, .. }) => add_method_path(path, out),
                Some(MethodTarget::Error) | None => {}
            }
            walk_expr(receiver, facts, out);
            for arg in args {
                walk_expr(arg, facts, out);
            }
        }
        ExprKind::Path(_) => {}
        ExprKind::Field { base, .. } => walk_expr(base, facts, out),
        ExprKind::TupleIndex { base, .. } => walk_expr(base, facts, out),
        ExprKind::Index { base, index } => {
            walk_expr(base, facts, out);
            walk_expr(index, facts, out);
        }
        ExprKind::Unary { expr, .. } | ExprKind::Await(expr) => walk_expr(expr, facts, out),
        ExprKind::Binary { lhs, rhs, .. } => {
            walk_expr(lhs, facts, out);
            walk_expr(rhs, facts, out);
        }
        ExprKind::Assign { target, value } | ExprKind::AssignOp { target, value, .. } => {
            walk_expr(target, facts, out);
            walk_expr(value, facts, out);
        }
        ExprKind::Cast { expr, .. } => walk_expr(expr, facts, out),
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            walk_expr(cond, facts, out);
            walk_block(then_block, facts, out);
            if let Some(else_branch) = else_branch {
                walk_expr(else_branch, facts, out);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            walk_expr(scrutinee, facts, out);
            for arm in arms {
                walk_match_arm(arm, facts, out);
            }
        }
        ExprKind::While { cond, body } => {
            walk_expr(cond, facts, out);
            walk_block(body, facts, out);
        }
        ExprKind::Loop { body } => walk_block(body, facts, out),
        ExprKind::For { iter, body, .. } => {
            walk_expr(iter, facts, out);
            walk_block(body, facts, out);
        }
        ExprKind::Block(block) => walk_block(block, facts, out),
        ExprKind::Unsafe(block) => {
            out.direct.insert(Effect::Unsafe);
            out.sources
                .push((Effect::Unsafe, "unsafe block".to_string()));
            walk_block(block, facts, out);
        }
        ExprKind::Tuple(items) | ExprKind::Array(items) => {
            for item in items {
                walk_expr(item, facts, out);
            }
        }
        ExprKind::ArrayRepeat { value, len } => {
            walk_expr(value, facts, out);
            walk_expr(len, facts, out);
        }
        ExprKind::StructLit { path, fields } => {
            for field in fields {
                walk_expr(&field.value, facts, out);
            }
            if let Some(crate::facts::Resolution::Item { item }) = facts.resolutions.get(&path.id) {
                if let Some(ms) = out.invariants.get(item) {
                    let ms = ms.clone();
                    out.edges.extend(ms);
                }
            }
        }
        ExprKind::Range { start, end, .. } => {
            // A range reaching this pass is a closed `for` clause (typeck refuses
            // the open and inclusive forms); visit whichever bounds are present.
            for bound in start.iter().chain(end.iter()) {
                walk_expr(bound, facts, out);
            }
        }
        ExprKind::Try(inner) => walk_expr(inner, facts, out),
        ExprKind::Return(value) => {
            if let Some(value) = value {
                walk_expr(value, facts, out);
            }
        }
        ExprKind::Unit
        | ExprKind::Int { .. }
        | ExprKind::Float { .. }
        | ExprKind::Bool(_)
        | ExprKind::Char(_)
        | ExprKind::Str(_)
        | ExprKind::SelfValue
        | ExprKind::Break
        | ExprKind::Continue => {}
    }
}

fn walk_match_arm(arm: &MatchArm, facts: &Facts, out: &mut FnEffects) {
    walk_expr(&arm.body, facts, out);
}

fn add_builtin_path(path: &str, out: &mut FnEffects) {
    let effects: Option<&'static [Effect]> = builtins::builtin_fn(path)
        .map(|sig| sig.effects)
        .or_else(|| builtins::builtin_assoc_fn(path).map(|sig| sig.effects))
        .or_else(|| builtins::builtin_method_effects(path));
    if let Some(effects) = effects {
        for effect in effects {
            out.direct.insert(*effect);
            out.sources.push((*effect, format!("call to `{path}`")));
        }
    }
}

fn add_method_path(path: &str, out: &mut FnEffects) {
    // A method with no effect entry adds nothing.
    for effect in builtins::builtin_method_effects(path).into_iter().flatten() {
        out.direct.insert(*effect);
        out.sources.push((*effect, format!("call to `{path}`")));
    }
}

/// BFS depuis l'entrée vers la première fonction qui produit directement un
/// effet interdit. Renvoie la chaîne d'appel, l'effet et la source.
fn find_violation(
    entry: NodeId,
    forbidden: &EffectSet,
    forbidden_calls: &[&str],
    direct: &BTreeMap<NodeId, FnEffects>,
    facts: &Facts,
) -> Option<(Vec<NodeId>, Effect, String)> {
    let mut queue: VecDeque<(NodeId, Vec<NodeId>)> = VecDeque::new();
    queue.push_back((entry, vec![entry]));
    let mut visited: BTreeSet<NodeId> = BTreeSet::new();
    while let Some((node, chain)) = queue.pop_front() {
        if !visited.insert(node) {
            continue;
        }
        // Only functions of `direct` are queued: the entry is one (`main`, a
        // test or the `--rt-entry` function), and an edge is followed only
        // when its callee is one.
        let effects = &direct[&node];
        if let Some((effect, source)) = effects.sources.iter().find(|(effect, source)| {
            forbidden.contains(*effect)
                || forbidden_calls
                    .iter()
                    .any(|path| *source == format!("call to `{path}`"))
        }) {
            return Some((chain, *effect, source.clone()));
        }
        for callee in &effects.edges {
            if direct.contains_key(callee) {
                let mut next = chain.clone();
                next.push(*callee);
                queue.push_back((*callee, next));
            }
        }
        let _ = facts;
    }
    None
}

fn compose_effects(direct: &BTreeMap<NodeId, FnEffects>) -> BTreeMap<NodeId, EffectSet> {
    let mut composed: BTreeMap<_, _> = direct
        .iter()
        .map(|(&id, effects)| (id, effects.direct.clone()))
        .collect();
    let mut work: std::collections::VecDeque<_> = composed
        .iter()
        .filter_map(|(&id, effects)| (!effects.effects.is_empty()).then_some(id))
        .collect();
    if work.is_empty() {
        return composed;
    }

    // Propagate only along reverse edges when an effect first reaches a
    // function. This computes the same least fixed point for recursive calls.
    let mut callers = BTreeMap::<NodeId, Vec<NodeId>>::new();
    for (&id, effects) in direct {
        for &callee in &effects.edges {
            if composed.contains_key(&callee) {
                callers.entry(callee).or_default().push(id);
            }
        }
    }
    while let Some(callee) = work.pop_front() {
        let Some(dependents) = callers.get(&callee) else {
            continue;
        };
        let effects = composed[&callee].clone();
        for caller in dependents {
            let set = composed
                .get_mut(caller)
                .expect("caller came from direct effects");
            let previous = set.effects.len();
            set.extend(&effects);
            if set.effects.len() != previous {
                work.push_back(*caller);
            }
        }
    }
    composed
}

#[cfg(test)]
mod tests {
    //! The effect analysis trusts the checker's facts: every call edge names
    //! a function of the program, every function has a signature, every
    //! method target is resolved. Each test checks a real program, breaks one
    //! fact the way a defect upstream would, and requires the analysis to
    //! finish without inventing an effect or a call.
    use super::*;
    use crate::facts::{CallTarget, CheckOptions, CheckedProgram};
    use ravum_lang_syntax::source::SourceMap;

    #[test]
    fn effects_reach_every_caller_in_a_recursive_component() {
        let direct = BTreeMap::from([
            (
                1,
                FnEffects {
                    edges: vec![2],
                    ..FnEffects::default()
                },
            ),
            (
                2,
                FnEffects {
                    edges: vec![3],
                    ..FnEffects::default()
                },
            ),
            (
                3,
                FnEffects {
                    direct: EffectSet::new([Effect::Io]),
                    edges: vec![2, 4],
                    ..FnEffects::default()
                },
            ),
            (
                4,
                FnEffects {
                    direct: EffectSet::new([Effect::Alloc]),
                    ..FnEffects::default()
                },
            ),
            (5, FnEffects::default()),
        ]);
        let actual = compose_effects(&direct);
        for id in 1..=3 {
            assert_eq!(actual[&id], EffectSet::new([Effect::Io, Effect::Alloc]));
        }
        assert_eq!(actual[&4], EffectSet::new([Effect::Alloc]));
        assert_eq!(actual[&5], EffectSet::default());
    }

    fn checked(src: &str) -> CheckedProgram {
        let mut sources = SourceMap::new();
        let file = sources.add("src/main.rv", src);
        let parsed = ravum_lang_syntax::parser::parse_file(file, src);
        assert!(parsed.diags.is_empty(), "the fixture must parse");
        let result = crate::check(&parsed.program, &sources, &CheckOptions::default());
        result.checked.expect("the fixture must check")
    }

    fn rerun(program: &mut CheckedProgram, profile: Profile) -> DiagnosticBag {
        let mut diags = DiagnosticBag::new();
        infer_and_check(
            &program.program,
            &mut program.facts,
            profile,
            None,
            &mut diags,
        );
        diags
    }

    const SOURCE: &str = "use std::io;\n\
        fn helper() -> i32 { io::println(\"x\"); return 1; }\n\
        fn main() { let s = String::from(\"a\"); let n = s.len(); let h = helper(); }\n";

    #[test]
    fn a_call_edge_to_an_unknown_function_adds_no_effect() {
        let mut program = checked(
            "use std::io;\n\
             fn helper() -> i32 { io::println(\"x\"); return 1; }\n\
             fn main() { let h = helper(); }\n",
        );
        for target in program.facts.calls.values_mut() {
            if matches!(target, CallTarget::UserFn { .. }) {
                *target = CallTarget::UserFn { item: 999_999_999 };
            }
        }
        let diags = rerun(&mut program, Profile::Pure);
        // `helper` is no longer reached from `main`: its `io` effect is not
        // charged to `main`, and the unknown callee contributes nothing.
        assert!(
            !diags.has_errors(),
            "{:?}",
            diags.iter().map(|d| &d.code).collect::<Vec<_>>()
        );
        let graph = infer_and_check(
            &program.program,
            &mut program.facts,
            Profile::Core,
            None,
            &mut DiagnosticBag::new(),
        );
        let main = graph
            .keys()
            .copied()
            .find(|id| graph[id].contains(&999_999_999))
            .expect("main keeps its edge");
        assert!(!reachable_from(&graph, main).contains(&999_999_999));
    }

    #[test]
    fn a_function_without_a_signature_still_gets_its_effects_recorded() {
        let mut program = checked(SOURCE);
        program.facts.fn_sigs.clear();
        let diags = rerun(&mut program, Profile::Core);
        assert!(!diags.has_errors());
        assert!(program
            .facts
            .effects
            .values()
            .any(|set| set.contains(Effect::Io)));
    }

    #[test]
    fn unresolved_methods_and_unknown_builtins_add_no_effect() {
        let mut program = checked(SOURCE);
        for target in program.facts.methods.values_mut() {
            *target = MethodTarget::Error;
        }
        for target in program.facts.calls.values_mut() {
            if let CallTarget::BuiltinFn { path } = target {
                *path = "nowhere::nothing".to_string();
            }
        }
        let diags = rerun(&mut program, Profile::Pure);
        assert!(!diags.has_errors());
        assert!(program
            .facts
            .effects
            .values()
            .all(|set| set.effects.is_empty()));
    }

    #[test]
    fn missing_signatures_still_produce_named_profile_diagnostics() {
        let mut program = checked(SOURCE);
        let main = program.facts.main_fn.expect("main fixture");
        program.facts.fn_sigs.clear();

        let mut explicit = DiagnosticBag::new();
        infer_and_check(
            &program.program,
            &mut program.facts,
            Profile::Pure,
            Some(main),
            &mut explicit,
        );
        assert!(explicit
            .iter()
            .any(|d| { d.code == "E-EFF-PROFILE" && d.message.contains("fn#") }));

        let mut implicit = DiagnosticBag::new();
        infer_and_check(
            &program.program,
            &mut program.facts,
            Profile::Pure,
            None,
            &mut implicit,
        );
        assert!(implicit
            .iter()
            .any(|d| { d.code == "E-EFF-PROFILE" && d.message.contains("main") }));
    }

    #[test]
    fn contract_call_edges_charge_the_callees_effects() {
        let src = "use std::io;\n\
            fn noisy() -> bool effects(io) { io::println(\"x\"); return true; }\n\
            fn quiet() -> bool { return true; }\n\
            fn f() -> i64 requires quiet() { return 1; }\n\
            fn main() { let n = f(); drop(n); }\n";
        let mut program = checked(src);
        let id = |name: &str| {
            program
                .facts
                .fn_sigs
                .iter()
                .find(|(_, sig)| sig.name == name)
                .map(|(id, _)| *id)
                .expect("named function")
        };
        let quiet = id("quiet");
        let noisy = id("noisy");
        for target in program.facts.calls.values_mut() {
            if let CallTarget::UserFn { item } = target {
                if *item == quiet {
                    *item = noisy;
                }
            }
        }
        let mut diags = DiagnosticBag::new();
        infer_and_check(
            &program.program,
            &mut program.facts,
            Profile::Core,
            None,
            &mut diags,
        );
        assert!(diags.iter().any(|d| d.code == "E-CON-EFFECT"));
    }

    #[test]
    fn an_impl_without_a_nominal_self_type_adds_no_invariant_edge() {
        let mut program = checked("struct S; impl S { fn f(&self) {} } fn main() {}");
        for item in &program.program.root.items {
            if let ravum_lang_syntax::ast::ItemKind::Impl(imp) = &item.kind {
                program
                    .facts
                    .type_nodes
                    .insert(imp.self_ty.id, crate::types::Type::Error);
            }
        }
        let diags = rerun(&mut program, Profile::Core);
        assert!(!diags.has_errors());
    }

    /// Run the whole check of `src` under `profile`: the diagnostics.
    fn check_under(src: &str, profile: Profile) -> Vec<(String, String)> {
        let mut sources = SourceMap::new();
        let file = sources.add("src/main.rv", src);
        let parsed = ravum_lang_syntax::parser::parse_file(file, src);
        assert!(parsed.diags.is_empty(), "the fixture must parse");
        let options = CheckOptions {
            profile,
            ..CheckOptions::default()
        };
        let result = crate::check(&parsed.program, &sources, &options);
        result
            .diags
            .iter()
            .map(|d| (d.code.to_string(), d.message.clone()))
            .collect()
    }

    /// DET-1: a forbidden *call* (`io::read_line`, whose `io` effect is
    /// allowed) is refused under `det` with its own message; under the
    /// record/replay profile it is allowed.
    #[test]
    fn det_refuses_a_forbidden_call_by_name_and_det_io_allows_it() {
        let src = "use std::io;\n\
            fn main() -> () effects(io, alloc) {\n    let l = io::read_line();\n}\n";
        let det = check_under(src, Profile::Det);
        assert!(
            det.iter().any(|(code, msg)| code == "E-EFF-PROFILE"
                && msg.contains("cannot replay")
                && msg.contains("DET-1")),
            "{det:?}"
        );
        let det_io = check_under(src, Profile::DetIo);
        assert!(
            det_io.iter().all(|(code, _)| code != "E-EFF-PROFILE"),
            "{det_io:?}"
        );
    }

    /// INV-5: an `invariant` clause is refused under `rt`.
    #[test]
    fn an_invariant_clause_is_refused_under_rt() {
        let src = "struct R {\n    lo: i64,\n}\n    invariant self.lo >= 0\n\n\
            fn main() -> () effects() {\n}\n";
        let rt = check_under(src, Profile::Rt);
        assert!(
            rt.iter()
                .any(|(code, msg)| code == "E-EFF-PROFILE" && msg.contains("invariant")),
            "{rt:?}"
        );
        assert!(check_under(src, Profile::Core).is_empty());
    }
}
