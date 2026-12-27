//! The bounded event queue fed by the host's standard input.

use super::super::stop_count;
use super::note;
use ravum_lang_codegen::bounded_read::{rv_bounded_line, RV_STDIN_MAX_LINE};
use std::io::BufReader;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

/// Events read ahead of the module. A full queue stops the reader, so the
/// producer waits: nothing is dropped.
const CAPACITY: usize = 1024;

#[derive(Default)]
struct Shared {
    accepted: AtomicUsize,
    /// The reader holds a complete line it has not counted yet.
    buffered: AtomicBool,
    /// Standard input ended (or cannot be read any further).
    closed: AtomicBool,
}

pub(super) struct Events {
    inbox: Receiver<String>,
    shared: Arc<Shared>,
    taken: usize,
}

impl Events {
    pub(super) fn from_stdin() -> Events {
        let (events, inbox) = mpsc::sync_channel::<String>(CAPACITY);
        let shared = Arc::new(Shared::default());
        let reader = Arc::clone(&shared);
        std::thread::spawn(move || {
            let mut stdin = BufReader::new(std::io::stdin().lock());
            loop {
                // After a stop request, only finish what was already read.
                if stop_count() > 0 && !stdin.buffer().contains(&b'\n') {
                    return;
                }
                match rv_bounded_line(&mut stdin, RV_STDIN_MAX_LINE) {
                    Ok(Some(line)) => {
                        // This order pairs with the loads of `drained`.
                        reader.accepted.fetch_add(1, Ordering::SeqCst);
                        let more = stdin.buffer().contains(&b'\n');
                        reader.buffered.store(more, Ordering::SeqCst);
                        if events.send(line).is_err() {
                            return;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        note(&format!("cannot read standard input: {error}"));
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

    /// Events read and not yet handed to the host.
    pub(super) fn waiting(&self) -> usize {
        self.shared.accepted.load(Ordering::SeqCst) - self.taken
    }

    /// Nothing read is left to process.
    pub(super) fn drained(&self) -> bool {
        !self.shared.buffered.load(Ordering::SeqCst) && self.waiting() == 0
    }

    pub(super) fn closed(&self) -> bool {
        self.shared.closed.load(Ordering::SeqCst)
    }
}
