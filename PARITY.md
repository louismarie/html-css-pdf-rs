# Parity Scoreboard — html-css-pdf-rs

Upstream target: `Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF)`

**Recorded Corpus Score:** `16/16` (100.0%)

### Live Headless Chromium Oracle Summary

- **Oracle binary:** `google-chrome`
- **Page count parity:** `16/16` (100% match = true)
- **MediaBox parity (±1 pt):** `16/16`
- **Mean visual SSIM (96 DPI rasterized):** `0.9263` (min `0.7471`)
- **Mean `pdftotext` token recall vs Chromium:** `100.00%`
- **Total corpus latency:** Rust `33.81 ms` vs Chromium `12780.6 ms` (**378.0x faster**)
- **Chromium peak RSS (mean per render):** `209.3 MB`

| Case | Status | Pages | MediaBox (pt) | Time (us) | Detail |
|---|---|---:|---|---:|---|
| `01_a4_invoice_table` | PASS | 1 | 595.3x841.9 | 1324 | 11847 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9763, text=100.0%, 1.32ms vs 484ms Chrome |
| `02_multipage_break` | PASS | 3 | 595.3x841.9 | 183 | 3760 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9918, text=100.0%, 0.18ms vs 475ms Chrome |
| `03_us_letter_report` | PASS | 1 | 612.0x792.0 | 438 | 6366 B, 1p, 612.0x792.0pt, 2 vec, SSIM=0.8605, text=100.0%, 0.44ms vs 677ms Chrome |
| `04_a4_landscape_schedule` | PASS | 1 | 841.9x595.3 | 1117 | 11382 B, 1p, 841.9x595.3pt, 122 vec, SSIM=0.9770, text=100.0%, 1.12ms vs 477ms Chrome |
| `05_purchase_order_60rows_thead` | PASS | 2 | 595.3x841.9 | 7209 | 75825 B, 2p, 595.3x841.9pt, 1000 vec, SSIM=0.7471, text=100.0%, 7.21ms vs 489ms Chrome |
| `06_break_inside_avoid_cards` | PASS | 2 | 595.3x841.9 | 2189 | 15089 B, 2p, 595.3x841.9pt, 24 vec, SSIM=0.8704, text=100.0%, 2.19ms vs 1204ms Chrome |
| `07_flexbox_header_footer` | PASS | 1 | 595.3x841.9 | 790 | 5052 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9841, text=100.0%, 0.79ms vs 1435ms Chrome |
| `08_css_custom_properties_vars` | PASS | 1 | 595.3x841.9 | 544 | 3643 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9781, text=100.0%, 0.54ms vs 592ms Chrome |
| `09_utf8_european_accents_currency` | PASS | 1 | 595.3x841.9 | 1974 | 6050 B, 1p, 595.3x841.9pt, 37 vec, SSIM=0.8596, text=100.0%, 1.97ms vs 893ms Chrome |
| `10_nested_borders_padding_colors` | PASS | 1 | 595.3x841.9 | 545 | 4772 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9721, text=100.0%, 0.55ms vs 581ms Chrome |
| `11_colspan_financial_table` | PASS | 1 | 595.3x841.9 | 926 | 11239 B, 1p, 595.3x841.9pt, 120 vec, SSIM=0.9805, text=100.0%, 0.93ms vs 1186ms Chrome |
| `12_malformed_html_resilience` | PASS | 1 | 595.3x841.9 | 423 | 4573 B, 1p, 595.3x841.9pt, 16 vec, SSIM=0.8976, text=100.0%, 0.42ms vs 453ms Chrome |
| `13_typography_lists_monospace` | PASS | 1 | 595.3x841.9 | 524 | 7150 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9006, text=100.0%, 0.52ms vs 914ms Chrome |
| `14_cascade_specificity_important` | PASS | 1 | 595.3x841.9 | 582 | 7216 B, 1p, 595.3x841.9pt, 62 vec, SSIM=0.8872, text=100.0%, 0.58ms vs 519ms Chrome |
| `15_at_page_margin_boxes_counters` | PASS | 2 | 595.3x841.9 | 504 | 4272 B, 2p, 595.3x841.9pt, 10 vec, SSIM=0.9668, text=100.0%, 0.50ms vs 1085ms Chrome |
| `16_stress_20page_invoice_batch` | PASS | 20 | 595.3x841.9 | 14539 | 156764 B, 20p, 595.3x841.9pt, 2020 vec, SSIM=0.9713, text=100.0%, 14.54ms vs 1318ms Chrome |
