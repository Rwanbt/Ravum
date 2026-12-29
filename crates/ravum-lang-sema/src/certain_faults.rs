//! Operations of a checked program that fail on constant operands, reported by
//! `check` as `W-TYP-CERTAIN-PANIC` (DIAG-1.11, DEC-1229-2) and, on request, in
//! structured form (`check --facts`). Nothing here changes what is accepted, and
//! no runtime check is removed (`docs/rfc/RFC-CONSTANT-CHECKS.md`).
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
//! The work is bounded. The walk visits each expression a fixed number of times;
//! only `requires` clauses are re-evaluated per call, and each call has a budget
//! of [`REQUIRES_BUDGET`] units for them: once it is spent, nothing is reported
//! for that call. Messages are built only for the faults that are kept, at most
//! [`DIAGNOSTIC_BUDGET`] per file.
//!
//! The pass is a pure function of a complete [`CheckedProgram`]. An incremental
//! check runs it after merging the reused facts and never caches its warnings:
//! they depend on the clauses and constants of other items.

use crate::facts::{BindingId, CallTarget, CheckedProgram, Resolution};
use crate::types::Type;
use ravum_lang_syntax::ast::{
    BinOp, Block, CompoundOp, ContractKind, Expr, ExprKind, FnItem, Item, ItemKind, NodeId,
    PatKind, PathRoot, StmtKind, UnOp,
};
use ravum_lang_syntax::diag::{DiagnosticBag, CERTAIN_PANIC_CODE, DIAGNOSTIC_BUDGET};
use ravum_lang_syntax::span::Span;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

/// Work spent on the `requires` of one call: one unit per contract looked at and
/// per node of a clause evaluated, plus one per 64 bytes of each name compared.
pub const REQUIRES_BUDGET: usize = 256;
/// Longest clause text or function name quoted in a message, in characters.
const QUOTE_BUDGET: usize = 200;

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

/// Add one `W-TYP-CERTAIN-PANIC` per fault of `checked`, then restore the order.
/// The bag keeps these warnings only while their file has room in its budget, so
/// they never change what is accepted.
pub fn warn(checked: &CheckedProgram, diags: &mut DiagnosticBag) {
    let faults = certain_faults(checked);
    if faults.is_empty() {
        return;
    }
    for fault in faults {
        diags.warning(CERTAIN_PANIC_CODE, fault.span, fault.message);
    }
    diags.sort();
}

/// A fault before its message is built.
struct Found<'a> {
    kind: FaultKind,
    span: Span,
    function: &'a str,
    detail: Detail<'a>,
}

enum Detail<'a> {
    Operation(Type),
    Index { index: i128, len: usize },
    Requires { callee: &'a str, clause: &'a str },
}

impl Found<'_> {
    fn build(self) -> CertainFault {
        let message = match self.detail {
            Detail::Operation(ty) => operation_message(self.kind, &ty),
            Detail::Index { index, len } => {
                format!("index {index} is out of bounds for an array of length {len}")
            }
            Detail::Requires { callee, clause } => format!(
                "`{}` requires {}, false for these arguments",
                quote(callee),
                quote(clause)
            ),
        };
        CertainFault {
            kind: self.kind,
            span: self.span,
            function: self.function.to_string(),
            message,
        }
    }
}

fn quote(text: &str) -> std::borrow::Cow<'_, str> {
    match text.char_indices().nth(QUOTE_BUDGET) {
        Some((end, _)) => format!("{}...", &text[..end]).into(),
        None => text.into(),
    }
}

/// The facts of every function body, ordered by `(file, start, kind)`: the
/// first [`DIAGNOSTIC_BUDGET`] of each file.
pub fn certain_faults(checked: &CheckedProgram) -> Vec<CertainFault> {
    let mut functions = BTreeMap::new();
    let mut constants = BTreeMap::new();
    collect(&checked.program.root.items, &mut functions, &mut constants);
    let mut out = Vec::new();
    let memo = RefCell::default();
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
            memo: &memo,
            budget: Cell::new(0),
            open: true,
            out: &mut out,
        }
        .block(&functions[id].body);
    }
    out.sort_by_key(|f| (f.span.file, f.span.start, f.kind));
    let (mut file, mut kept) = (None, 0);
    out.retain(|f| {
        if file != Some(f.span.file) {
            (file, kept) = (Some(f.span.file), 0);
        }
        kept += 1;
        kept <= DIAGNOSTIC_BUDGET
    });
    out.into_iter().map(Found::build).collect()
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
    Int(i128, Width),
    Bool(bool),
}

/// Shape of an integer type. `isize`/`usize` count as 64 bits: what overflows
/// 64 bits also overflows a narrower target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Width {
    bits: u32,
    signed: bool,
}

impl Width {
    fn of(ty: &Type) -> Width {
        let bits = match ty {
            Type::I8 | Type::U8 => 8,
            Type::I16 | Type::U16 => 16,
            Type::I32 | Type::U32 => 32,
            Type::I128 | Type::U128 => 128,
            _ => 64,
        };
        Width {
            bits,
            signed: ty.is_signed_int(),
        }
    }

    /// Whether `value` belongs to the type. A `u128` above `i128::MAX` is never
    /// held.
    fn fits(self, value: i128) -> bool {
        if self.signed {
            self.bits == 128
                || (-(1i128 << (self.bits - 1))..1i128 << (self.bits - 1)).contains(&value)
        } else {
            value >= 0 && (self.bits >= 127 || value < 1i128 << self.bits)
        }
    }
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
    /// Values of `const` initializers and `&&`/`||` chains, shared by all
    /// bodies.
    memo: &'o RefCell<BTreeMap<NodeId, Option<Value>>>,
    /// What is left of the budget of the call whose clauses are evaluated.
    budget: Cell<usize>,
    /// False once a construct may have jumped over the code that follows.
    open: bool,
    out: &'o mut Vec<Found<'a>>,
}

impl<'a> Walk<'a, '_> {
    fn block(&mut self, block: &'a Block) {
        for stmt in &block.stmts {
            match &stmt.kind {
                StmtKind::Let(let_stmt) => {
                    let Some(init) = &let_stmt.init else {
                        continue;
                    };
                    let value = self.expr(init);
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
                        if let (Some(&binding), Some(value)) = (binding, value) {
                            self.locals.insert(binding, value);
                        }
                    }
                }
                StmtKind::Expr { expr, .. } => {
                    self.expr(expr);
                }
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

    /// Record the faults of `expr`, visiting its parts in evaluation order, and
    /// give its constant value.
    fn expr(&mut self, expr: &'a Expr) -> Option<Value> {
        if !self.open {
            return None;
        }
        let mut value = None;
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
                if self.open {
                    value = self.value(expr, None);
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let left = self.expr(lhs);
                let right = self.expr(rhs);
                if self.open {
                    self.operation(expr.span, *op, lhs, left, right);
                    value = left.and_then(|l| combine(*op, l, right));
                }
            }
            ExprKind::Unary { op, expr: inner } => {
                let operand = self.expr(inner);
                if self.open {
                    value = match (op, &inner.kind) {
                        (UnOp::Neg, ExprKind::Int { .. }) => self.value(expr, None),
                        (UnOp::Neg, _) => operand.and_then(|v| {
                            let negated = negate(v);
                            if let (Value::Int(..), None) = (v, negated) {
                                self.overflow(expr.span, inner);
                            }
                            negated
                        }),
                        (UnOp::Not, _) => match operand {
                            Some(Value::Bool(v)) => Some(Value::Bool(!v)),
                            _ => None,
                        },
                        _ => None,
                    };
                }
            }
            ExprKind::Int { .. } | ExprKind::Bool(_) | ExprKind::Path(_) => {
                value = self.value(expr, None);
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
                    return None;
                }
                let right = self.expr(value);
                self.expr(target);
                if let ExprKind::AssignOp { op, .. } = &expr.kind {
                    self.compound(expr.span, *op, target, right);
                }
            }
            _ => {
                for child in children(expr) {
                    self.expr(child);
                }
                if self.open {
                    match &expr.kind {
                        ExprKind::Index { base, index } => self.index(expr.span, base, index),
                        ExprKind::Call { args, .. } => self.requires(expr, args),
                        _ => {}
                    }
                }
            }
        }
        // A constant is never of type `!`: the lookup is only needed otherwise.
        if value.is_none()
            && matches!(
                self.checked.facts.expr_types.get(&expr.id),
                Some(Type::Never)
            )
        {
            self.open = false;
        }
        value
    }

    /// Take `units` of the budget; false when it does not hold them.
    fn spend(&self, units: usize) -> bool {
        match self.budget.get().checked_sub(units) {
            Some(left) => {
                self.budget.set(left);
                true
            }
            None => {
                self.budget.set(0);
                false
            }
        }
    }

    fn operation(
        &mut self,
        span: Span,
        op: BinOp,
        lhs: &Expr,
        left: Option<Value>,
        right: Option<Value>,
    ) {
        // Every fault needs the right operand.
        let Some(Value::Int(right, _)) = right else {
            return;
        };
        let width = match left {
            Some(Value::Int(_, width)) => width,
            _ => match self.int_type(lhs) {
                Some(ty) => Width::of(&ty),
                None => return,
            },
        };
        if let Outcome::Fails(kind) = binary(op, width, int(left), Some(right)) {
            if let Some(ty) = self.int_type(lhs) {
                self.report(kind, span, Detail::Operation(ty));
            }
        }
    }

    fn overflow(&mut self, span: Span, operand: &Expr) {
        if let Some(ty) = self.int_type(operand) {
            let kind = FaultKind::ArithmeticOverflow;
            self.report(kind, span, Detail::Operation(ty));
        }
    }

    fn index(&mut self, span: Span, base: &Expr, index: &Expr) {
        let Some(len) = self.array_len(base) else {
            return;
        };
        if let Some(Value::Int(index, _)) = self.value(index, None) {
            if index >= 0 && index as u128 >= len as u128 {
                let detail = Detail::Index { index, len };
                self.report(FaultKind::IndexOutOfBounds, span, detail);
            }
        }
    }

    fn compound(&mut self, span: Span, op: CompoundOp, target: &Expr, right: Option<Value>) {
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
        self.operation(span, op, target, None, right);
    }

    /// A call whose `requires` is false for its constant arguments.
    fn requires(&mut self, call: &Expr, args: &[Expr]) {
        let Some(CallTarget::UserFn { item }) = self.checked.facts.calls.get(&call.id) else {
            return;
        };
        let (Some(&callee), Some(sig)) = (
            self.functions.get(item),
            self.checked.facts.fn_sigs.get(item),
        ) else {
            return;
        };
        if callee.is_async
            || callee.contracts.is_empty()
            || sig.receiver.is_some()
            || sig.params.len() != args.len()
        {
            return;
        }
        self.budget.set(REQUIRES_BUDGET);
        // Binding the parameters compares their names.
        if !sig.params.iter().all(|p| self.spend(name_cost(&p.name))) {
            return;
        }
        let env: BTreeMap<&str, Option<Value>> = sig
            .params
            .iter()
            .zip(args)
            .map(|(p, a)| (p.name.as_str(), self.value(a, None)))
            .collect();
        for clause in &callee.contracts {
            if !self.spend(1) {
                return;
            }
            if clause.kind == ContractKind::Requires
                && self.value(&clause.expr, Some(&env)) == Some(Value::Bool(false))
            {
                let detail = Detail::Requires {
                    callee: &callee.name.name,
                    clause: &clause.text,
                };
                self.report(FaultKind::RequiresFalse, call.span, detail);
                return;
            }
        }
    }

    fn report(&mut self, kind: FaultKind, span: Span, detail: Detail<'a>) {
        self.out.push(Found {
            kind,
            span,
            function: self.function,
            detail,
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
        if clause.is_some() && !self.spend(1) {
            return None;
        }
        match &expr.kind {
            ExprKind::Int { value, .. } => {
                let width = Width::of(&self.int_type(expr)?);
                let value = i128::try_from(*value).ok()?;
                width.fits(value).then_some(Value::Int(value, width))
            }
            ExprKind::Bool(value) => Some(Value::Bool(*value)),
            ExprKind::Path(path) => {
                if let Some(env) = clause {
                    if let (PathRoot::Plain, [segment]) = (&path.root, &path.segments[..]) {
                        if !self.spend(name_cost(&segment.name.name)) {
                            return None;
                        }
                        if let Some(value) = env.get(segment.name.name.as_str()) {
                            return *value;
                        }
                    }
                }
                match self.checked.facts.resolutions.get(&path.id)? {
                    // A `const` cannot name another one (G-5.13): no cycle.
                    Resolution::Item { item } => self.memoized(self.constants.get(item)?),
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
                    let width = Width::of(&self.int_type(expr)?);
                    let value = 0i128.checked_sub_unsigned(*value)?;
                    width.fits(value).then_some(Value::Int(value, width))
                }
                (UnOp::Neg, _) => negate(self.value(inner, clause)?),
                (UnOp::Not, _) => match self.value(inner, clause)? {
                    Value::Bool(v) => Some(Value::Bool(!v)),
                    Value::Int(..) => None,
                },
                _ => None,
            },
            // The walk asks for every `&&`/`||` of a chain: compute each once.
            ExprKind::Binary {
                op: BinOp::And | BinOp::Or,
                ..
            } if clause.is_none() => self.memoized(expr),
            ExprKind::Binary { .. } => self.operands(expr, clause),
            _ => None,
        }
    }

    fn operands(
        &self,
        expr: &Expr,
        clause: Option<&BTreeMap<&str, Option<Value>>>,
    ) -> Option<Value> {
        let ExprKind::Binary { op, lhs, rhs } = &expr.kind else {
            return self.value(expr, clause);
        };
        let left = self.value(lhs, clause)?;
        let decided = matches!(
            (op, left),
            (BinOp::And, Value::Bool(false)) | (BinOp::Or, Value::Bool(true))
        );
        let right = if decided {
            None
        } else {
            self.value(rhs, clause)
        };
        combine(*op, left, right)
    }

    /// The value of a `const` initializer or of an `&&`/`||`, computed once.
    fn memoized(&self, expr: &Expr) -> Option<Value> {
        if let Some(value) = self.memo.borrow().get(&expr.id) {
            return *value;
        }
        let value = self.operands(expr, None);
        self.memo.borrow_mut().insert(expr.id, value);
        value
    }
}

/// Units charged for comparing `name`.
fn name_cost(name: &str) -> usize {
    1 + name.len() / 64
}

fn operation_message(kind: FaultKind, ty: &Type) -> String {
    match kind {
        FaultKind::DivisionByZero => "this division by zero always panics".to_string(),
        FaultKind::RemainderByZero => "this remainder by zero always panics".to_string(),
        FaultKind::ShiftOverflow => format!("this shift amount always overflows `{ty}`"),
        _ => format!("this operation always overflows `{ty}`"),
    }
}

fn binary(op: BinOp, width: Width, left: Option<i128>, right: Option<i128>) -> Outcome {
    let u128_like = width.bits == 128 && !width.signed;
    let checked = |result: Option<i128>| match result {
        Some(v) if width.fits(v) => Outcome::Known(Value::Int(v, width)),
        Some(v) if v < 0 || !u128_like => Outcome::Fails(FaultKind::ArithmeticOverflow),
        // Outside `i128`: an overflow for `i128`, unknown for `u128`.
        None if !u128_like => Outcome::Fails(FaultKind::ArithmeticOverflow),
        _ => Outcome::Unknown,
    };
    match (op, left, right) {
        (BinOp::Div, _, Some(0)) => Outcome::Fails(FaultKind::DivisionByZero),
        (BinOp::Rem, _, Some(0)) => Outcome::Fails(FaultKind::RemainderByZero),
        (BinOp::Shl | BinOp::Shr, _, Some(n)) if n >= i128::from(width.bits) => {
            Outcome::Fails(FaultKind::ShiftOverflow)
        }
        (BinOp::Add, Some(a), Some(b)) => checked(a.checked_add(b)),
        (BinOp::Sub, Some(a), Some(b)) => checked(a.checked_sub(b)),
        (BinOp::Mul, Some(a), Some(b)) => checked(a.checked_mul(b)),
        (BinOp::Div | BinOp::Rem, Some(a), Some(b)) => {
            // `MIN / -1` and `MIN % -1` both overflow.
            if width.signed && b == -1 && a.checked_neg().is_none_or(|n| !width.fits(n)) {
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

fn int(value: Option<Value>) -> Option<i128> {
    match value {
        Some(Value::Int(v, _)) => Some(v),
        _ => None,
    }
}

/// The value of a binary operation whose right side is only given when the left
/// one does not decide the result.
fn combine(op: BinOp, left: Value, right: Option<Value>) -> Option<Value> {
    match (op, left, right) {
        (BinOp::And, Value::Bool(false), _) | (BinOp::Or, Value::Bool(true), _) => Some(left),
        (BinOp::And, Value::Bool(a), Some(Value::Bool(b))) => Some(Value::Bool(a && b)),
        (BinOp::Or, Value::Bool(a), Some(Value::Bool(b))) => Some(Value::Bool(a || b)),
        (BinOp::Eq, Value::Bool(a), Some(Value::Bool(b))) => Some(Value::Bool(a == b)),
        (BinOp::Ne, Value::Bool(a), Some(Value::Bool(b))) => Some(Value::Bool(a != b)),
        (_, Value::Int(a, width), Some(Value::Int(b, _))) => {
            match binary(op, width, Some(a), Some(b)) {
                Outcome::Known(v) => Some(v),
                _ => None,
            }
        }
        _ => None,
    }
}

fn negate(value: Value) -> Option<Value> {
    match value {
        Value::Int(v, width) => v
            .checked_neg()
            .filter(|n| width.fits(*n))
            .map(|n| Value::Int(n, width)),
        Value::Bool(_) => None,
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
