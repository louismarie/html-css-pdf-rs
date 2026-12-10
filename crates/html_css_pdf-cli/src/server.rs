use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use html_css_pdf_core::{
    apply_gotenberg_markdown_template, encrypt_pdf_document, markdown_to_html,
    merge_and_stamp_pdfs, merge_pdfs_with_encryption, render_html_to_pdf_with_cache,
    split_pdf_with_encryption, wrap_markdown_html_document, BatesOptions, BatesPosition,
    FacturXConfig, FacturXProfile, FileAccess, FontCache, PdfEncryption, PdfSealOptions,
    PdfStampOptions, RenderOptions, WatermarkOptions,
};

/// Maximum accepted HTTP request body size (64 MiB).
const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;
/// Maximum HTTP header block size (64 KiB).
const MAX_HEADER_BYTES: usize = 64 * 1024;

/// Running HTTP server handle supporting graceful shutdown (used by CLI and tests).
pub struct ServerHandle {
    addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}

impl ServerHandle {
    /// Local address the server is bound to (useful when binding to port `0`).
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Block until the server exits (used by `html-css-pdf-rs serve`).
    pub fn wait(mut self) {
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }

    /// Signal the accept loop to stop and wait for the listener thread to exit.
    #[cfg(test)]
    pub fn stop(mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        if let Some(j) = self.join.take() {
            self.shutdown.store(true, Ordering::SeqCst);
            let _ = TcpStream::connect(self.addr);
            let _ = j.join();
        }
    }
}

/// Start the Gotenberg-compatible pure-Rust HTTP microservice bound to `bind_addr`.
pub fn start_server(bind_addr: &str, cache: Arc<FontCache>) -> io::Result<ServerHandle> {
    let listener = TcpListener::bind(bind_addr)?;
    let addr = listener.local_addr()?;
    let shutdown = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&shutdown);

    let join = thread::spawn(move || {
        for incoming in listener.incoming() {
            if stop_flag.load(Ordering::SeqCst) {
                break;
            }
            match incoming {
                Ok(stream) => {
                    let c = Arc::clone(&cache);
                    thread::spawn(move || {
                        let _ = handle_connection(stream, &c);
                    });
                }
                Err(_) => {
                    if stop_flag.load(Ordering::SeqCst) {
                        break;
                    }
                }
            }
        }
    });

    Ok(ServerHandle {
        addr,
        shutdown,
        join: Some(join),
    })
}

struct HttpRequest {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

fn read_request(stream: &TcpStream) -> Result<HttpRequest, (&'static str, String)> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let mut reader = BufReader::new(stream);

    // Read request line.
    let mut req_line = String::new();
    let n = reader
        .read_line(&mut req_line)
        .map_err(|e| ("400 Bad Request", format!("read request line failed: {e}")))?;
    if n == 0 {
        return Err(("400 Bad Request", "empty request".to_string()));
    }
    let mut parts = req_line.split_whitespace();
    let method = parts
        .next()
        .ok_or(("400 Bad Request", "missing HTTP method".to_string()))?
        .to_ascii_uppercase();
    let target = parts
        .next()
        .ok_or(("400 Bad Request", "missing HTTP path".to_string()))?;
    let path = target.split('?').next().unwrap_or(target).to_string();

    // Read headers.
    let mut headers = BTreeMap::new();
    let mut total_hdr = req_line.len();
    loop {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|e| ("400 Bad Request", format!("read header failed: {e}")))?;
        if read == 0 {
            break;
        }
        total_hdr += read;
        if total_hdr > MAX_HEADER_BYTES {
            return Err((
                "431 Request Header Fields Too Large",
                "headers too large".to_string(),
            ));
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    // Validate Content-Length before honoring `Expect: 100-continue` so oversized bodies
    // are rejected with 413 immediately without asking the client to upload them.
    let is_chunked = headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    let parsed_cl = if !is_chunked {
        if let Some(cl_str) = headers.get("content-length") {
            let cl: usize = cl_str
                .parse()
                .map_err(|_| ("400 Bad Request", "invalid Content-Length".to_string()))?;
            if cl > MAX_BODY_BYTES {
                return Err((
                    "413 Payload Too Large",
                    "body exceeds 64 MiB limit".to_string(),
                ));
            }
            Some(cl)
        } else {
            None
        }
    } else {
        None
    };

    // Honor `Expect: 100-continue` (sent by curl on multipart uploads > 1 KB).
    if headers
        .get("expect")
        .is_some_and(|v| v.to_ascii_lowercase().contains("100-continue"))
    {
        let mut w = stream;
        let _ = w.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        let _ = w.flush();
    }

    // Read body (either chunked or Content-Length).
    let mut body = Vec::new();
    if is_chunked {
        loop {
            let mut size_line = String::new();
            let r = reader
                .read_line(&mut size_line)
                .map_err(|e| ("400 Bad Request", format!("chunked read failed: {e}")))?;
            if r == 0 {
                break;
            }
            let size_hex = size_line.split(';').next().unwrap_or("").trim();
            if size_hex.is_empty() || !size_hex.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(("400 Bad Request", "invalid chunk size".to_string()));
            }
            let chunk_len = match usize::from_str_radix(size_hex, 16) {
                Ok(n) => n,
                Err(_) => {
                    return Err((
                        "413 Payload Too Large",
                        "body exceeds 64 MiB limit".to_string(),
                    ))
                }
            };
            if chunk_len == 0 {
                // Consume trailing CRLF
                let mut trailer = String::new();
                let _ = reader.read_line(&mut trailer);
                break;
            }
            if body.len().saturating_add(chunk_len) > MAX_BODY_BYTES {
                return Err((
                    "413 Payload Too Large",
                    "body exceeds 64 MiB limit".to_string(),
                ));
            }
            let start = body.len();
            body.resize(start + chunk_len, 0);
            reader
                .read_exact(&mut body[start..start + chunk_len])
                .map_err(|e| ("400 Bad Request", format!("truncated chunk: {e}")))?;
            let mut crlf = [0u8; 2];
            let _ = reader.read_exact(&mut crlf);
        }
    } else if let Some(cl) = parsed_cl {
        body.resize(cl, 0);
        reader
            .read_exact(&mut body)
            .map_err(|e| ("400 Bad Request", format!("truncated body: {e}")))?;
    }

    Ok(HttpRequest {
        method,
        path,
        headers,
        body,
    })
}

fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    extra_headers: &[(&str, String)],
    body: &[u8],
) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn write_json_error(stream: &mut TcpStream, status: &str, msg: &str) -> io::Result<()> {
    let payload = serde_json::json!({ "error": msg }).to_string();
    write_response(stream, status, "application/json", &[], payload.as_bytes())
}

fn handle_connection(mut stream: TcpStream, cache: &FontCache) -> io::Result<()> {
    let _ = stream.set_nodelay(true);
    let req = match read_request(&stream) {
        Ok(r) => r,
        Err((status, msg)) => return write_json_error(&mut stream, status, &msg),
    };

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/health") => write_response(
            &mut stream,
            "200 OK",
            "application/json",
            &[],
            br#"{"status":"up"}"#,
        ),
        ("POST", "/render") => {
            let html = match std::str::from_utf8(&req.body) {
                Ok(s) => s,
                Err(_) => {
                    return write_json_error(
                        &mut stream,
                        "400 Bad Request",
                        "request body must be valid UTF-8 HTML",
                    )
                }
            };
            let opts = RenderOptions {
                file_access: FileAccess::Deny,
                base_dir: None,
                ..RenderOptions::default()
            };
            let t0 = Instant::now();
            match render_html_to_pdf_with_cache(html, &opts, cache) {
                Ok(art) => {
                    let ms = format!("{:.3}", t0.elapsed().as_secs_f64() * 1000.0);
                    write_response(
                        &mut stream,
                        "200 OK",
                        "application/pdf",
                        &[
                            ("X-Render-Time-Ms", ms),
                            ("X-Page-Count", art.page_count.to_string()),
                        ],
                        &art.bytes,
                    )
                }
                Err(e) => write_json_error(&mut stream, "400 Bad Request", &e.to_string()),
            }
        }
        ("POST", "/forms/chromium/convert/html") => handle_gotenberg_html(&mut stream, &req, cache),
        ("POST", "/forms/chromium/convert/markdown") => {
            handle_gotenberg_markdown(&mut stream, &req, cache)
        }
        ("POST", "/forms/pdfengines/merge") => handle_gotenberg_merge(&mut stream, &req),
        ("POST", "/forms/pdfengines/split") => handle_gotenberg_split(&mut stream, &req),
        ("POST", "/forms/pdfengines/encrypt") => handle_gotenberg_encrypt(&mut stream, &req),
        ("POST", "/forms/pdfengines/stamp") => handle_gotenberg_stamp(&mut stream, &req, cache),
        _ => write_json_error(&mut stream, "404 Not Found", "route not found"),
    }
}

/// Extract the `boundary=...` parameter from a `multipart/form-data` Content-Type header.
fn extract_boundary(content_type: &str) -> Option<String> {
    let mut parts = content_type.split(';');
    let media_type = parts.next()?.trim().to_ascii_lowercase();
    if media_type != "multipart/form-data" {
        return None;
    }
    for part in parts {
        let p = part.trim();
        let low = p.to_ascii_lowercase();
        if let Some(rest) = low.strip_prefix("boundary=") {
            let orig_val = p.get(p.len().saturating_sub(rest.len())..).unwrap_or("");
            let cleaned = orig_val.trim().trim_matches('"').trim();
            if !cleaned.is_empty() {
                return Some(cleaned.to_string());
            }
        }
    }
    None
}

/// Normalize an uploaded multipart asset filename to a safe relative key (no traversal).
fn sanitize_asset_filename(raw: &str) -> Option<String> {
    let mut segs: Vec<&str> = Vec::new();
    for seg in raw.split(['/', '\\']) {
        match seg {
            "" | "." | ".." => {}
            s if s.contains('\0') => return None,
            s => segs.push(s),
        }
    }
    if segs.is_empty() {
        None
    } else {
        Some(segs.join("/"))
    }
}

struct MultipartPart {
    name: String,
    filename: Option<String>,
    body: Vec<u8>,
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_disposition_param(disp: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    for seg in disp.split(';') {
        let s = seg.trim();
        if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(&prefix) {
            let val = s[prefix.len()..].trim().trim_matches('"');
            return Some(val.to_string());
        }
    }
    None
}

fn parse_multipart(body: &[u8], boundary: &str) -> Result<Vec<MultipartPart>, &'static str> {
    let delim = format!("--{boundary}");
    let delim_bytes = delim.as_bytes();
    let mut parts = Vec::new();
    let Some(first) = find_bytes(body, delim_bytes) else {
        return Err("malformed multipart/form-data: missing opening boundary");
    };
    let mut cursor = first + delim_bytes.len();
    let mut saw_closing = false;

    while cursor < body.len() {
        // Closing delimiter `--`
        if body.get(cursor..cursor + 2) == Some(b"--") {
            saw_closing = true;
            break;
        }
        // Require CRLF or LF immediately after boundary line
        if body.get(cursor..cursor + 2) == Some(b"\r\n") {
            cursor += 2;
        } else if body.get(cursor) == Some(&b'\n') {
            cursor += 1;
        } else {
            return Err("malformed multipart/form-data: invalid boundary line ending");
        }

        let rest = &body[cursor..];
        let Some(next_pos) = find_bytes(rest, delim_bytes) else {
            return Err("malformed multipart/form-data: missing closing boundary");
        };
        let chunk = &rest[..next_pos];

        // Split part headers and payload at `\r\n\r\n` or `\n\n`
        let (hdr_bytes, mut payload) = if let Some(p) = find_bytes(chunk, b"\r\n\r\n") {
            (&chunk[..p], &chunk[p + 4..])
        } else if let Some(p) = find_bytes(chunk, b"\n\n") {
            (&chunk[..p], &chunk[p + 2..])
        } else {
            return Err("malformed multipart/form-data: missing part header separator");
        };

        // Strip single trailing CRLF / LF belonging to next boundary line
        if payload.ends_with(b"\r\n") {
            payload = &payload[..payload.len() - 2];
        } else if payload.ends_with(b"\n") {
            payload = &payload[..payload.len() - 1];
        }

        let hdr_str = String::from_utf8_lossy(hdr_bytes);
        let mut name = String::new();
        let mut filename = None;
        for line in hdr_str.lines() {
            if let Some((k, v)) = line.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-disposition") {
                    if let Some(n) = parse_disposition_param(v, "name") {
                        name = n;
                    }
                    filename = parse_disposition_param(v, "filename");
                }
            }
        }
        parts.push(MultipartPart {
            name,
            filename,
            body: payload.to_vec(),
        });

        cursor += next_pos + delim_bytes.len();
    }

    if !saw_closing {
        return Err("malformed multipart/form-data: missing closing boundary");
    }

    Ok(parts)
}

fn parse_gotenberg_length_pt(raw: &str, min_pt: f64) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(inches) = s.parse::<f64>() {
        if inches.is_finite() {
            let pt = inches * 72.0;
            if pt >= min_pt {
                return Some(pt);
            }
        }
        return None;
    }
    RenderOptions::parse_margin_pt(s)
        .ok()
        .filter(|&pt| pt.is_finite() && pt >= min_pt)
}

fn parse_gotenberg_bool(val: &str) -> bool {
    val.eq_ignore_ascii_case("true") || val == "1"
}

fn handle_gotenberg_merge(stream: &mut TcpStream, req: &HttpRequest) -> io::Result<()> {
    let ct = req
        .headers
        .get("content-type")
        .map(String::as_str)
        .unwrap_or("");
    let Some(boundary) = extract_boundary(ct) else {
        return write_json_error(
            stream,
            "400 Bad Request",
            "expected multipart/form-data Content-Type with boundary",
        );
    };

    let parts = match parse_multipart(&req.body, &boundary) {
        Ok(p) => p,
        Err(msg) => return write_json_error(stream, "400 Bad Request", msg),
    };

    // Gotenberg `/forms/pdfengines/merge` merges uploaded PDF files sorted lexicographically
    // by filename (preserving upload order on ties). Never accesses local filesystem.
    let mut pdf_parts: Vec<(String, usize, Vec<u8>)> = Vec::new();
    let mut user_password: Option<String> = None;
    let mut owner_password: Option<String> = None;
    let mut no_print = false;
    let mut no_copy = false;
    for (idx, part) in parts.into_iter().enumerate() {
        let is_file_part = part.filename.is_some() || part.name == "files";
        if !is_file_part {
            let val = String::from_utf8_lossy(&part.body).trim().to_string();
            match part.name.as_str() {
                "userPassword" if !val.is_empty() => user_password = Some(val),
                "ownerPassword" if !val.is_empty() => owner_password = Some(val),
                "noPrint" => no_print = parse_gotenberg_bool(&val),
                "noCopy" => no_copy = parse_gotenberg_bool(&val),
                _ => {}
            }
            continue;
        }
        if part.body.is_empty() {
            continue;
        }
        let sort_key = part
            .filename
            .as_deref()
            .and_then(sanitize_asset_filename)
            .unwrap_or_else(|| format!("file_{idx:04}.pdf"));
        pdf_parts.push((sort_key, idx, part.body));
    }

    if pdf_parts.is_empty() {
        return write_json_error(
            stream,
            "400 Bad Request",
            "multipart payload missing PDF files to merge",
        );
    }

    pdf_parts.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let slices: Vec<&[u8]> = pdf_parts.iter().map(|p| p.2.as_slice()).collect();
    let enc = if user_password.is_some() || owner_password.is_some() || no_print || no_copy {
        Some(PdfEncryption {
            user_password: user_password.unwrap_or_default(),
            owner_password,
            allow_print: !no_print,
            allow_copy: !no_copy,
        })
    } else {
        None
    };

    let t0 = Instant::now();
    match merge_pdfs_with_encryption(&slices, enc.as_ref()) {
        Ok(art) => {
            let ms = format!("{:.3}", t0.elapsed().as_secs_f64() * 1000.0);
            write_response(
                stream,
                "200 OK",
                "application/pdf",
                &[
                    ("X-Render-Time-Ms", ms),
                    ("X-Page-Count", art.page_count.to_string()),
                ],
                &art.bytes,
            )
        }
        Err(e) => write_json_error(stream, "400 Bad Request", &e.to_string()),
    }
}

fn handle_gotenberg_split(stream: &mut TcpStream, req: &HttpRequest) -> io::Result<()> {
    let ct = req
        .headers
        .get("content-type")
        .map(String::as_str)
        .unwrap_or("");
    let Some(boundary) = extract_boundary(ct) else {
        return write_json_error(
            stream,
            "400 Bad Request",
            "expected multipart/form-data Content-Type with boundary",
        );
    };

    let parts = match parse_multipart(&req.body, &boundary) {
        Ok(p) => p,
        Err(msg) => return write_json_error(stream, "400 Bad Request", msg),
    };

    let mut pdf_bytes: Option<Vec<u8>> = None;
    let mut ranges: Option<String> = None;
    let mut split_mode: Option<String> = None;
    let mut user_password: Option<String> = None;
    let mut owner_password: Option<String> = None;
    let mut no_print = false;
    let mut no_copy = false;

    for part in parts {
        let is_file_part = part.filename.is_some() || part.name == "files";
        if is_file_part {
            if !part.body.is_empty() && pdf_bytes.is_none() {
                pdf_bytes = Some(part.body);
            }
            continue;
        }
        let val = String::from_utf8_lossy(&part.body).trim().to_string();
        match part.name.as_str() {
            "ranges" | "splitSpan" if !val.is_empty() => ranges = Some(val),
            "splitMode" if !val.is_empty() => split_mode = Some(val.to_ascii_lowercase()),
            "userPassword" if !val.is_empty() => user_password = Some(val),
            "ownerPassword" if !val.is_empty() => owner_password = Some(val),
            "noPrint" => no_print = parse_gotenberg_bool(&val),
            "noCopy" => no_copy = parse_gotenberg_bool(&val),
            _ => {}
        }
    }

    let Some(pdf_bytes) = pdf_bytes else {
        return write_json_error(
            stream,
            "400 Bad Request",
            "multipart payload missing PDF file to split",
        );
    };
    let Some(span) = ranges else {
        return write_json_error(
            stream,
            "400 Bad Request",
            "missing 'ranges' or 'splitSpan' form field",
        );
    };

    let effective_ranges = if split_mode.as_deref() == Some("intervals") {
        // In intervals mode with a numeric span N, extract the first N pages as a single PDF
        // when returning application/pdf directly.
        match span.parse::<usize>() {
            Ok(n) if n >= 1 => format!("1-{n}"),
            _ => {
                return write_json_error(
                    stream,
                    "400 Bad Request",
                    "invalid numeric 'splitSpan' for splitMode=intervals",
                );
            }
        }
    } else {
        span
    };

    let enc = if user_password.is_some() || owner_password.is_some() || no_print || no_copy {
        Some(PdfEncryption {
            user_password: user_password.unwrap_or_default(),
            owner_password,
            allow_print: !no_print,
            allow_copy: !no_copy,
        })
    } else {
        None
    };

    let t0 = Instant::now();
    match split_pdf_with_encryption(&pdf_bytes, &effective_ranges, enc.as_ref()) {
        Ok(art) => {
            let ms = format!("{:.3}", t0.elapsed().as_secs_f64() * 1000.0);
            write_response(
                stream,
                "200 OK",
                "application/pdf",
                &[
                    (
                        "Content-Disposition",
                        "inline; filename=\"split.pdf\"".to_string(),
                    ),
                    ("X-Render-Time-Ms", ms),
                    ("X-Page-Count", art.page_count.to_string()),
                ],
                &art.bytes,
            )
        }
        Err(e) => write_json_error(stream, "400 Bad Request", &e.to_string()),
    }
}

fn handle_gotenberg_encrypt(stream: &mut TcpStream, req: &HttpRequest) -> io::Result<()> {
    let ct = req
        .headers
        .get("content-type")
        .map(String::as_str)
        .unwrap_or("");
    let Some(boundary) = extract_boundary(ct) else {
        return write_json_error(
            stream,
            "400 Bad Request",
            "expected multipart/form-data Content-Type with boundary",
        );
    };

    let parts = match parse_multipart(&req.body, &boundary) {
        Ok(p) => p,
        Err(msg) => return write_json_error(stream, "400 Bad Request", msg),
    };

    let mut pdf_bytes: Option<Vec<u8>> = None;
    let mut user_password: Option<String> = None;
    let mut owner_password: Option<String> = None;
    let mut no_print = false;
    let mut no_copy = false;

    for part in parts {
        let is_file_part = part.filename.is_some() || part.name == "files";
        if is_file_part {
            if !part.body.is_empty() && pdf_bytes.is_none() {
                pdf_bytes = Some(part.body);
            }
            continue;
        }
        let val = String::from_utf8_lossy(&part.body).trim().to_string();
        match part.name.as_str() {
            "userPassword" | "pdfPassword" if !val.is_empty() => user_password = Some(val),
            "ownerPassword" if !val.is_empty() => owner_password = Some(val),
            "noPrint" => no_print = parse_gotenberg_bool(&val),
            "noCopy" => no_copy = parse_gotenberg_bool(&val),
            "allowPrint" => no_print = !parse_gotenberg_bool(&val),
            "allowCopy" => no_copy = !parse_gotenberg_bool(&val),
            _ => {}
        }
    }

    let Some(pdf_bytes) = pdf_bytes else {
        return write_json_error(
            stream,
            "400 Bad Request",
            "multipart payload missing PDF file to encrypt",
        );
    };
    if user_password.is_none() && owner_password.is_none() && !no_print && !no_copy {
        return write_json_error(
            stream,
            "400 Bad Request",
            "encrypt requires at least one of userPassword, ownerPassword, noPrint, or noCopy",
        );
    }

    let enc = PdfEncryption {
        user_password: user_password.unwrap_or_default(),
        owner_password,
        allow_print: !no_print,
        allow_copy: !no_copy,
    };

    let t0 = Instant::now();
    match encrypt_pdf_document(&pdf_bytes, &enc) {
        Ok(art) => {
            let ms = format!("{:.3}", t0.elapsed().as_secs_f64() * 1000.0);
            write_response(
                stream,
                "200 OK",
                "application/pdf",
                &[
                    (
                        "Content-Disposition",
                        "inline; filename=\"encrypted.pdf\"".to_string(),
                    ),
                    ("X-Render-Time-Ms", ms),
                    ("X-Page-Count", art.page_count.to_string()),
                ],
                &art.bytes,
            )
        }
        Err(e) => write_json_error(stream, "400 Bad Request", &e.to_string()),
    }
}

fn handle_gotenberg_stamp(
    stream: &mut TcpStream,
    req: &HttpRequest,
    cache: &FontCache,
) -> io::Result<()> {
    let ct = req
        .headers
        .get("content-type")
        .map(String::as_str)
        .unwrap_or("");
    let Some(boundary) = extract_boundary(ct) else {
        return write_json_error(
            stream,
            "400 Bad Request",
            "expected multipart/form-data Content-Type with boundary",
        );
    };

    let parts = match parse_multipart(&req.body, &boundary) {
        Ok(p) => p,
        Err(msg) => return write_json_error(stream, "400 Bad Request", msg),
    };

    let mut pdf_parts: Vec<(String, usize, Vec<u8>)> = Vec::new();
    let mut watermark_text: Option<String> = None;
    let mut angle_deg: f64 = 45.0;
    let mut opacity: f64 = 0.15;
    let mut color = "#dc2626".to_string();
    let mut watermark_size: Option<f64> = None;
    let mut underlay = false;

    let mut bates_prefix: Option<String> = None;
    let mut bates_suffix = String::new();
    let mut bates_start: Option<u64> = None;
    let mut bates_digits: usize = 6;
    let mut bates_position = BatesPosition::BottomRight;
    let mut bates_size: f64 = 9.5;
    let mut bates_margin: f64 = 18.0;
    let mut bates_color = "#111827".to_string();
    let mut bates_opacity: f64 = 1.0;
    let mut pages: Option<String> = None;

    for (idx, part) in parts.into_iter().enumerate() {
        let is_file_part = part.filename.is_some() || part.name == "files";
        if is_file_part {
            if !part.body.is_empty() {
                let sort_key = part
                    .filename
                    .as_deref()
                    .and_then(sanitize_asset_filename)
                    .unwrap_or_else(|| format!("file_{idx:04}.pdf"));
                pdf_parts.push((sort_key, idx, part.body));
            }
            continue;
        }
        let val = String::from_utf8_lossy(&part.body).trim().to_string();
        match part.name.as_str() {
            "watermark" | "watermarkText" if !val.is_empty() => watermark_text = Some(val),
            "angle" | "watermarkAngle" => {
                if let Ok(a) = val.parse::<f64>() {
                    if a.is_finite() {
                        angle_deg = a;
                    }
                }
            }
            "opacity" | "watermarkOpacity" => {
                if let Ok(o) = val.parse::<f64>() {
                    if o.is_finite() {
                        opacity = o.clamp(0.0, 1.0);
                    }
                }
            }
            "color" | "watermarkColor" if !val.is_empty() => color = val,
            "watermarkSize" | "fontSize" => {
                if let Ok(sz) = val.parse::<f64>() {
                    if sz.is_finite() && sz > 0.5 {
                        watermark_size = Some(sz);
                    }
                }
            }
            "underlay" => underlay = parse_gotenberg_bool(&val),
            "batesPrefix" | "bates_prefix" => bates_prefix = Some(val),
            "batesSuffix" | "bates_suffix" => bates_suffix = val,
            "batesStart" | "bates_start" => match val.parse::<u64>() {
                Ok(n) => bates_start = Some(n),
                Err(_) => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "batesStart must be a non-negative integer",
                    );
                }
            },
            "batesDigits" | "bates_digits" => match val.parse::<usize>() {
                Ok(d) if (1..=16).contains(&d) => bates_digits = d,
                _ => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "batesDigits must be an integer between 1 and 16",
                    );
                }
            },
            "position" | "batesPosition" | "bates_position" if !val.is_empty() => {
                let Some(pos) = BatesPosition::parse(&val) else {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid position (expected bottom-right, bottom-left, bottom-center, top-right, top-left, or top-center)",
                    );
                };
                bates_position = pos;
            }
            "batesSize" | "bates_size" => {
                if let Ok(sz) = val.parse::<f64>() {
                    if sz.is_finite() && sz > 0.5 {
                        bates_size = sz;
                    }
                }
            }
            "batesMargin" | "bates_margin" => {
                if let Ok(m) = val.parse::<f64>() {
                    if m.is_finite() && m >= 0.0 {
                        bates_margin = m;
                    }
                }
            }
            "batesColor" | "bates_color" if !val.is_empty() => bates_color = val,
            "batesOpacity" | "bates_opacity" => {
                if let Ok(o) = val.parse::<f64>() {
                    if o.is_finite() {
                        bates_opacity = o.clamp(0.0, 1.0);
                    }
                }
            }
            "pages" if !val.is_empty() => pages = Some(val),
            _ => {}
        }
    }

    if pdf_parts.is_empty() {
        return write_json_error(
            stream,
            "400 Bad Request",
            "multipart payload missing PDF file(s) to stamp",
        );
    }

    let wm_opt = watermark_text.map(|text| WatermarkOptions {
        text,
        angle_deg,
        opacity,
        color,
        font_size_pt: watermark_size,
        underlay,
    });
    let enable_bates = bates_prefix.is_some() || !bates_suffix.is_empty() || bates_start.is_some();
    let bates_opt = if enable_bates {
        Some(BatesOptions {
            prefix: bates_prefix.unwrap_or_default(),
            suffix: bates_suffix,
            start: bates_start.unwrap_or(1),
            digits: bates_digits,
            position: bates_position,
            font_size_pt: bates_size,
            margin_pt: bates_margin,
            color: bates_color,
            opacity: bates_opacity,
        })
    } else {
        None
    };
    let stamp_opts = PdfStampOptions {
        watermark: wm_opt,
        bates: bates_opt,
        pages,
    };
    if stamp_opts.is_empty() {
        return write_json_error(
            stream,
            "400 Bad Request",
            "stamp requires at least watermark or batesPrefix/batesStart",
        );
    }

    pdf_parts.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let slices: Vec<&[u8]> = pdf_parts.iter().map(|p| p.2.as_slice()).collect();

    let t0 = Instant::now();
    match merge_and_stamp_pdfs(&slices, &stamp_opts, Some(cache)) {
        Ok(art) => {
            let ms = format!("{:.3}", t0.elapsed().as_secs_f64() * 1000.0);
            write_response(
                stream,
                "200 OK",
                "application/pdf",
                &[
                    (
                        "Content-Disposition",
                        "inline; filename=\"stamped.pdf\"".to_string(),
                    ),
                    ("X-Render-Time-Ms", ms),
                    ("X-Page-Count", art.page_count.to_string()),
                ],
                &art.bytes,
            )
        }
        Err(e) => write_json_error(stream, "400 Bad Request", &e.to_string()),
    }
}

fn handle_gotenberg_markdown(
    stream: &mut TcpStream,
    req: &HttpRequest,
    cache: &FontCache,
) -> io::Result<()> {
    let ct = req
        .headers
        .get("content-type")
        .map(String::as_str)
        .unwrap_or("");
    let Some(boundary) = extract_boundary(ct) else {
        return write_json_error(
            stream,
            "400 Bad Request",
            "expected multipart/form-data Content-Type with boundary",
        );
    };

    let parts = match parse_multipart(&req.body, &boundary) {
        Ok(p) => p,
        Err(msg) => return write_json_error(stream, "400 Bad Request", msg),
    };

    let mut index_html: Option<Vec<u8>> = None;
    let mut header_bytes: Option<Vec<u8>> = None;
    let mut footer_bytes: Option<Vec<u8>> = None;
    let mut md_files: BTreeMap<String, String> = BTreeMap::new();
    let mut md_order: Vec<String> = Vec::new();
    let mut opts = RenderOptions {
        file_access: FileAccess::Deny,
        base_dir: None,
        ..RenderOptions::default()
    };
    let mut got_paper_w = false;
    let mut got_paper_h = false;
    let mut got_margin = false;
    let mut enc_user_password: Option<String> = None;
    let mut enc_owner_password: Option<String> = None;
    let mut enc_no_print = false;
    let mut enc_no_copy = false;

    for part in parts {
        if let Some(ref fname) = part.filename {
            let low = fname.to_ascii_lowercase();
            if low == "index.html" || low.ends_with("/index.html") {
                index_html = Some(part.body);
            } else if low == "header.html" || low.ends_with("/header.html") {
                header_bytes = Some(part.body);
            } else if low == "footer.html" || low.ends_with("/footer.html") {
                footer_bytes = Some(part.body);
            } else if low.ends_with(".md") || low.ends_with(".markdown") {
                let md_str = match String::from_utf8(part.body) {
                    Ok(s) => s,
                    Err(_) => {
                        return write_json_error(
                            stream,
                            "400 Bad Request",
                            "markdown file must be valid UTF-8",
                        );
                    }
                };
                if let Some(key) = sanitize_asset_filename(fname) {
                    md_order.push(key.clone());
                    md_files.insert(key, md_str);
                }
            } else if let Some(key) = sanitize_asset_filename(fname) {
                opts.assets.insert(key, part.body);
            }
            continue;
        }
        let val = String::from_utf8_lossy(&part.body).trim().to_string();
        match part.name.as_str() {
            "index.html" => index_html = Some(part.body),
            "header.html" => header_bytes = Some(part.body),
            "footer.html" => footer_bytes = Some(part.body),
            "markdown" if !part.body.is_empty() => {
                let md_str = match String::from_utf8(part.body) {
                    Ok(s) => s,
                    Err(_) => {
                        return write_json_error(
                            stream,
                            "400 Bad Request",
                            "markdown field must be valid UTF-8",
                        );
                    }
                };
                md_order.push("file.md".to_string());
                md_files.insert("file.md".to_string(), md_str);
            }
            "landscape" => opts.landscape = parse_gotenberg_bool(&val),
            "printBackground" => opts.print_background = parse_gotenberg_bool(&val),
            "preferCssPageSize" => opts.prefer_css_page_size = parse_gotenberg_bool(&val),
            "scale" => match val.parse::<f64>() {
                Ok(s) if s.is_finite() && (0.1..=2.0).contains(&s) => opts.scale = s,
                _ => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid 'scale' form field (expected float in 0.1..=2.0)",
                    );
                }
            },
            "paperWidth" => match parse_gotenberg_length_pt(&val, 36.0) {
                Some(pt) => {
                    opts.width_pt = pt;
                    got_paper_w = true;
                }
                None => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid 'paperWidth' form field",
                    );
                }
            },
            "paperHeight" => match parse_gotenberg_length_pt(&val, 36.0) {
                Some(pt) => {
                    opts.height_pt = pt;
                    got_paper_h = true;
                }
                None => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid 'paperHeight' form field",
                    );
                }
            },
            "marginTop" => match parse_gotenberg_length_pt(&val, 0.0) {
                Some(pt) => {
                    opts.margin_pt[0] = pt;
                    got_margin = true;
                }
                None => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid 'marginTop' form field",
                    );
                }
            },
            "marginRight" => match parse_gotenberg_length_pt(&val, 0.0) {
                Some(pt) => {
                    opts.margin_pt[1] = pt;
                    got_margin = true;
                }
                None => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid 'marginRight' form field",
                    );
                }
            },
            "marginBottom" => match parse_gotenberg_length_pt(&val, 0.0) {
                Some(pt) => {
                    opts.margin_pt[2] = pt;
                    got_margin = true;
                }
                None => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid 'marginBottom' form field",
                    );
                }
            },
            "marginLeft" => match parse_gotenberg_length_pt(&val, 0.0) {
                Some(pt) => {
                    opts.margin_pt[3] = pt;
                    got_margin = true;
                }
                None => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid 'marginLeft' form field",
                    );
                }
            },
            "pdfa3" => opts.pdfa3 = parse_gotenberg_bool(&val),
            "pdfa" => opts.pdfa3 = val.to_ascii_lowercase().contains("3b"),
            "pdfua" | "tagged" => opts.pdfua = parse_gotenberg_bool(&val),
            "seal" => {
                if parse_gotenberg_bool(&val) {
                    opts.seal = Some(PdfSealOptions::default());
                }
            }
            "bookmarks" => opts.bookmarks = !(val.eq_ignore_ascii_case("false") || val == "0"),
            "userPassword" if !val.is_empty() => enc_user_password = Some(val),
            "ownerPassword" if !val.is_empty() => enc_owner_password = Some(val),
            "noPrint" => enc_no_print = parse_gotenberg_bool(&val),
            "noCopy" => enc_no_copy = parse_gotenberg_bool(&val),
            _ => {}
        }
    }

    if md_files.is_empty() {
        return write_json_error(
            stream,
            "400 Bad Request",
            "missing Markdown (.md) file or 'markdown' field in multipart/form-data",
        );
    }

    if enc_user_password.is_some() || enc_owner_password.is_some() || enc_no_print || enc_no_copy {
        opts.encryption = Some(PdfEncryption {
            user_password: enc_user_password.unwrap_or_default(),
            owner_password: enc_owner_password,
            allow_print: !enc_no_print,
            allow_copy: !enc_no_copy,
        });
    }
    if let Some(hb) = header_bytes {
        match String::from_utf8(hb) {
            Ok(s) => opts.header_html = Some(s),
            Err(_) => {
                return write_json_error(
                    stream,
                    "400 Bad Request",
                    "header.html must be valid UTF-8",
                );
            }
        }
    }
    if let Some(fb) = footer_bytes {
        match String::from_utf8(fb) {
            Ok(s) => opts.footer_html = Some(s),
            Err(_) => {
                return write_json_error(
                    stream,
                    "400 Bad Request",
                    "footer.html must be valid UTF-8",
                );
            }
        }
    }
    if got_paper_w || got_paper_h {
        opts.override_page_size = true;
    }
    if got_margin {
        opts.override_margins = true;
    }

    let html = if let Some(tpl_bytes) = index_html {
        let tpl = match String::from_utf8(tpl_bytes) {
            Ok(s) => s,
            Err(_) => {
                return write_json_error(
                    stream,
                    "400 Bad Request",
                    "index.html must be valid UTF-8",
                );
            }
        };
        apply_gotenberg_markdown_template(&tpl, &md_files)
    } else {
        let mut body = String::new();
        for key in &md_order {
            if let Some(src) = md_files.get(key) {
                body.push_str(&markdown_to_html(src));
            }
        }
        wrap_markdown_html_document(&body, None)
    };

    let t0 = Instant::now();
    match render_html_to_pdf_with_cache(&html, &opts, cache) {
        Ok(art) => {
            let ms = format!("{:.3}", t0.elapsed().as_secs_f64() * 1000.0);
            write_response(
                stream,
                "200 OK",
                "application/pdf",
                &[
                    (
                        "Content-Disposition",
                        "inline; filename=\"markdown.pdf\"".to_string(),
                    ),
                    ("X-Render-Time-Ms", ms),
                    ("X-Page-Count", art.page_count.to_string()),
                ],
                &art.bytes,
            )
        }
        Err(e) => write_json_error(stream, "400 Bad Request", &e.to_string()),
    }
}

fn handle_gotenberg_html(
    stream: &mut TcpStream,
    req: &HttpRequest,
    cache: &FontCache,
) -> io::Result<()> {
    let ct = req
        .headers
        .get("content-type")
        .map(String::as_str)
        .unwrap_or("");
    let Some(boundary) = extract_boundary(ct) else {
        return write_json_error(
            stream,
            "400 Bad Request",
            "expected multipart/form-data Content-Type with boundary",
        );
    };

    let parts = match parse_multipart(&req.body, &boundary) {
        Ok(p) => p,
        Err(msg) => return write_json_error(stream, "400 Bad Request", msg),
    };
    let mut index_html: Option<Vec<u8>> = None;
    let mut fallback_html: Option<Vec<u8>> = None;
    let mut header_bytes: Option<Vec<u8>> = None;
    let mut footer_bytes: Option<Vec<u8>> = None;
    let mut opts = RenderOptions {
        file_access: FileAccess::Deny,
        base_dir: None,
        ..RenderOptions::default()
    };
    let mut got_paper_w = false;
    let mut got_paper_h = false;
    let mut got_margin = false;
    let mut enc_user_password: Option<String> = None;
    let mut enc_owner_password: Option<String> = None;
    let mut enc_no_print = false;
    let mut enc_no_copy = false;
    let mut facturx_xml_bytes: Option<Vec<u8>> = None;
    let mut facturx_profile: Option<FacturXProfile> = None;

    for part in parts {
        if let Some(ref fname) = part.filename {
            let low = fname.to_ascii_lowercase();
            if part.name == "facturxXml"
                || low == "factur-x.xml"
                || low.ends_with("/factur-x.xml")
                || low == "zugferd-invoice.xml"
                || low.ends_with("/zugferd-invoice.xml")
            {
                facturx_xml_bytes = Some(part.body);
            } else if low == "index.html" || low.ends_with("/index.html") {
                index_html = Some(part.body);
            } else if low == "header.html" || low.ends_with("/header.html") {
                header_bytes = Some(part.body);
            } else if low == "footer.html" || low.ends_with("/footer.html") {
                footer_bytes = Some(part.body);
            } else if fallback_html.is_none() && (low.ends_with(".html") || low.ends_with(".htm")) {
                fallback_html = Some(part.body);
            } else if let Some(key) = sanitize_asset_filename(fname) {
                opts.assets.insert(key, part.body);
            }
            continue;
        }
        let val = String::from_utf8_lossy(&part.body).trim().to_string();
        match part.name.as_str() {
            "index.html" => index_html = Some(part.body),
            "header.html" => header_bytes = Some(part.body),
            "footer.html" => footer_bytes = Some(part.body),
            "facturxXml" if !part.body.is_empty() => facturx_xml_bytes = Some(part.body),
            "facturxProfile" if !val.is_empty() => match FacturXProfile::parse(&val) {
                Some(p) => facturx_profile = Some(p),
                None => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid 'facturxProfile' form field (expected MINIMUM, BASIC WL, BASIC, EN16931, or EXTENDED)",
                    );
                }
            },
            "landscape" => {
                opts.landscape = parse_gotenberg_bool(&val);
            }
            "printBackground" => {
                opts.print_background = parse_gotenberg_bool(&val);
            }
            "preferCssPageSize" => {
                opts.prefer_css_page_size = parse_gotenberg_bool(&val);
            }
            "scale" => match val.parse::<f64>() {
                Ok(s) if s.is_finite() && (0.1..=2.0).contains(&s) => {
                    opts.scale = s;
                }
                _ => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid 'scale' form field (expected float in 0.1..=2.0)",
                    );
                }
            },
            "paperWidth" => match parse_gotenberg_length_pt(&val, 36.0) {
                Some(pt) => {
                    opts.width_pt = pt;
                    got_paper_w = true;
                }
                None => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid 'paperWidth' form field",
                    );
                }
            },
            "paperHeight" => match parse_gotenberg_length_pt(&val, 36.0) {
                Some(pt) => {
                    opts.height_pt = pt;
                    got_paper_h = true;
                }
                None => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid 'paperHeight' form field",
                    );
                }
            },
            "marginTop" => match parse_gotenberg_length_pt(&val, 0.0) {
                Some(pt) => {
                    opts.margin_pt[0] = pt;
                    got_margin = true;
                }
                None => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid 'marginTop' form field",
                    );
                }
            },
            "marginRight" => match parse_gotenberg_length_pt(&val, 0.0) {
                Some(pt) => {
                    opts.margin_pt[1] = pt;
                    got_margin = true;
                }
                None => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid 'marginRight' form field",
                    );
                }
            },
            "marginBottom" => match parse_gotenberg_length_pt(&val, 0.0) {
                Some(pt) => {
                    opts.margin_pt[2] = pt;
                    got_margin = true;
                }
                None => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid 'marginBottom' form field",
                    );
                }
            },
            "marginLeft" => match parse_gotenberg_length_pt(&val, 0.0) {
                Some(pt) => {
                    opts.margin_pt[3] = pt;
                    got_margin = true;
                }
                None => {
                    return write_json_error(
                        stream,
                        "400 Bad Request",
                        "invalid 'marginLeft' form field",
                    );
                }
            },
            "pdfa3" => {
                opts.pdfa3 = parse_gotenberg_bool(&val);
            }
            "bookmarks" => {
                opts.bookmarks = !(val.eq_ignore_ascii_case("false") || val == "0");
            }
            "pdfa" => {
                opts.pdfa3 = val.to_ascii_lowercase().contains("3b");
            }
            "pdfua" | "tagged" => {
                opts.pdfua = parse_gotenberg_bool(&val);
            }
            "seal" => {
                if parse_gotenberg_bool(&val) {
                    opts.seal = Some(PdfSealOptions::default());
                }
            }
            "interactiveforms" => {
                opts.interactive_forms = parse_gotenberg_bool(&val);
            }
            "userPassword" if !val.is_empty() => {
                enc_user_password = Some(val);
            }
            "ownerPassword" if !val.is_empty() => {
                enc_owner_password = Some(val);
            }
            "noPrint" => {
                enc_no_print = parse_gotenberg_bool(&val);
            }
            "noCopy" => {
                enc_no_copy = parse_gotenberg_bool(&val);
            }
            _ => {}
        }
    }

    if let Some(xml_bytes) = facturx_xml_bytes {
        let profile = facturx_profile
            .or_else(|| {
                std::str::from_utf8(&xml_bytes)
                    .ok()
                    .and_then(FacturXProfile::detect_from_xml)
            })
            .unwrap_or(FacturXProfile::En16931);
        let cfg = FacturXConfig::new(xml_bytes, profile);
        if let Err(e) = cfg.validate() {
            return write_json_error(stream, "400 Bad Request", &e.to_string());
        }
        opts.pdfa3 = true;
        opts.facturx = Some(cfg);
    }

    if enc_user_password.is_some() || enc_owner_password.is_some() || enc_no_print || enc_no_copy {
        opts.encryption = Some(PdfEncryption {
            user_password: enc_user_password.unwrap_or_default(),
            owner_password: enc_owner_password,
            allow_print: !enc_no_print,
            allow_copy: !enc_no_copy,
        });
    }

    if let Some(hb) = header_bytes {
        match String::from_utf8(hb) {
            Ok(s) => opts.header_html = Some(s),
            Err(_) => {
                return write_json_error(
                    stream,
                    "400 Bad Request",
                    "header.html must be valid UTF-8",
                );
            }
        }
    }
    if let Some(fb) = footer_bytes {
        match String::from_utf8(fb) {
            Ok(s) => opts.footer_html = Some(s),
            Err(_) => {
                return write_json_error(
                    stream,
                    "400 Bad Request",
                    "footer.html must be valid UTF-8",
                );
            }
        }
    }

    if got_paper_w || got_paper_h {
        opts.override_page_size = true;
    }
    if got_margin {
        opts.override_margins = true;
    }

    let Some(html_bytes) = index_html.or(fallback_html) else {
        return write_json_error(
            stream,
            "400 Bad Request",
            "missing 'index.html' file part in multipart/form-data",
        );
    };
    let html = match std::str::from_utf8(&html_bytes) {
        Ok(s) => s,
        Err(_) => {
            return write_json_error(stream, "400 Bad Request", "index.html must be valid UTF-8")
        }
    };

    let t0 = Instant::now();
    match render_html_to_pdf_with_cache(html, &opts, cache) {
        Ok(art) => {
            let ms = format!("{:.3}", t0.elapsed().as_secs_f64() * 1000.0);
            write_response(
                stream,
                "200 OK",
                "application/pdf",
                &[
                    (
                        "Content-Disposition",
                        "inline; filename=\"document.pdf\"".to_string(),
                    ),
                    ("X-Render-Time-Ms", ms),
                    ("X-Page-Count", art.page_count.to_string()),
                ],
                &art.bytes,
            )
        }
        Err(e) => write_json_error(stream, "400 Bad Request", &e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use html_css_pdf_core::inspect_pdf;

    fn send_raw_http(addr: SocketAddr, req: &[u8]) -> (u16, String, Vec<u8>) {
        let mut s = TcpStream::connect(addr).expect("connect to local server");
        s.write_all(req).expect("write request");
        s.flush().expect("flush");
        let mut resp = Vec::new();
        s.read_to_end(&mut resp).expect("read response");
        let split = find_bytes(&resp, b"\r\n\r\n").expect("HTTP response header boundary");
        let head = String::from_utf8_lossy(&resp[..split]).to_string();
        let status: u16 = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        (status, head, resp[split + 4..].to_vec())
    }

    #[test]
    fn live_server_health_render_and_gotenberg_multipart_concurrent() {
        let cache = Arc::new(FontCache::new());
        cache.preload_common();
        let handle = start_server("127.0.0.1:0", Arc::clone(&cache)).expect("start server");
        let addr = handle.local_addr();

        // 1. GET /health
        let (status, head, body) = send_raw_http(
            addr,
            b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(status, 200, "head={head}");
        assert_eq!(body, br#"{"status":"up"}"#);

        // 2. Concurrent POST /render and POST /forms/chromium/convert/html requests
        let mut workers = Vec::new();
        for i in 0..8 {
            workers.push(thread::spawn(move || {
                let html = format!(
                    "<!doctype html><html><head><title>Invoice #{i}</title><style>\
                     @page {{ size: A4; margin: 16mm; }}\
                     body {{ font-family: sans-serif; font-size: 10pt; }}\
                     </style></head><body><h1>Invoice #{i}</h1>\
                     <p>Total: 420,00 € — <a href=\"https://example.com/pay/{i}\">Pay Now</a></p>\
                     </body></html>"
                );
                let t0 = Instant::now();
                let (status, head, pdf) = if i % 2 == 0 {
                    let req = format!(
                        "POST /render HTTP/1.1\r\nHost: localhost\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        html.len(),
                        html
                    );
                    send_raw_http(addr, req.as_bytes())
                } else {
                    let boundary = "----GotenbergTestBoundary98765";
                    let mp = format!(
                        "--{boundary}\r\n\
                         Content-Disposition: form-data; name=\"files\"; filename=\"index.html\"\r\n\
                         Content-Type: text/html\r\n\r\n\
                         {html}\r\n\
                         --{boundary}--\r\n"
                    );
                    let req = format!(
                        "POST /forms/chromium/convert/html HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        mp.len(),
                        mp
                    );
                    send_raw_http(addr, req.as_bytes())
                };
                let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
                assert_eq!(status, 200, "req {i} failed: {head}");
                assert!(head.contains("Content-Type: application/pdf"));
                assert!(pdf.starts_with(b"%PDF-1.7\n"));
                let info = inspect_pdf(&pdf).expect("valid pdf");
                assert!(info.has_xref && info.has_eof);
                assert_eq!(info.page_count, 1);
                assert_eq!(info.link_count, 1);
                // Subsetted invoice PDF must stay compact (< 60 KB).
                assert!(pdf.len() < 60_000, "pdf too large: {} B", pdf.len());
                elapsed_ms
            }));
        }

        let mut times = Vec::new();
        for w in workers {
            times.push(w.join().expect("worker succeeded"));
        }
        // Warm sequential render latency check (sub-5ms in release; generous bound in debug)
        let html = "<!doctype html><html><body><h1>Latency Check</h1><p>Fast PDF</p></body></html>";
        let req = format!(
            "POST /render HTTP/1.1\r\nHost: localhost\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        let t0 = Instant::now();
        let (status, _, pdf) = send_raw_http(addr, req.as_bytes());
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(status, 200);
        assert!(pdf.starts_with(b"%PDF-1.7\n"));
        #[cfg(not(debug_assertions))]
        assert!(
            elapsed_ms < 5.0,
            "expected warm HTTP render < 5 ms in release, got {elapsed_ms:.2} ms"
        );
        eprintln!(
            "Warm HTTP /render latency: {elapsed_ms:.3} ms ({} bytes), 8 concurrent mean: {:.3} ms",
            pdf.len(),
            times.iter().sum::<f64>() / times.len() as f64
        );

        // 3. Unknown route returns 404 JSON
        let (status, _, _) = send_raw_http(
            addr,
            b"GET /does-not-exist HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(status, 404);

        handle.stop();
    }

    #[test]
    fn serve_mode_blocks_lfi_and_enforces_413_and_400() {
        let cache = Arc::new(FontCache::new());
        cache.preload_common();
        let handle = start_server("127.0.0.1:0", Arc::clone(&cache)).expect("start server");
        let addr = handle.local_addr();

        // Create a real local 1x1 PNG file on disk to prove `serve` mode's `FileAccess::Deny`
        // refuses local filesystem reads (both absolute path and `file://` URL) as well as `/etc/passwd`.
        let tmp_png = std::env::temp_dir().join(format!("hcp-lfi-test-{}.png", std::process::id()));
        let tiny_png: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00,
            0x00, 0x90, 0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08,
            0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D,
            0xB0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        std::fs::write(&tmp_png, tiny_png).expect("write temp png");
        let png_path = tmp_png.to_string_lossy().to_string();

        let lfi_html = format!(
            "<!doctype html><html><head><style>\
             @font-face {{ font-family: Leak; src: url(\"file:///etc/passwd\"); }}\
             .bg {{ background-image: url(\"file://{png_path}\"); width: 20pt; height: 20pt; }}\
             </style></head><body>\
             <img src=\"/etc/passwd\" width=\"20\" height=\"20\">\
             <img src=\"file:///etc/passwd\" width=\"20\" height=\"20\">\
             <img src=\"{png_path}\" width=\"20\" height=\"20\">\
             <img src=\"file://{png_path}\" width=\"20\" height=\"20\">\
             <img src=\"/dev/zero\" width=\"20\" height=\"20\">\
             <div class=\"bg\">LFI Sandbox Check</div>\
             </body></html>"
        );

        // 1a. LFI blocked on POST /render
        let req = format!(
            "POST /render HTTP/1.1\r\nHost: localhost\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            lfi_html.len(),
            lfi_html
        );
        let (status, _, pdf) = send_raw_http(addr, req.as_bytes());
        assert_eq!(status, 200);
        assert!(pdf.starts_with(b"%PDF-1.7\n"));
        let lossy = String::from_utf8_lossy(&pdf);
        assert!(
            !lossy.contains("/Subtype /Image"),
            "serve /render must NOT embed local host files via LFI"
        );

        // 1b. LFI blocked on POST /forms/chromium/convert/html, while uploaded multipart asset works
        let boundary = "----SandboxTestBoundary777";
        let mp_lfi = format!(
            "--{boundary}\r\n\
             Content-Disposition: form-data; name=\"files\"; filename=\"index.html\"\r\n\
             Content-Type: text/html\r\n\r\n\
             {lfi_html}\r\n\
             --{boundary}--\r\n"
        );
        let req = format!(
            "POST /forms/chromium/convert/html HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            mp_lfi.len(),
            mp_lfi
        );
        let (status, _, pdf) = send_raw_http(addr, req.as_bytes());
        assert_eq!(status, 200);
        assert!(
            !String::from_utf8_lossy(&pdf).contains("/Subtype /Image"),
            "serve Gotenberg endpoint must NOT embed local host files via LFI"
        );

        // 1c. Uploaded in-memory asset in Gotenberg multipart DOES render safely
        let mut mp_asset = Vec::new();
        mp_asset.extend_from_slice(
            format!(
                "--{boundary}\r\n\
                 Content-Disposition: form-data; name=\"files\"; filename=\"index.html\"\r\n\
                 Content-Type: text/html\r\n\r\n\
                 <!doctype html><html><body><img src=\"logo.png\" width=\"16\" height=\"16\"></body></html>\r\n\
                 --{boundary}\r\n\
                 Content-Disposition: form-data; name=\"files\"; filename=\"logo.png\"\r\n\
                 Content-Type: image/png\r\n\r\n"
            )
            .as_bytes(),
        );
        mp_asset.extend_from_slice(tiny_png);
        mp_asset.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let mut req_asset = format!(
            "POST /forms/chromium/convert/html HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            mp_asset.len()
        )
        .into_bytes();
        req_asset.extend_from_slice(&mp_asset);
        let (status, _, pdf) = send_raw_http(addr, &req_asset);
        assert_eq!(status, 200);
        assert!(
            String::from_utf8_lossy(&pdf).contains("/Subtype /Image"),
            "uploaded Gotenberg asset logo.png should render from memory"
        );

        // 2. Oversized bodies return 413 Payload Too Large (Content-Length + Expect: 100-continue + chunked)
        let (status, _, _) = send_raw_http(
            addr,
            b"POST /render HTTP/1.1\r\nHost: localhost\r\nExpect: 100-continue\r\nContent-Length: 70000000\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(status, 413);

        let (status, _, _) = send_raw_http(
            addr,
            b"POST /render HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n4000001\r\n",
        );
        assert_eq!(status, 413);

        // 3. Bad multipart requests return 400 Bad Request
        // 3a. Wrong Content-Type with fake boundary parameter
        let (status, _, _) = send_raw_http(
            addr,
            b"POST /forms/chromium/convert/html HTTP/1.1\r\nHost: localhost\r\nContent-Type: text/plain; boundary=abc\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(status, 400);

        // 3b. Missing opening boundary in body
        let (status, _, _) = send_raw_http(
            addr,
            b"POST /forms/chromium/convert/html HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary=abc\r\nContent-Length: 11\r\nConnection: close\r\n\r\nnot-mp-body",
        );
        assert_eq!(status, 400);

        // 3c. Truncated multipart (missing closing `--abc--`)
        let trunc = "--abc\r\nContent-Disposition: form-data; name=\"files\"; filename=\"index.html\"\r\n\r\n<p>hi</p>\r\n";
        let req_trunc = format!(
            "POST /forms/chromium/convert/html HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary=abc\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            trunc.len(),
            trunc
        );
        let (status, _, _) = send_raw_http(addr, req_trunc.as_bytes());
        assert_eq!(status, 400);

        // 3d. Valid multipart structure but missing index.html
        let no_html = "--abc\r\nContent-Disposition: form-data; name=\"landscape\"\r\n\r\ntrue\r\n--abc--\r\n";
        let req_no_html = format!(
            "POST /forms/chromium/convert/html HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary=abc\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            no_html.len(),
            no_html
        );
        let (status, _, _) = send_raw_http(addr, req_no_html.as_bytes());
        assert_eq!(status, 400);

        let _ = std::fs::remove_file(&tmp_png);
        handle.stop();
    }

    #[test]
    fn gotenberg_split_encrypt_and_markdown_endpoints_verified_by_poppler() {
        let cache = Arc::new(FontCache::new());
        cache.preload_common();
        let handle = start_server("127.0.0.1:0", Arc::clone(&cache)).expect("start server");
        let addr = handle.local_addr();
        let boundary = "----GotenbergPass13Boundary";

        // 1. Render a 4-page HTML document via /render to feed into split & encrypt
        let four_page_html = "<!doctype html><html><head><style>\
            @page { size: A4; margin: 18mm; }\
            .pg { page-break-after: always; }\
            </style></head><body>\
            <div class=\"pg\"><h1>Chapter One</h1><p>AlphaPageMarker</p></div>\
            <div class=\"pg\"><h1>Chapter Two</h1><p>BetaPageMarker</p></div>\
            <div class=\"pg\"><h1>Chapter Three</h1><p>GammaPageMarker</p></div>\
            <div><h1>Chapter Four</h1><p>DeltaPageMarker</p></div>\
            </body></html>";
        let req_render = format!(
            "POST /render HTTP/1.1\r\nHost: localhost\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            four_page_html.len(),
            four_page_html
        );
        let (st, _, four_page_pdf) = send_raw_http(addr, req_render.as_bytes());
        assert_eq!(st, 200);
        assert_eq!(inspect_pdf(&four_page_pdf).expect("4p").page_count, 4);

        // 2. POST /forms/pdfengines/split (ranges = "1-2,4" -> 3 pages: Alpha, Beta, Delta)
        let mut mp_split = Vec::new();
        mp_split.extend_from_slice(
            format!(
                "--{boundary}\r\n\
                 Content-Disposition: form-data; name=\"ranges\"\r\n\r\n\
                 1-2,4\r\n\
                 --{boundary}\r\n\
                 Content-Disposition: form-data; name=\"files\"; filename=\"book.pdf\"\r\n\
                 Content-Type: application/pdf\r\n\r\n"
            )
            .as_bytes(),
        );
        mp_split.extend_from_slice(&four_page_pdf);
        mp_split.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let mut req_split = format!(
            "POST /forms/pdfengines/split HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            mp_split.len()
        )
        .into_bytes();
        req_split.extend_from_slice(&mp_split);
        let (st, head, split_pdf) = send_raw_http(addr, &req_split);
        assert_eq!(st, 200, "split failed: {head}");
        assert!(head.contains("X-Page-Count: 3"));
        let split_info = inspect_pdf(&split_pdf).expect("inspect split");
        assert_eq!(split_info.page_count, 3);
        assert!(split_info.has_xref && split_info.has_eof);

        // 3. POST /forms/pdfengines/encrypt (userPassword + noCopy)
        let mut mp_enc = Vec::new();
        mp_enc.extend_from_slice(
            format!(
                "--{boundary}\r\n\
                 Content-Disposition: form-data; name=\"userPassword\"\r\n\r\n\
                 pass13secret\r\n\
                 --{boundary}\r\n\
                 Content-Disposition: form-data; name=\"noCopy\"\r\n\r\n\
                 true\r\n\
                 --{boundary}\r\n\
                 Content-Disposition: form-data; name=\"files\"; filename=\"split.pdf\"\r\n\
                 Content-Type: application/pdf\r\n\r\n"
            )
            .as_bytes(),
        );
        mp_enc.extend_from_slice(&split_pdf);
        mp_enc.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let mut req_enc = format!(
            "POST /forms/pdfengines/encrypt HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            mp_enc.len()
        )
        .into_bytes();
        req_enc.extend_from_slice(&mp_enc);
        let (st, head, enc_pdf) = send_raw_http(addr, &req_enc);
        assert_eq!(st, 200, "encrypt failed: {head}");
        let enc_info = inspect_pdf(&enc_pdf).expect("inspect enc");
        assert!(enc_info.is_encrypted);
        assert_eq!(enc_info.page_count, 3);

        // 4. POST /forms/chromium/convert/markdown (Gotenberg index.html + {{ toHTML "file.md" }})
        let tpl = "<!doctype html><html><head><style>@page{size:A4;margin:16mm;}body{font-family:sans-serif;}</style></head><body>{{ toHTML \"file.md\" }}</body></html>";
        let md = "# Pass 13 Markdown Report\n\n\
                  Rendered **purely in Rust** with `zero Chromium`.\n\n\
                  | Endpoint | Status |\n\
                  | --- | --- |\n\
                  | split | OK |\n\
                  | encrypt | OK |\n\
                  | markdown | OK |\n";
        let mp_md = format!(
            "--{boundary}\r\n\
             Content-Disposition: form-data; name=\"files\"; filename=\"index.html\"\r\n\
             Content-Type: text/html\r\n\r\n\
             {tpl}\r\n\
             --{boundary}\r\n\
             Content-Disposition: form-data; name=\"files\"; filename=\"file.md\"\r\n\
             Content-Type: text/markdown\r\n\r\n\
             {md}\r\n\
             --{boundary}--\r\n"
        );
        let req_md = format!(
            "POST /forms/chromium/convert/markdown HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            mp_md.len(),
            mp_md
        );
        let (st, head, md_pdf) = send_raw_http(addr, req_md.as_bytes());
        assert_eq!(st, 200, "markdown failed: {head}");
        let md_info = inspect_pdf(&md_pdf).expect("inspect md");
        assert_eq!(md_info.page_count, 1);

        // Live Poppler verification (when pdftotext/pdfinfo are installed)
        if std::process::Command::new("which")
            .arg("pdftotext")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            let pid = std::process::id();
            let tmp_split = std::env::temp_dir().join(format!("hcp-split-{pid}.pdf"));
            let tmp_enc = std::env::temp_dir().join(format!("hcp-enc-{pid}.pdf"));
            let tmp_md = std::env::temp_dir().join(format!("hcp-md-{pid}.pdf"));
            std::fs::write(&tmp_split, &split_pdf).expect("write split");
            std::fs::write(&tmp_enc, &enc_pdf).expect("write enc");
            std::fs::write(&tmp_md, &md_pdf).expect("write md");

            let out_split = std::process::Command::new("pdftotext")
                .arg(&tmp_split)
                .arg("-")
                .output()
                .expect("pdftotext split");
            assert!(out_split.status.success());
            assert!(
                out_split.stderr.is_empty(),
                "split stderr: {:?}",
                out_split.stderr
            );
            let txt_split = String::from_utf8_lossy(&out_split.stdout);
            assert!(txt_split.contains("AlphaPageMarker"));
            assert!(txt_split.contains("BetaPageMarker"));
            assert!(!txt_split.contains("GammaPageMarker"));
            assert!(txt_split.contains("DeltaPageMarker"));

            // Encrypted PDF must fail without password and succeed with -upw pass13secret
            let out_enc_fail = std::process::Command::new("pdftotext")
                .arg(&tmp_enc)
                .arg("-")
                .output()
                .expect("pdftotext enc no-pw");
            assert!(!out_enc_fail.status.success());

            let out_enc_ok = std::process::Command::new("pdftotext")
                .args(["-upw", "pass13secret"])
                .arg(&tmp_enc)
                .arg("-")
                .output()
                .expect("pdftotext enc with-pw");
            assert!(out_enc_ok.status.success());
            assert!(out_enc_ok.stderr.is_empty());
            let txt_enc = String::from_utf8_lossy(&out_enc_ok.stdout);
            assert!(txt_enc.contains("AlphaPageMarker"));
            assert!(txt_enc.contains("DeltaPageMarker"));

            let out_md = std::process::Command::new("pdftotext")
                .arg(&tmp_md)
                .arg("-")
                .output()
                .expect("pdftotext md");
            assert!(out_md.status.success());
            assert!(out_md.stderr.is_empty());
            let txt_md = String::from_utf8_lossy(&out_md.stdout);
            assert!(txt_md.contains("Pass 13 Markdown Report"));
            assert!(txt_md.contains("zero Chromium"));

            let _ = std::fs::remove_file(&tmp_split);
            let _ = std::fs::remove_file(&tmp_enc);
            let _ = std::fs::remove_file(&tmp_md);
        }

        handle.stop();
    }

    #[test]
    fn gotenberg_stamp_watermark_and_bates_bundle_verified_by_poppler() {
        let cache = Arc::new(FontCache::new());
        let handle = start_server("127.0.0.1:0", cache).expect("bind");
        let addr = handle.local_addr();

        let doc_a = html_css_pdf_core::render_html_to_pdf(
            "<!doctype html><html><body><h1>Discovery Part A</h1><p>Contract Clause 1</p><div style='page-break-before:always'><h2>Clause 2</h2><p>Schedule Page 2</p></div></body></html>",
            &RenderOptions::default(),
        )
        .expect("render doc_a");
        let doc_b = html_css_pdf_core::render_html_to_pdf(
            "<!doctype html><html><body><h1>Discovery Part B</h1><p>Ledger Page 3</p><div style='page-break-before:always'><p>Audit Page 4</p></div><div style='page-break-before:always'><p>Sign-Off Page 5</p></div></body></html>",
            &RenderOptions::default(),
        )
        .expect("render doc_b");

        let boundary = "----StampBoundaryP16";
        let mut body = Vec::new();
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"01_part_a.pdf\"\r\nContent-Type: application/pdf\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(&doc_a.bytes);
        body.extend_from_slice(
            format!(
                "\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"02_part_b.pdf\"\r\nContent-Type: application/pdf\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(&doc_b.bytes);
        for (k, v) in [
            ("watermark", "CONFIDENTIAL"),
            ("angle", "45"),
            ("opacity", "0.15"),
            ("color", "#dc2626"),
            ("batesPrefix", "EXH-"),
            ("batesStart", "1"),
            ("batesDigits", "6"),
            ("position", "bottom-right"),
        ] {
            body.extend_from_slice(
                format!(
                    "\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}"
                )
                .as_bytes(),
            );
        }
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let mut req = format!(
            "POST /forms/pdfengines/stamp HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        req.extend_from_slice(&body);

        let (st, head, stamped_pdf) = send_raw_http(addr, &req);
        assert_eq!(st, 200, "stamp endpoint failed: {head}");
        assert!(head.contains("X-Page-Count: 5"));
        let info = inspect_pdf(&stamped_pdf).expect("inspect stamped");
        assert_eq!(info.page_count, 5);
        assert!(info.extgstate_count >= 1);
        let lossy = String::from_utf8_lossy(&stamped_pdf);
        assert!(lossy.contains("/Type /ExtGState"));
        assert!(lossy.contains("/ca 0.15"));
        assert!(lossy.contains("/CA 0.15"));

        // Invalid request missing watermark & bates must return 400.
        let mut bad_body = Vec::new();
        bad_body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"a.pdf\"\r\nContent-Type: application/pdf\r\n\r\n"
            )
            .as_bytes(),
        );
        bad_body.extend_from_slice(&doc_a.bytes);
        bad_body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let mut bad_req = format!(
            "POST /forms/pdfengines/stamp HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            bad_body.len()
        )
        .into_bytes();
        bad_req.extend_from_slice(&bad_body);
        let (bad_st, _, _) = send_raw_http(addr, &bad_req);
        assert_eq!(bad_st, 400);

        // Live Poppler zero-stderr & pdftotext verification of EXH-000001..EXH-000005.
        if std::process::Command::new("which")
            .arg("pdftotext")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            let pid = std::process::id();
            let tmp_pdf = std::env::temp_dir().join(format!("hcp-stamp-{pid}.pdf"));
            std::fs::write(&tmp_pdf, &stamped_pdf).expect("write stamped");

            let out_info = std::process::Command::new("pdfinfo")
                .arg(&tmp_pdf)
                .output()
                .expect("pdfinfo stamped");
            assert!(out_info.status.success());
            assert!(
                out_info.stderr.is_empty(),
                "pdfinfo stderr: {}",
                String::from_utf8_lossy(&out_info.stderr)
            );

            let out_txt = std::process::Command::new("pdftotext")
                .arg(&tmp_pdf)
                .arg("-")
                .output()
                .expect("pdftotext stamped");
            assert!(out_txt.status.success());
            assert!(
                out_txt.stderr.is_empty(),
                "pdftotext stderr: {}",
                String::from_utf8_lossy(&out_txt.stderr)
            );
            let txt = String::from_utf8_lossy(&out_txt.stdout);
            for n in 1..=5 {
                let bates = format!("EXH-{n:06}");
                assert!(
                    txt.contains(&bates),
                    "pdftotext missing Bates {bates} in:\n{txt}"
                );
            }
            assert!(txt.contains("Discovery Part A"));
            assert!(txt.contains("Sign-Off Page 5"));

            let _ = std::fs::remove_file(&tmp_pdf);
        }

        handle.stop();
    }
}
