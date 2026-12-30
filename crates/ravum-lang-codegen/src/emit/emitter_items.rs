use super::*;

impl<'a> Emitter<'a> {
    pub(super) fn emit_item(&self, buf: &mut Buf, item: &Item) -> Result<(), CodegenError> {
        match &item.kind {
            ItemKind::Fn(fun) => self.emit_fn(buf, item, fun),
            ItemKind::Struct(structure) => self.emit_struct(buf, item, structure),
            ItemKind::Enum(enumeration) => self.emit_enum(buf, item, enumeration),
            ItemKind::Impl(implementation) => self.emit_impl(buf, implementation),
            ItemKind::Const(constant) => self.emit_const(buf, item, constant),
            ItemKind::Mod(module) => self.emit_module(buf, module),
            ItemKind::Extern(block) => self.emit_extern_block(buf, block),
            ItemKind::Use(_) => Ok(()),
            ItemKind::ModDecl(declaration) => Err(err(format!(
                "unresolved `mod {};` declaration: the loader must expand file modules before code generation",
                declaration.name.name
            ))),
        }
    }

    pub(super) fn entry(&self, id: NodeId) -> Result<&ItemEntry, CodegenError> {
        self.index
            .items
            .get(&id)
            .ok_or_else(|| err(format!("item node {id} is missing from the module index")))
    }

    pub(super) fn emit_fn(
        &self,
        buf: &mut Buf,
        item: &Item,
        fun: &FnItem,
    ) -> Result<(), CodegenError> {
        self.emit_fn_as(buf, item, fun, None)
    }

    /// RFC-INVARIANTS-1: the `invariant` checks of struct `def` on the value
    /// `var` (an expression of type `S` or `&S`): one `if` per clause, in
    /// order, the message naming the clause and the shown field values.
    pub(super) fn invariant_checks(&self, def: NodeId, var: &str) -> String {
        use ravum_lang_sema::contracts::{shown, Shown};
        let Some(info) = self.facts().structs.get(&def) else {
            return String::new();
        };
        let mut parts = Vec::new();
        let mut args = String::new();
        for f in &info.fields {
            match shown(&f.ty, true) {
                Some(Shown::Scalar) => parts.push(format!("self.{} = {{}}", f.name)),
                Some(Shown::Text) => parts.push(format!("self.{} = \\\"{{}}\\\"", f.name)),
                None => continue,
            }
            args.push_str(&format!(", {var}.{}", f.rust_name));
        }
        let fmt = if parts.is_empty() {
            String::new()
        } else {
            format!(" ({})", parts.join(", "))
        };
        let mut out = String::new();
        for (method, text) in &info.invariants {
            let msg = format!("contract violated: invariant {text}");
            out.push_str(&format!(
                "if !{var}.{method}() {{ panic!(\"{{}}{fmt}\", {msg:?}{args}); }} "
            ));
        }
        out
    }

    /// The struct whose invariants a `&mut self` method of `implementation`
    /// re-establishes on exit.
    fn invariant_owner(&self, implementation: &ImplItem) -> Option<NodeId> {
        match self.facts().type_nodes.get(&implementation.self_ty.id) {
            Some(ravum_lang_sema::types::Type::Nominal { def, .. })
                if self
                    .facts()
                    .structs
                    .get(def)
                    .is_some_and(|s| !s.invariants.is_empty()) =>
            {
                Some(*def)
            }
            _ => None,
        }
    }

    /// [`Self::emit_fn`] under another Rust name (`rename`), private.
    fn emit_fn_as(
        &self,
        buf: &mut Buf,
        item: &Item,
        fun: &FnItem,
        rename: Option<&str>,
    ) -> Result<(), CodegenError> {
        self.marker(buf, item.span);
        // `Index::build` walks the same AST and records every function.
        let entry = &self.index.fns[&item.id];

        let mut signature = String::new();
        // `main` and test functions are called from the generated crate-root
        // entry point, so they must be visible outside their Ravum module.
        let is_entry_point = Some(item.id) == self.index.user_main || fun.is_test;
        if (item.vis.is_public() || is_entry_point) && rename.is_none() {
            signature.push_str("pub ");
        }
        signature.push_str("fn ");
        signature.push_str(rename.unwrap_or(&entry.rust_name));
        signature.push_str(&self.generics(&fun.generics));
        signature.push('(');
        let mut params = Vec::new();
        for param in &fun.params {
            match &param.kind {
                ParamKind::Receiver(receiver) => params.push(match receiver {
                    Receiver::Shared => "&self".to_string(),
                    Receiver::Exclusive => "&mut self".to_string(),
                    Receiver::ByValue => "self".to_string(),
                }),
                ParamKind::Binding { mutable, name, ty } => {
                    // A `mut` parameter binding is part of the checked program
                    // (the checker only accepts an assignment when the binding
                    // is mutable), so the emitted Rust parameter must carry
                    // `mut` too — otherwise `fn bump(mut x: i32) { x = x + 1; }`
                    // is a check-pass/build-fail (`E0384`).
                    params.push(format!(
                        "{}: {}",
                        if *mutable {
                            format!("mut {}", self.local_ident(&name.name))
                        } else {
                            self.local_ident(&name.name)
                        },
                        self.type_node_pos(ty, TypePos::Param)?
                    ));
                }
            }
        }
        signature.push_str(&params.join(", "));
        signature.push(')');
        let ret = self.type_node(&fun.ret)?;
        if fun.is_async {
            // CONC-6.1: an `async fn` returns a boxed future of its result; the
            // body runs, unchanged, inside `async move` (its parameters own no
            // reference, CONC-6.3, so the future is `'static`).
            signature.push_str(&format!(" -> crate::Future<{ret}>"));
        } else if ret != "()" {
            signature.push_str(&format!(" -> {ret}"));
        }
        signature.push(' ');

        // Plan the array-element paths of this body (OWN-5.4) before emitting it:
        // `expr` consults the plan when it reaches a projection or an index.
        *self.array_moves.borrow_mut() = self.plan_array_moves(&fun.body);
        let mut body = self.block_text(buf.indent, &fun.body)?;
        if !fun.contracts.is_empty() {
            body = self.contract_body(buf.indent, item, fun, &ret, body)?;
        }
        if fun.is_async {
            buf.line(&format!("{signature}{{ Box::pin(async move {body}) }}"));
        } else {
            buf.line(&format!("{signature}{body}"));
        }
        Ok(())
    }

    /// RFC-CONTRACTS-1: `requires` checked on entry; with `ensures`, the body
    /// runs in an immediately called `move` closure (a `return` leaves the
    /// closure; `Copy` parameters keep their entry value outside it), then
    /// every `ensures` is checked with `result` bound.
    fn contract_body(
        &self,
        indent: usize,
        item: &Item,
        fun: &FnItem,
        ret: &str,
        body: String,
    ) -> Result<String, CodegenError> {
        use ravum_lang_sema::contracts::{shown, Shown};
        let mut out = String::from("{ ");
        let mut ensures = Vec::new();
        // Amendment 1: the values shown after the clause, by declared type
        // (the IR lowering applies the same rule: identical messages).
        let sig = self.checked.facts.fn_sigs.get(&item.id);
        let note = |ensures: bool| -> (String, Vec<String>) {
            let mut parts = Vec::new();
            let mut args = Vec::new();
            let mut push = |name: &str, ident: String, s: Shown| match s {
                Shown::Scalar => {
                    parts.push(format!("{name} = {{}}"));
                    args.push(ident);
                }
                Shown::Text => {
                    parts.push(format!("{name} = \\\"{{}}\\\""));
                    args.push(ident);
                }
            };
            if let Some(sig) = sig {
                for p in sig.params.iter().filter(|p| !p.is_receiver) {
                    let owned_ok = !ensures;
                    if let Some(s) = shown(&p.ty, owned_ok) {
                        push(&p.name, self.local_ident(&p.name), s);
                    }
                }
                if ensures {
                    if let Some(s) = shown(&sig.ret, true) {
                        push("result", self.local_ident("result"), s);
                    }
                }
            }
            if parts.is_empty() {
                (String::new(), args)
            } else {
                (format!(" ({})", parts.join(", ")), args)
            }
        };
        // The clauses are written around a body whose markers are done: the
        // `requires` before it, from the line of the item to that same line.
        let after_body = self.line.get();
        self.set_line(item.span);
        let (before, after): (Vec<_>, Vec<_>) = fun
            .contracts
            .iter()
            .partition(|c| c.kind == ravum_lang_syntax::ast::ContractKind::Requires);
        for (n, c) in before.iter().chain(&after).enumerate() {
            if n == before.len() {
                out.push_str(&self.line_change(item.span, indent));
                self.line.set(after_body);
            }
            let cond = format!(
                "{}{}",
                self.line_change(c.expr.span, indent),
                self.expr(&c.expr, indent + 1)?
            );
            let line = self.line_change(c.expr.span, indent);
            let kind = match c.kind {
                ravum_lang_syntax::ast::ContractKind::Requires => "requires",
                ravum_lang_syntax::ast::ContractKind::Ensures => "ensures",
            };
            let msg = format!("contract violated: {kind} {}", c.text);
            let (fmt, args) = note(c.kind == ravum_lang_syntax::ast::ContractKind::Ensures);
            let args: String = args.iter().map(|a| format!(", {a}")).collect();
            let test = enclose("if !(", &cond, ")");
            let check = format!("{test} {{ {line}panic!(\"{{}}{fmt}\", {msg:?}{args}); }} ");
            match c.kind {
                ravum_lang_syntax::ast::ContractKind::Requires => out.push_str(&check),
                ravum_lang_syntax::ast::ContractKind::Ensures => ensures.push(check),
            }
        }
        if ensures.is_empty() {
            out.push_str(&self.line_change(item.span, indent));
            out.push_str(&body);
        } else {
            let result = self.local_ident("result");
            out.push_str(&format!(
                "let {result}: {ret} = (move || -> {ret} {body})(); "
            ));
            for e in ensures {
                out.push_str(&e);
            }
            out.push_str(&result);
        }
        out.push_str(" }");
        Ok(out)
    }

    pub(super) fn emit_struct(
        &self,
        buf: &mut Buf,
        item: &Item,
        structure: &StructItem,
    ) -> Result<(), CodegenError> {
        self.marker(buf, item.span);
        let entry = self.entry(item.id)?;
        if self.options.dsp.as_ref().is_some_and(|contract| {
            contract.init.is_some()
                && (contract.state.types.contains(&item.id)
                    || contract
                        .migrate
                        .as_ref()
                        .is_some_and(|(_, old)| old.types.contains(&item.id)))
        }) {
            buf.line("#[repr(C)]");
        }
        if !self.has_unheld_param(item.id) {
            buf.line(&self.derive_attribute(item.id));
        }
        let visibility = if item.vis.is_public() { "pub " } else { "" };
        let generics = self.generics(&structure.generics);
        let unmentioned = self.unmentioned_params(item.id);
        let head = format!("{visibility}struct {}{generics}", entry.rust_name);
        if structure.fields.is_empty() {
            match unmentioned {
                Some(params) => buf.line(&format!(
                    "{head} {{ rv_phantom: std::marker::PhantomData<fn() -> {params}> }}"
                )),
                None => buf.line(&format!("{head} {{}}")),
            }
            self.emit_unheld_impls(buf, item.id, &entry.rust_name);
            return Ok(());
        }
        buf.line(&format!("{head} {{"));
        buf.indent += 1;
        for (index, field) in structure.fields.iter().enumerate() {
            let mut ty = self.type_node(&field.ty)?;
            if let Some(params) = unmentioned.as_ref().filter(|_| index == 0) {
                ty = format!("<{ty} as crate::RvUse<{params}>>::Out");
            }
            let field_visibility = if field.vis.is_public() { "pub " } else { "" };
            buf.line(&format!(
                "{field_visibility}{}: {ty},",
                mangle_ident(&field.name.name)
            ));
        }
        buf.indent -= 1;
        buf.line("}");
        self.emit_unheld_impls(buf, item.id, &entry.rust_name);
        Ok(())
    }

    pub(super) fn emit_enum(
        &self,
        buf: &mut Buf,
        item: &Item,
        enumeration: &EnumItem,
    ) -> Result<(), CodegenError> {
        self.marker(buf, item.span);
        let entry = self.entry(item.id)?;
        if !self.has_unheld_param(item.id) {
            buf.line(&self.derive_attribute(item.id));
        }
        let visibility = if item.vis.is_public() { "pub " } else { "" };
        let generics = self.generics(&enumeration.generics);
        // The first payload type mentions the parameters no other one does.
        let mut unmentioned = self.unmentioned_params(item.id);
        let mut mention = |ty: String| match unmentioned.take() {
            Some(params) => format!("<{ty} as crate::RvUse<{params}>>::Out"),
            None => ty,
        };
        buf.line(&format!(
            "{visibility}enum {}{generics} {{",
            entry.rust_name
        ));
        buf.indent += 1;
        for variant in &enumeration.variants {
            let name = mangle_ident(&variant.name.name);
            match &variant.fields {
                VariantDefFields::Unit => buf.line(&format!("{name},")),
                VariantDefFields::Tuple(types) => {
                    let mut rendered = Vec::new();
                    for ty in types {
                        rendered.push(mention(self.type_node(ty)?));
                    }
                    buf.line(&format!("{name}({}),", rendered.join(", ")));
                }
                VariantDefFields::Struct(fields) => {
                    let mut rendered = Vec::new();
                    for field in fields {
                        rendered.push(format!(
                            "{}: {}",
                            mangle_ident(&field.name.name),
                            mention(self.type_node(&field.ty)?)
                        ));
                    }
                    buf.line(&format!("{name} {{ {} }},", rendered.join(", ")));
                }
            }
        }
        if self.needs_phantom_variant(item.id) {
            let params = self.unmentioned_params(item.id).unwrap_or_default();
            buf.line(&format!(
                "RvPhantom(std::convert::Infallible, std::marker::PhantomData<fn() -> {params}>),"
            ));
        }
        buf.indent -= 1;
        buf.line("}");
        self.emit_unheld_impls(buf, item.id, &entry.rust_name);
        Ok(())
    }

    pub(super) fn emit_impl(
        &self,
        buf: &mut Buf,
        implementation: &ImplItem,
    ) -> Result<(), CodegenError> {
        let self_type = self.type_node(&implementation.self_ty)?;
        let generics = self.generics(&implementation.generics);
        buf.line(&format!("impl{generics} {self_type} {{"));
        buf.indent += 1;
        // The checker accepts only functions inside an `impl`
        // (E-RES-IMPL-UNKNOWN); anything else is refused here too.
        if let Some(item) = implementation.non_methods().next() {
            return Err(err(format!(
                "unsupported item inside `impl` (item node {})",
                item.id
            )));
        }
        let owner = self.invariant_owner(implementation);
        for (item, fun) in implementation.methods() {
            let exclusive = fun.params.iter().any(|p| {
                matches!(
                    p.kind,
                    ParamKind::Receiver(ravum_lang_syntax::ast::Receiver::Exclusive)
                )
            });
            match owner {
                Some(def) if exclusive => self.emit_invariant_method(buf, item, fun, def)?,
                _ => self.emit_fn(buf, item, fun)?,
            }
        }
        buf.indent -= 1;
        buf.line("}");
        Ok(())
    }

    /// RFC-INVARIANTS-1 (INV-3): a `&mut self` method of a struct with
    /// invariants. The body becomes a private inner method; the method calls
    /// it with a reborrow of `self` and its arguments, then checks every
    /// invariant before returning (a panic of the body checks nothing).
    fn emit_invariant_method(
        &self,
        buf: &mut Buf,
        item: &Item,
        fun: &FnItem,
        def: NodeId,
    ) -> Result<(), CodegenError> {
        let entry = &self.index.fns[&item.id];
        let inner = format!("rv_inv_body_{}", entry.rust_name.trim_start_matches("r#"));
        self.emit_fn_as(buf, item, fun, Some(&inner))?;
        let mut params = vec!["&mut self".to_string()];
        let mut args = vec!["&mut *self".to_string()];
        for param in &fun.params {
            if let ParamKind::Binding { name, ty, .. } = &param.kind {
                let ident = self.local_ident(&name.name);
                params.push(format!(
                    "{ident}: {}",
                    self.type_node_pos(ty, TypePos::Param)?
                ));
                args.push(ident);
            }
        }
        let ret = self.type_node(&fun.ret)?;
        let vis = if item.vis.is_public() { "pub " } else { "" };
        let generics = self.generics(&fun.generics);
        let checks = self.invariant_checks(def, "self");
        self.marker(buf, item.span);
        buf.line(&format!(
            "{vis}fn {}{generics}({}) -> {ret} {{ let rv_inv_r = Self::{inner}({}); {checks}rv_inv_r }}",
            entry.rust_name,
            params.join(", "),
            args.join(", ")
        ));
        Ok(())
    }

    pub(super) fn emit_const(
        &self,
        buf: &mut Buf,
        item: &Item,
        constant: &ravum_lang_syntax::ast::ConstItem,
    ) -> Result<(), CodegenError> {
        self.marker(buf, item.span);
        let entry = self.entry(item.id)?;
        let visibility = if item.vis.is_public() { "pub " } else { "" };
        let ty = self.type_node(&constant.ty)?;
        let value = match self.facts().consts.get(&item.id) {
            Some(info) => self.const_value(&info.ty, &info.value)?,
            None => self.literal_const_expr(&constant.value)?,
        };
        buf.line(&format!(
            "{visibility}const {}: {ty} = {value};",
            entry.rust_name
        ));
        Ok(())
    }

    /// Whether a value of the item `id` can hold a tuple wider than the arity
    /// up to which `std` implements its traits.
    fn holds_wide_tuple(&self, id: NodeId) -> bool {
        let mut seen = vec![id];
        // Each struct or enum is expanded once. Without this bound a broken
        // visited check loops on recursive types until memory runs out.
        let most_seen = 1 + self.checked.facts.structs.len() + self.checked.facts.enums.len();
        let mut pending = self.member_types(id);
        while let Some(ty) = pending.pop() {
            match ty {
                Type::Tuple(items) if items.len() > 12 => return true,
                Type::Tuple(items) => pending.extend(items),
                Type::Nominal { def, args, .. } => {
                    pending.extend(args);
                    if !seen.contains(def) {
                        seen.push(*def);
                        debug_assert!(seen.len() <= most_seen, "item expanded twice");
                        pending.extend(self.member_types(*def));
                    }
                }
                Type::Array { elem, .. }
                | Type::Vec(elem)
                | Type::Option(elem)
                | Type::Slice(elem) => pending.push(elem),
                Type::Result(a, b) => pending.extend([&**a, &**b]),
                Type::Ref { inner, .. } => pending.push(inner),
                _ => {}
            }
        }
        false
    }

    /// Types of the fields and variant payloads of a struct or enum.
    pub(super) fn member_types(&self, id: NodeId) -> Vec<&Type> {
        let facts = &self.checked.facts;
        let mut types: Vec<&Type> = Vec::new();
        if let Some(info) = facts.structs.get(&id) {
            types.extend(info.fields.iter().map(|f| &f.ty));
        }
        if let Some(info) = facts.enums.get(&id) {
            for variant in &info.variants {
                types.extend(&variant.tuple_types);
                types.extend(variant.fields.iter().map(|f| &f.ty));
            }
        }
        types
    }

    pub(super) fn derive_attribute(&self, id: NodeId) -> String {
        // OWN-6.14: runtime resources implement none of these, and the checker
        // refuses every operation that would need them.
        let mut derives = if ravum_lang_sema::holds_resource(id, self.facts()) {
            Vec::new()
        } else if self.holds_wide_tuple(id) {
            // `std` stops these two at arity 12, the language does not (TYP-4.1).
            // Ravum compares and prints no aggregate (TYP-7.3), so nothing
            // generated needs them.
            vec!["Clone"]
        } else {
            vec!["Debug", "Clone", "PartialEq"]
        };
        let is_copy = self
            .facts()
            .structs
            .get(&id)
            .map(|info| info.is_copy)
            .or_else(|| self.facts().enums.get(&id).map(|info| info.is_copy))
            .unwrap_or(false);
        if is_copy {
            derives.push("Copy");
        }
        format!("#[derive({})]", derives.join(", "))
    }

    pub(super) fn generics(&self, params: &[GenericParam]) -> String {
        if params.is_empty() {
            return String::new();
        }
        let names: Vec<String> = params
            .iter()
            .map(|param| mangle_ident(&param.name.name))
            .collect();
        format!("<{}>", names.join(", "))
    }

    // -- statements and blocks ---------------------------------------------

    pub(super) fn block_text(&self, indent: usize, block: &Block) -> Result<String, CodegenError> {
        let mut buf = Buf::new(indent);
        buf.out.push_str("{\n");
        buf.indent += 1;
        for statement in &block.stmts {
            self.emit_stmt(&mut buf, statement)?;
        }
        if let Some(tail) = &block.tail {
            let text = self.expr(tail, buf.indent)?;
            buf.line(text.trim_start().trim_end_matches('\n'));
        }
        buf.indent -= 1;
        buf.line("}");
        // The caller embeds the block inline (`fn f() {`, `if c {`, `=> {`), so
        // the closing brace must not carry a trailing newline.
        Ok(buf.finish().trim_end_matches('\n').to_string())
    }

    pub(super) fn emit_stmt(&self, buf: &mut Buf, statement: &Stmt) -> Result<(), CodegenError> {
        self.marker(buf, statement.span);
        match &statement.kind {
            StmtKind::Let(declaration) => {
                let pattern = self.pattern(&declaration.pat)?;
                let annotation = match &declaration.ty {
                    Some(ty) => Some(self.type_node(ty)?),
                    None => match self.facts().pat_types.get(&declaration.pat.id) {
                        Some(resolved) if !matches!(resolved, Type::Never | Type::Error) => {
                            Some(self.fmt_type(resolved)?)
                        }
                        _ => None,
                    },
                };
                let suffix = match &annotation {
                    Some(ty) => format!(": {ty}"),
                    None => String::new(),
                };
                match &declaration.init {
                    Some(init) => {
                        let value = self.expr(init, buf.indent)?;
                        buf.line(&format!(
                            "let {pattern}{suffix} = {};",
                            value.trim_end_matches('\n')
                        ));
                    }
                    None => {
                        if annotation.is_none() {
                            return Err(err(format!(
                                "`let` without initializer requires a type annotation (statement node {})",
                                statement.id
                            )));
                        }
                        buf.line(&format!("let {pattern}{suffix};"));
                    }
                }
                Ok(())
            }
            StmtKind::Expr { expr, semi } => {
                let text = self.expr(expr, buf.indent)?;
                let text = text.trim_end_matches('\n');
                let discards = !matches!(
                    self.facts().expr_types.get(&expr.id),
                    None | Some(Type::Unit | Type::Never)
                );
                if *semi && discards {
                    // `if c { 1 } else { 2 };` is only a Rust statement in
                    // parentheses; a place stays a place inside them.
                    buf.line(&enclose("(", text, ");"));
                } else if *semi {
                    buf.line(&format!("{text};"));
                } else {
                    buf.line(text);
                }
                Ok(())
            }
        }
    }

    // -- array-element moves (OWN-5.4 / P0-A.2) ----------------------------

    // -- expressions -------------------------------------------------------
}
