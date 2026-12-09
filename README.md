# html-css-pdf-rs

> **Independent clean-room Rust reimplementation targeting compatibility with Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF).**
> Not affiliated with or endorsed by the upstream project or trademark holders.

Browser-free HTML/CSS Paged Media to PDF 1.7 / **PDF/A-3b** rendering engine & Gotenberg-compatible HTTP microservice in pure Rust (`#![forbid(unsafe_code)]`, zero `.unwrap()`/`.expect()` in library code, deterministic byte-for-byte output).
**Why:** SaaS backends run 500 MB–1 GB Chromium/Gotenberg containers or slow Python WeasyPrint workers just to render invoices, quotes, contracts, and reports to PDF. `html-css-pdf-rs` renders subsetted Unicode, bookmarked (`/Outlines`), and PDF/A-3b Factur-X PDFs at up to **1,278 PDFs/sec** (or **488 PDFs/sec** under heavy load) using **11–16 MB peak RSS** with a sandboxed, drop-in `/forms/chromium/convert/html` HTTP endpoint and **0.9894 mean visual SSIM** across **51 live headless `google-chrome` fixtures**.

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

Measured on Linux x86_64 against `google-chrome --headless=new --no-pdf-header-footer --print-to-pdf` across the **51-fixture print-to-PDF corpus** (`parity/manifest.json`), with `pdftotext` Unicode text extraction, Poppler zero-stderr validation (`pdfinfo`/`pdftotext`/`pdftoppm`), and 96-DPI `pdftoppm` windowed SSIM visual diffing:

### Differential Parity Summary

| Metric | Measured Result |
|---|---|
| Structural, Poppler zero-stderr & text corpus gate (`verify --strict`) | **51/51 (100.0%)** |
| Page count parity vs Headless Chromium | **51/51 (100.0%)** |
| MediaBox dimension parity (±1.0 pt) | **51/51 (100.0%)** |
| `pdftotext` Unicode token recall vs Headless Chromium | **99.88%** across all 51 fixtures (100.0% on 49/51; rotated diagonal watermark splits letters vertically in Poppler and broken `<img>` fallback omits `alt` text) |
| Rasterized 96-DPI visual SSIM (mean across 51 fixtures) | **0.9894** (min **0.9523** across entire corpus) |
| Auto-generated PDF Bookmarks (`/Outlines`) | Hierarchical `<h1>`–`<h3>` outline tree with exact page & Y `/Dest`, UTF-16BE Unicode titles, toggleable via `--bookmarks` / `--no-bookmarks` |
| PDF/A-3b e-invoicing compliance (`--pdfa3`) | XMP `/Metadata` (`pdfaid:part=3`, `conformance=B`, Factur-X extension schema), sRGB ICC v2.1 `/OutputIntents`, `/MarkInfo`, `/AF` + `/AFRelationship`, deterministic `/ID`, 0 unembedded fonts |
| Security & DoS hardening | `ResourceLoader` LFI/size-cap/regular-file sandbox (`FileAccess::Deny` in `serve` mode), Servo-style linear selector matcher + memoized `~` sibling cache, bounded `:not()` / `calc()` / DOM depth, overflow-safe `:nth-child`, PDF operand clamping, strict HTTP `413`/`400` validation |
| Byte-for-byte determinism | **51/51 (100.0%)** |
| Memory safety & panic safety | `#![forbid(unsafe_code)]`, 0 `.unwrap()`/`.expect()` in `html_css_pdf-core`, `proptest` fuzz-tested |

### Visual SSIM & TrueType Subsetting Size Impact

Pure-Rust TrueType glyph subsetting (`subsetter`, `#![forbid(unsafe_code)]` compatible) strips unused glyphs from embedded `/FontFile2` streams while preserving Unicode extraction via remapped `/ToUnicode` CMaps and OpenType `GPOS` + `kern` pair kerning:

| Fixture | PDF Size | 96-DPI Visual SSIM | Highlight |
|---|---:|---:|---|
| `01_a4_invoice_table` (A4 B2B invoice) | **34.2 KB** | **0.9984** | 14.6x smaller than unsubsetted TTF |
| `02_multipage_break` (3-page report) | **18.2 KB** | **0.9999** | 26.9x smaller than unsubsetted TTF |
| `05_purchase_order_60rows_thead` (60-row repeating `<thead>`) | **105.2 KB** | **0.9967** | Exact multi-page table continuation |
| `22_multipage_100row_ledger_thead_tfoot` (100-row ledger) | **192.9 KB** | **0.9954** | Repeating `<thead>` + `<tfoot>` |
| `26_facturx_pdfa3_invoice` (PDF/A-3b Factur-X + PNG + SVG QR) | **59.5 KB** | **0.9902** | Full XMP + sRGB ICC + `/AFRelationship /Alternative` |
| `27_position_fixed_running_header_footer` (4-page contract) | **55.5 KB** | **0.9823** | `position: fixed` header & footer on all 4 pages |
| `28_table_rowspan_colspan_statement` (Financial statement) | **38.7 KB** | **0.9976** | Combined `rowspan` + `colspan` + `table-layout: fixed` |
| `29_rotated_watermark_and_opacity` (Diagonal watermark) | **31.3 KB** | **0.9966** | `transform: rotate(-35deg)` (`cm`) + `opacity: 0.18` (`/ExtGState`) |
| `30_gradients_and_box_shadows` (Executive KPI summary) | **40.6 KB** | **0.9940** | Native PDF Type 2 Axial `/Shading` + soft layered `box-shadow` |
| `31_overflow_hidden_clipping` (Clipped rounded cards) | **28.9 KB** | **0.9936** | Rounded `overflow: hidden` PDF clipping path (`W n`) |
| `32_svg_complex_charts_and_paths` (Multi-series SVG chart) | **28.0 KB** | **0.9892** | Cubic & quadratic Bezier curves + dashed grid + legend |
| `33_toc_internal_anchor_links` (3-page TOC + `#id` links) | **28.6 KB** | **0.9987** | Clickable internal `/Dest` page links + external `/URI` |
| `34_complex_nested_flexbox_invoice` (Shipping label & barcode) | **50.3 KB** | **0.9828** | Nested Flexbox rows/cols + inline SVG barcode + Grid |
| `35_stress_50page_catalog` (50-page catalog stress) | **970.5 KB** | **0.9922** | 50 pages / 10,650 vector ops |
| `36_media_print_vs_screen` (`@media print` vs `screen`) | **41.3 KB** | **0.9947** | Strips screen navbars/sidebars, renders print-only header/footer |
| `37_dashed_dotted_double_borders` (Receipt & voucher) | **34.7 KB** | **0.9734** | Native PDF `[4 3] 0 d`, `[1 2] 0 d` & double totals borders |
| `38_text_decoration_transform_spacing` (Promo catalog) | **30.1 KB** | **0.9992** | `line-through`, `underline`, `text-transform`, PDF `Tc` `letter-spacing` |
| `39_whitespace_pre_and_ellipsis` (Code & SKU cards) | **39.8 KB** | **0.9849** | `white-space: pre` / `pre-wrap` + `nowrap` + `text-overflow: ellipsis` |
| `40_flexbox_column_and_wrap` (Tags & vertical cards) | **41.8 KB** | **0.9913** | `flex-wrap: wrap`, `flex-direction: column`, `align-items`/`align-self` |
| `41_multicolumn_terms_sheet` (2-column legal terms) | **41.7 KB** | **0.9957** | Balanced `column-count: 2` + `column-gap` + `column-rule` |
| `42_css_counters_legal_contract` (2-page MSA contract) | **36.4 KB** | **0.9910** | `counter-reset`/`counter-increment` `1.`/`1.1.` + PDF `/Outlines` |
| `43_background_image_certificate` (Award certificate) | **31.4 KB** | **0.9854** | Embedded PNG `background-image` (`cover` & `contain`) |
| `44_separate_border_spacing_table` (Pricing matrix) | **47.9 KB** | **0.9853** | `border-collapse: separate; border-spacing: 6px` + rounded cells |
| `45_dense_b2b_french_quote` (French B2B Devis + CGV) | **82.0 KB** | **0.9841** | Multi-rate TVA 5.5%/10%/20%, IBAN/BIC, signature & 2-col CGV |
| `46_medical_lab_report` (Clinical lab tabular report) | **64.8 KB** | **0.9523** | Dense clinical table with 14 inline SVG range bars & status pills |
| `47_logistics_packing_manifest` (A4 landscape 40-item) | **148.8 KB** | **0.9900** | A4 landscape 40 rows, SVG barcode, totals & repeating `<thead>` |
| `48_bookmarks_technical_manual` (6-page reference manual) | **65.3 KB** | **0.9853** | 17 hierarchical PDF `/Outlines` (`h1`–`h3`) + 10 internal TOC links |
| `49_paginated_pos_rel_abs` (2-page paginated `pos:rel` + `pos:abs`) | **40.5 KB** | **0.9575** | Multi-page `position: relative` container + shifted callout + corner stamps |
| `50_calc_nth_child_zebra_iban_wrap` (SEPA wire sheet) | **58.6 KB** | **0.9790** | CSS `calc()` geometry, `:nth-child()` zebra rows & `overflow-wrap: break-word` IBANs |
| `51_adversarial_resilience_corrupt_img_and_selectors` (Resilience suite) | **28.3 KB** | **0.9872** | Memoized `~` + `:not()`, corrupt PNG/JPEG fallback (0 Poppler stderr), URI sanitization |

### Latency, Throughput & Peak RSS Benchmarks (`bench-server` & `./scripts/bench.sh`)

| Workload | `html-css-pdf-rs` | Headless Chromium / Gotenberg | Speedup / RAM Savings |
|---|---:|---:|---|
| **Gotenberg HTTP load test (`bench-server`)**: 200 concurrent multipart requests (`POST /forms/chromium/convert/html`, 8 threads) | **1,277.7 PDFs/sec** · p50 **4.75 ms** · p99 **11.69 ms** · **14.6 MB peak RSS** (200/200 validated) | ~1–3 PDFs/s per Chrome tab · 500 MB–1 GB+ container | Drop-in Gotenberg replacement at >1k PDFs/s |
| 1-page A4 B2B Invoice (in-process `FontCache`, 100x mean) | **1.94 ms** (516 PDFs/s single-thread) | 961.4 ms / 211.4 MB RSS | **496x faster** in-process |
| 1-page A4 B2B Invoice (cold CLI process) | **24.86 ms** · **11.5 MB peak RSS** | 961.4 ms / 211.4 MB RSS | **38.7x faster** · **18.4x less RAM** |
| 20-page Invoice Batch Stress (in-process / cold CLI) | **21.59 ms** (1.08 ms/page) / **36.13 ms** (**11.4 MB RSS**) | 1,069.7 ms / 216.9 MB RSS | **50x faster** in-process · **19.1x less RAM** |
| 50-page Product Catalog Stress (in-process, 10,650 vector ops) | **167.78 ms** (3.36 ms/page, 954 KB) | 1,698 ms / ~220 MB RSS | **10x faster** · **0.9922 SSIM** |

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

# Drop-in Gotenberg endpoint (multipart/form-data with index.html + optional landscape/paperWidth/marginTop/pdfa=PDF/A-3b...)
curl -X POST http://127.0.0.1:3000/forms/chromium/convert/html \
  -F "files=@index.html" \
  -F "pdfa=PDF/A-3b" \
  -o invoice.pdf
```

### CLI (`html-css-pdf-rs`)

```bash
# Render an HTML/CSS document to PDF 1.7 (honors @page size & margins, auto-generates /Outlines bookmarks from <h1>-<h3>)
cargo run --release -p html_css_pdf-cli -- render invoice.html -o invoice.pdf

# Disable automatic PDF /Outlines bookmarks if desired
cargo run --release -p html_css_pdf-cli -- render invoice.html -o invoice.pdf --no-bookmarks

# Emit ISO 19005-3 PDF/A-3b with embedded Factur-X / ZUGFeRD XML (/Metadata XMP + sRGB ICC + /AF)
cargo run --release -p html_css_pdf-cli -- render invoice.html -o facturx.pdf \
  --pdfa3 --attach factur-x.xml --attach-mime application/xml

# Override page size, orientation, uniform margin, filesystem policy, or custom TrueType font directory
cargo run --release -p html_css_pdf-cli -- render report.html -o report.pdf \
  --page-size Letter --landscape --margin 15mm --file-access base-dir --font-dir /usr/share/fonts/truetype/liberation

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
    pdfa3: true,
    attachments: vec![Attachment {
        filename: "factur-x.xml".into(),
        mime_type: "application/xml".into(),
        description: Some("Factur-X e-invoice payload".into()),
        data: b"<CrossIndustryInvoice/>".to_vec(),
        relationship: Some("Alternative".into()),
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
  - `cargo run -p html_css_pdf-parity -- verify --strict` — runs the Rust engine against all 51 recorded fixtures, Poppler zero-stderr checks, & invariants, regenerates `PARITY.md` and `parity/parity-report.json`.
  - `cargo run --release -p html_css_pdf-parity -- verify --strict --live-oracle` — runs both headless Chromium and the Rust engine side-by-side and compares page count, MediaBox, `pdftotext` recall, 96-DPI SSIM, latency, and peak RSS.
  - `cargo run --release -p html_css_pdf-parity -- bench-server` — boots `html-css-pdf-rs serve`, fires 200 concurrent Gotenberg multipart requests across 8 threads, validates every returned PDF, and measures throughput, p50/p99 latency, and peak server RSS.
  - `./scripts/verify-parity.sh` — full local & CI quality gate (`fmt`, `clippy -D warnings`, unit tests, live HTTP server integration tests, `proptest` fuzzing, parity harness, release build).
  - `./scripts/bench.sh` — reproducible 100-render latency, 20-page & 50-page stress, and peak-RSS comparison against headless Chromium.

### Parity Matrix Status

- [x] HTML5 parsing (implied tags, entity decoding, malformed recovery, bounded nesting depth, Quirks Mode table/margin rules) + Servo-style linear CSS selector cascade with memoized `~` sibling cache, tag-bucketed `RuleIndex`, specificity, `!important`, inheritance, `var()` custom properties, **`calc()` expressions**, shorthands, `@media print` vs `@media screen` (including `<style media="...">` and `@media not screen`), `::before` / `::after` pseudo-elements, and **CSS Counters** (`counter-reset`, `counter-increment`, `counter-set`, `counter()`, `counters()`)
- [x] CSS Paged Media (`@page`, size A4/Letter/Legal/A3/A5, margins, landscape/portrait, margin boxes `@top-left`/`@top-center`/`@top-right`/`@bottom-left`/`@bottom-center`/`@bottom-right` with `counter(page)`/`counter(pages)`, `page-break-before`/`break-after`, `break-inside: avoid`)
- [x] Modern CSS Layout & Visual Effects: Block, Inline, full **Flexbox** (`flex-direction: row | column`, `flex-wrap: wrap`, `justify-content`, `align-items`, `align-self`, `gap`, `margin: auto`), **CSS Multi-Column** (`column-count`, `column-gap`, `column-rule`, `column-span: all`), CSS Grid (`grid-template-columns` with `fr`/`px`/`mm`/`%`/`calc()`/`auto`/`repeat()`, `gap`), paginated `position: relative` / `position: absolute` / **`position: fixed`** (repeated on every page), Table (collapsed & **`border-collapse: separate` + `border-spacing`**, `colspan` + **`rowspan`**, **`table-layout: fixed`** vs `auto`, repeating `<thead>` & `<tfoot>`), **dashed/dotted/double borders** (native PDF `[4 3] 0 d` / `[1 2] 0 d` dash operators), **`background-image: url(...)`** (`cover` / `contain`), **`linear-gradient(...)`** (native PDF Type 2 Axial `/Shading`), **`box-shadow`** (soft layered `/ExtGState` alpha), **`transform`** (`rotate`, `scale`, `translate` via PDF `cm`), **`opacity`** (`/ExtGState` `/ca` & `/CA`), **`overflow: hidden`** (PDF `W n` clipping paths including rounded corners)
- [x] Typography & Text Control: TrueType glyph subsetting via pure-Rust `subsetter` (15x–27x smaller PDFs), `/Type0` + `/CIDFontType2` + `/Identity-H` + remapped `/W` & `/ToUnicode` CMap, OpenType **`GPOS` PairPos (Format 1 & 2)** + legacy `kern` Format 0 kerning (`TJ`), reusable thread-safe `FontCache`, local `@font-face` `.ttf` loading, `--font-dir`, **`text-decoration: underline | line-through | overline`**, **`text-transform`**, **`letter-spacing`** (PDF `Tc`), **`white-space: pre | pre-wrap | nowrap`**, **`overflow-wrap: break-word | anywhere`** / **`word-break: break-all`**, and **`text-overflow: ellipsis`**
- [x] Embedded Raster Images, Sandbox & Inline Vector Graphics: PNG (`/FlateDecode` RGB + `/SMask` alpha) & structurally validated JPEG (`/DCTDecode` zero-recompression) via base64 data URIs, in-memory multipart assets, or policy-sandboxed local paths (`FileAccess::Unrestricted | BaseDirOnly | Deny`, regular files only, size-capped) with `object-fit` and `background-size`; native inline `<svg>` (`rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, `path` including cubic/quadratic Beziers & arcs, `g transform`, `text`)
- [x] Production B2B PDF 1.7 & **PDF/A-3b** Features: **auto-generated hierarchical PDF Bookmarks / Document Outline (`/Outlines`)** from `<h1>`–`<h3>` (`--bookmarks` / `--no-bookmarks`), sanitized clickable `<a href="...">` external `/URI` and internal `<a href="#id">` **`/Dest`** page anchor links, PDF `/Info` metadata, full **PDF/A-3b** mode (`--pdfa3` / `pdfa=PDF/A-3b`: XMP `/Metadata` with Factur-X extension schema, embedded sRGB ICC v2.1 `/OutputIntents`, `/MarkInfo`, deterministic `/ID`, `/AF` + `/EmbeddedFiles` + `/AFRelationship /Alternative`, 100% embedded fonts), and sandboxed drop-in Gotenberg HTTP microservice mode (`serve`, `FileAccess::Deny`, `413`/`400` validation)
- [ ] WOFF2/OTF web font decoding, radial CSS gradients

## Workspace Layout

```text
html-css-pdf-rs/
├── crates/
│   ├── html_css_pdf-core/     # Pure Rust HTML/CSS layout, TTF subsetter/FontCache, PNG/JPEG/SVG & PDF 1.7 engine
│   ├── html_css_pdf-cli/      # CLI binary (`render`, `serve` Gotenberg-compatible HTTP server, `inspect`)
│   └── html_css_pdf-parity/   # Differential Chromium oracle runner, SSIM diff, PARITY.md generator
├── parity/
│   ├── manifest.json          # 51-fixture registry, descriptions, oracle command
│   └── fixtures/              # Realistic B2B HTML/CSS Paged Media fixtures (PDF/A-3b, outlines, multi-column, counters, borders, flexbox, SVG, TOC, 50p stress)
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
cargo run --release -p html_css_pdf-parity -- verify --strict --live-oracle
cargo run --release -p html_css_pdf-parity -- bench-server
./scripts/bench.sh
```

## License

[MIT](./LICENSE)
