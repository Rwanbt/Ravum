//! IR v1.23 (DEC-1220-1): the opaque objects of [`crate::interp::StdHost`]
//! — channels of `i64` and blocking TCP sockets — behind typed handles.
//! `Future` and the async builtins stay refused by name (`opaque runtime
//! type Future`) until lot 3 of RFC-IR-DET-SCHEDULER.
//!
//! A handle word is `tag << 56 | generation << 32 | index`: the kind tag
//! (never 0) makes a handle of one kind useless where another is expected,
//! and the generation makes a released handle unusable even if its index is
//! reused. Every misuse is a [`Fault`]: it stops the run, it is never a
//! value the program could take for a real answer.
//!
//! One thread of the program runs at a time (IR v1.25, DEC-1221). An empty
//! `recv` is reported as a wait ([`Handles::take_wait`]): the engine lets the
//! other threads run first. A blocking wait that no part of the program could ever end — a `recv` while a
//! `Sender` is still held, a read whose peer socket belongs to this same
//! run — is therefore a deadlock: a fault naming the operation, never an
//! invented `None` or end of stream.

use crate::ir::Opaque;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};

include!("../../ravum-lang-codegen/src/deadline_socket.rs");

mod tcp_poll;
pub use tcp_poll::IoCall;

// Compile the same parser as the standalone publication runtime.
mod http {
    mod request_poll;
    use super::{RvSocket, RV_HTTP_TIMEOUT};
    pub(super) use request_poll::RequestPoll;
    use std::io::BufRead;
    // Client sockets stay private to one request; the host table never sees them.
    pub(super) struct TcpStream(std::cell::RefCell<std::io::BufReader<RvSocket>>);
    fn rv_reader(s: &TcpStream) -> std::cell::RefMut<'_, std::io::BufReader<RvSocket>> {
        s.0.borrow_mut()
    }
    fn rv_net_write_str_real(s: &mut TcpStream, text: &str) -> Result<(), Error> {
        use std::io::Write;
        let mut r = rv_reader(s);
        let socket = r.get_mut();
        socket
            .write_all(text.as_bytes())
            .and_then(|_| socket.flush())
            .map_err(|e| rv_net_error("cannot write to the connection", e))
    }
    pub(super) fn send(
        url: &str,
        method: &str,
        mime: &str,
        body: &str,
        connect: impl FnOnce(&str) -> Result<std::net::TcpStream, String>,
    ) -> Result<HttpResponse, String> {
        rv_http_send(url, method, mime, body, |a| {
            connect(a)
                .map(|s| {
                    TcpStream(std::cell::RefCell::new(std::io::BufReader::new(
                        RvSocket::new(s),
                    )))
                })
                .map_err(Error)
        })
        .map_err(|e| e.0)
    }
    struct Error(String);
    impl Error {
        fn new(s: &str) -> Self {
            Self(s.into())
        }
    }
    fn rv_net_error(label: &str, e: std::io::Error) -> Error {
        Error(super::net_error(label, e))
    }
    include!("../../ravum-lang-codegen/src/http_types.rs");
    include!("../../ravum-lang-codegen/src/http_request.rs");
    pub(super) fn response(status: u16, content_type: &str, body: &str) -> Result<String, String> {
        rv_http_response_text(status, content_type, body).map_err(|e| e.0)
    }
    pub(super) fn parse(reader: &mut impl BufRead) -> Result<HttpRequest, String> {
        rv_http_parse_request(reader).map_err(|e| e.0)
    }
}

/// Value of a response accessor.
pub enum HostValue {
    Status(u64),
    Text(String),
}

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

// A local peer can have data in transit even when fill_buf would block.
// Keep its generation-checked identity, not just its reusable socket address.
#[derive(Clone, Copy, Default)]
enum Peer {
    #[default]
    External,
    Pending(u64),
    Connected(u64),
}

#[derive(Default)]
struct Traffic {
    peer: Peer,
    written: u128,
    consumed: u128,
}

enum Object {
    Request(http::HttpRequest, Option<String>),
    Response(http::HttpResponse),
    Channel(usize),
    Sender(usize),
    Receiver(usize),
    Listener(TcpListener),
    Stream {
        reader: BufReader<RvSocket>,
        traffic: Traffic,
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
            Object::Request(..) => Opaque::HttpRequest,
            Object::Response(_) => Opaque::HttpResponse,
            Object::Stream { .. } => Opaque::TcpStream,
        }
    }
}

struct Slot {
    generation: u32,
    object: Option<Object>,
}

impl Slot {
    fn word(&self, index: usize, kind: Opaque) -> u64 {
        kind.tag() << 56 | u64::from(self.generation) << 32 | index as u64
    }
}

/// The host-owned objects of one run. Dropping it releases them all.
#[derive(Default)]
pub struct Handles {
    /// The last fault is a `recv` that another fiber may still satisfy.
    waiting: bool,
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
        let kind = object.kind();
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
        Ok(slot.word(index as usize, kind))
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
            Some(s)
                if s.generation == generation
                    && s.object.as_ref().is_some_and(|o| o.kind() == kind) =>
            {
                Ok(index)
            }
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
            Object::Request(..)
            | Object::Response(_)
            | Object::Listener(_)
            | Object::Stream { .. } => {}
        }
        Ok(())
    }

    // ---- channels (CONC-4) ----------------------------------------------

    /// Every value queued in a channel, as run-heap words.
    pub fn retained_words(&self, root: &mut dyn FnMut(u64)) {
        for channel in &self.channels {
            channel.queue.iter().for_each(|&v| root(v as u64));
        }
    }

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
        self.waiting = true;
        Err(Fault(
            "deadlock: `sync::recv` would wait forever: the channel is empty, a `Sender` \
             is still alive and no thread of this program can use it"
                .into(),
        ))
    }

    /// Whether the last fault is only a wait (reading clears it).
    pub fn take_wait(&mut self) -> bool {
        std::mem::take(&mut self.waiting)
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

    fn stream(socket: TcpStream, peer: Peer) -> Object {
        Object::Stream {
            reader: BufReader::new(RvSocket::new(socket)),
            traffic: Traffic {
                peer,
                ..Traffic::default()
            },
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
        self.accepted(accepted)
    }

    fn accepted(
        &mut self,
        accepted: std::io::Result<(TcpStream, std::net::SocketAddr)>,
    ) -> Answer<u64> {
        match accepted {
            Ok((s, remote)) => {
                let local = s.local_addr().ok();
                let client = self.slots.iter().enumerate().find_map(|(i, slot)| {
                    let Object::Stream {
                        reader, traffic, ..
                    } = slot.object.as_ref()?
                    else {
                        return None;
                    };
                    (!matches!(traffic.peer, Peer::Connected(_))
                        && reader.get_ref().local_addr().ok() == Some(remote)
                        && local.is_some()
                        && reader.get_ref().peer_addr().ok() == local)
                        .then(|| slot.word(i, Opaque::TcpStream))
                });
                let peer = client.map(Peer::Connected).unwrap_or_default();
                let server = self.insert(Self::stream(s, peer))?;
                if let Some(client) = client {
                    if let Object::Stream { traffic, .. } = self.get(Opaque::TcpStream, client)? {
                        traffic.peer = Peer::Connected(server);
                    }
                }
                Ok(Ok(server))
            }
            Err(e) => Ok(Err(net_error("cannot accept a connection", e))),
        }
    }

    pub fn connect(&mut self, addr: &str) -> Answer<u64> {
        self.connected(addr, TcpStream::connect(addr))
    }

    pub fn connect_timeout(&mut self, addr: &str, millis: u64) -> Answer<u64> {
        if millis == 0 {
            return Ok(Err(RV_NET_ZERO_TIMEOUT.into()));
        }
        let limit = std::time::Duration::from_millis(millis);
        self.connected(addr, rv_connect_within(addr, limit))
    }

    pub fn set_timeout(&mut self, stream: u64, millis: u64) -> Answer<()> {
        let Object::Stream { reader, .. } = self.get(Opaque::TcpStream, stream)? else {
            unreachable!("kind checked")
        };
        if millis == 0 {
            return Ok(Err(RV_NET_ZERO_TIMEOUT.into()));
        }
        Ok(reader
            .get_mut()
            .set_limit(millis)
            .map_err(|e| net_error("cannot set the timeout", e)))
    }

    /// Start the limit of one blocking operation on a stream.
    fn begin(&mut self, index: usize) -> std::io::Result<()> {
        match &mut self.slots[index].object {
            Some(Object::Stream { reader, .. }) => reader.get_mut().begin(),
            _ => unreachable!("kind checked"),
        }
    }

    fn connected(&mut self, addr: &str, result: std::io::Result<TcpStream>) -> Answer<u64> {
        match result {
            Ok(s) => {
                let remote = s.peer_addr().ok();
                let peer = self.slots.iter().enumerate().find_map(|(i, slot)| {
                    let Object::Listener(l) = slot.object.as_ref()? else {
                        return None;
                    };
                    let local = l.local_addr().ok()?;
                    (Some(local) == remote)
                        .then(|| Peer::Pending(slot.word(i, Opaque::TcpListener)))
                });
                Ok(Ok(self.insert(Self::stream(s, peer.unwrap_or_default()))?))
            }
            Err(e) => Ok(Err(net_error(&format!("cannot connect to `{addr}`"), e))),
        }
    }

    // Only a live, idle peer in this single-threaded run proves deadlock.
    // After drop, the kernel may still deliver buffered data or FIN.
    fn local_wait_is_stalled(&self, peer: Peer, consumed: u128) -> bool {
        match peer {
            Peer::External => false,
            Peer::Pending(l) => self.index(Opaque::TcpListener, l).is_ok(),
            Peer::Connected(handle) => {
                let Ok(i) = self.index(Opaque::TcpStream, handle) else {
                    return false;
                };
                matches!(&self.slots[i].object, Some(Object::Stream { traffic, .. })
                    if traffic.written == consumed)
            }
        }
    }

    fn guard_wait(&mut self, index: usize, operation: &str) -> Result<std::io::Result<()>, Fault> {
        let Some(Object::Stream {
            reader, traffic, ..
        }) = &mut self.slots[index].object
        else {
            unreachable!("kind checked")
        };
        // With a limit the read returns: a timeout, not a proven deadlock.
        if !reader.buffer().is_empty() || reader.get_ref().has_limit() {
            return Ok(Ok(()));
        }
        let socket = reader.get_ref();
        let (peer, consumed) = (traffic.peer, traffic.consumed);
        if let Err(e) = socket.set_nonblocking(true) {
            return Ok(Err(e));
        }
        let available = reader.fill_buf().map(|b| b.len());
        // Restore blocking mode before any outcome, including a fault: the
        // host stays alive after a fault and no socket must stay non-blocking.
        if let Err(e) = reader.get_ref().set_nonblocking(false) {
            return Ok(Err(e));
        }
        match available {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if self.local_wait_is_stalled(peer, consumed) {
                    return Err(Fault(format!(
                        "deadlock: `{operation}` would wait forever: the other end of the \
                         connection belongs to this program and nothing else runs in it \
                         (no thread in the IR; a connection is closed only by `drop` or \
                         when its owner returns)"
                    )));
                }
            }
            Err(e) => return Ok(Err(e)),
        }
        Ok(Ok(()))
    }

    pub fn respond(
        &mut self,
        stream: u64,
        status: u64,
        content_type: &str,
        body: &str,
    ) -> Answer<()> {
        self.index(Opaque::TcpStream, stream)?;
        let status = u16::try_from(status).map_err(|_| Fault("HTTP status outside u16".into()))?;
        match http::response(status, content_type, body) {
            Ok(text) => self.write_str(stream, &text),
            Err(message) => Ok(Err(message)),
        }
    }

    pub fn read_request(&mut self, stream: u64) -> Answer<u64> {
        let index = self.index(Opaque::TcpStream, stream)?;
        if let Err(e) = self.begin(index) {
            return Ok(Err(net_error("cannot read from the connection", e)));
        }
        let mut input = RequestReader {
            host: self,
            index,
            fault: None,
        };
        let request = http::parse(&mut input);
        if let Some(fault) = input.fault {
            return Err(fault);
        }
        match request {
            Ok(req) => self.insert(Object::Request(req, None)).map(Ok),
            Err(message) => Ok(Err(message)),
        }
    }

    pub fn header_ready(&mut self, word: u64, name: &str) -> Result<bool, Fault> {
        let Object::Request(req, pending) = self.get(Opaque::HttpRequest, word)? else {
            unreachable!("kind checked")
        };
        *pending = http::rv_http_header(req, name);
        Ok(pending.is_some())
    }

    pub fn http_send(&mut self, url: &str, method: &str, mime: &str, body: &str) -> Answer<u64> {
        let mut fault = None;
        let sent = http::send(url, method, mime, body, |addr| {
            let stream = rv_connect_within(addr, RV_HTTP_TIMEOUT)
                .map_err(|e| net_error(&format!("cannot connect to `{addr}`"), e))?;
            // A queued connection to our own listener has no server running.
            let peer = stream.peer_addr().ok();
            if self.slots.iter().any(|slot| {
                matches!(&slot.object,
                Some(Object::Listener(l)) if l.local_addr().ok() == peer)
            }) {
                fault = Some(Fault(format!(
                    "deadlock: `http::{}` would get no answer: the server \
                    listener belongs to this program and nothing else runs in it",
                    method.to_ascii_lowercase()
                )));
                return Err(String::new());
            }
            Ok(stream)
        });
        if let Some(f) = fault {
            return Err(f);
        }
        match sent {
            Ok(r) => self.insert(Object::Response(r)).map(Ok),
            Err(m) => Ok(Err(m)),
        }
    }

    pub fn response_field(&mut self, word: u64, field: &str) -> Result<HostValue, Fault> {
        let Object::Response(r) = self.get(Opaque::HttpResponse, word)? else {
            unreachable!("kind checked")
        };
        match field {
            "std::http::status" => Ok(HostValue::Status(u64::from(http::rv_http_status(r)))),
            "std::http::response_body" => Ok(HostValue::Text(http::rv_http_response_body(r))),
            _ => Err(Fault(format!("unknown response field {field}"))),
        }
    }

    pub fn request_field(&mut self, word: u64, field: &str) -> Result<String, Fault> {
        let Object::Request(req, pending) = self.get(Opaque::HttpRequest, word)? else {
            unreachable!("kind checked")
        };
        match field {
            "std::http::header_take" => pending
                .take()
                .ok_or_else(|| Fault("header not ready".into())),
            "std::http::method" => Ok(http::rv_http_method(req)),
            "std::http::path" => Ok(http::rv_http_path(req)),
            "std::http::body" => Ok(http::rv_http_body(req)),
            _ => Err(Fault(format!("unknown request field {field}"))),
        }
    }

    /// Read one line into the host (`false`: end of stream).
    pub fn read_line_ready(&mut self, stream: u64) -> Answer<bool> {
        let i = self.index(Opaque::TcpStream, stream)?;
        if let Err(e) = self.begin(i) {
            return Ok(Err(net_error("cannot read from the connection", e)));
        }
        let mut bytes = Vec::new();
        loop {
            if let Err(e) = self.guard_wait(i, "net::read_line")? {
                return Ok(Err(net_error("cannot read from the connection", e)));
            }
            let Some(Object::Stream {
                reader, traffic, ..
            }) = &mut self.slots[i].object
            else {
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
            let chunk = &chunk[..chunk.len().min(http::RV_NET_MAX_READ + 1 - bytes.len())];
            match chunk.iter().position(|&b| b == b'\n') {
                Some(n) => {
                    bytes.extend_from_slice(&chunk[..=n]);
                    reader.consume(n + 1);
                    traffic.consumed += (n + 1) as u128;
                    break;
                }
                None => {
                    let n = chunk.len();
                    bytes.extend_from_slice(chunk);
                    reader.consume(n);
                    traffic.consumed += n as u128;
                    if bytes.len() > http::RV_NET_MAX_READ {
                        return Ok(Err(http::RV_NET_LINE_TOO_LONG.into()));
                    }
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
        if count > http::RV_NET_MAX_READ {
            return Ok(Err(http::RV_NET_COUNT_TOO_LARGE.into()));
        }
        if let Err(e) = self.begin(i) {
            return Ok(Err(net_error("cannot read from the connection", e)));
        }
        let mut bytes = Vec::with_capacity(count.min(1 << 20));
        while bytes.len() < count {
            if let Err(e) = self.guard_wait(i, "net::read_exact")? {
                return Ok(Err(net_error("cannot read from the connection", e)));
            }
            let Some(Object::Stream {
                reader, traffic, ..
            }) = &mut self.slots[i].object
            else {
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
            traffic.consumed += n as u128;
        }
        match String::from_utf8(bytes) {
            Ok(t) => Ok(Ok(t)),
            Err(_) => Ok(Err("received bytes are not valid UTF-8".into())),
        }
    }

    pub fn write_str(&mut self, stream: u64, text: &str) -> Answer<()> {
        match self.get(Opaque::TcpStream, stream)? {
            Object::Stream {
                reader, traffic, ..
            } => {
                let socket = reader.get_mut();
                if let Err(e) = socket.begin() {
                    return Ok(Err(net_error("cannot write to the connection", e)));
                }
                let mut bytes = text.as_bytes();
                while !bytes.is_empty() {
                    match socket.write(bytes) {
                        Ok(0) => {
                            return Ok(Err(net_error(
                                "cannot write to the connection",
                                std::io::ErrorKind::WriteZero.into(),
                            )))
                        }
                        Ok(n) => {
                            traffic.written += n as u128;
                            bytes = &bytes[n..];
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(e) => return Ok(Err(net_error("cannot write to the connection", e))),
                    }
                }
                Ok(socket
                    .flush()
                    .map_err(|e| net_error("cannot write to the connection", e)))
            }
            _ => unreachable!("kind checked"),
        }
    }
}

// Every refill goes through the TCP deadlock check. Count only bytes
// consumed by the parser, leaving pipelined input in the socket buffer.
struct RequestReader<'a> {
    host: &'a mut Handles,
    index: usize,
    fault: Option<Fault>,
}
impl std::io::Read for RequestReader<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let n = self.fill_buf()?.read(out)?;
        self.consume(n);
        Ok(n)
    }
}
impl BufRead for RequestReader<'_> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        match self.host.guard_wait(self.index, "http::read_request") {
            Err(f) => {
                self.fault = Some(f);
                return Err(std::io::Error::other("host fault"));
            }
            Ok(Err(e)) => return Err(e),
            Ok(Ok(())) => {}
        }
        let Some(Object::Stream { reader, .. }) = &mut self.host.slots[self.index].object else {
            unreachable!("kind checked")
        };
        reader.fill_buf()
    }
    fn consume(&mut self, n: usize) {
        let Some(Object::Stream {
            reader, traffic, ..
        }) = &mut self.host.slots[self.index].object
        else {
            unreachable!("kind checked")
        };
        reader.consume(n);
        traffic.consumed += n as u128;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_slots_check_live_kind_and_generation() {
        let mut h = Handles::default();
        let listener = h.listen("127.0.0.1:0").unwrap().unwrap();
        let forged = (listener & 0x00ff_ffff_ffff_ffff) | (Opaque::HttpRequest.tag() << 56);
        assert!(h.request_field(forged, "std::http::body").is_err());
        let port = h.local_port(listener).unwrap();
        let client = h.connect(&format!("127.0.0.1:{port}")).unwrap().unwrap();
        let server = h.accept(listener).unwrap().unwrap();
        h.write_str(client, "GET / HTTP/1.1\r\n\r\n")
            .unwrap()
            .unwrap();
        let req = h.read_request(server).unwrap().unwrap();
        h.release(Opaque::HttpRequest, req).unwrap();
        assert!(h.header_ready(req, "Host").is_err());
    }

    #[test]
    fn request_limits_reject_input_before_waiting_for_a_body() {
        for (input, message) in [
            ("x".repeat(8193), "line too long or truncated"),
            (
                format!("GET / HTTP/1.1\n{}", "X: y\n".repeat(101)),
                "too many headers",
            ),
            (
                "POST / HTTP/1.1\nContent-Length: 16777217\n\n".into(),
                "body too large",
            ),
            (
                "POST / HTTP/1.1\nContent-Length: 1\ncontent-length: 1\n\nx".into(),
                "duplicate Content-Length",
            ),
            (
                "POST / HTTP/1.1\nTransfer-Encoding: chunked\n\n".into(),
                "Transfer-Encoding is not supported",
            ),
        ] {
            assert_eq!(
                http::parse(&mut input.as_bytes()).err(),
                Some(format!("http: {message}"))
            );
        }
    }

    #[test]
    fn loopback_wait_accounts_for_in_flight_bytes_and_fin() {
        let mut h = Handles::default();
        let listener = h.listen("127.0.0.1:0").unwrap().unwrap();
        let port = h.local_port(listener).unwrap();
        let client = h.connect(&format!("127.0.0.1:{port}")).unwrap().unwrap();
        assert!(h.read_exact(client, 1).unwrap_err().0.contains("deadlock"));
        let server = h.accept(listener).unwrap().unwrap();
        h.write_str(server, "é\nx").unwrap().unwrap();

        // Simulate WouldBlock independently of the OS delivery schedule.
        let peer = Peer::Connected(server);
        assert!(!h.local_wait_is_stalled(peer, 0));
        assert!(h.read_line_ready(client).unwrap().unwrap());
        assert_eq!(h.read_line_take(client).unwrap(), "é");
        assert!(!h.local_wait_is_stalled(peer, 3));
        assert_eq!(h.read_exact(client, 1).unwrap().unwrap(), "x");
        assert!(h.local_wait_is_stalled(peer, 4));
        assert!(h.read_exact(client, 1).unwrap_err().0.contains("deadlock"));

        h.release(Opaque::TcpStream, server).unwrap();
        let _reuse_slot = h.connect(&format!("127.0.0.1:{port}")).unwrap().unwrap();
        assert!(!h.local_wait_is_stalled(peer, 4));
        assert!(!h.read_line_ready(client).unwrap().unwrap());
    }
}
