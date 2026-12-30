//! Native development backend of Ravum (gate T15, ADR-018): compiles IR v1
//! (`ravum-lang-ir`) to machine code **in process** with Cranelift, without
//! `rustc` or a linker.
//!
//! # Semantics
//!
//! The backend implements exactly the IR v1 semantics, including every trap
//! condition and message (EXPR-3.1 to 3.5). Overflow checks are emitted
//! explicitly (no reliance on target flags). Traps do not unwind: every
//! compiled function receives a hidden pointer to a [`Ctx`]; a trap stores its
//! code there and returns, and every call site checks the code and returns
//! too. A call-depth counter and a back-edge fuel counter make stack overflow
//! and endless loops reported outcomes instead of crashes or hangs.
//!
//! # `unsafe`
//!
//! The crate is `#![deny(unsafe_code)]`. The only exception is the
//! [`exec`] module, which turns a finalized code pointer into a callable
//! function and hosts the `io::print*` callback: see its safety arguments.

#![deny(unsafe_code)]

mod cost;
pub mod hot;
pub mod replay;
mod stops;

use std::collections::BTreeMap;

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{types, AbiParam, InstBuilder, MemFlags, Type, Value};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, FuncId, Linkage, Module as _};
use ravum_lang_ir::interp::{range, RunOutcome, Val};
use ravum_lang_ir::ir::{BinOp, Const, Inst, Module, PrintArg, Stream, Term, Ty, UiOp, UnOp};
use ravum_lang_ir::scheduler::{Refusal, Relay};
use std::sync::mpsc::{Receiver, Sender};
use stops::Stops;

/// Runtime context shared by all compiled functions of one run.
#[repr(C)]
#[derive(Debug)]
pub struct Ctx {
    /// 0 = running; 1 = call depth limit; 2 = fuel exhausted; >= 3 = trap
    /// message index + 3.
    pub code: u32,
    pub depth: u32,
    /// Remaining loop back-edges.
    pub fuel: u64,
    /// Address of the call table (`[usize]`, one code address per slot).
    /// Every call goes through it: this indirection is what lets the hot-swap
    /// engine replace a single function (T16).
    pub table: usize,
    /// Address of the run's [`exec::OutputSink`] (`io::print*`, IR v1.2), or
    /// 0 when the entry may not print (real-time entries: refused statically
    /// by the hot-swap engine; a print reaching a 0 sink writes nothing).
    pub out: usize,
    /// Second result of a host call (`VecPop`'s presence flag), and the
    /// length of an out-of-bounds vector access.
    pub scratch: u64,
    /// The index of an out-of-bounds vector access.
    pub scratch2: u64,
    /// Lowest stack address compiled code may grow to (set by `exec::call*`
    /// to the caller's stack pointer minus [`STACK_BUDGET`]): a deeper call
    /// traps like the depth limit instead of overflowing the native stack.
    pub stack_floor: usize,
    /// Stack bytes compiled code may use below the caller (0 = the default
    /// [`STACK_BUDGET`]); read by `exec::call*` only, never by compiled code.
    pub stack_budget: usize,
    /// IR v1.25: which fiber of the run this context belongs to (0 = the
    /// entry). Never read by compiled code.
    pub fiber: u64,
    /// Next free address of this fiber's root area (offset 72), and its end
    /// (offset 80). A function that may hold heap handles keeps its stack
    /// slots and a copy of its word locals there, where the heap collection
    /// reads them (RFC-IR-HEAP-RECLAIM). Both 0 before `OutputSink::attach`:
    /// such a function then stops like the depth limit.
    pub roots_top: usize,
    pub roots_end: usize,
    /// Stop code naming the operation (see `stops`) of a panic whose own code
    /// does not: set with that code, meaningless otherwise (offset 88).
    pub site: u32,
}

const ROOTS_TOP: i32 = 72;
const ROOTS_END: i32 = 80;
const SITE: i32 = 88;
/// Size of a fiber's root area, in 16-byte units (2 MiB, touched pages only).
const ROOT_UNITS: usize = 1 << 17;

/// The part of a function's frame the collector reads.
struct Rooted {
    /// Address of the frame in the root area.
    frame: Value,
    size: i64,
    /// Offset of each IR stack slot.
    slots: Vec<i64>,
    /// (local, offset) of each local that may hold a handle.
    spills: Vec<(u32, i32)>,
}

/// Whether a function of this shape can hold a heap handle. It must not
/// depend on the rest of the module: a hot swap recompiles only some
/// functions, and a later callee may hand a handle to an unchanged caller.
fn may_hold_handles(f: &ravum_lang_ir::ir::Function) -> bool {
    !f.stack.is_empty() || f.locals.contains(&Ty::Obj)
}

/// A local that may carry a handle word: aggregate and container leaves are
/// also moved through 64-bit integer locals.
fn is_word(t: Ty) -> bool {
    matches!(t, Ty::Obj | Ty::I64 | Ty::U64 | Ty::Isize | Ty::Usize)
}

pub const MAX_DEPTH: u32 = 512;
/// Native stack compiled code may use below its caller (bytes). The calling
/// thread needs this much free stack plus its own usage: Rust threads get
/// 2 MiB by default.
pub const STACK_BUDGET: usize = 1 << 20;
pub const DEFAULT_FUEL: u64 = 1_000_000_000;

const CODE_DEPTH: u32 = 1;
const CODE_FUEL: u32 = 2;
/// Internal to the host trampoline; never returned to generated code.
const CODE_IO_PENDING: u32 = u32::MAX - 10;
pub(crate) const CODE_TRAP0: u32 = 3;
/// Heap faults (IR v1.3), decoded by `call_nullary`; never trap messages.
pub(crate) const CODE_HEAP_LIMIT: u32 = u32::MAX;
pub(crate) const CODE_BAD_HANDLE: u32 = u32::MAX - 1;
pub(crate) const CODE_NO_HEAP: u32 = u32::MAX - 2;
/// `index out of bounds: the len is {scratch} but the index is {scratch2}`.
pub(crate) const CODE_VEC_OOB: u32 = u32::MAX - 3;
/// IR v1.8: a heap panic with a fixed text, `HEAP_PANICS[scratch]`
/// (STD-21.9).
pub(crate) const CODE_HEAP_PANIC: u32 = u32::MAX - 4;
/// IR v1.14: a UI queue error; `scratch` is its stable numeric code.
pub(crate) const CODE_UI_PANIC: u32 = u32::MAX - 5;
/// IR v1.20: the host broke its own table (wrong result kind), or a run
/// without a host reached a host operation.
pub(crate) const CODE_HOST_FAULT: u32 = u32::MAX - 6;
/// IR v1.22: `process::exit`; the code is in `scratch`.
pub(crate) const CODE_EXIT: u32 = u32::MAX - 7;
/// IR v1.25: this fiber did not get its turn back; the run ended elsewhere
/// and nothing of it may be touched any more.
pub(crate) const CODE_RELAY: u32 = u32::MAX - 8;
/// IR v1.26: `task::spawn` with no running `block_on`.
pub(crate) const CODE_SPAWN_OUTSIDE: u32 = u32::MAX - 9;
/// Native stack of a fiber: [`STACK_BUDGET`] for compiled code and as much
/// for the host functions below it. Reserved; only touched pages are used.
const FIBER_STACK: usize = 2 * STACK_BUDGET;
pub(crate) const HEAP_PANICS: [&str; 2] = ["too many arenas in this run", "arena is full"];

/// A compiled IR module, ready to run.
pub struct Compiled {
    // Owns the machine code the table points to.
    _module: JITModule,
    table: Box<[usize]>,
    /// C-friendly `(*mut Ctx) -> u64` adapters for nullary wide returns.
    host_table: Box<[usize]>,
    ir: Module,
    messages: Vec<String>,
    lines: stops::StopLines,
}

/// Why compilation failed.
#[derive(Debug)]
pub enum JitError {
    Invalid(String),
    Codegen(String),
}

impl std::fmt::Display for JitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JitError::Invalid(s) => write!(f, "invalid IR: {s}"),
            JitError::Codegen(s) => write!(f, "code generation failed: {s}"),
        }
    }
}

fn cl_ty(t: Ty) -> Type {
    match t {
        Ty::I8 | Ty::U8 | Ty::Bool | Ty::Unit => types::I8,
        Ty::I16 | Ty::U16 => types::I16,
        Ty::I32 | Ty::U32 => types::I32,
        Ty::I64 | Ty::U64 | Ty::Isize | Ty::Usize | Ty::Ptr | Ty::Obj => types::I64,
        Ty::Handle(_) => types::I64,
        Ty::I128 | Ty::U128 => types::I128,
        Ty::F32 => types::F32,
        Ty::F64 => types::F64,
    }
}

extern "C" fn rv_fmod(a: f64, b: f64) -> f64 {
    a % b
}

extern "C" fn rv_fmodf(a: f32, b: f32) -> f32 {
    a % b
}

/// IR v1.21 (D5): every libm operation, through the interpreter's own
/// evaluation so that the two engines agree bit for bit. Pure: no
/// allocation, no lock (callable from a real-time entry, INV-05).
extern "C" fn rv_libm(code: i32, a: f64, b: f64) -> f64 {
    ravum_lang_ir::ir::libm_eval(code, a, b)
}

/// A fresh JIT module with the development-backend settings.
///
/// `real_time` selects the slower but much better register allocator: with
/// `single_pass` each fuel unit costs about twice as many cycles, and a
/// spinning edit can then overrun an audio block on a down-clocked core.
pub(crate) fn new_jit_module(real_time: bool) -> Result<JITModule, JitError> {
    let regalloc = if real_time {
        "backtracking"
    } else {
        "single_pass"
    };
    // Development backend: compile fast; the release path stays on rustc/LLVM.
    // The IR is validated above (`Module::validate`) and the differential
    // tests run debug builds with Cranelift's verifier on, so release builds
    // skip the per-function verifier.
    let mut flags = settings::builder();
    let verifier = if cfg!(debug_assertions) {
        "true"
    } else {
        "false"
    };
    for (k, v) in [
        ("opt_level", "none"),
        ("regalloc_algorithm", regalloc),
        ("enable_verifier", verifier),
        // IR v1.10 carries i128/u128 in signatures. Cranelift refuses
        // otherwise (panic, not JitError); this is the LLVM-compatible pair
        // of 64-bit registers/stack slots on SysV and Windows x64.
        ("enable_llvm_abi_extensions", "true"),
        // A frame larger than a guard page (4 KiB on x86-64, 16 KiB on
        // Apple arm64) must touch each page in order, or it can jump past
        // the OS guard page: an access violation on Windows, SIGBUS on
        // macOS, instead of the stack guard's trap. Inline probes need no
        // runtime symbol. Linux maps a thread's whole stack up front, which
        // is why the missing probe only showed on the other two.
        ("enable_probestack", "true"),
        ("probestack_strategy", "inline"),
    ] {
        flags
            .set(k, v)
            .map_err(|e| JitError::Codegen(format!("{k}={v}: {e}")))?;
    }
    let isa = cranelift_native::builder()
        .map_err(|e| JitError::Codegen(e.to_string()))?
        .finish(settings::Flags::new(flags))
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    let mut jb = JITBuilder::with_isa(isa, default_libcall_names());
    jb.symbol("rv_fmod", rv_fmod as *const u8);
    jb.symbol("rv_fmodf", rv_fmodf as *const u8);
    jb.symbol("rv_libm", rv_libm as *const u8);
    jb.symbol("rv_host_call", exec::rv_host_call as *const u8);
    jb.symbol("rv_print", exec::rv_print as *const u8);
    jb.symbol("rv_print128", exec::rv_print128 as *const u8);
    jb.symbol("rv_heap", exec::rv_heap as *const u8);
    jb.symbol("rv_spawn", exec::rv_spawn as *const u8);
    jb.symbol("rv_task", exec::rv_task as *const u8);
    jb.symbol("rv_timeout", exec::rv_timeout as *const u8);
    jb.symbol("rv_task_spawn", exec::rv_task_spawn as *const u8);
    jb.symbol("rv_join", exec::rv_join as *const u8);
    jb.symbol("rv_i128_divrem", exec::rv_i128_divrem as *const u8);
    jb.symbol("rv_i128_mul", exec::rv_i128_mul as *const u8);
    jb.symbol("rv_i128_from_float", exec::rv_i128_from_float as *const u8);
    jb.symbol("rv_i128_to_f32", exec::rv_i128_to_f32 as *const u8);
    jb.symbol("rv_i128_to_f64", exec::rv_i128_to_f64 as *const u8);
    Ok(JITModule::new(jb))
}

/// IR v1.20: the hot-swap engine has no host yet (its entries run without
/// one): it refuses a module with host operations by name.
pub fn refuse_host_ops(ir: &Module) -> Result<(), String> {
    for f in &ir.functions {
        for b in &f.blocks {
            for i in &b.insts {
                if let Inst::HostOpCall { op, .. } = i {
                    let name = ir
                        .host
                        .as_ref()
                        .and_then(|t| t.ops.get(*op as usize))
                        .map(|o| o.name.as_str())
                        .unwrap_or("?");
                    return Err(format!(
                        "host operations are not supported by the JIT yet: `{name}` (in `{}`)",
                        f.name
                    ));
                }
            }
        }
    }
    Ok(())
}

/// IR v1.25: the first function that starts or joins a thread.
pub(crate) fn first_thread_use(ir: &Module) -> Option<&str> {
    let thread = |i: &Inst| {
        matches!(
            i,
            Inst::Spawn { .. }
                | Inst::Join { .. }
                | Inst::TaskEnter
                | Inst::TimeoutEnter { .. }
                | Inst::TimeoutLeave { .. }
                | Inst::Cancelled { .. }
                | Inst::TaskSpawn { .. }
                | Inst::TaskYield
                | Inst::TaskLeave
        )
    };
    let mut fs = ir.functions.iter();
    fs.find(|f| f.blocks.iter().any(|b| b.insts.iter().any(thread)))
        .map(|f| f.name.as_str())
}

/// Compile every function of `ir`.
pub fn compile(ir: &Module) -> Result<Compiled, JitError> {
    ir.validate().map_err(JitError::Invalid)?;
    let mut module = new_jit_module(false)?;
    let all: Vec<usize> = (0..ir.functions.len()).collect();
    let slots: Vec<u32> = (0..ir.functions.len() as u32).collect();
    let mut stops = Stops::default();
    let (ids, wide_host, _) = compile_funcs(&mut module, ir, &all, &slots, &mut stops, true)?;
    let table: Box<[usize]> = ids
        .iter()
        .map(|(_, id)| module.get_finalized_function(*id) as usize)
        .collect();
    let mut host_table = vec![0usize; ir.functions.len()].into_boxed_slice();
    for (i, id) in wide_host {
        host_table[i] = module.get_finalized_function(id) as usize;
    }
    Ok(Compiled {
        _module: module,
        table,
        host_table,
        ir: ir.clone(),
        lines: stops.lines(ir, &slots),
        messages: stops.texts,
    })
}

fn signature_of(
    module: &JITModule,
    f: &ravum_lang_ir::ir::Function,
) -> cranelift_codegen::ir::Signature {
    let ptr = module.target_config().pointer_type();
    let mut sig = module.make_signature();
    for p in &f.locals[..f.params as usize] {
        sig.params.push(AbiParam::new(cl_ty(*p)));
    }
    sig.params.push(AbiParam::new(ptr));
    sig.returns.push(AbiParam::new(cl_ty(f.ret)));
    sig
}

type FuncIds = Vec<(usize, FuncId)>;
/// Function ids, wide host adapters, and each function's stack frame bytes.
type Compiled3 = (FuncIds, FuncIds, Vec<(usize, u32)>);

/// Compile the functions `which` (IR indices) of `ir` into `module` and
/// finalize it. A call to IR function `k` goes through table slot
/// `slot_of[k]`. Trap messages are interned in `stops` (shared across
/// modules so codes stay stable across hot swaps). The second list contains
/// C-friendly adapters for nullary wide returns.
pub(crate) fn compile_funcs(
    module: &mut JITModule,
    ir: &Module,
    which: &[usize],
    slot_of: &[u32],
    stops: &mut Stops,
    // `false` for real-time code, which may not use the heap.
    collects: bool,
) -> Result<Compiled3, JitError> {
    let mut frames = Vec::new();
    let mut funcs = Vec::new();
    for &i in which {
        let f = &ir.functions[i];
        let sig = signature_of(module, f);
        let id = module
            .declare_function(&format!("rv_f{i}"), Linkage::Local, &sig)
            .map_err(|e| JitError::Codegen(e.to_string()))?;
        funcs.push((i, id));
    }
    let mut fmod_sig = module.make_signature();
    fmod_sig.params.push(AbiParam::new(types::F64));
    fmod_sig.params.push(AbiParam::new(types::F64));
    fmod_sig.returns.push(AbiParam::new(types::F64));
    let fmod = module
        .declare_function("rv_fmod", Linkage::Import, &fmod_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    let mut fmodf_sig = module.make_signature();
    fmodf_sig.params.push(AbiParam::new(types::F32));
    fmodf_sig.params.push(AbiParam::new(types::F32));
    fmodf_sig.returns.push(AbiParam::new(types::F32));
    let fmodf = module
        .declare_function("rv_fmodf", Linkage::Import, &fmodf_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;

    let mut libm_sig = module.make_signature();
    libm_sig.params.push(AbiParam::new(types::I32));
    libm_sig.params.push(AbiParam::new(types::F64));
    libm_sig.params.push(AbiParam::new(types::F64));
    libm_sig.returns.push(AbiParam::new(types::F64));
    let libm = module
        .declare_function("rv_libm", Linkage::Import, &libm_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;

    let ptr_ty = module.target_config().pointer_type();
    let mut host_call_sig = module.make_signature();
    for t in [ptr_ty, types::I32, ptr_ty, types::I32] {
        host_call_sig.params.push(AbiParam::new(t));
    }
    host_call_sig.returns.push(AbiParam::new(types::I64));
    let host_call = module
        .declare_function("rv_host_call", Linkage::Import, &host_call_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    let mut spawn_sig = module.make_signature();
    for t in [ptr_ty, ptr_ty, ptr_ty, types::I32] {
        spawn_sig.params.push(AbiParam::new(t));
    }
    spawn_sig.returns.push(AbiParam::new(types::I64));
    let spawn = module
        .declare_function("rv_spawn", Linkage::Import, &spawn_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    let mut join_sig = module.make_signature();
    for t in [ptr_ty, types::I64, ptr_ty] {
        join_sig.params.push(AbiParam::new(t));
    }
    join_sig.returns.push(AbiParam::new(types::I64));
    let join = module
        .declare_function("rv_join", Linkage::Import, &join_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    let mut task_sig = module.make_signature();
    for t in [ptr_ty, types::I32] {
        task_sig.params.push(AbiParam::new(t));
    }
    let task = module
        .declare_function("rv_task", Linkage::Import, &task_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    let mut timeout_sig = module.make_signature();
    for t in [ptr_ty, types::I32, types::I64] {
        timeout_sig.params.push(AbiParam::new(t));
    }
    timeout_sig.returns.push(AbiParam::new(types::I64));
    let timeout = module
        .declare_function("rv_timeout", Linkage::Import, &timeout_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    let mut task_spawn_sig = module.make_signature();
    for t in [ptr_ty, ptr_ty, ptr_ty, types::I32] {
        task_spawn_sig.params.push(AbiParam::new(t));
    }
    let task_spawn = module
        .declare_function("rv_task_spawn", Linkage::Import, &task_spawn_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    // `(words: *const u64, *mut Ctx) -> u64` adapters of spawned functions.
    let mut fiber_entries: BTreeMap<u32, FuncId> = BTreeMap::new();
    for &i in which {
        for inst in ir.functions[i].blocks.iter().flat_map(|b| &b.insts) {
            let (Inst::Spawn { func, .. } | Inst::TaskSpawn { func, .. }) = inst else {
                continue;
            };
            if fiber_entries.contains_key(func) {
                continue;
            }
            let mut sig = module.make_signature();
            sig.params.push(AbiParam::new(ptr_ty));
            sig.params.push(AbiParam::new(ptr_ty));
            sig.returns.push(AbiParam::new(types::I64));
            let id = module
                .declare_function(&format!("rv_fiber_f{func}"), Linkage::Local, &sig)
                .map_err(|e| JitError::Codegen(e.to_string()))?;
            fiber_entries.insert(*func, id);
        }
    }
    let mut print_sig = module.make_signature();
    for t in [ptr_ty, types::I32, types::I32, types::I64] {
        print_sig.params.push(AbiParam::new(t));
    }
    let print = module
        .declare_function("rv_print", Linkage::Import, &print_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    let mut heap_sig = module.make_signature();
    for t in [
        ptr_ty,
        types::I32,
        types::I64,
        types::I64,
        types::I64,
        types::I32,
    ] {
        heap_sig.params.push(AbiParam::new(t));
    }
    heap_sig.returns.push(AbiParam::new(types::I64));
    let heap = module
        .declare_function("rv_heap", Linkage::Import, &heap_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    let mut print128_sig = module.make_signature();
    for t in [ptr_ty, types::I32, types::I32, types::I64, types::I64] {
        print128_sig.params.push(AbiParam::new(t));
    }
    let print128 = module
        .declare_function("rv_print128", Linkage::Import, &print128_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    let mut divrem_sig = module.make_signature();
    for t in [
        ptr_ty,
        types::I32,
        types::I64,
        types::I64,
        types::I64,
        types::I64,
    ] {
        divrem_sig.params.push(AbiParam::new(t));
    }
    divrem_sig.returns.push(AbiParam::new(types::I64));
    let divrem = module
        .declare_function("rv_i128_divrem", Linkage::Import, &divrem_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    let mut wide_mul_sig = module.make_signature();
    for t in [
        ptr_ty,
        types::I32,
        types::I64,
        types::I64,
        types::I64,
        types::I64,
    ] {
        wide_mul_sig.params.push(AbiParam::new(t));
    }
    wide_mul_sig.returns.push(AbiParam::new(types::I64));
    let wide_mul = module
        .declare_function("rv_i128_mul", Linkage::Import, &wide_mul_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    let mut from_float_sig = module.make_signature();
    from_float_sig.params.push(AbiParam::new(ptr_ty));
    from_float_sig.params.push(AbiParam::new(types::I32));
    from_float_sig.params.push(AbiParam::new(types::F64));
    from_float_sig.returns.push(AbiParam::new(types::I64));
    let from_float = module
        .declare_function("rv_i128_from_float", Linkage::Import, &from_float_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    let mut to_f32_sig = module.make_signature();
    to_f32_sig.params.push(AbiParam::new(types::I64));
    to_f32_sig.params.push(AbiParam::new(types::I64));
    to_f32_sig.params.push(AbiParam::new(types::I32));
    to_f32_sig.returns.push(AbiParam::new(types::F32));
    let to_f32 = module
        .declare_function("rv_i128_to_f32", Linkage::Import, &to_f32_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    let mut to_f64_sig = module.make_signature();
    to_f64_sig.params.push(AbiParam::new(types::I64));
    to_f64_sig.params.push(AbiParam::new(types::I64));
    to_f64_sig.params.push(AbiParam::new(types::I32));
    to_f64_sig.returns.push(AbiParam::new(types::F64));
    let to_f64 = module
        .declare_function("rv_i128_to_f64", Linkage::Import, &to_f64_sig)
        .map_err(|e| JitError::Codegen(e.to_string()))?;

    let mut fctx = FunctionBuilderContext::new();
    let mut ctx: Context = module.make_context();
    for &(i, fid) in &funcs {
        let f = &ir.functions[i];
        ctx.func.signature = module
            .declarations()
            .get_function_decl(fid)
            .signature
            .clone();
        {
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
            // Import only the callees this function uses: importing every
            // function into every function is quadratic in the module size.
            let mut callee_refs: BTreeMap<u32, (cranelift_codegen::ir::SigRef, u32)> =
                BTreeMap::new();
            for blk in &f.blocks {
                for inst in &blk.insts {
                    if let Inst::Call { func, .. } = inst {
                        if !callee_refs.contains_key(func) {
                            let sig = signature_of(module, &ir.functions[*func as usize]);
                            let sref = b.import_signature(sig);
                            callee_refs.insert(*func, (sref, slot_of[*func as usize]));
                        }
                    }
                }
            }
            let fmod_ref = module.declare_func_in_func(fmod, b.func);
            let fmodf_ref = module.declare_func_in_func(fmodf, b.func);
            let print_ref = module.declare_func_in_func(print, b.func);
            let print128_ref = module.declare_func_in_func(print128, b.func);
            let heap_ref = module.declare_func_in_func(heap, b.func);
            let divrem_ref = module.declare_func_in_func(divrem, b.func);
            let wide_mul_ref = module.declare_func_in_func(wide_mul, b.func);
            let libm_ref = module.declare_func_in_func(libm, b.func);
            let host_call_ref = module.declare_func_in_func(host_call, b.func);
            let spawn_ref = module.declare_func_in_func(spawn, b.func);
            let join_ref = module.declare_func_in_func(join, b.func);
            let task_ref = module.declare_func_in_func(task, b.func);
            let timeout_ref = module.declare_func_in_func(timeout, b.func);
            let task_spawn_ref = module.declare_func_in_func(task_spawn, b.func);
            let mut fiber_refs = BTreeMap::new();
            for inst in f.blocks.iter().flat_map(|b| &b.insts) {
                if let Inst::Spawn { func, .. } | Inst::TaskSpawn { func, .. } = inst {
                    fiber_refs.entry(*func).or_insert_with(|| {
                        let r = module.declare_func_in_func(fiber_entries[func], b.func);
                        // Its address is taken as 64 bits: two JIT allocations
                        // may lie more than 2 GiB apart, which a colocated
                        // (32-bit relative) reference cannot express (panic).
                        b.func.dfg.ext_funcs[r].colocated = false;
                        r
                    });
                }
            }
            let from_float_ref = module.declare_func_in_func(from_float, b.func);
            let to_f32_ref = module.declare_func_in_func(to_f32, b.func);
            let to_f64_ref = module.declare_func_in_func(to_f64, b.func);
            let blocks: Vec<_> = f.blocks.iter().map(|_| b.create_block()).collect();
            let vars: Vec<Variable> = f
                .locals
                .iter()
                .enumerate()
                .map(|(k, t)| {
                    let v = Variable::from_u32(k as u32);
                    b.declare_var(v, cl_ty(*t));
                    v
                })
                .collect();
            let rooted = collects && may_hold_handles(f);
            let stack_slots: Vec<_> = f
                .stack
                .iter()
                .filter(|_| !rooted)
                .map(|s| {
                    let shift = s.align.max(1).trailing_zeros() as u8;
                    b.create_sized_stack_slot(cranelift_codegen::ir::StackSlotData::new(
                        cranelift_codegen::ir::StackSlotKind::ExplicitSlot,
                        s.size,
                        shift,
                    ))
                })
                .collect();
            let entry = b.create_block();
            b.append_block_params_for_function_params(entry);
            b.switch_to_block(entry);
            let params = b.block_params(entry).to_vec();
            let ctxp = *params.last().unwrap();
            for (k, t) in f.locals.iter().enumerate() {
                let init = if k < f.params as usize {
                    params[k]
                } else {
                    zero(&mut b, *t)
                };
                b.def_var(vars[k], init);
            }
            let mut g = Gen {
                b,
                vars,
                ctxp,
                ret: f.ret,
                stops: &mut *stops,
                slot: slot_of[i],
                lines: &f.lines,
                site: None,
                stop: None,
                stack_slots,
                rooted: None,
                local_tys: f.locals.clone(),
                wide_mul: wide_mul_ref,
                divrem: divrem_ref,
                libm: libm_ref,
                host_call: host_call_ref,
                spawn: spawn_ref,
                join: join_ref,
                task: task_ref,
                timeout: timeout_ref,
                task_spawn: task_spawn_ref,
                fiber_refs,
            };
            // First, so that every exit releases what it reserved.
            if rooted {
                g.enter_frame(f);
            }
            // Depth check on entry.
            let depth = g.b.ins().load(types::I32, MemFlags::trusted(), ctxp, 4);
            let over =
                g.b.ins()
                    .icmp_imm(IntCC::UnsignedGreaterThanOrEqual, depth, MAX_DEPTH as i64);
            g.trap_if(over, CODE_DEPTH);
            // Stack guard: below `stack_floor`, trap like the depth limit.
            let sp = g.b.ins().get_stack_pointer(types::I64);
            let floor = g.b.ins().load(types::I64, MemFlags::trusted(), ctxp, 48);
            let low = g.b.ins().icmp(IntCC::UnsignedLessThan, sp, floor);
            g.trap_if(low, CODE_DEPTH);
            let d1 = g.b.ins().iadd_imm(depth, 1);
            g.b.ins().store(MemFlags::trusted(), d1, ctxp, 4);
            // Fuel on entry too: a call tree without loops (recursion) is
            // bounded by the fuel, not only by the depth (T16 RT budget).
            // Real-time code is charged by size (DEC-1225-10).
            let fuel = if collects {
                cost::FuelCost::unit(f)
            } else {
                cost::FuelCost::weighted(f)
            };
            g.burn_fuel(fuel.entry);
            g.b.ins().jump(blocks[0], &[]);

            for (bi, blk) in f.blocks.iter().enumerate() {
                g.b.switch_to_block(blocks[bi]);
                for (n, inst) in blk.insts.iter().enumerate() {
                    g.enter(bi, n as u32);
                    g.inst(
                        inst,
                        &callee_refs,
                        [
                            fmod_ref,
                            fmodf_ref,
                            print_ref,
                            print128_ref,
                            heap_ref,
                            divrem_ref,
                            from_float_ref,
                            to_f32_ref,
                            to_f64_ref,
                            wide_mul_ref,
                        ],
                        &ir.functions,
                    );
                }
                g.enter(bi, ravum_lang_ir::lines::TERM);
                match &blk.term {
                    Term::Jump(t) => {
                        if let Some(units) = fuel.at_end_of(bi) {
                            g.burn_fuel(units);
                        }
                        g.b.ins().jump(blocks[*t as usize], &[]);
                    }
                    Term::Branch {
                        cond,
                        then_to,
                        else_to,
                    } => {
                        if let Some(units) = fuel.at_end_of(bi) {
                            g.burn_fuel(units);
                        }
                        let c = g.b.use_var(g.vars[*cond as usize]);
                        g.b.ins().brif(
                            c,
                            blocks[*then_to as usize],
                            &[],
                            blocks[*else_to as usize],
                            &[],
                        );
                    }
                    Term::Return(v) => {
                        let val = match v {
                            Some(x) => g.b.use_var(g.vars[*x as usize]),
                            None => g.b.ins().iconst(types::I8, 0),
                        };
                        g.leave();
                        g.b.ins().return_(&[val]);
                    }
                    Term::Trap(m) => {
                        let code = g.msg(m);
                        g.set_code_and_return(code);
                    }
                    Term::TrapLocated {
                        kind,
                        file,
                        line,
                        col,
                    } => {
                        // UI-D29: the message comes from the IR data, not
                        // from this backend's locations, so every engine
                        // prints the same text.
                        let m = Term::located_message(*kind, file, *line, *col);
                        let code = g.msg(&m);
                        g.set_code_and_return(code);
                    }
                    Term::Exit(code) => {
                        let c = g.get(*code);
                        let w = g.b.ins().uextend(types::I64, c);
                        g.b.ins().store(MemFlags::trusted(), w, g.ctxp, 32);
                        g.set_code_and_return(CODE_EXIT);
                    }
                    Term::TrapBounds { len, index } => {
                        let (l, i) = (g.get(*len), g.get(*index));
                        g.b.ins().store(MemFlags::trusted(), l, g.ctxp, 32);
                        g.b.ins().store(MemFlags::trusted(), i, g.ctxp, 40);
                        g.store_site();
                        g.set_code_and_return(CODE_VEC_OOB);
                    }
                    Term::Cancel => {
                        g.leave();
                        let z = zero(&mut g.b, g.ret);
                        g.b.ins().return_(&[z]);
                    }
                    Term::Unreachable => {
                        // Dead blocks the lowering left behind; behave like a
                        // fault rather than executing anything.
                        g.set_code_and_return(CODE_DEPTH);
                    }
                }
            }
            g.finish_stop();
            g.b.seal_all_blocks();
            g.b.finalize();
        }
        module
            .define_function(fid, &mut ctx)
            .map_err(|e| JitError::Codegen(format!("{}: {e:?}", f.name)))?;
        let code = ctx
            .compiled_code()
            .ok_or_else(|| JitError::Codegen(format!("{}: no compiled code to measure", f.name)))?;
        frames.push((i, code.frame_size));
        module.clear_context(&mut ctx);
    }
    // Host-callable adapters for nullary wide returns. Internal calls keep the
    // native I128 pair ABI, but Rust/JIT host boundaries exchange only u64.
    // The adapter calls through the table, so hot-swapped functions are used.
    let mut wide_host = Vec::new();
    for &(i, _) in &funcs {
        let f = &ir.functions[i];
        if f.params != 0 || !f.ret.is_wide() {
            continue;
        }
        let mut sig = module.make_signature();
        sig.params.push(AbiParam::new(ptr_ty));
        sig.returns.push(AbiParam::new(types::I64));
        let id = module
            .declare_function(&format!("rv_host_wide_f{i}"), Linkage::Local, &sig)
            .map_err(|e| JitError::Codegen(e.to_string()))?;
        ctx.func.signature = module
            .declarations()
            .get_function_decl(id)
            .signature
            .clone();
        {
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
            let entry = b.create_block();
            b.append_block_param(entry, ptr_ty);
            b.switch_to_block(entry);
            let ctxp = b.block_params(entry)[0];
            let table = b.ins().load(types::I64, MemFlags::trusted(), ctxp, 16);
            let addr = b.ins().load(
                types::I64,
                MemFlags::trusted(),
                table,
                (slot_of[i] as i32) * 8,
            );
            let original = b.import_signature(signature_of(module, f));
            let call = b.ins().call_indirect(original, addr, &[ctxp]);
            let result = b.inst_results(call)[0];
            let (lo, hi) = b.ins().isplit(result);
            b.ins().store(MemFlags::trusted(), hi, ctxp, 32);
            b.ins().return_(&[lo]);
            b.seal_all_blocks();
            b.finalize();
        }
        module
            .define_function(id, &mut ctx)
            .map_err(|e| JitError::Codegen(format!("{} host adapter: {e:?}", f.name)))?;
        module.clear_context(&mut ctx);
        wide_host.push((i, id));
    }
    for (&k, &id) in &fiber_entries {
        let f = &ir.functions[k as usize];
        ctx.func.signature = module
            .declarations()
            .get_function_decl(id)
            .signature
            .clone();
        {
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
            let entry = b.create_block();
            b.append_block_params_for_function_params(entry);
            b.switch_to_block(entry);
            let (words, ctxp) = (b.block_params(entry)[0], b.block_params(entry)[1]);
            let mut offset = 0;
            let mut word = |b: &mut FunctionBuilder| {
                let w = b.ins().load(types::I64, MemFlags::trusted(), words, offset);
                offset += 8;
                w
            };
            let mut args = Vec::new();
            for &t in &f.locals[..f.params as usize] {
                let lo = word(&mut b);
                args.push(if t.is_wide() {
                    let hi = word(&mut b);
                    b.ins().iconcat(lo, hi)
                } else {
                    from_word(&mut b, t, lo)
                });
            }
            args.push(ctxp);
            let table = b.ins().load(types::I64, MemFlags::trusted(), ctxp, 16);
            let slot = (slot_of[k as usize] as i32) * 8;
            let addr = b.ins().load(types::I64, MemFlags::trusted(), table, slot);
            let callee = b.import_signature(signature_of(module, f));
            let call = b.ins().call_indirect(callee, addr, &args);
            let r = b.inst_results(call)[0];
            let lo = match f.ret {
                t if t.is_wide() => {
                    // A stop left its own words in `scratch`.
                    let (lo, hi) = b.ins().isplit(r);
                    let (done, end) = (b.create_block(), b.create_block());
                    let code = b.ins().load(types::I32, MemFlags::trusted(), ctxp, 0);
                    b.ins().brif(code, end, &[], done, &[]);
                    b.switch_to_block(done);
                    b.ins().store(MemFlags::trusted(), hi, ctxp, 32);
                    b.ins().jump(end, &[]);
                    b.switch_to_block(end);
                    lo
                }
                Ty::F64 => b.ins().bitcast(types::I64, MemFlags::new(), r),
                Ty::F32 => {
                    let n = b.ins().bitcast(types::I32, MemFlags::new(), r);
                    b.ins().uextend(types::I64, n)
                }
                t if cl_ty(t) == types::I64 => r,
                t if t.is_signed() => b.ins().sextend(types::I64, r),
                _ => b.ins().uextend(types::I64, r),
            };
            b.ins().return_(&[lo]);
            b.seal_all_blocks();
            b.finalize();
        }
        module
            .define_function(id, &mut ctx)
            .map_err(|e| JitError::Codegen(format!("{} fiber entry: {e:?}", f.name)))?;
        module.clear_context(&mut ctx);
    }
    module
        .finalize_definitions()
        .map_err(|e| JitError::Codegen(e.to_string()))?;
    Ok((funcs, wide_host, frames))
}

/// `iconst` only accepts immediates up to 64 bits. Build every wide constant
/// from its low/high words, including zero and the dummy return after a trap.
fn iconst128(b: &mut FunctionBuilder, bits: u128) -> Value {
    let lo = b.ins().iconst(types::I64, bits as u64 as i64);
    let hi = b.ins().iconst(types::I64, (bits >> 64) as u64 as i64);
    b.ins().iconcat(lo, hi)
}

/// The scalar of type `ty` (not wide) a raw word holds.
fn from_word(b: &mut FunctionBuilder, ty: Ty, w: Value) -> Value {
    match ty {
        Ty::F64 => b.ins().bitcast(types::F64, MemFlags::new(), w),
        Ty::F32 => {
            let n = b.ins().ireduce(types::I32, w);
            b.ins().bitcast(types::F32, MemFlags::new(), n)
        }
        Ty::Bool => {
            let one = b.ins().band_imm(w, 1);
            b.ins().ireduce(types::I8, one)
        }
        t if cl_ty(t) == types::I64 => w,
        t => b.ins().ireduce(cl_ty(t), w),
    }
}

fn zero(b: &mut FunctionBuilder, t: Ty) -> Value {
    match t {
        Ty::F32 => b.ins().f32const(0.0),
        Ty::F64 => b.ins().f64const(0.0),
        t if t.is_wide() => iconst128(b, 0),
        t => b.ins().iconst(cl_ty(t), 0),
    }
}

struct Gen<'a, 'f> {
    b: FunctionBuilder<'f>,
    vars: Vec<Variable>,
    ctxp: Value,
    ret: Ty,
    stops: &'a mut Stops,
    /// Call table slot and source lines of the function being compiled.
    slot: u32,
    lines: &'a ravum_lang_ir::lines::Lines,
    /// The current instruction, when a panic of it has a source line.
    site: Option<stops::Site>,
    /// Shared exit block of the function, taking the stop code as parameter:
    /// one block per function instead of one per checked operation.
    stop: Option<cranelift_codegen::ir::Block>,
    stack_slots: Vec<cranelift_codegen::ir::StackSlot>,
    /// Set when the stack slots live in the root area instead.
    rooted: Option<Rooted>,
    /// IR type of each local (heap words are converted by type).
    local_tys: Vec<Ty>,
    wide_mul: cranelift_codegen::ir::FuncRef,
    divrem: cranelift_codegen::ir::FuncRef,
    /// IR v1.21: `rv_libm(code, a, b)`.
    libm: cranelift_codegen::ir::FuncRef,
    /// IR v1.20: `rv_host_call(ctx, op, args, n)`.
    host_call: cranelift_codegen::ir::FuncRef,
    spawn: cranelift_codegen::ir::FuncRef,
    join: cranelift_codegen::ir::FuncRef,
    task: cranelift_codegen::ir::FuncRef,
    timeout: cranelift_codegen::ir::FuncRef,
    task_spawn: cranelift_codegen::ir::FuncRef,
    /// Adapters of the functions this one starts on a fiber.
    fiber_refs: BTreeMap<u32, cranelift_codegen::ir::FuncRef>,
}

impl Gen<'_, '_> {
    fn call_libm(&mut self, code: i32, a: Value, b: Value) -> Value {
        let c = self.b.ins().iconst(types::I32, code as i64);
        let call = self.b.ins().call(self.libm, &[c, a, b]);
        self.b.inst_results(call)[0]
    }
}

impl Gen<'_, '_> {
    /// Reserve this function's frame in the root area.
    fn enter_frame(&mut self, f: &ravum_lang_ir::ir::Function) {
        let mut size: i64 = 0;
        let slots = f
            .stack
            .iter()
            .map(|s| {
                let align = i64::from(s.align.max(8));
                size = (size + align - 1) / align * align;
                let at = size;
                size += i64::from(s.size);
                at
            })
            .collect();
        size = (size + 7) / 8 * 8;
        let spills = f
            .locals
            .iter()
            .enumerate()
            .filter(|(_, t)| is_word(**t))
            .map(|(k, _)| {
                let at = size;
                size += 8;
                (k as u32, at as i32)
            })
            .collect();
        size = (size + 15) / 16 * 16;
        let ctxp = self.ctxp;
        let flags = MemFlags::trusted();
        let frame = self.b.ins().load(types::I64, flags, ctxp, ROOTS_TOP);
        let top = self.b.ins().iadd_imm(frame, size);
        self.b.ins().store(flags, top, ctxp, ROOTS_TOP);
        self.rooted = Some(Rooted {
            frame,
            size,
            slots,
            spills,
        });
        let end = self.b.ins().load(types::I64, flags, ctxp, ROOTS_END);
        let over = self.b.ins().icmp(IntCC::UnsignedGreaterThan, top, end);
        self.trap_if(over, CODE_DEPTH);
    }

    /// Make the word locals visible to the collector. Needed before every
    /// instruction that may collect or let another fiber run.
    fn spill(&mut self) {
        let Some(r) = &self.rooted else { return };
        for &(local, at) in &r.spills {
            let v = self.b.use_var(self.vars[local as usize]);
            self.b.ins().store(MemFlags::trusted(), v, r.frame, at);
        }
    }

    fn local_ty(&self, l: u32) -> Ty {
        self.local_tys[l as usize]
    }

    fn int_limit(&mut self, ty: Ty, upper: bool) -> Value {
        if ty.is_wide() {
            let bits = match (ty.is_signed(), upper) {
                (true, true) => i128::MAX as u128,
                (true, false) => 1u128 << 127,
                (false, true) => u128::MAX,
                (false, false) => 0,
            };
            iconst128(&mut self.b, bits)
        } else {
            let (lo, hi) = range(ty);
            self.b
                .ins()
                .iconst(cl_ty(ty), if upper { hi } else { lo } as i64)
        }
    }

    /// `(kind, 64-bit bits)` of a scalar, as `rv_print`/`rv_heap` decode it.
    fn print_bits(&mut self, ty: Ty, x: Value) -> (i64, Value) {
        assert!(!ty.is_wide(), "wide scalars use print128/two heap words");
        match ty {
            Ty::F64 => (3, self.b.ins().bitcast(types::I64, MemFlags::new(), x)),
            Ty::F32 => {
                let w = self.b.ins().bitcast(types::I32, MemFlags::new(), x);
                (4, self.b.ins().uextend(types::I64, w))
            }
            Ty::Bool => (5, self.b.ins().uextend(types::I64, x)),
            t if cl_ty(t) == types::I64 => (if t.is_signed() { 1 } else { 2 }, x),
            t if t.is_signed() => (1, self.b.ins().sextend(types::I64, x)),
            _ => (2, self.b.ins().uextend(types::I64, x)),
        }
    }

    /// Raw word of a scalar (`interp::to_word`).
    fn emit_word(&mut self, ty: Ty, x: Value) -> Value {
        self.print_bits(ty, x).1
    }

    /// The scalar of type `ty` a raw word holds (`interp::from_word`).
    fn emit_unword(&mut self, ty: Ty, w: Value) -> Value {
        assert!(
            !ty.is_wide(),
            "a 64-bit heap word cannot hold a wide scalar"
        );
        from_word(&mut self.b, ty, w)
    }

    /// The words of `args` in a stack slot of at least one word (two for a
    /// wide scalar, low first): the slot, its address, the word count.
    fn word_slot(&mut self, args: &[u32]) -> (cranelift_codegen::ir::StackSlot, Value, usize) {
        use cranelift_codegen::ir::{StackSlotData, StackSlotKind};
        let wide = |t: Ty| if t.is_wide() { 2 } else { 1 };
        let n: usize = args.iter().map(|&a| wide(self.local_ty(a))).sum();
        let slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            (8 * n.max(1)) as u32,
            3,
        ));
        let mut offset = 0;
        for a in args {
            let t = self.local_ty(*a);
            let v = self.get(*a);
            if t.is_wide() {
                let (lo, hi) = self.b.ins().isplit(v);
                self.b.ins().stack_store(lo, slot, offset);
                self.b.ins().stack_store(hi, slot, offset + 8);
                offset += 16;
            } else {
                let w = self.emit_word(t, v);
                self.b.ins().stack_store(w, slot, offset);
                offset += 8;
            }
        }
        let addr = self.b.ins().stack_addr(types::I64, slot, 0);
        (slot, addr, n)
    }

    fn timeout_op(&mut self, op: u32, arg: Value) -> Value {
        let op = self.b.ins().iconst(types::I32, op as i64);
        let call = self.b.ins().call(self.timeout, &[self.ctxp, op, arg]);
        self.b.inst_results(call)[0]
    }

    fn task_op(&mut self, op: u32) {
        self.spill();
        let op = self.b.ins().iconst(types::I32, op as i64);
        self.b.ins().call(self.task, &[self.ctxp, op]);
        self.stop_if_code();
    }

    /// Leave the function if the host call just made set a code.
    fn stop_if_code(&mut self) {
        let code = self
            .b
            .ins()
            .load(types::I32, MemFlags::trusted(), self.ctxp, 0);
        let stop = self.stop_block();
        let cont = self.b.create_block();
        self.b.ins().brif(code, stop, &[code], cont, &[]);
        self.b.switch_to_block(cont);
    }

    /// Call `rv_heap`, then stop if it set a code (trap or heap fault).
    fn host_heap(
        &mut self,
        heap: cranelift_codegen::ir::FuncRef,
        op: i64,
        a: Value,
        b: Value,
        c: Option<Value>,
    ) -> Value {
        self.spill();
        let trap = self.site_code();
        let opv = self.b.ins().iconst(types::I32, op);
        let c = c.unwrap_or_else(|| self.b.ins().iconst(types::I64, 0));
        let t = self.b.ins().iconst(types::I32, trap as i64);
        let ctxp = self.ctxp;
        let call = self.b.ins().call(heap, &[ctxp, opv, a, b, c, t]);
        let r = self.b.inst_results(call)[0];
        let code = self
            .b
            .ins()
            .load(types::I32, MemFlags::trusted(), self.ctxp, 0);
        let stop = self.stop_block();
        let cont = self.b.create_block();
        self.b.ins().brif(code, stop, &[code], cont, &[]);
        self.b.switch_to_block(cont);
        r
    }
    fn msg(&mut self, m: &str) -> u32 {
        self.stops.intern(m, self.site)
    }

    /// Index of a program text in the message table.
    fn text(&mut self, text: &str) -> i64 {
        i64::from(self.stops.intern(text, None) - CODE_TRAP0)
    }

    /// Start compiling an instruction (or the terminator) of a block.
    fn enter(&mut self, block: usize, inst: u32) {
        let block = block as u32;
        let known = self.lines.at(block, inst).is_some();
        self.site = known.then_some((self.slot, block, inst));
    }

    /// The stop code that names the current operation, or 0.
    fn site_code(&mut self) -> u32 {
        self.site.map_or(0, |s| self.stops.intern("", Some(s)))
    }

    /// `ctx.site` = the current operation; only on a path that stops.
    fn store_site(&mut self) {
        let code = self.site_code();
        let site = self.b.ins().iconst(types::I32, i64::from(code));
        self.b
            .ins()
            .store(MemFlags::trusted(), site, self.ctxp, SITE);
    }

    fn get(&mut self, l: u32) -> Value {
        self.b.use_var(self.vars[l as usize])
    }

    fn set(&mut self, l: u32, v: Value) {
        self.b.def_var(self.vars[l as usize], v);
    }

    /// Decrement the depth counter (function exit).
    fn leave(&mut self) {
        if let Some(size) = self.rooted.as_ref().map(|r| r.size) {
            let flags = MemFlags::trusted();
            let top = self.b.ins().load(types::I64, flags, self.ctxp, ROOTS_TOP);
            let top = self.b.ins().iadd_imm(top, -size);
            self.b.ins().store(flags, top, self.ctxp, ROOTS_TOP);
        }
        let d = self
            .b
            .ins()
            .load(types::I32, MemFlags::trusted(), self.ctxp, 4);
        let d1 = self.b.ins().iadd_imm(d, -1);
        self.b.ins().store(MemFlags::trusted(), d1, self.ctxp, 4);
    }

    /// IR v1.6: the two results of a map operation, the presence flag from
    /// `ctx.scratch` and the value word `w`.
    fn map_results(&mut self, present: u32, out: u32, w: Value) {
        let p = self
            .b
            .ins()
            .load(types::I64, MemFlags::trusted(), self.ctxp, 32);
        let p = self.b.ins().ireduce(types::I8, p);
        self.set(present, p);
        let t = self.local_ty(out);
        let v = self.emit_unword(t, w);
        self.set(out, v);
    }

    /// Store `code` and return a dummy value of the function's type.
    fn set_code_and_return(&mut self, code: u32) {
        let c = self.b.ins().iconst(types::I32, code as i64);
        self.b.ins().store(MemFlags::trusted(), c, self.ctxp, 0);
        self.leave();
        let z = zero(&mut self.b, self.ret);
        self.b.ins().return_(&[z]);
    }

    /// The shared exit block; created on first use, filled by
    /// [`Self::finish_stop`] once every other block is terminated.
    fn stop_block(&mut self) -> cranelift_codegen::ir::Block {
        if let Some(b) = self.stop {
            return b;
        }
        let blk = self.b.create_block();
        self.b.append_block_param(blk, types::I32);
        self.stop = Some(blk);
        blk
    }

    fn finish_stop(&mut self) {
        if let Some(blk) = self.stop {
            self.b.switch_to_block(blk);
            let code = self.b.block_params(blk)[0];
            self.b.ins().store(MemFlags::trusted(), code, self.ctxp, 0);
            self.leave();
            let z = zero(&mut self.b, self.ret);
            self.b.ins().return_(&[z]);
        }
    }

    /// If `cond` is non-zero, stop with `code`; continue otherwise.
    fn trap_if(&mut self, cond: Value, code: u32) {
        let stop = self.stop_block();
        let cont = self.b.create_block();
        let c = self.b.ins().iconst(types::I32, code as i64);
        self.b.ins().brif(cond, stop, &[c], cont, &[]);
        self.b.switch_to_block(cont);
    }

    fn trap_msg_if(&mut self, cond: Value, msg: &str) {
        let code = self.msg(msg);
        self.trap_if(cond, code);
    }

    fn burn_fuel(&mut self, units: u64) {
        let f = self
            .b
            .ins()
            .load(types::I64, MemFlags::trusted(), self.ctxp, 8);
        let units = units as i64;
        let short = self.b.ins().icmp_imm(IntCC::UnsignedLessThan, f, units);
        self.trap_if(short, CODE_FUEL);
        let f1 = self.b.ins().iadd_imm(f, -units);
        self.b.ins().store(MemFlags::trusted(), f1, self.ctxp, 8);
    }

    fn inst(
        &mut self,
        inst: &Inst,
        callees: &BTreeMap<u32, (cranelift_codegen::ir::SigRef, u32)>,
        hosts: [cranelift_codegen::ir::FuncRef; 10],
        fns: &[ravum_lang_ir::ir::Function],
    ) {
        let [fmod, fmodf, print, print128, heap, _divrem, from_float, to_f32, to_f64, _wide_mul] =
            hosts;
        match inst {
            // One call to the run's host. Arguments occupy one word each,
            // except i128 (low then high). After dispatch the first stack
            // word holds the high result word; the C return is the low word.
            // `scratch` = ok, `scratch2` = message.
            Inst::Spawn { dst, func, args } => {
                self.spill();
                let (_, words, n) = self.word_slot(args);
                let entry = self.fiber_refs[func];
                let entry = self.b.ins().func_addr(types::I64, entry);
                let n = self.b.ins().iconst(types::I32, n as i64);
                let call = self.b.ins().call(self.spawn, &[self.ctxp, entry, words, n]);
                let r = self.b.inst_results(call)[0];
                self.stop_if_code();
                self.set(*dst, r);
            }
            Inst::TimeoutEnter { ms } => {
                let ms = self.get(*ms);
                self.timeout_op(exec::TIMEOUT_ENTER, ms);
            }
            Inst::TimeoutLeave { dst } | Inst::Cancelled { dst } => {
                let op = if matches!(inst, Inst::Cancelled { .. }) {
                    exec::TIMEOUT_CANCELLED
                } else {
                    exec::TIMEOUT_LEAVE
                };
                let zero = self.b.ins().iconst(types::I64, 0);
                let v = self.timeout_op(op, zero);
                let v = self.b.ins().ireduce(types::I8, v);
                self.set(*dst, v);
            }
            Inst::TaskEnter => self.task_op(exec::TASK_ENTER),
            Inst::TaskYield => self.task_op(exec::TASK_YIELD),
            Inst::TaskLeave => self.task_op(exec::TASK_LEAVE),
            Inst::TaskSpawn { func, args } => {
                self.spill();
                let (_, words, n) = self.word_slot(args);
                let entry = self.fiber_refs[func];
                let entry = self.b.ins().func_addr(types::I64, entry);
                let n = self.b.ins().iconst(types::I32, n as i64);
                self.b
                    .ins()
                    .call(self.task_spawn, &[self.ctxp, entry, words, n]);
                let code = self
                    .b
                    .ins()
                    .load(types::I32, MemFlags::trusted(), self.ctxp, 0);
                let (stop, cont) = (self.b.create_block(), self.b.create_block());
                self.b.ins().brif(code, stop, &[], cont, &[]);
                self.b.switch_to_block(stop);
                self.store_site();
                let exit = self.stop_block();
                self.b.ins().jump(exit, &[code]);
                self.b.switch_to_block(cont);
            }
            Inst::Join { dst, handle } => {
                self.spill();
                let h = self.get(*handle);
                let (slot, high, _) = self.word_slot(&[]);
                let call = self.b.ins().call(self.join, &[self.ctxp, h, high]);
                let r = self.b.inst_results(call)[0];
                self.stop_if_code();
                if let Some(d) = dst {
                    let t = self.local_ty(*d);
                    let v = if t.is_wide() {
                        let hi = self.b.ins().stack_load(types::I64, slot, 0);
                        self.b.ins().iconcat(r, hi)
                    } else {
                        self.emit_unword(t, r)
                    };
                    self.set(*d, v);
                }
            }
            Inst::HostOpCall {
                op,
                args,
                ok,
                value,
                message,
                holds_thread,
            } => {
                self.spill();
                let (slot, addr, n) = self.word_slot(args);
                let held = if *holds_thread { exec::HOLDS_THREAD } else { 0 };
                let opv = self.b.ins().iconst(types::I32, (*op | held) as i64);
                let nv = self.b.ins().iconst(types::I32, n as i64);
                let ctxp = self.ctxp;
                let call = self.b.ins().call(self.host_call, &[ctxp, opv, addr, nv]);
                let r = self.b.inst_results(call)[0];
                let code = self
                    .b
                    .ins()
                    .load(types::I32, MemFlags::trusted(), self.ctxp, 0);
                let stop = self.stop_block();
                let cont = self.b.create_block();
                self.b.ins().brif(code, stop, &[code], cont, &[]);
                self.b.switch_to_block(cont);
                let okw = self
                    .b
                    .ins()
                    .load(types::I64, MemFlags::trusted(), self.ctxp, 32);
                let okv = self.emit_unword(Ty::Bool, okw);
                self.set(*ok, okv);
                let msg = self
                    .b
                    .ins()
                    .load(types::I64, MemFlags::trusted(), self.ctxp, 40);
                self.set(*message, msg);
                if let Some(d) = value {
                    let t = self.local_ty(*d);
                    let v = if t == Ty::I128 {
                        let hi = self.b.ins().stack_load(types::I64, slot, 0);
                        self.b.ins().iconcat(r, hi)
                    } else {
                        self.emit_unword(t, r)
                    };
                    self.set(*d, v);
                }
            }
            Inst::Heap { dst, op, a, b } => {
                let w = |me: &mut Self, x: &Option<u32>| match x {
                    Some(l) => {
                        let t = me.local_ty(*l);
                        let v = me.get(*l);
                        me.emit_word(t, v)
                    }
                    None => me.b.ins().iconst(types::I64, 0),
                };
                let (a, b) = (w(self, a), w(self, b));
                let code = *op as u32 as i64;
                let r = self.host_heap(heap, code, a, b, None);
                if let Some(d) = dst {
                    let t = self.local_ty(*d);
                    let v = self.emit_unword(t, r);
                    self.set(*d, v);
                }
            }
            Inst::HeapText { dst, text } => {
                let id = self.text(text);
                let a = self.b.ins().iconst(types::I64, id);
                let z = self.b.ins().iconst(types::I64, 0);
                let r = self.host_heap(heap, exec::OP_TEXT as i64, a, z, None);
                self.set(*dst, r);
            }
            Inst::HeapOfValue { dst, ty, src } => {
                let x = self.get(*src);
                let (kind, bits, high) = if ty.is_wide() {
                    let (lo, hi) = self.b.ins().isplit(x);
                    (if ty.is_signed() { 7 } else { 8 }, lo, Some(hi))
                } else {
                    let (kind, bits) = self.print_bits(*ty, x);
                    (kind, bits, None)
                };
                let k = self.b.ins().iconst(types::I64, kind);
                let r = self.host_heap(heap, exec::OP_OF_VALUE as i64, k, bits, high);
                self.set(*dst, r);
            }
            Inst::StrReplace { dst, h, from, to } => {
                let (h, from, to) = (self.get(*h), self.get(*from), self.get(*to));
                let out = self.host_heap(heap, exec::OP_STR_REPLACE as i64, h, from, Some(to));
                self.set(*dst, out);
            }
            Inst::UiNode { dst, key } => {
                let key = self.get(*key);
                let key = self.emit_word(Ty::U64, key);
                let z = self.b.ins().iconst(types::I64, 0);
                let id = self.host_heap(heap, exec::OP_UI_NODE as i64, key, z, None);
                self.set(*dst, id);
            }
            Inst::UiRetire { dst, id } => {
                let id = self.get(*id);
                let z = self.b.ins().iconst(types::I64, 0);
                let retired = self.host_heap(heap, exec::OP_UI_RETIRE as i64, id, z, None);
                let yes = self.b.ins().icmp_imm(IntCC::NotEqual, retired, 0);
                self.set(*dst, yes);
            }
            Inst::UiSnapshot { dst } => {
                let z = self.b.ins().iconst(types::I64, 0);
                let text = self.host_heap(heap, exec::OP_UI_SNAPSHOT as i64, z, z, None);
                self.set(*dst, text);
            }
            Inst::UiEmit { op, id, a, b, c } => {
                let id = self.get(*id);
                let z = self.b.ins().iconst(types::I64, 0);
                let word = |me: &mut Self, x: &Option<u32>| match x {
                    Some(l) => {
                        let t = me.local_ty(*l);
                        let v = me.get(*l);
                        me.emit_word(t, v)
                    }
                    None => me.b.ins().iconst(types::I64, 0),
                };
                let (code, b, c) = match op {
                    UiOp::Begin => (exec::OP_UI_BEGIN, z, z),
                    UiOp::End => (exec::OP_UI_END, z, z),
                    UiOp::Dir => (exec::OP_UI_DIR, word(self, a), z),
                    UiOp::Len => {
                        let prop = self.get(a.unwrap());
                        let prop = self.emit_word(Ty::U32, prop);
                        let kind = self.get(b.unwrap());
                        let kind = self.emit_word(Ty::U32, kind);
                        let shifted = self.b.ins().ishl_imm(kind, 32);
                        let packed = self.b.ins().bor(prop, shifted);
                        (exec::OP_UI_LEN, packed, word(self, c))
                    }
                    UiOp::Style => (exec::OP_UI_STYLE, word(self, a), word(self, b)),
                    UiOp::Text => (exec::OP_UI_TEXT, word(self, a), z),
                    UiOp::StyleU32 => (exec::OP_UI_STYLE_U32, word(self, a), word(self, b)),
                    UiOp::Style3 => {
                        let prop = self.get(a.unwrap());
                        let prop = self.emit_word(Ty::U32, prop);
                        let first = self.get(b.unwrap());
                        let first = self.emit_word(Ty::F32, first);
                        let second = self.get(c.unwrap());
                        let second = self.emit_word(Ty::F32, second);
                        let shifted = self.b.ins().ishl_imm(second, 32);
                        let packed = self.b.ins().bor(first, shifted);
                        (exec::OP_UI_STYLE3, prop, packed)
                    }
                    UiOp::Cursor => (exec::OP_UI_CURSOR, word(self, a), z),
                };
                self.host_heap(heap, code as i64, id, b, Some(c));
            }
            Inst::StrParse {
                ty,
                h,
                ok,
                value,
                message,
            } => {
                let h = self.get(*h);
                let code = if *ty == Ty::I64 {
                    exec::OP_PARSE_I64
                } else {
                    exec::OP_PARSE_F64
                };
                let z = self.b.ins().iconst(types::I64, 0);
                let bits = self.host_heap(heap, code as i64, h, z, None);
                let msg = self
                    .b
                    .ins()
                    .load(types::I64, MemFlags::trusted(), self.ctxp, 32);
                let success = self.b.ins().icmp_imm(IntCC::Equal, msg, 0);
                let scalar = self.emit_unword(*ty, bits);
                self.set(*ok, success);
                self.set(*value, scalar);
                self.set(*message, msg);
            }
            Inst::VecSet { h, i, x } => {
                let hv = self.get(*h);
                let iv = self.get(*i);
                let t = self.local_ty(*x);
                let xv = self.get(*x);
                let xw = self.emit_word(t, xv);
                self.host_heap(heap, exec::OP_VEC_SET as i64, hv, iv, Some(xw));
            }
            Inst::VecPop { present, value, h } => {
                let hv = self.get(*h);
                let z = self.b.ins().iconst(types::I64, 0);
                let w = self.host_heap(heap, exec::OP_VEC_POP as i64, hv, z, None);
                let p = self
                    .b
                    .ins()
                    .load(types::I64, MemFlags::trusted(), self.ctxp, 32);
                let p = self.b.ins().ireduce(types::I8, p);
                self.set(*present, p);
                let t = self.local_ty(*value);
                let v = self.emit_unword(t, w);
                self.set(*value, v);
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
                let code = if matches!(inst, Inst::MapGet { .. }) {
                    exec::OP_MAP_GET
                } else {
                    exec::OP_MAP_REMOVE
                };
                let hv = self.get(*h);
                let kt = self.local_ty(*key);
                let kv = self.get(*key);
                let kw = self.emit_word(kt, kv);
                let w = self.host_heap(heap, code as i64, hv, kw, None);
                self.map_results(*present, *out, w);
            }
            Inst::MapInsert {
                h,
                key,
                val,
                present,
                old,
            } => {
                let hv = self.get(*h);
                let kt = self.local_ty(*key);
                let kv = self.get(*key);
                let kw = self.emit_word(kt, kv);
                let vt = self.local_ty(*val);
                let vv = self.get(*val);
                let vw = self.emit_word(vt, vv);
                let w = self.host_heap(heap, exec::OP_MAP_INSERT as i64, hv, kw, Some(vw));
                self.map_results(*present, *old, w);
            }
            Inst::Print { stream, arg } => {
                let st = self.b.ins().iconst(
                    types::I32,
                    match stream {
                        Stream::Stdout => 0,
                        Stream::Stderr => 1,
                        Stream::Note => 2,
                    },
                );
                if let PrintArg::Value { ty, src } = arg {
                    if ty.is_wide() {
                        let k = self
                            .b
                            .ins()
                            .iconst(types::I32, if ty.is_signed() { 7 } else { 8 });
                        let x = self.get(*src);
                        let (lo, hi) = self.b.ins().isplit(x);
                        self.b.ins().call(print128, &[self.ctxp, k, st, lo, hi]);
                        return;
                    }
                }
                let (kind, bits) = match arg {
                    PrintArg::Text(t) => {
                        let id = self.text(t);
                        (0, self.b.ins().iconst(types::I64, id))
                    }
                    PrintArg::Value { ty, src } => {
                        let x = self.get(*src);
                        self.print_bits(*ty, x)
                    }
                    PrintArg::Obj(h) => (6, self.get(*h)),
                };
                let k = self.b.ins().iconst(types::I32, kind);
                self.b.ins().call(print, &[self.ctxp, k, st, bits]);
                if matches!(arg, PrintArg::Obj(_)) {
                    self.stop_if_code();
                }
            }
            Inst::Const { dst, value } => {
                let v = match *value {
                    Const::Int { ty, value } => self.b.ins().iconst(cl_ty(ty), value as i64),
                    Const::Wide { bits, .. } => iconst128(&mut self.b, bits),
                    Const::F32Bits(bits) => self.b.ins().f32const(f32::from_bits(bits)),
                    Const::F64Bits(bits) => self.b.ins().f64const(f64::from_bits(bits)),
                    Const::Bool(x) => self.b.ins().iconst(types::I8, x as i64),
                    Const::Unit => self.b.ins().iconst(types::I8, 0),
                };
                self.set(*dst, v);
            }
            Inst::Copy { dst, src } => {
                let v = self.get(*src);
                self.set(*dst, v);
            }
            Inst::Un { dst, op, ty, src } => {
                let x = self.get(*src);
                let v = match (op, *ty) {
                    (UnOp::Neg, t) if t.is_float() => self.b.ins().fneg(x),
                    (UnOp::Neg, t) => {
                        let bad = if t.is_signed() {
                            let min = self.int_limit(t, false);
                            self.b.ins().icmp(IntCC::Equal, x, min)
                        } else {
                            let zero_value = zero(&mut self.b, t);
                            self.b.ins().icmp(IntCC::NotEqual, x, zero_value)
                        };
                        self.trap_msg_if(bad, "attempt to negate with overflow");
                        self.b.ins().ineg(x)
                    }
                    (UnOp::Not, Ty::Bool) => self.b.ins().bxor_imm(x, 1),
                    (UnOp::Not, _) => self.b.ins().bnot(x),
                    (UnOp::Abs, Ty::F64) => self.b.ins().fabs(x),
                    (UnOp::Abs, t) => {
                        let min = self.int_limit(t, false);
                        let bad = self.b.ins().icmp(IntCC::Equal, x, min);
                        self.trap_msg_if(bad, "attempt to negate with overflow");
                        self.b.ins().iabs(x)
                    }
                    (UnOp::WrappingNeg, _) => self.b.ins().ineg(x),
                    (UnOp::SaturatingNeg, t) => {
                        let lo = self.int_limit(t, false);
                        let hi = self.int_limit(t, true);
                        let min = self.b.ins().icmp(IntCC::Equal, x, lo);
                        let n = self.b.ins().ineg(x);
                        self.b.ins().select(min, hi, n)
                    }
                    (UnOp::Sqrt, _) => self.b.ins().sqrt(x),
                    (UnOp::Floor, _) => self.b.ins().floor(x),
                    (UnOp::Ceil, _) => self.b.ins().ceil(x),
                    (
                        op @ (UnOp::Sin
                        | UnOp::Cos
                        | UnOp::Tan
                        | UnOp::Exp
                        | UnOp::Ln
                        | UnOp::Log10),
                        _,
                    ) => {
                        let unused = self.b.ins().f64const(0.0);
                        let code = op.libm_code().expect("libm unary operation");
                        self.call_libm(code, x, unused)
                    }
                    (UnOp::Round, _) => {
                        // Ties away from zero (STD-6.3): t = trunc(x); one
                        // more unit toward x's sign when |x - t| >= 0.5.
                        // `x - t` is exact; NaN and ±inf fall through as t.
                        let t = self.b.ins().trunc(x);
                        let d = self.b.ins().fsub(x, t);
                        let ad = self.b.ins().fabs(d);
                        let half = self.b.ins().f64const(0.5);
                        let far = self.b.ins().fcmp(FloatCC::GreaterThanOrEqual, ad, half);
                        let one = self.b.ins().f64const(1.0);
                        let unit = self.b.ins().fcopysign(one, x);
                        let up = self.b.ins().fadd(t, unit);
                        self.b.ins().select(far, up, t)
                    }
                };
                self.set(*dst, v);
            }
            Inst::Bin {
                dst,
                op,
                ty,
                lhs,
                rhs,
            } => {
                let (x, y) = (self.get(*lhs), self.get(*rhs));
                let v = self.bin(*op, *ty, x, y, fmod, fmodf);
                self.set(*dst, v);
            }
            Inst::Cast { dst, from, to, src } => {
                let x = self.get(*src);
                let v = self.cast(*from, *to, x, from_float, to_f32, to_f64);
                self.set(*dst, v);
            }
            Inst::StackAddr { dst, slot } => {
                let v = match &self.rooted {
                    Some(r) => self.b.ins().iadd_imm(r.frame, r.slots[*slot as usize]),
                    None => {
                        self.b
                            .ins()
                            .stack_addr(types::I64, self.stack_slots[*slot as usize], 0)
                    }
                };
                self.set(*dst, v);
            }
            Inst::Load {
                dst,
                ty,
                addr,
                offset,
            } => {
                let a = self.get(*addr);
                let v = self
                    .b
                    .ins()
                    .load(cl_ty(*ty), MemFlags::trusted(), a, *offset as i32);
                self.set(*dst, v);
            }
            Inst::Store {
                addr, offset, src, ..
            } => {
                let a = self.get(*addr);
                let v = self.get(*src);
                self.b
                    .ins()
                    .store(MemFlags::trusted(), v, a, *offset as i32);
            }
            Inst::PtrAdd {
                dst,
                base,
                index,
                scale,
            } => {
                let b0 = self.get(*base);
                let i = self.get(*index);
                let scaled = self.b.ins().imul_imm(i, *scale as i64);
                let v = self.b.ins().iadd(b0, scaled);
                self.set(*dst, v);
            }
            Inst::Call { dst, func, args } => {
                self.spill();
                let mut vals: Vec<Value> = args.iter().map(|a| self.get(*a)).collect();
                vals.push(self.ctxp);
                // Indirect call through the table in `Ctx` (offset 16).
                let (sref, slot) = callees[func];
                let table = self
                    .b
                    .ins()
                    .load(types::I64, MemFlags::trusted(), self.ctxp, 16);
                let addr =
                    self.b
                        .ins()
                        .load(types::I64, MemFlags::trusted(), table, (slot as i32) * 8);
                let call = self.b.ins().call_indirect(sref, addr, &vals);
                let r = self.b.inst_results(call)[0];
                let code = self
                    .b
                    .ins()
                    .load(types::I32, MemFlags::trusted(), self.ctxp, 0);
                // Propagate a stop from the callee (re-storing the same code).
                let stop = self.stop_block();
                let cont = self.b.create_block();
                self.b.ins().brif(code, stop, &[code], cont, &[]);
                self.b.switch_to_block(cont);
                if let Some(d) = dst {
                    let _ = fns;
                    self.set(*d, r);
                }
            }
        }
    }

    fn mul_overflow_128(&mut self, signed: bool, x: Value, y: Value) -> (Value, Value) {
        // Cranelift 0.116 has no native I128 multiply-overflow lowering. The
        // host ABI stays 64-bit on every target: low word returned, high word
        // and overflow flag in the exclusive call context.
        let unsigned = self.b.ins().iconst(types::I32, i64::from(!signed));
        let (x0, x1) = self.b.ins().isplit(x);
        let (y0, y1) = self.b.ins().isplit(y);
        let call = self
            .b
            .ins()
            .call(self.wide_mul, &[self.ctxp, unsigned, x0, x1, y0, y1]);
        let lo = self.b.inst_results(call)[0];
        let hi = self
            .b
            .ins()
            .load(types::I64, MemFlags::trusted(), self.ctxp, 32);
        let overflow = self
            .b
            .ins()
            .load(types::I64, MemFlags::trusted(), self.ctxp, 40);
        (
            self.b.ins().iconcat(lo, hi),
            self.b.ins().ireduce(types::I8, overflow),
        )
    }

    /// Wrapped result and overflow flag of a checked `+`, `-`, `*`.
    fn overflowing(&mut self, op: BinOp, ty: Ty, x: Value, y: Value) -> (Value, Value) {
        let signed = ty.is_signed();
        let bits = ty.int_bits().unwrap_or(8);
        if bits == 128 {
            return match op {
                BinOp::Add => {
                    let (r, bad) = if signed {
                        self.b.ins().sadd_overflow(x, y)
                    } else {
                        self.b.ins().uadd_overflow(x, y)
                    };
                    (r, bad)
                }
                BinOp::Sub => {
                    let (r, bad) = if signed {
                        self.b.ins().ssub_overflow(x, y)
                    } else {
                        self.b.ins().usub_overflow(x, y)
                    };
                    (r, bad)
                }
                _ => self.mul_overflow_128(signed, x, y),
            };
        }
        match op {
            BinOp::Add => {
                let r = self.b.ins().iadd(x, y);
                let bad = if signed {
                    let a = self.b.ins().bxor(x, r);
                    let c = self.b.ins().bxor(y, r);
                    let m = self.b.ins().band(a, c);
                    self.b.ins().icmp_imm(IntCC::SignedLessThan, m, 0)
                } else {
                    self.b.ins().icmp(IntCC::UnsignedLessThan, r, x)
                };
                (r, bad)
            }
            BinOp::Sub => {
                let r = self.b.ins().isub(x, y);
                let bad = if signed {
                    let a = self.b.ins().bxor(x, y);
                    let c = self.b.ins().bxor(x, r);
                    let m = self.b.ins().band(a, c);
                    self.b.ins().icmp_imm(IntCC::SignedLessThan, m, 0)
                } else {
                    self.b.ins().icmp(IntCC::UnsignedLessThan, x, y)
                };
                (r, bad)
            }
            _ => {
                let r = self.b.ins().imul(x, y);
                let bad = if bits == 64 {
                    if signed {
                        let hi = self.b.ins().smulhi(x, y);
                        let sign = self.b.ins().sshr_imm(r, 63);
                        self.b.ins().icmp(IntCC::NotEqual, hi, sign)
                    } else {
                        let hi = self.b.ins().umulhi(x, y);
                        self.b.ins().icmp_imm(IntCC::NotEqual, hi, 0)
                    }
                } else {
                    // Exact product in 64 bits, then range check.
                    let (wx, wy) = if signed {
                        (
                            self.b.ins().sextend(types::I64, x),
                            self.b.ins().sextend(types::I64, y),
                        )
                    } else {
                        (
                            self.b.ins().uextend(types::I64, x),
                            self.b.ins().uextend(types::I64, y),
                        )
                    };
                    let p = self.b.ins().imul(wx, wy);
                    let (lo, hi) = range(ty);
                    let a = self.b.ins().icmp_imm(IntCC::SignedLessThan, p, lo as i64);
                    let c = self
                        .b
                        .ins()
                        .icmp_imm(IntCC::SignedGreaterThan, p, hi as i64);
                    self.b.ins().bor(a, c)
                };
                (r, bad)
            }
        }
    }

    fn bin(
        &mut self,
        op: BinOp,
        ty: Ty,
        x: Value,
        y: Value,
        fmod: cranelift_codegen::ir::FuncRef,
        fmodf: cranelift_codegen::ir::FuncRef,
    ) -> Value {
        use BinOp::*;
        if op == Pow {
            return self.call_libm(ravum_lang_ir::ir::LIBM_POW, x, y);
        }
        if matches!(op, MathMin | MathMax) {
            // STD-6.5: NaN yields the other operand; on equality (only ±0
            // can differ) min keeps a negative x, max a non-negative x.
            let min = op == MathMin;
            let x_nan = self.b.ins().fcmp(FloatCC::Unordered, x, x);
            let y_nan = self.b.ins().fcmp(FloatCC::Unordered, y, y);
            let lt = self.b.ins().fcmp(
                if min {
                    FloatCC::LessThan
                } else {
                    FloatCC::GreaterThan
                },
                x,
                y,
            );
            let eq = self.b.ins().fcmp(FloatCC::Equal, x, y);
            let bits = self.b.ins().bitcast(types::I64, MemFlags::new(), x);
            let neg = self.b.ins().icmp_imm(IntCC::SignedLessThan, bits, 0);
            let keep_eq = if min {
                neg
            } else {
                self.b.ins().bxor_imm(neg, 1)
            };
            let on_eq = self.b.ins().band(eq, keep_eq);
            let pick_x = self.b.ins().bor(lt, on_eq);
            let pick_x = self.b.ins().bor(pick_x, y_nan);
            let r = self.b.ins().select(pick_x, x, y);
            return self.b.ins().select(x_nan, y, r);
        }
        if ty.is_float() {
            return match op {
                Add => self.b.ins().fadd(x, y),
                Sub => self.b.ins().fsub(x, y),
                Mul => self.b.ins().fmul(x, y),
                Div => self.b.ins().fdiv(x, y),
                Rem => {
                    let f = if ty == Ty::F64 { fmod } else { fmodf };
                    let c = self.b.ins().call(f, &[x, y]);
                    self.b.inst_results(c)[0]
                }
                Eq => self.b.ins().fcmp(FloatCC::Equal, x, y),
                Ne => self.b.ins().fcmp(FloatCC::NotEqual, x, y),
                Lt => self.b.ins().fcmp(FloatCC::LessThan, x, y),
                Le => self.b.ins().fcmp(FloatCC::LessThanOrEqual, x, y),
                Gt => self.b.ins().fcmp(FloatCC::GreaterThan, x, y),
                Ge => self.b.ins().fcmp(FloatCC::GreaterThanOrEqual, x, y),
                BitAnd | BitOr | BitXor | Shl | Shr | WrappingAdd | WrappingSub | WrappingMul
                | SaturatingAdd | SaturatingSub | SaturatingMul | OverflowsAdd | OverflowsSub
                | OverflowsMul | MathMin | MathMax | Pow => {
                    unreachable!("rejected by the checker / `validate`")
                }
            };
        }
        let signed = ty.is_signed();
        let bits = ty.int_bits().unwrap_or(8);
        match op {
            MathMin | MathMax | Pow => {
                unreachable!("handled above; `validate` keeps it to f64")
            }
            Add | Sub | Mul => {
                let (r, bad) = self.overflowing(op, ty, x, y);
                self.trap_msg_if(
                    bad,
                    match op {
                        Add => "attempt to add with overflow",
                        Sub => "attempt to subtract with overflow",
                        _ => "attempt to multiply with overflow",
                    },
                );
                r
            }
            OverflowsAdd | OverflowsSub | OverflowsMul => {
                let base = match op {
                    OverflowsAdd => Add,
                    OverflowsSub => Sub,
                    _ => Mul,
                };
                self.overflowing(base, ty, x, y).1
            }
            WrappingAdd => self.b.ins().iadd(x, y),
            WrappingSub => self.b.ins().isub(x, y),
            WrappingMul => self.b.ins().imul(x, y),
            SaturatingAdd | SaturatingSub | SaturatingMul => {
                let base = match op {
                    SaturatingAdd => Add,
                    SaturatingSub => Sub,
                    _ => Mul,
                };
                let (r, bad) = self.overflowing(base, ty, x, y);
                let lo = self.int_limit(ty, false);
                let hi = self.int_limit(ty, true);
                // Direction of the overflow: signed add/sub follow the sign
                // of `x` (for sub, `y` has the opposite sign); signed mul the
                // sign of `x * y`; unsigned sub goes low, add/mul high.
                let sat = if signed {
                    let neg = match base {
                        Mul => {
                            let s = self.b.ins().bxor(x, y);
                            let zero = zero(&mut self.b, ty);
                            self.b.ins().icmp(IntCC::SignedLessThan, s, zero)
                        }
                        _ => {
                            let zero = zero(&mut self.b, ty);
                            self.b.ins().icmp(IntCC::SignedLessThan, x, zero)
                        }
                    };
                    self.b.ins().select(neg, lo, hi)
                } else if base == Sub {
                    lo
                } else {
                    hi
                };
                self.b.ins().select(bad, sat, r)
            }
            Div | Rem => {
                let zero_value = zero(&mut self.b, ty);
                let zero = self.b.ins().icmp(IntCC::Equal, y, zero_value);
                self.trap_msg_if(
                    zero,
                    if op == Div {
                        "division by zero"
                    } else {
                        "remainder by zero"
                    },
                );
                if signed {
                    let min = self.int_limit(ty, false);
                    let a = self.b.ins().icmp(IntCC::Equal, x, min);
                    let minus_one = if ty.is_wide() {
                        iconst128(&mut self.b, u128::MAX)
                    } else {
                        self.b.ins().iconst(cl_ty(ty), -1)
                    };
                    let c = self.b.ins().icmp(IntCC::Equal, y, minus_one);
                    let both = self.b.ins().band(a, c);
                    self.trap_msg_if(
                        both,
                        if op == Div {
                            "attempt to divide with overflow"
                        } else {
                            "attempt to calculate the remainder with overflow"
                        },
                    );
                }
                if bits == 128 {
                    let code = match (op, signed) {
                        (Div, true) => 0,
                        (Div, false) => 1,
                        (_, true) => 2,
                        (_, false) => 3,
                    };
                    let code = self.b.ins().iconst(types::I32, code);
                    let (x0, x1) = self.b.ins().isplit(x);
                    let (y0, y1) = self.b.ins().isplit(y);
                    let call = self
                        .b
                        .ins()
                        .call(self.divrem, &[self.ctxp, code, x0, x1, y0, y1]);
                    let lo = self.b.inst_results(call)[0];
                    let hi = self
                        .b
                        .ins()
                        .load(types::I64, MemFlags::trusted(), self.ctxp, 32);
                    return self.b.ins().iconcat(lo, hi);
                }
                match (op, signed) {
                    (Div, true) => self.b.ins().sdiv(x, y),
                    (Div, false) => self.b.ins().udiv(x, y),
                    (_, true) => self.b.ins().srem(x, y),
                    (_, false) => self.b.ins().urem(x, y),
                }
            }
            BitAnd => self.b.ins().band(x, y),
            BitOr => self.b.ins().bor(x, y),
            BitXor => self.b.ins().bxor(x, y),
            Shl | Shr => {
                // `y` is a u64 amount (IR v1).
                let bad = self
                    .b
                    .ins()
                    .icmp_imm(IntCC::UnsignedGreaterThanOrEqual, y, bits as i64);
                self.trap_msg_if(bad, "shift out of range");
                match (op, signed) {
                    (Shl, _) => self.b.ins().ishl(x, y),
                    (_, true) => self.b.ins().sshr(x, y),
                    (_, false) => self.b.ins().ushr(x, y),
                }
            }
            Eq | Ne | Lt | Le | Gt | Ge => {
                let cc = match (op, signed) {
                    (Eq, _) => IntCC::Equal,
                    (Ne, _) => IntCC::NotEqual,
                    (Lt, true) => IntCC::SignedLessThan,
                    (Lt, false) => IntCC::UnsignedLessThan,
                    (Le, true) => IntCC::SignedLessThanOrEqual,
                    (Le, false) => IntCC::UnsignedLessThanOrEqual,
                    (Gt, true) => IntCC::SignedGreaterThan,
                    (Gt, false) => IntCC::UnsignedGreaterThan,
                    (_, true) => IntCC::SignedGreaterThanOrEqual,
                    (_, false) => IntCC::UnsignedGreaterThanOrEqual,
                };
                self.b.ins().icmp(cc, x, y)
            }
        }
    }

    fn cast(
        &mut self,
        from: Ty,
        to: Ty,
        x: Value,
        from_float: cranelift_codegen::ir::FuncRef,
        to_f32: cranelift_codegen::ir::FuncRef,
        to_f64: cranelift_codegen::ir::FuncRef,
    ) -> Value {
        let (ft, tt) = (cl_ty(from), cl_ty(to));
        if from.is_float() && to.is_float() {
            return match (from, to) {
                (Ty::F64, Ty::F32) => self.b.ins().fdemote(types::F32, x),
                (Ty::F32, Ty::F64) => self.b.ins().fpromote(types::F64, x),
                _ => x,
            };
        }
        if from.is_float() && to.is_wide() {
            let x = if from == Ty::F32 {
                self.b.ins().fpromote(types::F64, x)
            } else {
                x
            };
            let signed = self.b.ins().iconst(types::I32, i64::from(to.is_signed()));
            let call = self.b.ins().call(from_float, &[self.ctxp, signed, x]);
            let lo = self.b.inst_results(call)[0];
            let hi = self
                .b
                .ins()
                .load(types::I64, MemFlags::trusted(), self.ctxp, 32);
            return self.b.ins().iconcat(lo, hi);
        }
        if from.is_float() {
            // Saturating (NaN → 0) through 64 bits, then clamp to `to`.
            let wide = if to == Ty::U64 || to == Ty::Usize {
                return self.b.ins().fcvt_to_uint_sat(types::I64, x);
            } else {
                self.b.ins().fcvt_to_sint_sat(types::I64, x)
            };
            if tt == types::I64 {
                return wide;
            }
            let (lo, hi) = range(to);
            let lo_v = self.b.ins().iconst(types::I64, lo as i64);
            let hi_v = self.b.ins().iconst(types::I64, hi as i64);
            let c1 = self.b.ins().smax(wide, lo_v);
            let c2 = self.b.ins().smin(c1, hi_v);
            return self.b.ins().ireduce(tt, c2);
        }
        if to.is_float() && from.is_wide() {
            let unsigned = self
                .b
                .ins()
                .iconst(types::I32, i64::from(!from.is_signed()));
            let (lo, hi) = self.b.ins().isplit(x);
            let call = if to == Ty::F32 {
                self.b.ins().call(to_f32, &[lo, hi, unsigned])
            } else {
                self.b.ins().call(to_f64, &[lo, hi, unsigned])
            };
            return self.b.inst_results(call)[0];
        }
        if to.is_float() {
            let signed = from.is_signed();
            return if signed {
                self.b.ins().fcvt_from_sint(tt, x)
            } else {
                self.b.ins().fcvt_from_uint(tt, x)
            };
        }
        if to == Ty::Bool {
            return x;
        }
        // int/bool → int.
        let (fb, tb) = (ft.bits(), tt.bits());
        if fb == tb {
            x
        } else if fb > tb {
            self.b.ins().ireduce(tt, x)
        } else if from.is_signed() {
            self.b.ins().sextend(tt, x)
        } else {
            self.b.ins().uextend(tt, x)
        }
    }
}

pub(crate) mod exec {
    //! The `unsafe` sites of the crate (#7, #7b, #7c, #7d of
    //! `docs/ffi/UNSAFE-INVENTORY.md`).
    //!
    //! SAFETY argument: `code` comes from `JITModule::get_finalized_function`
    //! for a function this crate declared with the signature
    //! `(*mut Ctx) -> R` or `(A, .., *mut Ctx) -> R`, and the module has been
    //! finalized and is kept alive by its `Compiled` or hot-swap `Version` for
    //! the duration of the call. Hot-swap entries check their exact IR
    //! parameter and return types before calling. The transmuted type matches
    //! that ABI signature exactly. `ctx` is a valid, exclusive `&mut Ctx`;
    //! compiled code only reads/writes its fields at
    //! the offsets of the `#[repr(C)]` layout (0..48); `arm` sets
    //! `stack_floor` from the current stack position before every call.
    #![allow(unsafe_code)]

    use super::Ctx;
    use ravum_lang_ir::interp::RunOutcome;
    use ravum_lang_ir::interp::{Host, HostVal};
    use ravum_lang_ir::ir::{drop_op_name, HostOpSig, Opaque};
    use ravum_lang_ir::scheduler::{self, Deadlines, Refusal, Relay};
    use std::collections::{BTreeMap, VecDeque};
    use std::sync::{mpsc::Sender, Arc};

    /// Arm the stack guard of `ctx` from the current stack position.
    fn arm(ctx: &mut Ctx) {
        let probe = 0u8;
        let sp = std::hint::black_box(&probe) as *const u8 as usize;
        let budget = if ctx.stack_budget == 0 {
            super::STACK_BUDGET
        } else {
            ctx.stack_budget
        };
        ctx.stack_floor = sp.saturating_sub(budget);
    }

    pub fn call<R>(code: *const u8, ctx: &mut Ctx) -> R {
        // SAFETY: `code` is a finalized function of signature `(*mut Ctx) -> R`
        // (module docs); the caller keeps its module alive across the call.
        let f: extern "C" fn(*mut Ctx) -> R = unsafe { std::mem::transmute(code) };
        arm(ctx);
        f(ctx as *mut Ctx)
    }

    /// Same argument, for a one-parameter entry `(A, *mut Ctx) -> R` (the
    /// hot-swap entry kinds check the IR signature before calling).
    pub fn call1<A, R>(code: *const u8, a: A, ctx: &mut Ctx) -> R {
        // SAFETY: as in `call`, with the signature `(A, *mut Ctx) -> R` checked by
        // the caller.
        let f: extern "C" fn(A, *mut Ctx) -> R = unsafe { std::mem::transmute(code) };
        arm(ctx);
        f(a, ctx as *mut Ctx)
    }

    /// Same argument, for the DSP entry `(state: usize, x: B, *mut Ctx) -> R`:
    /// `state` is the address of a live, exclusively borrowed, 16-byte aligned
    /// buffer at least as large as `State` (`StateInfo::size`); compiled code
    /// only accesses it at offsets inside that layout (bounds-checked
    /// indexing, fixed field offsets).
    pub fn call2<A, B, R>(code: *const u8, a: A, b: B, ctx: &mut Ctx) -> R {
        // SAFETY: as in `call`, with the signature `(A, B, *mut Ctx) -> R` checked
        // by the caller.
        let f: extern "C" fn(A, B, *mut Ctx) -> R = unsafe { std::mem::transmute(code) };
        arm(ctx);
        f(a, b, ctx as *mut Ctx)
    }

    /// Same argument, for the HostCall entry
    /// `(state: usize, op: u64, key: u64, value: f32, *mut Ctx) -> R`:
    /// `state` is the address of a live, exclusively borrowed, 16-byte aligned
    /// buffer at least as large as `State` (`StateInfo::size`); compiled code
    /// only accesses it at offsets inside that layout. The three scalar
    /// arguments and `R` match the exact IR signature checked by
    /// [`super::hot::EntryKind`] (private to the hot-swap engine).
    pub fn call4<A, B, C, D, R>(code: *const u8, a: A, b: B, c: C, d: D, ctx: &mut Ctx) -> R {
        // SAFETY: as in `call`, with the signature `(A, B, C, D, *mut Ctx) -> R`
        // checked by the caller.
        let f: extern "C" fn(A, B, C, D, *mut Ctx) -> R = unsafe { std::mem::transmute(code) };
        arm(ctx);
        f(a, b, c, d, ctx as *mut Ctx)
    }

    /// Environment of one run (`Ctx::out`): its output buffer, its heap
    /// (IR v1.3) and the interned texts.
    pub struct OutputSink {
        pub out: ravum_lang_ir::interp::Output,
        pub heap: ravum_lang_ir::heap::Heap,
        texts: *const String,
        n: usize,
        /// IR v1.20: the run's host and its table, when it has one. The
        /// pointer is valid for the whole run (`Compiled::run_with_host`).
        pub(crate) host: Option<(*mut (dyn Host + Send), Vec<HostOpSig>)>,
        /// IR v1.23: the message of a host fault (`Host::take_fault`),
        /// reported instead of the generic `CODE_HOST_FAULT` text.
        pub(crate) host_fault: Option<String>,
        /// Stop code naming the operation whose panic ended the run, or 0.
        pub(crate) panic_code: u32,
        /// That fault is only a wait another fiber may end.
        waiting: bool,
        /// IR v1.25: the scheduler, when the module has threads.
        pub(crate) fibers: Option<Fibers>,
        /// Per fiber: its root area (see `Ctx::roots_top`).
        roots: BTreeMap<u64, Vec<u128>>,
        /// Per fiber that may be without the turn: the top of its root area.
        tops: BTreeMap<u64, usize>,
        /// Argument words of the fibers that have not had a turn yet.
        pending: BTreeMap<u64, Vec<u64>>,
    }

    /// Run-wide side of the scheduler (RFC-IR-DET-SCHEDULER). It lives in the
    /// sink: like the heap and the output, only the fiber holding the
    /// relay's turn touches it.
    pub(crate) struct Fibers {
        pub relay: Arc<Relay>,
        /// Threads are started by the thread that owns their scope.
        pub launch: Sender<Option<Launch>>,
        /// Result words of ended fibers whose handle is not consumed.
        pub results: BTreeMap<u64, (u64, u64)>,
        /// Why a fiber other than the entry ended the program.
        pub stop: Option<RunOutcome>,
        /// IR v1.26: per thread, one FIFO queue of tasks per running
        /// `block_on`.
        pub tasks: BTreeMap<u64, Vec<VecDeque<Task>>>,
        /// The task that just gave the turn back is not finished.
        pub yielded: bool,
        pub clock: ravum_lang_ir::scheduler::Clock,
        /// Threads retrying a socket that was not ready (IRS-7).
        pub io_waiting: std::collections::BTreeSet<u64>,
        /// Per fiber: its open `task::timeout` calls.
        pub deadlines: BTreeMap<u64, Deadlines>,
        /// Per fiber: the fiber that runs it, when it is a task, and the
        /// `block_on` calls it has open.
        pub roles: BTreeMap<u64, (Option<u64>, u32)>,
        /// The run's remaining fuel, between two turns.
        pub fuel: u64,
    }

    pub(crate) struct Task {
        entry: usize,
        words: Vec<u64>,
        /// Started at its first turn.
        fiber: Option<u64>,
    }

    /// A fiber to start: plain words and addresses that live as long as the
    /// run (the code, the call table, the sink).
    pub(crate) struct Launch {
        id: u64,
        entry: usize,
        words: Vec<u64>,
        table: usize,
        out: usize,
    }

    impl OutputSink {
        pub fn new(texts: &[String]) -> Self {
            OutputSink {
                out: Default::default(),
                heap: Default::default(),
                texts: texts.as_ptr(),
                n: texts.len(),
                host: None,
                host_fault: None,
                panic_code: 0,
                waiting: false,
                fibers: None,
                roots: BTreeMap::new(),
                tops: BTreeMap::new(),
                pending: BTreeMap::new(),
            }
        }

        /// Make `ctx` run against this environment: its output, its heap and
        /// a root area for its fiber.
        pub(crate) fn attach(&mut self, ctx: &mut Ctx) {
            let area = self
                .roots
                .entry(ctx.fiber)
                .or_insert_with(|| vec![0; super::ROOT_UNITS]);
            ctx.roots_top = area.as_mut_ptr() as usize;
            ctx.roots_end = ctx.roots_top + area.len() * 16;
            ctx.out = self as *mut OutputSink as usize;
        }

        /// The running fiber is about to give the turn away: record how much
        /// of its root area is in use.
        fn publish_roots(&mut self, ctx: &Ctx) {
            self.tops.insert(ctx.fiber, ctx.roots_top);
        }

        /// Free the heap objects nothing names, if enough was allocated. The
        /// running fiber `ctx` has copied its locals to its root area;
        /// `extra` are the operands of the current instruction.
        fn collect_if_due(&mut self, ctx: &Ctx, extra: &[u64]) {
            if !self.heap.wants_collect() {
                return;
            }
            let mut roots = extra.to_vec();
            for (fiber, area) in &self.roots {
                let top = if *fiber == ctx.fiber {
                    Some(&ctx.roots_top)
                } else {
                    self.tops.get(fiber)
                };
                let used = top.map_or(0, |t| t.saturating_sub(area.as_ptr() as usize) / 16);
                for unit in &area[..used.min(area.len())] {
                    roots.extend([*unit as u64, (*unit >> 64) as u64]);
                }
            }
            roots.extend(self.pending.values().flatten());
            if let Some(f) = &self.fibers {
                roots.extend(f.results.values().flat_map(|&(lo, hi)| [lo, hi]));
                let queued = f.tasks.values().flatten().flatten();
                roots.extend(queued.flat_map(|t| t.words.iter().copied()));
            }
            if let Some((host, _)) = &self.host {
                // SAFETY: as in `host_call`: the host is borrowed for the
                // whole run and nothing else uses it during this call.
                let host = unsafe { &**host };
                host.retained_words(&mut |w| roots.push(w));
            }
            self.heap.collect(roots);
        }

        /// One host operation on argument words; `Ok((ok, low, high, message))`
        /// or `Err(code)` to stop the run.
        fn host_call(
            &mut self,
            op: u32,
            words: &[u64],
            io: &mut ravum_lang_ir::handles::IoCall,
            saved: &mut Option<Vec<HostVal>>,
        ) -> Result<(bool, u64, u64, u64), u32> {
            use ravum_lang_ir::ir::{HeapOp, HostTy};
            let Some((host, sigs)) = self.host.as_ref() else {
                return Err(super::CODE_HOST_FAULT);
            };
            let host = *host;
            let sig = sigs.get(op as usize).ok_or(super::CODE_HOST_FAULT)?.clone();
            let word_count: usize = sig
                .params
                .iter()
                .map(|kind| if *kind == HostTy::I128 { 2 } else { 1 })
                .sum();
            if word_count != words.len() {
                return Err(super::CODE_HOST_FAULT);
            }
            let bad = |_| super::CODE_BAD_HANDLE;
            // Snapshot once: a large outgoing body must not be copied from
            // the heap on every partial write or while waiting for a peer.
            let vals = if let Some(vals) = saved.take() {
                vals
            } else {
                let mut vals = Vec::with_capacity(sig.params.len());
                let mut words = words.iter().copied();
                let mut next = || words.next().ok_or(super::CODE_HOST_FAULT);
                for kind in &sig.params {
                    let w = next()?;
                    vals.push(match kind {
                        HostTy::Unit => HostVal::Unit,
                        HostTy::Bool => HostVal::Bool(w & 1 == 1),
                        HostTy::I64 => HostVal::I64(w as i64),
                        HostTy::I128 => HostVal::I128(((next()? as i128) << 64) | w as i128),
                        HostTy::VecI64 => HostVal::VecI64(self.heap.vec_i64(w).map_err(bad)?),
                        HostTy::U64 => HostVal::U64(w),
                        HostTy::F64 => HostVal::F64(f64::from_bits(w)),
                        HostTy::Str => HostVal::Str(self.heap.str(w).map_err(bad)?.to_string()),
                        HostTy::Handle(k) => HostVal::Handle(*k, w),
                        HostTy::StrVec => {
                            let n = self.heap.op(HeapOp::VecLen, w, 0).map_err(bad)?;
                            let mut items = Vec::with_capacity(n as usize);
                            for i in 0..n {
                                let h = self.heap.op(HeapOp::VecGet, w, i).map_err(bad)?;
                                items.push(self.heap.str(h).map_err(bad)?.to_string());
                            }
                            HostVal::StrVec(items)
                        }
                    });
                }
                vals
            };
            // `task::timeout` counts the time slept, on its virtual clock.
            if sig.name == "std::time::sleep_ms" {
                if let (Some(fibers), [HostVal::U64(ms)]) = (self.fibers.as_mut(), &vals[..]) {
                    fibers.clock.now = fibers.clock.now.saturating_add(*ms);
                }
            }
            // SAFETY: `host` points at the `&mut dyn Host` that
            // `run_with_host` borrows for the whole run; nothing else uses it
            // while compiled code runs on this thread.
            let std::task::Poll::Ready(answer) = (unsafe { (*host).poll_call(op, &vals, io) })
            else {
                *saved = Some(vals);
                return Err(super::CODE_IO_PENDING);
            };
            // SAFETY: as above.
            if let Some(fault) = unsafe { (*host).take_fault() } {
                self.host_fault = Some(format!("host operation `{}`: {fault}", sig.name));
                // SAFETY: as above.
                self.waiting = unsafe { (*host).take_wait() };
                return Err(super::CODE_HOST_FAULT);
            }
            match answer {
                Ok(v) if v.kind() == sig.ret => {
                    let mut high = 0;
                    let word = match v {
                        HostVal::Unit => 0,
                        HostVal::Bool(b) => b as u64,
                        HostVal::I64(x) => x as u64,
                        HostVal::I128(x) => {
                            high = (x >> 64) as u64;
                            x as u64
                        }
                        HostVal::VecI64(items) => {
                            let h = self.heap.op(HeapOp::VecNew, 0, 0).map_err(bad)?;
                            for x in items {
                                self.heap.op(HeapOp::VecPush, h, x as u64).map_err(bad)?;
                            }
                            h
                        }
                        HostVal::U64(x) => x,
                        HostVal::Handle(_, w) => w,
                        HostVal::F64(x) => x.to_bits(),
                        HostVal::Str(t) => self.heap.text(&t).map_err(bad)?,
                        HostVal::StrVec(items) => {
                            let h = self.heap.op(HeapOp::VecNew, 0, 0).map_err(bad)?;
                            for t in items {
                                let s = self.heap.text(&t).map_err(bad)?;
                                self.heap.op(HeapOp::VecPush, h, s).map_err(bad)?;
                            }
                            h
                        }
                    };
                    Ok((true, word, high, 0))
                }
                Ok(_) => Err(super::CODE_HOST_FAULT),
                Err(text) => Ok((false, 0, 0, self.heap.text(&text).map_err(bad)?)),
            }
        }

        fn text(&self, i: u64) -> Option<String> {
            if i as usize >= self.n {
                return None;
            }
            // SAFETY: `i < n`, and `texts`/`n` come from the message slice given to
            // `OutputSink::new`, which the caller keeps borrowed and unmodified while
            // the sink is used.
            Some(unsafe { (*self.texts.add(i as usize)).clone() })
        }
    }

    /// `rv_heap` operation codes beyond `HeapOp` (whose `as u32` values,
    /// indices in `HeapOp::ALL`, are below 64; checked by a test).
    pub const OP_TEXT: u32 = 64;
    pub const OP_OF_VALUE: u32 = 65;
    pub const OP_VEC_SET: u32 = 66;
    pub const OP_VEC_POP: u32 = 67;
    /// IR v1.6 maps: two results (the second, presence, in `ctx.scratch`).
    pub const OP_MAP_GET: u32 = 68;
    pub const OP_MAP_INSERT: u32 = 69;
    pub const OP_MAP_REMOVE: u32 = 70;
    /// IR v1.11: three string handles (receiver, from, to).
    pub const OP_STR_REPLACE: u32 = 71;
    pub const OP_PARSE_I64: u32 = 72;
    pub const OP_PARSE_F64: u32 = 73;
    /// IR v1.14 UI queue operations. All carry only portable 64-bit words.
    pub const OP_UI_NODE: u32 = 74;
    pub const OP_UI_RETIRE: u32 = 75;
    pub const OP_UI_BEGIN: u32 = 76;
    pub const OP_UI_DIR: u32 = 77;
    pub const OP_UI_LEN: u32 = 78;
    pub const OP_UI_STYLE: u32 = 79;
    pub const OP_UI_TEXT: u32 = 80;
    pub const OP_UI_END: u32 = 81;
    pub const OP_UI_SNAPSHOT: u32 = 82;
    /// IR v1.16 (registre v2) : `ui::emit_style_u32`, `ui::emit_style3`,
    /// `ui::emit_cursor`. `STYLE3` passe deux `f32` empaquetés dans `b`.
    pub const OP_UI_STYLE_U32: u32 = 83;
    pub const OP_UI_STYLE3: u32 = 84;
    pub const OP_UI_CURSOR: u32 = 85;

    fn scalar_text(kind: u64, bits: u64, high: u64) -> String {
        match kind {
            1 => (bits as i64).to_string(),
            2 => bits.to_string(),
            3 => f64::from_bits(bits).to_string(),
            4 => f32::from_bits(bits as u32).to_string(),
            7 => ((((high as u128) << 64) | bits as u128) as i128).to_string(),
            8 => (((high as u128) << 64) | bits as u128).to_string(),
            _ => (bits != 0).to_string(),
        }
    }

    fn wide_from_words(lo: u64, hi: u64) -> i128 {
        (((hi as u128) << 64) | lo as u128) as i128
    }

    fn wide_words(bits: i128) -> (u64, u64) {
        (bits as u64, (bits >> 64) as u64)
    }

    /// IR v1.10 wide print. Same ownership/safety contract as `rv_print`;
    /// printing is an I/O effect and is refused in real-time entries. The ABI
    /// carries two words rather than an I128 parameter (portable on Windows).
    pub extern "C" fn rv_print128(ctx: *mut Ctx, kind: u32, stream: u32, lo: u64, hi: u64) {
        // SAFETY: compiled code passes the `Ctx` of the running call, which only
        // this thread touches until the host function returns.
        let ctx = unsafe { &mut *ctx };
        if ctx.out == 0 {
            return;
        }
        // SAFETY: a non-zero `ctx.out` is the live `OutputSink` of the run; this
        // fiber holds the turn and no other reference to the sink is live.
        let sink = unsafe { &mut *(ctx.out as *mut OutputSink) };
        let bits = wide_from_words(lo, hi);
        let text = match kind {
            7 => bits.to_string(),
            8 => (bits as u128).to_string(),
            _ => return,
        };
        match stream {
            0 => sink.out.stdout.push_str(&text),
            1 => sink.out.stderr.push_str(&text),
            _ => sink.out.note.push_str(&text),
        }
    }

    /// Division/remainder helpers for the targets whose Cranelift lowering
    /// has no native scalar I128 path. The generated caller has already
    /// checked zero and signed MIN/-1 with the exact IR trap messages. Low word
    /// is returned, high word in `ctx.scratch`; no I128 crosses the host ABI.
    pub extern "C" fn rv_i128_divrem(
        ctx: *mut Ctx,
        op: u32,
        a_lo: u64,
        a_hi: u64,
        b_lo: u64,
        b_hi: u64,
    ) -> u64 {
        let a = wide_from_words(a_lo, a_hi);
        let b = wide_from_words(b_lo, b_hi);
        let r = match op {
            0 => a / b,
            1 => ((a as u128) / (b as u128)) as i128,
            2 => a % b,
            3 => ((a as u128) % (b as u128)) as i128,
            _ => unreachable!("invalid wide division operation"),
        };
        let (lo, hi) = wide_words(r);
        // SAFETY: the running call's own `Ctx`, as in `rv_print128`.
        let ctx = unsafe { &mut *ctx };
        ctx.scratch = hi;
        lo
    }

    /// Exact wide multiply and overflow flag. SAFETY: `ctx` is the exclusive
    /// running call context, as for `rv_heap`; `scratch`/`scratch2` are written.
    pub extern "C" fn rv_i128_mul(
        ctx: *mut Ctx,
        unsigned: u32,
        a_lo: u64,
        a_hi: u64,
        b_lo: u64,
        b_hi: u64,
    ) -> u64 {
        let a = wide_from_words(a_lo, a_hi);
        let b = wide_from_words(b_lo, b_hi);
        let (r, overflow) = if unsigned != 0 {
            let x = a as u128;
            let y = b as u128;
            (x.wrapping_mul(y) as i128, x.checked_mul(y).is_none())
        } else {
            (a.wrapping_mul(b), a.checked_mul(b).is_none())
        };
        let (lo, hi) = wide_words(r);
        // SAFETY: the running call's own `Ctx`, as in `rv_print128`.
        let ctx = unsafe { &mut *ctx };
        ctx.scratch = hi;
        ctx.scratch2 = u64::from(overflow);
        lo
    }

    pub extern "C" fn rv_i128_from_float(ctx: *mut Ctx, signed: u32, x: f64) -> u64 {
        let bits = if signed != 0 {
            x as i128
        } else {
            x as u128 as i128
        };
        let (lo, hi) = wide_words(bits);
        // SAFETY: the running call's own `Ctx`, as in `rv_print128`.
        let ctx = unsafe { &mut *ctx };
        ctx.scratch = hi;
        lo
    }

    pub extern "C" fn rv_i128_to_f32(lo: u64, hi: u64, unsigned: u32) -> f32 {
        let bits = wide_from_words(lo, hi);
        if unsigned != 0 {
            bits as u128 as f32
        } else {
            bits as f32
        }
    }

    pub extern "C" fn rv_i128_to_f64(lo: u64, hi: u64, unsigned: u32) -> f64 {
        let bits = wide_from_words(lo, hi);
        if unsigned != 0 {
            bits as u128 as f64
        } else {
            bits as f64
        }
    }

    /// Host function of every IR v1.3 heap instruction (site #7d). Same
    /// SAFETY argument as `rv_print`: `ctx` is the running call's exclusive
    /// `Ctx`, `ctx.out` is 0 or the caller's live `OutputSink`. Errors set
    /// `ctx.code` (the compiled code then stops): `trap` is the interned
    /// `index out of bounds` code; heap faults use the reserved codes.
    /// IR v1.20: the run's host as a raw pointer stored in the sink.
    /// SAFETY of the lifetime erasure: the pointer is only dereferenced by
    /// `rv_host_call` while `Compiled::run_with_host` keeps `host` mutably
    /// borrowed (the sink does not outlive that call).
    pub(crate) fn erase_host(host: &mut (dyn Host + Send)) -> *mut (dyn Host + Send + 'static) {
        let raw: *mut (dyn Host + Send + '_) = host;
        // SAFETY: only the trait object's lifetime changes, the fat pointer does
        // not; it is dereferenced only while the run borrows `host` (see above).
        unsafe { std::mem::transmute(raw) }
    }

    /// IR v1.20 (UI-D30): one host operation. Same SAFETY argument as
    /// `rv_heap`; `args` points at `n` initialized argument words in a
    /// writable caller stack slot with capacity `max(n, 1)`.
    pub extern "C" fn rv_host_call(ctx: *mut Ctx, op: u32, args: *mut u64, n: u32) -> u64 {
        // SAFETY: compiled code passes the `Ctx` of the running call (or fiber),
        // which only this thread touches.
        let ctx = unsafe { &mut *ctx };
        let holds_thread = op & HOLDS_THREAD != 0;
        let op = op & !HOLDS_THREAD;
        if ctx.out == 0 {
            ctx.code = super::CODE_NO_HEAP;
            return 0;
        }
        // IRS-2: the switches of `sync` in the publication, in its order.
        let (relay, name) = {
            // SAFETY: `ctx.out` was checked non-zero above; it is the run's live sink
            // and this fiber holds the turn (see `switch`).
            let sink = unsafe { &mut *(ctx.out as *mut OutputSink) };
            sink.publish_roots(ctx);
            // SAFETY: the live caller slot contains these argument words.
            sink.collect_if_due(ctx, unsafe { std::slice::from_raw_parts(args, n as usize) });
            let relay = sink.fibers.as_ref().map(|f| f.relay.clone());
            let sig = sink.host.as_ref().and_then(|(_, t)| t.get(op as usize));
            let name = sig.filter(|_| relay.is_some()).map(|s| s.name.clone());
            (relay, name.unwrap_or_default())
        };
        if let Some(r) = relay.as_ref().filter(|_| name == "std::sync::recv_ready") {
            if switch(ctx, r, Relay::yield_turn).is_err() {
                return 0;
            }
        }
        let mut io = ravum_lang_ir::handles::IoCall::default();
        let mut saved = None;
        let answer = loop {
            let (answer, fault) = {
                // SAFETY: as above; the previous borrow of the sink ended before any
                // switch.
                let sink = unsafe { &mut *(ctx.out as *mut OutputSink) };
                // SAFETY: the live caller slot contains these argument words.
                let words = unsafe { std::slice::from_raw_parts(args, n as usize) };
                let moved = io.moved();
                let answer = sink.host_call(op, words, &mut io, &mut saved);
                if matches!(answer, Err(super::CODE_IO_PENDING)) {
                    let Some(task) = sink.fibers.as_ref().map(|f| {
                        !holds_thread
                            && f.roles
                                .get(&ctx.fiber)
                                .is_some_and(|(executor, open)| executor.is_some() || *open > 0)
                    }) else {
                        sink.host_fault = Some("pending I/O without a scheduler".into());
                        break Err(super::CODE_HOST_FAULT);
                    };
                    if ctx.fuel == 0 {
                        ctx.code = super::CODE_FUEL;
                        return 0;
                    }
                    ctx.fuel -= 1;
                    // Not `relay_of`: it would read the sink borrowed above.
                    let Some(r) = relay.clone() else {
                        ctx.code = super::CODE_HOST_FAULT;
                        return 0;
                    };
                    if !task {
                        // A thread, not a task: the other threads run first.
                        if let Some(f) = &mut sink.fibers {
                            ravum_lang_ir::scheduler::thread_io_wait(
                                &r,
                                &mut f.io_waiting,
                                ctx.fiber,
                                io.moved() > moved,
                            );
                        }
                        // The sink and argument borrows end before handing off.
                        if switch(ctx, &r, Relay::yield_turn).is_err() {
                            return 0;
                        }
                        continue;
                    }
                    // The sink and argument borrows end before handing off.
                    suspend(ctx, &r, true);
                    if ctx.code != 0 {
                        return 0;
                    }
                    if deadlines(ctx).is_some_and(|(d, _)| d.cancelled()) {
                        // The call is abandoned: its outputs are never read.
                        return 0;
                    }
                    continue;
                }
                if let Some(f) = &mut sink.fibers {
                    f.io_waiting.remove(&ctx.fiber);
                }
                if !std::mem::take(&mut sink.waiting) || relay.is_none() {
                    break answer;
                }
                (answer, sink.host_fault.take())
            };
            let Some(r) = &relay else { break answer };
            match switch(ctx, r, Relay::park) {
                Ok(()) => {}
                // No fiber can go on: the entry reports it (IRS-4).
                Err(Refusal::Deadlock { .. }) if ctx.fiber == 0 => {
                    // SAFETY: as above; no other borrow of the sink is live here.
                    let sink = unsafe { &mut *(ctx.out as *mut OutputSink) };
                    sink.host_fault = fault;
                    break answer;
                }
                Err(_) => return 0,
            }
        };
        if let (Some(r), Ok(_)) = (&relay, &answer) {
            let sent = name == "std::sync::send";
            if sent || name == drop_op_name(Opaque::SenderI64) {
                if r.wake_all(ctx.fiber).is_err() {
                    ctx.code = super::CODE_RELAY;
                    return 0;
                }
                if sent && switch(ctx, r, Relay::yield_turn).is_err() {
                    return 0;
                }
            }
        }
        match answer {
            Ok((ok, value, high, message)) => {
                // SAFETY: the argument borrow has ended, and even a nullary
                // call reserves one aligned writable word in that slot.
                unsafe { args.write(high) };
                ctx.scratch = ok as u64;
                ctx.scratch2 = message;
                value
            }
            Err(code) => {
                ctx.code = code;
                ctx.scratch = op as u64;
                0
            }
        }
    }

    /// Let the relay choose the next fiber and wait for the turn. After an
    /// error the run is over: `code` is set and the sink belongs to another.
    ///
    /// SAFETY of the sink accesses here and in `rv_spawn`, `rv_join`,
    /// `run_fiber`: the sink outlives the scope of all fibers; a fiber only
    /// touches it between taking the turn and giving it back, no reference
    /// to it is kept across a switch, and the relay's mutex orders each
    /// access after those of the previous holder.
    fn switch(
        ctx: &mut Ctx,
        relay: &Relay,
        wait: fn(&Relay, u64) -> Result<(), Refusal>,
    ) -> Result<(), Refusal> {
        let out = ctx.out as *mut OutputSink;
        // SAFETY: see the function docs; `switch` is only reached with a relay,
        // which comes from a non-null sink.
        if let Some(f) = unsafe { &mut (*out).fibers } {
            f.fuel = ctx.fuel;
        }
        if let Err(reason) = wait(relay, ctx.fiber) {
            ctx.code = super::CODE_RELAY;
            return Err(reason);
        }
        // SAFETY: as above; this fiber got its turn back.
        if let Some(f) = unsafe { &(*out).fibers } {
            ctx.fuel = f.fuel;
        }
        Ok(())
    }

    /// Stop this fiber with a fault text (it holds the turn, or nobody can).
    fn fault(ctx: &mut Ctx, text: String) -> u64 {
        // SAFETY: see `switch`.
        unsafe { (*(ctx.out as *mut OutputSink)).host_fault = Some(text) };
        ctx.code = super::CODE_HOST_FAULT;
        0
    }

    fn publish_roots(ctx: &Ctx) {
        if ctx.out != 0 {
            // SAFETY: see `switch`.
            unsafe { (*(ctx.out as *mut OutputSink)).publish_roots(ctx) };
        }
    }

    fn relay_of(ctx: &Ctx) -> Option<Arc<Relay>> {
        if ctx.out == 0 {
            return None;
        }
        // SAFETY: see `switch`.
        let fibers = unsafe { &(*(ctx.out as *const OutputSink)).fibers };
        fibers.as_ref().map(|f| f.relay.clone())
    }

    /// A new fiber for `entry` on `words`, not yet given a turn.
    fn start(
        ctx: &mut Ctx,
        relay: &Relay,
        entry: usize,
        words: Vec<u64>,
        task: bool,
    ) -> Option<u64> {
        let registered = if task {
            relay.register_task(ctx.fiber)
        } else {
            relay.register(ctx.fiber)
        };
        let id = match registered {
            Ok(id) => id,
            Err(Refusal::Limit) => {
                fault(ctx, scheduler::limit_text());
                return None;
            }
            Err(_) => {
                ctx.code = super::CODE_RELAY;
                return None;
            }
        };
        // SAFETY: see `switch`.
        unsafe {
            (*(ctx.out as *mut OutputSink))
                .pending
                .insert(id, words.clone())
        };
        let launch = Launch {
            id,
            entry,
            words,
            table: ctx.table,
            out: ctx.out,
        };
        // SAFETY: see `switch`.
        let fibers = unsafe { &(*(ctx.out as *const OutputSink)).fibers };
        let sent = fibers
            .as_ref()
            .is_some_and(|f| f.launch.send(Some(launch)).is_ok());
        if !sent {
            relay.stop(Refusal::WorkerStart);
        }
        Some(id)
    }

    /// IR v1.25: start `entry` (a fiber adapter of this module) on the `n`
    /// argument words at `args`, a live slot of the caller.
    pub extern "C" fn rv_spawn(ctx: *mut Ctx, entry: usize, args: *const u64, n: u32) -> u64 {
        // SAFETY: compiled code passes the `Ctx` of the running fiber.
        let ctx = unsafe { &mut *ctx };
        publish_roots(ctx);
        let Some(relay) = relay_of(ctx) else {
            ctx.code = super::CODE_HOST_FAULT;
            return 0;
        };
        // SAFETY: `n` initialized words, copied before returning.
        let words = unsafe { std::slice::from_raw_parts(args, n as usize) }.to_vec();
        let Some(id) = start(ctx, &relay, entry, words, false) else {
            return 0;
        };
        if switch(ctx, &relay, Relay::yield_turn).is_err() {
            return 0;
        }
        scheduler::handle_word(id)
    }

    /// IR v1.25: wait for a fiber, consume its handle, and return its result
    /// (the high word at `high`, a live slot of the caller).
    pub extern "C" fn rv_join(ctx: *mut Ctx, handle: u64, high: *mut u64) -> u64 {
        // SAFETY: compiled code passes the `Ctx` of the running fiber.
        let ctx = unsafe { &mut *ctx };
        publish_roots(ctx);
        let Some(relay) = relay_of(ctx) else {
            ctx.code = super::CODE_HOST_FAULT;
            return 0;
        };
        let id = scheduler::handle_id(handle);
        if !relay.knows(id) {
            return fault(ctx, scheduler::JOIN_CONSUMED.into());
        }
        if switch(ctx, &relay, Relay::yield_turn).is_err() {
            return 0;
        }
        loop {
            match relay.take_finished(ctx.fiber, id) {
                Ok(true) => break,
                Ok(false) => {}
                Err(_) => {
                    ctx.code = super::CODE_RELAY;
                    return 0;
                }
            }
            match switch(ctx, &relay, Relay::park) {
                Ok(()) => {}
                Err(Refusal::Deadlock { seed }) if ctx.fiber == 0 => {
                    return fault(ctx, scheduler::join_deadlock_text(seed));
                }
                Err(_) => return 0,
            }
        }
        // SAFETY: see `switch`.
        let fibers = unsafe { &mut (*(ctx.out as *mut OutputSink)).fibers };
        let Some((lo, hi)) = fibers.as_mut().and_then(|f| f.results.remove(&id)) else {
            return fault(ctx, "ended thread without a result".into());
        };
        // SAFETY: one aligned writable word of the caller.
        unsafe { high.write(hi) };
        lo
    }

    /// Set in the operation number of a call that keeps its thread's tasks
    /// waiting (`Inst::HostOpCall::holds_thread`).
    pub const HOLDS_THREAD: u32 = 1 << 31;

    pub const TASK_ENTER: u32 = 0;
    pub const TASK_YIELD: u32 = 1;
    pub const TASK_LEAVE: u32 = 2;

    /// The scheduler state, for the fiber holding the turn. The result borrows
    /// `ctx`, so it cannot be kept across a switch.
    ///
    /// SAFETY: see `switch`.
    fn fibers(ctx: &mut Ctx) -> Option<&mut Fibers> {
        // SAFETY: see `switch`. Every caller holds a relay obtained through
        // `relay_of`, so `ctx.out` is not null, and holds the turn.
        unsafe { (*(ctx.out as *mut OutputSink)).fibers.as_mut() }
    }

    /// The queues of the thread this fiber is, or runs on.
    fn queues<'a>(ctx: &'a mut Ctx, relay: &Relay) -> Option<&'a mut Vec<VecDeque<Task>>> {
        let thread = relay.thread_of(ctx.fiber);
        fibers(ctx).map(|f| f.tasks.entry(thread).or_default())
    }

    fn queued(ctx: &mut Ctx, relay: &Relay) -> usize {
        queues(ctx, relay)
            .and_then(|q| q.last())
            .map_or(0, |q| q.len())
    }

    /// Give each queued task of the innermost `block_on` one turn (CONC-6.2).
    fn task_round(ctx: &mut Ctx, relay: &Relay, mut progressed: bool) -> bool {
        for _ in 0..queued(ctx, relay) {
            let next = queues(ctx, relay)
                .and_then(|q| q.last_mut())
                .and_then(|q| q.pop_front());
            let Some(mut task) = next else { break };
            let id = match task.fiber {
                Some(id) => id,
                None => {
                    let words = std::mem::take(&mut task.words);
                    let me = ctx.fiber;
                    let Some(id) = start(ctx, relay, task.entry, words, true) else {
                        return false;
                    };
                    if let Some(f) = fibers(ctx) {
                        f.roles.insert(id, (Some(me), 0));
                    }
                    id
                }
            };
            task.fiber = Some(id);
            let fuel = ctx.fuel;
            if let Some(f) = fibers(ctx) {
                f.yielded = false;
                f.fuel = fuel;
            }
            match relay.hand(ctx.fiber, id) {
                Ok(()) => {}
                // Every thread waits, this one inside a task: only the entry
                // reports it (IRS-4).
                Err(Refusal::Deadlock { seed }) if ctx.fiber == 0 => {
                    fault(ctx, scheduler::task_deadlock_text(seed));
                    return false;
                }
                Err(_) => {
                    ctx.code = super::CODE_RELAY;
                    return false;
                }
            }
            let ended = fibers(ctx).map(|f| (f.fuel, std::mem::take(&mut f.yielded)));
            if let Some((fuel, yielded)) = ended {
                ctx.fuel = fuel;
                if yielded {
                    if let Some(q) = queues(ctx, relay).and_then(|q| q.last_mut()) {
                        q.push_back(task);
                    }
                } else {
                    progressed = true;
                }
            }
        }
        let thread = relay.thread_of(ctx.fiber);
        if let Some(f) = fibers(ctx) {
            f.clock.end_round(thread, progressed);
        }
        true
    }

    /// IR v1.26: `block_on` begins or ends, or the running task yields.
    pub extern "C" fn rv_task(ctx: *mut Ctx, op: u32) {
        // SAFETY: compiled code passes the `Ctx` of the running fiber.
        let ctx = unsafe { &mut *ctx };
        publish_roots(ctx);
        let Some(relay) = relay_of(ctx) else {
            ctx.code = super::CODE_HOST_FAULT;
            return;
        };
        let me = ctx.fiber;
        match op {
            TASK_ENTER => {
                if let Some(f) = fibers(ctx) {
                    f.tasks
                        .entry(relay.thread_of(me))
                        .or_default()
                        .push(VecDeque::new());
                    f.deadlines.entry(me).or_default().enter_executor();
                    f.clock.enter_executor(relay.thread_of(me));
                    f.roles.entry(me).or_insert((None, 0)).1 += 1;
                }
            }
            TASK_YIELD => suspend(ctx, &relay, false),
            _ => {
                // The main future just finished: that round made progress.
                let mut main_finished = true;
                while queued(ctx, &relay) > 0 {
                    if !task_round(ctx, &relay, std::mem::take(&mut main_finished)) {
                        return;
                    }
                }
                if let Some(f) = fibers(ctx) {
                    if let Some(q) = f.tasks.get_mut(&relay.thread_of(me)) {
                        q.pop();
                    }
                    f.deadlines.entry(me).or_default().leave_executor();
                    f.clock.leave_executor(relay.thread_of(me));
                    if let Some(role) = f.roles.get_mut(&me) {
                        role.1 = role.1.saturating_sub(1);
                    }
                }
            }
        }
    }

    pub const TIMEOUT_ENTER: u32 = 0;
    pub const TIMEOUT_LEAVE: u32 = 1;
    pub const TIMEOUT_CANCELLED: u32 = 2;

    fn deadlines(ctx: &mut Ctx) -> Option<(&mut Deadlines, u64)> {
        let fiber = ctx.fiber;
        fibers(ctx).map(|f| (f.deadlines.entry(fiber).or_default(), f.clock.now))
    }

    /// Give the turn to the next task, or run a round as the executor.
    fn task_yield(ctx: &mut Ctx, relay: &Relay) {
        let me = ctx.fiber;
        let role = fibers(ctx).and_then(|f| f.roles.get(&me).copied());
        match role {
            Some((Some(executor), 0)) => {
                let fuel = ctx.fuel;
                if let Some(f) = fibers(ctx) {
                    f.yielded = true;
                    f.fuel = fuel;
                }
                if relay.hand(me, executor).is_err() {
                    ctx.code = super::CODE_RELAY;
                } else if let Some(fuel) = fibers(ctx).map(|f| f.fuel) {
                    ctx.fuel = fuel;
                }
            }
            _ => {
                task_round(ctx, relay, false);
            }
        }
    }

    /// Wait for the next turn, unless a deadline cancels the future instead.
    fn suspend(ctx: &mut Ctx, relay: &Relay, on_io: bool) {
        let Some((d, now)) = deadlines(ctx) else {
            return;
        };
        if d.before_wait(now) {
            return;
        }
        let waiting = on_io || d.any();
        let thread = relay.thread_of(ctx.fiber);
        if let Some(f) = fibers(ctx) {
            if waiting {
                f.clock.waiting.insert(thread);
            }
        }
        task_yield(ctx, relay);
        if ctx.code == 0 {
            if let Some((d, now)) = deadlines(ctx) {
                d.after_wait(now);
            }
        }
    }

    /// IR v1.27: `TimeoutEnter`, `TimeoutLeave` and `Cancelled`.
    pub extern "C" fn rv_timeout(ctx: *mut Ctx, op: u32, arg: u64) -> u64 {
        // SAFETY: compiled code passes the `Ctx` of the running fiber.
        let ctx = unsafe { &mut *ctx };
        let Some((d, now)) = deadlines(ctx) else {
            ctx.code = super::CODE_HOST_FAULT;
            return 0;
        };
        match op {
            TIMEOUT_ENTER => d.enter(arg, now),
            TIMEOUT_LEAVE => return u64::from(d.leave(now)),
            _ => return u64::from(d.cancelled()),
        }
        0
    }

    /// IR v1.26: queue a task; same arguments as `rv_spawn`.
    pub extern "C" fn rv_task_spawn(ctx: *mut Ctx, entry: usize, args: *const u64, n: u32) {
        // SAFETY: compiled code passes the `Ctx` of the running fiber.
        let ctx = unsafe { &mut *ctx };
        let Some(relay) = relay_of(ctx) else {
            ctx.code = super::CODE_HOST_FAULT;
            return;
        };
        // SAFETY: `n` initialized words, copied before returning.
        let words = unsafe { std::slice::from_raw_parts(args, n as usize) }.to_vec();
        match queues(ctx, &relay).and_then(|q| q.last_mut()) {
            Some(queue) => queue.push_back(Task {
                entry,
                words,
                fiber: None,
            }),
            None => ctx.code = super::CODE_SPAWN_OUTSIDE,
        }
    }

    /// Body of a fiber's native thread.
    pub(crate) fn run_fiber(launch: Launch, relay: &Relay, messages: &[String]) {
        // A Rust panic here must not leave the others waiting for their turn.
        let guard = super::EndRun(relay);
        if relay.enter(launch.id).is_ok() {
            let out = launch.out as *mut OutputSink;
            let mut ctx = Ctx {
                code: 0,
                depth: 0,
                fuel: 0,
                table: launch.table,
                out: 0,
                scratch: 0,
                scratch2: 0,
                stack_floor: 0,
                stack_budget: 0,
                fiber: launch.id,
                roots_top: 0,
                roots_end: 0,
                site: 0,
            };
            {
                // SAFETY: see `switch`.
                let sink = unsafe { &mut *out };
                ctx.fuel = sink.fibers.as_ref().map_or(0, |f| f.fuel);
                sink.pending.remove(&launch.id);
                sink.attach(&mut ctx);
            }
            let words = launch.words.as_ptr() as usize;
            let lo = call1::<usize, u64>(launch.entry as *const u8, words, &mut ctx);
            if ctx.code != super::CODE_RELAY {
                // SAFETY: see `switch`; this fiber still holds the turn.
                let sink = unsafe { &mut *out };
                let fault = sink.host_fault.take();
                sink.roots.remove(&launch.id);
                sink.tops.remove(&launch.id);
                let mut executor = None;
                if let Some(f) = &mut sink.fibers {
                    f.fuel = ctx.fuel;
                    executor = f.roles.remove(&launch.id).and_then(|r| r.0);
                    if ctx.code != 0 {
                        // CONC-2.6: this ends the program, from any thread.
                        let unit = ravum_lang_ir::interp::Val::Unit;
                        let r = super::decode_outcome(&ctx, unit, messages);
                        f.stop = Some(super::with_fault(r, fault));
                        sink.panic_code = super::stops::panic_code(&ctx);
                    } else if executor.is_none() {
                        f.results.insert(launch.id, (lo, ctx.scratch));
                    }
                }
                if ctx.code != 0 {
                    relay.cancel();
                } else if let Some(to) = executor {
                    let _ = relay.retire(launch.id, to);
                } else {
                    let _ = relay.finish(launch.id);
                }
            }
        }
        std::mem::forget(guard);
    }

    pub extern "C" fn rv_heap(ctx: *mut Ctx, op: u32, a: u64, b: u64, c: u64, trap: u32) -> u64 {
        use ravum_lang_ir::heap::HeapStop;
        // SAFETY: compiled code passes the `Ctx` of the running call or fiber,
        // which only this thread touches.
        let ctx = unsafe { &mut *ctx };
        if ctx.out == 0 {
            ctx.code = super::CODE_NO_HEAP;
            return 0;
        }
        // SAFETY: `ctx.out` was checked non-zero; it is the run's live sink, this
        // fiber holds the turn and no other borrow of the sink is live.
        let sink = unsafe { &mut *(ctx.out as *mut OutputSink) };
        sink.collect_if_due(ctx, &[a, b, c]);
        let r = match op {
            OP_TEXT => match sink.text(a) {
                Some(t) => sink.heap.text(&t),
                None => Err(HeapStop::Fault("invalid object handle")),
            },
            OP_OF_VALUE => sink.heap.text(&scalar_text(a, b, c)),
            OP_STR_REPLACE => sink.heap.str_replace(a, b, c),
            OP_PARSE_I64 | OP_PARSE_F64 => {
                let ty = if op == OP_PARSE_I64 {
                    super::Ty::I64
                } else {
                    super::Ty::F64
                };
                sink.heap.str_parse(a, ty).map(|(value, message)| {
                    ctx.scratch = message;
                    value
                })
            }
            OP_UI_NODE => sink
                .out
                .ui
                .node(a)
                .map_err(ravum_lang_ir::heap::HeapStop::Ui),
            OP_UI_RETIRE => sink
                .out
                .ui
                .retire(a)
                .map(u64::from)
                .map_err(ravum_lang_ir::heap::HeapStop::Ui),
            OP_UI_BEGIN => sink
                .out
                .ui
                .begin(a)
                .map(|_| 0)
                .map_err(ravum_lang_ir::heap::HeapStop::Ui),
            OP_UI_DIR => sink
                .out
                .ui
                .dir(a, b as u32)
                .map(|_| 0)
                .map_err(ravum_lang_ir::heap::HeapStop::Ui),
            OP_UI_LEN => sink
                .out
                .ui
                .len(a, b as u32, (b >> 32) as u32, f32::from_bits(c as u32))
                .map(|_| 0)
                .map_err(ravum_lang_ir::heap::HeapStop::Ui),
            OP_UI_STYLE => sink
                .out
                .ui
                .style(a, b as u32, f32::from_bits(c as u32))
                .map(|_| 0)
                .map_err(ravum_lang_ir::heap::HeapStop::Ui),
            OP_UI_STYLE_U32 => sink
                .out
                .ui
                .style_u32(a, b as u32, c as u32)
                .map(|_| 0)
                .map_err(ravum_lang_ir::heap::HeapStop::Ui),
            OP_UI_STYLE3 => sink
                .out
                .ui
                .style3(
                    a,
                    b as u32,
                    f32::from_bits(c as u32),
                    f32::from_bits((c >> 32) as u32),
                    0.0,
                )
                .map(|_| 0)
                .map_err(ravum_lang_ir::heap::HeapStop::Ui),
            OP_UI_CURSOR => sink
                .out
                .ui
                .cursor(a, b as u32)
                .map(|_| 0)
                .map_err(ravum_lang_ir::heap::HeapStop::Ui),
            OP_UI_TEXT => match sink.heap.str(b) {
                Ok(text) => sink
                    .out
                    .ui
                    .text(a, text)
                    .map(|_| 0)
                    .map_err(ravum_lang_ir::heap::HeapStop::Ui),
                Err(_) => Err(ravum_lang_ir::heap::HeapStop::Fault("not a string")),
            },
            OP_UI_END => sink
                .out
                .ui
                .end(a)
                .map(|_| 0)
                .map_err(ravum_lang_ir::heap::HeapStop::Ui),
            OP_UI_SNAPSHOT => match sink.out.ui.snapshot() {
                Ok(text) => sink.heap.text(&text),
                Err(e) => Err(ravum_lang_ir::heap::HeapStop::Ui(e)),
            },
            OP_VEC_SET => sink.heap.vec_set(a, b, c).map(|_| 0),
            OP_VEC_POP => sink.heap.vec_pop(a).map(|(p, w)| {
                ctx.scratch = p as u64;
                w
            }),
            OP_MAP_GET | OP_MAP_INSERT | OP_MAP_REMOVE => {
                let r = match op {
                    OP_MAP_GET => sink.heap.map_get(a, b),
                    OP_MAP_INSERT => sink.heap.map_insert(a, b, c),
                    _ => sink.heap.map_remove(a, b),
                };
                r.map(|(p, w)| {
                    ctx.scratch = p as u64;
                    w
                })
            }
            k => match ravum_lang_ir::ir::HeapOp::ALL.get(k as usize) {
                Some(o) => sink.heap.op(*o, a, b),
                None => Err(HeapStop::Fault("invalid object handle")),
            },
        };
        match r {
            Ok(v) => v,
            Err(HeapStop::IndexOutOfBounds { len, index }) => {
                ctx.site = trap;
                ctx.code = super::CODE_VEC_OOB;
                ctx.scratch = len;
                ctx.scratch2 = index;
                0
            }
            Err(HeapStop::Panic(m)) => {
                ctx.site = trap;
                ctx.code = super::CODE_HEAP_PANIC;
                // An unlisted text cannot happen (the heap only panics with
                // these); it would be reported as the first one, never lost.
                ctx.scratch = super::HEAP_PANICS.iter().position(|t| *t == m).unwrap_or(0) as u64;
                0
            }
            Err(HeapStop::Fault(m)) => {
                ctx.code = if m == "heap limit" {
                    super::CODE_HEAP_LIMIT
                } else {
                    super::CODE_BAD_HANDLE
                };
                0
            }
            Err(HeapStop::Ui(e)) => {
                ctx.site = trap;
                ctx.code = super::CODE_UI_PANIC;
                ctx.scratch = u64::from(e.code());
                0
            }
        }
    }

    /// Host function called by compiled `Inst::Print` (site #7d).
    ///
    /// SAFETY argument: compiled code passes its own `ctx`, the exclusive
    /// `&mut Ctx` of the running call (see `call*`). `ctx.out` is 0 or the
    /// address of an `OutputSink` that lives on the caller's stack for the
    /// whole call (`run_with_output`, `RtRunner::run_nullary_with_output`,
    /// `RtRunner::run_host_with_output`) and that nothing else touches
    /// meanwhile; its `texts` slice is the
    /// message table borrowed for the same duration, and a text index is
    /// checked against its length (an out-of-range index prints nothing).
    pub extern "C" fn rv_print(ctx: *mut Ctx, kind: u32, stream: u32, bits: u64) {
        // SAFETY: compiled code passes the `Ctx` of the running call or fiber.
        let ctx = unsafe { &mut *ctx };
        if ctx.out == 0 {
            return;
        }
        // SAFETY: `ctx.out` was checked non-zero; see the function docs.
        let sink = unsafe { &mut *(ctx.out as *mut OutputSink) };
        let text = match kind {
            0 => match sink.text(bits) {
                Some(t) => t,
                None => return,
            },
            6 => match sink.heap.str(bits) {
                Ok(s) => s.to_string(),
                Err(_) => {
                    // Fail closed: never print nothing for a freed string.
                    ctx.code = super::CODE_BAD_HANDLE;
                    return;
                }
            },
            k => scalar_text(k as u64, bits, 0),
        };
        match stream {
            0 => sink.out.stdout.push_str(&text),
            1 => sink.out.stderr.push_str(&text),
            _ => sink.out.note.push_str(&text),
        }
    }
}

impl Compiled {
    /// Run `entry` (no parameters) natively.
    pub fn run(&self, entry: &str, fuel: u64) -> RunOutcome {
        // A run always has its environment (output, heap); the output is
        // dropped here.
        self.run_with_output(entry, fuel).0
    }

    /// [`Compiled::run_with_output`] with the application host (IR v1.20,
    /// UI-D30). The host's table must equal the module's, else the run is
    /// refused before the first instruction (same rule as the interpreter).
    pub fn run_with_host(
        &self,
        entry: &str,
        fuel: u64,
        host: &mut (dyn ravum_lang_ir::interp::Host + Send),
    ) -> (RunOutcome, ravum_lang_ir::interp::Output) {
        self.run_with_host_seeded(entry, fuel, host, 0)
    }

    /// [`Compiled::run_with_host`] with the seed that orders the threads: the
    /// same order as the interpreter and the publication (IRS-3).
    pub fn run_with_host_seeded(
        &self,
        entry: &str,
        fuel: u64,
        host: &mut (dyn ravum_lang_ir::interp::Host + Send),
        seed: u64,
    ) -> (RunOutcome, ravum_lang_ir::interp::Output) {
        let Some(want) = &self.ir.host else {
            return self.run_inner(entry, fuel, None, seed);
        };
        if host.table() != want {
            return (
                RunOutcome::Fault(format!(
                    "host table mismatch: module expects `{}`, host provides `{}`",
                    want.version,
                    host.table().version
                )),
                Default::default(),
            );
        }
        let raw = exec::erase_host(host);
        self.run_inner(entry, fuel, Some((raw, want.ops.clone())), seed)
    }

    /// [`Compiled::run`], also returning what the program printed.
    pub fn run_with_output(
        &self,
        entry: &str,
        fuel: u64,
    ) -> (RunOutcome, ravum_lang_ir::interp::Output) {
        if self.ir.host.is_some() {
            return (
                RunOutcome::Fault("module needs host operations but no host was given".into()),
                Default::default(),
            );
        }
        self.run_inner(entry, fuel, None, 0)
    }

    fn run_inner(
        &self,
        entry: &str,
        fuel: u64,
        host: Option<(
            *mut (dyn ravum_lang_ir::interp::Host + Send),
            Vec<ravum_lang_ir::ir::HostOpSig>,
        )>,
        seed: u64,
    ) -> (RunOutcome, ravum_lang_ir::interp::Output) {
        let Some(id) = self.ir.func_id(entry) else {
            return (
                RunOutcome::Fault(format!("no function `{entry}`")),
                Default::default(),
            );
        };
        let f = &self.ir.functions[id as usize];
        if f.params != 0 {
            return (
                RunOutcome::Fault(format!("`{entry}` takes arguments")),
                Default::default(),
            );
        }
        let code = if f.ret.is_wide() {
            self.host_table[id as usize]
        } else {
            self.table[id as usize]
        } as *const u8;
        let mut sink = exec::OutputSink::new(&self.messages);
        sink.host = host;
        let mut ctx = Ctx {
            code: 0,
            depth: 0,
            fuel,
            table: self.table.as_ptr() as usize,
            out: 0,
            scratch: 0,
            scratch2: 0,
            stack_floor: 0,
            stack_budget: 0,
            fiber: 0,
            roots_top: 0,
            roots_end: 0,
            site: 0,
        };
        let threads = first_thread_use(&self.ir).is_some().then_some(seed);
        let r = run_entry(code, &mut ctx, &mut sink, threads, f.ret, &self.messages);
        let r = finish_ui(r, &sink.out);
        sink.out.panic_at = stops::line_of(&self.lines, sink.panic_code);
        (with_note(r, &sink.out), sink.out)
    }
}

/// One run of a no-argument entry writing to `sink`. `threads` is the
/// scheduler seed of a module that starts threads or tasks: every fiber is
/// joined before this returns, so no suspended stack outlives the call.
pub(crate) fn run_entry(
    code: *const u8,
    ctx: &mut Ctx,
    sink: &mut exec::OutputSink,
    threads: Option<u64>,
    ret: Ty,
    messages: &[String],
) -> RunOutcome {
    let scheduler = threads.map(|seed| {
        let (launch, launches) = std::sync::mpsc::channel();
        let relay = std::sync::Arc::new(Relay::new(seed));
        sink.fibers = Some(exec::Fibers {
            relay: relay.clone(),
            launch: launch.clone(),
            results: BTreeMap::new(),
            stop: None,
            tasks: BTreeMap::new(),
            yielded: false,
            clock: Default::default(),
            io_waiting: Default::default(),
            deadlines: BTreeMap::new(),
            roles: BTreeMap::new(),
            fuel: ctx.fuel,
        });
        (relay, launch, launches)
    });
    sink.attach(ctx);
    let r = match scheduler {
        Some((relay, launch, launches)) => {
            let code = code as usize;
            let entry_ctx = &mut *ctx;
            let main = move || call_nullary(code as *const u8, entry_ctx, ret, messages);
            run_fibers(&relay, launch, launches, messages, main)
        }
        None => call_nullary(code, ctx, ret, messages),
    };
    ctx.out = 0;
    let r = with_fault(r, sink.host_fault.take());
    // A thread ended the program while the entry was waiting.
    if let Some(stop) = sink.fibers.take().and_then(|f| f.stop) {
        return stop;
    }
    sink.panic_code = stops::panic_code(ctx);
    r
}

/// Ends the run when dropped, so that no fiber waits for a turn forever.
struct EndRun<'a>(&'a Relay);

impl Drop for EndRun<'_> {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// Run `main` as the entry fiber. The calling thread owns the scope of all
/// fibers and starts them on request: none outlives this call, and no
/// lifetime has to be erased to start one from compiled code.
fn run_fibers(
    relay: &Relay,
    launch: Sender<Option<exec::Launch>>,
    launches: Receiver<Option<exec::Launch>>,
    messages: &[String],
    main: impl FnOnce() -> RunOutcome + Send,
) -> RunOutcome {
    let thread = || std::thread::Builder::new().stack_size(FIBER_STACK);
    std::thread::scope(|scope| {
        let entry = thread().spawn_scoped(scope, move || {
            // Whatever ends the entry ends the program: first the fibers,
            // then (dropped last) the loop below.
            let _launch = SendEnd(launch);
            let _end = EndRun(relay);
            main()
        });
        let entry = match entry {
            Ok(h) => h,
            Err(e) => return RunOutcome::Fault(format!("cannot start a thread: {e}")),
        };
        while let Ok(Some(l)) = launches.recv() {
            let body = move || exec::run_fiber(l, relay, messages);
            if thread().spawn_scoped(scope, body).is_err() {
                relay.stop(Refusal::WorkerStart);
            }
        }
        match entry.join() {
            Ok(r) => r,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    })
}

struct SendEnd(Sender<Option<exec::Launch>>);

impl Drop for SendEnd {
    fn drop(&mut self) {
        let _ = self.0.send(None);
    }
}

/// A host fault carries the host's message.
pub(crate) fn with_fault(r: RunOutcome, fault: Option<String>) -> RunOutcome {
    match (r, fault) {
        (RunOutcome::Fault(_), Some(m)) => RunOutcome::Fault(m),
        (r, _) => r,
    }
}

/// Call a no-argument entry returning `ret` and decode its outcome.
/// IR v1.4: a trap's message carries the note written just before it
/// (the values of a violated contract), as in the interpreter.
pub(crate) fn finish_ui(r: RunOutcome, out: &ravum_lang_ir::interp::Output) -> RunOutcome {
    match r {
        RunOutcome::Value(_) => match out.ui.finish() {
            Ok(()) => r,
            Err(e) => RunOutcome::Panic(e.message().to_string()),
        },
        other => other,
    }
}

pub(crate) fn with_note(r: RunOutcome, out: &ravum_lang_ir::interp::Output) -> RunOutcome {
    match r {
        RunOutcome::Panic(m) if !out.note.is_empty() => {
            RunOutcome::Panic(format!("{m}{}", out.note))
        }
        r => r,
    }
}

pub(crate) fn call_nullary(
    code: *const u8,
    ctx: &mut Ctx,
    ret: Ty,
    messages: &[String],
) -> RunOutcome {
    if ret.is_wide() && code.is_null() {
        return RunOutcome::Fault("missing wide-return host adapter".into());
    }
    let val = match ret {
        Ty::I8 => Val::Int(Ty::I8, exec::call::<i8>(code, ctx) as i128),
        Ty::U8 => Val::Int(Ty::U8, exec::call::<u8>(code, ctx) as i128),
        Ty::I16 => Val::Int(Ty::I16, exec::call::<i16>(code, ctx) as i128),
        Ty::U16 => Val::Int(Ty::U16, exec::call::<u16>(code, ctx) as i128),
        Ty::I32 => Val::Int(Ty::I32, exec::call::<i32>(code, ctx) as i128),
        Ty::U32 => Val::Int(Ty::U32, exec::call::<u32>(code, ctx) as i128),
        t @ (Ty::I64 | Ty::Isize) => Val::Int(t, exec::call::<i64>(code, ctx) as i128),
        t @ (Ty::U64 | Ty::Usize) => Val::Int(t, exec::call::<u64>(code, ctx) as i128),
        Ty::I128 => {
            let lo = exec::call::<u64>(code, ctx);
            let hi = ctx.scratch;
            Val::Int(Ty::I128, (((hi as u128) << 64) | lo as u128) as i128)
        }
        Ty::U128 => {
            let lo = exec::call::<u64>(code, ctx);
            let hi = ctx.scratch;
            Val::U128(((hi as u128) << 64) | lo as u128)
        }
        Ty::F32 => Val::F32(exec::call::<f32>(code, ctx)),
        Ty::F64 => Val::F64(exec::call::<f64>(code, ctx)),
        Ty::Bool => Val::Bool(exec::call::<u8>(code, ctx) != 0),
        Ty::Unit => {
            exec::call::<u8>(code, ctx);
            Val::Unit
        }
        Ty::Ptr => return RunOutcome::Fault("an entry cannot return an address".into()),
        Ty::Obj => return RunOutcome::Fault("an entry cannot return a heap object".into()),
        Ty::Handle(_) => return RunOutcome::Fault("an entry cannot return a host handle".into()),
    };
    decode_outcome(ctx, val, messages)
}

/// Decode the stop code left by a compiled call that already returned `val`.
pub(crate) fn decode_outcome(ctx: &Ctx, val: Val, messages: &[String]) -> RunOutcome {
    match ctx.code {
        0 => RunOutcome::Value(val),
        CODE_DEPTH => RunOutcome::Fault("call depth limit".into()),
        CODE_FUEL => RunOutcome::Diverge,
        CODE_HEAP_LIMIT => RunOutcome::Fault("heap limit".into()),
        CODE_VEC_OOB => RunOutcome::Panic(
            ravum_lang_ir::heap::HeapStop::IndexOutOfBounds {
                len: ctx.scratch,
                index: ctx.scratch2,
            }
            .message(),
        ),
        CODE_HEAP_PANIC => {
            RunOutcome::Panic(HEAP_PANICS[ctx.scratch as usize % HEAP_PANICS.len()].to_string())
        }
        CODE_BAD_HANDLE => RunOutcome::Fault("invalid object handle".into()),
        CODE_NO_HEAP => RunOutcome::Fault("heap use in a real-time entry".into()),
        CODE_EXIT => RunOutcome::Exit(ctx.scratch as u32 as i32),
        CODE_SPAWN_OUTSIDE => RunOutcome::Panic(ravum_lang_ir::scheduler::SPAWN_OUTSIDE.into()),
        CODE_RELAY => RunOutcome::Fault("the scheduler stopped the run".into()),
        CODE_HOST_FAULT => RunOutcome::Fault(format!(
            "host operation {} broke its declared signature, or no host was given",
            ctx.scratch
        )),
        CODE_UI_PANIC => RunOutcome::Panic(
            ravum_lang_ir::UiError::from_code(ctx.scratch as u32)
                .unwrap_or("ui: unknown error")
                .to_string(),
        ),
        c => RunOutcome::Panic(messages[(c - CODE_TRAP0) as usize].clone()),
    }
}

/// Compile and run in one step.
pub fn compile_and_run(ir: &Module, entry: &str) -> Result<RunOutcome, JitError> {
    Ok(compile(ir)?.run(entry, DEFAULT_FUEL))
}
