//! Lowering from a checked program (`ravum-lang-sema`) to IR v1.1.
//!
//! Fail-closed: any construct outside the IR subset returns
//! [`LowerError::Unsupported`] naming the construct; nothing is approximated.
//! Types come from the checker's facts, never re-inferred here.
//!
//! # Memory discipline (IR v1.1)
//!
//! * Scalars live in IR locals (virtual registers).
//! * Aggregates (`Copy` structs, tuples, fixed arrays) live in memory: an
//!   aggregate-typed expression evaluates to a `Ptr` local holding its
//!   address. Binding, assignment, by-value arguments and returns **copy**
//!   the value field by field, so two variables never share storage.
//! * `&x` / `&mut x` is the address of a place in memory; references to
//!   scalar locals (registers) are refused.
//! * A function returning an aggregate takes a hidden first parameter: the
//!   address where it writes its result (`sret`).
//! * Every array index is checked against the length before the address is
//!   formed (`index out of bounds`), so every `Load`/`Store` the lowering
//!   emits stays inside the object it addresses.

use std::collections::BTreeMap;

use ravum_lang_sema::facts::ConstValue;
use ravum_lang_sema::syntax::ast::{
    self, Block as AstBlock, Expr, ExprKind, FnItem, ItemKind, LetStmt, PatKind, StmtKind,
};
use ravum_lang_sema::syntax::{NodeId, Span};
use ravum_lang_sema::{
    CallTarget, CheckedProgram, ConstInfo, MethodTarget, Resolution, Type, VariantKind,
};

use crate::ir::*;
use crate::lines::Lines;
use crate::mono::{substitute, Subst};
use ravum_lang_sema::contracts::{self, Shown};

mod owned;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LowerError {
    /// The program uses a construct the IR does not cover (fail-closed).
    Unsupported(String),
    /// A fact the checker should have produced is missing (internal error).
    MissingFact(String),
}

impl std::fmt::Display for LowerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LowerError::Unsupported(s) => write!(f, "unsupported in {IR_VERSION}: {s}"),
            LowerError::MissingFact(s) => write!(f, "missing checker fact: {s}"),
        }
    }
}

type R<T> = Result<T, LowerError>;

/// RFC-UI-LANG-1 P4: the text methods lowered by `text_method`.
const TEXT_METHODS: &[&str] = &[
    "String::find",
    "str::find",
    "String::strip_prefix",
    "str::strip_prefix",
    "String::strip_suffix",
    "str::strip_suffix",
    "String::split",
    "str::split",
    "String::substring",
    "str::substring",
    "String::chars",
    "str::chars",
    "String::is_char_boundary",
    "str::is_char_boundary",
    "String::starts_with",
    "str::starts_with",
    "String::ends_with",
    "str::ends_with",
    "String::replace",
    "str::replace",
    "String::contains",
    "str::contains",
    "String::lines",
    "str::lines",
    "String::to_lowercase",
    "str::to_lowercase",
    "String::to_uppercase",
    "str::to_uppercase",
];

fn unsupported<T>(what: impl Into<String>) -> R<T> {
    Err(LowerError::Unsupported(what.into()))
}

/// Largest number of scalar leaves an aggregate copy may unroll into.
const MAX_LEAVES: usize = 4096;

/// Map a checker type to the IR type of its *value*: scalars to themselves,
/// references and aggregates to `Ptr`.
/// The `MapKind` code `c` (see `crate::heap::MapKind::code`).
fn ravum_lang_ir_heap_kind(c: u64) -> u64 {
    debug_assert!(crate::heap::MapKind::from_code(c).is_some());
    c
}

/// A keyed heap object of the prelude: `Map<K, V>` (RFC-UI-LANG-1 P3) or
/// `Arena<T>` (RFC-UI-LANG-2, IR v1.8), which the `Map*` operations serve
/// with handles as keys.
fn is_map(t: &Type) -> bool {
    use ravum_lang_sema::builtins::{PRELUDE_ARENA_DEF, PRELUDE_MAP_DEF};
    matches!(t, Type::Nominal { def, .. } if *def == PRELUDE_MAP_DEF || *def == PRELUDE_ARENA_DEF)
}

fn is_wide_scalar(t: &Type) -> bool {
    matches!(t, Type::I128 | Type::U128)
}

/// `Arena<T>` (or a reference to one).
fn is_arena(t: &Type) -> bool {
    match t {
        Type::Ref { inner, .. } => is_arena(inner),
        t => ravum_lang_sema::builtins::is_arena_type(t),
    }
}

/// Key and value types of a `Map<K, V>`, or `(Handle<T>, T)` for an
/// `Arena<T>` (or a reference to either).
fn map_kv(t: &Type) -> Option<(Type, Type)> {
    match t {
        Type::Ref { inner, .. } => map_kv(inner),
        Type::Nominal { args, .. } if is_arena(t) && args.len() == 1 => Some((
            ravum_lang_sema::builtins::handle_type(args[0].clone()),
            args[0].clone(),
        )),
        Type::Nominal { args, .. } if is_map(t) && args.len() == 2 => {
            Some((args[0].clone(), args[1].clone()))
        }
        _ => None,
    }
}

/// Element types a channel can carry: one 64-bit word that owns nothing the
/// sender could still use. A `String` is a handle of the run heap, which all
/// fibers share; the heap collection keeps it while it is queued.
fn channel_element(t: &Type) -> bool {
    matches!(
        t,
        Type::I8
            | Type::I16
            | Type::I32
            | Type::I64
            | Type::Isize
            | Type::U8
            | Type::U16
            | Type::U32
            | Type::U64
            | Type::Usize
            | Type::F32
            | Type::F64
            | Type::Bool
            | Type::Char
            | Type::String
    ) || ravum_lang_sema::builtins::is_handle_type(t)
}

/// IR v1.26: what consumes the future of an `async fn` call.
#[derive(Clone, Copy, PartialEq)]
enum FutureUse {
    Stored,
    Await,
    Timeout,
    BlockOn,
    Spawn,
}

/// IR v1.23 (DEC-1220-1): the handle kind of an opaque runtime type the
/// standard host manages; `None` for any other type. A channel of an element
/// type outside [`channel_element`] is refused by name. The handle kind does
/// not record the element type: the lowering converts on both sides.
fn opaque_kind(t: &Type) -> Option<R<Opaque>> {
    use ravum_lang_sema::builtins as b;
    let Type::Nominal { def, args, .. } = t else {
        return None;
    };
    let channel = |k: Opaque| match args.as_slice() {
        [elem] if channel_element(elem) => Ok(k),
        _ => unsupported(format!(
            "opaque runtime type `{t}` (a channel carries a scalar of at most 64 bits, \
             a `String` or an arena `Handle`)"
        )),
    };
    Some(match *def {
        // IR v1.25: a result crosses fibers as one word. An aggregate lives
        // in the frame of the fiber that made it, and nobody would drop a
        // host handle a discarded result holds.
        d if d == b::PRELUDE_JOIN_HANDLE_DEF => match args.first() {
            Some(r) if !Layouts::is_agg(r) && opaque_kind(r).is_none() => Ok(Opaque::JoinHandle),
            _ => unsupported(format!(
                "opaque runtime type `{t}` (only scalar and heap results cross threads)"
            )),
        },
        d if d == b::PRELUDE_TCP_LISTENER_DEF => Ok(Opaque::TcpListener),
        d if d == b::PRELUDE_HTTP_REQUEST_DEF => Ok(Opaque::HttpRequest),
        d if d == b::PRELUDE_HTTP_RESPONSE_DEF => Ok(Opaque::HttpResponse),
        d if d == b::PRELUDE_TCP_STREAM_DEF => Ok(Opaque::TcpStream),
        d if d == b::PRELUDE_CHANNEL_DEF => channel(Opaque::ChannelI64),
        d if d == b::PRELUDE_SENDER_DEF => channel(Opaque::SenderI64),
        d if d == b::PRELUDE_RECEIVER_DEF => channel(Opaque::ReceiverI64),
        _ => return None,
    })
}

fn channel_end(t: &Type) -> bool {
    matches!(
        opaque_kind(t),
        Some(Ok(Opaque::ChannelI64
            | Opaque::SenderI64
            | Opaque::ReceiverI64))
    )
}

fn is_chandle(t: &Type) -> bool {
    matches!(t, Type::Nominal { def, .. } if *def == ravum_lang_sema::builtins::PRELUDE_CHANDLE_DEF)
}

/// A future kept as a value: a heap word vector (tag, arguments).
fn is_future(t: &Type) -> bool {
    matches!(t, Type::Nominal { def, .. } if *def == ravum_lang_sema::builtins::PRELUDE_FUTURE_DEF)
}

pub fn map_ty(t: &Type) -> R<Ty> {
    if is_future(t) {
        return Ok(Ty::Obj);
    }
    // IR v1.23: an opaque handle, and a borrow of one, is the handle word.
    let direct = match t {
        Type::Ref { inner, .. } => inner.as_ref(),
        t => t,
    };
    if let Some(k) = opaque_kind(direct) {
        return k.map(Ty::Handle);
    }
    // ABI-3.6: `CHandle` is an opaque machine word (`usize` in publication).
    if is_chandle(t) {
        return Ok(Ty::Usize);
    }
    // STD-21.9 / RFC-STD-UI: handles are one packed word.
    if ravum_lang_sema::builtins::is_handle_type(t)
        || ravum_lang_sema::builtins::is_ui_node_id_type(t)
    {
        return Ok(Ty::U64);
    }
    if is_map(t) {
        return Ok(Ty::Obj);
    }
    if let Type::Ref { inner, .. } = t {
        if is_map(inner) {
            return Ok(Ty::Obj);
        }
    }
    Ok(match t {
        Type::I8 => Ty::I8,
        Type::I16 => Ty::I16,
        Type::I32 => Ty::I32,
        Type::I64 => Ty::I64,
        Type::I128 => Ty::I128,
        Type::Isize => Ty::Isize,
        Type::U8 => Ty::U8,
        Type::U16 => Ty::U16,
        Type::U32 => Ty::U32,
        Type::U64 => Ty::U64,
        Type::U128 => Ty::U128,
        Type::Usize => Ty::Usize,
        Type::F32 => Ty::F32,
        Type::F64 => Ty::F64,
        Type::Bool => Ty::Bool,
        // IR v1.9: a `char` is its code point. The checker forbids any
        // arithmetic on it; only comparisons, `as` and the text operations
        // (`StrPushChar`, `StrOfChar`, `StrChars`) see it.
        Type::Char => Ty::U32,
        Type::Unit | Type::Never => Ty::Unit,
        // IR v1.3: heap objects, and borrows of them, are handles.
        Type::String | Type::Vec(_) => Ty::Obj,
        Type::Ref { inner, .. }
            if matches!(
                **inner,
                Type::String | Type::Str | Type::Vec(_) | Type::Slice(_)
            ) =>
        {
            Ty::Obj
        }
        Type::Ref { .. }
        | Type::Nominal { .. }
        | Type::Tuple(_)
        | Type::Array { .. }
        | Type::Option(_)
        | Type::Result(..) => Ty::Ptr,
        other => return unsupported(format!("type `{other}`")),
    })
}

/// Fields `(offset, type)` of one aggregate or variant.
type FieldList = Vec<(u32, Type)>;

/// Memory layout of a value type.
#[derive(Debug, Clone)]
pub struct Layout {
    pub size: u32,
    pub align: u32,
}

fn round_up(x: u32, a: u32) -> u32 {
    if a <= 1 {
        x
    } else {
        x.div_ceil(a) * a
    }
}

/// Layouts of the program's aggregates, from the checker's struct facts.
pub struct Layouts<'a> {
    checked: &'a CheckedProgram,
    /// The program calls `std::task::timeout`: one scan of every call, so
    /// it is done once per lowering and not once per function.
    timeouts: bool,
    /// Display paths of the source files, by file id.
    files: std::sync::Arc<[std::sync::Arc<str>]>,
}

impl<'a> Layouts<'a> {
    pub fn new(checked: &'a CheckedProgram) -> Self {
        let timeouts =
            checked.facts.calls.values().any(
                |c| matches!(c, CallTarget::BuiltinFn { path } if path == "std::task::timeout"),
            );
        let files = checked.files.iter();
        let files = files.map(|f| f.path.replace(char::is_control, "?").into());
        Layouts {
            checked,
            timeouts,
            files: files.collect(),
        }
    }

    fn is_agg(t: &Type) -> bool {
        // `Map<K, V>` / `Arena<T>` are heap objects, `Handle<T>` a scalar
        // word: none is an aggregate.
        if is_map(t)
            || matches!(opaque_kind(t), Some(Ok(_)))
            || ravum_lang_sema::builtins::is_handle_type(t)
            || ravum_lang_sema::builtins::is_ui_node_id_type(t)
            || is_chandle(t)
            || is_future(t)
        {
            return false;
        }
        matches!(
            t,
            Type::Nominal { .. }
                | Type::Tuple(_)
                | Type::Array { .. }
                | Type::Option(_)
                | Type::Result(..)
        )
    }

    /// Whether a value of type `t` takes several heap words: an aggregate, or
    /// a 128-bit integer (IR v1.29: two words, low then high). A heap
    /// container holds such a value behind the handle of its word vector.
    fn boxed(t: &Type) -> bool {
        Self::is_agg(t) || is_wide_scalar(t)
    }

    /// Payload types of each variant when `t` is an enum (`Option<T>`: `None`
    /// is variant 0, `Some` variant 1), `None` for any other type.
    fn variants(&self, t: &Type) -> R<Option<Vec<Vec<Type>>>> {
        match t {
            Type::Option(inner) => Ok(Some(vec![vec![], vec![(**inner).clone()]])),
            // `Ok` is variant 0, `Err` variant 1.
            Type::Result(ok, err) => Ok(Some(vec![vec![(**ok).clone()], vec![(**err).clone()]])),
            Type::Nominal { def, args, .. } => {
                let Some(info) = self.checked.facts.enums.get(def) else {
                    return Ok(None);
                };
                if args.len() != info.generics.len() {
                    return Err(LowerError::MissingFact("generic enum arity".into()));
                }
                // A generic enum is laid out per instance, like a generic
                // struct. A non-`Copy` payload (a `String`) is a handle: the
                // enum is moved word for word and the checker forbids reuse
                // of a moved value, so the handle has one owner.
                let subst: crate::mono::Subst = args.iter().cloned().enumerate().collect();
                let vs: Vec<Vec<Type>> = info
                    .variants
                    .iter()
                    .map(|v| {
                        let tys: Vec<Type> = match v.kind {
                            VariantKind::Struct => v.fields.iter().map(|f| f.ty.clone()).collect(),
                            _ => v.tuple_types.clone(),
                        };
                        tys.iter()
                            .map(|t| crate::mono::substitute(t, &subst))
                            .collect()
                    })
                    .collect();
                if vs.iter().flatten().any(crate::mono::has_param) {
                    return unsupported("generic enum with an unresolved type argument");
                }
                Ok(Some(vs))
            }
            _ => Ok(None),
        }
    }

    /// Enum layout: a `u32` tag at offset 0, then every variant's payload laid
    /// out like a tuple from the same offset. Returns the layout and, per
    /// variant, its fields `(offset, type)`.
    fn enum_layout(&self, vs: &[Vec<Type>]) -> R<(Layout, Vec<FieldList>)> {
        let mut align = 4;
        for v in vs {
            for t in v {
                align = align.max(self.layout(t)?.align);
            }
        }
        let start = round_up(4, align);
        let mut end = start;
        let mut out = Vec::new();
        for v in vs {
            let mut off = start;
            let mut fs = Vec::new();
            for t in v {
                let l = self.layout(t)?;
                off = round_up(off, l.align);
                fs.push((off, t.clone()));
                off += l.size;
            }
            end = end.max(off);
            out.push(fs);
        }
        Ok((
            Layout {
                size: round_up(end, align),
                align,
            },
            out,
        ))
    }

    /// Fields `(offset, type)` of variant `v` of enum type `t`.
    fn variant_fields(&self, t: &Type, v: usize) -> R<Vec<(u32, Type)>> {
        let vs = self
            .variants(t)?
            .ok_or_else(|| LowerError::MissingFact("variant of a non-enum".into()))?;
        let (_, fs) = self.enum_layout(&vs)?;
        fs.get(v)
            .cloned()
            .ok_or_else(|| LowerError::MissingFact("variant index".into()))
    }

    /// Fields of an aggregate: (offset, type), in declaration order. An enum
    /// is copied as raw words (its payload depends on the tag), so its
    /// "fields" are the aligned words that cover it.
    fn fields(&self, t: &Type) -> R<Vec<(u32, Type)>> {
        if let Some(vs) = self.variants(t)? {
            let (l, _) = self.enum_layout(&vs)?;
            let (w, wt) = match l.align {
                8.. => (8, Type::U64),
                4 => (4, Type::U32),
                2 => (2, Type::U16),
                _ => (1, Type::U8),
            };
            return Ok((0..l.size / w).map(|i| (i * w, wt.clone())).collect());
        }
        let tys: Vec<Type> = match t {
            // The builtin `Error` (STD-7.5): `struct Error { message: String }`.
            Type::Nominal { def, name, .. }
                if name == "Error" && !self.checked.facts.structs.contains_key(def) =>
            {
                vec![Type::String]
            }
            Type::Nominal { def, name, args } => {
                let Some(info) = self.checked.facts.structs.get(def) else {
                    // Not a user struct: an opaque runtime type of the
                    // prelude (`TcpStream`, `JoinHandle`, a channel, a
                    // future). The IR does no host I/O by design: a refusal,
                    // not a missing fact.
                    return unsupported(format!("opaque runtime type `{name}`"));
                };
                if args.len() != info.generics.len() {
                    return Err(LowerError::MissingFact("generic struct arity".into()));
                }
                // A generic struct is laid out per instance: its fields with
                // the type arguments substituted (IR v1.2 monomorphization).
                let subst: crate::mono::Subst = args.iter().cloned().enumerate().collect();
                let tys: Vec<Type> = info
                    .fields
                    .iter()
                    .map(|f| crate::mono::substitute(&f.ty, &subst))
                    .collect();
                if tys.iter().any(crate::mono::has_param) {
                    return unsupported("generic struct with an unresolved type argument");
                }
                tys
            }
            Type::Tuple(items) => items.clone(),
            Type::Array { elem, len } => {
                let l = self.layout(elem)?;
                let stride = round_up(l.size, l.align);
                return Ok((0..*len as u32)
                    .map(|i| (i * stride, (**elem).clone()))
                    .collect());
            }
            _ => return Err(LowerError::MissingFact("fields of a non-aggregate".into())),
        };
        let mut off = 0;
        let mut out = Vec::new();
        for ty in tys {
            let l = self.layout(&ty)?;
            off = round_up(off, l.align);
            out.push((off, ty));
            off += l.size;
        }
        Ok(out)
    }

    pub fn layout(&self, t: &Type) -> R<Layout> {
        if Self::is_agg(t) {
            if let Type::Array { elem, len } = t {
                let l = self.layout(elem)?;
                let stride = round_up(l.size, l.align);
                return Ok(Layout {
                    size: stride * (*len as u32),
                    align: l.align.max(1),
                });
            }
            if let Some(vs) = self.variants(t)? {
                return Ok(self.enum_layout(&vs)?.0);
            }
            let fields = self.fields(t)?;
            let mut align = 1;
            let mut end = 0;
            for (off, ty) in &fields {
                let l = self.layout(ty)?;
                align = align.max(l.align);
                end = end.max(off + l.size);
            }
            return Ok(Layout {
                size: round_up(end, align),
                align,
            });
        }
        match map_ty(t)? {
            // `()` occupies no memory: a `Result<(), E>` payload, a unit
            // field. Loads and stores of it are elided.
            Ty::Unit => Ok(Layout { size: 0, align: 1 }),
            // OWN-6.8 / P3: a bounded view (`Option<&V>` of `Map::get`) holds
            // an address in a temporary of the current frame; the checker
            // forbids storing it anywhere it could outlive that frame, and
            // OWN-6.1 keeps references out of every field and state.
            Ty::Ptr => Ok(Layout { size: 8, align: 8 }),
            s => Ok(Layout {
                size: s.size(),
                align: s.size(),
            }),
        }
    }

    /// Offset and type of field `name` of struct type `t`.
    fn named_field(&self, t: &Type, name: &str) -> R<(u32, Type)> {
        if let Type::Nominal { def, name: n, .. } = t {
            if n == "Error" && name == "message" && !self.checked.facts.structs.contains_key(def) {
                return Ok((0, Type::String));
            }
        }
        let Type::Nominal { def, .. } = t else {
            return Err(LowerError::MissingFact(format!(
                "field `{name}` of a non-struct"
            )));
        };
        let info = self
            .checked
            .facts
            .structs
            .get(def)
            .ok_or_else(|| LowerError::MissingFact("struct info".into()))?;
        let idx = info
            .fields
            .iter()
            .position(|f| f.name == name)
            .ok_or_else(|| LowerError::MissingFact(format!("field `{name}`")))?;
        Ok(self.fields(t)?[idx].clone())
    }

    fn leaves(&self, t: &Type) -> R<usize> {
        if Self::is_agg(t) {
            let mut n = 0;
            for (_, ty) in self.fields(t)? {
                n += self.leaves(&ty)?;
                if n > MAX_LEAVES {
                    return unsupported(format!("aggregate with more than {MAX_LEAVES} scalars"));
                }
            }
            Ok(n)
        } else {
            Ok(1)
        }
    }
}

/// Lower every function of `checked` into an IR module.
pub fn lower(checked: &CheckedProgram) -> R<Module> {
    lower_with(checked, None)
}

/// Lower `checked` for the given entry points only: every function the
/// entries can reach must lower; a function they cannot reach and that the IR
/// does not cover (host I/O in `main`, say, when the entry is `step`) becomes
/// a stub that traps with the reason. Reachability is exact (calls name their
/// callee, there are no function values), so a stub never runs. A reached
/// uncovered function is refused, naming it and the construct.
pub fn lower_for(checked: &CheckedProgram, entries: &[&str]) -> R<Module> {
    lower_with(checked, Some(entries))
}

/// The function name the lowering gives an item (its path, or its bare name
/// at the root), for a stub.
fn ir_name(checked: &CheckedProgram, item: &ast::Item, f: &FnItem) -> String {
    match checked.facts.fn_sigs.get(&item.id) {
        Some(sig) => {
            let path = sig
                .rust_path
                .strip_prefix("crate::")
                .unwrap_or(&sig.rust_path);
            if path.contains("::") {
                path.to_string()
            } else {
                f.name.name.clone()
            }
        }
        None => f.name.name.clone(),
    }
}

fn lower_with(checked: &CheckedProgram, entries: Option<&[&str]>) -> R<Module> {
    let mut fns: Vec<(&ast::Item, &FnItem)> = Vec::new();
    let mut invariants: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
    let mut method_owner: BTreeMap<NodeId, NodeId> = BTreeMap::new();
    // Modules (inline, or files the loader expanded into inline modules) are
    // flattened: the checker resolved every name to a node, so a function of
    // `crate::a::b` is lowered like one of the root, under its full path.
    let mut items: Vec<&ast::Item> = checked.program.root.items.iter().collect();
    let mut i = 0;
    while i < items.len() {
        if let ItemKind::Mod(m) = &items[i].kind {
            items.extend(m.items.iter());
        }
        i += 1;
    }
    for item in items {
        match &item.kind {
            ItemKind::Fn(f) => fns.push((item, f)),
            ItemKind::Use(_) => {}
            ItemKind::Struct(s) => {
                if !checked.facts.structs.contains_key(&item.id) {
                    return Err(LowerError::MissingFact(format!("struct `{}`", s.name.name)));
                }
            }
            ItemKind::Enum(e) => {
                // Non-`Copy` and generic enums are laid out per use
                // (`Layouts::variants`); only the facts must exist.
                if !checked.facts.enums.contains_key(&item.id) {
                    return Err(LowerError::MissingFact(format!("enum `{}`", e.name.name)));
                }
            }
            ItemKind::Const(c) => match checked.facts.consts.get(&item.id) {
                Some(ConstInfo {
                    value: ConstValue::Int(_) | ConstValue::Bool(_),
                    ..
                }) => {}
                _ => return unsupported(format!("const `{}` of this type", c.name.name)),
            },
            ItemKind::Impl(imp) => {
                let owner = match checked.facts.type_nodes.get(&imp.self_ty.id) {
                    Some(Type::Nominal { def, .. }) => Some(*def),
                    _ => None,
                };
                for sub in &imp.items {
                    match &sub.kind {
                        ItemKind::Fn(f) => {
                            if let Some(def) = owner {
                                method_owner.insert(sub.id, def);
                                if f.name.name.starts_with(ast::INVARIANT_METHOD_PREFIX) {
                                    invariants.entry(def).or_default().push(sub.id);
                                }
                            }
                            fns.push((sub, f))
                        }
                        _ => return unsupported("non-method item in an impl"),
                    }
                }
            }
            ItemKind::Mod(_) => {}
            // A file module the loader did not expand: refused upstream by
            // the checker (`E-RES-MODDECL`); never lowered as empty.
            ItemKind::ModDecl(_) => return unsupported("unexpanded module declaration"),
            // RFC-IR-NATIVE-HOST lot 1: a declaration alone runs no native
            // code. A call is refused where it is lowered (D1a).
            ItemKind::Extern(_) => {}
        }
    }
    // Generic functions are lowered per instance, on demand (`FnTable`).
    let by_id: BTreeMap<NodeId, (&ast::Item, &FnItem)> =
        fns.iter().map(|(i, f)| (i.id, (*i, *f))).collect();
    // A method of a generic `impl` declares no generics of its own: its
    // signature carries the `impl`'s, and it is monomorphized like any other.
    let is_generic = |item: &ast::Item| {
        checked
            .facts
            .fn_sigs
            .get(&item.id)
            .is_some_and(|sig| !sig.generics.is_empty())
    };
    let plain: Vec<(&ast::Item, &FnItem)> = fns
        .into_iter()
        .filter(|(item, f)| f.generics.is_empty() && !is_generic(item))
        .collect();
    let table = std::cell::RefCell::new(FnTable {
        plain: plain
            .iter()
            .enumerate()
            .map(|(i, (item, _))| (item.id, i as FuncId))
            .collect(),
        generic: by_id
            .iter()
            .filter(|(_, (item, f))| !f.generics.is_empty() || is_generic(item))
            .map(|(id, _)| *id)
            .collect(),
        next: plain.len() as FuncId,
        invariants,
        method_owner,
        ..FnTable::default()
    });
    let layouts = Layouts::new(checked);
    let mut functions = Vec::new();
    // Functions the IR does not cover, in `lower_for` mode: id -> (name,
    // reason). Their slot holds a trapping stub until reachability decides.
    let mut uncovered: BTreeMap<FuncId, (String, LowerError)> = BTreeMap::new();
    for (i, (item, f)) in plain.iter().enumerate() {
        match FnLower::new(checked, &layouts, &table, item, f, Instance::default())
            .and_then(|l| l.run(f))
        {
            Ok(func) => functions.push(func),
            Err(e @ LowerError::Unsupported(_)) if entries.is_some() => {
                let name = ir_name(checked, item, f);
                functions.push(stub(&name, &e));
                uncovered.insert(i as FuncId, (name, e));
            }
            Err(e) => return Err(e),
        }
    }
    let mut done = 0;
    loop {
        let next = table.borrow().queue.get(done).cloned();
        let Some(next) = next else {
            break;
        };
        done += 1;
        if done > MAX_INSTANCES {
            return unsupported(format!("more than {MAX_INSTANCES} generic instances"));
        }
        let (item_id, instance) = match next {
            Queued::Instance(item_id, instance) => (item_id, instance),
            Queued::Ready(function) => {
                functions.push(*function);
                continue;
            }
            Queued::Clone(name, t) => {
                functions.push(FnLower::empty(checked, &layouts, &table).clone_function(name, &t)?);
                continue;
            }
        };
        let (item, f) = by_id[&item_id];
        functions.push(FnLower::new(checked, &layouts, &table, item, f, instance)?.run(f)?);
    }
    // STD (stdlib.md §13 table): `main() -> Result<(), Error>` returning
    // `Err(e)` prints `error: <message>` on stderr. Its body takes a hidden
    // result address, so the entry `main` becomes a parameterless wrapper
    // that calls it (renamed `main$body`) and reports an `Err`.
    // The entry is the root's `main` (F-MOD-011): a `main` inside a module is an
    // ordinary function.
    let root_ids: std::collections::BTreeSet<NodeId> =
        checked.program.root.items.iter().map(|i| i.id).collect();
    if let Some((item, _)) = plain
        .iter()
        .find(|(item, f)| f.name.name == "main" && root_ids.contains(&item.id))
    {
        let ret = checked
            .facts
            .fn_sigs
            .get(&item.id)
            .map(|s| s.ret.clone())
            .ok_or_else(|| LowerError::MissingFact("signature of `main`".into()))?;
        if matches!(&ret, Type::Result(ok, err) if **ok == Type::Unit && is_error(err)) {
            let id = table.borrow().plain[&item.id];
            functions[id as usize].name = "main$body".into();
            functions.push(main_wrapper(&layouts, &ret, id)?);
        }
    }
    // UI-D30: the only host calls the lowering emits target the standard
    // table; a module that makes one carries it.
    let any = |p: &dyn Fn(&Inst) -> bool| {
        functions
            .iter()
            .any(|f| f.blocks.iter().any(|b| b.insts.iter().any(p)))
    };
    let threads = any(&|i| matches!(i, Inst::Spawn { .. }));
    let tasks = any(&|i| {
        matches!(
            i,
            Inst::TaskEnter | Inst::TaskSpawn { .. } | Inst::TimeoutEnter { .. }
        )
    });
    let calls_host = tasks || threads || any(&|i| matches!(i, Inst::HostOpCall { .. }));
    if threads {
        wait_without_the_turn(&mut functions);
    }
    let mut m = Module {
        version: IR_VERSION.to_string(),
        functions,
        state: None,
        migrate_from: None,
        host: calls_host.then(crate::ir::std_host_table),
    };
    if let Some(entries) = entries {
        let reached = refuse_reachable_stubs(&m, entries, &uncovered)?;
        // Nothing an entry can reach calls a function outside `reached`;
        // those are replaced by stubs, so no call of the module points at
        // a stub (signatures stay consistent).
        for (id, f) in m.functions.iter_mut().enumerate() {
            if !reached.contains(&(id as FuncId)) {
                let why = uncovered
                    .get(&(id as FuncId))
                    .map(|(_, e)| e.clone())
                    .unwrap_or_else(|| {
                        LowerError::Unsupported("not reachable from the entry".into())
                    });
                *f = stub(&f.name.clone(), &why);
            }
        }
    }
    m.validate().map_err(LowerError::MissingFact)?;
    Ok(m)
}

/// IRS-7: a socket call that blocked would keep the turn, and a program whose
/// server and client are two of its own threads would hang. In a module with
/// threads every such call is the pollable form, which the engines retry
/// while the other threads run.
fn wait_without_the_turn(functions: &mut [Function]) {
    let table = crate::ir::std_host_table();
    for block in functions.iter_mut().flat_map(|f| f.blocks.iter_mut()) {
        for inst in &mut block.insts {
            let Inst::HostOpCall {
                op, holds_thread, ..
            } = inst
            else {
                continue;
            };
            let Some(sig) = table.ops.get(*op as usize) else {
                continue;
            };
            let pollable = format!("{}_async", sig.name);
            if let Some(i) = table.ops.iter().position(|o| o.name == pollable) {
                *op = i as u32;
                // The publication's call blocks its OS thread: no task of
                // this thread may run meanwhile.
                *holds_thread = true;
            }
        }
    }
}

/// A function the IR does not cover, kept only so that ids stay dense: it
/// takes nothing and traps with the reason. `refuse_reachable_stubs` proves
/// that no entry calls it.
fn stub(name: &str, why: &LowerError) -> Function {
    Function {
        name: name.to_string(),
        params: 0,
        ret: Ty::Unit,
        locals: Vec::new(),
        blocks: vec![Block {
            insts: Vec::new(),
            term: Term::Trap(format!("`{name}` is not available on this backend: {why}")),
        }],
        stack: Vec::new(),
        state_param: None,
        state_result: false,
        migrate_param: false,
        lines: Default::default(),
    }
}

/// Every function reachable from `entries` (by direct calls) must have been
/// lowered: the first reached stub is the refusal.
fn refuse_reachable_stubs(
    m: &Module,
    entries: &[&str],
    uncovered: &BTreeMap<FuncId, (String, LowerError)>,
) -> R<std::collections::BTreeSet<FuncId>> {
    let mut todo: Vec<FuncId> = Vec::new();
    for e in entries {
        match m.func_id(e) {
            Some(id) => todo.push(id),
            None => return Err(LowerError::MissingFact(format!("entry `{e}`"))),
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        if let Some((name, why)) = uncovered.get(&id) {
            let detail = match why {
                LowerError::Unsupported(w) => w.clone(),
                other => other.to_string(),
            };
            return Err(LowerError::Unsupported(format!("{detail} (in `{name}`)")));
        }
        for b in &m.functions[id as usize].blocks {
            for inst in &b.insts {
                if let Inst::Call { func, .. }
                | Inst::Spawn { func, .. }
                | Inst::TaskSpawn { func, .. } = inst
                {
                    todo.push(*func);
                }
            }
        }
    }
    Ok(seen)
}

/// Largest number of generic instances one program may need.
const MAX_INSTANCES: usize = 1024;

/// Function ids: plain functions first, then generic instances in creation
/// order (the order they are lowered and pushed in).
#[derive(Default)]
struct FnTable {
    plain: BTreeMap<NodeId, FuncId>,
    generic: std::collections::BTreeSet<NodeId>,
    instances: BTreeMap<(NodeId, String), FuncId>,
    /// Recursive type → its deep clone function.
    clones: BTreeMap<String, FuncId>,
    queue: Vec<Queued>,
    next: FuncId,
    /// RFC-INVARIANTS-1: struct → its synthetic invariant methods (in
    /// clause order), and method item → the struct of its `impl`.
    invariants: BTreeMap<NodeId, Vec<NodeId>>,
    method_owner: BTreeMap<NodeId, NodeId>,
}

#[derive(Clone)]
enum Queued {
    Instance(NodeId, Instance),
    Ready(Box<Function>),
    Clone(String, Type),
}

// TYP-13.1: specialize borrowed slice parameters by backing array.
// The actual ABI stays Ptr for arrays and Obj for Vec; the length lives in
// the instance, never in an untyped pointer or a copied heap object.
#[derive(Clone, Debug, Default)]
struct Instance {
    subst: Subst,
    arrays: BTreeMap<usize, usize>,
}

fn shared_inner(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Ref {
            mutable: false,
            inner,
        } => Some(inner),
        _ => None,
    }
}

impl FnTable {
    fn instance(&mut self, item: NodeId, instance: Instance) -> FuncId {
        let key = (item, format!("{instance:?}"));
        if let Some(id) = self.instances.get(&key) {
            return *id;
        }
        let id = self.next;
        self.next += 1;
        self.instances.insert(key, id);
        self.queue.push(Queued::Instance(item, instance));
        id
    }

    /// The function that deep-clones the recursive type `t`.
    fn clone_fn(&mut self, t: &Type) -> FuncId {
        let key = format!("{t:?}");
        if let Some(id) = self.clones.get(&key) {
            return *id;
        }
        let id = self.next;
        self.next += 1;
        // Two modules may name a type alike: the rank keeps names distinct.
        let mut name = format!("$clone<{t}>");
        let same = self
            .queue
            .iter()
            .filter(|q| matches!(q, Queued::Clone(_, o) if o.to_string() == t.to_string()))
            .count();
        if same > 0 {
            name.push_str(&format!("#{same}"));
        }
        self.clones.insert(key, id);
        self.queue.push(Queued::Clone(name, t.clone()));
        id
    }

    /// A synthesized function, at its place in the id order.
    fn ready(&mut self, make: impl FnOnce(FuncId) -> Function) -> FuncId {
        let id = self.next;
        self.next += 1;
        self.queue.push(Queued::Ready(Box::new(make(id))));
        id
    }
}

struct LoopCtx {
    break_to: BlockId,
    continue_to: BlockId,
    /// OWN-6.8 / P2: length of `loop_wb` when this loop was entered; a
    /// `break` or `continue` of this loop writes back the entries from here.
    wb_base: usize,
    owner_base: usize,
}

/// Start of an aggregate part in the element's heap word vector.
#[derive(Clone, Copy)]
enum LeafBase {
    Static(u64),
    Dynamic(Local),
}

/// OWN-6.8 / P2: a `&mut` item of `for x in &mut v` lent as a private copy
/// for one iteration: scalar slot or materialized aggregate, stored back
/// into `v[i]` on **every** exit of the iteration (end of body, `continue`,
/// `break`, `return`, `?`), so the copy is never observable (RFC §2.1).
struct LoopWriteBack {
    h: Local,
    i: Local,
    ty: Type,
    addr: Local,
    agg: Option<Local>,
    /// Leaf index of the lent part inside the element's word vector `agg`
    /// (0 for a whole element; L-OWN-020-1: `&mut v[i].f`).
    base: LeafBase,
    /// RFC-UI-LANG-1 P3: a `get_mut` view of map `h`: `(key, present)`; the
    /// copy at `addr` is stored back under `key` when the entry was present.
    map: Option<(Local, Local)>,
    /// P3: the values vector of a `for (k, v) in &mut m` snapshot, committed
    /// into map `h` (`MapSetVals`) on any exit of the loop.
    commit: Option<Local>,
    /// P3: a `get_mut` view not consumed by a `match`: it ends with its
    /// statement.
    stmt: bool,
}

/// Where a value lives.
enum Place {
    /// A scalar local (register).
    Reg(Local),
    /// IR v1.3: element `i` of the heap vector `h` (scalar elements).
    VecElem { h: Local, i: Local, ty: Ty },
    /// T14: (part of) an aggregate element of a `Vec`. The vector holds one
    /// handle per element, to a word vector `o` with one word per scalar
    /// leaf; this place is the leaves `base..` of type `ty` in `o`.
    VecAgg { o: Local, base: LeafBase, ty: Type },
    /// Memory at `addr + off`, holding a value of type `ty`.
    Mem { addr: Local, off: u32, ty: Type },
}

struct FnLower<'a> {
    checked: &'a CheckedProgram,
    layouts: &'a Layouts<'a>,
    ids: &'a std::cell::RefCell<FnTable>,
    /// Type arguments of this instance (empty for a plain function).
    subst: Subst,
    locals: Vec<Ty>,
    stack: Vec<StackSlot>,
    blocks: Vec<Block>,
    cur: BlockId,
    /// (declaration span, name) → (slot, checker type). Aggregate variables
    /// hold the address of their own storage.
    vars: BTreeMap<(Span, String), (Local, Type)>,
    /// Pending per-iteration write-backs of `for x in &mut v` (OWN-6.8 / P2).
    loop_wb: Vec<LoopWriteBack>,
    /// OWN-6.8 / P1: `Some(mutable)` while binding the patterns of a match on
    /// a reference: bindings are the addresses (or handles) of the matched
    /// parts, never copies.
    bind_ref: Option<bool>,
    /// `let` scalars whose address is taken (`&x`, `&mut x`): they live in a
    /// stack slot from their declaration on, `mem_vars` holds those slots.
    borrowed: std::collections::BTreeSet<(Span, String)>,
    mem_vars: std::collections::BTreeSet<Local>,
    /// `&mut v[i]` of an aggregate `Vec` element: a private copy is lent to
    /// the call and stored back after it (Core 1.0 cannot keep a borrow past
    /// a call). `wb_marks` opens one frame per user call being lowered.
    writebacks: Vec<(Local, LeafBase, Type, Local)>,
    wb_marks: Vec<usize>,
    loops: Vec<LoopCtx>,
    ret: Type,
    /// Hidden result address when the function returns an aggregate.
    sret: Option<Local>,
    /// The current block follows a terminator: nothing emitted there runs.
    dead: bool,
    /// IR name: the plain name of a free function, `S::m` for a method.
    name: String,
    /// RFC-CONTRACTS-1 clauses, and the parameters' entry copies that
    /// `ensures` reads (CON-3: their value on entry).
    contracts: Vec<ast::Contract>,
    entry_params: Vec<((Span, String), (Local, Type))>,
    /// Re-entrancy guard: an `ensures` is lowered once per return point.
    in_ensures: bool,
    /// Amendment 1: the parameters a violation message shows (by their
    /// declared, unsubstituted type), and how `result` is shown.
    shown_params: Vec<((Span, String), Shown)>,
    shown_result: Option<Shown>,
    /// RFC-INVARIANTS-1 INV-3: a `&mut self` method of a struct with
    /// invariants: (struct, receiver address), checked at every return.
    inv_receiver: Option<(NodeId, Local)>,
    /// IR v1.15: which erased pointer is the root `State` (checked nominal
    /// type), and the same marks for the hidden result and `migrate`'s source.
    state_param: Option<u32>,
    state_result: bool,
    migrate_param: bool,
    /// The operation being lowered, and the lines of those that can panic.
    point: Span,
    /// The function's own item.
    item: Span,
    points: Vec<crate::lines::Point>,
    /// IR v1.23: the owners of host handles (drop flag, slot, type), in
    /// declaration order: the parameters and active match bindings and top-level
    /// `let`s. Each one still flagged is dropped at every return, as Rust
    /// drops it; a move clears its flag.
    owners: Vec<(Local, Local, Type)>,
    /// Block nesting while lowering the body (1 = the body itself).
    depth: u32,
    /// The next `expr` produces a value that is moved into an owner (a
    /// binding, an argument, the result): a handle temporary is allowed.
    consuming: bool,
    /// How the call being lowered consumes the future it may create.
    future: FutureUse,
    /// The module uses `task::timeout`: every wait can be cancelled.
    timeouts: bool,
    /// A handle left its owner in this statement and no call has taken it.
    moved: bool,
    /// Loop depth of the `for` consuming a vector of host handles: the
    /// elements it has not reached yet have no drop point but its end.
    draining: Option<usize>,
    /// Parameters owning a handle, registered by `run` once every parameter
    /// slot exists (a drop flag is an ordinary local after them).
    param_owners: Vec<(Local, Type)>,
}

impl<'a> FnLower<'a> {
    /// Whether the value of `a` can be given to another fiber.
    fn crosses(&self, a: &Expr) -> bool {
        self.type_of(a).is_ok_and(|t| {
            !Layouts::is_agg(&t)
                && matches!(
                    opaque_kind(&t),
                    None | Some(Ok(Opaque::TcpListener
                        | Opaque::TcpStream
                        | Opaque::JoinHandle
                        | Opaque::ChannelI64
                        | Opaque::SenderI64
                        | Opaque::ReceiverI64))
                )
        })
    }

    /// IR v1.23: evaluate `a` as a value moved into a new owner.
    fn moved_value(&mut self, a: &Expr) -> R<Local> {
        self.consuming = true;
        let v = self.expr(a);
        self.consuming = false;
        let v = v?;
        self.note_move(a)?;
        Ok(v)
    }

    /// A path to a handle owner, evaluated by value, moves it: its drop flag
    /// is cleared (the new owner drops it).
    fn note_move(&mut self, a: &Expr) -> R<()> {
        // The value still holding it would drop a part moved out of it.
        if matches!(
            a.kind,
            ExprKind::TupleIndex { .. }
                | ExprKind::Field { .. }
                | ExprKind::Index { .. }
                | ExprKind::Unary {
                    op: ast::UnOp::Deref,
                    ..
                }
        ) && self.owns(&self.type_of(a)?)?
        {
            return unsupported("a host handle moved out of a tuple, field, element or reference");
        }
        let var = match &a.kind {
            ExprKind::Path(p) if self.unit_variant(p).is_none() && self.const_of(p).is_none() => {
                self.var_of_path(p).ok()
            }
            ExprKind::SelfValue => match self.checked.facts.resolutions.get(&a.id) {
                Some(Resolution::Local { name, decl, .. }) => {
                    self.vars.get(&(*decl, name.clone())).cloned()
                }
                _ => None,
            },
            _ => None,
        };
        let Some((slot, t)) = var else {
            return Ok(());
        };
        if let Some((flag, _, _)) = self.owners.iter().find(|(_, s, _)| *s == slot).cloned() {
            self.emit(Inst::Const {
                dst: flag,
                value: Const::Bool(false),
            });
            self.moved = true;
        } else if self.owns(&t)? {
            return unsupported(format!(
                "a `{t}` moved while another value owns its handles"
            ));
        }
        Ok(())
    }

    /// After a point where the fiber waited: leave the function, releasing
    /// what it owns as a `return` would, if a deadline cancelled its future.
    fn check_cancel(&mut self) -> R<()> {
        if !self.timeouts || self.dead {
            return Ok(());
        }
        if self.moved {
            return unsupported("a wait after a host handle moved, with `task::timeout`");
        }
        let cancelled = self.new_local(Ty::Bool);
        self.emit(Inst::Cancelled { dst: cancelled });
        let (stop, go) = (self.new_block(), self.new_block());
        self.set_term(Term::Branch {
            cond: cancelled,
            then_to: stop,
            else_to: go,
        });
        self.switch_to(stop);
        self.flush_wb(0)?;
        self.drop_since(0)?;
        self.set_term(Term::Cancel);
        self.switch_to(go);
        Ok(())
    }

    /// Register a new owner of a handle, flagged as holding it.
    fn own(&mut self, slot: Local, t: &Type) -> R<()> {
        if !self.owns(t)? {
            return Ok(());
        }
        let flag = self.new_local(Ty::Bool);
        self.emit(Inst::Const {
            dst: flag,
            value: Const::Bool(true),
        });
        self.owners.push((flag, slot, t.clone()));
        Ok(())
    }

    /// Drop every owner still flagged, last declared first (Rust's order).
    fn drop_since(&mut self, base: usize) -> R<()> {
        if self.dead {
            return Ok(());
        }
        for index in (base..self.owners.len()).rev() {
            let (flag, slot, t) = self.owners[index].clone();
            let (yes, join) = (self.new_block(), self.new_block());
            self.set_term(Term::Branch {
                cond: flag,
                then_to: yes,
                else_to: join,
            });
            self.switch_to(yes);
            self.drop_value(slot, &t)?;
            self.set_term(Term::Jump(join));
            self.switch_to(join);
        }
        Ok(())
    }

    fn host_drop(&mut self, k: Opaque, h: Local) -> R<()> {
        if k == Opaque::JoinHandle {
            // CONC-3.5: an unjoined thread is waited for.
            self.emit(Inst::Join {
                dst: None,
                handle: h,
            });
            return Ok(());
        }
        let name = drop_op_name(k);
        let (ok, _, message) = self.host_op(&name, vec![h])?;
        self.stop_unless(&name, ok, message);
        Ok(())
    }

    /// Emit one call of the standard table's operation `name`.
    fn host_op(&mut self, name: &str, args: Vec<Local>) -> R<(Local, Option<Local>, Local)> {
        let table = crate::ir::std_host_table();
        let (op, sig) = table
            .ops
            .iter()
            .enumerate()
            .find(|(_, s)| s.name == name)
            .ok_or_else(|| LowerError::MissingFact(format!("std host op `{name}`")))?;
        let ok = self.new_local(Ty::Bool);
        let message = self.new_local(Ty::Obj);
        let value = (sig.ret != HostTy::Unit).then(|| self.new_local(sig.ret.local_ty()));
        self.emit(Inst::HostOpCall {
            holds_thread: false,
            op: op as u32,
            args,
            ok,
            value,
            message,
        });
        if name.ends_with("_async") {
            self.check_cancel()?;
        }
        Ok((ok, value, message))
    }

    /// An operation infallible in Ravum whose host fails stops the run with
    /// the host's message (never a made-up value).
    fn stop_unless(&mut self, path: &str, ok: Local, message: Local) {
        let (good, bad) = (self.new_block(), self.new_block());
        self.set_term(Term::Branch {
            cond: ok,
            then_to: good,
            else_to: bad,
        });
        self.switch_to(bad);
        self.emit(Inst::Print {
            stream: Stream::Note,
            arg: PrintArg::Obj(message),
        });
        self.set_term(Term::Trap(format!("host operation `{path}` failed: ")));
        self.switch_to(good);
    }

    /// A handle operand: a borrow (`&s`, `&mut s`, a `&T` variable) is the
    /// handle word; a value is moved into the operation.
    fn handle_arg(&mut self, a: &Expr) -> R<Local> {
        if matches!(self.type_of(a)?, Type::Ref { .. }) {
            self.expr(a)
        } else {
            self.moved_value(a)
        }
    }

    /// The same word read as another one-word type (channel elements cross
    /// the host table as `i64`).
    fn retype(&mut self, v: Local, from: Ty, to: Ty) -> Local {
        if from == to {
            return v;
        }
        self.stack.push(StackSlot { size: 8, align: 8 });
        let slot = (self.stack.len() - 1) as u32;
        let addr = self.new_local(Ty::Ptr);
        self.emit(Inst::StackAddr { dst: addr, slot });
        let zero = self.u64_const(0);
        self.emit(Inst::Store {
            ty: Ty::U64,
            addr,
            offset: 0,
            src: zero,
        });
        self.emit(Inst::Store {
            ty: from,
            addr,
            offset: 0,
            src: v,
        });
        let dst = self.new_local(to);
        self.emit(Inst::Load {
            dst,
            ty: to,
            addr,
            offset: 0,
        });
        dst
    }

    /// Whether a tuple argument can cross to another thread: it holds a
    /// channel end, and each element is one value that owns no frame memory.
    fn crossing_tuple(&self, t: &Type) -> R<bool> {
        let items: Vec<Type> = match t {
            Type::Tuple(items) => items.clone(),
            Type::Nominal { def, .. } if self.checked.facts.structs.contains_key(def) => self
                .layouts
                .fields(t)?
                .into_iter()
                .map(|(_, t)| t)
                .collect(),
            _ => return Ok(false),
        };
        let mut crossing = false;
        for item in &items {
            if Layouts::is_agg(item)
                || matches!(map_ty(item)?, Ty::Ptr | Ty::Unit)
                || !channel_end(item) && self.owns(item)?
            {
                return Ok(false);
            }
            crossing |= channel_end(item);
        }
        Ok(crossing)
    }

    /// A frame is private to its fiber, so a tuple crosses as its elements:
    /// a shim rebuilds it in the new fiber's frame and calls `func`, which
    /// owns it. Returns the shim and the elements read from `addr`.
    fn tuple_shim(
        &mut self,
        func: FuncId,
        addr: Local,
        t: &Type,
        ret: Ty,
    ) -> R<(FuncId, Vec<Local>)> {
        let layout = self.layouts.layout(t)?;
        let mut leaves = Vec::new();
        let mut locals = Vec::new();
        let mut stores = Vec::new();
        for (offset, ft) in self.layouts.fields(t)? {
            let ty = map_ty(&ft)?;
            let leaf = self.new_local(ty);
            self.emit(Inst::Load {
                dst: leaf,
                ty,
                addr,
                offset,
            });
            stores.push((ty, offset, locals.len() as Local));
            locals.push(ty);
            leaves.push(leaf);
        }
        let params = locals.len() as u32;
        let tuple = params as Local;
        locals.push(Ty::Ptr);
        let mut insts = vec![Inst::StackAddr {
            dst: tuple,
            slot: 0,
        }];
        insts.extend(stores.into_iter().map(|(ty, offset, src)| Inst::Store {
            ty,
            addr: tuple,
            offset,
            src,
        }));
        let result = (ret != Ty::Unit).then(|| {
            locals.push(ret);
            tuple + 1
        });
        insts.push(Inst::Call {
            dst: result,
            func,
            args: vec![tuple],
        });
        let id = self.ids.borrow_mut().ready(|id| Function {
            name: format!("spawn$tuple{id}"),
            params,
            ret,
            locals,
            blocks: vec![Block {
                insts,
                term: Term::Return(result),
            }],
            stack: vec![StackSlot {
                size: layout.size.max(1),
                align: layout.align.max(1),
            }],
            state_param: None,
            state_result: false,
            migrate_param: false,
            lines: Default::default(),
        });
        Ok((id, leaves))
    }

    /// IR v1.23 (DEC-1220-1): `std::sync` channels and blocking
    /// `std::net` TCP through the standard table's handle operations.
    fn handle_host_call(&mut self, e: &Expr, path: &str, args: &[Expr]) -> R<Local> {
        let arity = |n: usize| {
            if args.len() == n {
                Ok(())
            } else {
                Err(LowerError::MissingFact(format!("arity of `{path}`")))
            }
        };
        let missing = || LowerError::MissingFact(format!("value of `{path}`"));
        match path {
            "std::thread::spawn" => {
                arity(2)?;
                self.owns(&self.type_of(e)?)?;
                let item =
                    *self.checked.facts.spawn_targets.get(&e.id).ok_or_else(|| {
                        LowerError::MissingFact("target of `thread::spawn`".into())
                    })?;
                let t = self.type_of(&args[1])?;
                let tuple = Layouts::is_agg(&t);
                if tuple && !self.crossing_tuple(&t)? {
                    return unsupported(format!("`thread::spawn` of an aggregate argument `{t}`"));
                }
                let mut func = self.func_for_call(e, item, std::slice::from_ref(&t))?;
                let arg = self.moved_value(&args[1])?;
                let args = if tuple {
                    let Type::Nominal { args: result, .. } = self.type_of(e)? else {
                        return Err(LowerError::MissingFact("type of a `JoinHandle`".into()));
                    };
                    let ret = map_ty(&result[0])?;
                    let (shim, leaves) = self.tuple_shim(func, arg, &t, ret)?;
                    func = shim;
                    leaves
                } else {
                    vec![arg]
                };
                let dst = self.new_local(Ty::Handle(Opaque::JoinHandle));
                self.emit(Inst::Spawn { dst, func, args });
                Ok(dst)
            }
            "std::thread::join" => {
                arity(1)?;
                let handle = self.moved_value(&args[0])?;
                let dst = self.new_local(map_ty(&self.type_of(e)?)?);
                self.emit(Inst::Join {
                    dst: Some(dst),
                    handle,
                });
                Ok(dst)
            }
            "std::sync::channel" => {
                arity(0)?;
                let (ok, v, m) = self.host_op(path, vec![])?;
                self.stop_unless(path, ok, m);
                v.ok_or_else(missing)
            }
            "std::sync::sender" | "std::sync::clone_sender" | "std::sync::receiver" => {
                arity(1)?;
                let h = self.handle_arg(&args[0])?;
                let (ok, v, m) = self.host_op(path, vec![h])?;
                self.stop_unless(path, ok, m);
                v.ok_or_else(missing)
            }
            "std::sync::send" => {
                arity(2)?;
                let h = self.handle_arg(&args[0])?;
                let t = self.type_of(&args[1])?;
                if !channel_element(&t) {
                    return unsupported(format!("`sync::send` of a `{t}`"));
                }
                let x = self.moved_value(&args[1])?;
                let x = self.retype(x, map_ty(&t)?, Ty::I64);
                let (ok, v, m) = self.host_op(path, vec![h, x])?;
                self.stop_unless(path, ok, m);
                v.ok_or_else(missing)
            }
            "std::sync::recv" => {
                arity(1)?;
                let h = self.handle_arg(&args[0])?;
                let (ok, present, m) = self.host_op("std::sync::recv_ready", vec![h])?;
                self.stop_unless(path, ok, m);
                let present = present.ok_or_else(missing)?;
                let t = self.type_of(e)?;
                let Type::Option(elem) = &t else {
                    return Err(missing());
                };
                let word = self.int_const(Ty::I64, 0)?;
                let (take, join) = (self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: present,
                    then_to: take,
                    else_to: join,
                });
                self.switch_to(take);
                let (ok, got, m) = self.host_op("std::sync::recv_take", vec![h])?;
                self.stop_unless(path, ok, m);
                let got = got.ok_or_else(missing)?;
                self.emit(Inst::Copy {
                    dst: word,
                    src: got,
                });
                self.set_term(Term::Jump(join));
                self.switch_to(join);
                let value = self.retype(word, Ty::I64, map_ty(elem)?);
                self.option_of(&t, present, value)
            }
            "std::net::listen" | "std::net::connect_async" | "std::net::connect" => {
                arity(1)?;
                let a = self.text_handle(&args[0])?;
                let (ok, v, m) = self.host_op(path, vec![a])?;
                self.host_result(e, path, ok, v, m)
            }
            "std::net::connect_timeout" | "std::net::connect_timeout_async" => {
                arity(2)?;
                let a = self.text_handle(&args[0])?;
                let n = self.expr(&args[1])?;
                let (ok, v, m) = self.host_op(path, vec![a, n])?;
                self.host_result(e, path, ok, v, m)
            }
            "std::net::set_timeout" => {
                arity(2)?;
                let h = self.handle_arg(&args[0])?;
                let n = self.expr(&args[1])?;
                let (ok, v, m) = self.host_op(path, vec![h, n])?;
                self.host_result(e, path, ok, v, m)
            }
            "std::http::method" | "std::http::path" | "std::http::body" => {
                arity(1)?;
                let h = self.handle_arg(&args[0])?;
                let (ok, v, m) = self.host_op(path, vec![h])?;
                self.stop_unless(path, ok, m);
                v.ok_or_else(missing)
            }
            "std::net::accept_async"
            | "std::net::accept"
            | "std::http::read_request_async"
            | "std::http::read_request" => {
                arity(1)?;
                let h = self.handle_arg(&args[0])?;
                let (ok, v, m) = self.host_op(path, vec![h])?;
                self.host_result(e, path, ok, v, m)
            }
            "std::net::local_port" => {
                arity(1)?;
                let h = self.handle_arg(&args[0])?;
                let (ok, v, m) = self.host_op(path, vec![h])?;
                self.stop_unless(path, ok, m);
                let v = v.ok_or_else(missing)?;
                let port = self.new_local(Ty::U16);
                self.emit(Inst::Cast {
                    dst: port,
                    src: v,
                    from: Ty::U64,
                    to: Ty::U16,
                });
                Ok(port)
            }
            "std::net::read_line_async" | "std::net::read_line" | "std::http::header" => {
                let header = path == "std::http::header";
                arity(if header { 2 } else { 1 })?;
                let h = self.handle_arg(&args[0])?;
                let (ok, present, m) = if header {
                    let name = self.text_handle(&args[1])?;
                    self.host_op("std::http::header_ready", vec![h, name])?
                } else {
                    self.host_op(
                        if path.ends_with("_async") {
                            "std::net::read_line_ready_async"
                        } else {
                            "std::net::read_line_ready"
                        },
                        vec![h],
                    )?
                };
                let present = present.ok_or_else(missing)?;
                let line = self.new_local(Ty::Obj);
                self.emit(Inst::HeapText {
                    dst: line,
                    text: String::new(),
                });
                let (take, join) = (self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: present,
                    then_to: take,
                    else_to: join,
                });
                self.switch_to(take);
                let (tok, got, tm) = self.host_op(
                    if header {
                        "std::http::header_take"
                    } else {
                        "std::net::read_line_take"
                    },
                    vec![h],
                )?;
                self.stop_unless(path, tok, tm);
                let got = got.ok_or_else(missing)?;
                self.emit(Inst::Copy {
                    dst: line,
                    src: got,
                });
                self.set_term(Term::Jump(join));
                self.switch_to(join);
                let t = self.type_of(e)?;
                if header {
                    self.stop_unless(path, ok, m);
                    return self.option_of(&t, present, line);
                }
                let (_, opt_t) = self
                    .layouts
                    .variant_fields(&t, 0)?
                    .into_iter()
                    .next()
                    .ok_or_else(|| LowerError::MissingFact("read_line Ok payload".into()))?;
                let opt = self.option_of(&opt_t, present, line)?;
                self.host_result(e, path, ok, Some(opt), m)
            }
            "std::net::read_exact_async" | "std::net::read_exact" => {
                arity(2)?;
                let h = self.handle_arg(&args[0])?;
                if self.ty_of(&args[1])? != Ty::Usize {
                    return Err(LowerError::MissingFact("read_exact count type".into()));
                }
                let n = self.expr(&args[1])?;
                let count = self.new_local(Ty::U64);
                self.emit(Inst::Cast {
                    dst: count,
                    src: n,
                    from: Ty::Usize,
                    to: Ty::U64,
                });
                let (ok, v, m) = self.host_op(path, vec![h, count])?;
                self.host_result(e, path, ok, v, m)
            }
            "std::http::get_async"
            | "std::http::get"
            | "std::http::post_async"
            | "std::http::post" => {
                arity(
                    if matches!(path, "std::http::get" | "std::http::get_async") {
                        1
                    } else {
                        3
                    },
                )?;
                let mut vals = Vec::new();
                for a in args {
                    vals.push(self.text_handle(a)?);
                }
                let (ok, v, m) = self.host_op(path, vals)?;
                self.host_result(e, path, ok, v, m)
            }
            "std::http::status" | "std::http::response_body" => {
                arity(1)?;
                let h = self.handle_arg(&args[0])?;
                let (ok, v, m) = self.host_op(path, vec![h])?;
                self.stop_unless(path, ok, m);
                let v = v.ok_or_else(missing)?;
                if path == "std::http::response_body" {
                    return Ok(v);
                }
                let status = self.new_local(Ty::U16);
                self.emit(Inst::Cast {
                    dst: status,
                    src: v,
                    from: Ty::U64,
                    to: Ty::U16,
                });
                Ok(status)
            }
            "std::http::respond_async" | "std::http::respond" => {
                arity(4)?;
                let h = self.handle_arg(&args[0])?;
                let status = self.expr(&args[1])?;
                let wide = self.new_local(Ty::U64);
                self.emit(Inst::Cast {
                    dst: wide,
                    src: status,
                    from: Ty::U16,
                    to: Ty::U64,
                });
                let mime = self.text_handle(&args[2])?;
                let body = self.text_handle(&args[3])?;
                let (ok, v, m) = self.host_op(path, vec![h, wide, mime, body])?;
                self.host_result(e, path, ok, v, m)
            }
            "std::net::write_str_async" | "std::net::write_str" => {
                arity(2)?;
                let h = self.handle_arg(&args[0])?;
                let text = self.text_handle(&args[1])?;
                let (ok, v, m) = self.host_op(path, vec![h, text])?;
                self.host_result(e, path, ok, v, m)
            }
            _ => unsupported(format!("builtin `{path}`")),
        }
    }
    /// IR v1.15: mark the pointers the checked types prove to be the root
    /// `State`: a `&State`/`&mut State` parameter, an aggregate result whose
    /// type is `State`, and `migrate`'s `T` parameter. The IR erases both to
    /// `Ptr`; a host entry must not guess a buffer size from a raw shape.
    fn mark_host_state(&mut self, f: &FnItem, sig: &ravum_lang_sema::facts::FnSig) {
        let root = &self.checked.program.root.items;
        let state_def = root.iter().find_map(|item| match &item.kind {
            ast::ItemKind::Struct(st) if st.name.name == "State" => Some(item.id),
            ast::ItemKind::Enum(en) if en.name.name == "State" => Some(item.id),
            _ => None,
        });
        let Some(state_def) = state_def else {
            return;
        };
        let is_state = |ty: &Type| matches!(ty, Type::Nominal { def, args, .. } if *def == state_def && args.is_empty());
        self.state_param = sig
            .params
            .iter()
            .position(|p| matches!(&p.ty, Type::Ref { inner, .. } if is_state(inner.as_ref())))
            .map(|index| index as u32);
        self.state_result = is_state(&sig.ret);
        self.migrate_param = f.name.name == "migrate"
            && sig.params.len() == 1
            && matches!(&sig.params[0].ty, Type::Nominal { args, .. } if args.is_empty());
    }

    fn new(
        checked: &'a CheckedProgram,
        layouts: &'a Layouts<'a>,
        ids: &'a std::cell::RefCell<FnTable>,
        item: &'a ast::Item,
        f: &FnItem,
        instance: Instance,
    ) -> R<Self> {
        let Instance { subst, arrays } = instance;
        let sig0 =
            checked.facts.fn_sigs.get(&item.id).ok_or_else(|| {
                LowerError::MissingFact(format!("signature of `{}`", f.name.name))
            })?;
        if (0..sig0.generics.len()).any(|i| !subst.contains_key(&i)) {
            return unsupported("generic function without its type arguments");
        }
        let mut sig = sig0.clone();
        sig.ret = substitute(&sig.ret, &subst);
        // IR v1.26: an `async fn` is an ordinary function; its future is only
        // ever consumed where it is created.
        if f.is_async {
            if let Type::Nominal { args, .. } = &sig.ret {
                if let [out] = args.as_slice() {
                    sig.ret = out.clone();
                }
            }
        }
        for (i, p) in sig.params.iter_mut().enumerate() {
            p.ty = substitute(&p.ty, &subst);
            if let Some(&len) = arrays.get(&i) {
                let Some(Type::Slice(elem)) = shared_inner(&p.ty) else {
                    return unsupported("array specialization of a non-slice parameter");
                };
                p.ty = Type::Ref {
                    mutable: false,
                    inner: Box::new(Type::Array {
                        elem: elem.clone(),
                        len,
                    }),
                };
            }
        }
        let sig = &sig;
        // A method: the receiver is the first parameter (`self` by value, or
        // `&self`/`&mut self` as an address); its IR name is its path
        // (`S::m`) so that two types' methods never share a name.
        let path = sig
            .rust_path
            .strip_prefix("crate::")
            .unwrap_or(&sig.rust_path);
        let mut name = if path.contains("::") {
            path.to_string()
        } else {
            f.name.name.clone()
        };
        if !subst.is_empty() {
            let args: Vec<String> = subst.values().map(|t| t.to_string()).collect();
            name = format!("{name}<{}>", args.join(", "));
        }
        for (index, len) in arrays {
            name.push_str(&format!("$slice{index}_{len}"));
        }
        let mut me = FnLower {
            subst,
            ret: sig.ret.clone(),
            name,
            contracts: f.contracts.clone(),
            shown_params: sig0
                .params
                .iter()
                .filter(|p| !p.is_receiver)
                .filter_map(|p| {
                    contracts::shown(&p.ty, true).map(|s| ((item.span, p.name.clone()), s))
                })
                .collect(),
            shown_result: contracts::shown(&sig0.ret, true),
            point: item.span,
            item: item.span,
            ..Self::empty(checked, layouts, ids)
        };
        me.mark_host_state(f, sig);
        map_ty(&sig.ret)?;
        // Core 1.0 returns only `&'static str` (E-OWN-REF-ESCAPE otherwise):
        // a heap handle. A pointer return stays refused.
        if matches!(sig.ret, Type::Ref { .. }) && map_ty(&sig.ret)? != Ty::Obj {
            return unsupported("function returning a reference");
        }
        if Layouts::is_agg(&sig.ret) {
            layouts.layout(&sig.ret)?;
            me.sret = Some(me.new_local(Ty::Ptr));
        }
        let mut param_owners = Vec::new();
        for p in &sig.params {
            if let Type::Ref { inner, .. } = &p.ty {
                if matches!(map_ty(&p.ty)?, Ty::Obj | Ty::Handle(_)) {
                    // `&String`/`&mut Vec<T>`: the handle itself.
                } else if !Layouts::is_agg(inner) && !plain_scalar(map_ty(inner)?) {
                    return unsupported("reference to a scalar parameter");
                } else {
                    layouts.layout(inner)?;
                }
            } else if Layouts::is_agg(&p.ty) {
                layouts.layout(&p.ty)?;
            }
            let ty = map_ty(&p.ty)?;
            let l = me.new_local(ty);
            me.vars
                .insert((item.span, p.name.clone()), (l, p.ty.clone()));
            param_owners.push((l, p.ty.clone()));
        }
        me.param_owners = param_owners;
        if matches!(sig.receiver, Some(ast::Receiver::Exclusive)) {
            let t = ids.borrow();
            if let Some(def) = t.method_owner.get(&item.id) {
                if t.invariants.contains_key(def) {
                    me.inv_receiver = Some((*def, 0));
                }
            }
        }
        Ok(me)
    }

    /// A function with no parameter, local or instruction yet.
    fn empty(
        checked: &'a CheckedProgram,
        layouts: &'a Layouts<'a>,
        ids: &'a std::cell::RefCell<FnTable>,
    ) -> Self {
        FnLower {
            checked,
            layouts,
            ids,
            subst: Subst::default(),
            locals: Vec::new(),
            stack: Vec::new(),
            blocks: vec![Block {
                insts: Vec::new(),
                term: Term::Unreachable,
            }],
            cur: 0,
            vars: BTreeMap::new(),
            loop_wb: Vec::new(),
            bind_ref: None,
            borrowed: std::collections::BTreeSet::new(),
            mem_vars: std::collections::BTreeSet::new(),
            writebacks: Vec::new(),
            wb_marks: Vec::new(),
            loops: Vec::new(),
            ret: Type::Unit,
            sret: None,
            dead: false,
            name: String::new(),
            contracts: Vec::new(),
            entry_params: Vec::new(),
            in_ensures: false,
            shown_params: Vec::new(),
            shown_result: None,
            inv_receiver: None,
            state_param: None,
            state_result: false,
            migrate_param: false,
            point: Span::dummy(),
            item: Span::dummy(),
            points: Vec::new(),
            owners: Vec::new(),
            depth: 0,
            consuming: false,
            future: FutureUse::Stored,
            timeouts: layouts.timeouts,
            moved: false,
            draining: None,
            param_owners: Vec::new(),
        }
    }

    /// The deep clone of one recursive heap type, `fn(Obj) -> Obj`: the
    /// recursion happens at run time (bounded by the call depth limit), not
    /// while lowering.
    fn clone_function(mut self, name: String, t: &Type) -> R<Function> {
        let h = self.new_local(Ty::Obj);
        let out = self.clone_object(h, t)?;
        self.set_term(Term::Return(Some(out)));
        Ok(Function {
            name,
            params: 1,
            ret: Ty::Obj,
            locals: self.locals,
            blocks: self.blocks,
            stack: self.stack,
            state_param: None,
            state_result: false,
            migrate_param: false,
            lines: Default::default(),
        })
    }

    fn run(mut self, f: &FnItem) -> R<Function> {
        let params = self.locals.len() as u32;
        // IR v1.23: a handle passed by value is owned by the callee.
        for (l, t) in std::mem::take(&mut self.param_owners) {
            self.own(l, &t)?;
        }
        if f.is_async && !self.contracts.is_empty() {
            return unsupported("contracts on an `async fn`");
        }
        // CON-3: `ensures` sees the parameters as they were on entry.
        if self
            .contracts
            .iter()
            .any(|c| c.kind == ast::ContractKind::Ensures)
        {
            let keys: Vec<_> = self
                .vars
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            for (k, (l, t)) in keys {
                if matches!(t, Type::Ref { .. }) {
                    continue; // a reference is read as is
                }
                let c = if Layouts::is_agg(&t) {
                    self.snapshot(l, &t)?
                } else {
                    let c = self.new_local(map_ty(&t)?);
                    self.emit(Inst::Copy { dst: c, src: l });
                    c
                };
                self.entry_params.push((k, (c, t)));
            }
        }
        // CON-5: `requires`, in order, after the arguments.
        let reqs: Vec<ast::Contract> = self
            .contracts
            .iter()
            .filter(|c| c.kind == ast::ContractKind::Requires)
            .cloned()
            .collect();
        for c in &reqs {
            self.contract_check(c)?;
        }
        self.borrowed = borrowed_locals(self.checked, &f.body);
        let v = self.block(&f.body)?;
        let term = self.return_term(v)?;
        self.terminate(term);
        let ret = if self.sret.is_some() {
            Ty::Unit
        } else {
            map_ty(&self.ret)?
        };
        Ok(Function {
            name: self.name.clone(),
            params,
            ret,
            locals: self.locals,
            blocks: prune_unreachable(self.blocks),
            stack: self.stack,
            state_param: self.state_param,
            state_result: self.state_result,
            migrate_param: self.migrate_param,
            lines: Lines::new(self.layouts.files.clone(), self.points),
        })
    }

    /// Evaluate one clause; continue when true, trap with its message
    /// otherwise (CON-5/CON-6).
    fn contract_check(&mut self, c: &ast::Contract) -> R<()> {
        self.at(c.expr.span, |me| me.contract_check_here(c))
    }

    fn contract_check_here(&mut self, c: &ast::Contract) -> R<()> {
        let ok = self.expr(&c.expr)?;
        let (good, bad) = (self.new_block(), self.new_block());
        self.set_term(Term::Branch {
            cond: ok,
            then_to: good,
            else_to: bad,
        });
        self.switch_to(bad);
        self.contract_note(c.kind)?;
        let kind = match c.kind {
            ast::ContractKind::Requires => "requires",
            ast::ContractKind::Ensures => "ensures",
        };
        self.set_term(Term::Trap(format!("contract violated: {kind} {}", c.text)));
        self.switch_to(good);
        Ok(())
    }

    /// RFC-INVARIANTS-1: call each invariant method of struct `def` on the
    /// value at `addr`, in order; trap on the first false one, the note
    /// showing the fields (same text as the `rustc` build).
    fn check_invariants(&mut self, def: NodeId, addr: Local) -> R<()> {
        let methods = self
            .ids
            .borrow()
            .invariants
            .get(&def)
            .cloned()
            .unwrap_or_default();
        if methods.is_empty() {
            return Ok(());
        }
        let info = self
            .checked
            .facts
            .structs
            .get(&def)
            .ok_or_else(|| LowerError::MissingFact("invariant struct".into()))?;
        let texts: Vec<String> = info.invariants.iter().map(|(_, t)| t.clone()).collect();
        let fields: Vec<(String, Type)> = info
            .fields
            .iter()
            .map(|f| (f.name.clone(), f.ty.clone()))
            .collect();
        let st = Type::Nominal {
            def,
            name: info.name.clone(),
            args: Vec::new(),
        };
        for (m, text) in methods.iter().zip(texts) {
            let func = *self
                .ids
                .borrow()
                .plain
                .get(m)
                .ok_or_else(|| LowerError::MissingFact("invariant method".into()))?;
            let ok = self.new_local(Ty::Bool);
            self.emit(Inst::Call {
                dst: Some(ok),
                func,
                args: vec![addr],
            });
            let (good, bad) = (self.new_block(), self.new_block());
            self.set_term(Term::Branch {
                cond: ok,
                then_to: good,
                else_to: bad,
            });
            self.switch_to(bad);
            let mut first = true;
            for (name, fty) in &fields {
                let Some(s) = contracts::shown(fty, true) else {
                    continue;
                };
                let (off, _) = self.layouts.named_field(&st, name)?;
                let ty = map_ty(fty)?;
                let v = self.new_local(ty);
                self.emit(Inst::Load {
                    dst: v,
                    ty,
                    addr,
                    offset: off,
                });
                let sep = if first { " (" } else { ", " };
                first = false;
                self.emit(Inst::Print {
                    stream: Stream::Note,
                    arg: PrintArg::Text(format!("{sep}self.{name} = ")),
                });
                let quoted = s == Shown::Text;
                if quoted {
                    self.emit(Inst::Print {
                        stream: Stream::Note,
                        arg: PrintArg::Text("\"".into()),
                    });
                }
                self.emit(Inst::Print {
                    stream: Stream::Note,
                    arg: if quoted {
                        PrintArg::Obj(v)
                    } else {
                        PrintArg::Value { ty, src: v }
                    },
                });
                if quoted {
                    self.emit(Inst::Print {
                        stream: Stream::Note,
                        arg: PrintArg::Text("\"".into()),
                    });
                }
            }
            if !first {
                self.emit(Inst::Print {
                    stream: Stream::Note,
                    arg: PrintArg::Text(")".into()),
                });
            }
            self.set_term(Term::Trap(format!("contract violated: invariant {text}")));
            self.switch_to(good);
        }
        Ok(())
    }

    /// Amendment 1: ` (a = 1, s = "x", result = 2)` written to the trap note,
    /// the same text as the `rustc` build's message.
    fn contract_note(&mut self, kind: ast::ContractKind) -> R<()> {
        let ensures = kind == ast::ContractKind::Ensures;
        let mut shown: Vec<(String, Local, Type, Shown)> = Vec::new();
        for (key, s) in self.shown_params.clone() {
            if ensures
                && s == Shown::Text
                && !matches!(self.vars.get(&key), Some((_, Type::Ref { .. })))
            {
                continue; // owned `String`: consumed by the body
            }
            let Some((l, t)) = self.vars.get(&key).cloned() else {
                return Err(LowerError::MissingFact(format!("parameter `{}`", key.1)));
            };
            shown.push((key.1, l, t, s));
        }
        if ensures {
            if let Some(s) = self.shown_result {
                let key = self
                    .vars
                    .keys()
                    .find(|(_, n)| n == "result")
                    .cloned()
                    .ok_or_else(|| LowerError::MissingFact("`result`".into()))?;
                let (l, t) = self.vars[&key].clone();
                shown.push(("result".into(), l, t, s));
            }
        }
        if shown.is_empty() {
            return Ok(());
        }
        let note = |me: &mut Self, arg| {
            me.emit(Inst::Print {
                stream: Stream::Note,
                arg,
            })
        };
        note(self, PrintArg::Text(" (".into()));
        for (i, (name, l, t, s)) in shown.into_iter().enumerate() {
            let sep = if i == 0 { "" } else { ", " };
            note(self, PrintArg::Text(format!("{sep}{name} = ")));
            match s {
                Shown::Scalar => {
                    let ty = map_ty(&t)?;
                    note(self, PrintArg::Value { ty, src: l });
                }
                Shown::Text => {
                    note(self, PrintArg::Text("\"".into()));
                    note(self, PrintArg::Obj(l));
                    note(self, PrintArg::Text("\"".into()));
                }
            }
        }
        note(self, PrintArg::Text(")".into()));
        Ok(())
    }

    /// CON-6: every `ensures`, `result` bound to `v`, parameters read at
    /// their entry value.
    fn check_ensures(&mut self, v: Local) -> R<()> {
        let ens: Vec<ast::Contract> = self
            .contracts
            .iter()
            .filter(|c| c.kind == ast::ContractKind::Ensures)
            .cloned()
            .collect();
        if ens.is_empty() || self.dead || self.in_ensures {
            return Ok(());
        }
        self.in_ensures = true;
        let saved: Vec<_> = self
            .entry_params
            .iter()
            .map(|(k, _)| (k.clone(), self.vars.get(k).cloned()))
            .collect();
        for (k, e) in self.entry_params.clone() {
            self.vars.insert(k, e);
        }
        let ret = self.ret.clone();
        for c in &ens {
            self.vars
                .insert((c.span, "result".to_string()), (v, ret.clone()));
            let r = self.contract_check(c);
            self.vars.remove(&(c.span, "result".to_string()));
            if let Err(e) = r {
                self.in_ensures = false;
                return Err(e);
            }
        }
        for (k, old) in saved {
            match old {
                Some(o) => {
                    self.vars.insert(k, o);
                }
                None => {
                    self.vars.remove(&k);
                }
            }
        }
        self.in_ensures = false;
        Ok(())
    }

    fn return_term(&mut self, v: Local) -> R<Term> {
        // Every pending `for x in &mut v` copy is stored back first.
        self.flush_wb(0)?;
        // IR v1.23: the handles this function still owns are released.
        self.drop_since(0)?;
        self.check_ensures(v)?;
        if let Some((def, recv)) = self.inv_receiver {
            if !self.dead {
                self.at(self.item, |me| me.check_invariants(def, recv))?;
            }
        }
        if let Some(out) = self.sret {
            if !self.dead {
                let ty = self.ret.clone();
                self.copy(out, 0, v, 0, &ty)?;
            }
            return Ok(Term::Return(None));
        }
        Ok(if map_ty(&self.ret)? == Ty::Unit {
            Term::Return(None)
        } else {
            Term::Return(Some(v))
        })
    }

    // ---- helpers ---------------------------------------------------------

    fn new_local(&mut self, ty: Ty) -> Local {
        self.locals.push(ty);
        (self.locals.len() - 1) as Local
    }

    fn new_block(&mut self) -> BlockId {
        self.blocks.push(Block {
            insts: Vec::new(),
            term: Term::Unreachable,
        });
        (self.blocks.len() - 1) as BlockId
    }

    /// Record that the instruction or terminator `inst` of the current block
    /// panics at the operation being lowered.
    fn mark(&mut self, inst: u32) {
        let file = self.point.file;
        if let Some(f) = self.checked.files.get(file as usize) {
            let line = f.line_of(self.point.start);
            self.points.push((self.cur, inst, file, line));
        }
    }

    /// Lower with `span` as the operation a panic is reported at.
    fn at<T>(&mut self, span: Span, lower: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        let outer = std::mem::replace(&mut self.point, span);
        let r = lower(self);
        self.point = outer;
        r
    }

    fn emit(&mut self, i: Inst) {
        if !self.dead {
            if i.may_panic() {
                self.mark(self.blocks[self.cur as usize].insts.len() as u32);
            }
            self.blocks[self.cur as usize].insts.push(i);
        }
    }

    fn set_term(&mut self, t: Term) {
        if !self.dead {
            if matches!(t, Term::Trap(_) | Term::TrapBounds { .. }) {
                self.mark(crate::lines::TERM);
            }
            self.blocks[self.cur as usize].term = t;
        }
    }

    /// Ravum coordinates `(file, line, column)` of a source span (STD-8.1).
    fn source_point(&self, span: Span) -> (String, u32, u32) {
        match self.checked.files.get(span.file as usize) {
            Some(f) => {
                let (line, col) = f.line_col_of(span.start);
                (f.path.clone(), line, col)
            }
            None => ("<unknown>".to_string(), 0, 0),
        }
    }

    fn terminate(&mut self, t: Term) {
        self.set_term(t);
        self.cur = self.new_block();
        self.dead = true;
    }

    fn switch_to(&mut self, b: BlockId) {
        self.cur = b;
        self.dead = false;
    }

    fn type_of(&self, e: &Expr) -> R<Type> {
        let ty = self
            .checked
            .facts
            .expr_types
            .get(&e.id)
            .map(|t| substitute(t, &self.subst))
            .ok_or_else(|| {
                LowerError::MissingFact(format!("type of expression at {:?}", e.span))
            })?;
        // A forwarded slice keeps the concrete backing of its binding.
        if matches!(&ty, Type::Ref { inner, .. } if matches!(**inner, Type::Slice(_))) {
            if let ExprKind::Path(path) = &e.kind {
                return Ok(self.var_of_path(path)?.1);
            }
        }
        Ok(ty)
    }

    /// Id of the function `item` called by `e` with arguments `args` (and a
    /// receiver type first for a method): a plain function, or the instance
    /// whose type arguments match the call's types.
    fn func_for_call(&self, e: &Expr, item: NodeId, arg_types: &[Type]) -> R<FuncId> {
        let t = self.ids.borrow();
        let plain = t.plain.get(&item).copied();
        // Preserve the cheap lookup for ordinary non-generic calls.
        if let Some(id) = plain {
            if !arg_types
                .iter()
                .any(|a| matches!(shared_inner(a), Some(Type::Array { .. })))
            {
                return Ok(id);
            }
        } else if !t.generic.contains(&item) {
            return unsupported("call to a function outside the root module");
        }
        drop(t);
        let sig = self
            .checked
            .facts
            .fn_sigs
            .get(&item)
            .ok_or_else(|| LowerError::MissingFact("function signature".into()))?;
        let mut arrays = BTreeMap::new();
        let mut s = Subst::new();
        let mut ok = sig.params.len() == arg_types.len();
        for (i, (p, a)) in sig.params.iter().zip(arg_types).enumerate() {
            if let (Some(Type::Slice(t)), Some(Type::Array { elem, len })) =
                (shared_inner(&p.ty), shared_inner(a))
            {
                if !crate::mono::bind(t, elem, &mut s) {
                    return unsupported("array element incompatible with slice parameter");
                }
                arrays.insert(i, *len);
                continue;
            }
            if plain.is_none() {
                ok &= crate::mono::bind(&p.ty, a, &mut s);
            }
        }
        if let Some(id) = plain {
            return Ok(if arrays.is_empty() {
                id
            } else {
                self.ids
                    .borrow_mut()
                    .instance(item, Instance { subst: s, arrays })
            });
        }
        ok &= crate::mono::bind(&sig.ret, &self.type_of(e)?, &mut s);
        for i in sig.unused_generics() {
            s.entry(i).or_insert(Type::Unit);
        }
        let complete =
            (0..sig.generics.len()).all(|i| s.get(&i).is_some_and(|t| !crate::mono::has_param(t)));
        if !ok || !complete {
            return unsupported("generic call whose type arguments cannot be inferred");
        }
        Ok(self
            .ids
            .borrow_mut()
            .instance(item, Instance { subst: s, arrays }))
    }

    fn ty_of(&self, e: &Expr) -> R<Ty> {
        map_ty(&self.type_of(e)?)
    }

    fn unit(&mut self) -> Local {
        let l = self.new_local(Ty::Unit);
        self.emit(Inst::Const {
            dst: l,
            value: Const::Unit,
        });
        l
    }

    /// A fresh stack slot for a value of type `t`; returns its address.
    fn alloc(&mut self, t: &Type) -> R<Local> {
        let l = self.layouts.layout(t)?;
        self.layouts.leaves(t)?;
        self.stack.push(StackSlot {
            size: l.size.max(1),
            align: l.align.max(1),
        });
        let slot = (self.stack.len() - 1) as u32;
        let dst = self.new_local(Ty::Ptr);
        self.emit(Inst::StackAddr { dst, slot });
        Ok(dst)
    }

    fn u64_const(&mut self, v: u64) -> Local {
        let l = self.new_local(Ty::U64);
        self.emit(Inst::Const {
            dst: l,
            value: Const::Int {
                ty: Ty::U64,
                value: v as i128,
            },
        });
        l
    }

    /// `addr + off` as a fresh pointer (or `addr` itself when `off == 0`).
    fn offset(&mut self, addr: Local, off: u32) -> Local {
        if off == 0 {
            return addr;
        }
        let k = self.u64_const(off as u64);
        let dst = self.new_local(Ty::Ptr);
        self.emit(Inst::PtrAdd {
            dst,
            base: addr,
            index: k,
            scale: 1,
        });
        dst
    }

    /// Transfer a value leaf by leaf. For an owned heap field this transfers
    /// its handle; the checker prevents reuse of the moved value.
    fn copy(&mut self, dst: Local, doff: u32, src: Local, so: u32, t: &Type) -> R<()> {
        if Layouts::is_agg(t) {
            for (off, fty) in self.layouts.fields(t)? {
                self.copy(dst, doff + off, src, so + off, &fty)?;
            }
            return Ok(());
        }
        let ty = map_ty(t)?;
        if ty == Ty::Unit {
            return Ok(());
        }
        let tmp = self.new_local(ty);
        self.emit(Inst::Load {
            dst: tmp,
            ty,
            addr: src,
            offset: so,
        });
        self.emit(Inst::Store {
            ty,
            addr: dst,
            offset: doff,
            src: tmp,
        });
        Ok(())
    }

    /// Store the value `v` (a scalar local, or the address of an aggregate)
    /// of type `t` at `dst + off`.
    fn store_value(&mut self, dst: Local, off: u32, v: Local, t: &Type) -> R<()> {
        if Layouts::is_agg(t) {
            return self.copy(dst, off, v, 0, t);
        }
        let ty = map_ty(t)?;
        if ty == Ty::Unit {
            return Ok(());
        }
        if ty == Ty::Ptr && !matches!(t, Type::Ref { .. }) {
            return unsupported("reference stored in memory");
        }
        self.emit(Inst::Store {
            ty,
            addr: dst,
            offset: off,
            src: v,
        });
        Ok(())
    }

    /// A private copy of the aggregate at `v`, in a fresh slot.
    fn snapshot(&mut self, v: Local, t: &Type) -> R<Local> {
        let dst = self.alloc(t)?;
        self.copy(dst, 0, v, 0, t)?;
        Ok(dst)
    }

    // ---- places ----------------------------------------------------------

    fn var_of_path(&self, path: &ast::Path) -> R<(Local, Type)> {
        match self.checked.facts.resolutions.get(&path.id) {
            Some(Resolution::Local { name, decl, .. }) => self
                .vars
                .get(&(*decl, name.clone()))
                .cloned()
                .ok_or_else(|| LowerError::MissingFact(format!("slot of `{name}`"))),
            Some(_) => unsupported("path to a non-local item used as a value"),
            None => Err(LowerError::MissingFact("path resolution".into())),
        }
    }

    /// Memory address and offset of an aggregate-valued base expression,
    /// following references (auto-deref of `&State` / `&mut State`).
    fn base_mem(&mut self, base: &Expr) -> R<(Local, u32, Type)> {
        let bt = self.type_of(base)?;
        if let Type::Ref { inner, .. } = &bt {
            let p = self.expr(base)?;
            return Ok((p, 0, (**inner).clone()));
        }
        match self.place(base)? {
            Place::Mem { addr, off, ty } => Ok((addr, off, ty)),
            Place::VecAgg { .. } => unsupported("an array inside a `Vec` element"),
            Place::Reg(_) | Place::VecElem { .. } => {
                Err(LowerError::MissingFact("aggregate in a register".into()))
            }
        }
    }

    /// Whether `e` denotes (part of) an aggregate element of a `Vec`.
    fn vec_rooted(&self, e: &Expr) -> R<bool> {
        Ok(match &e.kind {
            ExprKind::Index { base, .. } => {
                self.vec_agg_elem(base)?.is_some()
                    || (Layouts::is_agg(&self.type_of(e)?) && self.vec_rooted(base)?)
            }
            ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } => {
                Layouts::is_agg(&self.type_of(e)?) && self.vec_rooted(base)?
            }
            _ => false,
        })
    }

    fn vec_agg_place(&mut self, e: &Expr) -> R<(Local, LeafBase, Type)> {
        match self.place(e)? {
            Place::VecAgg { o, base, ty } => Ok((o, base, ty)),
            _ => Err(LowerError::MissingFact("`Vec` element place".into())),
        }
    }

    /// Resolve a leaf index at a static displacement from `base`.
    fn leaf_index(&mut self, base: LeafBase, displacement: u64) -> Local {
        match base {
            LeafBase::Static(i) => self.u64_const(i + displacement),
            LeafBase::Dynamic(i) if displacement == 0 => i,
            LeafBase::Dynamic(i) => {
                let offset = self.u64_const(displacement);
                self.leaf_add(i, offset)
            }
        }
    }

    fn leaf_add(&mut self, lhs: Local, rhs: Local) -> Local {
        let dst = self.new_local(Ty::U64);
        self.emit(Inst::Bin {
            dst,
            op: BinOp::Add,
            ty: Ty::U64,
            lhs,
            rhs,
        });
        dst
    }

    /// The field at offset `foff` (type `fty`) of the element part `bt`
    /// starting at leaf `b` of `o`.
    fn vec_sub(&mut self, o: Local, b: LeafBase, bt: &Type, foff: u32, fty: Type) -> R<Place> {
        let mut j = 0;
        for (off, t) in self.layouts.fields(bt)? {
            if off == foff && t == fty {
                break;
            }
            j += self.vec_leaves(&t)?.len() as u64;
        }
        if Layouts::boxed(&fty) {
            let base = match b {
                LeafBase::Static(i) => LeafBase::Static(i + j),
                LeafBase::Dynamic(_) => LeafBase::Dynamic(self.leaf_index(b, j)),
            };
            return Ok(Place::VecAgg { o, base, ty: fty });
        }
        let ty = map_ty(&fty)?;
        if ty == Ty::Unit {
            return unsupported("a unit field of a `Vec` element");
        }
        let i = self.leaf_index(b, j);
        Ok(Place::VecElem { h: o, i, ty })
    }

    /// The scalar leaves (offset, IR type) of a `Vec` element type, in the
    /// order of its word vector. References are refused.
    fn vec_leaves(&self, t: &Type) -> R<Vec<(u32, Ty)>> {
        if Layouts::is_agg(t) {
            // An enum (`Option` and `Result` included) is stored as the raw
            // words that cover it, exactly as it is copied (`Layouts::fields`).
            let mut out = Vec::new();
            for (off, ft) in self.layouts.fields(t)? {
                for (o, l) in self.vec_leaves(&ft)? {
                    out.push((off + o, l));
                }
            }
            return Ok(out);
        }
        Ok(match map_ty(t)? {
            Ty::Unit => Vec::new(),
            Ty::Ptr => return unsupported("`Vec` of aggregates holding a reference"),
            l if l.is_wide() => vec![(0, Ty::U64), (8, Ty::U64)],
            l => vec![(0, l)],
        })
    }

    /// The element type of `e` when it is a `Vec` of aggregates.
    fn vec_agg_elem(&self, e: &Expr) -> R<Option<Type>> {
        let t = match self.type_of(e)? {
            Type::Vec(t) => *t,
            Type::Ref { inner, .. } => match *inner {
                Type::Vec(t) => *t,
                // A borrowed slice of a `Vec` is its handle.
                Type::Slice(t) if is_wide_scalar(&t) => *t,
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        if !Layouts::boxed(&t) {
            return Ok(None);
        }
        self.vec_leaves(&t)?;
        Ok(Some(t))
    }

    /// A copy, in a fresh slot, of the element part at leaf `base` of `o`.
    fn vec_materialize(&mut self, o: Local, base: LeafBase, ty: &Type) -> R<Local> {
        let dst = self.alloc(ty)?;
        for (j, (off, lt)) in self.vec_leaves(ty)?.into_iter().enumerate() {
            let i = self.leaf_index(base, j as u64);
            let tmp = self.new_local(lt);
            self.heap(Some(tmp), HeapOp::VecGet, Some(o), Some(i));
            self.emit(Inst::Store {
                ty: lt,
                addr: dst,
                offset: off,
                src: tmp,
            });
        }
        Ok(dst)
    }

    /// A fresh slot holding the value `v` of type `t`.
    fn spill(&mut self, v: Local, t: &Type) -> R<Local> {
        let dst = self.alloc(t)?;
        self.store_value(dst, 0, v, t)?;
        Ok(dst)
    }

    /// The value of the element part at `base` of `o`: the address of a
    /// copy of an aggregate, the number itself for a 128-bit integer.
    fn vec_value(&mut self, o: Local, base: LeafBase, ty: &Type) -> R<Local> {
        let addr = self.vec_materialize(o, base, ty)?;
        if !is_wide_scalar(ty) {
            return Ok(addr);
        }
        self.read(Place::Mem {
            addr,
            off: 0,
            ty: ty.clone(),
        })
    }

    /// Store the aggregate at `src` into the element part at `base` of `o`.
    fn vec_store(&mut self, o: Local, base: LeafBase, ty: &Type, src: Local) -> R<()> {
        for (j, (off, lt)) in self.vec_leaves(ty)?.into_iter().enumerate() {
            let i = self.leaf_index(base, j as u64);
            let tmp = self.new_local(lt);
            self.emit(Inst::Load {
                dst: tmp,
                ty: lt,
                addr: src,
                offset: off,
            });
            self.emit(Inst::VecSet { h: o, i, x: tmp });
        }
        Ok(())
    }

    fn place(&mut self, e: &Expr) -> R<Place> {
        self.at(e.panic_point(), |me| me.place_here(e))
    }

    fn place_here(&mut self, e: &Expr) -> R<Place> {
        match &e.kind {
            ExprKind::Path(p) if self.unit_variant(p).is_none() && self.const_of(p).is_none() => {
                let (l, t) = self.var_of_path(p)?;
                if Layouts::is_agg(&t) || self.mem_vars.contains(&l) {
                    Ok(Place::Mem {
                        addr: l,
                        off: 0,
                        ty: t,
                    })
                } else {
                    Ok(Place::Reg(l))
                }
            }
            ExprKind::SelfValue => {
                let (l, t) = match self.checked.facts.resolutions.get(&e.id) {
                    Some(Resolution::Local { name, decl, .. }) => self
                        .vars
                        .get(&(*decl, name.clone()))
                        .cloned()
                        .ok_or_else(|| LowerError::MissingFact("slot of `self`".into()))?,
                    _ => return Err(LowerError::MissingFact("resolution of `self`".into())),
                };
                if Layouts::is_agg(&t) {
                    Ok(Place::Mem {
                        addr: l,
                        off: 0,
                        ty: t,
                    })
                } else {
                    Ok(Place::Reg(l))
                }
            }
            ExprKind::Field { base, name } if self.vec_rooted(base)? => {
                let (o, b, bt) = self.vec_agg_place(base)?;
                let (foff, fty) = self.layouts.named_field(&bt, &name.name)?;
                self.vec_sub(o, b, &bt, foff, fty)
            }
            ExprKind::TupleIndex { base, index } if self.vec_rooted(base)? => {
                let (o, b, bt) = self.vec_agg_place(base)?;
                let (foff, fty) = self
                    .layouts
                    .fields(&bt)?
                    .get(*index as usize)
                    .cloned()
                    .ok_or_else(|| LowerError::MissingFact("tuple index".into()))?;
                self.vec_sub(o, b, &bt, foff, fty)
            }
            ExprKind::Field { base, name } => {
                let (addr, off, bt) = self.base_mem(base)?;
                let (foff, fty) = self.layouts.named_field(&bt, &name.name)?;
                Ok(Place::Mem {
                    addr,
                    off: off + foff,
                    ty: fty,
                })
            }
            ExprKind::TupleIndex { base, index } => {
                let (addr, off, bt) = self.base_mem(base)?;
                let fields = self.layouts.fields(&bt)?;
                let (foff, fty) = fields
                    .get(*index as usize)
                    .cloned()
                    .ok_or_else(|| LowerError::MissingFact("tuple index".into()))?;
                Ok(Place::Mem {
                    addr,
                    off: off + foff,
                    ty: fty,
                })
            }
            ExprKind::Index { base, index } if self.vec_agg_elem(base)?.is_some() => {
                let ty = self.vec_agg_elem(base)?.expect("checked by the guard");
                let h = self.expr(base)?;
                let it = self.ty_of(index)?;
                let iv = self.expr(index)?;
                let i = self.new_local(Ty::U64);
                self.emit(Inst::Cast {
                    dst: i,
                    from: it,
                    to: Ty::U64,
                    src: iv,
                });
                // The element's handle: the heap checks the bounds against
                // the element count, with the language's own message.
                let o = self.new_local(Ty::Obj);
                self.heap(Some(o), HeapOp::VecGet, Some(h), Some(i));
                Ok(Place::VecAgg {
                    o,
                    base: LeafBase::Static(0),
                    ty,
                })
            }
            ExprKind::Index { base, index } if self.is_vec(base)? => {
                let elem = self.vec_elem(base)?;
                let h = self.expr(base)?;
                let it = self.ty_of(index)?;
                let iv = self.expr(index)?;
                let i = self.new_local(Ty::U64);
                self.emit(Inst::Cast {
                    dst: i,
                    from: it,
                    to: Ty::U64,
                    src: iv,
                });
                Ok(Place::VecElem { h, i, ty: elem })
            }
            ExprKind::Index { base, index } if self.vec_rooted(base)? => {
                // `v[i].z[j]`: project a fixed array in the word vector.
                let (o, b, bt) = self.vec_agg_place(base)?;
                let Type::Array { elem, len } = bt else {
                    return unsupported("indexing something other than a fixed array");
                };
                let scalar = if Layouts::boxed(&elem) {
                    None
                } else {
                    let ty = map_ty(&elem)?;
                    if !plain_scalar(ty) && ty != Ty::Obj {
                        return unsupported("an array of this type inside a `Vec` element");
                    }
                    Some(ty)
                };
                let stride = self.vec_leaves(&elem)?.len() as u64;
                let it = self.ty_of(index)?;
                let iv = self.expr(index)?;
                let j = self.new_local(Ty::U64);
                self.emit(Inst::Cast {
                    dst: j,
                    from: it,
                    to: Ty::U64,
                    src: iv,
                });
                // Bounds check (EXPR-7.6) against the array, not the vector.
                let n = self.u64_const(len as u64);
                let ok = self.new_local(Ty::Bool);
                self.emit(Inst::Bin {
                    dst: ok,
                    op: BinOp::Lt,
                    ty: Ty::U64,
                    lhs: j,
                    rhs: n,
                });
                let (inb, oob) = (self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: ok,
                    then_to: inb,
                    else_to: oob,
                });
                self.switch_to(oob);
                self.set_term(Term::TrapBounds { len: n, index: j });
                self.switch_to(inb);
                // A slot in the array occupies `stride` consecutive leaves,
                // independent of its byte size and padding in memory.
                let base = if stride == 0 {
                    b
                } else {
                    let delta = if stride == 1 {
                        j
                    } else {
                        let dst = self.new_local(Ty::U64);
                        let rhs = self.u64_const(stride);
                        self.emit(Inst::Bin {
                            dst,
                            op: BinOp::Mul,
                            ty: Ty::U64,
                            lhs: j,
                            rhs,
                        });
                        dst
                    };
                    LeafBase::Dynamic(match b {
                        LeafBase::Static(0) => delta,
                        _ => {
                            let first = self.leaf_index(b, 0);
                            self.leaf_add(first, delta)
                        }
                    })
                };
                match scalar {
                    Some(ty) => Ok(Place::VecElem {
                        h: o,
                        i: self.leaf_index(base, 0),
                        ty,
                    }),
                    None => Ok(Place::VecAgg { o, base, ty: *elem }),
                }
            }
            ExprKind::Index { base, index } => {
                let (addr, off, bt) = self.base_mem(base)?;
                let Type::Array { elem, len } = &bt else {
                    return unsupported("indexing something other than a fixed array");
                };
                let (elem, len) = ((**elem).clone(), *len);
                let el = self.layouts.layout(&elem)?;
                let stride = round_up(el.size, el.align);
                let it = self.ty_of(index)?;
                let iv = self.expr(index)?;
                let i = self.new_local(Ty::U64);
                self.emit(Inst::Cast {
                    dst: i,
                    from: it,
                    to: Ty::U64,
                    src: iv,
                });
                // Bounds check (EXPR-7.6) before the address exists.
                let n = self.u64_const(len as u64);
                let ok = self.new_local(Ty::Bool);
                self.emit(Inst::Bin {
                    dst: ok,
                    op: BinOp::Lt,
                    ty: Ty::U64,
                    lhs: i,
                    rhs: n,
                });
                let (inb, oob) = (self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: ok,
                    then_to: inb,
                    else_to: oob,
                });
                self.switch_to(oob);
                self.set_term(Term::TrapBounds { len: n, index: i });
                self.switch_to(inb);
                let base_addr = self.offset(addr, off);
                let dst = self.new_local(Ty::Ptr);
                self.emit(Inst::PtrAdd {
                    dst,
                    base: base_addr,
                    index: i,
                    scale: stride,
                });
                Ok(Place::Mem {
                    addr: dst,
                    off: 0,
                    ty: elem,
                })
            }
            ExprKind::Unary {
                op: ast::UnOp::Deref,
                expr,
            } => {
                let t = self.type_of(expr)?;
                let Type::Ref { inner, .. } = t else {
                    return Err(LowerError::MissingFact("deref of a non-reference".into()));
                };
                if matches!(*inner, Type::String | Type::Str | Type::Vec(_)) {
                    return unsupported("explicit dereference of a heap object borrow");
                }
                let p = self.expr(expr)?;
                // A handle word is never an address: `*y` where `y: &&str`
                // (the borrow of a `&str`) is that same handle, and there is
                // nothing to load through it.
                if self.locals[p as usize] == Ty::Obj
                    && (matches!(*inner, Type::Ref { .. })
                        || matches!(*inner, Type::String | Type::Vec(_))
                        || is_map(&inner))
                {
                    return Ok(Place::Reg(p));
                }
                Ok(Place::Mem {
                    addr: p,
                    off: 0,
                    ty: *inner,
                })
            }
            _ => {
                // An rvalue: aggregates are already in memory.
                let t = self.type_of(e)?;
                let v = self.expr(e)?;
                if Layouts::is_agg(&t) {
                    Ok(Place::Mem {
                        addr: v,
                        off: 0,
                        ty: t,
                    })
                } else {
                    Ok(Place::Reg(v))
                }
            }
        }
    }

    /// Read a place: a scalar value, or the address of an aggregate.
    fn read(&mut self, p: Place) -> R<Local> {
        match p {
            Place::Reg(l) => Ok(l),
            Place::VecAgg { o, base, ty } => self.vec_value(o, base, &ty),
            Place::VecElem { h, i, ty } => {
                let dst = self.new_local(ty);
                self.emit(Inst::Heap {
                    dst: Some(dst),
                    op: HeapOp::VecGet,
                    a: Some(h),
                    b: Some(i),
                });
                Ok(dst)
            }
            Place::Mem { addr, off, ty } => {
                if Layouts::is_agg(&ty) {
                    return Ok(self.offset(addr, off));
                }
                let t = map_ty(&ty)?;
                if t == Ty::Unit {
                    return Ok(self.unit());
                }
                let dst = self.new_local(t);
                self.emit(Inst::Load {
                    dst,
                    ty: t,
                    addr,
                    offset: off,
                });
                Ok(dst)
            }
        }
    }

    /// Write `v` (scalar, or address of an aggregate to copy) into a place.
    fn write(&mut self, p: Place, v: Local) -> R<()> {
        match p {
            Place::Reg(l) => {
                self.emit(Inst::Copy { dst: l, src: v });
                Ok(())
            }
            Place::Mem { addr, off, ty } => self.store_value(addr, off, v, &ty),
            Place::VecElem { h, i, .. } => {
                self.emit(Inst::VecSet { h, i, x: v });
                Ok(())
            }
            Place::VecAgg { o, base, ty } => {
                let src = if is_wide_scalar(&ty) {
                    self.spill(v, &ty)?
                } else {
                    v
                };
                self.vec_store(o, base, &ty, src)
            }
        }
    }

    /// A `Vec` aggregate element read as a private copy in memory (an
    /// `Option` method or `?` only reads it); other places unchanged.
    fn in_memory(&mut self, p: Place) -> R<Place> {
        Ok(match p {
            Place::VecAgg { o, base, ty } => Place::Mem {
                addr: self.vec_materialize(o, base, &ty)?,
                off: 0,
                ty,
            },
            p => p,
        })
    }

    /// Whether `e` is a `Vec<T>` or a borrow of one.
    fn is_vec(&self, e: &Expr) -> R<bool> {
        Ok(match self.type_of(e)? {
            Type::Vec(_) => true,
            Type::Ref { inner, .. } => matches!(*inner, Type::Vec(_) | Type::Slice(_)),
            _ => false,
        })
    }

    /// IR type of the elements of the vector `e` (scalars or handles only).
    fn vec_elem(&self, e: &Expr) -> R<Ty> {
        let t = match self.type_of(e)? {
            Type::Vec(t) => *t,
            Type::Ref { inner, .. } => match *inner {
                Type::Vec(t) | Type::Slice(t) => *t,
                _ => return Err(LowerError::MissingFact("element of a non-vector".into())),
            },
            _ => return Err(LowerError::MissingFact("element of a non-vector".into())),
        };
        if Layouts::is_agg(&t) {
            return unsupported("`Vec` of aggregates or references");
        }
        if matches!(t, Type::Ref { .. }) {
            // A borrow of text is one packed word (`Ty::Obj`), so a
            // `Vec<&str>` stores handles like any scalar element. A borrow of
            // memory is a pointer, which a heap word cannot carry: refused.
            let lt = map_ty(&t)?;
            if lt == Ty::Ptr || lt.is_wide() {
                return unsupported("`Vec` of references to memory");
            }
            return Ok(lt);
        }
        map_ty(&t)
    }

    // ---- statements and blocks ------------------------------------------

    fn block(&mut self, b: &AstBlock) -> R<Local> {
        self.depth += 1;
        let base = self.owners.len();
        let r = self.block_here(b);
        if self.depth > 1 {
            self.drop_since(base)?;
            self.owners.truncate(base);
        }
        self.depth -= 1;
        r
    }

    fn block_here(&mut self, b: &AstBlock) -> R<Local> {
        for s in &b.stmts {
            let outer = std::mem::take(&mut self.moved);
            match &s.kind {
                // EXPR-5.13: a place is evaluated (its index can trap) and
                // left where it is.
                StmtKind::Let(LetStmt {
                    pat,
                    init: Some(init),
                    ..
                }) if matches!(pat.kind, PatKind::Wild) => {
                    if self.is_place(init) {
                        if !matches!(init.kind, ExprKind::Path(_) | ExprKind::SelfValue) {
                            let place = self.place(init)?;
                            self.read(place)?;
                        }
                    } else {
                        self.discard(init)?;
                    }
                }
                StmtKind::Let(l) => {
                    let PatKind::Binding { name, .. } = &l.pat.kind else {
                        return unsupported("destructuring `let`");
                    };
                    let ty = self
                        .checked
                        .facts
                        .pat_types
                        .get(&l.pat.id)
                        .map(|t| substitute(t, &self.subst))
                        .ok_or_else(|| {
                            LowerError::MissingFact(format!("type of `{}`", name.name))
                        })?;
                    let Some(init) = &l.init else {
                        return unsupported("`let` without initializer");
                    };
                    // Only a text binding (`let s: &str = "…"`) is a reference
                    // the checker lets a `let` hold: a heap handle.
                    if matches!(ty, Type::Ref { .. }) && map_ty(&ty)? != Ty::Obj {
                        return unsupported("`let` binding a reference");
                    }
                    let owning = self.owns(&ty)?;
                    let v = self.moved_value(init)?;
                    let key = (l.pat.span, name.name.clone());
                    let slot = if Layouts::is_agg(&ty) {
                        self.snapshot(v, &ty)?
                    } else if self.borrowed.contains(&key) && plain_scalar(map_ty(&ty)?) {
                        let addr = self.alloc(&ty)?;
                        self.store_value(addr, 0, v, &ty)?;
                        self.mem_vars.insert(addr);
                        addr
                    } else {
                        let slot = self.new_local(map_ty(&ty)?);
                        self.emit(Inst::Copy { dst: slot, src: v });
                        slot
                    };
                    if owning {
                        self.own(slot, &ty)?;
                    }
                    self.vars
                        .insert((l.pat.span, name.name.clone()), (slot, ty));
                }
                StmtKind::Expr { expr, .. } => self.discard(expr)?,
            }
            self.end_stmt_views()?;
            self.moved = outer;
        }
        match &b.tail {
            // The function's result moves out of the body.
            Some(t) => self.yielded(t),
            None => Ok(self.unit()),
        }
    }

    /// Whether `e` names a place rooted at a binding (not a value).
    fn is_place(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Path(p) => self.unit_variant(p).is_none() && self.const_of(p).is_none(),
            ExprKind::SelfValue => true,
            ExprKind::Field { base, .. }
            | ExprKind::TupleIndex { base, .. }
            | ExprKind::Index { base, .. }
            | ExprKind::Unary {
                op: ast::UnOp::Deref,
                expr: base,
            } => self.is_place(base),
            _ => false,
        }
    }

    /// A value no owner takes. IR v1.23: a handle temporary is dropped at the
    /// end of its statement, as in Rust.
    fn discard(&mut self, e: &Expr) -> R<()> {
        match self.type_of(e).ok() {
            Some(t) if self.owns(&t)? => {
                let v = self.moved_value(e)?;
                self.drop_value(v, &t)
            }
            _ => self.expr(e).map(|_| ()),
        }
    }

    /// The value a block or a match arm yields: handles it owns move out.
    fn yielded(&mut self, e: &Expr) -> R<Local> {
        if self.depth == 1
            || self
                .type_of(e)
                .is_ok_and(|t| self.owns(&t).is_ok_and(|o| o))
        {
            self.moved_value(e)
        } else {
            self.expr(e)
        }
    }

    // ---- expressions -----------------------------------------------------

    /// `return` and `?` leave no owner for the handles not yet consumed.
    fn no_early_exit(&self) -> R<()> {
        if self.moved || self.draining.is_some() {
            return unsupported("an early exit while a host handle is between owners");
        }
        Ok(())
    }

    fn expr(&mut self, e: &Expr) -> R<Local> {
        self.at(e.panic_point(), |me| me.expr_here(e))
    }

    fn expr_here(&mut self, e: &Expr) -> R<Local> {
        // IR v1.23: a handle-holding value made anywhere but where an owner
        // takes it (a binding, an argument, the result, a statement) would be
        // dropped by Rust at a point the IR does not model: refused.
        let consuming = std::mem::take(&mut self.consuming);
        if !consuming && !matches!(e.kind, ExprKind::Path(_)) {
            if let Ok(t) = self.type_of(e) {
                if self.owns(&t)? {
                    return unsupported(format!(
                        "opaque runtime handle `{t}` as a temporary in this position"
                    ));
                }
            }
        }
        match &e.kind {
            ExprKind::Unit => Ok(self.unit()),
            ExprKind::Int { value, .. } => {
                let ty = self.ty_of(e)?;
                self.int_const_bits(ty, *value)
            }
            ExprKind::Float { text, .. } => {
                let ty = self.ty_of(e)?;
                self.float_const(ty, text, false)
            }
            ExprKind::Bool(b) => {
                let l = self.new_local(Ty::Bool);
                self.emit(Inst::Const {
                    dst: l,
                    value: Const::Bool(*b),
                });
                Ok(l)
            }
            ExprKind::Path(p) if self.const_of(p).is_some() => {
                let Some(v) = self.const_of(p) else {
                    unreachable!()
                };
                let ty = self.ty_of(e)?;
                self.const_value(ty, &v)
            }
            ExprKind::Path(p) if self.unit_variant(p).is_some() => {
                let v = self.unit_variant(p).unwrap_or(0);
                let t = self.type_of(e)?;
                self.construct(&t, v, Vec::new())
            }
            ExprKind::Path(_)
            | ExprKind::Field { .. }
            | ExprKind::TupleIndex { .. }
            | ExprKind::Index { .. } => {
                let p = self.place(e)?;
                self.read(p)
            }
            ExprKind::Block(b) => self.block(b),
            ExprKind::Unary { op, expr } => match op {
                ast::UnOp::Ref | ast::UnOp::RefMut => match self.place(expr)? {
                    // A host handle held in a tuple is borrowed as its word too.
                    Place::Mem { addr, off, ty }
                        if matches!(map_ty(&ty)?, Ty::Obj | Ty::Handle(_)) =>
                    {
                        self.read(Place::Mem { addr, off, ty })
                    }
                    Place::Mem { addr, off, .. } => Ok(self.offset(addr, off)),
                    // `&s` / `&mut v` of a heap object: the handle itself.
                    Place::Reg(l) if self.locals[l as usize] == Ty::Obj => Ok(l),
                    // IR v1.23: `&s` / `&mut s` of a host handle: the word.
                    Place::Reg(l) if matches!(self.locals[l as usize], Ty::Handle(_)) => Ok(l),
                    // `&v[i]` of a `Vec<String>`: the element is the handle.
                    p @ Place::VecElem {
                        ty: Ty::Obj | Ty::Handle(_),
                        ..
                    } => self.read(p),
                    // `&v[i]` of an aggregate element: a private copy is a
                    // sound shared borrow; `&mut` would need its address.
                    Place::VecAgg { o, base, ty } if *op == ast::UnOp::Ref => {
                        self.vec_materialize(o, base, &ty)
                    }
                    Place::VecAgg { o, base, ty } => self.lend_mut(o, base, ty),
                    // `&3` or `&f(x)`: a temporary (no other path names it),
                    // and `&x` of a scalar for reading: the address of a copy
                    // is the same value (OWN-6.4 / P3 `m.get(&k)`).
                    Place::Reg(l)
                        if *op == ast::UnOp::Ref || !matches!(expr.kind, ExprKind::Path(_)) =>
                    {
                        let t = self.type_of(expr)?;
                        let slot = self.alloc(&t)?;
                        self.emit(Inst::Store {
                            ty: self.locals[l as usize],
                            addr: slot,
                            offset: 0,
                            src: l,
                        });
                        Ok(slot)
                    }
                    // `&v[i]` of a scalar element, shared: like `&x` above,
                    // the address of a copy reads the same value, and the
                    // checker forbids writing through it.
                    p @ Place::VecElem { .. } if *op == ast::UnOp::Ref => {
                        let t = self.type_of(expr)?;
                        let v = self.read(p)?;
                        let slot = self.alloc(&t)?;
                        self.emit(Inst::Store {
                            ty: self.locals[v as usize],
                            addr: slot,
                            offset: 0,
                            src: v,
                        });
                        Ok(slot)
                    }
                    Place::Reg(_) | Place::VecElem { .. } => {
                        unsupported("reference to a scalar local")
                    }
                },
                ast::UnOp::Deref => {
                    let p = self.place(e)?;
                    self.read(p)
                }
                ast::UnOp::Neg | ast::UnOp::Not => {
                    let ty = self.ty_of(e)?;
                    // Fold `-literal` so that `-2147483648` is a valid i32.
                    if *op == ast::UnOp::Neg {
                        match &expr.kind {
                            ExprKind::Int { value, .. } => {
                                return self.int_const_bits(ty, value.wrapping_neg());
                            }
                            ExprKind::Float { text, .. } => {
                                return self.float_const(ty, text, true)
                            }
                            _ => {}
                        }
                    }
                    let op = if *op == ast::UnOp::Neg {
                        UnOp::Neg
                    } else {
                        UnOp::Not
                    };
                    let src = self.expr(expr)?;
                    let dst = self.new_local(ty);
                    self.emit(Inst::Un { dst, op, ty, src });
                    Ok(dst)
                }
            },
            ExprKind::Binary { op, lhs, rhs } => self.binary(*op, lhs, rhs),
            ExprKind::Assign { target, value } => {
                // `*r = v` through a `&mut String`/`&mut Vec<T>`: the borrow
                // is the object's handle, so the object takes `v`'s contents
                // in place (every alias of the object sees the new value).
                // The old owner would not be dropped and the source would
                // stay an owner.
                if self.owns(&self.type_of(value)?)? {
                    return unsupported("assignment of a host handle");
                }
                if let ExprKind::Unary {
                    op: ast::UnOp::Deref,
                    expr: inner,
                } = &target.kind
                {
                    if let Type::Ref { inner: t, .. } = self.type_of(inner)? {
                        if matches!(*t, Type::String | Type::Vec(_)) {
                            let v = self.expr(value)?;
                            let h = self.expr(inner)?;
                            self.heap(None, HeapOp::Replace, Some(h), Some(v));
                            return Ok(self.unit());
                        }
                    }
                }
                // Evaluate the value first (into a private copy for an
                // aggregate), then write it into the place.
                let v = self.expr(value)?;
                let vt = self.type_of(value)?;
                let v = if Layouts::is_agg(&vt) {
                    self.snapshot(v, &vt)?
                } else {
                    v
                };
                let p = self.place(target)?;
                self.write(p, v)?;
                Ok(self.unit())
            }
            ExprKind::AssignOp { op, target, value } => {
                let rhs_ty = self.ty_of(value)?;
                let ty = self.ty_of(target)?;
                let (cur, p) = match self.place(target)? {
                    Place::Reg(l) => (l, Place::Reg(l)),
                    Place::Mem { addr, off, ty: t } => {
                        let v = self.read(Place::Mem {
                            addr,
                            off,
                            ty: t.clone(),
                        })?;
                        (v, Place::Mem { addr, off, ty: t })
                    }
                    Place::VecElem { h, i, ty: t } => {
                        let v = self.read(Place::VecElem { h, i, ty: t })?;
                        (v, Place::VecElem { h, i, ty: t })
                    }
                    Place::VecAgg { o, base, ty: t } if is_wide_scalar(&t) => {
                        let v = self.vec_value(o, base, &t)?;
                        (v, Place::VecAgg { o, base, ty: t })
                    }
                    Place::VecAgg { .. } => {
                        return Err(LowerError::MissingFact(
                            "compound assignment of an aggregate".into(),
                        ))
                    }
                };
                let rhs = self.expr(value)?;
                let r = self.arith(op.bin_op(), ty, cur, rhs, rhs_ty)?;
                self.write(p, r)?;
                Ok(self.unit())
            }
            ExprKind::Cast { expr, .. } => {
                let from = self.ty_of(expr)?;
                let to = self.ty_of(e)?;
                let src = self.expr(expr)?;
                let dst = self.new_local(to);
                self.emit(Inst::Cast { dst, from, to, src });
                Ok(dst)
            }
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                let t = self.type_of(e)?;
                let dst = self.alloc(&t)?;
                let fields = self.layouts.fields(&t)?;
                for (item, (off, fty)) in items.iter().zip(fields) {
                    let v = self.moved_value(item)?;
                    self.store_value(dst, off, v, &fty)?;
                }
                Ok(dst)
            }
            ExprKind::ArrayRepeat { value, .. } => {
                let t = self.type_of(e)?;
                if self.owns(&t)? {
                    return unsupported("an array repeating a host handle");
                }
                let dst = self.alloc(&t)?;
                let v = self.expr(value)?;
                for (off, fty) in self.layouts.fields(&t)? {
                    self.store_value(dst, off, v, &fty)?;
                }
                Ok(dst)
            }
            ExprKind::StructLit { path, fields } if self.variant_of(path).is_some() => {
                let Some((enum_item, v)) = self.variant_of(path) else {
                    unreachable!()
                };
                let t = self.type_of(e)?;
                let names: Vec<String> = self
                    .checked
                    .facts
                    .enums
                    .get(&enum_item)
                    .and_then(|i| i.variants.get(v))
                    .map(|vi| vi.fields.iter().map(|f| f.name.clone()).collect())
                    .ok_or_else(|| LowerError::MissingFact("variant fields".into()))?;
                // Initializers run in source order; stored by declaration order.
                let mut vals: Vec<Option<(Local, Type)>> = vec![None; names.len()];
                for fi in fields {
                    let i = names
                        .iter()
                        .position(|n| *n == fi.name.name)
                        .ok_or_else(|| LowerError::MissingFact("variant field".into()))?;
                    let ft = self.type_of(&fi.value)?;
                    let val = self.moved_value(&fi.value)?;
                    // A private copy: a later initializer must not see it change.
                    let val = if Layouts::is_agg(&ft) {
                        self.snapshot(val, &ft)?
                    } else {
                        val
                    };
                    vals[i] = Some((val, ft));
                }
                let vals = vals
                    .into_iter()
                    .map(|v| v.ok_or_else(|| LowerError::MissingFact("missing field".into())))
                    .collect::<R<Vec<_>>>()?;
                self.construct(&t, v, vals.into_iter().map(|(l, _)| l).collect())
            }
            ExprKind::StructLit { fields, .. } => {
                let t = self.type_of(e)?;
                let dst = self.alloc(&t)?;
                // Field initializers run in source order (left to right).
                for fi in fields {
                    let v = self.moved_value(&fi.value)?;
                    let (off, fty) = self.layouts.named_field(&t, &fi.name.name)?;
                    self.store_value(dst, off, v, &fty)?;
                }
                // RFC-INVARIANTS-1 INV-2: a constructed value is checked.
                if let Type::Nominal { def, .. } = &t {
                    self.check_invariants(*def, dst)?;
                }
                Ok(dst)
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let t = self.type_of(e)?;
                let agg = Layouts::is_agg(&t);
                let result = if agg {
                    self.alloc(&t)?
                } else {
                    self.new_local(map_ty(&t)?)
                };
                let c = self.expr(cond)?;
                let (bt, be, join) = (self.new_block(), self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: c,
                    then_to: bt,
                    else_to: be,
                });
                self.switch_to(bt);
                let v = self.block(then_block)?;
                self.join_value(result, v, &t, agg)?;
                self.set_term(Term::Jump(join));
                self.switch_to(be);
                if let Some(eb) = else_branch {
                    let v = self.yielded(eb)?;
                    self.join_value(result, v, &t, agg)?;
                }
                self.set_term(Term::Jump(join));
                self.switch_to(join);
                Ok(result)
            }
            ExprKind::While { cond, body } => {
                let (head, bodyb, exit) = (self.new_block(), self.new_block(), self.new_block());
                self.set_term(Term::Jump(head));
                self.switch_to(head);
                let c = self.expr(cond)?;
                self.set_term(Term::Branch {
                    cond: c,
                    then_to: bodyb,
                    else_to: exit,
                });
                self.switch_to(bodyb);
                self.loops.push(LoopCtx {
                    break_to: exit,
                    continue_to: head,
                    owner_base: self.owners.len(),
                    wb_base: self.loop_wb.len(),
                });
                self.block(body)?;
                self.loops.pop();
                self.set_term(Term::Jump(head));
                self.switch_to(exit);
                Ok(self.unit())
            }
            ExprKind::Loop { body } => {
                if self.ty_of(e)? != Ty::Unit {
                    return unsupported("`break` with a value");
                }
                let (head, exit) = (self.new_block(), self.new_block());
                self.set_term(Term::Jump(head));
                self.switch_to(head);
                self.loops.push(LoopCtx {
                    break_to: exit,
                    continue_to: head,
                    owner_base: self.owners.len(),
                    wb_base: self.loop_wb.len(),
                });
                self.block(body)?;
                self.loops.pop();
                self.set_term(Term::Jump(head));
                self.switch_to(exit);
                let unit = self.unit();
                self.after_call(e, unit)
            }
            ExprKind::For { pat, iter, body } => self.for_range(pat, iter, body),
            ExprKind::Break => {
                if self.draining == Some(self.loops.len()) {
                    return unsupported("`break` out of a loop that consumes host handles");
                }
                let (to, base, owners) = self
                    .loops
                    .last()
                    .map(|l| (l.break_to, l.wb_base, l.owner_base))
                    .ok_or_else(|| LowerError::MissingFact("loop of `break`".into()))?;
                self.flush_wb(base)?;
                self.drop_since(owners)?;
                self.terminate(Term::Jump(to));
                Ok(self.unit())
            }
            ExprKind::Continue => {
                let (to, base, owners) = self
                    .loops
                    .last()
                    .map(|l| (l.continue_to, l.wb_base, l.owner_base))
                    .ok_or_else(|| LowerError::MissingFact("loop of `continue`".into()))?;
                self.flush_wb(base)?;
                self.drop_since(owners)?;
                self.terminate(Term::Jump(to));
                Ok(self.unit())
            }
            ExprKind::Return(v) => {
                self.no_early_exit()?;
                let val = match v {
                    Some(v) => self.moved_value(v)?,
                    None => self.unit(),
                };
                let t = self.return_term(val)?;
                self.terminate(t);
                Ok(self.unit())
            }
            ExprKind::Call { args, .. } => {
                let v = self.call(e, args)?;
                self.after_call(e, v)
            }
            ExprKind::MethodCall {
                receiver,
                method,
                args,
            } => {
                let v = self.method_call(e, receiver, &method.name, args)?;
                self.after_call(e, v)
            }
            ExprKind::Match { scrutinee, arms } => self.match_expr(e, scrutinee, arms),
            ExprKind::Str(t) => {
                // A literal `&str`: a fresh heap string (IR v1.3).
                let dst = self.new_local(Ty::Obj);
                self.emit(Inst::HeapText {
                    dst,
                    text: t.clone(),
                });
                Ok(dst)
            }
            ExprKind::Char(c) => self.int_const(Ty::U32, *c as u32 as i128),
            ExprKind::Range { .. } => unsupported("range outside `for`"),
            ExprKind::Try(inner) => self.try_expr(inner),
            // The block is lowered only so that an extern call inside it is
            // refused by name; the construct itself stays refused.
            ExprKind::Unsafe(b) => {
                self.block(b)?;
                unsupported("unsafe")
            }
            ExprKind::Await(inner) => self.await_expr(e, inner),
            ExprKind::SelfValue => {
                let p = self.place(e)?;
                self.read(p)
            }
        }
    }

    /// TYP-1.6: a call or a `loop` of type `!` never yields, so it coerces to
    /// any type: nothing after it is emitted.
    fn after_call(&mut self, e: &Expr, value: Local) -> R<Local> {
        if !self.dead && self.type_of(e)? == Type::Never {
            self.terminate(Term::Unreachable);
            return Ok(self.unit());
        }
        Ok(value)
    }

    // ---- enums and `match` (IR v1.2) ------------------------------------

    /// `Some((enum, variant))` when `path` names a user enum variant.
    fn variant_of(&self, path: &ast::Path) -> Option<(NodeId, usize)> {
        match self.checked.facts.resolutions.get(&path.id) {
            Some(Resolution::Variant { enum_item, variant }) => Some((*enum_item, *variant)),
            _ => None,
        }
    }

    /// The value of a `const` item named by `path`.
    fn const_of(&self, path: &ast::Path) -> Option<ConstValue> {
        match self.checked.facts.resolutions.get(&path.id) {
            Some(Resolution::Item { item }) => {
                self.checked.facts.consts.get(item).map(|c| c.value.clone())
            }
            _ => None,
        }
    }

    fn const_value(&mut self, ty: Ty, v: &ConstValue) -> R<Local> {
        match v {
            // A `u128` above `i128::MAX` is held as its bits.
            ConstValue::Int(n) => self.int_const(ty, *n),
            ConstValue::Bool(b) => {
                let l = self.new_local(Ty::Bool);
                self.emit(Inst::Const {
                    dst: l,
                    value: Const::Bool(*b),
                });
                Ok(l)
            }
            _ => unsupported("const of this type"),
        }
    }

    /// Variant index when `path` is a unit enum value (`E::A`, `None`).
    fn unit_variant(&self, path: &ast::Path) -> Option<usize> {
        match self.checked.facts.resolutions.get(&path.id) {
            Some(Resolution::Variant { variant, .. }) => Some(*variant),
            Some(Resolution::BuiltinConst { path }) if path == "Option::None" => Some(0),
            _ => None,
        }
    }

    /// Evaluate call arguments left to right; aggregates are snapshotted so a
    /// later argument cannot change an earlier one.
    fn eval_args(&mut self, args: &[Expr]) -> R<Vec<Local>> {
        let mut out = Vec::new();
        for a in args {
            let t = self.type_of(a)?;
            let v = self.moved_value(a)?;
            out.push(if Layouts::is_agg(&t) {
                self.snapshot(v, &t)?
            } else {
                v
            });
        }
        Ok(out)
    }

    fn tag_const(&mut self, v: usize) -> Local {
        let l = self.new_local(Ty::U32);
        self.emit(Inst::Const {
            dst: l,
            value: Const::Int {
                ty: Ty::U32,
                value: v as i128,
            },
        });
        l
    }

    /// A fresh enum value of type `t`: tag `v`, payload `vals`.
    fn construct(&mut self, t: &Type, v: usize, vals: Vec<Local>) -> R<Local> {
        let fields = self.layouts.variant_fields(t, v)?;
        if fields.len() != vals.len() {
            return Err(LowerError::MissingFact("variant arity".into()));
        }
        let dst = self.alloc(t)?;
        let tag = self.tag_const(v);
        self.emit(Inst::Store {
            ty: Ty::U32,
            addr: dst,
            offset: 0,
            src: tag,
        });
        for ((off, ft), val) in fields.into_iter().zip(vals) {
            self.store_value(dst, off, val, &ft)?;
        }
        Ok(dst)
    }

    /// `match`: arms are tried in order (O7); the first whose pattern
    /// matches binds its variables (by copy) and runs.
    fn match_expr(&mut self, e: &Expr, scrutinee: &Expr, arms: &[ast::MatchArm]) -> R<Local> {
        let t = self.type_of(e)?;
        let agg = Layouts::is_agg(&t);
        let result = if agg {
            self.alloc(&t)?
        } else {
            self.new_local(map_ty(&t)?)
        };
        let st = self.type_of(scrutinee)?;
        if let Type::Ref { mutable, inner } = &st {
            return self.match_ref(
                e,
                scrutinee,
                arms,
                *mutable,
                (**inner).clone(),
                result,
                &t,
                agg,
            );
        }
        let wb_before = self.loop_wb.len();
        // A temporary has no previous owner. Named scrutinees can remain
        // live after a non-moving pattern and need separate move analysis.
        let owning = self.owns(&st)?;
        // A tuple of channel ends must give every end a binding: the
        // bindings own them, and the matched tuple no longer does.
        let ends = matches!(&st, Type::Tuple(items) if items.iter().any(channel_end));
        if ends {
            self.moves_every_end(arms, &st)?;
        }
        let temporary = if owning {
            let named_tuple = ends && matches!(scrutinee.kind, ExprKind::Path(_));
            if !(named_tuple
                || matches!(
                    scrutinee.kind,
                    ExprKind::Call { .. } | ExprKind::MethodCall { .. } | ExprKind::Await(_)
                ))
                || self.owns(&t)?
            {
                return unsupported(
                    "opaque runtime handle in a non-temporary or escaping match pattern",
                );
            }
            for arm in arms {
                if self.pat_takes(&arm.pat, &st)? == (true, true) {
                    return unsupported("a match arm taking only some of the host handles");
                }
            }
            let moved = self.moved;
            let value = self.moved_value(scrutinee)?;
            self.moved = moved;
            Some(value)
        } else {
            None
        };
        let place = if let Some(addr) = temporary {
            if Layouts::is_agg(&st) {
                Place::Mem {
                    addr,
                    off: 0,
                    ty: st.clone(),
                }
            } else {
                Place::Reg(addr)
            }
        } else {
            match self.place(scrutinee)? {
                Place::Reg(l) => Place::Reg(l),
                Place::Mem { addr, off, ty } => Place::Mem { addr, off, ty },
                p @ Place::VecElem { .. } => {
                    let v = self.read(p)?;
                    Place::Reg(v)
                }
                Place::VecAgg { o, base, ty } => Place::Mem {
                    addr: self.vec_materialize(o, base, &ty)?,
                    off: 0,
                    ty,
                },
            }
        };
        // P3: a `get_mut` view in the scrutinee lives for the whole match.
        for w in &mut self.loop_wb[wb_before..] {
            w.stmt = false;
        }
        let join = self.new_block();
        for arm in arms {
            let next = self.new_block();
            self.pat_test(&arm.pat, &place, &st, next)?;
            let base = self.owners.len();
            self.pat_bind(&arm.pat, &place, &st)?;
            // A wildcard leaves the resource in the scrutinee until arm exit.
            if let Some(slot) = temporary {
                if self.owners.len() == base {
                    self.own(slot, &st)?;
                }
            }
            let v = self.yielded(&arm.body)?;
            self.join_value(result, v, &t, agg)?;
            self.drop_since(base)?;
            self.owners.truncate(base);
            self.set_term(Term::Jump(join));
            self.switch_to(next);
        }
        // The checker proved exhaustiveness; reaching here is a compiler bug,
        // reported as a fault, never a value.
        self.set_term(Term::Unreachable);
        self.switch_to(join);
        if self.loop_wb.len() > wb_before {
            self.flush_wb(wb_before)?;
            self.loop_wb.truncate(wb_before);
        }
        Ok(result)
    }

    /// The single arm of a `match` on a tuple of channel ends binds them all.
    fn moves_every_end(&self, arms: &[ast::MatchArm], t: &Type) -> R<()> {
        let bound = match (arms, t) {
            ([arm], Type::Tuple(types)) => match &arm.pat.kind {
                PatKind::Tuple(items) => items
                    .iter()
                    .zip(types)
                    .all(|(p, t)| !channel_end(t) || matches!(p.kind, PatKind::Binding { .. })),
                _ => false,
            },
            _ => false,
        };
        if bound {
            Ok(())
        } else {
            unsupported("a `match` that does not bind every channel end of the tuple")
        }
    }

    /// OWN-6.8 / P1: `match` on `&T` / `&mut T`. The reference is the
    /// address of `T` (a handle for a heap object); arms test the value in
    /// place and bind the addresses of its parts, so writes through a `&mut`
    /// binding land in the matched value itself (no copy, no write-back).
    #[allow(clippy::too_many_arguments)]
    fn match_ref(
        &mut self,
        _e: &Expr,
        scrutinee: &Expr,
        arms: &[ast::MatchArm],
        mutable: bool,
        inner: Type,
        result: Local,
        t: &Type,
        agg: bool,
    ) -> R<Local> {
        let heap = map_ty(&Type::Ref {
            mutable,
            inner: Box::new(inner.clone()),
        })? == Ty::Obj;
        // `&mut v[i]` (or `&mut v[i].f`) of an aggregate `Vec` element: a
        // private copy, stored back on **every** exit of the match (end of
        // an arm, `break`, `continue`, `return`, `?`; RFC §2.1). This lifts
        // L-OWN-020-1.
        let wb_before = self.loop_wb.len();
        let lent = match &scrutinee.kind {
            ExprKind::Unary {
                op: ast::UnOp::RefMut,
                expr: inner_e,
            } if self.vec_rooted(inner_e)? => {
                let (o, base, ty) = self.vec_agg_place(inner_e)?;
                let addr = self.vec_materialize(o, base, &ty)?;
                self.loop_wb.push(LoopWriteBack {
                    h: o,
                    i: o,
                    ty,
                    addr,
                    agg: Some(o),
                    base,
                    map: None,
                    commit: None,
                    stmt: false,
                });
                Some(addr)
            }
            _ => None,
        };
        let addr = match lent {
            Some(a) => a,
            None => self.expr(scrutinee)?,
        };
        // A borrow of a heap object (`&String`, `&Vec<T>`) is its handle:
        // bindings receive the handle itself (see `pat_bind`).
        let place = if heap {
            Place::Reg(addr)
        } else {
            Place::Mem {
                addr,
                off: 0,
                ty: inner.clone(),
            }
        };
        let join = self.new_block();
        for arm in arms {
            let next = self.new_block();
            self.pat_test(&arm.pat, &place, &inner, next)?;
            let outer = self.bind_ref.replace(mutable);
            let bound = self.pat_bind(&arm.pat, &place, &inner);
            self.bind_ref = outer;
            bound?;
            let v = self.yielded(&arm.body)?;
            self.join_value(result, v, t, agg)?;
            self.set_term(Term::Jump(join));
            self.switch_to(next);
        }
        self.set_term(Term::Unreachable);
        self.switch_to(join);
        if self.loop_wb.len() > wb_before {
            self.flush_wb(wb_before)?;
            self.loop_wb.truncate(wb_before);
        }
        Ok(result)
    }

    /// Sub-place of `p` at `off` with type `ty` (`p` is in memory).
    fn sub_place(p: &Place, off: u32, ty: Type) -> R<Place> {
        match p {
            Place::Mem { addr, off: o, .. } => Ok(Place::Mem {
                addr: *addr,
                off: o + off,
                ty,
            }),
            Place::Reg(_) | Place::VecElem { .. } | Place::VecAgg { .. } => {
                Err(LowerError::MissingFact("field of a register".into()))
            }
        }
    }

    /// Continue in the current block when `pat` matches the value at `p`;
    /// jump to `fail` otherwise.
    fn pat_test(&mut self, pat: &ast::Pat, p: &Place, t: &Type, fail: BlockId) -> R<()> {
        match &pat.kind {
            PatKind::Wild | PatKind::Binding { .. } => Ok(()),
            PatKind::Lit(ast::LitPat::Str(text)) => {
                if !matches!(t, Type::Str)
                    && !matches!(t, Type::Ref { inner, .. } if matches!(**inner, Type::Str))
                {
                    return Err(LowerError::MissingFact("text pattern operand".into()));
                }
                let v = self.read_place(p)?;
                let k = self.new_local(Ty::Obj);
                self.emit(Inst::HeapText {
                    dst: k,
                    text: text.clone(),
                });
                let ok = self.new_local(Ty::Bool);
                self.heap(Some(ok), HeapOp::StrEq, Some(v), Some(k));
                self.branch_or_fail(ok, fail);
                Ok(())
            }
            PatKind::Lit(lit) => {
                let ty = map_ty(t)?;
                let k = match lit {
                    ast::LitPat::Int { value, neg, .. } => {
                        let bits = if *neg { value.wrapping_neg() } else { *value };
                        self.int_const_bits(ty, bits)?
                    }
                    ast::LitPat::Float { text, .. } => self.float_const(ty, text, false)?,
                    ast::LitPat::Bool(b) => {
                        let l = self.new_local(Ty::Bool);
                        self.emit(Inst::Const {
                            dst: l,
                            value: Const::Bool(*b),
                        });
                        l
                    }
                    ast::LitPat::Char(c) => self.int_const(Ty::U32, *c as u32 as i128)?,
                    _ => return unsupported("string pattern"),
                };
                let v = self.read_place(p)?;
                let ok = self.new_local(Ty::Bool);
                self.emit(Inst::Bin {
                    dst: ok,
                    op: BinOp::Eq,
                    ty,
                    lhs: v,
                    rhs: k,
                });
                self.branch_or_fail(ok, fail);
                Ok(())
            }
            PatKind::Tuple(items) => {
                let fields = self.layouts.fields(t)?;
                for (item, (off, ft)) in items.iter().zip(fields) {
                    let sp = Self::sub_place(p, off, ft.clone())?;
                    self.pat_test(item, &sp, &ft, fail)?;
                }
                Ok(())
            }
            PatKind::Path(path) if self.const_of(path).is_some() => {
                let Some(c) = self.const_of(path) else {
                    unreachable!()
                };
                let ty = map_ty(t)?;
                let k = self.const_value(ty, &c)?;
                let v = self.read_place(p)?;
                let ok = self.new_local(Ty::Bool);
                self.emit(Inst::Bin {
                    dst: ok,
                    op: BinOp::Eq,
                    ty,
                    lhs: v,
                    rhs: k,
                });
                self.branch_or_fail(ok, fail);
                Ok(())
            }
            PatKind::Path(path) => {
                let v = self.pat_variant(path)?;
                self.tag_test(p, v, fail)
            }
            PatKind::Variant { path, fields } => {
                let v = self.pat_variant(path)?;
                self.tag_test(p, v, fail)?;
                for (sub, off, ft) in self.variant_subpats(path, fields, t, v)? {
                    let sp = Self::sub_place(p, off, ft.clone())?;
                    self.pat_test(sub, &sp, &ft, fail)?;
                }
                Ok(())
            }
        }
    }

    /// Bind the variables of a pattern that matched the value at `p`.
    fn pat_bind(&mut self, pat: &ast::Pat, p: &Place, t: &Type) -> R<()> {
        if self.bind_ref.is_some() && matches!(pat.kind, PatKind::Binding { .. }) && self.owns(t)? {
            return unsupported(format!(
                "opaque runtime handle `{t}` bound by a pattern (inner scope)"
            ));
        }
        match &pat.kind {
            PatKind::Binding { name, .. } if self.bind_ref.is_some() => {
                let mutable = self.bind_ref == Some(true);
                let rt = Type::Ref {
                    mutable,
                    inner: Box::new(t.clone()),
                };
                let slot = if map_ty(&rt)? == Ty::Obj {
                    // `&String` / `&Vec`: the handle itself.
                    self.read_place(p)?
                } else {
                    let Place::Mem { addr, off, .. } = p else {
                        return Err(LowerError::MissingFact(
                            "bounded borrow of a register".into(),
                        ));
                    };
                    self.offset(*addr, *off)
                };
                self.vars.insert((pat.span, name.name.clone()), (slot, rt));
                Ok(())
            }
            PatKind::Binding { name, .. } => {
                let slot = if Layouts::is_agg(t) {
                    let Place::Mem { addr, off, .. } = p else {
                        return Err(LowerError::MissingFact("aggregate in a register".into()));
                    };
                    let a = self.offset(*addr, *off);
                    self.snapshot(a, t)?
                } else {
                    let v = self.read_place(p)?;
                    let slot = self.new_local(map_ty(t)?);
                    self.emit(Inst::Copy { dst: slot, src: v });
                    slot
                };
                self.own(slot, t)?;
                self.vars
                    .insert((pat.span, name.name.clone()), (slot, t.clone()));
                Ok(())
            }
            PatKind::Tuple(items) => {
                let fields = self.layouts.fields(t)?;
                for (item, (off, ft)) in items.iter().zip(fields) {
                    let sp = Self::sub_place(p, off, ft.clone())?;
                    self.pat_bind(item, &sp, &ft)?;
                }
                Ok(())
            }
            PatKind::Variant { path, fields } => {
                let v = self.pat_variant(path)?;
                for (sub, off, ft) in self.variant_subpats(path, fields, t, v)? {
                    let sp = Self::sub_place(p, off, ft.clone())?;
                    self.pat_bind(sub, &sp, &ft)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn read_place(&mut self, p: &Place) -> R<Local> {
        match p {
            Place::Reg(l) => Ok(*l),
            Place::VecAgg { o, base, ty } => self.vec_value(*o, *base, ty),
            Place::VecElem { h, i, ty } => self.read(Place::VecElem {
                h: *h,
                i: *i,
                ty: *ty,
            }),
            Place::Mem { addr, off, ty } => self.read(Place::Mem {
                addr: *addr,
                off: *off,
                ty: ty.clone(),
            }),
        }
    }

    fn pat_variant(&self, path: &ast::Path) -> R<usize> {
        match self.checked.facts.resolutions.get(&path.id) {
            Some(Resolution::Variant { variant, .. }) => Ok(*variant),
            Some(Resolution::BuiltinConst { path }) if path == "Option::None" => Ok(0),
            Some(Resolution::BuiltinFn { path }) if path == "Option::Some" => Ok(1),
            Some(Resolution::BuiltinFn { path }) if path == "Result::Ok" => Ok(0),
            Some(Resolution::BuiltinFn { path }) if path == "Result::Err" => Ok(1),
            Some(Resolution::BuiltinFn { path }) => unsupported(format!("`{path}` pattern")),
            Some(Resolution::Item { .. }) => unsupported("constant pattern"),
            _ => Err(LowerError::MissingFact("pattern resolution".into())),
        }
    }

    /// Sub-patterns of a variant pattern with the offset and type of the
    /// payload field each one matches.
    fn variant_subpats<'p>(
        &self,
        path: &ast::Path,
        fields: &'p ast::VariantPatFields,
        t: &Type,
        v: usize,
    ) -> R<Vec<(&'p ast::Pat, u32, Type)>> {
        let layout = self.layouts.variant_fields(t, v)?;
        match fields {
            ast::VariantPatFields::Tuple(pats) => Ok(pats
                .iter()
                .zip(layout)
                .map(|(p, (off, ft))| (p, off, ft))
                .collect()),
            ast::VariantPatFields::Struct(fps) => {
                let Some((enum_item, _)) = self.variant_of(path) else {
                    return Err(LowerError::MissingFact("struct variant".into()));
                };
                let names: Vec<String> = self
                    .checked
                    .facts
                    .enums
                    .get(&enum_item)
                    .and_then(|i| i.variants.get(v))
                    .map(|vi| vi.fields.iter().map(|f| f.name.clone()).collect())
                    .ok_or_else(|| LowerError::MissingFact("variant fields".into()))?;
                fps.iter()
                    .map(|fp| {
                        let i = names
                            .iter()
                            .position(|n| *n == fp.name.name)
                            .ok_or_else(|| LowerError::MissingFact("variant field".into()))?;
                        let (off, ft) = layout[i].clone();
                        Ok((&fp.pat, off, ft))
                    })
                    .collect()
            }
        }
    }

    fn tag_test(&mut self, p: &Place, v: usize, fail: BlockId) -> R<()> {
        let Place::Mem { addr, off, .. } = p else {
            return Err(LowerError::MissingFact("enum in a register".into()));
        };
        let tag = self.new_local(Ty::U32);
        self.emit(Inst::Load {
            dst: tag,
            ty: Ty::U32,
            addr: *addr,
            offset: *off,
        });
        let k = self.tag_const(v);
        let ok = self.new_local(Ty::Bool);
        self.emit(Inst::Bin {
            dst: ok,
            op: BinOp::Eq,
            ty: Ty::U32,
            lhs: tag,
            rhs: k,
        });
        self.branch_or_fail(ok, fail);
        Ok(())
    }

    fn branch_or_fail(&mut self, ok: Local, fail: BlockId) {
        let cont = self.new_block();
        self.set_term(Term::Branch {
            cond: ok,
            then_to: cont,
            else_to: fail,
        });
        self.switch_to(cont);
    }

    fn join_value(&mut self, result: Local, v: Local, t: &Type, agg: bool) -> R<()> {
        if self.dead {
            return Ok(());
        }
        if agg {
            self.copy(result, 0, v, 0, t)
        } else {
            self.emit(Inst::Copy {
                dst: result,
                src: v,
            });
            Ok(())
        }
    }

    fn int_const(&mut self, ty: Ty, value: i128) -> R<Local> {
        self.int_const_bits(ty, value as u128)
    }

    /// An integer constant without an intermediate `i128` conversion: every
    /// `u128` bit pattern is meaningful, and `I128` uses two's complement.
    fn int_const_bits(&mut self, ty: Ty, bits: u128) -> R<Local> {
        let Some(width) = ty.int_bits() else {
            return unsupported(format!("integer literal of type {}", ty.name()));
        };
        if width < 128 {
            let value = bits as i128;
            let (min, max) = if ty.is_signed() {
                (-(1i128 << (width - 1)), (1i128 << (width - 1)) - 1)
            } else {
                (0, (1i128 << width) - 1)
            };
            if value < min || value > max {
                return Err(LowerError::MissingFact(format!(
                    "literal {bits} out of range for {}",
                    ty.name()
                )));
            }
        }
        let l = self.new_local(ty);
        self.emit(Inst::Const {
            dst: l,
            value: if ty.is_wide() {
                Const::Wide { ty, bits }
            } else {
                Const::Int {
                    ty,
                    value: bits as i128,
                }
            },
        });
        Ok(l)
    }

    fn float_const(&mut self, ty: Ty, text: &str, neg: bool) -> R<Local> {
        let clean: String = text.chars().filter(|c| *c != '_').collect();
        let bad = || LowerError::MissingFact(format!("float `{text}`"));
        let value = match ty {
            Ty::F32 => {
                let v: f32 = clean.parse().map_err(|_| bad())?;
                Const::F32Bits(if neg { -v } else { v }.to_bits())
            }
            Ty::F64 => {
                let v: f64 = clean.parse().map_err(|_| bad())?;
                Const::F64Bits(if neg { -v } else { v }.to_bits())
            }
            _ => return unsupported("float literal of non-float type"),
        };
        let l = self.new_local(ty);
        self.emit(Inst::Const { dst: l, value });
        Ok(l)
    }

    fn binary(&mut self, op: ast::BinOp, lhs: &Expr, rhs: &Expr) -> R<Local> {
        use ast::BinOp as B;
        if matches!(op, B::And | B::Or) {
            // Short-circuit (MACH O2): the right operand runs only if needed.
            let result = self.new_local(Ty::Bool);
            let l = self.expr(lhs)?;
            self.emit(Inst::Copy {
                dst: result,
                src: l,
            });
            let (rhs_b, join) = (self.new_block(), self.new_block());
            let (then_to, else_to) = if op == B::And {
                (rhs_b, join)
            } else {
                (join, rhs_b)
            };
            self.set_term(Term::Branch {
                cond: l,
                then_to,
                else_to,
            });
            self.switch_to(rhs_b);
            let r = self.expr(rhs)?;
            self.emit(Inst::Copy {
                dst: result,
                src: r,
            });
            self.set_term(Term::Jump(join));
            self.switch_to(join);
            return Ok(result);
        }
        let lt = self.ty_of(lhs)?;
        let rt = self.ty_of(rhs)?;
        if lt == Ty::Obj && rt == Ty::Obj && matches!(op, ast::BinOp::Eq | ast::BinOp::Ne) {
            // A comparison only reads: `*r` is the handle that `r` borrows.
            fn borrowed(e: &Expr) -> &Expr {
                match &e.kind {
                    ExprKind::Unary {
                        op: ast::UnOp::Deref,
                        expr,
                    } => expr,
                    _ => e,
                }
            }
            let (a, b) = (self.expr(borrowed(lhs))?, self.expr(borrowed(rhs))?);
            if self.is_vec(lhs)? {
                return unsupported("`==` on vectors");
            }
            let eq = self.new_local(Ty::Bool);
            self.emit(Inst::Heap {
                dst: Some(eq),
                op: HeapOp::StrEq,
                a: Some(a),
                b: Some(b),
            });
            if op == ast::BinOp::Eq {
                return Ok(eq);
            }
            let ne = self.new_local(Ty::Bool);
            self.emit(Inst::Un {
                dst: ne,
                op: UnOp::Not,
                ty: Ty::Bool,
                src: eq,
            });
            return Ok(ne);
        }
        if lt == Ty::Obj || rt == Ty::Obj {
            return unsupported("operator on a string or a vector");
        }
        if lt == Ty::Ptr || rt == Ty::Ptr {
            return unsupported("operator on an aggregate or a reference");
        }
        let a = self.expr(lhs)?;
        let b = self.expr(rhs)?;
        self.arith(op, lt, a, b, rt)
    }

    /// Emit a binary operation whose left operand has type `ty`.
    fn arith(&mut self, op: ast::BinOp, ty: Ty, a: Local, b: Local, b_ty: Ty) -> R<Local> {
        use ast::BinOp as B;
        let iop = match op {
            B::Add => BinOp::Add,
            B::Sub => BinOp::Sub,
            B::Mul => BinOp::Mul,
            B::Div => BinOp::Div,
            B::Rem => BinOp::Rem,
            B::BitAnd => BinOp::BitAnd,
            B::BitOr => BinOp::BitOr,
            B::BitXor => BinOp::BitXor,
            B::Shl => BinOp::Shl,
            B::Shr => BinOp::Shr,
            B::Eq => BinOp::Eq,
            B::Ne => BinOp::Ne,
            B::Lt => BinOp::Lt,
            B::Le => BinOp::Le,
            B::Gt => BinOp::Gt,
            B::Ge => BinOp::Ge,
            B::And | B::Or => unreachable!("handled by `binary`"),
        };
        let rhs = if matches!(iop, BinOp::Shl | BinOp::Shr) {
            // The shift amount is always a `u64` slot (negative amounts are
            // refused by the checker, D-19-1).
            if !b_ty.is_int() {
                return unsupported("non-integer shift amount");
            }
            let c = self.new_local(Ty::U64);
            self.emit(Inst::Cast {
                dst: c,
                from: b_ty,
                to: Ty::U64,
                src: b,
            });
            c
        } else {
            b
        };
        let cmp = matches!(
            iop,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
        );
        let dst = self.new_local(if cmp { Ty::Bool } else { ty });
        self.emit(Inst::Bin {
            dst,
            op: iop,
            ty,
            lhs: a,
            rhs,
        });
        Ok(dst)
    }

    fn for_range(&mut self, pat: &ast::Pat, iter: &Expr, body: &AstBlock) -> R<Local> {
        match self.type_of(iter)? {
            Type::Vec(_) => return self.for_vec(pat, iter, body),
            Type::Ref { mutable, inner } if matches!(*inner, Type::Vec(_)) => {
                return self.for_vec_ref(pat, iter, body, mutable);
            }
            Type::Ref { mutable, inner } if is_map(&inner) => {
                return self.for_map_ref(pat, iter, body, mutable);
            }
            _ => {}
        }
        let ExprKind::Range {
            start: Some(start),
            end: Some(end),
            inclusive: false,
        } = &iter.kind
        else {
            return unsupported("`for` over something other than `a..b`");
        };
        let name = match &pat.kind {
            PatKind::Binding { name, .. } => Some(name.name.clone()),
            PatKind::Wild => None,
            _ => return unsupported("`for` pattern"),
        };
        let st = self.type_of(start)?;
        let ty = map_ty(&st)?;
        if !ty.is_int() {
            return unsupported("non-integer range");
        }
        let i = self.new_local(ty);
        let s = self.expr(start)?;
        self.emit(Inst::Copy { dst: i, src: s });
        let end_v = self.expr(end)?;
        let end_slot = self.new_local(ty);
        self.emit(Inst::Copy {
            dst: end_slot,
            src: end_v,
        });
        let (head, bodyb, step, exit) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        self.set_term(Term::Jump(head));
        self.switch_to(head);
        let c = self.new_local(Ty::Bool);
        self.emit(Inst::Bin {
            dst: c,
            op: BinOp::Lt,
            ty,
            lhs: i,
            rhs: end_slot,
        });
        self.set_term(Term::Branch {
            cond: c,
            then_to: bodyb,
            else_to: exit,
        });
        self.switch_to(bodyb);
        // The loop variable is a fresh binding per iteration (a copy of `i`).
        let var = self.new_local(ty);
        self.emit(Inst::Copy { dst: var, src: i });
        if let Some(name) = name {
            self.vars.insert((pat.span, name), (var, st));
        }
        self.loops.push(LoopCtx {
            break_to: exit,
            continue_to: step,
            owner_base: self.owners.len(),
            wb_base: self.loop_wb.len(),
        });
        self.block(body)?;
        self.loops.pop();
        self.set_term(Term::Jump(step));
        self.switch_to(step);
        // `i < end` holds here, so `i + 1` cannot overflow.
        let one = self.int_const(ty, 1)?;
        let next = self.new_local(ty);
        self.emit(Inst::Bin {
            dst: next,
            op: BinOp::Add,
            ty,
            lhs: i,
            rhs: one,
        });
        self.emit(Inst::Copy { dst: i, src: next });
        self.set_term(Term::Jump(head));
        self.switch_to(exit);
        Ok(self.unit())
    }

    /// `for x in v` over an owned `Vec<T>` (EXPR-6.4): the vector is
    /// consumed, its elements are visited in order by index. The length is
    /// read once: the body cannot reach `v`, which the loop owns.
    fn for_vec(&mut self, pat: &ast::Pat, iter: &Expr, body: &AstBlock) -> R<Local> {
        let name = match &pat.kind {
            PatKind::Binding { name, .. } => Some(name.name.clone()),
            PatKind::Wild => None,
            _ => return unsupported("`for` pattern"),
        };
        let Type::Vec(et) = self.type_of(iter)? else {
            return Err(LowerError::MissingFact("`for` over a non-vector".into()));
        };
        let et = *et;
        let agg = self.vec_agg_elem(iter)?.is_some();
        let elem = if agg { Ty::Obj } else { self.vec_elem(iter)? };
        // Consuming a vector of handles: each iteration owns its element.
        let owning = self.owns(&et)?;
        if owning && (opaque_kind(&et).is_none() || self.timeouts || self.draining.is_some()) {
            return unsupported(format!("`for` consuming a `Vec<{et}>` of host handles"));
        }
        let h = if owning {
            self.moved_value(iter)?
        } else {
            self.expr(iter)?
        };
        let len = self.new_local(Ty::U64);
        self.heap(Some(len), HeapOp::VecLen, Some(h), None);
        let i = self.u64_const(0);
        let (head, bodyb, step, exit) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        self.set_term(Term::Jump(head));
        self.switch_to(head);
        let c = self.new_local(Ty::Bool);
        self.emit(Inst::Bin {
            dst: c,
            op: BinOp::Lt,
            ty: Ty::U64,
            lhs: i,
            rhs: len,
        });
        self.set_term(Term::Branch {
            cond: c,
            then_to: bodyb,
            else_to: exit,
        });
        self.switch_to(bodyb);
        let raw = self.new_local(elem);
        self.heap(Some(raw), HeapOp::VecGet, Some(h), Some(i));
        let var = if agg {
            self.vec_value(raw, LeafBase::Static(0), &et)?
        } else {
            raw
        };
        if let Some(name) = name {
            self.vars.insert((pat.span, name), (var, et.clone()));
        }
        let base = self.owners.len();
        self.loops.push(LoopCtx {
            break_to: exit,
            continue_to: step,
            owner_base: base,
            wb_base: self.loop_wb.len(),
        });
        if owning {
            self.draining = Some(self.loops.len());
            self.own(var, &et)?;
        }
        self.block(body)?;
        self.loops.pop();
        if owning {
            self.draining = None;
            self.drop_since(base)?;
            self.owners.truncate(base);
        }
        self.set_term(Term::Jump(step));
        self.switch_to(step);
        // `i < len <= u64::MAX` holds here, so `i + 1` cannot overflow.
        let one = self.u64_const(1);
        let next = self.new_local(Ty::U64);
        self.emit(Inst::Bin {
            dst: next,
            op: BinOp::Add,
            ty: Ty::U64,
            lhs: i,
            rhs: one,
        });
        self.emit(Inst::Copy { dst: i, src: next });
        self.set_term(Term::Jump(head));
        self.switch_to(exit);
        Ok(self.unit())
    }

    /// Store back the pending `for x in &mut v` copies from index `from`
    /// (innermost first), without forgetting them: the other exits of the
    /// same iterations still need them.
    fn flush_wb(&mut self, from: usize) -> R<()> {
        for k in (from..self.loop_wb.len()).rev() {
            let (h, i, addr, agg, ty, map, commit, base) = {
                let w = &self.loop_wb[k];
                (
                    w.h,
                    w.i,
                    w.addr,
                    w.agg,
                    w.ty.clone(),
                    w.map,
                    w.commit,
                    w.base,
                )
            };
            if let Some(vals) = commit {
                self.heap(None, HeapOp::MapSetVals, Some(h), Some(vals));
                continue;
            }
            if let Some((key, present)) = map {
                // Store the copy back only if the entry existed.
                let (yes, done) = (self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: present,
                    then_to: yes,
                    else_to: done,
                });
                self.switch_to(yes);
                let w = self.value_word(addr, &ty)?;
                let (p, o) = (
                    self.new_local(Ty::Bool),
                    self.new_local(map_ty(&ty).map(|t| {
                        if Layouts::boxed(&ty) {
                            Ty::Obj
                        } else {
                            t
                        }
                    })?),
                );
                self.emit(Inst::MapInsert {
                    h,
                    key,
                    val: w,
                    present: p,
                    old: o,
                });
                self.set_term(Term::Jump(done));
                self.switch_to(done);
                continue;
            }
            match agg {
                Some(o) => self.vec_store(o, base, &ty, addr)?,
                None => {
                    let lt = map_ty(&ty)?;
                    let x = self.new_local(lt);
                    self.emit(Inst::Load {
                        dst: x,
                        ty: lt,
                        addr,
                        offset: 0,
                    });
                    self.emit(Inst::VecSet { h, i, x });
                }
            }
        }
        Ok(())
    }

    /// P3: the raw word that stores a `V` held at `addr` in a map: the
    /// scalar itself, or a fresh word vector of an aggregate's leaves.
    fn value_word(&mut self, addr: Local, t: &Type) -> R<Local> {
        if Layouts::boxed(t) {
            return self.agg_words(addr, t);
        }
        let lt = map_ty(t)?;
        let x = self.new_local(lt);
        self.emit(Inst::Load {
            dst: x,
            ty: lt,
            addr,
            offset: 0,
        });
        Ok(x)
    }

    /// A fresh word vector holding the leaves of the aggregate at `addr`.
    fn agg_words(&mut self, addr: Local, t: &Type) -> R<Local> {
        let o = self.new_local(Ty::Obj);
        self.heap(Some(o), HeapOp::VecNew, None, None);
        for (off, lt) in self.vec_leaves(t)? {
            let tmp = self.new_local(lt);
            self.emit(Inst::Load {
                dst: tmp,
                ty: lt,
                addr,
                offset: off,
            });
            self.heap(None, HeapOp::VecPush, Some(o), Some(tmp));
        }
        Ok(o)
    }

    /// RFC-UI-LANG-1 P3: the `Map` methods (STD-20). `Ok(None)` for any
    /// other path.
    fn map_method(&mut self, recv: &Expr, path: &str, args: &[Expr]) -> R<Option<Local>> {
        if path.starts_with("Arena::") {
            return self.arena_method(recv, path, args).map(Some);
        }
        if !path.starts_with("Map::") {
            return Ok(None);
        }
        let (k, v) = map_kv(&self.type_of(recv)?)
            .ok_or_else(|| LowerError::MissingFact("receiver of a `Map` method".into()))?;
        let h = self.borrowed_receiver(recv)?;
        let vword = if Layouts::boxed(&v) {
            Ty::Obj
        } else {
            map_ty(&v)?
        };
        Ok(Some(match (path, args) {
            ("Map::len", []) => {
                let n = self.new_local(Ty::Usize);
                self.heap(Some(n), HeapOp::MapLen, Some(h), None);
                n
            }
            ("Map::is_empty", []) => {
                let n = self.new_local(Ty::Usize);
                self.heap(Some(n), HeapOp::MapLen, Some(h), None);
                let z = self.int_const(Ty::Usize, 0)?;
                let b = self.new_local(Ty::Bool);
                self.emit(Inst::Bin {
                    dst: b,
                    op: BinOp::Eq,
                    ty: Ty::Usize,
                    lhs: n,
                    rhs: z,
                });
                b
            }
            ("Map::insert", [ka, va]) => {
                let mut key = self.expr(ka)?;
                if is_wide_scalar(&k) {
                    let addr = self.spill(key, &k)?;
                    key = self.wide_key(addr)?;
                }
                let val = self.map_val_of(va, &v)?;
                let (present, old) = (self.new_local(Ty::Bool), self.new_local(vword));
                self.emit(Inst::MapInsert {
                    h,
                    key,
                    val,
                    present,
                    old,
                });
                self.map_option(present, old, &v, None)?
            }
            ("Map::remove", [ka]) => {
                let key = self.map_key_of_ref(ka, &k)?;
                let (present, old) = (self.new_local(Ty::Bool), self.new_local(vword));
                self.emit(Inst::MapRemove {
                    h,
                    key,
                    present,
                    old,
                });
                self.map_option(present, old, &v, None)?
            }
            ("Map::contains_key", [ka]) => {
                let key = self.map_key_of_ref(ka, &k)?;
                let (present, value) = (self.new_local(Ty::Bool), self.new_local(vword));
                self.emit(Inst::MapGet {
                    h,
                    key,
                    present,
                    value,
                });
                present
            }
            ("Map::get" | "Map::get_mut", [ka]) => {
                let mutable = path == "Map::get_mut";
                let key = self.map_key_of_ref(ka, &k)?;
                let (present, value) = (self.new_local(Ty::Bool), self.new_local(vword));
                self.emit(Inst::MapGet {
                    h,
                    key,
                    present,
                    value,
                });
                let opt = self.map_option(present, value, &v, Some(mutable))?;
                let heap_v = vword == Ty::Obj && !Layouts::boxed(&v);
                if mutable && !heap_v {
                    // The view is a copy: store it back when it ends (the
                    // enclosing `match`, else the statement), on every exit.
                    let opt_ty = Type::Option(Box::new(Type::Ref {
                        mutable: true,
                        inner: Box::new(v.clone()),
                    }));
                    let (off, _) = self.layouts.variant_fields(&opt_ty, 1)?[0];
                    let addr = self.new_local(Ty::Ptr);
                    self.emit(Inst::Load {
                        dst: addr,
                        ty: Ty::Ptr,
                        addr: opt,
                        offset: off,
                    });
                    self.loop_wb.push(LoopWriteBack {
                        h,
                        i: key,
                        ty: v.clone(),
                        addr,
                        agg: None,
                        base: LeafBase::Static(0),
                        map: Some((key, present)),
                        commit: None,
                        stmt: true,
                    });
                }
                opt
            }
            _ => return Err(LowerError::MissingFact(format!("arity of `{path}`"))),
        }))
    }

    /// RFC-UI-LANG-2 (STD-21): the `Arena` methods, on the `Map*` operations
    /// of the heap with packed handles as keys (IR v1.8).
    fn arena_method(&mut self, recv: &Expr, path: &str, args: &[Expr]) -> R<Local> {
        let (_, v) = map_kv(&self.type_of(recv)?)
            .ok_or_else(|| LowerError::MissingFact("receiver of an `Arena` method".into()))?;
        let h = self.borrowed_receiver(recv)?;
        let vword = if Layouts::boxed(&v) {
            Ty::Obj
        } else {
            map_ty(&v)?
        };
        Ok(match (path, args) {
            ("Arena::len", []) => {
                let n = self.new_local(Ty::Usize);
                self.heap(Some(n), HeapOp::MapLen, Some(h), None);
                n
            }
            ("Arena::is_empty", []) => {
                let n = self.new_local(Ty::Usize);
                self.heap(Some(n), HeapOp::MapLen, Some(h), None);
                let z = self.int_const(Ty::Usize, 0)?;
                let b = self.new_local(Ty::Bool);
                self.emit(Inst::Bin {
                    dst: b,
                    op: BinOp::Eq,
                    ty: Ty::Usize,
                    lhs: n,
                    rhs: z,
                });
                b
            }
            ("Arena::insert", [xa]) => {
                let val = self.map_val_of(xa, &v)?;
                let dst = self.new_local(Ty::U64);
                self.heap(Some(dst), HeapOp::ArenaInsert, Some(h), Some(val));
                dst
            }
            ("Arena::remove", [ka]) => {
                let key = self.expr(ka)?;
                let (present, old) = (self.new_local(Ty::Bool), self.new_local(vword));
                self.emit(Inst::MapRemove {
                    h,
                    key,
                    present,
                    old,
                });
                self.map_option(present, old, &v, None)?
            }
            ("Arena::contains", [ka]) => {
                let key = self.expr(ka)?;
                let (present, value) = (self.new_local(Ty::Bool), self.new_local(vword));
                self.emit(Inst::MapGet {
                    h,
                    key,
                    present,
                    value,
                });
                present
            }
            ("Arena::get" | "Arena::get_mut", [ka]) => {
                let mutable = path == "Arena::get_mut";
                let key = self.expr(ka)?;
                let (present, value) = (self.new_local(Ty::Bool), self.new_local(vword));
                self.emit(Inst::MapGet {
                    h,
                    key,
                    present,
                    value,
                });
                let opt = self.map_option(present, value, &v, Some(mutable))?;
                let heap_v = vword == Ty::Obj && !Layouts::boxed(&v);
                if mutable && !heap_v {
                    // The view is a copy, written back into the live slot
                    // when it ends, on every exit (`MapInsert` on an arena).
                    let opt_ty = Type::Option(Box::new(Type::Ref {
                        mutable: true,
                        inner: Box::new(v.clone()),
                    }));
                    let (off, _) = self.layouts.variant_fields(&opt_ty, 1)?[0];
                    let addr = self.new_local(Ty::Ptr);
                    self.emit(Inst::Load {
                        dst: addr,
                        ty: Ty::Ptr,
                        addr: opt,
                        offset: off,
                    });
                    self.loop_wb.push(LoopWriteBack {
                        h,
                        i: key,
                        ty: v.clone(),
                        addr,
                        agg: None,
                        base: LeafBase::Static(0),
                        map: Some((key, present)),
                        commit: None,
                        stmt: true,
                    });
                }
                opt
            }
            _ => return Err(LowerError::MissingFact(format!("arity of `{path}`"))),
        })
    }

    /// P3: store back and forget the `get_mut` views that end with the
    /// current statement (those no `match` consumed).
    fn end_stmt_views(&mut self) -> R<()> {
        let first = self.loop_wb.iter().position(|w| w.stmt);
        if let Some(first) = first {
            if !self.dead {
                self.flush_wb(first)?;
            }
            self.loop_wb.truncate(first);
        }
        Ok(())
    }

    /// P3: the `MapKind` code of keys of type `k` (STD-20.2 order).
    fn map_kind(k: &Type) -> R<u64> {
        Ok(match k {
            Type::String => ravum_lang_ir_heap_kind(2),
            Type::I128 => ravum_lang_ir_heap_kind(3),
            Type::U128 => ravum_lang_ir_heap_kind(4),
            t if t.is_signed_int() => ravum_lang_ir_heap_kind(0),
            t if t.is_int() || matches!(t, Type::Bool | Type::Char) => ravum_lang_ir_heap_kind(1),
            // STD-21.11: a packed handle orders as (arena, slot, generation).
            t if ravum_lang_sema::builtins::is_handle_type(t) => ravum_lang_ir_heap_kind(1),
            _ => return unsupported(format!("`Map` key type `{k}`")),
        })
    }

    /// P3: the raw key word of an argument `&K` (a string handle, or the
    /// scalar read through the reference).
    fn map_key_of_ref(&mut self, arg: &Expr, k: &Type) -> R<Local> {
        let v = self.expr(arg)?;
        if is_wide_scalar(k) {
            return self.wide_key(v);
        }
        if matches!(k, Type::String) {
            return Ok(v);
        }
        let lt = map_ty(k)?;
        let x = self.new_local(lt);
        self.emit(Inst::Load {
            dst: x,
            ty: lt,
            addr: v,
            offset: 0,
        });
        Ok(x)
    }

    /// IR v1.29: the handle that stands for the 128-bit key at `addr`. Equal
    /// keys share one handle, so a repeated lookup allocates nothing.
    fn wide_key(&mut self, addr: Local) -> R<Local> {
        let (lo, hi) = (self.new_local(Ty::U64), self.new_local(Ty::U64));
        for (dst, offset) in [(lo, 0), (hi, 8)] {
            self.emit(Inst::Load {
                dst,
                ty: Ty::U64,
                addr,
                offset,
            });
        }
        let key = self.new_local(Ty::Obj);
        self.heap(Some(key), HeapOp::WideKey, Some(lo), Some(hi));
        Ok(key)
    }

    /// P3: the raw word of a value `V` passed by value.
    fn map_val_of(&mut self, arg: &Expr, v: &Type) -> R<Local> {
        let mut x = self.expr(arg)?;
        if is_wide_scalar(v) {
            x = self.spill(x, v)?;
        }
        if Layouts::boxed(v) {
            return self.agg_words(x, v);
        }
        Ok(x)
    }

    /// P3: an `Option<V>` (or `Option<&V>` when `view`) built from a map
    /// result `(present, word)`.
    fn map_option(
        &mut self,
        present: Local,
        word: Local,
        v: &Type,
        view: Option<bool>,
    ) -> R<Local> {
        let payload_ty = match view {
            Some(m) => Type::Ref {
                mutable: m,
                inner: Box::new(v.clone()),
            },
            None => v.clone(),
        };
        let opt = Type::Option(Box::new(payload_ty.clone()));
        let dst = self.alloc(&opt)?;
        let tag = self.new_local(Ty::U32);
        self.emit(Inst::Cast {
            dst: tag,
            from: Ty::Bool,
            to: Ty::U32,
            src: present,
        });
        self.emit(Inst::Store {
            ty: Ty::U32,
            addr: dst,
            offset: 0,
            src: tag,
        });
        let (yes, done) = (self.new_block(), self.new_block());
        self.set_term(Term::Branch {
            cond: present,
            then_to: yes,
            else_to: done,
        });
        self.switch_to(yes);
        let fields = self.layouts.variant_fields(&opt, 1)?;
        let (off, _) = fields[0];
        let heap_v = matches!(map_ty(v)?, Ty::Obj) && !Layouts::is_agg(v);
        let payload = if Layouts::is_agg(v) || (is_wide_scalar(v) && view.is_some()) {
            // `word` is the entry's word vector: a copy of the value.
            self.vec_materialize(word, LeafBase::Static(0), v)?
        } else if is_wide_scalar(v) {
            self.vec_value(word, LeafBase::Static(0), v)?
        } else if view.is_some() && !heap_v {
            // A view of a scalar: the address of a copy.
            let slot = self.alloc(v)?;
            self.emit(Inst::Store {
                ty: map_ty(v)?,
                addr: slot,
                offset: 0,
                src: word,
            });
            slot
        } else {
            word
        };
        self.store_value(dst, off, payload, &payload_ty)?;
        self.set_term(Term::Jump(done));
        self.switch_to(done);
        Ok(dst)
    }

    /// RFC-UI-LANG-1 P3 (STD-20.4): `for (k, v) in &m` / `&mut m`, in
    /// increasing key order, over a snapshot of the keys and values taken
    /// when the loop starts (the map is borrowed for the whole loop, so it
    /// cannot change meanwhile). `k` is a key (handle or copy); `v` is the
    /// value's handle for a heap object, else a copy; under `&mut`, scalar
    /// copies go back to the snapshot each iteration and the snapshot to the
    /// map on every exit of the loop (`MapSetVals`).
    fn for_map_ref(
        &mut self,
        pat: &ast::Pat,
        iter: &Expr,
        body: &AstBlock,
        mutable: bool,
    ) -> R<Local> {
        let names: Vec<Option<(Span, String)>> = match &pat.kind {
            PatKind::Tuple(items) if items.len() == 2 => items
                .iter()
                .map(|p| match &p.kind {
                    PatKind::Binding { name, .. } => Ok(Some((p.span, name.name.clone()))),
                    PatKind::Wild => Ok(None),
                    _ => unsupported("`for` pattern over a map"),
                })
                .collect::<R<_>>()?,
            _ => return unsupported("`for` pattern over a map"),
        };
        let (k, v) = map_kv(&self.type_of(iter)?)
            .ok_or_else(|| LowerError::MissingFact("`for` over a non-map".into()))?;
        let h = self.expr(iter)?;
        let keys = self.new_local(Ty::Obj);
        self.heap(Some(keys), HeapOp::MapKeys, Some(h), None);
        let vals = self.new_local(Ty::Obj);
        self.heap(Some(vals), HeapOp::MapVals, Some(h), None);
        let v_agg = Layouts::boxed(&v);
        let v_heap = !v_agg && map_ty(&v)? == Ty::Obj;
        let commit_at = self.loop_wb.len();
        let commits = mutable && !v_agg && !v_heap;
        if commits {
            self.loop_wb.push(LoopWriteBack {
                h,
                i: h,
                ty: v.clone(),
                addr: vals,
                agg: None,
                base: LeafBase::Static(0),
                map: None,
                commit: Some(vals),
                stmt: false,
            });
        }
        let len = self.new_local(Ty::U64);
        self.heap(Some(len), HeapOp::VecLen, Some(keys), None);
        let i = self.u64_const(0);
        let (head, bodyb, step, exit) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        self.set_term(Term::Jump(head));
        self.switch_to(head);
        let c = self.new_local(Ty::Bool);
        self.emit(Inst::Bin {
            dst: c,
            op: BinOp::Lt,
            ty: Ty::U64,
            lhs: i,
            rhs: len,
        });
        self.set_term(Term::Branch {
            cond: c,
            then_to: bodyb,
            else_to: exit,
        });
        self.switch_to(bodyb);
        let base = self.loop_wb.len();
        // The key: a string handle, or the address of a copy; for an arena,
        // the handle itself, a copied value (STD-21.6).
        let arena = is_arena(&self.type_of(iter)?);
        let kword = self.new_local(if is_wide_scalar(&k) {
            Ty::Obj
        } else {
            map_ty(&k)?
        });
        self.heap(Some(kword), HeapOp::VecGet, Some(keys), Some(i));
        let kvar = if matches!(k, Type::String) || arena {
            kword
        } else if is_wide_scalar(&k) {
            self.vec_materialize(kword, LeafBase::Static(0), &k)?
        } else {
            let slot = self.alloc(&k)?;
            self.emit(Inst::Store {
                ty: map_ty(&k)?,
                addr: slot,
                offset: 0,
                src: kword,
            });
            slot
        };
        let vword = self.new_local(if v_agg { Ty::Obj } else { map_ty(&v)? });
        self.heap(Some(vword), HeapOp::VecGet, Some(vals), Some(i));
        let vvar = if v_heap {
            vword
        } else if v_agg {
            let addr = self.vec_materialize(vword, LeafBase::Static(0), &v)?;
            if mutable {
                // The snapshot shares the entry's word vector with the map.
                self.loop_wb.push(LoopWriteBack {
                    h: vals,
                    i,
                    ty: v.clone(),
                    addr,
                    agg: Some(vword),
                    base: LeafBase::Static(0),
                    map: None,
                    commit: None,
                    stmt: false,
                });
            }
            addr
        } else {
            let slot = self.alloc(&v)?;
            self.emit(Inst::Store {
                ty: map_ty(&v)?,
                addr: slot,
                offset: 0,
                src: vword,
            });
            if mutable {
                self.loop_wb.push(LoopWriteBack {
                    h: vals,
                    i,
                    ty: v.clone(),
                    addr: slot,
                    agg: None,
                    base: LeafBase::Static(0),
                    map: None,
                    commit: None,
                    stmt: false,
                });
            }
            slot
        };
        let kt = if arena {
            k.clone()
        } else {
            Type::Ref {
                mutable: false,
                inner: Box::new(k.clone()),
            }
        };
        let vt = Type::Ref {
            mutable,
            inner: Box::new(v.clone()),
        };
        for (n, (var, t)) in names.iter().zip([(kvar, kt), (vvar, vt)]) {
            if let Some(key) = n {
                self.vars.insert(key.clone(), (var, t));
            }
        }
        self.loops.push(LoopCtx {
            break_to: exit,
            continue_to: step,
            owner_base: self.owners.len(),
            wb_base: base,
        });
        self.block(body)?;
        self.loops.pop();
        self.flush_wb(base)?;
        self.loop_wb.truncate(base);
        self.set_term(Term::Jump(step));
        self.switch_to(step);
        let one = self.u64_const(1);
        let next = self.new_local(Ty::U64);
        self.emit(Inst::Bin {
            dst: next,
            op: BinOp::Add,
            ty: Ty::U64,
            lhs: i,
            rhs: one,
        });
        self.emit(Inst::Copy { dst: i, src: next });
        self.set_term(Term::Jump(head));
        self.switch_to(exit);
        if commits {
            self.heap(None, HeapOp::MapSetVals, Some(h), Some(vals));
            self.loop_wb.truncate(commit_at);
        }
        Ok(self.unit())
    }

    /// OWN-6.8 / P2: `for x in &v` / `for x in &mut v` over a `Vec<T>`.
    /// `x` is the element's handle for a heap object (writes act on the
    /// object itself), otherwise the address of a copy of the element; under
    /// `&mut` that copy is stored back on every exit of the iteration.
    fn for_vec_ref(
        &mut self,
        pat: &ast::Pat,
        iter: &Expr,
        body: &AstBlock,
        mutable: bool,
    ) -> R<Local> {
        let name = match &pat.kind {
            PatKind::Binding { name, .. } => Some(name.name.clone()),
            PatKind::Wild => None,
            _ => return unsupported("`for` pattern"),
        };
        let Type::Ref { inner, .. } = self.type_of(iter)? else {
            return Err(LowerError::MissingFact("`for` over a non-reference".into()));
        };
        let Type::Vec(et) = *inner else {
            return Err(LowerError::MissingFact("`for` over a non-vector".into()));
        };
        let et = *et;
        let agg = self.vec_agg_elem(iter)?.is_some();
        let rt = Type::Ref {
            mutable,
            inner: Box::new(et.clone()),
        };
        let heap = matches!(map_ty(&rt)?, Ty::Obj | Ty::Handle(_));
        let elem = if agg {
            Ty::Obj
        } else if heap {
            map_ty(&rt)?
        } else {
            self.vec_elem(iter)?
        };
        let h = self.expr(iter)?;
        let len = self.new_local(Ty::U64);
        self.heap(Some(len), HeapOp::VecLen, Some(h), None);
        let i = self.u64_const(0);
        let (head, bodyb, step, exit) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        self.set_term(Term::Jump(head));
        self.switch_to(head);
        let c = self.new_local(Ty::Bool);
        self.emit(Inst::Bin {
            dst: c,
            op: BinOp::Lt,
            ty: Ty::U64,
            lhs: i,
            rhs: len,
        });
        self.set_term(Term::Branch {
            cond: c,
            then_to: bodyb,
            else_to: exit,
        });
        self.switch_to(bodyb);
        let raw = self.new_local(elem);
        self.heap(Some(raw), HeapOp::VecGet, Some(h), Some(i));
        let base = self.loop_wb.len();
        let var = if heap {
            raw
        } else if agg {
            let addr = self.vec_materialize(raw, LeafBase::Static(0), &et)?;
            if mutable {
                self.loop_wb.push(LoopWriteBack {
                    h,
                    i,
                    ty: et.clone(),
                    addr,
                    agg: Some(raw),
                    base: LeafBase::Static(0),
                    map: None,
                    commit: None,
                    stmt: false,
                });
            }
            addr
        } else {
            let slot = self.alloc(&et)?;
            self.emit(Inst::Store {
                ty: elem,
                addr: slot,
                offset: 0,
                src: raw,
            });
            if mutable {
                self.loop_wb.push(LoopWriteBack {
                    h,
                    i,
                    ty: et.clone(),
                    addr: slot,
                    agg: None,
                    base: LeafBase::Static(0),
                    map: None,
                    commit: None,
                    stmt: false,
                });
            }
            slot
        };
        if let Some(name) = name {
            self.vars.insert((pat.span, name), (var, rt));
        }
        self.loops.push(LoopCtx {
            break_to: exit,
            continue_to: step,
            owner_base: self.owners.len(),
            wb_base: base,
        });
        self.block(body)?;
        self.loops.pop();
        self.flush_wb(base)?;
        self.loop_wb.truncate(base);
        self.set_term(Term::Jump(step));
        self.switch_to(step);
        // `i < len <= u64::MAX` holds here, so `i + 1` cannot overflow.
        let one = self.u64_const(1);
        let next = self.new_local(Ty::U64);
        self.emit(Inst::Bin {
            dst: next,
            op: BinOp::Add,
            ty: Ty::U64,
            lhs: i,
            rhs: one,
        });
        self.emit(Inst::Copy { dst: i, src: next });
        self.set_term(Term::Jump(head));
        self.switch_to(exit);
        Ok(self.unit())
    }

    /// Open a counted loop over the elements of vector `h`: the current
    /// block becomes the body, `i` the index. Close it with `loop_close`.
    fn loop_open(&mut self, h: Local) -> (Local, BlockId, BlockId) {
        let len = self.new_local(Ty::U64);
        self.heap(Some(len), HeapOp::VecLen, Some(h), None);
        let i = self.u64_const(0);
        let (head, body, exit) = (self.new_block(), self.new_block(), self.new_block());
        self.set_term(Term::Jump(head));
        self.switch_to(head);
        let c = self.new_local(Ty::Bool);
        self.emit(Inst::Bin {
            dst: c,
            op: BinOp::Lt,
            ty: Ty::U64,
            lhs: i,
            rhs: len,
        });
        self.set_term(Term::Branch {
            cond: c,
            then_to: body,
            else_to: exit,
        });
        self.switch_to(body);
        (i, head, exit)
    }

    fn loop_close(&mut self, i: Local, head: BlockId, exit: BlockId) {
        // `i < len <= u64::MAX` holds here, so `i + 1` cannot overflow.
        let one = self.u64_const(1);
        let next = self.new_local(Ty::U64);
        self.emit(Inst::Bin {
            dst: next,
            op: BinOp::Add,
            ty: Ty::U64,
            lhs: i,
            rhs: one,
        });
        self.emit(Inst::Copy { dst: i, src: next });
        self.set_term(Term::Jump(head));
        self.switch_to(exit);
    }

    /// Whether a value of type `t` owns a heap object (`String`, `Vec`),
    /// directly or in a field, payload or element.
    fn has_heap(&self, t: &Type) -> R<bool> {
        Ok(match t {
            Type::String | Type::Vec(_) => true,
            _ if is_map(t) => true,
            Type::Array { elem, .. } => self.has_heap(elem)?,
            _ if Layouts::is_agg(t) => {
                if let Some(vs) = self.layouts.variants(t)? {
                    let mut any = false;
                    for v in vs.iter().flatten() {
                        any |= self.has_heap(v)?;
                    }
                    any
                } else {
                    let mut any = false;
                    for (_, ft) in self.layouts.fields(t)? {
                        any |= self.has_heap(&ft)?;
                    }
                    any
                }
            }
            _ => false,
        })
    }

    /// The types whose values a value of type `t` holds directly.
    fn components(&self, t: &Type) -> R<Vec<Type>> {
        Ok(match t {
            Type::Vec(e) => vec![(**e).clone()],
            Type::Array { elem, .. } => vec![(**elem).clone()],
            _ if is_map(t) => map_kv(t).map(|(_, v)| v).into_iter().collect(),
            _ if Layouts::is_agg(t) => match self.layouts.variants(t)? {
                Some(vs) => vs.into_iter().flatten().collect(),
                None => self
                    .layouts
                    .fields(t)?
                    .into_iter()
                    .map(|(_, ft)| ft)
                    .collect(),
            },
            _ => Vec::new(),
        })
    }

    /// Whether a value of type `t` can hold another one of type `t`
    /// (`struct N { kids: Vec<N> }`). A generic type that nests a new
    /// instance of itself at every level never ends and is refused.
    fn is_recursive(&self, t: &Type) -> R<bool> {
        let mut seen = std::collections::BTreeSet::new();
        let mut work = self.components(t)?;
        while let Some(c) = work.pop() {
            if c == *t {
                return Ok(true);
            }
            if seen.insert(format!("{c:?}")) {
                if seen.len() > MAX_INSTANCES {
                    return unsupported("type that nests new instances of itself without end");
                }
                work.extend(self.components(&c)?);
            }
        }
        Ok(false)
    }

    /// OWN-6.14: deep clone of heap object `h` of type `t` (`String`,
    /// `Vec<T>`, a map or an arena): a fresh object whose own heap parts are
    /// cloned too. A recursive type is cloned by a function of its own.
    fn clone_heap(&mut self, h: Local, t: &Type) -> R<Local> {
        if !self.is_recursive(t)? {
            return self.clone_object(h, t);
        }
        let func = self.ids.borrow_mut().clone_fn(t);
        let out = self.new_local(Ty::Obj);
        self.emit(Inst::Call {
            dst: Some(out),
            func,
            args: vec![h],
        });
        Ok(out)
    }

    fn clone_object(&mut self, h: Local, t: &Type) -> R<Local> {
        if let Some((_, v)) = map_kv(t) {
            // A map: shallow copy, then every value holding a heap object
            // (or an aggregate's word vector) replaced by a deep copy.
            let out = self.new_local(Ty::Obj);
            self.heap(Some(out), HeapOp::MapClone, Some(h), None);
            if !self.has_heap(&v)? && !Layouts::boxed(&v) {
                return Ok(out);
            }
            let vals = self.new_local(Ty::Obj);
            self.heap(Some(vals), HeapOp::MapVals, Some(out), None);
            let fresh = self.new_local(Ty::Obj);
            self.heap(Some(fresh), HeapOp::VecNew, None, None);
            let (i, head, exit) = self.loop_open(vals);
            let w = self.new_local(Ty::Obj);
            self.heap(Some(w), HeapOp::VecGet, Some(vals), Some(i));
            let copy = if Layouts::is_agg(&v) {
                let addr = self.vec_materialize(w, LeafBase::Static(0), &v)?;
                self.deep_fix(addr, 0, &v)?;
                self.agg_words(addr, &v)?
            } else if is_wide_scalar(&v) {
                self.clone_words(w)
            } else {
                self.clone_heap(w, &v)?
            };
            self.heap(None, HeapOp::VecPush, Some(fresh), Some(copy));
            self.loop_close(i, head, exit);
            self.heap(None, HeapOp::MapSetVals, Some(out), Some(fresh));
            return Ok(out);
        }
        let Type::Vec(e) = t else {
            let d = self.new_local(Ty::Obj);
            self.heap(Some(d), HeapOp::StrClone, Some(h), None);
            return Ok(d);
        };
        let e = (**e).clone();
        if !self.has_heap(&e)? && !Layouts::boxed(&e) {
            let d = self.new_local(Ty::Obj);
            self.heap(Some(d), HeapOp::VecClone, Some(h), None);
            return Ok(d);
        }
        let out = self.new_local(Ty::Obj);
        self.heap(Some(out), HeapOp::VecNew, None, None);
        let (i, head, exit) = self.loop_open(h);
        let elem = self.new_local(Ty::Obj);
        self.heap(Some(elem), HeapOp::VecGet, Some(h), Some(i));
        let copy = if Layouts::is_agg(&e) {
            // One word vector per element: materialize, deep-fix, rebuild.
            let addr = self.vec_materialize(elem, LeafBase::Static(0), &e)?;
            self.deep_fix(addr, 0, &e)?;
            let o = self.new_local(Ty::Obj);
            self.heap(Some(o), HeapOp::VecNew, None, None);
            for (off, lt) in self.vec_leaves(&e)? {
                let tmp = self.new_local(lt);
                self.emit(Inst::Load {
                    dst: tmp,
                    ty: lt,
                    addr,
                    offset: off,
                });
                self.heap(None, HeapOp::VecPush, Some(o), Some(tmp));
            }
            o
        } else if is_wide_scalar(&e) {
            self.clone_words(elem)
        } else {
            self.clone_heap(elem, &e)?
        };
        self.heap(None, HeapOp::VecPush, Some(out), Some(copy));
        self.loop_close(i, head, exit);
        Ok(out)
    }

    /// A copy of the word vector `h`.
    fn clone_words(&mut self, h: Local) -> Local {
        let copy = self.new_local(Ty::Obj);
        self.heap(Some(copy), HeapOp::VecClone, Some(h), None);
        copy
    }

    /// OWN-6.14: after a shallow copy of a `t` at `addr + off`, replace every
    /// heap handle it holds by a deep clone, so the copy shares nothing. An
    /// enum (or `Option`, `Result`) is fixed under its current variant.
    fn deep_fix(&mut self, addr: Local, off: u32, t: &Type) -> R<()> {
        if !self.has_heap(t)? {
            return Ok(());
        }
        match t {
            _ if is_map(t) => {
                let h = self.new_local(Ty::Obj);
                self.emit(Inst::Load {
                    dst: h,
                    ty: Ty::Obj,
                    addr,
                    offset: off,
                });
                let c = self.clone_heap(h, t)?;
                self.emit(Inst::Store {
                    ty: Ty::Obj,
                    addr,
                    offset: off,
                    src: c,
                });
                Ok(())
            }
            Type::String | Type::Vec(_) => {
                let h = self.new_local(Ty::Obj);
                self.emit(Inst::Load {
                    dst: h,
                    ty: Ty::Obj,
                    addr,
                    offset: off,
                });
                let c = self.clone_heap(h, t)?;
                self.emit(Inst::Store {
                    ty: Ty::Obj,
                    addr,
                    offset: off,
                    src: c,
                });
                Ok(())
            }
            Type::Array { elem, len } => {
                let el = self.layouts.layout(elem)?;
                let stride = round_up(el.size, el.align);
                for k in 0..*len as u32 {
                    self.deep_fix(addr, off + k * stride, elem)?;
                }
                Ok(())
            }
            _ => {
                if let Some(vs) = self.layouts.variants(t)? {
                    let tag = self.new_local(Ty::U32);
                    self.emit(Inst::Load {
                        dst: tag,
                        ty: Ty::U32,
                        addr,
                        offset: off,
                    });
                    let join = self.new_block();
                    for (v, payload) in vs.iter().enumerate() {
                        let mut heap = false;
                        for p in payload {
                            heap |= self.has_heap(p)?;
                        }
                        if !heap {
                            continue;
                        }
                        let k = self.tag_const(v);
                        let is_v = self.new_local(Ty::Bool);
                        self.emit(Inst::Bin {
                            dst: is_v,
                            op: BinOp::Eq,
                            ty: Ty::U32,
                            lhs: tag,
                            rhs: k,
                        });
                        let (yes, next) = (self.new_block(), self.new_block());
                        self.set_term(Term::Branch {
                            cond: is_v,
                            then_to: yes,
                            else_to: next,
                        });
                        self.switch_to(yes);
                        for (fo, ft) in self.layouts.variant_fields(t, v)? {
                            self.deep_fix(addr, off + fo, &ft)?;
                        }
                        self.set_term(Term::Jump(join));
                        self.switch_to(next);
                    }
                    self.set_term(Term::Jump(join));
                    self.switch_to(join);
                    Ok(())
                } else {
                    for (fo, ft) in self.layouts.fields(t)? {
                        self.deep_fix(addr, off + fo, &ft)?;
                    }
                    Ok(())
                }
            }
        }
    }

    /// IR v1.2: the scalar builtin methods whose semantics map exactly onto
    /// one IR operation. Anything else (user methods, `checked_*` returning
    /// `Option`, `round`/`min`/`max`/`powf` whose NaN or tie rules would need
    /// more care, `to_string`) stays `Unsupported`.
    fn method_call(&mut self, e: &Expr, recv: &Expr, name: &str, args: &[Expr]) -> R<Local> {
        let path = match self.checked.facts.methods.get(&e.id) {
            Some(MethodTarget::Builtin { path, .. }) => path.clone(),
            Some(MethodTarget::User { item }) => {
                let item = *item;
                return self.user_method_call(e, recv, item, args);
            }
            _ => return unsupported(format!("method call `.{name}()`")),
        };
        let parse_ty = match path.as_str() {
            "String::parse_i64" | "str::parse_i64" => Some(Ty::I64),
            "String::parse_f64" | "str::parse_f64" => Some(Ty::F64),
            _ => None,
        };
        if let Some(ty) = parse_ty {
            if !args.is_empty() {
                return Err(LowerError::MissingFact(format!("arity of `{path}`")));
            }
            return self.parse_number(e, recv, ty);
        }
        let un = match path.as_str() {
            "int::abs" | "f64::abs" => Some(UnOp::Abs),
            "int::wrapping_neg" => Some(UnOp::WrappingNeg),
            "int::saturating_neg" => Some(UnOp::SaturatingNeg),
            "f64::sqrt" => Some(UnOp::Sqrt),
            "f64::floor" => Some(UnOp::Floor),
            "f64::ceil" => Some(UnOp::Ceil),
            _ => None,
        };
        let bin = match path.as_str() {
            "int::wrapping_add" => Some(BinOp::WrappingAdd),
            "int::wrapping_sub" => Some(BinOp::WrappingSub),
            "int::wrapping_mul" => Some(BinOp::WrappingMul),
            "int::saturating_add" => Some(BinOp::SaturatingAdd),
            "int::saturating_sub" => Some(BinOp::SaturatingSub),
            "int::saturating_mul" => Some(BinOp::SaturatingMul),
            // STD-6.5: same instruction as the free `math::min`/`max`, so
            // NaN and the signed-zero tie are answered identically.
            "f64::min" => Some(BinOp::MathMin),
            "f64::max" => Some(BinOp::MathMax),
            "f64::powf" => Some(BinOp::Pow),
            _ => None,
        };
        self.gate_owned_method(&self.type_of(recv)?, &path)?;
        let ty = self.ty_of(recv)?;
        if let Some(r) = self.map_method(recv, &path, args)? {
            return Ok(r);
        }
        if let Some(r) = self.heap_method(e, recv, &path, args)? {
            return Ok(r);
        }
        if let Some(m) = path.strip_prefix("Option::") {
            return self.option_method(e, recv, m, args);
        }
        if let Some(m) = path.strip_prefix("Result::") {
            let m = match m {
                "is_ok" => "is_some",
                "is_err" => "is_none",
                other => other,
            };
            return self.option_method(e, recv, m, args);
        }
        if let Some(m) = path.strip_prefix("int::checked_") {
            return self.checked_method(e, recv, m, args, ty);
        }
        match (un, bin, args) {
            (Some(op), None, []) if crate::ir::un_op_accepts(op, ty) => {
                let src = self.expr(recv)?;
                let dst = self.new_local(ty);
                self.emit(Inst::Un { dst, op, ty, src });
                Ok(dst)
            }
            (None, Some(op), [arg])
                if crate::ir::bin_op_accepts(op, ty) && self.ty_of(arg)? == ty =>
            {
                let lhs = self.expr(recv)?;
                let rhs = self.expr(arg)?;
                let dst = self.new_local(ty);
                self.emit(Inst::Bin {
                    dst,
                    op,
                    ty,
                    lhs,
                    rhs,
                });
                Ok(dst)
            }
            _ => unsupported(format!("method call `.{name}()` (`{path}`)")),
        }
    }

    /// `int::checked_*` → `Option<T>`: `None` exactly when the plain
    /// operation would trap (overflow, division or remainder by zero), else
    /// `Some(result)`. The operation itself only runs on the `Some` path.
    fn checked_method(
        &mut self,
        e: &Expr,
        recv: &Expr,
        m: &str,
        args: &[Expr],
        ty: Ty,
    ) -> R<Local> {
        if !ty.is_int() {
            return unsupported("`checked_*` on a non-integer");
        }
        let t = self.type_of(e)?;
        let a = self.expr(recv)?;
        let b = match (m, args) {
            ("neg", []) => None,
            (_, [arg]) if self.ty_of(arg)? == ty => Some(self.expr(arg)?),
            _ => return unsupported(format!("`checked_{m}` call shape")),
        };
        let boolean = |me: &mut Self, op: BinOp, ty: Ty, l: Local, r: Local| {
            let d = me.new_local(Ty::Bool);
            me.emit(Inst::Bin {
                dst: d,
                op,
                ty,
                lhs: l,
                rhs: r,
            });
            d
        };
        let (bad, op): (Local, Option<BinOp>) = match (m, b) {
            ("add", Some(b)) => (
                boolean(self, BinOp::OverflowsAdd, ty, a, b),
                Some(BinOp::WrappingAdd),
            ),
            ("sub", Some(b)) => (
                boolean(self, BinOp::OverflowsSub, ty, a, b),
                Some(BinOp::WrappingSub),
            ),
            ("mul", Some(b)) => (
                boolean(self, BinOp::OverflowsMul, ty, a, b),
                Some(BinOp::WrappingMul),
            ),
            ("div" | "rem", Some(b)) => {
                let zero = self.int_const(ty, 0)?;
                let mut bad = boolean(self, BinOp::Eq, ty, b, zero);
                if ty.is_signed() {
                    let min = self.int_const(ty, crate::interp::range(ty).0)?;
                    let m1 = self.int_const(ty, -1)?;
                    let x = boolean(self, BinOp::Eq, ty, a, min);
                    let y = boolean(self, BinOp::Eq, ty, b, m1);
                    let both = boolean(self, BinOp::BitAnd, Ty::Bool, x, y);
                    bad = boolean(self, BinOp::BitOr, Ty::Bool, bad, both);
                }
                (bad, Some(if m == "div" { BinOp::Div } else { BinOp::Rem }))
            }
            ("neg", None) if ty.is_signed() => {
                let min = self.int_const(ty, crate::interp::range(ty).0)?;
                (boolean(self, BinOp::Eq, ty, a, min), None)
            }
            _ => return unsupported(format!("`checked_{m}`")),
        };
        let result = self.alloc(&t)?;
        let (none_b, some_b, join) = (self.new_block(), self.new_block(), self.new_block());
        self.set_term(Term::Branch {
            cond: bad,
            then_to: none_b,
            else_to: some_b,
        });
        self.switch_to(none_b);
        let none = self.construct(&t, 0, Vec::new())?;
        self.copy(result, 0, none, 0, &t)?;
        self.set_term(Term::Jump(join));
        self.switch_to(some_b);
        let v = self.new_local(ty);
        match (op, b) {
            (Some(op), Some(b)) => self.emit(Inst::Bin {
                dst: v,
                op,
                ty,
                lhs: a,
                rhs: b,
            }),
            _ => self.emit(Inst::Un {
                dst: v,
                op: UnOp::WrappingNeg,
                ty,
                src: a,
            }),
        }
        let some = self.construct(&t, 1, vec![v])?;
        self.copy(result, 0, some, 0, &t)?;
        self.set_term(Term::Jump(join));
        self.switch_to(join);
        Ok(result)
    }

    /// The `&str` argument of `io::print*`: a string literal, or the text of a
    /// scalar, `&x.to_string()` / `x.to_string().as_str()`. Any other string
    /// is `Unsupported` (no `String` in the IR).
    fn print_arg(&mut self, a: &Expr) -> R<PrintArg> {
        if let ExprKind::Str(t) = &a.kind {
            return Ok(PrintArg::Text(t.clone()));
        }
        let to_string = match &a.kind {
            ExprKind::Unary {
                op: ast::UnOp::Ref,
                expr,
            } => Some(&**expr),
            ExprKind::MethodCall {
                receiver,
                method,
                args,
            } if method.name == "as_str" && args.is_empty() => Some(&**receiver),
            _ => None,
        };
        if let Some(Expr {
            id,
            kind:
                ExprKind::MethodCall {
                    receiver,
                    method,
                    args,
                },
            ..
        }) = to_string
        {
            let scalar_text = matches!(
                self.checked.facts.methods.get(id),
                Some(MethodTarget::Builtin { path, .. })
                    if matches!(path.as_str(), "int::to_string" | "float::to_string" | "bool::to_string")
            );
            if method.name == "to_string" && args.is_empty() && scalar_text {
                let (ty, src) = self.scalar_through_refs(receiver)?;
                return Ok(PrintArg::Value { ty, src });
            }
        }
        // IR v1.3: any other `&str` is a heap string handle.
        if self.ty_of(a)? == Ty::Obj {
            let h = self.expr(a)?;
            return Ok(PrintArg::Obj(h));
        }
        unsupported("`io::print*` of this argument")
    }

    /// The scalar value of `e` and its IR type, read through any number of
    /// references (`w.to_string()` with `w: &i64`, a bounded binding): the
    /// rustc path auto-dereferences the receiver, so the IR does too.
    fn scalar_through_refs(&mut self, e: &Expr) -> R<(Ty, Local)> {
        let mut t = self.type_of(e)?;
        let mut v = self.expr(e)?;
        while let Type::Ref { inner, .. } = t {
            let it = *inner;
            let lt = map_ty(&it)?;
            let x = self.new_local(lt);
            self.emit(Inst::Load {
                dst: x,
                ty: lt,
                addr: v,
                offset: 0,
            });
            v = x;
            t = it;
        }
        Ok((map_ty(&t)?, v))
    }

    /// `Some(value)` when `present`, else `None`, of Option type `t`.
    fn option_of(&mut self, t: &Type, present: Local, value: Local) -> R<Local> {
        let result = self.alloc(t)?;
        let (sb, nb, join) = (self.new_block(), self.new_block(), self.new_block());
        self.set_term(Term::Branch {
            cond: present,
            then_to: sb,
            else_to: nb,
        });
        self.switch_to(sb);
        let some = self.construct(t, 1, vec![value])?;
        self.copy(result, 0, some, 0, t)?;
        self.set_term(Term::Jump(join));
        self.switch_to(nb);
        let none = self.construct(t, 0, Vec::new())?;
        self.copy(result, 0, none, 0, t)?;
        self.set_term(Term::Jump(join));
        self.switch_to(join);
        Ok(result)
    }

    /// STD-7: assemble the usual `Result<T, Error>` from the typed parse
    /// outputs. The error message handle is used only on the Err branch.
    /// Heap handle of a text operand, through any layers of references.
    fn text_handle(&mut self, text: &Expr) -> R<Local> {
        let mut text_ty = self.type_of(text)?;
        let mut h = self.expr(text)?;
        while map_ty(&text_ty)? != Ty::Obj {
            let Type::Ref { inner, .. } = text_ty else {
                return Err(LowerError::MissingFact(
                    "text operand of a host call".into(),
                ));
            };
            text_ty = *inner;
            let ty = map_ty(&text_ty)?;
            let dst = self.new_local(ty);
            self.emit(Inst::Load {
                dst,
                ty,
                addr: h,
                offset: 0,
            });
            h = dst;
        }
        Ok(h)
    }

    /// UI-D30 (D1a/D1c, D6): a `std` host call through [`std_host_table`].
    /// `Result<T, Error>` results are built like `parse_*`; an infallible
    /// operation whose host fails stops the run with the host's message
    /// (fail-closed: never a made-up value).
    fn std_host_call(&mut self, e: &Expr, path: &str, args: &[Expr]) -> R<Local> {
        let table = crate::ir::std_host_table();
        let (op, sig) = table
            .ops
            .iter()
            .enumerate()
            .find(|(_, s)| s.name == path)
            .ok_or_else(|| LowerError::MissingFact(format!("std host op `{path}`")))?;
        if args.len() != sig.params.len() {
            return Err(LowerError::MissingFact(format!("arity of `{path}`")));
        }
        let mut vals = Vec::with_capacity(args.len());
        for (a, param) in args.iter().zip(&sig.params) {
            vals.push(if *param == HostTy::U64 {
                self.expr(a)?
            } else {
                self.text_handle(a)?
            });
        }
        let ok = self.new_local(Ty::Bool);
        let message = self.new_local(Ty::Obj);
        let value = (sig.ret != HostTy::Unit).then(|| self.new_local(sig.ret.local_ty()));
        self.emit(Inst::HostOpCall {
            holds_thread: false,
            op: op as u32,
            args: vals,
            ok,
            value,
            message,
        });
        // Infallible in Ravum: `env::args`, `fs::exists`, `math::sum_i64`, `time`.
        if sig.ret == HostTy::Unit && matches!(self.type_of(e)?, Type::Unit) {
            self.stop_unless(path, ok, message);
            return Ok(self.unit());
        }
        self.host_result(e, path, ok, value, message)
    }

    /// The `Result<T, Error>` of a host operation that can fail (STD-7.5):
    /// `Ok(value)` when `ok`, else `Err(Error { message })`. An operation
    /// infallible in Ravum stops the run with the host's message instead.
    fn host_result(
        &mut self,
        e: &Expr,
        path: &str,
        ok: Local,
        value: Option<Local>,
        message: Local,
    ) -> R<Local> {
        let t = self.type_of(e)?;
        let Type::Result(..) = &t else {
            self.stop_unless(path, ok, message);
            return value.ok_or_else(|| LowerError::MissingFact(format!("value of `{path}`")));
        };
        let (_, err_ty) = self
            .layouts
            .variant_fields(&t, 1)?
            .into_iter()
            .next()
            .ok_or_else(|| LowerError::MissingFact("host call Err payload".into()))?;
        let ok_fields = self.layouts.variant_fields(&t, 0)?.len();
        let result = self.alloc(&t)?;
        let (good, bad, join) = (self.new_block(), self.new_block(), self.new_block());
        self.set_term(Term::Branch {
            cond: ok,
            then_to: good,
            else_to: bad,
        });
        self.switch_to(good);
        let payload = match (ok_fields, value) {
            (0, _) => vec![],
            (1, Some(v)) => vec![v],
            (1, None) => vec![self.unit()],
            _ => return Err(LowerError::MissingFact("host call Ok payload".into())),
        };
        let done = self.construct(&t, 0, payload)?;
        self.copy(result, 0, done, 0, &t)?;
        self.set_term(Term::Jump(join));
        self.switch_to(bad);
        let error = self.alloc(&err_ty)?;
        self.store_value(error, 0, message, &Type::String)?;
        let failed = self.construct(&t, 1, vec![error])?;
        self.copy(result, 0, failed, 0, &t)?;
        self.set_term(Term::Jump(join));
        self.switch_to(join);
        Ok(result)
    }

    fn parse_number(&mut self, e: &Expr, text: &Expr, ty: Ty) -> R<Local> {
        let mut text_ty = self.type_of(text)?;
        let mut h = self.expr(text)?;
        // A direct heap reference is represented by the object handle; only
        // further layers of references require loads.
        while map_ty(&text_ty)? != Ty::Obj {
            let Type::Ref { inner, .. } = text_ty else {
                return Err(LowerError::MissingFact(
                    "text operand of numeric parse".into(),
                ));
            };
            text_ty = *inner;
            let ty = map_ty(&text_ty)?;
            let dst = self.new_local(ty);
            self.emit(Inst::Load {
                dst,
                ty,
                addr: h,
                offset: 0,
            });
            h = dst;
        }
        let t = self.type_of(e)?;
        let (_, err_ty) = self
            .layouts
            .variant_fields(&t, 1)?
            .into_iter()
            .next()
            .ok_or_else(|| LowerError::MissingFact("numeric parse Err payload".into()))?;
        let ok = self.new_local(Ty::Bool);
        let value = self.new_local(ty);
        let message = self.new_local(Ty::Obj);
        self.emit(Inst::StrParse {
            ty,
            h,
            ok,
            value,
            message,
        });
        let result = self.alloc(&t)?;
        let (good, bad, join) = (self.new_block(), self.new_block(), self.new_block());
        self.set_term(Term::Branch {
            cond: ok,
            then_to: good,
            else_to: bad,
        });
        self.switch_to(good);
        let parsed = self.construct(&t, 0, vec![value])?;
        self.copy(result, 0, parsed, 0, &t)?;
        self.set_term(Term::Jump(join));
        self.switch_to(bad);
        let error = self.alloc(&err_ty)?;
        self.store_value(error, 0, message, &Type::String)?;
        let parsed = self.construct(&t, 1, vec![error])?;
        self.copy(result, 0, parsed, 0, &t)?;
        self.set_term(Term::Jump(join));
        self.switch_to(join);
        Ok(result)
    }

    /// Continue only when `ok`; else the run panics with `text`.
    fn trap_unless(&mut self, ok: Local, text: &str) {
        let (good, bad) = (self.new_block(), self.new_block());
        self.set_term(Term::Branch {
            cond: ok,
            then_to: good,
            else_to: bad,
        });
        self.switch_to(bad);
        self.set_term(Term::Trap(text.into()));
        self.switch_to(good);
    }

    fn cmp(&mut self, op: BinOp, ty: Ty, lhs: Local, rhs: Local) -> Local {
        let dst = self.new_local(Ty::Bool);
        self.emit(Inst::Bin {
            dst,
            op,
            ty,
            lhs,
            rhs,
        });
        dst
    }

    /// RFC-UI-LANG-1 P4 (STD-9.13..STD-9.18): the text methods of `String`
    /// and `str`, `h` the receiver's string handle. Panics are checked here,
    /// with the texts of the rustc path's prelude (`rv_text_*`).
    fn text_method(&mut self, e: &Expr, h: Local, path: &str, args: &[Expr]) -> R<Local> {
        let method = path.rsplit("::").next().unwrap_or(path);
        Ok(match (method, args) {
            ("find", [n]) => {
                let n = self.expr(n)?;
                let i = self.new_local(Ty::Usize);
                self.heap(Some(i), HeapOp::StrFind, Some(h), Some(n));
                let none = self.int_const(Ty::Usize, u64::MAX as i128)?;
                let present = self.cmp(BinOp::Ne, Ty::Usize, i, none);
                let t = self.type_of(e)?;
                self.option_of(&t, present, i)?
            }
            // STD-9.8 family: `lines` splits on `\n`, drops a trailing
            // `\r` from each line, and drops a final empty line (Rust's
            // `str::lines`). Built from existing text ops and a vector walk,
            // so no new instruction and no IR version change.
            ("lines", []) => {
                // Rust `str::lines`: split on `\n`; each element that was
                // followed by a newline loses one trailing `\r`; the final
                // empty element (text ending in `\n`, or empty text) is
                // dropped. Built from existing text ops and a vector walk, so
                // no new instruction and no IR version change.
                let nl = self.new_local(Ty::Obj);
                self.emit(Inst::HeapText {
                    dst: nl,
                    text: "\n".to_string(),
                });
                let cr = self.new_local(Ty::Obj);
                self.emit(Inst::HeapText {
                    dst: cr,
                    text: "\r".to_string(),
                });
                let ended = self.new_local(Ty::Bool);
                self.heap(Some(ended), HeapOp::StrEndsWith, Some(h), Some(nl));
                let out = self.new_local(Ty::Obj);
                self.heap(Some(out), HeapOp::StrSplit, Some(h), Some(nl));
                let total = self.new_local(Ty::U64);
                self.heap(Some(total), HeapOp::VecLen, Some(out), None);
                let one = self.u64_const(1);
                let zero = self.u64_const(0);
                let last = self.new_local(Ty::U64);
                self.emit(Inst::Bin {
                    dst: last,
                    op: BinOp::Sub,
                    ty: Ty::U64,
                    lhs: total,
                    rhs: one,
                });
                let (i, head, exit) = self.loop_open(out);
                let elem = self.new_local(Ty::Obj);
                self.heap(Some(elem), HeapOp::VecGet, Some(out), Some(i));
                let is_last = self.new_local(Ty::Bool);
                self.emit(Inst::Bin {
                    dst: is_last,
                    op: BinOp::Eq,
                    ty: Ty::U64,
                    lhs: i,
                    rhs: last,
                });
                let (at_last, strip, next) = (self.new_block(), self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: is_last,
                    then_to: at_last,
                    else_to: strip,
                });
                // The final element had no newline after it: a `\r` there is
                // part of the line, not a line ending.
                self.switch_to(at_last);
                self.set_term(Term::Branch {
                    cond: ended,
                    then_to: strip,
                    else_to: next,
                });
                self.switch_to(strip);
                let ends = self.new_local(Ty::Bool);
                self.heap(Some(ends), HeapOp::StrEndsWith, Some(elem), Some(cr));
                let (cut, done) = (self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: ends,
                    then_to: cut,
                    else_to: done,
                });
                self.switch_to(cut);
                let n = self.new_local(Ty::U64);
                self.heap(Some(n), HeapOp::StrLen, Some(elem), None);
                let cut_len = self.new_local(Ty::U64);
                self.emit(Inst::Bin {
                    dst: cut_len,
                    op: BinOp::Sub,
                    ty: Ty::U64,
                    lhs: n,
                    rhs: one,
                });
                self.heap(None, HeapOp::StrTruncate, Some(elem), Some(cut_len));
                self.set_term(Term::Jump(done));
                self.switch_to(done);
                self.set_term(Term::Jump(next));
                self.switch_to(next);
                self.loop_close(i, head, exit);
                // An empty text has no line, and a text ending in `\n` does
                // not gain a last empty one.
                let len = self.new_local(Ty::U64);
                self.heap(Some(len), HeapOp::VecLen, Some(out), None);
                let nonempty = self.new_local(Ty::Bool);
                self.emit(Inst::Bin {
                    dst: nonempty,
                    op: BinOp::Gt,
                    ty: Ty::U64,
                    lhs: len,
                    rhs: zero,
                });
                let (check, join) = (self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: nonempty,
                    then_to: check,
                    else_to: join,
                });
                self.switch_to(check);
                let last_i = self.new_local(Ty::U64);
                self.emit(Inst::Bin {
                    dst: last_i,
                    op: BinOp::Sub,
                    ty: Ty::U64,
                    lhs: len,
                    rhs: one,
                });
                let tail = self.new_local(Ty::Obj);
                self.heap(Some(tail), HeapOp::VecGet, Some(out), Some(last_i));
                let taken = self.new_local(Ty::U64);
                self.heap(Some(taken), HeapOp::StrLen, Some(tail), None);
                let empty = self.new_local(Ty::Bool);
                self.emit(Inst::Bin {
                    dst: empty,
                    op: BinOp::Eq,
                    ty: Ty::U64,
                    lhs: taken,
                    rhs: zero,
                });
                let (pop, joined) = (self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: empty,
                    then_to: pop,
                    else_to: joined,
                });
                self.switch_to(pop);
                let present = self.new_local(Ty::Bool);
                let value = self.new_local(Ty::Obj);
                self.emit(Inst::VecPop {
                    present,
                    value,
                    h: out,
                });
                self.set_term(Term::Jump(joined));
                self.switch_to(joined);
                self.set_term(Term::Jump(join));
                self.switch_to(join);
                out
            }
            // STD-9.8 family: `contains` is `find` with a present/absent
            // answer, so it reuses the existing search opcode (no new
            // instruction, no IR version change).
            ("contains", [n]) => {
                let n = self.expr(n)?;
                let i = self.new_local(Ty::Usize);
                self.heap(Some(i), HeapOp::StrFind, Some(h), Some(n));
                let none = self.int_const(Ty::Usize, u64::MAX as i128)?;
                self.cmp(BinOp::Ne, Ty::Usize, i, none)
            }
            ("strip_prefix" | "strip_suffix", [n]) => {
                let n = self.expr(n)?;
                let prefix = method == "strip_prefix";
                let test = if prefix {
                    HeapOp::StrStartsWith
                } else {
                    HeapOp::StrEndsWith
                };
                let present = self.new_local(Ty::Bool);
                self.heap(Some(present), test, Some(h), Some(n));
                let t = self.type_of(e)?;
                let result = self.alloc(&t)?;
                let (sb, nb, join) = (self.new_block(), self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: present,
                    then_to: sb,
                    else_to: nb,
                });
                self.switch_to(sb);
                // `n` is a prefix (suffix) of `h`, so the cut is a char
                // boundary of `h`.
                let k = self.new_local(Ty::Usize);
                self.heap(Some(k), HeapOp::StrLen, Some(n), None);
                let rest = self.new_local(Ty::Obj);
                if prefix {
                    self.heap(Some(rest), HeapOp::StrTail, Some(h), Some(k));
                } else {
                    let len = self.new_local(Ty::Usize);
                    self.heap(Some(len), HeapOp::StrLen, Some(h), None);
                    let cut = self.new_local(Ty::Usize);
                    self.emit(Inst::Bin {
                        dst: cut,
                        op: BinOp::Sub,
                        ty: Ty::Usize,
                        lhs: len,
                        rhs: k,
                    });
                    self.heap(Some(rest), HeapOp::StrClone, Some(h), None);
                    self.heap(None, HeapOp::StrTruncate, Some(rest), Some(cut));
                }
                let some = self.construct(&t, 1, vec![rest])?;
                self.copy(result, 0, some, 0, &t)?;
                self.set_term(Term::Jump(join));
                self.switch_to(nb);
                let none = self.construct(&t, 0, Vec::new())?;
                self.copy(result, 0, none, 0, &t)?;
                self.set_term(Term::Jump(join));
                self.switch_to(join);
                result
            }
            ("starts_with" | "ends_with", [n]) => {
                let n = self.expr(n)?;
                let op = if method == "starts_with" {
                    HeapOp::StrStartsWith
                } else {
                    HeapOp::StrEndsWith
                };
                let r = self.new_local(Ty::Bool);
                self.heap(Some(r), op, Some(h), Some(n));
                r
            }
            ("replace", [from, to]) => {
                let (from, to) = (self.expr(from)?, self.expr(to)?);
                let dst = self.new_local(Ty::Obj);
                self.emit(Inst::StrReplace { dst, h, from, to });
                dst
            }
            ("split", [sep]) => {
                let sep = self.expr(sep)?;
                let n = self.new_local(Ty::Usize);
                self.heap(Some(n), HeapOp::StrLen, Some(sep), None);
                let zero = self.int_const(Ty::Usize, 0)?;
                let ok = self.cmp(BinOp::Ne, Ty::Usize, n, zero);
                self.trap_unless(ok, "empty separator");
                let v = self.new_local(Ty::Obj);
                self.heap(Some(v), HeapOp::StrSplit, Some(h), Some(sep));
                v
            }
            ("substring", [a, b]) => {
                let (start, end) = (self.expr(a)?, self.expr(b)?);
                let len = self.new_local(Ty::Usize);
                self.heap(Some(len), HeapOp::StrLen, Some(h), None);
                let ordered = self.cmp(BinOp::Le, Ty::Usize, start, end);
                self.trap_unless(ordered, "substring out of range");
                let inside = self.cmp(BinOp::Le, Ty::Usize, end, len);
                self.trap_unless(inside, "substring out of range");
                for bound in [start, end] {
                    let ok = self.new_local(Ty::Bool);
                    self.heap(Some(ok), HeapOp::StrIsCharBoundary, Some(h), Some(bound));
                    self.trap_unless(ok, "substring not on a char boundary");
                }
                let out = self.new_local(Ty::Obj);
                self.heap(Some(out), HeapOp::StrTail, Some(h), Some(start));
                let n = self.new_local(Ty::Usize);
                self.emit(Inst::Bin {
                    dst: n,
                    op: BinOp::Sub,
                    ty: Ty::Usize,
                    lhs: end,
                    rhs: start,
                });
                self.heap(None, HeapOp::StrTruncate, Some(out), Some(n));
                out
            }
            ("chars", []) => {
                let v = self.new_local(Ty::Obj);
                self.heap(Some(v), HeapOp::StrChars, Some(h), None);
                v
            }
            ("is_char_boundary", [i]) => {
                let i = self.expr(i)?;
                let ok = self.new_local(Ty::Bool);
                self.heap(Some(ok), HeapOp::StrIsCharBoundary, Some(h), Some(i));
                ok
            }
            _ => return Err(LowerError::MissingFact(format!("arity of `{path}`"))),
        })
    }

    fn heap(&mut self, dst: Option<Local>, op: HeapOp, a: Option<Local>, b: Option<Local>) {
        self.emit(Inst::Heap { dst, op, a, b });
    }

    /// The element type of a `Vec` receiver, through a borrow.
    fn vec_elem_type(&self, e: &Expr) -> R<Type> {
        let t = match self.type_of(e)? {
            Type::Ref { inner, .. } => *inner,
            t => t,
        };
        match t {
            Type::Vec(t) => Ok(*t),
            _ => Err(LowerError::MissingFact("element of a non-vector".into())),
        }
    }

    /// STD-10.12: a linear search with the `==` of the element type.
    fn vec_contains(&mut self, recv: &Expr, h: Local, arg: &Expr) -> R<Local> {
        let t = self.vec_elem_type(recv)?;
        let mut needle = self.expr(arg)?;
        if !matches!(t, Type::String) {
            let lt = map_ty(&t)?;
            let x = self.new_local(lt);
            self.emit(Inst::Load {
                dst: x,
                ty: lt,
                addr: needle,
                offset: 0,
            });
            needle = x;
        }
        let found = self.const_value(Ty::Bool, &ConstValue::Bool(false))?;
        let len = self.new_local(Ty::U64);
        self.heap(Some(len), HeapOp::VecLen, Some(h), None);
        let i = self.u64_const(0);
        let (head, body) = (self.new_block(), self.new_block());
        let (hit, next, exit) = (self.new_block(), self.new_block(), self.new_block());
        self.set_term(Term::Jump(head));
        self.switch_to(head);
        let c = self.cmp(BinOp::Lt, Ty::U64, i, len);
        self.set_term(Term::Branch {
            cond: c,
            then_to: body,
            else_to: exit,
        });
        self.switch_to(body);
        let same = if let Some(ty) = self.vec_agg_elem(recv)? {
            let o = self.new_local(Ty::Obj);
            self.heap(Some(o), HeapOp::VecGet, Some(h), Some(i));
            let x = self.vec_value(o, LeafBase::Static(0), &ty)?;
            self.cmp(BinOp::Eq, map_ty(&ty)?, x, needle)
        } else {
            let lt = self.vec_elem(recv)?;
            let x = self.new_local(lt);
            self.heap(Some(x), HeapOp::VecGet, Some(h), Some(i));
            if matches!(t, Type::String) {
                let same = self.new_local(Ty::Bool);
                self.heap(Some(same), HeapOp::StrEq, Some(x), Some(needle));
                same
            } else {
                self.cmp(BinOp::Eq, lt, x, needle)
            }
        };
        self.set_term(Term::Branch {
            cond: same,
            then_to: hit,
            else_to: next,
        });
        self.switch_to(hit);
        let yes = self.const_value(Ty::Bool, &ConstValue::Bool(true))?;
        self.emit(Inst::Copy {
            dst: found,
            src: yes,
        });
        self.set_term(Term::Jump(exit));
        self.switch_to(next);
        let one = self.u64_const(1);
        let j = self.new_local(Ty::U64);
        self.emit(Inst::Bin {
            dst: j,
            op: BinOp::Add,
            ty: Ty::U64,
            lhs: i,
            rhs: one,
        });
        self.emit(Inst::Copy { dst: i, src: j });
        self.set_term(Term::Jump(head));
        self.switch_to(exit);
        Ok(found)
    }

    /// IR v1.3 `String`/`str`/`Vec` methods and scalar `to_string`;
    /// `Ok(None)` when `path` is not one of them.
    fn heap_method(
        &mut self,
        e: &Expr,
        recv: &Expr,
        path: &str,
        args: &[Expr],
    ) -> R<Option<Local>> {
        let scalar_text = matches!(
            path,
            "int::to_string" | "float::to_string" | "bool::to_string"
        );
        let known = scalar_text
            || matches!(
                path,
                "String::push_str"
                    | "String::len"
                    | "str::len"
                    | "String::trim"
                    | "str::trim"
                    | "String::clone"
                    | "String::to_string"
                    | "str::to_string"
                    | "String::as_str"
                    | "str::as_str"
                    | "String::is_empty"
                    | "str::is_empty"
                    | "Vec::push"
                    | "String::push"
                    | "char::to_string"
                    | "Vec::len"
                    | "Vec::clear"
                    | "Vec::is_empty"
                    | "Vec::clone"
                    | "Vec::pop"
                    | "Vec::sort"
                    | "Vec::insert"
                    | "Vec::remove"
                    | "Vec::contains"
                    | "Vec::as_slice"
                    | "slice::len"
                    | "slice::is_empty"
                    | "Clone::clone"
                    | "Clone::copy"
            )
            || TEXT_METHODS.contains(&path);
        if !known {
            return Ok(None);
        }
        if matches!(path, "slice::len" | "slice::is_empty") && args.is_empty() {
            if let Some(Type::Array { len, .. }) = shared_inner(&self.type_of(recv)?) {
                self.expr(recv)?;
                return if path == "slice::len" {
                    self.int_const(Ty::Usize, *len as i128).map(Some)
                } else {
                    self.const_value(Ty::Bool, &ConstValue::Bool(*len == 0))
                        .map(Some)
                };
            }
        }
        if scalar_text {
            let (ty, h) = self.scalar_through_refs(recv)?;
            let dst = self.new_local(Ty::Obj);
            self.emit(Inst::HeapOfValue { dst, ty, src: h });
            return Ok(Some(dst));
        }
        if path == "char::to_string" {
            // Through references, like the scalar `to_string` above.
            let (_, c) = self.scalar_through_refs(recv)?;
            let dst = self.new_local(Ty::Obj);
            self.heap(Some(dst), HeapOp::StrOfChar, Some(c), None);
            return Ok(Some(dst));
        }
        let h = self.borrowed_receiver(recv)?;
        let len = |me: &mut Self, op: HeapOp| {
            let n = me.new_local(Ty::Usize);
            me.heap(Some(n), op, Some(h), None);
            n
        };
        let r = match (path, args) {
            ("String::push_str", [a]) => {
                let b = self.expr(a)?;
                self.heap(None, HeapOp::StrPush, Some(h), Some(b));
                self.unit()
            }
            ("String::len" | "str::len", []) => len(self, HeapOp::StrLen),
            ("String::trim" | "str::trim", []) => {
                let dst = self.new_local(Ty::Obj);
                self.heap(Some(dst), HeapOp::StrTrim, Some(h), None);
                dst
            }
            // STD-9.6: the simple Unicode case mappings, a fresh owned copy
            // (STD-9.1); the receiver is unchanged.
            ("String::to_lowercase" | "str::to_lowercase", []) => {
                let dst = self.new_local(Ty::Obj);
                self.heap(Some(dst), HeapOp::StrToLower, Some(h), None);
                dst
            }
            ("String::to_uppercase" | "str::to_uppercase", []) => {
                let dst = self.new_local(Ty::Obj);
                self.heap(Some(dst), HeapOp::StrToUpper, Some(h), None);
                dst
            }
            ("String::push", [a]) => {
                let c = self.expr(a)?;
                self.heap(None, HeapOp::StrPushChar, Some(h), Some(c));
                self.unit()
            }

            ("Vec::as_slice", []) => h,
            ("Vec::len" | "slice::len", []) => len(self, HeapOp::VecLen),
            // STD-10.3: drop every element in place; no allocation.
            ("Vec::clear", []) => {
                self.heap(None, HeapOp::VecClear, Some(h), None);
                self.unit()
            }
            ("String::is_empty" | "str::is_empty" | "Vec::is_empty" | "slice::is_empty", []) => {
                let op = if matches!(path, "Vec::is_empty" | "slice::is_empty") {
                    HeapOp::VecLen
                } else {
                    HeapOp::StrLen
                };
                let n = len(self, op);
                let z = self.int_const(Ty::Usize, 0)?;
                let d = self.new_local(Ty::Bool);
                self.emit(Inst::Bin {
                    dst: d,
                    op: BinOp::Eq,
                    ty: Ty::Usize,
                    lhs: n,
                    rhs: z,
                });
                d
            }
            // `clone` of a `Vec` of aggregates: the checker allows it only for
            // `Copy` elements, whose words hold no handle, so cloning each
            // element's word vector is a deep copy.
            ("Clone::clone" | "Clone::copy", []) => {
                // OWN-6.14: a shallow copy, then every heap part cloned.
                let t = match self.type_of(recv)? {
                    Type::Ref { inner, .. } => *inner,
                    t => t,
                };
                if is_map(&t) {
                    return Ok(Some(self.clone_heap(h, &t)?));
                }
                if !Layouts::is_agg(&t) {
                    return unsupported("structural clone of a non-aggregate");
                }
                let dst = self.snapshot(h, &t)?;
                self.deep_fix(dst, 0, &t)?;
                dst
            }
            ("Vec::clone", [])
                if {
                    let e = match self.type_of(recv)? {
                        Type::Vec(e) => Some(*e),
                        Type::Ref { inner, .. } => match *inner {
                            Type::Vec(e) => Some(*e),
                            _ => None,
                        },
                        _ => None,
                    };
                    match e {
                        Some(e) => self.has_heap(&e)?,
                        None => false,
                    }
                } =>
            {
                let t = match self.type_of(recv)? {
                    Type::Ref { inner, .. } => *inner,
                    t => t,
                };
                self.clone_heap(h, &t)?
            }
            ("Vec::clone", []) if self.vec_agg_elem(recv)?.is_some() => {
                let out = self.new_local(Ty::Obj);
                self.heap(Some(out), HeapOp::VecNew, None, None);
                let len = self.new_local(Ty::U64);
                self.heap(Some(len), HeapOp::VecLen, Some(h), None);
                let i = self.u64_const(0);
                let (head, body, exit) = (self.new_block(), self.new_block(), self.new_block());
                self.set_term(Term::Jump(head));
                self.switch_to(head);
                let c = self.new_local(Ty::Bool);
                self.emit(Inst::Bin {
                    dst: c,
                    op: BinOp::Lt,
                    ty: Ty::U64,
                    lhs: i,
                    rhs: len,
                });
                self.set_term(Term::Branch {
                    cond: c,
                    then_to: body,
                    else_to: exit,
                });
                self.switch_to(body);
                let elem = self.new_local(Ty::Obj);
                self.heap(Some(elem), HeapOp::VecGet, Some(h), Some(i));
                let copy = self.new_local(Ty::Obj);
                self.heap(Some(copy), HeapOp::VecClone, Some(elem), None);
                self.heap(None, HeapOp::VecPush, Some(out), Some(copy));
                let one = self.u64_const(1);
                let next = self.new_local(Ty::U64);
                self.emit(Inst::Bin {
                    dst: next,
                    op: BinOp::Add,
                    ty: Ty::U64,
                    lhs: i,
                    rhs: one,
                });
                self.emit(Inst::Copy { dst: i, src: next });
                self.set_term(Term::Jump(head));
                self.switch_to(exit);
                out
            }
            ("String::clone" | "String::to_string" | "str::to_string" | "Vec::clone", []) => {
                let op = if path == "Vec::clone" {
                    HeapOp::VecClone
                } else {
                    HeapOp::StrClone
                };
                let d = self.new_local(Ty::Obj);
                self.heap(Some(d), op, Some(h), None);
                d
            }
            ("String::as_str" | "str::as_str", []) => h,
            ("Vec::sort", []) => {
                let t = self.vec_elem_type(recv)?;
                let key = match map_ty(&t)? {
                    Ty::F32 => SortKey::F32,
                    Ty::F64 => SortKey::F64,
                    Ty::I128 => SortKey::Signed128,
                    Ty::U128 => SortKey::Unsigned128,
                    // Text is the only other sortable type held by handle.
                    Ty::Obj => SortKey::Text,
                    Ty::I8 | Ty::I16 | Ty::I32 | Ty::I64 | Ty::Isize => SortKey::Signed,
                    _ => SortKey::Unsigned,
                };
                let key = self.u64_const(key as u64);
                self.heap(None, HeapOp::VecSort, Some(h), Some(key));
                self.unit()
            }
            ("Vec::insert", [index, a]) => {
                let index = self.expr(index)?;
                let x = if let Some(ty) = self.vec_agg_elem(recv)? {
                    let mut src = self.expr(a)?;
                    if is_wide_scalar(&ty) {
                        src = self.spill(src, &ty)?;
                    }
                    self.agg_words(src, &ty)?
                } else {
                    self.vec_elem(recv)?;
                    self.moved_value(a)?
                };
                self.heap(None, HeapOp::VecPush, Some(h), Some(x));
                self.heap(None, HeapOp::VecInsertLast, Some(h), Some(index));
                self.unit()
            }
            ("Vec::remove", [index]) => {
                let index = self.expr(index)?;
                if let Some(ty) = self.vec_agg_elem(recv)? {
                    let o = self.new_local(Ty::Obj);
                    self.heap(Some(o), HeapOp::VecRemove, Some(h), Some(index));
                    self.vec_value(o, LeafBase::Static(0), &ty)?
                } else {
                    let elem = self.vec_elem(recv)?;
                    let d = self.new_local(elem);
                    self.heap(Some(d), HeapOp::VecRemove, Some(h), Some(index));
                    d
                }
            }
            ("Vec::contains", [a]) => self.vec_contains(recv, h, a)?,
            ("Vec::push", [a]) if self.vec_agg_elem(recv)?.is_some() => {
                let ty = self.vec_agg_elem(recv)?.expect("checked by the guard");
                let mut src = self.expr(a)?;
                if is_wide_scalar(&ty) {
                    src = self.spill(src, &ty)?;
                }
                let o = self.agg_words(src, &ty)?;
                self.heap(None, HeapOp::VecPush, Some(h), Some(o));
                self.unit()
            }
            ("Vec::push", [a]) => {
                self.vec_elem(recv)?;
                let x = self.moved_value(a)?;
                self.heap(None, HeapOp::VecPush, Some(h), Some(x));
                self.unit()
            }
            (_, _) if TEXT_METHODS.contains(&path) => self.text_method(e, h, path, args)?,
            ("Vec::pop", []) if self.vec_agg_elem(recv)?.is_some() => {
                let ty = self.vec_agg_elem(recv)?.expect("checked by the guard");
                let t = self.type_of(e)?;
                let (present, o) = (self.new_local(Ty::Bool), self.new_local(Ty::Obj));
                self.emit(Inst::VecPop {
                    present,
                    value: o,
                    h,
                });
                let result = self.alloc(&t)?;
                let (sb, nb, join) = (self.new_block(), self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: present,
                    then_to: sb,
                    else_to: nb,
                });
                self.switch_to(sb);
                let value = self.vec_value(o, LeafBase::Static(0), &ty)?;
                let some = self.construct(&t, 1, vec![value])?;
                self.copy(result, 0, some, 0, &t)?;
                self.set_term(Term::Jump(join));
                self.switch_to(nb);
                let none = self.construct(&t, 0, Vec::new())?;
                self.copy(result, 0, none, 0, &t)?;
                self.set_term(Term::Jump(join));
                self.switch_to(join);
                result
            }
            ("Vec::pop", []) => {
                let elem = self.vec_elem(recv)?;
                let t = self.type_of(e)?;
                let (present, value) = (self.new_local(Ty::Bool), self.new_local(elem));
                self.emit(Inst::VecPop { present, value, h });
                let result = self.alloc(&t)?;
                let (sb, nb, join) = (self.new_block(), self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: present,
                    then_to: sb,
                    else_to: nb,
                });
                self.switch_to(sb);
                let some = self.construct(&t, 1, vec![value])?;
                self.copy(result, 0, some, 0, &t)?;
                self.set_term(Term::Jump(join));
                self.switch_to(nb);
                let none = self.construct(&t, 0, Vec::new())?;
                self.copy(result, 0, none, 0, &t)?;
                self.set_term(Term::Jump(join));
                self.switch_to(join);
                result
            }
            _ => return Err(LowerError::MissingFact(format!("arity of `{path}`"))),
        };
        Ok(Some(r))
    }

    /// `x?` (EXPR, `check_try`): on `None`/`Err(e)` return `None`/`Err(e)`
    /// from the function (same error type: no conversion), else the payload.
    fn try_expr(&mut self, inner: &Expr) -> R<Local> {
        self.no_early_exit()?;
        let it = self.type_of(inner)?;
        let (good, bad) = match it {
            Type::Option(_) => (1, 0),
            Type::Result(..) => (0, 1),
            _ => return Err(LowerError::MissingFact("`?` on a non-Option/Result".into())),
        };
        self.consuming = true;
        let p = self.place(inner);
        self.consuming = false;
        let p = p?;
        self.note_move(inner)?;
        let Place::Mem { addr, off, .. } = self.in_memory(p)? else {
            return Err(LowerError::MissingFact("`?` operand in a register".into()));
        };
        let tag = self.new_local(Ty::U32);
        self.emit(Inst::Load {
            dst: tag,
            ty: Ty::U32,
            addr,
            offset: off,
        });
        let k = self.tag_const(good);
        let ok = self.new_local(Ty::Bool);
        self.emit(Inst::Bin {
            dst: ok,
            op: BinOp::Eq,
            ty: Ty::U32,
            lhs: tag,
            rhs: k,
        });
        let (gb, bb) = (self.new_block(), self.new_block());
        self.set_term(Term::Branch {
            cond: ok,
            then_to: gb,
            else_to: bb,
        });
        // Early return.
        self.switch_to(bb);
        let ret = self.ret.clone();
        let vals = match &it {
            Type::Result(..) => {
                let (foff, ft) = self.layouts.variant_fields(&it, bad)?[0].clone();
                let v = self.read(Place::Mem {
                    addr,
                    off: off + foff,
                    ty: ft.clone(),
                })?;
                vec![if Layouts::is_agg(&ft) {
                    self.snapshot(v, &ft)?
                } else {
                    v
                }]
            }
            _ => Vec::new(),
        };
        let r = self.construct(&ret, bad, vals)?;
        let t = self.return_term(r)?;
        self.terminate(t);
        // The payload.
        self.switch_to(gb);
        let (foff, ft) = self.layouts.variant_fields(&it, good)?[0].clone();
        self.read(Place::Mem {
            addr,
            off: off + foff,
            ty: ft,
        })
    }

    /// `Option::{is_some, is_none, unwrap, unwrap_or}` (and the `Result`
    /// forms); `unwrap` panics with the STD-11.2 text, as every engine does.
    fn option_method(&mut self, e: &Expr, recv: &Expr, m: &str, args: &[Expr]) -> R<Local> {
        let ot = self.type_of(recv)?;
        // The "present" variant: `Some` (1) for `Option`, `Ok` (0) for
        // `Result` — `is_ok`/`is_err` map onto `is_some`/`is_none`.
        let good = match ot {
            Type::Option(_) => 1,
            Type::Result(..) => 0,
            _ => return unsupported(format!("`{m}` on `{ot}`")),
        };
        // A tag-only inspection of an awaited temporary owns the result
        // until its tag has been read. A named receiver remains borrowed.
        let temporary = matches!(recv.kind, ExprKind::Await(_))
            && matches!(m, "is_some" | "is_none")
            && self.owns(&ot)?;
        let p = if temporary {
            Place::Mem {
                addr: self.moved_value(recv)?,
                off: 0,
                ty: ot.clone(),
            }
        } else {
            self.place(recv)?
        };
        let p = self.in_memory(p)?;
        let Place::Mem { addr, off, .. } = p else {
            return Err(LowerError::MissingFact("option in a register".into()));
        };
        let tag = self.new_local(Ty::U32);
        self.emit(Inst::Load {
            dst: tag,
            ty: Ty::U32,
            addr,
            offset: off,
        });
        let one = self.tag_const(good);
        let some = self.new_local(Ty::Bool);
        self.emit(Inst::Bin {
            dst: some,
            op: BinOp::Eq,
            ty: Ty::U32,
            lhs: tag,
            rhs: one,
        });
        if temporary {
            self.drop_value(addr, &ot)?;
        }
        match (m, args) {
            ("is_some", []) => Ok(some),
            ("is_none", []) => {
                let d = self.new_local(Ty::Bool);
                self.emit(Inst::Un {
                    dst: d,
                    op: UnOp::Not,
                    ty: Ty::Bool,
                    src: some,
                });
                Ok(d)
            }
            ("unwrap_or", [default]) => {
                let t = self.type_of(e)?;
                let agg = Layouts::is_agg(&t);
                let result = if agg {
                    self.alloc(&t)?
                } else {
                    self.new_local(map_ty(&t)?)
                };
                // Receiver, then argument (O1): the default is evaluated
                // whatever the tag, as a call argument would be.
                let d = self.expr(default)?;
                let (sb, nb, join) = (self.new_block(), self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: some,
                    then_to: sb,
                    else_to: nb,
                });
                self.switch_to(sb);
                let (foff, ft) = self.layouts.variant_fields(&ot, good)?[0].clone();
                let v = self.read(Place::Mem {
                    addr,
                    off: off + foff,
                    ty: ft,
                })?;
                self.join_value(result, v, &t, agg)?;
                self.set_term(Term::Jump(join));
                self.switch_to(nb);
                self.join_value(result, d, &t, agg)?;
                self.set_term(Term::Jump(join));
                self.switch_to(join);
                Ok(result)
            }
            ("unwrap", []) => {
                // STD-11.2 (MUST): fixed texts, `Err` content not formatted.
                let text = if good == 1 {
                    "called Option::unwrap on None"
                } else {
                    "called Result::unwrap on an Err value"
                };
                let (sb, nb) = (self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: some,
                    then_to: sb,
                    else_to: nb,
                });
                self.switch_to(nb);
                self.set_term(Term::Trap(text.into()));
                self.switch_to(sb);
                let (foff, ft) = self.layouts.variant_fields(&ot, good)?[0].clone();
                self.read(Place::Mem {
                    addr,
                    off: off + foff,
                    ty: ft,
                })
            }
            // `o.ok_or(e)` (Option → Result) and `r.ok()` / `r.err()`
            // (Result → Option): the payload of the taken branch moves into
            // the new value; `e` is evaluated whatever the tag, as a call
            // argument would be (O1, like `unwrap_or`).
            ("ok_or", [err]) if good == 1 => {
                let t = self.type_of(e)?;
                let ev = self.expr(err)?;
                let result = self.alloc(&t)?;
                let (sb, nb, join) = (self.new_block(), self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: some,
                    then_to: sb,
                    else_to: nb,
                });
                self.switch_to(sb);
                let (foff, ft) = self.layouts.variant_fields(&ot, 1)?[0].clone();
                let v = self.read(Place::Mem {
                    addr,
                    off: off + foff,
                    ty: ft,
                })?;
                let ok = self.construct(&t, 0, vec![v])?;
                self.join_value(result, ok, &t, true)?;
                self.set_term(Term::Jump(join));
                self.switch_to(nb);
                let er = self.construct(&t, 1, vec![ev])?;
                self.join_value(result, er, &t, true)?;
                self.set_term(Term::Jump(join));
                self.switch_to(join);
                Ok(result)
            }
            ("ok" | "err", []) if good == 0 => {
                let t = self.type_of(e)?;
                // The variant whose payload is kept: `Ok` (0) or `Err` (1).
                let keep = if m == "ok" { 0 } else { 1 };
                let result = self.alloc(&t)?;
                let kept = self.tag_const(keep);
                let is_kept = self.new_local(Ty::Bool);
                self.emit(Inst::Bin {
                    dst: is_kept,
                    op: BinOp::Eq,
                    ty: Ty::U32,
                    lhs: tag,
                    rhs: kept,
                });
                let (sb, nb, join) = (self.new_block(), self.new_block(), self.new_block());
                self.set_term(Term::Branch {
                    cond: is_kept,
                    then_to: sb,
                    else_to: nb,
                });
                self.switch_to(sb);
                let (foff, ft) = self.layouts.variant_fields(&ot, keep)?[0].clone();
                let v = self.read(Place::Mem {
                    addr,
                    off: off + foff,
                    ty: ft,
                })?;
                let some_v = self.construct(&t, 1, vec![v])?;
                self.join_value(result, some_v, &t, true)?;
                self.set_term(Term::Jump(join));
                self.switch_to(nb);
                let none_v = self.construct(&t, 0, Vec::new())?;
                self.join_value(result, none_v, &t, true)?;
                self.set_term(Term::Jump(join));
                self.switch_to(join);
                Ok(result)
            }
            _ => unsupported(format!("`Option::{m}`")),
        }
    }

    /// A call to a user method: the receiver becomes the first argument — a
    /// copy for `self`, the place's address for `&self`/`&mut self`
    /// (auto-reference), or the reference itself when it already is one.
    fn user_method_call(&mut self, e: &Expr, recv: &Expr, item: NodeId, args: &[Expr]) -> R<Local> {
        let mut arg_types = vec![self.type_of(recv)?];
        for a in args {
            arg_types.push(self.type_of(a)?);
        }
        let sig = self
            .checked
            .facts
            .fn_sigs
            .get(&item)
            .ok_or_else(|| LowerError::MissingFact("method signature".into()))?;
        let by_ref = !matches!(sig.receiver, Some(ast::Receiver::ByValue));
        let rt = self.type_of(recv)?;
        // The receiver as the signature takes it (auto-reference or copy), so
        // that the type arguments of a generic `impl` bind.
        arg_types[0] = match (by_ref, &rt) {
            (true, Type::Ref { .. }) => rt.clone(),
            (true, _) => Type::Ref {
                mutable: false,
                inner: Box::new(rt.clone()),
            },
            (false, Type::Ref { inner, .. }) => (**inner).clone(),
            (false, _) => rt.clone(),
        };
        let func = self.func_for_call(e, item, &arg_types)?;
        self.wb_marks.push(self.writebacks.len());
        let first = if by_ref {
            if matches!(rt, Type::Ref { .. }) {
                self.expr(recv)?
            } else {
                match self.place(recv)? {
                    Place::Mem { addr, off, .. } => self.offset(addr, off),
                    Place::VecAgg { o, base, ty }
                        if matches!(sig.receiver, Some(ast::Receiver::Shared)) =>
                    {
                        self.vec_materialize(o, base, &ty)?
                    }
                    Place::VecAgg { o, base, ty } => self.lend_mut(o, base, ty)?,
                    Place::Reg(_) | Place::VecElem { .. } => {
                        return unsupported("method on a scalar receiver")
                    }
                }
            }
        } else {
            let (v, t) = if let Type::Ref { inner, .. } = &rt {
                // `x.m()` with `x: &S` and `fn m(self)`: a copy of `*x`.
                if self.owns(inner)? {
                    return unsupported("a by-value method on borrowed host handles");
                }
                (self.expr(recv)?, (**inner).clone())
            } else {
                (self.moved_value(recv)?, rt.clone())
            };
            if Layouts::is_agg(&t) {
                self.snapshot(v, &t)?
            } else {
                v
            }
        };
        let mut vals = vec![first];
        vals.extend(self.eval_args(args)?);
        let r = self.call_func(e, func, vals)?;
        self.store_back()?;
        Ok(r)
    }

    /// Lend a private copy of a `Vec` aggregate element as `&mut`; it is
    /// stored back once the enclosing user call returns.
    fn lend_mut(&mut self, o: Local, base: LeafBase, ty: Type) -> R<Local> {
        if self.wb_marks.is_empty() {
            return unsupported("`&mut` borrow of an aggregate `Vec` element outside a call");
        }
        let addr = self.vec_materialize(o, base, &ty)?;
        self.writebacks.push((o, base, ty, addr));
        Ok(addr)
    }

    /// Close the innermost call frame: store every copy it lent back into
    /// its vector, in lending order.
    fn store_back(&mut self) -> R<()> {
        let mark = self
            .wb_marks
            .pop()
            .ok_or_else(|| LowerError::MissingFact("write-back frame".into()))?;
        let lent: Vec<_> = self.writebacks.drain(mark..).collect();
        for (o, base, ty, addr) in lent {
            self.vec_store(o, base, &ty, addr)?;
        }
        Ok(())
    }

    /// Emit a call to `func` with already-evaluated `vals`, adding the hidden
    /// result address when the call returns an aggregate.
    fn call_func(&mut self, e: &Expr, func: FuncId, vals: Vec<Local>) -> R<Local> {
        let rt = self.type_of(e)?;
        if Layouts::is_agg(&rt) {
            let out = self.alloc(&rt)?;
            let mut all = vec![out];
            all.extend(vals);
            self.emit(Inst::Call {
                dst: None,
                func,
                args: all,
            });
            return Ok(out);
        }
        let dst = self.new_local(map_ty(&rt)?);
        self.emit(Inst::Call {
            dst: Some(dst),
            func,
            args: vals,
        });
        Ok(dst)
    }

    /// `task::yield_now().await` or `f(args).await`.
    fn await_expr(&mut self, e: &Expr, inner: &Expr) -> R<Local> {
        match self.checked.facts.calls.get(&inner.id) {
            Some(CallTarget::BuiltinFn { path }) if path == "std::task::yield_now" => {
                self.emit(Inst::TaskYield);
                self.check_cancel()?;
                Ok(self.unit())
            }
            Some(CallTarget::UserFn { .. }) => self.consume_future(inner, FutureUse::Await),
            Some(CallTarget::BuiltinFn { path }) if path == "std::task::timeout" => {
                let ExprKind::Call { args, .. } = &inner.kind else {
                    return unsupported("indirect `task::timeout`");
                };
                let [ms, future] = args.as_slice() else {
                    return Err(LowerError::MissingFact(format!("arity of `{path}`")));
                };
                let t = self.type_of(e)?;
                if self.owns(&t)? {
                    return unsupported("`task::timeout` of a host handle");
                }
                let ms = self.expr(ms)?;
                self.emit(Inst::TimeoutEnter { ms });
                let value = self.consume_future(future, FutureUse::Timeout)?;
                let expired = self.new_local(Ty::Bool);
                self.emit(Inst::TimeoutLeave { dst: expired });
                // An enclosing deadline may be the one that expired.
                self.check_cancel()?;
                let present = self.new_local(Ty::Bool);
                self.emit(Inst::Un {
                    dst: present,
                    op: UnOp::Not,
                    ty: Ty::Bool,
                    src: expired,
                });
                self.option_of(&t, present, value)
            }
            Some(CallTarget::BuiltinFn { path })
                if matches!(
                    path.as_str(),
                    "std::net::accept_async"
                        | "std::net::connect_async"
                        | "std::net::connect_timeout_async"
                        | "std::net::read_line_async"
                        | "std::net::read_exact_async"
                        | "std::http::read_request_async"
                        | "std::http::get_async"
                        | "std::http::post_async"
                        | "std::http::respond_async"
                        | "std::net::write_str_async"
                ) =>
            {
                let ExprKind::Call { args, .. } = &inner.kind else {
                    return unsupported("indirect async I/O");
                };
                self.handle_host_call(e, path, args)
            }
            Some(CallTarget::BuiltinFn { path }) => unsupported(format!("`await` of `{path}`")),
            _ if is_future(&self.type_of(inner)?) => self.await_stored(e, inner),
            _ => unsupported("`await` of this expression"),
        }
    }

    /// Whether a value of parameter type `t` can wait in a future: one word
    /// that owns no host handle and points into no frame.
    fn storable(&self, t: &Type) -> R<bool> {
        Ok(!Layouts::is_agg(t) && !self.owns(t)? && {
            let ty = map_ty(t)?;
            ty != Ty::Ptr && ty != Ty::Unit && !ty.is_wide()
        })
    }

    /// The tag of async fn `item` in a stored future.
    fn future_tag(&self, item: NodeId) -> u64 {
        let all = &self.checked.facts.async_fns;
        all.iter().take_while(|i| **i != item).count() as u64
    }

    /// The parameters of async fn `item` when its future can be stored.
    fn stored_params(&self, item: NodeId) -> R<Option<Vec<Type>>> {
        let Some(sig) = self.checked.facts.fn_sigs.get(&item) else {
            return Ok(None);
        };
        if !self.ids.borrow().plain.contains_key(&item) {
            return Ok(None);
        }
        let params: Vec<Type> = sig.params.iter().map(|p| p.ty.clone()).collect();
        for p in &params {
            if !self.storable(p)? {
                return Ok(None);
            }
        }
        Ok(Some(params))
    }

    /// A future not consumed where it is created: a heap word vector holding
    /// the function's tag and its arguments, evaluated now (CONC-6.1: the
    /// body runs when awaited).
    fn store_future(&mut self, item: NodeId, args: &[Expr]) -> R<Local> {
        if self.stored_params(item)?.is_none() {
            return unsupported(
                "a stored future of a generic `async fn`, or with an aggregate, reference or host handle argument",
            );
        }
        let mut vals = Vec::with_capacity(args.len());
        for a in args {
            vals.push(self.moved_value(a)?);
        }
        let out = self.new_local(Ty::Obj);
        self.heap(Some(out), HeapOp::VecNew, None, None);
        let tag = self.u64_const(self.future_tag(item));
        self.heap(None, HeapOp::VecPush, Some(out), Some(tag));
        for v in vals {
            self.heap(None, HeapOp::VecPush, Some(out), Some(v));
        }
        Ok(out)
    }

    /// `.await` of a stored future: call the function its tag names.
    fn await_stored(&mut self, e: &Expr, inner: &Expr) -> R<Local> {
        let future = self.type_of(inner)?;
        let out_ty = self.type_of(e)?;
        if self.owns(&out_ty)? {
            return unsupported("a stored future of a host handle");
        }
        let mut candidates = Vec::new();
        for item in &self.checked.facts.async_fns {
            let ret = self.checked.facts.fn_sigs.get(item).map(|s| &s.ret);
            if ret != Some(&future) {
                continue;
            }
            if let Some(params) = self.stored_params(*item)? {
                candidates.push((*item, params));
            }
        }
        let value = self.moved_value(inner)?;
        let out = if Layouts::is_agg(&out_ty) {
            self.alloc(&out_ty)?
        } else {
            self.new_local(map_ty(&out_ty)?)
        };
        let zero = self.u64_const(0);
        let tag = self.new_local(Ty::U64);
        self.heap(Some(tag), HeapOp::VecGet, Some(value), Some(zero));
        let done = self.new_block();
        for (item, params) in candidates {
            let wanted = self.u64_const(self.future_tag(item));
            let same = self.new_local(Ty::Bool);
            self.emit(Inst::Bin {
                dst: same,
                op: BinOp::Eq,
                ty: Ty::U64,
                lhs: tag,
                rhs: wanted,
            });
            let (yes, no) = (self.new_block(), self.new_block());
            self.set_term(Term::Branch {
                cond: same,
                then_to: yes,
                else_to: no,
            });
            self.switch_to(yes);
            let mut vals = Vec::new();
            if Layouts::is_agg(&out_ty) {
                vals.push(out);
            }
            for (i, p) in params.iter().enumerate() {
                let at = self.u64_const(i as u64 + 1);
                let word = self.new_local(map_ty(p)?);
                self.heap(Some(word), HeapOp::VecGet, Some(value), Some(at));
                vals.push(word);
            }
            let func = self.ids.borrow().plain[&item];
            let dst = (!Layouts::is_agg(&out_ty)).then_some(out);
            self.emit(Inst::Call {
                dst,
                func,
                args: vals,
            });
            self.set_term(Term::Jump(done));
            self.switch_to(no);
        }
        self.set_term(Term::Trap("a future of no known `async fn`".into()));
        self.switch_to(done);
        self.check_cancel()?;
        Ok(out)
    }

    /// Lower `e`, which must call an `async fn` right here.
    fn consume_future(&mut self, e: &Expr, how: FutureUse) -> R<Local> {
        let ExprKind::Call { args, .. } = &e.kind else {
            return unsupported("a future that is not consumed where it is created");
        };
        if !matches!(
            self.checked.facts.calls.get(&e.id),
            Some(CallTarget::UserFn { .. })
        ) {
            return unsupported("a future that is not from an `async fn` of the program");
        }
        self.future = how;
        self.call(e, args)
    }

    fn call(&mut self, e: &Expr, args: &[Expr]) -> R<Local> {
        match self.checked.facts.calls.get(&e.id) {
            Some(CallTarget::UserFn { item }) => {
                if let Some(symbol) = self.checked.facts.extern_symbols.get(item) {
                    return unsupported(format!("call to extern function `{symbol}`"));
                }
                let how = std::mem::replace(&mut self.future, FutureUse::Stored);
                let is_async = self.checked.facts.async_fns.contains(item);
                if is_async && how == FutureUse::Stored && matches!(e.kind, ExprKind::Call { .. }) {
                    return self.store_future(*item, args);
                }
                if is_async == (how == FutureUse::Stored) {
                    return unsupported("a future that is not consumed where it is created");
                }
                let arg_types = args
                    .iter()
                    .map(|a| self.type_of(a))
                    .collect::<R<Vec<_>>>()?;
                let func = self.func_for_call(e, *item, &arg_types)?;
                let mut rt = self.type_of(e)?;
                if is_async {
                    if let Type::Nominal { args, .. } = &rt {
                        if let [out] = args.as_slice() {
                            rt = out.clone();
                        }
                    }
                }
                let mut vals = Vec::new();
                let sret = if Layouts::is_agg(&rt) {
                    let out = self.alloc(&rt)?;
                    vals.push(out);
                    Some(out)
                } else {
                    None
                };
                // MACH O1: arguments are evaluated left to right; a by-value
                // aggregate is copied at once, so later arguments cannot
                // change it.
                self.wb_marks.push(self.writebacks.len());
                let moved = self.moved;
                for a in args {
                    let at = self.type_of(a)?;
                    let v = self.moved_value(a)?;
                    vals.push(if Layouts::is_agg(&at) {
                        self.snapshot(v, &at)?
                    } else {
                        v
                    });
                }
                if how == FutureUse::Spawn {
                    if sret.is_some() || args.iter().any(|a| !self.crosses(a)) {
                        return unsupported("`task::spawn` with an aggregate or host handle");
                    }
                    self.emit(Inst::TaskSpawn { func, args: vals });
                    self.store_back()?;
                    self.moved = moved;
                    return Ok(self.unit());
                }
                if how == FutureUse::BlockOn {
                    self.emit(Inst::TaskEnter);
                }
                if let Some(out) = sret {
                    self.emit(Inst::Call {
                        dst: None,
                        func,
                        args: vals,
                    });
                    self.store_back()?;
                    self.moved = moved;
                    if how == FutureUse::Await {
                        self.check_cancel()?;
                    }
                    return Ok(out);
                }
                let dst = self.new_local(map_ty(&rt)?);
                self.emit(Inst::Call {
                    dst: Some(dst),
                    func,
                    args: vals,
                });
                self.store_back()?;
                self.moved = moved;
                if how == FutureUse::Await {
                    self.check_cancel()?;
                }
                Ok(dst)
            }
            // IR v1.17 (UI-D29): `assert(cond)` stops with the located trap
            // the spec names (STD-8.1), carrying the coordinates of the call
            // itself so every engine prints the same file:line:col.
            Some(CallTarget::BuiltinFn { path })
                if path == "std::panic::assert" || path == "panic::assert" || path == "assert" =>
            {
                let [cond] = args else {
                    return Err(LowerError::MissingFact(format!("arity of `{path}`")));
                };
                let (file, line, col) = self.source_point(e.span);
                let ok = self.expr(cond)?;
                let bad = self.new_block();
                let good = self.new_block();
                self.set_term(Term::Branch {
                    cond: ok,
                    then_to: good,
                    else_to: bad,
                });
                self.switch_to(bad);
                self.terminate(Term::TrapLocated {
                    kind: crate::ir::TrapLocKind::Assert,
                    file,
                    line,
                    col,
                });
                self.switch_to(good);
                Ok(self.unit())
            }
            // IR v1.22 (STD-5): `process::exit(code)` ends the program.
            Some(CallTarget::BuiltinFn { path }) if path == "std::process::exit" => {
                let [code] = args else {
                    return Err(LowerError::MissingFact(format!("arity of `{path}`")));
                };
                if self.ty_of(code)? != Ty::I32 {
                    return Err(LowerError::MissingFact("exit code type".into()));
                }
                let c = self.expr(code)?;
                self.terminate(Term::Exit(c));
                Ok(self.unit())
            }
            // IR v1.26: the FIFO task executor.
            Some(CallTarget::BuiltinFn { path }) if path == "std::task::block_on" => {
                let [future] = args else {
                    return Err(LowerError::MissingFact(format!("arity of `{path}`")));
                };
                let v = self.consume_future(future, FutureUse::BlockOn)?;
                self.emit(Inst::TaskLeave);
                Ok(v)
            }
            Some(CallTarget::BuiltinFn { path }) if path == "std::task::spawn" => {
                let [future] = args else {
                    return Err(LowerError::MissingFact(format!("arity of `{path}`")));
                };
                self.consume_future(future, FutureUse::Spawn)
            }
            Some(CallTarget::BuiltinFn { path }) if path.starts_with("std::task::") => {
                unsupported(format!("`{path}`"))
            }
            // Only the user's own futures can be kept (see `store_future`).
            Some(CallTarget::BuiltinFn { path }) if path.ends_with("_async") => {
                unsupported("a future that is not consumed where it is created")
            }
            // IR v1.23 (DEC-1220-1): channels and TCP through host handles.
            Some(CallTarget::BuiltinFn { path })
                if path.starts_with("std::sync::")
                    || path.starts_with("std::thread::")
                    || path.starts_with("std::net::")
                    || path.starts_with("std::http::") =>
            {
                let path = path.clone();
                if path.ends_with("_async") {
                    return unsupported(format!("stored future of `{path}`"));
                }
                self.handle_host_call(e, &path, args)
            }
            // UI-D30: `std` host operations through the standard table.
            Some(CallTarget::BuiltinFn { path })
                if crate::ir::std_host_table()
                    .ops
                    .iter()
                    .any(|op| op.name == path.as_str()) =>
            {
                let path = path.clone();
                self.std_host_call(e, &path, args)
            }
            // Decision D2 (2026-12-06), STD-8.2/8.3: `assert_eq(a, b)` stops
            // with the located trap of `assert`, its note carrying
            // `: left = <a>, right = <b>` (scalars as `to_string`, §12; text
            // raw). Built only from existing instructions: the §12 text of a
            // scalar is the one `Print` already writes, shared by every engine.
            Some(CallTarget::BuiltinFn { path })
                if path == "std::panic::assert_eq"
                    || path == "panic::assert_eq"
                    || path == "assert_eq" =>
            {
                let [a, b] = args else {
                    return Err(LowerError::MissingFact(format!("arity of `{path}`")));
                };
                let (file, line, col) = self.source_point(e.span);
                let (ta, tb) = (self.ty_of(a)?, self.ty_of(b)?);
                let chars = (
                    matches!(self.type_of(a)?, Type::Char),
                    matches!(self.type_of(b)?, Type::Char),
                );
                if ta == Ty::Ptr || tb == Ty::Ptr || ta.is_wide() || tb.is_wide() {
                    return unsupported(
                        "`assert_eq` on an aggregate, a reference or a 128-bit integer",
                    );
                }
                if (ta == Ty::Obj) != (tb == Ty::Obj) {
                    return unsupported("`assert_eq` mixing text and a scalar");
                }
                if ta == Ty::Obj && (self.is_vec(a)? || self.is_vec(b)?) {
                    return unsupported("`assert_eq` on vectors");
                }
                let va = self.expr(a)?;
                let vb = self.expr(b)?;
                let eq = if ta == Ty::Obj {
                    let eq = self.new_local(Ty::Bool);
                    self.heap(Some(eq), HeapOp::StrEq, Some(va), Some(vb));
                    eq
                } else {
                    self.arith(ast::BinOp::Eq, ta, va, vb, tb)?
                };
                let bad = self.new_block();
                let good = self.new_block();
                self.set_term(Term::Branch {
                    cond: eq,
                    then_to: good,
                    else_to: bad,
                });
                self.switch_to(bad);
                for (label, v, t, is_char) in [
                    (": left = ", va, ta, chars.0),
                    (", right = ", vb, tb, chars.1),
                ] {
                    self.emit(Inst::Print {
                        stream: Stream::Note,
                        arg: PrintArg::Text(label.into()),
                    });
                    let arg = if t == Ty::Obj {
                        PrintArg::Obj(v)
                    } else if is_char {
                        let h = self.new_local(Ty::Obj);
                        self.heap(Some(h), HeapOp::StrOfChar, Some(v), None);
                        PrintArg::Obj(h)
                    } else {
                        PrintArg::Value { ty: t, src: v }
                    };
                    self.emit(Inst::Print {
                        stream: Stream::Note,
                        arg,
                    });
                }
                self.terminate(Term::TrapLocated {
                    kind: crate::ir::TrapLocKind::Assert,
                    file,
                    line,
                    col,
                });
                self.switch_to(good);
                Ok(self.unit())
            }
            Some(CallTarget::BuiltinFn { path }) if path.ends_with("panic") => match args {
                [Expr {
                    kind: ExprKind::Str(msg),
                    ..
                }] => {
                    self.terminate(Term::Trap(msg.clone()));
                    Ok(self.unit())
                }
                _ => unsupported("`panic` with a non-literal message"),
            },
            Some(CallTarget::VariantCtor { variant, .. }) => {
                let variant = *variant;
                let vals = self.eval_args(args)?;
                let t = self.type_of(e)?;
                self.construct(&t, variant, vals)
            }
            Some(CallTarget::BuiltinFn { path })
                if matches!(
                    path.as_str(),
                    "std::io::println" | "std::io::print" | "std::io::eprintln"
                ) =>
            {
                let [arg] = args else {
                    return Err(LowerError::MissingFact("print arity".into()));
                };
                let stream = if path == "std::io::eprintln" {
                    Stream::Stderr
                } else {
                    Stream::Stdout
                };
                let arg = self.print_arg(arg)?;
                self.emit(Inst::Print { stream, arg });
                if path != "std::io::print" {
                    self.emit(Inst::Print {
                        stream,
                        arg: PrintArg::Text("\n".into()),
                    });
                }
                Ok(self.unit())
            }
            Some(CallTarget::BuiltinFn { path })
                if matches!(
                    path.as_str(),
                    "std::string::parse_i64" | "std::string::parse_f64"
                ) =>
            {
                let [text] = args else {
                    return Err(LowerError::MissingFact(format!("arity of `{path}`")));
                };
                let ty = if path == "std::string::parse_i64" {
                    Ty::I64
                } else {
                    Ty::F64
                };
                self.parse_number(e, text, ty)
            }
            Some(CallTarget::BuiltinFn { path }) if path.starts_with("std::ui::") => {
                let name = &path["std::ui::".len()..];
                match name {
                    "node" => {
                        let [key] = args else {
                            return Err(LowerError::MissingFact("arity of `ui::node`".into()));
                        };
                        let key = self.expr(key)?;
                        let dst = self.new_local(Ty::U64);
                        self.emit(Inst::UiNode { dst, key });
                        Ok(dst)
                    }
                    "retire" => {
                        let [id] = args else {
                            return Err(LowerError::MissingFact("arity of `ui::retire`".into()));
                        };
                        let id = self.expr(id)?;
                        let dst = self.new_local(Ty::Bool);
                        self.emit(Inst::UiRetire { dst, id });
                        Ok(dst)
                    }
                    "snapshot" => {
                        if !args.is_empty() {
                            return Err(LowerError::MissingFact("arity of `ui::snapshot`".into()));
                        }
                        let dst = self.new_local(Ty::Obj);
                        self.emit(Inst::UiSnapshot { dst });
                        Ok(dst)
                    }
                    "emit_begin" | "emit_end" => {
                        let [id] = args else {
                            return Err(LowerError::MissingFact(format!("arity of `{path}`")));
                        };
                        let id = self.expr(id)?;
                        let op = if name == "emit_begin" {
                            UiOp::Begin
                        } else {
                            UiOp::End
                        };
                        self.emit(Inst::UiEmit {
                            op,
                            id,
                            a: None,
                            b: None,
                            c: None,
                        });
                        Ok(self.unit())
                    }
                    "emit_dir" => {
                        let [id, dir] = args else {
                            return Err(LowerError::MissingFact(format!("arity of `{path}`")));
                        };
                        let (id, a) = (self.expr(id)?, self.expr(dir)?);
                        self.emit(Inst::UiEmit {
                            op: UiOp::Dir,
                            id,
                            a: Some(a),
                            b: None,
                            c: None,
                        });
                        Ok(self.unit())
                    }
                    "emit_len" => {
                        let [id, prop, kind, value] = args else {
                            return Err(LowerError::MissingFact(format!("arity of `{path}`")));
                        };
                        let (id, a, b, c) = (
                            self.expr(id)?,
                            self.expr(prop)?,
                            self.expr(kind)?,
                            self.expr(value)?,
                        );
                        self.emit(Inst::UiEmit {
                            op: UiOp::Len,
                            id,
                            a: Some(a),
                            b: Some(b),
                            c: Some(c),
                        });
                        Ok(self.unit())
                    }
                    "emit_style" => {
                        let [id, prop, value] = args else {
                            return Err(LowerError::MissingFact(format!("arity of `{path}`")));
                        };
                        let (id, a, b) = (self.expr(id)?, self.expr(prop)?, self.expr(value)?);
                        self.emit(Inst::UiEmit {
                            op: UiOp::Style,
                            id,
                            a: Some(a),
                            b: Some(b),
                            c: None,
                        });
                        Ok(self.unit())
                    }
                    "emit_style_u32" => {
                        let [id, prop, value] = args else {
                            return Err(LowerError::MissingFact(format!("arity of `{path}`")));
                        };
                        let (id, a, b) = (self.expr(id)?, self.expr(prop)?, self.expr(value)?);
                        self.emit(Inst::UiEmit {
                            op: UiOp::StyleU32,
                            id,
                            a: Some(a),
                            b: Some(b),
                            c: None,
                        });
                        Ok(self.unit())
                    }
                    "emit_style3" => {
                        // Registre v2 : `(prop, a, b, c)` — une transformation
                        // 2D s'écrit aujourd'hui avec deux composantes
                        // (`scale(x, y)` : deux `f32`) ; la troisième est
                        // exigée par la signature et doit être nulle.
                        let [id, prop, a, b, c] = args else {
                            return Err(LowerError::MissingFact(format!("arity of `{path}`")));
                        };
                        let (id, prop, first, second, third) = (
                            self.expr(id)?,
                            self.expr(prop)?,
                            self.expr(a)?,
                            self.expr(b)?,
                            self.expr(c)?,
                        );
                        self.emit(Inst::UiEmit {
                            op: UiOp::Style3,
                            id,
                            a: Some(prop),
                            b: Some(first),
                            c: Some(second),
                        });
                        let _ = third;
                        Ok(self.unit())
                    }
                    "emit_cursor" => {
                        let [id, kind] = args else {
                            return Err(LowerError::MissingFact(format!("arity of `{path}`")));
                        };
                        let (id, a) = (self.expr(id)?, self.expr(kind)?);
                        self.emit(Inst::UiEmit {
                            op: UiOp::Cursor,
                            id,
                            a: Some(a),
                            b: None,
                            c: None,
                        });
                        Ok(self.unit())
                    }
                    "emit_text" => {
                        let [id, text] = args else {
                            return Err(LowerError::MissingFact(format!("arity of `{path}`")));
                        };
                        let (id, a) = (self.expr(id)?, self.expr(text)?);
                        self.emit(Inst::UiEmit {
                            op: UiOp::Text,
                            id,
                            a: Some(a),
                            b: None,
                            c: None,
                        });
                        Ok(self.unit())
                    }
                    _ => unsupported(format!("builtin `{path}`")),
                }
            }
            Some(CallTarget::BuiltinFn { path }) if path == "std::string::join" => {
                let [parts, sep] = args else {
                    return Err(LowerError::MissingFact("arity of `string::join`".into()));
                };
                let (v, sep) = (self.expr(parts)?, self.expr(sep)?);
                let dst = self.new_local(Ty::Obj);
                self.heap(Some(dst), HeapOp::StrJoin, Some(v), Some(sep));
                Ok(dst)
            }
            Some(CallTarget::BuiltinFn { path }) if path.starts_with("std::math::") => {
                let name = &path["std::math::".len()..];
                let un = match name {
                    "abs" => Some(UnOp::Abs),
                    "sqrt" => Some(UnOp::Sqrt),
                    "floor" => Some(UnOp::Floor),
                    "ceil" => Some(UnOp::Ceil),
                    "round" => Some(UnOp::Round),
                    // D5 (2026-12-06): libm admitted, without a bit-exact
                    // guarantee against the publication path (MACH-5.4).
                    "sin" => Some(UnOp::Sin),
                    "cos" => Some(UnOp::Cos),
                    "tan" => Some(UnOp::Tan),
                    "exp" => Some(UnOp::Exp),
                    "ln" => Some(UnOp::Ln),
                    "log10" => Some(UnOp::Log10),
                    _ => None,
                };
                let bin = match name {
                    "min" => Some(BinOp::MathMin),
                    "max" => Some(BinOp::MathMax),
                    "pow" => Some(BinOp::Pow),
                    _ => None,
                };
                match (un, bin, args) {
                    (Some(op), None, [a]) if self.ty_of(a)? == Ty::F64 => {
                        let src = self.expr(a)?;
                        let dst = self.new_local(Ty::F64);
                        self.emit(Inst::Un {
                            dst,
                            op,
                            ty: Ty::F64,
                            src,
                        });
                        Ok(dst)
                    }
                    (None, Some(op), [a, b])
                        if self.ty_of(a)? == Ty::F64 && self.ty_of(b)? == Ty::F64 =>
                    {
                        let lhs = self.expr(a)?;
                        let rhs = self.expr(b)?;
                        let dst = self.new_local(Ty::F64);
                        self.emit(Inst::Bin {
                            dst,
                            op,
                            ty: Ty::F64,
                            lhs,
                            rhs,
                        });
                        Ok(dst)
                    }
                    _ => unsupported(format!("builtin `{path}`")),
                }
            }
            Some(CallTarget::BuiltinFn { path })
                if matches!(
                    path.as_str(),
                    "String::new"
                        | "String::from"
                        | "std::string::from"
                        | "Vec::new"
                        | "Vec::with_capacity"
                        | "Map::new"
                        | "Arena::new"
                ) =>
            {
                let dst = self.new_local(Ty::Obj);
                match (path.as_str(), args) {
                    ("Map::new", []) => {
                        let (k, _) = map_kv(&self.type_of(e)?)
                            .ok_or_else(|| LowerError::MissingFact("type of `Map::new`".into()))?;
                        let code = self.u64_const(Self::map_kind(&k)?);
                        self.heap(Some(dst), HeapOp::MapNew, Some(code), None)
                    }
                    ("Arena::new", []) => self.heap(Some(dst), HeapOp::ArenaNew, None, None),
                    ("String::new", []) => self.heap(Some(dst), HeapOp::StrNew, None, None),
                    ("String::from" | "std::string::from", [a]) => {
                        let s = self.expr(a)?;
                        self.heap(Some(dst), HeapOp::StrClone, Some(s), None)
                    }
                    ("Vec::new", []) => self.heap(Some(dst), HeapOp::VecNew, None, None),
                    ("Vec::with_capacity", [n]) => {
                        // Capacity is a hint: evaluated (O1), not used.
                        self.expr(n)?;
                        self.heap(Some(dst), HeapOp::VecNew, None, None)
                    }
                    _ => return Err(LowerError::MissingFact(format!("arity of `{path}`"))),
                }
                Ok(dst)
            }
            // `Error::new(text)`: an `Error` holding a copy of the text.
            Some(CallTarget::BuiltinFn { path }) if path == "Error::new" && args.len() == 1 => {
                let t = self.type_of(e)?;
                let text = self.expr(&args[0])?;
                let msg = self.new_local(Ty::Obj);
                self.heap(Some(msg), HeapOp::StrClone, Some(text), None);
                let dst = self.alloc(&t)?;
                self.store_value(dst, 0, msg, &Type::String)?;
                Ok(dst)
            }
            // ABI-3.6: the null handle is the zero word.
            Some(CallTarget::BuiltinFn { path }) if path == "std::ffi::null" => {
                self.int_const(Ty::Usize, 0)
            }
            Some(CallTarget::BuiltinFn { path })
                if path == "std::ffi::is_null" && args.len() == 1 =>
            {
                let lhs = self.expr(&args[0])?;
                let rhs = self.int_const(Ty::Usize, 0)?;
                let dst = self.new_local(Ty::Bool);
                self.emit(Inst::Bin {
                    dst,
                    op: BinOp::Eq,
                    ty: Ty::Usize,
                    lhs,
                    rhs,
                });
                Ok(dst)
            }
            // `drop(x)`: the run heap is freed when the run ends (IR v1.3),
            // so dropping is evaluating the argument (O1).
            Some(CallTarget::BuiltinFn { path }) if path.ends_with("drop") && args.len() == 1 => {
                // IR v1.23: dropping a handle releases its host object.
                let t = self.type_of(&args[0])?;
                if self.owns(&t)? {
                    let v = self.moved_value(&args[0])?;
                    self.drop_value(v, &t)?;
                } else {
                    self.expr(&args[0])?;
                }
                Ok(self.unit())
            }
            Some(CallTarget::BuiltinFn { path })
                if path == "Result::Ok" || path == "Result::Err" =>
            {
                let v = usize::from(path == "Result::Err");
                let vals = self.eval_args(args)?;
                let t = self.type_of(e)?;
                self.construct(&t, v, vals)
            }
            Some(CallTarget::BuiltinFn { path }) if path == "Option::Some" => {
                let vals = self.eval_args(args)?;
                let t = self.type_of(e)?;
                self.construct(&t, 1, vals)
            }
            Some(CallTarget::BuiltinFn { path }) => unsupported(format!("builtin `{path}`")),
            Some(other) => unsupported(format!("call target {other:?}")),
            None => Err(LowerError::MissingFact("call target".into())),
        }
    }
}

/// An integer, a float or a `bool`: a value with an address of its own.
fn plain_scalar(t: Ty) -> bool {
    t.is_int() || t.is_float() || t == Ty::Bool
}

/// The `let` variables of `body` whose address is taken by `&x`/`&mut x`
/// (declaration span, name). A form the walk does not visit only leaves its
/// borrow refused later (fail-closed), never mis-lowered.
fn borrowed_locals(
    checked: &CheckedProgram,
    body: &AstBlock,
) -> std::collections::BTreeSet<(Span, String)> {
    fn block(
        c: &CheckedProgram,
        b: &AstBlock,
        out: &mut std::collections::BTreeSet<(Span, String)>,
    ) {
        for s in &b.stmts {
            match &s.kind {
                StmtKind::Let(l) => {
                    if let Some(i) = &l.init {
                        expr(c, i, out);
                    }
                }
                StmtKind::Expr { expr: e, .. } => expr(c, e, out),
            }
        }
        if let Some(t) = &b.tail {
            expr(c, t, out);
        }
    }
    fn expr(c: &CheckedProgram, e: &Expr, out: &mut std::collections::BTreeSet<(Span, String)>) {
        match &e.kind {
            ExprKind::Unary { op, expr: inner } => {
                if matches!(op, ast::UnOp::Ref | ast::UnOp::RefMut) {
                    if let ExprKind::Path(p) = &inner.kind {
                        if let Some(Resolution::Local { name, decl, .. }) =
                            c.facts.resolutions.get(&p.id)
                        {
                            out.insert((*decl, name.clone()));
                        }
                    }
                }
                expr(c, inner, out);
            }
            ExprKind::Await(x) | ExprKind::Try(x) => expr(c, x, out),
            ExprKind::Return(x) => {
                if let Some(x) = x {
                    expr(c, x, out);
                }
            }
            ExprKind::Call { callee, args } => {
                expr(c, callee, out);
                args.iter().for_each(|a| expr(c, a, out));
            }
            ExprKind::MethodCall { receiver, args, .. } => {
                expr(c, receiver, out);
                args.iter().for_each(|a| expr(c, a, out));
            }
            ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } => expr(c, base, out),
            ExprKind::Index { base, index } => {
                expr(c, base, out);
                expr(c, index, out);
            }
            ExprKind::Binary { lhs, rhs, .. } => {
                expr(c, lhs, out);
                expr(c, rhs, out);
            }
            ExprKind::Assign { target, value } | ExprKind::AssignOp { target, value, .. } => {
                expr(c, target, out);
                expr(c, value, out);
            }
            ExprKind::Cast { expr: x, .. } => expr(c, x, out),
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                expr(c, cond, out);
                block(c, then_block, out);
                if let Some(x) = else_branch {
                    expr(c, x, out);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                expr(c, scrutinee, out);
                arms.iter().for_each(|a| expr(c, &a.body, out));
            }
            ExprKind::While { cond, body } => {
                expr(c, cond, out);
                block(c, body, out);
            }
            ExprKind::Loop { body } | ExprKind::Block(body) | ExprKind::Unsafe(body) => {
                block(c, body, out)
            }
            ExprKind::For { iter, body, .. } => {
                expr(c, iter, out);
                block(c, body, out);
            }
            ExprKind::Tuple(xs) | ExprKind::Array(xs) => xs.iter().for_each(|x| expr(c, x, out)),
            ExprKind::ArrayRepeat { value, len } => {
                expr(c, value, out);
                expr(c, len, out);
            }
            ExprKind::StructLit { fields, .. } => {
                fields.iter().for_each(|f| expr(c, &f.value, out))
            }
            ExprKind::Range { start, end, .. } => {
                for x in [start, end].into_iter().flatten() {
                    expr(c, x, out);
                }
            }
            ExprKind::Unit
            | ExprKind::Int { .. }
            | ExprKind::Float { .. }
            | ExprKind::Bool(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_)
            | ExprKind::SelfValue
            | ExprKind::Path(_)
            | ExprKind::Break
            | ExprKind::Continue => {}
        }
    }
    let mut out = std::collections::BTreeSet::new();
    block(checked, body, &mut out);
    out
}

fn is_error(t: &Type) -> bool {
    matches!(t, Type::Nominal { name, .. } if name == "Error")
}

/// The entry wrapper of a `main() -> Result<(), Error>` whose body is the
/// function `body`: call it with a result slot; on `Err` print
/// `error: <message>` and a newline on stderr, then exit with code 1, as the
/// rustc path does.
fn main_wrapper(layouts: &Layouts, ret: &Type, body: FuncId) -> R<Function> {
    let l = layouts.layout(ret)?;
    let (err_off, _) = layouts
        .variant_fields(ret, 1)?
        .first()
        .cloned()
        .ok_or_else(|| LowerError::MissingFact("`Err` payload".into()))?;
    // Locals: 0 slot address, 1 tag, 2 const 1, 3 is_err, 4 message, 5 code.
    let locals = vec![Ty::Ptr, Ty::U32, Ty::U32, Ty::Bool, Ty::Obj, Ty::I32];
    let entry = Block {
        insts: vec![
            Inst::StackAddr { dst: 0, slot: 0 },
            Inst::Call {
                dst: None,
                func: body,
                args: vec![0],
            },
            Inst::Load {
                dst: 1,
                ty: Ty::U32,
                addr: 0,
                offset: 0,
            },
            Inst::Const {
                dst: 2,
                value: Const::Int {
                    ty: Ty::U32,
                    value: 1,
                },
            },
            Inst::Bin {
                dst: 3,
                op: BinOp::Eq,
                ty: Ty::U32,
                lhs: 1,
                rhs: 2,
            },
        ],
        term: Term::Branch {
            cond: 3,
            then_to: 1,
            else_to: 2,
        },
    };
    let report = Block {
        insts: vec![
            Inst::Load {
                dst: 4,
                ty: Ty::Obj,
                addr: 0,
                offset: err_off,
            },
            Inst::Print {
                stream: Stream::Stderr,
                arg: PrintArg::Text("error: ".into()),
            },
            Inst::Print {
                stream: Stream::Stderr,
                arg: PrintArg::Obj(4),
            },
            Inst::Print {
                stream: Stream::Stderr,
                arg: PrintArg::Text("\n".into()),
            },
            Inst::Const {
                dst: 5,
                value: Const::Int {
                    ty: Ty::I32,
                    value: 1,
                },
            },
        ],
        term: Term::Exit(5),
    };
    let done = Block {
        insts: Vec::new(),
        term: Term::Return(None),
    };
    Ok(Function {
        name: "main".into(),
        params: 0,
        ret: Ty::Unit,
        locals,
        blocks: vec![entry, report, done],
        stack: vec![StackSlot {
            size: l.size.max(1),
            align: l.align.max(1),
        }],
        state_param: None,
        state_result: false,
        migrate_param: false,
        lines: Default::default(),
    })
}

/// Empty every block no path from the entry reaches, ending it with
/// `Unreachable`. Such a block is never executed, but it may hold a
/// placeholder of the wrong type (the join after an `if` whose branches all
/// `return`), which a native backend's verifier rejects.
fn prune_unreachable(mut blocks: Vec<Block>) -> Vec<Block> {
    let mut seen = vec![false; blocks.len()];
    let mut stack = vec![0usize];
    while let Some(b) = stack.pop() {
        if b >= blocks.len() || seen[b] {
            continue;
        }
        seen[b] = true;
        match &blocks[b].term {
            Term::Jump(t) => stack.push(*t as usize),
            Term::Branch {
                then_to, else_to, ..
            } => {
                stack.push(*then_to as usize);
                stack.push(*else_to as usize);
            }
            Term::Return(_)
            | Term::Trap(_)
            | Term::TrapLocated { .. }
            | Term::TrapBounds { .. }
            | Term::Exit(_)
            | Term::Cancel
            | Term::Unreachable => {}
        }
    }
    for (b, reached) in blocks.iter_mut().zip(seen) {
        if !reached {
            b.insts.clear();
            b.term = Term::Unreachable;
        }
    }
    blocks
}
