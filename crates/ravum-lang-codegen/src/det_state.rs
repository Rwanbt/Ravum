use std::collections::BTreeSet;

// Scheduler transitions shared independently of how an engine parks a worker.
struct Turns {
    current: u64,
    runnable: BTreeSet<u64>,
    blocked: BTreeSet<u64>,
    finished: BTreeSet<u64>,
    next: u64,
    rng: u64,
    seed: u64,
    clock_ms: u128,
}

impl Turns {
    fn new(seed: u64) -> Self {
        Self {
            current: 0,
            runnable: BTreeSet::from([0]),
            blocked: BTreeSet::new(),
            finished: BTreeSet::new(),
            next: 1,
            rng: seed,
            seed,
            clock_ms: 0,
        }
    }

    fn choose_turn(&mut self) -> bool {
        let Some(next) = det_choice(&self.runnable, &mut self.rng) else {
            return false;
        };
        self.current = next;
        true
    }

    fn park(&mut self, id: u64) {
        self.runnable.remove(&id);
        self.blocked.insert(id);
    }

    fn wake_all(&mut self) {
        self.runnable.append(&mut self.blocked);
    }

    fn spawn(&mut self) -> u64 {
        let id = self.next;
        self.next += 1;
        self.runnable.insert(id);
        id
    }

    fn finish(&mut self, id: u64) {
        self.runnable.remove(&id);
        self.finished.insert(id);
        self.wake_all();
    }
}
