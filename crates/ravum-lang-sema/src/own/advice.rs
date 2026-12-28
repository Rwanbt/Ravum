//! Remedies attached to the move diagnostics. A remedy is printed only when
//! applying it is known to type-check; otherwise the note is omitted.

use super::*;
use crate::facts::Effect;
use crate::typeck::clonability;

impl OwnChecker<'_> {
    /// `.clone()` written where `place` was moved (`moved`), or nothing when
    /// its type has no clone or the clone could add an effect.
    pub(super) fn clone_advice(
        &self,
        place: &Place,
        moved: Option<Span>,
        used: Span,
    ) -> Option<(String, Option<Span>)> {
        let moved = moved?;
        // An element is moved by a computed index the place cannot spell.
        if place
            .steps
            .iter()
            .any(|step| matches!(step, Step::Index(_) | Step::Deref))
        {
            return None;
        }
        if !self.clone_is_available(&self.place_type(place)) {
            return None;
        }
        let name = self.display_place(place);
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
                "write `{written}` at the move, instead of `{name}`: `{name}` then stays \
                 usable after it{elsewhere}"
            ),
            Some(moved),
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
