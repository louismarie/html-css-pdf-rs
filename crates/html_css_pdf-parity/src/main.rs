#![forbid(unsafe_code)]

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command as SysCommand, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use html_css_pdf_core::{
    extract_embedded_file, inspect_navigation, inspect_pdf, render_html_to_pdf,
    render_html_to_pdf_with_cache, validate_facturx_pdf, validate_pdfa3, validate_pdfua,
    verify_pdf_seal, Attachment, BatesOptions, BatesPosition, FacturXConfig, FacturXProfile,
    FontCache, PdfEncryption, PdfSealOptions, PdfStampOptions, RenderOptions, WatermarkOptions,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Parser)]
#[command(name = "html_css_pdf-parity")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run all recorded parity fixtures (optionally side-by-side against real headless Chromium)
    Verify {
        #[arg(long)]
        strict: bool,
        #[arg(long)]
        live_oracle: bool,
    },
    /// Run 100-render latency + 20-page stress benchmark comparing Chromium vs html-css-pdf-rs
    Bench,
    /// Boot `html-css-pdf-rs serve` and run a concurrent 200-request Gotenberg multipart load test
    BenchServer {
        /// Total number of concurrent HTTP requests to fire
        #[arg(long, default_value_t = 200)]
        requests: usize,
        /// Number of parallel worker threads
        #[arg(long, default_value_t = 8)]
        threads: usize,
    },
}

#[derive(Debug, Deserialize)]
struct Manifest {
    repo: String,
    upstream: String,
    cases: Vec<ManifestCase>,
}

#[derive(Debug, Deserialize)]
struct ManifestCase {
    id: String,
    description: String,
    fixture: String,
}

#[derive(Debug, Deserialize)]
struct FixtureAttachment {
    filename: String,
    mime_type: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    relationship: Option<String>,
    content_utf8: String,
}

#[derive(Debug, Deserialize)]
struct Fixture {
    #[serde(default)]
    page_size: String,
    expected_width_pt: Option<f64>,
    expected_height_pt: Option<f64>,
    #[serde(default = "default_pages")]
    expected_pages: usize,
    #[serde(default)]
    expect_vector_ops: bool,
    repeat_header_snippet: Option<String>,
    #[serde(default)]
    skip_oracle_margin_box_text: bool,
    #[serde(default)]
    pdfa3: bool,
    #[serde(default)]
    interactive_forms: bool,
    #[serde(default)]
    user_password: Option<String>,
    #[serde(default)]
    owner_password: Option<String>,
    #[serde(default)]
    no_print: bool,
    #[serde(default)]
    no_copy: bool,
    html: String,
    #[serde(default)]
    expected_text_snippets: Vec<String>,
    #[serde(default)]
    forbidden_text_snippets: Vec<String>,
    #[serde(default)]
    expected_min_links: Option<usize>,
    #[serde(default)]
    expected_min_internal_links: Option<usize>,
    #[serde(default)]
    expected_min_shadings: Option<usize>,
    #[serde(default)]
    expected_min_extgstates: Option<usize>,
    #[serde(default)]
    expected_min_outlines: Option<usize>,
    #[serde(default)]
    expected_attachments: Option<usize>,
    #[serde(default)]
    expected_pdf_strings: Vec<String>,
    #[serde(default)]
    forbidden_pdf_strings: Vec<String>,
    #[serde(default)]
    expected_pdfinfo_snippets: Vec<String>,
    #[serde(default)]
    attachments: Vec<FixtureAttachment>,
    #[serde(default)]
    facturx_xml: Option<String>,
    #[serde(default)]
    facturx_profile: Option<String>,
    #[serde(default, alias = "tagged")]
    pdfua: bool,
    #[serde(default)]
    expect_pdfua_missing_alt: bool,
    #[serde(default)]
    seal: bool,
    #[serde(default)]
    seal_signer: Option<String>,
    #[serde(default)]
    seal_reason: Option<String>,
    /// Optional per-page `[width_pt, height_pt]` assertions for mixed portrait/landscape `@page` fixtures.
    #[serde(default)]
    expected_page_boxes: Vec<[f64; 2]>,
    /// Optional exact external `/URI` targets verified via structural `inspect_navigation`.
    #[serde(default)]
    expected_uri_targets: Vec<String>,
    /// Optional 1-based target pages verified in internal `/S /GoTo` link annotations.
    #[serde(default)]
    expected_goto_pages: Vec<usize>,
    /// Optional decoded `/Outlines` bookmark titles verified via structural `inspect_navigation`.
    #[serde(default)]
    expected_outline_titles: Vec<String>,
    /// Optional rotated diagonal watermark text stamped onto the PDF via `stamp.rs`.
    #[serde(default)]
    watermark: Option<String>,
    #[serde(default)]
    watermark_angle: Option<f64>,
    #[serde(default)]
    watermark_opacity: Option<f64>,
    #[serde(default)]
    watermark_color: Option<String>,
    /// Optional sequential legal Bates numbering prefix (e.g. `"EXH-"`).
    #[serde(default)]
    bates_prefix: Option<String>,
    #[serde(default)]
    bates_start: Option<u64>,
    #[serde(default)]
    bates_digits: Option<usize>,
    #[serde(default)]
    bates_position: Option<String>,
}

fn default_pages() -> usize {
    1
}

#[derive(Debug, Clone, Serialize)]
struct OracleMetrics {
    chromium_pages: usize,
    page_count_match: bool,
    mediabox_match: bool,
    text_recall_pct: f64,
    ssim: f64,
    rust_ms: f64,
    chromium_ms: f64,
    chromium_peak_rss_mb: f64,
}

#[derive(Debug, Clone, Serialize)]
struct CaseReport {
    id: String,
    description: String,
    page_size: String,
    passed: bool,
    elapsed_us: u128,
    bytes: usize,
    pages: usize,
    width_pt: f64,
    height_pt: f64,
    vector_ops: usize,
    deterministic: bool,
    detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    oracle: Option<OracleMetrics>,
}

#[derive(Debug, Serialize)]
struct OracleSummary {
    chromium_binary: String,
    avg_ssim: f64,
    min_ssim: f64,
    avg_text_recall_pct: f64,
    page_count_matches: usize,
    mediabox_matches: usize,
    total_rust_ms: f64,
    total_chromium_ms: f64,
    speedup_factor: f64,
    avg_chromium_peak_rss_mb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ServerBenchReport {
    endpoint: String,
    total_requests: usize,
    validated_pdfs: usize,
    threads: usize,
    total_elapsed_ms: f64,
    throughput_pdfs_per_sec: f64,
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    mean_ms: f64,
    pdf_bytes: usize,
    peak_server_rss_mb: f64,
}

#[derive(Debug, Serialize)]
struct ParityReport {
    repo: String,
    upstream: String,
    passed: usize,
    total: usize,
    pass_rate_pct: f64,
    live_oracle: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    oracle_summary: Option<OracleSummary>,
    cases: Vec<CaseReport>,
}

fn find_chromium() -> Option<String> {
    if let Ok(env_bin) = std::env::var("CHROMIUM_BIN") {
        if !env_bin.is_empty() && Path::new(&env_bin).exists() {
            return Some(env_bin);
        }
    }
    for candidate in ["google-chrome", "chromium", "chromium-browser"] {
        let ok = SysCommand::new("which")
            .arg(candidate)
            .output()
            .is_ok_and(|o| o.status.success());
        if ok {
            return Some(candidate.to_string());
        }
    }
    None
}

fn run_chromium_with_metrics(
    chromium_bin: &str,
    html_path: &Path,
    pdf_path: &Path,
) -> Result<(f64, f64), Box<dyn std::error::Error>> {
    // Use Python wait4/getrusage(RUSAGE_CHILDREN) to accurately measure child elapsed ms and peak RSS MB.
    let script = r#"
import os, pathlib, resource, subprocess, sys, tempfile, time
bin_path, html_path, pdf_path = sys.argv[1], sys.argv[2], sys.argv[3]
html_uri = pathlib.Path(html_path).resolve().as_uri()
last_err = ""
for attempt in range(2):
    with tempfile.TemporaryDirectory(prefix="chrome-prof-") as prof:
        t0 = time.perf_counter()
        proc = subprocess.Popen(
            [
                bin_path,
                "--headless=new",
                "--disable-gpu",
                "--no-sandbox",
                "--disable-dev-shm-usage",
                "--no-first-run",
                "--disable-extensions",
                "--disable-background-networking",
                "--disable-sync",
                "--disable-default-apps",
                "--disable-component-update",
                "--disable-breakpad",
                "--no-pdf-header-footer",
                f"--user-data-dir={prof}",
                f"--print-to-pdf={pdf_path}",
                html_uri,
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
        )
        try:
            _, err = proc.communicate(timeout=45)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.communicate()
            last_err = f"timeout on attempt {attempt + 1}"
            continue
        elapsed_ms = (time.perf_counter() - t0) * 1000.0
        if proc.returncode == 0 and os.path.exists(pdf_path):
            ru = resource.getrusage(resource.RUSAGE_CHILDREN)
            rss_mb = ru.ru_maxrss / 1024.0
            print(f"{elapsed_ms:.3f} {rss_mb:.2f}")
            sys.exit(0)
        last_err = err.decode("utf-8", errors="replace")
sys.stderr.write(last_err)
sys.exit(1)
"#;
    let out = SysCommand::new("python3")
        .arg("-c")
        .arg(script)
        .arg(chromium_bin)
        .arg(html_path)
        .arg(pdf_path)
        .output()?;
    if !out.status.success() {
        return Err(format!("chromium failed: {}", String::from_utf8_lossy(&out.stderr)).into());
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut parts = stdout.split_whitespace();
    let ms: f64 = parts.next().unwrap_or("0").parse().unwrap_or(0.0);
    let rss_mb: f64 = parts.next().unwrap_or("0").parse().unwrap_or(0.0);
    Ok((ms, rss_mb))
}

fn extract_pdftotext(
    pdf_path: &Path,
    require_zero_stderr: bool,
    user_password: Option<&str>,
) -> Result<String, Box<dyn std::error::Error>> {
    let mut cmd = SysCommand::new("pdftotext");
    if let Some(pw) = user_password {
        if !pw.is_empty() {
            cmd.args(["-upw", pw]);
        }
    }
    let out = cmd.arg(pdf_path).arg("-").output()?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        return Err(format!("pdftotext failed: {stderr}").into());
    }
    if require_zero_stderr && !stderr.trim().is_empty() {
        return Err(format!("pdftotext emitted Poppler stderr: {}", stderr.trim()).into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn has_tool(name: &str) -> bool {
    SysCommand::new("which")
        .arg(name)
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Parse per-page `Page <N> size: <W> x <H> pts` lines from `pdfinfo -f 1 -l <N>` output.
fn parse_pdfinfo_page_sizes(stdout: &str) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("Page") {
            continue;
        }
        let Some((_, rhs)) = trimmed.split_once("size:") else {
            continue;
        };
        let Some((w_part, h_part)) = rhs.split_once('x') else {
            continue;
        };
        let w = w_part
            .split_whitespace()
            .next()
            .and_then(|t| t.parse::<f64>().ok());
        let h = h_part
            .split_whitespace()
            .next()
            .and_then(|t| t.parse::<f64>().ok());
        if let (Some(wv), Some(hv)) = (w, h) {
            if wv.is_finite() && hv.is_finite() {
                out.push([wv, hv]);
            }
        }
    }
    out
}

/// Validate a rendered PDF with Poppler (`pdfinfo`, `pdftotext`, `pdftoppm`) and require
/// exit code 0 + completely empty stderr (catches syntax errors, broken xref, corrupt JPEG/PNG
/// streams, invalid PDF numbers, or broken fonts that a permissive parser might hide).
/// When `user_password` is provided, also verifies that Poppler rejects missing/wrong passwords!
fn validate_poppler_zero_stderr(
    pdf_path: &Path,
    work_dir: &Path,
    user_password: Option<&str>,
) -> Result<(), String> {
    if let Some(pw) = user_password {
        if !pw.is_empty() && has_tool("pdfinfo") {
            let no_pw = SysCommand::new("pdfinfo")
                .arg(pdf_path)
                .output()
                .map_err(|e| format!("pdfinfo spawn failed: {e}"))?;
            if no_pw.status.success() {
                return Err("encrypted PDF unexpectedly opened without password".to_string());
            }
            let wrong_pw = SysCommand::new("pdfinfo")
                .args(["-upw", "__wrong_password__"])
                .arg(pdf_path)
                .output()
                .map_err(|e| format!("pdfinfo spawn failed: {e}"))?;
            if wrong_pw.status.success() {
                return Err("encrypted PDF unexpectedly opened with wrong password".to_string());
            }
        }
    }
    if has_tool("pdfinfo") {
        let mut cmd = SysCommand::new("pdfinfo");
        if let Some(pw) = user_password.filter(|s| !s.is_empty()) {
            cmd.args(["-upw", pw]);
        }
        let out = cmd
            .arg(pdf_path)
            .output()
            .map_err(|e| format!("pdfinfo spawn failed: {e}"))?;
        let stderr = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() || !stderr.trim().is_empty() {
            return Err(format!("pdfinfo error/stderr: {}", stderr.trim()));
        }
    }
    if has_tool("pdftotext") {
        let mut cmd = SysCommand::new("pdftotext");
        if let Some(pw) = user_password.filter(|s| !s.is_empty()) {
            cmd.args(["-upw", pw]);
        }
        let out = cmd
            .arg(pdf_path)
            .arg("-")
            .output()
            .map_err(|e| format!("pdftotext spawn failed: {e}"))?;
        let stderr = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() || !stderr.trim().is_empty() {
            return Err(format!("pdftotext error/stderr: {}", stderr.trim()));
        }
    }
    if has_tool("pdftoppm") {
        let prefix = work_dir.join("poppler_check");
        let mut cmd = SysCommand::new("pdftoppm");
        cmd.args(["-png", "-r", "72", "-f", "1", "-l", "2"]);
        if let Some(pw) = user_password.filter(|s| !s.is_empty()) {
            cmd.args(["-upw", pw]);
        }
        let out = cmd
            .arg(pdf_path)
            .arg(&prefix)
            .output()
            .map_err(|e| format!("pdftoppm spawn failed: {e}"))?;
        let stderr = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() || !stderr.trim().is_empty() {
            return Err(format!("pdftoppm error/stderr: {}", stderr.trim()));
        }
    }
    Ok(())
}

fn compute_ssim_via_pil(
    rust_pdf: &Path,
    chrome_pdf: &Path,
    work_dir: &Path,
    user_password: Option<&str>,
) -> Result<f64, Box<dyn std::error::Error>> {
    let rust_prefix = work_dir.join("rust_page");
    let chrome_prefix = work_dir.join("chrome_page");

    let mut cmd1 = SysCommand::new("pdftoppm");
    cmd1.args(["-png", "-r", "96"]);
    if let Some(pw) = user_password.filter(|s| !s.is_empty()) {
        cmd1.args(["-upw", pw]);
    }
    let r1 = cmd1.arg(rust_pdf).arg(&rust_prefix).output()?;
    let r1_err = String::from_utf8_lossy(&r1.stderr);
    if !r1.status.success() {
        return Err(format!("pdftoppm (rust) failed: {r1_err}").into());
    }
    if !r1_err.trim().is_empty() {
        return Err(format!("pdftoppm (rust) emitted Poppler stderr: {}", r1_err.trim()).into());
    }
    let r2 = SysCommand::new("pdftoppm")
        .args(["-png", "-r", "96"])
        .arg(chrome_pdf)
        .arg(&chrome_prefix)
        .output()?;
    if !r2.status.success() {
        return Err(format!(
            "pdftoppm (chrome) failed: {}",
            String::from_utf8_lossy(&r2.stderr)
        )
        .into());
    }

    let script = r#"
import glob, os, sys
from PIL import Image

work_dir = sys.argv[1]
r_imgs = sorted(glob.glob(os.path.join(work_dir, "rust_page-*.png")))
c_imgs = sorted(glob.glob(os.path.join(work_dir, "chrome_page-*.png")))
if not r_imgs or not c_imgs:
    print("0.0")
    sys.exit(0)

def page_ssim(p1, p2):
    im1 = Image.open(p1).convert("L")
    im2 = Image.open(p2).convert("L")
    if im1.size != im2.size:
        im2 = im2.resize(im1.size, Image.Resampling.BILINEAR)
    w, h = im1.size
    a = list(im1.getdata())
    b = list(im2.getdata())
    # Windowed SSIM on 8x8 blocks (standard luminance constants C1, C2).
    c1 = (0.01 * 255.0) ** 2
    c2 = (0.03 * 255.0) ** 2
    bs = 8
    total = 0.0
    count = 0
    for y in range(0, h - bs + 1, bs):
        for x in range(0, w - bs + 1, bs):
            s1 = s2 = s11 = s22 = s12 = 0.0
            for dy in range(bs):
                row = (y + dy) * w + x
                for dx in range(bs):
                    v1 = a[row + dx]
                    v2 = b[row + dx]
                    s1 += v1
                    s2 += v2
                    s11 += v1 * v1
                    s22 += v2 * v2
                    s12 += v1 * v2
            n = float(bs * bs)
            m1 = s1 / n
            m2 = s2 / n
            v1 = max(0.0, s11 / n - m1 * m1)
            v2 = max(0.0, s22 / n - m2 * m2)
            cov = s12 / n - m1 * m2
            num = (2.0 * m1 * m2 + c1) * (2.0 * cov + c2)
            den = (m1 * m1 + m2 * m2 + c1) * (v1 + v2 + c2)
            total += num / den if den > 0 else 1.0
            count += 1
    return total / count if count > 0 else 0.0

n_cmp = min(len(r_imgs), len(c_imgs))
# Sample up to 5 pages evenly if stress test has 20 pages to keep oracle fast while accurate
indices = list(range(n_cmp))
if n_cmp > 6:
    indices = [0, 1, n_cmp // 2, n_cmp - 2, n_cmp - 1]
scores = [page_ssim(r_imgs[i], c_imgs[i]) for i in indices]
penalty = min(len(r_imgs), len(c_imgs)) / max(len(r_imgs), len(c_imgs))
print(f"{(sum(scores) / len(scores)) * penalty:.4f}")
"#;
    let out = SysCommand::new("python3")
        .arg("-c")
        .arg(script)
        .arg(work_dir)
        .output()?;
    if !out.status.success() {
        return Err(format!(
            "python SSIM failed: {}",
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    }
    let val: f64 = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0.0);
    Ok(val)
}

fn normalize_tokens(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect()
}

fn token_recall_pct(rust_text: &str, chrome_text: &str) -> f64 {
    let chrome_toks = normalize_tokens(chrome_text);
    if chrome_toks.is_empty() {
        return 100.0;
    }
    let rust_toks = normalize_tokens(rust_text);
    let mut rust_counts = std::collections::BTreeMap::<&str, usize>::new();
    for t in &rust_toks {
        *rust_counts.entry(t.as_str()).or_insert(0) += 1;
    }
    let mut matched = 0usize;
    for t in &chrome_toks {
        if let Some(c) = rust_counts.get_mut(t.as_str()) {
            if *c > 0 {
                *c -= 1;
                matched += 1;
            }
        }
    }
    (matched as f64) * 100.0 / (chrome_toks.len() as f64)
}

fn eval_fixture(
    case_id: &str,
    case_desc: &str,
    fixture: &Fixture,
    chromium_bin: Option<&str>,
) -> Result<CaseReport, Box<dyn std::error::Error>> {
    let encryption = if fixture.user_password.is_some()
        || fixture.owner_password.is_some()
        || fixture.no_print
        || fixture.no_copy
    {
        Some(PdfEncryption {
            user_password: fixture.user_password.clone().unwrap_or_default(),
            owner_password: fixture.owner_password.clone(),
            allow_print: !fixture.no_print,
            allow_copy: !fixture.no_copy,
        })
    } else {
        None
    };
    let facturx = if let Some(ref xml) = fixture.facturx_xml {
        let profile = fixture
            .facturx_profile
            .as_deref()
            .and_then(FacturXProfile::parse)
            .or_else(|| FacturXProfile::detect_from_xml(xml))
            .unwrap_or(FacturXProfile::En16931);
        Some(FacturXConfig::new(xml.as_bytes().to_vec(), profile))
    } else {
        None
    };
    let seal_opts = if fixture.seal {
        let mut s = PdfSealOptions::default();
        if let Some(ref signer) = fixture.seal_signer {
            s.signer = signer.clone();
        }
        if let Some(ref reason) = fixture.seal_reason {
            s.reason = reason.clone();
        }
        Some(s)
    } else {
        None
    };
    let stamp_opts = {
        let wm = fixture
            .watermark
            .as_ref()
            .filter(|s| !s.trim().is_empty())
            .map(|text| WatermarkOptions {
                text: text.clone(),
                angle_deg: fixture.watermark_angle.unwrap_or(45.0),
                opacity: fixture.watermark_opacity.unwrap_or(0.15),
                color: fixture
                    .watermark_color
                    .clone()
                    .unwrap_or_else(|| "#dc2626".to_string()),
                font_size_pt: None,
                underlay: false,
            });
        let bates = if fixture.bates_prefix.is_some() || fixture.bates_start.is_some() {
            let pos = fixture
                .bates_position
                .as_deref()
                .and_then(BatesPosition::parse)
                .unwrap_or(BatesPosition::BottomRight);
            Some(BatesOptions {
                prefix: fixture.bates_prefix.clone().unwrap_or_default(),
                start: fixture.bates_start.unwrap_or(1),
                digits: fixture.bates_digits.unwrap_or(6),
                position: pos,
                ..BatesOptions::default()
            })
        } else {
            None
        };
        if wm.is_some() || bates.is_some() {
            Some(PdfStampOptions {
                watermark: wm,
                bates,
                pages: None,
            })
        } else {
            None
        }
    };
    let mut opts = RenderOptions {
        pdfa3: fixture.pdfa3 || facturx.is_some(),
        interactive_forms: fixture.interactive_forms,
        encryption,
        facturx,
        pdfua: fixture.pdfua,
        seal: seal_opts,
        stamp: stamp_opts,
        ..RenderOptions::default()
    };
    for att in &fixture.attachments {
        opts.attachments.push(Attachment {
            filename: att.filename.clone(),
            mime_type: att.mime_type.clone(),
            description: att.description.clone(),
            data: att.content_utf8.as_bytes().to_vec(),
            relationship: att.relationship.clone(),
        });
    }

    let t0 = Instant::now();
    let art = render_html_to_pdf(&fixture.html, &opts)?;
    let elapsed_us = t0.elapsed().as_micros();
    let rust_ms = (elapsed_us as f64) / 1000.0;

    // Determinism check (second render must be byte-for-byte identical).
    let art2 = render_html_to_pdf(&fixture.html, &opts)?;
    let deterministic = art.bytes == art2.bytes;

    let info = inspect_pdf(&art.bytes)?;
    let mut failures: Vec<String> = Vec::new();

    if !art.bytes.starts_with(b"%PDF-1.7\n") {
        failures.push("missing %PDF-1.7 header".to_string());
    }
    if !info.has_xref || !info.has_eof {
        failures.push(format!(
            "invalid xref/EOF (xref={}, eof={})",
            info.has_xref, info.has_eof
        ));
    }
    if art.page_count != fixture.expected_pages || info.page_count != fixture.expected_pages {
        failures.push(format!(
            "page count mismatch: got {} (inspected {}), expected {}",
            art.page_count, info.page_count, fixture.expected_pages
        ));
    }
    if let Some(ew) = fixture.expected_width_pt {
        if (art.page_width_pt - ew).abs() > 0.5 {
            failures.push(format!(
                "width_pt mismatch: got {:.2}, expected {:.2}",
                art.page_width_pt, ew
            ));
        }
    }
    if let Some(eh) = fixture.expected_height_pt {
        if (art.page_height_pt - eh).abs() > 0.5 {
            failures.push(format!(
                "height_pt mismatch: got {:.2}, expected {:.2}",
                art.page_height_pt, eh
            ));
        }
    }
    if let Some(mb) = info.media_boxes.first() {
        let mb_w = mb[2] - mb[0];
        let mb_h = mb[3] - mb[1];
        if (mb_w - art.page_width_pt).abs() > 0.5 || (mb_h - art.page_height_pt).abs() > 0.5 {
            failures.push(format!(
                "MediaBox [{:.2} x {:.2}] != artifact [{:.2} x {:.2}]",
                mb_w, mb_h, art.page_width_pt, art.page_height_pt
            ));
        }
    } else {
        failures.push("missing /MediaBox".to_string());
    }
    if fixture.expect_vector_ops
        && (art.vector_op_count == 0 || (!info.is_encrypted && info.vector_op_count == 0))
    {
        failures.push("expected vector drawing ops > 0".to_string());
    }
    if opts.encryption.is_some() && !info.is_encrypted {
        failures.push("expected encrypted PDF (/Encrypt missing)".to_string());
    }
    if !deterministic {
        failures.push("non-deterministic output bytes".to_string());
    }
    for snippet in &fixture.expected_text_snippets {
        if !art.extracted_text.contains(snippet.as_str()) {
            failures.push(format!("missing text snippet: '{snippet}'"));
        }
    }
    for forbidden in &fixture.forbidden_text_snippets {
        if art.extracted_text.contains(forbidden.as_str()) {
            failures.push(format!("forbidden text appeared: '{forbidden}'"));
        }
    }
    if let Some(hdr) = &fixture.repeat_header_snippet {
        let count = art.extracted_text.matches(hdr.as_str()).count();
        if count < fixture.expected_pages {
            failures.push(format!(
                "repeated header '{hdr}' appeared {count} time(s), expected >= {}",
                fixture.expected_pages
            ));
        }
    }
    if let Some(min_links) = fixture.expected_min_links {
        if info.link_count < min_links {
            failures.push(format!(
                "link_count {} < expected_min_links {}",
                info.link_count, min_links
            ));
        }
    }
    if let Some(min_internal) = fixture.expected_min_internal_links {
        if info.internal_link_count < min_internal {
            failures.push(format!(
                "internal_link_count {} < expected_min_internal_links {}",
                info.internal_link_count, min_internal
            ));
        }
    }
    if let Some(min_sh) = fixture.expected_min_shadings {
        if info.shading_count < min_sh {
            failures.push(format!(
                "shading_count {} < expected_min_shadings {}",
                info.shading_count, min_sh
            ));
        }
    }
    if let Some(min_gs) = fixture.expected_min_extgstates {
        if info.extgstate_count < min_gs {
            failures.push(format!(
                "extgstate_count {} < expected_min_extgstates {}",
                info.extgstate_count, min_gs
            ));
        }
    }
    if let Some(min_outlines) = fixture.expected_min_outlines {
        if !info.has_outlines || info.outline_count < min_outlines {
            failures.push(format!(
                "outline_count {} (has_outlines={}) < expected_min_outlines {}",
                info.outline_count, info.has_outlines, min_outlines
            ));
        }
    }
    if fixture.pdfa3 || fixture.facturx_xml.is_some() {
        if !info.has_xmp_metadata {
            failures.push("PDF/A-3b missing XMP /Metadata with pdfaid:part=3".to_string());
        }
        if !info.has_output_intent {
            failures.push("PDF/A-3b missing sRGB /OutputIntents /GTS_PDFA1".to_string());
        }
        if !info.has_trailer_id {
            failures.push("PDF/A-3b missing deterministic trailer /ID".to_string());
        }
        if info.unembedded_font_count > 0 {
            failures.push(format!(
                "PDF/A-3b has {} unembedded Type1 font(s)",
                info.unembedded_font_count
            ));
        }
        let preflight = validate_pdfa3(&art.bytes);
        if !preflight.is_pdfa3b {
            failures.push(format!(
                "validate_pdfa3 core PDF/A-3b failed: {}",
                preflight.errors.join("; ")
            ));
        }
        if fixture.facturx_xml.is_some() && (!preflight.valid || !preflight.is_facturx) {
            failures.push(format!(
                "validate_pdfa3 Factur-X preflight failed: {}",
                preflight.errors.join("; ")
            ));
        }
    }
    if let Some(ref expected_xml) = fixture.facturx_xml {
        match validate_facturx_pdf(&art.bytes) {
            Ok(rep) => {
                if !rep.has_af_catalog
                    || !rep.has_alternative_rel
                    || !rep.has_pdfa3_xmp
                    || !rep.has_fx_xmp_schema
                    || !rep.has_checksum_match
                {
                    failures.push("Factur-X validation report missing mandatory flags".to_string());
                }
                if let Some(ref want_p) = fixture.facturx_profile {
                    if let Some(parsed) = FacturXProfile::parse(want_p) {
                        if rep.profile != parsed {
                            failures.push(format!(
                                "Factur-X profile mismatch: got {:?}, expected {:?}",
                                rep.profile, parsed
                            ));
                        }
                    }
                }
            }
            Err(e) => failures.push(format!("validate_facturx_pdf failed: {e}")),
        }
        match extract_embedded_file(&art.bytes, "factur-x.xml") {
            Ok(extracted) => {
                if extracted != expected_xml.as_bytes() {
                    failures.push(
                        "Factur-X round-trip extracted XML bytes differ from source XML"
                            .to_string(),
                    );
                }
            }
            Err(e) => failures.push(format!("Factur-X round-trip extract failed: {e}")),
        }
    }
    if fixture.pdfua {
        let ua = validate_pdfua(&art.bytes);
        if fixture.expect_pdfua_missing_alt {
            if ua.valid || ua.figures_missing_alt == 0 {
                failures.push(format!(
                    "expected validate_pdfua to reject missing /Figure /Alt, got valid={} missing_alt={}",
                    ua.valid, ua.figures_missing_alt
                ));
            }
        } else if !ua.valid || !ua.is_pdfua1 {
            failures.push(format!(
                "validate_pdfua failed: errors=[{}] warnings=[{}]",
                ua.errors.join("; "),
                ua.warnings.join("; ")
            ));
        }
    }
    if fixture.seal {
        let seal_rep = verify_pdf_seal(&art.bytes);
        if !seal_rep.valid || !seal_rep.sealed || seal_rep.tampered {
            failures.push(format!(
                "verify_pdf_seal failed: {}",
                seal_rep.errors.join("; ")
            ));
        } else {
            // Negative 1-byte tamper test: flip 1 bit inside the covered PDF body and verify rejection.
            let mut tampered = art.bytes.clone();
            let flip_idx = 128.min(tampered.len().saturating_sub(1));
            if let Some(byte) = tampered.get_mut(flip_idx) {
                *byte ^= 0x01;
            }
            let t_rep = verify_pdf_seal(&tampered);
            if t_rep.valid || !t_rep.tampered {
                failures.push("verify_pdf_seal failed to detect 1-byte body tamper".to_string());
            }
            // Negative shadow-attack test: append 1 trailing byte after %%EOF and verify rejection.
            let mut appended = art.bytes.clone();
            appended.push(b' ');
            let a_rep = verify_pdf_seal(&appended);
            if a_rep.valid || !a_rep.tampered {
                failures.push(
                    "verify_pdf_seal failed to detect trailing byte shadow attack".to_string(),
                );
            }
        }
    }
    if let Some(exp_att) = fixture.expected_attachments {
        if info.attachment_count != exp_att {
            failures.push(format!(
                "attachment_count {} != expected_attachments {}",
                info.attachment_count, exp_att
            ));
        }
    }
    if !fixture.expected_pdf_strings.is_empty() || !fixture.forbidden_pdf_strings.is_empty() {
        let lossy = String::from_utf8_lossy(&art.bytes);
        for pat in &fixture.expected_pdf_strings {
            if !lossy.contains(pat.as_str()) {
                failures.push(format!("PDF missing expected token: '{pat}'"));
            }
        }
        for pat in &fixture.forbidden_pdf_strings {
            if lossy.contains(pat.as_str()) {
                failures.push(format!("PDF contained forbidden token: '{pat}'"));
            }
        }
    }

    // Structural round-trip verification of `/Outlines`, `/GoTo` & `/URI` links, and per-page `/MediaBox`.
    if !info.is_encrypted {
        match inspect_navigation(&art.bytes) {
            Ok(nav) => {
                if !nav.valid {
                    failures.push(format!(
                        "inspect_navigation failed (chain_valid={}, dangling={}, unsafe_uri={}): {}",
                        nav.outline_chain_valid,
                        nav.dangling_dest_count,
                        nav.unsafe_uri_count,
                        nav.errors.join("; ")
                    ));
                }
                if nav.page_boxes.len() != art.page_count {
                    failures.push(format!(
                        "inspect_navigation page_boxes len {} != page_count {}",
                        nav.page_boxes.len(),
                        art.page_count
                    ));
                }
                if !fixture.expected_page_boxes.is_empty() {
                    if nav.page_boxes.len() != fixture.expected_page_boxes.len() {
                        failures.push(format!(
                            "expected_page_boxes len {} != got {}",
                            fixture.expected_page_boxes.len(),
                            nav.page_boxes.len()
                        ));
                    } else {
                        for (idx, (got, exp)) in nav
                            .page_boxes
                            .iter()
                            .zip(fixture.expected_page_boxes.iter())
                            .enumerate()
                        {
                            if (got[0] - exp[0]).abs() > 1.0 || (got[1] - exp[1]).abs() > 1.0 {
                                failures.push(format!(
                                    "page {} MediaBox [{:.2}x{:.2}] != expected [{:.2}x{:.2}]",
                                    idx + 1,
                                    got[0],
                                    got[1],
                                    exp[0],
                                    exp[1]
                                ));
                            }
                        }
                    }
                }
                for want_uri in &fixture.expected_uri_targets {
                    if !nav.uri_links.iter().any(|l| l.uri == *want_uri) {
                        failures.push(format!(
                            "inspect_navigation missing expected /URI target: '{want_uri}'"
                        ));
                    }
                }
                for &want_page in &fixture.expected_goto_pages {
                    if !nav
                        .goto_links
                        .iter()
                        .any(|l| l.is_goto_action && l.target_page == Some(want_page))
                    {
                        failures.push(format!(
                            "inspect_navigation missing /GoTo link targeting page {want_page}"
                        ));
                    }
                }
                for want_title in &fixture.expected_outline_titles {
                    if !nav
                        .outlines
                        .iter()
                        .any(|o| o.title == *want_title && o.target_page.is_some())
                    {
                        failures.push(format!(
                            "inspect_navigation missing /Outlines bookmark title: '{want_title}'"
                        ));
                    }
                }
            }
            Err(e) => failures.push(format!("inspect_navigation error: {e}")),
        }
    }

    let mut oracle_metrics = None;
    if let Some(chrome_bin) = chromium_bin {
        let work_dir = PathBuf::from("parity/tmp").join(case_id);
        let _ = fs::remove_dir_all(&work_dir);
        fs::create_dir_all(&work_dir)?;

        let html_path = work_dir.join("input.html");
        let rust_pdf = work_dir.join("rust.pdf");
        let chrome_pdf = work_dir.join("chrome.pdf");
        fs::write(&html_path, &fixture.html)?;
        fs::write(&rust_pdf, &art.bytes)?;

        let (chromium_ms, chromium_peak_rss_mb) =
            run_chromium_with_metrics(chrome_bin, &html_path, &chrome_pdf)?;
        let chrome_bytes = fs::read(&chrome_pdf)?;
        let chrome_info = inspect_pdf(&chrome_bytes)?;
        let page_count_match = chrome_info.page_count == art.page_count;

        let mediabox_match = !info.media_boxes.is_empty()
            && info.media_boxes.len() == chrome_info.media_boxes.len()
            && info
                .media_boxes
                .iter()
                .zip(chrome_info.media_boxes.iter())
                .all(|(rmb, cmb)| {
                    let rw = rmb[2] - rmb[0];
                    let rh = rmb[3] - rmb[1];
                    let cw = cmb[2] - cmb[0];
                    let ch = cmb[3] - cmb[1];
                    (rw - cw).abs() <= 1.0 && (rh - ch).abs() <= 1.0
                });

        let upw = fixture.user_password.as_deref();
        if let Some(pw) = upw.filter(|s| !s.is_empty()) {
            if has_tool("pdfinfo") {
                let no_pw = SysCommand::new("pdfinfo").arg(&rust_pdf).output()?;
                if no_pw.status.success() {
                    failures.push("encrypted PDF opened without password".to_string());
                }
                let bad_pw = SysCommand::new("pdfinfo")
                    .args(["-upw", "__wrong_password__"])
                    .arg(&rust_pdf)
                    .output()?;
                if bad_pw.status.success() {
                    failures.push("encrypted PDF opened with wrong password".to_string());
                }
            }
            if has_tool("pdftotext") {
                let no_pw = SysCommand::new("pdftotext")
                    .arg(&rust_pdf)
                    .arg("-")
                    .output()?;
                if no_pw.status.success() {
                    failures.push("encrypted PDF text extracted without password".to_string());
                }
            }
            let _ = pw;
        }
        let rust_pdftotext = extract_pdftotext(&rust_pdf, true, upw)?;
        let chrome_pdftotext = extract_pdftotext(&chrome_pdf, false, None)?;
        if has_tool("pdfinfo") {
            let mut cmd = SysCommand::new("pdfinfo");
            cmd.args(["-f", "1", "-l", &art.page_count.to_string()]);
            if let Some(pw) = upw.filter(|s| !s.is_empty()) {
                cmd.args(["-upw", pw]);
            }
            let out = cmd.arg(&rust_pdf).output()?;
            let err = String::from_utf8_lossy(&out.stderr);
            if !out.status.success() || !err.trim().is_empty() {
                failures.push(format!("pdfinfo(rust.pdf) stderr: {}", err.trim()));
            }
            let info_out = String::from_utf8_lossy(&out.stdout);
            for pat in &fixture.expected_pdfinfo_snippets {
                if !info_out.contains(pat.as_str()) {
                    failures.push(format!("pdfinfo(rust.pdf) missing snippet: '{pat}'"));
                }
            }
            let poppler_sizes = parse_pdfinfo_page_sizes(&info_out);
            if poppler_sizes.len() == info.media_boxes.len() {
                for (idx, (ps, rmb)) in poppler_sizes
                    .iter()
                    .zip(info.media_boxes.iter())
                    .enumerate()
                {
                    let rw = (rmb[2] - rmb[0]).abs();
                    let rh = (rmb[3] - rmb[1]).abs();
                    if (ps[0] - rw).abs() > 1.0 || (ps[1] - rh).abs() > 1.0 {
                        failures.push(format!(
                            "pdfinfo -f 1 -l N page {} size [{:.2}x{:.2}] != MediaBox [{:.2}x{:.2}]",
                            idx + 1,
                            ps[0],
                            ps[1],
                            rw,
                            rh
                        ));
                    }
                }
            } else {
                failures.push(format!(
                    "pdfinfo -f 1 -l {} returned {} page sizes, expected {}",
                    art.page_count,
                    poppler_sizes.len(),
                    info.media_boxes.len()
                ));
            }
            if !fixture.expected_page_boxes.is_empty() {
                let chrome_info_out = SysCommand::new("pdfinfo")
                    .args(["-f", "1", "-l", &chrome_info.page_count.to_string()])
                    .arg(&chrome_pdf)
                    .output()?;
                let chrome_sizes =
                    parse_pdfinfo_page_sizes(&String::from_utf8_lossy(&chrome_info_out.stdout));
                if chrome_sizes.len() != poppler_sizes.len()
                    || !chrome_sizes
                        .iter()
                        .zip(poppler_sizes.iter())
                        .all(|(c, r)| (c[0] - r[0]).abs() <= 1.0 && (c[1] - r[1]).abs() <= 1.0)
                {
                    failures.push(format!(
                        "pdfinfo per-page sizes mismatch vs Chrome: rust={poppler_sizes:?} vs chrome={chrome_sizes:?}"
                    ));
                }
            }
        }
        if let Some(ref expected_xml) = fixture.facturx_xml {
            if has_tool("pdfdetach") {
                let detached_xml = work_dir.join("detached-factur-x.xml");
                let out = SysCommand::new("pdfdetach")
                    .args(["-save", "1", "-o"])
                    .arg(&detached_xml)
                    .arg(&rust_pdf)
                    .output()?;
                let err = String::from_utf8_lossy(&out.stderr);
                if !out.status.success() || !err.trim().is_empty() {
                    failures.push(format!("pdfdetach(rust.pdf) error/stderr: {}", err.trim()));
                } else {
                    match fs::read(&detached_xml) {
                        Ok(bytes) if bytes == expected_xml.as_bytes() => {}
                        Ok(_) => failures.push(
                            "pdfdetach extracted XML bytes differ from input factur-x.xml"
                                .to_string(),
                        ),
                        Err(e) => failures.push(format!("failed reading detached XML: {e}")),
                    }
                }
            }
        }
        let text_recall_pct = if fixture.skip_oracle_margin_box_text {
            // Margin boxes exist in Rust Paged Media output even when headless Chromium omits them
            token_recall_pct(&rust_pdftotext, &chrome_pdftotext)
        } else {
            token_recall_pct(&rust_pdftotext, &chrome_pdftotext)
        };

        // Also check pdftotext of Rust PDF contains every expected snippet (whitespace-normalized).
        // For rotated diagonal text, Poppler pdftotext splits letters onto separate lines in BOTH
        // Chromium and Rust, so when Chromium's own pdftotext does not contain the contiguous snippet
        // we verify every non-whitespace character is extracted instead.
        let norm_rust = normalize_tokens(&rust_pdftotext).join(" ");
        let norm_chrome = normalize_tokens(&chrome_pdftotext).join(" ");
        for snippet in &fixture.expected_text_snippets {
            let norm_snip = normalize_tokens(snippet).join(" ");
            if !norm_rust.contains(&norm_snip) {
                if norm_chrome.contains(&norm_snip) {
                    failures.push(format!("pdftotext(rust.pdf) missing snippet: '{snippet}'"));
                } else {
                    let mut rust_chars = std::collections::BTreeMap::<char, usize>::new();
                    for ch in norm_rust.chars().filter(|c| !c.is_whitespace()) {
                        *rust_chars.entry(ch).or_insert(0) += 1;
                    }
                    let mut missing_char = false;
                    for ch in norm_snip.chars().filter(|c| !c.is_whitespace()) {
                        match rust_chars.get_mut(&ch) {
                            Some(cnt) if *cnt > 0 => *cnt -= 1,
                            _ => {
                                missing_char = true;
                                break;
                            }
                        }
                    }
                    if missing_char {
                        failures.push(format!(
                            "pdftotext(rust.pdf) missing characters for rotated snippet: '{snippet}'"
                        ));
                    }
                }
            }
        }

        let ssim = compute_ssim_via_pil(&rust_pdf, &chrome_pdf, &work_dir, upw)?;
        if !page_count_match {
            failures.push(format!(
                "oracle page count mismatch: rust={} vs chromium={}",
                art.page_count, chrome_info.page_count
            ));
        }
        if !mediabox_match {
            failures.push("oracle MediaBox mismatch (> 1.0 pt)".to_string());
        }

        oracle_metrics = Some(OracleMetrics {
            chromium_pages: chrome_info.page_count,
            page_count_match,
            mediabox_match,
            text_recall_pct,
            ssim,
            rust_ms,
            chromium_ms,
            chromium_peak_rss_mb,
        });

        let _ = fs::remove_dir_all(&work_dir);
    } else if has_tool("pdftotext") || has_tool("pdftoppm") || has_tool("pdfinfo") {
        let work_dir = std::env::temp_dir().join(format!(
            "html-css-pdf-poppler-{}-{case_id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&work_dir);
        fs::create_dir_all(&work_dir)?;
        let rust_pdf = work_dir.join("rust.pdf");
        fs::write(&rust_pdf, &art.bytes)?;
        let upw = fixture.user_password.as_deref();
        if let Err(msg) = validate_poppler_zero_stderr(&rust_pdf, &work_dir, upw) {
            failures.push(format!("Poppler validation failed: {msg}"));
        }
        if has_tool("pdfinfo")
            && (!fixture.expected_pdfinfo_snippets.is_empty()
                || !fixture.expected_page_boxes.is_empty()
                || art.page_count > 1)
        {
            let mut cmd = SysCommand::new("pdfinfo");
            cmd.args(["-f", "1", "-l", &art.page_count.to_string()]);
            if let Some(pw) = upw.filter(|s| !s.is_empty()) {
                cmd.args(["-upw", pw]);
            }
            let out = cmd.arg(&rust_pdf).output()?;
            let err = String::from_utf8_lossy(&out.stderr);
            if !out.status.success() || !err.trim().is_empty() {
                failures.push(format!("pdfinfo -f 1 -l N stderr: {}", err.trim()));
            }
            let info_out = String::from_utf8_lossy(&out.stdout);
            for pat in &fixture.expected_pdfinfo_snippets {
                if !info_out.contains(pat.as_str()) {
                    failures.push(format!("pdfinfo(rust.pdf) missing snippet: '{pat}'"));
                }
            }
            let poppler_sizes = parse_pdfinfo_page_sizes(&info_out);
            if poppler_sizes.len() != art.page_count {
                failures.push(format!(
                    "pdfinfo -f 1 -l {} returned {} page sizes, expected {}",
                    art.page_count,
                    poppler_sizes.len(),
                    art.page_count
                ));
            } else if !fixture.expected_page_boxes.is_empty() {
                for (idx, (ps, exp)) in poppler_sizes
                    .iter()
                    .zip(fixture.expected_page_boxes.iter())
                    .enumerate()
                {
                    if (ps[0] - exp[0]).abs() > 1.0 || (ps[1] - exp[1]).abs() > 1.0 {
                        failures.push(format!(
                            "pdfinfo page {} size [{:.2}x{:.2}] != expected [{:.2}x{:.2}]",
                            idx + 1,
                            ps[0],
                            ps[1],
                            exp[0],
                            exp[1]
                        ));
                    }
                }
            }
        }
        if let Some(ref expected_xml) = fixture.facturx_xml {
            if has_tool("pdfdetach") {
                let detached_xml = work_dir.join("detached-factur-x.xml");
                let out = SysCommand::new("pdfdetach")
                    .args(["-save", "1", "-o"])
                    .arg(&detached_xml)
                    .arg(&rust_pdf)
                    .output()?;
                let err = String::from_utf8_lossy(&out.stderr);
                if !out.status.success() || !err.trim().is_empty() {
                    failures.push(format!("pdfdetach(rust.pdf) error/stderr: {}", err.trim()));
                } else {
                    match fs::read(&detached_xml) {
                        Ok(bytes) if bytes == expected_xml.as_bytes() => {}
                        Ok(_) => failures.push(
                            "pdfdetach extracted XML bytes differ from input factur-x.xml"
                                .to_string(),
                        ),
                        Err(e) => failures.push(format!("failed reading detached XML: {e}")),
                    }
                }
            }
        }
        let _ = fs::remove_dir_all(&work_dir);
    }

    let passed = failures.is_empty();
    let detail = if passed {
        if let Some(ref om) = oracle_metrics {
            format!(
                "{} B, {}p, {:.1}x{:.1}pt, {} vec, SSIM={:.4}, text={:.1}%, {:.2}ms vs {:.0}ms Chrome",
                art.bytes.len(),
                art.page_count,
                art.page_width_pt,
                art.page_height_pt,
                art.vector_op_count,
                om.ssim,
                om.text_recall_pct,
                om.rust_ms,
                om.chromium_ms
            )
        } else {
            format!(
                "{} B, {} page(s), {:.2}x{:.2} pt, {} vector ops",
                art.bytes.len(),
                art.page_count,
                art.page_width_pt,
                art.page_height_pt,
                art.vector_op_count
            )
        }
    } else {
        failures.join("; ")
    };

    Ok(CaseReport {
        id: case_id.to_string(),
        description: case_desc.to_string(),
        page_size: fixture.page_size.clone(),
        passed,
        elapsed_us,
        bytes: art.bytes.len(),
        pages: art.page_count,
        width_pt: art.page_width_pt,
        height_pt: art.page_height_pt,
        vector_ops: art.vector_op_count,
        deterministic,
        detail,
        oracle: oracle_metrics,
    })
}

fn write_parity_markdown(report: &ParityReport) -> Result<(), Box<dyn std::error::Error>> {
    let mut md = format!(
        "# Parity Scoreboard — {}\n\nUpstream target: `{}`\n\n**Recorded Corpus Score:** `{}/{}` ({:.1}%)\n",
        report.repo, report.upstream, report.passed, report.total, report.pass_rate_pct
    );

    if let Some(ref os) = report.oracle_summary {
        md.push_str(&format!(
            "\n### Live Headless Chromium Oracle Summary\n\n\
            - **Oracle binary:** `{}`\n\
            - **Page count parity:** `{}/{}` (100% match = {})\n\
            - **MediaBox parity (±1 pt):** `{}/{}`\n\
            - **Mean visual SSIM (96 DPI rasterized):** `{:.4}` (min `{:.4}`)\n\
            - **Mean `pdftotext` token recall vs Chromium:** `{:.2}%`\n\
            - **Total corpus latency:** Rust `{:.2} ms` vs Chromium `{:.1} ms` (**{:.1}x faster**)\n\
            - **Chromium peak RSS (mean per render):** `{:.1} MB`\n",
            os.chromium_binary,
            os.page_count_matches,
            report.total,
            os.page_count_matches == report.total,
            os.mediabox_matches,
            report.total,
            os.avg_ssim,
            os.min_ssim,
            os.avg_text_recall_pct,
            os.total_rust_ms,
            os.total_chromium_ms,
            os.speedup_factor,
            os.avg_chromium_peak_rss_mb
        ));
    }

    if let Ok(sb_raw) = fs::read_to_string("parity/bench-server.json") {
        if let Ok(sb) = serde_json::from_str::<ServerBenchReport>(&sb_raw) {
            md.push_str(&format!(
                "\n### Concurrent Gotenberg HTTP Load Benchmark (`html-css-pdf-rs serve`)\n\n\
                - **Endpoint:** `POST {}` (multipart/form-data A4 B2B invoice)\n\
                - **Concurrency:** `{} requests` across `{} threads` (`{}/{}` validated PDF 1.7 streams)\n\
                - **Throughput:** `{:.1} PDFs/sec` (total `{:.1} ms`)\n\
                - **Latency:** p50 `{:.2} ms` · mean `{:.2} ms` · p95 `{:.2} ms` · p99 `{:.2} ms`\n\
                - **Output size / Server peak RSS:** `{} bytes` · `{:.1} MB` peak RSS\n",
                sb.endpoint,
                sb.total_requests,
                sb.threads,
                sb.validated_pdfs,
                sb.total_requests,
                sb.throughput_pdfs_per_sec,
                sb.total_elapsed_ms,
                sb.p50_ms,
                sb.mean_ms,
                sb.p95_ms,
                sb.p99_ms,
                sb.pdf_bytes,
                sb.peak_server_rss_mb
            ));
        }
    }

    md.push_str("\n| Case | Status | Pages | MediaBox (pt) | Time (us) | Detail |\n|---|---|---:|---|---:|---|\n");
    for c in &report.cases {
        let icon = if c.passed { "PASS" } else { "FAIL" };
        md.push_str(&format!(
            "| `{}` | {icon} | {} | {:.1}x{:.1} | {} | {} |\n",
            c.id,
            c.pages,
            c.width_pt,
            c.height_pt,
            c.elapsed_us,
            c.detail.replace('|', "\\|")
        ));
    }
    fs::write("PARITY.md", md)?;
    Ok(())
}

fn run_verify(strict: bool, live_oracle: bool) -> Result<(), Box<dyn std::error::Error>> {
    let manifest_path = PathBuf::from("parity/manifest.json");
    let manifest: Manifest = serde_json::from_str(&fs::read_to_string(&manifest_path)?)?;

    let chromium_bin = if live_oracle {
        match find_chromium() {
            Some(bin) => Some(bin),
            None => {
                return Err(
                    "live-oracle requested but no chromium/google-chrome binary found in PATH"
                        .into(),
                );
            }
        }
    } else {
        None
    };

    let mut results = Vec::new();
    let mut passed = 0usize;

    for c in &manifest.cases {
        let fixture_str = fs::read_to_string(PathBuf::from("parity").join(&c.fixture))?;
        let fixture: Fixture = serde_json::from_str(&fixture_str)?;
        let rep = eval_fixture(&c.id, &c.description, &fixture, chromium_bin.as_deref())?;
        if rep.passed {
            passed += 1;
        }
        println!(
            "[{}] {} ({} us) — {}",
            if rep.passed { "PASS" } else { "FAIL" },
            rep.id,
            rep.elapsed_us,
            rep.detail
        );
        results.push(rep);
    }

    // Clean up parity/tmp root if empty
    let _ = fs::remove_dir("parity/tmp");

    let total = results.len();
    let pass_rate_pct = if total == 0 {
        100.0
    } else {
        (passed as f64) * 100.0 / (total as f64)
    };

    let oracle_summary = if let Some(bin) = chromium_bin {
        let oracles: Vec<&OracleMetrics> =
            results.iter().filter_map(|r| r.oracle.as_ref()).collect();
        if !oracles.is_empty() {
            let n = oracles.len() as f64;
            let avg_ssim = oracles.iter().map(|o| o.ssim).sum::<f64>() / n;
            let min_ssim = oracles.iter().map(|o| o.ssim).fold(f64::INFINITY, f64::min);
            let avg_text_recall_pct = oracles.iter().map(|o| o.text_recall_pct).sum::<f64>() / n;
            let page_count_matches = oracles.iter().filter(|o| o.page_count_match).count();
            let mediabox_matches = oracles.iter().filter(|o| o.mediabox_match).count();
            let total_rust_ms: f64 = oracles.iter().map(|o| o.rust_ms).sum();
            let total_chromium_ms: f64 = oracles.iter().map(|o| o.chromium_ms).sum();
            let speedup_factor = if total_rust_ms > 0.0 {
                total_chromium_ms / total_rust_ms
            } else {
                0.0
            };
            let avg_chromium_peak_rss_mb =
                oracles.iter().map(|o| o.chromium_peak_rss_mb).sum::<f64>() / n;
            Some(OracleSummary {
                chromium_binary: bin,
                avg_ssim,
                min_ssim,
                avg_text_recall_pct,
                page_count_matches,
                mediabox_matches,
                total_rust_ms,
                total_chromium_ms,
                speedup_factor,
                avg_chromium_peak_rss_mb,
            })
        } else {
            None
        }
    } else {
        None
    };

    let report = ParityReport {
        repo: manifest.repo.clone(),
        upstream: manifest.upstream.clone(),
        passed,
        total,
        pass_rate_pct,
        live_oracle,
        oracle_summary,
        cases: results,
    };

    fs::write(
        "parity/parity-report.json",
        serde_json::to_string_pretty(&report)?,
    )?;
    write_parity_markdown(&report)?;

    println!(
        "\nParity: {}/{} ({:.1}%)",
        report.passed, report.total, report.pass_rate_pct
    );
    if let Some(ref os) = report.oracle_summary {
        println!(
            "Live Oracle: mean SSIM={:.4} (min {:.4}), text recall={:.2}%, pages={}/{}, MediaBox={}/{}, {:.2}ms Rust vs {:.1}ms Chrome ({:.1}x faster, Chrome RSS {:.1} MB)",
            os.avg_ssim,
            os.min_ssim,
            os.avg_text_recall_pct,
            os.page_count_matches,
            report.total,
            os.mediabox_matches,
            report.total,
            os.total_rust_ms,
            os.total_chromium_ms,
            os.speedup_factor,
            os.avg_chromium_peak_rss_mb
        );
    }

    if strict && passed != total {
        return Err(format!("parity gate failed: {}/{}", passed, total).into());
    }
    Ok(())
}

fn measure_cli_peak_rss_mb(html_path: &Path, pdf_path: &Path) -> Option<(f64, f64)> {
    let bin = Path::new("./target/release/html-css-pdf-rs");
    if !bin.exists() {
        return None;
    }
    let script = r#"
import resource, subprocess, sys, time
bin_path, html_path, pdf_path = sys.argv[1], sys.argv[2], sys.argv[3]
t0 = time.perf_counter()
proc = subprocess.Popen(
    [bin_path, "render", html_path, "-o", pdf_path],
    stdout=subprocess.DEVNULL,
    stderr=subprocess.PIPE,
)
_, err = proc.communicate()
elapsed_ms = (time.perf_counter() - t0) * 1000.0
if proc.returncode != 0:
    sys.exit(proc.returncode)
ru = resource.getrusage(resource.RUSAGE_CHILDREN)
print(f"{elapsed_ms:.3f} {ru.ru_maxrss / 1024.0:.2f}")
"#;
    let out = SysCommand::new("python3")
        .arg("-c")
        .arg(script)
        .arg(bin)
        .arg(html_path)
        .arg(pdf_path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    let mut it = s.split_whitespace();
    let ms = it.next()?.parse().ok()?;
    let rss = it.next()?.parse().ok()?;
    Some((ms, rss))
}

fn build_100page_enterprise_book_html() -> String {
    use std::fmt::Write as _;
    let mut html = String::with_capacity(220_000);
    html.push_str(
        r#"<!doctype html><html><head><meta charset="utf-8"><title>FY2026 100-Page Enterprise Financial Book</title><style>
@page {
  size: A4; margin: 16mm 14mm;
  @top-left { content: "ENTERPRISE FINANCIAL LEDGER — FY2026"; font-size: 7.5pt; color: #64748b; }
  @bottom-right { content: "Page " counter(page) " of " counter(pages); font-size: 8pt; font-weight: bold; color: #0f172a; }
}
body { font-family: Helvetica, Arial, sans-serif; font-size: 8.4pt; color: #0f172a; margin: 0; }
.sec { break-before: page; }
.sec.first { break-before: auto; }
.banner { background: linear-gradient(135deg, #0f172a 0%, #1e3a8a 60%, #0284c7 100%); color: #ffffff; border-radius: 5pt; padding: 8pt 12pt; margin-bottom: 8pt; display: flex; justify-content: space-between; align-items: center; }
.banner h2 { margin: 0; font-size: 11.5pt; }
table { width: 100%; border-collapse: collapse; }
th, td { border-bottom: 1px solid #e2e8f0; padding: 3.8pt 5pt; text-align: left; }
thead th { background: #1e293b; color: #ffffff; font-size: 7.6pt; text-transform: uppercase; }
tfoot td { background: #f8fafc; font-weight: bold; border-top: 1.5pt solid #1e3a8a; }
.num { text-align: right; }
</style></head><body>"#,
    );
    for page in 1..=100usize {
        let cls = if page == 1 { "sec first" } else { "sec" };
        let _ = write!(
            html,
            r#"<div class="{cls}"><div class="banner"><h2>Cost Center Ledger #{page:03} — Region EU-{:02}</h2><div style="font-size:8pt;color:#bae6fd;">FY2026 Audited Statement</div></div><table><colgroup><col style="width:14%;"><col style="width:46%;"><col style="width:12%;"><col style="width:14%;"><col style="width:14%;"></colgroup><thead><tr><th>Acct</th><th>Ledger Entry Description</th><th class="num">Units</th><th class="num">Rate</th><th class="num">Amount</th></tr></thead><tbody>"#,
            (page % 12) + 1
        );
        let mut total = 0.0f64;
        for r in 1..=20usize {
            let units = (r % 7) + 1;
            let rate = 45.0 + ((page + r) % 15) as f64 * 12.5;
            let amt = units as f64 * rate;
            total += amt;
            let _ = write!(
                html,
                r#"<tr><td>CC-{page:03}-{r:02}</td><td>Enterprise Infrastructure &amp; Compliance Line #{r:02}</td><td class="num">{units}</td><td class="num">{rate:.2} €</td><td class="num">{amt:.2} €</td></tr>"#
            );
        }
        let _ = write!(
            html,
            r#"</tbody><tfoot><tr><td colspan="4">Cost Center #{page:03} Period Subtotal</td><td class="num">{total:.2} €</td></tr></tfoot></table></div>"#
        );
    }
    html.push_str("</body></html>");
    html
}

fn run_bench() -> Result<(), Box<dyn std::error::Error>> {
    let invoice: Fixture = serde_json::from_str(&fs::read_to_string(
        "parity/fixtures/01_a4_invoice_table.json",
    )?)?;
    let stress20: Fixture = serde_json::from_str(&fs::read_to_string(
        "parity/fixtures/16_stress_20page_invoice_batch.json",
    )?)?;
    let opts = RenderOptions::default();
    let cache = FontCache::new();
    cache.preload_common();

    // Warmup
    let warm = render_html_to_pdf_with_cache(&invoice.html, &opts, &cache)?;
    let invoice_bytes = warm.bytes.len();

    // 1. 100-render invoice benchmark (in-process Rust library reusing FontCache)
    let mut times_us = Vec::with_capacity(100);
    let t_start = Instant::now();
    for _ in 0..100 {
        let t0 = Instant::now();
        let art = render_html_to_pdf_with_cache(&invoice.html, &opts, &cache)?;
        std::hint::black_box(&art.bytes);
        times_us.push(t0.elapsed().as_micros());
    }
    let total_100_ms = t_start.elapsed().as_secs_f64() * 1000.0;
    times_us.sort_unstable();
    let p50_ms = times_us.get(50).copied().unwrap_or(0) as f64 / 1000.0;
    let p95_ms = times_us.get(95).copied().unwrap_or(0) as f64 / 1000.0;
    let mean_ms = total_100_ms / 100.0;

    println!("=== Benchmark 1: 100x A4 B2B Invoice (in-process FontCache + TTF Subsetting) ===");
    println!(
        "  Rust total: {:.2} ms | mean: {:.3} ms | p50: {:.3} ms | p95: {:.3} ms | size: {} bytes | throughput: {:.0} PDFs/s",
        total_100_ms,
        mean_ms,
        p50_ms,
        p95_ms,
        invoice_bytes,
        100_000.0 / total_100_ms
    );

    // 2. 20-page invoice batch stress benchmark (10 iterations)
    let t_stress = Instant::now();
    let mut stress_bytes = 0usize;
    for _ in 0..10 {
        let art = render_html_to_pdf_with_cache(&stress20.html, &opts, &cache)?;
        stress_bytes = art.bytes.len();
        std::hint::black_box(&art.bytes);
    }
    let stress_mean_ms = (t_stress.elapsed().as_secs_f64() * 1000.0) / 10.0;
    println!("\n=== Benchmark 2: 20-Page Invoice Batch Stress (10x mean) ===");
    println!(
        "  Rust mean: {:.3} ms ({} bytes, 20 pages -> {:.3} ms/page)",
        stress_mean_ms,
        stress_bytes,
        stress_mean_ms / 20.0
    );

    // Also benchmark 50-page catalog stress fixture if present
    if let Ok(raw50) = fs::read_to_string("parity/fixtures/35_stress_50page_catalog.json") {
        if let Ok(stress50) = serde_json::from_str::<Fixture>(&raw50) {
            let t50 = Instant::now();
            let mut bytes50 = 0usize;
            for _ in 0..5 {
                let art = render_html_to_pdf_with_cache(&stress50.html, &opts, &cache)?;
                bytes50 = art.bytes.len();
                std::hint::black_box(&art.bytes);
            }
            let mean50_ms = (t50.elapsed().as_secs_f64() * 1000.0) / 5.0;
            println!("\n=== Benchmark 2b: 50-Page Product Catalog Stress (5x mean) ===");
            println!(
                "  Rust mean: {:.3} ms ({} bytes, 50 pages -> {:.3} ms/page)",
                mean50_ms,
                bytes50,
                mean50_ms / 50.0
            );
        }
    }

    // Benchmark 2c: 100-page enterprise financial book / catalog stress benchmark
    let book100_html = build_100page_enterprise_book_html();
    let t100 = Instant::now();
    let mut bytes100 = 0usize;
    let mut pages100 = 0usize;
    let mut last_book100_pdf = Vec::new();
    for _ in 0..3 {
        let art = render_html_to_pdf_with_cache(&book100_html, &opts, &cache)?;
        bytes100 = art.bytes.len();
        pages100 = art.page_count;
        last_book100_pdf = art.bytes;
    }
    let mean100_ms = (t100.elapsed().as_secs_f64() * 1000.0) / 3.0;

    // 3. Process-level comparison: CLI binary vs real headless Chromium (if installed)
    let work_dir = PathBuf::from("parity/tmp/bench");
    let _ = fs::remove_dir_all(&work_dir);
    fs::create_dir_all(&work_dir)?;

    let book100_html_path = work_dir.join("book100.html");
    let book100_pdf_path = work_dir.join("book100.pdf");
    fs::write(&book100_html_path, &book100_html)?;
    fs::write(&book100_pdf_path, &last_book100_pdf)?;
    let rust_cli_book100 =
        measure_cli_peak_rss_mb(&book100_html_path, &work_dir.join("rust_book100.pdf"));

    let poppler_info = SysCommand::new("pdfinfo").arg(&book100_pdf_path).output();
    let poppler_text = SysCommand::new("pdftotext")
        .arg(&book100_pdf_path)
        .arg("-")
        .output();
    let poppler_zero_stderr = poppler_info
        .as_ref()
        .is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stderr).trim().is_empty())
        && poppler_text.as_ref().is_ok_and(|o| {
            o.status.success() && String::from_utf8_lossy(&o.stderr).trim().is_empty()
        });
    if pages100 != 100 || !poppler_zero_stderr {
        return Err(format!(
            "100-page enterprise book benchmark failed validation: pages={pages100}, poppler_zero_stderr={poppler_zero_stderr}"
        )
        .into());
    }
    println!("\n=== Benchmark 2c: 100-Page Enterprise Financial Book Stress (3x mean) ===");
    println!(
        "  Rust in-process: {:.3} ms ({} bytes, {} pages -> {:.3} ms/page) | Poppler zero-stderr: PASS",
        mean100_ms,
        bytes100,
        pages100,
        mean100_ms / pages100.max(1) as f64
    );
    if let Some((cli_ms, cli_rss)) = rust_cli_book100 {
        println!(
            "  Rust cold CLI:   {cli_ms:.2} ms ({:.3} ms/page) | peak RSS: {cli_rss:.2} MB",
            cli_ms / pages100.max(1) as f64
        );
    }

    let inv_html = work_dir.join("invoice.html");
    let stress_html = work_dir.join("stress20.html");
    fs::write(&inv_html, &invoice.html)?;
    fs::write(&stress_html, &stress20.html)?;

    let rust_cli_inv = measure_cli_peak_rss_mb(&inv_html, &work_dir.join("rust_inv.pdf"));
    let rust_cli_stress = measure_cli_peak_rss_mb(&stress_html, &work_dir.join("rust_stress.pdf"));

    if let Some((ms, rss)) = rust_cli_inv {
        println!("\n=== Benchmark 3: Process Latency & Peak RSS (CLI vs Headless Chromium) ===");
        println!("  Rust CLI (1-page invoice):   {ms:.2} ms | peak RSS: {rss:.2} MB");
    }
    if let Some((ms, rss)) = rust_cli_stress {
        println!("  Rust CLI (20-page stress):   {ms:.2} ms | peak RSS: {rss:.2} MB");
    }

    if let Some(chrome) = find_chromium() {
        let mut c_inv_times = Vec::new();
        let mut c_inv_rss = 0.0f64;
        for i in 0..3 {
            let (ms, rss) = run_chromium_with_metrics(
                &chrome,
                &inv_html,
                &work_dir.join(format!("chrome_inv_{i}.pdf")),
            )?;
            c_inv_times.push(ms);
            c_inv_rss = c_inv_rss.max(rss);
        }
        let c_inv_mean = c_inv_times.iter().sum::<f64>() / c_inv_times.len() as f64;
        let (c_stress_ms, c_stress_rss) =
            run_chromium_with_metrics(&chrome, &stress_html, &work_dir.join("chrome_stress.pdf"))?;
        println!(
            "  Chromium (1-page invoice, 3x mean): {c_inv_mean:.1} ms | peak RSS: {c_inv_rss:.1} MB"
        );
        println!(
            "  Chromium (20-page stress):          {c_stress_ms:.1} ms | peak RSS: {c_stress_rss:.1} MB"
        );
        println!("\n=== Speedup & Memory Reduction Summary ===");
        println!(
            "  In-process 1-page invoice: {:.0}x faster ({:.3} ms vs {:.1} ms)",
            c_inv_mean / mean_ms.max(0.001),
            mean_ms,
            c_inv_mean
        );
        println!(
            "  In-process 20-page batch:  {:.0}x faster ({:.3} ms vs {:.1} ms)",
            c_stress_ms / stress_mean_ms.max(0.001),
            stress_mean_ms,
            c_stress_ms
        );
        if let Some((cli_ms, cli_rss)) = rust_cli_inv {
            println!(
                "  Cold CLI 1-page invoice:   {:.1}x faster ({:.2} ms vs {:.1} ms) | {:.1}x less RAM ({:.2} MB vs {:.1} MB)",
                c_inv_mean / cli_ms.max(0.01),
                cli_ms,
                c_inv_mean,
                c_inv_rss / cli_rss.max(0.1),
                cli_rss,
                c_inv_rss
            );
        }
        if let Some((cli_ms, cli_rss)) = rust_cli_stress {
            println!(
                "  Cold CLI 20-page stress:   {:.1}x faster ({:.2} ms vs {:.1} ms) | {:.1}x less RAM ({:.2} MB vs {:.1} MB)",
                c_stress_ms / cli_ms.max(0.01),
                cli_ms,
                c_stress_ms,
                c_stress_rss / cli_rss.max(0.1),
                cli_rss,
                c_stress_rss
            );
        }
    } else {
        println!("\n(Chromium not found in PATH — skipped live Chromium comparison)");
    }

    let _ = fs::remove_dir_all(&work_dir);
    let _ = fs::remove_dir("parity/tmp");
    Ok(())
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn send_http(addr: SocketAddr, req: &[u8]) -> Result<(u16, String, Vec<u8>), String> {
    let mut s = TcpStream::connect(addr).map_err(|e| format!("connect failed: {e}"))?;
    let _ = s.set_nodelay(true);
    let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
    s.write_all(req).map_err(|e| format!("write failed: {e}"))?;
    s.flush().map_err(|e| format!("flush failed: {e}"))?;
    let mut resp = Vec::with_capacity(40_960);
    s.read_to_end(&mut resp)
        .map_err(|e| format!("read failed: {e}"))?;
    let split = find_subslice(&resp, b"\r\n\r\n")
        .ok_or_else(|| "missing HTTP response header boundary".to_string())?;
    let head = String::from_utf8_lossy(resp.get(..split).unwrap_or(b"")).to_string();
    let status: u16 = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let body = resp.get(split + 4..).unwrap_or(b"").to_vec();
    Ok((status, head, body))
}

fn read_process_peak_rss_mb(pid: u32) -> f64 {
    if let Ok(status) = fs::read_to_string(format!("/proc/{pid}/status")) {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmHWM:") {
                if let Some(kb_str) = rest.split_whitespace().next() {
                    if let Ok(kb) = kb_str.parse::<f64>() {
                        return kb / 1024.0;
                    }
                }
            }
        }
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                if let Some(kb_str) = rest.split_whitespace().next() {
                    if let Ok(kb) = kb_str.parse::<f64>() {
                        return kb / 1024.0;
                    }
                }
            }
        }
    }
    if let Ok(out) = SysCommand::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .output()
    {
        if out.status.success() {
            if let Ok(kb) = String::from_utf8_lossy(&out.stdout).trim().parse::<f64>() {
                return kb / 1024.0;
            }
        }
    }
    0.0
}

fn run_bench_server(
    total_requests: usize,
    threads: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let bin = PathBuf::from("./target/release/html-css-pdf-rs");
    if !bin.exists() {
        return Err(
            "release binary ./target/release/html-css-pdf-rs not found; run `cargo build --release -p html_css_pdf-cli` first"
                .into(),
        );
    }

    let invoice: Fixture = serde_json::from_str(&fs::read_to_string(
        "parity/fixtures/01_a4_invoice_table.json",
    )?)?;

    // Reserve a free ephemeral port cleanly.
    let port = {
        let l = TcpListener::bind("127.0.0.1:0")?;
        l.local_addr()?.port()
    };
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse()?;

    let mut child = SysCommand::new(&bin)
        .args(["serve", "--host", "127.0.0.1", "--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let pid = child.id();

    // Wait for GET /health to return 200 OK.
    let health_req = b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
    let mut ready = false;
    for _ in 0..100 {
        if let Ok((200, _, _)) = send_http(addr, health_req) {
            ready = true;
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    if !ready {
        let _ = child.kill();
        let _ = child.wait();
        return Err("html-css-pdf-rs serve failed to become healthy within 5s".into());
    }

    let boundary = "----HtmlCssPdfBenchBoundary2026";
    let mp_body = format!(
        "--{boundary}\r\n\
         Content-Disposition: form-data; name=\"files\"; filename=\"index.html\"\r\n\
         Content-Type: text/html; charset=utf-8\r\n\r\n\
         {}\r\n\
         --{boundary}--\r\n",
        invoice.html
    );
    let raw_req = Arc::new(
        format!(
            "POST /forms/chromium/convert/html HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Content-Type: multipart/form-data; boundary={boundary}\r\n\
             Content-Length: {}\r\n\
             Connection: close\r\n\r\n\
             {mp_body}",
            mp_body.len()
        )
        .into_bytes(),
    );

    // Warmup request.
    let (w_status, _, w_pdf) = send_http(addr, &raw_req).inspect_err(|_| {
        let _ = child.kill();
        let _ = child.wait();
    })?;
    if w_status != 200 || !w_pdf.starts_with(b"%PDF-1.7\n") {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("warmup request failed: status={w_status}").into());
    }
    let pdf_bytes = w_pdf.len();

    let next_idx = Arc::new(AtomicUsize::new(0));
    let ok_count = Arc::new(AtomicUsize::new(0));
    let latencies_us = Arc::new(Mutex::new(Vec::<u128>::with_capacity(total_requests)));
    let errors = Arc::new(Mutex::new(Vec::<String>::new()));

    let n_threads = threads.max(1);
    let t_start = Instant::now();
    let mut handles = Vec::with_capacity(n_threads);
    for _ in 0..n_threads {
        let next_idx = Arc::clone(&next_idx);
        let ok_count = Arc::clone(&ok_count);
        let latencies_us = Arc::clone(&latencies_us);
        let errors = Arc::clone(&errors);
        let raw_req = Arc::clone(&raw_req);
        handles.push(thread::spawn(move || loop {
            let idx = next_idx.fetch_add(1, Ordering::Relaxed);
            if idx >= total_requests {
                break;
            }
            let t0 = Instant::now();
            match send_http(addr, &raw_req) {
                Ok((status, head, body)) => {
                    let us = t0.elapsed().as_micros();
                    let valid = status == 200
                        && head.contains("application/pdf")
                        && body.starts_with(b"%PDF-1.7\n")
                        && inspect_pdf(&body).is_ok_and(|info| {
                            info.has_xref && info.has_eof && info.page_count == 1
                        });
                    if valid {
                        ok_count.fetch_add(1, Ordering::Relaxed);
                        if let Ok(mut g) = latencies_us.lock() {
                            g.push(us);
                        }
                    } else if let Ok(mut g) = errors.lock() {
                        g.push(format!(
                            "req {idx}: invalid PDF response (status={status}, bytes={})",
                            body.len()
                        ));
                    }
                }
                Err(e) => {
                    if let Ok(mut g) = errors.lock() {
                        g.push(format!("req {idx}: {e}"));
                    }
                }
            }
        }));
    }

    for h in handles {
        let _ = h.join();
    }
    let total_elapsed_ms = t_start.elapsed().as_secs_f64() * 1000.0;
    let peak_server_rss_mb = read_process_peak_rss_mb(pid);

    let _ = child.kill();
    let _ = child.wait();

    let validated = ok_count.load(Ordering::Relaxed);
    let errs = errors.lock().map(|g| g.clone()).unwrap_or_default();
    if validated != total_requests || !errs.is_empty() {
        return Err(format!(
            "bench-server failed: {validated}/{total_requests} valid PDFs (first error: {})",
            errs.first().map_or("unknown", String::as_str)
        )
        .into());
    }

    let mut lats = latencies_us.lock().map(|g| g.clone()).unwrap_or_default();
    lats.sort_unstable();
    let pct = |p: f64| -> f64 {
        if lats.is_empty() {
            return 0.0;
        }
        let idx = ((lats.len() - 1) as f64 * p).round() as usize;
        lats.get(idx).copied().unwrap_or(0) as f64 / 1000.0
    };
    let p50_ms = pct(0.50);
    let p95_ms = pct(0.95);
    let p99_ms = pct(0.99);
    let mean_ms = if lats.is_empty() {
        0.0
    } else {
        (lats.iter().sum::<u128>() as f64 / lats.len() as f64) / 1000.0
    };
    let throughput_pdfs_per_sec = (total_requests as f64) / (total_elapsed_ms / 1000.0);

    let report = ServerBenchReport {
        endpoint: "/forms/chromium/convert/html".to_string(),
        total_requests,
        validated_pdfs: validated,
        threads: n_threads,
        total_elapsed_ms,
        throughput_pdfs_per_sec,
        p50_ms,
        p95_ms,
        p99_ms,
        mean_ms,
        pdf_bytes,
        peak_server_rss_mb,
    };

    fs::write(
        "parity/bench-server.json",
        serde_json::to_string_pretty(&report)?,
    )?;

    println!("=== Gotenberg Drop-In Concurrent HTTP Load Benchmark (html-css-pdf-rs serve) ===");
    println!(
        "  Endpoint:   POST {} (multipart/form-data A4 B2B invoice, {} bytes)",
        report.endpoint, report.pdf_bytes
    );
    println!(
        "  Validated:  {}/{} PDFs across {} concurrent threads",
        report.validated_pdfs, report.total_requests, report.threads
    );
    println!(
        "  Throughput: {:.1} PDFs/sec (total {:.1} ms)",
        report.throughput_pdfs_per_sec, report.total_elapsed_ms
    );
    println!(
        "  Latency:    p50={:.2} ms | mean={:.2} ms | p95={:.2} ms | p99={:.2} ms",
        report.p50_ms, report.mean_ms, report.p95_ms, report.p99_ms
    );
    println!(
        "  Server RSS: {:.2} MB peak (VmHWM)",
        report.peak_server_rss_mb
    );

    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Command::Verify {
            strict,
            live_oracle,
        } => run_verify(strict, live_oracle),
        Command::Bench => run_bench(),
        Command::BenchServer { requests, threads } => run_bench_server(requests, threads),
    }
}
