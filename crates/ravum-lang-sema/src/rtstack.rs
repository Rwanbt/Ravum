//! EFF-4.13 / EFF-4.14 (DEC-1225-1): in profile `rt`, no recursion and a bounded
//! stack.
//!
//! Core 1.0 has no function values, closures, traits, user `Drop` or user
//! operators: every call names its callee, so the call graph is complete. The
//! only other recursion is what the compiler generates for a type that holds
//! itself (drop, comparison), so such a type is refused too. Anything this pass
//! cannot determine is refused.

use crate::facts::{CallTarget, CheckedProgram, MethodTarget};
use crate::types::Type;
use ravum_lang_syntax::ast::{
    Block, Expr, ExprKind, FnItem, ItemKind, Module, NodeId, Pat, PatKind, StmtKind,
    VariantPatFields,
};
use ravum_lang_syntax::diag::{Diagnostic, DiagnosticBag};
use ravum_lang_syntax::span::Span;
use std::collections::{BTreeMap, BTreeSet};

/// Largest stack a real-time function and its callees may need (EFF-4.14):
/// half of the smallest usual audio thread stack (512 KiB for a secondary
/// thread on macOS), the other half being left to the host.
pub const RT_STACK_LIMIT: u64 = 256 * 1024;
/// Return address, saved registers and scalar temporaries of one frame.
const FRAME_OVERHEAD: u64 = 256;
/// The same bound for DSP `init` and `migrate` (EFF-4.15, DEC-1225-7): they
/// run off the audio thread, on a thread the host sizes for them.
pub const DSP_SETUP_STACK_LIMIT: u64 = 4 * 1024 * 1024;
/// A back end may keep a second copy of each value it builds.
const COPY_FACTOR: u64 = 2;
/// Bounds on the walk itself: beyond them the bound is unknown, so refused.
const MAX_INSTANCES: usize = 4096;
const MAX_CHAIN: usize = (RT_STACK_LIMIT / FRAME_OVERHEAD) as usize;

/// What one function body calls and holds.
#[derive(Default)]
struct Body {
    /// `(callee, argument expressions with the receiver first, call node)`.
    calls: Vec<(NodeId, Vec<NodeId>, NodeId)>,
    /// Types of the values the frame may hold, as written in the body.
    slots: Vec<Type>,
    /// A call or a value the pass cannot resolve.
    unknown: Option<Span>,
}

/// Check the functions reachable from `entry`, or every function without one.
pub fn check_rt_stack(checked: &CheckedProgram, diags: &mut DiagnosticBag, entry: Option<NodeId>) {
    match entry {
        Some(entry) => check_from(checked, diags, &[entry], RT_STACK_LIMIT),
        None => check_from(checked, diags, &[], RT_STACK_LIMIT),
    }
}

/// The same checks from several roots at once, each cycle reported once; no
/// root means every function.
pub(crate) fn check_from(
    checked: &CheckedProgram,
    diags: &mut DiagnosticBag,
    roots: &[NodeId],
    limit: u64,
) {
    let mut fns = BTreeMap::new();
    collect(&checked.program.root, &mut fns);
    let roots: Vec<NodeId> = if roots.is_empty() {
        fns.keys().copied().collect()
    } else {
        roots.to_vec()
    };
    let mut pass = Pass {
        checked,
        diags,
        limit,
        fns,
        bodies: BTreeMap::new(),
        recursive: BTreeMap::new(),
        sizes: BTreeMap::new(),
        bounds: BTreeMap::new(),
    };
    if pass.check_cycles(&roots) {
        pass.check_stack(&roots);
    }
}

fn collect<'a>(module: &'a Module, out: &mut BTreeMap<NodeId, &'a FnItem>) {
    for item in &module.items {
        match &item.kind {
            ItemKind::Fn(f) => {
                out.insert(item.id, f);
            }
            ItemKind::Impl(imp) => {
                out.extend(imp.methods().map(|(member, f)| (member.id, f)));
            }
            ItemKind::Mod(inner) => collect(inner, out),
            _ => {}
        }
    }
}

struct Pass<'a, 'd> {
    checked: &'a CheckedProgram,
    diags: &'d mut DiagnosticBag,
    /// Bytes a root and its callees may need.
    limit: u64,
    fns: BTreeMap<NodeId, &'a FnItem>,
    bodies: BTreeMap<NodeId, Body>,
    /// Per user type: does it hold itself?
    recursive: BTreeMap<NodeId, bool>,
    sizes: BTreeMap<Type, u64>,
    /// Stack bound of an instance; `None` when already refused.
    bounds: BTreeMap<(NodeId, Vec<Type>), Option<u64>>,
}

impl<'a> Pass<'a, '_> {
    fn name(&self, id: NodeId) -> String {
        match self.checked.facts.fn_sigs.get(&id) {
            Some(sig) => sig.name.clone(),
            None => format!("fn#{id}"),
        }
    }

    fn refuse(&mut self, code: &str, span: Span, message: String) {
        self.diags.push(Diagnostic::error(code, span, message));
    }

    fn body(&mut self, id: NodeId) -> Option<&Body> {
        if !self.bodies.contains_key(&id) {
            let f = *self.fns.get(&id)?;
            let mut body = Body::default();
            if let Some(sig) = self.checked.facts.fn_sigs.get(&id) {
                body.slots.extend(sig.params.iter().map(|p| p.ty.clone()));
                body.slots.push(sig.ret.clone());
            }
            self.block(&f.body, &mut body);
            self.bodies.insert(id, body);
        }
        self.bodies.get(&id)
    }

    /// Refuses recursion (EFF-4.13). False when the graph is not a DAG.
    fn check_cycles(&mut self, roots: &[NodeId]) -> bool {
        let mut acyclic = true;
        let mut done = BTreeSet::new();
        for &root in roots {
            if done.contains(&root) {
                continue;
            }
            // Explicit stack: a call chain may be longer than ours.
            let mut path = vec![(root, 0)];
            let mut on_path = BTreeSet::from([root]);
            self.check_values(root);
            while let Some(&(id, next)) = path.last() {
                let call = self.body(id).and_then(|b| b.calls.get(next)).map(|c| c.0);
                let Some(callee) = call else {
                    path.pop();
                    on_path.remove(&id);
                    done.insert(id);
                    continue;
                };
                if let Some(top) = path.last_mut() {
                    top.1 += 1;
                }
                if on_path.contains(&callee) {
                    acyclic = false;
                    let from = path.iter().position(|(f, _)| *f == callee).unwrap_or(0);
                    let mut chain: Vec<String> =
                        path[from..].iter().map(|(f, _)| self.name(*f)).collect();
                    chain.push(self.name(callee));
                    let span = self.fns.get(&id).map_or(Span::dummy(), |f| f.span);
                    let message = format!(
                        "profile `rt` forbids recursion: {} (EFF-4.13)",
                        chain.join(" -> ")
                    );
                    self.refuse("E-RT-RECURSION", span, message);
                } else if !done.contains(&callee) && self.fns.contains_key(&callee) {
                    path.push((callee, 0));
                    on_path.insert(callee);
                    self.check_values(callee);
                }
            }
        }
        acyclic
    }

    /// Refuses unresolved calls and values of types that hold themselves.
    fn check_values(&mut self, id: NodeId) {
        let Some(body) = self.body(id) else { return };
        let (unknown, slots) = (body.unknown, body.slots.clone());
        let span = self.fns.get(&id).map_or(Span::dummy(), |f| f.span);
        if let Some(at) = unknown {
            let message = "profile `rt` cannot determine what this calls or holds, so it \
                           cannot exclude recursion (EFF-4.13)";
            self.refuse("E-RT-RECURSION", at, message.to_string());
        }
        let mut seen = Vec::new();
        if let Some(ty) = slots.iter().find(|ty| self.holds_recursion(ty, &mut seen)) {
            let message = format!(
                "profile `rt` forbids a type that holds itself (`{ty}` in `{}`): dropping \
                 or comparing it recurses (EFF-4.13)",
                self.name(id)
            );
            self.refuse("E-RT-RECURSION", span, message);
        }
    }

    fn holds_recursion(&mut self, ty: &Type, open: &mut Vec<NodeId>) -> bool {
        match ty {
            Type::Ref { inner, .. }
            | Type::Slice(inner)
            | Type::Vec(inner)
            | Type::Option(inner)
            | Type::Array { elem: inner, .. } => self.holds_recursion(inner, open),
            Type::Tuple(items) => items.iter().any(|t| self.holds_recursion(t, open)),
            Type::Result(ok, err) => {
                self.holds_recursion(ok, open) || self.holds_recursion(err, open)
            }
            Type::Nominal { def, args, .. } => {
                // A handle names its target without holding it.
                if crate::resolve::INDIRECT.contains(def) {
                    return false;
                }
                if args.iter().any(|t| self.holds_recursion(t, open)) {
                    return true;
                }
                if let Some(known) = self.recursive.get(def) {
                    return *known;
                }
                if open.contains(def) {
                    return true;
                }
                open.push(*def);
                let found = self
                    .fields(*def)
                    .iter()
                    .flatten()
                    .any(|t| self.holds_recursion(t, open));
                open.pop();
                self.recursive.insert(*def, found);
                found
            }
            _ => false,
        }
    }

    /// The payload types of each variant of a user type (one for a struct).
    fn fields(&self, def: NodeId) -> Vec<Vec<Type>> {
        let facts = &self.checked.facts;
        if let Some(info) = facts.structs.get(&def) {
            return vec![info.fields.iter().map(|f| f.ty.clone()).collect()];
        }
        let Some(info) = facts.enums.get(&def) else {
            return Vec::new();
        };
        info.variants
            .iter()
            .map(|v| {
                let named = v.fields.iter().map(|f| f.ty.clone());
                v.tuple_types.iter().cloned().chain(named).collect()
            })
            .collect()
    }

    /// Refuses a stack need above the limit (EFF-4.14). The graph is a DAG.
    fn check_stack(&mut self, roots: &[NodeId]) {
        for &root in roots {
            let Some(sig) = self.checked.facts.fn_sigs.get(&root) else {
                continue;
            };
            // A generic function is sized through the calls that instantiate
            // it; as the entry itself it has no size.
            if !sig.generics.is_empty() && roots.len() > 1 {
                continue;
            }
            let span = self.fns.get(&root).map_or(Span::dummy(), |f| f.span);
            match self.bound(root, Vec::new(), 0) {
                Some(bytes) if bytes <= self.limit => {}
                Some(bytes) => {
                    let rule = if self.limit == RT_STACK_LIMIT {
                        "EFF-4.14"
                    } else {
                        "EFF-4.15"
                    };
                    let message = format!(
                        "profile `rt` bounds the stack to {} bytes; `{}` and its callees may \
                         need {bytes} ({rule})",
                        self.limit,
                        self.name(root)
                    );
                    self.refuse("E-RT-STACK", span, message);
                }
                None => {}
            }
        }
    }

    fn bound(&mut self, id: NodeId, args: Vec<Type>, depth: usize) -> Option<u64> {
        let key = (id, args);
        if let Some(known) = self.bounds.get(&key) {
            return *known;
        }
        let span = self.fns.get(&id).map_or(Span::dummy(), |f| f.span);
        if depth > MAX_CHAIN || self.bounds.len() >= MAX_INSTANCES {
            let message = format!(
                "profile `rt` cannot bound the stack of `{}`: the call chain or the number of \
                 generic instances is too large (EFF-4.14)",
                self.name(id)
            );
            self.refuse("E-RT-STACK", span, message);
            return None;
        }
        let result = self.instance_bound(id, &key.1, depth);
        self.bounds.insert(key, result);
        result
    }

    fn instance_bound(&mut self, id: NodeId, args: &[Type], depth: usize) -> Option<u64> {
        let body = self.body(id)?;
        let (slots, calls) = (body.slots.clone(), body.calls.clone());
        let span = self.fns.get(&id).map_or(Span::dummy(), |f| f.span);
        let unused = self.checked.facts.fn_sigs.get(&id)?.unused_generics();
        let mut frame = 0u64;
        for ty in &slots {
            let Some(size) = substitute(ty, args, &unused).and_then(|ty| self.size(&ty)) else {
                let message = format!(
                    "profile `rt` cannot determine the size of `{ty}` in `{}` (EFF-4.14)",
                    self.name(id)
                );
                self.refuse("E-RT-STACK", span, message);
                return None;
            };
            frame = frame.saturating_add(size);
        }
        let mut deepest = 0u64;
        for (callee, values, call) in calls {
            let instance = self.instantiate(callee, &values, call, args, &unused);
            deepest = deepest.max(self.bound(callee, instance, depth + 1)?);
        }
        Some(
            frame
                .saturating_mul(COPY_FACTOR)
                .saturating_add(FRAME_OVERHEAD)
                .saturating_add(deepest),
        )
    }

    /// The type arguments of `callee` at a call made by an instance of the
    /// caller. A parameter no value names stays unbound.
    fn instantiate(
        &self,
        callee: NodeId,
        values: &[NodeId],
        call: NodeId,
        args: &[Type],
        unused: &BTreeSet<usize>,
    ) -> Vec<Type> {
        let facts = &self.checked.facts;
        let Some(sig) = facts.fn_sigs.get(&callee) else {
            return Vec::new();
        };
        let mut found = BTreeMap::new();
        let params = sig.params.iter().map(|p| &p.ty);
        let pairs = params.zip(values).chain([(&sig.ret, &call)]);
        for (param, node) in pairs {
            let actual = facts.expr_types.get(node);
            if let Some(actual) = actual.and_then(|t| substitute(t, args, unused)) {
                unify(param, &actual, &mut found);
            }
        }
        let count = found.keys().next_back().map_or(0, |last| last + 1);
        (0..count)
            .map(|i| found.remove(&i).unwrap_or(Type::Error))
            .collect()
    }

    /// Bytes a value of `ty` takes in a frame, rounded up; `None` if unknown.
    fn size(&mut self, ty: &Type) -> Option<u64> {
        if let Some(size) = self.sizes.get(ty) {
            return Some(*size);
        }
        let word = |size: u64| size.saturating_add(7) / 8 * 8;
        let size = match ty {
            Type::Error | Type::Param { .. } => return None,
            Type::Array { elem, len } => self.size(elem)?.saturating_mul(*len as u64),
            Type::Tuple(items) => self.sum(items)?,
            Type::Option(inner) => word(self.size(inner)?).saturating_add(8),
            Type::Result(ok, err) => word(self.size(ok)?.max(self.size(err)?)).saturating_add(8),
            Type::Ref { .. } => 16,
            Type::String | Type::Vec(_) | Type::Slice(_) | Type::Str => 32,
            Type::Nominal { def, args, .. } => {
                let variants = self.fields(*def);
                if variants.is_empty() {
                    // A library type: a header, its content being on the heap.
                    64
                } else {
                    let mut largest = 0u64;
                    let none = BTreeSet::new();
                    for fields in variants {
                        let fields: Option<Vec<Type>> =
                            fields.iter().map(|t| substitute(t, args, &none)).collect();
                        largest = largest.max(self.sum(&fields?)?);
                    }
                    largest.saturating_add(8)
                }
            }
            _ => ty.min_bytes(),
        };
        self.sizes.insert(ty.clone(), size);
        Some(size)
    }

    fn sum(&mut self, items: &[Type]) -> Option<u64> {
        items.iter().try_fold(0u64, |sum, item| {
            Some(sum.saturating_add(self.size(item)?.saturating_add(7) / 8 * 8))
        })
    }

    fn slot(&self, node: NodeId, types: &BTreeMap<NodeId, Type>, span: Span, out: &mut Body) {
        match types.get(&node) {
            Some(ty) => out.slots.push(ty.clone()),
            None => out.unknown = Some(span),
        }
    }

    fn pat(&self, pat: &Pat, out: &mut Body) {
        match &pat.kind {
            PatKind::Binding { .. } => {
                self.slot(pat.id, &self.checked.facts.pat_types, pat.span, out);
            }
            PatKind::Tuple(items) => items.iter().for_each(|p| self.pat(p, out)),
            PatKind::Variant { fields, .. } => match fields {
                VariantPatFields::Tuple(items) => items.iter().for_each(|p| self.pat(p, out)),
                VariantPatFields::Struct(items) => {
                    items.iter().for_each(|f| self.pat(&f.pat, out));
                }
            },
            PatKind::Wild | PatKind::Lit(_) | PatKind::Path(_) => {}
        }
    }

    fn block(&self, block: &Block, out: &mut Body) {
        for stmt in &block.stmts {
            match &stmt.kind {
                StmtKind::Let(stmt) => {
                    self.pat(&stmt.pat, out);
                    if let Some(init) = &stmt.init {
                        self.expr(init, out);
                    }
                }
                StmtKind::Expr { expr, .. } => self.expr(expr, out),
            }
        }
        if let Some(tail) = &block.tail {
            self.expr(tail, out);
        }
    }

    fn expr(&self, expr: &Expr, out: &mut Body) {
        let facts = &self.checked.facts;
        let types = &facts.expr_types;
        // The value this expression builds in the frame. Reading a place
        // (path, field, index) builds none.
        if matches!(
            expr.kind,
            ExprKind::Array(_)
                | ExprKind::ArrayRepeat { .. }
                | ExprKind::Tuple(_)
                | ExprKind::StructLit { .. }
                | ExprKind::Call { .. }
                | ExprKind::MethodCall { .. }
                | ExprKind::If { .. }
                | ExprKind::Match { .. }
                | ExprKind::Block(_)
                | ExprKind::Unsafe(_)
                | ExprKind::Try(_)
        ) {
            self.slot(expr.id, types, expr.span, out);
        }
        match &expr.kind {
            ExprKind::Call { args, .. } => {
                // Arguments passed by value are copied.
                for arg in args {
                    self.slot(arg.id, types, arg.span, out);
                    self.expr(arg, out);
                }
                match facts.calls.get(&expr.id) {
                    Some(CallTarget::UserFn { item }) => {
                        let values = args.iter().map(|a| a.id).collect();
                        out.calls.push((*item, values, expr.id));
                    }
                    Some(CallTarget::BuiltinFn { .. } | CallTarget::VariantCtor { .. }) => {}
                    Some(CallTarget::Error) | None => out.unknown = Some(expr.span),
                }
            }
            ExprKind::MethodCall { receiver, args, .. } => {
                for value in std::iter::once(&**receiver).chain(args) {
                    self.expr(value, out);
                }
                for arg in args {
                    self.slot(arg.id, types, arg.span, out);
                }
                match facts.methods.get(&expr.id) {
                    Some(MethodTarget::User { item }) => {
                        let values = std::iter::once(receiver.id)
                            .chain(args.iter().map(|a| a.id))
                            .collect();
                        out.calls.push((*item, values, expr.id));
                    }
                    Some(MethodTarget::Builtin { .. }) => {}
                    Some(MethodTarget::Error) | None => out.unknown = Some(expr.span),
                }
            }
            ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } => {
                self.expr(base, out);
            }
            ExprKind::Index { base, index } => {
                self.expr(base, out);
                self.expr(index, out);
            }
            ExprKind::Unary { expr: inner, .. }
            | ExprKind::Cast { expr: inner, .. }
            | ExprKind::Try(inner)
            | ExprKind::Await(inner)
            | ExprKind::Return(Some(inner)) => self.expr(inner, out),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.expr(lhs, out);
                self.expr(rhs, out);
            }
            ExprKind::Assign { target, value } | ExprKind::AssignOp { target, value, .. } => {
                self.expr(target, out);
                self.expr(value, out);
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.expr(cond, out);
                self.block(then_block, out);
                if let Some(other) = else_branch {
                    self.expr(other, out);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee, out);
                for arm in arms {
                    self.pat(&arm.pat, out);
                    self.expr(&arm.body, out);
                }
            }
            ExprKind::While { cond, body } => {
                self.expr(cond, out);
                self.block(body, out);
            }
            ExprKind::Loop { body } | ExprKind::Block(body) | ExprKind::Unsafe(body) => {
                self.block(body, out);
            }
            ExprKind::For { pat, iter, body } => {
                self.pat(pat, out);
                if !matches!(iter.kind, ExprKind::Range { .. }) {
                    // Iterating a value copies it.
                    self.slot(iter.id, types, iter.span, out);
                }
                self.expr(iter, out);
                self.block(body, out);
            }
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                items.iter().for_each(|e| self.expr(e, out));
            }
            ExprKind::ArrayRepeat { value, len } => {
                self.expr(value, out);
                self.expr(len, out);
            }
            ExprKind::StructLit { fields, .. } => {
                fields.iter().for_each(|f| self.expr(&f.value, out));
            }
            ExprKind::Range { start, end, .. } => {
                for bound in start.iter().chain(end.iter()) {
                    self.expr(bound, out);
                }
            }
            ExprKind::Return(None)
            | ExprKind::Unit
            | ExprKind::Int { .. }
            | ExprKind::Float { .. }
            | ExprKind::Bool(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_)
            | ExprKind::SelfValue
            | ExprKind::Path(_)
            | ExprKind::Break
            | ExprKind::Continue => {}
        }
    }
}

/// `ty` with each parameter replaced; `None` when one is unbound.
fn substitute(ty: &Type, args: &[Type], unused: &BTreeSet<usize>) -> Option<Type> {
    let one = |t: &Type| substitute(t, args, unused).map(Box::new);
    let all = |ts: &[Type]| {
        ts.iter()
            .map(|t| substitute(t, args, unused))
            .collect::<Option<Vec<_>>>()
    };
    Some(match ty {
        Type::Param { index, .. } => match args.get(*index) {
            Some(Type::Error) | None if unused.contains(index) => Type::Unit,
            Some(Type::Error) | None => return None,
            Some(found) => found.clone(),
        },
        Type::Ref { mutable, inner } => Type::Ref {
            mutable: *mutable,
            inner: one(inner)?,
        },
        Type::Array { elem, len } => Type::Array {
            elem: one(elem)?,
            len: *len,
        },
        Type::Slice(inner) => Type::Slice(one(inner)?),
        Type::Vec(inner) => Type::Vec(one(inner)?),
        Type::Option(inner) => Type::Option(one(inner)?),
        Type::Result(ok, err) => Type::Result(one(ok)?, one(err)?),
        Type::Tuple(items) => Type::Tuple(all(items)?),
        Type::Nominal {
            def,
            name,
            args: inner,
        } => Type::Nominal {
            def: *def,
            name: name.clone(),
            args: all(inner)?,
        },
        other => other.clone(),
    })
}

/// Bind the parameters of `pattern` from `actual`, ignoring the references a
/// call adds or removes.
fn unify(pattern: &Type, actual: &Type, found: &mut BTreeMap<usize, Type>) {
    match (pattern, actual) {
        (Type::Param { index, .. }, _) => {
            found.entry(*index).or_insert_with(|| actual.clone());
        }
        (Type::Ref { inner: a, .. }, Type::Ref { inner: b, .. })
        | (Type::Slice(a), Type::Slice(b))
        | (Type::Slice(a), Type::Array { elem: b, .. })
        | (Type::Slice(a), Type::Vec(b))
        | (Type::Vec(a), Type::Vec(b))
        | (Type::Option(a), Type::Option(b))
        | (Type::Array { elem: a, .. }, Type::Array { elem: b, .. }) => unify(a, b, found),
        (Type::Ref { inner, .. }, _) => unify(inner, actual, found),
        (_, Type::Ref { inner, .. }) => unify(pattern, inner, found),
        (Type::Result(a, b), Type::Result(c, d)) => {
            unify(a, c, found);
            unify(b, d, found);
        }
        (Type::Tuple(a), Type::Tuple(b))
        | (Type::Nominal { args: a, .. }, Type::Nominal { args: b, .. }) => {
            a.iter().zip(b).for_each(|(a, b)| unify(a, b, found));
        }
        _ => {}
    }
}
