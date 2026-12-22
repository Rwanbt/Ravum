//! Preserve the parsed prefix across WouldBlock; the publication's parser
//! validates each completed line before we read the next one.
use super::super::{net_error, tcp_poll, Traffic};
use super::{
    rv_http_body_length, rv_http_body_text, rv_http_line_text, rv_http_push_header,
    rv_http_request_line, HttpRequest, RV_HTTP_MAX_LINE,
};
use std::io::{self, BufRead, Read};
use std::task::Poll::{self, Pending, Ready};

#[derive(Default)]
pub(in crate::handles) struct RequestPoll {
    start: Option<(String, String)>,
    headers: Vec<(String, String)>,
    count: Option<usize>,
    partial: Vec<u8>,
}

impl RequestPoll {
    pub(in crate::handles) fn poll(
        &mut self,
        reader: &mut impl BufRead,
        traffic: &mut Traffic,
    ) -> io::Result<Poll<Result<HttpRequest, String>>> {
        while self.count.is_none() {
            let before = self.partial.len();
            let result = reader
                .by_ref()
                .take(RV_HTTP_MAX_LINE + 1 - before as u64)
                .read_until(b'\n', &mut self.partial);
            traffic.consumed += (self.partial.len() - before) as u128;
            result?;
            let line = match rv_http_line_text(std::mem::take(&mut self.partial)) {
                Ok(Some(line)) => line,
                Ok(None) => {
                    return Ok(Ready(Err(if self.start.is_none() {
                        "http: connection closed before a request"
                    } else {
                        "http: connection closed inside the headers"
                    }
                    .into())))
                }
                Err(e) => return Ok(Ready(Err(e.0))),
            };
            if self.start.is_none() {
                match rv_http_request_line(&line) {
                    Ok(start) => self.start = Some(start),
                    Err(e) => return Ok(Ready(Err(e.0))),
                }
            } else if line.is_empty() {
                match rv_http_body_length(&self.headers) {
                    Ok(count) => self.count = Some(count.unwrap_or(0)),
                    Err(e) => return Ok(Ready(Err(e.0))),
                }
            } else if let Err(e) = rv_http_push_header(&mut self.headers, &line) {
                return Ok(Ready(Err(e.0)));
            }
        }
        let bytes =
            match tcp_poll::read_exact(reader, traffic, &mut self.partial, self.count.unwrap()) {
                Ok(Ready(b)) => b,
                Ok(Pending) => return Ok(Pending),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(Pending),
                Err(e) => return Ok(Ready(Err(net_error("cannot read the body", e)))),
            };
        let (method, path) = self.start.take().unwrap();
        Ok(Ready(
            rv_http_body_text(bytes)
                .map(|body| HttpRequest {
                    method,
                    path,
                    headers: std::mem::take(&mut self.headers),
                    body,
                })
                .map_err(|e| e.0),
        ))
    }
}
