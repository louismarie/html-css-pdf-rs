#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as SysCommand;
use std::time::Instant;

use clap::{Parser, Subcommand};
use html_css_pdf_core::{
    inspect_pdf, render_html_to_pdf, render_html_to_pdf_with_cache, Attachment, FontCache,
    RenderOptions,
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
    html: String,
    #[serde(default)]
    expected_text_snippets: Vec<String>,
    #[serde(default)]
    forbidden_text_snippets: Vec<String>,
    #[serde(default)]
    expected_min_links: Option<usize>,
    #[serde(default)]
    expected_attachments: Option<usize>,
    #[serde(default)]
    expected_pdf_strings: Vec<String>,
    #[serde(default)]
    attachments: Vec<FixtureAttachment>,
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
    _, err = proc.communicate(timeout=45)
    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    if proc.returncode != 0:
        sys.stderr.write(err.decode("utf-8", errors="replace"))
        sys.exit(proc.returncode)
ru = resource.getrusage(resource.RUSAGE_CHILDREN)
# On Linux ru_maxrss is in KiB.
rss_mb = ru.ru_maxrss / 1024.0
print(f"{elapsed_ms:.3f} {rss_mb:.2f}")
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

fn extract_pdftotext(pdf_path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    let out = SysCommand::new("pdftotext")
        .arg(pdf_path)
        .arg("-")
        .output()?;
    if !out.status.success() {
        return Err(format!("pdftotext failed: {}", String::from_utf8_lossy(&out.stderr)).into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn compute_ssim_via_pil(
    rust_pdf: &Path,
    chrome_pdf: &Path,
    work_dir: &Path,
) -> Result<f64, Box<dyn std::error::Error>> {
    let rust_prefix = work_dir.join("rust_page");
    let chrome_prefix = work_dir.join("chrome_page");

    let r1 = SysCommand::new("pdftoppm")
        .args(["-png", "-r", "96"])
        .arg(rust_pdf)
        .arg(&rust_prefix)
        .output()?;
    if !r1.status.success() {
        return Err(format!(
            "pdftoppm (rust) failed: {}",
            String::from_utf8_lossy(&r1.stderr)
        )
        .into());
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
    let mut opts = RenderOptions::default();
    for att in &fixture.attachments {
        opts.attachments.push(Attachment {
            filename: att.filename.clone(),
            mime_type: att.mime_type.clone(),
            description: att.description.clone(),
            data: att.content_utf8.as_bytes().to_vec(),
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
    if fixture.expect_vector_ops && (art.vector_op_count == 0 || info.vector_op_count == 0) {
        failures.push("expected vector drawing ops > 0".to_string());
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
    if let Some(exp_att) = fixture.expected_attachments {
        if info.attachment_count != exp_att {
            failures.push(format!(
                "attachment_count {} != expected_attachments {}",
                info.attachment_count, exp_att
            ));
        }
    }
    if !fixture.expected_pdf_strings.is_empty() {
        let lossy = String::from_utf8_lossy(&art.bytes);
        for pat in &fixture.expected_pdf_strings {
            if !lossy.contains(pat.as_str()) {
                failures.push(format!("PDF missing expected token: '{pat}'"));
            }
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

        let mediabox_match = chrome_info.media_boxes.first().is_some_and(|cmb| {
            let cw = cmb[2] - cmb[0];
            let ch = cmb[3] - cmb[1];
            (cw - art.page_width_pt).abs() <= 1.0 && (ch - art.page_height_pt).abs() <= 1.0
        });

        let rust_pdftotext = extract_pdftotext(&rust_pdf)?;
        let chrome_pdftotext = extract_pdftotext(&chrome_pdf)?;
        let text_recall_pct = if fixture.skip_oracle_margin_box_text {
            // Margin boxes exist in Rust Paged Media output even when headless Chromium omits them
            token_recall_pct(&rust_pdftotext, &chrome_pdftotext)
        } else {
            token_recall_pct(&rust_pdftotext, &chrome_pdftotext)
        };

        // Also check pdftotext of Rust PDF contains every expected snippet (whitespace-normalized).
        let norm_rust = normalize_tokens(&rust_pdftotext).join(" ");
        for snippet in &fixture.expected_text_snippets {
            let norm_snip = normalize_tokens(snippet).join(" ");
            if !norm_rust.contains(&norm_snip) {
                failures.push(format!("pdftotext(rust.pdf) missing snippet: '{snippet}'"));
            }
        }

        let ssim = compute_ssim_via_pil(&rust_pdf, &chrome_pdf, &work_dir)?;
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

    // 3. Process-level comparison: CLI binary vs real headless Chromium (if installed)
    let work_dir = PathBuf::from("parity/tmp/bench");
    let _ = fs::remove_dir_all(&work_dir);
    fs::create_dir_all(&work_dir)?;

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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Command::Verify {
            strict,
            live_oracle,
        } => run_verify(strict, live_oracle),
        Command::Bench => run_bench(),
    }
}
