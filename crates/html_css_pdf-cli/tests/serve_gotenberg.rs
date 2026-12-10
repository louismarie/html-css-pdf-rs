#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use html_css_pdf_core::{
    build_cii_xml, extract_embedded_file, inspect_pdf, md5_hex, render_html_to_pdf,
    validate_facturx_pdf, FacturXInvoiceData, FacturXLineItem, FacturXProfile, RenderOptions,
};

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

    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn gotenberg_form_fields_headers_footers_scale_background_and_validation() {
    let bin = env!("CARGO_BIN_EXE_html-css-pdf-rs");
    let port = free_port();

    let mut child = Command::new(bin)
        .args(["serve", "--host", "127.0.0.1", "--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn html-css-pdf-rs serve");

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
    assert!(ready, "serve binary failed to become healthy");

    let post_multipart = |fields: &[(&str, Option<&str>, &str)]| -> (u16, String, Vec<u8>) {
        let boundary = "----GotenbergFormFieldsBoundary555";
        let mut mp = String::new();
        for &(name, filename, body) in fields {
            mp.push_str(&format!("--{boundary}\r\n"));
            if let Some(fname) = filename {
                mp.push_str(&format!(
                    "Content-Disposition: form-data; name=\"{name}\"; filename=\"{fname}\"\r\nContent-Type: text/html\r\n\r\n{body}\r\n"
                ));
            } else {
                mp.push_str(&format!(
                    "Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{body}\r\n"
                ));
            }
        }
        mp.push_str(&format!("--{boundary}--\r\n"));
        let req = format!(
            "POST /forms/chromium/convert/html HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            mp.len(),
            mp
        );
        http_request(port, req.as_bytes())
    };

    // 1. Custom 4in x 6in thermal label + landscape=true + custom margins
    let label_html = "<!doctype html><html><head><title>Thermal Label</title></head><body><h1>SHIP-4X6</h1></body></html>";
    let (status, _, pdf) = post_multipart(&[
        ("files", Some("index.html"), label_html),
        ("paperWidth", None, "4"),
        ("paperHeight", None, "6"),
        ("landscape", None, "true"),
        ("marginTop", None, "0.25"),
        ("marginBottom", None, "0.25"),
        ("marginLeft", None, "0.25"),
        ("marginRight", None, "0.25"),
    ]);
    assert_eq!(status, 200);
    let info = inspect_pdf(&pdf).expect("valid label pdf");
    assert_eq!(info.page_count, 1);
    let mb = info.media_boxes[0];
    // Landscape swaps 4x6 in (288x432 pt) -> 432x288 pt.
    assert!((mb[2] - 432.0).abs() < 0.5, "got width {}", mb[2]);
    assert!((mb[3] - 288.0).abs() < 0.5, "got height {}", mb[3]);

    // 2. preferCssPageSize=true lets @page { size: A4; } beat paperWidth/paperHeight
    let css_page_html = "<!doctype html><html><head><style>@page { size: A4; margin: 12mm; }</style></head><body><p>CSS Size Wins</p></body></html>";
    let (status, _, pdf_css) = post_multipart(&[
        ("files", Some("index.html"), css_page_html),
        ("paperWidth", None, "4"),
        ("paperHeight", None, "6"),
        ("preferCssPageSize", None, "true"),
    ]);
    assert_eq!(status, 200);
    let info_css = inspect_pdf(&pdf_css).expect("valid css-size pdf");
    let mb_css = info_css.media_boxes[0];
    assert!((mb_css[2] - 595.28).abs() < 0.5, "got width {}", mb_css[2]);
    assert!((mb_css[3] - 841.89).abs() < 0.5, "got height {}", mb_css[3]);

    // 3. header.html + footer.html with pageNumber/totalPages/title + pdfa=PDF/A-3b
    let multi_html = r#"<!doctype html><html><head><title>Annual Audit</title><style>
        @page { size: A4; margin: 22mm 16mm; }
        .pb { page-break-before: always; }
        .card { background: #dbeafe; padding: 12pt; }
    </style></head><body>
        <div class="card"><h1>Section 1</h1></div>
        <div class="pb"><div class="card"><h1>Section 2</h1></div></div>
    </body></html>"#;
    let hdr_html =
        r#"<div style="font-size:8pt;color:#475569;">HDR: <span class="title"></span></div>"#;
    let ftr_html = r#"<div style="font-size:8pt;text-align:center;">FTR Page <span class="pageNumber"></span> of <span class="totalPages"></span></div>"#;
    let (status, _, pdf_hf) = post_multipart(&[
        ("files", Some("index.html"), multi_html),
        ("files", Some("header.html"), hdr_html),
        ("files", Some("footer.html"), ftr_html),
        ("pdfa", None, "PDF/A-3b"),
    ]);
    assert_eq!(status, 200);
    let info_hf = inspect_pdf(&pdf_hf).expect("valid hf pdf");
    assert_eq!(info_hf.page_count, 2);
    assert!(info_hf.has_xmp_metadata);
    assert!(info_hf.has_output_intent);
    assert_eq!(info_hf.unembedded_font_count, 0);
    // Verify header & footer text are extracted cleanly via pdftotext if installed
    let tmp_hf = std::env::temp_dir().join(format!("hcp-gotenberg-hf-{port}.pdf"));
    std::fs::write(&tmp_hf, &pdf_hf).expect("write tmp hf");
    if let Ok(out) = Command::new("pdftotext").arg(&tmp_hf).arg("-").output() {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            assert!(txt.contains("HDR: Annual Audit"), "missing header: {txt}");
            assert!(txt.contains("FTR Page 1 of 2"), "missing footer p1: {txt}");
            assert!(txt.contains("FTR Page 2 of 2"), "missing footer p2: {txt}");
        }
    }
    let _ = std::fs::remove_file(&tmp_hf);

    // 4. printBackground=false suppresses background fills vs printBackground=true
    let (status_bg_on, _, pdf_bg_on) = post_multipart(&[
        ("files", Some("index.html"), multi_html),
        ("printBackground", None, "true"),
    ]);
    let (status_bg_off, _, pdf_bg_off) = post_multipart(&[
        ("files", Some("index.html"), multi_html),
        ("printBackground", None, "false"),
    ]);
    assert_eq!(status_bg_on, 200);
    assert_eq!(status_bg_off, 200);
    let info_on = inspect_pdf(&pdf_bg_on).expect("bg on pdf");
    let info_off = inspect_pdf(&pdf_bg_off).expect("bg off pdf");
    assert!(
        info_on.vector_op_count > info_off.vector_op_count,
        "printBackground=false should omit box background rects ({} vs {})",
        info_on.vector_op_count,
        info_off.vector_op_count
    );

    // 5. scale=0.75 succeeds and emits cm transform; out-of-range scale=5.0 returns 400
    let (status_sc, _, pdf_sc) = post_multipart(&[
        ("files", Some("index.html"), label_html),
        ("scale", None, "0.75"),
    ]);
    assert_eq!(status_sc, 200);
    assert!(String::from_utf8_lossy(&pdf_sc).contains("0.75 0 0 0.75"));

    let (status_bad_scale, _, _) = post_multipart(&[
        ("files", Some("index.html"), label_html),
        ("scale", None, "5.0"),
    ]);
    assert_eq!(status_bad_scale, 400);

    let (status_bad_pw, _, _) = post_multipart(&[
        ("files", Some("index.html"), label_html),
        ("paperWidth", None, "not-a-number"),
    ]);
    assert_eq!(status_bad_pw, 400);

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn cli_merge_and_gotenberg_pdfengines_merge_three_mixed_docs_poppler_zero_stderr() {
    let bin = env!("CARGO_BIN_EXE_html-css-pdf-rs");
    let port = free_port();
    let tmp = std::env::temp_dir().join(format!("html-css-pdf-merge-test-{port}"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir tmp");

    // Render 3 distinct HTML documents: Portrait A4, Landscape A4, Portrait Letter
    let docs = [
        (
            "1_portrait_a4.html",
            "1_portrait_a4.pdf",
            r#"<!doctype html><html><head><title>Doc One</title><style>
                @page { size: A4; margin: 14mm; }
                body { font-family: Helvetica, Arial, sans-serif; }
            </style></head><body><h1>MERGE_DOC_ONE_PORTRAIT</h1><p>Executive cover €1,250.00</p></body></html>"#,
        ),
        (
            "2_landscape_a4.html",
            "2_landscape_a4.pdf",
            r#"<!doctype html><html><head><title>Doc Two</title><style>
                @page { size: A4 landscape; margin: 12mm; }
                body { font-family: Georgia, serif; }
            </style></head><body><h1>MERGE_DOC_TWO_LANDSCAPE</h1><p>Quarterly wide ledger ✓</p></body></html>"#,
        ),
        (
            "3_letter_rtl.html",
            "3_letter_rtl.pdf",
            r#"<!doctype html><html><head><title>Doc Three</title><style>
                @page { size: Letter; margin: 15mm; }
                body { font-family: "Liberation Sans", "DejaVu Sans", sans-serif; }
            </style></head><body dir="rtl"><h1>MERGE_DOC_THREE_LETTER</h1><p>חשבונית 1,250.00 EUR</p></body></html>"#,
        ),
    ];

    let mut pdf_paths = Vec::new();
    let mut pdf_bytes = Vec::new();
    for (hname, pname, html) in docs {
        let hp = tmp.join(hname);
        let pp = tmp.join(pname);
        std::fs::write(&hp, html).expect("write html");
        let out = Command::new(bin)
            .args([
                "render",
                hp.to_str().expect("utf8"),
                "-o",
                pp.to_str().expect("utf8"),
            ])
            .output()
            .expect("render doc");
        assert!(
            out.status.success(),
            "render failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        pdf_bytes.push((pname, std::fs::read(&pp).expect("read pdf")));
        pdf_paths.push(pp);
    }

    // 1. CLI `html-css-pdf-rs merge` end-to-end
    let cli_merged_path = tmp.join("cli_merged.pdf");
    let merge_out = Command::new(bin)
        .args([
            "merge",
            pdf_paths[0].to_str().expect("utf8"),
            pdf_paths[1].to_str().expect("utf8"),
            pdf_paths[2].to_str().expect("utf8"),
            "-o",
            cli_merged_path.to_str().expect("utf8"),
        ])
        .output()
        .expect("run cli merge");
    assert!(
        merge_out.status.success(),
        "cli merge failed: {}",
        String::from_utf8_lossy(&merge_out.stderr)
    );
    let cli_merged = std::fs::read(&cli_merged_path).expect("read cli merged");
    let cli_info = inspect_pdf(&cli_merged).expect("inspect cli merged");
    assert_eq!(cli_info.page_count, 3);
    assert!(cli_info.has_outlines);
    assert_eq!(cli_info.outline_count, 3);
    assert!((cli_info.media_boxes[0][2] - 595.28).abs() < 0.5);
    assert!((cli_info.media_boxes[1][2] - 841.89).abs() < 0.5);
    assert!((cli_info.media_boxes[2][2] - 612.0).abs() < 0.5);

    // Verify Poppler `pdfinfo` + `pdftotext` ZERO stderr on CLI merged PDF
    if let Ok(pi) = Command::new("pdfinfo").arg(&cli_merged_path).output() {
        assert!(pi.status.success(), "pdfinfo failed on cli merged pdf");
        assert!(
            pi.stderr.is_empty(),
            "pdfinfo emitted stderr on cli merged pdf: {}",
            String::from_utf8_lossy(&pi.stderr)
        );
        let stdout = String::from_utf8_lossy(&pi.stdout);
        assert!(
            stdout.contains("Pages:") && stdout.contains('3'),
            "{stdout}"
        );
    }
    if let Ok(pt) = Command::new("pdftotext")
        .arg(&cli_merged_path)
        .arg("-")
        .output()
    {
        assert!(pt.status.success(), "pdftotext failed on cli merged pdf");
        assert!(
            pt.stderr.is_empty(),
            "pdftotext emitted stderr on cli merged pdf: {}",
            String::from_utf8_lossy(&pt.stderr)
        );
        let txt = String::from_utf8_lossy(&pt.stdout);
        assert!(txt.contains("MERGE_DOC_ONE_PORTRAIT"), "{txt}");
        assert!(txt.contains("MERGE_DOC_TWO_LANDSCAPE"), "{txt}");
        assert!(txt.contains("MERGE_DOC_THREE_LETTER"), "{txt}");
    }

    // 2. Gotenberg `POST /forms/pdfengines/merge` end-to-end
    let mut child = Command::new(bin)
        .args(["serve", "--host", "127.0.0.1", "--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn serve for merge");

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
    assert!(ready, "serve binary failed to become healthy");

    // Upload in REVERSE order (3, 1, 2) to verify Gotenberg lexicographic filename sorting!
    let boundary = "----GotenbergMergeBoundary999";
    let mut mp_body: Vec<u8> = Vec::new();
    for &idx in &[2usize, 0, 1] {
        let (fname, ref data) = pdf_bytes[idx];
        mp_body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        mp_body.extend_from_slice(
            format!(
                "Content-Disposition: form-data; name=\"files\"; filename=\"{fname}\"\r\nContent-Type: application/pdf\r\n\r\n"
            )
            .as_bytes(),
        );
        mp_body.extend_from_slice(data);
        mp_body.extend_from_slice(b"\r\n");
    }
    mp_body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());

    let mut http_req = format!(
        "POST /forms/pdfengines/merge HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        mp_body.len()
    )
    .into_bytes();
    http_req.extend_from_slice(&mp_body);
    let (status, hdrs, http_merged) = http_request(port, &http_req);
    assert_eq!(status, 200, "merge endpoint returned {status}: {hdrs}");
    assert!(
        hdrs.to_ascii_lowercase().contains("x-page-count: 3"),
        "expected X-Page-Count: 3 in {hdrs}"
    );
    assert_eq!(
        http_merged, cli_merged,
        "Gotenberg lexicographic merge must match CLI 1,2,3 merge byte-for-byte"
    );

    // Verify 400 on corrupt PDF upload & non-multipart request
    let bad_mp = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"bad.pdf\"\r\nContent-Type: application/pdf\r\n\r\nnot-a-pdf\r\n--{boundary}--\r\n"
    );
    let bad_req = format!(
        "POST /forms/pdfengines/merge HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{bad_mp}",
        bad_mp.len()
    );
    let (bad_status, _, _) = http_request(port, bad_req.as_bytes());
    assert_eq!(bad_status, 400);

    // Verify 413 Payload Too Large still enforced on `/forms/pdfengines/merge`
    let huge_req = format!(
        "POST /forms/pdfengines/merge HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: 999999999\r\nConnection: close\r\n\r\n"
    );
    let (huge_status, _, _) = http_request(port, huge_req.as_bytes());
    assert_eq!(huge_status, 413);

    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn cli_render_merge_and_gotenberg_serve_iso32000_encryption_poppler_live() {
    let bin = env!("CARGO_BIN_EXE_html-css-pdf-rs");
    let port = free_port();
    let tmp = std::env::temp_dir().join(format!("html-css-pdf-encrypt-test-{port}"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir tmp");

    let html_path = tmp.join("payslip.html");
    let enc_pdf = tmp.join("payslip_enc.pdf");
    let plain_pdf = tmp.join("plain.pdf");
    let merged_enc_pdf = tmp.join("merged_enc.pdf");
    let html = r#"<!doctype html><html><head><meta charset="utf-8"><title>Confidential Medical Record — Éclair</title>
        <style>@page { size: A4; margin: 14mm; } body { font-family: Helvetica, sans-serif; font-size: 10pt; }</style>
        </head><body><h1>PATIENT RECORD #MED-2026-991</h1><p>Patient: Clara Lindqvist · Balance: 4 250,00 €</p></body></html>"#;
    std::fs::write(&html_path, html).expect("write html");

    // 1. CLI render with --user-password --owner-password --no-print --no-copy
    let out = Command::new(bin)
        .args([
            "render",
            html_path.to_str().expect("utf8"),
            "-o",
            enc_pdf.to_str().expect("utf8"),
            "--user-password",
            "patient2026",
            "--owner-password",
            "hospitalAdmin!",
            "--no-print",
            "--no-copy",
        ])
        .output()
        .expect("run encrypted render");
    assert!(
        out.status.success(),
        "render failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let enc_bytes = std::fs::read(&enc_pdf).expect("read enc pdf");
    let enc_info = inspect_pdf(&enc_bytes).expect("inspect enc pdf");
    assert!(enc_info.is_encrypted);

    // 2. CLI merge with --user-password
    let out_plain = Command::new(bin)
        .args([
            "render",
            html_path.to_str().expect("utf8"),
            "-o",
            plain_pdf.to_str().expect("utf8"),
        ])
        .output()
        .expect("render plain");
    assert!(out_plain.status.success());
    let out_merge = Command::new(bin)
        .args([
            "merge",
            plain_pdf.to_str().expect("utf8"),
            plain_pdf.to_str().expect("utf8"),
            "-o",
            merged_enc_pdf.to_str().expect("utf8"),
            "--user-password",
            "mergeSecret99",
            "--no-print",
        ])
        .output()
        .expect("merge encrypted");
    assert!(
        out_merge.status.success(),
        "merge failed: {}",
        String::from_utf8_lossy(&out_merge.stderr)
    );

    // 3. Gotenberg HTTP serve with userPassword & ownerPassword
    let mut child = Command::new(bin)
        .args(["serve", "--host", "127.0.0.1", "--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn serve");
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
    assert!(ready, "serve binary failed to become healthy");

    let boundary = "----EncBoundary991";
    let body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"index.html\"\r\nContent-Type: text/html\r\n\r\n{html}\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"userPassword\"\r\n\r\nhttpUser42\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"ownerPassword\"\r\n\r\nhttpOwner99\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"noPrint\"\r\n\r\ntrue\r\n\
         --{boundary}--\r\n"
    );
    let req = format!(
        "POST /forms/chromium/convert/html HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let (status, _, http_enc_bytes) = http_request(port, req.as_bytes());
    assert_eq!(status, 200);
    let http_enc_pdf = tmp.join("http_enc.pdf");
    std::fs::write(&http_enc_pdf, &http_enc_bytes).expect("write http enc");

    // 4. Verify LIVE with Poppler (wrong/missing password rejected, correct -upw succeeds with zero stderr)
    if Command::new("which")
        .arg("pdfinfo")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let no_pw = Command::new("pdfinfo")
            .arg(&enc_pdf)
            .output()
            .expect("pdfinfo no pw");
        assert!(
            !no_pw.status.success(),
            "encrypted PDF must fail without password"
        );

        let bad_pw = Command::new("pdfinfo")
            .args(["-upw", "wrong-pass"])
            .arg(&enc_pdf)
            .output()
            .expect("pdfinfo bad pw");
        assert!(
            !bad_pw.status.success(),
            "encrypted PDF must reject wrong password"
        );

        let ok_info = Command::new("pdfinfo")
            .args(["-upw", "patient2026"])
            .arg(&enc_pdf)
            .output()
            .expect("pdfinfo ok");
        assert!(ok_info.status.success());
        assert!(
            String::from_utf8_lossy(&ok_info.stderr).trim().is_empty(),
            "pdfinfo emitted stderr: {}",
            String::from_utf8_lossy(&ok_info.stderr)
        );
        let info_out = String::from_utf8_lossy(&ok_info.stdout);
        assert!(info_out.contains("Encrypted:") && info_out.contains("yes"));
        assert!(info_out.contains("print:no") && info_out.contains("copy:no"));

        let ok_txt = Command::new("pdftotext")
            .args(["-upw", "patient2026"])
            .arg(&enc_pdf)
            .arg("-")
            .output()
            .expect("pdftotext ok");
        assert!(ok_txt.status.success());
        assert!(String::from_utf8_lossy(&ok_txt.stderr).trim().is_empty());
        let txt = String::from_utf8_lossy(&ok_txt.stdout);
        assert!(txt.contains("PATIENT RECORD #MED-2026-991"));
        assert!(txt.contains("4 250,00 €"));

        // Verify merged encrypted PDF (2 pages) & HTTP encrypted PDF
        let m_info = Command::new("pdfinfo")
            .args(["-upw", "mergeSecret99"])
            .arg(&merged_enc_pdf)
            .output()
            .expect("pdfinfo merged");
        assert!(m_info.status.success());
        assert!(String::from_utf8_lossy(&m_info.stderr).trim().is_empty());
        let m_out = String::from_utf8_lossy(&m_info.stdout);
        assert!(m_out.contains("Pages:") && m_out.contains("2"));
        assert!(m_out.contains("print:no"));

        let h_txt = Command::new("pdftotext")
            .args(["-upw", "httpUser42"])
            .arg(&http_enc_pdf)
            .arg("-")
            .output()
            .expect("pdftotext http enc");
        assert!(h_txt.status.success());
        assert!(String::from_utf8_lossy(&h_txt.stderr).trim().is_empty());
        assert!(String::from_utf8_lossy(&h_txt.stdout).contains("Clara Lindqvist"));
    }

    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn cli_render_and_gotenberg_serve_facturx_pdfa3b_poppler_and_roundtrip() {
    let bin = env!("CARGO_BIN_EXE_html-css-pdf-rs");
    let port = free_port();
    let tmp = std::env::temp_dir().join(format!("html_css_pdf_facturx_test_{port}"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir tmp");

    let html_path = tmp.join("invoice.html");
    let xml_path = tmp.join("factur-x.xml");
    let cli_pdf = tmp.join("facturx_cli.pdf");
    let http_pdf = tmp.join("facturx_http.pdf");

    let html = r#"<!doctype html><html><head><meta charset="utf-8"><title>Facture EN 16931 #FX-2026-100</title>
        <style>@page { size: A4; margin: 14mm; } body { font-family: Helvetica, Arial, sans-serif; }</style>
        </head><body><h1>Facture #FX-2026-100</h1><p>Total TTC : 2 400,00 €</p></body></html>"#;
    let xml = build_cii_xml(&FacturXInvoiceData {
        profile: FacturXProfile::En16931,
        invoice_id: "FX-2026-100".to_string(),
        issue_date_yyyymmdd: "20260415".to_string(),
        currency: "EUR".to_string(),
        seller_name: "Atelier Lumière SAS".to_string(),
        seller_vat_id: "FR82450123987".to_string(),
        seller_country: "FR".to_string(),
        buyer_name: "Nordwerk GmbH".to_string(),
        buyer_country: "DE".to_string(),
        tax_basis_total: 2000.0,
        tax_total: 400.0,
        grand_total: 2400.0,
        due_payable: 2400.0,
        lines: vec![FacturXLineItem {
            id: "1".to_string(),
            name: "Annual Cloud License".to_string(),
            quantity: 1.0,
            unit_code: "C62".to_string(),
            unit_price: 2000.0,
            vat_rate: 20.0,
            line_total: 2000.0,
        }],
    });
    std::fs::write(&html_path, html).expect("write html");
    std::fs::write(&xml_path, &xml).expect("write xml");

    // 1. CLI `--facturx-xml` + `--facturx-profile EN16931`
    let out = Command::new(bin)
        .args([
            "render",
            html_path.to_str().expect("utf8"),
            "-o",
            cli_pdf.to_str().expect("utf8"),
            "--facturx-xml",
            xml_path.to_str().expect("utf8"),
            "--facturx-profile",
            "EN16931",
        ])
        .output()
        .expect("run cli facturx");
    assert!(
        out.status.success(),
        "cli facturx failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let cli_bytes = std::fs::read(&cli_pdf).expect("read cli pdf");
    let rep = validate_facturx_pdf(&cli_bytes).expect("validate cli facturx pdf");
    assert_eq!(rep.profile, FacturXProfile::En16931);
    assert_eq!(rep.md5_hex, md5_hex(xml.as_bytes()));
    assert_eq!(
        extract_embedded_file(&cli_bytes, "factur-x.xml").expect("extract xml"),
        xml.as_bytes()
    );

    // Inspect CLI output prints Factur-X metadata
    let insp = Command::new(bin)
        .args(["inspect", cli_pdf.to_str().expect("utf8")])
        .output()
        .expect("inspect cli");
    assert!(insp.status.success());
    let insp_out = String::from_utf8_lossy(&insp.stdout);
    assert!(
        insp_out.contains("Factur-X:   yes (profile=EN 16931)"),
        "{insp_out}"
    );

    // 2. Gotenberg `POST /forms/chromium/convert/html` with `facturxXml`, `facturxProfile=EXTENDED`, `pdfa=PDF/A-3b`
    let mut child = Command::new(bin)
        .args(["serve", "--host", "127.0.0.1", "--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn serve for facturx");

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
    assert!(ready, "serve binary failed to become healthy");

    let boundary = "----GotenbergFacturXBoundary123";
    let mut mp_body: Vec<u8> = Vec::new();
    mp_body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    mp_body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"files\"; filename=\"index.html\"\r\nContent-Type: text/html\r\n\r\n",
    );
    mp_body.extend_from_slice(html.as_bytes());
    mp_body.extend_from_slice(format!("\r\n--{boundary}\r\n").as_bytes());
    mp_body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"facturxXml\"; filename=\"factur-x.xml\"\r\nContent-Type: text/xml\r\n\r\n",
    );
    mp_body.extend_from_slice(xml.as_bytes());
    mp_body.extend_from_slice(format!("\r\n--{boundary}\r\n").as_bytes());
    mp_body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"facturxProfile\"\r\n\r\nEXTENDED",
    );
    mp_body.extend_from_slice(format!("\r\n--{boundary}\r\n").as_bytes());
    mp_body.extend_from_slice(b"Content-Disposition: form-data; name=\"pdfa\"\r\n\r\nPDF/A-3b");
    mp_body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let mut conn = TcpStream::connect(("127.0.0.1", port)).expect("connect serve");
    let req_head = format!(
        "POST /forms/chromium/convert/html HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        mp_body.len()
    );
    conn.write_all(req_head.as_bytes()).expect("write head");
    conn.write_all(&mp_body).expect("write body");
    let mut resp = Vec::new();
    conn.read_to_end(&mut resp).expect("read resp");
    let sep = resp
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("http header sep");
    let head = String::from_utf8_lossy(&resp[..sep]);
    assert!(head.contains("200 OK"), "unexpected status: {head}");
    let http_bytes = &resp[sep + 4..];
    std::fs::write(&http_pdf, http_bytes).expect("write http pdf");

    let http_rep = validate_facturx_pdf(http_bytes).expect("validate http facturx pdf");
    assert_eq!(http_rep.profile, FacturXProfile::Extended);
    assert_eq!(
        extract_embedded_file(http_bytes, "factur-x.xml").expect("extract http xml"),
        xml.as_bytes()
    );

    // 3. Poppler zero-stderr (`pdfinfo`, `pdftotext`, `pdfdetach`) on both CLI and HTTP PDFs
    if Command::new("which")
        .arg("pdfinfo")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        for pdf_p in [&cli_pdf, &http_pdf] {
            let pi = Command::new("pdfinfo")
                .arg(pdf_p)
                .output()
                .expect("pdfinfo");
            assert!(pi.status.success());
            assert!(String::from_utf8_lossy(&pi.stderr).trim().is_empty());
            let pt = Command::new("pdftotext")
                .arg(pdf_p)
                .arg("-")
                .output()
                .expect("pdftotext");
            assert!(pt.status.success());
            assert!(String::from_utf8_lossy(&pt.stderr).trim().is_empty());
            assert!(String::from_utf8_lossy(&pt.stdout).contains("FX-2026-100"));
        }
    }
    if Command::new("which")
        .arg("pdfdetach")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let detached = tmp.join("detached.xml");
        let pd = Command::new("pdfdetach")
            .args(["-save", "1", "-o"])
            .arg(&detached)
            .arg(&cli_pdf)
            .output()
            .expect("pdfdetach");
        assert!(pd.status.success());
        assert!(String::from_utf8_lossy(&pd.stderr).trim().is_empty());
        assert_eq!(
            std::fs::read(&detached).expect("read detached"),
            xml.as_bytes()
        );
    }

    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn cli_validate_pdfa_split_and_encrypt_end_to_end() {
    let bin = env!("CARGO_BIN_EXE_html-css-pdf-rs");
    let port = free_port();
    let tmp = std::env::temp_dir().join(format!("html-css-pdf-pass13-cli-{port}"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir tmp");

    // 1. Render a Factur-X EN 16931 PDF/A-3b invoice and validate via `validate-pdfa --json --require-facturx`
    let inv_xml = build_cii_xml(&FacturXInvoiceData {
        profile: FacturXProfile::En16931,
        invoice_id: "CLI-FX-2026-77".to_string(),
        issue_date_yyyymmdd: "20260615".to_string(),
        currency: "EUR".to_string(),
        seller_name: "Soleil Components SAS".to_string(),
        seller_vat_id: "FR98765432100".to_string(),
        seller_country: "FR".to_string(),
        buyer_name: "Rhein Robotics GmbH".to_string(),
        buyer_country: "DE".to_string(),
        tax_basis_total: 4000.0,
        tax_total: 800.0,
        grand_total: 4800.0,
        due_payable: 4800.0,
        lines: vec![FacturXLineItem {
            id: "1".to_string(),
            name: "LiDAR Depth Module".to_string(),
            quantity: 4.0,
            unit_code: "C62".to_string(),
            unit_price: 1000.0,
            vat_rate: 20.0,
            line_total: 4000.0,
        }],
    });
    let xml_path = tmp.join("factur-x.xml");
    let inv_html_path = tmp.join("inv.html");
    let inv_pdf_path = tmp.join("inv.pdf");
    std::fs::write(&xml_path, &inv_xml).expect("write xml");
    std::fs::write(
        &inv_html_path,
        "<!doctype html><html><body><h1>Invoice CLI-FX-2026-77</h1><p>4800.00 EUR</p></body></html>",
    )
    .expect("write html");

    let render_out = Command::new(bin)
        .args([
            "render",
            inv_html_path.to_str().expect("utf8"),
            "-o",
            inv_pdf_path.to_str().expect("utf8"),
            "--facturx-xml",
            xml_path.to_str().expect("utf8"),
            "--facturx-profile",
            "EN16931",
        ])
        .output()
        .expect("render facturx");
    assert!(
        render_out.status.success(),
        "render failed: {}",
        String::from_utf8_lossy(&render_out.stderr)
    );

    let val_out = Command::new(bin)
        .args([
            "validate-pdfa",
            inv_pdf_path.to_str().expect("utf8"),
            "--json",
            "--require-facturx",
        ])
        .output()
        .expect("validate-pdfa");
    assert!(
        val_out.status.success(),
        "validate-pdfa failed: {}",
        String::from_utf8_lossy(&val_out.stderr)
    );
    let rep_json: serde_json::Value =
        serde_json::from_slice(&val_out.stdout).expect("parse validate-pdfa json");
    assert_eq!(rep_json["valid"], true);
    assert_eq!(rep_json["is_pdfa3b"], true);
    assert_eq!(rep_json["is_facturx"], true);
    assert_eq!(rep_json["invoice_id"], "CLI-FX-2026-77");

    // 2. Negative corruption test: tamper `/AF [` -> `/XX [` and assert `validate-pdfa` exits non-zero
    let mut corrupted = std::fs::read(&inv_pdf_path).expect("read inv pdf");
    let af_pos = corrupted
        .windows(5)
        .position(|w| w == b"/AF [")
        .expect("find /AF [");
    corrupted[af_pos + 1] = b'X';
    corrupted[af_pos + 2] = b'X';
    let bad_pdf_path = tmp.join("corrupted.pdf");
    std::fs::write(&bad_pdf_path, &corrupted).expect("write corrupted");
    let bad_val = Command::new(bin)
        .args([
            "validate-pdfa",
            bad_pdf_path.to_str().expect("utf8"),
            "--json",
        ])
        .output()
        .expect("validate corrupted");
    assert!(!bad_val.status.success());
    let bad_json: serde_json::Value =
        serde_json::from_slice(&bad_val.stdout).expect("parse corrupted json");
    assert_eq!(bad_json["valid"], false);

    // 3. CLI `split --ranges 1-2,4` and `encrypt`
    let multi_html_path = tmp.join("multi.html");
    let multi_pdf_path = tmp.join("multi.pdf");
    let split_pdf_path = tmp.join("split.pdf");
    let enc_pdf_path = tmp.join("enc.pdf");
    std::fs::write(
        &multi_html_path,
        "<!doctype html><html><head><style>.p{page-break-after:always;}</style></head><body>\
         <div class=\"p\">P1_ONE</div><div class=\"p\">P2_TWO</div>\
         <div class=\"p\">P3_THREE</div><div>P4_FOUR</div></body></html>",
    )
    .expect("write multi");
    let r = Command::new(bin)
        .args([
            "render",
            multi_html_path.to_str().expect("utf8"),
            "-o",
            multi_pdf_path.to_str().expect("utf8"),
        ])
        .output()
        .expect("render multi");
    assert!(r.status.success());

    let sp = Command::new(bin)
        .args([
            "split",
            multi_pdf_path.to_str().expect("utf8"),
            "--ranges",
            "1-2,4",
            "-o",
            split_pdf_path.to_str().expect("utf8"),
        ])
        .output()
        .expect("cli split");
    assert!(
        sp.status.success(),
        "cli split failed: {}",
        String::from_utf8_lossy(&sp.stderr)
    );
    assert_eq!(
        inspect_pdf(&std::fs::read(&split_pdf_path).expect("read split"))
            .expect("inspect split")
            .page_count,
        3
    );

    let en = Command::new(bin)
        .args([
            "encrypt",
            split_pdf_path.to_str().expect("utf8"),
            "-o",
            enc_pdf_path.to_str().expect("utf8"),
            "--user-password",
            "cli-secret",
            "--no-copy",
        ])
        .output()
        .expect("cli encrypt");
    assert!(
        en.status.success(),
        "cli encrypt failed: {}",
        String::from_utf8_lossy(&en.stderr)
    );
    assert!(
        inspect_pdf(&std::fs::read(&enc_pdf_path).expect("read enc"))
            .expect("inspect enc")
            .is_encrypted
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn cli_pdfua_validate_seal_verify_and_gotenberg_pdfua_end_to_end() {
    let bin = env!("CARGO_BIN_EXE_html-css-pdf-rs");
    let tmp = std::env::temp_dir().join(format!("html-css-pdf-pass14-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir");

    let tiny_png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
    let good_html = format!(
        r#"<!doctype html><html lang="en-US"><head><meta charset="utf-8"><title>Accessible Certificate</title></head>
        <body><h1>Certificate of Accessibility</h1><h2>Compliance Summary</h2>
        <p>Verified against <a href="https://example.org/pdfua">ISO 14289-1</a>.</p>
        <ul><li>Tagged headings</li><li>Alternative text</li></ul>
        <figure><img src="{tiny_png}" width="24" height="24" alt="Official compliance badge"><figcaption>Badge</figcaption></figure>
        </body></html>"#
    );
    let bad_html = format!(
        r#"<!doctype html><html lang="en-US"><head><meta charset="utf-8"><title>Missing Alt</title></head>
        <body><h1>Report</h1><h4>Skipped Heading</h4><img src="{tiny_png}" width="24" height="24"></body></html>"#
    );

    let good_html_path = tmp.join("good.html");
    let bad_html_path = tmp.join("bad.html");
    let good_pdf = tmp.join("good.pdf");
    let bad_pdf = tmp.join("bad.pdf");
    let sealed_pdf = tmp.join("sealed.pdf");
    let tampered_pdf = tmp.join("tampered.pdf");
    std::fs::write(&good_html_path, &good_html).expect("write good html");
    std::fs::write(&bad_html_path, &bad_html).expect("write bad html");

    // 1. CLI `render --pdfua` + `validate-pdfua --json` (PASS)
    let r1 = Command::new(bin)
        .args([
            "render",
            good_html_path.to_str().expect("utf8"),
            "-o",
            good_pdf.to_str().expect("utf8"),
            "--pdfua",
        ])
        .output()
        .expect("render --pdfua");
    assert!(
        r1.status.success(),
        "{}",
        String::from_utf8_lossy(&r1.stderr)
    );

    let v1 = Command::new(bin)
        .args(["validate-pdfua", good_pdf.to_str().expect("utf8"), "--json"])
        .output()
        .expect("validate-pdfua good");
    assert!(
        v1.status.success(),
        "{}",
        String::from_utf8_lossy(&v1.stderr)
    );
    let v1_json: serde_json::Value = serde_json::from_slice(&v1.stdout).expect("parse json");
    assert_eq!(v1_json["valid"], serde_json::json!(true));
    assert_eq!(v1_json["is_pdfua1"], serde_json::json!(true));
    assert_eq!(v1_json["lang"], serde_json::json!("en-US"));
    assert_eq!(v1_json["figures_missing_alt"], serde_json::json!(0));

    // 2. CLI `render --tagged` (alias) on missing-alt + skipped H1->H4 -> `validate-pdfua --json` (FAIL)
    let r2 = Command::new(bin)
        .args([
            "render",
            bad_html_path.to_str().expect("utf8"),
            "-o",
            bad_pdf.to_str().expect("utf8"),
            "--tagged",
        ])
        .output()
        .expect("render --tagged");
    assert!(r2.status.success());

    let v2 = Command::new(bin)
        .args(["validate-pdfua", bad_pdf.to_str().expect("utf8"), "--json"])
        .output()
        .expect("validate-pdfua bad");
    assert!(
        !v2.status.success(),
        "missing /Alt must fail validate-pdfua"
    );
    let v2_json: serde_json::Value = serde_json::from_slice(&v2.stdout).expect("parse bad json");
    assert_eq!(v2_json["valid"], serde_json::json!(false));
    assert_eq!(v2_json["figures_missing_alt"], serde_json::json!(1));
    assert_eq!(
        v2_json["heading_hierarchy_monotonic"],
        serde_json::json!(false)
    );

    // 3. CLI `seal` + `verify-seal --json` (INTACT) + 1-byte tamper (REJECTED)
    let sl = Command::new(bin)
        .args([
            "seal",
            good_pdf.to_str().expect("utf8"),
            "-o",
            sealed_pdf.to_str().expect("utf8"),
            "--signer",
            "Pass14 Auditor",
            "--reason",
            "Integrity Test",
        ])
        .output()
        .expect("cli seal");
    assert!(
        sl.status.success(),
        "{}",
        String::from_utf8_lossy(&sl.stderr)
    );

    let vs1 = Command::new(bin)
        .args(["verify-seal", sealed_pdf.to_str().expect("utf8"), "--json"])
        .output()
        .expect("verify-seal intact");
    assert!(
        vs1.status.success(),
        "{}",
        String::from_utf8_lossy(&vs1.stderr)
    );
    let vs1_json: serde_json::Value = serde_json::from_slice(&vs1.stdout).expect("seal json");
    assert_eq!(vs1_json["valid"], serde_json::json!(true));
    assert_eq!(vs1_json["tampered"], serde_json::json!(false));
    assert_eq!(vs1_json["signer"], serde_json::json!("Pass14 Auditor"));

    // Flip 1 byte in sealed PDF and confirm verify-seal exits non-zero with tampered=true
    let mut tampered_bytes = std::fs::read(&sealed_pdf).expect("read sealed");
    tampered_bytes[120] ^= 0x01;
    std::fs::write(&tampered_pdf, &tampered_bytes).expect("write tampered");
    let vs2 = Command::new(bin)
        .args([
            "verify-seal",
            tampered_pdf.to_str().expect("utf8"),
            "--json",
        ])
        .output()
        .expect("verify-seal tampered");
    assert!(!vs2.status.success(), "tampered PDF must fail verify-seal");
    let vs2_json: serde_json::Value = serde_json::from_slice(&vs2.stdout).expect("tamper json");
    assert_eq!(vs2_json["valid"], serde_json::json!(false));
    assert_eq!(vs2_json["tampered"], serde_json::json!(true));

    // 4. Gotenberg HTTP `POST /forms/chromium/convert/html` with `pdfua=true` and `seal=true`
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind free port");
    let port = listener.local_addr().expect("addr").port();
    drop(listener);
    let mut child = Command::new(bin)
        .args(["serve", "--host", "127.0.0.1", "--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn serve");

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
    assert!(ready, "serve failed to boot");

    let boundary = "----Pass14PdfUaSealBoundary";
    let mut mp = Vec::new();
    mp.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    mp.extend_from_slice(b"Content-Disposition: form-data; name=\"files\"; filename=\"index.html\"\r\nContent-Type: text/html\r\n\r\n");
    mp.extend_from_slice(good_html.as_bytes());
    mp.extend_from_slice(format!("\r\n--{boundary}\r\n").as_bytes());
    mp.extend_from_slice(b"Content-Disposition: form-data; name=\"pdfua\"\r\n\r\ntrue");
    mp.extend_from_slice(format!("\r\n--{boundary}\r\n").as_bytes());
    mp.extend_from_slice(b"Content-Disposition: form-data; name=\"seal\"\r\n\r\ntrue");
    mp.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let mut conn = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    let req = format!(
        "POST /forms/chromium/convert/html HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        mp.len()
    );
    conn.write_all(req.as_bytes()).expect("write head");
    conn.write_all(&mp).expect("write body");
    let mut resp = Vec::new();
    conn.read_to_end(&mut resp).expect("read resp");
    let _ = child.kill();
    let _ = child.wait();

    let sep = resp
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("http sep");
    let head = String::from_utf8_lossy(&resp[..sep]);
    assert!(head.contains("200 OK"), "unexpected response: {head}");
    let pdf_body = &resp[sep + 4..];
    assert!(html_css_pdf_core::validate_pdfua(pdf_body).is_pdfua1);
    assert!(html_css_pdf_core::verify_pdf_seal(pdf_body).valid);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn cli_stamp_and_gotenberg_pdfengines_stamp_watermark_bates_poppler_live() {
    let bin = env!("CARGO_BIN_EXE_html-css-pdf-rs");
    let tmp = std::env::temp_dir().join(format!("hcp-cli-stamp-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir");

    let html_a = tmp.join("exhibit_a.html");
    let html_b = tmp.join("exhibit_b.html");
    let pdf_a = tmp.join("exhibit_a.pdf");
    let pdf_b = tmp.join("exhibit_b.pdf");
    let stamped_cli = tmp.join("bundle_stamped_cli.pdf");

    std::fs::write(
        &html_a,
        "<!doctype html><html><body><h1>Exhibit A — Production Agreement</h1><p>Page 1 discovery text.</p><div style='page-break-before:always'><h2>Schedule 1</h2><p>Page 2 schedule text.</p></div></body></html>",
    )
    .expect("write html_a");
    std::fs::write(
        &html_b,
        "<!doctype html><html><body><h1>Exhibit B — Wire Ledger</h1><p>Page 3 ledger.</p><div style='page-break-before:always'><p>Page 4 reconciliation.</p></div><div style='page-break-before:always'><p>Page 5 attestation.</p></div></body></html>",
    )
    .expect("write html_b");

    // 1. Render both source PDFs via CLI
    for (src, dst) in [(&html_a, &pdf_a), (&html_b, &pdf_b)] {
        let out = Command::new(bin)
            .args(["render", src.to_str().unwrap(), "-o", dst.to_str().unwrap()])
            .output()
            .expect("cli render");
        assert!(
            out.status.success(),
            "render failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // 2. CLI `html-css-pdf-rs stamp` merging & stamping EXH-000001..EXH-000005 + diagonal CONFIDENTIAL watermark
    let stamp_out = Command::new(bin)
        .args([
            "stamp",
            pdf_a.to_str().unwrap(),
            pdf_b.to_str().unwrap(),
            "-o",
            stamped_cli.to_str().unwrap(),
            "--watermark",
            "CONFIDENTIAL",
            "--angle",
            "45",
            "--opacity",
            "0.15",
            "--color",
            "#dc2626",
            "--bates-prefix",
            "EXH-",
            "--bates-start",
            "1",
            "--bates-digits",
            "6",
            "--position",
            "bottom-right",
        ])
        .output()
        .expect("cli stamp");
    assert!(
        stamp_out.status.success(),
        "cli stamp failed: {}",
        String::from_utf8_lossy(&stamp_out.stderr)
    );
    let cli_bytes = std::fs::read(&stamped_cli).expect("read cli stamped");
    let cli_info = html_css_pdf_core::inspect_pdf(&cli_bytes).expect("inspect cli stamped");
    assert_eq!(cli_info.page_count, 5);
    assert!(cli_info.extgstate_count >= 1);
    let cli_lossy = String::from_utf8_lossy(&cli_bytes);
    assert!(cli_lossy.contains("/ca 0.15"));
    assert!(cli_lossy.contains("/CA 0.15"));

    // 3. Boot `serve` and exercise Gotenberg `POST /forms/pdfengines/stamp`
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind port");
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let mut child = Command::new(bin)
        .args(["serve", "--host", "127.0.0.1", "--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn serve");

    let mut ready = false;
    for _ in 0..200 {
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
        thread::sleep(Duration::from_millis(50));
    }
    assert!(ready, "serve failed to boot for stamp endpoint test");

    let bytes_a = std::fs::read(&pdf_a).expect("read pdf_a");
    let bytes_b = std::fs::read(&pdf_b).expect("read pdf_b");
    let boundary = "----Pass16StampGotenbergBoundary";
    let mut mp = Vec::new();
    mp.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"01_exhibit_a.pdf\"\r\nContent-Type: application/pdf\r\n\r\n"
        )
        .as_bytes(),
    );
    mp.extend_from_slice(&bytes_a);
    mp.extend_from_slice(
        format!(
            "\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"02_exhibit_b.pdf\"\r\nContent-Type: application/pdf\r\n\r\n"
        )
        .as_bytes(),
    );
    mp.extend_from_slice(&bytes_b);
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
        mp.extend_from_slice(
            format!("\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}")
                .as_bytes(),
        );
    }
    mp.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let mut conn = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    let req = format!(
        "POST /forms/pdfengines/stamp HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        mp.len()
    );
    conn.write_all(req.as_bytes()).expect("write head");
    conn.write_all(&mp).expect("write body");
    let mut resp = Vec::new();
    conn.read_to_end(&mut resp).expect("read resp");
    let _ = child.kill();
    let _ = child.wait();

    let sep = resp
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("http sep");
    let head = String::from_utf8_lossy(&resp[..sep]);
    assert!(head.contains("200 OK"), "unexpected stamp response: {head}");
    assert!(head.contains("X-Page-Count: 5"));
    let http_bytes = &resp[sep + 4..];
    let http_pdf = tmp.join("bundle_stamped_http.pdf");
    std::fs::write(&http_pdf, http_bytes).expect("write http pdf");

    // 4. Live Poppler verification on BOTH CLI and Gotenberg stamped PDFs (zero stderr + EXH-000001..EXH-000005)
    if Command::new("which")
        .arg("pdftotext")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        for path in [&stamped_cli, &http_pdf] {
            let pinfo = Command::new("pdfinfo").arg(path).output().expect("pdfinfo");
            assert!(pinfo.status.success());
            assert!(
                pinfo.stderr.is_empty(),
                "pdfinfo stderr on {}: {}",
                path.display(),
                String::from_utf8_lossy(&pinfo.stderr)
            );
            let ptxt = Command::new("pdftotext")
                .arg(path)
                .arg("-")
                .output()
                .expect("pdftotext");
            assert!(ptxt.status.success());
            assert!(
                ptxt.stderr.is_empty(),
                "pdftotext stderr on {}: {}",
                path.display(),
                String::from_utf8_lossy(&ptxt.stderr)
            );
            let txt = String::from_utf8_lossy(&ptxt.stdout);
            for n in 1..=5 {
                let bates = format!("EXH-{n:06}");
                assert!(
                    txt.contains(&bates),
                    "missing {bates} in {} pdftotext:\n{txt}",
                    path.display()
                );
            }
            assert!(txt.contains("Exhibit A"));
            assert!(txt.contains("Page 5 attestation"));
        }
    }

    let _ = std::fs::remove_dir_all(&tmp);
}
