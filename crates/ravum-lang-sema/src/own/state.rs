use super::*;
use crate::typeck::substitute;
use std::collections::{BTreeMap, BTreeSet};

// ----------------------------------------------------------------------
// Pure helpers
// ----------------------------------------------------------------------

pub(super) fn join(a: &State, b: &State) -> State {
    let mut slots = BTreeMap::new();
    for (slot, sa) in &a.slots {
        match b.slots.get(slot) {
            Some(sb) => {
                slots.insert(*slot, join_slot(sa, sb));
            }
            None => {
                slots.insert(*slot, sa.clone());
            }
        }
    }
    for (slot, sb) in &b.slots {
        if !a.slots.contains_key(slot) {
            slots.insert(*slot, sb.clone());
        }
    }
    State { slots }
}

pub(super) fn join_all(states: &[State]) -> Option<State> {
    let mut iter = states.iter();
    let first = iter.next()?;
    let mut acc = first.clone();
    for st in iter {
        acc = join(&acc, st);
    }
    Some(acc)
}

pub(super) fn join_slot(a: &SlotState, b: &SlotState) -> SlotState {
    let mut partial = a.partial.clone();
    for (path, rec_b) in &b.partial {
        partial
            .entry(path.clone())
            .and_modify(|rec| {
                rec.used_since = rec.used_since || rec_b.used_since;
            })
            .or_insert_with(|| rec_b.clone());
    }
    SlotState {
        init: a.init && b.init,
        moved: a.moved && b.moved,
        maybe_moved: a.maybe_moved || b.maybe_moved || (a.moved != b.moved),
        move_span: a.move_span.or(b.move_span),
        used_since: a.used_since || b.used_since,
        partial,
        maybe_assigned: a.maybe_assigned || b.maybe_assigned,
    }
}

pub(super) fn drop_slot(state: &mut State, slot: SlotId) {
    state.slots.remove(&slot);
}

/// `inner` starts with `outer` (or equals it).
pub(super) fn steps_start_with(inner: &[Step], outer: &[Step]) -> bool {
    inner.len() >= outer.len() && inner.iter().zip(outer.iter()).all(|(a, b)| a == b)
}

/// Two projection steps denote the same position. An index computed from a
/// non-literal expression is compatible with every index (conservative,
/// Q-OWN-5); mismatched projection kinds are compatible too.
pub(super) fn step_compatible(a: &Step, b: &Step) -> bool {
    match (a, b) {
        (Step::Deref, Step::Deref) => true,
        (Step::Field(x), Step::Field(y)) => x == y,
        (Step::Tuple(x), Step::Tuple(y)) => x == y,
        (Step::Index(x), Step::Index(y)) => match (x, y) {
            (IndexKey::Lit(lx), IndexKey::Lit(ly)) => lx == ly,
            _ => true,
        },
        (Step::Deref, _) | (_, Step::Deref) => false,
        // Unknown/mismatched kinds: stay conservative.
        _ => true,
    }
}

pub(super) fn prefix_compatible(short: &[Step], long: &[Step]) -> bool {
    short.len() <= long.len()
        && short
            .iter()
            .zip(long.iter())
            .all(|(a, b)| step_compatible(a, b))
}

/// True when the first incompatible projection of two paths proves that the
/// places cannot overlap.
pub(super) fn diverges_disjoint(a: &[Step], b: &[Step]) -> bool {
    for (x, y) in a.iter().zip(b.iter()) {
        if !step_compatible(x, y) {
            // `step_compatible` rejects only two different fields, tuple
            // positions or literal indices, and a `Deref` against another
            // kind: each of those proves the places apart.
            return true;
        }
        // Two paths that agree on a non-literal index may denote the same
        // element, and reaching anything through such an index uses the whole
        // array at that level: a later divergence proves nothing (OWN-5.4).
        if matches!(x, Step::Index(IndexKey::Opaque)) || matches!(y, Step::Index(IndexKey::Opaque))
        {
            return false;
        }
    }
    false
}

pub(super) fn classify_partial(place: &[Step], moved: &[Step]) -> PartialRel {
    if place.len() == moved.len()
        && place
            .iter()
            .zip(moved.iter())
            .all(|(a, b)| step_compatible(a, b))
    {
        PartialRel::Exact
    } else if place.len() > moved.len() && prefix_compatible(moved, place) {
        PartialRel::Extension
    } else if place.len() < moved.len() && prefix_compatible(place, moved) {
        PartialRel::Ancestor
    } else if diverges_disjoint(place, moved) {
        PartialRel::Disjoint
    } else {
        // Overlapping but not comparable (e.g. opaque index): refuse.
        PartialRel::Extension
    }
}

pub(super) fn places_overlap(a: &Place, b: &Place) -> bool {
    if a.slot != b.slot {
        return false;
    }
    let n = a.steps.len().min(b.steps.len());
    for i in 0..n {
        match (&a.steps[i], &b.steps[i]) {
            (Step::Deref, Step::Deref) => {}
            (Step::Field(x), Step::Field(y)) => {
                if x != y {
                    return false;
                }
            }
            (Step::Tuple(x), Step::Tuple(y)) => {
                if x != y {
                    return false;
                }
            }
            (Step::Index(x), Step::Index(y)) => {
                if x != y {
                    match (x, y) {
                        (IndexKey::Lit(lx), IndexKey::Lit(ly)) if lx != ly => return false,
                        _ => return true,
                    }
                }
            }
            (Step::Deref, _) | (_, Step::Deref) => return false,
            // Struct field vs tuple index (or other mismatched kinds): the
            // types cannot tell us, stay conservative.
            _ => return true,
        }
    }
    true
}

pub(super) fn last_path_segment(path: &str) -> &str {
    let last = path.rsplit("::").next().unwrap_or(path);
    last.rsplit('.').next().unwrap_or(last)
}

/// Builtin methods whose receiver is `self` **by value**. `stdlib.md` STD-11.4
/// closes the `Option`/`Result` method list, and STD-11.3 states that every one
/// of these consumes the receiver. `expect` does not exist in Core 1.0
/// (STD-11.4), so it is deliberately absent.
pub(super) fn builtin_method_consumes_receiver(path: &str) -> bool {
    matches!(
        path,
        "Option::unwrap"
            | "Option::unwrap_or"
            | "Option::ok_or"
            | "Result::unwrap"
            | "Result::unwrap_or"
            | "Result::ok"
            | "Result::err"
    )
}

/// Prelude constructors that store their argument inside an aggregate.
/// `Option::None` is a constant (no argument). Any reference stored there must
/// be a `&'static str` (`ownership.md` OWN-6.1/6.2).
pub(super) fn builtin_ctor_stores_argument(path: &str) -> bool {
    matches!(path, "Option::Some" | "Result::Ok" | "Result::Err")
}

pub(super) fn builtin_method_is_mutating(path: &str) -> bool {
    matches!(
        last_path_segment(path),
        "push"
            | "push_str"
            | "pop"
            | "insert"
            | "remove"
            | "clear"
            | "retain"
            | "sort"
            | "sort_by"
            | "sort_by_key"
            | "reverse"
            | "truncate"
            | "extend"
            | "extend_from_slice"
            | "append"
            | "resize"
            | "reserve"
            | "reserve_exact"
            | "shrink_to_fit"
            | "swap"
            | "fill"
            | "drain"
            | "split_off"
            | "dedup"
            | "rotate_left"
            | "rotate_right"
            | "copy_from_slice"
    )
}

/// Builtin methods that store their argument *value* in the receiver, and can
/// therefore make a reference escape. Methods like `String::push_str`,
/// `Vec::extend` or `slice::fill` copy the pointee and must NOT be listed here:
/// `s.push_str(t.as_str())` is valid (`spec/language/ownership.md` OWN-6.3).
pub(super) fn builtin_method_stores_refs(path: &str) -> bool {
    matches!(last_path_segment(path), "push" | "insert")
}

pub(super) fn field_type(ty: &Type, name: &str, facts: &Facts) -> Type {
    // The builtin `Error` (STD-7.5, `struct Error { message: String }`) is
    // not in `facts.structs`; without this its field read as `Type::Error`,
    // i.e. Copy, so `e.message` could be moved twice (same rule as the type
    // checker, `typeck/places.rs`).
    if crate::builtins::is_error_type(ty) && name == "message" {
        return Type::String;
    }
    match ty {
        Type::Nominal { def, args, .. } => {
            if let Some(info) = facts.structs.get(def) {
                // A field declared `T` has the type of the argument, so a
                // `C<bool>` field is Copy like the emitted Rust says.
                let subst = args.iter().cloned().enumerate().collect();
                info.fields
                    .iter()
                    .find(|f| f.name == name)
                    .map(|f| substitute(&f.ty, &subst))
                    .unwrap_or(Type::Error)
            } else {
                Type::Error
            }
        }
        _ => Type::Error,
    }
}

/// Whether a value of `ty` holds one of `defs`, directly, in a type argument,
/// or in a field or variant of a user type (`seen` guards recursive types).
/// A `Handle<T>` holds no `T`.
pub(crate) fn mentions_def(
    ty: &Type,
    facts: &Facts,
    defs: &[NodeId],
    seen: &mut Vec<NodeId>,
) -> bool {
    let mut any = |t: &Type| mentions_def(t, facts, defs, seen);
    match ty {
        Type::Nominal { def, args, .. } => {
            if defs.contains(def) {
                return true;
            }
            if *def == crate::builtins::PRELUDE_HANDLE_DEF {
                return false;
            }
            // An argument of a user type counts only where the type holds it.
            let held = if args.is_empty() {
                None
            } else {
                held_params(facts, false).remove(def)
            };
            args.iter()
                .enumerate()
                .any(|(i, t)| held.as_ref().is_none_or(|held| held.contains(&i)) && any(t))
                || def_mentions(*def, facts, defs, seen)
        }
        Type::Ref { inner, .. }
        | Type::Vec(inner)
        | Type::Option(inner)
        | Type::Slice(inner)
        | Type::Array { elem: inner, .. } => any(inner),
        Type::Result(ok, err) => any(ok) || any(err),
        Type::Tuple(items) => items.iter().any(any),
        _ => false,
    }
}

fn def_mentions(def: NodeId, facts: &Facts, defs: &[NodeId], seen: &mut Vec<NodeId>) -> bool {
    if seen.contains(&def) {
        return false;
    }
    seen.push(def);
    let mut any = |ty: &Type| mentions_def(ty, facts, defs, seen);
    if let Some(info) = facts.structs.get(&def) {
        return info.fields.iter().any(|f| any(&f.ty));
    }
    facts.enums.get(&def).is_some_and(|info| {
        info.variants.iter().any(|v| {
            v.tuple_types
                .iter()
                .chain(v.fields.iter().map(|f| &f.ty))
                .any(&mut any)
        })
    })
}

/// For each user type, the type parameters its values hold (a least fixpoint:
/// recursion alone holds nothing). With `handles`, `Handle<T>` counts as a use
/// of `T`, as it does for `rustc`.
pub fn held_params(facts: &Facts, handles: bool) -> BTreeMap<NodeId, BTreeSet<usize>> {
    fn visit(
        ty: &Type,
        handles: bool,
        held: &BTreeMap<NodeId, BTreeSet<usize>>,
        out: &mut BTreeSet<usize>,
    ) {
        let mut walk = |t: &Type| visit(t, handles, held, out);
        match ty {
            Type::Param { index, .. } => {
                out.insert(*index);
            }
            Type::Nominal { def, args, .. } => {
                if *def == crate::builtins::PRELUDE_HANDLE_DEF && !handles {
                    return;
                }
                let used = held.get(def);
                for (i, arg) in args.iter().enumerate() {
                    if used.is_none_or(|used| used.contains(&i)) {
                        walk(arg);
                    }
                }
            }
            Type::Ref { inner, .. }
            | Type::Vec(inner)
            | Type::Option(inner)
            | Type::Slice(inner)
            | Type::Array { elem: inner, .. } => walk(inner),
            Type::Result(ok, err) => {
                walk(ok);
                walk(err);
            }
            Type::Tuple(items) => items.iter().for_each(walk),
            _ => {}
        }
    }
    let mut fields: BTreeMap<NodeId, Vec<&Type>> = BTreeMap::new();
    for (def, info) in &facts.structs {
        fields.insert(*def, info.fields.iter().map(|f| &f.ty).collect());
    }
    for (def, info) in &facts.enums {
        let payloads = info
            .variants
            .iter()
            .flat_map(|v| v.tuple_types.iter().chain(v.fields.iter().map(|f| &f.ty)));
        fields.insert(*def, payloads.collect());
    }
    let mut held: BTreeMap<NodeId, BTreeSet<usize>> =
        fields.keys().map(|def| (*def, BTreeSet::new())).collect();
    loop {
        let mut changed = false;
        for (def, types) in &fields {
            let mut out = BTreeSet::new();
            for ty in types {
                visit(ty, handles, &held, &mut out);
            }
            if held.get(def) != Some(&out) {
                held.insert(*def, out);
                changed = true;
            }
        }
        if !changed {
            return held;
        }
    }
}

/// Whether the user type `def` holds a runtime resource: its generated Rust
/// type then derives neither `Debug`, `Clone` nor `PartialEq`.
pub fn holds_resource(def: NodeId, facts: &Facts) -> bool {
    def_mentions(def, facts, crate::builtins::RESOURCE_DEFS, &mut Vec::new())
}

/// Copy classification (OWN-2.1/2.2). Nominal types use the `is_copy` flag
/// computed by the checker; missing facts are treated as mobile (conservative).
pub fn is_copy_type(ty: &Type, facts: &Facts) -> bool {
    match ty {
        Type::I8 | Type::I16 | Type::I32 | Type::I64 | Type::I128 => true,
        Type::U8 | Type::U16 | Type::U32 | Type::U64 | Type::U128 => true,
        Type::Isize | Type::Usize | Type::F32 | Type::F64 => true,
        Type::Bool | Type::Char | Type::Unit | Type::Str => true,
        Type::Never => true,
        Type::Ref { .. } => true,
        Type::Array { elem, .. } => is_copy_type(elem, facts),
        Type::Tuple(items) => items.iter().all(|t| is_copy_type(t, facts)),
        // OWN-2.1 lists the `Copy` types and OWN-2.2 makes everything else
        // mobile; a slice is not in that list. The backend already classified
        // it as mobile, and the step-C1 guard surfaced the disagreement.
        Type::Slice(_) => false,
        Type::String | Type::Vec(_) => false,
        Type::Option(inner) => is_copy_type(inner, facts),
        Type::Result(ok, err) => is_copy_type(ok, facts) && is_copy_type(err, facts),
        Type::Nominal { def, .. } => {
            // HDL-1: `Handle<T>` is a `Copy` value.
            if *def == crate::builtins::PRELUDE_CHANDLE_DEF
                || *def == crate::builtins::PRELUDE_HANDLE_DEF
                || *def == crate::builtins::PRELUDE_UI_NODE_ID_DEF
            {
                true
            } else if let Some(info) = facts.structs.get(def) {
                info.is_copy
            } else if let Some(info) = facts.enums.get(def) {
                info.is_copy
            } else {
                false
            }
        }
        // A generic parameter could be `Copy` or not: assume the worst.
        Type::Param { .. } => false,
        // `Type::Error` must not cascade ownership errors.
        Type::Error => true,
    }
}

impl Type {
    /// Copy or `Error` (never penalise a program whose typing already failed).
    pub(super) fn is_error_or_copy(&self, facts: &Facts) -> bool {
        is_copy_type(self, facts)
    }
}
