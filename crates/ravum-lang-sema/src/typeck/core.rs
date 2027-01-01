use super::*;

impl<'p, 'w, 'f> TypeChecker<'p, 'w, 'f> {
    pub(super) fn error(&mut self, code: &'static str, span: Span, message: impl Into<String>) {
        self.diags.error(code, span, message);
    }

    pub(super) fn error_note(
        &mut self,
        code: &'static str,
        span: Span,
        message: impl Into<String>,
        note: impl Into<String>,
        note_span: Option<Span>,
    ) {
        self.diags
            .push(Diagnostic::error(code, span, message).with_note(note, note_span));
    }

    pub(super) fn warning(&mut self, code: &'static str, span: Span, message: impl Into<String>) {
        self.diags.warning(code, span, message);
    }

    // ------------------------------------------------------------------
    // Portée et locales
    // ------------------------------------------------------------------

    pub(super) fn push_scope(&mut self) {
        self.scopes.push(BTreeMap::new());
    }

    pub(super) fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    pub(super) fn bind_local(
        &mut self,
        name: &str,
        ty: Type,
        mutable: bool,
        deferred: bool,
        decl: Span,
    ) {
        // CONC-6.3: no borrow is held across a suspension. Conservative and
        // sound: an `async fn` binds no reference at all (parameter, `let` or
        // pattern), so no reference can be live at an `.await`.
        if self.in_async_fn() && !super::calls::is_transferable(&ty) && !ty.is_error() {
            self.error(
                "E-CONC-REF-ACROSS-AWAIT",
                decl,
                format!(
                    "`{name}` has type `{ty}`: an `async fn` may not bind a reference, which could be held across an `.await`"
                ),
            );
        }
        // Every binding site (parameter, `let`, pattern) runs inside the
        // scope its function, block or arm pushed.
        let scope = self
            .scopes
            .last_mut()
            .expect("invariant: a local is bound inside an open scope");
        scope.insert(
            name.to_string(),
            Local {
                ty,
                mutable,
                deferred,
                decl,
            },
        );
    }

    /// `true` while checking the body of an `async fn`.
    pub(super) fn in_async_fn(&self) -> bool {
        !self.in_const
            && self
                .current_fn
                .is_some_and(|item| self.facts.async_fns.contains(&item))
    }

    pub(super) fn lookup_local(&self, name: &str) -> Option<Local> {
        for scope in self.scopes.iter().rev() {
            if let Some(local) = scope.get(name) {
                return Some(local.clone());
            }
        }
        None
    }

    // ------------------------------------------------------------------
    // Types
    // ------------------------------------------------------------------

    pub(super) fn resolve_type(&mut self, ty: &AstType) -> Type {
        let resolved = resolve::resolve_type_syntax(
            self.world,
            &mut self.facts.type_nodes,
            &mut self.facts.expr_types,
            self.diags,
            self.module,
            &self.generics,
            self.self_ty.as_ref(),
            ty,
        );
        resolve::check_written_type_depth(self.diags, ty, resolved)
    }

    pub(super) fn compatible(a: &Type, b: &Type) -> bool {
        if a == b
            || matches!(a, Type::Never)
            || matches!(b, Type::Never)
            || matches!(a, Type::Error)
            || matches!(b, Type::Error)
        {
            return true;
        }
        // The recovered error type nested in a constructor (`Option<<error>>`
        // from `Some(x?)` on a refused `?`) matches the same constructor: its
        // diagnostic is already reported, so no second one follows.
        match (a, b) {
            (Type::Option(x), Type::Option(y))
            | (Type::Vec(x), Type::Vec(y))
            | (Type::Slice(x), Type::Slice(y)) => Self::compatible_component(x, y),
            (Type::Result(ok_a, err_a), Type::Result(ok_b, err_b)) => {
                Self::compatible_component(ok_a, ok_b) && Self::compatible_component(err_a, err_b)
            }
            (Type::Tuple(xs), Type::Tuple(ys)) => {
                xs.len() == ys.len()
                    && xs
                        .iter()
                        .zip(ys)
                        .all(|(x, y)| Self::compatible_component(x, y))
            }
            _ => false,
        }
    }

    /// A component of a constructor: equal, the recovered error type, or a
    /// component that itself holds it. `!` alone is not accepted here:
    /// `Vec<!>` never matches `Vec<i32>`.
    fn compatible_component(a: &Type, b: &Type) -> bool {
        a == b
            || matches!(a, Type::Error)
            || matches!(b, Type::Error)
            || (contains_error(a) || contains_error(b)) && Self::compatible(a, b)
    }

    pub(super) fn unify(
        &mut self,
        found: &Type,
        expected: &Type,
        span: Span,
        context: &str,
    ) -> bool {
        let found = self.resolve_vars(found);
        let expected = self.resolve_vars(expected);
        if matches!(expected, Type::Error) {
            self.absorb_into_error(&found);
        } else if matches!(found, Type::Error) {
            self.absorb_into_error(&expected);
        }
        if Self::compatible(&found, &expected) {
            return true;
        }
        if (self.has_infer_var(&found) || self.has_infer_var(&expected))
            && self.unify_pattern(&expected, &found, &mut BTreeMap::new())
        {
            return true;
        }
        self.error(
            "E-TYP-MISMATCH",
            span,
            format!("{context}: expected `{expected}`, found `{found}`"),
        );
        false
    }

    /// Two branch types (`if`/`else`, `match` arms) agree when they are
    /// compatible once inference variables are unified, in either order: a
    /// first branch `Vec::new()` (`Vec<$0>`) takes the type of a second one.
    pub(super) fn branch_types_agree(&mut self, first: &Type, second: &Type) -> bool {
        let first = self.resolve_vars(first);
        let second = self.resolve_vars(second);
        if Self::compatible(&first, &second) {
            return true;
        }
        if !(self.has_infer_var(&first) || self.has_infer_var(&second))
            || !self.unify_pattern(&first, &second, &mut BTreeMap::new())
        {
            return false;
        }
        // `unify_pattern` reads a generic parameter of the pattern as a
        // wildcard; a branch pair agrees only if the types, once the variables
        // are bound, are really the same (`Vec<T>` never agrees with `Vec<i32>`).
        let first = self.resolve_vars(&first);
        let second = self.resolve_vars(&second);
        Self::compatible(&first, &second)
    }

    /// Binds every unbound inference variable of `ty` to [`Type::Error`]: a
    /// value checked against the recovered error type takes it, so its open
    /// variables do not add an `E-TYP-AMBIGUOUS` to the diagnostic that
    /// produced the error type (`let x: Unknown = None;`).
    pub(super) fn absorb_into_error(&mut self, ty: &Type) {
        if let Some(index) = infer_var_index(ty) {
            self.bind_var(index, &Type::Error);
            return;
        }
        match ty {
            Type::Ref { inner, .. }
            | Type::Array { elem: inner, .. }
            | Type::Slice(inner)
            | Type::Vec(inner)
            | Type::Option(inner) => self.absorb_into_error(inner),
            Type::Tuple(items) | Type::Nominal { args: items, .. } => {
                for item in items {
                    self.absorb_into_error(item);
                }
            }
            Type::Result(ok, err) => {
                self.absorb_into_error(ok);
                self.absorb_into_error(err);
            }
            _ => {}
        }
    }

    pub(super) fn has_infer_var(&self, ty: &Type) -> bool {
        has_infer_var_rec(ty)
    }

    pub(super) fn check_value_expr(&mut self, expr: &Expr, expected: Option<&Type>) -> Type {
        self.value_position += 1;
        let ty = self.check_expr(expr, expected);
        self.value_position -= 1;
        ty
    }

    pub(super) fn record_expr_type(&mut self, id: NodeId, ty: &Type) {
        self.facts.expr_types.insert(id, ty.clone());
    }

    // ------------------------------------------------------------------
    // Inférence (variables de type)
    // ------------------------------------------------------------------

    pub(super) fn fresh_var(&mut self, span: Span) -> Type {
        let index = self.vars.len();
        self.vars.push(None);
        self.var_spans.push(span);
        // The displayed name counts from the function's first variable: a
        // message never depends on how many bodies were checked before it
        // (T13 step 2: reused bodies are not checked again).
        Type::Param {
            name: format!("${}", index - self.fn_var_base.min(index)),
            index: VAR_BASE + index,
        }
    }

    pub(super) fn resolve_vars(&self, ty: &Type) -> Type {
        resolve_vars_keep(&self.vars, ty)
    }

    pub(super) fn bind_var(&mut self, index: usize, ty: &Type) -> bool {
        let ty = self.resolve_vars(ty);
        if infer_var_index(&ty) == Some(index) {
            return true;
        }
        if self.var_occurs(index, &ty) {
            return false;
        }
        // TYP-1.6: `!` is not an inhabitable type argument. Binding an
        // inference variable to `!` (or to e.g. `Vec<!>`) would generate
        // uninhabitable Rust (`Vec<!>` needs a nightly feature). `!` coerces to
        // the expected type; it must never *determine* it. Leaving the variable
        // unbound lets a real constraint bind it, or yields E-TYP-AMBIGUOUS
        // instead of a false accept.
        if contains_never(&ty) {
            return true;
        }
        // An inference variable index comes only from `fresh_var`.
        let slot = self
            .vars
            .get_mut(index)
            .expect("invariant: an inference variable is created before it is bound");
        *slot = Some(ty);
        true
    }

    pub(super) fn var_occurs(&self, target: usize, ty: &Type) -> bool {
        if let Some(index) = infer_var_index(ty) {
            if index == target {
                return true;
            }
            return match self.vars.get(index).and_then(|v| v.clone()) {
                Some(bound) => self.var_occurs(target, &bound),
                None => false,
            };
        }
        match ty {
            Type::Ref { inner, .. } => self.var_occurs(target, inner),
            Type::Array { elem, .. } => self.var_occurs(target, elem),
            Type::Slice(inner) | Type::Vec(inner) | Type::Option(inner) => {
                self.var_occurs(target, inner)
            }
            Type::Tuple(items) => items.iter().any(|t| self.var_occurs(target, t)),
            Type::Result(ok, err) => self.var_occurs(target, ok) || self.var_occurs(target, err),
            Type::Nominal { args, .. } => args.iter().any(|t| self.var_occurs(target, t)),
            _ => false,
        }
    }

    /// Remplace les paramètres génériques de déclaration (`index < VAR_BASE`)
    /// par des variables d'inférence fraîches, de façon consistante.
    pub(super) fn instantiate(&mut self, ty: &Type, span: Span) -> Type {
        let mut mapping: BTreeMap<usize, Type> = BTreeMap::new();
        self.instantiate_with(ty, span, &mut mapping)
    }

    pub(super) fn instantiate_with(
        &mut self,
        ty: &Type,
        span: Span,
        mapping: &mut BTreeMap<usize, Type>,
    ) -> Type {
        match ty {
            Type::Param { index, .. } if infer_var_index(ty).is_none() => mapping
                .entry(*index)
                .or_insert_with(|| self.fresh_var(span))
                .clone(),
            Type::Ref { mutable, inner } => Type::Ref {
                mutable: *mutable,
                inner: Box::new(self.instantiate_with(inner, span, mapping)),
            },
            Type::Array { elem, len } => Type::Array {
                elem: Box::new(self.instantiate_with(elem, span, mapping)),
                len: *len,
            },
            Type::Slice(inner) => {
                Type::Slice(Box::new(self.instantiate_with(inner, span, mapping)))
            }
            Type::Tuple(items) => Type::Tuple(
                items
                    .iter()
                    .map(|t| self.instantiate_with(t, span, mapping))
                    .collect(),
            ),
            Type::Vec(inner) => Type::Vec(Box::new(self.instantiate_with(inner, span, mapping))),
            Type::Option(inner) => {
                Type::Option(Box::new(self.instantiate_with(inner, span, mapping)))
            }
            Type::Result(ok, err) => Type::Result(
                Box::new(self.instantiate_with(ok, span, mapping)),
                Box::new(self.instantiate_with(err, span, mapping)),
            ),
            Type::Nominal { def, name, args } => Type::Nominal {
                def: *def,
                name: name.clone(),
                args: args
                    .iter()
                    .map(|t| self.instantiate_with(t, span, mapping))
                    .collect(),
            },
            other => other.clone(),
        }
    }

    /// Unification avec variables d'inférence et paramètres de déclaration.
    pub(super) fn unify_pattern(
        &mut self,
        pattern: &Type,
        actual: &Type,
        subst: &mut BTreeMap<usize, Type>,
    ) -> bool {
        let p = self.resolve_vars(pattern);
        let a = self.resolve_vars(actual);
        if matches!(a, Type::Never | Type::Error) || matches!(p, Type::Error) {
            return true;
        }
        if let Some(index) = infer_var_index(&p) {
            return self.bind_var(index, &a);
        }
        if let Some(index) = infer_var_index(&a) {
            let concrete = substitute(&p, subst);
            return self.bind_var(index, &concrete);
        }
        match (&p, &a) {
            (Type::Param { index, .. }, actual) => match subst.get(index) {
                Some(existing) => existing == actual,
                None => {
                    subst.insert(*index, actual.clone());
                    true
                }
            },
            (
                Type::Ref {
                    mutable: pm,
                    inner: pi,
                },
                Type::Ref {
                    mutable: am,
                    inner: ai,
                },
            ) => pm == am && self.unify_pattern(pi, ai, subst),
            (Type::Array { elem: pe, len: pl }, Type::Array { elem: ae, len: al }) => {
                pl == al && self.unify_pattern(pe, ae, subst)
            }
            (Type::Slice(pi), Type::Slice(ai)) => self.unify_pattern(pi, ai, subst),
            (Type::Tuple(ps), Type::Tuple(as_)) => {
                ps.len() == as_.len()
                    && ps
                        .iter()
                        .zip(as_.iter())
                        .all(|(p, a)| self.unify_pattern(p, a, subst))
            }
            (Type::Vec(pi), Type::Vec(ai)) => self.unify_pattern(pi, ai, subst),
            (Type::Option(pi), Type::Option(ai)) => self.unify_pattern(pi, ai, subst),
            (Type::Result(po, pe), Type::Result(ao, ae)) => {
                self.unify_pattern(po, ao, subst) && self.unify_pattern(pe, ae, subst)
            }
            (
                Type::Nominal {
                    def: pd, args: pa, ..
                },
                Type::Nominal {
                    def: ad, args: aa, ..
                },
            ) => {
                pd == ad
                    && pa.len() == aa.len()
                    && pa
                        .iter()
                        .zip(aa.iter())
                        .all(|(p, a)| self.unify_pattern(p, a, subst))
            }
            (p, a) => p == a,
        }
    }

    /// Résout toutes les variables d'inférence dans les faits et signale les
    /// variables encore libres (`E-TYP-AMBIGUOUS`).
    pub(super) fn finalize_inference(&mut self) {
        let mut unresolved: BTreeSet<usize> = BTreeSet::new();
        {
            let vars = &self.vars;
            for ty in self.facts.expr_types.values_mut() {
                *ty = resolve_vars_final(vars, ty, &mut unresolved);
            }
            for ty in self.facts.pat_types.values_mut() {
                *ty = resolve_vars_final(vars, ty, &mut unresolved);
            }
            for ty in self.facts.type_nodes.values_mut() {
                *ty = resolve_vars_final(vars, ty, &mut unresolved);
            }
            for target in self.facts.methods.values_mut() {
                if let MethodTarget::Builtin { ret, .. } = target {
                    *ret = resolve_vars_final(vars, ret, &mut unresolved);
                }
            }
        }
        self.report_type_depth();
        self.report_late_type_size();
        // A later push can still constrain the element of an earlier pop.
        for (id, span) in std::mem::take(&mut self.discards) {
            let resolved = &self.facts.expr_types[&id];
            if may_lose_error(self.world, self.facts, resolved) {
                self.error_note(
                    "E-TYP-STATEMENT-VALUE",
                    span,
                    format!(
                        "value of type `{resolved}` discarded by a statement: it may hold an \
                             error"
                    ),
                    "handle it (`match`, `?` or `.await`), or discard it explicitly with \
                         `let _ = ...;`",
                    None,
                );
            }
        }
        for index in unresolved {
            let span = self.var_spans.get(index).copied().unwrap_or(Span::dummy());
            self.error(
                "E-TYP-AMBIGUOUS",
                span,
                "cannot infer this type; add an explicit type annotation".to_string(),
            );
        }
    }

    /// TYP-1.8: one diagnostic for a type of more than [`MAX_TYPE_SIZE`] nodes,
    /// none when a written type was already refused.
    fn report_type_size(&mut self, span: Span) {
        if self.diags.iter().any(|d| d.code == "E-TYP-SIZE") {
            return;
        }
        self.error(
            "E-TYP-SIZE",
            span,
            format!(
                "this type has more than {MAX_TYPE_SIZE} components; \
                 split it with a named struct"
            ),
        );
    }

    /// The types that crossed the bound only once a later constraint bound one
    /// of their variables.
    fn report_late_type_size(&mut self) {
        let first = self
            .facts
            .expr_types
            .iter()
            .filter(|(_, ty)| ty.exceeds_size(MAX_TYPE_SIZE))
            .filter_map(|(id, _)| self.expr_spans.get(id).copied())
            .min_by_key(|span| (span.file, span.end, span.start));
        if let Some(span) = first {
            self.report_type_size(span);
        }
    }

    /// TYP-1.7: a type deeper than [`MAX_TYPE_DEPTH`] is refused with
    /// `E-TYP-DEPTH`. Every expression whose final type crosses the bound is
    /// a candidate; the one that ends first is reported, which is the
    /// innermost expression of a nest and the first binding of a chain. One
    /// diagnostic is enough: the others follow from it, and none is added when a
    /// written type was already refused (`check_written_type_depth`).
    fn report_type_depth(&mut self) {
        if self.diags.iter().any(|d| d.code == "E-TYP-DEPTH") {
            // A written type already carries the diagnostic.
            return;
        }
        let first = self
            .facts
            .expr_types
            .iter()
            .filter(|(_, ty)| ty.depth() > MAX_TYPE_DEPTH)
            .filter_map(|(id, _)| self.expr_spans.get(id).copied())
            .min_by_key(|span| (span.file, span.end, span.start));
        if let Some(span) = first {
            self.error(
                "E-TYP-DEPTH",
                span,
                format!(
                    "this type nests more than {MAX_TYPE_DEPTH} levels; \
                     split it with a named struct"
                ),
            );
        }
    }

    // ------------------------------------------------------------------
    // Entrée
    // ------------------------------------------------------------------

    pub(super) fn run(&mut self, sources: Option<&SourceMap>) {
        self.validate_entry_points(sources);
        // Constantes (avant les corps : les corps peuvent les lire).
        let consts: Vec<(ModuleId, NodeId, &'p ConstItem)> = self
            .world
            .consts
            .iter()
            .map(|(id, c)| {
                (
                    self.world.item_module.get(id).copied().unwrap_or(0),
                    *id,
                    *c,
                )
            })
            .collect();
        for (module, id, c) in consts {
            self.check_const(module, id, c);
        }
        // Corps des fonctions de modules.
        let asts: Vec<&'p Module> = self.world.module_asts.clone();
        let mut fns: Vec<(ModuleId, NodeId, Span, &'p FnItem)> = Vec::new();
        for (module, ast) in asts.iter().enumerate() {
            for item in &ast.items {
                if let ItemKind::Fn(f) = &item.kind {
                    fns.push((module, item.id, item.span, f));
                }
            }
        }
        for (module, id, decl_span, f) in fns {
            self.check_fn(module, id, decl_span, f, None);
        }
        // Méthodes d'impl.
        let impl_items: Vec<(ModuleId, &'p Item, &'p ast::ImplItem)> =
            self.world.impl_items.clone();
        let mut methods: Vec<PendingMethod<'p>> = Vec::new();
        for (module, _, imp) in impl_items {
            let self_ty = self
                .facts
                .type_nodes
                .get(&imp.self_ty.id)
                .cloned()
                .unwrap_or(Type::Error);
            let generics: Vec<String> = imp.generics.iter().map(|g| g.name.name.clone()).collect();
            for (member, f) in imp.methods() {
                methods.push((
                    module,
                    member.id,
                    member.span,
                    f,
                    self_ty.clone(),
                    generics.clone(),
                ));
            }
        }
        for (module, id, decl_span, f, self_ty, generics) in methods {
            self.check_fn(module, id, decl_span, f, Some((self_ty, generics)));
        }
        self.check_channel_elements();
        self.check_expanding_instances();
        self.finalize_inference();
    }

    pub(super) fn validate_entry_points(&mut self, sources: Option<&SourceMap>) {
        // `main` : uniquement dans le module racine (toutes les déclarations
        // sont comptées, y compris les doublons ignorés par la résolution).
        let mains: Vec<NodeId> = {
            let root_ast = self.world.module_asts[self.world.root];
            root_ast
                .items
                .iter()
                .filter_map(|item| match &item.kind {
                    ItemKind::Fn(f) if f.name.name == "main" => Some(item.id),
                    _ => None,
                })
                .collect()
        };
        let binary = match sources {
            Some(sources) => sources
                .file(self.program.file)
                .map(|f| f.path.ends_with("main.rv"))
                .unwrap_or(true),
            None => true,
        };
        if mains.is_empty() {
            if binary {
                self.error(
                    "E-TYP-MAIN-MISSING",
                    self.program.root.span,
                    "binary crate requires exactly one `fn main()`".to_string(),
                );
            }
        } else {
            self.facts.main_fn = Some(mains[0]);
            if mains.len() > 1 {
                for id in &mains[1..] {
                    let span = self
                        .world
                        .fns
                        .get(id)
                        .map(|f| f.span)
                        .unwrap_or(Span::dummy());
                    self.error(
                        "E-TYP-MAIN-DUPLICATE",
                        span,
                        "a binary crate must define exactly one `main`".to_string(),
                    );
                }
            }
            let span = self
                .world
                .fns
                .get(&mains[0])
                .map(|f| f.span)
                .unwrap_or(Span::dummy());
            self.validate_main_signature(mains[0], span);
        }

        // `test fn` : pas de paramètre, retour `()` ou `Result<(), Error>`.
        // Une signature invalide est une erreur de **typage** nommée
        // `E-TYP-MAIN` par `diagnostics.md` (« `test fn` invalide »), et non une
        // erreur de syntaxe : G-3.6 et MOD-4.10 décrivent la contrainte de
        // signature, pas une forme grammaticale refusée par le parseur.
        let tests = self.facts.test_fns.clone();
        for id in tests {
            let Some(sig) = self.facts.fn_sigs.get(&id).cloned() else {
                continue;
            };
            let span = self
                .world
                .fns
                .get(&id)
                .map(|f| f.span)
                .unwrap_or(Span::dummy());
            if !sig.params.is_empty() {
                self.error(
                    "E-TYP-MAIN",
                    span,
                    "a test function takes no parameter".to_string(),
                );
            }
            if !(sig.ret == Type::Unit || self.is_result_unit_error(&sig.ret)) {
                self.error(
                    "E-TYP-MAIN",
                    span,
                    "a test function returns `()` or `Result<(), Error>`".to_string(),
                );
            }
        }
    }

    pub(super) fn validate_main_signature(&mut self, id: NodeId, span: Span) {
        let Some(sig) = self.facts.fn_sigs.get(&id).cloned() else {
            return;
        };
        let mut ok = true;
        if !sig.params.is_empty() {
            ok = false;
            self.error(
                "E-TYP-MAIN",
                span,
                "`main` must not take parameters".to_string(),
            );
        }
        if !(sig.ret == Type::Unit || self.is_result_unit_error(&sig.ret)) {
            ok = false;
            self.error_note(
                "E-TYP-MAIN",
                span,
                format!("invalid return type `{}` for `main`", sig.ret),
                "expected `()` or `Result<(), Error>`",
                None,
            );
        }
        let _ = ok;
    }

    pub(super) fn is_result_unit_error(&self, ty: &Type) -> bool {
        matches!(ty, Type::Result(ok, err) if **ok == Type::Unit && builtins::is_error_type(err))
    }

    // ------------------------------------------------------------------
    // Fonctions
    // ------------------------------------------------------------------

    pub(super) fn check_fn(
        &mut self,
        module: ModuleId,
        item: NodeId,
        decl_span: Span,
        f: &FnItem,
        impl_ctx: Option<(Type, Vec<String>)>,
    ) {
        if let Some(r) = self.facts.reuse_bodies.get(&item) {
            // T13 step 2: the driver reuses this body's results.
            let used = r.used_imports.clone();
            self.facts.fn_used_imports.insert(item, used);
            return;
        }
        let before = self.import_uses();
        self.fn_var_base = self.vars.len();
        let searches = self.world.searches.get();
        self.check_fn_inner(module, item, decl_span, f, impl_ctx);
        if self.world.searches.get() != searches {
            self.facts.name_search_fns.insert(item);
        }
        let after = self.import_uses();
        let used: Vec<String> = after
            .into_iter()
            .zip(before)
            .filter(|((_, a), (_, b))| a > b)
            .map(|((k, _), _)| k)
            .collect();
        self.facts.fn_used_imports.insert(item, used);
    }

    /// `module index:display` and use count of every import.
    fn import_uses(&self) -> Vec<(String, u32)> {
        let mut out = Vec::new();
        for (m, module) in self.world.modules.iter().enumerate() {
            for i in &module.imports {
                out.push((format!("{m}:{}", i.display), i.uses.get()));
            }
        }
        out
    }

    /// T13 step 2: a reused body's imports count as used again.
    pub(super) fn mark_reused_imports(&self) {
        let keys: std::collections::BTreeSet<&String> = self
            .facts
            .reuse_bodies
            .values()
            .flat_map(|r| r.used_imports.iter())
            .collect();
        for (m, module) in self.world.modules.iter().enumerate() {
            for i in &module.imports {
                if keys.contains(&format!("{m}:{}", i.display)) {
                    i.mark_used();
                }
            }
        }
    }

    fn check_fn_inner(
        &mut self,
        module: ModuleId,
        item: NodeId,
        decl_span: Span,
        f: &FnItem,
        impl_ctx: Option<(Type, Vec<String>)>,
    ) {
        let Some(sig) = self.facts.fn_sigs.get(&item).cloned() else {
            return;
        };
        self.module = module;
        self.generics = match &impl_ctx {
            Some((_, impl_generics)) => impl_generics
                .iter()
                .enumerate()
                .map(|(i, n)| (n.clone(), i))
                .collect(),
            None => f
                .generics
                .iter()
                .enumerate()
                .map(|(i, g)| (g.name.name.clone(), i))
                .collect(),
        };
        self.self_ty = impl_ctx.as_ref().map(|(t, _)| t.clone());
        // An `async fn` body produces the declared result; callers see `Future<T>`.
        let body_ret = if self.facts.async_fns.contains(&item) {
            match &sig.ret {
                Type::Nominal { args, .. } if args.len() == 1 => args[0].clone(),
                other => other.clone(),
            }
        } else {
            sig.ret.clone()
        };
        self.fn_ret = body_ret.clone();
        if self.facts.async_fns.contains(&item) {
            if !super::calls::is_transferable(&body_ret) {
                self.error(
                    "E-CONC-REF-ACROSS-AWAIT",
                    decl_span,
                    format!("an `async fn` may not return the reference type `{body_ret}`"),
                );
            }
            if !sig.generics.is_empty() || sig.receiver.is_some() || f.is_test {
                self.error(
                    "E-UNSUPPORTED-ASYNC",
                    decl_span,
                    "an `async fn` is a free, non-generic, non-test function in Core 1.0"
                        .to_string(),
                );
            }
        }
        self.current_fn = Some(item);
        self.in_const = false;
        self.loop_depth = 0;
        self.scopes.clear();
        self.push_scope();
        self.unused_candidates.clear();
        self.used_locals.clear();
        for param in &sig.params {
            let mutable = param.mutable
                || (param.is_receiver && matches!(sig.receiver, Some(Receiver::Exclusive)));
            self.bind_local(&param.name, param.ty.clone(), mutable, false, decl_span);
        }
        self.check_contracts(f, &body_ret, &sig.params);
        let body_ty = self.check_block(&f.body, Some(&body_ret));
        // DIAG-1.6: `W-OWN-UNUSED-VARIABLE` is one of the two warnings Core 1.0
        // documents. A binding is unused when no path resolved it inside the
        // function; shadowing is handled conservatively (a name used once counts
        // for every binding of that name, so the warning can be missed but never
        // invented).
        for (name, span) in std::mem::take(&mut self.unused_candidates) {
            if !self.used_locals.contains(&name) {
                self.warning(
                    "W-OWN-UNUSED-VARIABLE",
                    span,
                    format!("variable `{name}` is never used"),
                );
            }
        }
        let body_ty = self.resolve_vars(&body_ty);
        let ret = self.resolve_vars(&body_ret);
        // G-5.11 / TYP-1.6: a function declared `-> !` must have a divergent
        // body. `compatible` treats `!` as bottom in both directions, so the
        // normal body check below cannot catch a body that has type `()`.
        // EXPR-6.7: `while`, `for` and a `loop` with a `break` have type `()`.
        if matches!(ret, Type::Never) && !matches!(body_ty, Type::Never | Type::Error) {
            self.error(
                "E-TYP-RETURN",
                f.body.span,
                "a function returning `!` requires a divergent body: use `panic`, a `loop` \
                 without `break`, `return` or a call to a divergent function"
                    .to_string(),
            );
        }
        if !Self::compatible(&body_ty, &ret)
            && !self.unify(&body_ty, &ret, f.body.span, "function body")
        {
            self.error(
                "E-TYP-MISMATCH",
                f.body.span,
                format!(
                    "function body returns `{body_ty}` but `{}` returns `{ret}`",
                    sig.name
                ),
            );
        }
        self.pop_scope();
        self.current_fn = None;
        self.self_ty = None;
        self.generics.clear();
    }

    /// RFC-CONTRACTS-1: each clause is a `bool` in the parameters' scope;
    /// `ensures` also sees `result` (bound to the clause span). Only `Copy`
    /// parameters and a `Copy` result may be mentioned (CON-3).
    fn check_contracts(&mut self, f: &ast::FnItem, ret: &Type, params: &[crate::facts::ParamSig]) {
        if f.is_async && !f.contracts.is_empty() {
            self.error(
                "E-CON-UNSUPPORTED",
                f.contracts[0].span,
                "contracts on an `async fn` are not supported (RFC-CONTRACTS-1)".to_string(),
            );
            return;
        }
        let mut used = std::mem::take(&mut self.used_locals);
        for c in &f.contracts {
            if c.kind == ast::ContractKind::Ensures && matches!(ret, Type::Never) {
                self.error(
                    "E-CON-UNSUPPORTED",
                    c.span,
                    "`ensures` on a function returning `!`: it never returns".to_string(),
                );
                continue;
            }
            self.push_scope();
            if c.kind == ast::ContractKind::Ensures {
                if !crate::own::is_copy_type(ret, self.facts) {
                    self.error(
                        "E-CON-NONCOPY",
                        c.span,
                        format!("`ensures` needs a `Copy` result; `{ret}` is not (CON-3)"),
                    );
                }
                self.bind_local("result", ret.clone(), false, false, c.span);
            }
            let ty = self.check_expr(&c.expr, Some(&Type::Bool));
            let ty = self.resolve_vars(&ty);
            if !Self::compatible(&ty, &Type::Bool) && !matches!(ty, Type::Error) {
                self.error(
                    "E-TYP-MISMATCH",
                    c.expr.span,
                    format!("a contract clause is a `bool`, found `{ty}` (CON-1)"),
                );
            }
            self.pop_scope();
            // CON-3: the names the clause read (the checker records each
            // resolved local in `used_locals`).
            let read: Vec<String> = std::mem::take(&mut self.used_locals).into_iter().collect();
            for name in &read {
                if let Some(p) = params.iter().find(|p| &p.name == name) {
                    if !crate::own::is_copy_type(&p.ty, self.facts) {
                        self.error(
                            "E-CON-NONCOPY",
                            c.expr.span,
                            format!(
                                "a contract may only read `Copy` parameters; `{name}` is `{}` (CON-3)",
                                p.ty
                            ),
                        );
                    }
                }
            }
            used.extend(read);
        }
        self.used_locals.extend(used);
    }

    // ------------------------------------------------------------------
    // Blocs et instructions
    // ------------------------------------------------------------------

    pub(super) fn check_block(&mut self, block: &Block, expected: Option<&Type>) -> Type {
        self.push_scope();
        let mut last_type: Option<Type> = None;
        // A statement of a block is never in value position, even when the
        // block itself is (a `match` arm, an argument): `for` there is a
        // direct statement (EXPR-5.11). Only the tail keeps the context.
        let outer = std::mem::take(&mut self.value_position);
        for stmt in &block.stmts {
            last_type = Some(self.check_stmt(stmt));
        }
        self.value_position = outer;
        let ty = match &block.tail {
            Some(tail) => self.check_expr(tail, expected),
            None => match &last_type {
                Some(Type::Never) => Type::Never,
                _ => Type::Unit,
            },
        };
        self.pop_scope();
        self.facts.expr_types.insert(block.id, ty.clone());
        ty
    }

    pub(super) fn check_stmt(&mut self, stmt: &Stmt) -> Type {
        match &stmt.kind {
            StmtKind::Let(lets) => {
                let declared = lets.ty.as_ref().map(|t| self.resolve_type(t));
                // G-5.11 / TYP-1.6: `!` is not a storable local type. A diverging
                // initializer still coerces to its expected type; the annotation
                // itself would make the generated Rust bind a never-typed place,
                // which the reference backend cannot represent.
                if let (Some(declared_ty), Some(annotation)) = (&declared, lets.ty.as_ref()) {
                    if crate::types::contains_never(declared_ty) {
                        let message = format!(
                            "the never type (`!`) is not a valid local type annotation in Core 1.0 (found `{declared_ty}`)"
                        );
                        let span = annotation.span;
                        self.error("E-TYP-MISMATCH", span, message);
                    }
                }
                // A loop is a statement, never a value (G-6.19, F-SYN-019/033).
                // Without this check `let x = while c { 1 };` type-checks as `()`
                // and silently binds a unit, which the specification forbids.
                let init_ty = lets
                    .init
                    .as_ref()
                    .map(|e| self.check_expr(e, declared.as_ref()));
                if let (Some(init), Some(ty)) = (lets.init.as_ref(), &init_ty) {
                    if super::expr::is_unit_loop(init, ty) {
                        self.error(
                            "E-TYP-STATEMENT-VALUE",
                            init.span,
                            "a `while`/`loop`/`for` expression is a statement and cannot be \
                             bound by `let`"
                                .to_string(),
                        );
                    }
                }
                let final_ty = match (&declared, &init_ty) {
                    (Some(d), Some(i)) => {
                        let span = lets.init.as_ref().map(|e| e.span).unwrap_or(stmt.span);
                        if is_array_view_into_slice(i, d) {
                            // TYP-13.1 / Q-TYP-2 : la vue `&[T; N] → &[T]`
                            // n'existe qu'en argument ou récepteur ; la
                            // stocker dans un `let` est une fuite de
                            // référence, pas un désaccord de types.
                            self.error(
                                "E-OWN-REF-ESCAPE",
                                span,
                                "a `&[T]` view of an array exists only as an argument or \
                                 receiver (TYP-13.1); it cannot be stored by `let`"
                                    .to_string(),
                            );
                        } else {
                            self.unify(i, d, span, "let");
                        }
                        d.clone()
                    }
                    (Some(d), None) => d.clone(),
                    (None, Some(i)) => i.clone(),
                    (None, None) => {
                        self.error(
                            "E-TYP-AMBIGUOUS",
                            stmt.span,
                            "`let` requires a type or an initializer".to_string(),
                        );
                        Type::Error
                    }
                };
                self.check_let_pattern(&lets.pat, &final_ty, lets.init.is_none());
                // DIAG-1.9: a name starting with `_` declares the binding
                // unused on purpose and is never reported.
                if let PatKind::Binding { name, .. } = &lets.pat.kind {
                    if !name.name.starts_with('_') {
                        self.unused_candidates
                            .push((name.name.clone(), lets.pat.span));
                    }
                }
                Type::Unit
            }
            StmtKind::Expr { expr, semi } => {
                let ty = self.check_expr(expr, None);
                // EXPR-5.6 (DEC-1227-3): `expr;` discards its value, unless
                // that could silently lose an error.
                let resolved = self.resolve_vars(&ty);
                if !*semi && !matches!(resolved, Type::Unit | Type::Never | Type::Error) {
                    self.error_note(
                        "E-TYP-STATEMENT-VALUE",
                        expr.span,
                        format!("block of type `{resolved}` used as a statement; expected `()`"),
                        "add `;` after it to discard the value",
                        None,
                    );
                } else if *semi {
                    self.discards.push((expr.id, expr.span));
                }
                ty
            }
        }
    }

    pub(super) fn check_let_pattern(&mut self, pat: &Pat, ty: &Type, deferred: bool) {
        match &pat.kind {
            PatKind::Binding { mutable, name } => {
                if let Some(existing) = self.scopes.last().and_then(|s| s.get(&name.name)) {
                    // L'ombrement est autorisé : on écrase la liaison.
                    let _ = existing;
                }
                self.bind_local(&name.name, ty.clone(), *mutable, deferred, pat.span);
                self.facts.pat_types.insert(pat.id, ty.clone());
            }
            // DEC-1227-3: `let _ = e;` binds nothing.
            PatKind::Wild if !deferred => {
                self.facts.pat_types.insert(pat.id, ty.clone());
            }
            _ => {
                self.error_note(
                    "E-PARSE-EXPECTED",
                    pat.span,
                    "`let` binds exactly one identifier (or `_` with a value) in Core 1.0",
                    "bind the whole value to one name, then read its parts from that name \
                     (`.0`, `.1` or a field)",
                    None,
                );
                self.facts.pat_types.insert(pat.id, ty.clone());
            }
        }
    }

    // ------------------------------------------------------------------
    // Expressions
    // ------------------------------------------------------------------

    pub(super) fn check_expr(&mut self, expr: &Expr, expected: Option<&Type>) -> Type {
        // EXPR-5.11 / EXPR-6.7 / G-6.19: control expressions have type `()` and
        // are not value expressions. They are allowed as direct statements and
        // as the tail of a `()` block, not as arguments, fields, assignment
        // values, match arms/scrutinees or repeated array values.
        self.expr_spans.insert(expr.id, expr.span);
        let ty = self.check_expr_inner(expr, expected);
        if self.value_position > 0 && super::expr::is_unit_loop(expr, &ty) {
            self.error(
                "E-TYP-STATEMENT-VALUE",
                expr.span,
                "a `while`/`loop`/`for` expression is a statement and cannot be used as a value"
                    .to_string(),
            );
        }
        // TYP-1.6: `!` is not inhabitable, so it must never become a type
        // argument (`Option<!>`, `Result<!, E>`, `W<!>`). The bottom type only
        // coerces towards an expected type; when an aggregate constructor or
        // literal *infers* its argument from a diverging expression, the type is
        // genuinely ambiguous. Emitting E-TYP-AMBIGUOUS here avoids generating
        // Rust that needs the unstable `never_type` feature.
        if matches!(
            ty,
            Type::Option(_) | Type::Result(_, _) | Type::Nominal { .. }
        ) && contains_never(&ty)
        {
            self.error(
                "E-TYP-AMBIGUOUS",
                expr.span,
                "cannot infer an aggregate type from a diverging expression; \
                 annotate it or use a non-diverging value"
                    .to_string(),
            );
        }
        // TYP-13.2 / TYP-13.4 : les variables d'inférence sont une
        // représentation interne. Une fois qu'une contrainte les a liées
        // (`v.push(1)` lie l'élément de `Vec::new()`), tout type remis à un
        // appelant doit refléter la liaison, sinon une comparaison brute
        // (`s += v[i]`, `y = v[i]`, ...) voit encore `$0` et émet un faux
        // `E-TYP-MISMATCH`. `resolve_vars` ne lie rien : il substitue seulement
        // les variables déjà liées, donc aucune inférence n'est ajoutée.
        let mut ty = self.resolve_vars(&ty);
        if ty.exceeds_size(MAX_TYPE_SIZE) {
            // Replaced at once, so no later expression builds on it.
            self.report_type_size(expr.span);
            ty = Type::Error;
        }
        if matches!(ty, Type::Array { .. }) && self.min_bytes_of(&ty) > MAX_ARRAY_BYTES {
            self.error("E-TYP-ARRAY-REPEAT", expr.span, resolve::array_too_large());
            ty = Type::Error;
        }
        self.record_expr_type(expr.id, &ty);
        ty
    }
}

/// `&[T; N]` (ou `&mut`) lié à un `let` déclaré `&[T]` : la coercition de
/// TYP-13.1 tentée hors de sa seule position permise.
fn is_array_view_into_slice(init: &Type, declared: &Type) -> bool {
    match (init, declared) {
        (Type::Ref { inner: i, .. }, Type::Ref { inner: d, .. }) => match (&**i, &**d) {
            (Type::Array { elem, .. }, Type::Slice(t)) => elem == t,
            _ => false,
        },
        _ => false,
    }
}
