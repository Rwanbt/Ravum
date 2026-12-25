use super::*;
use crate::resolve::{params_of, reaches, Slot};

/// A call of a generic function or method: who calls whom, with which type
/// argument for each parameter of the callee (`None` when unconstrained).
pub(super) struct Instance {
    pub(super) caller: NodeId,
    pub(super) callee: NodeId,
    pub(super) args: Vec<Option<Type>>,
    pub(super) span: Span,
}

impl TypeChecker<'_, '_, '_> {
    pub(super) fn record_instance(&mut self, callee: NodeId, args: Vec<Option<Type>>, span: Span) {
        if let Some(caller) = self.current_fn {
            self.instances.push(Instance {
                caller,
                callee,
                args,
                span,
            });
        }
    }

    /// TYP-11.8: refuses functions whose instantiations never end
    /// (`fn f<T>(x: T) { f(Some(x)) }`), which monomorphization cannot build.
    ///
    /// A call giving parameter `j` of the callee a type that names parameter
    /// `i` of the caller links `i` to `j`, expanding when the type is more
    /// than `i` alone. The instances are infinite exactly when an expanding
    /// link lies on a cycle of this finite graph. Runs once inference is over.
    pub(super) fn check_expanding_instances(&mut self) {
        let instances = std::mem::take(&mut self.instances);
        let mut edges: BTreeMap<Slot, BTreeSet<(Slot, bool)>> = BTreeMap::new();
        let mut expanding = Vec::new();
        for call in &instances {
            for (j, arg) in call.args.iter().enumerate() {
                let Some(arg) = arg else { continue };
                let arg = self.resolve_vars(arg);
                let mut params = BTreeSet::new();
                params_of(&arg, &mut params);
                let grows = !matches!(arg, Type::Param { .. });
                for i in params.into_iter().filter(|i| *i < VAR_BASE) {
                    self.facts.generic_link_fns.insert(call.caller);
                    let (from, to) = ((call.caller, i), (call.callee, j));
                    edges.entry(from).or_default().insert((to, grows));
                    if grows {
                        expanding.push((from, to, call));
                    }
                }
            }
        }
        let mut reported = BTreeSet::new();
        for (from, to, call) in expanding {
            if reaches(&edges, to, from) && reported.insert(call.caller) {
                let name = self
                    .facts
                    .fn_sigs
                    .get(&call.callee)
                    .map_or_else(String::new, |sig| sig.name.clone());
                self.error(
                    "E-TYP-RECURSIVE",
                    call.span,
                    format!(
                        "generic recursion expands without bound: this call instantiates \
                         `{name}` with ever larger types"
                    ),
                );
            }
        }
    }
}
