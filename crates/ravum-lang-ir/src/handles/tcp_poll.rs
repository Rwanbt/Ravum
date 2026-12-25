//! One continuation per suspended host call. No borrowed socket or heap
//! reference survives a poll, even when another task closes a handle.
use super::{http, net_error, Fault, Handles, Object, Opaque, TcpStream};
use crate::interp::HostVal;
use std::io::{self, BufRead, Write};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::task::Poll::{self, Pending, Ready};

#[derive(Default)]
pub struct IoCall {
    connect: Option<Receiver<io::Result<TcpStream>>>,
    deadline: Option<Option<std::time::Instant>>,
    partial: Vec<u8>,
    written: usize,
    reply: Option<String>,
    request: http::RequestPoll,
    response: Option<Receiver<Result<http::HttpResponse, String>>>,
}

impl IoCall {
    /// Bytes this call has moved so far: a `Pending` that moved some is not
    /// a wait.
    pub fn moved(&self) -> usize {
        self.partial.len() + self.written
    }
}

type Reply = Result<HostVal, String>;

impl Handles {
    pub(crate) fn poll_io(
        &mut self,
        name: &str,
        args: &[HostVal],
        state: &mut IoCall,
    ) -> Result<Poll<Reply>, Fault> {
        use HostVal::{Handle, Str};
        let stream = |s| Handle(Opaque::TcpStream, s);
        match (name, args) {
            ("std::net::connect_async", [Str(addr)])
            | ("std::net::connect_timeout_async", [Str(addr), HostVal::U64(_)]) => {
                if let Some(HostVal::U64(millis)) = args.get(1) {
                    if *millis == 0 {
                        return Ok(Ready(Err(super::RV_NET_ZERO_TIMEOUT.into())));
                    }
                    state.deadline.get_or_insert_with(|| {
                        std::time::Instant::now()
                            .checked_add(std::time::Duration::from_millis(*millis))
                    });
                }
                if state.connect.is_none() {
                    let (tx, rx) = mpsc::channel();
                    let target = addr.clone();
                    // As in the publication, the helper owns only the address.
                    // Cancellation drops the receiver and any late socket.
                    if let Err(e) = std::thread::Builder::new()
                        .name("ravum-connect".into())
                        .spawn(move || {
                            let _ = tx.send(TcpStream::connect(target));
                        })
                    {
                        return Ok(Ready(Err(net_error(
                            "cannot start the connection helper",
                            e,
                        ))));
                    }
                    state.connect = Some(rx);
                }
                match state.connect.as_ref().unwrap().try_recv() {
                    Ok(r) => Ok(Ready(self.connected(addr, r)?.map(stream))),
                    Err(TryRecvError::Empty)
                        if state
                            .deadline
                            .flatten()
                            .is_some_and(|end| std::time::Instant::now() >= end) =>
                    {
                        Ok(Ready(
                            self.connected(addr, Err(super::rv_timed_out()))?
                                .map(stream),
                        ))
                    }
                    Err(TryRecvError::Empty) => Ok(Pending),
                    Err(TryRecvError::Disconnected) => {
                        Err(Fault("connection helper stopped".into()))
                    }
                }
            }
            ("std::net::accept_async", [Handle(Opaque::TcpListener, h)]) => {
                let Object::Listener(listener) = self.get(Opaque::TcpListener, *h)? else {
                    unreachable!()
                };
                if let Err(e) = listener.set_nonblocking(true) {
                    return Ok(Ready(Err(net_error("cannot accept a connection", e))));
                }
                let result = listener.accept();
                listener.set_nonblocking(false).map_err(restore)?;
                match result {
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(Pending),
                    Ok((socket, remote)) => {
                        socket.set_nonblocking(false).map_err(restore)?;
                        Ok(Ready(self.accepted(Ok((socket, remote)))?.map(stream)))
                    }
                    Err(e) => Ok(Ready(Err(net_error("cannot accept a connection", e)))),
                }
            }
            ("std::net::read_line_ready_async", [Handle(Opaque::TcpStream, h)]) => self
                .poll_stream(
                    *h,
                    "cannot read from the connection",
                    &mut state.deadline,
                    |reader, traffic, line| {
                        loop {
                            let buf = match reader.fill_buf() {
                                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                                other => other?,
                            };
                            if buf.is_empty() {
                                break;
                            }
                            let room = http::RV_NET_MAX_READ + 1 - state.partial.len();
                            let buf = &buf[..buf.len().min(room)];
                            let newline = buf.iter().position(|b| *b == b'\n');
                            let used = newline.map_or(buf.len(), |i| i + 1);
                            state.partial.extend_from_slice(&buf[..used]);
                            reader.consume(used);
                            traffic.consumed += used as u128;
                            if newline.is_some() {
                                break;
                            }
                            if state.partial.len() > http::RV_NET_MAX_READ {
                                return Ok(Ready(Err(http::RV_NET_LINE_TOO_LONG.into())));
                            }
                        }
                        let mut bytes = std::mem::take(&mut state.partial);
                        if bytes.is_empty() {
                            return Ok(Ready(Ok(HostVal::Bool(false))));
                        }
                        if bytes.last() == Some(&b'\n') {
                            bytes.pop();
                            if bytes.last() == Some(&b'\r') {
                                bytes.pop();
                            }
                        }
                        match String::from_utf8(bytes) {
                            Ok(text) => {
                                *line = Some(text);
                                Ok(Ready(Ok(HostVal::Bool(true))))
                            }
                            Err(_) => Ok(Ready(Err("received bytes are not valid UTF-8".into()))),
                        }
                    },
                ),
            ("std::net::write_str_async", [Handle(Opaque::TcpStream, h), Str(text)]) => {
                self.poll_write(*h, text, &mut state.written, &mut state.deadline)
            }
            ("std::net::read_exact_async", [Handle(Opaque::TcpStream, h), HostVal::U64(n)]) => {
                let count =
                    usize::try_from(*n).map_err(|_| Fault("read count outside usize".into()))?;
                if count > http::RV_NET_MAX_READ {
                    self.index(Opaque::TcpStream, *h)?;
                    return Ok(Ready(Err(http::RV_NET_COUNT_TOO_LARGE.into())));
                }
                self.poll_stream(
                    *h,
                    "cannot read from the connection",
                    &mut state.deadline,
                    |reader, traffic, _| {
                        Ok(
                            read_exact(reader, traffic, &mut state.partial, count)?.map(|b| {
                                String::from_utf8(b)
                                    .map(HostVal::Str)
                                    .map_err(|_| "received bytes are not valid UTF-8".into())
                            }),
                        )
                    },
                )
            }
            (
                "std::http::respond_async",
                [Handle(Opaque::TcpStream, h), HostVal::U64(status), Str(mime), Str(body)],
            ) => {
                self.index(Opaque::TcpStream, *h)?;
                let status =
                    u16::try_from(*status).map_err(|_| Fault("HTTP status outside u16".into()))?;
                if state.reply.is_none() {
                    match http::response(status, mime, body) {
                        Ok(text) => state.reply = Some(text),
                        Err(m) => return Ok(Ready(Err(m))),
                    }
                }
                self.poll_write(
                    *h,
                    state.reply.as_deref().unwrap(),
                    &mut state.written,
                    &mut state.deadline,
                )
            }
            ("std::http::read_request_async", [Handle(Opaque::TcpStream, h)]) => {
                match self.poll_stream(
                    *h,
                    "cannot read from the connection",
                    &mut state.deadline,
                    |reader, traffic, _| state.request.poll(reader, traffic),
                )? {
                    Ready(Ok(req)) => Ok(Ready(Ok(Handle(
                        Opaque::HttpRequest,
                        self.insert(Object::Request(req, None))?,
                    )))),
                    Ready(Err(m)) => Ok(Ready(Err(m))),
                    Pending => Ok(Pending),
                }
            }
            ("std::http::get_async", [Str(url)])
            | ("std::http::post_async", [Str(url), Str(_), Str(_)]) => {
                if state.response.is_none() {
                    let url = url.clone();
                    let (method, mime, body) = match args {
                        [_, Str(mime), Str(body)] => ("POST", mime.clone(), body.clone()),
                        _ => ("GET", "text/plain".into(), String::new()),
                    };
                    let (tx, rx) = mpsc::channel();
                    if let Err(e) =
                        std::thread::Builder::new()
                            .name("ravum-http".into())
                            .spawn(move || {
                                let result = http::send(&url, method, &mime, &body, |addr| {
                                    super::rv_connect_within(addr, super::RV_HTTP_TIMEOUT).map_err(
                                        |e| net_error(&format!("cannot connect to `{addr}`"), e),
                                    )
                                });
                                let _ = tx.send(result);
                            })
                    {
                        return Ok(Ready(Err(net_error("cannot start the HTTP helper", e))));
                    }
                    state.response = Some(rx);
                }
                match state.response.as_ref().unwrap().try_recv() {
                    Ok(Ok(response)) => Ok(Ready(Ok(Handle(
                        Opaque::HttpResponse,
                        self.insert(Object::Response(response))?,
                    )))),
                    Ok(Err(m)) => Ok(Ready(Err(m))),
                    Err(TryRecvError::Empty) => Ok(Pending),
                    Err(TryRecvError::Disconnected) => Err(Fault("HTTP helper stopped".into())),
                }
            }
            _ => Err(Fault(format!("invalid async host operation `{name}`"))),
        }
    }

    fn poll_write(
        &mut self,
        h: u64,
        text: &str,
        written: &mut usize,
        deadline: &mut Option<Option<std::time::Instant>>,
    ) -> Result<Poll<Reply>, Fault> {
        self.poll_stream(
            h,
            "cannot write to the connection",
            deadline,
            |reader, traffic, _| {
                let socket = reader.get_mut();
                let Some(rest) = text.as_bytes().get(*written..) else {
                    return Ok(Ready(Err("invalid write offset".into())));
                };
                if rest.is_empty() {
                    socket.flush()?;
                    return Ok(Ready(Ok(HostVal::Unit)));
                }
                // One chunk per poll, including a yield before the final flush.
                match socket.write(&rest[..rest.len().min(8192)]) {
                    Ok(0) => Ok(Ready(Err("cannot write to the connection: closed".into()))),
                    Ok(n) => {
                        *written += n;
                        traffic.written += n as u128;
                        Ok(Pending)
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(Pending),
                    Err(e) => Err(e),
                }
            },
        )
    }

    fn poll_stream<T>(
        &mut self,
        h: u64,
        label: &str,
        deadline: &mut Option<Option<std::time::Instant>>,
        poll: impl FnOnce(
            &mut super::BufReader<super::RvSocket>,
            &mut super::Traffic,
            &mut Option<String>,
        ) -> io::Result<Poll<Result<T, String>>>,
    ) -> Result<Poll<Result<T, String>>, Fault> {
        let Object::Stream {
            reader,
            traffic,
            line,
        } = self.get(Opaque::TcpStream, h)?
        else {
            unreachable!()
        };
        let socket = reader.get_mut();
        if let Err(e) = socket
            .resume(deadline)
            .and_then(|_| socket.set_polling(true))
        {
            return Ok(Ready(Err(net_error(label, e))));
        }
        let result = poll(reader, traffic, line);
        reader.get_mut().set_polling(false).map_err(restore)?;
        Ok(match result {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Pending,
            Err(e) => Ready(Err(net_error(label, e))),
            Ok(p) => p,
        })
    }
}

fn restore(e: io::Error) -> Fault {
    Fault(net_error("cannot restore blocking mode", e))
}

/// Match RvReadExact: one bounded read per turn, never reserve an untrusted count.
pub(super) fn read_exact(
    reader: &mut impl io::Read,
    traffic: &mut super::Traffic,
    partial: &mut Vec<u8>,
    count: usize,
) -> io::Result<Poll<Vec<u8>>> {
    if partial.len() < count {
        let mut buf = [0; 8192];
        let n = buf.len().min(count - partial.len());
        match reader.read(&mut buf[..n]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "failed to fill whole buffer",
                ))
            }
            Ok(n) => {
                partial.extend_from_slice(&buf[..n]);
                traffic.consumed += n as u128;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => return Ok(Pending),
            Err(e) => return Err(e),
        }
    }
    Ok(if partial.len() == count {
        Ready(std::mem::take(partial))
    } else {
        Pending
    })
}
