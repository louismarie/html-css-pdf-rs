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

Measured on Linux x86_64 against `google-chrome --headless=new --no-pdf-header-footer --print-to-pdf` across the 16-fixture corpus (`parity/manifest.json`), with `pdftotext` text extraction and 96-DPI `pdftoppm` windowed SSIM visual diffing:

### Differential Parity Summary

| Metric | Measured Result |
|---|---|
| Structural & text corpus gate (`verify --strict`) | **16/16 (100.0%)** |
| Page count parity vs Headless Chromium | **16/16 (100.0%)** |
| MediaBox dimension parity (±1.0 pt) | **16/16 (100.0%)** |
| `pdftotext` token recall vs Headless Chromium | **100.00%** across all 16 fixtures |
| Rasterized 96-DPI visual SSIM (mean across 16 fixtures) | **0.9263** (A4 B2B invoice: **0.9763**, Flexbox: **0.9841**, Colspan table: **0.9805**, 20-page batch: **0.9713**, Page breaks: **0.9918**) |
| Byte-for-byte determinism | **16/16 (100.0%)** |
| Memory safety & panic safety | `#![forbid(unsafe_code)]`, 0 `.unwrap()`/`.expect()` in `html_css_pdf-core`, `proptest` fuzz-tested |

### Latency & Peak RSS Benchmark (`./scripts/bench.sh`)

| Workload | `html-css-pdf-rs` (In-Process) | `html-css-pdf-rs` (Cold CLI) | Headless Chromium | Speedup / RAM Savings |
|---|---:|---:|---:|---|
| 1-page A4 B2B Invoice (100x mean) | **1.26 ms** (796 PDFs/s) | **2.87 ms** / **11.4 MB RSS** | 787.5 ms / 210.8 MB RSS | **627x faster** in-process · **274x faster** CLI · **18.5x less RAM** |
| 20-page Invoice Batch Stress | **20.07 ms** (1.00 ms/page) | **29.32 ms** / **11.4 MB RSS** | 845.4 ms / 216.7 MB RSS | **42x faster** in-process · **28.8x faster** CLI · **19.0x less RAM** |

See [PARITY.md](./PARITY.md) for the live auto-generated per-fixture scoreboard.

---

## CLI & Library Usage

### CLI (`html-css-pdf-rs`)

```bash
# Render an HTML/CSS document to PDF 1.7 (honors @page size & margins)
cargo run --release -p html_css_pdf-cli -- render invoice.html -o invoice.pdf

# Override page size, orientation, or uniform margin
cargo run --release -p html_css_pdf-cli -- render report.html -o report.pdf \
  --page-size Letter --landscape --margin 15mm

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
  - `cargo run -p html_css_pdf-parity -- verify --strict` — runs the Rust engine against all 16 recorded fixtures & invariants, regenerates `PARITY.md` and `parity/parity-report.json`.
  - `cargo run -p html_css_pdf-parity -- verify --strict --live-oracle` — runs both headless Chromium and the Rust engine side-by-side and compares page count, MediaBox, `pdftotext` recall, 96-DPI SSIM, latency, and peak RSS.
  - `./scripts/verify-parity.sh` — full local & CI quality gate (`fmt`, `clippy -D warnings`, unit tests, `proptest` fuzzing, parity harness, release build).
  - `./scripts/bench.sh` — reproducible 100-render latency, 20-page stress, and peak-RSS comparison against headless Chromium.

### Parity Matrix Status

- [x] HTML5 parsing (implied tags, entity decoding, malformed recovery) + CSS selector cascade, specificity, `!important`, inheritance, `var()` custom properties, shorthands, `@media print`
- [x] CSS Paged Media (`@page`, size A4/Letter/Legal/A3/A5, margins, landscape/portrait, margin boxes `@top-*`/`@bottom-*` with `counter(page)`/`counter(pages)`, `page-break-before`/`break-after`, `break-inside: avoid`)
- [x] Layout parity: Block, Inline, Flexbox (`flex`, `justify-content`, `align-items`, `gap`), Table (border-collapse, `colspan`, repeating `<thead>` across pages), lists, vector borders/backgrounds/rounded corners
- [x] Typography: metric-compatible Liberation font tables (Sans/Serif/Mono × Regular/Bold/Italic/BoldItalic), WinAnsi encoding for European accents & currency symbols (`éàç€£—–’`)
- [x] PDF 1.7 output validity: ISO 32000-1 `%PDF-1.7`, exact MediaBox pt, valid 20-byte `xref` + `%%EOF`, selectable text (`pdftotext`), vector graphics, deterministic byte-for-byte output
- [ ] Embedded custom TTF/OTF/WOFF2 font subsetting, inline SVG, PNG/JPEG image XObjects, CSS Grid, interactive PDF link annotations

## Workspace Layout

```text
html-css-pdf-rs/
├── crates/
│   ├── html_css_pdf-core/     # Pure Rust HTML/CSS layout & PDF 1.7 engine + proptest fuzzing
│   ├── html_css_pdf-cli/      # Drop-in CLI binary (`html-css-pdf-rs render|inspect`)
│   └── html_css_pdf-parity/   # Differential Chromium oracle runner, SSIM diff, PARITY.md generator
├── parity/
│   ├── manifest.json          # 16-fixture registry, descriptions, oracle command
│   └── fixtures/              # Realistic HTML/CSS Paged Media fixtures (incl. 60-row PO & 20-page stress)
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
