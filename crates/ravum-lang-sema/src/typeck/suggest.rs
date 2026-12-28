//! Which names are usable at the place an unknown one was written.

use super::*;
use crate::resolve::{Missing, Ns, Sym};
use crate::suggest::{closest, note};

/// What the path had to denote.
#[derive(Debug, Clone, Copy)]
pub(super) enum Wanted {
    Value,
    Callee,
    Type,
}

impl<'p, 'w, 'f> TypeChecker<'p, 'w, 'f> {
    pub(super) fn emit_path_error(&mut self, span: Span, error: &PathError, wanted: Wanted) {
        let similar = error
            .missing
            .as_ref()
            .and_then(|(name, place)| self.similar_path(name, place, wanted));
        self.error_similar(error.code, span, error.message.clone(), similar);
    }

    /// An error, with the note naming `similar` when there is one.
    pub(super) fn error_similar(
        &mut self,
        code: &'static str,
        span: Span,
        message: String,
        similar: Option<String>,
    ) {
        match similar {
            Some(name) => self.error_note(code, span, message, note(&name), None),
            None => self.error(code, span, message),
        }
    }

    fn similar_path(&self, name: &str, place: &Missing, wanted: Wanted) -> Option<String> {
        if !self.world.take_search() {
            return None;
        }
        let mut names: Vec<&str> = Vec::new();
        match place {
            Missing::Bare | Missing::First => {
                let first = matches!(place, Missing::First);
                if !first {
                    self.module_names(self.module, wanted, &mut names);
                } else {
                    self.module_names(self.module, Wanted::Type, &mut names);
                    let modules = self
                        .world
                        .visible_names(self.module, Ns::Module, self.module);
                    names.extend(modules.map(|(name, _)| name));
                }
                match wanted {
                    _ if first => names.extend(["String", "Vec", "Option", "Result", "Map"]),
                    Wanted::Value => {
                        names.extend(
                            self.scopes
                                .iter()
                                .flat_map(|s| s.keys())
                                .map(String::as_str),
                        );
                        names.push("None");
                    }
                    Wanted::Callee => {
                        names.extend(["Some", "Ok", "Err", "panic", "assert", "assert_eq", "drop"]);
                    }
                    Wanted::Type => names.extend(["String", "Vec", "Option", "Result", "Map"]),
                }
            }
            Missing::Item(module) => self.module_names(*module, wanted, &mut names),
            Missing::Member(ty) => return self.similar_member(name, ty),
        }
        closest(name, names).map(str::to_string)
    }

    fn module_names<'s>(&'s self, module: ModuleId, wanted: Wanted, names: &mut Vec<&'s str>) {
        let ns = match wanted {
            Wanted::Type => Ns::Type,
            Wanted::Value | Wanted::Callee => Ns::Value,
        };
        let usable = self.world.visible_names(module, ns, self.module);
        names.extend(usable.filter_map(|(name, sym)| {
            let fits = match wanted {
                Wanted::Value => matches!(sym, Sym::Const(_)),
                Wanted::Callee => matches!(sym, Sym::Fn(_) | Sym::BuiltinFn(_)),
                Wanted::Type => true,
            };
            fits.then_some(name)
        }));
    }

    /// A variant or associated function of `ty`.
    fn similar_member(&self, name: &str, ty: &Type) -> Option<String> {
        let mut names: Vec<&str> = Vec::new();
        match ty {
            Type::Nominal { def, .. } if self.world.nominal_kind(*def).is_some() => {
                if let Some(item) = self.world.enums.get(def) {
                    names.extend(item.variants.iter().map(|v| v.name.name.as_str()));
                }
                let methods = self.world.impls.get(def).into_iter().flatten();
                names.extend(
                    methods
                        .filter(|m| m.is_associated() && self.method_visible(m))
                        .map(|m| m.name.as_str()),
                );
            }
            _ => {
                let prefix = match ty {
                    Type::String => "String::",
                    Type::Vec(_) => "Vec::",
                    _ => return None,
                };
                names.extend(
                    builtins::BUILTIN_ASSOC_FNS
                        .iter()
                        .filter_map(|f| f.path.strip_prefix(prefix)),
                );
            }
        }
        closest(name, names).map(str::to_string)
    }

    /// A method callable on a value of the user type `def`, or of the builtin
    /// receiver `kind`.
    pub(super) fn similar_method(
        &self,
        name: &str,
        def: Option<NodeId>,
        kind: Option<MethodSelfKind>,
    ) -> Option<String> {
        if !self.world.take_search() {
            return None;
        }
        let methods = def.and_then(|def| self.world.impls.get(&def));
        let mut names: Vec<&str> = methods
            .into_iter()
            .flatten()
            .filter(|m| !m.is_associated() && self.method_visible(m))
            .map(|m| m.name.as_str())
            .collect();
        for name in kind.into_iter().flat_map(builtins::builtin_method_names) {
            names.push(name);
        }
        closest(name, names).map(str::to_string)
    }

    /// A field name among those the caller may name.
    pub(super) fn similar_field<'a>(
        &self,
        name: &str,
        fields: impl Iterator<Item = &'a crate::facts::FieldInfo>,
    ) -> Option<String> {
        if !self.world.take_search() {
            return None;
        }
        closest(name, fields.map(|f| f.name.as_str())).map(str::to_string)
    }
}
