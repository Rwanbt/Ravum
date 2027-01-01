// STD-23: the real clocks, shared by the publication and the dev engines.

/// Milliseconds since 1970-01-01T00:00:00Z; 0 for a clock set before it.
pub fn rv_clock_wall_ms() -> u64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(since) => since.as_millis() as u64,
        Err(_) => 0,
    }
}

/// Milliseconds on the monotonic clock since the first reading of the process.
pub fn rv_clock_monotonic_ms() -> u64 {
    static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    ORIGIN.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}
