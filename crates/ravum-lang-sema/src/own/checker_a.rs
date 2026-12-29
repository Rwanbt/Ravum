use super::*;

impl<'a> OwnChecker<'a> {
    pub(super) fn new(
        facts: &'a Facts,
        diags: &'a mut DiagnosticBag,
        own: &'a mut OwnFacts,
    ) -> Self {
        OwnChecker {
            facts,
            diags,
            slots: BTreeMap::new(),
            scopes: Vec::new(),
            state: State::default(),
            loans: Vec::new(),
            loan_floor: 0,
            carried: Vec::new(),
            exclusive_place: false,
            next_slot: 0,
            emit: true,
            depth: 0,
            diverged: false,
            loop_stack: Vec::new(),
            static_derefs: Default::default(),
            current_fn: 0,
            user_clones: Default::default(),
            shorthand_fields: Default::default(),
            uses: Default::default(),
            move_depths: Default::default(),
            pending: Vec::new(),
            emitted: 0,
            budget_hit: false,
            too_deep: false,
            call_depth: 0,
            own,
        }
    }

    // ------------------------------------------------------------------
    // Function entry
    // ------------------------------------------------------------------

    pub(super) fn check_fn(&mut self, item: &Item, f: &FnItem) {
        self.current_fn = item.id;
        self.shorthand_fields.clear();
        self.uses = Default::default();
        self.move_depths.clear();
        self.state = State::default();
        self.slots.clear();
        self.scopes.clear();
        self.loans.truncate(self.loan_floor);
        self.next_slot = 0;
        self.emit = true;
        self.depth = 0;
        self.diverged = false;
        self.loop_stack.clear();
        self.emitted = 0;
        self.budget_hit = false;
        self.too_deep = false;
        self.call_depth = 0;
        self.carried.clear();
        self.exclusive_place = false;

        self.push_scope();
        let mut params: Vec<(String, Type)> = Vec::new();
        if let Some(sig) = self.facts.fn_sigs.get(&item.id) {
            for p in &sig.params {
                let name = if p.is_receiver {
                    "self".to_string()
                } else {
                    p.name.clone()
                };
                params.push((name, p.ty.clone()));
            }
        } else {
            // Fact table missing (checker not finished): fall back on the AST.
            for p in &f.params {
                match &p.kind {
                    ParamKind::Binding { name, ty, .. } => {
                        let ty = self
                            .facts
                            .type_nodes
                            .get(&ty.id)
                            .cloned()
                            .unwrap_or(Type::Error);
                        params.push((name.name.clone(), ty));
                    }
                    ParamKind::Receiver(r) => {
                        let ty = match r {
                            Receiver::ByValue => Type::Error,
                            Receiver::Shared => Type::Ref {
                                mutable: false,
                                inner: Box::new(Type::Error),
                            },
                            Receiver::Exclusive => Type::Ref {
                                mutable: true,
                                inner: Box::new(Type::Error),
                            },
                        };
                        params.push(("self".to_string(), ty));
                    }
                }
            }
        }
        for (name, ty) in params {
            let slot = self.declare_slot(&name, ty, false, item.span);
            self.state.slots.insert(slot, SlotState::initialised());
        }

        self.analyze_block(&f.body, true);

        self.pop_scope();
        self.loans.truncate(self.loan_floor);
        self.flush_diagnostics();
    }

    // ------------------------------------------------------------------
    // Scopes and slots
    // ------------------------------------------------------------------

    pub(super) fn push_scope(&mut self) {
        self.scopes.push(Vec::new());
    }

    pub(super) fn pop_scope(&mut self) {
        if let Some(vars) = self.scopes.pop() {
            for (_, slot) in vars {
                self.state.slots.remove(&slot);
                self.slots.remove(&slot);
            }
        }
    }

    pub(super) fn declare_slot(
        &mut self,
        name: &str,
        ty: Type,
        static_ref: bool,
        span: Span,
    ) -> SlotId {
        let id = self.next_slot;
        self.next_slot = self.next_slot.saturating_add(1);
        let binding = self.own.intern_binding(span, name);
        self.slots.insert(
            id,
            SlotInfo {
                name: name.to_string(),
                ty,
                static_ref,
                static_pointee: false,
                decl_span: span,
                binding,
                assign_once: false,
            },
        );
        if let Some(scope) = self.scopes.last_mut() {
            scope.push((name.to_string(), id));
        }
        id
    }

    pub(super) fn lookup(&self, name: &str) -> Option<SlotId> {
        for scope in self.scopes.iter().rev() {
            for (n, slot) in scope.iter().rev() {
                if n == name {
                    return Some(*slot);
                }
            }
        }
        None
    }

    pub(super) fn slot_info(&self, slot: SlotId) -> Option<&SlotInfo> {
        self.slots.get(&slot)
    }

    pub(super) fn expr_type(&self, expr: &Expr) -> Type {
        self.facts
            .expr_types
            .get(&expr.id)
            .cloned()
            .unwrap_or(Type::Error)
    }

    pub(super) fn path_local_slot(&self, path: &crate::syntax::ast::Path) -> Option<SlotId> {
        // Typeck keys a local's resolution by the `Path` node (typeck/expr.rs).
        // A path resolved to anything else (`crate::T` naming a constant while
        // a local `T` is in scope) is not a local. Without a resolution fact, a
        // plain single-segment path is still looked up by name.
        match self.facts.resolutions.get(&path.id) {
            Some(Resolution::Local { name, .. }) => self.lookup(name),
            Some(_) => None,
            None => match (&path.root, path.segments.as_slice()) {
                (crate::syntax::ast::PathRoot::Plain, [segment]) => self.lookup(&segment.name.name),
                _ => None,
            },
        }
    }

    // ------------------------------------------------------------------
    // Block / statement / CFG
    // ------------------------------------------------------------------

    pub(super) fn enter(&mut self, span: Span) -> bool {
        if self.depth >= MAX_DEPTH {
            // Fail closed: what lies below is not analysed, so the function
            // cannot be accepted. Reported once per function, even during a
            // silent fixpoint pass.
            if !self.too_deep {
                self.too_deep = true;
                self.diags.push(Diagnostic::error(
                    E_LIMIT,
                    span,
                    "nesting too deep for ownership analysis; analysis stopped",
                ));
            }
            return false;
        }
        self.depth += 1;
        true
    }

    pub(super) fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    pub(super) fn analyze_block(&mut self, block: &Block, fn_body: bool) {
        if !self.enter(block.span) {
            return;
        }
        self.push_scope();
        self.loans.truncate(self.loan_floor);
        let mut reached = 0;
        for stmt in &block.stmts {
            if self.diverged {
                break;
            }
            self.analyze_stmt(stmt);
            reached += 1;
        }
        if !self.diverged {
            if let Some(tail) = &block.tail {
                self.loans.truncate(self.loan_floor);
                self.eval_value(tail);
                if fn_body && self.is_nonstatic_ref(tail) {
                    self.report_ref_escape(tail.span, "returned");
                }
                if !fn_body && self.may_borrow(tail) {
                    let locals: Vec<SlotId> = self
                        .scopes
                        .last()
                        .map(|scope| scope.iter().map(|(_, slot)| *slot).collect())
                        .unwrap_or_default();
                    self.keep_tail_loans(self.loan_floor, &locals, tail.span);
                }
                self.loans.truncate(self.loan_floor);
            }
        } else {
            // The rest of the block is unreachable, but the backend still emits
            // it: its ownership decisions are recorded like any other.
            self.analyze_dead(|checker| {
                for stmt in &block.stmts[reached..] {
                    checker.diverged = false;
                    checker.analyze_stmt(stmt);
                }
                if let Some(tail) = &block.tail {
                    checker.diverged = false;
                    checker.loans.truncate(checker.loan_floor);
                    checker.eval_value(tail);
                }
            });
        }
        self.pop_scope();
        self.leave();
    }

    /// Record the ownership decisions of unreachable code (RFC-OWN-FACTS-2).
    ///
    /// Code after a `return`, `break` or `continue` has no effect on the
    /// ownership state and reports no diagnostic, but the backend lowers it like
    /// any other code and reads the same facts. `analyze` therefore runs
    /// silently on a scratch copy of the state, and the checker comes back
    /// exactly as it was, still diverged.
    pub(super) fn analyze_dead(&mut self, analyze: impl FnOnce(&mut Self)) {
        let state = self.state.clone();
        let loans = self.loans.clone();
        let loop_stack = self.loop_stack.clone();
        let emit = self.emit;
        self.emit = false;
        self.diverged = false;
        analyze(self);
        self.state = state;
        self.loans = loans;
        self.loop_stack = loop_stack;
        self.emit = emit;
        self.diverged = true;
    }

    pub(super) fn analyze_stmt(&mut self, stmt: &Stmt) {
        if !self.enter(stmt.span) {
            return;
        }
        self.loans.truncate(self.loan_floor);
        match &stmt.kind {
            StmtKind::Let(l) => self.check_let(l, stmt.span),
            StmtKind::Expr { expr, .. } => self.eval_value(expr),
        }
        self.loans.truncate(self.loan_floor);
        self.leave();
    }

    pub(super) fn check_let(&mut self, l: &ravum_lang_syntax::ast::LetStmt, stmt_span: Span) {
        let mut init_static = false;
        let has_init = l.init.is_some();
        // EXPR-5.13: `let _ = e;` never moves a place; a value dies at once.
        if let (PatKind::Wild, Some(init)) = (&l.pat.kind, &l.init) {
            self.eval_compared(init);
            return;
        }
        if let Some(init) = &l.init {
            self.eval_value(init);
            init_static = self.is_static_ref(init);
        }

        if let PatKind::Binding { name, mutable } = &l.pat.kind {
            let ty = self
                .facts
                .pat_types
                .get(&l.pat.id)
                .cloned()
                .or_else(|| l.init.as_ref().map(|e| self.expr_type(e)))
                .unwrap_or(Type::Error);
            let static_ref = ty.is_reference() && init_static;
            let view = l.init.as_ref().is_some_and(|e| self.is_access_view(e));
            if (ty.is_reference() && !static_ref) || view {
                self.report_ref_escape(stmt_span, "stored");
            }
            let slot = self.declare_slot(&name.name, ty, static_ref, l.pat.span);
            if let (Some(init), false, Some(info)) = (&l.init, *mutable, self.slots.get(&slot)) {
                self.uses.flows_to(init, Some(info.binding));
            }
            if !has_init && !*mutable {
                if let Some(info) = self.slots.get_mut(&slot) {
                    info.assign_once = true;
                }
            }
            let st = if has_init {
                SlotState::initialised()
            } else {
                SlotState::default()
            };
            self.state.slots.insert(slot, st);
        }
        // Any other pattern: the type checker refused it ("`let` binds exactly
        // one identifier in Core 1.0", typeck/core.rs), so ownership never
        // runs on it in a check; walked without facts, it declares nothing.
    }

    pub(super) fn collect_pat_bindings(&self, pat: &Pat, nested: bool, out: &mut Vec<PatBinding>) {
        match &pat.kind {
            PatKind::Binding { name, .. } => {
                let ty = self
                    .facts
                    .pat_types
                    .get(&pat.id)
                    .cloned()
                    .unwrap_or(Type::Error);
                out.push(PatBinding {
                    name: name.name.clone(),
                    ty,
                    span: pat.span,
                    nested,
                });
            }
            PatKind::Tuple(items) => {
                for item in items {
                    // Every component of a destructured value is read *out* of
                    // an aggregate (D13 rule 1, projection).
                    self.collect_pat_bindings(item, true, out);
                }
            }
            PatKind::Variant { fields, .. } => match fields {
                ravum_lang_syntax::ast::VariantPatFields::Tuple(items) => {
                    for item in items {
                        self.collect_pat_bindings(item, true, out);
                    }
                }
                ravum_lang_syntax::ast::VariantPatFields::Struct(fields) => {
                    for f in fields {
                        self.collect_pat_bindings(&f.pat, true, out);
                    }
                }
            },
            PatKind::Wild | PatKind::Lit(_) | PatKind::Path(_) => {}
        }
    }

    // ------------------------------------------------------------------
    // Expressions
    // ------------------------------------------------------------------

    /// Analyse a construct that owns statements (block, branch, loop). The
    /// loans active on entry belong to the enclosing expression and stay in
    /// force inside; the construct only ends the temporaries it creates.
    fn nested(&mut self, analyse: impl FnOnce(&mut Self)) {
        let outer = self.loan_floor;
        self.loan_floor = self.loans.len();
        analyse(self);
        self.loans.truncate(self.loan_floor);
        self.loan_floor = outer;
    }

    /// Whether the value of `expr` may borrow from a place (a view, or an
    /// aggregate holding one): a `&'static str` borrows nothing.
    pub(super) fn may_borrow(&self, expr: &Expr) -> bool {
        super::checker_b::holds_reference(&self.expr_type(expr)) && !self.is_static_ref(expr)
    }

    /// The loans taken since `start` back the value leaving a scope: they stay
    /// in force for the enclosing instruction, and none may borrow a value
    /// that dies with the scope.
    fn keep_tail_loans(&mut self, start: usize, locals: &[SlotId], span: Span) {
        let loans = self.loans.get(start..).unwrap_or_default().to_vec();
        if loans.iter().any(|loan| {
            locals.contains(&loan.place.slot) && !loan.place.steps.contains(&Step::Deref)
        }) {
            self.report_ref_escape(span, "returned");
        }
        self.carried.extend(loans);
    }

    /// A construct with a value (block, `if`, `match`): the loans behind that
    /// value outlive the construct.
    fn value_construct(&mut self, expr: &Expr, analyse: impl FnOnce(&mut Self)) {
        let outer = std::mem::take(&mut self.carried);
        self.nested(analyse);
        let carried = std::mem::replace(&mut self.carried, outer);
        if self.may_borrow(expr) {
            self.loans.extend(carried);
        }
    }

    /// Release the loans taken since `start` when the value of `expr` borrows
    /// nothing.
    fn end_loans_unless_borrowed(&mut self, expr: &Expr, start: usize) {
        if !self.may_borrow(expr) {
            self.loans.truncate(start.max(self.loan_floor));
        }
    }

    pub(super) fn eval_value(&mut self, expr: &Expr) {
        if !self.enter(expr.span) {
            return;
        }
        match &expr.kind {
            ExprKind::Unit
            | ExprKind::Int { .. }
            | ExprKind::Float { .. }
            | ExprKind::Bool(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_) => {}
            ExprKind::SelfValue | ExprKind::Path(_) => {
                if let Some(place) = self.eval_place_expr(expr) {
                    self.consume_place(&place, expr.span, expr.id);
                }
            }
            ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } => {
                if let Some(place) = self.eval_place_expr(expr) {
                    self.consume_place(&place, expr.span, expr.id);
                } else {
                    let base_ty = self.expr_type(base);
                    let start = self.loans.len();
                    self.eval_value(base);
                    self.consume_temporary(expr);
                    if base_ty.is_reference() && !self.expr_type(expr).is_error_or_copy(self.facts)
                    {
                        // Moving a field/index out of a borrowed temporary.
                        self.report_move_borrowed(expr.span);
                    }
                    self.end_loans_unless_borrowed(expr, start);
                }
            }
            ExprKind::Index { base, index } => {
                if let Some(place) = self.eval_place_expr(expr) {
                    self.consume_place(&place, expr.span, expr.id);
                } else {
                    let base_ty = self.expr_type(base);
                    let start = self.loans.len();
                    self.eval_value(base);
                    self.eval_value(index);
                    self.consume_temporary(expr);
                    if base_ty.is_reference() {
                        if !self.expr_type(expr).is_error_or_copy(self.facts) {
                            self.report_move_borrowed(expr.span);
                        }
                    } else if matches!(base_ty, Type::Vec(_))
                        && !self.expr_type(expr).is_error_or_copy(self.facts)
                    {
                        self.report_move_indexed(expr.span);
                    }
                    self.end_loans_unless_borrowed(expr, start);
                }
            }
            ExprKind::Unary { op, expr: inner } => match op {
                UnOp::Ref => self.eval_borrow(inner, false, expr.span),
                UnOp::RefMut => self.eval_borrow(inner, true, expr.span),
                UnOp::Deref => {
                    if let ExprKind::Path(path) = &inner.kind {
                        if self
                            .path_local_slot(path)
                            .and_then(|slot| self.slot_info(slot))
                            .is_some_and(|info| info.static_pointee)
                        {
                            self.static_derefs.insert(expr.id);
                        }
                    }
                    if let Some(place) = self.eval_place_expr(expr) {
                        self.consume_place(&place, expr.span, expr.id);
                    } else {
                        let inner_ty = self.expr_type(inner);
                        let start = self.loans.len();
                        self.eval_value(inner);
                        self.consume_temporary(expr);
                        if inner_ty.is_reference()
                            && !self.expr_type(expr).is_error_or_copy(self.facts)
                        {
                            self.report_move_borrowed(expr.span);
                        }
                        self.end_loans_unless_borrowed(expr, start);
                    }
                }
                UnOp::Neg | UnOp::Not => self.eval_value(inner),
            },
            ExprKind::Binary {
                op: BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge,
                lhs,
                rhs,
            } => {
                // A comparison reads its operands (TYP-7.3: text is compared
                // through a `&str` view); it never moves a `String`. Both
                // operands stay borrowed until the comparison is done.
                let start = self.loans.len();
                self.eval_compared(lhs);
                self.eval_compared(rhs);
                self.loans.truncate(start);
            }
            ExprKind::Binary { op, lhs, rhs } => {
                self.eval_value(lhs);
                if matches!(op, BinOp::And | BinOp::Or) {
                    let after_lhs = self.state.clone();
                    let lhs_diverged = self.diverged;
                    self.eval_value(rhs);
                    // `diverged` stays set once raised, so a diverging left
                    // operand always takes the first branch.
                    if self.diverged {
                        self.state = after_lhs;
                        self.diverged = lhs_diverged;
                    } else {
                        self.state = join(&after_lhs, &self.state);
                    }
                } else {
                    self.eval_value(rhs);
                }
            }
            ExprKind::Assign { target, value } => {
                self.eval_value(value);
                let target_ty = self.expr_type(target);
                if (target_ty.is_reference() || super::checker_b::holds_nested_ref(&target_ty))
                    && self.is_nonstatic_ref(value)
                {
                    self.report_ref_escape(value.span, "stored");
                }
                if let Some(place) = self.eval_place_for(target, true) {
                    self.write_place(&place, target.span, target.id);
                }
            }
            ExprKind::AssignOp { target, value, .. } => {
                let place = self.eval_place_for(target, true);
                if let Some(p) = &place {
                    self.read_place(p, target.span, target.id);
                }
                self.eval_value(value);
                if let Some(p) = place {
                    self.write_place(&p, target.span, target.id);
                }
            }
            ExprKind::Cast { expr: inner, .. } => self.eval_value(inner),
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => self.value_construct(expr, |c| {
                c.eval_if(cond, then_block, else_branch.as_deref())
            }),
            ExprKind::Match { scrutinee, arms } => {
                let result_borrows = self.may_borrow(expr);
                self.value_construct(expr, |c| c.eval_match(scrutinee, arms, result_borrows))
            }
            ExprKind::While { cond, body } => self.nested(|c| c.eval_while(cond, body)),
            ExprKind::Loop { body } => self.nested(|c| c.eval_loop(body)),
            ExprKind::For { pat, iter, body } => self.nested(|c| c.eval_for(pat, iter, body)),
            ExprKind::Block(block) | ExprKind::Unsafe(block) => {
                self.value_construct(expr, |c| c.analyze_block(block, false))
            }
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                for item in items {
                    self.eval_value(item);
                    if self.is_nonstatic_ref(item) {
                        self.report_ref_escape(item.span, "stored");
                    }
                }
            }
            ExprKind::ArrayRepeat { value, len } => {
                let ty = self.expr_type(value);
                if !ty.is_error_or_copy(self.facts) {
                    self.emit_diag(
                        E_NOT_COPY,
                        value.span,
                        "array repetition of a value that moves".to_string(),
                        vec![(
                            "the value would be duplicated; it must be `Copy`".to_string(),
                            None,
                        )],
                    );
                    if let Some(place) = self.eval_place_expr(value) {
                        self.read_place(&place, value.span, value.id);
                    } else {
                        self.eval_value(value);
                    }
                } else {
                    self.eval_value(value);
                }
                self.eval_value(len);
            }
            ExprKind::StructLit { fields, .. } => {
                for field in fields {
                    if field.name.span == field.value.span {
                        let span = field.value.span;
                        self.shorthand_fields.insert((span.start, span.end));
                    }
                    self.eval_value(&field.value);
                    if self.is_nonstatic_ref(&field.value) {
                        self.report_ref_escape(field.value.span, "stored");
                    }
                }
            }
            ExprKind::Range { start, end, .. } => {
                // A range reaching this pass is a closed `for` clause (typeck refuses
                // the open and inclusive forms); visit whichever bounds are present.
                for bound in start.iter().chain(end.iter()) {
                    self.eval_value(bound);
                }
            }
            ExprKind::Await(inner) => {
                // `.await` consumes its future (a `Future<T>` is never `Copy`).
                self.eval_value(inner);
            }
            ExprKind::Try(inner) => {
                // `?` may leave the function on the error path; the normal path
                // simply continues with the payload.
                self.eval_value(inner);
            }
            ExprKind::Call { callee, args } => {
                if !matches!(callee.kind, ExprKind::Path(_)) {
                    self.eval_value(callee);
                }
                self.eval_call(expr, args);
            }
            ExprKind::MethodCall {
                receiver,
                method,
                args,
            } => {
                let _ = method;
                self.eval_method_call(expr, receiver, args);
            }
            ExprKind::Return(value) => {
                if let Some(value) = value {
                    self.eval_value(value);
                    if self.is_nonstatic_ref(value) {
                        self.report_ref_escape(value.span, "returned");
                    }
                }
                self.diverged = true;
            }
            ExprKind::Break => {
                let st = self.state.clone();
                if let Some(ctx) = self.loop_stack.last_mut() {
                    ctx.breaks.push(st);
                }
                self.diverged = true;
            }
            ExprKind::Continue => {
                let st = self.state.clone();
                if let Some(ctx) = self.loop_stack.last_mut() {
                    ctx.continues.push(st);
                }
                self.diverged = true;
            }
        }
        self.leave();
    }

    /// An operand of a comparison.
    fn eval_compared(&mut self, operand: &Expr) {
        let place_like = matches!(
            operand.kind,
            ExprKind::SelfValue
                | ExprKind::Path(_)
                | ExprKind::Field { .. }
                | ExprKind::TupleIndex { .. }
                | ExprKind::Index { .. }
                | ExprKind::Unary {
                    op: UnOp::Deref,
                    ..
                }
        );
        if place_like {
            if let Some(place) = self.eval_place_expr(operand) {
                self.eval_compared_place(place, operand.span, operand.id);
                return;
            }
        }
        self.eval_value(operand);
    }

    /// An operand of a comparison: a place is read, not consumed, and stays
    /// borrowed while the other operand is evaluated.
    fn eval_compared_place(&mut self, place: Place, span: Span, node: NodeId) {
        self.read_place(&place, span, node);
        let mut place = place;
        self.auto_deref(&mut place);
        if !self.place_type(&place).is_error_or_copy(self.facts) {
            self.loans.push(Loan {
                place,
                mutable: false,
                span,
            });
        }
    }

    pub(super) fn eval_borrow(&mut self, operand: &Expr, mutable: bool, span: Span) {
        if let Some(place) = self.eval_place_for(operand, mutable) {
            self.borrow_place(&place, span, mutable, operand.id);
        } else {
            // Borrow of a temporary rvalue: allowed, dies with the instruction.
            self.eval_value(operand);
        }
    }

    /// The place `expr`, for an exclusive use (write, `&mut`) or a shared one.
    pub(super) fn eval_place_for(&mut self, expr: &Expr, exclusive: bool) -> Option<Place> {
        let outer = std::mem::replace(&mut self.exclusive_place, exclusive);
        let place = self.eval_place_expr(expr);
        self.exclusive_place = outer;
        place
    }

    /// Evaluate an index while the indexed base is borrowed (OWN-3.11). A
    /// `Vec` element that is written or borrowed exclusively borrows the whole
    /// `Vec` exclusively before the index runs.
    fn eval_index(&mut self, base: Place, index: &Expr) {
        let exclusive = self.exclusive_place && matches!(self.place_type(&base), Type::Vec(_));
        let start = self.loans.len();
        if self.place_type(&base) != Type::Error {
            self.loans.push(Loan {
                place: base,
                mutable: exclusive,
                span: index.span,
            });
        }
        let outer = std::mem::replace(&mut self.exclusive_place, false);
        self.eval_value(index);
        self.exclusive_place = outer;
        self.loans.truncate(start);
    }

    /// Evaluate an expression as a place without consuming it.
    pub(super) fn eval_place_expr(&mut self, expr: &Expr) -> Option<Place> {
        if !self.enter(expr.span) {
            return None;
        }
        let result = match &expr.kind {
            ExprKind::SelfValue | ExprKind::Path(_) => {
                let slot = match &expr.kind {
                    ExprKind::Path(path) => self.path_local_slot(path),
                    _ => self.lookup("self"),
                };
                // RFC-OWN-FACTS-2 step C4: the scope lookup above is the only
                // place where a path becomes a binding; publish its outcome.
                if let Some(info) = slot.and_then(|slot| self.slot_info(slot)) {
                    let binding = info.binding;
                    self.own.binding_identity.insert(expr.id, binding);
                }
                slot.map(|slot| Place {
                    slot,
                    steps: Vec::new(),
                })
            }
            ExprKind::Field { base, name } => {
                if let Some(mut place) = self.eval_place_expr(base) {
                    self.auto_deref(&mut place);
                    place.steps.push(Step::Field(name.name.clone()));
                    Some(place)
                } else {
                    None
                }
            }
            ExprKind::TupleIndex { base, index } => {
                if let Some(mut place) = self.eval_place_expr(base) {
                    self.auto_deref(&mut place);
                    place.steps.push(Step::Tuple(*index));
                    Some(place)
                } else {
                    None
                }
            }
            ExprKind::Index { base, index } => {
                if let Some(mut place) = self.eval_place_expr(base) {
                    self.auto_deref(&mut place);
                    self.eval_index(place.clone(), index);
                    let key = match &index.kind {
                        ExprKind::Int { value, .. } => IndexKey::Lit(*value),
                        _ => IndexKey::Opaque,
                    };
                    place.steps.push(Step::Index(key));
                    Some(place)
                } else {
                    None
                }
            }
            ExprKind::Unary {
                op: UnOp::Deref,
                expr: inner,
            } => {
                if let Some(mut place) = self.eval_place_expr(inner) {
                    place.steps.push(Step::Deref);
                    Some(place)
                } else {
                    None
                }
            }
            _ => None,
        };
        self.leave();
        result
    }

    pub(super) fn auto_deref(&self, place: &mut Place) {
        let mut guard = 0;
        while self.place_type(place).is_reference() && guard < 16 {
            place.steps.push(Step::Deref);
            guard += 1;
        }
    }

    pub(super) fn eval_if(&mut self, cond: &Expr, then_block: &Block, else_branch: Option<&Expr>) {
        self.eval_value(cond);
        // Condition borrows/temporaries end before the branches execute; branch
        // statements are distinct instructions.
        self.loans.truncate(self.loan_floor);
        let after_cond = self.state.clone();
        let cond_diverged = self.diverged;

        let mut states: Vec<State> = Vec::new();
        self.state = after_cond.clone();
        self.diverged = cond_diverged;
        if !self.diverged {
            self.analyze_block(then_block, false);
        } else {
            self.analyze_dead(|checker| checker.analyze_block(then_block, false));
        }
        if !self.diverged {
            states.push(self.state.clone());
        }

        self.state = after_cond.clone();
        self.diverged = cond_diverged;
        if let Some(branch) = else_branch {
            if !self.diverged {
                let start = self.loans.len();
                self.eval_value(branch);
                if self.may_borrow(branch) {
                    self.keep_tail_loans(start, &[], branch.span);
                }
            } else {
                self.analyze_dead(|checker| checker.eval_value(branch));
            }
        }
        if !self.diverged {
            states.push(self.state.clone());
        }

        match join_all(&states) {
            Some(st) => {
                self.state = st;
                self.diverged = false;
            }
            None => {
                self.state = after_cond;
                self.diverged = true;
            }
        }
    }

    pub(super) fn eval_match(&mut self, scrutinee: &Expr, arms: &[MatchArm], result_borrows: bool) {
        // OWN-6.8 / P1: a match on a reference keeps the borrowed place on
        // loan for the whole match, so the arms cannot write or move it (nor
        // use it at all, for `&mut`) except through their bindings.
        let start = self.loans.len();
        let held = if self.facts.ref_matches.contains(&scrutinee.id) {
            self.ref_match_loan(scrutinee)
        } else {
            self.eval_value(scrutinee);
            None
        };
        // The scrutinee is consumed; loans it created expire before the arms so
        // that a subsequent `match v.pop() { ... v.push(..) }` stays accepted.
        // A view bound by a pattern keeps them for the whole `match`.
        let viewed = if held.is_none() && self.may_borrow(scrutinee) && arms_bind(arms) {
            self.loans.get(start..).unwrap_or_default().to_vec()
        } else {
            Vec::new()
        };
        self.loans.truncate(self.loan_floor);
        let saved_floor = self.loan_floor;
        if let Some(loan) = held {
            if result_borrows {
                self.carried.push(loan.clone());
            }
            self.loans.push(loan);
            self.loan_floor = self.loans.len();
        }
        if !viewed.is_empty() {
            if result_borrows {
                self.carried.extend(viewed.iter().cloned());
            }
            self.loans.extend(viewed);
            self.loan_floor = self.loans.len();
        }
        self.eval_match_arms(scrutinee, arms);
        self.loans.truncate(saved_floor);
        self.loan_floor = saved_floor;
    }

    /// Evaluate the scrutinee of a match on a reference and return the loan
    /// the arms hold: on `x` for `&x` / `&mut x`, on the reference variable
    /// itself for `n` with `n: &T` / `&mut T`. Other forms (a call returning
    /// a reference) borrow a temporary, which nothing else can name.
    pub(super) fn ref_match_loan(&mut self, scrutinee: &Expr) -> Option<Loan> {
        match &scrutinee.kind {
            ExprKind::Unary {
                op: op @ (UnOp::Ref | UnOp::RefMut),
                expr: inner,
            } => {
                let mutable = matches!(op, UnOp::RefMut);
                match self.eval_place_for(inner, mutable) {
                    Some(place) => {
                        self.borrow_place(&place, scrutinee.span, mutable, inner.id);
                        Some(Loan {
                            place,
                            mutable,
                            span: scrutinee.span,
                        })
                    }
                    None => {
                        self.eval_value(inner);
                        None
                    }
                }
            }
            ExprKind::Path(_) | ExprKind::SelfValue | ExprKind::Field { .. } => {
                let mutable = matches!(self.expr_type(scrutinee), Type::Ref { mutable: true, .. });
                match self.eval_place_expr(scrutinee) {
                    Some(place) => {
                        self.read_place(&place, scrutinee.span, scrutinee.id);
                        Some(Loan {
                            place,
                            mutable,
                            span: scrutinee.span,
                        })
                    }
                    None => {
                        self.eval_value(scrutinee);
                        None
                    }
                }
            }
            // `match m.get(&k)` / `m.get_mut(&k)` (STD-20.3): the map stays
            // borrowed (shared / exclusive) while the arms hold the view.
            ExprKind::MethodCall { receiver, .. } => {
                let mutable = matches!(
                    self.facts.methods.get(&scrutinee.id),
                    Some(MethodTarget::Builtin { path, .. }) if crate::builtins::is_exclusive_view_method(path)
                );
                self.eval_value(scrutinee);
                let base = match &receiver.kind {
                    ExprKind::Unary {
                        op: UnOp::Ref | UnOp::RefMut,
                        expr: inner,
                    } => inner,
                    _ => receiver,
                };
                self.eval_place_expr(base).map(|place| Loan {
                    place,
                    mutable,
                    span: scrutinee.span,
                })
            }
            _ => {
                self.eval_value(scrutinee);
                None
            }
        }
    }

    fn eval_match_arms(&mut self, scrutinee: &Expr, arms: &[MatchArm]) {
        let base = self.state.clone();
        let base_diverged = self.diverged;

        let mut states: Vec<State> = Vec::new();
        for arm in arms {
            self.state = base.clone();
            self.diverged = base_diverged;
            if self.diverged {
                self.analyze_dead(|checker| {
                    checker.push_scope();
                    checker.declare_arm_bindings(arm, scrutinee);
                    checker.eval_value(&arm.body);
                    checker.pop_scope();
                });
                continue;
            }
            self.push_scope();
            let arm_slots = self.declare_arm_bindings(arm, scrutinee);
            let start = self.loans.len();
            self.eval_value(&arm.body);
            if self.may_borrow(&arm.body) {
                self.keep_tail_loans(start, &arm_slots, arm.body.span);
            }
            if !self.diverged {
                let mut st = self.state.clone();
                for slot in &arm_slots {
                    drop_slot(&mut st, *slot);
                }
                states.push(st);
            }
            self.pop_scope();
        }

        match join_all(&states) {
            Some(st) => {
                self.state = st;
                self.diverged = false;
            }
            None => {
                self.state = base;
                self.diverged = true;
            }
        }
    }

    /// Declare the bindings of a `match` arm, initialised, in the current scope.
    fn declare_arm_bindings(&mut self, arm: &MatchArm, scrutinee: &Expr) -> Vec<SlotId> {
        let mut bindings: Vec<PatBinding> = Vec::new();
        self.collect_pat_bindings(&arm.pat, false, &mut bindings);
        let mut arm_slots: Vec<SlotId> = Vec::new();
        for b in bindings {
            // An arm binding of type `&str` either copies the scrutinee
            // (top-level pattern: its own provenance decides) or reads a
            // payload out of it (nested: static by rule 2).
            let static_ref = is_borrowed_text(&b.ty) && (b.nested || self.is_static_ref(scrutinee));
            // OWN-6.8: under a match on a reference, a binding is a bounded
            // borrow of the scrutinee's part, valid for the arm only.
            let bounded = self.facts.ref_matches.contains(&scrutinee.id);
            if b.ty.is_reference() && !static_ref && !bounded {
                self.report_ref_escape(b.span, "stored");
            }
            // L-OWN-020-2: a bounded `&&str` binding reads a text out of the
            // matched value: a payload (nested, static by rule 2), or the
            // whole referent, static when it is itself static.
            let static_pointee = bounded
                && matches!(&b.ty, Type::Ref { inner, .. } if is_borrowed_text(inner))
                && (b.nested
                    || matches!(&scrutinee.kind, ExprKind::Unary {
                        op: UnOp::Ref | UnOp::RefMut,
                        expr,
                    } if self.is_static_ref(expr)));
            let slot = self.declare_slot(&b.name, b.ty, static_ref, b.span);
            if static_pointee {
                if let Some(info) = self.slots.get_mut(&slot) {
                    info.static_pointee = true;
                }
            }
            arm_slots.push(slot);
            self.state.slots.insert(slot, SlotState::initialised());
        }
        arm_slots
    }

    pub(super) fn eval_while(&mut self, cond: &Expr, body: &Block) {
        let saved_emit = self.emit;
        let pre = self.state.clone();
        let mut entry = pre.clone();
        let mut iterations = 0;
        loop {
            self.emit = false;
            self.state = entry.clone();
            self.diverged = false;
            self.loans.truncate(self.loan_floor);
            self.eval_value(cond);
            self.loans.truncate(self.loan_floor);
            let cond_diverged = self.diverged;
            self.loop_stack.push(LoopCtx::default());
            if !cond_diverged {
                self.analyze_block(body, false);
            }
            let ctx = self.loop_stack.pop().unwrap_or_default();
            let mut next = entry.clone();
            if !self.diverged {
                next = join(&next, &self.state);
            }
            for c in &ctx.continues {
                next = join(&next, c);
            }
            iterations += 1;
            let stable = next == entry;
            entry = next;
            if stable || iterations >= MAX_FIXPOINT {
                break;
            }
        }

        // Final pass: emit diagnostics from the stabilised header state.
        self.emit = saved_emit;
        self.state = entry;
        self.diverged = false;
        self.loans.truncate(self.loan_floor);
        self.eval_value(cond);
        self.loans.truncate(self.loan_floor);
        let cond_diverged = self.diverged;
        let after_cond = self.state.clone();
        self.loop_stack.push(LoopCtx::default());
        if !cond_diverged {
            self.analyze_block(body, false);
        } else {
            self.analyze_dead(|checker| checker.analyze_block(body, false));
        }
        let ctx = self.loop_stack.pop().unwrap_or_default();

        // Exit: either the (at least one) condition evaluation fails, or a
        // `break` was taken. The failing-condition state comes from the
        // stabilised header, not from the body exit.
        // A diverging condition sends the body through `analyze_dead`, which
        // discards its `break`s: there is no exit at all, and nothing to join.
        let exit: Option<State> = if cond_diverged {
            None
        } else {
            Some(after_cond)
        }
        .map(|exit| ctx.breaks.iter().fold(exit, |acc, b| join(&acc, b)));
        match exit {
            Some(st) => {
                self.state = st;
                self.diverged = false;
            }
            None => {
                self.diverged = true;
            }
        }
    }

    pub(super) fn eval_loop(&mut self, body: &Block) {
        let saved_emit = self.emit;
        let pre = self.state.clone();
        let mut entry = pre.clone();
        let mut iterations = 0;
        loop {
            self.emit = false;
            self.state = entry.clone();
            self.diverged = false;
            self.loans.truncate(self.loan_floor);
            self.loop_stack.push(LoopCtx::default());
            self.analyze_block(body, false);
            let ctx = self.loop_stack.pop().unwrap_or_default();
            let mut next = entry.clone();
            if !self.diverged {
                next = join(&next, &self.state);
            }
            for c in &ctx.continues {
                next = join(&next, c);
            }
            iterations += 1;
            let stable = next == entry;
            entry = next;
            if stable || iterations >= MAX_FIXPOINT {
                break;
            }
        }

        self.emit = saved_emit;
        self.state = entry;
        self.diverged = false;
        self.loans.truncate(self.loan_floor);
        self.loop_stack.push(LoopCtx::default());
        self.analyze_block(body, false);
        let ctx = self.loop_stack.pop().unwrap_or_default();

        // `loop` always executes its body at least once; the only normal exit is
        // `break`.
        let mut exit: Option<State> = None;
        for b in &ctx.breaks {
            exit = Some(match exit {
                Some(e) => join(&e, b),
                None => b.clone(),
            });
        }
        match exit {
            Some(st) => {
                self.state = st;
                self.diverged = false;
            }
            None => {
                self.diverged = true;
            }
        }
    }
}

/// Whether any arm pattern names a part of the scrutinee.
fn arms_bind(arms: &[MatchArm]) -> bool {
    fn binds(pat: &Pat) -> bool {
        match &pat.kind {
            PatKind::Binding { .. } => true,
            PatKind::Tuple(items) => items.iter().any(binds),
            PatKind::Variant { fields, .. } => match fields {
                ravum_lang_syntax::ast::VariantPatFields::Tuple(items) => items.iter().any(binds),
                ravum_lang_syntax::ast::VariantPatFields::Struct(fields) => {
                    fields.iter().any(|field| binds(&field.pat))
                }
            },
            PatKind::Wild | PatKind::Lit(_) | PatKind::Path(_) => false,
        }
    }
    arms.iter().any(|arm| binds(&arm.pat))
}
