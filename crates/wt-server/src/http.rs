//! A small HTTP/1.1 server: requests from the game, answers from a [`Router`].
//!
//! Only what the game uses is implemented: request line, headers, `Content-Length` or chunked
//! bodies, `Expect: 100-continue`, keep-alive and a body-size cap. A body that is too large is
//! rejected with 413 before it is read.

use std::io::{self, BufRead, BufReader, Read, Write};

use crate::router::Router;
use crate::target::parse_request_target;
use crate::util::parse_pairs;

pub const MAX_HEADER_BYTES: usize = 64 * 1024;
pub const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

/// A connection that can be read and written, plain TCP or TLS.
pub trait Stream: BufRead + Write {}
impl<T: BufRead + Write> Stream for T {}

/// Buffered reads with unbuffered writes, so the parser never loses bytes that belong to the
/// next request and responses still go out while reading.
pub struct BufStream<S> {
    reader: BufReader<S>,
}

impl<S: Read> BufStream<S> {
    pub fn new(inner: S) -> Self {
        Self {
            reader: BufReader::new(inner),
        }
    }
}

impl<S: Read> Read for BufStream<S> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.reader.read(buffer)
    }
}

impl<S: Read> BufRead for BufStream<S> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.reader.fill_buf()
    }

    fn consume(&mut self, amount: usize) {
        self.reader.consume(amount);
    }
}

impl<S: Write> Write for BufStream<S> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.reader.get_mut().write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.reader.get_mut().flush()
    }
}

#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    pub original_host: Option<String>,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub version: String,
}

impl Request {
    /// Header lookup, case-insensitive; names are stored lower-case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(stored, _)| stored.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn query_param(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(stored, _)| stored == name)
            .map(|(_, value)| value.as_str())
    }

    /// The body of an `application/x-www-form-urlencoded` request.
    pub fn form(&self) -> Vec<(String, String)> {
        let is_form = self.header("content-type").is_some_and(|value| {
            value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("application/x-www-form-urlencoded")
        });
        if !is_form {
            return Vec::new();
        }
        parse_pairs(&String::from_utf8_lossy(&self.body))
    }

    fn keep_alive(&self) -> bool {
        let connection = self.header("connection").unwrap_or("").to_ascii_lowercase();
        if self.version.eq_ignore_ascii_case("HTTP/1.0") {
            connection.contains("keep-alive")
        } else {
            !connection.contains("close")
        }
    }
}

#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Close the connection after this answer.
    pub close: bool,
}

impl Response {
    pub fn new(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
            close: false,
        }
    }

    pub fn text(status: u16, text: impl Into<String>) -> Self {
        Self::bytes(
            status,
            "text/plain; charset=utf-8",
            text.into().into_bytes(),
        )
    }

    pub fn json(status: u16, value: &serde_json::Value) -> Self {
        let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
        Self::bytes(status, "application/json; charset=utf-8", body)
    }

    pub fn bytes(status: u16, content_type: &str, body: Vec<u8>) -> Self {
        let mut response = Self::new(status);
        response.set_header("content-type", content_type);
        response.body = body;
        response
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.set_header(name, value);
        self
    }

    pub fn set_header(&mut self, name: &str, value: &str) {
        self.headers
            .retain(|(stored, _)| !stored.eq_ignore_ascii_case(name));
        self.headers.push((name.to_string(), value.to_string()));
    }

    /// Close the connection after this answer.
    pub fn closing(mut self) -> Self {
        self.close = true;
        self
    }
}

/// Read one request; `None` when the client closed the connection cleanly.
pub fn read_request<S: BufRead + Write>(stream: &mut S) -> io::Result<Option<Request>> {
    let Some(request_line) = read_line_limited(stream, MAX_HEADER_BYTES)? else {
        return Ok(None);
    };
    let request_line = request_line.trim_end_matches(['\r', '\n']);
    if request_line.is_empty() {
        return Err(invalid("empty request line"));
    }
    let mut parts = request_line.split_whitespace();
    let (Some(method), Some(target), Some(version)) = (parts.next(), parts.next(), parts.next())
    else {
        return Err(invalid("malformed request line"));
    };
    if parts.next().is_some() {
        return Err(invalid("malformed request line"));
    }

    let mut headers = Vec::new();
    let mut header_bytes = 0;
    loop {
        let Some(line) = read_line_limited(stream, MAX_HEADER_BYTES)? else {
            return Err(invalid("connection ended in the headers"));
        };
        header_bytes += line.len();
        if header_bytes > MAX_HEADER_BYTES {
            return Err(invalid("headers too large"));
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(invalid("malformed header"));
        };
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }

    let header = |name: &str| {
        headers
            .iter()
            .find(|(stored, _)| stored == name)
            .map(|(_, value)| value.as_str())
    };

    if header("expect").is_some_and(|value| value.eq_ignore_ascii_case("100-continue")) {
        stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        stream.flush()?;
    }

    let mut body = Vec::new();
    if header("transfer-encoding")
        .is_some_and(|value| value.to_ascii_lowercase().contains("chunked"))
    {
        read_chunked_body(stream, &mut body)?;
    } else if let Some(length) = header("content-length") {
        let length: usize = length
            .parse()
            .map_err(|_| invalid("malformed content-length"))?;
        if length > MAX_BODY_BYTES {
            return Err(invalid("request body too large"));
        }
        body.resize(length, 0);
        stream.read_exact(&mut body)?;
    }

    let target = parse_request_target(target, header("host"));
    Ok(Some(Request {
        method: method.to_string(),
        original_host: target.original_host,
        path: target.path,
        query: target.query,
        headers,
        body,
        version: version.to_string(),
    }))
}

/// Serve requests until the client closes the connection or asks for it.
pub fn serve_http<S: Stream>(
    stream: &mut S,
    router: &Router,
    log_requests: bool,
) -> io::Result<()> {
    loop {
        let request = match read_request(stream) {
            Ok(Some(request)) => request,
            Ok(None) => return Ok(()),
            Err(error) => {
                let response = Response::text(400, "bad request").closing();
                let _ = write_response(stream, &response, false);
                return Err(error);
            }
        };
        let keep_alive = request.keep_alive();
        let (service, response) = router.route(&request);
        if log_requests {
            let host = request.original_host.as_deref().unwrap_or("-");
            println!(
                "{} {} [{}] -> {} ({})",
                request.method, request.path, host, response.status, service
            );
        }
        let keep_alive = keep_alive && !response.close;
        write_response(stream, &response, keep_alive)?;
        if !keep_alive {
            return Ok(());
        }
    }
}

pub fn write_response<W: Write>(
    writer: &mut W,
    response: &Response,
    keep_alive: bool,
) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\n",
        response.status,
        reason(response.status)
    );
    let has_length = response.headers.iter().any(|(name, _)| {
        name.eq_ignore_ascii_case("content-length")
            || name.eq_ignore_ascii_case("transfer-encoding")
    });
    for (name, value) in &response.headers {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    if !has_length {
        head.push_str(&format!("content-length: {}\r\n", response.body.len()));
    }
    if !keep_alive {
        head.push_str("connection: close\r\n");
    }
    head.push_str("\r\n");
    writer.write_all(head.as_bytes())?;
    writer.write_all(&response.body)?;
    writer.flush()
}

fn read_line_limited<R: BufRead>(reader: &mut R, limit: usize) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    loop {
        let mut byte = [0u8; 1];
        if reader.read(&mut byte)? == 0 {
            if line.is_empty() {
                return Ok(None);
            }
            break;
        }
        line.push(byte[0]);
        if byte[0] == b'\n' {
            break;
        }
        if line.len() > limit {
            return Err(invalid("line too long"));
        }
    }
    String::from_utf8(line)
        .map(Some)
        .map_err(|_| invalid("request is not UTF-8"))
}

fn read_chunked_body<R: BufRead>(reader: &mut R, body: &mut Vec<u8>) -> io::Result<()> {
    loop {
        let Some(line) = read_line_limited(reader, 1024)? else {
            return Err(invalid("connection ended in a chunk header"));
        };
        let size_text = line.trim_end_matches(['\r', '\n']);
        let size_text = size_text.split(';').next().unwrap_or("").trim();
        let size =
            usize::from_str_radix(size_text, 16).map_err(|_| invalid("malformed chunk size"))?;
        if size == 0 {
            // Trailers, ending with an empty line.
            loop {
                let Some(trailer) = read_line_limited(reader, MAX_HEADER_BYTES)? else {
                    return Err(invalid("connection ended in the trailers"));
                };
                if trailer.trim_end_matches(['\r', '\n']).is_empty() {
                    return Ok(());
                }
            }
        }
        if body.len() + size > MAX_BODY_BYTES {
            return Err(invalid("request body too large"));
        }
        let start = body.len();
        body.resize(start + size, 0);
        reader.read_exact(&mut body[start..])?;
        let mut crlf = [0u8; 2];
        reader.read_exact(&mut crlf)?;
        if crlf != *b"\r\n" {
            return Err(invalid("malformed chunk"));
        }
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_all(input: &str) -> Request {
        let mut stream = BufStream::new(io::Cursor::new(input.as_bytes().to_vec()));
        read_request(&mut stream).unwrap().unwrap()
    }

    #[test]
    fn reads_a_get_with_headers_and_query() {
        let request =
            read_all("GET /char?x=1 HTTP/1.1\r\nHost: 127.0.0.1:47115\r\nAction: getInfo\r\n\r\n");
        assert_eq!(request.method, "GET");
        assert_eq!(request.path, "/char");
        assert_eq!(request.query, [("x".to_string(), "1".to_string())]);
        assert_eq!(request.header("action"), Some("getInfo"));
        assert_eq!(request.original_host, None);
        assert!(request.body.is_empty());
    }

    #[test]
    fn reads_a_content_length_body() {
        let request = read_all(
            "POST /login.php HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 11\r\n\r\nlogin=a%3Db",
        );
        assert_eq!(request.body, b"login=a%3Db");
    }

    #[test]
    fn reads_a_chunked_body() {
        let request = read_all(
            "POST /x HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nabcd\r\n3\r\nefg\r\n0\r\n\r\n",
        );
        assert_eq!(request.body, b"abcdefg");
    }

    #[test]
    fn form_bodies_are_decoded() {
        let request = read_all(
            "POST /login.php HTTP/1.1\r\nHost: h\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 12\r\n\r\nlogin=me&v=1",
        );
        assert_eq!(
            request.form(),
            [
                ("login".to_string(), "me".to_string()),
                ("v".to_string(), "1".to_string()),
            ]
        );
    }

    #[test]
    fn a_second_request_is_read_from_the_same_stream() {
        let input = "GET /a HTTP/1.1\r\nHost: h\r\n\r\nGET /b HTTP/1.1\r\nHost: h\r\n\r\n";
        let mut stream = BufStream::new(io::Cursor::new(input.as_bytes().to_vec()));
        assert_eq!(read_request(&mut stream).unwrap().unwrap().path, "/a");
        assert_eq!(read_request(&mut stream).unwrap().unwrap().path, "/b");
        assert!(read_request(&mut stream).unwrap().is_none());
    }

    #[test]
    fn a_response_gets_a_length_and_connection_header() {
        let mut out = Vec::new();
        write_response(&mut out, &Response::text(200, "hi"), false).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(text.contains("content-length: 2\r\n"));
        assert!(text.contains("connection: close\r\n"));
        assert!(text.ends_with("\r\n\r\nhi"));
    }
}
