//! Per-function hot swap on the native backend (gate T16, ADR-021/022/024).
//!
//! # Model
//!
//! * **Slots.** Every function name gets a stable slot in a call table; all
//!   calls go through `Ctx::table` (see the crate docs). A *version* is one
//!   immutable table of code addresses.
//! * **Editor side ([`HotEngine`]).** `update` compiles **only the functions
//!   whose canonical form changed** (plus the callers of a function whose
//!   signature changed) into a new JIT module, copies the other addresses from
//!   the current table, and publishes the new version in a one-slot mailbox.
//!   Anything incompatible is refused and nothing is published (fail-closed).
//! * **Real-time side ([`RtRunner`]).** `poll` is called at a safepoint (a
//!   block boundary): it takes the pending version, if any, with one atomic
//!   swap. No compilation, no allocation, no deallocation, no lock, no
//!   blocking happens on that thread (real-time entries only: an experimental
//!   heap-state `HostCall` runner clones its heap and takes a lock in `poll`):
//!   the version it leaves goes to a
//!   `retired` slot that the editor side frees (`HotEngine::collect`). If the
//!   retired slot is still full, the swap simply waits for the next boundary.
//! * **Rollback (HR-1.5, real-time entries only).** The runner keeps the
//!   previous version. If the new code traps, it returns to the previous
//!   version and re-runs the same sample with it, so a bad edit never produces
//!   a trap on the audio output.
//! * **Migration (HR-1.7, HR-1.9).** A version with another state schema
//!   carries `migrate` and preallocated buffers. `poll` runs `migrate` on the
//!   runner, between two calls, then switches: no call can run between the
//!   read of the old state and the first use of the new one, so no update is
//!   lost. The work is bounded by the runner's fuel budget; on a trap or an
//!   exhausted budget the version is refused and the running one keeps its
//!   state. For the same reason a migrated version that has completed one
//!   call is no longer rolled back to the older schema.
//! * **Host calls.** `HostCall` is an editor-side entry for hot-swappable UI
//!   view/update functions. It may allocate, print and emit UI commands. Each
//!   call gets a fresh `OutputSink`; a non-value outcome restores
//!   the host-owned state but reports the outcome without switching versions.
//!
//! # Heap state (experimental, off by default)
//!
//! [`HotEngine::start_experimental_heap_state`] lets a `HostCall` `State`
//! hold run-heap handles (`String`, `Vec`): see
//! `docs/rfc/RFC-JIT-HEAP-STATE.md` (PROPOSED). The runner owns one heap
//! next to the state words; a call runs on a copy of both and commits them
//! together. Real-time entries refuse such a state in every case.
//!
//! # Entry kinds
//!
//! Real-time entries are `fn(f32) -> f32`, `fn(f64) -> f64` and the stateful
//! DSP entry `process_sample(&mut State, f32) -> f32`. Editor-side entries are
//! no-argument functions and `HostCall`, whose exact surface is
//! `fn(state: &mut State, op: u64, key: u64, value: f32) -> ()`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::stops::{line_of, panic_code, StopLines, Stops};
use cranelift_jit::JITModule;
use ravum_lang_ir::heap::Heap;
use ravum_lang_ir::ir::{Function, Inst, Module, StateInfo, Ty};

use crate::{compile_funcs, exec, new_jit_module, Ctx, JitError, CODE_TRAP0, DEFAULT_FUEL};

/// Signature of the host entry point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    F32ToF32,
    F64ToF64,
    /// `fn process_sample(state: &mut State, input: f32) -> f32` with a
    /// host-owned `struct State` (RFC-E11-DSP-BLOCK surface).
    DspF32,
    /// A no-argument entry (`main`, `check`) run on demand from the editor
    /// side (`ravum-lang watch --backend jit`); not a real-time entry.
    Nullary(Ty),
    /// `fn(state: &mut State, op: u64, key: u64, value: f32) -> ()`.
    /// Hot-swappable UI view/update entry with host-owned state and per-call
    /// output; not a real-time entry.
    HostCall,
}

impl EntryKind {
    fn of(f: &Function) -> Option<EntryKind> {
        match (f.params, f.locals.first(), f.ret) {
            (1, Some(Ty::F32), Ty::F32) => Some(EntryKind::F32ToF32),
            (1, Some(Ty::F64), Ty::F64) => Some(EntryKind::F64ToF64),
            (2, Some(Ty::Ptr), Ty::F32)
                if f.locals.get(1) == Some(&Ty::F32) && f.state_param == Some(0) =>
            {
                Some(EntryKind::DspF32)
            }
            (4, Some(Ty::Ptr), Ty::Unit)
                if f.locals.get(1) == Some(&Ty::U64)
                    && f.locals.get(2) == Some(&Ty::U64)
                    && f.locals.get(3) == Some(&Ty::F32)
                    && f.state_param == Some(0) =>
            {
                Some(EntryKind::HostCall)
            }
            (0, _, r) if r != Ty::Ptr => Some(EntryKind::Nullary(r)),
            _ => None,
        }
    }

    fn has_host_state(self) -> bool {
        matches!(self, EntryKind::DspF32 | EntryKind::HostCall)
    }

    fn is_real_time(self) -> bool {
        !matches!(self, EntryKind::Nullary(_) | EntryKind::HostCall)
    }
}

fn require_state<'a>(
    ir: &'a Module,
    entry: &str,
    heap_state: bool,
) -> Result<&'a StateInfo, Refusal> {
    let state = ir.state.as_ref().ok_or_else(|| {
        Refusal::EntrySignature(format!(
            "{entry}: a host-owned entry declares `struct State`"
        ))
    })?;
    if state.has_heap_handles && !heap_state {
        return Err(Refusal::HeapState(entry.to_string()));
    }
    Ok(state)
}

/// Registered code of [`Refusal::HeapState`] (`diagnostics.md` §3.6.2).
pub const E_HR_STATE_HEAP: &str = "E-HR-STATE-HEAP";

/// Why an update was refused. The running version is untouched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    EntryMissing(String),
    /// The entry signature differs from the one the host was started with.
    EntrySignature(String),
    /// The host-owned `State` of this entry holds run-heap handles
    /// (`String`, `Vec`, ...): the heap lives for one call, so the handles
    /// would dangle at the next one.
    HeapState(String),
    Invalid(String),
    Codegen(String),
    /// The schema of `struct State` changed (HR-1.3) and the module has no
    /// `migrate` taking the current schema (HR-1.7): the running version and
    /// its state continue.
    StateSchemaChanged {
        old: String,
        new: String,
    },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::EntryMissing(e) => write!(f, "entry `{e}` is missing"),
            Refusal::EntrySignature(e) => write!(f, "entry `{e}` changed signature"),
            Refusal::HeapState(e) => write!(
                f,
                "{E_HR_STATE_HEAP}: entry `{e}`: host-owned `State` contains a run-heap \
                 handle (`String`, `Vec`, ...), which this JIT entry cannot keep \
                 between calls"
            ),
            Refusal::Invalid(e) => write!(f, "invalid IR: {e}"),
            Refusal::Codegen(e) => write!(f, "code generation failed: {e}"),
            Refusal::StateSchemaChanged { old, new } => {
                write!(f, "state schema changed ({old} -> {new})")
            }
        }
    }
}

impl From<JitError> for Refusal {
    fn from(e: JitError) -> Self {
        match e {
            JitError::Invalid(s) => Refusal::Invalid(s),
            JitError::Codegen(s) => Refusal::Codegen(s),
        }
    }
}

/// State words at a 16-byte aligned address (`i128`/`u128` fields). The box
/// holds one spare word and never moves, so the start stays aligned.
#[derive(Debug)]
struct Words {
    raw: Box<[u64]>,
    start: usize,
}

impl Words {
    fn zeroed(len: usize) -> Self {
        let raw = vec![0u64; len + 1].into_boxed_slice();
        let start = usize::from(!(raw.as_ptr() as usize).is_multiple_of(16));
        Words { raw, start }
    }
}

impl std::ops::Deref for Words {
    type Target = [u64];
    fn deref(&self) -> &[u64] {
        &self.raw[self.start..self.start + self.raw.len() - 1]
    }
}

impl std::ops::DerefMut for Words {
    fn deref_mut(&mut self) -> &mut [u64] {
        let end = self.start + self.raw.len() - 1;
        &mut self.raw[self.start..end]
    }
}

/// The state buffers (state, pre-call backup) of one state schema, and the
/// heap its handles name (experimental heap state only).
#[derive(Debug)]
pub struct StateBufs {
    state: Words,
    backup: Words,
    heap: Option<Box<Heap>>,
}

/// Keep only what the handles in `state` reach. The words are scanned
/// conservatively; call it only when no compiled code is running.
fn collect_state_heap(heap: &mut Heap, state: &[u64]) {
    heap.collect(state.iter().copied());
}

/// One immutable version of the call table.
#[derive(Debug)]
pub struct Version {
    pub generation: u64,
    table: Box<[usize]>,
    /// C-friendly adapters for nullary wide returns (0 when not needed).
    host_table: Box<[usize]>,
    entry_slot: u32,
    /// Engine-assigned id of the state schema this version's code expects
    /// (0: no state). The runner compares it before running the version.
    schema: u64,
    /// The state this version left behind when a migrated one replaced it, so
    /// a rollback finds its own schema again. Freed on the editor side only.
    bufs: Option<StateBufs>,
    /// How to take the state over from the previous schema.
    migration: Option<Migration>,
    /// The module starts threads or tasks (`Nullary` entries only).
    threads: bool,
    /// Source lines of this version's panics; unchanged code may have moved.
    lines: StopLines,
}

/// Largest state (in 8-byte words) a live migration accepts.
pub const MAX_MIGRATION_WORDS: usize = 4096;

/// [`Mailbox::migration_trap`] value of a `migrate` whose UI output is invalid.
const MIGRATE_UI_FAILED: u64 = u64::MAX;
/// [`Mailbox::migration_trap`] value of a `migrate` over the stack budget.
const MIGRATE_STACK: u64 = u64::MAX - 1;
/// Stack a `migrate` may need on a real-time runner (the audio bound of
/// EFF-4.14): the thread calling [`RtRunner::poll`] must have this much free.
pub const MIGRATE_RT_STACK_LIMIT: u64 = 256 * 1024;
/// Stack one `process_sample`, `f32`/`f64` entry may need on a real-time
/// runner (the audio bound of EFF-4.14).
pub const ENTRY_RT_STACK_LIMIT: u64 = 256 * 1024;
/// Return address, saved frame pointer and native helpers, per frame.
const FRAME_OVERHEAD: u64 = 256;

/// `migrate` of one version, run by the runner at its adoption (HR-1.7).
#[derive(Debug)]
struct Migration {
    /// Schema id `migrate` reads.
    from: u64,
    code: usize,
    /// Stack bytes `code` and its callees need.
    stack: u64,
    /// Destination buffers, allocated on the editor side; taken on success.
    bufs: Option<StateBufs>,
    /// Text table (`HostCall` only).
    messages: Box<[String]>,
}

/// The single exchange point between the two threads.
#[derive(Debug, Default)]
pub struct Mailbox {
    /// Trap code of the last refused `migrate` (0 = none), cleared by the
    /// editor when it reports it.
    migration_trap: AtomicU64,
    /// Newest generation with a migration the runner has adopted or refused.
    migration_resolved: AtomicU64,
    pending: AtomicPtr<Version>,
    retired: AtomicPtr<Version>,
    /// Generation the runner executes, and the one it can roll back to (0 =
    /// none).
    pub active_generation: AtomicU64,
    pub previous_generation: AtomicU64,
    /// Oldest generation the runner may still execute. One word, stored
    /// after the runner let go of anything older, and never decreasing: a
    /// late read keeps too much code, never too little. The two fields
    /// above cannot serve: a rollback exchanges them between two loads.
    oldest_held: AtomicU64,
    /// Last generation abandoned because it trapped (0 = none).
    pub rolled_back_generation: AtomicU64,
    /// Last generation the runner did not adopt because its code expects
    /// another state schema than the one running (0 = none).
    pub schema_refused_generation: AtomicU64,
    /// Last trap code seen on the real-time side (0 = none).
    pub last_trap: AtomicU64,
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        raw::reclaim(self.pending.swap(std::ptr::null_mut(), SeqCst));
        raw::reclaim(self.retired.swap(std::ptr::null_mut(), SeqCst));
    }
}

/// What one safepoint did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PollEvent {
    /// A new version became current.
    pub adopted: bool,
    /// Its state was converted by `migrate`.
    pub migrated: bool,
    /// A version was refused because its `migrate` did not complete.
    pub refused: bool,
}

/// What the editor remembers of a generation the runner may hold.
#[derive(Debug, Clone, Default)]
struct GenerationInfo {
    /// HR-1.1 digest of its `struct State` (DSP and HostCall entries).
    digest: Option<String>,
    /// IR v1.20: host operation table of its module (UI-D30).
    host_ops: Option<ravum_lang_ir::ir::HostTable>,
}

/// What an accepted update did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateReport {
    pub generation: u64,
    /// The state schema changes through `migrate` (HR-1.7): the runner runs
    /// it at its next safepoint; [`HotEngine::collect_migration`] reports a
    /// refusal.
    pub migration_pending: bool,
    /// Functions compiled for this version.
    pub recompiled: Vec<String>,
    /// Functions whose previous machine code is reused as is.
    pub reused: usize,
    pub compile_time: Duration,
}

/// Stack bytes a function and its callees need, from the frame sizes of the
/// compiled code.
struct StackWalk<'a> {
    ir: &'a Module,
    frame: &'a dyn Fn(usize) -> u64,
    limit: u64,
    /// Count each function of a recursive cycle once instead of refusing it.
    recursion: bool,
}

impl<'a> StackWalk<'a> {
    fn new(ir: &'a Module, frame: &'a dyn Fn(usize) -> u64, limit: u64, recursion: bool) -> Self {
        StackWalk {
            ir,
            frame,
            limit,
            recursion,
        }
    }

    /// Longest path from `root` over the strongly connected components of the
    /// call graph, a component needing the sum of its frames: never less than
    /// any chain without repetition. The walk (Tarjan) keeps its own chain: a
    /// long one must not overflow the editor's stack. The error says why the
    /// need is refused.
    fn need(&self, root: usize) -> Result<u64, String> {
        // Discovery rank of each function met.
        let mut rank = BTreeMap::new();
        // Need of each function whose component is complete.
        let mut done = BTreeMap::new();
        // Functions of the incomplete components, in discovery order.
        let mut open = Vec::new();
        let mut chain = vec![self.enter(root, &mut rank, &mut open)];
        while let Some(top) = chain.last_mut() {
            if let Some(&callee) = top.calls.get(top.next) {
                top.next += 1;
                match rank.get(&callee) {
                    Some(_) if done.contains_key(&callee) => {}
                    Some(_) if !self.recursion => return Err("recursion".into()),
                    Some(&seen) => top.low = top.low.min(seen),
                    None => {
                        let next = self.enter(callee, &mut rank, &mut open);
                        chain.push(next);
                    }
                }
                continue;
            }
            let (function, low) = (top.function, top.low);
            chain.pop();
            if low < rank[&function] {
                if let Some(caller) = chain.last_mut() {
                    caller.low = caller.low.min(low);
                }
                continue;
            }
            let start = open.iter().rposition(|f| *f == function);
            let component = open.split_off(start.expect("an entered function is open"));
            let (mut frames, mut deepest) = (0u64, 0);
            for &f in &component {
                // 16 bytes per parameter: arguments a caller may pass on the stack.
                let params = 16 * u64::from(self.ir.functions[f].params);
                frames += (self.frame)(f) + FRAME_OVERHEAD + params;
                // Only callees outside this component are done yet.
                for callee in self.callees(f) {
                    deepest = deepest.max(done.get(&callee).copied().unwrap_or(0));
                }
            }
            let need = frames + deepest;
            if need > self.limit {
                return Err(format!("it needs {need} bytes"));
            }
            done.extend(component.into_iter().map(|f| (f, need)));
        }
        Ok(done[&root])
    }

    fn callees(&self, function: usize) -> impl Iterator<Item = usize> + 'a {
        let blocks = &self.ir.functions[function].blocks;
        blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter_map(|i| match i {
                Inst::Call { func, .. } => Some(*func as usize),
                _ => None,
            })
    }

    fn enter(
        &self,
        function: usize,
        rank: &mut BTreeMap<usize, usize>,
        open: &mut Vec<usize>,
    ) -> Walked {
        let low = rank.len();
        rank.insert(function, low);
        open.push(function);
        Walked {
            function,
            calls: self.callees(function).collect(),
            next: 0,
            low,
        }
    }
}

/// One function of the chain [`StackWalk::need`] is walking.
struct Walked {
    function: usize,
    calls: Vec<usize>,
    next: usize,
    /// Lowest rank of an open function it reaches.
    low: usize,
}

/// Editor-side owner of all compiled code.
pub struct HotEngine {
    modules: BTreeMap<u64, JITModule>,
    slots: BTreeMap<String, u32>,
    slot_sig: Vec<(Vec<Ty>, Ty)>,
    canon: Vec<Option<String>>,
    table: Vec<usize>,
    host_table: Vec<usize>,
    owner: Vec<u64>,
    /// Version generation → module generations its table points into.
    live: BTreeMap<u64, BTreeSet<u64>>,
    generation: u64,
    stops: Stops,
    mailbox: Arc<Mailbox>,
    entry: String,
    kind: EntryKind,
    /// `State` may hold run-heap handles (experimental, `HostCall` only).
    heap_state: bool,
    /// Schema ids by HR-1.1 digest of `struct State`; never reused.
    schemas: BTreeMap<String, u64>,
    /// Every generation the runner holds or may still adopt.
    info: BTreeMap<u64, GenerationInfo>,
    /// Generation last put in `mailbox.pending`.
    published: u64,
    /// Generation of the last published migration.
    migrating: Option<u64>,
    /// Machine stack bytes of each slot's frame.
    frames: Vec<u64>,
}

/// Fuel of one real-time **attempt** (V2-G10, DEC-1225-10). The unit is one
/// IR instruction of the entry's code: a function entry is charged the whole
/// function, each loop back-edge the loop's body (`cost.rs`). Aggregate
/// copies and `[x; N]` are unrolled, one instruction per leaf, so their size
/// is paid; an operation run by a host helper or a long sequence weighs more
/// (float `%` 500, trigonometry 200, 128-bit `/` `%` 128; see `cost.rs`). An edit that loops or recurses without end,
/// or copies large arrays in a long loop, traps and the runner rolls back to
/// the previous version.
///
/// Budgets, made explicit:
/// - **per attempt**: `RT_FUEL` (or the host's [`RtRunner::set_fuel_budget`]);
/// - **rollback re-run**: the previous version runs the same call once more,
///   with its own budget of the same size;
/// - **total per call**: therefore at most twice the budget,
///   [`RT_FUEL_MAX_PER_CALL`] by default (a call is never retried more
///   than once);
/// - **per audio block**: the block length times the total per call.
///
/// Fuel is a work bound in the fuel model, **not** a time bound: the time a
/// unit costs depends on the code and the machine, and is qualified
/// separately on physical hardware (`tools/qualification/`). At the default,
/// one attempt of a minimal spinning loop measured about 0.3 ms on a
/// development machine (AMD Zen 2). The default is above the largest entry of
/// the test suite (about 640 000 units) and far above ordinary DSP code (a
/// 64-tap filter: about 2 000). Code that does more work per sample is refused
/// in the same way as an endless loop, unless the host raises the budget.
pub const RT_FUEL: u64 = 1_000_000;
/// V2-G10: bound on the fuel of one call, all attempts included (the
/// trapping attempt plus the single re-run after rollback), at the default
/// budget.
pub const RT_FUEL_MAX_PER_CALL: u64 = 2 * RT_FUEL;

/// Real-time side: calls the entry and switches versions at safepoints.
pub struct RtRunner {
    mailbox: Arc<Mailbox>,
    current: Box<Version>,
    previous: Option<Box<Version>>,
    /// `previous` trapped and was rolled back from: it is only held until the
    /// next adoption retires it, and never runs again.
    previous_rejected: bool,
    /// `current` was migrated and has not completed a call yet: `previous`
    /// still holds the same information, in the older schema.
    unproven_migration: bool,
    ctx: Ctx,
    kind: EntryKind,
    fuel: u64,
    /// V2-G10: fuel of the last **call**, all attempts included (the trapping
    /// one and its re-run after rollback), not only the last attempt.
    call_fuel: u64,
    /// Host-owned state (DSP or HostCall), 16-byte aligned, and the copy taken
    /// before each call so a failed version cannot leave it half-written.
    state: Words,
    backup: Words,
    /// The heap named by the handles of `state` (experimental heap state;
    /// `None` otherwise).
    heap: Option<Box<Heap>>,
}

fn signature(f: &Function) -> (Vec<Ty>, Ty) {
    (f.locals[..f.params as usize].to_vec(), f.ret)
}

impl HotEngine {
    /// Compile `ir` (generation 1) and return the engine and its runner.
    pub fn start(ir: &Module, entry: &str) -> Result<(HotEngine, RtRunner), Refusal> {
        Self::start_if(ir, entry, || true)
    }

    /// Check freshness on the editor thread after codegen, before committing generation one.
    pub fn start_if(
        ir: &Module,
        entry: &str,
        fresh: impl FnOnce() -> bool,
    ) -> Result<(HotEngine, RtRunner), Refusal> {
        Self::start_with(ir, entry, false, fresh)
    }

    /// EXPERIMENTAL prototype, not a language guarantee: like
    /// [`HotEngine::start`], but a `HostCall` entry may keep a `State` holding
    /// `String`/`Vec` across calls and hot swaps. Every other entry kind
    /// refuses such a state as `start` does.
    pub fn start_experimental_heap_state(
        ir: &Module,
        entry: &str,
    ) -> Result<(HotEngine, RtRunner), Refusal> {
        Self::start_with(ir, entry, true, || true)
    }

    fn start_with(
        ir: &Module,
        entry: &str,
        experimental_heap_state: bool,
        fresh: impl FnOnce() -> bool,
    ) -> Result<(HotEngine, RtRunner), Refusal> {
        let id = ir
            .func_id(entry)
            .ok_or_else(|| Refusal::EntryMissing(entry.into()))?;
        let kind = EntryKind::of(&ir.functions[id as usize]).ok_or_else(|| {
            Refusal::EntrySignature(format!(
                "{entry}: expected fn() -> T, fn(f32) -> f32, fn(f64) -> f64, \
                 process_sample(&mut State, f32) -> f32 or \
                 host_call(&mut State, u64, u64, f32) -> ()"
            ))
        })?;
        let mut engine = HotEngine {
            modules: BTreeMap::new(),
            slots: BTreeMap::new(),
            slot_sig: Vec::new(),
            canon: Vec::new(),
            table: Vec::new(),
            host_table: Vec::new(),
            owner: Vec::new(),
            live: BTreeMap::new(),
            generation: 0,
            stops: Stops::default(),
            mailbox: Arc::default(),
            migrating: None,
            frames: Vec::new(),
            entry: entry.to_string(),
            kind,
            heap_state: experimental_heap_state && kind == EntryKind::HostCall,
            schemas: BTreeMap::new(),
            info: BTreeMap::new(),
            published: 0,
        };
        let words = if kind.has_host_state() {
            let st = require_state(ir, entry, engine.heap_state)?;
            // A zeroed word is not an object: only `init` can make one.
            if st.has_heap_handles && ir.func_id("init").is_none() {
                return Err(Refusal::Invalid(format!(
                    "{entry}: a heap `State` needs `fn init() -> State`"
                )));
            }
            (st.size as usize).div_ceil(8).max(1)
        } else {
            1
        };
        let version = engine.build(ir, fresh)?.0;
        // Allocated here, on the editor side, never on the real-time thread.
        let mut state = Words::zeroed(words);
        let backup = Words::zeroed(words);
        let mut heap = engine.heap_state.then(Box::<Heap>::default);
        if kind.has_host_state() {
            engine.run_init(ir, &version, &mut state, heap.as_deref_mut())?;
        }
        engine
            .mailbox
            .active_generation
            .store(version.generation, SeqCst);
        let runner = RtRunner {
            call_fuel: 0,
            mailbox: engine.mailbox.clone(),
            current: version,
            previous: None,
            previous_rejected: false,
            unproven_migration: false,
            ctx: Ctx {
                code: 0,
                depth: 0,
                fuel: DEFAULT_FUEL,
                table: 0,
                out: 0,
                scratch: 0,
                scratch2: 0,
                stack_floor: 0,
                stack_budget: 0,
                fiber: 0,
                roots_top: 0,
                roots_end: 0,
                site: 0,
            },
            kind,
            // A real-time entry gets a bounded budget per call; editor-side
            // runs (`Nullary` and `HostCall`) keep the large default.
            fuel: if kind.is_real_time() {
                RT_FUEL
            } else {
                DEFAULT_FUEL
            },
            state,
            backup,
            heap,
        };
        Ok((engine, runner))
    }

    /// Run `fn init() -> State` (lowered with its result address) once into
    /// the state buffer, on the editor side. Without `init`, the state is
    /// zero.
    fn run_init(
        &self,
        ir: &Module,
        v: &Version,
        state: &mut [u64],
        heap: Option<&mut Heap>,
    ) -> Result<(), Refusal> {
        let Some(id) = ir.func_id("init") else {
            return Ok(());
        };
        let f = &ir.functions[id as usize];
        if f.params != 1
            || f.locals[0] != Ty::Ptr
            || f.ret != Ty::Unit
            || !f.state_result
            || f.state_param.is_some()
        {
            return Err(Refusal::EntrySignature(
                "init: expected fn() -> State".into(),
            ));
        }
        let slot = self.slots["init"] as usize;
        let mut sink = crate::exec::OutputSink::new(&self.stops.texts);
        let mut ctx = Ctx {
            code: 0,
            depth: 0,
            fuel: DEFAULT_FUEL,
            table: v.table.as_ptr() as usize,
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
        if heap.is_some() {
            sink.heap.defer_collection();
        }
        sink.attach(&mut ctx);
        exec::call1::<usize, u8>(
            v.table[slot] as *const u8,
            state.as_mut_ptr() as usize,
            &mut ctx,
        );
        ctx.out = 0;
        if ctx.code != 0 {
            return Err(Refusal::Invalid(format!(
                "init stopped with code {}",
                ctx.code
            )));
        }
        if self.kind == EntryKind::HostCall {
            if let Err(e) = sink.out.ui.finish() {
                return Err(Refusal::Invalid(format!("init stopped: {}", e.message())));
            }
        }
        if let Some(heap) = heap {
            *heap = std::mem::take(&mut sink.heap);
            collect_state_heap(heap, state);
        }
        Ok(())
    }

    pub fn mailbox(&self) -> &Arc<Mailbox> {
        &self.mailbox
    }

    /// Interned trap messages (index = code - 3).
    /// IR v1.20: the host table the current code expects, if any.
    pub fn host_ops(&self) -> Option<&ravum_lang_ir::ir::HostTable> {
        let active = self.mailbox.active_generation.load(SeqCst);
        self.info.get(&active)?.host_ops.as_ref()
    }

    pub fn messages(&self) -> &[String] {
        &self.stops.texts
    }

    /// Message of a trap code reported by the runner.
    pub fn trap_message(&self, code: u64) -> Option<&str> {
        let c = code as u32;
        if c >= CODE_TRAP0 {
            self.stops
                .texts
                .get((c - CODE_TRAP0) as usize)
                .map(|s| s.as_str())
        } else {
            None
        }
    }

    /// Digest of the state schema the next module has to match: the one of
    /// the version still in the mailbox, else of the version the runner
    /// executes (after a rollback, the one it came back to). The runner may
    /// move in between: it checks the schema again before running anything.
    fn target_digest(&self) -> Option<String> {
        let g = if self.mailbox.pending.load(SeqCst).is_null() {
            self.mailbox.active_generation.load(SeqCst)
        } else {
            self.published
        };
        self.info.get(&g)?.digest.clone()
    }

    fn schema_id(&mut self, digest: &str) -> u64 {
        let next = self.schemas.len() as u64 + 1;
        *self.schemas.entry(digest.to_string()).or_insert(next)
    }

    /// The host observed a newer revision of the sources: take back what the
    /// runner has not adopted (H2). Returns whether something was taken back.
    ///
    /// The exchange on the mailbox decides: if this call comes first, the
    /// runner never sees the candidate; if the runner took it first, it is
    /// the active version and the newer revision is the next update. Nothing
    /// is added to the real-time side.
    pub fn withdraw(&mut self) -> bool {
        // The machine code of a withdrawn version stays (its `live` entry
        // does): later versions may reuse it, as after a refused migration.
        let pending = raw::take(&self.mailbox.pending);
        if pending.is_some() {
            self.migrating = None;
        }
        pending.is_some()
    }

    /// Compile what changed in `ir` and publish it for the next safepoint.
    pub fn update(&mut self, ir: &Module) -> Result<UpdateReport, Refusal> {
        self.update_if(ir, || true)
    }

    /// Like update, but discard stale code before changing tables or requesting migration.
    /// The predicate runs on the editor thread, never on the runner.
    pub fn update_if(
        &mut self,
        ir: &Module,
        fresh: impl FnOnce() -> bool,
    ) -> Result<UpdateReport, Refusal> {
        let id = ir
            .func_id(&self.entry)
            .ok_or_else(|| Refusal::EntryMissing(self.entry.clone()))?;
        if EntryKind::of(&ir.functions[id as usize]) != Some(self.kind) {
            return Err(Refusal::EntrySignature(self.entry.clone()));
        }
        // A published migration runs with its own version's call table: nothing
        // may replace or borrow it before the runner has decided on it.
        if self.migration_pending() {
            return Err(Refusal::Invalid(
                "a state migration is not adopted yet; retry after the next safepoint".into(),
            ));
        }
        let mut from = None;
        if self.kind.has_host_state() {
            let new = require_state(ir, &self.entry, self.heap_state)?
                .digest
                .clone();
            let old = self.target_digest().unwrap_or_default();
            if new != old {
                self.check_migration(ir, &old, new)?;
                from = Some(old);
            }
        }
        let (mut version, mut report) = self.build(ir, fresh)?;
        if let Some(from) = from {
            version.migration = Some(self.migration(ir, &from)?);
            self.migrating = Some(version.generation);
        }
        if let Some(old) = raw::take(&self.mailbox.pending) {
            self.live.remove(&old.generation);
        }
        report.migration_pending = version.migration.is_some();
        self.published = version.generation;
        self.mailbox.pending.store(Box::into_raw(version), SeqCst);
        self.collect();
        Ok(report)
    }

    /// Compile the changed functions and build the next table (not published).
    fn build(
        &mut self,
        ir: &Module,
        fresh: impl FnOnce() -> bool,
    ) -> Result<(Box<Version>, UpdateReport), Refusal> {
        let started = Instant::now();
        ir.validate().map_err(Refusal::Invalid)?;
        // IRS-5/IRS-6: fibers only live inside one `Nullary` run, which
        // borrows the runner, so `poll` (the adoption point) never sees a
        // suspended stack. Entries called per sample or per UI event have no
        // scheduler and refuse them by name.
        let threads = crate::first_thread_use(ir);
        if let Some(f) = threads.filter(|_| !matches!(self.kind, EntryKind::Nullary(_))) {
            return Err(Refusal::Invalid(format!(
                "threads and tasks are not supported under hot swap for a real-time or UI \
                 entry (IRS-5/IRS-6), in `{f}`"
            )));
        }
        // UI-D30: host operations only in an on-demand entry run by the
        // editor with a host; real-time and UI host-call entries refuse them
        // by name (INV-05: no host call on the audio thread).
        if !matches!(self.kind, EntryKind::Nullary(_)) {
            crate::refuse_host_ops(ir).map_err(|e| {
                Refusal::Invalid(format!(
                    "{e}; a real-time or UI entry never calls the host (INV-05)"
                ))
            })?;
        }
        // Only entries that keep a host-owned `State` buffer across calls
        // (DSP, UI host calls) need it handle-free; an on-demand entry
        // (`main`, `check`) never sees that buffer, even if the module
        // declares a `State` for another mode.
        if self.kind.has_host_state() {
            let st = require_state(ir, &self.entry, self.heap_state)?;
            // Structural validation already bounds the alignment; this keeps
            // the historical diagnostic text for a state wider than the host
            // buffer's 16-byte alignment.
            if st.align > 16 || ir.migrate_from.as_ref().is_some_and(|s| s.align > 16) {
                return Err(Refusal::Invalid(
                    "state alignment exceeds the host buffer's 16-byte alignment".into(),
                ));
            }
        }
        // INV-05: no I/O and no allocation on the real-time thread.
        // Conservative: any `Print` or heap instruction anywhere in the
        // module refuses a real-time entry.
        if self.kind.is_real_time() {
            // IR v1.22: ending the process is I/O too (INV-05).
            if ir.functions.iter().any(|f| {
                f.blocks
                    .iter()
                    .any(|b| matches!(b.term, ravum_lang_ir::ir::Term::Exit(_)))
            }) {
                return Err(Refusal::Invalid(format!(
                    "{}: real-time entry may reach `process::exit` (INV-05)",
                    self.entry
                )));
            }
            let mut kinds = ir
                .functions
                .iter()
                .flat_map(|f| f.blocks.iter().flat_map(|b| b.insts.iter()));
            if let Some(i) = kinds.find(|i| i.touches_heap_or_io()) {
                let what = if matches!(i, Inst::Print { .. }) {
                    "`io::print*`"
                } else {
                    "a heap allocation or access (`String`/`Vec`/`Map`)"
                };
                return Err(Refusal::Invalid(format!(
                    "{what} in a module with a real-time entry (INV-05)"
                )));
            }
        }
        // Stage slot assignments; committed only once compilation succeeded.
        let mut slots = self.slots.clone();
        let mut slot_of = Vec::with_capacity(ir.functions.len());
        for f in &ir.functions {
            let next = slots.len() as u32;
            slot_of.push(*slots.entry(f.name.clone()).or_insert(next));
        }
        let sig_changed: BTreeSet<u32> = ir
            .functions
            .iter()
            .zip(&slot_of)
            .filter(|(f, s)| {
                self.slot_sig
                    .get(**s as usize)
                    .is_some_and(|old| *old != signature(f))
            })
            .map(|(_, s)| *s)
            .collect();
        let mut which = Vec::new();
        let mut canons = Vec::new();
        for (i, f) in ir.functions.iter().enumerate() {
            let c = canonical(f, &slot_of);
            let slot = slot_of[i] as usize;
            let calls_changed_sig = f.blocks.iter().flat_map(|b| &b.insts).any(|inst| {
                matches!(inst, Inst::Call { func, .. }
                    | Inst::Spawn { func, .. }
                    | Inst::TaskSpawn { func, .. }
                    if sig_changed.contains(&slot_of[*func as usize]))
            });
            let same = self.canon.get(slot).and_then(|c| c.as_ref()) == Some(&c);
            if !same || calls_changed_sig {
                which.push(i);
            }
            canons.push(c);
        }
        let generation = self.generation + 1;
        let mut table = self.table.clone();
        let mut owner = self.owner.clone();
        let mut host_table = self.host_table.clone();
        let mut frames = self.frames.clone();
        frames.resize(slots.len(), 0);
        table.resize(slots.len(), 0);
        host_table.resize(slots.len(), 0);
        owner.resize(slots.len(), 0);
        let message_count = self.stops.texts.len();
        let compiled = if !which.is_empty() {
            let mut module = new_jit_module(self.kind.is_real_time())?;
            let (ids, wide_host, sizes) = compile_funcs(
                &mut module,
                ir,
                &which,
                &slot_of,
                &mut self.stops,
                !self.kind.is_real_time(),
            )?;
            for (i, size) in sizes {
                frames[slot_of[i] as usize] = u64::from(size);
            }
            for (i, fid) in ids {
                let slot = slot_of[i] as usize;
                table[slot] = module.get_finalized_function(fid) as usize;
                owner[slot] = generation;
            }
            for (i, fid) in wide_host {
                host_table[slot_of[i] as usize] = module.get_finalized_function(fid) as usize;
            }
            Some(module)
        } else {
            None
        };
        if !fresh() {
            if let Some(module) = compiled {
                raw::free_module(module);
            }
            self.stops.truncate(message_count);
            return Err(Refusal::Invalid("source changed during compilation".into()));
        }
        if let Err(why) = self.check_entry_stack(ir, &slot_of, &frames) {
            if let Some(module) = compiled {
                raw::free_module(module);
            }
            self.stops.truncate(message_count);
            return Err(Refusal::Invalid(why));
        }
        if let Some(module) = compiled {
            self.modules.insert(generation, module);
        }
        // Commit.
        self.generation = generation;
        self.slots = slots;
        self.slot_sig
            .resize(self.slots.len(), (Vec::new(), Ty::Unit));
        self.canon.resize(self.slots.len(), None);
        for (i, f) in ir.functions.iter().enumerate() {
            let slot = slot_of[i] as usize;
            self.slot_sig[slot] = signature(f);
            self.canon[slot] = Some(canons[i].clone());
        }
        self.frames = frames;
        self.table = table.clone();
        self.host_table = host_table.clone();
        self.owner = owner.clone();
        // A slot whose function was removed keeps its last address: no caller
        // in this version can reach it (the checker rejected such calls).
        let used: BTreeSet<u64> = owner.iter().copied().filter(|g| *g != 0).collect();
        self.live.insert(generation, used);
        let entry_slot = self.slots[&self.entry];
        let digest = if self.kind.has_host_state() {
            let state = require_state(ir, &self.entry, self.heap_state)?;
            Some(state.digest.clone())
        } else {
            None
        };
        let schema = digest.as_deref().map_or(0, |d| self.schema_id(d));
        let recompiled = which
            .iter()
            .map(|i| ir.functions[*i].name.clone())
            .collect();
        let report = UpdateReport {
            generation,
            migration_pending: false,
            recompiled,
            reused: ir.functions.len() - which.len(),
            compile_time: started.elapsed(),
        };
        let version = Box::new(Version {
            generation,
            table: table.into_boxed_slice(),
            host_table: host_table.into_boxed_slice(),
            entry_slot,
            schema,
            bufs: None,
            migration: None,
            threads: threads.is_some(),
            lines: self.stops.lines(ir, &slot_of),
        });
        self.info.insert(
            generation,
            GenerationInfo {
                digest,
                host_ops: ir.host.clone(),
            },
        );
        Ok((version, report))
    }

    /// HR-1.3/HR-1.7: a changed state schema is accepted only when the
    /// module's `migrate` takes exactly the current schema.
    fn check_migration(&self, ir: &Module, old: &str, new: String) -> Result<(), Refusal> {
        let from = ir.migrate_from.as_ref().map(|m| m.digest.as_str());
        let Some(migrate) = ir.func_id("migrate").filter(|_| from == Some(old)) else {
            return Err(Refusal::StateSchemaChanged {
                old: old.to_string(),
                new,
            });
        };
        let f = &ir.functions[migrate as usize];
        if f.params != 2
            || f.ret != Ty::Unit
            || f.locals.get(..2) != Some([Ty::Ptr, Ty::Ptr].as_slice())
            || !f.state_result
            || !f.migrate_param
            || f.state_param.is_some()
        {
            return Err(Refusal::EntrySignature(
                "migrate: expected fn(old: &T) -> &mut State".into(),
            ));
        }
        let st = require_state(ir, &self.entry, self.heap_state)?;
        let size = st.size.max(ir.migrate_from.as_ref().map_or(0, |m| m.size));
        if (size as usize).div_ceil(8) > MAX_MIGRATION_WORDS {
            return Err(Refusal::Invalid(format!(
                "state larger than {MAX_MIGRATION_WORDS} words cannot be migrated while running"
            )));
        }
        Ok(())
    }

    /// The migration of the version just built from `ir` (checked before).
    fn migration(&mut self, ir: &Module, from: &str) -> Result<Migration, Refusal> {
        let limit = if self.kind.is_real_time() {
            MIGRATE_RT_STACK_LIMIT
        } else {
            crate::STACK_BUDGET as u64
        };
        let id = ir.func_id("migrate").expect("checked by check_migration");
        let frame = |f: usize| self.frames[self.slots[&ir.functions[f].name] as usize];
        let stack = StackWalk::new(ir, &frame, limit, false)
            .need(id as usize)
            .map_err(|why| {
                Refusal::Invalid(format!(
                    "migrate cannot run on the runner's stack ({why}; limit {limit} bytes)"
                ))
            })?;
        let st = require_state(ir, &self.entry, self.heap_state)?;
        let words = (st.size as usize).div_ceil(8).max(1);
        let slot = self.slots["migrate"] as usize;
        Ok(Migration {
            from: self.schema_id(from),
            code: self.table[slot],
            stack,
            bufs: Some(StateBufs {
                state: Words::zeroed(words),
                backup: Words::zeroed(words),
                heap: None,
            }),
            messages: if self.kind == EntryKind::HostCall {
                self.stops.texts.clone().into_boxed_slice()
            } else {
                Box::default()
            },
        })
    }

    /// The stack guard runs after the prologue has already touched the frame,
    /// so what the entry needs is checked before a version is published.
    /// Recursion stays accepted (the guard traps it, DEC-1225-10 only warns),
    /// but each chain, the frames of a recursive cycle added once, must fit.
    /// No-argument entries are not checked.
    fn check_entry_stack(
        &self,
        ir: &Module,
        slot_of: &[u32],
        frames: &[u64],
    ) -> Result<(), String> {
        let limit = match self.kind {
            EntryKind::DspF32 | EntryKind::F32ToF32 | EntryKind::F64ToF64 => ENTRY_RT_STACK_LIMIT,
            EntryKind::HostCall => crate::STACK_BUDGET as u64,
            EntryKind::Nullary(_) => return Ok(()),
        };
        let Some(id) = ir.func_id(&self.entry) else {
            return Ok(());
        };
        let frame = |f: usize| frames[slot_of[f] as usize];
        match StackWalk::new(ir, &frame, limit, true).need(id as usize) {
            Ok(_) => Ok(()),
            Err(why) => Err(format!(
                "`{}` cannot run on the runner's stack ({why}; limit {limit} bytes)",
                self.entry
            )),
        }
    }

    /// Whether a published migration has not been run by the runner yet.
    pub fn migration_pending(&self) -> bool {
        self.migrating
            .is_some_and(|g| self.mailbox.migration_resolved.load(SeqCst) < g)
    }

    /// [`HotEngine::collect`], returning the refusal of a migration the runner
    /// could not complete (trap or fuel budget in `migrate`).
    pub fn collect_migration(&mut self) -> Result<(), Refusal> {
        self.collect();
        let code = self.mailbox.migration_trap.swap(0, SeqCst);
        if code == 0 {
            return Ok(());
        }
        let why = match code {
            MIGRATE_UI_FAILED => "invalid UI output",
            MIGRATE_STACK => "stack need over the runner's stack budget",
            c if c == crate::CODE_FUEL as u64 => "fuel budget exhausted",
            c => self.trap_message(c).unwrap_or("fault"),
        };
        Err(Refusal::Invalid(format!("migrate trapped: {why}")))
    }

    /// Free what the runner has retired and the machine code no live version
    /// uses any more. Editor side only.
    pub fn collect(&mut self) {
        self.collect_retired();
    }

    fn collect_retired(&mut self) {
        if let Some(g) = raw::reclaim(self.mailbox.retired.swap(std::ptr::null_mut(), SeqCst)) {
            let _ = g;
        }
        let oldest = self.mailbox.oldest_held.load(SeqCst);
        // Versions older than what the runner holds can never run again.
        self.live.retain(|g, _| *g >= oldest);
        self.info.retain(|g, _| *g >= oldest);
        let keep: BTreeSet<u64> = self.live.values().flatten().copied().collect();
        let dead: Vec<u64> = self
            .modules
            .keys()
            .copied()
            .filter(|g| !keep.contains(g))
            .collect();
        for g in dead {
            if let Some(m) = self.modules.remove(&g) {
                raw::free_module(m);
            }
        }
    }

    /// Number of JIT modules still holding machine code.
    pub fn live_modules(&self) -> usize {
        self.modules.len()
    }
}

impl Drop for HotEngine {
    fn drop(&mut self) {
        // Free machine code only when the runner is gone; otherwise leak it
        // (safe: code that may still run is never unmapped).
        if Arc::strong_count(&self.mailbox) == 1 {
            for (_, m) in std::mem::take(&mut self.modules) {
                raw::free_module(m);
            }
        }
    }
}

impl RtRunner {
    /// Safepoint: adopt the pending version if there is one. Wait-free, no
    /// allocation, except for an experimental heap-state `HostCall` runner,
    /// which clones its heap. A version with another state schema first runs
    /// its `migrate` here, within the fuel budget. Returns whether the version
    /// changed.
    pub fn poll(&mut self) -> bool {
        self.poll_event().adopted
    }

    /// [`RtRunner::poll`], also reporting a migration or its refusal.
    pub fn poll_event(&mut self) -> PollEvent {
        let mut ev = PollEvent::default();
        if !self.mailbox.retired.load(SeqCst).is_null() {
            return ev; // the editor has not collected yet; retry later
        }
        let Some(mut next) = raw::take(&self.mailbox.pending) else {
            return ev;
        };
        // aarch64: code finalized on the editor thread may sit stale in this
        // core's instruction pipeline; `isb` discards prefetched instructions
        // before the first call into the new version (no allocation, INV-05).
        raw::instruction_barrier();
        let mut left = None;
        if next.schema != self.current.schema {
            // Without a `migrate` from the running schema (a rollback happened
            // after the editor chose it) the code never runs. The check above
            // found the `retired` slot empty.
            let Some(m) = next
                .migration
                .as_ref()
                .filter(|m| m.from == self.current.schema)
            else {
                self.mailbox
                    .schema_refused_generation
                    .store(next.generation, SeqCst);
                self.mailbox
                    .migration_resolved
                    .store(next.generation, SeqCst);
                self.mailbox.retired.store(Box::into_raw(next), SeqCst);
                return ev;
            };
            debug_assert!(m.bufs.is_some());
            if let Err(code) = self.migrate(&mut next) {
                self.mailbox.migration_trap.store(code, SeqCst);
                self.mailbox
                    .migration_resolved
                    .store(next.generation, SeqCst);
                self.mailbox.retired.store(Box::into_raw(next), SeqCst);
                ev.refused = true;
                return ev;
            }
            // Moves of `Box`es, no allocation: the new state comes in, ours
            // leaves with the version we quit.
            if let Some(bufs) = next.migration.as_mut().and_then(|m| m.bufs.take()) {
                left = Some(self.replace_bufs(bufs));
                ev.migrated = true;
            }
        }
        let generation = next.generation;
        let migration = next.migration.is_some();
        let mut old = std::mem::replace(&mut self.current, next);
        if left.is_some() {
            old.bufs = left;
        }
        ev.adopted = true;
        self.previous_rejected = false;
        self.unproven_migration = ev.migrated;
        if let Some(prev) = self.previous.replace(old) {
            self.mailbox.retired.store(Box::into_raw(prev), SeqCst);
        }
        let pg = self.previous.as_ref().map(|v| v.generation).unwrap_or(0);
        self.mailbox.previous_generation.store(pg, SeqCst);
        self.mailbox
            .active_generation
            .store(self.current.generation, SeqCst);
        if migration {
            self.mailbox.migration_resolved.store(generation, SeqCst);
        }
        // `current` is newer than `pg`, unless a rollback left them swapped.
        let held = self.current.generation.min(pg);
        self.mailbox.oldest_held.store(held, SeqCst);
        ev
    }

    /// Run `next`'s `migrate` from the current state into its own buffers. The
    /// current state is only read (`migrate` gets a copy), so a failure leaves
    /// it intact. No allocation for a real-time entry: its module has no heap,
    /// I/O or host instruction.
    fn migrate(&mut self, next: &mut Version) -> Result<(), u64> {
        let Some(m) = next.migration.as_mut() else {
            return Ok(());
        };
        let Some(bufs) = m.bufs.as_mut() else {
            return Ok(());
        };
        let budget = match self.ctx.stack_budget {
            0 => crate::STACK_BUDGET,
            set => set,
        };
        if m.stack > budget as u64 {
            return Err(MIGRATE_STACK);
        }
        self.backup.copy_from_slice(&self.state);
        let ctx = &mut self.ctx;
        ctx.code = 0;
        ctx.depth = 0;
        ctx.fuel = self.fuel;
        ctx.table = next.table.as_ptr() as usize;
        ctx.scratch = 0;
        ctx.scratch2 = 0;
        let mut sink = (self.kind == EntryKind::HostCall).then(|| {
            let mut sink = crate::exec::OutputSink::new(&m.messages);
            // `migrate` reads and may move objects of a copy of the heap.
            if let Some(heap) = &self.heap {
                sink.heap = Heap::clone(heap);
                sink.heap.defer_collection();
            }
            sink
        });
        // Only now: `ctx` keeps the address of the sink.
        if let Some(sink) = sink.as_mut() {
            sink.attach(ctx);
        }
        exec::call2::<usize, usize, u8>(
            m.code as *const u8,
            bufs.state.as_mut_ptr() as usize,
            self.backup.as_mut_ptr() as usize,
            ctx,
        );
        ctx.out = 0;
        if ctx.code != 0 {
            return Err(ctx.code as u64);
        }
        if let Some(sink) = sink.as_mut() {
            if sink.out.ui.finish().is_err() {
                return Err(MIGRATE_UI_FAILED);
            }
            if self.heap.is_some() {
                let mut heap = Box::new(std::mem::take(&mut sink.heap));
                collect_state_heap(&mut heap, &bufs.state);
                bufs.heap = Some(heap);
            }
        }
        Ok(())
    }

    /// Make `b` the runner's buffers and return the previous ones.
    fn replace_bufs(&mut self, b: StateBufs) -> StateBufs {
        StateBufs {
            state: std::mem::replace(&mut self.state, b.state),
            backup: std::mem::replace(&mut self.backup, b.backup),
            heap: std::mem::replace(&mut self.heap, b.heap),
        }
    }

    pub fn generation(&self) -> u64 {
        self.current.generation
    }

    /// Roll back to the previous version after a trap (HR-1.5). Without one
    /// that has not been rejected, the running version stays.
    fn roll_back(&mut self, code: u32) -> bool {
        self.mailbox.last_trap.store(code as u64, SeqCst);
        match self.previous.take_if(|_| !self.previous_rejected) {
            Some(mut prev) => {
                // Back to the previous version's own state if it ran on
                // another schema (it was left with it at adoption).
                let left = prev.bufs.take().map(|b| self.replace_bufs(b));
                self.unproven_migration = false;
                let mut bad = std::mem::replace(&mut self.current, prev);
                if left.is_some() {
                    bad.bufs = left;
                }
                self.mailbox
                    .rolled_back_generation
                    .store(bad.generation, SeqCst);
                self.previous = Some(bad);
                self.previous_rejected = true;
                self.mailbox
                    .active_generation
                    .store(self.current.generation, SeqCst);
                self.mailbox.previous_generation.store(0, SeqCst);
                true
            }
            None => false,
        }
    }

    /// Per-**attempt** fuel budget, in IR instructions (see [`RT_FUEL`]; an
    /// entry that is not real-time counts entries and back-edges); a call costs at most
    /// twice this (one re-run after rollback). 0 is refused (no call could
    /// run), and so is a budget whose doubled total would not fit a `u64`:
    /// the total of a call is then always representable. Called by the host
    /// outside the audio callback.
    pub fn set_fuel_budget(&mut self, fuel: u64) {
        assert!(fuel > 0, "fuel budget");
        assert!(
            fuel <= u64::MAX / 2,
            "fuel budget: the total of two attempts must fit a u64"
        );
        self.fuel = fuel;
    }

    pub fn fuel_budget(&self) -> u64 {
        self.fuel
    }

    /// Fuel the last call consumed **in total** (V2-G10): a trapping attempt
    /// plus its re-run after rollback, when there was one. A deterministic
    /// measure of a call's work in the fuel model (see [`RT_FUEL`]; a charge
    /// the budget cannot cover traps without being taken), independent of the host's clock and load; it is
    /// not a bound on execution time. Reads one field; never allocates.
    pub fn last_fuel_used(&self) -> u64 {
        self.call_fuel
    }

    /// Native stack bytes compiled code may use below the host's call
    /// (default [`crate::STACK_BUDGET`], 1 MiB). A host whose audio thread
    /// has a small stack (an OS audio callback) sets less: deeper code then
    /// traps (rollback) instead of overflowing.
    pub fn set_stack_budget(&mut self, bytes: usize) {
        assert!(bytes >= 16 << 10, "stack budget below 16 KiB");
        self.ctx.stack_budget = bytes;
    }

    /// The entry's shape (an audio host picks the per-sample call).
    pub fn kind(&self) -> EntryKind {
        self.kind
    }

    /// Process one sample (entry `fn(f32) -> f32`). Never traps: a trap rolls
    /// back and re-runs the sample; with nothing to roll back to, outputs 0.
    pub fn process_f32(&mut self, x: f32) -> f32 {
        assert_eq!(self.kind, EntryKind::F32ToF32);
        let (y, code) = call_f32(&mut self.ctx, self.fuel, &self.current, x);
        self.call_fuel = self.fuel.saturating_sub(self.ctx.fuel);
        if code == 0 {
            return y;
        }
        if self.roll_back(code) {
            let (y, code) = call_f32(&mut self.ctx, self.fuel, &self.current, x);
            self.call_fuel = self
                .call_fuel
                .saturating_add(self.fuel.saturating_sub(self.ctx.fuel));
            if code == 0 {
                return y;
            }
        }
        0.0
    }

    /// Process one sample of a DSP block (`process_sample(&mut State, f32)`).
    /// Same contract, plus HR-1.5: a trapping call's partial writes to the
    /// state are undone before the previous version re-runs the sample.
    pub fn process_sample(&mut self, x: f32) -> f32 {
        assert_eq!(self.kind, EntryKind::DspF32);
        self.backup.copy_from_slice(&self.state);
        let (y, code) = call_dsp(&mut self.ctx, self.fuel, &self.current, &mut self.state, x);
        self.call_fuel = self.fuel.saturating_sub(self.ctx.fuel);
        if code == 0 {
            if self.unproven_migration {
                // From now on only `state` is up to date: going back to the
                // older schema would lose this call's update (HR-1.9).
                self.unproven_migration = false;
                self.previous_rejected = true;
                self.mailbox.previous_generation.store(0, SeqCst);
            }
            return y;
        }
        self.state.copy_from_slice(&self.backup);
        if self.roll_back(code) {
            let (y, code) = call_dsp(&mut self.ctx, self.fuel, &self.current, &mut self.state, x);
            self.call_fuel = self
                .call_fuel
                .saturating_add(self.fuel.saturating_sub(self.ctx.fuel));
            if code == 0 {
                return y;
            }
            self.state.copy_from_slice(&self.backup);
        }
        0.0
    }

    /// Run a no-argument entry once with the current version (not a
    /// real-time call: the outcome is decoded with allocation).
    /// [`RtRunner::run_nullary`], also returning what the entry printed.
    ///
    /// `messages` **must** be [`HotEngine::messages`] of the engine that built
    /// the code: a text literal is materialised from that table, so an empty
    /// slice makes an entry that writes `"text"` fault with an invalid object
    /// handle instead of returning a value.
    pub fn run_nullary_with_output(
        &mut self,
        messages: &[String],
    ) -> (
        ravum_lang_ir::interp::RunOutcome,
        ravum_lang_ir::interp::Output,
    ) {
        let mut sink = crate::exec::OutputSink::new(messages);
        let r = self.run_nullary_inner(&mut sink, messages);
        let r = crate::finish_ui(r, &sink.out);
        sink.out.panic_at = line_of(&self.current.lines, sink.panic_code);
        (crate::with_note(r, &sink.out), sink.out)
    }

    /// [`RtRunner::run_nullary_with_output`] with the editor's host (IR v1.20,
    /// UI-D30). `expected` must be [`HotEngine::host_ops`]; a host whose
    /// table differs is refused before the first instruction.
    pub fn run_nullary_with_host(
        &mut self,
        messages: &[String],
        expected: Option<&ravum_lang_ir::ir::HostTable>,
        host: &mut (dyn ravum_lang_ir::interp::Host + Send),
    ) -> (
        ravum_lang_ir::interp::RunOutcome,
        ravum_lang_ir::interp::Output,
    ) {
        let Some(table) = expected else {
            return self.run_nullary_with_output(messages);
        };
        if host.table() != table {
            return (
                ravum_lang_ir::interp::RunOutcome::Fault(format!(
                    "host table mismatch: module expects `{}`, host provides `{}`",
                    table.version,
                    host.table().version
                )),
                Default::default(),
            );
        }
        let mut sink = crate::exec::OutputSink::new(messages);
        sink.host = Some((crate::exec::erase_host(host), table.ops.clone()));
        let r = self.run_nullary_inner(&mut sink, messages);
        let r = crate::finish_ui(r, &sink.out);
        sink.out.panic_at = line_of(&self.current.lines, sink.panic_code);
        (crate::with_note(r, &sink.out), sink.out)
    }

    pub fn run_nullary(&mut self, messages: &[String]) -> ravum_lang_ir::interp::RunOutcome {
        // A run always has its environment (heap); output is dropped.
        self.run_nullary_with_output(messages).0
    }

    /// Run the current HostCall entry once and return its per-call output.
    ///
    /// This is not a real-time call: it uses [`DEFAULT_FUEL`] and permits heap,
    /// I/O and UI instructions. The host-owned state is committed only for a
    /// [`ravum_lang_ir::interp::RunOutcome::Value`] (including successful UI
    /// finalization); every other outcome restores the pre-call state. Output
    /// already produced by a failed call is returned, but the active version is
    /// not rolled back or switched. A Rust panic also clears `ctx.out`, restores
    /// the state and resumes unwinding; normal IR failures are outcomes, not
    /// Rust panics.
    pub fn run_host_with_output(
        &mut self,
        op: u64,
        key: u64,
        value: f32,
        messages: &[String],
    ) -> (
        ravum_lang_ir::interp::RunOutcome,
        ravum_lang_ir::interp::Output,
    ) {
        assert_eq!(self.kind, EntryKind::HostCall);
        let mut sink = crate::exec::OutputSink::new(messages);
        let ctx = &mut self.ctx;
        let state = &mut self.state;
        let backup = &mut self.backup;
        let current = &self.current;
        // The call works on a copy: the kept heap changes only on success.
        if let Some(heap) = &self.heap {
            sink.heap = Heap::clone(heap);
            sink.heap.defer_collection();
        }
        sink.attach(ctx);
        let attempted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            backup.copy_from_slice(state);
            ctx.code = 0;
            ctx.depth = 0;
            ctx.fuel = DEFAULT_FUEL;
            ctx.table = current.table.as_ptr() as usize;
            ctx.scratch = 0;
            ctx.scratch2 = 0;
            let code = current.table[current.entry_slot as usize] as *const u8;
            let _ = exec::call4::<usize, u64, u64, f32, u8>(
                code,
                state.as_mut_ptr() as usize,
                op,
                key,
                value,
                ctx,
            );
            let r = crate::decode_outcome(ctx, ravum_lang_ir::interp::Val::Unit, messages);
            crate::finish_ui(r, &sink.out)
        }));
        ctx.out = 0;
        sink.out.panic_at = line_of(&current.lines, panic_code(ctx));
        let outcome = match attempted {
            Ok(r) => r,
            Err(payload) => {
                state.copy_from_slice(backup);
                std::panic::resume_unwind(payload);
            }
        };
        if !matches!(outcome, ravum_lang_ir::interp::RunOutcome::Value(_)) {
            state.copy_from_slice(backup);
        } else if let Some(heap) = &mut self.heap {
            **heap = std::mem::take(&mut sink.heap);
            collect_state_heap(heap, state);
        }
        let outcome = crate::with_note(outcome, &sink.out);
        (outcome, sink.out)
    }

    /// Threads are ordered by seed 0, and are all joined before this returns:
    /// the version cannot change while one of them holds a stack in its code.
    fn run_nullary_inner(
        &mut self,
        sink: &mut crate::exec::OutputSink,
        messages: &[String],
    ) -> ravum_lang_ir::interp::RunOutcome {
        let EntryKind::Nullary(ret) = self.kind else {
            panic!("run_nullary on a {:?} entry", self.kind);
        };
        self.ctx.code = 0;
        self.ctx.depth = 0;
        self.ctx.fuel = self.fuel;
        self.ctx.table = self.current.table.as_ptr() as usize;
        let slot = self.current.entry_slot as usize;
        let code = if ret.is_wide() {
            self.current.host_table[slot]
        } else {
            self.current.table[slot]
        } as *const u8;
        let threads = self.current.threads.then_some(0);
        crate::run_entry(code, &mut self.ctx, sink, threads, ret, messages)
    }

    /// Read-only view of the host-owned state (for tests and hosts).
    pub fn state_words(&self) -> &[u64] {
        &self.state
    }

    /// Bytes and objects the experimental heap state keeps (`None` without it).
    pub fn state_heap_usage(&self) -> Option<(usize, usize)> {
        self.heap.as_ref().map(|h| (h.bytes(), h.live_objects()))
    }

    /// Restore a host-owned state snapshot after a rejected non-real-time
    /// transaction. The schema must be the one this runner currently holds.
    ///
    /// Panics with a heap state: the words alone are not a snapshot of it.
    pub fn restore_state_words(&mut self, words: &[u64]) {
        assert!(
            self.heap.is_none(),
            "state words do not restore a heap state"
        );
        assert_eq!(words.len(), self.state.len(), "state schema changed");
        self.state.copy_from_slice(words);
    }

    /// Process one sample (entry `fn(f64) -> f64`). Same contract.
    pub fn process_f64(&mut self, x: f64) -> f64 {
        assert_eq!(self.kind, EntryKind::F64ToF64);
        let (y, code) = call_f64(&mut self.ctx, self.fuel, &self.current, x);
        self.call_fuel = self.fuel.saturating_sub(self.ctx.fuel);
        if code == 0 {
            return y;
        }
        if self.roll_back(code) {
            let (y, code) = call_f64(&mut self.ctx, self.fuel, &self.current, x);
            self.call_fuel = self
                .call_fuel
                .saturating_add(self.fuel.saturating_sub(self.ctx.fuel));
            if code == 0 {
                return y;
            }
        }
        0.0
    }
}

fn call_f32(ctx: &mut Ctx, fuel: u64, v: &Version, x: f32) -> (f32, u32) {
    ctx.code = 0;
    ctx.depth = 0;
    ctx.fuel = fuel;
    ctx.table = v.table.as_ptr() as usize;
    let code = v.table[v.entry_slot as usize] as *const u8;
    let y = exec::call1::<f32, f32>(code, x, ctx);
    (y, ctx.code)
}

fn call_f64(ctx: &mut Ctx, fuel: u64, v: &Version, x: f64) -> (f64, u32) {
    ctx.code = 0;
    ctx.depth = 0;
    ctx.fuel = fuel;
    ctx.table = v.table.as_ptr() as usize;
    let code = v.table[v.entry_slot as usize] as *const u8;
    let y = exec::call1::<f64, f64>(code, x, ctx);
    (y, ctx.code)
}

fn call_dsp(ctx: &mut Ctx, fuel: u64, v: &Version, state: &mut [u64], x: f32) -> (f32, u32) {
    ctx.code = 0;
    ctx.depth = 0;
    ctx.fuel = fuel;
    ctx.table = v.table.as_ptr() as usize;
    let code = v.table[v.entry_slot as usize] as *const u8;
    let y = exec::call2::<usize, f32, f32>(code, state.as_mut_ptr() as usize, x, ctx);
    (y, ctx.code)
}

/// Canonical text of a function: its IR with calls and spawns renamed to
/// stable slots.
fn canonical(f: &Function, slot_of: &[u32]) -> String {
    let mut g = f.clone();
    for b in &mut g.blocks {
        for inst in &mut b.insts {
            if let Inst::Call { func, .. }
            | Inst::Spawn { func, .. }
            | Inst::TaskSpawn { func, .. } = inst
            {
                *func = slot_of[*func as usize];
            }
        }
    }
    serde_json_like(&g)
}

fn serde_json_like(f: &Function) -> String {
    // `Module::to_json` gives the canonical serialization of the IR.
    Module {
        version: ravum_lang_ir::IR_VERSION.to_string(),
        functions: vec![f.clone()],
        state: None,
        migrate_from: None,
        host: None,
    }
    .to_json()
}

mod raw {
    //! The `unsafe` sites of the hot-swap engine (inventory #8 and #9).
    //!
    //! SAFETY argument:
    //! * `take`/`reclaim`: every non-null pointer stored in a mailbox slot was
    //!   produced by `Box::into_raw` on a `Box<Version>` and is moved out with
    //!   an atomic `swap`, so exactly one side ever turns it back into a `Box`.
    //! * `free_module`: called only for a module no live version points into.
    //!   A version stops being live only once the runner reports (through
    //!   `active_generation`/`previous_generation`) that it holds newer ones;
    //!   the runner executes compiled code only inside `process_*` and
    //!   `run_*`, through the version it holds, on its own thread or on fibers
    //!   joined before the call returns (IRS-6). Code of a freed module can
    //!   therefore not be running, be on a suspended stack, nor be called.
    #![allow(unsafe_code)]

    use super::Version;
    use cranelift_jit::JITModule;
    use std::sync::atomic::{AtomicPtr, Ordering::SeqCst};

    pub fn take(slot: &AtomicPtr<Version>) -> Option<Box<Version>> {
        let p = slot.swap(std::ptr::null_mut(), SeqCst);
        if p.is_null() {
            None
        } else {
            // SAFETY: a non-null slot pointer comes from `Box::into_raw` and the swap
            // above made this side its only owner.
            Some(unsafe { Box::from_raw(p) })
        }
    }

    /// Drop a version taken out of a mailbox slot; returns its generation.
    pub fn reclaim(p: *mut Version) -> Option<u64> {
        if p.is_null() {
            return None;
        }
        // SAFETY: the callers pass a non-null pointer they swapped out of a mailbox
        // slot, as in `take` (module docs); it is reclaimed once.
        let v = unsafe { Box::from_raw(p) };
        Some(v.generation)
    }

    /// aarch64 `isb`: discard instructions prefetched before a new version
    /// becomes reachable. No-op elsewhere.
    #[inline]
    pub fn instruction_barrier() {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: a context synchronization barrier; touches no memory,
        // stack or flags.
        unsafe {
            std::arch::asm!("isb", options(nostack, preserves_flags));
        }
    }

    pub fn free_module(m: JITModule) {
        // SAFETY: the callers only free a module no live version points into
        // (module docs), so none of its code runs or can be called again.
        unsafe { m.free_memory() }
    }
}
