# Parity Scoreboard — html-css-pdf-rs

Upstream target: `Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF)`

**Recorded Corpus Score:** `22/22` (100.0%)

### Live Headless Chromium Oracle Summary

- **Oracle binary:** `google-chrome`
- **Page count parity:** `22/22` (100% match = true)
- **MediaBox parity (±1 pt):** `22/22`
- **Mean visual SSIM (96 DPI rasterized):** `0.9525` (min `0.8027`)
- **Mean `pdftotext` token recall vs Chromium:** `100.00%`
- **Total corpus latency:** Rust `148.34 ms` vs Chromium `15411.2 ms` (**103.9x faster**)
- **Chromium peak RSS (mean per render):** `210.5 MB`

| Case | Status | Pages | MediaBox (pt) | Time (us) | Detail |
|---|---|---:|---|---:|---|
| `01_a4_invoice_table` | PASS | 1 | 595.3x841.9 | 11556 | 498136 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9681, text=100.0%, 11.56ms vs 443ms Chrome |
| `02_multipage_break` | PASS | 3 | 595.3x841.9 | 799 | 488429 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9975, text=100.0%, 0.80ms vs 405ms Chrome |
| `03_us_letter_report` | PASS | 1 | 612.0x792.0 | 13819 | 966504 B, 1p, 612.0x792.0pt, 2 vec, SSIM=0.9753, text=100.0%, 13.82ms vs 641ms Chrome |
| `04_a4_landscape_schedule` | PASS | 1 | 841.9x595.3 | 2099 | 497311 B, 1p, 841.9x595.3pt, 122 vec, SSIM=0.9755, text=100.0%, 2.10ms vs 1246ms Chrome |
| `05_purchase_order_60rows_thead` | PASS | 2 | 595.3x841.9 | 12075 | 569338 B, 2p, 595.3x841.9pt, 1000 vec, SSIM=0.8303, text=100.0%, 12.07ms vs 486ms Chrome |
| `06_break_inside_avoid_cards` | PASS | 2 | 595.3x841.9 | 3079 | 505722 B, 2p, 595.3x841.9pt, 24 vec, SSIM=0.9292, text=100.0%, 3.08ms vs 576ms Chrome |
| `07_flexbox_header_footer` | PASS | 1 | 595.3x841.9 | 964 | 490724 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9835, text=100.0%, 0.96ms vs 554ms Chrome |
| `08_css_custom_properties_vars` | PASS | 1 | 595.3x841.9 | 560 | 488677 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9856, text=100.0%, 0.56ms vs 521ms Chrome |
| `09_utf8_european_accents_currency` | PASS | 1 | 595.3x841.9 | 671 | 492505 B, 1p, 595.3x841.9pt, 37 vec, SSIM=0.9683, text=100.0%, 0.67ms vs 662ms Chrome |
| `10_nested_borders_padding_colors` | PASS | 1 | 595.3x841.9 | 453 | 490121 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9724, text=100.0%, 0.45ms vs 626ms Chrome |
| `11_colspan_financial_table` | PASS | 1 | 595.3x841.9 | 1512 | 496795 B, 1p, 595.3x841.9pt, 120 vec, SSIM=0.9767, text=100.0%, 1.51ms vs 511ms Chrome |
| `12_malformed_html_resilience` | PASS | 1 | 595.3x841.9 | 8141 | 491598 B, 1p, 595.3x841.9pt, 16 vec, SSIM=0.8768, text=100.0%, 8.14ms vs 1155ms Chrome |
| `13_typography_lists_monospace` | PASS | 1 | 595.3x841.9 | 10677 | 942639 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9715, text=100.0%, 10.68ms vs 1125ms Chrome |
| `14_cascade_specificity_important` | PASS | 1 | 595.3x841.9 | 1260 | 492781 B, 1p, 595.3x841.9pt, 62 vec, SSIM=0.9872, text=100.0%, 1.26ms vs 649ms Chrome |
| `15_at_page_margin_boxes_counters` | PASS | 2 | 595.3x841.9 | 805 | 489791 B, 2p, 595.3x841.9pt, 10 vec, SSIM=0.9935, text=100.0%, 0.81ms vs 997ms Chrome |
| `16_stress_20page_invoice_batch` | PASS | 20 | 595.3x841.9 | 31569 | 653980 B, 20p, 595.3x841.9pt, 2020 vec, SSIM=0.9670, text=100.0%, 31.57ms vs 1295ms Chrome |
| `17_invoice_png_logo_and_svg_chart` | PASS | 1 | 595.3x841.9 | 3253 | 502240 B, 1p, 595.3x841.9pt, 125 vec, SSIM=0.9643, text=100.0%, 3.25ms vs 668ms Chrome |
| `18_jpeg_photo_catalog` | PASS | 1 | 595.3x841.9 | 1758 | 503702 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9550, text=100.0%, 1.76ms vs 491ms Chrome |
| `19_css_grid_kpi_dashboard` | PASS | 1 | 595.3x841.9 | 3506 | 500518 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9573, text=100.0%, 3.51ms vs 505ms Chrome |
| `20_position_absolute_stamp_and_page_counters` | PASS | 2 | 595.3x841.9 | 965 | 497200 B, 2p, 595.3x841.9pt, 13 vec, SSIM=0.9716, text=100.0%, 0.96ms vs 571ms Chrome |
| `21_unicode_multilingual_ttf` | PASS | 1 | 595.3x841.9 | 20042 | 927580 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9463, text=100.0%, 20.04ms vs 652ms Chrome |
| `22_multipage_100row_ledger_thead_tfoot` | PASS | 3 | 595.3x841.9 | 18773 | 652728 B, 3p, 595.3x841.9pt, 2120 vec, SSIM=0.8027, text=100.0%, 18.77ms vs 635ms Chrome |
