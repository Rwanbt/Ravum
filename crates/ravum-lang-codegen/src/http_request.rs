/// An HTTP/1.1 request read from a connection (`std::http`, RFC-E11-NET-HTTP §4).
pub struct HttpRequest {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

/// STD-17.9 (DEC-1225-2): the longest line `net::read_line` accepts, its
/// `\n` not counted, and the largest count `net::read_exact` reads.
pub const RV_NET_MAX_READ: usize = 16 * 1024 * 1024;
pub const RV_NET_LINE_TOO_LONG: &str = "net: line longer than 16777216 bytes";
pub const RV_NET_COUNT_TOO_LARGE: &str = "net: read count larger than 16777216 bytes";

const RV_HTTP_MAX_LINE: u64 = 8 * 1024;
const RV_HTTP_MAX_HEADERS: usize = 100;
const RV_HTTP_MAX_BODY: usize = 16 * 1024 * 1024;

/// One CRLF- or LF-terminated line of at most `RV_HTTP_MAX_LINE` bytes.
fn rv_http_line<R: std::io::BufRead>(reader: &mut R) -> Result<Option<String>, Error> {
    use std::io::{BufRead, Read};
    let mut bytes = Vec::new();
    match reader.by_ref().take(RV_HTTP_MAX_LINE + 1).read_until(b'\n', &mut bytes) {
        Ok(0) => return Ok(None),
        Ok(_) => {}
        Err(error) => return Err(rv_net_error("cannot read from the connection", error)),
    }
    rv_http_line_text(bytes)
}

fn rv_http_line_text(mut bytes: Vec<u8>) -> Result<Option<String>, Error> {
    if bytes.is_empty() {
        return Ok(None);
    }
    if bytes.last() != Some(&b'\n') {
        return Err(Error::new("http: line too long or truncated"));
    }
    bytes.pop();
    if bytes.last() == Some(&b'\r') {
        bytes.pop();
    }
    match String::from_utf8(bytes) {
        Ok(line) => Ok(Some(line)),
        Err(_) => Err(Error::new("http: header bytes are not valid UTF-8")),
    }
}

/// Header lines up to the blank line; names are kept as received.
fn rv_http_headers<R: std::io::BufRead>(reader: &mut R) -> Result<Vec<(String, String)>, Error> {
    let mut headers = Vec::new();
    loop {
        let line = match rv_http_line(reader)? {
            Some(line) => line,
            None => return Err(Error::new("http: connection closed inside the headers")),
        };
        if line.is_empty() {
            return Ok(headers);
        }
        rv_http_push_header(&mut headers, &line)?;
    }
}

fn rv_http_push_header(headers: &mut Vec<(String, String)>, line: &str) -> Result<(), Error> {
    if headers.len() == RV_HTTP_MAX_HEADERS {
        return Err(Error::new("http: too many headers"));
    }
    let (name, value) = line.split_once(':').ok_or_else(|| Error::new("http: malformed header line"))?;
    headers.push((name.trim().to_string(), value.trim().to_string()));
    Ok(())
}

fn rv_http_find(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.clone())
}

/// The body announced by `Content-Length` (0 when absent), or `until_eof`.
fn rv_http_read_body<R: std::io::BufRead>(
    reader: &mut R,
    headers: &[(String, String)],
    until_eof: bool,
) -> Result<String, Error> {
    use std::io::Read;
    let mut bytes = Vec::new();
    match rv_http_body_length(headers)? {
        Some(length) => {
            bytes.resize(length, 0);
            if let Err(error) = reader.read_exact(&mut bytes) {
                return Err(rv_net_error("cannot read the body", error));
            }
        }
        None if until_eof => {
            if let Err(error) = reader
                .by_ref()
                .take(RV_HTTP_MAX_BODY as u64 + 1)
                .read_to_end(&mut bytes)
            {
                return Err(rv_net_error("cannot read the body", error));
            }
            if bytes.len() > RV_HTTP_MAX_BODY {
                return Err(Error::new("http: body too large"));
            }
        }
        None => {}
    }
    rv_http_body_text(bytes)
}

fn rv_http_body_length(headers: &[(String, String)]) -> Result<Option<usize>, Error> {
    if rv_http_find(headers, "transfer-encoding").is_some() {
        return Err(Error::new("http: Transfer-Encoding is not supported"));
    }
    let mut lengths = headers.iter().filter(|(key, _)| key.eq_ignore_ascii_case("content-length"));
    let Some((_, text)) = lengths.next() else { return Ok(None); };
    if lengths.next().is_some() {
        return Err(Error::new("http: duplicate Content-Length"));
    }
    let length = text.parse::<usize>().map_err(|_| Error::new("http: invalid Content-Length"))?;
    if length > RV_HTTP_MAX_BODY {
        return Err(Error::new("http: body too large"));
    }
    Ok(Some(length))
}

fn rv_http_body_text(bytes: Vec<u8>) -> Result<String, Error> {
    match String::from_utf8(bytes) {
        Ok(body) => Ok(body),
        Err(_) => Err(Error::new("http: body is not valid UTF-8")),
    }
}

/// STD-19.2/19.3: one request from any buffered reader (the socket, or the
/// bytes gathered by `read_request_async`): same parser, same limits.
fn rv_http_parse_request<R: std::io::BufRead>(reader: &mut R) -> Result<HttpRequest, Error> {
    let line = match rv_http_line(reader)? {
        Some(line) => line,
        None => return Err(Error::new("http: connection closed before a request")),
    };
    let (method, path) = rv_http_request_line(&line)?;
    let headers = rv_http_headers(&mut *reader)?;
    let body = rv_http_read_body(&mut *reader, &headers, false)?;
    Ok(HttpRequest { method, path, headers, body })
}

fn rv_http_request_line(line: &str) -> Result<(String, String), Error> {
    let mut parts = line.split(' ');
    let (method, path, version) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(m), Some(p), Some(v), None) if !m.is_empty() && p.starts_with('/') => (m, p, v),
        _ => return Err(Error::new("http: malformed request line")),
    };
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(Error::new("http: unsupported HTTP version"));
    }
    Ok((method.to_string(), path.to_string()))
}

pub fn rv_http_method(request: &HttpRequest) -> String {
    request.method.clone()
}

pub fn rv_http_path(request: &HttpRequest) -> String {
    request.path.clone()
}

pub fn rv_http_header(request: &HttpRequest, name: &str) -> Option<String> {
    rv_http_find(&request.headers, name)
}

pub fn rv_http_body(request: &HttpRequest) -> String {
    request.body.clone()
}

fn rv_http_reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        500 => "Internal Server Error",
        _ => "Status",
    }
}

/// STD-19.5: the whole response, or `Err` for a bad status/content type.
fn rv_http_response_text(status: u16, content_type: &str, body: &str) -> Result<String, Error> {
    if !(100..=999).contains(&status) || content_type.contains(['\r', '\n']) {
        return Err(Error::new("http: invalid status or content type"));
    }
    Ok(format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        status,
        rv_http_reason(status),
        content_type,
        body.len(),
        body
    ))
}

/// An HTTP/1.1 response received by `http::get` / `http::post`.
pub struct HttpResponse {
    status: u16,
    body: String,
}

fn rv_http_send(
    url: &str,
    method: &str,
    content_type: &str,
    body: &str,
    connect: impl FnOnce(&str) -> Result<TcpStream, Error>,
) -> Result<HttpResponse, Error> {
    // A control character would end the request line or a header early.
    if url.chars().any(char::is_control) {
        return Err(Error::new("http: invalid URL or content type"));
    }
    if url.starts_with("https://") {
        return Err(Error::new("http: https is not supported (no TLS in Core 1.0)"));
    }
    let rest = match url.strip_prefix("http://") {
        Some(rest) => rest,
        None => return Err(Error::new("http: the URL must start with http://")),
    };
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || content_type.contains(['\r', '\n']) {
        return Err(Error::new("http: invalid URL or content type"));
    }
    let address = if authority.contains(':') {
        authority.to_string()
    } else {
        format!("{}:80", authority)
    };
    // STD-19.9: one bound for the connection, the request and the response.
    let end = std::time::Instant::now() + RV_HTTP_TIMEOUT;
    let mut stream = connect(&address)?;
    rv_reader(&stream).get_mut().set_cap(end);
    let request = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        method,
        path,
        authority,
        content_type,
        body.len(),
        body
    );
    rv_net_write_str_real(&mut stream, &request)?;
    let mut reader = rv_reader(&stream);
    let line = match rv_http_line(&mut *reader)? {
        Some(line) => line,
        None => return Err(Error::new("http: connection closed before a response")),
    };
    let status: u16 = match line.split(' ').nth(1).map(|code| code.parse()) {
        Some(Ok(status)) if line.starts_with("HTTP/1.") => status,
        _ => return Err(Error::new("http: malformed status line")),
    };
    let headers = rv_http_headers(&mut *reader)?;
    let body = rv_http_read_body(&mut *reader, &headers, true)?;
    Ok(HttpResponse { status, body })
}

pub fn rv_http_status(response: &HttpResponse) -> u16 {
    response.status
}

pub fn rv_http_response_body(response: &HttpResponse) -> String {
    response.body.clone()
}
