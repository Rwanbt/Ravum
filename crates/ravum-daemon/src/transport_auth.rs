//! Per-run token of the loopback TCP transport.
//!
//! Loopback alone does not separate users or processes of one machine, so every
//! connection opens with `{"cmd":"auth","token":"..."}`, where the token is the
//! one the daemon printed in its own `listening` line.

use crate::error::{DaemonError, Result};
use serde_json::Value;

const TOKEN_BYTES: usize = 32;

/// Upper bound of the opening line, read before the peer is trusted.
pub const MAX_AUTH_LINE_BYTES: u64 = 512;

/// A fresh token from the operating system's random source, in hexadecimal.
pub fn new_token() -> Result<String> {
    let mut bytes = [0u8; TOKEN_BYTES];
    getrandom::fill(&mut bytes)
        .map_err(|error| DaemonError::internal(format!("no random source: {error}")))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Whether `line` is the authentication command carrying `token`.
pub fn is_authentication(line: &str, token: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
        return false;
    };
    let offered = value
        .get("token")
        .and_then(Value::as_str)
        .unwrap_or_default();
    value.get("cmd").and_then(Value::as_str) == Some("auth")
        && offered.len() == token.len()
        // No early exit: the comparison time does not depend on the content.
        && offered
            .bytes()
            .zip(token.bytes())
            .fold(0, |difference, (a, b)| difference | (a ^ b))
            == 0
}
