//! How many threads a pass may use, shared by the parser pre-pass and the
//! ownership checker. Results never depend on it.
//!
//! No thread is started under a memory limit (`ulimit -v` or `-d`): each one
//! reserves a stack and an allocator arena, and running out there aborts.
//! `RAVUM_JOBS` bounds the number of threads; `1` starts none.

/// Upper bound on the threads of one pass.
const MAX_WORKERS: usize = 8;
/// Same stack as the thread the CLI runs on: both passes recurse as deep as
/// the parser's `MAX_DEPTH` allows.
pub(crate) const STACK_BYTES: usize = 64 * 1024 * 1024;

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_WORKERS: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(None) };
}

/// Threads to use; below 2, the caller does the work itself.
pub(crate) fn workers() -> usize {
    #[cfg(test)]
    if let Some(workers) = TEST_WORKERS.with(std::cell::Cell::get) {
        return workers;
    }
    // Linux only: elsewhere the file does not exist and nothing is assumed.
    if std::fs::read_to_string("/proc/self/limits").is_ok_and(|limits| memory_limited(&limits)) {
        return 1;
    }
    let available = std::thread::available_parallelism().map_or(1, |n| n.get());
    bounded(available, std::env::var("RAVUM_JOBS").ok().as_deref())
}

/// Threads for `available` processors; a `jobs` that is not a positive number
/// is ignored.
pub(crate) fn bounded(available: usize, jobs: Option<&str>) -> usize {
    let jobs = jobs
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|jobs| *jobs > 0);
    available.min(jobs.unwrap_or(MAX_WORKERS)).min(MAX_WORKERS)
}

/// Whether `/proc/self/limits` bounds the address space or the data segment.
pub(crate) fn memory_limited(limits: &str) -> bool {
    limits.lines().any(|line| {
        ["Max address space", "Max data size"]
            .iter()
            .filter_map(|name| line.strip_prefix(name))
            .any(|values| values.split_whitespace().next() != Some("unlimited"))
    })
}
