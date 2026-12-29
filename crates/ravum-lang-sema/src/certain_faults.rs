//! Information-only facts: operations of a checked program that fail on
//! constant operands. Nothing here changes what is accepted, and no runtime
//! check is removed (`docs/rfc/RFC-CONSTANT-CHECKS.md`).
//!
//! What a fact proves: **evaluating this expression always panics**, and no
//! branch of the enclosing function skips it: every run of that function which
//! gets this far fails there (or earlier, inside the same expression). An
//! earlier operation may still stop the run first (panic, exit, a call that
//! never returns), and nothing says the function is ever called.
//!
//! To keep that claim, the walk of a body records nothing inside a conditional
//! part (`if`/`match` arms, loop bodies, the right side of `&&`/`||`), and stops
//! for good at the first construct that can jump over the rest (`return`, `?`,
//! `loop`, a `break`/`continue`, an expression of type `!`). `async fn` bodies
//! are not read: they only run when awaited.
//!
//! The pass is a pure function of the [`CheckedProgram`] and is not part of
//! [`crate::check`]: it costs nothing unless asked for.

use crate::facts::{BindingId, CallTarget, CheckedProgram, Resolution};
use crate::types::Type;
use ravum_lang_syntax::ast::{
    BinOp, Block, CompoundOp, Expr, ExprKind, FnItem, Item, ItemKind, NodeId, PatKind, PathRoot,
    StmtKind, UnOp,
};
use ravum_lang_syntax::span::Span;
use std::cell::RefCell;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FaultKind {
    DivisionByZero,
    RemainderByZero,
    ArithmeticOverflow,
    ShiftOverflow,
    IndexOutOfBounds,
    RequiresFalse,
}

impl FaultKind {
    pub fn name(self) -> &'static str {
        match self {
            FaultKind::DivisionByZero => "division_by_zero",
            FaultKind::RemainderByZero => "remainder_by_zero",
            FaultKind::ArithmeticOverflow => "arithmetic_overflow",
            FaultKind::ShiftOverflow => "shift_overflow",
            FaultKind::IndexOutOfBounds => "index_out_of_bounds",
            FaultKind::RequiresFalse => "requires_false",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertainFault {
    pub kind: FaultKind,
    pub span: Span,
    /// Name of the function whose body holds the expression.
    pub function: String,
    pub message: String,
}

/// The facts of every function body, ordered by `(file, start, kind)`.
pub fn certain_faults(checked: &CheckedProgram) -> Vec<CertainFault> {
    let mut functions = BTreeMap::new();
    let mut constants = BTreeMap::new();
    collect(&checked.program.root.items, &mut functions, &mut constants);
    let mut out = Vec::new();
    for (id, item) in &functions {
        if item.is_async {
            continue;
        }
        Walk {
            checked,
            functions: &functions,
            constants: &constants,
            function: &item.name.name,
            locals: BTreeMap::new(),
            memo: RefCell::default(),
            open: true,
            out: &mut out,
        }
        .block(&functions[id].body);
    }
    out.sort_by_key(|f| (f.span.file, f.span.start, f.kind));
    out
}

fn collect<'a>(
    items: &'a [Item],
    functions: &mut BTreeMap<NodeId, &'a FnItem>,
    constants: &mut BTreeMap<NodeId, &'a Expr>,
) {
    for item in items {
        match &item.kind {
            ItemKind::Fn(f) => {
                functions.insert(item.id, f);
            }
            ItemKind::Const(c) => {
                constants.insert(item.id, &c.value);
            }
            ItemKind::Impl(imp) => collect(&imp.items, functions, constants),
            ItemKind::Mod(m) => collect(&m.items, functions, constants),
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Value {
    Int(i128),
    Bool(bool),
}

/// Value of an arithmetic operation on two constants.
enum Outcome {
    Known(Value),
    Unknown,
    Fails(FaultKind),
}

struct Walk<'a, 'o> {
    checked: &'a CheckedProgram,
    functions: &'a BTreeMap<NodeId, &'a FnItem>,
    /// Initializer of every `const`. It is evaluated here, by the rules of
    /// this pass: the value the checker folded is not trusted, so `!`, casts
    /// and values above `i128::MAX` stay unknown.
    constants: &'a BTreeMap<NodeId, &'a Expr>,
    function: &'a str,
    /// Immutable `let` bindings with a constant initializer.
    locals: BTreeMap<BindingId, Value>,
    /// Values already computed outside clauses, so that a long operator
    /// chain is evaluated once, not once per level.
    memo: RefCell<BTreeMap<NodeId, Option<Value>>>,
    /// False once a construct may have jumped over the code that follows.
    open: bool,
    out: &'o mut Vec<CertainFault>,
}

impl<'a> Walk<'a, '_> {
    fn block(&mut self, block: &'a Block) {
        for stmt in &block.stmts {
            match &stmt.kind {
                StmtKind::Let(let_stmt) => {
                    let Some(init) = &let_stmt.init else {
                        continue;
                    };
                    self.expr(init);
                    if let PatKind::Binding {
                        mutable: false,
                        name,
                    } = &let_stmt.pat.kind
                    {
                        let binding = self
                            .checked
                            .facts
                            .own
                            .bindings
                            .get(&(let_stmt.pat.span, name.name.clone()));
                        if let (Some(&binding), Some(value)) = (binding, self.value(init, None)) {
                            self.locals.insert(binding, value);
                        }
                    }
                }
                StmtKind::Expr { expr, .. } => self.expr(expr),
            }
        }
        if let Some(tail) = &block.tail {
            self.expr(tail);
        }
    }

    /// A part that may not run: nothing is recorded in it, but a jump inside
    /// it closes the walk.
    fn conditional(&mut self, jumps: bool) {
        if jumps {
            self.open = false;
        }
    }

    /// Record the faults of `expr`, visiting its parts in evaluation order.
    fn expr(&mut self, expr: &'a Expr) {
        if !self.open {
            return;
        }
        match &expr.kind {
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.expr(cond);
                let jumps = block_jumps(self.checked, then_block)
                    || else_branch
                        .as_deref()
                        .is_some_and(|e| jumps(self.checked, e));
                self.conditional(jumps);
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                let jumps = arms.iter().any(|arm| jumps(self.checked, &arm.body));
                self.conditional(jumps);
            }
            ExprKind::Binary {
                op: BinOp::And | BinOp::Or,
                lhs,
                rhs,
            } => {
                self.expr(lhs);
                let jumps = jumps(self.checked, rhs);
                self.conditional(jumps);
            }
            ExprKind::While { cond, body } => {
                self.expr(cond);
                let jumps = block_jumps(self.checked, body);
                self.conditional(jumps);
            }
            ExprKind::For { iter, body, .. } => {
                self.expr(iter);
                let jumps = block_jumps(self.checked, body);
                self.conditional(jumps);
            }
            ExprKind::Loop { .. } | ExprKind::Break | ExprKind::Continue => self.open = false,
            ExprKind::Return(value) => {
                if let Some(value) = value {
                    self.expr(value);
                }
                self.open = false;
            }
            ExprKind::Try(inner) => {
                self.expr(inner);
                self.open = false;
            }
            ExprKind::Block(block) | ExprKind::Unsafe(block) => self.block(block),
            // The order between a place and its value is not relied upon.
            ExprKind::Assign { target, value } | ExprKind::AssignOp { target, value, .. } => {
                if jumps(self.checked, target) || jumps(self.checked, value) {
                    self.open = false;
                    return;
                }
                self.expr(value);
                self.expr(target);
                if let ExprKind::AssignOp { op, .. } = &expr.kind {
                    self.compound(expr.span, *op, target, value);
                }
            }
            _ => {
                for child in children(expr) {
                    self.expr(child);
                }
                if self.open {
                    self.operation(expr);
                }
            }
        }
        if matches!(
            self.checked.facts.expr_types.get(&expr.id),
            Some(Type::Never)
        ) {
            self.open = false;
        }
    }

    /// The fault of one operation whose parts were already visited.
    fn operation(&mut self, expr: &'a Expr) {
        match &expr.kind {
            ExprKind::Binary { op, lhs, rhs } => {
                let ty = self.int_type(lhs);
                if let Some(ty) = ty {
                    let (l, r) = (self.value(lhs, None), self.value(rhs, None));
                    if let Outcome::Fails(kind) = binary(*op, &ty, l, r) {
                        self.report(kind, expr.span, operation_message(kind, &ty));
                    }
                }
            }
            ExprKind::Unary {
                op: UnOp::Neg,
                expr: inner,
            } if !matches!(inner.kind, ExprKind::Int { .. }) => {
                if let (Some(ty), Some(Value::Int(v))) =
                    (self.int_type(inner), self.value(inner, None))
                {
                    if v.checked_neg().is_none_or(|n| !fits(n, &ty)) {
                        let kind = FaultKind::ArithmeticOverflow;
                        self.report(kind, expr.span, operation_message(kind, &ty));
                    }
                }
            }
            ExprKind::Index { base, index } => {
                let Some(len) = self.array_len(base) else {
                    return;
                };
                if let Some(Value::Int(i)) = self.value(index, None) {
                    if i >= 0 && i as u128 >= len as u128 {
                        self.report(
                            FaultKind::IndexOutOfBounds,
                            expr.span,
                            format!("index {i} is out of bounds for an array of length {len}"),
                        );
                    }
                }
            }
            ExprKind::Call { args, .. } => self.requires(expr, args),
            _ => {}
        }
    }

    fn compound(&mut self, span: Span, op: CompoundOp, target: &Expr, value: &Expr) {
        if !self.open {
            return;
        }
        let op = match op {
            CompoundOp::Div => BinOp::Div,
            CompoundOp::Rem => BinOp::Rem,
            CompoundOp::Shl => BinOp::Shl,
            CompoundOp::Shr => BinOp::Shr,
            // The target is mutable, so its value is not a constant.
            _ => return,
        };
        let Some(ty) = self.int_type(target) else {
            return;
        };
        let right = self.value(value, None);
        if let Outcome::Fails(kind) = binary(op, &ty, None, right) {
            self.report(kind, span, operation_message(kind, &ty));
        }
    }

    /// A call whose `requires` is false for its constant arguments.
    fn requires(&mut self, call: &Expr, args: &[Expr]) {
        let Some(CallTarget::UserFn { item }) = self.checked.facts.calls.get(&call.id) else {
            return;
        };
        let (Some(callee), Some(sig)) = (
            self.functions.get(item),
            self.checked.facts.fn_sigs.get(item),
        ) else {
            return;
        };
        if callee.is_async || sig.receiver.is_some() || sig.params.len() != args.len() {
            return;
        }
        let env: BTreeMap<&str, Option<Value>> = sig
            .params
            .iter()
            .zip(args)
            .map(|(p, a)| (p.name.as_str(), self.value(a, None)))
            .collect();
        for clause in &callee.contracts {
            if clause.kind == ravum_lang_syntax::ast::ContractKind::Requires
                && self.value(&clause.expr, Some(&env)) == Some(Value::Bool(false))
            {
                self.report(
                    FaultKind::RequiresFalse,
                    call.span,
                    format!(
                        "`{}` requires {}, false for these arguments",
                        sig.name, clause.text
                    ),
                );
                return;
            }
        }
    }

    fn report(&mut self, kind: FaultKind, span: Span, message: String) {
        self.out.push(CertainFault {
            kind,
            span,
            function: self.function.to_string(),
            message,
        });
    }

    fn int_type(&self, expr: &Expr) -> Option<Type> {
        let mut ty = self.checked.facts.expr_types.get(&expr.id)?;
        while let Type::Ref { inner, .. } = ty {
            ty = inner;
        }
        ty.is_int().then(|| ty.clone())
    }

    fn array_len(&self, expr: &Expr) -> Option<usize> {
        let mut ty = self.checked.facts.expr_types.get(&expr.id)?;
        while let Type::Ref { inner, .. } = ty {
            ty = inner;
        }
        match ty {
            Type::Array { len, .. } => Some(*len),
            _ => None,
        }
    }

    /// The constant value of `expr`, or `None` when it is not known or its
    /// evaluation fails. `clause` gives the parameters of the contract clause
    /// being evaluated, which hide every other name.
    fn value(&self, expr: &Expr, clause: Option<&BTreeMap<&str, Option<Value>>>) -> Option<Value> {
        if clause.is_some() {
            return self.evaluate(expr, clause);
        }
        if let Some(value) = self.memo.borrow().get(&expr.id) {
            return *value;
        }
        let value = self.evaluate(expr, None);
        self.memo.borrow_mut().insert(expr.id, value);
        value
    }

    fn evaluate(
        &self,
        expr: &Expr,
        clause: Option<&BTreeMap<&str, Option<Value>>>,
    ) -> Option<Value> {
        match &expr.kind {
            ExprKind::Int { value, .. } => {
                let ty = self.int_type(expr)?;
                let value = i128::try_from(*value).ok()?;
                fits(value, &ty).then_some(Value::Int(value))
            }
            ExprKind::Bool(value) => Some(Value::Bool(*value)),
            ExprKind::Path(path) => {
                if let Some(env) = clause {
                    if let (PathRoot::Plain, [segment]) = (&path.root, &path.segments[..]) {
                        if let Some(value) = env.get(segment.name.name.as_str()) {
                            return *value;
                        }
                    }
                }
                match self.checked.facts.resolutions.get(&path.id)? {
                    // A `const` cannot name another one (G-5.13): no cycle.
                    Resolution::Item { item } => self.value(self.constants.get(item)?, None),
                    Resolution::Local { .. } if clause.is_none() => {
                        let binding = self.checked.facts.own.binding_identity.get(&expr.id)?;
                        self.locals.get(binding).copied()
                    }
                    _ => None,
                }
            }
            ExprKind::Unary { op, expr: inner } => match (op, &inner.kind) {
                // `-128i8`: the magnitude alone does not fit the type.
                (UnOp::Neg, ExprKind::Int { value, .. }) => {
                    let ty = self.int_type(expr)?;
                    let value = 0i128.checked_sub_unsigned(*value)?;
                    fits(value, &ty).then_some(Value::Int(value))
                }
                (UnOp::Neg, _) => {
                    let ty = self.int_type(expr)?;
                    match self.value(inner, clause)? {
                        Value::Int(v) => v.checked_neg().filter(|n| fits(*n, &ty)).map(Value::Int),
                        Value::Bool(_) => None,
                    }
                }
                (UnOp::Not, _) => match self.value(inner, clause)? {
                    Value::Bool(v) => Some(Value::Bool(!v)),
                    Value::Int(_) => None,
                },
                _ => None,
            },
            ExprKind::Binary { op, lhs, rhs } => {
                let left = self.value(lhs, clause)?;
                match (op, left) {
                    (BinOp::And, Value::Bool(false)) => return Some(left),
                    (BinOp::Or, Value::Bool(true)) => return Some(left),
                    _ => {}
                }
                let right = self.value(rhs, clause)?;
                match (left, right) {
                    (Value::Bool(a), Value::Bool(b)) => match op {
                        BinOp::And => Some(Value::Bool(a && b)),
                        BinOp::Or => Some(Value::Bool(a || b)),
                        BinOp::Eq => Some(Value::Bool(a == b)),
                        BinOp::Ne => Some(Value::Bool(a != b)),
                        _ => None,
                    },
                    (Value::Int(_), Value::Int(_)) => {
                        let ty = self.int_type(lhs)?;
                        match binary(*op, &ty, Some(left), Some(right)) {
                            Outcome::Known(v) => Some(v),
                            _ => None,
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

fn operation_message(kind: FaultKind, ty: &Type) -> String {
    match kind {
        FaultKind::DivisionByZero => "this division by zero always panics".to_string(),
        FaultKind::RemainderByZero => "this remainder by zero always panics".to_string(),
        FaultKind::ShiftOverflow => format!("this shift amount always overflows `{ty}`"),
        _ => format!("this operation always overflows `{ty}`"),
    }
}

/// Width of an integer type. `isize`/`usize` count as 64 bits: what overflows
/// 64 bits also overflows a narrower target.
fn bits(ty: &Type) -> u32 {
    match ty {
        Type::I8 | Type::U8 => 8,
        Type::I16 | Type::U16 => 16,
        Type::I32 | Type::U32 => 32,
        Type::I128 | Type::U128 => 128,
        _ => 64,
    }
}

/// Whether `value` belongs to `ty`. A `u128` above `i128::MAX` is never held.
fn fits(value: i128, ty: &Type) -> bool {
    let bits = bits(ty);
    if ty.is_signed_int() {
        bits == 128 || (-(1i128 << (bits - 1))..1i128 << (bits - 1)).contains(&value)
    } else {
        value >= 0 && (bits >= 127 || value < 1i128 << bits)
    }
}

fn binary(op: BinOp, ty: &Type, left: Option<Value>, right: Option<Value>) -> Outcome {
    let int = |v| match v {
        Some(Value::Int(v)) => Some(v),
        _ => None,
    };
    let (left, right) = (int(left), int(right));
    let checked = |result: Option<i128>| match result {
        Some(v) if fits(v, ty) => Outcome::Known(Value::Int(v)),
        Some(v) if v < 0 || *ty != Type::U128 => Outcome::Fails(FaultKind::ArithmeticOverflow),
        // Outside `i128`: an overflow for `i128`, unknown for `u128`.
        None if *ty != Type::U128 => Outcome::Fails(FaultKind::ArithmeticOverflow),
        _ => Outcome::Unknown,
    };
    match (op, left, right) {
        (BinOp::Div, _, Some(0)) => Outcome::Fails(FaultKind::DivisionByZero),
        (BinOp::Rem, _, Some(0)) => Outcome::Fails(FaultKind::RemainderByZero),
        (BinOp::Shl | BinOp::Shr, _, Some(n)) if n >= i128::from(bits(ty)) => {
            Outcome::Fails(FaultKind::ShiftOverflow)
        }
        (BinOp::Add, Some(a), Some(b)) => checked(a.checked_add(b)),
        (BinOp::Sub, Some(a), Some(b)) => checked(a.checked_sub(b)),
        (BinOp::Mul, Some(a), Some(b)) => checked(a.checked_mul(b)),
        (BinOp::Div | BinOp::Rem, Some(a), Some(b)) => {
            // `MIN / -1` and `MIN % -1` both overflow.
            if ty.is_signed_int() && b == -1 && a.checked_neg().is_none_or(|n| !fits(n, ty)) {
                Outcome::Fails(FaultKind::ArithmeticOverflow)
            } else {
                checked(if op == BinOp::Div {
                    a.checked_div(b)
                } else {
                    a.checked_rem(b)
                })
            }
        }
        (BinOp::Eq, Some(a), Some(b)) => Outcome::Known(Value::Bool(a == b)),
        (BinOp::Ne, Some(a), Some(b)) => Outcome::Known(Value::Bool(a != b)),
        (BinOp::Lt, Some(a), Some(b)) => Outcome::Known(Value::Bool(a < b)),
        (BinOp::Le, Some(a), Some(b)) => Outcome::Known(Value::Bool(a <= b)),
        (BinOp::Gt, Some(a), Some(b)) => Outcome::Known(Value::Bool(a > b)),
        (BinOp::Ge, Some(a), Some(b)) => Outcome::Known(Value::Bool(a >= b)),
        _ => Outcome::Unknown,
    }
}

/// Direct sub-expressions, in evaluation order. Control-flow forms are handled
/// by the callers and have none here.
fn children(expr: &Expr) -> Vec<&Expr> {
    match &expr.kind {
        ExprKind::Call { callee, args } => std::iter::once(&**callee).chain(args).collect(),
        ExprKind::MethodCall { receiver, args, .. } => {
            std::iter::once(&**receiver).chain(args).collect()
        }
        ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } => vec![base],
        ExprKind::Index { base, index } => vec![base, index],
        ExprKind::Unary { expr, .. } | ExprKind::Cast { expr, .. } | ExprKind::Await(expr) => {
            vec![expr]
        }
        ExprKind::Binary { lhs, rhs, .. } => vec![lhs, rhs],
        ExprKind::Tuple(items) | ExprKind::Array(items) => items.iter().collect(),
        ExprKind::ArrayRepeat { value, .. } => vec![value],
        ExprKind::StructLit { fields, .. } => fields.iter().map(|f| &f.value).collect(),
        ExprKind::Range { start, end, .. } => {
            start.iter().chain(end.iter()).map(|b| &**b).collect()
        }
        _ => Vec::new(),
    }
}

/// Whether evaluating `expr` may jump over what follows it.
fn jumps(checked: &CheckedProgram, expr: &Expr) -> bool {
    if matches!(checked.facts.expr_types.get(&expr.id), Some(Type::Never)) {
        return true;
    }
    match &expr.kind {
        ExprKind::Return(_)
        | ExprKind::Try(_)
        | ExprKind::Break
        | ExprKind::Continue
        | ExprKind::Loop { .. } => true,
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            jumps(checked, cond)
                || block_jumps(checked, then_block)
                || else_branch.as_deref().is_some_and(|e| jumps(checked, e))
        }
        ExprKind::Match { scrutinee, arms } => {
            jumps(checked, scrutinee) || arms.iter().any(|a| jumps(checked, &a.body))
        }
        ExprKind::While { cond, body } => jumps(checked, cond) || block_jumps(checked, body),
        ExprKind::For { iter, body, .. } => jumps(checked, iter) || block_jumps(checked, body),
        ExprKind::Block(block) | ExprKind::Unsafe(block) => block_jumps(checked, block),
        ExprKind::Assign { target, value } | ExprKind::AssignOp { target, value, .. } => {
            jumps(checked, target) || jumps(checked, value)
        }
        _ => children(expr).into_iter().any(|e| jumps(checked, e)),
    }
}

fn block_jumps(checked: &CheckedProgram, block: &Block) -> bool {
    block.stmts.iter().any(|stmt| match &stmt.kind {
        StmtKind::Let(l) => l.init.as_ref().is_some_and(|e| jumps(checked, e)),
        StmtKind::Expr { expr, .. } => jumps(checked, expr),
    }) || block.tail.as_ref().is_some_and(|e| jumps(checked, e))
}
