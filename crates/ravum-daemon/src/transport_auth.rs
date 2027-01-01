//! Per-run token of the loopback TCP transport.
//!
//! Loopback alone does not separate users or processes of one machine, so every
//! connection opens with `{"cmd":"auth","token":"..."}`, where the token is the
//! one the daemon printed in its own `listening` line.

use crate::error::{DaemonError, Result};
use serde_json::Value;
use std::io::{self, BufRead, Read};

const TOKEN_BYTES: usize = 32;

/// Upper bound of the opening line, read before the peer is trusted.
pub const MAX_AUTH_LINE_BYTES: u64 = 512;

/// Upper bound of one request line, newline included (DEC-1226-2), on both
/// transports.
pub const MAX_REQUEST_LINE_BYTES: u64 = 16 * 1024 * 1024;

/// `read_line` that fails with `InvalidData` instead of growing past `max`.
pub fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    line: &mut String,
    max: u64,
) -> io::Result<usize> {
    let mut bytes = Vec::new();
    let read = Read::take(reader, max + 1).read_until(b'\n', &mut bytes)?;
    if read as u64 > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("request line longer than {max} bytes"),
        ));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "request is not UTF-8"))?;
    line.push_str(&text);
    Ok(read)
}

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

#[cfg(test)]
mod line_tests {
    use super::read_bounded_line;

    #[test]
    fn a_line_up_to_the_limit_is_read_and_a_longer_one_refused() {
        let mut line = String::new();
        let mut reader = &b"abc\ndefg\n"[..];
        assert_eq!(read_bounded_line(&mut reader, &mut line, 4).unwrap(), 4);
        assert_eq!(line, "abc\n");
        assert!(read_bounded_line(&mut reader, &mut line, 4).is_err());
        // No newline at all: the end of input closes the last line.
        line.clear();
        assert_eq!(
            read_bounded_line(&mut &b"abcd"[..], &mut line, 4).unwrap(),
            4
        );
    }
}
