#!/usr/bin/env bash
set -euo pipefail

cargo build --locked --release -p html_css_pdf-cli -p html_css_pdf-parity
BIN="${CARGO_TARGET_DIR:-target}/release/html-css-pdf-rs"

echo "==> Benchmarking $BIN on parity fixtures"
"$BIN" --version
"${CARGO_TARGET_DIR:-target}/release/html_css_pdf-parity" bench
