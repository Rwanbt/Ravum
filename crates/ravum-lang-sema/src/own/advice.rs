//! The `.clone()` remedy of the move diagnostics.
//!
//! A clone makes two independent values, so writing either one afterwards
//! loses the update in the other. The remedy is printed only when the body
//! proves that neither can be written: every use of the moved binding, and of
//! the place each of its moves goes to, only reads. Any other destination (an
//! argument, a container, an assignment, a pattern, a `mut` binding, a
//! returned value) gives no remedy.

use super::*;
use crate::facts::Effect;
use crate::typeck::clonability;

/// What the body of the current function does with its bindings.
#[derive(Debug, Default)]
pub(super) struct Uses {
    /// Written, or borrowed exclusively.
    written: BTreeSet<BindingId>,
    /// The nodes that move out of each binding.
    moves: BTreeMap<BindingId, BTreeSet<NodeId>>,
    /// Moves whose destination only reads: `drop` (`None`), or a binding
    /// declared without `mut`.
    harmless: BTreeMap<NodeId, Option<BindingId>>,
}

/// A remedy to decide once the whole function has been read.
pub(super) struct CloneRequest {
    binding: BindingId,
    name: String,
    ty: Type,
    moved: Span,
    used: Span,
}

impl Uses {
    pub(super) fn written(&mut self, binding: BindingId) {
        self.written.insert(binding);
    }

    pub(super) fn moved(&mut self, binding: BindingId, node: NodeId) {
        self.moves.entry(binding).or_default().insert(node);
    }

    /// The value of `expr`, moved or not, ends up in `target` (or is dropped).
    pub(super) fn flows_to(&mut self, expr: &Expr, target: Option<BindingId>) {
        match &expr.kind {
            ExprKind::Path(_)
            | ExprKind::SelfValue
            | ExprKind::Field { .. }
            | ExprKind::TupleIndex { .. } => {
                self.harmless.insert(expr.id, target);
            }
            ExprKind::StructLit { fields, .. } => {
                for field in fields {
                    self.flows_to(&field.value, target);
                }
            }
            ExprKind::Tuple(items) => {
                for item in items {
                    self.flows_to(item, target);
                }
            }
            _ => {}
        }
    }

    /// Neither `binding` nor anything its value moves into can be written.
    fn only_read(&self, binding: BindingId, seen: &mut BTreeSet<BindingId>) -> bool {
        if !seen.insert(binding) {
            return true;
        }
        !self.written.contains(&binding)
            && self.moves.get(&binding).is_none_or(|nodes| {
                nodes.iter().all(|node| match self.harmless.get(node) {
                    Some(Some(target)) => self.only_read(*target, seen),
                    Some(None) => true,
                    None => false,
                })
            })
    }
}

impl OwnChecker<'_> {
    /// The remedy to consider for `place`, moved at `moved` and used at `used`.
    pub(super) fn clone_request(
        &self,
        place: &Place,
        moved: Option<Span>,
        used: Span,
    ) -> Option<CloneRequest> {
        // An element is moved by a computed index the place cannot spell.
        let unnamed = place
            .steps
            .iter()
            .any(|step| matches!(step, Step::Index(_) | Step::Deref));
        if unnamed || !self.emit {
            return None;
        }
        Some(CloneRequest {
            binding: self.slot_info(place.slot)?.binding,
            name: self.display_place(place),
            ty: self.place_type(place),
            moved: moved?,
            used,
        })
    }

    /// Push the diagnostics of the function, with the remedies that hold.
    pub(super) fn flush_diagnostics(&mut self) {
        for (mut diag, request) in std::mem::take(&mut self.pending) {
            // A diagnostic over the file budget is not worth a remedy.
            if let Some(request) = request.filter(|_| self.diags.accepts_error(diag.span.file)) {
                if let Some((note, span)) = self.clone_advice(&request) {
                    diag = diag.with_note(note, span);
                }
            }
            self.diags.push(diag);
        }
    }

    fn clone_advice(&self, request: &CloneRequest) -> Option<(String, Option<Span>)> {
        let CloneRequest {
            binding,
            name,
            ty,
            moved,
            used,
        } = request;
        if !self.uses.only_read(*binding, &mut BTreeSet::new()) || !self.clone_is_available(ty) {
            return None;
        }
        let written = if self.shorthand_fields.contains(&(moved.start, moved.end)) {
            format!("{name}: {name}.clone()")
        } else {
            format!("{name}.clone()")
        };
        let elsewhere = if moved == used {
            ""
        } else {
            " (a `.clone()` at this later use does not help)"
        };
        Some((
            format!(
                "write `{written}` at the move, instead of `{name}`: the two are then \
                 independent copies{elsewhere}"
            ),
            Some(*moved),
        ))
    }

    fn clone_is_available(&self, ty: &Type) -> bool {
        match ty {
            Type::String | Type::Vec(_) | Type::Option(_) | Type::Result(..) | Type::Tuple(_) => {}
            // A user method named `clone` wins over the structural one and may
            // have any signature.
            Type::Nominal { def, .. } if !self.user_clones.contains(def) => {}
            _ => return false,
        }
        match clonability(self.facts, ty) {
            // Only the body's own effects are read: they are what an
            // incremental check is certain to have recomputed.
            Ok(true) => self
                .facts
                .direct_effects
                .get(&self.current_fn)
                .is_some_and(|effects| effects.contains(Effect::Alloc)),
            Ok(false) => true,
            Err(_) => false,
        }
    }
}
