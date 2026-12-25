// Bounded reads of standard input and files (DEC-1225-6). Shared by the
// generated prelude (`include_str!`), the development engines (`include!`) and
// the hot reload host.

/// STD-2.10: the longest line of standard input, its `\n` not counted.
pub const RV_STDIN_MAX_LINE: usize = 16 * 1024 * 1024;
/// STD-3.7: the largest file `fs::read_to_string` reads.
pub const RV_FILE_MAX_READ: usize = 256 * 1024 * 1024;
/// STD-2.8: the input ended before a byte of the line.
pub const RV_STDIN_END: &str = "unexpected end of input";
const RV_NOT_UTF8: &str = "stream did not contain valid UTF-8";

/// One line without its terminator, of at most `max` bytes before the `\n`;
/// `None` at the end of the stream. Never holds more than `max + 1` bytes.
pub fn rv_bounded_line<R: std::io::BufRead>(
    reader: R,
    max: usize,
) -> Result<Option<String>, String> {
    use std::io::BufRead;
    let mut bytes = Vec::new();
    let read = reader
        .take(max as u64 + 1)
        .read_until(b'\n', &mut bytes)
        .map_err(|error| error.to_string())?;
    if read == 0 {
        return Ok(None);
    }
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
    } else if bytes.len() > max {
        return Err(format!("line longer than {max} bytes"));
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| RV_NOT_UTF8.to_string())
}

/// The whole text of the file at `path`, of at most `max` bytes. The bound is
/// applied to what is read, so a pipe or a device cannot pass it; the size a
/// file declares only refuses early and sizes the buffer.
pub fn rv_bounded_file(path: &str, max: usize) -> Result<String, String> {
    use std::io::Read;
    let too_large = || format!("file larger than {max} bytes");
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let declared = match file.metadata() {
        Ok(data) if data.is_file() => data.len(),
        _ => 0,
    };
    if declared > max as u64 {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(declared as usize);
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > max {
        return Err(too_large());
    }
    String::from_utf8(bytes).map_err(|_| RV_NOT_UTF8.to_string())
}
