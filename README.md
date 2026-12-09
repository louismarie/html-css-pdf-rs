# html-css-pdf-rs

> **Independent clean-room Rust reimplementation targeting compatibility with Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF).**
> Not affiliated with or endorsed by the upstream project or trademark holders.

Browser-free HTML/CSS Paged Media to PDF 1.7 rendering engine in pure Rust (`#![forbid(unsafe_code)]`, zero `.unwrap()`/`.expect()` in library code, deterministic byte-for-byte output).
**Why:** SaaS backends run 500 MB–1 GB Chromium/Gotenberg containers or slow Python WeasyPrint workers just to render invoices, purchase orders, and reports to PDF.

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

Measured on Linux x86_64 against `google-chrome --headless=new --no-pdf-header-footer --print-to-pdf` across the 22-fixture corpus (`parity/manifest.json`), with `pdftotext` Unicode text extraction and 96-DPI `pdftoppm` windowed SSIM visual diffing:

### Differential Parity Summary

| Metric | Measured Result |
|---|---|
| Structural & text corpus gate (`verify --strict`) | **22/22 (100.0%)** |
| Page count parity vs Headless Chromium | **22/22 (100.0%)** |
| MediaBox dimension parity (±1.0 pt) | **22/22 (100.0%)** |
| `pdftotext` Unicode token recall vs Headless Chromium | **100.00%** across all 22 fixtures (FR/DE/ES/PL/CS/EL + `€£¥—«»•✓±×÷`) |
| Rasterized 96-DPI visual SSIM (mean across 22 fixtures) | **0.9525** (A4 invoice: **0.9681**, PNG+SVG invoice: **0.9643**, CSS Grid KPI: **0.9573**, JPEG catalog: **0.9550**, `@page` + absolute badges: **0.9716**, Page breaks: **0.9975**) |
| Byte-for-byte determinism | **22/22 (100.0%)** |
| Memory safety & panic safety | `#![forbid(unsafe_code)]`, 0 `.unwrap()`/`.expect()` in `html_css_pdf-core`, `proptest` fuzz-tested |

### Latency & Peak RSS Benchmark (`./scripts/bench.sh`)

| Workload | `html-css-pdf-rs` (In-Process) | `html-css-pdf-rs` (Cold CLI) | Headless Chromium | Speedup / RAM Savings |
|---|---:|---:|---:|---|
| 1-page A4 B2B Invoice (100x mean, embedded TTF) | **2.58 ms** (388 PDFs/s) | **12.20 ms** / **11.4 MB RSS** | 547.3 ms / 209.7 MB RSS | **212x faster** in-process · **44.9x faster** CLI · **18.4x less RAM** |
| 20-page Invoice Batch Stress (embedded TTF) | **17.42 ms** (0.87 ms/page) | **27.60 ms** / **11.4 MB RSS** | 587.2 ms / 213.8 MB RSS | **34x faster** in-process · **21.3x faster** CLI · **18.8x less RAM** |

See [PARITY.md](./PARITY.md) for the live auto-generated per-fixture scoreboard.

---

## CLI & Library Usage

### CLI (`html-css-pdf-rs`)

```bash
# Render an HTML/CSS document to PDF 1.7 (honors @page size & margins)
cargo run --release -p html_css_pdf-cli -- render invoice.html -o invoice.pdf

# Override page size, orientation, uniform margin, or custom TrueType font directory
cargo run --release -p html_css_pdf-cli -- render report.html -o report.pdf \
  --page-size Letter --landscape --margin 15mm --font-dir /usr/share/fonts/truetype/liberation

# Inspect any PDF's structure (version, MediaBox, pages, xref/EOF, vector & text ops)
cargo run --release -p html_css_pdf-cli -- inspect invoice.pdf
```

### Rust Library (`html_css_pdf-core`)

```rust
use html_css_pdf_core::{render_html_to_pdf, RenderOptions};

let artifact = render_html_to_pdf(
    "<!doctype html><html><head><style>@page { size: A4; margin: 20mm; }</style></head><body><h1>Invoice #1</h1></body></html>",
    &RenderOptions::default(),
)?;
std::fs::write("out.pdf", &artifact.bytes)?;
```

---

## Parity & Stability Verification Harness

Every feature in this repository is gated by a **differential parity harness** (`crates/html_css_pdf-parity`) and **property-based stability tests** (`proptest`):

- **Oracle:** Headless Chromium (`--print-to-pdf`) + `pdftotext` extraction + `pdftoppm` 96-DPI rasterization + windowed SSIM visual diff + PDF 1.7 structure/MediaBox/vector verification
- **Modes:**
  - `cargo run -p html_css_pdf-parity -- verify --strict` — runs the Rust engine against all 22 recorded fixtures & invariants, regenerates `PARITY.md` and `parity/parity-report.json`.
  - `cargo run -p html_css_pdf-parity -- verify --strict --live-oracle` — runs both headless Chromium and the Rust engine side-by-side and compares page count, MediaBox, `pdftotext` recall, 96-DPI SSIM, latency, and peak RSS.
  - `./scripts/verify-parity.sh` — full local & CI quality gate (`fmt`, `clippy -D warnings`, unit tests, `proptest` fuzzing, parity harness, release build).
  - `./scripts/bench.sh` — reproducible 100-render latency, 20-page stress, and peak-RSS comparison against headless Chromium.

### Parity Matrix Status

- [x] HTML5 parsing (implied tags, entity decoding, malformed recovery) + CSS selector cascade, specificity, `!important`, inheritance, `var()` custom properties, shorthands, `@media print`
- [x] CSS Paged Media (`@page`, size A4/Letter/Legal/A3/A5, margins, landscape/portrait, margin boxes `@top-left`/`@top-center`/`@top-right`/`@bottom-left`/`@bottom-center`/`@bottom-right` with `counter(page)`/`counter(pages)`, `page-break-before`/`break-after`, `break-inside: avoid`)
- [x] Layout parity: Block, Inline, Flexbox (`flex`, `justify-content`, `align-items`, `gap`), CSS Grid (`grid-template-columns` with `fr`/`px`/`mm`/`%`/`auto`/`repeat()`, `gap`), `position: relative` / `position: absolute`, Table (border-collapse, `colspan`, repeating `<thead>` and `<tfoot>` across pages), lists, vector borders/backgrounds/Bezier `border-radius`
- [x] Embedded TrueType Unicode Typography: `/Type0` + `/CIDFontType2` + `/Identity-H` + `/CIDToGIDMap /Identity` + exact `/W` glyph widths + zlib-compressed `/FontFile2` + complete `/ToUnicode` CMap (French/German/Spanish/Polish/Czech/Greek/Cyrillic + `€£¥—«»•✓±×÷` with 100% `pdftotext` recall), `--font-dir`, and graceful Type1 WinAnsi fallback in minimal containers
- [x] Embedded Raster Images & Inline Vector Graphics: PNG (`/FlateDecode` RGB + `/SMask` alpha) & JPEG (`/DCTDecode` zero-recompression) via base64 data URIs or local paths with `object-fit`; native inline `<svg>` (`rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, `path`, `g transform`, `text`)
- [x] PDF 1.7 output validity: ISO 32000-1 `%PDF-1.7`, exact MediaBox pt, valid 20-byte `xref` + `%%EOF`, selectable Unicode text (`pdftotext`), vector graphics, deterministic byte-for-byte output
- [ ] TTF font subsetting (glyph-level table pruning), `@font-face` WOFF2/OTF web fonts, interactive PDF link/bookmark annotations, CSS transforms & box-shadow

## Workspace Layout

```text
html-css-pdf-rs/
├── crates/
│   ├── html_css_pdf-core/     # Pure Rust HTML/CSS layout, TTF/PNG/JPEG/SVG & PDF 1.7 engine + proptest fuzzing
│   ├── html_css_pdf-cli/      # Drop-in CLI binary (`html-css-pdf-rs render|inspect`)
│   └── html_css_pdf-parity/   # Differential Chromium oracle runner, SSIM diff, PARITY.md generator
├── parity/
│   ├── manifest.json          # 22-fixture registry, descriptions, oracle command
│   └── fixtures/              # Realistic B2B HTML/CSS Paged Media fixtures (PNG/JPEG/SVG/Grid/Unicode/100-row ledger/20-page stress)
├── scripts/
│   ├── verify-parity.sh       # Complete verification gate (used by CI & agents)
│   ├── bench.sh               # Headless Chromium vs Rust performance & peak RSS benchmark
│   └── gen-font-metrics.py    # Liberation font metric table generator
├── AGENTS.md                  # Rules & workflow for AI coding agents
├── PARITY.md                  # Auto-generated parity scoreboard
└── .github/workflows/ci.yml   # Automated CI gate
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
