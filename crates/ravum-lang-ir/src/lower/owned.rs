//! IR v1.23 (DEC-1220-1): ownership of host handles. A value *owns* handles
//! when it is one, or an aggregate or container holding some. The lowering
//! drops each one exactly once, as Rust drops the value: fields and elements
//! in declaration order. A container the lowering cannot walk (of aggregates,
//! or a `Map`/`Arena`) stays empty, because every operation that would put a
//! handle in it is refused.

use super::*;

impl FnLower<'_> {
    /// Whether dropping a value of type `t` releases host handles. A borrow
    /// owns nothing.
    pub(super) fn owns(&self, t: &Type) -> R<bool> {
        self.holds_handle(t, &mut std::collections::BTreeSet::new())
    }

    fn holds_handle(&self, t: &Type, seen: &mut std::collections::BTreeSet<String>) -> R<bool> {
        if let Some(k) = opaque_kind(t) {
            k?;
            return Ok(true);
        }
        let parts: Vec<Type> = match t {
            Type::Option(x) | Type::Vec(x) => vec![(**x).clone()],
            Type::Array { elem, .. } => vec![(**elem).clone()],
            Type::Result(a, b) => vec![(**a).clone(), (**b).clone()],
            Type::Tuple(xs) => xs.clone(),
            _ if is_map(t) => map_kv(t).map(|(k, v)| vec![k, v]).unwrap_or_default(),
            Type::Nominal { def, args, .. } => {
                if !seen.insert(format!("{t:?}")) {
                    return Ok(false);
                }
                let subst: crate::mono::Subst = args.iter().cloned().enumerate().collect();
                if let Some(info) = self.checked.facts.structs.get(def) {
                    info.fields
                        .iter()
                        .map(|f| substitute(&f.ty, &subst))
                        .collect()
                } else if self.checked.facts.enums.contains_key(def) {
                    self.layouts
                        .variants(t)?
                        .map(|vs| vs.into_iter().flatten().collect())
                        .unwrap_or_default()
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        };
        for part in &parts {
            if self.holds_handle(part, seen)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Release the handles the value `v` of type `t` owns: a handle word, a
    /// heap handle, or the address of an aggregate.
    pub(super) fn drop_value(&mut self, v: Local, t: &Type) -> R<()> {
        if !self.owns(t)? {
            return Ok(());
        }
        if let Some(k) = opaque_kind(t) {
            return self.host_drop(k?, v);
        }
        if let Type::Vec(elem) = t {
            // Other vectors are never filled with handles.
            if let Some(k) = opaque_kind(elem) {
                let k = k?;
                let (i, head, exit) = self.loop_open(v);
                let h = self.new_local(Ty::Handle(k));
                self.heap(Some(h), HeapOp::VecGet, Some(v), Some(i));
                self.host_drop(k, h)?;
                self.loop_close(i, head, exit);
            }
            return Ok(());
        }
        if is_map(t) {
            return Ok(());
        }
        let Some(variants) = self.layouts.variants(t)? else {
            for (off, ft) in self.layouts.fields(t)? {
                self.drop_part(v, off, &ft)?;
            }
            return Ok(());
        };
        let tag = self.new_local(Ty::U32);
        self.emit(Inst::Load {
            dst: tag,
            ty: Ty::U32,
            addr: v,
            offset: 0,
        });
        for (variant, payload) in variants.iter().enumerate() {
            let mut owning = false;
            for ft in payload {
                owning |= self.owns(ft)?;
            }
            if !owning {
                continue;
            }
            let want = self.tag_const(variant);
            let has = self.cmp(BinOp::Eq, Ty::U32, tag, want);
            let (yes, join) = (self.new_block(), self.new_block());
            self.set_term(Term::Branch {
                cond: has,
                then_to: yes,
                else_to: join,
            });
            self.switch_to(yes);
            for (off, ft) in self.layouts.variant_fields(t, variant)? {
                self.drop_part(v, off, &ft)?;
            }
            self.set_term(Term::Jump(join));
            self.switch_to(join);
        }
        Ok(())
    }

    fn drop_part(&mut self, addr: Local, off: u32, t: &Type) -> R<()> {
        if !self.owns(t)? {
            return Ok(());
        }
        let v = if Layouts::is_agg(t) {
            self.offset(addr, off)
        } else {
            let ty = map_ty(t)?;
            let v = self.new_local(ty);
            self.emit(Inst::Load {
                dst: v,
                ty,
                addr,
                offset: off,
            });
            v
        };
        self.drop_value(v, t)
    }

    /// A method on a value that owns handles (other than a handle itself):
    /// only those that keep one owner per handle are lowered.
    pub(super) fn gate_owned_method(&self, recv: &Type, path: &str) -> R<()> {
        let t = match recv {
            Type::Ref { inner, .. } => inner.as_ref(),
            t => t,
        };
        if opaque_kind(t).is_some() || !self.owns(t)? {
            return Ok(());
        }
        let allowed = matches!(
            path,
            "Vec::len"
                | "slice::len"
                | "Vec::is_empty"
                | "slice::is_empty"
                | "Vec::as_slice"
                | "Map::len"
                | "Map::is_empty"
                | "Arena::len"
                | "Arena::is_empty"
                | "Option::is_some"
                | "Option::is_none"
                | "Result::is_ok"
                | "Result::is_err"
        ) || matches!(path, "Vec::push" | "Vec::pop")
            && matches!(t, Type::Vec(e) if opaque_kind(e).is_some());
        if allowed {
            Ok(())
        } else {
            unsupported(format!("`{path}` on a `{t}` holding host handles"))
        }
    }

    /// The receiver of a heap method: a place is only borrowed, even when
    /// the value there owns handles.
    pub(super) fn borrowed_receiver(&mut self, recv: &Expr) -> R<Local> {
        self.consuming = matches!(
            recv.kind,
            ExprKind::Field { .. } | ExprKind::TupleIndex { .. }
        );
        let v = self.expr(recv);
        self.consuming = false;
        v
    }

    /// Whether a matching arm takes every handle of the matched value, or
    /// none: `(takes one, leaves one)`. Taking only some would leak the rest.
    pub(super) fn pat_takes(&self, pat: &ast::Pat, t: &Type) -> R<(bool, bool)> {
        if !self.owns(t)? {
            return Ok((false, false));
        }
        let parts: Vec<(Option<&ast::Pat>, Type)> = match &pat.kind {
            PatKind::Binding { .. } => return Ok((true, false)),
            PatKind::Tuple(items) => items
                .iter()
                .map(Some)
                .zip(self.layouts.fields(t)?)
                .map(|(p, (_, ft))| (p, ft))
                .collect(),
            PatKind::Variant { path, fields } => {
                let v = self.pat_variant(path)?;
                let listed = self.variant_subpats(path, fields, t, v)?;
                self.layouts
                    .variant_fields(t, v)?
                    .into_iter()
                    .map(|(off, ft)| {
                        let sub = listed
                            .iter()
                            .find(|(_, o, _)| *o == off)
                            .map(|(p, _, _)| *p);
                        (sub, ft)
                    })
                    .collect()
            }
            _ => return Ok((false, true)),
        };
        let (mut takes, mut leaves) = (false, false);
        for (sub, ft) in parts {
            let (a, b) = match sub {
                Some(p) => self.pat_takes(p, &ft)?,
                None => (false, self.owns(&ft)?),
            };
            takes |= a;
            leaves |= b;
        }
        Ok((takes, leaves))
    }
}
