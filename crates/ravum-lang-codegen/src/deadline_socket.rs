// STD-17.10 to STD-17.12: the time limits of a connection, shared by the
// publication runtime and the development host.

/// Whole-request limit of `http::get` / `post` (STD-19.9).
const RV_HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const RV_NET_ZERO_TIMEOUT: &str = "net: the timeout must be at least 1 millisecond";

/// A socket that enforces the limit of `net::set_timeout`. After an expiry it
/// is shut down and every later operation fails.
pub struct RvSocket {
    socket: std::net::TcpStream,
    /// Limit of each operation.
    limit: Option<std::time::Duration>,
    /// End of a whole request, over every operation.
    cap: Option<std::time::Instant>,
    /// End of the operation in progress.
    deadline: Option<std::time::Instant>,
    /// Non-blocking: `WouldBlock` is a turn, not an expiry.
    polling: bool,
    dead: bool,
}

fn rv_timed_out() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out")
}

impl RvSocket {
    pub fn new(socket: std::net::TcpStream) -> RvSocket {
        RvSocket { socket, limit: None, cap: None, deadline: None, polling: false, dead: false }
    }

    fn usable(&self) -> std::io::Result<()> {
        if self.dead {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "the connection is unusable after a timeout",
            ));
        }
        Ok(())
    }

    pub fn set_limit(&mut self, millis: u64) -> std::io::Result<()> {
        self.usable()?;
        self.limit = Some(std::time::Duration::from_millis(millis));
        Ok(())
    }

    pub fn has_limit(&self) -> bool {
        self.limit.is_some()
    }

    pub fn set_cap(&mut self, end: std::time::Instant) {
        self.cap = Some(end);
    }

    fn end_from_now(&self) -> Option<std::time::Instant> {
        self.limit.and_then(|limit| std::time::Instant::now().checked_add(limit))
    }

    /// Start of one blocking operation.
    pub fn begin(&mut self) -> std::io::Result<()> {
        self.usable()?;
        self.deadline = self.end_from_now();
        Ok(())
    }

    /// One turn of an asynchronous operation; its deadline starts at the first.
    pub fn resume(&mut self, deadline: &mut Option<Option<std::time::Instant>>) -> std::io::Result<()> {
        self.usable()?;
        self.deadline = *deadline.get_or_insert_with(|| self.end_from_now());
        Ok(())
    }

    pub fn set_polling(&mut self, polling: bool) -> std::io::Result<()> {
        self.socket.set_nonblocking(polling)?;
        self.polling = polling;
        Ok(())
    }

    fn end(&self) -> Option<std::time::Instant> {
        match (self.deadline, self.cap) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn expire(&mut self) -> std::io::Error {
        self.dead = true;
        let _ = self.socket.shutdown(std::net::Shutdown::Both);
        rv_timed_out()
    }

    /// Refuses a call past the deadline; the time left if it may block.
    fn arm(&mut self) -> std::io::Result<Option<std::time::Duration>> {
        self.usable()?;
        let Some(end) = self.end() else {
            return Ok(None);
        };
        // Checked in polling mode too: a peer that keeps the socket ready
        // never yields a `WouldBlock`.
        match end.checked_duration_since(std::time::Instant::now()) {
            Some(left) if !left.is_zero() => {
                Ok((!self.polling).then(|| left.max(std::time::Duration::from_millis(1))))
            }
            _ => Err(self.expire()),
        }
    }

    fn expired<T>(&mut self, result: std::io::Result<T>) -> std::io::Result<T> {
        use std::io::ErrorKind::{TimedOut, WouldBlock};
        match (result, self.end()) {
            (Err(error), Some(end))
                if matches!(error.kind(), TimedOut | WouldBlock)
                    && (!self.polling || std::time::Instant::now() >= end) =>
            {
                Err(self.expire())
            }
            (result, _) => result,
        }
    }
}

impl std::ops::Deref for RvSocket {
    type Target = std::net::TcpStream;
    fn deref(&self) -> &std::net::TcpStream {
        &self.socket
    }
}

impl std::io::Read for RvSocket {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if let Some(left) = self.arm()? {
            self.socket.set_read_timeout(Some(left))?;
        }
        let result = std::io::Read::read(&mut self.socket, out);
        self.expired(result)
    }
}

impl std::io::Write for RvSocket {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if let Some(left) = self.arm()? {
            self.socket.set_write_timeout(Some(left))?;
        }
        let result = std::io::Write::write(&mut self.socket, bytes);
        self.expired(result)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        std::io::Write::flush(&mut self.socket)
    }
}

/// `connect`, name resolution included, within `limit`: on a helper thread,
/// which finishes alone after an expiry and closes a late socket.
pub fn rv_connect_within(
    addr: &str,
    limit: std::time::Duration,
) -> std::io::Result<std::net::TcpStream> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let target = addr.to_string();
    std::thread::Builder::new().name("ravum-connect".to_string()).spawn(move || {
        let _ = sender.send(std::net::TcpStream::connect(target));
    })?;
    match receiver.recv_timeout(limit) {
        Ok(result) => result,
        Err(_) => Err(rv_timed_out()),
    }
}
