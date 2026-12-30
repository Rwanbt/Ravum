//! `W-CONC-DROPPED-HANDLE` (DIAG-1.12): a `JoinHandle` dropped as soon as it is
//! made waits for its thread, so the code that looks concurrent runs in series.
//!
//! Only two forms are reported, both certain: `expr;` discarding a handle, and
//! a handle bound by the last statement of a loop body. `let _ = ...;` and a
//! `_name` binding say the wait is intended.

use crate::builtins::PRELUDE_JOIN_HANDLE_DEF;
use crate::certain_faults::children;
use crate::facts::CheckedProgram;
use crate::types::Type;
use ravum_lang_syntax::ast::{Block, Expr, ExprKind, Item, ItemKind, PatKind, StmtKind};
use ravum_lang_syntax::diag::{DiagnosticBag, DROPPED_HANDLE_CODE};

const ADVICE: &str = "to run the threads together, keep each handle \
    (`workers.push(thread::spawn(f, x));` into a `Vec`) then `for h in workers { thread::join(h); }`; \
    if waiting here is intended, write `let _ = ...;`";

/// One walk of every function body, after all facts are known.
pub(crate) fn warn(checked: &CheckedProgram, diags: &mut DiagnosticBag) {
    items(checked, &checked.program.root.items, diags);
}

fn items(checked: &CheckedProgram, list: &[Item], diags: &mut DiagnosticBag) {
    for item in list {
        match &item.kind {
            ItemKind::Fn(f) => block(checked, &f.body, false, diags),
            ItemKind::Impl(imp) => items(checked, &imp.items, diags),
            ItemKind::Mod(m) => items(checked, &m.items, diags),
            _ => {}
        }
    }
}

fn is_handle(checked: &CheckedProgram, expr: &Expr) -> bool {
    matches!(
        checked.facts.expr_types.get(&expr.id),
        Some(Type::Nominal { def, .. }) if *def == PRELUDE_JOIN_HANDLE_DEF
    )
}

fn block(checked: &CheckedProgram, b: &Block, loop_body: bool, diags: &mut DiagnosticBag) {
    for (index, stmt) in b.stmts.iter().enumerate() {
        match &stmt.kind {
            StmtKind::Let(l) => {
                let Some(init) = &l.init else { continue };
                let last = loop_body && b.tail.is_none() && index + 1 == b.stmts.len();
                if let PatKind::Binding { name, .. } = &l.pat.kind {
                    if last && !name.name.starts_with('_') && is_handle(checked, init) {
                        diags.warning(
                            DROPPED_HANDLE_CODE,
                            l.pat.span,
                            format!(
                                "thread handle `{}` is dropped at the end of this iteration, \
                                 which waits for the thread: the loop runs in series; {ADVICE}",
                                name.name
                            ),
                        );
                    }
                }
                expr(checked, init, diags);
            }
            StmtKind::Expr { expr: e, .. } => {
                if is_handle(checked, e) {
                    diags.warning(
                        DROPPED_HANDLE_CODE,
                        e.span,
                        format!(
                            "this thread handle is discarded, which waits for the thread to end \
                             before the next statement: the code runs in series; {ADVICE}"
                        ),
                    );
                }
                expr(checked, e, diags);
            }
        }
    }
    if let Some(tail) = &b.tail {
        expr(checked, tail, diags);
    }
}

fn expr(checked: &CheckedProgram, e: &Expr, diags: &mut DiagnosticBag) {
    match &e.kind {
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            expr(checked, cond, diags);
            block(checked, then_block, false, diags);
            if let Some(other) = else_branch {
                expr(checked, other, diags);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            expr(checked, scrutinee, diags);
            for arm in arms {
                expr(checked, &arm.body, diags);
            }
        }
        ExprKind::While { cond, body } => {
            expr(checked, cond, diags);
            block(checked, body, true, diags);
        }
        ExprKind::Loop { body } => block(checked, body, true, diags),
        ExprKind::For { iter, body, .. } => {
            expr(checked, iter, diags);
            block(checked, body, true, diags);
        }
        ExprKind::Block(b) | ExprKind::Unsafe(b) => block(checked, b, false, diags),
        ExprKind::Assign { target, value } | ExprKind::AssignOp { target, value, .. } => {
            expr(checked, target, diags);
            expr(checked, value, diags);
        }
        ExprKind::Try(inner) | ExprKind::Return(Some(inner)) => expr(checked, inner, diags),
        _ => {
            for child in children(e) {
                expr(checked, child, diags);
            }
        }
    }
}
