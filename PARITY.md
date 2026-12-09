# Parity Scoreboard — html-css-pdf-rs

Upstream target: `Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF)`

**Recorded Corpus Score:** `25/25` (100.0%)

### Live Headless Chromium Oracle Summary

- **Oracle binary:** `google-chrome`
- **Page count parity:** `25/25` (100% match = true)
- **MediaBox parity (±1 pt):** `25/25`
- **Mean visual SSIM (96 DPI rasterized):** `0.9722` (min `0.9324`)
- **Mean `pdftotext` token recall vs Chromium:** `100.00%`
- **Total corpus latency:** Rust `94.84 ms` vs Chromium `20261.2 ms` (**213.6x faster**)
- **Chromium peak RSS (mean per render):** `209.6 MB`

| Case | Status | Pages | MediaBox (pt) | Time (us) | Detail |
|---|---|---:|---|---:|---|
| `01_a4_invoice_table` | PASS | 1 | 595.3x841.9 | 4466 | 34183 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9853, text=100.0%, 4.47ms vs 491ms Chrome |
| `02_multipage_break` | PASS | 3 | 595.3x841.9 | 830 | 18185 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9978, text=100.0%, 0.83ms vs 609ms Chrome |
| `03_us_letter_report` | PASS | 1 | 612.0x792.0 | 2833 | 40119 B, 1p, 612.0x792.0pt, 2 vec, SSIM=0.9798, text=100.0%, 2.83ms vs 482ms Chrome |
| `04_a4_landscape_schedule` | PASS | 1 | 841.9x595.3 | 2506 | 31291 B, 1p, 841.9x595.3pt, 122 vec, SSIM=0.9799, text=100.0%, 2.51ms vs 564ms Chrome |
| `05_purchase_order_60rows_thead` | PASS | 2 | 595.3x841.9 | 9463 | 105121 B, 2p, 595.3x841.9pt, 1000 vec, SSIM=0.9392, text=100.0%, 9.46ms vs 475ms Chrome |
| `06_break_inside_avoid_cards` | PASS | 2 | 595.3x841.9 | 3392 | 40311 B, 2p, 595.3x841.9pt, 24 vec, SSIM=0.9324, text=100.0%, 3.39ms vs 443ms Chrome |
| `07_flexbox_header_footer` | PASS | 1 | 595.3x841.9 | 925 | 24409 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9850, text=100.0%, 0.93ms vs 457ms Chrome |
| `08_css_custom_properties_vars` | PASS | 1 | 595.3x841.9 | 756 | 19278 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9862, text=100.0%, 0.76ms vs 580ms Chrome |
| `09_utf8_european_accents_currency` | PASS | 1 | 595.3x841.9 | 1030 | 29691 B, 1p, 595.3x841.9pt, 37 vec, SSIM=0.9755, text=100.0%, 1.03ms vs 438ms Chrome |
| `10_nested_borders_padding_colors` | PASS | 1 | 595.3x841.9 | 846 | 23313 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9727, text=100.0%, 0.85ms vs 473ms Chrome |
| `11_colspan_financial_table` | PASS | 1 | 595.3x841.9 | 2277 | 30174 B, 1p, 595.3x841.9pt, 120 vec, SSIM=0.9785, text=100.0%, 2.28ms vs 488ms Chrome |
| `12_malformed_html_resilience` | PASS | 1 | 595.3x841.9 | 2616 | 25975 B, 1p, 595.3x841.9pt, 16 vec, SSIM=0.9753, text=100.0%, 2.62ms vs 717ms Chrome |
| `13_typography_lists_monospace` | PASS | 1 | 595.3x841.9 | 2819 | 38804 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9757, text=100.0%, 2.82ms vs 513ms Chrome |
| `14_cascade_specificity_important` | PASS | 1 | 595.3x841.9 | 1103 | 26553 B, 1p, 595.3x841.9pt, 62 vec, SSIM=0.9877, text=100.0%, 1.10ms vs 507ms Chrome |
| `15_at_page_margin_boxes_counters` | PASS | 2 | 595.3x841.9 | 1011 | 22185 B, 2p, 595.3x841.9pt, 10 vec, SSIM=0.9967, text=100.0%, 1.01ms vs 514ms Chrome |
| `16_stress_20page_invoice_batch` | PASS | 20 | 595.3x841.9 | 18834 | 188655 B, 20p, 595.3x841.9pt, 2020 vec, SSIM=0.9749, text=100.0%, 18.83ms vs 632ms Chrome |
| `17_invoice_png_logo_and_svg_chart` | PASS | 1 | 595.3x841.9 | 2381 | 39874 B, 1p, 595.3x841.9pt, 125 vec, SSIM=0.9717, text=100.0%, 2.38ms vs 7251ms Chrome |
| `18_jpeg_photo_catalog` | PASS | 1 | 595.3x841.9 | 1557 | 43002 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9605, text=100.0%, 1.56ms vs 520ms Chrome |
| `19_css_grid_kpi_dashboard` | PASS | 1 | 595.3x841.9 | 1845 | 40820 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9655, text=100.0%, 1.84ms vs 478ms Chrome |
| `20_position_absolute_stamp_and_page_counters` | PASS | 2 | 595.3x841.9 | 2160 | 35328 B, 2p, 595.3x841.9pt, 13 vec, SSIM=0.9785, text=100.0%, 2.16ms vs 594ms Chrome |
| `21_unicode_multilingual_ttf` | PASS | 1 | 595.3x841.9 | 5436 | 47281 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9595, text=100.0%, 5.44ms vs 657ms Chrome |
| `22_multipage_100row_ledger_thead_tfoot` | PASS | 3 | 595.3x841.9 | 18021 | 192775 B, 3p, 595.3x841.9pt, 2120 vec, SSIM=0.9427, text=100.0%, 18.02ms vs 588ms Chrome |
| `23_links_and_metadata` | PASS | 1 | 595.3x841.9 | 2687 | 34400 B, 1p, 595.3x841.9pt, 89 vec, SSIM=0.9740, text=100.0%, 2.69ms vs 612ms Chrome |
| `24_embedded_xml_attachment` | PASS | 1 | 595.3x841.9 | 2412 | 40399 B, 1p, 595.3x841.9pt, 70 vec, SSIM=0.9774, text=100.0%, 2.41ms vs 597ms Chrome |
| `25_at_font_face` | PASS | 1 | 595.3x841.9 | 2633 | 57478 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9519, text=100.0%, 2.63ms vs 581ms Chrome |
