//! User types with a type parameter their values do not hold. `rustc` refuses
//! an unused parameter (E0392) and derives would bound it, unlike Ravum's
//! structural `Copy`, `clone` and resources (TYP-11, OWN-6.14).

use super::*;

#[derive(Debug, Default)]
pub(super) struct Params {
    /// Parameters the values hold: those a trait impl must bound.
    held: std::collections::BTreeMap<NodeId, std::collections::BTreeSet<usize>>,
    /// Parameters some field mentions, as `rustc` sees it.
    mentioned: std::collections::BTreeMap<NodeId, std::collections::BTreeSet<usize>>,
}

/// One constructor of a type: its path, then each field's name and binding.
/// Tuple fields are named by their position.
struct Shape {
    path: String,
    fields: Vec<String>,
}

impl Shape {
    fn pattern(&self, prefix: &str) -> String {
        if self.fields.is_empty() {
            return self.path.clone();
        }
        let binds: Vec<String> = self
            .fields
            .iter()
            .enumerate()
            .map(|(i, field)| format!("{field}: {prefix}{i}"))
            .collect();
        format!("{} {{ {} }}", self.path, binds.join(", "))
    }
}

impl Params {
    pub(super) fn of(facts: &ravum_lang_sema::facts::Facts) -> Self {
        Params {
            held: ravum_lang_sema::held_params(facts, false),
            mentioned: ravum_lang_sema::held_params(facts, true),
        }
    }
}

impl Emitter<'_> {
    fn generic_names(&self, id: NodeId) -> &[String] {
        let facts = self.facts();
        facts
            .structs
            .get(&id)
            .map(|info| info.generics.as_slice())
            .or_else(|| facts.enums.get(&id).map(|info| info.generics.as_slice()))
            .unwrap_or_default()
    }

    /// Whether `id` needs hand-written impls instead of derives.
    pub(super) fn has_unheld_param(&self, id: NodeId) -> bool {
        let held = self.index.params.held.get(&id);
        (0..self.generic_names(id).len()).any(|i| !held.is_some_and(|held| held.contains(&i)))
    }

    /// The parameters of `id` no field mentions, as a Rust tuple.
    pub(super) fn unmentioned_params(&self, id: NodeId) -> Option<String> {
        let mentioned = self.index.params.mentioned.get(&id);
        let names: String = self
            .generic_names(id)
            .iter()
            .enumerate()
            .filter(|(i, _)| !mentioned.is_some_and(|used| used.contains(i)))
            .map(|(_, name)| format!("{},", mangle_ident(name)))
            .collect();
        (!names.is_empty()).then(|| format!("({names})"))
    }

    /// An enum with unmentioned parameters and no payload gets an uninhabited
    /// variant to mention them.
    pub(super) fn needs_phantom_variant(&self, id: NodeId) -> bool {
        self.unmentioned_params(id).is_some()
            && self.facts().enums.get(&id).is_some_and(|info| {
                info.variants
                    .iter()
                    .all(|v| v.tuple_types.is_empty() && v.fields.is_empty())
            })
    }

    /// The arm `rustc` wants for an uninhabited variant behind a reference.
    pub(super) fn phantom_arm(&self) -> Option<&'static str> {
        self.facts()
            .enums
            .keys()
            .any(|id| self.needs_phantom_variant(*id))
            .then_some("_ => unreachable!(),\n")
    }

    /// `Debug`, `Clone`, `PartialEq` and `Copy` for a type with an unheld
    /// parameter, bounded on the held ones only.
    pub(super) fn emit_unheld_impls(&self, buf: &mut Buf, id: NodeId, name: &str) {
        if !self.has_unheld_param(id) || ravum_lang_sema::holds_resource(id, self.facts()) {
            return;
        }
        let (shapes, is_copy) = self.shapes(id);
        let phantom = self
            .needs_phantom_variant(id)
            .then_some("Self::RvPhantom(rv_never, _) => match *rv_never {},");
        let impl_head = |bound: &str, trait_path: &str| {
            let held = self.index.params.held.get(&id);
            let mut params = Vec::new();
            let mut args = Vec::new();
            for (i, param) in self.generic_names(id).iter().enumerate() {
                let param = mangle_ident(param);
                args.push(param.clone());
                if !bound.is_empty() && held.is_some_and(|held| held.contains(&i)) {
                    params.push(format!("{param}: {bound}"));
                } else {
                    params.push(param);
                }
            }
            format!(
                "impl<{}> {trait_path} for {name}<{}>",
                params.join(", "),
                args.join(", ")
            )
        };
        buf.line(&format!(
            "{} {{ fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {{ f.write_str(\"{name}\") }} }}",
            impl_head("std::fmt::Debug", "std::fmt::Debug")
        ));

        let clone_arms: String = shapes
            .iter()
            .map(|shape| {
                let fields: Vec<String> = shape
                    .fields
                    .iter()
                    .enumerate()
                    .map(|(i, f)| format!("{f}: std::clone::Clone::clone(rv_a{i})"))
                    .collect();
                format!(
                    "{} => {} {{ {} }}, ",
                    shape.pattern("rv_a"),
                    shape.path,
                    fields.join(", ")
                )
            })
            .collect();
        buf.line(&format!(
            "{} {{ fn clone(&self) -> Self {{ match self {{ {clone_arms}{} }} }} }}",
            impl_head("std::clone::Clone", "std::clone::Clone"),
            phantom.unwrap_or_default()
        ));

        let eq_arms: String = shapes
            .iter()
            .map(|shape| {
                let equal: Vec<String> = (0..shape.fields.len())
                    .map(|i| format!("rv_a{i} == rv_b{i}"))
                    .collect();
                let equal = if equal.is_empty() {
                    "true".to_string()
                } else {
                    equal.join(" && ")
                };
                format!(
                    "({}, {}) => {equal}, ",
                    shape.pattern("rv_a"),
                    shape.pattern("rv_b")
                )
            })
            .collect();
        let phantom_eq = phantom
            .map(|_| "(Self::RvPhantom(rv_never, _), _) => match *rv_never {}, ")
            .unwrap_or_default();
        buf.line(&format!(
            "{} {{ fn eq(&self, other: &Self) -> bool {{ match (self, other) {{ {eq_arms}{phantom_eq}_ => false }} }} }}",
            impl_head("std::cmp::PartialEq", "std::cmp::PartialEq")
        ));

        if is_copy {
            // A `Copy` type holds no parameter: the `Clone` impl above applies.
            buf.line(&format!("{} {{}}", impl_head("", "std::marker::Copy")));
        }
    }

    fn shapes(&self, id: NodeId) -> (Vec<Shape>, bool) {
        let facts = self.facts();
        if let Some(info) = facts.structs.get(&id) {
            let mut fields: Vec<String> =
                info.fields.iter().map(|f| mangle_ident(&f.name)).collect();
            if fields.is_empty() {
                fields.push("rv_phantom".to_string());
            }
            let shape = Shape {
                path: "Self".to_string(),
                fields,
            };
            return (vec![shape], info.is_copy);
        }
        let Some(info) = facts.enums.get(&id) else {
            return (Vec::new(), false);
        };
        let shapes = info
            .variants
            .iter()
            .map(|v| Shape {
                path: format!("Self::{}", mangle_ident(&v.name)),
                fields: (0..v.tuple_types.len())
                    .map(|i| i.to_string())
                    .chain(v.fields.iter().map(|f| mangle_ident(&f.name)))
                    .collect(),
            })
            .collect();
        (shapes, info.is_copy)
    }
}
