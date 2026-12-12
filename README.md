# html-css-pdf-rs — HTML to PDF with CSS Paged Media in Rust

[![CI and parity checks](https://github.com/louismarie/html-css-pdf-rs/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/louismarie/html-css-pdf-rs/actions/workflows/ci.yml) · [CLI reference](REFERENCE.md) · [Compatibility report](PARITY.md) · [MIT license](LICENSE)

Render invoices, reports and print layouts from HTML and CSS without a browser process. Use the command line for a single file or start the HTTP server for Gotenberg-compatible requests.

**Render a 5,000-paragraph report in 126.69 ms** on a GitHub Actions runner. Median of nine runs with the release binary.

[![HTML report to PDF benchmark. 100 paragraphs in 7.25 ms, 1,000 paragraphs in 28.76 ms, 5,000 paragraphs in 126.69 ms.](benchmarks/latency.svg)](benchmarks/samples.json)

## Render an invoice

With stable Rust and Cargo installed, run these commands in a POSIX shell.

```sh
git clone https://github.com/louismarie/html-css-pdf-rs.git
cd html-css-pdf-rs
cargo build --locked --release --bin html-css-pdf-rs
./target/release/html-css-pdf-rs render examples/invoice.html -o target/invoice.pdf
```

The A4 PDF should show invoice 1042, two line items and a total of €120.

[Example inputs](examples/) · [More commands and examples](REFERENCE.md)

## WeasyPrint vs html-css-pdf-rs on one A4 invoice

[![html-css-pdf-rs 8.79 ms compared with weasyprint 664.62 ms.](benchmarks/comparison.svg)](benchmarks/comparison.json)

Both commands rendered [the same invoice](examples/invoice.html) to one A4 page within one point of the expected dimensions. Poppler extracted the same words, amounts and total in the same order. This check allows different typefaces and spacing.

The median was **8.79 ms** for `html-css-pdf-rs` and **664.62 ms** for WeasyPrint version 70.0. Each command ran once to warm up, then ten times in alternating order on the same Linux runner (AMD EPYC 9V74 80-Core Processor). These times include process startup. A long-running service can behave differently.

[View the run](https://github.com/louismarie/html-css-pdf-rs/actions/runs/49001675153) · [Raw samples](benchmarks/comparison.json) · [Comparison script](scripts/compare.py)

To repeat the comparison, install `weasyprint==70.0` and Poppler (`pdfinfo`, `pdftotext`), build the release binary and run `python3 scripts/compare.py`.

## Performance benchmark

The input contains one short order record per paragraph. Every run writes a fresh PDF and checks the header, end marker and minimum page count. Fonts and CSS affect layout and timing.

| Input | Median | Min–max |
|:---|---:|---:|
| 100 paragraphs | 7.25 ms | 7.09–7.91 ms |
| 1,000 paragraphs | 28.76 ms | 27.96–33.70 ms |
| 5,000 paragraphs | 126.69 ms | 125.80–127.48 ms |

[GitHub Actions run](https://github.com/louismarie/html-css-pdf-rs/actions/runs/49000206985) · [Raw timings](benchmarks/samples.json) · [Benchmark script](scripts/benchmark.py) · [Source at measurement](https://github.com/louismarie/html-css-pdf-rs/tree/d3f59a48cf1a5cab863d2c7b82743870455e8073)

Measured on 2026-12-12 with AMD EPYC 7763 64-Core Processor, Linux x86_64 and Rust 1.100.1. Each size gets one warm-up and nine timed processes. Elapsed time includes CLI startup, file I/O and output. Compilation, input generation and result checks happen outside the timer. Runner load and filesystem caching can affect results.

To repeat after building, use Python 3.9+ or [run the workflow](https://github.com/louismarie/html-css-pdf-rs/actions/workflows/benchmark.yml).

```sh
python3 scripts/benchmark.py
```

The script saves `samples.json` and `latency.svg` under `target/benchmark/`.

## Compatibility and limits

304 recorded documents cover layout, pagination and PDF features. The [earlier Chromium comparison](https://github.com/louismarie/html-css-pdf-rs/blob/4c45ba64d56260a8f0d050cea967dcd35f982cfc/PARITY.md) reports page geometry, text recall and visual similarity. JavaScript-driven pages, custom fonts and other browser engines can produce different output.

[Browse test cases](parity/manifest.json) · [Read the results](PARITY.md) · [Verification script](scripts/verify-parity.sh)

This independent project has no affiliation with the upstream developers or trademark owners.
