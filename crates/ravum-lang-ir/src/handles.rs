//! IR v1.23 (DEC-1220-1): the opaque objects of [`crate::interp::StdHost`]
//! — channels of `i64` and blocking TCP sockets — behind typed handles.
//! `Future` and the async builtins stay refused by name (`opaque runtime
//! type Future`): an async task scheduler has no place in the single-
//! threaded IR (D1b), so no host handle is issued for it.
//!
//! A handle word is `tag << 56 | generation << 32 | index`: the kind tag
//! (never 0) makes a handle of one kind useless where another is expected,
//! and the generation makes a released handle unusable even if its index is
//! reused. Every misuse is a [`Fault`]: it stops the run, it is never a
//! value the program could take for a real answer.
//!
//! The IR is single-threaded (decision D1b: no thread in the IR). A blocking
//! wait that no other part of the program could ever end — a `recv` while a
//! `Sender` is still held, a read whose peer socket belongs to this same
//! run — is therefore a deadlock: a fault naming the operation, never an
//! invented `None` or end of stream.

use crate::ir::Opaque;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};

/// A failure that ends the run (not an `Err` the program sees).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault(pub String);

/// The answer of one operation: `Ok` value, `Err` value for the program,
/// or a fault.
pub type Answer<T> = Result<Result<T, String>, Fault>;

struct ChannelState {
    queue: VecDeque<i64>,
    /// Live `Sender` handles, plus one while the `Channel` itself lives
    /// (it holds its own sender until `receiver` consumes it, CONC-4.2).
    senders: usize,
    /// The `Channel` or its `Receiver` is alive.
    receiver: bool,
}

enum Object {
    Channel(usize),
    Sender(usize),
    Receiver(usize),
    Listener(TcpListener),
    Stream {
        reader: BufReader<TcpStream>,
        /// The line read by `read_line_ready`, taken by `read_line_take`.
        line: Option<String>,
    },
}

impl Object {
    fn kind(&self) -> Opaque {
        match self {
            Object::Channel(_) => Opaque::ChannelI64,
            Object::Sender(_) => Opaque::SenderI64,
            Object::Receiver(_) => Opaque::ReceiverI64,
            Object::Listener(_) => Opaque::TcpListener,
            Object::Stream { .. } => Opaque::TcpStream,
        }
    }
}

struct Slot {
    generation: u32,
    object: Option<Object>,
}

/// The host-owned objects of one run. Dropping it releases them all.
#[derive(Default)]
pub struct Handles {
    slots: Vec<Slot>,
    free: Vec<u32>,
    channels: Vec<ChannelState>,
}

const GENERATION_MASK: u32 = 0x00FF_FFFF;

fn net_error(what: &str, e: std::io::Error) -> String {
    // The publication runtime's `rv_net_error`, word for word.
    format!("{what}: {e}")
}

impl Handles {
    fn insert(&mut self, object: Object) -> Result<u64, Fault> {
        let tag = object.kind().tag();
        let index = match self.free.pop() {
            Some(i) => i,
            None => {
                let i = u32::try_from(self.slots.len())
                    .map_err(|_| Fault("too many host handles".into()))?;
                self.slots.push(Slot {
                    generation: 0,
                    object: None,
                });
                i
            }
        };
        let slot = &mut self.slots[index as usize];
        slot.object = Some(object);
        Ok(tag << 56 | u64::from(slot.generation) << 32 | u64::from(index))
    }

    /// The slot index of a live handle of exactly kind `kind`.
    fn index(&self, kind: Opaque, word: u64) -> Result<usize, Fault> {
        let tag = word >> 56;
        if tag != kind.tag() {
            let found = crate::ir::Opaque::ALL
                .into_iter()
                .find(|k| k.tag() == tag)
                .map_or("a value that is not a handle", |k| k.name());
            return Err(Fault(format!(
                "handle confusion: {found} presented as `{}`",
                kind.name()
            )));
        }
        let index = (word & 0xFFFF_FFFF) as usize;
        let generation = ((word >> 32) as u32) & GENERATION_MASK;
        match self.slots.get(index) {
            Some(s) if s.generation == generation && s.object.is_some() => Ok(index),
            _ => Err(Fault(format!("use of a released `{}` handle", kind.name()))),
        }
    }

    fn get(&mut self, kind: Opaque, word: u64) -> Result<&mut Object, Fault> {
        let i = self.index(kind, word)?;
        Ok(self.slots[i].object.as_mut().expect("checked live"))
    }

    fn take(&mut self, kind: Opaque, word: u64) -> Result<Object, Fault> {
        let i = self.index(kind, word)?;
        let slot = &mut self.slots[i];
        let object = slot.object.take().expect("checked live");
        slot.generation = (slot.generation + 1) & GENERATION_MASK;
        self.free.push(i as u32);
        Ok(object)
    }

    fn channel_of(&mut self, kind: Opaque, word: u64) -> Result<usize, Fault> {
        match self.get(kind, word)? {
            Object::Channel(c) | Object::Sender(c) | Object::Receiver(c) => Ok(*c),
            _ => unreachable!("kind checked"),
        }
    }

    /// Release a handle (`drop`, or `receiver` consuming its channel).
    pub fn release(&mut self, kind: Opaque, word: u64) -> Result<(), Fault> {
        match self.take(kind, word)? {
            Object::Channel(c) => {
                let ch = &mut self.channels[c];
                ch.senders -= 1;
                ch.receiver = false;
                ch.queue.clear();
            }
            Object::Sender(c) => self.channels[c].senders -= 1,
            Object::Receiver(c) => {
                self.channels[c].receiver = false;
                self.channels[c].queue.clear();
            }
            Object::Listener(_) | Object::Stream { .. } => {}
        }
        Ok(())
    }

    // ---- channels (CONC-4) ----------------------------------------------

    pub fn channel(&mut self) -> Result<u64, Fault> {
        self.channels.push(ChannelState {
            queue: VecDeque::new(),
            senders: 1,
            receiver: true,
        });
        self.insert(Object::Channel(self.channels.len() - 1))
    }

    pub fn sender(&mut self, channel: u64) -> Result<u64, Fault> {
        let c = self.channel_of(Opaque::ChannelI64, channel)?;
        self.channels[c].senders += 1;
        self.insert(Object::Sender(c))
    }

    pub fn clone_sender(&mut self, sender: u64) -> Result<u64, Fault> {
        let c = self.channel_of(Opaque::SenderI64, sender)?;
        self.channels[c].senders += 1;
        self.insert(Object::Sender(c))
    }

    /// Consumes the channel: its own sender is gone (CONC-4.2).
    pub fn receiver(&mut self, channel: u64) -> Result<u64, Fault> {
        let c = self.channel_of(Opaque::ChannelI64, channel)?;
        match self.take(Opaque::ChannelI64, channel)? {
            Object::Channel(_) => {}
            _ => unreachable!("kind checked"),
        }
        self.channels[c].senders -= 1;
        self.insert(Object::Receiver(c))
    }

    /// `true` when the value was queued (a receiver is alive).
    pub fn send(&mut self, sender: u64, value: i64) -> Result<bool, Fault> {
        let c = self.channel_of(Opaque::SenderI64, sender)?;
        let ch = &mut self.channels[c];
        if ch.receiver {
            ch.queue.push_back(value);
        }
        Ok(ch.receiver)
    }

    /// Whether `recv` has a value (`false`: closed and empty). Waiting on a
    /// live sender would never end in a single-threaded run: a fault.
    pub fn recv_ready(&mut self, receiver: u64) -> Result<bool, Fault> {
        let c = self.channel_of(Opaque::ReceiverI64, receiver)?;
        let ch = &self.channels[c];
        if !ch.queue.is_empty() {
            return Ok(true);
        }
        if ch.senders == 0 {
            return Ok(false);
        }
        Err(Fault(
            "deadlock: `sync::recv` would wait forever: the channel is empty, a `Sender<i64>` \
             is still alive and nothing else runs in this program (no thread in the IR)"
                .into(),
        ))
    }

    pub fn recv_take(&mut self, receiver: u64) -> Result<i64, Fault> {
        let c = self.channel_of(Opaque::ReceiverI64, receiver)?;
        self.channels[c]
            .queue
            .pop_front()
            .ok_or_else(|| Fault("`recv_take` without a ready value".into()))
    }

    // ---- TCP (STD-NET) ----------------------------------------------------

    pub fn listen(&mut self, addr: &str) -> Answer<u64> {
        match TcpListener::bind(addr) {
            Ok(l) => Ok(Ok(self.insert(Object::Listener(l))?)),
            Err(e) => Ok(Err(net_error(&format!("cannot listen on `{addr}`"), e))),
        }
    }

    pub fn local_port(&mut self, listener: u64) -> Result<u64, Fault> {
        match self.get(Opaque::TcpListener, listener)? {
            Object::Listener(l) => Ok(l.local_addr().map_or(0, |a| u64::from(a.port()))),
            _ => unreachable!("kind checked"),
        }
    }

    fn stream(socket: TcpStream) -> Object {
        Object::Stream {
            reader: BufReader::new(socket),
            line: None,
        }
    }

    pub fn accept(&mut self, listener: u64) -> Answer<u64> {
        // Blocking, as on the publication path: a connection this run makes
        // beforehand is already queued by the system.
        let accepted = match self.get(Opaque::TcpListener, listener)? {
            Object::Listener(l) => l.accept(),
            _ => unreachable!("kind checked"),
        };
        match accepted {
            Ok((s, _)) => Ok(Ok(self.insert(Self::stream(s))?)),
            Err(e) => Ok(Err(net_error("cannot accept a connection", e))),
        }
    }

    pub fn connect(&mut self, addr: &str) -> Answer<u64> {
        match TcpStream::connect(addr) {
            Ok(s) => Ok(Ok(self.insert(Self::stream(s))?)),
            Err(e) => Ok(Err(net_error(&format!("cannot connect to `{addr}`"), e))),
        }
    }

    /// Whether the other end of `peer` (our remote address) is held by this
    /// run: an unaccepted connection to one of our listeners, or one of our
    /// streams.
    fn peer_is_ours(&self, me: usize, local: Option<SocketAddr>, peer: Option<SocketAddr>) -> bool {
        let (Some(local), Some(peer)) = (local, peer) else {
            return false;
        };
        self.slots.iter().enumerate().any(|(i, s)| match &s.object {
            Some(Object::Listener(l)) => l.local_addr().ok() == Some(peer),
            Some(Object::Stream { reader, .. }) if i != me => {
                let o = reader.get_ref();
                o.local_addr().ok() == Some(peer) && o.peer_addr().ok() == Some(local)
            }
            _ => false,
        })
    }

    /// Make sure `fill_buf` will not wait forever: when nothing is buffered
    /// or readable now and the peer belongs to this run, nothing could ever
    /// write — a fault.
    fn guard_wait(&mut self, index: usize, operation: &str) -> Result<Result<(), String>, Fault> {
        let Some(Object::Stream { reader, .. }) = &mut self.slots[index].object else {
            unreachable!("kind checked")
        };
        if !reader.buffer().is_empty() {
            return Ok(Ok(()));
        }
        let socket = reader.get_ref();
        let (local, peer) = (socket.local_addr().ok(), socket.peer_addr().ok());
        if let Err(e) = socket.set_nonblocking(true) {
            return Ok(Err(net_error("cannot read from the connection", e)));
        }
        let available = reader.fill_buf().map(|b| b.len());
        // Restore blocking mode before any outcome, including a fault: the
        // host stays alive after a fault and no socket must stay non-blocking.
        if let Err(e) = reader.get_ref().set_nonblocking(false) {
            return Ok(Err(net_error("cannot read from the connection", e)));
        }
        match available {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if self.peer_is_ours(index, local, peer) {
                    return Err(Fault(format!(
                        "deadlock: `{operation}` would wait forever: the other end of the \
                         connection belongs to this program and nothing else runs in it \
                         (no thread in the IR; a connection is closed only by `drop` or \
                         when its owner returns)"
                    )));
                }
            }
            Err(e) => return Ok(Err(net_error("cannot read from the connection", e))),
        }
        Ok(Ok(()))
    }

    /// Read one line into the host (`false`: end of stream).
    pub fn read_line_ready(&mut self, stream: u64) -> Answer<bool> {
        let i = self.index(Opaque::TcpStream, stream)?;
        let mut bytes = Vec::new();
        loop {
            if let Err(e) = self.guard_wait(i, "net::read_line")? {
                return Ok(Err(e));
            }
            let Some(Object::Stream { reader, .. }) = &mut self.slots[i].object else {
                unreachable!("kind checked")
            };
            let chunk = match reader.fill_buf() {
                Ok(c) => c,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Ok(Err(net_error("cannot read from the connection", e))),
            };
            if chunk.is_empty() {
                break;
            }
            match chunk.iter().position(|&b| b == b'\n') {
                Some(n) => {
                    bytes.extend_from_slice(&chunk[..=n]);
                    reader.consume(n + 1);
                    break;
                }
                None => {
                    let n = chunk.len();
                    bytes.extend_from_slice(chunk);
                    reader.consume(n);
                }
            }
        }
        if bytes.is_empty() {
            return Ok(Ok(false));
        }
        if bytes.last() == Some(&b'\n') {
            bytes.pop();
            if bytes.last() == Some(&b'\r') {
                bytes.pop();
            }
        }
        let Ok(text) = String::from_utf8(bytes) else {
            return Ok(Err("received bytes are not valid UTF-8".into()));
        };
        let Some(Object::Stream { line, .. }) = &mut self.slots[i].object else {
            unreachable!("kind checked")
        };
        *line = Some(text);
        Ok(Ok(true))
    }

    pub fn read_line_take(&mut self, stream: u64) -> Result<String, Fault> {
        match self.get(Opaque::TcpStream, stream)? {
            Object::Stream { line, .. } => line
                .take()
                .ok_or_else(|| Fault("`read_line_take` without a read line".into())),
            _ => unreachable!("kind checked"),
        }
    }

    pub fn read_exact(&mut self, stream: u64, count: u64) -> Answer<String> {
        let i = self.index(Opaque::TcpStream, stream)?;
        let count = usize::try_from(count).map_err(|_| Fault("read size".into()))?;
        let mut bytes = Vec::with_capacity(count.min(1 << 20));
        while bytes.len() < count {
            if let Err(e) = self.guard_wait(i, "net::read_exact")? {
                return Ok(Err(e));
            }
            let Some(Object::Stream { reader, .. }) = &mut self.slots[i].object else {
                unreachable!("kind checked")
            };
            let chunk = match reader.fill_buf() {
                Ok(c) => c,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Ok(Err(net_error("cannot read from the connection", e))),
            };
            if chunk.is_empty() {
                // `Read::read_exact`'s own error, as the publication path sees it.
                let e = std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "failed to fill whole buffer",
                );
                return Ok(Err(net_error("cannot read from the connection", e)));
            }
            let n = chunk.len().min(count - bytes.len());
            bytes.extend_from_slice(&chunk[..n]);
            reader.consume(n);
        }
        match String::from_utf8(bytes) {
            Ok(t) => Ok(Ok(t)),
            Err(_) => Ok(Err("received bytes are not valid UTF-8".into())),
        }
    }

    pub fn write_str(&mut self, stream: u64, text: &str) -> Answer<()> {
        match self.get(Opaque::TcpStream, stream)? {
            Object::Stream { reader, .. } => {
                let socket = reader.get_mut();
                Ok(socket
                    .write_all(text.as_bytes())
                    .and_then(|_| socket.flush())
                    .map_err(|e| net_error("cannot write to the connection", e)))
            }
            _ => unreachable!("kind checked"),
        }
    }
}
