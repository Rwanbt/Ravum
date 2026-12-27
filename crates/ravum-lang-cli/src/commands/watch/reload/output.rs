//! Program output and host messages, written off the control loop: a consumer
//! that closed or stopped reading a stream never kills or blocks the host.

use super::{announce_stop, note, Forced};
use crate::commands::watch::stop_count;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Chunks queued before the producer waits, as on a full pipe.
const CAPACITY: usize = 64;

/// How long a forced exit still waits for a consumer that is reading.
const FORCED_GRACE: Duration = Duration::from_secs(1);

pub(super) struct Sink {
    chunks: SyncSender<String>,
    queued: Arc<AtomicUsize>,
    lost: Arc<AtomicBool>,
}

// WHY: the process has one stdout and one stderr, and `note` is called from
// every part of the host.
static STDOUT: OnceLock<Sink> = OnceLock::new();
static STDERR: OnceLock<Sink> = OnceLock::new();

pub(super) fn stdout() -> &'static Sink {
    STDOUT.get_or_init(|| {
        Sink::spawn(std::io::stdout(), |error| {
            note(&format!(
                "cannot write program output ({error}); it is discarded from now on"
            ));
        })
    })
}

pub(super) fn stderr() -> &'static Sink {
    // Nowhere is left to report a lost standard error.
    STDERR.get_or_init(|| Sink::spawn(std::io::stderr(), |_| {}))
}

impl Sink {
    fn spawn(
        mut out: impl Write + Send + 'static,
        failed: impl Fn(std::io::Error) + Send + 'static,
    ) -> Sink {
        let (chunks, queue) = mpsc::sync_channel::<String>(CAPACITY);
        let queued = Arc::new(AtomicUsize::new(0));
        let lost = Arc::new(AtomicBool::new(false));
        let (done, broken) = (Arc::clone(&queued), Arc::clone(&lost));
        std::thread::spawn(move || {
            for chunk in queue {
                if !broken.load(Ordering::SeqCst) {
                    let written = out.write_all(chunk.as_bytes()).and_then(|()| out.flush());
                    if let Err(error) = written {
                        broken.store(true, Ordering::SeqCst);
                        failed(error);
                    }
                }
                done.fetch_sub(1, Ordering::SeqCst);
            }
        });
        Sink {
            chunks,
            queued,
            lost,
        }
    }

    /// Queue a chunk; waits while the queue is full, unless the exit is forced.
    pub(super) fn send(&self, chunk: String) -> Result<(), Forced> {
        self.queued.fetch_add(1, Ordering::SeqCst);
        let mut chunk = Some(chunk);
        let sent = wait(|| match chunk.take().map(|c| self.chunks.try_send(c)) {
            Some(Err(TrySendError::Full(back))) => {
                chunk = Some(back);
                false
            }
            _ => true,
        });
        if sent.is_err() {
            self.queued.fetch_sub(1, Ordering::SeqCst);
        }
        sent
    }

    /// Wait until everything queued was written (or found undeliverable).
    pub(super) fn flush(&self) -> Result<(), Forced> {
        wait(|| self.queued.load(Ordering::SeqCst) == 0)
    }

    pub(super) fn lost(&self) -> bool {
        self.lost.load(Ordering::SeqCst)
    }
}

/// Poll `ready`, giving up shortly after a second stop request.
fn wait(mut ready: impl FnMut() -> bool) -> Result<(), Forced> {
    let mut pause = Duration::from_micros(50);
    let mut forced = None;
    while !ready() {
        announce_stop();
        if stop_count() > 1 && forced.get_or_insert_with(Instant::now).elapsed() > FORCED_GRACE {
            return Err(Forced);
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(20));
    }
    Ok(())
}
