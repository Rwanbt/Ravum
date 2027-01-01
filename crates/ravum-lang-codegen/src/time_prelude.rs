
// --- std::time (STD-23) ---
//
// Without a journal, a `det` run reads the scheduler's virtual clock and a
// sleep only advances it. With one, the real values are recorded, then
// replayed without reading a clock or waiting.

pub fn rv_time_now_ms() -> u64 {
    rv_time_read("time::now_ms", rv_clock_wall_ms)
}

pub fn rv_time_monotonic_ms() -> u64 {
    rv_time_read("time::monotonic_ms", rv_clock_monotonic_ms)
}

fn rv_time_read(name: &str, real: fn() -> u64) -> u64 {
    if rv_rec::mode_kind() == 0 {
        if let Some(scheduler) = rv_det::sched() {
            return u64::try_from(scheduler.clock_ms()).unwrap_or(u64::MAX);
        }
    }
    rv_rec::call(name, &[], real, rv_time_enc, rv_time_dec)
}

pub fn rv_time_sleep_ms(ms: u64) {
    // `task::timeout` under `det` counts the time slept.
    if let Some(scheduler) = rv_det::sched() {
        scheduler.advance_clock(ms);
        if rv_rec::mode_kind() == 0 {
            return;
        }
    }
    rv_rec::call(
        "time::sleep_ms",
        &[&ms.to_string()],
        || std::thread::sleep(std::time::Duration::from_millis(ms)),
        |_| "ok:".to_string(),
        |text| (text == "ok:").then_some(()),
    )
}

fn rv_time_enc(value: &u64) -> String {
    value.to_string()
}

fn rv_time_dec(text: &str) -> Option<u64> {
    text.parse().ok()
}
