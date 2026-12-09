use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use html_css_pdf_core::{render_html_to_pdf_with_cache, FontCache, RenderOptions};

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
    let is_chunked = headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));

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
            let chunk_len = usize::from_str_radix(size_hex, 16)
                .map_err(|_| ("400 Bad Request", "invalid chunk size".to_string()))?;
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
    } else if let Some(cl_str) = headers.get("content-length") {
        let cl: usize = cl_str
            .parse()
            .map_err(|_| ("400 Bad Request", "invalid Content-Length".to_string()))?;
        if cl > MAX_BODY_BYTES {
            return Err((
                "413 Payload Too Large",
                "body exceeds 64 MiB limit".to_string(),
            ));
        }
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
            let t0 = Instant::now();
            match render_html_to_pdf_with_cache(html, &RenderOptions::default(), cache) {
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
        _ => write_json_error(&mut stream, "404 Not Found", "route not found"),
    }
}

/// Extract the `boundary=...` parameter from a `multipart/form-data` Content-Type header.
fn extract_boundary(content_type: &str) -> Option<String> {
    for part in content_type.split(';') {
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

fn parse_multipart(body: &[u8], boundary: &str) -> Vec<MultipartPart> {
    let delim = format!("--{boundary}");
    let delim_bytes = delim.as_bytes();
    let mut parts = Vec::new();
    let Some(first) = find_bytes(body, delim_bytes) else {
        return parts;
    };
    let mut cursor = first + delim_bytes.len();

    while cursor < body.len() {
        // Closing delimiter `--`
        if body.get(cursor..cursor + 2) == Some(b"--") {
            break;
        }
        // Skip CRLF or LF after delimiter
        if body.get(cursor..cursor + 2) == Some(b"\r\n") {
            cursor += 2;
        } else if body.get(cursor) == Some(&b'\n') {
            cursor += 1;
        }

        let rest = &body[cursor..];
        let next_pos = find_bytes(rest, delim_bytes);
        let chunk_end = match next_pos {
            Some(p) => p,
            None => rest.len(),
        };
        let chunk = &rest[..chunk_end];

        // Split part headers and payload at `\r\n\r\n` or `\n\n`
        let (hdr_bytes, mut payload) = if let Some(p) = find_bytes(chunk, b"\r\n\r\n") {
            (&chunk[..p], &chunk[p + 4..])
        } else if let Some(p) = find_bytes(chunk, b"\n\n") {
            (&chunk[..p], &chunk[p + 2..])
        } else {
            cursor += chunk_end + delim_bytes.len();
            continue;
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

        match next_pos {
            Some(p) => cursor += p + delim_bytes.len(),
            None => break,
        }
    }

    parts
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

    let parts = parse_multipart(&req.body, &boundary);
    let mut index_html: Option<Vec<u8>> = None;
    let mut fallback_html: Option<Vec<u8>> = None;
    let mut opts = RenderOptions::default();
    let mut got_paper_w = false;
    let mut got_paper_h = false;
    let mut got_margin = false;

    for part in parts {
        if let Some(ref fname) = part.filename {
            let low = fname.to_ascii_lowercase();
            if low == "index.html" || low.ends_with("/index.html") {
                index_html = Some(part.body);
            } else if fallback_html.is_none() && (low.ends_with(".html") || low.ends_with(".htm")) {
                fallback_html = Some(part.body);
            }
            continue;
        }
        let val = String::from_utf8_lossy(&part.body).trim().to_string();
        match part.name.as_str() {
            "index.html" => index_html = Some(part.body),
            "landscape" => {
                opts.landscape = val.eq_ignore_ascii_case("true") || val == "1";
            }
            "paperWidth" => {
                if let Ok(inches) = val.parse::<f64>() {
                    if inches.is_finite() && inches > 0.5 {
                        opts.width_pt = inches * 72.0;
                        got_paper_w = true;
                    }
                }
            }
            "paperHeight" => {
                if let Ok(inches) = val.parse::<f64>() {
                    if inches.is_finite() && inches > 0.5 {
                        opts.height_pt = inches * 72.0;
                        got_paper_h = true;
                    }
                }
            }
            "marginTop" => {
                if let Ok(inches) = val.parse::<f64>() {
                    if inches.is_finite() && inches >= 0.0 {
                        opts.margin_pt[0] = inches * 72.0;
                        got_margin = true;
                    }
                }
            }
            "marginRight" => {
                if let Ok(inches) = val.parse::<f64>() {
                    if inches.is_finite() && inches >= 0.0 {
                        opts.margin_pt[1] = inches * 72.0;
                        got_margin = true;
                    }
                }
            }
            "marginBottom" => {
                if let Ok(inches) = val.parse::<f64>() {
                    if inches.is_finite() && inches >= 0.0 {
                        opts.margin_pt[2] = inches * 72.0;
                        got_margin = true;
                    }
                }
            }
            "marginLeft" => {
                if let Ok(inches) = val.parse::<f64>() {
                    if inches.is_finite() && inches >= 0.0 {
                        opts.margin_pt[3] = inches * 72.0;
                        got_margin = true;
                    }
                }
            }
            "pdfa3" => {
                opts.pdfa3 = val.eq_ignore_ascii_case("true") || val == "1";
            }
            "bookmarks" => {
                opts.bookmarks = !(val.eq_ignore_ascii_case("false") || val == "0");
            }
            "pdfa" => {
                opts.pdfa3 = val.to_ascii_lowercase().contains("3b");
            }
            _ => {}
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
}
