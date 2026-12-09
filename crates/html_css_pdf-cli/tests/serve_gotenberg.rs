#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use html_css_pdf_core::{inspect_pdf, render_html_to_pdf, RenderOptions};

fn free_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    l.local_addr().expect("local addr").port()
}

fn http_request(port: u16, req: &[u8]) -> (u16, String, Vec<u8>) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(10))).ok();
    s.write_all(req).expect("write");
    s.flush().expect("flush");
    let mut resp = Vec::new();
    s.read_to_end(&mut resp).expect("read");
    let split = resp
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("HTTP header separator");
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
fn cli_serve_gotenberg_drop_in_and_cli_attach_end_to_end() {
    let bin = env!("CARGO_BIN_EXE_html-css-pdf-rs");
    let port = free_port();

    let mut child = Command::new(bin)
        .args(["serve", "--host", "127.0.0.1", "--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn html-css-pdf-rs serve");

    // Wait for /health to become ready
    let mut ready = false;
    for _ in 0..80 {
        if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = s
                .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
            let mut buf = Vec::new();
            if s.read_to_end(&mut buf).is_ok()
                && String::from_utf8_lossy(&buf).contains(r#"{"status":"up"}"#)
            {
                ready = true;
                break;
            }
        }
        thread::sleep(Duration::from_millis(25));
    }
    assert!(
        ready,
        "serve binary failed to become healthy on port {port}"
    );

    let html = r#"<!doctype html><html><head><meta charset="utf-8">
        <title>Gotenberg Drop-In Test</title>
        <meta name="author" content="Test Runner">
        <style>@page { size: A4; margin: 16mm; } body { font-family: sans-serif; font-size: 10pt; }</style>
        </head><body>
        <h1>Gotenberg Endpoint Parity</h1>
        <p>Visit <a href="https://example.org/docs">Documentation</a> — Total: 1 250,00 €</p>
        </body></html>"#;

    // 1. Expected bytes from in-process core library (must match HTTP output byte-for-byte!)
    let expected = render_html_to_pdf(html, &RenderOptions::default()).expect("core render");

    // 2. Live POST /forms/chromium/convert/html (Gotenberg multipart/form-data)
    let boundary = "----RustGotenbergParityBoundary42";
    let mp = format!(
        "--{boundary}\r\n\
         Content-Disposition: form-data; name=\"files\"; filename=\"index.html\"\r\n\
         Content-Type: text/html\r\n\r\n\
         {html}\r\n\
         --{boundary}--\r\n"
    );
    let req = format!(
        "POST /forms/chromium/convert/html HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        mp.len(),
        mp
    );
    let t0 = Instant::now();
    let (status, head, gotenberg_pdf) = http_request(port, req.as_bytes());
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(status, 200, "Gotenberg endpoint failed: {head}");
    assert!(head.contains("Content-Type: application/pdf"));
    assert_eq!(
        gotenberg_pdf, expected.bytes,
        "HTTP Gotenberg PDF bytes must match in-process core byte-for-byte"
    );
    let info = inspect_pdf(&gotenberg_pdf).expect("inspect gotenberg pdf");
    assert_eq!(info.page_count, 1);
    assert_eq!(info.link_count, 1);
    assert!(
        gotenberg_pdf.len() < 45_000,
        "subsetted PDF too large: {} B",
        gotenberg_pdf.len()
    );
    let _ = elapsed_ms;

    // 3. Live POST /render (raw text/html)
    let raw_req = format!(
        "POST /render HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        html.len(),
        html
    );
    let (status, _, raw_pdf) = http_request(port, raw_req.as_bytes());
    assert_eq!(status, 200);
    assert_eq!(raw_pdf, expected.bytes);

    // 3b. Live Gotenberg multipart with `pdfa=PDF/A-3b`
    let mp_pdfa = format!(
        "--{boundary}\r\n\
         Content-Disposition: form-data; name=\"files\"; filename=\"index.html\"\r\n\
         Content-Type: text/html\r\n\r\n\
         {html}\r\n\
         --{boundary}\r\n\
         Content-Disposition: form-data; name=\"pdfa\"\r\n\r\n\
         PDF/A-3b\r\n\
         --{boundary}--\r\n"
    );
    let req_pdfa = format!(
        "POST /forms/chromium/convert/html HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        mp_pdfa.len(),
        mp_pdfa
    );
    let (status_pa, _, pdfa_bytes) = http_request(port, req_pdfa.as_bytes());
    assert_eq!(status_pa, 200);
    let pdfa_info = inspect_pdf(&pdfa_bytes).expect("inspect pdfa3 server pdf");
    assert!(pdfa_info.has_xmp_metadata);
    assert!(pdfa_info.has_output_intent);
    assert!(pdfa_info.has_trailer_id);
    assert_eq!(pdfa_info.unembedded_font_count, 0);

    let _ = child.kill();
    let _ = child.wait();

    // 4. CLI `--attach` + `--attach-mime` + `--pdfa3` end-to-end verification
    let tmp = std::env::temp_dir().join(format!("html-css-pdf-cli-test-{port}"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir tmp");
    let html_file = tmp.join("inv.html");
    let xml_file = tmp.join("factur-x.xml");
    let out_pdf = tmp.join("inv.pdf");
    std::fs::write(&html_file, html).expect("write html");
    std::fs::write(
        &xml_file,
        b"<CrossIndustryInvoice><ID>1</ID></CrossIndustryInvoice>",
    )
    .expect("write xml");

    let out = Command::new(bin)
        .args([
            "render",
            html_file.to_str().expect("utf8 path"),
            "-o",
            out_pdf.to_str().expect("utf8 path"),
            "--attach",
            xml_file.to_str().expect("utf8 path"),
            "--attach-mime",
            "application/xml",
            "--pdfa3",
        ])
        .output()
        .expect("run cli render --attach --pdfa3");
    assert!(
        out.status.success(),
        "cli render --attach --pdfa3 failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let attached_bytes = std::fs::read(&out_pdf).expect("read out pdf");
    let attached_info = inspect_pdf(&attached_bytes).expect("inspect attached pdf");
    assert_eq!(attached_info.attachment_count, 1);
    assert_eq!(attached_info.link_count, 1);
    assert!(attached_info.has_xmp_metadata);
    assert!(attached_info.has_output_intent);
    assert!(attached_info.has_trailer_id);
    assert_eq!(attached_info.unembedded_font_count, 0);

    let _ = std::fs::remove_dir_all(&tmp);
}
