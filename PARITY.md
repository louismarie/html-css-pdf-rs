# Parity Scoreboard — html-css-pdf-rs

Upstream target: `Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF)`

**Recorded Corpus Score:** `35/35` (100.0%)

### Live Headless Chromium Oracle Summary

- **Oracle binary:** `google-chrome`
- **Page count parity:** `35/35` (100% match = true)
- **MediaBox parity (±1 pt):** `35/35`
- **Mean visual SSIM (96 DPI rasterized):** `0.9911` (min `0.9671`)
- **Mean `pdftotext` token recall vs Chromium:** `99.91%`
- **Total corpus latency:** Rust `380.01 ms` vs Chromium `37106.2 ms` (**97.6x faster**)
- **Chromium peak RSS (mean per render):** `211.7 MB`

### Concurrent Gotenberg HTTP Load Benchmark (`html-css-pdf-rs serve`)

- **Endpoint:** `POST /forms/chromium/convert/html` (multipart/form-data A4 B2B invoice)
- **Concurrency:** `200 requests` across `8 threads` (`200/200` validated PDF 1.7 streams)
- **Throughput:** `1277.7 PDFs/sec` (total `156.5 ms`)
- **Latency:** p50 `4.75 ms` · mean `5.31 ms` · p95 `9.22 ms` · p99 `11.69 ms`
- **Output size / Server peak RSS:** `34220 bytes` · `14.6 MB` peak RSS

| Case | Status | Pages | MediaBox (pt) | Time (us) | Detail |
|---|---|---:|---|---:|---|
| `01_a4_invoice_table` | PASS | 1 | 595.3x841.9 | 18460 | 34220 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9984, text=100.0%, 18.46ms vs 1002ms Chrome |
| `02_multipage_break` | PASS | 3 | 595.3x841.9 | 859 | 18194 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9999, text=100.0%, 0.86ms vs 839ms Chrome |
| `03_us_letter_report` | PASS | 1 | 612.0x792.0 | 8845 | 40128 B, 1p, 612.0x792.0pt, 2 vec, SSIM=0.9961, text=100.0%, 8.85ms vs 541ms Chrome |
| `04_a4_landscape_schedule` | PASS | 1 | 841.9x595.3 | 2356 | 31320 B, 1p, 841.9x595.3pt, 122 vec, SSIM=0.9993, text=100.0%, 2.36ms vs 663ms Chrome |
| `05_purchase_order_60rows_thead` | PASS | 2 | 595.3x841.9 | 18317 | 105154 B, 2p, 595.3x841.9pt, 1000 vec, SSIM=0.9967, text=100.0%, 18.32ms vs 835ms Chrome |
| `06_break_inside_avoid_cards` | PASS | 2 | 595.3x841.9 | 3790 | 40348 B, 2p, 595.3x841.9pt, 24 vec, SSIM=0.9759, text=100.0%, 3.79ms vs 823ms Chrome |
| `07_flexbox_header_footer` | PASS | 1 | 595.3x841.9 | 1735 | 24421 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9982, text=100.0%, 1.74ms vs 618ms Chrome |
| `08_css_custom_properties_vars` | PASS | 1 | 595.3x841.9 | 842 | 19281 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9997, text=100.0%, 0.84ms vs 767ms Chrome |
| `09_utf8_european_accents_currency` | PASS | 1 | 595.3x841.9 | 1969 | 29704 B, 1p, 595.3x841.9pt, 37 vec, SSIM=0.9955, text=100.0%, 1.97ms vs 570ms Chrome |
| `10_nested_borders_padding_colors` | PASS | 1 | 595.3x841.9 | 959 | 23317 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9826, text=100.0%, 0.96ms vs 619ms Chrome |
| `11_colspan_financial_table` | PASS | 1 | 595.3x841.9 | 2465 | 30202 B, 1p, 595.3x841.9pt, 120 vec, SSIM=0.9997, text=100.0%, 2.46ms vs 614ms Chrome |
| `12_malformed_html_resilience` | PASS | 1 | 595.3x841.9 | 8865 | 25987 B, 1p, 595.3x841.9pt, 16 vec, SSIM=0.9882, text=100.0%, 8.87ms vs 964ms Chrome |
| `13_typography_lists_monospace` | PASS | 1 | 595.3x841.9 | 13862 | 38817 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9671, text=100.0%, 13.86ms vs 614ms Chrome |
| `14_cascade_specificity_important` | PASS | 1 | 595.3x841.9 | 1874 | 26570 B, 1p, 595.3x841.9pt, 62 vec, SSIM=0.9996, text=100.0%, 1.87ms vs 571ms Chrome |
| `15_at_page_margin_boxes_counters` | PASS | 2 | 595.3x841.9 | 1183 | 22191 B, 2p, 595.3x841.9pt, 10 vec, SSIM=0.9967, text=100.0%, 1.18ms vs 790ms Chrome |
| `16_stress_20page_invoice_batch` | PASS | 20 | 595.3x841.9 | 34973 | 189195 B, 20p, 595.3x841.9pt, 2020 vec, SSIM=0.9996, text=100.0%, 34.97ms vs 1035ms Chrome |
| `17_invoice_png_logo_and_svg_chart` | PASS | 1 | 595.3x841.9 | 2259 | 39901 B, 1p, 595.3x841.9pt, 125 vec, SSIM=0.9908, text=100.0%, 2.26ms vs 6266ms Chrome |
| `18_jpeg_photo_catalog` | PASS | 1 | 595.3x841.9 | 2157 | 43024 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9862, text=100.0%, 2.16ms vs 622ms Chrome |
| `19_css_grid_kpi_dashboard` | PASS | 1 | 595.3x841.9 | 3318 | 40847 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9912, text=100.0%, 3.32ms vs 1105ms Chrome |
| `20_position_absolute_stamp_and_page_counters` | PASS | 2 | 595.3x841.9 | 2246 | 35337 B, 2p, 595.3x841.9pt, 13 vec, SSIM=0.9825, text=100.0%, 2.25ms vs 1156ms Chrome |
| `21_unicode_multilingual_ttf` | PASS | 1 | 595.3x841.9 | 6157 | 47301 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9951, text=100.0%, 6.16ms vs 865ms Chrome |
| `22_multipage_100row_ledger_thead_tfoot` | PASS | 3 | 595.3x841.9 | 34017 | 192856 B, 3p, 595.3x841.9pt, 2120 vec, SSIM=0.9954, text=100.0%, 34.02ms vs 1348ms Chrome |
| `23_links_and_metadata` | PASS | 1 | 595.3x841.9 | 1890 | 34432 B, 1p, 595.3x841.9pt, 89 vec, SSIM=0.9879, text=100.0%, 1.89ms vs 697ms Chrome |
| `24_embedded_xml_attachment` | PASS | 1 | 595.3x841.9 | 4746 | 40423 B, 1p, 595.3x841.9pt, 70 vec, SSIM=0.9833, text=100.0%, 4.75ms vs 1179ms Chrome |
| `25_at_font_face` | PASS | 1 | 595.3x841.9 | 3467 | 57485 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9707, text=100.0%, 3.47ms vs 3221ms Chrome |
| `26_facturx_pdfa3_invoice` | PASS | 1 | 595.3x841.9 | 4820 | 59470 B, 1p, 595.3x841.9pt, 201 vec, SSIM=0.9902, text=100.0%, 4.82ms vs 674ms Chrome |
| `27_position_fixed_running_header_footer` | PASS | 4 | 595.3x841.9 | 10972 | 55544 B, 4p, 595.3x841.9pt, 20 vec, SSIM=0.9823, text=100.0%, 10.97ms vs 621ms Chrome |
| `28_table_rowspan_colspan_statement` | PASS | 1 | 595.3x841.9 | 4180 | 38659 B, 1p, 595.3x841.9pt, 173 vec, SSIM=0.9976, text=100.0%, 4.18ms vs 812ms Chrome |
| `29_rotated_watermark_and_opacity` | PASS | 1 | 595.3x841.9 | 2306 | 31263 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9966, text=97.0%, 2.31ms vs 831ms Chrome |
| `30_gradients_and_box_shadows` | PASS | 1 | 595.3x841.9 | 2358 | 40641 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9940, text=100.0%, 2.36ms vs 728ms Chrome |
| `31_overflow_hidden_clipping` | PASS | 1 | 595.3x841.9 | 1742 | 28881 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9936, text=100.0%, 1.74ms vs 841ms Chrome |
| `32_svg_complex_charts_and_paths` | PASS | 1 | 595.3x841.9 | 1843 | 27975 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9892, text=100.0%, 1.84ms vs 1078ms Chrome |
| `33_toc_internal_anchor_links` | PASS | 3 | 595.3x841.9 | 1794 | 28608 B, 3p, 595.3x841.9pt, 9 vec, SSIM=0.9987, text=100.0%, 1.79ms vs 827ms Chrome |
| `34_complex_nested_flexbox_invoice` | PASS | 1 | 595.3x841.9 | 4238 | 48865 B, 1p, 595.3x841.9pt, 136 vec, SSIM=0.9792, text=100.0%, 4.24ms vs 673ms Chrome |
| `35_stress_50page_catalog` | PASS | 50 | 595.3x841.9 | 164150 | 954125 B, 50p, 595.3x841.9pt, 10650 vec, SSIM=0.9922, text=100.0%, 164.15ms vs 1698ms Chrome |
