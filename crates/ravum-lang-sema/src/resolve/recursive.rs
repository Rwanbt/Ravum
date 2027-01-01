use super::*;

/// A type parameter of a user type.
pub(crate) type Slot = (NodeId, usize);

/// Prelude types whose generated Rust holds no value of their argument.
pub(crate) const INDIRECT: [NodeId; 5] = [
    builtins::PRELUDE_HANDLE_DEF,
    builtins::PRELUDE_CHANNEL_DEF,
    builtins::PRELUDE_SENDER_DEF,
    builtins::PRELUDE_RECEIVER_DEF,
    builtins::PRELUDE_FUTURE_DEF,
];

/// TYP-10.8 (DEC-1223-5): refuses types whose fields keep naming larger
/// instances of themselves (`struct N<T> { kids: Vec<N<Vec<T>>> }`).
///
/// A field that names `E<.., A_j, ..>` sends every parameter `i` of its owner
/// found in `A_j` to parameter `j` of `E`, expanding when `A_j` is more than
/// that parameter. The set of instances is infinite exactly when an expanding
/// edge lies on a cycle of this finite graph. An argument the named type does
/// not hold is not looked into.
pub(crate) fn report_expanding_types(
    world: &World,
    facts: &Facts,
    already_reported: &BTreeSet<NodeId>,
    diags: &mut DiagnosticBag,
) {
    let mut fields: Vec<(NodeId, &Type)> = Vec::new();
    for (def, info) in &facts.structs {
        fields.extend(info.fields.iter().map(|f| (*def, &f.ty)));
    }
    for (def, info) in &facts.enums {
        for variant in &info.variants {
            let payloads = variant.fields.iter().map(|f| &f.ty);
            fields.extend(
                variant
                    .tuple_types
                    .iter()
                    .chain(payloads)
                    .map(|ty| (*def, ty)),
            );
        }
    }
    let held = held_slots(facts, &fields);
    let mut edges: BTreeMap<Slot, BTreeSet<(Slot, bool)>> = BTreeMap::new();
    for (def, ty) in &fields {
        add_edges(*def, ty, facts, &held, &mut edges);
    }
    let mut reported = already_reported.clone();
    for (from, targets) in &edges {
        let expands = targets
            .iter()
            .any(|(to, expanding)| *expanding && reaches(&edges, *to, *from));
        if expands && reported.insert(from.0) {
            report(from.0, world, diags);
        }
    }
}

/// The parameters of user types that their values hold (a least fixpoint).
fn held_slots(facts: &Facts, fields: &[(NodeId, &Type)]) -> BTreeSet<Slot> {
    fn visit(owner: NodeId, ty: &Type, facts: &Facts, held: &mut BTreeSet<Slot>) {
        if let Type::Param { index, .. } = ty {
            held.insert((owner, *index));
        }
        for child in held_children(ty, facts, held) {
            visit(owner, child, facts, held);
        }
    }
    let mut held = BTreeSet::new();
    loop {
        let before = held.len();
        for (def, ty) in fields {
            visit(*def, ty, facts, &mut held);
        }
        if held.len() == before {
            return held;
        }
    }
}

/// The component types a value of `ty` holds.
fn held_children<'a>(ty: &'a Type, facts: &Facts, held: &BTreeSet<Slot>) -> Vec<&'a Type> {
    let Type::Nominal { def, args, .. } = ty else {
        return children(ty);
    };
    let user = facts.structs.contains_key(def) || facts.enums.contains_key(def);
    args.iter()
        .enumerate()
        .filter(|(i, _)| !INDIRECT.contains(def) && (!user || held.contains(&(*def, *i))))
        .map(|(_, arg)| arg)
        .collect()
}

fn add_edges(
    owner: NodeId,
    ty: &Type,
    facts: &Facts,
    held: &BTreeSet<Slot>,
    edges: &mut BTreeMap<Slot, BTreeSet<(Slot, bool)>>,
) {
    if let Type::Nominal { def, args, .. } = ty {
        for (j, arg) in args.iter().enumerate() {
            let mut params = BTreeSet::new();
            params_of(arg, &mut params);
            let expanding = !matches!(arg, Type::Param { .. });
            for i in params {
                edges
                    .entry((owner, i))
                    .or_default()
                    .insert(((*def, j), expanding));
            }
        }
    }
    for child in held_children(ty, facts, held) {
        add_edges(owner, child, facts, held, edges);
    }
}

pub(crate) fn params_of(ty: &Type, out: &mut BTreeSet<usize>) {
    if let Type::Param { index, .. } = ty {
        out.insert(*index);
    }
    for child in children(ty) {
        params_of(child, out);
    }
}

fn children(ty: &Type) -> Vec<&Type> {
    match ty {
        Type::Nominal { args, .. } => args.iter().collect(),
        Type::Ref { inner, .. }
        | Type::Vec(inner)
        | Type::Option(inner)
        | Type::Slice(inner)
        | Type::Array { elem: inner, .. } => vec![inner],
        Type::Result(ok, err) => vec![ok, err],
        Type::Tuple(items) => items.iter().collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn reaches(
    edges: &BTreeMap<Slot, BTreeSet<(Slot, bool)>>,
    from: Slot,
    to: Slot,
) -> bool {
    let mut seen = BTreeSet::new();
    let mut pending = vec![from];
    while let Some(slot) = pending.pop() {
        if slot == to {
            return true;
        }
        if seen.insert(slot) {
            pending.extend(
                edges
                    .get(&slot)
                    .into_iter()
                    .flatten()
                    .map(|(next, _)| *next),
            );
        }
    }
    false
}

fn report(def: NodeId, world: &World, diags: &mut DiagnosticBag) {
    let found = world
        .structs
        .get(&def)
        .map(|s| (s.span, s.name.name.as_str()))
        .or_else(|| {
            world
                .enums
                .get(&def)
                .map(|e| (e.span, e.name.name.as_str()))
        });
    if let Some((span, name)) = found {
        diags.error(
            "E-TYP-RECURSIVE",
            span,
            format!(
                "type `{name}` expands without bound: its fields name ever larger instances of it"
            ),
        );
    }
}
