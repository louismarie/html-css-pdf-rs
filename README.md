# html-css-pdf-rs

> **Independent clean-room Rust reimplementation targeting compatibility with Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF).**
> Not affiliated with or endorsed by the upstream project or trademark holders.

Browser-free HTML/CSS Paged Media to PDF 1.7 rendering engine & Gotenberg-compatible HTTP microservice in pure Rust (`#![forbid(unsafe_code)]`, zero `.unwrap()`/`.expect()` in library code, deterministic byte-for-byte output).
**Why:** SaaS backends run 500 MB–1 GB Chromium/Gotenberg containers or slow Python WeasyPrint workers just to render invoices, purchase orders, and reports to PDF. `html-css-pdf-rs` renders subsetted Unicode PDFs in **1.86 ms** using **11.5 MB RAM** with a drop-in `/forms/chromium/convert/html` HTTP endpoint.

---

## Copy-Paste Prompt to Accelerate Development (Claude Code / Codex / Gemini CLI / Antigravity / Cursor)

Paste this prompt directly into your coding agent after cloning the repo to implement the next highest-impact feature and prove 100% parity automatically:

```text
Clone and work on https://github.com/louismarie/html-css-pdf-rs.

1. Read AGENTS.md, PARITY.md, and parity/manifest.json first.
2. Run `./scripts/verify-parity.sh` to see the current parity score, failing/unimplemented cases, and stability checks.
3. Pick the highest-priority unimplemented parity category from PARITY.md (or add real edge-case fixtures recorded from the upstream oracle: `chromium --headless --print-to-pdf=out.pdf input.html`).
4. Implement the missing behavior in pure, idiomatic Rust inside `crates/html_css_pdf-core` and wire it into `crates/html_css_pdf-cli`:
   - Zero `unsafe` code, zero `.unwrap()`/`.expect()` in library code, deterministic outputs.
   - Add unit tests, proptest fuzz/property tests, and differential parity cases proving exact behavioral equivalence.
5. Run `./scripts/verify-parity.sh` (which runs `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, the differential parity harness, and updates `PARITY.md`).
6. Do not mark the task done until every gate passes with zero regressions. Open a PR with the before/after PARITY.md diff and benchmark numbers (`./scripts/bench.sh`).
```

---

## Measured Parity & Performance (vs Real Headless Chromium)

Measured on Linux x86_64 against `google-chrome --headless=new --no-pdf-header-footer --print-to-pdf` across the 25-fixture corpus (`parity/manifest.json`), with `pdftotext` Unicode text extraction and 96-DPI `pdftoppm` windowed SSIM visual diffing:

### Differential Parity Summary

| Metric | Measured Result |
|---|---|
| Structural & text corpus gate (`verify --strict`) | **25/25 (100.0%)** |
| Page count parity vs Headless Chromium | **25/25 (100.0%)** |
| MediaBox dimension parity (±1.0 pt) | **25/25 (100.0%)** |
| `pdftotext` Unicode token recall vs Headless Chromium | **100.00%** across all 25 fixtures (FR/DE/ES/PL/CS/EL + `€£¥—«»•✓±×÷`) |
| Rasterized 96-DPI visual SSIM (mean across 25 fixtures) | **0.9722** (min **0.9324** across entire corpus) |
| Byte-for-byte determinism | **25/25 (100.0%)** |
| Memory safety & panic safety | `#![forbid(unsafe_code)]`, 0 `.unwrap()`/`.expect()` in `html_css_pdf-core`, `proptest` fuzz-tested |

### Visual SSIM & TrueType Subsetting Size Impact (Before vs After)

Pure-Rust TrueType glyph subsetting (`subsetter`, `#![forbid(unsafe_code)]` compatible) strips unused glyphs from embedded `/FontFile2` streams while preserving 100.0% `pdftotext` Unicode extraction via remapped `/ToUnicode` CMaps:

| Fixture | PDF Size (Full TTF) | PDF Size (Subsetted) | Size Reduction | 96-DPI Visual SSIM |
|---|---:|---:|---:|---:|
| `01_a4_invoice_table` (A4 B2B invoice) | 498.1 KB | **34.2 KB** | **14.6x smaller** | **0.9853** |
| `02_multipage_break` (3-page report) | 488.4 KB | **18.2 KB** | **26.9x smaller** | **0.9978** |
| `03_us_letter_report` (US Letter Serif) | 966.5 KB | **40.1 KB** | **24.1x smaller** | **0.9798** |
| `05_purchase_order_60rows_thead` (60-row repeating `<thead>`) | 569.3 KB | **105.1 KB** | **5.4x smaller** | **0.9392** (was 0.8303) |
| `12_malformed_html_resilience` (Quirks recovery) | 491.6 KB | **26.0 KB** | **18.9x smaller** | **0.9753** (was 0.8768) |
| `13_typography_lists_monospace` (Multi-family) | 942.6 KB | **38.8 KB** | **24.3x smaller** | **0.9757** |
| `21_unicode_multilingual_ttf` (7 languages + symbols) | 927.6 KB | **47.3 KB** | **19.6x smaller** | **0.9595** |
| `22_multipage_100row_ledger_thead_tfoot` (100-row ledger) | 652.7 KB | **192.8 KB** | **3.4x smaller** | **0.9427** (was 0.8027) |
| `23_links_and_metadata` (`/Annots` + `/Info`) | — | **34.4 KB** | Subsetted | **0.9740** |
| `24_embedded_xml_attachment` (Factur-X `/AF` XML) | — | **40.4 KB** | Subsetted | **0.9774** |
| `25_at_font_face` (Local `@font-face` TTF) | — | **57.5 KB** | Subsetted | **0.9519** |

### Latency & Peak RSS Benchmark (`./scripts/bench.sh`)

| Workload | `html-css-pdf-rs` (In-Process `FontCache`) | `html-css-pdf-rs` (Cold CLI) | Headless Chromium | Speedup / RAM Savings |
|---|---:|---:|---:|---|
| 1-page A4 B2B Invoice (100x mean, subsetted TTF) | **1.86 ms** (537 PDFs/s) | **5.97 ms** / **11.5 MB RSS** | 465.5 ms / 210.1 MB RSS | **250x faster** in-process · **78.0x faster** CLI · **18.3x less RAM** |
| 20-page Invoice Batch Stress (subsetted TTF) | **19.11 ms** (0.96 ms/page) | **31.05 ms** / **11.4 MB RSS** | 519.5 ms / 216.8 MB RSS | **27x faster** in-process · **16.7x faster** CLI · **19.1x less RAM** |
| HTTP Microservice (`serve` mode, warm `/render`) | **1.36 ms** / request | — | ~465+ ms / 500+ MB Gotenberg container | Drop-in Gotenberg replacement |

See [PARITY.md](./PARITY.md) for the live auto-generated per-fixture scoreboard.

---

## CLI, Gotenberg-Compatible HTTP Server & Library Usage

### Gotenberg Drop-In HTTP Microservice (`html-css-pdf-rs serve`)

Start a lightweight, zero-browser HTTP server reusing an in-memory `FontCache` across concurrent requests:

```bash
# Start listening on http://127.0.0.1:3000 (preloads common system TTF faces)
html-css-pdf-rs serve --host 127.0.0.1 --port 3000

# Health check -> {"status":"up"}
curl http://127.0.0.1:3000/health

# Direct HTML -> PDF endpoint
curl -X POST http://127.0.0.1:3000/render \
  -H "Content-Type: text/html; charset=utf-8" \
  --data-binary @invoice.html -o invoice.pdf

# Drop-in Gotenberg endpoint (multipart/form-data with index.html + optional landscape/paperWidth/marginTop...)
curl -X POST http://127.0.0.1:3000/forms/chromium/convert/html \
  -F "files=@index.html" \
  -o invoice.pdf
```

### CLI (`html-css-pdf-rs`)

```bash
# Render an HTML/CSS document to PDF 1.7 (honors @page size & margins)
cargo run --release -p html_css_pdf-cli -- render invoice.html -o invoice.pdf

# Embed a Factur-X / ZUGFeRD XML or CSV attachment (/Names /EmbeddedFiles + /AF)
cargo run --release -p html_css_pdf-cli -- render invoice.html -o facturx.pdf \
  --attach factur-x.xml --attach-mime application/xml

# Override page size, orientation, uniform margin, or custom TrueType font directory
cargo run --release -p html_css_pdf-cli -- render report.html -o report.pdf \
  --page-size Letter --landscape --margin 15mm --font-dir /usr/share/fonts/truetype/liberation

# Inspect any PDF's structure (version, MediaBox, pages, links, attachments, xref/EOF, vector & text ops)
cargo run --release -p html_css_pdf-cli -- inspect facturx.pdf
```

### Rust Library (`html_css_pdf-core`)

```rust
use html_css_pdf_core::{render_html_to_pdf_with_cache, Attachment, FontCache, RenderOptions};

// Create once and reuse across threads/requests for sub-2ms renders:
let cache = FontCache::new();
cache.preload_common();

let opts = RenderOptions {
    attachments: vec![Attachment {
        filename: "factur-x.xml".into(),
        mime_type: "application/xml".into(),
        description: Some("Factur-X e-invoice payload".into()),
        data: b"<CrossIndustryInvoice/>".to_vec(),
    }],
    ..RenderOptions::default()
};

let artifact = render_html_to_pdf_with_cache(
    "<!doctype html><html><head><title>Invoice #1</title><meta name=\"author\" content=\"Billing\"></head><body><h1>Invoice #1</h1><p><a href=\"https://pay.example.com\">Pay Online</a></p></body></html>",
    &opts,
    &cache,
)?;
std::fs::write("out.pdf", &artifact.bytes)?;
```

---

## Parity & Stability Verification Harness

Every feature in this repository is gated by a **differential parity harness** (`crates/html_css_pdf-parity`) and **property-based stability tests** (`proptest`):

- **Oracle:** Headless Chromium (`--print-to-pdf`) + `pdftotext` extraction + `pdftoppm` 96-DPI rasterization + windowed SSIM visual diff + PDF 1.7 structure/MediaBox/links/attachments/vector verification
- **Modes:**
  - `cargo run -p html_css_pdf-parity -- verify --strict` — runs the Rust engine against all 25 recorded fixtures & invariants, regenerates `PARITY.md` and `parity/parity-report.json`.
  - `cargo run -p html_css_pdf-parity -- verify --strict --live-oracle` — runs both headless Chromium and the Rust engine side-by-side and compares page count, MediaBox, `pdftotext` recall, 96-DPI SSIM, latency, and peak RSS.
  - `./scripts/verify-parity.sh` — full local & CI quality gate (`fmt`, `clippy -D warnings`, unit tests, live HTTP server integration tests, `proptest` fuzzing, parity harness, release build).
  - `./scripts/bench.sh` — reproducible 100-render latency, 20-page stress, and peak-RSS comparison against headless Chromium.

### Parity Matrix Status

- [x] HTML5 parsing (implied tags, entity decoding, malformed recovery, Quirks Mode table/margin rules) + CSS selector cascade, specificity, `!important`, inheritance, `var()` custom properties, shorthands, `@media print`
- [x] CSS Paged Media (`@page`, size A4/Letter/Legal/A3/A5, margins, landscape/portrait, margin boxes `@top-left`/`@top-center`/`@top-right`/`@bottom-left`/`@bottom-center`/`@bottom-right` with `counter(page)`/`counter(pages)`, `page-break-before`/`break-after`, `break-inside: avoid`)
- [x] Layout parity: Block, Inline, Flexbox (`flex`, `justify-content`, `align-items`, `gap`), CSS Grid (`grid-template-columns` with `fr`/`px`/`mm`/`%`/`auto`/`repeat()`, `gap`), `position: relative` / `position: absolute`, Table (collapsed/separate borders, `colspan`, repeating `<thead>` and `<tfoot>` across pages), lists, vector borders/backgrounds/Bezier `border-radius`
- [x] TrueType Font Subsetting, Pair Kerning, `FontCache` & `@font-face`: glyph-level subsetting via pure-Rust `subsetter` (15x–27x smaller PDFs), `/Type0` + `/CIDFontType2` + `/Identity-H` + remapped `/W` & `/ToUnicode` CMap, TrueType `kern` Format 0 kerning (`TJ`), reusable thread-safe `FontCache`, local `@font-face` `.ttf` loading, `--font-dir`, and graceful Type1 WinAnsi fallback
- [x] Embedded Raster Images & Inline Vector Graphics: PNG (`/FlateDecode` RGB + `/SMask` alpha) & JPEG (`/DCTDecode` zero-recompression) via base64 data URIs or local paths with `object-fit`; native inline `<svg>` (`rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, `path`, `g transform`, `text`)
- [x] Production B2B PDF 1.7 Features: clickable `<a href="...">` PDF URI `/Annots`, PDF `/Info` metadata (`<title>`, `<meta name="author|subject|keywords">`), PDF/A-3 style embedded file attachments (`/Names /EmbeddedFiles` + `/AF` via `--attach` / `RenderOptions::attachments`), and drop-in Gotenberg HTTP microservice mode (`serve`)
- [ ] WOFF2/OTF web font decoding, PDF outline bookmarks (`<h1>`–`<h6>`), CSS `transform` & `box-shadow`

## Workspace Layout

```text
html-css-pdf-rs/
├── crates/
│   ├── html_css_pdf-core/     # Pure Rust HTML/CSS layout, TTF subsetter/FontCache, PNG/JPEG/SVG & PDF 1.7 engine
│   ├── html_css_pdf-cli/      # CLI binary (`render`, `serve` Gotenberg-compatible HTTP server, `inspect`)
│   └── html_css_pdf-parity/   # Differential Chromium oracle runner, SSIM diff, PARITY.md generator
├── parity/
│   ├── manifest.json          # 25-fixture registry, descriptions, oracle command
│   └── fixtures/              # Realistic B2B HTML/CSS Paged Media fixtures (tables, images, SVG, Grid, links, XML attachments, @font-face)
├── scripts/
│   ├── verify-parity.sh       # Complete verification gate (used by CI & agents)
│   ├── bench.sh               # Headless Chromium vs Rust performance & peak RSS benchmark
│   └── gen-font-metrics.py    # Liberation font metric table generator
├── AGENTS.md                  # Rules & workflow for AI coding agents
├── PARITY.md                  # Auto-generated parity scoreboard
└── .github/workflows/
    ├── ci.yml                 # Automated CI parity & clippy gate
    └── release.yml            # Cross-platform release binaries (Linux/macOS/Windows)
```

## Quickstart

```bash
cargo test --workspace
./scripts/verify-parity.sh
cargo run -p html_css_pdf-parity -- verify --strict --live-oracle
./scripts/bench.sh
```

## License

[MIT](./LICENSE)
