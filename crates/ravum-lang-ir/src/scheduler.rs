//! Editor-side turn relay for the deterministic execution profile.
//! Worker IDs belong to one run. The audio runner never owns a relay.

use std::sync::{Condvar, Mutex, MutexGuard};

include!("../../ravum-lang-codegen/src/det_choice.rs");
include!("../../ravum-lang-codegen/src/det_state.rs");

/// Maximum number of fibers with unreclaimed worker resources, including
/// the entry fiber (DEC-1221-3). Finished but unjoined workers still count.
pub const MAX_FIBERS: usize = 256;

/// Fault texts, the same in the interpreter and the JIT.
/// The virtual clock of `task::timeout` (ANET-5), in milliseconds. It moves as
/// the publication's does under `det`: one step per executor round in which
/// something waited and no task finished.
#[derive(Debug, Default, Clone)]
pub struct Clock {
    pub now: u64,
    /// Threads in whose current executor round something waited.
    pub waiting: std::collections::BTreeSet<u64>,
    /// Per thread, `waiting` of the rounds around each running nested
    /// `block_on`.
    outer: std::collections::BTreeMap<u64, Vec<bool>>,
}

impl Clock {
    /// A nested `block_on` keeps its own waits: the round around it still
    /// waited for what it waited for.
    pub fn enter_executor(&mut self, thread: u64) {
        let waited = self.waiting.remove(&thread);
        self.outer.entry(thread).or_default().push(waited);
    }

    pub fn leave_executor(&mut self, thread: u64) {
        self.waiting.remove(&thread);
        if self.outer.get_mut(&thread).and_then(Vec::pop) == Some(true) {
            self.waiting.insert(thread);
        }
    }

    pub fn end_round(&mut self, thread: u64, progressed: bool) {
        if self.waiting.remove(&thread) && !progressed {
            self.now = self.now.saturating_add(1);
            // A virtual millisecond is never shorter than a real one, so a
            // peer outside this program gets the time the source asks for.
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

/// A thread found its socket not ready (IRS-7). When no thread that could run
/// has anything else to do, the retries would only spin and spend the budget:
/// sleep first, holding the turn nobody else can use.
pub fn thread_io_wait(
    relay: &Relay,
    waiting: &mut std::collections::BTreeSet<u64>,
    id: u64,
    moved_bytes: bool,
) {
    if moved_bytes {
        waiting.remove(&relay.thread_of(id));
        return;
    }
    let id = relay.thread_of(id);
    waiting.insert(id);
    if relay.all_runnable_in(waiting) {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// The `task::timeout` calls open in one fiber.
#[derive(Debug, Default, Clone)]
pub struct Deadlines {
    /// (start, milliseconds), outermost first.
    open: Vec<(u64, u64)>,
    /// A nested `block_on` does not see the deadlines around it.
    hidden: Vec<usize>,
    /// Index of the deadline whose future is being cancelled.
    cancelled: Option<usize>,
}

impl Deadlines {
    pub fn enter(&mut self, ms: u64, now: u64) {
        self.open.push((now, ms));
    }

    /// Whether the future ran out of time, so its value is discarded.
    pub fn leave(&mut self, now: u64) -> bool {
        let Some(last) = self.open.pop() else {
            return false;
        };
        match self.cancelled {
            Some(i) if i == self.open.len() => {
                self.cancelled = None;
                true
            }
            Some(_) => false,
            None => expired(last, now),
        }
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.is_some()
    }

    pub fn enter_executor(&mut self) {
        self.hidden.push(self.open.len());
    }

    pub fn leave_executor(&mut self) {
        self.hidden.pop();
    }

    fn base(&self) -> usize {
        self.hidden.last().copied().unwrap_or(0)
    }

    pub fn any(&self) -> bool {
        self.open.len() > self.base()
    }

    /// The future is about to wait: `true` if a deadline ends it instead,
    /// the innermost first (a zero deadline polls only once).
    pub fn before_wait(&mut self, now: u64) -> bool {
        let base = self.base();
        let found = (base..self.open.len())
            .rev()
            .find(|i| self.open[*i].1 == 0 || expired(self.open[*i], now));
        self.cancelled = found;
        found.is_some()
    }

    /// The future resumes: the outermost expired deadline ends it.
    pub fn after_wait(&mut self, now: u64) {
        let base = self.base();
        self.cancelled = (base..self.open.len()).find(|i| expired(self.open[*i], now));
    }
}

fn expired((start, ms): (u64, u64), now: u64) -> bool {
    ms != 0 && now.saturating_sub(start) >= ms
}

pub const SPAWN_OUTSIDE: &str = "task::spawn outside task::block_on";
pub const JOIN_CONSUMED: &str = "use of a consumed `JoinHandle`";
pub fn task_deadlock_text(seed: u64) -> String {
    format!("deadlock (seed={seed}): every thread waits, one of them in a task")
}
pub fn limit_text() -> String {
    format!(
        "more than {} threads whose handle is not consumed",
        MAX_FIBERS - 1
    )
}
pub fn join_deadlock_text(seed: u64) -> String {
    format!("deadlock (seed={seed}): `thread::join` would wait forever: every thread waits")
}

/// The word of a `JoinHandle`, tagged like the host's handles.
pub fn handle_word(id: u64) -> u64 {
    (crate::ir::Opaque::JoinHandle.tag() << 56) | id
}
pub fn handle_id(word: u64) -> u64 {
    word & ((1 << 56) - 1)
}

/// Why a fiber could not take its next turn.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    Limit,
    Deadlock { seed: u64 },
    InvalidFiber,
    Cancelled,
    WorkerStart,
    WorkerPanic,
}

/// Bit of a task fiber's id, outside the thread ids the seed chooses among.
const TASK: u64 = 1 << 48;

struct Run {
    state: Turns,
    /// Task fiber → the thread it runs on. Tasks take no part in the seeded
    /// choice: their thread does, as in the publication.
    tasks: std::collections::BTreeMap<u64, u64>,
    /// Thread → the task fiber that currently is that thread.
    seats: std::collections::BTreeMap<u64, u64>,
    next_task: u64,
    stopped: Option<Refusal>,
}

impl Run {
    fn thread_of(&self, id: u64) -> u64 {
        self.tasks.get(&id).copied().unwrap_or(id)
    }

    fn seat_of(&self, thread: u64) -> u64 {
        self.seats.get(&thread).copied().unwrap_or(thread)
    }

    fn room(&self) -> Result<(), Refusal> {
        let s = &self.state;
        let fibers = s.runnable.len() + s.blocked.len() + s.finished.len() + self.tasks.len();
        if fibers >= MAX_FIBERS {
            return Err(Refusal::Limit);
        }
        Ok(())
    }
}

/// The host owns one relay per run. It must cancel and join its workers
/// before dropping run-owned state after a fault.
pub struct Relay {
    run: Mutex<Run>,
    /// One per live fiber (by `id % MAX_FIBERS`): only the chosen one wakes.
    /// Waking all of them at each turn cost 15 s for 255 waiting fibers.
    turns: Vec<Condvar>,
}

impl Relay {
    pub fn new(seed: u64) -> Self {
        Self {
            run: Mutex::new(Run {
                state: Turns::new(seed),
                tasks: Default::default(),
                seats: Default::default(),
                next_task: TASK,
                stopped: None,
            }),
            turns: (0..MAX_FIBERS).map(|_| Condvar::new()).collect(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Run> {
        self.run.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn require_turn(run: &Run, id: u64) -> Result<(), Refusal> {
        if let Some(reason) = run.stopped {
            return Err(reason);
        }
        let thread = run.thread_of(id);
        if run.state.current != thread
            || run.seat_of(thread) != id
            || !run.state.runnable.contains(&thread)
        {
            return Err(Refusal::InvalidFiber);
        }
        Ok(())
    }

    /// Register a worker before the caller yields. If the OS spawn fails,
    /// the host must cancel the run rather than schedule a nonexistent worker.
    pub fn register(&self, caller: u64) -> Result<u64, Refusal> {
        let mut run = self.lock();
        Self::require_turn(&run, caller)?;
        run.room()?;
        Ok(run.state.spawn())
    }

    /// Register a task of the caller's thread.
    pub fn register_task(&self, caller: u64) -> Result<u64, Refusal> {
        let mut run = self.lock();
        Self::require_turn(&run, caller)?;
        run.room()?;
        let id = run.next_task;
        run.next_task += 1;
        let thread = run.thread_of(caller);
        run.tasks.insert(id, thread);
        Ok(id)
    }

    /// The thread `id` is, or runs on when it is a task.
    pub fn thread_of(&self, id: u64) -> u64 {
        self.lock().thread_of(id)
    }

    fn turn_of(&self, id: u64) -> &Condvar {
        &self.turns[(id % MAX_FIBERS as u64) as usize]
    }

    /// The run is over: every waiting fiber must see it.
    fn wake_every_fiber(&self) {
        for turn in &self.turns {
            turn.notify_all();
        }
    }

    fn pick(&self, run: &mut Run) {
        if !run.state.choose_turn() && !run.state.blocked.is_empty() {
            run.stopped = Some(Refusal::Deadlock {
                seed: run.state.seed,
            });
            return self.wake_every_fiber();
        }
        self.turn_of(run.seat_of(run.state.current)).notify_all();
    }

    fn wait(&self, mut run: MutexGuard<'_, Run>, id: u64) -> Result<(), Refusal> {
        loop {
            if let Some(reason) = run.stopped {
                return Err(reason);
            }
            let thread = run.thread_of(id);
            if run.state.runnable.contains(&thread) {
                if run.state.current == thread && run.seat_of(thread) == id {
                    return Ok(());
                }
            } else if !run.state.blocked.contains(&thread) {
                return Err(Refusal::InvalidFiber);
            }
            run = self
                .turn_of(id)
                .wait(run)
                .unwrap_or_else(|e| e.into_inner());
        }
    }

    pub fn enter(&self, id: u64) -> Result<(), Refusal> {
        self.wait(self.lock(), id)
    }

    pub fn yield_turn(&self, id: u64) -> Result<(), Refusal> {
        let mut run = self.lock();
        Self::require_turn(&run, id)?;
        self.pick(&mut run);
        self.wait(run, id)
    }

    /// Give this thread's turn to its fiber `to` and wait to be given it
    /// back (the FIFO task executor, which chooses by itself and draws nothing
    /// from the seed).
    pub fn hand(&self, id: u64, to: u64) -> Result<(), Refusal> {
        let mut run = self.lock();
        Self::require_turn(&run, id)?;
        self.sit(&mut run, id, to)?;
        self.wait(run, id)
    }

    fn sit(&self, run: &mut Run, from: u64, to: u64) -> Result<(), Refusal> {
        let thread = run.thread_of(from);
        if run.thread_of(to) != thread || (to >= TASK && !run.tasks.contains_key(&to)) {
            return Err(Refusal::InvalidFiber);
        }
        if to == thread {
            run.seats.remove(&thread);
        } else {
            run.seats.insert(thread, to);
        }
        self.turn_of(to).notify_all();
        Ok(())
    }

    /// A finished task: forget it and give the turn to its executor.
    pub fn retire(&self, id: u64, to: u64) -> Result<(), Refusal> {
        let mut run = self.lock();
        Self::require_turn(&run, id)?;
        self.sit(&mut run, id, to)?;
        run.tasks.remove(&id);
        Ok(())
    }

    /// Park until a send, close or thread exit permits another attempt.
    pub fn park(&self, id: u64) -> Result<(), Refusal> {
        let mut run = self.lock();
        Self::require_turn(&run, id)?;
        let thread = run.thread_of(id);
        run.state.park(thread);
        self.pick(&mut run);
        self.wait(run, id)
    }

    pub fn wake_all(&self, id: u64) -> Result<(), Refusal> {
        let mut run = self.lock();
        Self::require_turn(&run, id)?;
        run.state.wake_all();
        Ok(())
    }

    pub fn finish(&self, id: u64) -> Result<(), Refusal> {
        let mut run = self.lock();
        Self::require_turn(&run, id)?;
        run.state.finish(id);
        self.pick(&mut run);
        Ok(())
    }

    /// Destroy the bookkeeping for a finished worker when its handle is consumed.
    pub fn take_finished(&self, caller: u64, worker: u64) -> Result<bool, Refusal> {
        let mut run = self.lock();
        Self::require_turn(&run, caller)?;
        Ok(run.state.finished.remove(&worker))
    }

    /// Whether `worker` is a fiber of this run whose handle was not consumed.
    pub fn knows(&self, worker: u64) -> bool {
        let run = self.lock();
        let s = &run.state;
        s.runnable.contains(&worker) || s.blocked.contains(&worker) || s.finished.contains(&worker)
    }

    /// Whether every thread that could take a turn is in `waiting`.
    pub fn all_runnable_in(&self, waiting: &std::collections::BTreeSet<u64>) -> bool {
        self.lock()
            .state
            .runnable
            .iter()
            .all(|id| waiting.contains(id))
    }

    pub fn clock_ms(&self) -> u128 {
        self.lock().state.clock_ms
    }

    pub fn advance_clock(&self, id: u64) -> Result<(), Refusal> {
        let mut run = self.lock();
        Self::require_turn(&run, id)?;
        run.state.clock_ms = run.state.clock_ms.saturating_add(1);
        Ok(())
    }

    pub fn cancel(&self) {
        self.stop(Refusal::Cancelled);
    }

    /// End the run for every fiber; the first reason is kept.
    pub fn stop(&self, reason: Refusal) {
        self.lock().stopped.get_or_insert(reason);
        self.wake_every_fiber();
    }
}

/// A child whose native stack lives no longer than its execution scope.
pub struct Worker<'scope, T> {
    relay: &'scope Relay,
    id: u64,
    thread: std::thread::ScopedJoinHandle<'scope, Result<T, Refusal>>,
}

/// Cancel parked workers before the native scope waits for them, including
/// when the interpreter or JIT exits early.
pub fn run_scoped<R>(
    seed: u64,
    run: impl for<'scope> FnOnce(&'scope Relay, &'scope std::thread::Scope<'scope, '_>) -> R,
) -> R {
    let relay = Relay::new(seed);
    std::thread::scope(|scope| {
        let _cancel = CancelOnDrop(&relay);
        run(&relay, scope)
    })
}

pub(crate) struct CancelOnDrop<'a>(pub(crate) &'a Relay);

impl Drop for CancelOnDrop<'_> {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl Relay {
    /// Start a native worker but execute its body only when it holds the
    /// token. Spawn itself is a deterministic scheduling point.
    pub fn spawn<'scope, 'env, T>(
        &'scope self,
        scope: &'scope std::thread::Scope<'scope, 'env>,
        caller: u64,
        work: impl FnOnce(u64) -> T + Send + 'scope,
    ) -> Result<Worker<'scope, T>, Refusal>
    where
        T: Send + 'scope,
    {
        let id = self.register(caller)?;
        let thread = std::thread::Builder::new()
            .spawn_scoped(scope, move || {
                self.enter(id)?;
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(id)));
                match result {
                    Ok(value) => {
                        self.finish(id)?;
                        Ok(value)
                    }
                    Err(_) => {
                        self.stop(Refusal::WorkerPanic);
                        Err(Refusal::WorkerPanic)
                    }
                }
            })
            .map_err(|_| {
                self.stop(Refusal::WorkerStart);
                Refusal::WorkerStart
            })?;
        self.yield_turn(caller)?;
        Ok(Worker {
            relay: self,
            id,
            thread,
        })
    }

    pub fn join<T>(&self, caller: u64, worker: Worker<'_, T>) -> Result<T, Refusal> {
        if !std::ptr::eq(self, worker.relay) {
            worker.relay.cancel();
            return Err(Refusal::InvalidFiber);
        }
        self.yield_turn(caller)?;
        while !self.take_finished(caller, worker.id)? {
            self.park(caller)?;
        }
        worker.thread.join().map_err(|_| Refusal::WorkerPanic)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_the_turn_to_the_worker_when_the_entry_parks() {
        let relay = Relay::new(0);
        let id = relay.register(0).unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                relay.enter(id).unwrap();
                relay.finish(id).unwrap();
            });
            relay.park(0).unwrap();
            assert!(relay.take_finished(0, id).unwrap());
        });
    }

    #[test]
    fn deadlock_and_cancellation_stop_waiters() {
        let relay = Relay::new(7);
        assert_eq!(relay.park(0), Err(Refusal::Deadlock { seed: 7 }));
        let relay = Relay::new(0);
        let id = relay.register(0).unwrap();
        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| relay.enter(id));
            relay.cancel();
            assert_eq!(waiter.join().unwrap(), Err(Refusal::Cancelled));
        });
    }

    #[test]
    fn scoped_workers_join_and_parked_workers_are_cancelled_on_exit() {
        run_scoped(5, |relay, scope| {
            let worker = relay.spawn(scope, 0, |_| 42).unwrap();
            assert_eq!(relay.join(0, worker), Ok(42));
            let _unfinished = relay
                .spawn(scope, 0, |id| {
                    assert_eq!(relay.park(id), Err(Refusal::Cancelled));
                })
                .unwrap();
        });
    }

    #[test]
    fn seeded_turn_order_is_independent_of_native_worker_start_order() {
        let trace = |seed| {
            run_scoped(seed, |relay, _scope| {
                let output = Mutex::new(Vec::new());
                let output = &output;
                // Keep the output alive for all scoped workers.
                std::thread::scope(|workers| {
                    let child = |id| {
                        for _ in 0..4 {
                            output.lock().unwrap().push(id);
                            relay.yield_turn(id).unwrap();
                        }
                    };
                    let first = relay.spawn(workers, 0, child).unwrap();
                    let second = relay.spawn(workers, 0, child).unwrap();
                    relay.join(0, first).unwrap();
                    relay.join(0, second).unwrap();
                });
                let trace = output.lock().unwrap().clone();
                trace
            })
        };
        let baseline = trace(0);
        assert_eq!(baseline.len(), 8);
        for seed in 0..16 {
            assert_eq!(trace(seed), trace(seed), "seed {seed}");
        }
        assert!((1..16).any(|seed| trace(seed) != baseline));
    }

    #[test]
    fn worker_panic_cancels_the_relay_and_wakes_the_entry() {
        let outcome = run_scoped(1, |relay, scope| {
            let worker = relay.spawn(scope, 0, |_| panic!("worker failed"));
            match worker {
                Ok(worker) => relay.join(0, worker),
                Err(reason) => Err(reason),
            }
        });
        assert_eq!(outcome, Err(Refusal::WorkerPanic));
    }

    #[test]
    fn finished_but_unjoined_workers_still_count_toward_the_limit() {
        let relay = Relay::new(0);
        {
            let mut run = relay.lock();
            for _ in 1..MAX_FIBERS {
                let id = run.state.spawn();
                run.state.finish(id);
            }
        }
        assert_eq!(relay.register(0), Err(Refusal::Limit));
        assert!(relay.take_finished(0, 1).unwrap());
        assert!(relay.register(0).is_ok());
    }

    #[test]
    fn bounds_registered_fibers_including_the_entry() {
        let relay = Relay::new(0);
        for _ in 1..MAX_FIBERS {
            relay.register(0).unwrap();
        }
        assert_eq!(relay.register(0), Err(Refusal::Limit));
    }
}
