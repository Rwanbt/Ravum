//! Deadline-grid pacing and nanosecond statistics for block measurements.
//!
//! The deadline grid stands in for a device period: there is no driver, no
//! device buffer and no real-time priority. The largest value observed is not a
//! worst-case execution time.

use std::time::{Duration, Instant};

use crate::alloc::{
    allocations_on_this_thread, deallocations_on_this_thread, reset_thread_counters,
};

/// Summary of a series of durations, in nanoseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub count: u64,
    pub mean: u64,
    pub p50: u64,
    pub p95: u64,
    pub p99: u64,
    pub max: u64,
}

impl Stats {
    /// Nearest-rank percentiles; all zero for an empty series.
    pub fn of(samples: &[u64]) -> Stats {
        if samples.is_empty() {
            return Stats::default();
        }
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        let rank = |p: usize| sorted[(p * sorted.len()).div_ceil(100).max(1) - 1];
        Stats {
            count: sorted.len() as u64,
            mean: sorted.iter().sum::<u64>() / sorted.len() as u64,
            p50: rank(50),
            p95: rank(95),
            p99: rank(99),
            max: sorted[sorted.len() - 1],
        }
    }

    /// JSON object, values in nanoseconds.
    pub fn json(&self) -> String {
        format!(
            "{{\"count\":{},\"mean\":{},\"p50\":{},\"p95\":{},\"p99\":{},\"max\":{}}}",
            self.count, self.mean, self.p50, self.p95, self.p99, self.max
        )
    }
}

/// One paced series.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Paced {
    /// Time spent inside the callback.
    pub processing: Stats,
    /// Wake-up delay after the scheduled block start (jitter).
    pub lateness: Stats,
    /// Time from the scheduled block start to the end of the callback.
    pub completion: Stats,
    /// Blocks that completed after their period ended.
    pub overruns: u64,
    pub allocations: u64,
    pub deallocations: u64,
}

impl Paced {
    /// Period left after the slowest completion; negative when it overran.
    pub fn worst_margin_ns(&self, period: Duration) -> i64 {
        period.as_nanos() as i64 - self.completion.max as i64
    }
}

/// Call `callback(k)` once per `period`, sleeping until each scheduled start.
/// After an overrun the grid restarts from the current time, so one late block
/// is counted once.
pub fn run_paced(blocks: u64, period: Duration, mut callback: impl FnMut(u64)) -> Paced {
    let mut processing = Vec::with_capacity(blocks as usize);
    let mut lateness = Vec::with_capacity(blocks as usize);
    let mut completion = Vec::with_capacity(blocks as usize);
    let (mut overruns, mut allocations, mut deallocations) = (0, 0, 0);
    let mut scheduled = Instant::now() + period;
    for k in 0..blocks {
        if let Some(wait) = scheduled.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        reset_thread_counters();
        let started = Instant::now();
        callback(k);
        let ended = Instant::now();
        allocations += allocations_on_this_thread();
        deallocations += deallocations_on_this_thread();
        processing.push((ended - started).as_nanos() as u64);
        lateness.push(started.saturating_duration_since(scheduled).as_nanos() as u64);
        let done = ended.saturating_duration_since(scheduled);
        completion.push(done.as_nanos() as u64);
        if done > period {
            overruns += 1;
            scheduled = ended;
        }
        scheduled += period;
    }
    Paced {
        processing: Stats::of(&processing),
        lateness: Stats::of(&lateness),
        completion: Stats::of(&completion),
        overruns,
        allocations,
        deallocations,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_use_nearest_rank() {
        let samples: Vec<u64> = (1..=100).rev().collect();
        let s = Stats::of(&samples);
        assert_eq!((s.mean, s.p50, s.p95, s.p99, s.max), (50, 50, 95, 99, 100));
        assert_eq!(Stats::of(&[]), Stats::default());
    }

    #[test]
    fn a_callback_longer_than_its_period_is_an_overrun_each_time() {
        let period = Duration::from_millis(1);
        let paced = run_paced(3, period, |_| std::thread::sleep(2 * period));
        assert_eq!(paced.overruns, 3);
        assert!(paced.worst_margin_ns(period) < 0);
    }
}
