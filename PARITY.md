# Parity Scoreboard — html-css-pdf-rs

Upstream target: `Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF)`

**Recorded Corpus Score:** `51/51` (100.0%)

### Live Headless Chromium Oracle Summary

- **Oracle binary:** `google-chrome`
- **Page count parity:** `51/51` (100% match = true)
- **MediaBox parity (±1 pt):** `51/51`
- **Mean visual SSIM (96 DPI rasterized):** `0.9894` (min `0.9523`)
- **Mean `pdftotext` token recall vs Chromium:** `99.88%`
- **Total corpus latency:** Rust `361.00 ms` vs Chromium `29024.2 ms` (**80.4x faster**)
- **Chromium peak RSS (mean per render):** `210.9 MB`

### Concurrent Gotenberg HTTP Load Benchmark (`html-css-pdf-rs serve`)

- **Endpoint:** `POST /forms/chromium/convert/html` (multipart/form-data A4 B2B invoice)
- **Concurrency:** `200 requests` across `8 threads` (`200/200` validated PDF 1.7 streams)
- **Throughput:** `488.5 PDFs/sec` (total `409.4 ms`)
- **Latency:** p50 `13.77 ms` · mean `15.14 ms` · p95 `29.06 ms` · p99 `34.27 ms`
- **Output size / Server peak RSS:** `34474 bytes` · `16.3 MB` peak RSS

| Case | Status | Pages | MediaBox (pt) | Time (us) | Detail |
|---|---|---:|---|---:|---|
| `01_a4_invoice_table` | PASS | 1 | 595.3x841.9 | 14388 | 34474 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9984, text=100.0%, 14.39ms vs 558ms Chrome |
| `02_multipage_break` | PASS | 3 | 595.3x841.9 | 933 | 18715 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9999, text=100.0%, 0.93ms vs 485ms Chrome |
| `03_us_letter_report` | PASS | 1 | 612.0x792.0 | 7609 | 40556 B, 1p, 612.0x792.0pt, 2 vec, SSIM=0.9961, text=100.0%, 7.61ms vs 485ms Chrome |
| `04_a4_landscape_schedule` | PASS | 1 | 841.9x595.3 | 1901 | 31785 B, 1p, 841.9x595.3pt, 122 vec, SSIM=0.9993, text=100.0%, 1.90ms vs 470ms Chrome |
| `05_purchase_order_60rows_thead` | PASS | 2 | 595.3x841.9 | 11180 | 105437 B, 2p, 595.3x841.9pt, 1000 vec, SSIM=0.9967, text=100.0%, 11.18ms vs 593ms Chrome |
| `06_break_inside_avoid_cards` | PASS | 2 | 595.3x841.9 | 4041 | 43951 B, 2p, 595.3x841.9pt, 24 vec, SSIM=0.9759, text=100.0%, 4.04ms vs 842ms Chrome |
| `07_flexbox_header_footer` | PASS | 1 | 595.3x841.9 | 1123 | 24421 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9982, text=100.0%, 1.12ms vs 474ms Chrome |
| `08_css_custom_properties_vars` | PASS | 1 | 595.3x841.9 | 999 | 19281 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9997, text=100.0%, 1.00ms vs 485ms Chrome |
| `09_utf8_european_accents_currency` | PASS | 1 | 595.3x841.9 | 1632 | 30137 B, 1p, 595.3x841.9pt, 37 vec, SSIM=0.9955, text=100.0%, 1.63ms vs 485ms Chrome |
| `10_nested_borders_padding_colors` | PASS | 1 | 595.3x841.9 | 915 | 23285 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9857, text=100.0%, 0.92ms vs 543ms Chrome |
| `11_colspan_financial_table` | PASS | 1 | 595.3x841.9 | 1844 | 30607 B, 1p, 595.3x841.9pt, 120 vec, SSIM=0.9997, text=100.0%, 1.84ms vs 581ms Chrome |
| `12_malformed_html_resilience` | PASS | 1 | 595.3x841.9 | 8348 | 26443 B, 1p, 595.3x841.9pt, 16 vec, SSIM=0.9882, text=100.0%, 8.35ms vs 602ms Chrome |
| `13_typography_lists_monospace` | PASS | 1 | 595.3x841.9 | 12659 | 40111 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9667, text=100.0%, 12.66ms vs 773ms Chrome |
| `14_cascade_specificity_important` | PASS | 1 | 595.3x841.9 | 1906 | 26839 B, 1p, 595.3x841.9pt, 62 vec, SSIM=0.9996, text=100.0%, 1.91ms vs 654ms Chrome |
| `15_at_page_margin_boxes_counters` | PASS | 2 | 595.3x841.9 | 1161 | 22821 B, 2p, 595.3x841.9pt, 10 vec, SSIM=0.9967, text=100.0%, 1.16ms vs 480ms Chrome |
| `16_stress_20page_invoice_batch` | PASS | 20 | 595.3x841.9 | 24759 | 192444 B, 20p, 595.3x841.9pt, 2020 vec, SSIM=0.9996, text=100.0%, 24.76ms vs 513ms Chrome |
| `17_invoice_png_logo_and_svg_chart` | PASS | 1 | 595.3x841.9 | 3099 | 39901 B, 1p, 595.3x841.9pt, 125 vec, SSIM=0.9908, text=100.0%, 3.10ms vs 509ms Chrome |
| `18_jpeg_photo_catalog` | PASS | 1 | 595.3x841.9 | 2420 | 43449 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9862, text=100.0%, 2.42ms vs 542ms Chrome |
| `19_css_grid_kpi_dashboard` | PASS | 1 | 595.3x841.9 | 2371 | 41565 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9912, text=100.0%, 2.37ms vs 445ms Chrome |
| `20_position_absolute_stamp_and_page_counters` | PASS | 2 | 595.3x841.9 | 1482 | 36220 B, 2p, 595.3x841.9pt, 13 vec, SSIM=0.9861, text=100.0%, 1.48ms vs 567ms Chrome |
| `21_unicode_multilingual_ttf` | PASS | 1 | 595.3x841.9 | 4231 | 47591 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9951, text=100.0%, 4.23ms vs 468ms Chrome |
| `22_multipage_100row_ledger_thead_tfoot` | PASS | 3 | 595.3x841.9 | 18583 | 193317 B, 3p, 595.3x841.9pt, 2120 vec, SSIM=0.9954, text=100.0%, 18.58ms vs 520ms Chrome |
| `23_links_and_metadata` | PASS | 1 | 595.3x841.9 | 1941 | 34817 B, 1p, 595.3x841.9pt, 89 vec, SSIM=0.9879, text=100.0%, 1.94ms vs 616ms Chrome |
| `24_embedded_xml_attachment` | PASS | 1 | 595.3x841.9 | 2645 | 41704 B, 1p, 595.3x841.9pt, 70 vec, SSIM=0.9966, text=100.0%, 2.65ms vs 645ms Chrome |
| `25_at_font_face` | PASS | 1 | 595.3x841.9 | 4446 | 58548 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9801, text=100.0%, 4.45ms vs 594ms Chrome |
| `26_facturx_pdfa3_invoice` | PASS | 1 | 595.3x841.9 | 3625 | 59868 B, 1p, 595.3x841.9pt, 201 vec, SSIM=0.9902, text=100.0%, 3.62ms vs 652ms Chrome |
| `27_position_fixed_running_header_footer` | PASS | 4 | 595.3x841.9 | 4801 | 56332 B, 4p, 595.3x841.9pt, 20 vec, SSIM=0.9823, text=100.0%, 4.80ms vs 593ms Chrome |
| `28_table_rowspan_colspan_statement` | PASS | 1 | 595.3x841.9 | 3114 | 38935 B, 1p, 595.3x841.9pt, 173 vec, SSIM=0.9976, text=100.0%, 3.11ms vs 613ms Chrome |
| `29_rotated_watermark_and_opacity` | PASS | 1 | 595.3x841.9 | 2108 | 31528 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9966, text=97.0%, 2.11ms vs 871ms Chrome |
| `30_gradients_and_box_shadows` | PASS | 1 | 595.3x841.9 | 1785 | 41076 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9940, text=100.0%, 1.78ms vs 573ms Chrome |
| `31_overflow_hidden_clipping` | PASS | 1 | 595.3x841.9 | 1268 | 29158 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9936, text=100.0%, 1.27ms vs 570ms Chrome |
| `32_svg_complex_charts_and_paths` | PASS | 1 | 595.3x841.9 | 1655 | 28254 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9892, text=100.0%, 1.66ms vs 581ms Chrome |
| `33_toc_internal_anchor_links` | PASS | 3 | 595.3x841.9 | 1314 | 29629 B, 3p, 595.3x841.9pt, 9 vec, SSIM=0.9987, text=100.0%, 1.31ms vs 531ms Chrome |
| `34_complex_nested_flexbox_invoice` | PASS | 1 | 595.3x841.9 | 4921 | 50297 B, 1p, 595.3x841.9pt, 136 vec, SSIM=0.9828, text=100.0%, 4.92ms vs 542ms Chrome |
| `35_stress_50page_catalog` | PASS | 50 | 595.3x841.9 | 134957 | 970493 B, 50p, 595.3x841.9pt, 10650 vec, SSIM=0.9922, text=100.0%, 134.96ms vs 918ms Chrome |
| `36_media_print_vs_screen` | PASS | 1 | 595.3x841.9 | 2899 | 41269 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9947, text=100.0%, 2.90ms vs 534ms Chrome |
| `37_dashed_dotted_double_borders` | PASS | 1 | 595.3x841.9 | 3078 | 34675 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9734, text=100.0%, 3.08ms vs 563ms Chrome |
| `38_text_decoration_transform_spacing` | PASS | 1 | 595.3x841.9 | 2183 | 30097 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9992, text=100.0%, 2.18ms vs 883ms Chrome |
| `39_whitespace_pre_and_ellipsis` | PASS | 1 | 595.3x841.9 | 2292 | 39755 B, 1p, 595.3x841.9pt, 13 vec, SSIM=0.9849, text=100.0%, 2.29ms vs 522ms Chrome |
| `40_flexbox_column_and_wrap` | PASS | 1 | 595.3x841.9 | 2877 | 41845 B, 1p, 595.3x841.9pt, 47 vec, SSIM=0.9913, text=100.0%, 2.88ms vs 482ms Chrome |
| `41_multicolumn_terms_sheet` | PASS | 1 | 595.3x841.9 | 2681 | 41653 B, 1p, 595.3x841.9pt, 2 vec, SSIM=0.9957, text=100.0%, 2.68ms vs 463ms Chrome |
| `42_css_counters_legal_contract` | PASS | 2 | 595.3x841.9 | 2672 | 36449 B, 2p, 595.3x841.9pt, 1 vec, SSIM=0.9910, text=100.0%, 2.67ms vs 642ms Chrome |
| `43_background_image_certificate` | PASS | 1 | 595.3x841.9 | 1573 | 31361 B, 1p, 595.3x841.9pt, 3 vec, SSIM=0.9854, text=100.0%, 1.57ms vs 491ms Chrome |
| `44_separate_border_spacing_table` | PASS | 1 | 595.3x841.9 | 4139 | 47931 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9853, text=100.0%, 4.14ms vs 507ms Chrome |
| `45_dense_b2b_french_quote` | PASS | 2 | 595.3x841.9 | 6210 | 82031 B, 2p, 595.3x841.9pt, 262 vec, SSIM=0.9841, text=100.0%, 6.21ms vs 523ms Chrome |
| `46_medical_lab_report` | PASS | 1 | 595.3x841.9 | 5441 | 64786 B, 1p, 595.3x841.9pt, 247 vec, SSIM=0.9523, text=100.0%, 5.44ms vs 512ms Chrome |
| `47_logistics_packing_manifest` | PASS | 2 | 841.9x595.3 | 16881 | 148798 B, 2p, 841.9x595.3pt, 1403 vec, SSIM=0.9900, text=100.0%, 16.88ms vs 515ms Chrome |
| `48_bookmarks_technical_manual` | PASS | 6 | 595.3x841.9 | 4043 | 65266 B, 6p, 595.3x841.9pt, 28 vec, SSIM=0.9853, text=100.0%, 4.04ms vs 533ms Chrome |
| `49_paginated_pos_rel_abs` | PASS | 2 | 595.3x841.9 | 2163 | 40546 B, 2p, 595.3x841.9pt, 38 vec, SSIM=0.9575, text=100.0%, 2.16ms vs 478ms Chrome |
| `50_calc_nth_child_zebra_iban_wrap` | PASS | 1 | 595.3x841.9 | 3927 | 58631 B, 1p, 595.3x841.9pt, 178 vec, SSIM=0.9790, text=100.0%, 3.93ms vs 551ms Chrome |
| `51_adversarial_resilience_corrupt_img_and_selectors` | PASS | 1 | 595.3x841.9 | 1778 | 28315 B, 1p, 595.3x841.9pt, 9 vec, SSIM=0.9872, text=96.8%, 1.78ms vs 451ms Chrome |
