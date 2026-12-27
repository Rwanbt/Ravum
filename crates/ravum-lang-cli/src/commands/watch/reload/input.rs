//! The bounded event queue fed by the host's standard input.

use super::note;
use crate::commands::watch::stop_count;
use ravum_lang_codegen::bounded_read::{rv_bounded_line, RV_STDIN_MAX_LINE};
use std::io::{BufReader, Read};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Events read ahead of the module. A full queue stops the reader, so the
/// producer waits: nothing is dropped.
const CAPACITY: usize = 1024;

/// A drain ends after this long without a complete line arriving. It covers
/// the instants between a `read` returning and its lines being counted.
const DRAIN_QUIET: Duration = Duration::from_millis(200);

#[derive(Default)]
struct Shared {
    accepted: AtomicUsize,
    /// When the source last delivered the end of a line.
    last_line: Mutex<Option<Instant>>,
    /// Bytes delivered since then: a line that is not complete.
    tail: AtomicUsize,
    /// The source ended.
    ended: AtomicBool,
    /// Standard input ended (or cannot be read any further).
    closed: AtomicBool,
    /// A line could not be read: the input was cut short.
    rejected: AtomicBool,
}

/// The source, noting what it delivered.
struct Watched<R, S> {
    source: R,
    shared: Arc<Shared>,
    stopping: Arc<S>,
}

impl<R: Read, S: Fn() -> bool> Read for Watched<R, S> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        // After a stop, one byte at a time: the line already started is
        // completed and nothing beyond it is taken from the producer.
        let size = if (self.stopping)() {
            buf.len().min(1)
        } else {
            buf.len()
        };
        let buf = &mut buf[..size];
        let count = self.source.read(buf)?;
        let read = &buf[..count];
        match read.iter().rposition(|&byte| byte == b'\n') {
            Some(end) => {
                self.shared.tail.store(count - end - 1, Ordering::SeqCst);
                *self.shared.last_line() = Some(Instant::now());
            }
            None => {
                self.shared.tail.fetch_add(count, Ordering::SeqCst);
            }
        }
        if count == 0 && !buf.is_empty() {
            self.shared.ended.store(true, Ordering::SeqCst);
        }
        Ok(count)
    }
}

impl Shared {
    fn last_line(&self) -> std::sync::MutexGuard<'_, Option<Instant>> {
        self.last_line
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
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
            let stopping = Arc::new(stopping);
            let mut input = BufReader::new(Watched {
                source: source(),
                shared: Arc::clone(&reader),
                stopping: Arc::clone(&stopping),
            });
            loop {
                // After a stop request, only finish what was already read.
                if stopping() && input.buffer().is_empty() {
                    return;
                }
                match rv_bounded_line(&mut input, RV_STDIN_MAX_LINE) {
                    Ok(Some(line)) => {
                        // A producer stopped along with the host: what it
                        // left unfinished is not an event.
                        let cut = reader.ended.load(Ordering::SeqCst)
                            && input.buffer().is_empty()
                            && reader.tail.load(Ordering::SeqCst) > 0;
                        if cut && stopping() {
                            return;
                        }
                        reader.accepted.fetch_add(1, Ordering::SeqCst);
                        if cut {
                            reader.tail.store(0, Ordering::SeqCst);
                        }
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

    /// Bytes read of a line that never became an event.
    pub(super) fn partial(&self) -> usize {
        self.shared.tail.load(Ordering::SeqCst)
    }

    /// Events read and not yet handed to the host.
    pub(super) fn waiting(&self) -> usize {
        self.shared.accepted.load(Ordering::SeqCst) - self.taken
    }

    /// Nothing read is left to process.
    /// An incomplete line does not count: it may never end.
    fn drained(&self) -> bool {
        let quiet = self
            .shared
            .last_line()
            .is_none_or(|at| at.elapsed() >= DRAIN_QUIET);
        quiet && self.waiting() == 0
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

    /// A source during whose first read the stop arrives.
    struct Stopped {
        data: std::io::Cursor<&'static [u8]>,
        first: usize,
        stop: Arc<AtomicBool>,
    }

    impl Read for Stopped {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let first = std::mem::replace(&mut self.first, usize::MAX);
            let size = buf.len().min(first);
            self.stop.store(true, Ordering::SeqCst);
            self.data.read(&mut buf[..size])
        }
    }

    fn stopped(data: &'static [u8], first: usize) -> Events {
        let stop = Arc::new(AtomicBool::new(false));
        let source = Stopped {
            data: std::io::Cursor::new(data),
            first,
            stop: Arc::clone(&stop),
        };
        Events::spawn(move || source, move || stop.load(Ordering::SeqCst))
    }

    #[test]
    fn a_line_cut_by_a_stop_is_not_an_event() {
        let mut events = stopped(b"half", 4);
        assert_eq!(events.next_draining(), Err(RecvTimeoutError::Disconnected));
        assert_eq!(events.partial(), 4);
    }

    #[test]
    fn a_stop_completes_the_line_it_split_and_reads_no_further() {
        let mut events = stopped(b"one\ntwo\nthree\n", 6);
        assert_eq!(events.next_draining().as_deref(), Ok("one"));
        assert_eq!(events.next_draining().as_deref(), Ok("two"));
        assert_eq!(events.next_draining(), Err(RecvTimeoutError::Disconnected));
        assert_eq!(events.partial(), 0);
    }

    #[test]
    fn an_unfinished_last_line_is_an_event() {
        let mut events = Events::spawn(|| std::io::Cursor::new(b"half"), || false);
        assert_eq!(events.next_draining().as_deref(), Ok("half"));
        assert_eq!(events.partial(), 0);
    }
}
