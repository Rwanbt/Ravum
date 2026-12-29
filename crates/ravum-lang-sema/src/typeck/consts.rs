use super::*;

impl<'p, 'w, 'f> TypeChecker<'p, 'w, 'f> {
    pub(super) fn check_const(&mut self, module: ModuleId, item: NodeId, c: &ConstItem) {
        self.module = module;
        self.generics.clear();
        self.self_ty = None;
        self.fn_ret = Type::Unit;
        self.current_fn = None;
        self.scopes.clear();
        self.push_scope();
        self.in_const = true;
        let declared = self
            .facts
            .type_nodes
            .get(&c.ty.id)
            .cloned()
            .unwrap_or_else(|| self.resolve_type(&c.ty));
        // G-5.11 / TYP-1.6: a constant of type `!` is not constructible.
        if crate::types::contains_never(&declared) {
            self.error(
                "E-TYP-MISMATCH",
                c.ty.span,
                "the never type (`!`) is not a valid constant type in Core 1.0".to_string(),
            );
        }
        let (value_ty, value) = self.check_const_expr(&c.value, Some(&declared));
        if !Self::compatible(&value_ty, &declared) {
            self.error(
                "E-TYP-MISMATCH",
                c.value.span,
                format!("constant value has type `{value_ty}`, declared `{declared}`"),
            );
        }
        if let Some(value) = value {
            let rust_path = self
                .facts
                .item_paths
                .get(&item)
                .cloned()
                .unwrap_or_else(|| {
                    let module_path = self.world.modules[module].path.clone();
                    resolve::join_path(&module_path, &resolve::rust_ident(&c.name.name))
                });
            self.facts.consts.insert(
                item,
                ConstInfo {
                    item,
                    rust_path,
                    name: c.name.name.clone(),
                    ty: declared,
                    value,
                },
            );
        }
        self.in_const = false;
        self.pop_scope();
    }

    pub(super) fn check_const_expr(
        &mut self,
        expr: &Expr,
        expected: Option<&Type>,
    ) -> (Type, Option<ConstValue>) {
        let (ty, value) = match &expr.kind {
            ExprKind::Int { value, suffix } => {
                let ty = self.check_int_literal(expr, *value, *suffix, expected);
                let value = if ty.is_int() && int_value_fits(*value, &ty) {
                    Some(ConstValue::Int(int_literal_to_i128(*value, &ty)))
                } else {
                    None
                };
                (ty, value)
            }
            ExprKind::Bool(value) => (Type::Bool, Some(ConstValue::Bool(*value))),
            ExprKind::Char(value) => (Type::Char, Some(ConstValue::Char(*value))),
            ExprKind::Str(value) => (Type::str_ref(), Some(ConstValue::Str(value.clone()))),
            ExprKind::Float { text, suffix } => {
                let ty = self.check_float_literal(expr, text, *suffix, expected);
                self.error(
                    "E-RES-CONST-NOT-CONST",
                    expr.span,
                    "floating-point constants are not representable in Core 1.0 facts".to_string(),
                );
                (ty, None)
            }
            ExprKind::Unary { op, expr: operand } => match op {
                UnOp::Neg => {
                    // TYP-13.2 / G-6.37: `const MIN: i8 = -128;` is valid even
                    // though the positive magnitude 128 does not fit `i8`.
                    // Recursing first range-checked `128` and then reported a
                    // spurious E-RES-CONST-NOT-CONST ("not a constant"), while
                    // the same expression was accepted in a `let` (`check_unary`
                    // handles the sign before checking the magnitude).
                    if let ExprKind::Int { value, suffix } = &operand.kind {
                        let ty = match suffix {
                            Some(suffix) => int_type(*suffix),
                            None => match expected {
                                Some(t) if t.is_int() => t.clone(),
                                _ => Type::I32,
                            },
                        };
                        self.facts.expr_types.insert(operand.id, ty.clone());
                        if !ty.is_signed_int() {
                            self.error(
                                "E-TYP-MISMATCH",
                                expr.span,
                                format!("cannot negate a value of type `{ty}`"),
                            );
                            return (ty, None);
                        }
                        let (min_magnitude, _, _) = int_bounds(&ty);
                        if *value > min_magnitude {
                            self.error(
                                "E-TYP-LITERAL-RANGE",
                                operand.span,
                                format!("integer literal `-{value}` does not fit in `{ty}`"),
                            );
                            return (ty, None);
                        }
                        let magnitude = *value;
                        let negated = if magnitude == 1u128 << 127 {
                            i128::MIN
                        } else {
                            -(magnitude as i128)
                        };
                        return (ty, Some(ConstValue::Int(negated)));
                    }
                    let (operand_ty, operand_value) = self.check_const_expr(operand, expected);
                    match operand_value {
                        // TYP-7.2: whatever the value, even zero.
                        Some(ConstValue::Int(_)) if !operand_ty.is_signed_int() => {
                            self.error(
                                "E-TYP-MISMATCH",
                                expr.span,
                                format!("cannot negate a value of type `{operand_ty}`"),
                            );
                            (operand_ty, None)
                        }
                        Some(ConstValue::Int(v)) => {
                            // An integer value always comes with an integer type.
                            let ty = operand_ty.clone();
                            match v.checked_neg() {
                                Some(neg) if int_i128_fits(neg, &ty) => {
                                    (ty, Some(ConstValue::Int(neg)))
                                }
                                _ => {
                                    self.error(
                                        "E-TYP-CONST",
                                        expr.span,
                                        "constant overflow".to_string(),
                                    );
                                    (ty, None)
                                }
                            }
                        }
                        _ => {
                            self.error(
                                "E-RES-CONST-NOT-CONST",
                                expr.span,
                                "unary minus requires an integer constant".to_string(),
                            );
                            (operand_ty, None)
                        }
                    }
                }
                UnOp::Not => {
                    let (ty, value) = self.check_const_expr(operand, expected);
                    let out = match value {
                        Some(ConstValue::Bool(v)) => Some(ConstValue::Bool(!v)),
                        // The complement within the width of the type.
                        Some(ConstValue::Int(v)) => Some(ConstValue::Int(truncate_int(!v, &ty))),
                        Some(ConstValue::Char(_) | ConstValue::Str(_)) => {
                            self.error(
                                "E-TYP-MISMATCH",
                                expr.span,
                                format!("cannot apply `!` to a value of type `{ty}`"),
                            );
                            None
                        }
                        None => None,
                    };
                    (ty, out)
                }
                _ => {
                    // G-5.11 (MUST): `const_expr` has no variable, no call, no
                    // field access, no index, no `?`, no block; those forms are
                    // `E-TYP-CONST`. `E-RES-CONST-NOT-CONST` is reserved for a
                    // value the checker's facts cannot represent (e.g. a float).
                    self.error(
                        "E-TYP-CONST",
                        expr.span,
                        "references are not constant expressions".to_string(),
                    );
                    (Type::Error, None)
                }
            },
            ExprKind::Binary { op, lhs, rhs } => {
                let (l_ty, l_val) = self.check_const_expr(lhs, expected);
                let (r_ty, r_val) = self.check_const_expr(rhs, Some(&l_ty));
                if matches!(l_ty, Type::Error) || matches!(r_ty, Type::Error) {
                    (Type::Error, None)
                } else {
                    // The operand rules of an expression apply unchanged: an
                    // ill-typed constant used to be accepted with no value and
                    // failed in code generation.
                    let result = self.binary_result_type(expr, *op, l_ty.clone(), r_ty, rhs);
                    if matches!(result, Type::Error) {
                        (Type::Error, None)
                    } else {
                        self.const_binary(expr, *op, &l_ty, l_val, r_val)
                    }
                }
            }
            ExprKind::Cast { expr: operand, ty } => {
                let (source_ty, source_val) = self.check_const_expr(operand, None);
                let target = self.resolve_type(ty);
                if !cast_allowed(&source_ty, &target) {
                    self.error(
                        "E-TYP-CAST",
                        operand.span,
                        format!("cast from `{source_ty}` to `{target}` is not allowed in Core 1.0"),
                    );
                    return (Type::Error, None);
                }
                let value = source_val.and_then(|v| cast_const_value(v, &source_ty, &target));
                (target, value)
            }
            ExprKind::Block(_) => {
                // G-5.11 (MUST): a block is not a `const_expr`.
                self.error(
                    "E-TYP-CONST",
                    expr.span,
                    "blocks are not constant expressions".to_string(),
                );
                (Type::Error, None)
            }
            _ => {
                // G-5.11 / G-5.13 (MUST): variable, call, field, index, `?` and
                // a reference to another `const` are `E-TYP-CONST`.
                self.error(
                    "E-TYP-CONST",
                    expr.span,
                    "this expression is not allowed in a constant".to_string(),
                );
                (Type::Error, None)
            }
        };
        self.record_expr_type(expr.id, &ty);
        (ty, value)
    }

    pub(super) fn const_binary(
        &mut self,
        expr: &Expr,
        op: ast::BinOp,
        ty: &Type,
        lhs: Option<ConstValue>,
        rhs: Option<ConstValue>,
    ) -> (Type, Option<ConstValue>) {
        use ast::BinOp as B;
        let ints = match (&lhs, &rhs) {
            (Some(ConstValue::Int(a)), Some(ConstValue::Int(b))) => Some((*a, *b)),
            _ => None,
        };
        let bools = match (&lhs, &rhs) {
            (Some(ConstValue::Bool(a)), Some(ConstValue::Bool(b))) => Some((*a, *b)),
            _ => None,
        };
        // Unsigned values are held as their bits: a `u128` above `i128::MAX`
        // reads as a negative `i128`.
        let unsigned = ty.is_int() && !ty.is_signed_int();
        // `==`/`!=` on every constant kind, `<`.. on integers and `char`
        // (TYP-7.3/7.4); typing already refused any other pair.
        let equal = match (&lhs, &rhs) {
            (Some(a), Some(b)) => Some(a == b),
            _ => None,
        };
        let ordering = match (&lhs, &rhs) {
            (Some(ConstValue::Int(a)), Some(ConstValue::Int(b))) if unsigned => {
                Some((*a as u128).cmp(&(*b as u128)))
            }
            (Some(ConstValue::Int(a)), Some(ConstValue::Int(b))) => Some(a.cmp(b)),
            (Some(ConstValue::Char(a)), Some(ConstValue::Char(b))) => Some(a.cmp(b)),
            _ => None,
        };
        let compare = |f: fn(std::cmp::Ordering) -> bool| {
            (Type::Bool, ordering.map(|o| ConstValue::Bool(f(o))))
        };
        // `+ - * / %` in the domain of the type; `Some(None)` on overflow.
        let arith = |signed: fn(i128, i128) -> Option<i128>,
                     wide: fn(u128, u128) -> Option<u128>| {
            ints.map(|(a, b)| {
                if unsigned {
                    wide(a as u128, b as u128)
                        .filter(|v| int_value_fits(*v, ty))
                        .map(|v| v as i128)
                } else {
                    signed(a, b).filter(|v| int_i128_fits(*v, ty))
                }
            })
        };
        // EXPR-3.3: an amount of at least the width is an overflow, both ways.
        let amount = |b: i128| {
            u32::try_from(b)
                .ok()
                .filter(|n| ty.int_bits().is_some_and(|bits| *n < bits))
        };
        match op {
            B::Add => self.const_arith(
                expr,
                ty,
                "constant overflow",
                arith(i128::checked_add, u128::checked_add),
            ),
            B::Sub => self.const_arith(
                expr,
                ty,
                "constant overflow",
                arith(i128::checked_sub, u128::checked_sub),
            ),
            B::Mul => self.const_arith(
                expr,
                ty,
                "constant overflow",
                arith(i128::checked_mul, u128::checked_mul),
            ),
            B::Div | B::Rem => {
                if ints.is_some_and(|(_, b)| b == 0) {
                    let what = if op == B::Div {
                        "division"
                    } else {
                        "remainder"
                    };
                    self.error(
                        "E-TYP-CONST",
                        expr.span,
                        format!("{what} by zero in constant"),
                    );
                }
                let result = if op == B::Div {
                    arith(i128::checked_div, u128::checked_div)
                } else {
                    arith(i128::checked_rem, u128::checked_rem)
                };
                // D-19-2: `MIN % -1` overflows like `MIN / -1`, whose quotient
                // is not a value of the type.
                let overflows = !unsigned
                    && ints.is_some_and(|(a, b)| {
                        b == -1 && !a.checked_neg().is_some_and(|q| int_i128_fits(q, ty))
                    });
                let result = if overflows { Some(None) } else { result };
                self.const_arith(expr, ty, "constant overflow", result)
            }
            B::Eq => (Type::Bool, equal.map(ConstValue::Bool)),
            B::Ne => (Type::Bool, equal.map(|e| ConstValue::Bool(!e))),
            B::Lt => compare(|o| o.is_lt()),
            B::Le => compare(|o| o.is_le()),
            B::Gt => compare(|o| o.is_gt()),
            B::Ge => compare(|o| o.is_ge()),
            B::And => (Type::Bool, bools.map(|(a, b)| ConstValue::Bool(a && b))),
            B::Or => (Type::Bool, bools.map(|(a, b)| ConstValue::Bool(a || b))),
            // TYP-7: `& | ^` also combine two `bool` (typing refused any other pair).
            B::BitAnd if bools.is_some() => {
                (Type::Bool, bools.map(|(a, b)| ConstValue::Bool(a & b)))
            }
            B::BitOr if bools.is_some() => {
                (Type::Bool, bools.map(|(a, b)| ConstValue::Bool(a | b)))
            }
            B::BitXor if bools.is_some() => {
                (Type::Bool, bools.map(|(a, b)| ConstValue::Bool(a ^ b)))
            }
            // Two values of one type give a value of that type.
            B::BitAnd => (ty.clone(), ints.map(|(a, b)| ConstValue::Int(a & b))),
            B::BitOr => (ty.clone(), ints.map(|(a, b)| ConstValue::Int(a | b))),
            B::BitXor => (ty.clone(), ints.map(|(a, b)| ConstValue::Int(a ^ b))),
            B::Shl => {
                let result = ints.map(|(a, b)| {
                    let n = amount(b)?;
                    if unsigned {
                        let bits = a as u128;
                        let out = bits << n;
                        // Lost bits are refused, except in a `u128` result whose
                        // top bit is clear: accepted before, still an open
                        // question (`docs/rfc/RFC-CONST-SHIFT-BITS.md`).
                        let kept = out >> n == bits || (*ty == Type::U128 && out >> 127 == 0);
                        (kept && int_value_fits(out, ty)).then_some(out as i128)
                    } else {
                        // An `i128` loses its shifted-out bits (same question).
                        a.checked_shl(n).filter(|v| int_i128_fits(*v, ty))
                    }
                });
                self.const_arith(expr, ty, "constant evaluation overflow", result)
            }
            B::Shr => {
                let result = ints.map(|(a, b)| {
                    let n = amount(b)?;
                    Some(if unsigned {
                        ((a as u128) >> n) as i128
                    } else {
                        a >> n
                    })
                });
                self.const_arith(expr, ty, "constant evaluation overflow", result)
            }
        }
    }

    /// Outcome of an operation on two integer constants: `None` when an operand
    /// is not a known integer, `Some(None)` when the result is not a value of
    /// the type.
    fn const_arith(
        &mut self,
        expr: &Expr,
        ty: &Type,
        overflow: &str,
        result: Option<Option<i128>>,
    ) -> (Type, Option<ConstValue>) {
        if result == Some(None) {
            self.error("E-TYP-CONST", expr.span, overflow.to_string());
        }
        (ty.clone(), result.flatten().map(ConstValue::Int))
    }
}
