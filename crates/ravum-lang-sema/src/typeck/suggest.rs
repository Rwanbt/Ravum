//! Which names are usable at the place an unknown one was written.

use super::*;
use crate::resolve::{Missing, Ns, Sym};
use crate::suggest::{closest, note};
use ravum_lang_syntax::ast::VariantDefFields;

/// What the path had to denote where it was written. Type positions are
/// resolved, and suggested, by `resolve/header.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wanted {
    Value,
    Callee,
    /// The target of a thread spawn: a declared function.
    Spawn,
    /// The head of a struct literal.
    Literal,
    Pattern(VariantKind),
}

impl Wanted {
    fn variant(self) -> Option<VariantKind> {
        match self {
            Wanted::Value => Some(VariantKind::Unit),
            Wanted::Callee => Some(VariantKind::Tuple),
            Wanted::Literal => Some(VariantKind::Struct),
            Wanted::Pattern(kind) => Some(kind),
            Wanted::Spawn => None,
        }
    }

    fn calls(self) -> bool {
        matches!(self, Wanted::Callee | Wanted::Spawn)
    }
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
            Missing::Bare => {
                self.module_names(self.module, wanted, &mut names);
                match wanted {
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
                    Wanted::Pattern(VariantKind::Tuple) => names.extend(["Some", "Ok", "Err"]),
                    _ => {}
                }
            }
            Missing::First => self.prefix_names(wanted, &mut names),
            Missing::Item(module) => self.module_names(*module, wanted, &mut names),
            Missing::Member(ty) => self.member_names(ty, wanted, &mut names),
        }
        closest(name, names).map(str::to_string)
    }

    /// The items of `module` that fit `wanted` by themselves.
    fn module_names<'s>(&'s self, module: ModuleId, wanted: Wanted, names: &mut Vec<&'s str>) {
        let ns = match wanted {
            Wanted::Literal => Ns::Type,
            _ => Ns::Value,
        };
        let usable = self.world.visible_names(module, ns, self.module);
        names.extend(usable.filter_map(|(name, sym)| {
            let fits = match wanted {
                Wanted::Value | Wanted::Pattern(VariantKind::Unit) => matches!(sym, Sym::Const(_)),
                Wanted::Callee => matches!(sym, Sym::Fn(_) | Sym::BuiltinFn(_)),
                Wanted::Spawn => matches!(sym, Sym::Fn(_)),
                Wanted::Literal => matches!(sym, Sym::Struct(_)),
                Wanted::Pattern(_) => false,
            };
            fits.then_some(name)
        }));
    }

    /// What can start a longer path: a module, or a type with a fitting member.
    fn prefix_names<'s>(&'s self, wanted: Wanted, names: &mut Vec<&'s str>) {
        let modules = self
            .world
            .visible_names(self.module, Ns::Module, self.module);
        names.extend(modules.map(|(name, _)| name));
        let types = self.world.visible_names(self.module, Ns::Type, self.module);
        names.extend(types.filter_map(|(name, sym)| {
            let (Sym::Struct(def) | Sym::Enum(def)) = sym else {
                return None;
            };
            let mut members = Vec::new();
            let ty = Type::Nominal {
                def,
                name: String::new(),
                args: Vec::new(),
            };
            self.member_names(&ty, wanted, &mut members);
            (!members.is_empty()).then_some(name)
        }));
        match wanted {
            Wanted::Value | Wanted::Pattern(VariantKind::Unit) => names.push("Option"),
            Wanted::Callee => {
                names.extend(["String", "Vec", "Map", "Arena", "Option", "Result"]);
            }
            Wanted::Pattern(VariantKind::Tuple) => names.extend(["Option", "Result"]),
            _ => {}
        }
    }

    /// The variants and associated functions of `ty` that fit `wanted`.
    fn member_names<'s>(&'s self, ty: &Type, wanted: Wanted, names: &mut Vec<&'s str>) {
        match ty {
            Type::Nominal { def, .. } if self.world.nominal_kind(*def).is_some() => {
                if let (Some(item), Some(kind)) = (self.world.enums.get(def), wanted.variant()) {
                    let fitting = item.variants.iter().filter(|v| {
                        kind == match v.fields {
                            VariantDefFields::Unit => VariantKind::Unit,
                            VariantDefFields::Tuple(_) => VariantKind::Tuple,
                            VariantDefFields::Struct(_) => VariantKind::Struct,
                        }
                    });
                    names.extend(fitting.map(|v| v.name.name.as_str()));
                }
                if wanted.calls() {
                    let methods = self.world.impls.get(def).into_iter().flatten();
                    names.extend(
                        methods
                            .filter(|m| m.is_associated() && self.method_visible(m))
                            .map(|m| m.name.as_str()),
                    );
                }
            }
            _ => {
                let prefix = match ty {
                    Type::String => "String::",
                    Type::Vec(_) => "Vec::",
                    _ => return,
                };
                if wanted == Wanted::Callee {
                    let assoc = builtins::BUILTIN_ASSOC_FNS.iter();
                    for name in assoc.filter_map(|f| f.path.strip_prefix(prefix)) {
                        names.push(name);
                    }
                }
            }
        }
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
