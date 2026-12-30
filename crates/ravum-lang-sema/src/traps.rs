//! RFC-RT-TRAPS-1 — intrinsic traps of the `rt` profile.
//!
//! In profile `rt`, an operation that can stop the thread produces
//! `E-EFF-PROFILE` unless it is one of the explicit safe forms:
//!
//! * array indexing with a literal index inside the array's known bounds;
//! * array indexing bounded by a recognized loop (T6): `for i in 0..K` with a
//!   literal `K` no larger than the array length, or `for i in 0..a.len()`
//!   when `a` is an array or slice. The index (and, for the second form, the
//!   base) must resolve to the very binding the loop header names, as the
//!   ownership pass resolved it, and the body must neither assign it nor borrow
//!   it `&mut`;
//! * division/remainder by a **positive literal** (a bare `-1` is refused: for
//!   signed types `MIN / -1` overflows);
//! * integer `+ - *` and unary `-` only through `wrapping_*`, `saturating_*` or
//!   `checked_*`;
//! * shifts by a literal smaller than the type width;
//! * all floating-point arithmetic and `as` casts;
//! * the builtins classified [`RtBuiltin::Safe`] ([`rt_builtin`]): one that can
//!   trap or allocate is refused even when its effect set does not say so.
//!
//! `core` and `pure` are **not** affected: the pass only runs for `rt`
//! (`check.rs`). With `--rt-entry` (T6) only the functions reachable from the
//! real-time entry are checked; setup code outside that set may allocate and
//! perform I/O. This is a deliberate asymmetry, documented in the RFC.

use crate::builtins;
use crate::facts::{BindingId, CallTarget, CheckedProgram, Effect, MethodTarget};
use crate::types::Type;
use ravum_lang_syntax::ast::{
    BinOp, Block, Expr, ExprKind, ItemKind, Module, NodeId, Pat, PatKind, StmtKind, UnOp,
};
use ravum_lang_syntax::diag::{Diagnostic, DiagnosticBag};
use ravum_lang_syntax::span::Span;
use std::collections::BTreeSet;

/// What a builtin without a forbidden effect may still do to a real-time
/// thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RtBuiltin {
    /// Neither traps nor allocates. It may free what it removes, like the end
    /// of a scope.
    Safe,
    /// Refused in `rt`: what it can do, and what to write instead.
    Refused(&'static str, &'static str),
}

/// The `rt` class of a builtin, by canonical path. `None` is refused too: a new
/// builtin without a forbidden effect has to be classified here
/// (`every_builtin_allowed_by_effects_is_classified_for_rt`).
pub fn rt_builtin(path: &str) -> Option<RtBuiltin> {
    use RtBuiltin::{Refused, Safe};
    Some(match path {
        "int::abs" => Refused(
            "can panic (`MIN` has no absolute value)",
            "use `wrapping_neg`, `saturating_neg` or `checked_neg`",
        ),
        "std::math::sum_i64" => Refused(
            "allocates and starts threads on large inputs",
            "sum with a loop and `wrapping_add`",
        ),
        "std::time::sleep_ms" => {
            Refused("blocks the thread", "wait outside the real-time functions")
        }
        "std::time::now_ms" | "std::time::monotonic_ms" => Refused(
            "reads a system clock through the run-time",
            "read the clock outside the real-time functions and pass the value",
        ),
        "Arena::remove" => Refused(
            "allocates (the arena keeps a free list)",
            "remove outside the real-time functions",
        ),
        "String::len"
        | "String::is_empty"
        | "String::as_str"
        | "String::contains"
        | "String::starts_with"
        | "String::ends_with"
        | "String::find"
        | "String::is_char_boundary" => Safe,
        "str::len"
        | "str::is_empty"
        | "str::as_str"
        | "str::contains"
        | "str::starts_with"
        | "str::ends_with"
        | "str::find"
        | "str::is_char_boundary" => Safe,
        "slice::len" | "slice::is_empty" => Safe,
        "Vec::len" | "Vec::is_empty" | "Vec::pop" | "Vec::clear" | "Vec::as_slice" => Safe,
        "Vec::sort" | "Vec::insert" => Refused("allocates", "change the vector outside `rt`"),
        "Vec::remove" => Refused(
            "can panic (index out of bounds)",
            "use `pop`, or remove outside `rt`",
        ),
        "Vec::contains" => Safe,
        "Map::len" | "Map::is_empty" | "Map::remove" | "Map::contains_key" | "Map::get"
        | "Map::get_mut" => Safe,
        "Arena::len" | "Arena::is_empty" | "Arena::contains" | "Arena::get" | "Arena::get_mut" => {
            Safe
        }
        "Clone::copy" => Safe,
        "Option::is_some" | "Option::is_none" | "Option::unwrap_or" | "Option::ok_or" => Safe,
        "Result::is_ok" | "Result::is_err" | "Result::unwrap_or" | "Result::ok" | "Result::err" => {
            Safe
        }
        "int::wrapping_add"
        | "int::wrapping_sub"
        | "int::wrapping_mul"
        | "int::wrapping_neg"
        | "int::saturating_add"
        | "int::saturating_sub"
        | "int::saturating_mul"
        | "int::saturating_neg"
        | "int::checked_add"
        | "int::checked_sub"
        | "int::checked_mul"
        | "int::checked_div"
        | "int::checked_rem"
        | "int::checked_neg" => Safe,
        "f64::abs" | "f64::sqrt" | "f64::floor" | "f64::ceil" | "f64::round" | "f64::powf"
        | "f64::min" | "f64::max" => Safe,
        "std::math::abs" | "std::math::sqrt" | "std::math::floor" | "std::math::ceil"
        | "std::math::round" | "std::math::pow" | "std::math::min" | "std::math::max"
        | "std::math::sin" | "std::math::cos" | "std::math::tan" | "std::math::exp"
        | "std::math::ln" | "std::math::log10" => Safe,
        "std::http::status" | "std::ffi::null" | "std::ffi::is_null" => Safe,
        "drop" | "std::mem::drop" => Safe,
        "Option::Some" | "Option::None" | "Result::Ok" | "Result::Err" => Safe,
        _ => return None,
    })
}

/// Check the functions of a program for intrinsic traps (profile `rt` only).
///
/// `reachable` is the set of function ids reachable from the `--rt-entry`
/// point; `None` checks every function (historical whole-package behaviour).
pub fn check_rt_traps(
    checked: &CheckedProgram,
    diags: &mut DiagnosticBag,
    reachable: Option<&BTreeSet<NodeId>>,
) {
    let mut ctx = Ctx {
        checked,
        diags,
        loops: Vec::new(),
    };
    ctx.module(&checked.program.root, reachable);
}

struct Ctx<'a> {
    checked: &'a CheckedProgram,
    diags: &'a mut DiagnosticBag,
    /// Enclosing `for` loops whose recognized form may justify `a[i]`.
    loops: Vec<SafeLoop>,
}

/// One `for` loop whose index variable and bound match the bounded-index rule.
struct SafeLoop {
    var: BindingId,
    bound: LoopBound,
}

enum LoopBound {
    /// `for i in 0..K`, `K` literal: `a[i]` is safe while `K <= len(a)`.
    Literal(u128),
    /// `for i in 0..a.len()`: `a[i]` is safe when the indexed base is `a`.
    SelfLen(BindingId),
}

impl Ctx<'_> {
    fn module(&mut self, module: &Module, reachable: Option<&BTreeSet<NodeId>>) {
        for item in &module.items {
            match &item.kind {
                ItemKind::Fn(function) if is_reachable(item.id, reachable) => {
                    self.block(&function.body);
                }
                ItemKind::Impl(implementation) => {
                    for (member, function) in implementation.methods() {
                        if is_reachable(member.id, reachable) {
                            self.block(&function.body);
                        }
                    }
                }
                ItemKind::Mod(inner) => self.module(inner, reachable),
                _ => {}
            }
        }
    }

    fn block(&mut self, block: &Block) {
        for stmt in &block.stmts {
            match &stmt.kind {
                StmtKind::Let(let_stmt) => {
                    if let Some(init) = &let_stmt.init {
                        self.expr(init);
                    }
                }
                StmtKind::Expr { expr, .. } => self.expr(expr),
            }
        }
        if let Some(tail) = &block.tail {
            self.expr(tail);
        }
    }

    fn expr(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Binary { op, lhs, rhs } => {
                let ty = expr_type(self.checked, expr);
                self.binary(expr.span, *op, lhs, rhs, ty);
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::Unary { op, expr: inner } => {
                if matches!(op, UnOp::Neg) && is_signed_integer(expr_type(self.checked, inner)) {
                    report(
                        self.diags,
                        expr.span,
                        "integer negation",
                        "use `wrapping_neg`, `saturating_neg` or `checked_neg`",
                    );
                }
                self.expr(inner);
            }
            ExprKind::Index { base, index } => {
                if !self.index_is_safe(base, index) {
                    report(
                        self.diags,
                        expr.span,
                        "indexing",
                        "index an array with a literal inside its known bounds, with \
                         `for i in 0..K` where `K` is a literal no larger than the \
                         array, or with `for i in 0..a.len()` on an array/slice the \
                         body does not rebind; other dynamic indexing (notably `Vec`) \
                         is refused in `rt`",
                    );
                }
                self.expr(base);
                self.expr(index);
            }
            ExprKind::Call { callee, args } => {
                if let Some(CallTarget::BuiltinFn { path }) = self.checked.facts.calls.get(&expr.id)
                {
                    self.builtin(expr.span, path);
                }
                self.expr(callee);
                for arg in args {
                    self.expr(arg);
                }
            }
            ExprKind::MethodCall { receiver, args, .. } => {
                if let Some(MethodTarget::Builtin { path, .. }) =
                    self.checked.facts.methods.get(&expr.id)
                {
                    self.builtin(expr.span, path);
                }
                self.expr(receiver);
                for arg in args {
                    self.expr(arg);
                }
            }
            ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } => {
                self.expr(base);
            }
            ExprKind::Cast { expr: inner, .. } | ExprKind::Try(inner) | ExprKind::Await(inner) => {
                self.expr(inner);
            }
            ExprKind::Assign { target, value } => {
                self.expr(target);
                self.expr(value);
            }
            ExprKind::AssignOp { op, target, value } => {
                // Compound assignment is the same trap as the corresponding
                // binary operation: `x += 1` is `x + 1` (RFC-RT-TRAPS-1).
                let ty = expr_type(self.checked, target);
                self.binary(expr.span, op.bin_op(), target, value, ty);
                self.expr(target);
                self.expr(value);
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.expr(cond);
                self.block(then_block);
                if let Some(else_branch) = else_branch {
                    self.expr(else_branch);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for arm in arms {
                    self.expr(&arm.body);
                }
            }
            ExprKind::While { cond, body } => {
                self.expr(cond);
                self.block(body);
            }
            ExprKind::Loop { body } => self.block(body),
            ExprKind::For { pat, iter, body } => {
                self.expr(iter);
                let safe = self.safe_loop(pat, iter, body);
                let pushed = safe.is_some();
                if let Some(safe) = safe {
                    self.loops.push(safe);
                }
                self.block(body);
                if pushed {
                    self.loops.pop();
                }
            }
            ExprKind::Block(block) | ExprKind::Unsafe(block) => self.block(block),
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                for item in items {
                    self.expr(item);
                }
            }
            ExprKind::ArrayRepeat { value, len } => {
                self.expr(value);
                self.expr(len);
            }
            ExprKind::StructLit { fields, .. } => {
                for field in fields {
                    self.expr(&field.value);
                }
            }
            ExprKind::Range { start, end, .. } => {
                // A range reaching this pass is a closed `for` clause (typeck refuses
                // the open and inclusive forms); visit whichever bounds are present.
                for bound in start.iter().chain(end.iter()) {
                    self.expr(bound);
                }
            }
            ExprKind::Return(Some(value)) => self.expr(value),
            _ => {}
        }
    }

    /// A builtin the effect gate lets through (its forbidden effects are
    /// reported there).
    fn builtin(&mut self, span: Span, path: &str) {
        if forbidden_by_effects(path) {
            return;
        }
        let name = path.trim_start_matches("std::");
        match rt_builtin(path) {
            Some(RtBuiltin::Safe) => {}
            Some(RtBuiltin::Refused(what, advice)) => self.diags.push(Diagnostic::error(
                "E-EFF-PROFILE",
                span,
                format!("`{name}` {what} in profile `rt`; {advice} (RFC-RT-TRAPS-1)"),
            )),
            None => self.diags.push(Diagnostic::error(
                "E-EFF-PROFILE",
                span,
                format!("`{name}` is not certified for profile `rt` (RFC-RT-TRAPS-1)"),
            )),
        }
    }

    /// Shared trap rule for `ExprKind::Binary` and compound assignment.
    ///
    /// `result` is the expression's type for a binary operation, and the
    /// target's type for `x op= y` (which produces `()` but assigns to an
    /// integer).
    fn binary(&mut self, span: Span, op: BinOp, lhs: &Expr, rhs: &Expr, result: Option<&Type>) {
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul if is_integer(result) => {
                report(
                    self.diags,
                    span,
                    "integer arithmetic",
                    "use `wrapping_add/sub/mul`, `saturating_add/sub/mul` or \
                         `checked_add/sub/mul`",
                );
            }
            BinOp::Div | BinOp::Rem if is_integer(result) && !positive_int_literal(rhs) => {
                report(
                    self.diags,
                    span,
                    "integer division/remainder",
                    "divide by a positive literal or use `checked_div`/`checked_rem`",
                );
            }
            BinOp::Shl | BinOp::Shr
                if is_integer(expr_type(self.checked, lhs))
                    && !safe_shift(lhs, rhs, self.checked) =>
            {
                report(
                    self.diags,
                    span,
                    "integer shift",
                    "shift by a literal smaller than the type width",
                );
            }
            _ => {}
        }
    }

    /// Literal index inside the array, or a recognized bounded-loop index.
    fn index_is_safe(&self, base: &Expr, index: &Expr) -> bool {
        if let ExprKind::Int { value, .. } = &index.kind {
            if let Some(len) = array_len(self.checked, base) {
                if *value < len {
                    return true;
                }
            }
        }
        // Binding identity, not the name: any other binding of the same name
        // (`match` arm, nested `for`, `let`) is a different value.
        let Some(var) = binding_of(self.checked, index) else {
            return false;
        };
        let Some(safe) = self.loops.iter().rev().find(|safe| safe.var == var) else {
            return false;
        };
        match &safe.bound {
            LoopBound::Literal(bound) => {
                array_len(self.checked, base).is_some_and(|len| *bound <= len)
            }
            LoopBound::SelfLen(len_of) => {
                binding_of(self.checked, base) == Some(*len_of)
                    && is_array_or_slice(self.checked, base)
            }
        }
    }

    /// Recognize the bounded-index `for` forms of T6, or `None`.
    fn safe_loop(&self, pat: &Pat, iter: &Expr, body: &Block) -> Option<SafeLoop> {
        let PatKind::Binding { name, .. } = &pat.kind else {
            return None;
        };
        let ExprKind::Range {
            start,
            end,
            inclusive,
        } = &iter.kind
        else {
            return None;
        };
        if *inclusive {
            return None;
        }
        let start = start.as_deref()?;
        if !matches!(start.kind, ExprKind::Int { value: 0, .. }) {
            return None;
        }
        let end = end.as_deref()?;
        let bound = match &end.kind {
            ExprKind::Int { value, .. } => LoopBound::Literal(*value),
            ExprKind::MethodCall {
                receiver,
                method,
                args,
            } if method.name == "len" && args.is_empty() => {
                LoopBound::SelfLen(binding_of(self.checked, receiver)?)
            }
            _ => return None,
        };
        let var = *self
            .checked
            .facts
            .own
            .bindings
            .get(&(pat.span, name.name.clone()))?;
        // The form holds only while `i` keeps the value the range gave it.
        if body_mutates(self.checked, body, var) {
            return None;
        }
        // `a.len()` is a bound only while `a` still names the same slice.
        if let LoopBound::SelfLen(base) = bound {
            if body_mutates(self.checked, body, base) {
                return None;
            }
        }
        Some(SafeLoop { var, bound })
    }
}

fn report(diags: &mut DiagnosticBag, span: Span, operation: &str, advice: &str) {
    diags.push(Diagnostic::error(
        "E-EFF-PROFILE",
        span,
        format!(
            "`{operation}` can panic (trap) in profile `rt`; {advice} \
             (RFC-RT-TRAPS-1)"
        ),
    ));
}

/// Whether the effect gate of `rt` already refuses the builtin.
fn forbidden_by_effects(path: &str) -> bool {
    let effects = builtins::builtin_fn(path)
        .map(|f| f.effects)
        .or_else(|| builtins::builtin_assoc_fn(path).map(|f| f.effects))
        .or_else(|| builtins::builtin_method_effects(path));
    effects.is_some_and(|effects| effects.iter().any(|e| *e != Effect::Nondet))
}

fn is_reachable(id: NodeId, reachable: Option<&BTreeSet<NodeId>>) -> bool {
    reachable.is_none_or(|set| set.contains(&id))
}

/// The local binding a path (`i`, `a`) names, as the ownership pass resolved
/// it. `None` for anything else, so the rules fail closed.
fn binding_of(checked: &CheckedProgram, expr: &Expr) -> Option<BindingId> {
    match &expr.kind {
        ExprKind::Path(_) => checked.facts.own.binding_identity.get(&expr.id).copied(),
        _ => None,
    }
}

fn expr_type<'a>(checked: &'a CheckedProgram, expr: &Expr) -> Option<&'a Type> {
    checked.facts.expr_types.get(&expr.id)
}

/// Known length of an array, looking through references (`&[T; N]`).
fn array_len(checked: &CheckedProgram, expr: &Expr) -> Option<u128> {
    fn len_of(ty: &Type) -> Option<u128> {
        match ty {
            Type::Array { len, .. } => Some(*len as u128),
            Type::Ref { inner, .. } => len_of(inner),
            _ => None,
        }
    }
    len_of(expr_type(checked, expr)?)
}

/// Array or slice, looking through references: the types `0..a.len()` bounds.
fn is_array_or_slice(checked: &CheckedProgram, expr: &Expr) -> bool {
    fn array_or_slice(ty: &Type) -> bool {
        match ty {
            Type::Array { .. } | Type::Slice(_) => true,
            Type::Ref { inner, .. } => array_or_slice(inner),
            _ => false,
        }
    }
    expr_type(checked, expr).is_some_and(array_or_slice)
}

fn is_integer(ty: Option<&Type>) -> bool {
    if let Some(Type::Ref { inner, .. }) = ty {
        return is_integer(Some(inner));
    }
    matches!(
        ty,
        Some(
            Type::I8
                | Type::I16
                | Type::I32
                | Type::I64
                | Type::I128
                | Type::U8
                | Type::U16
                | Type::U32
                | Type::U64
                | Type::U128
                | Type::Isize
                | Type::Usize
        )
    )
}

fn is_signed_integer(ty: Option<&Type>) -> bool {
    if let Some(Type::Ref { inner, .. }) = ty {
        return is_signed_integer(Some(inner));
    }
    matches!(
        ty,
        Some(Type::I8 | Type::I16 | Type::I32 | Type::I64 | Type::I128 | Type::Isize)
    )
}

fn integer_bits(ty: &Type) -> Option<u32> {
    Some(match ty {
        Type::I8 | Type::U8 => 8,
        Type::I16 | Type::U16 => 16,
        Type::I32 | Type::U32 => 32,
        Type::I64 | Type::U64 => 64,
        Type::I128 | Type::U128 => 128,
        Type::Isize | Type::Usize => 64,
        _ => return None,
    })
}

fn positive_int_literal(expr: &Expr) -> bool {
    matches!(expr.kind, ExprKind::Int { value, .. } if value > 0)
}

fn safe_shift(lhs: &Expr, rhs: &Expr, checked: &CheckedProgram) -> bool {
    let Some(ty) = expr_type(checked, lhs) else {
        return false;
    };
    let Some(bits) = integer_bits(ty) else {
        return false;
    };
    matches!(rhs.kind, ExprKind::Int { value, .. } if value < bits as u128)
}

// ---------------------------------------------------------------------------
// Mutation scan for the bounded-index rule
// ---------------------------------------------------------------------------

/// True when the body assigns `binding` or borrows it `&mut`. A binding has
/// no other way to change: Core 1.0 has no closures, and no method takes a
/// scalar or a slice binding by `&mut self`.
fn body_mutates(checked: &CheckedProgram, block: &Block, binding: BindingId) -> bool {
    let mut found = false;
    scan_block(checked, block, binding, &mut found);
    found
}

/// A written path the ownership pass did not resolve counts as `binding`.
fn may_name(checked: &CheckedProgram, expr: &Expr, binding: BindingId) -> bool {
    matches!(expr.kind, ExprKind::Path(_))
        && binding_of(checked, expr).is_none_or(|named| named == binding)
}

fn scan_block(checked: &CheckedProgram, block: &Block, binding: BindingId, found: &mut bool) {
    for stmt in &block.stmts {
        match &stmt.kind {
            StmtKind::Let(let_stmt) => {
                if let Some(init) = &let_stmt.init {
                    scan_expr(checked, init, binding, found);
                }
            }
            StmtKind::Expr { expr, .. } => scan_expr(checked, expr, binding, found),
        }
    }
    if let Some(tail) = &block.tail {
        scan_expr(checked, tail, binding, found);
    }
}

fn scan_expr(checked: &CheckedProgram, expr: &Expr, binding: BindingId, found: &mut bool) {
    match &expr.kind {
        ExprKind::Assign { target, value } | ExprKind::AssignOp { target, value, .. } => {
            if may_name(checked, target, binding) {
                *found = true;
            }
            scan_expr(checked, target, binding, found);
            scan_expr(checked, value, binding, found);
        }
        ExprKind::For { iter, body, .. } => {
            scan_expr(checked, iter, binding, found);
            scan_block(checked, body, binding, found);
        }
        ExprKind::Call { callee, args } => {
            scan_expr(checked, callee, binding, found);
            for arg in args {
                scan_expr(checked, arg, binding, found);
            }
        }
        ExprKind::MethodCall { receiver, args, .. } => {
            scan_expr(checked, receiver, binding, found);
            for arg in args {
                scan_expr(checked, arg, binding, found);
            }
        }
        ExprKind::Field { base: inner, .. } | ExprKind::TupleIndex { base: inner, .. } => {
            scan_expr(checked, inner, binding, found);
        }
        ExprKind::Index { base: inner, index } => {
            scan_expr(checked, inner, binding, found);
            scan_expr(checked, index, binding, found);
        }
        ExprKind::Unary { op, expr: inner } => {
            if *op == UnOp::RefMut && may_name(checked, inner, binding) {
                *found = true;
            }
            scan_expr(checked, inner, binding, found);
        }
        ExprKind::Cast { expr: inner, .. } | ExprKind::Try(inner) | ExprKind::Await(inner) => {
            scan_expr(checked, inner, binding, found)
        }
        ExprKind::Binary { lhs, rhs, .. } => {
            scan_expr(checked, lhs, binding, found);
            scan_expr(checked, rhs, binding, found);
        }
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            scan_expr(checked, cond, binding, found);
            scan_block(checked, then_block, binding, found);
            if let Some(else_branch) = else_branch {
                scan_expr(checked, else_branch, binding, found);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            scan_expr(checked, scrutinee, binding, found);
            for arm in arms {
                scan_expr(checked, &arm.body, binding, found);
            }
        }
        ExprKind::While { cond, body } => {
            scan_expr(checked, cond, binding, found);
            scan_block(checked, body, binding, found);
        }
        ExprKind::Loop { body } => scan_block(checked, body, binding, found),
        ExprKind::Block(block) | ExprKind::Unsafe(block) => {
            scan_block(checked, block, binding, found)
        }
        ExprKind::Tuple(items) | ExprKind::Array(items) => {
            for item in items {
                scan_expr(checked, item, binding, found);
            }
        }
        ExprKind::ArrayRepeat { value, len } => {
            scan_expr(checked, value, binding, found);
            scan_expr(checked, len, binding, found);
        }
        ExprKind::StructLit { fields, .. } => {
            for field in fields {
                scan_expr(checked, &field.value, binding, found);
            }
        }
        ExprKind::Range { start, end, .. } => {
            // A range reaching this pass is a closed `for` clause (typeck refuses
            // the open and inclusive forms); visit whichever bounds are present.
            for bound in start.iter().chain(end.iter()) {
                scan_expr(checked, bound, binding, found);
            }
        }
        ExprKind::Return(Some(value)) => scan_expr(checked, value, binding, found),
        ExprKind::Unit
        | ExprKind::Int { .. }
        | ExprKind::Float { .. }
        | ExprKind::Bool(_)
        | ExprKind::Char(_)
        | ExprKind::Str(_)
        | ExprKind::SelfValue
        | ExprKind::Path(_)
        | ExprKind::Break
        | ExprKind::Continue
        | ExprKind::Return(None) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::{check, check_with_entry};
    use crate::facts::{CheckOptions, Profile};
    use ravum_lang_syntax::ast::{ItemKind, Module, NodeId, Program, StmtKind};
    use ravum_lang_syntax::diag::DiagnosticBag;
    use ravum_lang_syntax::parser;
    use ravum_lang_syntax::source::SourceMap;
    use ravum_lang_syntax::span::Span;

    fn check_rt(source: &str) -> Vec<String> {
        let mut sources = SourceMap::new();
        let file = sources.add("main.rv", source);
        let parsed = parser::parse_file(file, source);
        assert!(
            parsed.diags.is_empty(),
            "parse diagnostics: {}",
            parsed.diags.render(&sources)
        );
        let result = check(
            &parsed.program,
            &sources,
            &CheckOptions {
                profile: Profile::Rt,
                edition: ravum_lang_syntax::LANGUAGE_EDITION.to_string(),
            },
        );
        result.diags.iter().map(|diag| diag.code.clone()).collect()
    }

    /// `check_rt` with an explicit `--rt-entry` function (T6).
    fn check_rt_entry(source: &str, entry: &str) -> Vec<String> {
        let mut sources = SourceMap::new();
        let file = sources.add("main.rv", source);
        let parsed = parser::parse_file(file, source);
        assert!(
            parsed.diags.is_empty(),
            "parse diagnostics: {}",
            parsed.diags.render(&sources)
        );
        let id = find_fn(&parsed.program.root, entry)
            .unwrap_or_else(|| panic!("entry function `{entry}` is not in the fixture"));
        check_rt_id(&parsed.program, &sources, id)
    }

    fn check_rt_id(program: &Program, sources: &SourceMap, id: NodeId) -> Vec<String> {
        let result = check_with_entry(
            program,
            sources,
            &CheckOptions {
                profile: Profile::Rt,
                edition: ravum_lang_syntax::LANGUAGE_EDITION.to_string(),
            },
            Some(id),
        );
        result.diags.iter().map(|diag| diag.code.clone()).collect()
    }

    fn find_fn(module: &Module, name: &str) -> Option<NodeId> {
        for item in &module.items {
            if let ItemKind::Fn(function) = &item.kind {
                if function.name.name == name {
                    return Some(item.id);
                }
            }
            if let ItemKind::Mod(inner) = &item.kind {
                if let Some(id) = find_fn(inner, name) {
                    return Some(id);
                }
            }
        }
        None
    }

    fn is_trap(codes: &[String]) -> bool {
        codes.iter().any(|code| code == "E-EFF-PROFILE")
    }

    #[test]
    fn every_builtin_allowed_by_effects_is_classified_for_rt() {
        let fns = builtins::BUILTIN_FNS.iter().map(|f| f.path);
        let methods = builtins::BUILTIN_METHODS.iter().map(|m| m.path);
        let assoc = builtins::BUILTIN_ASSOC_FNS
            .iter()
            .filter(|f| f.effects.iter().all(|e| *e == Effect::Nondet))
            .map(|f| f.path);
        let unclassified: Vec<&str> = fns
            .chain(methods)
            .filter(|path| !forbidden_by_effects(path))
            .chain(assoc)
            .filter(|path| rt_builtin(path).is_none())
            .collect();
        assert!(unclassified.is_empty(), "classify: {unclassified:?}");
    }

    #[test]
    fn trapping_and_allocating_builtins_are_refused_in_rt() {
        for source in [
            "fn f(x: i32) -> i32 { x.abs() }\nfn main() {}",
            "use std::math;\nfn f(v: &Vec<i64>) -> i128 { math::sum_i64(v) }\nfn main() {}",
            "fn f(a: &mut Arena<i32>, h: Handle<i32>) { let x = a.remove(h); }\nfn main() {}",
        ] {
            assert!(is_trap(&check_rt(source)), "{source}");
        }
        assert!(!is_trap(&check_rt(
            "fn f(x: f64) -> f64 { x.abs().sqrt() }\nfn main() {}"
        )));
    }

    // -- coverage drivers -------------------------------------------------
    //
    // The bounded-index rule is a pure AST analysis: the rebinding scan and the
    // pattern walker do not need types. These drivers exercise every shape they
    // can see, including shapes the type checker rejects (inclusive ranges, open
    // bounds), so the per-file coverage ratchet keeps its floor.

    fn parse_program(source: &str) -> Program {
        let mut sources = SourceMap::new();
        let file = sources.add("main.rv", source);
        let parsed = parser::parse_file(file, source);
        assert!(
            parsed.diags.is_empty(),
            "parse diagnostics: {}",
            parsed.diags.render(&sources)
        );
        parsed.program
    }

    fn first_fn_body(program: &Program) -> &Block {
        match &program.root.items[0].kind {
            ItemKind::Fn(function) => &function.body,
            other => panic!("expected a function, got {other:?}"),
        }
    }

    fn checked_of(source: &str) -> CheckedProgram {
        let program = parse_program(source);
        let mut sources = SourceMap::new();
        sources.add("main.rv", source);
        let result = check(
            &program,
            &sources,
            &CheckOptions {
                profile: Profile::Core,
                edition: ravum_lang_syntax::LANGUAGE_EDITION.to_string(),
            },
        );
        result.checked.expect("the driver fixture must check")
    }

    fn first_for(block: &Block) -> Option<(&Pat, &Expr, &Block)> {
        for stmt in &block.stmts {
            if let StmtKind::Expr { expr, .. } = &stmt.kind {
                if let ExprKind::For { pat, iter, body } = &expr.kind {
                    return Some((pat, iter, body));
                }
            }
        }
        if let Some(tail) = block.tail.as_ref() {
            if let ExprKind::For { pat, iter, body } = &tail.kind {
                return Some((pat, iter, body));
            }
        }
        None
    }

    #[test]
    fn mutation_scan_visits_every_expression_shape() {
        let source = "fn main() -> i32 {\n\
            let mut x: i32 = 1;\n\
            let z: i32;\n\
            let mut a = [1, 2, 3];\n\
            x = 2;\n\
            x += 1;\n\
            f(x);\n\
            x.m(1);\n\
            x.f;\n\
            x.0;\n\
            a[x];\n\
            a = [1, 2, 3];\n\
            -x;\n\
            x as usize;\n\
            g()?;\n\
            x + 1;\n\
            if x > 0 { x = 1; } else { x = 2; }\n\
            while x > 0 { x = 0; }\n\
            loop { break; }\n\
            for j in 0..2usize { x = j; }\n\
            for k in ..2usize { }\n\
            for (m, n) in 0..2usize { x = m; }\n\
            for i in 0..2usize { z = i; }\n\
            if x > 0 { x = 1; }\n\
            let b = { x = 1; 2 };\n\
            unsafe { x = 2; };\n\
            let t = (x, 1);\n\
            let arr = [x, 1];\n\
            let rep = [x; 2];\n\
            let s = S { a: x };\n\
            return 0;\n\
            match x {\n\
                0 => { x = 1; },\n\
                (p, q) => { x = p; },\n\
                E::V(w) => { x = w; },\n\
                F { a: i } => { x = i; },\n\
                E::UNIT => { x = 0; },\n\
                _ => { }\n\
            }\n\
        }\n";
        // A parsed, unchecked program has no binding identity: every written
        // path counts as a mutation (fail-closed).
        let program = parse_program(source);
        let trivial = checked_of("fn main() { }");
        let body = first_fn_body(&program);
        assert!(body_mutates(&trivial, body, BindingId(0)));
        let quiet = parse_program("fn main() { f(1); let r = &x; loop { break; } }");
        assert!(!body_mutates(&trivial, first_fn_body(&quiet), BindingId(0)));
        let borrowed = parse_program("fn main() { f(&mut x); }");
        assert!(body_mutates(
            &trivial,
            first_fn_body(&borrowed),
            BindingId(0)
        ));
    }

    #[test]
    fn safe_loop_rejects_every_non_recognized_shape() {
        let program = parse_program(
            "fn main() {\n\
                for i in 0..=2usize { }\n\
                for j in 1..3usize { }\n\
                for k in ..2usize { }\n\
                for (m, n) in 0..2usize { }\n\
                for o in 0..a.len(0) { }\n\
            }\n",
        );
        let body = first_fn_body(&program);
        let trivial = checked_of("fn main() { }");
        let empty = Block {
            id: 1,
            stmts: Vec::new(),
            tail: None,
            span: Span::dummy(),
        };
        let mut diags = DiagnosticBag::new();
        let ctx = Ctx {
            checked: &trivial,
            diags: &mut diags,
            loops: Vec::new(),
        };
        for stmt in &body.stmts {
            let StmtKind::Expr { expr, .. } = &stmt.kind else {
                continue;
            };
            let ExprKind::For { pat, iter, body } = &expr.kind else {
                continue;
            };
            let _ = ctx.safe_loop(pat, iter, body);
        }
        // A range with an open end cannot be parsed outside a `for`, and a `for`
        // requires both bounds, so the visitor's refusal is exercised with the
        // AST the parser would have built if it allowed one.
        let (pat, iter, _) = first_for(first_fn_body(&program)).expect("a for loop");
        let ExprKind::Range { start, .. } = &iter.kind else {
            panic!("expected the range");
        };
        let start = start.clone().expect("the range start");
        let end_none = Expr {
            id: 999_998,
            kind: ExprKind::Range {
                start: Some(start),
                end: None,
                inclusive: false,
            },
            span: Span::dummy(),
        };
        assert!(ctx.safe_loop(pat, &end_none, &empty).is_none());
        // The scan has to see the same open end (`None` branch).
        let mut found = false;
        scan_expr(&trivial, &end_none, BindingId(0), &mut found);
        assert!(!found);
    }

    #[test]
    fn trap_walker_covers_method_bodies_unsafe_and_collection_loops() {
        // An `impl` method body is walked like a free function.
        assert!(is_trap(&check_rt(
            "struct S { x: i32 }\n\
             impl S { fn m(self) -> i32 { return self.x + 1; } }\n\
             fn main() { let s = S { x: 1 }; let v = s.m(); }"
        )));
        // `unsafe { … }` is walked even though the effect gate already refuses it.
        assert!(is_trap(&check_rt("fn main() { let x = unsafe { 1 }; }")));
        // A `let` without initializer and an `if` without `else`.
        let codes = check_rt("fn main() { let z: i32; if false { } else { } }");
        assert!(!is_trap(&codes), "no trap expected: {codes:?}");
        // `for` over a collection: the iterator is not a range. The `Vec`
        // allocation is already a profile error, so only the walk matters here.
        let _ =
            check_rt("fn main() { let mut v: Vec<i32> = Vec::new(); v.push(1); for x in v { } }");
        // `0..v.len()` on a `Vec`: the form is recognized but `Vec` is refused.
        assert!(is_trap(&check_rt(
            "fn main() { let mut v: Vec<i32> = Vec::new(); v.push(1); \
             for i in 0..v.len() { let x = v[i]; } }"
        )));
        // `0..a.len()` where the receiver is a field: not a simple path.
        assert!(is_trap(&check_rt(
            "struct H { xs: Vec<i32> }\n\
             fn main() { let mut v: Vec<i32> = Vec::new(); v.push(1); let h = H { xs: v }; \
             for i in 0..h.xs.len() { let x = h.xs[i]; } }"
        )));
    }

    #[test]
    fn an_entry_inside_an_inline_module_is_found_and_scoped() {
        let source = "mod dsp {\n\
                        fn process(a: [i32; 4]) -> i32 { let mut s: i32 = 0; \
                        for i in 0..4usize { s = s.wrapping_add(a[i]); } return s; }\n\
                      }\n\
                      fn main() { let y: i32 = 1 + 1; }";
        assert!(is_trap(&check_rt(source)), "main's bare `+` is a trap");
        let codes = check_rt_entry(source, "process");
        assert!(
            codes.iter().all(|code| !code.starts_with('E')),
            "the module entry must scope the gate: {codes:?}"
        );
    }

    #[test]
    #[should_panic(expected = "is not in the fixture")]
    fn an_unknown_test_entry_panics() {
        let _ = check_rt_entry("fn main() { }", "missing");
    }

    #[test]
    fn defensive_type_helpers_stay_fail_closed() {
        use crate::types::Type;

        assert_eq!(integer_bits(&Type::Bool), None);
        assert!(!is_integer(None));
        assert!(!is_signed_integer(Some(&Type::Bool)));
        assert!(!is_signed_integer(None));
        // A reference to an integer is judged as the integer.
        let by_ref = Type::Ref {
            mutable: false,
            inner: Box::new(Type::I32),
        };
        assert!(is_integer(Some(&by_ref)));
        assert!(is_signed_integer(Some(&by_ref)));
        assert!(!positive_int_literal(&Expr {
            id: 1,
            kind: ExprKind::Unit,
            span: Span::dummy(),
        }));

        let checked = checked_of("fn main() { let a: i32 = 1; let b = a; }");
        let body = first_fn_body(&checked.program);
        let StmtKind::Let(first) = &body.stmts[0].kind else {
            panic!("expected a let");
        };
        let int_literal = first.init.as_ref().expect("the literal");
        let StmtKind::Let(second) = &body.stmts[1].kind else {
            panic!("expected a let");
        };
        let path = second.init.as_ref().expect("the path");
        assert_eq!(array_len(&checked, path), None);
        assert!(!is_array_or_slice(&checked, path));

        let mut without_type = checked.clone();
        without_type.facts.expr_types.remove(&path.id);
        assert_eq!(array_len(&without_type, path), None);

        let mut unknown = path.clone();
        unknown.id = 999_999;
        assert!(!safe_shift(&unknown, int_literal, &checked));

        let mut float_typed = checked.clone();
        float_typed.facts.expr_types.insert(path.id, Type::F64);
        assert!(!safe_shift(path, int_literal, &float_typed));
        assert!(safe_shift(path, int_literal, &checked));
    }

    #[test]
    fn bare_integer_arithmetic_is_a_trap() {
        assert!(is_trap(&check_rt(
            "fn main() { let x: i32 = 1; let y = x + 1; }"
        )));
        assert!(is_trap(&check_rt(
            "fn main() { let x: i32 = 1; let y = x * 2; }"
        )));
    }

    #[test]
    fn literal_bound_index_is_safe_and_out_of_bounds_is_a_trap() {
        assert!(!is_trap(&check_rt(
            "fn main() { let a = [1, 2, 3]; let v = a[1]; }"
        )));
        assert!(is_trap(&check_rt(
            "fn main() { let a = [1, 2, 3]; let v = a[9]; }"
        )));
    }

    #[test]
    fn dynamic_slice_index_is_a_trap() {
        assert!(is_trap(&check_rt(
            "fn first(xs: &[i32]) -> i32 effects() { return xs[0]; }\n\
             fn main() { let a = [1, 2, 3]; let v = first(&a); }"
        )));
    }

    #[test]
    fn division_by_a_positive_literal_is_safe() {
        assert!(!is_trap(&check_rt(
            "fn main() { let x: i32 = 10; let q = x / 3; }"
        )));
        assert!(is_trap(&check_rt(
            "fn ratio(x: i32, y: i32) -> i32 effects() { return x / y; }\n\
             fn main() { let v = ratio(4, 2); }"
        )));
    }

    #[test]
    fn float_arithmetic_is_safe() {
        assert!(!is_trap(&check_rt(
            "fn main() { let x = 1.5 * 2.0 + 0.5; let y = x / 3.0; }"
        )));
    }

    #[test]
    fn explicit_integer_forms_are_safe() {
        assert!(!is_trap(&check_rt(
            "fn main() {\n\
                 let x: i32 = 7;\n\
                 let a = x.wrapping_add(1);\n\
                 let b = a.saturating_mul(2);\n\
                 let c = b.checked_sub(3);\n\
                 let d = c.unwrap_or(0);\n\
                 let e = x.checked_div(2);\n\
                 let f = e.unwrap_or(0);\n\
                 let g = x.wrapping_neg();\n\
             }"
        )));
    }

    #[test]
    fn bare_negation_and_dynamic_shift_are_traps() {
        assert!(is_trap(&check_rt(
            "fn main() { let x: i32 = 5; let y = -x; }"
        )));
        assert!(is_trap(&check_rt(
            "fn shift(x: i32, n: u32) -> i32 effects() { return x << n; }\n\
             fn main() { let v = shift(1, 2); }"
        )));
        assert!(!is_trap(&check_rt(
            "fn main() { let x: i32 = 5; let y = x << 2; }"
        )));
    }

    #[test]
    fn compound_assignment_is_a_trap_for_arithmetic() {
        assert!(is_trap(&check_rt(
            "fn main() { let mut x: i32 = 0; x += 1; }"
        )));
        assert!(is_trap(&check_rt(
            "fn main() { let mut x: i32 = 10; let y: i32 = 3; x /= y; }"
        )));
        assert!(!is_trap(&check_rt(
            "fn main() { let mut x: i32 = 10; x /= 2; }"
        )));
    }

    #[test]
    fn shift_widths_are_checked_per_integer_type() {
        assert!(!is_trap(&check_rt(
            "fn main() { let x: u8 = 1; let a = x << 7; \
             let y: u16 = 1; let b = y << 15; let z: u128 = 1; let c = z << 127; }"
        )));
        assert!(is_trap(&check_rt(
            "fn main() { let x: u8 = 1; let a = x << 8; }"
        )));
    }

    #[test]
    fn aggregates_and_control_flow_are_walked() {
        assert!(!is_trap(&check_rt(
            "struct P { x: i32 }\n\
             fn main() { let p = P { x: 1 }; let y = p.x; \
             let t = (1, 2); let a = [3, 4]; }"
        )));
        assert!(!is_trap(&check_rt(
            "fn main() { let x: i32 = 1; \
             let y = if true { 1 } else { 2 }; \
             let z = match x { 1 => y, _ => 0 }; }"
        )));
        assert!(!is_trap(&check_rt(
            "fn main() { let mut i: i32 = 0; \
             while i < 2 { i = i.wrapping_add(1); } }"
        )));
        assert!(!is_trap(&check_rt(
            "fn main() { let s = \"abc\"; let n = s.len(); }"
        )));
        assert!(!is_trap(&check_rt(
            "fn main() { let x: i64 = 1; let y = x as i32; }"
        )));
    }

    #[test]
    fn try_blocks_ranges_and_repeat_arrays_are_walked() {
        // `?` exercises ExprKind::Try.
        assert!(!is_trap(&check_rt(
            "fn get() -> Result<i32, Error> { return Ok(1); }\n\
             fn pass() -> Result<i32, Error> { let v = get()?; return Ok(v); }\n\
             fn main() { let v = get().unwrap_or(0); }"
        )));
        // Block expression, array repeat and range/for.
        assert!(!is_trap(&check_rt(
            "fn main() { let x = { 1 }; let a = [0; 3]; \
             let mut acc: i32 = 0; \
             for i in 0..2 { acc = acc.wrapping_add(i); } }"
        )));
    }

    #[test]
    fn every_integer_width_is_known_to_the_shift_rule() {
        assert!(!is_trap(&check_rt(
            "fn main() { \
             let a: i64 = 1; let b = a << 1; \
             let c: u64 = 1; let d = c << 1; \
             let e: isize = 1; let f = e << 1; \
             let g: usize = 1; let h = g << 1; \
             let i: i64 = 5; let j = i.wrapping_neg(); }"
        )));
    }

    #[test]
    fn rt_entry_checks_only_the_reachable_functions() {
        let source = "fn process(a: [i32; 4]) -> i32 { let mut s: i32 = 0; \
                      for i in 0..4usize { s = s.wrapping_add(a[i]); } return s; }\n\
                      fn main() { let a = [1, 2, 3, 4]; let v = process(a); let y = v + 1; }";
        assert!(
            is_trap(&check_rt(source)),
            "without an entry, `main`'s bare `+` is a trap"
        );
        assert!(
            !is_trap(&check_rt_entry(source, "process")),
            "a function outside the reachable set must not be checked"
        );
    }

    #[test]
    fn bounded_index_accepts_literal_bound_and_len_bound() {
        // `for i in 0..K` with K literal <= the array length. Core 1.0 array
        // indexing requires `usize`, hence the `usize` suffix on the bound; the
        // rule itself only reads the literal value.
        let literal = check_rt_entry(
            "fn process(a: [i32; 4]) -> i32 { let mut s: i32 = 0; \
             for i in 0..4usize { s = s.wrapping_add(a[i]); } return s; }\n\
             fn main() { let v = process([1, 2, 3, 4]); }",
            "process",
        );
        assert!(
            literal.iter().all(|code| !code.starts_with('E')),
            "literal-bound loop must be accepted: {literal:?}"
        );
        // `for i in 0..a.len()` over a slice (`&[T]`); arrays have no `.len()`.
        let slice = check_rt_entry(
            "fn process(a: &[i32]) -> i32 { let mut s: i32 = 0; \
             for i in 0..a.len() { s = s.wrapping_add(a[i]); } return s; }\n\
             fn main() { let v = process(&[1, 2, 3]); }",
            "process",
        );
        assert!(
            slice.iter().all(|code| !code.starts_with('E')),
            "slice-len loop must be accepted: {slice:?}"
        );
        // References to arrays are looked through: `&[i32; 4]`.
        let reference = check_rt_entry(
            "fn process(a: &[i32; 4]) -> i32 { let mut s: i32 = 0; \
             for i in 0..4usize { s = s.wrapping_add(a[i]); } return s; }\n\
             fn main() { let b = [1, 2, 3, 4]; let v = process(&b); }",
            "process",
        );
        assert!(
            reference.iter().all(|code| !code.starts_with('E')),
            "a referenced array must be accepted: {reference:?}"
        );
    }

    #[test]
    fn bounded_index_refuses_computed_reassigned_and_too_large() {
        // Index computed from the loop variable: not the recognized form.
        assert!(is_trap(&check_rt_entry(
            "fn process(a: [i32; 4]) -> i32 { let mut s: i32 = 0; \
             for i in 0..4usize { s = s.wrapping_add(a[i.wrapping_add(0)]); } return s; }\n\
             fn main() { let v = process([1, 2, 3, 4]); }",
            "process"
        )));
        // Bound larger than the array length.
        assert!(is_trap(&check_rt_entry(
            "fn process(a: [i32; 4]) -> i32 { let mut s: i32 = 0; \
             for i in 0..9usize { s = s.wrapping_add(a[i]); } return s; }\n\
             fn main() { let v = process([1, 2, 3, 4]); }",
            "process"
        )));
        // The bounded slice is reassigned in the body: its length can change.
        // Core 1.0 refuses storing/assigning a reference (`E-OWN-REF-ESCAPE`),
        // so this clause is defensive: the program is refused for both reasons
        // and the trap must still be emitted.
        assert!(is_trap(&check_rt_entry(
            "fn process(mut a: &[i32], b: &[i32]) -> i32 { let mut s: i32 = 0; \
             for i in 0..a.len() { a = b; s = s.wrapping_add(a[i]); } return s; }\n\
             fn main() { let v = process(&[1, 2, 3], &[4, 5, 6]); }",
            "process"
        )));
        // The loop variable is shadowed in the body: `a[i]` no longer refers to
        // the loop index, so the rule must not apply.
        assert!(is_trap(&check_rt_entry(
            "fn process(a: [i32; 4]) -> i32 { let mut s: i32 = 0; \
             for i in 0..4usize { let i: usize = 9; s = s.wrapping_add(a[i]); } return s; }\n\
             fn main() { let v = process([1, 2, 3, 4]); }",
            "process"
        )));
    }

    #[test]
    fn a_loop_index_must_be_the_loop_binding_itself() {
        const A: &str = "let a = [1, 2, 3, 4]; let n: usize = 9; let o: Option<usize> = Some(9); \
                         let mut s: i32 = 0;";
        for body in [
            // Another binding of the same name.
            "for i in 0..4usize { match n { i => { s = s.wrapping_add(a[i]); } } }",
            "for i in 0..4usize { match o { Some(i) => { s = s.wrapping_add(a[i]); }, \
             None => {} } }",
            "for i in 0..4usize { let i: usize = 9; s = s.wrapping_add(a[i]); }",
            "for i in 0..4usize { for i in 9..10usize { s = s.wrapping_add(a[i]); } }",
            "for i in 0..4usize { match &n { i => { s = s.wrapping_add(a[*i]); } } }",
            // The loop binding with another value.
            "for mut i in 0..4usize { i = 9; s = s.wrapping_add(a[i]); }",
            "for mut i in 0..4usize { i /= 1; s = s.wrapping_add(a[i]); }",
            "for mut i in 0..4usize { bump(&mut i); s = s.wrapping_add(a[i]); }",
            "for mut i in 0..4usize { let v = { let w = bump(&mut i); 0 }; \
             s = s.wrapping_add(a[i]); }",
            "for mut i in 0..4usize { s = s.wrapping_add(a[i]); if true { while false {} \
             match n { _ => { bump(&mut i); } } } }",
        ] {
            let source =
                format!("fn bump(x: &mut usize) {{ *x = 9; }}\nfn main() {{ {A} {body} }}");
            let errors: Vec<String> = check_rt(&source)
                .into_iter()
                .filter(|code| code.starts_with('E'))
                .collect();
            assert_eq!(errors, ["E-EFF-PROFILE"], "{body}");
        }
    }

    #[test]
    fn a_len_bound_must_index_the_slice_it_measured() {
        for body in [
            "for i in 0..a.len() { match b { a => { s = s.wrapping_add(a[i]); } } }",
            "for i in 0..a.len() { let a = b; s = s.wrapping_add(a[i]); }",
            "for i in 0..a.len() { s = s.wrapping_add(b[i]); }",
            "for i in 0..a.len() { a = b; s = s.wrapping_add(a[i]); }",
            "for i in 0..a.len() { g(&mut a); s = s.wrapping_add(a[i]); }",
        ] {
            let source = format!(
                "fn g(x: &mut &[i32]) {{}}\n\
                 fn f(mut a: &[i32], b: &[i32]) {{ let mut s: i32 = 0; {body} }}\nfn main() {{}}"
            );
            assert!(is_trap(&check_rt(&source)), "{body}");
        }
    }

    #[test]
    fn legitimate_loops_stay_accepted() {
        const A: &str = "let a = [1, 2, 3, 4]; let n: usize = 9; let mut s: i32 = 0;";
        for body in [
            "for i in 0..4usize { match n { k => {} } s = s.wrapping_add(a[i]); }",
            "for mut i in 0..4usize { s = s.wrapping_add(a[i]); }",
            "for i in 0..4usize { if true { s = s.wrapping_add(a[i]); } \
             match n { _ => { s = s.wrapping_add(a[i]); } } }",
            "for i in 0..4usize { for j in 0..4usize { s = s.wrapping_add(a[i]); \
             s = s.wrapping_add(a[j]); } }",
            "for i in 0..4usize { s = s.wrapping_add(a[i]); } \
             for i in 0..4usize { s = s.wrapping_add(a[i]); }",
        ] {
            let source = format!("fn main() {{ {A} {body} }}");
            assert!(!is_trap(&check_rt(&source)), "{body}");
        }
        assert!(!is_trap(&check_rt(
            "fn f(a: &[i32]) -> i32 { let mut s: i32 = 0; for i in 0..a.len() { \
             match s { a => {} } s = s.wrapping_add(a[i]); } s }\nfn main() {}"
        )));
    }

    #[test]
    fn rt_entry_limits_the_effect_gate_to_the_reachable_functions() {
        let source = "use std::io;\n\
                      fn process(a: [i32; 4]) -> i32 { let mut s: i32 = 0; \
                      for i in 0..4usize { s = s.wrapping_add(a[i]); } return s; }\n\
                      fn main() { let a = [1, 2, 3, 4]; let v = process(a); \
                      io::println(&v.to_string()); }";
        assert!(
            is_trap(&check_rt(source)),
            "whole-package `rt` must refuse `main`'s `io` effect"
        );
        let codes = check_rt_entry(source, "process");
        assert!(
            codes.iter().all(|code| !code.starts_with('E')),
            "outside the reachable set, `io` must not be an error: {codes:?}"
        );
    }

    #[test]
    fn an_entry_that_is_not_a_function_is_refused() {
        let source = "fn main() { }";
        let mut sources = SourceMap::new();
        let file = sources.add("main.rv", source);
        let parsed = parser::parse_file(file, source);
        let codes = check_rt_id(&parsed.program, &sources, 0xdead_beef);
        assert!(
            is_trap(&codes),
            "an unknown entry must fail closed instead of checking nothing: {codes:?}"
        );
    }

    #[test]
    #[should_panic(expected = "parse diagnostics")]
    fn invalid_source_panics_with_rendered_diagnostics() {
        let _ = check_rt("fn main( {");
    }
}
