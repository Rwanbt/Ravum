//! IR v1 data model: a control-flow graph of basic blocks over typed,
//! mutable local slots. Every operation that can trap says so in its
//! semantics; backends must implement the exact trap conditions and messages.

use serde::{Deserialize, Serialize};

/// Version of the IR contract. Any change to the data model or to the
/// semantics of an operation bumps it; a consumer refuses an unknown version.
pub const IR_VERSION: &str = "ravum-ir-1.30";

/// Scalar types of IR v1. `isize`/`usize` are 64-bit (the only supported
/// targets are 64-bit).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Ty {
    I8,
    I16,
    I32,
    I64,
    I128,
    Isize,
    U8,
    U16,
    U32,
    U64,
    U128,
    Usize,
    F32,
    F64,
    Bool,
    Unit,
    /// A 64-bit address into memory the program may access (a stack slot of
    /// the current or a calling frame, or host-owned state). IR v1.1.
    Ptr,
    /// IR v1.3: handle of a run-heap object (`String`, `Vec<T>`, and the
    /// borrows of them), see `heap.rs`. 0 is never an object.
    Obj,
    /// IR v1.23 (DEC-1220-1): an opaque runtime object owned by the
    /// application host (a channel end, a socket). One 64-bit word that only
    /// the host interprets; no arithmetic, comparison or cast accepts it, and
    /// a handle of one kind is never accepted where another kind is expected.
    Handle(Opaque),
}

/// IR v1.23 (DEC-1220-1): kinds of opaque handles. Each kind is a distinct
/// IR type; the host also checks the kind tag carried by the word itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Opaque {
    /// `Channel<i64>` (CONC-4).
    ChannelI64,
    /// `Sender<i64>`.
    SenderI64,
    /// `Receiver<i64>`.
    ReceiverI64,
    /// `TcpListener` (STD-NET).
    TcpListener,
    /// `TcpStream`.
    TcpStream,
    /// A parsed HTTP request.
    HttpRequest,
    /// A received HTTP response.
    HttpResponse,
    /// IR v1.25: `JoinHandle<T>`. Owned by the engine's scheduler, never by
    /// the host: it has no host operation and is not in [`Opaque::ALL`].
    JoinHandle,
}

impl Opaque {
    /// The kinds the standard host manages.
    pub const ALL: [Opaque; 7] = [
        Opaque::ChannelI64,
        Opaque::SenderI64,
        Opaque::ReceiverI64,
        Opaque::TcpListener,
        Opaque::TcpStream,
        Opaque::HttpRequest,
        Opaque::HttpResponse,
    ];
    /// Source-level name, for messages.
    pub fn name(self) -> &'static str {
        match self {
            Opaque::ChannelI64 => "Channel<i64>",
            Opaque::SenderI64 => "Sender<i64>",
            Opaque::ReceiverI64 => "Receiver<i64>",
            Opaque::TcpListener => "TcpListener",
            Opaque::TcpStream => "TcpStream",
            Opaque::HttpRequest => "HttpRequest",
            Opaque::HttpResponse => "HttpResponse",
            Opaque::JoinHandle => "JoinHandle",
        }
    }
    /// Kind tag stored in the top byte of a handle word (never 0).
    pub fn tag(self) -> u64 {
        match self {
            Opaque::ChannelI64 => 0xA1,
            Opaque::SenderI64 => 0xA2,
            Opaque::ReceiverI64 => 0xA3,
            Opaque::TcpListener => 0xA4,
            Opaque::TcpStream => 0xA5,
            Opaque::HttpRequest => 0xA6,
            Opaque::HttpResponse => 0xA7,
            Opaque::JoinHandle => 0xA8,
        }
    }
}

impl Ty {
    /// Size (= alignment) in memory, in bytes.
    pub fn size(self) -> u32 {
        match self {
            Ty::I8 | Ty::U8 | Ty::Bool => 1,
            Ty::I16 | Ty::U16 => 2,
            Ty::I32 | Ty::U32 | Ty::F32 => 4,
            Ty::I64 | Ty::U64 | Ty::Isize | Ty::Usize | Ty::F64 | Ty::Ptr | Ty::Obj => 8,
            Ty::Handle(_) => 8,
            Ty::I128 | Ty::U128 => 16,
            Ty::Unit => 0,
        }
    }

    pub fn is_int(self) -> bool {
        self.int_bits().is_some()
    }
    pub fn is_float(self) -> bool {
        matches!(self, Ty::F32 | Ty::F64)
    }
    pub fn is_wide(self) -> bool {
        matches!(self, Ty::I128 | Ty::U128)
    }
    pub fn is_signed(self) -> bool {
        matches!(
            self,
            Ty::I8 | Ty::I16 | Ty::I32 | Ty::I64 | Ty::I128 | Ty::Isize
        )
    }
    pub fn int_bits(self) -> Option<u32> {
        Some(match self {
            Ty::I8 | Ty::U8 => 8,
            Ty::I16 | Ty::U16 => 16,
            Ty::I32 | Ty::U32 => 32,
            Ty::I64 | Ty::U64 | Ty::Isize | Ty::Usize => 64,
            Ty::I128 | Ty::U128 => 128,
            _ => return None,
        })
    }
    /// Source-level name, as `Outcome` renders it.
    pub fn name(self) -> &'static str {
        match self {
            Ty::I8 => "i8",
            Ty::I16 => "i16",
            Ty::I32 => "i32",
            Ty::I64 => "i64",
            Ty::I128 => "i128",
            Ty::Isize => "isize",
            Ty::U8 => "u8",
            Ty::U16 => "u16",
            Ty::U32 => "u32",
            Ty::U64 => "u64",
            Ty::U128 => "u128",
            Ty::Usize => "usize",
            Ty::F32 => "f32",
            Ty::F64 => "f64",
            Ty::Bool => "bool",
            Ty::Unit => "()",
            Ty::Ptr => "ptr",
            Ty::Obj => "obj",
            Ty::Handle(k) => k.name(),
        }
    }
}

/// Index of a local slot in its function. Parameters are slots `0..params`.
pub type Local = u32;
/// Index of a basic block in its function. Block 0 is the entry.
pub type BlockId = u32;
/// Index of a function in the module.
pub type FuncId = u32;

/// A constant. Integers are stored as the two's-complement bit pattern of
/// their type (sign-extended into `i128` for signed types); floats as bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Const {
    Int {
        ty: Ty,
        value: i128,
    },
    /// IR v1.10: a full 128-bit pattern. `U128` keeps every literal exactly;
    /// `I128` uses the same two's-complement representation as a native value.
    Wide {
        ty: Ty,
        bits: u128,
    },
    F32Bits(u32),
    F64Bits(u64),
    Bool(bool),
    Unit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BinOp {
    /// Checked: traps `attempt to add with overflow`.
    Add,
    /// Checked: traps `attempt to subtract with overflow`.
    Sub,
    /// Checked: traps `attempt to multiply with overflow`.
    Mul,
    /// Ints: traps `division by zero` (EXPR-3.2) / `attempt to divide with
    /// overflow` (MIN / -1, EXPR-3.1); truncates toward zero. Floats: IEEE.
    Div,
    /// Ints: traps `remainder by zero` (EXPR-3.2) / `attempt to calculate
    /// the remainder with overflow` (MIN % -1, D-19-2); sign of the dividend.
    /// Floats: IEEE `fmod`.
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    /// Traps `shift out of range` when the amount is >= bits (EXPR-3.3).
    /// The amount operand is always a `U64` slot.
    Shl,
    /// Traps `shift out of range` when the amount is >= bits (EXPR-3.3).
    /// Arithmetic for signed types, logical for unsigned.
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    /// Ints only (IR v1.2, `int::wrapping_*`): two's-complement wrap, no trap.
    WrappingAdd,
    WrappingSub,
    WrappingMul,
    /// Ints only (IR v1.2, `int::saturating_*`): clamp to the type range.
    SaturatingAdd,
    SaturatingSub,
    SaturatingMul,
    /// Ints only (IR v1.2): `Bool`, true when the checked `+`/`-`/`*` would
    /// overflow (used by `int::checked_*`; never traps).
    OverflowsAdd,
    OverflowsSub,
    OverflowsMul,
    /// `f64` only (IR v1.2, `math::min`/`math::max`, STD-6.5): a NaN operand
    /// yields the other; `min(-0.0, +0.0) = -0.0`, `max(-0.0, +0.0) = +0.0`.
    MathMin,
    MathMax,
    /// IR v1.21 (D5, MACH-5.4): `math::pow` / `f64::powf`, `f64` only,
    /// libm, through [`libm_eval`] (no bit-exact guarantee against rustc).
    Pow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnOp {
    /// Ints: checked, traps `attempt to negate with overflow`. Floats: sign flip.
    Neg,
    /// Bool: logical not. Ints: bitwise not.
    Not,
    /// IR v1.2. Signed ints: checked (`int::abs`), traps
    /// `attempt to negate with overflow` on MIN. `f64`: clears the sign bit.
    Abs,
    /// IR v1.2, signed ints: `0 - x` with wrap (`int::wrapping_neg`).
    WrappingNeg,
    /// IR v1.2, signed ints: MIN → MAX (`int::saturating_neg`).
    SaturatingNeg,
    /// IR v1.2, `f64` only: IEEE-754 correctly rounded square root.
    Sqrt,
    /// IR v1.2, `f64` only: round toward -inf.
    Floor,
    /// IR v1.2, `f64` only: round toward +inf.
    Ceil,
    /// IR v1.2, `f64` only (`math::round`, STD-6.3): nearest, ties away
    /// from zero.
    Round,
    /// IR v1.21 (decision D5 of 2026-12-06, MACH-5.4): libm functions,
    /// `f64` only, admitted **without** a bit-exact guarantee against the
    /// publication path. Interpreter and JIT both evaluate them through
    /// [`libm_eval`], so these two engines agree bit for bit.
    Sin,
    Cos,
    Tan,
    Exp,
    Ln,
    Log10,
}

/// IR v1.21: code of a libm operation, shared by the interpreter and the
/// JIT's single `rv_libm` import.
pub const LIBM_SIN: i32 = 0;
pub const LIBM_COS: i32 = 1;
pub const LIBM_TAN: i32 = 2;
pub const LIBM_EXP: i32 = 3;
pub const LIBM_LN: i32 = 4;
pub const LIBM_LOG10: i32 = 5;
pub const LIBM_POW: i32 = 6;

impl UnOp {
    /// The [`libm_eval`] code of a libm unary operation.
    pub fn libm_code(self) -> Option<i32> {
        Some(match self {
            UnOp::Sin => LIBM_SIN,
            UnOp::Cos => LIBM_COS,
            UnOp::Tan => LIBM_TAN,
            UnOp::Exp => LIBM_EXP,
            UnOp::Ln => LIBM_LN,
            UnOp::Log10 => LIBM_LOG10,
            _ => return None,
        })
    }
}

/// IR v1.21: the one evaluation of every libm operation (`b` is used by
/// `pow` only). An unknown code is NaN, never another function's value.
pub fn libm_eval(code: i32, a: f64, b: f64) -> f64 {
    match code {
        LIBM_SIN => a.sin(),
        LIBM_COS => a.cos(),
        LIBM_TAN => a.tan(),
        LIBM_EXP => a.exp(),
        LIBM_LN => a.ln(),
        LIBM_LOG10 => a.log10(),
        LIBM_POW => a.powf(b),
        _ => f64::NAN,
    }
}

/// IR v1.3 run-heap operations (`heap::Heap::op`): two raw 64-bit operands
/// `a`, `b` (unused ones are 0), one raw result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeapOp {
    StrNew,
    StrClone,
    /// `a.push_str(b)` (both strings).
    StrPush,
    StrLen,
    StrEq,
    VecNew,
    /// `a.push(b)`, `b` the element's raw word.
    VecPush,
    VecLen,
    /// `a[b]`: traps `index out of bounds`.
    VecGet,
    VecClone,
    /// `*a = b` through a `&mut String`/`&mut Vec<T>` borrow: `a`'s object
    /// takes `b`'s contents (`b` is moved, the checker forbids its reuse).
    /// Both must be of the same kind. Additive in IR v1.4.
    Replace,
    /// IR v1.6 (RFC-UI-LANG-1 P3): a new empty map; `a` is its
    /// `heap::MapKind` code.
    MapNew,
    MapLen,
    /// A new vector of the keys of map `a`, in key order.
    MapKeys,
    /// A new vector of the values of map `a`, in key order.
    MapVals,
    /// The values of map `a`, in key order, take those of vector `b`.
    MapSetVals,
    /// A shallow copy of map `a` (values copied as words).
    MapClone,
    /// IR v1.7 (RFC-UI-LANG-1 P4): byte index of the first occurrence of
    /// string `b` in string `a`, or `u64::MAX` when absent.
    StrFind,
    /// Whether string `a` starts with string `b`.
    StrStartsWith,
    /// Whether string `a` ends with string `b`.
    StrEndsWith,
    /// A new vector of new strings: `a` split on the non-empty separator
    /// `b` (an empty one is a fault; the lowering traps before).
    StrSplit,
    /// A new string `a[b..]` (`b` a char boundary within `a`, else a fault;
    /// the lowering traps before).
    StrTail,
    /// `a.truncate(b)` in place (`b` a char boundary within `a`, else a
    /// fault).
    StrTruncate,
    /// A new vector of the `char`s of `a` (code points as words).
    StrChars,
    /// Whether `b` is a char boundary of `a` (`b == a.len()` included).
    StrIsCharBoundary,
    /// A new string: the strings of vector `a` joined by string `b`.
    StrJoin,
    /// IR v1.8 (RFC-UI-LANG-2, STD-21): a new empty arena with the next
    /// identifier of the run (panic `too many arenas in this run`). The
    /// `Map*` operations and instructions also apply to an arena, keyed by
    /// handles: `MapLen`, `MapKeys` (live handles in slot order), `MapVals`,
    /// `MapSetVals`, `MapClone` (a new identifier), `MapGet`, `MapRemove`,
    /// and `MapInsert` (write back into a live slot only).
    ArenaNew,
    /// `a.insert(b)`, `b` the element's raw word: the packed handle (panic
    /// `arena is full`).
    ArenaInsert,
    /// IR v1.9: `a.push(b)`, `b` a `char` (its code point as a word; a
    /// value that is not a Unicode scalar is a fault: the checker only
    /// produces scalars).
    StrPushChar,
    /// IR v1.9: a new string holding the one `char` `a` (`char::to_string`).
    StrOfChar,
    /// IR v1.13: a new string with leading/trailing Unicode whitespace
    /// removed from `a`; the receiver is unchanged.
    StrTrim,
    /// IR v1.18 (STD-9.6): a new string with the simple Unicode lowercase
    /// mapping of `a`; the receiver is unchanged.
    StrToLower,
    /// IR v1.18 (STD-9.6): a new string with the simple Unicode uppercase
    /// mapping of `a`; the receiver is unchanged.
    StrToUpper,
    /// IR v1.19 (STD-10.3): `a.clear()` in place — every element is dropped
    /// and the length becomes 0; no allocation, no result.
    VecClear,
    /// IR v1.29: the handle of the 128-bit map key of low word `a` and high
    /// word `b`; equal keys share one handle. The maps of `i128`/`u128` keys
    /// (`MapNew` codes 3 and 4) take such handles.
    WideKey,
    /// IR v1.30 (STD-10.9): stable ascending sort of the vector `a`, whose
    /// elements `b` describes (a [`SortKey`] code).
    VecSort,
    /// IR v1.30 (STD-10.10): move the last element of `a` to index `b`
    /// (`index out of bounds` against the length without it).
    VecInsertLast,
    /// IR v1.30 (STD-10.11): take element `b` out of `a`, keeping the order
    /// of the others; its word is the result.
    VecRemove,
}

/// How [`HeapOp::VecSort`] reads an element word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Signed,
    /// Unsigned integers and `char`.
    Unsigned,
    F32,
    F64,
    /// The word is the handle of the two words of an `i128`.
    Signed128,
    Unsigned128,
    /// The word is the handle of a text, ordered by its UTF-8 bytes.
    Text,
}

impl SortKey {
    pub const ALL: [SortKey; 7] = [
        SortKey::Signed,
        SortKey::Unsigned,
        SortKey::F32,
        SortKey::F64,
        SortKey::Signed128,
        SortKey::Unsigned128,
        SortKey::Text,
    ];
}

impl HeapOp {
    /// Every operation, in declaration order (`op as u32` is its index).
    pub const ALL: [HeapOp; 38] = [
        HeapOp::StrNew,
        HeapOp::StrClone,
        HeapOp::StrPush,
        HeapOp::StrLen,
        HeapOp::StrEq,
        HeapOp::VecNew,
        HeapOp::VecPush,
        HeapOp::VecLen,
        HeapOp::VecGet,
        HeapOp::VecClone,
        HeapOp::Replace,
        HeapOp::MapNew,
        HeapOp::MapLen,
        HeapOp::MapKeys,
        HeapOp::MapVals,
        HeapOp::MapSetVals,
        HeapOp::MapClone,
        HeapOp::StrFind,
        HeapOp::StrStartsWith,
        HeapOp::StrEndsWith,
        HeapOp::StrSplit,
        HeapOp::StrTail,
        HeapOp::StrTruncate,
        HeapOp::StrChars,
        HeapOp::StrIsCharBoundary,
        HeapOp::StrJoin,
        HeapOp::ArenaNew,
        HeapOp::ArenaInsert,
        HeapOp::StrPushChar,
        HeapOp::StrOfChar,
        HeapOp::StrTrim,
        HeapOp::StrToLower,
        HeapOp::StrToUpper,
        HeapOp::VecClear,
        HeapOp::WideKey,
        HeapOp::VecSort,
        HeapOp::VecInsertLast,
        HeapOp::VecRemove,
    ];
}

/// Renderer-neutral UI commands (RFC-STD-UI, IR v1.14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiOp {
    Begin,
    Dir,
    Len,
    Style,
    Text,
    End,
    /// IR v1.16: `ui::emit_style_u32(id, prop: u32, value: u32)`.
    StyleU32,
    /// IR v1.16: `ui::emit_style3(id, prop: u32, a, b, c: f32)`.
    Style3,
    /// IR v1.16: `ui::emit_cursor(id, kind: u32)`.
    Cursor,
}

/// Output stream of a [`Inst::Print`] (IR v1.2, `io::print`/`println`/`eprintln`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stream {
    Stdout,
    Stderr,
    /// IR v1.4: the note of the next [`Term::Trap`] (RFC-CONTRACTS-1
    /// amendment 1, the values of a violated contract): appended to the
    /// trap's message, never printed.
    Note,
}

/// What a [`Inst::Print`] writes: a literal text, or a scalar formatted like
/// its `to_string` (Rust `Display`: the same text as the `rustc` backend).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PrintArg {
    Text(String),
    Value {
        ty: Ty,
        src: Local,
    },
    /// IR v1.3: the contents of a heap string.
    Obj(Local),
}

/// IR v1.20 (UI-D30, decisions D1a/D1c of 2026-12-06): kinds of values an
/// application host operation takes and returns. Closed on purpose: no
/// pointer, no handle of an arbitrary heap object, no callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HostTy {
    Unit,
    Bool,
    I64,
    U64,
    F64,
    /// A heap string (`String` / `&str`), passed by contents.
    Str,
    /// A heap `Vec<String>`, passed by contents.
    StrVec,
    /// A heap `Vec<i64>`, passed by contents.
    VecI64,
    I128,
    /// IR v1.23 (DEC-1220-1): an opaque handle of this exact kind.
    Handle(Opaque),
}

impl HostTy {
    /// Type of the IR local that carries a value of this kind.
    pub fn local_ty(self) -> Ty {
        match self {
            HostTy::Unit => Ty::Unit,
            HostTy::Bool => Ty::Bool,
            HostTy::I64 => Ty::I64,
            HostTy::U64 => Ty::U64,
            HostTy::F64 => Ty::F64,
            HostTy::Str | HostTy::StrVec | HostTy::VecI64 => Ty::Obj,
            HostTy::I128 => Ty::I128,
            HostTy::Handle(k) => Ty::Handle(k),
        }
    }
}

/// IR v1.20: signature of one host operation. Every operation can fail; a
/// failure is a value (`ok = false` plus a message), never a panic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostOpSig {
    /// For messages only; the call site names the operation by index.
    pub name: String,
    pub params: Vec<HostTy>,
    pub ret: HostTy,
}

/// Version of [`std_host_table`].
pub const STD_HOST_VERSION: &str = "ravum-std-host-9";

/// The current standard host table: v8 plus the clocks (STD-23).
pub fn std_host_table() -> HostTable {
    let mut table = std_host_table_v8();
    table.version = STD_HOST_VERSION.into();
    for (name, params, ret) in [
        ("std::time::now_ms", vec![], HostTy::U64),
        ("std::time::monotonic_ms", vec![], HostTy::U64),
        ("std::time::sleep_ms", vec![HostTy::U64], HostTy::Unit),
    ] {
        table.ops.push(HostOpSig {
            name: name.into(),
            params,
            ret,
        });
    }
    table
}

/// v7 plus the durable file operations (STD-3.8..3.20), before the clocks.
pub fn std_host_table_v8() -> HostTable {
    let mut table = std_host_table_v7();
    table.version = "ravum-std-host-8".into();
    use HostTy::{Str, Unit};
    for (name, params) in [
        ("std::fs::write_atomic", vec![Str, Str]),
        ("std::fs::append_string", vec![Str, Str]),
        ("std::fs::rename", vec![Str, Str]),
        ("std::fs::remove_file", vec![Str]),
        ("std::fs::create_dir", vec![Str]),
    ] {
        table.ops.push(HostOpSig {
            name: name.into(),
            params,
            ret: Unit,
        });
    }
    table
}

/// v6 plus the network timeouts (STD-17.10), before the durable file
/// operations.
pub fn std_host_table_v7() -> HostTable {
    let mut table = std_host_table_v6();
    table.version = "ravum-std-host-7".into();
    use HostTy::{Handle, Str, Unit, U64};
    for (name, params, ret) in [
        (
            "std::net::connect_timeout",
            vec![Str, U64],
            Handle(Opaque::TcpStream),
        ),
        (
            "std::net::set_timeout",
            vec![Handle(Opaque::TcpStream), U64],
            Unit,
        ),
        (
            "std::net::connect_timeout_async",
            vec![Str, U64],
            Handle(Opaque::TcpStream),
        ),
    ] {
        table.ops.push(HostOpSig {
            name: name.into(),
            params,
            ret,
        });
    }
    table
}

/// Pollable TCP and HTTP, before the network timeouts.
pub fn std_host_table_v6() -> HostTable {
    let mut table = std_host_table_v5();
    table.version = "ravum-std-host-6".into();
    for name in [
        "std::net::accept",
        "std::net::connect",
        "std::net::read_line_ready",
        "std::net::write_str",
        "std::net::read_exact",
        "std::http::read_request",
        "std::http::get",
        "std::http::post",
        "std::http::respond",
    ] {
        let mut sig = table.ops.iter().find(|s| s.name == name).unwrap().clone();
        sig.name.push_str("_async");
        table.ops.push(sig);
    }
    table
}

/// Deterministic scheduler before pollable I/O.
pub fn std_host_table_v5() -> HostTable {
    HostTable {
        version: "ravum-std-host-5".into(),
        scheduler: true,
        ..std_host_table_v4()
    }
}

/// The v4 standard host table (blocking HTTP, no threads), for modules
/// lowered against it. The current standard host table (UI-D30, D6 and DEC-1220-1). Indices are
/// part of the wire format: append only. The table version is checked
/// exactly.
pub fn std_host_table_v4() -> HostTable {
    use HostTy::{Handle, Str, Unit};
    use Opaque::{HttpRequest, HttpResponse, TcpStream};
    let mut table = std_host_table_v3();
    table.version = "ravum-std-host-4".into();
    let mut add = |name: &str, kind, ret| {
        table.ops.push(HostOpSig {
            name: name.into(),
            params: vec![Handle(kind)],
            ret,
        })
    };
    add(&drop_op_name(HttpRequest), HttpRequest, Unit);
    add("std::http::read_request", TcpStream, Handle(HttpRequest));
    for name in ["std::http::method", "std::http::path", "std::http::body"] {
        add(name, HttpRequest, Str);
    }
    add("std::http::header_take", HttpRequest, Str);
    table.ops.push(HostOpSig {
        name: "std::http::header_ready".into(),
        params: vec![Handle(HttpRequest), Str],
        ret: HostTy::Bool,
    });
    table.ops.push(HostOpSig {
        name: "std::http::respond".into(),
        params: vec![Handle(TcpStream), HostTy::U64, Str, Str],
        ret: Unit,
    });
    let op = |name: &str, params, ret| HostOpSig {
        name: name.into(),
        params,
        ret,
    };
    table.ops.extend([
        op(
            &drop_op_name(HttpResponse),
            vec![Handle(HttpResponse)],
            Unit,
        ),
        op("std::http::get", vec![Str], Handle(HttpResponse)),
        op("std::http::post", vec![Str, Str, Str], Handle(HttpResponse)),
        op("std::http::status", vec![Handle(HttpResponse)], HostTy::U64),
        op("std::http::response_body", vec![Handle(HttpResponse)], Str),
    ]);
    table
}

/// Frozen v3 prefix for modules built before HTTP support.
pub fn std_host_table_v3() -> HostTable {
    let mut table = std_host_table_v2();
    table.version = "ravum-std-host-3".into();
    let op = |name: &str, params: Vec<HostTy>, ret: HostTy| HostOpSig {
        name: name.into(),
        params,
        ret,
    };
    use HostTy::{Bool, Handle, Str, Unit, I64, U64};
    use Opaque::*;
    table.ops.extend([
        // 7.. channels of `i64` (CONC-4).
        op("std::sync::channel", vec![], Handle(ChannelI64)),
        op(
            "std::sync::sender",
            vec![Handle(ChannelI64)],
            Handle(SenderI64),
        ),
        op(
            "std::sync::clone_sender",
            vec![Handle(SenderI64)],
            Handle(SenderI64),
        ),
        op(
            "std::sync::receiver",
            vec![Handle(ChannelI64)],
            Handle(ReceiverI64),
        ),
        op("std::sync::send", vec![Handle(SenderI64), I64], Bool),
        // `recv` in two steps: whether a value is there (`false`: every
        // sender is gone and the queue is empty), then take it.
        op("std::sync::recv_ready", vec![Handle(ReceiverI64)], Bool),
        op("std::sync::recv_take", vec![Handle(ReceiverI64)], I64),
        // 14.. blocking TCP (STD-NET).
        op("std::net::listen", vec![Str], Handle(TcpListener)),
        op("std::net::local_port", vec![Handle(TcpListener)], U64),
        op(
            "std::net::accept",
            vec![Handle(TcpListener)],
            Handle(TcpStream),
        ),
        op("std::net::connect", vec![Str], Handle(TcpStream)),
        // `read_line` in two steps: read one line into the host (`false`:
        // end of stream), then take it.
        op("std::net::read_line_ready", vec![Handle(TcpStream)], Bool),
        op("std::net::read_line_take", vec![Handle(TcpStream)], Str),
        op("std::net::read_exact", vec![Handle(TcpStream), U64], Str),
        op("std::net::write_str", vec![Handle(TcpStream), Str], Unit),
    ]);
    // 23.. dropping a handle releases its object (one operation per kind).
    for k in [ChannelI64, SenderI64, ReceiverI64, TcpListener, TcpStream] {
        table.ops.push(op(&drop_op_name(k), vec![Handle(k)], Unit));
    }
    table
}

/// Name of the operation that drops a handle of kind `k`.
pub fn drop_op_name(k: Opaque) -> String {
    format!("std::drop::{}", k.name())
}

/// The D6 standard table (`ravum-std-host-2`), for explicitly running
/// modules lowered against it.
pub fn std_host_table_v2() -> HostTable {
    let mut table = std_host_table_v1();
    table.version = "ravum-std-host-2".into();
    table.ops.push(HostOpSig {
        name: "std::math::sum_i64".into(),
        params: vec![HostTy::VecI64],
        ret: HostTy::I128,
    });
    table
}

/// Original standard table, for explicitly running existing v1 modules.
pub fn std_host_table_v1() -> HostTable {
    let op = |name: &str, params: Vec<HostTy>, ret: HostTy| HostOpSig {
        name: name.into(),
        params,
        ret,
    };
    HostTable {
        scheduler: false,
        version: "ravum-std-host-1".into(),
        ops: vec![
            op("std::env::args", vec![], HostTy::StrVec),
            op("std::env::var", vec![HostTy::Str], HostTy::Str),
            op("std::fs::read_to_string", vec![HostTy::Str], HostTy::Str),
            op(
                "std::fs::write_string",
                vec![HostTy::Str, HostTy::Str],
                HostTy::Unit,
            ),
            op("std::fs::exists", vec![HostTy::Str], HostTy::Bool),
            op("std::io::read_line", vec![], HostTy::Str),
        ],
    }
}

/// IR v1.20: the application's single table of host operations (D1c: one
/// table per application, versioned with the host). The only way an IR
/// program reaches the system (D1a: no direct FFI).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostTable {
    pub version: String,
    pub ops: Vec<HostOpSig>,
    /// IR v1.25 (IRS-1): the host accepts to run under the deterministic
    /// scheduler. A module with threads declares it, so a host without it is
    /// refused, like any other table mismatch, before the first instruction.
    #[serde(default)]
    pub scheduler: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Inst {
    /// IR v1.2: append to the run's output buffer (effect `io`). Never
    /// allowed in a real-time entry (the hot-swap engine refuses it).
    Print {
        stream: Stream,
        arg: PrintArg,
    },
    /// IR v1.3: `dst = heap.op(a, b)` (`a`/`b` absent = 0). `dst`'s type is
    /// the result's (a handle, a length, a bool or an element word).
    Heap {
        dst: Option<Local>,
        op: HeapOp,
        a: Option<Local>,
        b: Option<Local>,
    },
    /// IR v1.3: a new heap string holding `text` (a literal).
    HeapText {
        dst: Local,
        text: String,
    },
    /// IR v1.3: a new heap string holding the `Display` text of `src`.
    HeapOfValue {
        dst: Local,
        ty: Ty,
        src: Local,
    },
    /// IR v1.11: `dst = h.replace(from, to)` (STD-9.8). All four locals
    /// are heap string handles; empty `from` follows Rust's character-boundary
    /// insertion rule.
    StrReplace {
        dst: Local,
        h: Local,
        from: Local,
        to: Local,
    },
    /// IR v1.14: allocate a generational UI node handle for stable key `key`.
    UiNode {
        dst: Local,
        key: Local,
    },
    /// IR v1.14: retire `id`; `dst` is whether a live node was retired.
    UiRetire {
        dst: Local,
        id: Local,
    },
    /// IR v1.14: emit one renderer-neutral UI command for `id`.
    UiEmit {
        op: UiOp,
        id: Local,
        a: Option<Local>,
        b: Option<Local>,
        c: Option<Local>,
    },
    /// IR v1.14: serialize the current UI command stream to a heap string.
    UiSnapshot {
        dst: Local,
    },
    /// IR v1.12 (STD-7): parse heap string `h` as `I64` or `F64`. On
    /// success `value` holds the scalar and `message` is zero. On a parse
    /// error `value` is zero and `message` holds the heap error text.
    StrParse {
        ty: Ty,
        h: Local,
        ok: Local,
        value: Local,
        message: Local,
    },
    /// IR v1.20 (UI-D30): call operation `op` of the module's [`HostTable`].
    /// On success `ok` is true, `value` (absent for a `Unit` result) holds
    /// the result and `message` is zero; on failure `ok` is false, `value`
    /// is zero and `message` holds the heap error text. A run without a
    /// host, or with a host whose table differs, never reaches this point.
    HostOpCall {
        op: u32,
        args: Vec<Local>,
        ok: Local,
        value: Option<Local>,
        message: Local,
        /// A blocking call made pollable because the module has threads: it
        /// keeps every task of its thread waiting, as the publication does.
        holds_thread: bool,
    },
    /// IR v1.27: `task::timeout` starts a deadline of `ms` (`u64`).
    TimeoutEnter {
        ms: Local,
    },
    /// IR v1.27: the deadline ends; `dst`: its future ran out of time.
    TimeoutLeave {
        dst: Local,
    },
    /// IR v1.27: whether a deadline is cancelling this fiber's future.
    Cancelled {
        dst: Local,
    },
    /// IR v1.26: `task::block_on` begins (a new FIFO queue of tasks).
    TaskEnter,
    /// IR v1.26: queue the task `func(args)` on the innermost `block_on`.
    TaskSpawn {
        func: FuncId,
        args: Vec<Local>,
    },
    /// IR v1.26: `task::yield_now().await`.
    TaskYield,
    /// IR v1.26: `task::block_on` ends once no queued task remains.
    TaskLeave,
    /// IR v1.25 (IRS-2): start `func(args)` on a new fiber and yield. `dst`
    /// is its `JoinHandle`. Arguments are scalars and heap handles: a frame
    /// address belongs to the fiber that made it.
    Spawn {
        dst: Local,
        func: FuncId,
        args: Vec<Local>,
    },
    /// Yield, wait for the fiber of `handle` to end, and consume the handle.
    /// `dst` receives its result; `None` discards it (the handle's drop).
    Join {
        dst: Option<Local>,
        handle: Local,
    },
    /// IR v1.3: `h[i] = x` (traps `index out of bounds`).
    VecSet {
        h: Local,
        i: Local,
        x: Local,
    },
    /// IR v1.6: `value` (raw word, 0 when absent) of key `key` in map `h`,
    /// and whether it is `present`.
    MapGet {
        h: Local,
        key: Local,
        present: Local,
        value: Local,
    },
    /// IR v1.6: insert or replace `key -> val` in map `h`; the previous
    /// value, if any (`present`, `old`).
    MapInsert {
        h: Local,
        key: Local,
        val: Local,
        present: Local,
        old: Local,
    },
    /// IR v1.6: remove `key` from map `h`; the removed value, if any.
    MapRemove {
        h: Local,
        key: Local,
        present: Local,
        old: Local,
    },
    /// IR v1.3: `h.pop()`: `present` and the raw word (0 when absent).
    VecPop {
        present: Local,
        value: Local,
        h: Local,
    },
    Const {
        dst: Local,
        value: Const,
    },
    Copy {
        dst: Local,
        src: Local,
    },
    /// `ty` is the operand type; comparisons produce `Bool`.
    Bin {
        dst: Local,
        op: BinOp,
        ty: Ty,
        lhs: Local,
        rhs: Local,
    },
    Un {
        dst: Local,
        op: UnOp,
        ty: Ty,
        src: Local,
    },
    /// `as` cast with Rust semantics: int↔int wraps/extends, float→int
    /// saturates (NaN → 0), int→float rounds to nearest, bool→int is 0/1.
    Cast {
        dst: Local,
        from: Ty,
        to: Ty,
        src: Local,
    },
    /// Call; a trap inside the callee propagates.
    Call {
        dst: Option<Local>,
        func: FuncId,
        args: Vec<Local>,
    },
    /// Address of stack slot `slot` of the current frame (IR v1.1).
    StackAddr {
        dst: Local,
        slot: u32,
    },
    /// Read a scalar of type `ty` at `addr + offset`. The lowering only emits
    /// accesses that stay inside the object `addr` points into.
    Load {
        dst: Local,
        ty: Ty,
        addr: Local,
        offset: u32,
    },
    /// Write a scalar of type `ty` at `addr + offset` (same discipline).
    Store {
        ty: Ty,
        addr: Local,
        offset: u32,
        src: Local,
    },
    /// `dst = base + index * scale`; `index` is a `U64` slot already checked
    /// against the bounds of the array by the lowering.
    PtrAdd {
        dst: Local,
        base: Local,
        index: Local,
        scale: u32,
    },
}

impl Term {
    /// The exact message of a located trap (STD-8). Every backend prints this
    /// same text; none derives it from its own toolchain locations.
    pub fn located_message(kind: TrapLocKind, file: &str, line: u32, col: u32) -> String {
        match kind {
            TrapLocKind::Assert => format!("assertion failed: {file}:{line}:{col}"),
        }
    }

    /// Message of this terminator when it stops the program, if any.
    pub fn stop_message(&self) -> Option<String> {
        match self {
            Term::Trap(m) => Some(m.clone()),
            Term::TrapLocated {
                kind,
                file,
                line,
                col,
            } => Some(Term::located_message(*kind, file, *line, *col)),
            _ => None,
        }
    }
}

impl Inst {
    /// Whether this instruction itself can stop the program with a panic (a
    /// panic inside a callee belongs to the callee).
    pub fn may_panic(&self) -> bool {
        matches!(
            self,
            Inst::Bin { .. }
                | Inst::Un { .. }
                | Inst::Heap { .. }
                | Inst::StrReplace { .. }
                | Inst::TaskSpawn { .. }
                | Inst::UiNode { .. }
                | Inst::UiRetire { .. }
                | Inst::UiEmit { .. }
                | Inst::UiSnapshot { .. }
                | Inst::VecSet { .. }
                | Inst::VecPop { .. }
                | Inst::MapGet { .. }
                | Inst::MapInsert { .. }
                | Inst::MapRemove { .. }
        )
    }

    /// Whether this instruction prints or touches the run heap (allocation
    /// or heap object access). Real-time modules refuse every such
    /// instruction (INV-05). Exhaustive on purpose: a new instruction must
    /// say which side it is on.
    pub fn touches_heap_or_io(&self) -> bool {
        match self {
            Inst::Print { .. }
            | Inst::Heap { .. }
            | Inst::HeapText { .. }
            | Inst::HeapOfValue { .. }
            | Inst::StrReplace { .. }
            | Inst::StrParse { .. }
            | Inst::HostOpCall { .. }
            | Inst::Spawn { .. }
            | Inst::Join { .. }
            | Inst::TaskEnter
            | Inst::TimeoutEnter { .. }
            | Inst::TimeoutLeave { .. }
            | Inst::Cancelled { .. }
            | Inst::TaskSpawn { .. }
            | Inst::TaskYield
            | Inst::TaskLeave
            | Inst::UiNode { .. }
            | Inst::UiRetire { .. }
            | Inst::UiEmit { .. }
            | Inst::UiSnapshot { .. }
            | Inst::VecSet { .. }
            | Inst::VecPop { .. }
            | Inst::MapGet { .. }
            | Inst::MapInsert { .. }
            | Inst::MapRemove { .. } => true,
            Inst::Const { .. }
            | Inst::Copy { .. }
            | Inst::Bin { .. }
            | Inst::Un { .. }
            | Inst::Cast { .. }
            | Inst::Call { .. }
            | Inst::StackAddr { .. }
            | Inst::Load { .. }
            | Inst::Store { .. }
            | Inst::PtrAdd { .. } => false,
        }
    }
}

/// A stack slot of a function frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackSlot {
    pub size: u32,
    pub align: u32,
}

/// Host-owned state of a DSP block (RFC-E11-DSP-BLOCK): its canonical schema
/// (HR-1.1, computed by `ravum_lang_sema::reload::schema`) and its layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateInfo {
    pub text: String,
    pub digest: String,
    pub size: u32,
    pub align: u32,
    /// IR v1.15: the state holds run-heap handles (`String`, `Vec`, `Map`,
    /// ...). A host-owned raw buffer cannot keep them across calls; host
    /// entries refuse such a state instead of executing on dangling handles.
    #[serde(default)]
    pub has_heap_handles: bool,
}

/// IR v1.17: the fixed kinds of located traps (STD-8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrapLocKind {
    /// STD-8.1: `assertion failed: file:line:col`.
    Assert,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Term {
    Jump(BlockId),
    Branch {
        cond: Local,
        then_to: BlockId,
        else_to: BlockId,
    },
    Return(Option<Local>),
    /// Controlled stop with a message (`panic` or a language trap).
    Trap(String),
    /// IR v1.17 (UI-D29/STD-8.1): a stop whose message is built from a fixed
    /// `kind` and a Ravum source location, so the publication, the
    /// interpreter and the JIT print the identical text without a per-site
    /// string table: `assertion_failed: <file>:<line>:<col>`.
    TrapLocated {
        kind: TrapLocKind,
        /// Path of the source file (`<unknown>` when the span is dummy).
        file: String,
        line: u32,
        col: u32,
    },
    /// IR v1.5: out-of-bounds stop of a fixed array (EXPR-7.6), with the
    /// spec message `index out of bounds: the len is {len} but the index is
    /// {index}` built from two `u64` locals at stop time. It prints nothing
    /// and allocates nothing, so real-time modules may use it (INV-05).
    TrapBounds {
        len: Local,
        index: Local,
    },
    /// IR v1.22 (STD-5, `std::process::exit`): the program ends with the
    /// `i32` exit code in this local. Not a panic: no message, the output
    /// written so far stays. Never allowed on the audio thread (a real-time
    /// entry refuses it like any I/O).
    Exit(Local),
    /// IR v1.27: leave a cancelled future. No value: the caller reads
    /// `Cancelled` before it could read one.
    Cancel,
    /// Never reached when the program was accepted by the checker.
    Unreachable,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub insts: Vec<Inst>,
    pub term: Term,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Function {
    pub name: String,
    pub params: u32,
    pub ret: Ty,
    pub locals: Vec<Ty>,
    pub blocks: Vec<Block>,
    #[serde(default)]
    pub stack: Vec<StackSlot>,
    /// IR v1.15: parameter index whose erased `Ptr` is the root `State`.
    /// Lowering sets it from the checked nominal type; host entries require
    /// it, so an ordinary function with the same erased shape (`&mut Big`,
    /// say) is never given a `State` buffer.
    #[serde(default)]
    pub state_param: Option<u32>,
    /// IR v1.15: the hidden result pointer is the root `State`.
    #[serde(default)]
    pub state_result: bool,
    /// IR v1.15: the first pointer parameter is the `migrate_from` schema.
    #[serde(default)]
    pub migrate_param: bool,
    /// Where its panics come from in the source; not part of the IR.
    #[serde(skip)]
    pub lines: crate::lines::Lines,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Module {
    pub version: String,
    pub functions: Vec<Function>,
    /// `struct State` of the root module, when there is one.
    #[serde(default)]
    pub state: Option<StateInfo>,
    /// Schema of the parameter `T` of `fn migrate(old: T) -> State`
    /// (HR-1.7), when the module declares one.
    #[serde(default)]
    pub migrate_from: Option<StateInfo>,
    /// IR v1.20: the application's host operation table, required by every
    /// [`Inst::HostOpCall`].
    #[serde(default)]
    pub host: Option<HostTable>,
}

impl Module {
    pub fn func_id(&self, name: &str) -> Option<FuncId> {
        self.functions
            .iter()
            .position(|f| f.name == name)
            .map(|i| i as FuncId)
    }

    /// Serialize to the canonical JSON form.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("IR serialization cannot fail")
    }

    /// Parse JSON, refusing an unknown version (fail-closed).
    pub fn from_json(text: &str) -> Result<Module, String> {
        let m: Module = serde_json::from_str(text).map_err(|e| e.to_string())?;
        m.validate()?;
        Ok(m)
    }

    /// Structural validation: every index in range, every block terminated,
    /// and the wire version is exactly the one this consumer implements.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != IR_VERSION {
            return Err(format!(
                "unsupported IR version `{}` (expected `{IR_VERSION}`)",
                self.version
            ));
        }
        for (what, state) in self
            .state
            .iter()
            .map(|s| ("host state", s))
            .chain(self.migrate_from.iter().map(|s| ("migration source", s)))
        {
            if state.size == 0 || state.align == 0 || !state.align.is_power_of_two() {
                return Err(format!("invalid {what} layout"));
            }
        }
        if let Some(host) = &self.host {
            if host.version.is_empty() {
                return Err("host table without a version".into());
            }
            if host.ops.iter().any(|op| op.params.contains(&HostTy::Unit)) {
                return Err("host operation with a unit parameter".into());
            }
        }
        for f in &self.functions {
            let nl = f.locals.len() as u32;
            let nb = f.blocks.len() as u32;
            if f.params > nl || nb == 0 {
                return Err(format!("{}: bad params or no block", f.name));
            }
            if f.state_param.is_some_and(|index| index >= f.params) {
                return Err(format!("{}: state parameter out of range", f.name));
            }
            if f.migrate_param && f.params == 0 {
                return Err(format!("{}: migration parameter missing", f.name));
            }
            let l = |x: Local| {
                if x < nl {
                    Ok(())
                } else {
                    Err(format!("{}: local {x} out of range", f.name))
                }
            };
            let b = |x: BlockId| {
                if x < nb {
                    Ok(())
                } else {
                    Err(format!("{}: block {x} out of range", f.name))
                }
            };
            for blk in &f.blocks {
                for i in &blk.insts {
                    match i {
                        Inst::Const { dst, value } => {
                            l(*dst)?;
                            let actual = f.locals[*dst as usize];
                            match value {
                                Const::Int { ty, value } => {
                                    if *ty != actual || !ty.is_int() || ty.is_wide() {
                                        return Err(format!(
                                            "{}: mistyped integer constant",
                                            f.name
                                        ));
                                    }
                                    {
                                        let bits = ty.int_bits().unwrap();
                                        let (lo, hi) = if ty.is_signed() {
                                            (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
                                        } else {
                                            (0, (1i128 << bits) - 1)
                                        };
                                        if *value < lo || *value > hi {
                                            return Err(format!(
                                                "{}: integer constant out of range",
                                                f.name
                                            ));
                                        }
                                    }
                                }
                                Const::Wide { ty, .. } if ty.is_wide() && *ty == actual => {}
                                Const::F32Bits(_) if actual == Ty::F32 => {}
                                Const::F64Bits(_) if actual == Ty::F64 => {}
                                Const::Bool(_) if actual == Ty::Bool => {}
                                Const::Unit if actual == Ty::Unit => {}
                                _ => return Err(format!("{}: mistyped constant", f.name)),
                            }
                        }
                        Inst::Heap { dst, a, b, op, .. } => {
                            for x in [dst, a, b].into_iter().flatten() {
                                l(*x)?;
                                // Heap operands and element words are 64-bit in
                                // IR v1.10. A wide integer must never be
                                // silently truncated (fail-closed).
                                if f.locals[*x as usize].is_wide() {
                                    return Err(format!(
                                        "{}: wide integer in a heap operation {op:?}",
                                        f.name
                                    ));
                                }
                            }
                        }
                        Inst::HeapText { dst, .. } => {
                            l(*dst)?;
                            if f.locals[*dst as usize] != Ty::Obj {
                                return Err(format!(
                                    "{}: heap text destination is not obj",
                                    f.name
                                ));
                            }
                        }
                        Inst::HeapOfValue { dst, src, ty } => {
                            l(*dst)?;
                            l(*src)?;
                            if f.locals[*dst as usize] != Ty::Obj {
                                return Err(format!(
                                    "{}: to_string destination is not obj",
                                    f.name
                                ));
                            }
                            if f.locals[*src as usize] != *ty
                                || !(ty.is_int() || ty.is_float() || *ty == Ty::Bool)
                            {
                                return Err(format!("{}: mistyped to_string operand", f.name));
                            }
                        }
                        Inst::StrReplace { dst, h, from, to } => {
                            for x in [*dst, *h, *from, *to] {
                                l(x)?;
                                if f.locals[x as usize] != Ty::Obj {
                                    return Err(format!(
                                        "{}: replace operand is not a heap string",
                                        f.name
                                    ));
                                }
                            }
                        }
                        Inst::StrParse {
                            ty,
                            h,
                            ok,
                            value,
                            message,
                        } => {
                            for x in [*h, *ok, *value, *message] {
                                l(x)?;
                            }
                            if !matches!(ty, Ty::I64 | Ty::F64)
                                || f.locals[*h as usize] != Ty::Obj
                                || f.locals[*ok as usize] != Ty::Bool
                                || f.locals[*value as usize] != *ty
                                || f.locals[*message as usize] != Ty::Obj
                            {
                                return Err(format!("{}: mistyped string parse", f.name));
                            }
                        }
                        Inst::Spawn { dst, func, args } => {
                            let local = |l: Local| {
                                f.locals
                                    .get(l as usize)
                                    .copied()
                                    .ok_or_else(|| format!("{}: local {l} out of range", f.name))
                            };
                            if !self.host.as_ref().is_some_and(|h| h.scheduler) {
                                return Err(format!(
                                    "{}: thread without a scheduler in the host table",
                                    f.name
                                ));
                            }
                            let callee = self.functions.get(*func as usize).ok_or_else(|| {
                                format!("{}: spawn of an unknown function", f.name)
                            })?;
                            if args.len() != callee.params as usize {
                                return Err(format!(
                                    "{}: wrong arity spawning {}",
                                    f.name, callee.name
                                ));
                            }
                            for (i, a) in args.iter().enumerate() {
                                let t = local(*a)?;
                                if t == Ty::Ptr || t != callee.locals[i] {
                                    return Err(format!(
                                        "{}: argument of the fiber {} cannot cross",
                                        f.name, callee.name
                                    ));
                                }
                            }
                            if callee.ret == Ty::Ptr
                                || local(*dst)? != Ty::Handle(Opaque::JoinHandle)
                            {
                                return Err(format!(
                                    "{}: mistyped spawn of {}",
                                    f.name, callee.name
                                ));
                            }
                        }
                        Inst::TimeoutEnter { ms: l }
                        | Inst::TimeoutLeave { dst: l }
                        | Inst::Cancelled { dst: l } => {
                            let want = if matches!(i, Inst::TimeoutEnter { .. }) {
                                Ty::U64
                            } else {
                                Ty::Bool
                            };
                            if !self.host.as_ref().is_some_and(|h| h.scheduler)
                                || f.locals.get(*l as usize) != Some(&want)
                            {
                                return Err(format!("{}: mistyped deadline", f.name));
                            }
                        }
                        Inst::TaskEnter | Inst::TaskYield | Inst::TaskLeave => {
                            if !self.host.as_ref().is_some_and(|h| h.scheduler) {
                                return Err(format!(
                                    "{}: task without a scheduler in the host table",
                                    f.name
                                ));
                            }
                        }
                        Inst::TaskSpawn { func, args } => {
                            let local = |l: Local| {
                                f.locals
                                    .get(l as usize)
                                    .copied()
                                    .ok_or_else(|| format!("{}: local {l} out of range", f.name))
                            };
                            if !self.host.as_ref().is_some_and(|h| h.scheduler) {
                                return Err(format!(
                                    "{}: task without a scheduler in the host table",
                                    f.name
                                ));
                            }
                            let callee = self.functions.get(*func as usize).ok_or_else(|| {
                                format!("{}: task of an unknown function", f.name)
                            })?;
                            if args.len() != callee.params as usize || callee.ret != Ty::Unit {
                                return Err(format!("{}: mistyped task {}", f.name, callee.name));
                            }
                            for (i, a) in args.iter().enumerate() {
                                let t = local(*a)?;
                                if t == Ty::Ptr || t != callee.locals[i] {
                                    return Err(format!(
                                        "{}: argument of the task {} cannot cross",
                                        f.name, callee.name
                                    ));
                                }
                            }
                        }
                        Inst::Join { dst, handle } => {
                            let local = |l: Local| {
                                f.locals
                                    .get(l as usize)
                                    .copied()
                                    .ok_or_else(|| format!("{}: local {l} out of range", f.name))
                            };
                            if local(*handle)? != Ty::Handle(Opaque::JoinHandle) {
                                return Err(format!(
                                    "{}: join of something else than a handle",
                                    f.name
                                ));
                            }
                            if let Some(d) = dst {
                                if local(*d)? == Ty::Ptr {
                                    return Err(format!("{}: join result cannot cross", f.name));
                                }
                            }
                        }
                        Inst::HostOpCall {
                            op,
                            args,
                            ok,
                            value,
                            message,
                            holds_thread: _,
                        } => {
                            let sig = self
                                .host
                                .as_ref()
                                .ok_or_else(|| {
                                    format!("{}: host operation without a host table", f.name)
                                })?
                                .ops
                                .get(*op as usize)
                                .ok_or_else(|| {
                                    format!("{}: unknown host operation {op}", f.name)
                                })?;
                            if sig.name.ends_with("_async")
                                && !self.host.as_ref().is_some_and(|h| h.scheduler)
                            {
                                return Err(format!("{}: async I/O without a scheduler", f.name));
                            }
                            if args.len() != sig.params.len() {
                                return Err(format!(
                                    "{}: host operation `{}` takes {} argument(s), got {}",
                                    f.name,
                                    sig.name,
                                    sig.params.len(),
                                    args.len()
                                ));
                            }
                            for (x, p) in args.iter().zip(&sig.params) {
                                l(*x)?;
                                if *p == HostTy::Unit || f.locals[*x as usize] != p.local_ty() {
                                    return Err(format!(
                                        "{}: mistyped argument of host operation `{}`",
                                        f.name, sig.name
                                    ));
                                }
                            }
                            l(*ok)?;
                            l(*message)?;
                            let value_ok = match (value, sig.ret) {
                                (None, HostTy::Unit) => true,
                                (Some(v), r) if r != HostTy::Unit => {
                                    l(*v)?;
                                    f.locals[*v as usize] == r.local_ty()
                                }
                                _ => false,
                            };
                            if !value_ok
                                || f.locals[*ok as usize] != Ty::Bool
                                || f.locals[*message as usize] != Ty::Obj
                            {
                                return Err(format!(
                                    "{}: mistyped result of host operation `{}`",
                                    f.name, sig.name
                                ));
                            }
                        }
                        Inst::UiNode { dst, key } => {
                            l(*dst)?;
                            l(*key)?;
                            if f.locals[*dst as usize] != Ty::U64
                                || f.locals[*key as usize] != Ty::U64
                            {
                                return Err(format!("{}: mistyped UI node", f.name));
                            }
                        }
                        Inst::UiRetire { dst, id } => {
                            l(*dst)?;
                            l(*id)?;
                            if f.locals[*dst as usize] != Ty::Bool
                                || f.locals[*id as usize] != Ty::U64
                            {
                                return Err(format!("{}: mistyped UI retire", f.name));
                            }
                        }
                        Inst::UiSnapshot { dst } => {
                            l(*dst)?;
                            if f.locals[*dst as usize] != Ty::Obj {
                                return Err(format!("{}: UI snapshot is not a string", f.name));
                            }
                        }
                        Inst::UiEmit { op, id, a, b, c } => {
                            l(*id)?;
                            if f.locals[*id as usize] != Ty::U64 {
                                return Err(format!("{}: UI emitter id is not u64", f.name));
                            }
                            for x in [*a, *b, *c].into_iter().flatten() {
                                l(x)?;
                            }
                            let typed = |x: &Option<Local>, ty: Ty| {
                                x.is_some_and(|x| f.locals[x as usize] == ty)
                            };
                            let valid = match op {
                                UiOp::Begin | UiOp::End => {
                                    a.is_none() && b.is_none() && c.is_none()
                                }
                                UiOp::Dir => typed(a, Ty::U32) && b.is_none() && c.is_none(),
                                UiOp::Len => {
                                    typed(a, Ty::U32) && typed(b, Ty::U32) && typed(c, Ty::F32)
                                }
                                UiOp::Style => {
                                    typed(a, Ty::U32) && typed(b, Ty::F32) && c.is_none()
                                }
                                UiOp::Text => typed(a, Ty::Obj) && b.is_none() && c.is_none(),
                                UiOp::StyleU32 => {
                                    typed(a, Ty::U32) && typed(b, Ty::U32) && c.is_none()
                                }
                                UiOp::Style3 => {
                                    typed(a, Ty::U32) && typed(b, Ty::F32) && typed(c, Ty::F32)
                                }
                                UiOp::Cursor => typed(a, Ty::U32) && b.is_none() && c.is_none(),
                            };
                            if !valid {
                                return Err(format!("{}: mistyped UI emitter {op:?}", f.name));
                            }
                        }
                        Inst::VecSet { h, i, x } => {
                            l(*h)?;
                            l(*i)?;
                            l(*x)?;
                            if f.locals[*h as usize] != Ty::Obj
                                || f.locals[*i as usize] != Ty::U64
                                || f.locals[*x as usize].is_wide()
                            {
                                return Err(format!("{}: mistyped vector store", f.name));
                            }
                        }
                        Inst::VecPop { present, value, h } => {
                            l(*present)?;
                            l(*value)?;
                            l(*h)?;
                            if f.locals[*present as usize] != Ty::Bool
                                || f.locals[*h as usize] != Ty::Obj
                                || f.locals[*value as usize].is_wide()
                            {
                                return Err(format!("{}: mistyped vector pop", f.name));
                            }
                        }
                        Inst::MapGet {
                            h,
                            key,
                            present,
                            value: out,
                        }
                        | Inst::MapRemove {
                            h,
                            key,
                            present,
                            old: out,
                        } => {
                            for x in [*h, *key, *present, *out] {
                                l(x)?;
                            }
                            if f.locals[*key as usize].is_wide()
                                || f.locals[*out as usize].is_wide()
                            {
                                return Err(format!("{}: wide integer in a map word", f.name));
                            }
                            if f.locals[*h as usize] != Ty::Obj
                                || f.locals[*present as usize] != Ty::Bool
                            {
                                return Err(format!(
                                    "{}: map operation on mistyped locals",
                                    f.name
                                ));
                            }
                        }
                        Inst::MapInsert {
                            h,
                            key,
                            val,
                            present,
                            old,
                        } => {
                            for x in [*h, *key, *val, *present, *old] {
                                l(x)?;
                            }
                            if f.locals[*key as usize].is_wide()
                                || f.locals[*val as usize].is_wide()
                                || f.locals[*old as usize].is_wide()
                            {
                                return Err(format!("{}: wide integer in a map word", f.name));
                            }
                            if f.locals[*h as usize] != Ty::Obj
                                || f.locals[*present as usize] != Ty::Bool
                            {
                                return Err(format!(
                                    "{}: map operation on mistyped locals",
                                    f.name
                                ));
                            }
                        }
                        Inst::Print { arg, .. } => {
                            if let PrintArg::Obj(src) = arg {
                                l(*src)?;
                                if f.locals[*src as usize] != Ty::Obj {
                                    return Err(format!("{}: printed object is not obj", f.name));
                                }
                            }
                            if let PrintArg::Value { ty, src } = arg {
                                l(*src)?;
                                if f.locals[*src as usize] != *ty
                                    || !(ty.is_int() || ty.is_float() || *ty == Ty::Bool)
                                {
                                    return Err(format!("{}: mistyped print operand", f.name));
                                }
                            }
                        }
                        Inst::Copy { dst, src } => {
                            l(*dst)?;
                            l(*src)?;
                            if f.locals[*dst as usize] != f.locals[*src as usize] {
                                return Err(format!("{}: mistyped copy", f.name));
                            }
                        }
                        Inst::Cast { dst, src, from, to } => {
                            l(*dst)?;
                            l(*src)?;
                            if f.locals[*src as usize] != *from
                                || f.locals[*dst as usize] != *to
                                || !cast_accepts(*from, *to)
                            {
                                return Err(format!("{}: mistyped cast", f.name));
                            }
                        }
                        Inst::Un { dst, src, op, ty } => {
                            l(*dst)?;
                            l(*src)?;
                            if f.locals[*src as usize] != *ty
                                || f.locals[*dst as usize] != *ty
                                || !un_op_accepts(*op, *ty)
                            {
                                return Err(format!("{}: mistyped {op:?}", f.name));
                            }
                        }
                        Inst::Bin {
                            dst,
                            lhs,
                            rhs,
                            op,
                            ty,
                        } => {
                            l(*dst)?;
                            l(*lhs)?;
                            l(*rhs)?;
                            let comparison = matches!(
                                op,
                                BinOp::Eq
                                    | BinOp::Ne
                                    | BinOp::Lt
                                    | BinOp::Le
                                    | BinOp::Gt
                                    | BinOp::Ge
                                    | BinOp::OverflowsAdd
                                    | BinOp::OverflowsSub
                                    | BinOp::OverflowsMul
                            );
                            let rhs_ty = if matches!(op, BinOp::Shl | BinOp::Shr) {
                                Ty::U64
                            } else {
                                *ty
                            };
                            if f.locals[*lhs as usize] != *ty
                                || f.locals[*rhs as usize] != rhs_ty
                                || f.locals[*dst as usize]
                                    != if comparison { Ty::Bool } else { *ty }
                                || !bin_op_accepts(*op, *ty)
                            {
                                return Err(format!("{}: mistyped {op:?}", f.name));
                            }
                        }
                        Inst::StackAddr { dst, slot } => {
                            l(*dst)?;
                            if f.locals[*dst as usize] != Ty::Ptr {
                                return Err(format!(
                                    "{}: stack address destination is not ptr",
                                    f.name
                                ));
                            }
                            if *slot as usize >= f.stack.len() {
                                return Err(format!("{}: stack slot {slot} out of range", f.name));
                            }
                        }
                        Inst::Load { dst, addr, ty, .. } => {
                            l(*dst)?;
                            l(*addr)?;
                            if f.locals[*dst as usize] != *ty || f.locals[*addr as usize] != Ty::Ptr
                            {
                                return Err(format!("{}: mistyped load", f.name));
                            }
                        }
                        Inst::Store { addr, src, ty, .. } => {
                            l(*addr)?;
                            l(*src)?;
                            if f.locals[*src as usize] != *ty || f.locals[*addr as usize] != Ty::Ptr
                            {
                                return Err(format!("{}: mistyped store", f.name));
                            }
                        }
                        Inst::PtrAdd {
                            dst, base, index, ..
                        } => {
                            l(*dst)?;
                            l(*base)?;
                            l(*index)?;
                            if f.locals[*dst as usize] != Ty::Ptr
                                || f.locals[*base as usize] != Ty::Ptr
                                || f.locals[*index as usize] != Ty::U64
                            {
                                return Err(format!("{}: mistyped pointer addition", f.name));
                            }
                        }
                        Inst::Call { dst, func, args } => {
                            if let Some(d) = dst {
                                l(*d)?
                            }
                            for a in args {
                                l(*a)?
                            }
                            let callee = self
                                .functions
                                .get(*func as usize)
                                .ok_or_else(|| format!("{}: func {func} out of range", f.name))?;
                            if callee.params as usize != args.len() {
                                return Err(format!(
                                    "{}: arity mismatch calling {}",
                                    f.name, callee.name
                                ));
                            }
                            for (a, expected) in
                                args.iter().zip(&callee.locals[..callee.params as usize])
                            {
                                if f.locals[*a as usize] != *expected {
                                    return Err(format!(
                                        "{}: mistyped argument calling {}",
                                        f.name, callee.name
                                    ));
                                }
                            }
                            if let Some(d) = dst {
                                if f.locals[*d as usize] != callee.ret {
                                    return Err(format!("{}: mistyped call result", f.name));
                                }
                            }
                        }
                    }
                }
                match &blk.term {
                    Term::Jump(t) => b(*t)?,
                    Term::Branch {
                        cond,
                        then_to,
                        else_to,
                    } => {
                        l(*cond)?;
                        if f.locals[*cond as usize] != Ty::Bool {
                            return Err(format!("{}: non-bool branch condition", f.name));
                        }
                        b(*then_to)?;
                        b(*else_to)?
                    }
                    Term::Return(Some(x)) => {
                        l(*x)?;
                        if f.locals[*x as usize] != f.ret {
                            return Err(format!("{}: mistyped return", f.name));
                        }
                    }
                    Term::TrapLocated { .. } => {}
                    Term::Exit(code) => {
                        l(*code)?;
                        if f.locals[*code as usize] != Ty::I32 {
                            return Err(format!("{}: exit code is not i32", f.name));
                        }
                    }
                    Term::TrapBounds { len, index } => {
                        for x in [*len, *index] {
                            l(x)?;
                            if f.locals[x as usize] != Ty::U64 {
                                return Err(format!(
                                    "{}: bounds trap operand {x} is not u64",
                                    f.name
                                ));
                            }
                        }
                    }
                    // Exhaustive on purpose: a new terminator must state
                    // what it validates (fail-closed).
                    Term::Return(None) => {
                        if f.ret != Ty::Unit {
                            return Err(format!(
                                "{}: unit return from a non-unit function",
                                f.name
                            ));
                        }
                    }
                    Term::Cancel => {
                        if !self.host.as_ref().is_some_and(|h| h.scheduler) {
                            return Err(format!("{}: cancel without a scheduler", f.name));
                        }
                    }
                    Term::Trap(_) | Term::Unreachable => {}
                }
            }
        }
        Ok(())
    }
}

/// Conversion matrix of the source-level `as` operator. Addresses, heap
/// handles and unit never silently become integers (or vice versa).
pub fn cast_accepts(from: Ty, to: Ty) -> bool {
    if from == to {
        return from.is_int() || from.is_float() || from == Ty::Bool;
    }
    match (from, to) {
        (Ty::Bool, t) if t.is_int() => true,
        (t, u) if t.is_int() && u.is_int() => true,
        (t, u) if t.is_int() && u.is_float() => true,
        (t, u) if t.is_float() && u.is_float() => true,
        (t, u) if t.is_float() && u.is_int() => true,
        _ => false,
    }
}

/// Operand types an IR v1.2 unary operation accepts (fail-closed: a backend
/// never sees, say, `Sqrt` on an integer).
pub fn un_op_accepts(op: UnOp, ty: Ty) -> bool {
    match op {
        UnOp::Neg => ty.is_int() || ty.is_float(),
        UnOp::Not => ty.is_int() || ty == Ty::Bool,
        UnOp::Abs => (ty.is_int() && ty.is_signed()) || ty == Ty::F64,
        UnOp::WrappingNeg | UnOp::SaturatingNeg => ty.is_int() && ty.is_signed(),
        UnOp::Sqrt | UnOp::Floor | UnOp::Ceil | UnOp::Round => ty == Ty::F64,
        UnOp::Sin | UnOp::Cos | UnOp::Tan | UnOp::Exp | UnOp::Ln | UnOp::Log10 => ty == Ty::F64,
    }
}

/// Operand types the IR v1.2 integer-only binary operations accept; the
/// v1/v1.1 operations are unchanged (checked by the lowering).
pub fn bin_op_accepts(op: BinOp, ty: Ty) -> bool {
    use BinOp::*;
    if matches!(ty, Ty::Handle(_)) {
        return false;
    }
    match op {
        WrappingAdd | WrappingSub | WrappingMul | SaturatingAdd | SaturatingSub | SaturatingMul
        | OverflowsAdd | OverflowsSub | OverflowsMul => ty.is_int(),
        MathMin | MathMax | Pow => ty == Ty::F64,
        _ => true,
    }
}

#[cfg(test)]
mod heap_op_tests {
    use super::HeapOp;

    /// `HeapOp::ALL` is complete and in declaration order: the native
    /// backend decodes `op as u32` by indexing it (`rv_heap`), below 64.
    #[test]
    fn all_lists_every_heap_op_in_order() {
        for (i, op) in HeapOp::ALL.iter().enumerate() {
            assert_eq!(*op as usize, i, "{op:?}");
        }
        assert_eq!(HeapOp::VecRemove as usize + 1, HeapOp::ALL.len());
        assert!(HeapOp::ALL.len() < 64);
    }
}
