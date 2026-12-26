// SPDX-License-Identifier: GPL-3.0-or-later
//! The small HTTP/1.1 server side that `sim-bridge` and `serve` share: one request per
//! connection, size limits, and JSON answers.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use lunarschem_mcp::control::constant_time_eq;
use lunarschem_sim::{MAX_DECK_BYTES, MAX_EXTRA_FILE_BYTES};
use serde_json::Value;

const MAX_HTTP_HEADER_BYTES: usize = 32 * 1024;
/// A mixed run carries its deck, model files and the blocks' sources. JSON writes line ends and
/// quotes as two bytes, so the files get a quarter more than their own limit.
const MAX_BRIDGE_BODY_BYTES: usize = MAX_DECK_BYTES
    + MAX_EXTRA_FILE_BYTES
    + MAX_EXTRA_FILE_BYTES / 4
    + crate::sim_bridge_hdl::MAX_HDL_BODY_BYTES
    + 64 * 1024;
pub(crate) const HTTP_IO_TIMEOUT: Duration = Duration::from_secs(10);

/// Status, reason and message of a refused request.
pub(crate) type HttpRefusal = (u16, &'static str, String);

#[derive(Debug, Default)]
pub(crate) struct ParsedHttpRequest {
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) host: Option<String>,
    pub(crate) origin: Option<String>,
    pub(crate) authorization: Option<String>,
    pub(crate) if_none_match: Option<String>,
    pub(crate) accepts_gzip: bool,
    pub(crate) accepts_brotli: bool,
    pub(crate) body: Vec<u8>,
}

/// Whether an `Accept-Encoding` value takes `coding`; `q=0` says that it does not.
fn accepts(value: &str, coding: &str) -> bool {
    value.split(',').any(|entry| {
        let (name, weight) = entry.split_once(';').unwrap_or((entry, ""));
        let weight = weight.trim().strip_prefix("q=").map(str::parse::<f32>);
        name.trim().eq_ignore_ascii_case(coding) && !matches!(weight, Some(Ok(0.0)))
    })
}

pub(crate) fn verify_bearer(auth_header: Option<&str>, expected_token: &str) -> bool {
    let Some(raw) = auth_header else {
        return false;
    };
    let trimmed = raw.trim();
    let Some(prefix) = trimmed.get(..7) else {
        return false;
    };
    if !prefix.eq_ignore_ascii_case("bearer ") {
        return false;
    }
    let provided = trimmed.get(7..).unwrap_or("").trim();
    constant_time_eq(provided.as_bytes(), expected_token.as_bytes())
}

/// Read one request. `admit` sees it before its body is read, and can refuse it there.
pub(crate) fn read_http_request(
    stream: &TcpStream,
    admit: impl FnOnce(&ParsedHttpRequest) -> Result<(), HttpRefusal>,
) -> Result<ParsedHttpRequest, HttpRefusal> {
    let mut reader = BufReader::new(stream);
    let mut header_bytes = 0_usize;
    let mut lines: Vec<String> = Vec::new();

    loop {
        let mut line = String::new();
        let mut line_reader = reader.by_ref().take((MAX_HTTP_HEADER_BYTES + 1) as u64);
        let n = line_reader
            .read_line(&mut line)
            .map_err(|e| (400, "Bad Request", format!("read failed: {e}")))?;
        if n == 0 {
            return Err((
                400,
                "Bad Request",
                "unexpected EOF in HTTP headers".to_owned(),
            ));
        }
        header_bytes = header_bytes.saturating_add(n);
        if header_bytes > MAX_HTTP_HEADER_BYTES {
            return Err((
                431,
                "Request Header Fields Too Large",
                "HTTP headers exceed 32 KiB limit".to_owned(),
            ));
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        lines.push(trimmed.to_owned());
    }

    let request_line = lines
        .first()
        .ok_or_else(|| (400, "Bad Request", "missing HTTP request line".to_owned()))?;
    let mut req_parts = request_line.split_ascii_whitespace();
    let method = req_parts
        .next()
        .ok_or_else(|| (400, "Bad Request", "missing HTTP method".to_owned()))?
        .to_ascii_uppercase();
    let raw_target = req_parts
        .next()
        .ok_or_else(|| (400, "Bad Request", "missing HTTP path".to_owned()))?;
    let path = raw_target
        .split('?')
        .next()
        .unwrap_or(raw_target)
        .to_owned();

    let mut request = ParsedHttpRequest {
        method,
        path,
        ..ParsedHttpRequest::default()
    };
    let mut content_length: usize = 0;

    for hdr in lines.iter().skip(1) {
        let Some((name, val)) = hdr.split_once(':') else {
            continue;
        };
        let key = name.trim().to_ascii_lowercase();
        let val = val.trim();
        if key == "origin" {
            request.origin = Some(val.to_owned());
        } else if key == "host" {
            request.host = Some(val.to_owned());
        } else if key == "if-none-match" {
            request.if_none_match = Some(val.to_owned());
        } else if key == "accept-encoding" {
            request.accepts_gzip = accepts(val, "gzip");
            request.accepts_brotli = accepts(val, "br");
        } else if key == "authorization" {
            request.authorization = Some(val.to_owned());
        } else if key == "content-length" {
            content_length = val.parse::<usize>().map_err(|_| {
                (
                    400,
                    "Bad Request",
                    "invalid Content-Length header".to_owned(),
                )
            })?;
        } else if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
            return Err((
                411,
                "Length Required",
                "chunked transfer-encoding is not supported".to_owned(),
            ));
        }
    }

    admit(&request)?;
    if content_length > MAX_BRIDGE_BODY_BYTES {
        return Err((
            413,
            "Payload Too Large",
            format!("request body exceeds {MAX_BRIDGE_BODY_BYTES} bytes"),
        ));
    }

    // Grows with what arrives: a header alone reserves no memory.
    reader
        .take(content_length as u64)
        .read_to_end(&mut request.body)
        .map_err(|e| (400, "Bad Request", format!("incomplete request body: {e}")))?;
    if request.body.len() < content_length {
        return Err((
            400,
            "Bad Request",
            "incomplete request body: the connection closed early".to_owned(),
        ));
    }

    Ok(request)
}

pub(crate) fn write_cors_headers(out: &mut String, allowed_origin: Option<&str>) {
    if let Some(origin) = allowed_origin {
        out.push_str(&format!(
            "Access-Control-Allow-Origin: {origin}\r\n\
             Vary: Origin\r\n\
             Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
             Access-Control-Allow-Headers: Authorization, Content-Type\r\n\
             Access-Control-Max-Age: 600\r\n"
        ));
    }
}

pub(crate) fn write_empty_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    allowed_origin: Option<&str>,
) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Length: 0\r\n\
         Connection: close\r\n"
    );
    write_cors_headers(&mut head, allowed_origin);
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.flush()
}

pub(crate) fn write_json_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    allowed_origin: Option<&str>,
    body: &Value,
) -> io::Result<()> {
    let json_bytes = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n",
        json_bytes.len()
    );
    write_cors_headers(&mut head, allowed_origin);
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(&json_bytes)?;
    stream.flush()
}
