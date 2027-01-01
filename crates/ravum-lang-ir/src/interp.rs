//! Reference interpreter of IR v1 (first consumer of the IR, gate T14).
//!
//! Integer arithmetic is computed exactly in the operand's signed or unsigned
//! width, so overflow detection does not depend on host wrapping behavior. A
//! step budget and a call-depth limit make every run terminate; running out of
//! either is reported, never turned into a value.

use crate::ir::*;
use crate::scheduler::{CancelOnDrop, Refusal, Relay};
use std::sync::Mutex;

/// The publication runtime's bounded reads, word for word (STD-2.10, STD-3.7).
mod bounded_read {
    include!("../../ravum-lang-codegen/src/bounded_read.rs");
}
mod time_clock {
    include!("../../ravum-lang-codegen/src/time_clock.rs");
}
mod durable_fs {
    include!("../../ravum-lang-codegen/src/durable_fs.rs");
}
use bounded_read::{
    rv_bounded_file, rv_bounded_line, RV_FILE_MAX_READ, RV_STDIN_END, RV_STDIN_MAX_LINE,
};
use durable_fs::{
    rv_durable_append_string, rv_durable_create_dir, rv_durable_remove_file, rv_durable_rename,
    rv_durable_write_atomic,
};
use time_clock::{rv_clock_monotonic_ms, rv_clock_wall_ms};

/// A runtime value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Val {
    Int(Ty, i128),
    /// A full unsigned 128-bit value. Keeping it unsigned avoids treating the
    /// high half of the `u128` range as a negative `i128` during arithmetic.
    U128(u128),
    F32(f32),
    F64(f64),
    Bool(bool),
    Unit,
}

impl Val {
    pub fn ty(&self) -> Ty {
        match self {
            Val::Int(t, _) => *t,
            Val::U128(_) => Ty::U128,
            Val::F32(_) => Ty::F32,
            Val::F64(_) => Ty::F64,
            Val::Bool(_) => Ty::Bool,
            Val::Unit => Ty::Unit,
        }
    }

    /// `to_string` text (STD-12.1), as `ravum-core-machine` renders it.
    pub fn text(&self) -> String {
        match self {
            Val::Int(_, v) => v.to_string(),
            Val::U128(v) => v.to_string(),
            Val::F32(v) => v.to_string(),
            Val::F64(v) => v.to_string(),
            Val::Bool(b) => b.to_string(),
            Val::Unit => "()".to_string(),
        }
    }
}

/// Result of running an entry function.
#[derive(Debug, Clone, PartialEq)]
pub enum RunOutcome {
    Value(Val),
    Panic(String),
    /// Step budget exhausted: inconclusive.
    Diverge,
    /// Call depth limit, missing entry, bad arguments: no result.
    Fault(String),
    /// IR v1.22: `process::exit(code)` ended the program.
    Exit(i32),
}

impl RunOutcome {
    /// Same rendering as `ravum_core_machine::Outcome::render` for values and
    /// panics, so the two oracles can be compared textually.
    pub fn render(&self) -> String {
        match self {
            RunOutcome::Value(v) => format!("value {} {}", v.ty().name(), v.text()),
            RunOutcome::Panic(m) => format!("panic: {m}"),
            RunOutcome::Diverge => "diverge".to_string(),
            RunOutcome::Fault(m) => format!("fault: {m}"),
            RunOutcome::Exit(c) => format!("exit {c}"),
        }
    }
}

pub const DEFAULT_STEPS: u64 = 10_000_000;
pub const MAX_DEPTH: u32 = 512;

enum Stop {
    Panic(String),
    Diverge,
    Fault(String),
    Exit(i32),
    /// The fiber did not get its turn back: the run is over.
    Relay(Refusal),
}

/// Inclusive range of an integer whose bounds fit in `i128`. `u128` deliberately
/// has no `i128` range: its upper half is represented by [`Val::U128`].
pub fn range(ty: Ty) -> (i128, i128) {
    let bits = ty.int_bits().expect("integer type");
    assert!(ty != Ty::U128, "u128 has no i128-representable range");
    if ty == Ty::I128 {
        return (i128::MIN, i128::MAX);
    }
    if ty.is_signed() {
        (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
    } else {
        (0, (1i128 << bits) - 1)
    }
}

/// Wrap an exact integer to the raw bit pattern of `ty` (used by `as` casts).
/// For both 128-bit types every `i128` bit pattern is already exact.
pub fn wrap(ty: Ty, v: i128) -> i128 {
    let bits = ty.int_bits().expect("integer type");
    if bits == 128 {
        return v;
    }
    let mask = (1u128 << bits) - 1;
    let u = (v as u128) & mask;
    if ty.is_signed() && (u >> (bits - 1)) & 1 == 1 {
        (u as i128) - (1i128 << bits)
    } else {
        u as i128
    }
}

fn fits(ty: Ty, v: i128) -> bool {
    ty.is_wide() || range(ty).0 <= v && range(ty).1 >= v
}

/// Run `entry` with no argument.
pub fn run(module: &Module, entry: &str, steps: u64) -> RunOutcome {
    run_with_output(module, entry, steps).0
}

/// Stack of the interpreter's own thread: the reference semantics allow
/// [`MAX_DEPTH`] nested calls, and the interpreter recurses once per call,
/// so its depth must not depend on the caller's stack (2 MiB for a Rust
/// thread, less on some hosts). Reserved, not committed: only the pages a
/// run touches are used.
pub const INTERP_STACK: usize = 64 << 20;

/// Run `f` on a thread with [`INTERP_STACK`] bytes of stack.
fn on_interp_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .name("ravum-ir-interp".into())
            .stack_size(INTERP_STACK)
            .spawn_scoped(s, f)
            .expect("spawn the interpreter thread")
            .join()
            .unwrap_or_else(|p| std::panic::resume_unwind(p))
    })
}

/// [`run`], also returning what the program printed (up to the stop).
pub fn run_with_output(module: &Module, entry: &str, steps: u64) -> (RunOutcome, Output) {
    on_interp_stack(|| run_with_output_here(module, entry, steps, None, 0))
}

/// IR v1.20 (UI-D30): a value crossing the host boundary, by contents.
#[derive(Debug, Clone, PartialEq)]
pub enum HostVal {
    Unit,
    Bool(bool),
    I64(i64),
    U64(u64),
    F64(f64),
    Str(String),
    StrVec(Vec<String>),
    VecI64(Vec<i64>),
    I128(i128),
    /// IR v1.23 (DEC-1220-1): an opaque handle word of this kind; only the
    /// host that issued it interprets it.
    Handle(Opaque, u64),
}

impl HostVal {
    pub fn kind(&self) -> HostTy {
        match self {
            HostVal::Unit => HostTy::Unit,
            HostVal::Bool(_) => HostTy::Bool,
            HostVal::I64(_) => HostTy::I64,
            HostVal::U64(_) => HostTy::U64,
            HostVal::F64(_) => HostTy::F64,
            HostVal::Str(_) => HostTy::Str,
            HostVal::StrVec(_) => HostTy::StrVec,
            HostVal::VecI64(_) => HostTy::VecI64,
            HostVal::I128(_) => HostTy::I128,
            HostVal::Handle(k, _) => HostTy::Handle(*k),
        }
    }
}

/// IR v1.20 (UI-D30): the application host. Its table must be exactly the
/// module's; an operation either returns a value of its declared kind or an
/// error message (a value for the program, never a panic).
pub trait Host {
    /// One poll. The engine owns the continuation until completion or cancellation.
    fn poll_call(
        &mut self,
        op: u32,
        args: &[HostVal],
        _io: &mut crate::handles::IoCall,
    ) -> std::task::Poll<Result<HostVal, String>> {
        std::task::Poll::Ready(self.call(op, args.to_vec()))
    }
    fn table(&self) -> &HostTable;
    fn call(&mut self, op: u32, args: Vec<HostVal>) -> Result<HostVal, String>;
    /// IR v1.23: a failure of the last call that is **not** a value for the
    /// program (a released or confused handle, a wait that could never end):
    /// the engine stops the run with this message, whatever `call` returned.
    fn take_fault(&mut self) -> Option<String> {
        None
    }
    /// IR v1.25: whether that fault is only a wait that another fiber may
    /// end. The engine then lets the others run and calls again.
    fn take_wait(&mut self) -> bool {
        false
    }
    /// Give `root` every run-heap word this host keeps between two calls
    /// (the queued values of a channel carry `String` handles): the engine
    /// frees the objects that nothing names. Required, so that no host forgets
    /// it silently.
    fn retained_words(&self, root: &mut dyn FnMut(u64));
}

/// [`run_with_output`] for a module that calls host operations. The host's
/// table must equal the module's (same version, same operations), else the
/// run is refused before the first instruction.
pub fn run_with_host<'a>(
    module: &'a Module,
    entry: &str,
    steps: u64,
    host: &'a mut (dyn Host + Send + 'a),
) -> (RunOutcome, Output) {
    run_with_host_seeded(module, entry, steps, host, 0)
}

/// [`run_with_host`] with the seed that orders the fibers: the same order as
/// the publication under `run --profile det --seed <seed>` (IRS-3).
pub fn run_with_host_seeded<'a>(
    module: &'a Module,
    entry: &str,
    steps: u64,
    host: &'a mut (dyn Host + Send + 'a),
    seed: u64,
) -> (RunOutcome, Output) {
    on_interp_stack(|| run_with_output_here(module, entry, steps, Some(host), seed))
}

fn run_with_output_here<'a>(
    module: &'a Module,
    entry: &str,
    steps: u64,
    host: Option<&'a mut (dyn Host + Send + 'a)>,
    seed: u64,
) -> (RunOutcome, Output) {
    // Fail-closed: a malformed module never runs (same check as the JIT).
    if let Err(e) = module.validate() {
        return (
            RunOutcome::Fault(format!("invalid IR: {e}")),
            Output::default(),
        );
    }
    match (&module.host, &host) {
        (Some(_), None) => {
            return (
                RunOutcome::Fault("module needs host operations but no host was given".into()),
                Output::default(),
            )
        }
        (Some(want), Some(h)) if h.table() != want => {
            return (
                RunOutcome::Fault(format!(
                    "host table mismatch: module expects `{}`, host provides `{}`",
                    want.version,
                    h.table().version
                )),
                Output::default(),
            )
        }
        _ => {}
    }
    let Some(id) = module.func_id(entry) else {
        return (
            RunOutcome::Fault(format!("no function `{entry}`")),
            Output::default(),
        );
    };
    if module.functions[id as usize].params != 0 {
        return (
            RunOutcome::Fault(format!("`{entry}` takes arguments")),
            Output::default(),
        );
    }
    let relay = Relay::new(seed);
    let slot = Mutex::new(None);
    let (r, out) = std::thread::scope(|scope| {
        // Whatever ends the entry ends the program: fibers still waiting
        // must leave before the scope joins their threads.
        let _cancel = CancelOnDrop(&relay);
        let mut m = Machine::new(module, steps, 0);
        m.sh.host = host;
        m.fiber = Some(Fiber {
            relay: &relay,
            scope,
            slot: &slot,
            id: 0,
        });
        let mut r = m.call(id, &[], 0);
        if m.gone {
            m.sh = lock(&slot).take().expect("left by the last switch");
            // Another fiber ended the program; else the entry's own reason.
            if let Some(stop) = m.sh.stop.take() {
                r = Err(stop);
            }
        }
        let r = match r {
            Ok(v) => RunOutcome::Value(v),
            Err(Stop::Panic(s)) => RunOutcome::Panic(s),
            Err(Stop::Diverge) => RunOutcome::Diverge,
            Err(Stop::Fault(s)) => RunOutcome::Fault(s),
            Err(Stop::Exit(c)) => RunOutcome::Exit(c),
            Err(Stop::Relay(reason)) => RunOutcome::Fault(format!("scheduler: {reason:?}")),
        };
        (r, std::mem::take(&mut m.sh.out))
    });
    let r = match r {
        RunOutcome::Value(_) => match out.ui.finish() {
            Ok(()) => r,
            Err(e) => RunOutcome::Panic(e.message().to_string()),
        },
        other => other,
    };
    (r, out)
}

/// Bytes of memory the interpreter gives a run (stack + host state).
pub const MEMORY: usize = 1 << 20;
/// Addresses below this one are never valid (null guard). Host state, when
/// present, starts here.
pub const STATE_BASE: usize = 16;

/// Run a DSP block: `init` (if any, `fn() -> State` lowered with its result
/// address) writes the host state once, then `process(&mut State, x)` runs for
/// each input. Returns the outputs, or the outcome that stopped the run.
pub fn run_dsp(
    module: &Module,
    init: Option<&str>,
    process: &str,
    inputs: &[f32],
    steps: u64,
) -> Result<Vec<f32>, RunOutcome> {
    on_interp_stack(|| run_dsp_here(module, init, process, inputs, steps))
}

fn run_dsp_here(
    module: &Module,
    init: Option<&str>,
    process: &str,
    inputs: &[f32],
    steps: u64,
) -> Result<Vec<f32>, RunOutcome> {
    module
        .validate()
        .map_err(|e| RunOutcome::Fault(format!("invalid IR: {e}")))?;
    if module.state.as_ref().is_some_and(|s| s.align > 16) {
        return Err(RunOutcome::Fault(
            "state alignment exceeds the host buffer's 16-byte alignment".into(),
        ));
    }
    let size = module.state.as_ref().map(|s| s.size as usize).unwrap_or(0);
    let mut m = Machine::new(module, steps, size);
    let state = Val::Int(Ty::Ptr, STATE_BASE as i128);
    let stop = |e: Stop| match e {
        Stop::Panic(s) => RunOutcome::Panic(s),
        Stop::Diverge => RunOutcome::Diverge,
        Stop::Exit(c) => RunOutcome::Exit(c),
        Stop::Fault(s) => RunOutcome::Fault(s),
        Stop::Relay(reason) => RunOutcome::Fault(format!("scheduler: {reason:?}")),
    };
    if let Some(init) = init {
        let id = module
            .func_id(init)
            .ok_or_else(|| RunOutcome::Fault(format!("no function `{init}`")))?;
        m.call(id, &[state], 0).map_err(stop)?;
    }
    let id = module
        .func_id(process)
        .ok_or_else(|| RunOutcome::Fault(format!("no function `{process}`")))?;
    let mut out = Vec::with_capacity(inputs.len());
    for x in inputs {
        match m.call(id, &[state, Val::F32(*x)], 0).map_err(stop)? {
            Val::F32(y) => out.push(y),
            other => return Err(RunOutcome::Fault(format!("`{process}` returned {other:?}"))),
        }
    }
    Ok(out)
}

/// What all fibers of a run share. Exactly one of them, the one holding the
/// relay's turn, has it; it leaves it in [`Fiber::slot`] at each switch.
#[derive(Default)]
struct Shared<'m> {
    steps: u64,
    /// `io::print*` output, in program order.
    out: Output,
    /// IR v1.3 run heap (freed with the run).
    heap: crate::heap::Heap,
    /// IR v1.20: the application host, when the run has one.
    host: Option<&'m mut (dyn Host + Send + 'm)>,
    /// Results of ended fibers whose handle is not consumed yet.
    results: std::collections::BTreeMap<u64, Val>,
    /// Why a fiber other than the entry ended the program.
    stop: Option<Stop>,
    /// IR v1.26: per thread, one FIFO queue of tasks per running `block_on`.
    tasks: std::collections::BTreeMap<u64, Vec<std::collections::VecDeque<Task>>>,
    /// The task that just gave the turn back is not finished.
    yielded: bool,
    clock: crate::scheduler::Clock,
    /// Threads retrying a socket that was not ready (IRS-7).
    io_waiting: std::collections::BTreeSet<u64>,
    /// Per fiber that does not hold the turn: the values it keeps, as roots
    /// of the heap collection.
    parked: std::collections::BTreeMap<u64, Parked>,
}

/// What a fiber without the turn keeps alive.
#[derive(Default)]
struct Parked {
    frames: Vec<Vec<Val>>,
    mem: Vec<u8>,
    sp: usize,
}

/// The words of `vals` that may be heap handles.
fn words(vals: &[Val]) -> impl Iterator<Item = u64> + '_ {
    vals.iter().filter_map(|v| match v {
        Val::Int(_, x) => Some(*x as u64),
        _ => None,
    })
}

/// Every aligned word of the frames below `sp`.
fn stack_words(mem: &[u8], sp: usize) -> impl Iterator<Item = u64> + '_ {
    let end = sp.div_ceil(8).saturating_mul(8).min(mem.len());
    mem.get(STATE_BASE..end)
        .unwrap_or_default()
        .chunks_exact(8)
        .map(|b| u64::from_le_bytes(std::array::from_fn(|i| b[i])))
}

struct Task {
    func: FuncId,
    args: Vec<Val>,
    /// Started at its first turn.
    fiber: Option<u64>,
}

/// The place of one machine in the relay (RFC-IR-DET-SCHEDULER, IRS-2).
struct Fiber<'s, 'e, 'm> {
    relay: &'s Relay,
    scope: &'s std::thread::Scope<'s, 'e>,
    slot: &'s Mutex<Option<Shared<'m>>>,
    id: u64,
}

impl Clone for Fiber<'_, '_, '_> {
    fn clone(&self) -> Self {
        *self
    }
}
impl Copy for Fiber<'_, '_, '_> {}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Native stack of a fiber. The interpreter fits its own depth limit in
/// 1 MiB (`rt_budget.rs`, stack margins), so this keeps a margin; it is
/// reserved, only touched pages are used.
const FIBER_STACK: usize = 4 << 20;

struct Machine<'s, 'e, 'm> {
    module: &'m Module,
    /// Frames of this fiber only: no address crosses to another one.
    mem: Vec<u8>,
    sp: usize,
    sh: Shared<'m>,
    /// `None` for a run without a scheduler (DSP entries).
    fiber: Option<Fiber<'s, 'e, 'm>>,
    /// A switch failed: the shared state stayed in the slot, for the entry.
    gone: bool,
    /// The fiber that runs this task, when this machine is one.
    executor: Option<u64>,
    /// `block_on` calls open in this machine.
    open: u32,
    deadlines: crate::scheduler::Deadlines,
    /// The locals of the functions below the running one (and, around an
    /// instruction that may give the turn away, of the running one).
    frames: Vec<Vec<Val>>,
}

/// Raw 64-bit word of a scalar (the encoding heap vectors store). Wide
/// integers are refused, never truncated, even if validation is bypassed.
pub fn to_word(v: Val) -> Result<u64, crate::heap::HeapStop> {
    match v {
        Val::Int(t, _x) if t.is_wide() => Err(crate::heap::HeapStop::Fault(
            "128-bit integer in a 64-bit heap word",
        )),
        Val::Int(_, x) => Ok(x as u64),
        Val::U128(_) => Err(crate::heap::HeapStop::Fault(
            "u128 cannot be encoded as a 64-bit heap word",
        )),
        Val::F32(x) => Ok(x.to_bits() as u64),
        Val::F64(x) => Ok(x.to_bits()),
        Val::Bool(b) => Ok(b as u64),
        Val::Unit => Ok(0),
    }
}

/// The scalar of type `ty` a raw word holds. A wide integer has no faithful
/// one-word decoding and is refused (defense in depth beyond validation).
pub fn from_word(ty: Ty, w: u64) -> Result<Val, crate::heap::HeapStop> {
    if ty.is_wide() {
        return Err(crate::heap::HeapStop::Fault(
            "64-bit heap word cannot decode a 128-bit integer",
        ));
    }
    Ok(match ty {
        Ty::F32 => Val::F32(f32::from_bits(w as u32)),
        Ty::F64 => Val::F64(f64::from_bits(w)),
        Ty::Bool => Val::Bool(w & 1 == 1),
        Ty::Unit => Val::Unit,
        Ty::Ptr | Ty::Obj | Ty::Handle(_) => Val::Int(ty, w as i128),
        t => Val::Int(t, wrap(t, w as i128)),
    })
}

fn ui_stop(e: ravum_lang_sema::ui_runtime::UiError) -> Stop {
    Stop::Panic(e.message().to_string())
}

fn heap_stop(e: crate::heap::HeapStop) -> Stop {
    match e {
        e @ (crate::heap::HeapStop::IndexOutOfBounds { .. } | crate::heap::HeapStop::Panic(_)) => {
            Stop::Panic(e.message())
        }
        crate::heap::HeapStop::Fault(m) => Stop::Fault(m.to_string()),
        crate::heap::HeapStop::Ui(e) => Stop::Panic(e.message().to_string()),
    }
}

/// Text written by a run (`io::print`/`println` → `stdout`, `eprintln` →
/// `stderr`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    /// IR v1.4: text written to [`Stream::Note`], appended to the message of
    /// the trap that follows it.
    pub note: String,
    /// IR v1.14: renderer-neutral UI commands emitted by this run.
    pub ui: ravum_lang_sema::ui_runtime::UiQueue,
    /// Source line of the operation whose panic ended the run, when its
    /// message does not already name it (`assert`, `assert_eq`).
    pub panic_at: Option<crate::SourceLine>,
}

impl Output {
    /// [`RunOutcome::render`], then the source line of a panic: the text a
    /// published program writes on stderr.
    pub fn render_stop(&self, outcome: &RunOutcome) -> String {
        match &self.panic_at {
            Some(at) => format!("{}\n  --> {at}", outcome.render()),
            None => outcome.render(),
        }
    }
}

/// Body of a fiber's native thread.
fn run_fiber<'s, 'e, 'm: 's>(
    module: &'m Module,
    f: Fiber<'s, 'e, 'm>,
    func: FuncId,
    args: Vec<Val>,
    executor: Option<u64>,
) {
    // A Rust panic here must not leave the others waiting for their turn.
    let guard = CancelOnDrop(f.relay);
    if f.relay.enter(f.id).is_ok() {
        let mut m = Machine::new(module, 0, 0);
        m.sh = lock(f.slot).take().expect("the turn comes with the state");
        m.sh.parked.remove(&f.id);
        m.fiber = Some(f);
        m.executor = executor;
        match m.call(func, &args, 0) {
            Ok(v) => {
                if executor.is_none() {
                    m.sh.results.insert(f.id, v);
                }
                *lock(f.slot) = Some(std::mem::take(&mut m.sh));
                let _ = match executor {
                    Some(to) => f.relay.retire(f.id, to),
                    None => f.relay.finish(f.id),
                };
            }
            // The run ended elsewhere, or no fiber can go on (the entry is
            // then waiting too, and reports it): the state is not ours.
            Err(_) if m.gone => {}
            // CONC-2.6: this ends the program, from whichever thread.
            Err(stop) => {
                m.sh.stop = Some(stop);
                *lock(f.slot) = Some(std::mem::take(&mut m.sh));
                f.relay.cancel();
            }
        }
    }
    std::mem::forget(guard);
}

impl<'s, 'e, 'm: 's> Machine<'s, 'e, 'm> {
    fn new(module: &'m Module, steps: u64, state_size: usize) -> Self {
        Machine {
            module,
            mem: vec![0; MEMORY],
            sp: (STATE_BASE + state_size).div_ceil(16) * 16,
            sh: Shared {
                steps,
                ..Shared::default()
            },
            fiber: None,
            gone: false,
            executor: None,
            open: 0,
            deadlines: Default::default(),
            frames: Vec::new(),
        }
    }

    /// Free the heap objects nothing names. `slots` are the locals of the
    /// running function; only call it between two instructions.
    fn collect(&mut self, slots: &[Val]) {
        let sh = &mut self.sh;
        let mut roots: Vec<u64> = words(slots).collect();
        roots.extend(self.frames.iter().flat_map(|f| words(f)));
        roots.extend(stack_words(&self.mem, self.sp));
        for p in sh.parked.values() {
            roots.extend(p.frames.iter().flat_map(|f| words(f)));
            roots.extend(stack_words(&p.mem, p.sp));
        }
        roots.extend(
            sh.results
                .values()
                .flat_map(|v| words(std::slice::from_ref(v))),
        );
        let queued = sh.tasks.values().flatten().flatten();
        roots.extend(queued.flat_map(|t| words(&t.args)));
        if let Some(host) = sh.host.as_deref() {
            host.retained_words(&mut |w| roots.push(w));
        }
        sh.heap.collect(roots);
    }

    /// Leave the shared state, let the relay choose, and take it back.
    fn switch(
        &mut self,
        wait: impl FnOnce(&Relay, u64) -> Result<(), Refusal>,
    ) -> Result<(), Stop> {
        let Some(f) = self.fiber else { return Ok(()) };
        let parked = Parked {
            frames: std::mem::take(&mut self.frames),
            mem: std::mem::take(&mut self.mem),
            sp: self.sp,
        };
        self.sh.parked.insert(f.id, parked);
        *lock(f.slot) = Some(std::mem::take(&mut self.sh));
        if let Err(reason) = wait(f.relay, f.id) {
            self.gone = true;
            return Err(Stop::Relay(reason));
        }
        self.sh = lock(f.slot).take().expect("the turn comes with the state");
        let parked = self.sh.parked.remove(&f.id).unwrap_or_default();
        self.frames = parked.frames;
        self.mem = parked.mem;
        Ok(())
    }

    /// A fiber waiting for something may go on: they all look again.
    fn wake(&self) -> Result<(), Stop> {
        match self.fiber {
            Some(f) => f.relay.wake_all(f.id).map_err(Stop::Relay),
            None => Ok(()),
        }
    }

    fn spawn(&mut self, func: FuncId, args: Vec<Val>) -> Result<Val, Stop> {
        let id = self.start(func, args, None)?;
        self.switch(|r, me| r.yield_turn(me))?;
        Ok(Val::Int(
            Ty::Handle(Opaque::JoinHandle),
            crate::scheduler::handle_word(id) as i128,
        ))
    }

    /// The queues of the thread this fiber is, or runs on.
    fn queues(&mut self) -> &mut Vec<std::collections::VecDeque<Task>> {
        let thread = self.thread();
        self.sh.tasks.entry(thread).or_default()
    }

    fn thread(&self) -> u64 {
        self.fiber.map_or(0, |f| f.relay.thread_of(f.id))
    }

    /// A new fiber for `func(args)`, not yet given a turn.
    fn start(&mut self, func: FuncId, args: Vec<Val>, executor: Option<u64>) -> Result<u64, Stop> {
        let Some(f) = self.fiber else {
            return Err(Stop::Fault("thread outside a scheduled run".into()));
        };
        let registered = match executor {
            Some(_) => f.relay.register_task(f.id),
            None => f.relay.register(f.id),
        };
        let id = registered.map_err(|e| match e {
            Refusal::Limit => Stop::Fault(crate::scheduler::limit_text()),
            e => Stop::Relay(e),
        })?;
        let (module, worker) = (self.module, Fiber { id, ..f });
        // The arguments are roots until the fiber takes its first turn.
        let parked = Parked {
            frames: vec![args.clone()],
            ..Parked::default()
        };
        self.sh.parked.insert(id, parked);
        std::thread::Builder::new()
            .name(format!("ravum-ir-fiber-{id}"))
            .stack_size(FIBER_STACK)
            .spawn_scoped(f.scope, move || {
                run_fiber(module, worker, func, args, executor)
            })
            .map_err(|e| Stop::Fault(format!("cannot start a thread: {e}")))?;
        Ok(id)
    }

    /// Give each queued task of the innermost `block_on` one turn (CONC-6.2).
    fn task_round(&mut self, mut progressed: bool) -> Result<(), Stop> {
        let queued = self.queues().last().map_or(0, |q| q.len());
        for _ in 0..queued {
            let Some(mut task) = self.queues().last_mut().and_then(|q| q.pop_front()) else {
                break;
            };
            let id = match task.fiber {
                Some(id) => id,
                None => {
                    let args = std::mem::take(&mut task.args);
                    let me = self.fiber.map(|f| f.id);
                    self.start(task.func, args, me)?
                }
            };
            task.fiber = Some(id);
            self.sh.yielded = false;
            self.switch(|r, me| r.hand(me, id)).map_err(|e| match e {
                // Every thread waits, this one inside a task: only the entry
                // reports it (IRS-4).
                Stop::Relay(Refusal::Deadlock { seed }) => {
                    Stop::Fault(crate::scheduler::task_deadlock_text(seed))
                }
                e => e,
            })?;
            if std::mem::take(&mut self.sh.yielded) {
                if let Some(q) = self.queues().last_mut() {
                    q.push_back(task);
                }
            } else {
                progressed = true;
            }
        }
        let thread = self.thread();
        self.sh.clock.end_round(thread, progressed);
        Ok(())
    }

    fn task_yield(&mut self) -> Result<(), Stop> {
        match self.executor {
            Some(executor) if self.open == 0 => {
                self.sh.yielded = true;
                self.switch(|r, me| r.hand(me, executor))
            }
            _ => self.task_round(false),
        }
    }

    /// Wait for the next turn, unless a deadline cancels the future instead.
    fn suspend(&mut self, on_io: bool) -> Result<(), Stop> {
        if self.deadlines.before_wait(self.sh.clock.now) {
            return Ok(());
        }
        if on_io || self.deadlines.any() {
            let thread = self.thread();
            self.sh.clock.waiting.insert(thread);
        }
        self.task_yield()?;
        self.deadlines.after_wait(self.sh.clock.now);
        Ok(())
    }

    fn join(&mut self, handle: Val) -> Result<Val, Stop> {
        let (Some(f), Val::Int(Ty::Handle(Opaque::JoinHandle), word)) = (self.fiber, handle) else {
            return Err(Stop::Fault("join of something else than a thread".into()));
        };
        let id = crate::scheduler::handle_id(word as u64);
        if !f.relay.knows(id) {
            return Err(Stop::Fault(crate::scheduler::JOIN_CONSUMED.into()));
        }
        self.switch(|r, me| r.yield_turn(me))?;
        while !f.relay.take_finished(f.id, id).map_err(Stop::Relay)? {
            self.park()?;
        }
        self.sh
            .results
            .remove(&id)
            .ok_or_else(|| Stop::Fault("ended thread without a result".into()))
    }

    /// Wait until another fiber did something; a fault when none can (IRS-4).
    fn park(&mut self) -> Result<(), Stop> {
        self.switch(|r, me| r.park(me)).map_err(|e| match e {
            Stop::Relay(Refusal::Deadlock { seed }) => {
                Stop::Fault(crate::scheduler::join_deadlock_text(seed))
            }
            e => e,
        })
    }

    fn check(&self, addr: i128, size: u32) -> Result<usize, Stop> {
        let end = addr
            .checked_add(size as i128)
            .ok_or_else(|| Stop::Fault(format!("memory access out of range at {addr}")))?;
        if addr < STATE_BASE as i128 || end > self.mem.len() as i128 {
            return Err(Stop::Fault(format!("memory access out of range at {addr}")));
        }
        Ok(addr as usize)
    }

    fn load(&self, ty: Ty, addr: i128) -> Result<Val, Stop> {
        let a = self.check(addr, ty.size())?;
        let b = &self.mem[a..a + ty.size() as usize];
        if ty.is_wide() {
            let mut raw = [0u8; 16];
            raw.copy_from_slice(b);
            let bits = u128::from_le_bytes(raw);
            return Ok(if ty == Ty::U128 {
                Val::U128(bits)
            } else {
                Val::Int(Ty::I128, bits as i128)
            });
        }
        let mut raw = [0u8; 8];
        raw[..b.len()].copy_from_slice(b);
        let u = u64::from_le_bytes(raw);
        Ok(match ty {
            Ty::F32 => Val::F32(f32::from_bits(u as u32)),
            Ty::F64 => Val::F64(f64::from_bits(u)),
            Ty::Bool => Val::Bool(u & 1 == 1),
            Ty::Ptr => Val::Int(Ty::Ptr, u as i128),
            Ty::Obj => Val::Int(Ty::Obj, u as i128),
            Ty::Handle(_) => Val::Int(ty, u as i128),
            Ty::Unit => Val::Unit,
            t => Val::Int(t, wrap(t, u as i128)),
        })
    }

    fn store(&mut self, ty: Ty, addr: i128, v: Val) -> Result<(), Stop> {
        let a = self.check(addr, ty.size())?;
        if ty.is_wide() {
            let bits = match (ty, v) {
                (Ty::I128, Val::Int(_, x)) => x as u128,
                (Ty::U128, Val::U128(x)) => x,
                _ => return Err(Stop::Fault("wide store with a mistyped value".into())),
            };
            self.mem[a..a + 16].copy_from_slice(&bits.to_le_bytes());
            return Ok(());
        }
        let u: u64 = match v {
            Val::F32(x) => x.to_bits() as u64,
            Val::F64(x) => x.to_bits(),
            Val::Bool(b) => b as u64,
            Val::Int(_, x) => x as u64,
            Val::U128(_) => return Err(Stop::Fault("u128 stored in a narrow scalar".into())),
            Val::Unit => 0,
        };
        let n = ty.size() as usize;
        self.mem[a..a + n].copy_from_slice(&u.to_le_bytes()[..n]);
        Ok(())
    }

    fn tick(&mut self) -> Result<(), Stop> {
        if self.sh.steps == 0 {
            return Err(Stop::Diverge);
        }
        self.sh.steps -= 1;
        Ok(())
    }

    /// IR v1.3 heap instructions, out of `call` so that its stack frame
    /// stays small (deep recursion must reach the depth limit, not the
    /// native stack).
    /// Out of `exec` (like `heap_inst`): keeps the recursive frame small,
    /// the interpreter recursing once per IR call.
    #[inline(never)]
    fn print(&mut self, stream: Stream, arg: &PrintArg, slots: &[Val]) -> Result<(), Stop> {
        let text = match arg {
            PrintArg::Text(t) => t.clone(),
            PrintArg::Obj(h) => self
                .sh
                .heap
                .str(to_word(slots[*h as usize]).map_err(heap_stop)?)
                .map_err(heap_stop)?
                .to_string(),
            PrintArg::Value { src, .. } => slots[*src as usize].text(),
        };
        match stream {
            Stream::Stdout => self.sh.out.stdout.push_str(&text),
            Stream::Stderr => self.sh.out.stderr.push_str(&text),
            Stream::Note => self.sh.out.note.push_str(&text),
        }
        Ok(())
    }

    /// A trap's panic, with the note written before it (IR v1.4).
    #[inline(never)]
    fn trap(&self, m: &str) -> Stop {
        Stop::Panic(format!("{m}{}", self.sh.out.note))
    }

    #[inline(never)]
    fn heap_inst(&mut self, i: &Inst, locals: &[Ty], slots: &mut [Val]) -> Result<(), Stop> {
        match i {
            Inst::Heap { dst, op, a, b } => {
                let w = |x: &Option<Local>| {
                    x.map(|l| to_word(slots[l as usize]).map_err(heap_stop))
                        .unwrap_or(Ok(0))
                };
                let r = self.sh.heap.op(*op, w(a)?, w(b)?).map_err(heap_stop)?;
                if let Some(d) = dst {
                    let t = locals[*d as usize];
                    slots[*d as usize] = from_word(t, r).map_err(heap_stop)?;
                }
            }
            Inst::HeapText { dst, text } => {
                let h = self.sh.heap.text(text).map_err(heap_stop)?;
                slots[*dst as usize] = Val::Int(Ty::Obj, h as i128);
            }
            Inst::HeapOfValue { dst, src, .. } => {
                let t = slots[*src as usize].text();
                let h = self.sh.heap.text(&t).map_err(heap_stop)?;
                slots[*dst as usize] = Val::Int(Ty::Obj, h as i128);
            }
            Inst::StrReplace { dst, h, from, to } => {
                let out = self
                    .sh
                    .heap
                    .str_replace(
                        to_word(slots[*h as usize]).map_err(heap_stop)?,
                        to_word(slots[*from as usize]).map_err(heap_stop)?,
                        to_word(slots[*to as usize]).map_err(heap_stop)?,
                    )
                    .map_err(heap_stop)?;
                slots[*dst as usize] = Val::Int(Ty::Obj, out as i128);
            }
            Inst::StrParse {
                ty,
                h,
                ok,
                value,
                message,
            } => {
                let h = to_word(slots[*h as usize]).map_err(heap_stop)?;
                let (bits, msg) = self.sh.heap.str_parse(h, *ty).map_err(heap_stop)?;
                slots[*ok as usize] = Val::Bool(msg == 0);
                slots[*value as usize] = from_word(*ty, bits).map_err(heap_stop)?;
                slots[*message as usize] = Val::Int(Ty::Obj, msg as i128);
            }
            Inst::HostOpCall {
                op,
                args,
                ok,
                value,
                message,
                holds_thread,
            } => self.host_call((*op, *holds_thread), args, (*ok, *value, *message), slots)?,
            Inst::Spawn { dst, func, args } => {
                let args = args.iter().map(|a| slots[*a as usize]).collect();
                slots[*dst as usize] = self.spawn(*func, args)?;
            }
            Inst::TaskEnter => {
                self.queues().push(Default::default());
                self.open += 1;
                self.deadlines.enter_executor();
                let thread = self.thread();
                self.sh.clock.enter_executor(thread);
            }
            Inst::TaskSpawn { func, args } => {
                let args = args.iter().map(|a| slots[*a as usize]).collect();
                let Some(queue) = self.queues().last_mut() else {
                    return Err(Stop::Panic(crate::scheduler::SPAWN_OUTSIDE.into()));
                };
                queue.push_back(Task {
                    func: *func,
                    args,
                    fiber: None,
                });
            }
            Inst::TaskYield => self.suspend(false)?,
            Inst::TimeoutEnter { ms } => {
                let Val::Int(_, ms) = slots[*ms as usize] else {
                    return Err(Stop::Fault("mistyped deadline".into()));
                };
                self.deadlines.enter(ms as u64, self.sh.clock.now);
            }
            Inst::TimeoutLeave { dst } => {
                slots[*dst as usize] = Val::Bool(self.deadlines.leave(self.sh.clock.now));
            }
            Inst::Cancelled { dst } => {
                slots[*dst as usize] = Val::Bool(self.deadlines.cancelled());
            }
            Inst::TaskLeave => {
                // The main future just finished: that round made progress.
                let mut main_finished = true;
                while self.queues().last().is_some_and(|q| !q.is_empty()) {
                    self.task_round(std::mem::take(&mut main_finished))?;
                }
                self.deadlines.leave_executor();
                let thread = self.thread();
                self.sh.clock.leave_executor(thread);
                self.queues().pop();
                self.open = self.open.saturating_sub(1);
            }
            Inst::Join { dst, handle } => {
                let v = self.join(slots[*handle as usize])?;
                if let Some(d) = dst {
                    slots[*d as usize] = v;
                }
            }
            Inst::UiNode { dst, key } => {
                let key = to_word(slots[*key as usize]).map_err(heap_stop)?;
                let id = self.sh.out.ui.node(key).map_err(ui_stop)?;
                slots[*dst as usize] = Val::Int(Ty::U64, id as i128);
            }
            Inst::UiRetire { dst, id } => {
                let id = to_word(slots[*id as usize]).map_err(heap_stop)?;
                let retired = self.sh.out.ui.retire(id).map_err(ui_stop)?;
                slots[*dst as usize] = Val::Bool(retired);
            }
            Inst::UiSnapshot { dst } => {
                let text = self.sh.out.ui.snapshot().map_err(ui_stop)?;
                let h = self.sh.heap.text(&text).map_err(heap_stop)?;
                slots[*dst as usize] = Val::Int(Ty::Obj, h as i128);
            }
            Inst::UiEmit { op, id, a, b, c } => {
                let id = to_word(slots[*id as usize]).map_err(heap_stop)?;
                let word = |x: &Option<Local>| {
                    x.map(|l| to_word(slots[l as usize]).map_err(heap_stop))
                        .unwrap_or(Ok(0))
                };
                let result = match op {
                    UiOp::Begin => self.sh.out.ui.begin(id),
                    UiOp::End => self.sh.out.ui.end(id),
                    UiOp::Dir => self.sh.out.ui.dir(id, word(a)? as u32),
                    UiOp::Len => self.sh.out.ui.len(
                        id,
                        word(a)? as u32,
                        word(b)? as u32,
                        f32::from_bits(word(c)? as u32),
                    ),
                    UiOp::Style => {
                        self.sh
                            .out
                            .ui
                            .style(id, word(a)? as u32, f32::from_bits(word(b)? as u32))
                    }
                    UiOp::Text => {
                        let text = self.sh.heap.str(word(a)?).map_err(heap_stop)?.to_string();
                        self.sh.out.ui.text(id, &text)
                    }
                    UiOp::StyleU32 => {
                        self.sh
                            .out
                            .ui
                            .style_u32(id, word(a)? as u32, word(b)? as u32)
                    }
                    UiOp::Style3 => self.sh.out.ui.style3(
                        id,
                        word(a)? as u32,
                        f32::from_bits(word(b)? as u32),
                        f32::from_bits(word(c)? as u32),
                        0.0,
                    ),
                    UiOp::Cursor => self.sh.out.ui.cursor(id, word(a)? as u32),
                };
                result.map_err(ui_stop)?;
            }
            Inst::VecSet { h, i, x } => {
                self.sh
                    .heap
                    .vec_set(
                        to_word(slots[*h as usize]).map_err(heap_stop)?,
                        to_word(slots[*i as usize]).map_err(heap_stop)?,
                        to_word(slots[*x as usize]).map_err(heap_stop)?,
                    )
                    .map_err(heap_stop)?;
            }
            Inst::VecPop { present, value, h } => {
                let (p, w) = self
                    .sh
                    .heap
                    .vec_pop(to_word(slots[*h as usize]).map_err(heap_stop)?)
                    .map_err(heap_stop)?;
                slots[*present as usize] = Val::Bool(p);
                let t = locals[*value as usize];
                slots[*value as usize] = from_word(t, w).map_err(heap_stop)?;
            }
            Inst::MapGet {
                h,
                key,
                present,
                value,
            } => {
                let w = |l: &Local| to_word(slots[*l as usize]).map_err(heap_stop);
                let (p, x) = self.sh.heap.map_get(w(h)?, w(key)?).map_err(heap_stop)?;
                slots[*present as usize] = Val::Bool(p);
                slots[*value as usize] =
                    from_word(locals[*value as usize], x).map_err(heap_stop)?;
            }
            Inst::MapInsert {
                h,
                key,
                val,
                present,
                old,
            } => {
                let w = |l: &Local| to_word(slots[*l as usize]).map_err(heap_stop);
                let (p, x) = self
                    .sh
                    .heap
                    .map_insert(w(h)?, w(key)?, w(val)?)
                    .map_err(heap_stop)?;
                slots[*present as usize] = Val::Bool(p);
                slots[*old as usize] = from_word(locals[*old as usize], x).map_err(heap_stop)?;
            }
            Inst::MapRemove {
                h,
                key,
                present,
                old,
            } => {
                let w = |l: &Local| to_word(slots[*l as usize]).map_err(heap_stop);
                let (p, x) = self.sh.heap.map_remove(w(h)?, w(key)?).map_err(heap_stop)?;
                slots[*present as usize] = Val::Bool(p);
                slots[*old as usize] = from_word(locals[*old as usize], x).map_err(heap_stop)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// IR v1.20: one host operation. Arguments cross by contents; a result
    /// of the wrong kind is a fault (the host broke its own table), an
    /// error is a value for the program.
    #[inline(never)]
    fn host_call(
        &mut self,
        (op, holds_thread): (u32, bool),
        args: &[Local],
        (ok, value, message): (Local, Option<Local>, Local),
        slots: &mut [Val],
    ) -> Result<(), Stop> {
        let sig = self
            .module
            .host
            .as_ref()
            .and_then(|t| t.ops.get(op as usize))
            .ok_or_else(|| Stop::Fault(format!("unknown host operation {op}")))?;
        let mut vals = Vec::with_capacity(args.len());
        for (a, kind) in args.iter().zip(&sig.params) {
            let w = || to_word(slots[*a as usize]).map_err(heap_stop);
            vals.push(match (kind, slots[*a as usize]) {
                (HostTy::Bool, Val::Bool(b)) => HostVal::Bool(b),
                (HostTy::I64, Val::Int(Ty::I64, x)) => HostVal::I64(x as i64),
                (HostTy::U64, Val::Int(Ty::U64, x)) => HostVal::U64(x as u64),
                (HostTy::F64, Val::F64(x)) => HostVal::F64(x),
                (HostTy::I128, Val::Int(Ty::I128, x)) => HostVal::I128(x),
                (HostTy::Handle(k), Val::Int(Ty::Handle(t), x)) if *k == t => {
                    HostVal::Handle(t, x as u64)
                }
                (HostTy::VecI64, _) => {
                    HostVal::VecI64(self.sh.heap.vec_i64(w()?).map_err(heap_stop)?)
                }
                (HostTy::Str, _) => {
                    HostVal::Str(self.sh.heap.str(w()?).map_err(heap_stop)?.to_string())
                }
                (HostTy::StrVec, _) => {
                    let h = w()?;
                    let n = self.sh.heap.op(HeapOp::VecLen, h, 0).map_err(heap_stop)?;
                    let mut items = Vec::with_capacity(n as usize);
                    for i in 0..n {
                        let s = self.sh.heap.op(HeapOp::VecGet, h, i).map_err(heap_stop)?;
                        items.push(self.sh.heap.str(s).map_err(heap_stop)?.to_string());
                    }
                    HostVal::StrVec(items)
                }
                _ => return Err(Stop::Fault("mistyped host operation argument".into())),
            });
        }
        let ret = sig.ret;
        let name = sig.name.clone();
        // IRS-2: the switches of `sync` in the publication, in its order.
        if name == "std::sync::recv_ready" {
            self.switch(|r, me| r.yield_turn(me))?;
        }
        // `task::timeout` counts the time slept, on its virtual clock.
        if name == "std::time::sleep_ms" {
            if let [HostVal::U64(ms)] = vals[..] {
                self.sh.clock.now = self.sh.clock.now.saturating_add(ms);
            }
        }
        let mut io = crate::handles::IoCall::default();
        let answer = loop {
            let host = self
                .sh
                .host
                .as_deref_mut()
                .ok_or_else(|| Stop::Fault("host operation without a host".into()))?;
            let moved = io.moved();
            let std::task::Poll::Ready(answer) = host.poll_call(op, &vals, &mut io) else {
                let Some(f) = self.fiber else {
                    return Err(Stop::Fault("pending I/O without a scheduler".into()));
                };
                self.tick()?;
                if holds_thread || (self.open == 0 && self.executor.is_none()) {
                    // A thread, not a task: the other threads run first.
                    let progressed = io.moved() > moved;
                    let waiting = &mut self.sh.io_waiting;
                    crate::scheduler::thread_io_wait(f.relay, waiting, f.id, progressed);
                    self.switch(|r, me| r.yield_turn(me))?;
                    continue;
                }
                self.suspend(true)?;
                if self.deadlines.cancelled() {
                    // The call is abandoned: its outputs are never read.
                    return Ok(());
                }
                continue;
            };
            if let Some(f) = self.fiber {
                self.sh.io_waiting.remove(&f.id);
            }
            let Some(fault) = host.take_fault() else {
                break answer;
            };
            let wait = host.take_wait() && self.fiber.is_some();
            let fault = Stop::Fault(format!("host operation `{name}`: {fault}"));
            if !wait {
                return Err(fault);
            }
            match self.switch(|r, me| r.park(me)) {
                Ok(()) => {}
                Err(Stop::Relay(Refusal::Deadlock { .. })) => return Err(fault),
                Err(e) => return Err(e),
            }
        };
        if name == "std::sync::send" {
            self.wake()?;
            self.switch(|r, me| r.yield_turn(me))?;
        } else if name == drop_op_name(Opaque::SenderI64) {
            self.wake()?;
        }
        match answer {
            Ok(v) if v.kind() == ret => {
                if let Some(d) = value {
                    slots[d as usize] = match v {
                        HostVal::Unit => Val::Unit,
                        HostVal::Bool(b) => Val::Bool(b),
                        HostVal::I64(x) => Val::Int(Ty::I64, x as i128),
                        HostVal::U64(x) => Val::Int(Ty::U64, x as i128),
                        HostVal::F64(x) => Val::F64(x),
                        HostVal::I128(x) => Val::Int(Ty::I128, x),
                        HostVal::Handle(k, w) => Val::Int(Ty::Handle(k), w as i128),
                        HostVal::VecI64(items) => Val::Int(
                            Ty::Obj,
                            self.sh
                                .heap
                                .alloc(crate::heap::Object::Vec(
                                    items.into_iter().map(|x| x as u64).collect(),
                                ))
                                .map_err(heap_stop)? as i128,
                        ),
                        HostVal::Str(t) => {
                            Val::Int(Ty::Obj, self.sh.heap.text(&t).map_err(heap_stop)? as i128)
                        }
                        HostVal::StrVec(items) => {
                            let h = self.sh.heap.op(HeapOp::VecNew, 0, 0).map_err(heap_stop)?;
                            for t in items {
                                let s = self.sh.heap.text(&t).map_err(heap_stop)?;
                                self.sh.heap.op(HeapOp::VecPush, h, s).map_err(heap_stop)?;
                            }
                            Val::Int(Ty::Obj, h as i128)
                        }
                    };
                }
                slots[ok as usize] = Val::Bool(true);
                slots[message as usize] = Val::Int(Ty::Obj, 0);
            }
            Ok(v) => {
                return Err(Stop::Fault(format!(
                    "host operation `{name}` returned {:?}, declared {ret:?}",
                    v.kind()
                )))
            }
            Err(text) => {
                if let Some(d) = value {
                    slots[d as usize] = zero(ret.local_ty());
                }
                slots[ok as usize] = Val::Bool(false);
                let h = self.sh.heap.text(&text).map_err(heap_stop)?;
                slots[message as usize] = Val::Int(Ty::Obj, h as i128);
            }
        }
        Ok(())
    }

    /// One instruction that may use the heap: collect first when due, and
    /// keep the running function's locals visible while it may give the turn
    /// away (or run other tasks). Out of `exec`, like `heap_inst`.
    #[inline(never)]
    fn heap_step(&mut self, i: &Inst, locals: &[Ty], slots: &mut [Val]) -> Result<(), Stop> {
        if self.sh.heap.wants_collect() {
            self.collect(slots);
        }
        let may_switch = matches!(
            i,
            Inst::HostOpCall { .. }
                | Inst::Spawn { .. }
                | Inst::Join { .. }
                | Inst::TaskYield
                | Inst::TaskLeave
        );
        if may_switch {
            self.frames.push(slots.to_vec());
        }
        let done = self.heap_inst(i, locals, slots);
        if may_switch {
            self.frames.pop();
        }
        done
    }

    fn call(&mut self, id: FuncId, args: &[Val], depth: u32) -> Result<Val, Stop> {
        if depth >= MAX_DEPTH {
            return Err(Stop::Fault("call depth limit".into()));
        }
        let f = &self.module.functions[id as usize];
        let mut slots: Vec<Val> = f.locals.iter().map(|t| zero(*t)).collect();
        slots[..args.len()].copy_from_slice(args);
        // Frame: stack slots at increasing aligned addresses; released on
        // return (the caller's `sp` is restored).
        let saved_sp = self.sp;
        let mut frame = Vec::with_capacity(f.stack.len());
        let mut sp = self.sp;
        for s in &f.stack {
            sp = sp.div_ceil(s.align.max(1) as usize) * s.align.max(1) as usize;
            frame.push(sp);
            sp += s.size as usize;
        }
        if sp > self.mem.len() {
            return Err(Stop::Fault("stack overflow".into()));
        }
        self.sp = sp;
        let mut at = (0, 0);
        let r = self.exec(f, slots, &frame, depth, &mut at);
        self.sp = saved_sp;
        // The callers of the function that panicked find no line for their
        // own instruction, a call.
        if matches!(r, Err(Stop::Panic(_))) && self.sh.out.panic_at.is_none() {
            self.sh.out.panic_at = f.lines.at(at.0, at.1);
        }
        r
    }

    fn exec(
        &mut self,
        f: &'m Function,
        mut slots: Vec<Val>,
        frame: &[usize],
        depth: u32,
        at: &mut (BlockId, u32),
    ) -> Result<Val, Stop> {
        let mut b: BlockId = 0;
        loop {
            let blk = &f.blocks[b as usize];
            for (n, i) in blk.insts.iter().enumerate() {
                *at = (b, n as u32);
                self.tick()?;
                match i {
                    Inst::Const { dst, value } => slots[*dst as usize] = konst(*value),
                    Inst::Copy { dst, src } => slots[*dst as usize] = slots[*src as usize],
                    Inst::Bin {
                        dst,
                        op,
                        ty,
                        lhs,
                        rhs,
                    } => {
                        slots[*dst as usize] =
                            bin(*op, *ty, slots[*lhs as usize], slots[*rhs as usize])?
                    }
                    Inst::Un { dst, op, ty, src } => {
                        slots[*dst as usize] = un(*op, *ty, slots[*src as usize])?
                    }
                    Inst::Cast { dst, from, to, src } => {
                        slots[*dst as usize] = cast(*from, *to, slots[*src as usize])
                    }
                    Inst::StackAddr { dst, slot } => {
                        slots[*dst as usize] = Val::Int(Ty::Ptr, frame[*slot as usize] as i128)
                    }
                    Inst::Load {
                        dst,
                        ty,
                        addr,
                        offset,
                    } => {
                        let a = ptr(slots[*addr as usize])? + *offset as i128;
                        slots[*dst as usize] = self.load(*ty, a)?;
                    }
                    Inst::Store {
                        ty,
                        addr,
                        offset,
                        src,
                    } => {
                        let a = ptr(slots[*addr as usize])? + *offset as i128;
                        self.store(*ty, a, slots[*src as usize])?;
                    }
                    Inst::PtrAdd {
                        dst,
                        base,
                        index,
                        scale,
                    } => {
                        let Val::Int(_, i) = slots[*index as usize] else {
                            return Err(Stop::Fault("non-integer index".into()));
                        };
                        let a = ptr(slots[*base as usize])? + i * *scale as i128;
                        slots[*dst as usize] = Val::Int(Ty::Ptr, a);
                    }
                    Inst::Print { stream, arg } => self.print(*stream, arg, &slots)?,
                    i @ (Inst::Heap { .. }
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
                    | Inst::MapRemove { .. }) => self.heap_step(i, &f.locals, &mut slots)?,
                    Inst::Call { dst, func, args } => {
                        let vals: Vec<Val> = args.iter().map(|a| slots[*a as usize]).collect();
                        self.frames.push(std::mem::take(&mut slots));
                        let r = self.call(*func, &vals, depth + 1);
                        slots = self.frames.pop().unwrap_or_default();
                        let r = r?;
                        if let Some(d) = dst {
                            slots[*d as usize] = r;
                        }
                    }
                }
            }
            *at = (b, crate::lines::TERM);
            self.tick()?;
            match &blk.term {
                Term::Jump(t) => b = *t,
                Term::Branch {
                    cond,
                    then_to,
                    else_to,
                } => {
                    b = match slots[*cond as usize] {
                        Val::Bool(true) => *then_to,
                        Val::Bool(false) => *else_to,
                        _ => return Err(Stop::Fault("non-bool condition".into())),
                    }
                }
                Term::Return(Some(x)) => return Ok(slots[*x as usize]),
                Term::Return(None) => return Ok(Val::Unit),
                Term::Trap(m) => return Err(self.trap(m)),
                Term::Exit(code) => {
                    let Val::Int(Ty::I32, c) = slots[*code as usize] else {
                        return Err(Stop::Fault("exit code is not i32".into()));
                    };
                    return Err(Stop::Exit(c as i32));
                }
                Term::TrapLocated {
                    kind,
                    file,
                    line,
                    col,
                } => {
                    return Err(self.trap(&Term::located_message(*kind, file, *line, *col)));
                }
                Term::TrapBounds { len, index } => {
                    let w = |l: &Local| to_word(slots[*l as usize]).map_err(heap_stop);
                    return Err(heap_stop(crate::heap::HeapStop::IndexOutOfBounds {
                        len: w(len)?,
                        index: w(index)?,
                    }));
                }
                Term::Cancel => return Ok(Val::Unit),
                Term::Unreachable => return Err(Stop::Fault("reached unreachable block".into())),
            }
        }
    }
}

fn ptr(v: Val) -> Result<i128, Stop> {
    match v {
        Val::Int(Ty::Ptr, a) => Ok(a),
        _ => Err(Stop::Fault("not an address".into())),
    }
}

fn zero(t: Ty) -> Val {
    match t {
        Ty::F32 => Val::F32(0.0),
        Ty::F64 => Val::F64(0.0),
        Ty::Bool => Val::Bool(false),
        Ty::Unit => Val::Unit,
        Ty::U128 => Val::U128(0),
        t => Val::Int(t, 0),
    }
}

fn konst(c: Const) -> Val {
    match c {
        Const::Int { ty, value } => {
            if ty == Ty::U128 {
                Val::U128(value as u128)
            } else {
                Val::Int(ty, value)
            }
        }
        Const::Wide { ty, bits } => {
            if ty == Ty::U128 {
                Val::U128(bits)
            } else {
                Val::Int(ty, bits as i128)
            }
        }
        Const::F32Bits(b) => Val::F32(f32::from_bits(b)),
        Const::F64Bits(b) => Val::F64(f64::from_bits(b)),
        Const::Bool(b) => Val::Bool(b),
        Const::Unit => Val::Unit,
    }
}

fn trap<T>(m: &str) -> Result<T, Stop> {
    Err(Stop::Panic(m.to_string()))
}

fn checked(ty: Ty, v: i128, msg: &str) -> Result<Val, Stop> {
    if ty == Ty::U128 {
        return Ok(Val::U128(v as u128));
    }
    let (lo, hi) = range(ty);
    if v < lo || v > hi {
        trap(msg)
    } else {
        Ok(Val::Int(ty, v))
    }
}

fn bin(op: BinOp, ty: Ty, a: Val, b: Val) -> Result<Val, Stop> {
    use BinOp::*;
    match (a, b) {
        (Val::U128(x), Val::Int(_, y)) if matches!(op, Shl | Shr) => {
            if !(0..128).contains(&y) {
                return trap("shift out of range");
            }
            let n = y as u32;
            Ok(Val::U128(if op == Shl { x << n } else { x >> n }))
        }
        (Val::U128(x), Val::U128(y)) => match op {
            Add => x
                .checked_add(y)
                .map(Val::U128)
                .ok_or_else(|| Stop::Panic("attempt to add with overflow".into())),
            Sub => x
                .checked_sub(y)
                .map(Val::U128)
                .ok_or_else(|| Stop::Panic("attempt to subtract with overflow".into())),
            Mul => x
                .checked_mul(y)
                .map(Val::U128)
                .ok_or_else(|| Stop::Panic("attempt to multiply with overflow".into())),
            Div => x
                .checked_div(y)
                .map(Val::U128)
                .ok_or_else(|| Stop::Panic("division by zero".into())),
            Rem => x
                .checked_rem(y)
                .map(Val::U128)
                .ok_or_else(|| Stop::Panic("remainder by zero".into())),
            BitAnd => Ok(Val::U128(x & y)),
            BitOr => Ok(Val::U128(x | y)),
            BitXor => Ok(Val::U128(x ^ y)),
            Shl | Shr => Err(Stop::Fault("shift amount is not u64".into())),
            Eq => Ok(Val::Bool(x == y)),
            Ne => Ok(Val::Bool(x != y)),
            Lt => Ok(Val::Bool(x < y)),
            Le => Ok(Val::Bool(x <= y)),
            Gt => Ok(Val::Bool(x > y)),
            Ge => Ok(Val::Bool(x >= y)),
            WrappingAdd => Ok(Val::U128(x.wrapping_add(y))),
            WrappingSub => Ok(Val::U128(x.wrapping_sub(y))),
            WrappingMul => Ok(Val::U128(x.wrapping_mul(y))),
            MathMin | MathMax | Pow => Err(Stop::Fault("f64-only operation on an integer".into())),
            OverflowsAdd | OverflowsSub | OverflowsMul => {
                let overflows = match op {
                    OverflowsAdd => x.checked_add(y).is_none(),
                    OverflowsSub => x.checked_sub(y).is_none(),
                    _ => x.checked_mul(y).is_none(),
                };
                Ok(Val::Bool(overflows))
            }
            SaturatingAdd | SaturatingSub | SaturatingMul => {
                let exact = match op {
                    SaturatingAdd => x.checked_add(y),
                    SaturatingSub => x.checked_sub(y),
                    _ => x.checked_mul(y),
                };
                Ok(Val::U128(exact.unwrap_or(if op == SaturatingSub {
                    0
                } else {
                    u128::MAX
                })))
            }
        },
        (Val::Int(_, x), Val::Int(_, y)) => match op {
            Add => x
                .checked_add(y)
                .ok_or_else(|| Stop::Panic("attempt to add with overflow".into()))
                .and_then(|v| checked(ty, v, "attempt to add with overflow")),
            Sub => x
                .checked_sub(y)
                .ok_or_else(|| Stop::Panic("attempt to subtract with overflow".into()))
                .and_then(|v| checked(ty, v, "attempt to subtract with overflow")),
            Mul => x
                .checked_mul(y)
                .ok_or_else(|| Stop::Panic("attempt to multiply with overflow".into()))
                .and_then(|v| checked(ty, v, "attempt to multiply with overflow")),
            Div => {
                if y == 0 {
                    trap("division by zero")
                } else {
                    x.checked_div(y)
                        .ok_or_else(|| Stop::Panic("attempt to divide with overflow".into()))
                        .and_then(|v| checked(ty, v, "attempt to divide with overflow"))
                }
            }
            Rem => {
                if y == 0 {
                    trap("remainder by zero")
                } else if ty.is_signed() && x == range(ty).0 && y == -1 {
                    trap("attempt to calculate the remainder with overflow")
                } else {
                    x.checked_rem(y)
                        .ok_or_else(|| {
                            Stop::Panic("attempt to calculate the remainder with overflow".into())
                        })
                        .and_then(|v| {
                            checked(ty, v, "attempt to calculate the remainder with overflow")
                        })
                }
            }
            BitAnd => Ok(Val::Int(ty, wrap(ty, x & y))),
            BitOr => Ok(Val::Int(ty, wrap(ty, x | y))),
            BitXor => Ok(Val::Int(ty, wrap(ty, x ^ y))),
            Shl | Shr => {
                let bits = ty.int_bits().unwrap() as i128;
                if y < 0 || y >= bits {
                    return trap("shift out of range");
                }
                let n = y as u32;
                if op == Shl {
                    Ok(Val::Int(ty, wrap(ty, x << n)))
                } else {
                    // Signed `i128` shifts arithmetically; every other value
                    // in this branch is a non-negative unsigned integer.
                    Ok(Val::Int(ty, x >> n))
                }
            }
            Eq => Ok(Val::Bool(x == y)),
            Ne => Ok(Val::Bool(x != y)),
            Lt => Ok(Val::Bool(x < y)),
            Le => Ok(Val::Bool(x <= y)),
            Gt => Ok(Val::Bool(x > y)),
            Ge => Ok(Val::Bool(x >= y)),
            WrappingAdd => Ok(Val::Int(ty, wrap(ty, x.wrapping_add(y)))),
            WrappingSub => Ok(Val::Int(ty, wrap(ty, x.wrapping_sub(y)))),
            WrappingMul => Ok(Val::Int(ty, wrap(ty, x.wrapping_mul(y)))),
            MathMin | MathMax | Pow => Err(Stop::Fault("f64-only operation on an integer".into())),
            OverflowsAdd | OverflowsSub | OverflowsMul => {
                let exact = match op {
                    OverflowsAdd => x.checked_add(y),
                    OverflowsSub => x.checked_sub(y),
                    _ => x.checked_mul(y),
                };
                Ok(Val::Bool(!exact.is_some_and(|v| fits(ty, v))))
            }
            SaturatingAdd | SaturatingSub | SaturatingMul => {
                let (lo, hi) = range(ty);
                let exact = match op {
                    SaturatingAdd => x.checked_add(y),
                    SaturatingSub => x.checked_sub(y),
                    _ => x.checked_mul(y),
                };
                let v = match exact {
                    Some(v) => v.clamp(lo, hi),
                    None => match op {
                        SaturatingMul => {
                            if (x < 0) != (y < 0) {
                                lo
                            } else {
                                hi
                            }
                        }
                        // Addition and subtraction overflow in the direction
                        // of the left operand.
                        _ => {
                            if x < 0 {
                                lo
                            } else {
                                hi
                            }
                        }
                    },
                };
                Ok(Val::Int(ty, v))
            }
        },
        (Val::F64(x), Val::F64(y)) if op == Pow => Ok(Val::F64(libm_eval(LIBM_POW, x, y))),
        (Val::F64(x), Val::F64(y)) if op == MathMin || op == MathMax => {
            // STD-6.5, written independently of the machine's code.
            Ok(Val::F64(if x.is_nan() {
                y
            } else if y.is_nan() {
                x
            } else if x == y {
                if (op == MathMin) == x.is_sign_negative() {
                    x
                } else {
                    y
                }
            } else if (op == MathMin) == (x < y) {
                x
            } else {
                y
            }))
        }
        (Val::F64(x), Val::F64(y)) => fbin(op, x, y, Val::F64),
        (Val::F32(x), Val::F32(y)) => fbin(op, x, y, Val::F32),
        (Val::Bool(x), Val::Bool(y)) => Ok(Val::Bool(match op {
            Eq => x == y,
            Ne => x != y,
            BitAnd => x & y,
            BitOr => x | y,
            BitXor => x ^ y,
            Lt => !x & y,
            Le => x <= y,
            Gt => x & !y,
            Ge => x >= y,
            _ => return Err(Stop::Fault("arithmetic on bool".into())),
        })),
        (Val::Unit, Val::Unit) => Ok(Val::Bool(matches!(op, Eq | Le | Ge))),
        _ => Err(Stop::Fault("operand type mismatch".into())),
    }
}

fn fbin<F>(op: BinOp, x: F, y: F, wrapf: fn(F) -> Val) -> Result<Val, Stop>
where
    F: Copy
        + PartialOrd
        + std::ops::Add<Output = F>
        + std::ops::Sub<Output = F>
        + std::ops::Mul<Output = F>
        + std::ops::Div<Output = F>
        + std::ops::Rem<Output = F>,
{
    use BinOp::*;
    Ok(match op {
        Add => wrapf(x + y),
        Sub => wrapf(x - y),
        Mul => wrapf(x * y),
        Div => wrapf(x / y),
        Rem => wrapf(x % y),
        Eq => Val::Bool(x == y),
        Ne => Val::Bool(x != y),
        Lt => Val::Bool(x < y),
        Le => Val::Bool(x <= y),
        Gt => Val::Bool(x > y),
        Ge => Val::Bool(x >= y),
        _ => return Err(Stop::Fault("bit operation on float".into())),
    })
}

fn un(op: UnOp, ty: Ty, a: Val) -> Result<Val, Stop> {
    match (op, a) {
        (UnOp::Neg, Val::Int(_, x)) => x
            .checked_neg()
            .ok_or_else(|| Stop::Panic("attempt to negate with overflow".into()))
            .and_then(|v| checked(ty, v, "attempt to negate with overflow")),
        (UnOp::Neg, Val::U128(x)) => {
            if x == 0 {
                Ok(Val::U128(0))
            } else {
                trap("attempt to negate with overflow")
            }
        }
        (UnOp::Neg, Val::F64(x)) => Ok(Val::F64(-x)),
        (UnOp::Neg, Val::F32(x)) => Ok(Val::F32(-x)),
        (UnOp::Not, Val::Bool(b)) => Ok(Val::Bool(!b)),
        (UnOp::Not, Val::Int(_, x)) => Ok(Val::Int(ty, wrap(ty, !x))),
        (UnOp::Not, Val::U128(x)) => Ok(Val::U128(!x)),
        (UnOp::Abs, Val::Int(_, x)) => x
            .checked_abs()
            .ok_or_else(|| Stop::Panic("attempt to negate with overflow".into()))
            .and_then(|v| checked(ty, v, "attempt to negate with overflow")),
        (UnOp::WrappingNeg, Val::Int(_, x)) => Ok(Val::Int(ty, wrap(ty, x.wrapping_neg()))),
        (UnOp::SaturatingNeg, Val::Int(_, x)) => {
            let (lo, hi) = range(ty);
            Ok(Val::Int(ty, x.checked_neg().unwrap_or(hi).clamp(lo, hi)))
        }
        (UnOp::Abs, Val::F64(x)) => Ok(Val::F64(x.abs())),
        (UnOp::Sqrt, Val::F64(x)) => Ok(Val::F64(x.sqrt())),
        (UnOp::Floor, Val::F64(x)) => Ok(Val::F64(x.floor())),
        (UnOp::Ceil, Val::F64(x)) => Ok(Val::F64(x.ceil())),
        (UnOp::Round, Val::F64(x)) => Ok(Val::F64(x.round())),
        (op, Val::F64(x)) if op.libm_code().is_some() => {
            Ok(Val::F64(libm_eval(op.libm_code().unwrap(), x, 0.0)))
        }
        _ => Err(Stop::Fault("bad unary operand".into())),
    }
}

/// `as` with Rust semantics.
pub fn cast(from: Ty, to: Ty, v: Val) -> Val {
    if from == to {
        return v;
    }
    match (v, to) {
        (Val::U128(x), t) if t.is_int() => int_from_bits(t, x),
        (Val::Int(_, x), t) if t.is_int() => int_from_bits(t, x as u128),
        (Val::Bool(b), t) if t.is_int() => int_from_bits(t, b as u128),
        (Val::U128(x), Ty::F64) => Val::F64(x as f64),
        (Val::U128(x), Ty::F32) => Val::F32(x as f32),
        (Val::Int(_, x), Ty::F64) => Val::F64(if from.is_signed() {
            x as f64
        } else {
            x as u128 as f64
        }),
        (Val::Int(_, x), Ty::F32) => Val::F32(if from.is_signed() {
            x as f32
        } else {
            x as u128 as f32
        }),
        (Val::Bool(b), Ty::Bool) => Val::Bool(b),
        (Val::F64(x), t) if t.is_int() => float_to_int(t, x),
        (Val::F32(x), t) if t.is_int() => float_to_int(t, x as f64),
        (Val::F64(x), Ty::F32) => Val::F32(x as f32),
        (Val::F64(x), Ty::F64) => Val::F64(x),
        (Val::F32(x), Ty::F64) => Val::F64(x as f64),
        (Val::F32(x), Ty::F32) => Val::F32(x),
        (other, _) => other,
    }
}

fn int_from_bits(to: Ty, bits: u128) -> Val {
    if to == Ty::U128 {
        Val::U128(bits)
    } else {
        Val::Int(to, wrap(to, bits as i128))
    }
}

/// Saturating float → int (`as`): NaN → 0, out of range → bound, truncation.
fn float_to_int(t: Ty, x: f64) -> Val {
    if x.is_nan() {
        return zero(t);
    }
    if t == Ty::U128 {
        if x <= 0.0 {
            Val::U128(0)
        } else if x >= u128::MAX as f64 {
            Val::U128(u128::MAX)
        } else {
            Val::U128(x.trunc() as u128)
        }
    } else if t == Ty::I128 {
        if x <= i128::MIN as f64 {
            Val::Int(t, i128::MIN)
        } else if x >= i128::MAX as f64 {
            Val::Int(t, i128::MAX)
        } else {
            Val::Int(t, x.trunc() as i128)
        }
    } else {
        let (lo, hi) = range(t);
        Val::Int(
            t,
            if x <= lo as f64 {
                lo
            } else if x >= hi as f64 {
                hi
            } else {
                x.trunc() as i128
            },
        )
    }
}

/// IR v1.20 (UI-D30): the real host of [`std_host_table`] for a development
/// run: the given program arguments, the process environment, the file
/// system and standard input. Every failure is the error value the program
/// sees (`Err(Error)`), worded like the publication runtime's.
pub struct StdHost {
    table: HostTable,
    args: Vec<String>,
    /// IR v1.23: the run's channels and sockets, released with the host.
    handles: crate::handles::Handles,
    fault: Option<String>,
}

impl StdHost {
    /// `args[0]` is the program name, as for `std::env::args` on the
    /// publication path.
    pub fn new(args: Vec<String>) -> Self {
        StdHost {
            table: std_host_table(),
            args,
            handles: Default::default(),
            fault: None,
        }
    }

    /// Run a module linked before the clocks.
    pub fn legacy_v8(args: Vec<String>) -> Self {
        Self {
            table: crate::ir::std_host_table_v8(),
            ..Self::new(args)
        }
    }

    /// Run a module linked before the durable file operations.
    pub fn legacy_v7(args: Vec<String>) -> Self {
        Self {
            table: crate::ir::std_host_table_v7(),
            ..Self::new(args)
        }
    }

    /// Run a module linked before network timeouts.
    pub fn legacy_v6(args: Vec<String>) -> Self {
        Self {
            table: crate::ir::std_host_table_v6(),
            ..Self::new(args)
        }
    }

    /// Run a module linked before pollable sockets.
    pub fn legacy_v5(args: Vec<String>) -> Self {
        Self {
            table: crate::ir::std_host_table_v5(),
            ..Self::new(args)
        }
    }

    /// Run a module linked against the TCP-only handle table.
    pub fn legacy_v3(args: Vec<String>) -> Self {
        Self {
            table: std_host_table_v3(),
            ..Self::new(args)
        }
    }

    /// Supply the D6 standard table to a module lowered against v2.
    pub fn legacy_v2(args: Vec<String>) -> Self {
        Self {
            table: std_host_table_v2(),
            ..Self::new(args)
        }
    }

    /// Supply the original standard table to a module lowered against v1.
    pub fn legacy_v1(args: Vec<String>) -> Self {
        Self {
            table: std_host_table_v1(),
            ..Self::new(args)
        }
    }
}

impl Host for StdHost {
    fn poll_call(
        &mut self,
        op: u32,
        args: &[HostVal],
        io: &mut crate::handles::IoCall,
    ) -> std::task::Poll<Result<HostVal, String>> {
        use std::task::Poll;
        let Some(sig) = self
            .table
            .ops
            .get(op as usize)
            .filter(|s| s.name.ends_with("_async"))
        else {
            return Poll::Ready(self.call(op, args.to_vec()));
        };
        match self.handles.poll_io(&sig.name, args, io) {
            Ok(p) => p,
            Err(crate::handles::Fault(m)) => {
                self.fault = Some(m.clone());
                Poll::Ready(Err(m))
            }
        }
    }
    fn table(&self) -> &HostTable {
        &self.table
    }
    fn take_fault(&mut self) -> Option<String> {
        self.fault.take()
    }
    fn take_wait(&mut self) -> bool {
        self.handles.take_wait()
    }
    fn retained_words(&self, root: &mut dyn FnMut(u64)) {
        self.handles.retained_words(root);
    }
    fn call(&mut self, op: u32, args: Vec<HostVal>) -> Result<HostVal, String> {
        match self.handle_call(op, &args) {
            Some(Ok(answer)) => answer,
            Some(Err(crate::handles::Fault(m))) => {
                self.fault = Some(m.clone());
                Err(m)
            }
            None => self.plain_call(op, args),
        }
    }
}

impl StdHost {
    /// IR v1.23: the operations on opaque handles; `None` for the others.
    fn handle_call(
        &mut self,
        op: u32,
        args: &[HostVal],
    ) -> Option<Result<Result<HostVal, String>, crate::handles::Fault>> {
        use crate::handles::Fault;
        use HostVal::{Bool, Handle, Str, I64, U64};
        let name = self.table.ops.get(op as usize)?.name.clone();
        if !name.starts_with("std::sync::")
            && !name.starts_with("std::net::")
            && !name.starts_with("std::http::")
            && !name.starts_with("std::drop::")
        {
            return None;
        }
        let h = &mut self.handles;
        let k = |kind: Opaque| move |w: u64| Handle(kind, w);
        Some(match (name.as_str(), args) {
            ("std::sync::channel", []) => h.channel().map(k(Opaque::ChannelI64)).map(Ok),
            ("std::sync::sender", [Handle(Opaque::ChannelI64, c)]) => {
                h.sender(*c).map(k(Opaque::SenderI64)).map(Ok)
            }
            ("std::sync::clone_sender", [Handle(Opaque::SenderI64, s)]) => {
                h.clone_sender(*s).map(k(Opaque::SenderI64)).map(Ok)
            }
            ("std::sync::receiver", [Handle(Opaque::ChannelI64, c)]) => {
                h.receiver(*c).map(k(Opaque::ReceiverI64)).map(Ok)
            }
            ("std::sync::send", [Handle(Opaque::SenderI64, s), I64(v)]) => {
                h.send(*s, *v).map(Bool).map(Ok)
            }
            ("std::sync::recv_ready", [Handle(Opaque::ReceiverI64, r)]) => {
                h.recv_ready(*r).map(Bool).map(Ok)
            }
            ("std::sync::recv_take", [Handle(Opaque::ReceiverI64, r)]) => {
                h.recv_take(*r).map(I64).map(Ok)
            }
            ("std::net::listen", [Str(a)]) => h.listen(a).map(|r| r.map(k(Opaque::TcpListener))),
            ("std::net::local_port", [Handle(Opaque::TcpListener, l)]) => {
                h.local_port(*l).map(U64).map(Ok)
            }
            ("std::net::accept", [Handle(Opaque::TcpListener, l)]) => {
                h.accept(*l).map(|r| r.map(k(Opaque::TcpStream)))
            }
            ("std::net::connect", [Str(a)]) => h.connect(a).map(|r| r.map(k(Opaque::TcpStream))),
            ("std::net::connect_timeout", [Str(a), U64(n)]) => h
                .connect_timeout(a, *n)
                .map(|r| r.map(k(Opaque::TcpStream))),
            ("std::net::set_timeout", [Handle(Opaque::TcpStream, s), U64(n)]) => {
                h.set_timeout(*s, *n).map(|r| r.map(|()| HostVal::Unit))
            }
            ("std::net::read_line_ready", [Handle(Opaque::TcpStream, s)]) => {
                h.read_line_ready(*s).map(|r| r.map(Bool))
            }
            ("std::net::read_line_take", [Handle(Opaque::TcpStream, s)]) => {
                h.read_line_take(*s).map(Str).map(Ok)
            }
            ("std::net::read_exact", [Handle(Opaque::TcpStream, s), U64(n)]) => {
                h.read_exact(*s, *n).map(|r| r.map(Str))
            }
            ("std::net::write_str", [Handle(Opaque::TcpStream, s), Str(t)]) => {
                h.write_str(*s, t).map(|r| r.map(|()| HostVal::Unit))
            }
            (
                "std::http::respond",
                [Handle(Opaque::TcpStream, s), U64(status), Str(mime), Str(body)],
            ) => h
                .respond(*s, *status, mime, body)
                .map(|r| r.map(|()| HostVal::Unit)),
            ("std::http::get", [Str(url)]) => h
                .http_send(url, "GET", "text/plain", "")
                .map(|r| r.map(k(Opaque::HttpResponse))),
            ("std::http::post", [Str(url), Str(mime), Str(body)]) => h
                .http_send(url, "POST", mime, body)
                .map(|r| r.map(k(Opaque::HttpResponse))),
            (field, [Handle(Opaque::HttpResponse, r)]) if field.starts_with("std::http::") => {
                h.response_field(*r, field).map(|v| {
                    Ok(match v {
                        crate::handles::HostValue::Status(n) => U64(n),
                        crate::handles::HostValue::Text(t) => Str(t),
                    })
                })
            }
            ("std::http::read_request", [Handle(Opaque::TcpStream, s)]) => {
                h.read_request(*s).map(|r| r.map(k(Opaque::HttpRequest)))
            }
            ("std::http::header_ready", [Handle(Opaque::HttpRequest, r), Str(name)]) => {
                h.header_ready(*r, name).map(Bool).map(Ok)
            }
            (field, [Handle(Opaque::HttpRequest, r)]) if field.starts_with("std::http::") => {
                h.request_field(*r, field).map(Str).map(Ok)
            }
            (drop, [Handle(kind, w)]) if drop == crate::ir::drop_op_name(*kind) => {
                h.release(*kind, *w).map(|()| HostVal::Unit).map(Ok)
            }
            _ => Err(Fault(format!("bad call of host operation `{name}`"))),
        })
    }

    fn plain_call(&mut self, op: u32, args: Vec<HostVal>) -> Result<HostVal, String> {
        let name = self
            .table
            .ops
            .get(op as usize)
            .map(|o| o.name.as_str())
            .ok_or_else(|| format!("unknown host operation {op}"))?;
        match (name, args.as_slice()) {
            ("std::env::args", []) => Ok(HostVal::StrVec(self.args.clone())),
            // Messages and newline handling are the publication runtime's
            // (`rv_*_real` in the codegen prelude), word for word.
            ("std::env::var", [HostVal::Str(k)]) => std::env::var(k)
                .map(HostVal::Str)
                .map_err(|e| format!("cannot read environment variable `{k}`: {e}")),
            ("std::fs::read_to_string", [HostVal::Str(p)]) => rv_bounded_file(p, RV_FILE_MAX_READ)
                .map(HostVal::Str)
                .map_err(|e| format!("cannot read file `{p}`: {e}")),
            ("std::fs::write_string", [HostVal::Str(p), HostVal::Str(t)]) => std::fs::write(p, t)
                .map(|_| HostVal::Unit)
                .map_err(|e| format!("cannot write file `{p}`: {e}")),
            ("std::time::now_ms", []) => Ok(HostVal::U64(rv_clock_wall_ms())),
            ("std::time::monotonic_ms", []) => Ok(HostVal::U64(rv_clock_monotonic_ms())),
            ("std::time::sleep_ms", [HostVal::U64(ms)]) => {
                std::thread::sleep(std::time::Duration::from_millis(*ms));
                Ok(HostVal::Unit)
            }
            ("std::fs::write_atomic", [HostVal::Str(a), HostVal::Str(b)]) => {
                rv_durable_write_atomic(a, b).map(|()| HostVal::Unit)
            }
            ("std::fs::append_string", [HostVal::Str(a), HostVal::Str(b)]) => {
                rv_durable_append_string(a, b).map(|()| HostVal::Unit)
            }
            ("std::fs::rename", [HostVal::Str(a), HostVal::Str(b)]) => {
                rv_durable_rename(a, b).map(|()| HostVal::Unit)
            }
            ("std::fs::remove_file", [HostVal::Str(a)]) => {
                rv_durable_remove_file(a).map(|()| HostVal::Unit)
            }
            ("std::fs::create_dir", [HostVal::Str(a)]) => {
                rv_durable_create_dir(a).map(|()| HostVal::Unit)
            }
            ("std::fs::exists", [HostVal::Str(p)]) => {
                Ok(HostVal::Bool(std::path::Path::new(p).exists()))
            }
            ("std::io::read_line", []) => {
                match rv_bounded_line(std::io::stdin().lock(), RV_STDIN_MAX_LINE) {
                    Ok(Some(line)) => Ok(HostVal::Str(line)),
                    Ok(None) => Err(RV_STDIN_END.to_string()),
                    Err(e) => Err(format!("cannot read standard input: {e}")),
                }
            }
            ("std::math::sum_i64", [HostVal::VecI64(values)]) => {
                exact_sum_i64(values).map(HostVal::I128)
            }
            _ => Err(format!("bad call of host operation `{name}`")),
        }
    }
}

/// Every partial sum fits: even the extremal `i64`s repeated fewer than
/// 2^64 times have a sum within `i128`. Scheduling cannot affect the result.
fn exact_sum_i64(values: &[i64]) -> Result<i128, String> {
    const CHUNK: usize = 1 << 16;
    let sum = |part: &[i64]| part.iter().map(|&x| i128::from(x)).sum::<i128>();
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(values.len() / CHUNK);
    if workers < 2 {
        return Ok(sum(values));
    }
    std::thread::scope(|scope| {
        let mut parts = Vec::with_capacity(workers);
        let mut total = 0;
        let mut error = None;
        for chunk in values.chunks(values.len().div_ceil(workers)) {
            match std::thread::Builder::new().spawn_scoped(scope, move || sum(chunk)) {
                Ok(part) => parts.push(part),
                Err(e) => {
                    error = Some(format!("cannot spawn sum worker: {e}"));
                    break;
                }
            }
        }
        for part in parts {
            match part.join() {
                Ok(part) => total += part,
                Err(_) => {
                    error = Some("sum worker failed".into());
                }
            }
        }
        error.map_or(Ok(total), Err)
    })
}
