/// An HTTP/1.1 request read from a connection (`std::http`, RFC-E11-NET-HTTP §4).
pub struct HttpRequest {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

/// An HTTP/1.1 response received by `http::get` / `http::post`.
pub struct HttpResponse {
    status: u16,
    body: String,
}
