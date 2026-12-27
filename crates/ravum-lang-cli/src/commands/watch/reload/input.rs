//! The bounded event queue fed by the host's standard input.

use super::note;
use crate::commands::watch::stop_count;
use ravum_lang_codegen::bounded_read::{rv_bounded_line, RV_STDIN_MAX_LINE};
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

/// Events read ahead of the module. A full queue stops the reader, so the
/// producer waits: nothing is dropped.
const CAPACITY: usize = 1024;

/// A drain ends after this long with nothing read. It covers the instants
/// between the reader's `read` returning and the line being counted.
const DRAIN_QUIET: Duration = Duration::from_millis(200);

#[derive(Default)]
struct Shared {
    accepted: AtomicUsize,
    /// The reader holds input it has not counted yet.
    busy: AtomicBool,
    /// Standard input ended (or cannot be read any further).
    closed: AtomicBool,
    /// A line could not be read: the input was cut short.
    rejected: AtomicBool,
    /// A stop left an incomplete line behind.
    partial: AtomicBool,
}

pub(super) struct Events {
    inbox: Receiver<String>,
    shared: Arc<Shared>,
    taken: usize,
}

impl Events {
    pub(super) fn from_stdin() -> Events {
        Events::spawn(|| std::io::stdin().lock(), || stop_count() > 0)
    }

    fn spawn<R: Read>(
        source: impl FnOnce() -> R + Send + 'static,
        stopping: impl Fn() -> bool + Send + 'static,
    ) -> Events {
        let (events, inbox) = mpsc::sync_channel::<String>(CAPACITY);
        let shared = Arc::new(Shared::default());
        let reader = Arc::clone(&shared);
        std::thread::spawn(move || {
            let mut input = BufReader::new(source());
            loop {
                // After a stop request, only finish what was already read.
                if stopping() && !input.buffer().contains(&b'\n') {
                    reader
                        .partial
                        .store(!input.buffer().is_empty(), Ordering::SeqCst);
                    reader.busy.store(false, Ordering::SeqCst);
                    return;
                }
                if input.fill_buf().is_ok_and(|bytes| !bytes.is_empty()) {
                    reader.busy.store(true, Ordering::SeqCst);
                }
                match rv_bounded_line(&mut input, RV_STDIN_MAX_LINE) {
                    Ok(Some(line)) => {
                        // This order pairs with the loads of `drained`.
                        reader.accepted.fetch_add(1, Ordering::SeqCst);
                        let more = input.buffer().contains(&b'\n');
                        reader.busy.store(more, Ordering::SeqCst);
                        if events.send(line).is_err() {
                            return;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        note(&format!("cannot read standard input: {error}"));
                        reader.rejected.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            }
            reader.busy.store(false, Ordering::SeqCst);
            reader.closed.store(true, Ordering::SeqCst);
        });
        Events {
            inbox,
            shared,
            taken: 0,
        }
    }

    pub(super) fn next(&mut self, wait: Duration) -> Result<String, RecvTimeoutError> {
        let line = self.inbox.recv_timeout(wait)?;
        self.taken += 1;
        Ok(line)
    }

    /// The next event of a drain; `Disconnected` once nothing is left.
    pub(super) fn next_draining(&mut self) -> Result<String, RecvTimeoutError> {
        match self.next(DRAIN_QUIET) {
            Err(RecvTimeoutError::Timeout) if self.drained() => Err(RecvTimeoutError::Disconnected),
            other => other,
        }
    }

    /// Events handed to the host.
    pub(super) fn taken(&self) -> usize {
        self.taken
    }

    pub(super) fn rejected(&self) -> bool {
        self.shared.rejected.load(Ordering::SeqCst)
    }

    pub(super) fn partial(&self) -> bool {
        self.shared.partial.load(Ordering::SeqCst)
    }

    /// Events read and not yet handed to the host.
    pub(super) fn waiting(&self) -> usize {
        self.shared.accepted.load(Ordering::SeqCst) - self.taken
    }

    /// Nothing read is left to process.
    fn drained(&self) -> bool {
        !self.shared.busy.load(Ordering::SeqCst) && self.waiting() == 0
    }

    pub(super) fn closed(&self) -> bool {
        self.shared.closed.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hands out one line, but only some time after taking it from its source:
    /// the instant in which a line is read and not yet counted.
    struct Slow {
        taken: mpsc::Sender<()>,
        line: Option<&'static [u8]>,
    }

    impl Read for Slow {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let Some(line) = self.line.take() else {
                // Like a terminal nobody types on.
                loop {
                    std::thread::park();
                }
            };
            let _ = self.taken.send(());
            std::thread::sleep(DRAIN_QUIET / 4);
            buf[..line.len()].copy_from_slice(line);
            Ok(line.len())
        }
    }

    #[test]
    fn a_drain_waits_for_a_line_read_but_not_yet_counted() {
        let (taken, read) = mpsc::channel();
        let slow = Slow {
            taken,
            line: Some(b"last\n"),
        };
        let mut events = Events::spawn(move || slow, || false);
        read.recv().unwrap();
        assert_eq!(events.next_draining().as_deref(), Ok("last"));
        assert_eq!(events.next_draining(), Err(RecvTimeoutError::Disconnected));
    }
}
