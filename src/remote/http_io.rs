//! Bounded HTTP/1.1 header/body reader and security response headers.

use std::io::{BufRead, BufReader, Read};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use super::{bad_req, HttpRequest, HttpResponse, MAX_BODY_BYTES, MAX_UPLOAD_BYTES};

const MAX_HEADERS: usize = 48;
const MAX_HEADER_LINE: usize = 8 * 1024;
const MAX_REQUEST_LINE: usize = 64 * 1024;

fn read_line_capped<R: BufRead>(reader: &mut R, out: &mut String, max: usize) -> std::io::Result<usize> {
    reader.take(max as u64).read_line(out)
}

fn parse_request_line(line: &str) -> Result<(String, String, String), HttpResponse> {
    let mut parts = line.trim().split_whitespace();
    let method = parts.next().ok_or_else(|| bad_req("missing method"))?;
    let target = parts.next().ok_or_else(|| bad_req("missing target"))?;
    if parts.next().is_some_and(|v| !v.starts_with("HTTP/1.")) {
        return Err(bad_req("unsupported http version"));
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    Ok((method.to_ascii_uppercase(), path.to_owned(), query.to_owned()))
}

fn read_one_header<R: BufRead>(reader: &mut R) -> Result<Option<(String, String)>, HttpResponse> {
    let mut line = String::new();
    let n = read_line_capped(reader, &mut line, MAX_HEADER_LINE).map_err(|_| bad_req("malformed headers"))?;
    if n == 0 { return Ok(None); }
    if !line.ends_with('\n') { return Err(HttpResponse::error(431, "Request Header Fields Too Large", "header line exceeds limit")); }
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() { return Ok(None); }
    Ok(Some(trimmed.split_once(':').map_or_else(|| (String::new(), String::new()), |(k, v)| (k.trim().to_owned(), v.trim().to_owned()))))
}

fn read_headers<R: BufRead>(reader: &mut R) -> Result<Vec<(String, String)>, HttpResponse> {
    let mut headers = Vec::new();
    for _ in 0..MAX_HEADERS {
        let Some((k, v)) = read_one_header(reader)? else { return Ok(headers); };
        if !k.is_empty() { headers.push((k, v)); }
    }
    Err(HttpResponse::error(431, "Request Header Fields Too Large", "too many headers"))
}

fn check_content_length(headers: &[(String, String)]) -> Result<usize, HttpResponse> {
    if headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("transfer-encoding")) {
        return Err(HttpResponse::error(501, "Not Implemented", "transfer-encoding not supported"));
    }
    let mut parsed = None;
    for (_, v) in headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("content-length")) {
        let n = v.trim().parse::<usize>().map_err(|_| bad_req("invalid content-length"))?;
        if parsed.is_some_and(|p| p != n) { return Err(bad_req("conflicting content-length")); }
        parsed = Some(n);
    }
    Ok(parsed.unwrap_or(0))
}

fn read_chunk<R: BufRead>(reader: &mut R, buf: &mut [u8]) -> Result<usize, HttpResponse> {
    loop {
        match reader.read(buf) {
            Ok(n) => return Ok(n),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {
                return Err(HttpResponse::error(408, "Request Timeout", "body read timed out"));
            }
            Err(_) => return Err(bad_req("truncated request body")),
        }
    }
}

fn read_body_deadline<R: BufRead>(reader: &mut R, len: usize) -> Result<Vec<u8>, HttpResponse> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let (mut body, mut buf) = (Vec::with_capacity(len.min(64 * 1024)), [0u8; 16 * 1024]);
    while body.len() < len {
        if Instant::now() > deadline { return Err(HttpResponse::error(408, "Request Timeout", "body read timed out")); }
        let want = (len - body.len()).min(16 * 1024);
        let n = read_chunk(reader, &mut buf[..want])?;
        if n == 0 { return Err(bad_req("truncated request body")); }
        body.extend_from_slice(&buf[..n]);
    }
    Ok(body)
}

fn read_request_head<R: BufRead>(reader: &mut R) -> Result<HttpRequest, HttpResponse> {
    let mut req_line = String::new();
    let n = read_line_capped(reader, &mut req_line, MAX_REQUEST_LINE).map_err(|_| bad_req("read error"))?;
    if n == 0 { return Err(bad_req("empty request")); }
    if !req_line.ends_with('\n') { return Err(HttpResponse::error(414, "URI Too Long", "request line exceeds limit")); }
    let (method, path, query) = parse_request_line(&req_line)?;
    Ok(HttpRequest { method, path, query, headers: read_headers(reader)?, body: Vec::new() })
}

pub fn read_http_request_guarded<F>(stream: &TcpStream, allow_large: F) -> Result<HttpRequest, HttpResponse>
where
    F: FnOnce(&HttpRequest) -> Result<(), HttpResponse>,
{
    let mut reader = BufReader::new(stream);
    let head = read_request_head(&mut reader)?;
    let is_upload = head.method == "POST" && head.path.starts_with("/api/v2/panes/") && head.path.ends_with("/upload");
    if is_upload {
        allow_large(&head)?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    }
    let len = check_content_length(&head.headers)?;
    if len > if is_upload { MAX_UPLOAD_BYTES } else { MAX_BODY_BYTES } {
        return Err(HttpResponse::error(413, "Payload Too Large", "request body exceeds limit"));
    }
    Ok(HttpRequest { body: read_body_deadline(&mut reader, len)?, ..head })
}
