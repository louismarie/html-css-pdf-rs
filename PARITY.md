# Parity Scoreboard — html-css-pdf-rs

Upstream target: `Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF)`

**Recorded Corpus Score:** `48/48` (100.0%)

### Live Headless Chromium Oracle Summary

- **Oracle binary:** `google-chrome`
- **Page count parity:** `48/48` (100% match = true)
- **MediaBox parity (±1 pt):** `48/48`
- **Mean visual SSIM (96 DPI rasterized):** `0.9902` (min `0.9523`)
- **Mean `pdftotext` token recall vs Chromium:** `99.94%`
- **Total corpus latency:** Rust `631.61 ms` vs Chromium `54497.5 ms` (**86.3x faster**)
- **Chromium peak RSS (mean per render):** `212.0 MB`

### Concurrent Gotenberg HTTP Load Benchmark (`html-css-pdf-rs serve`)

- **Endpoint:** `POST /forms/chromium/convert/html` (multipart/form-data A4 B2B invoice)
- **Concurrency:** `200 requests` across `8 threads` (`200/200` validated PDF 1.7 streams)
- **Throughput:** `488.5 PDFs/sec` (total `409.4 ms`)
- **Latency:** p50 `13.77 ms` · mean `15.14 ms` · p95 `29.06 ms` · p99 `34.27 ms`
- **Output size / Server peak RSS:** `34474 bytes` · `16.3 MB` peak RSS

| Case | Status | Pages | MediaBox (pt) | Time (us) | Detail |
|---|---|---:|---|---:|---|
| `01_a4_invoice_table` | PASS | 1 | 595.3x841.9 | 57033 | 34474 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9984, text=100.0%, 57.03ms vs 1232ms Chrome |
| `02_multipage_break` | PASS | 3 | 595.3x841.9 | 1228 | 18715 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9999, text=100.0%, 1.23ms vs 1340ms Chrome |
| `03_us_letter_report` | PASS | 1 | 612.0x792.0 | 37862 | 40556 B, 1p, 612.0x792.0pt, 2 vec, SSIM=0.9961, text=100.0%, 37.86ms vs 1284ms Chrome |
| `04_a4_landscape_schedule` | PASS | 1 | 841.9x595.3 | 9076 | 31785 B, 1p, 841.9x595.3pt, 122 vec, SSIM=0.9993, text=100.0%, 9.08ms vs 1433ms Chrome |
| `05_purchase_order_60rows_thead` | PASS | 2 | 595.3x841.9 | 42563 | 105437 B, 2p, 595.3x841.9pt, 1000 vec, SSIM=0.9967, text=100.0%, 42.56ms vs 1546ms Chrome |
| `06_break_inside_avoid_cards` | PASS | 2 | 595.3x841.9 | 15293 | 43951 B, 2p, 595.3x841.9pt, 24 vec, SSIM=0.9759, text=100.0%, 15.29ms vs 1032ms Chrome |
| `07_flexbox_header_footer` | PASS | 1 | 595.3x841.9 | 6211 | 24421 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9982, text=100.0%, 6.21ms vs 1439ms Chrome |
| `08_css_custom_properties_vars` | PASS | 1 | 595.3x841.9 | 1120 | 19281 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9997, text=100.0%, 1.12ms vs 1017ms Chrome |
| `09_utf8_european_accents_currency` | PASS | 1 | 595.3x841.9 | 3176 | 30137 B, 1p, 595.3x841.9pt, 37 vec, SSIM=0.9955, text=100.0%, 3.18ms vs 1207ms Chrome |
| `10_nested_borders_padding_colors` | PASS | 1 | 595.3x841.9 | 4736 | 23285 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9857, text=100.0%, 4.74ms vs 910ms Chrome |
| `11_colspan_financial_table` | PASS | 1 | 595.3x841.9 | 4347 | 30607 B, 1p, 595.3x841.9pt, 120 vec, SSIM=0.9997, text=100.0%, 4.35ms vs 1368ms Chrome |
| `12_malformed_html_resilience` | PASS | 1 | 595.3x841.9 | 20042 | 26443 B, 1p, 595.3x841.9pt, 16 vec, SSIM=0.9882, text=100.0%, 20.04ms vs 1030ms Chrome |
| `13_typography_lists_monospace` | PASS | 1 | 595.3x841.9 | 12369 | 40111 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9667, text=100.0%, 12.37ms vs 658ms Chrome |
| `14_cascade_specificity_important` | PASS | 1 | 595.3x841.9 | 1961 | 26839 B, 1p, 595.3x841.9pt, 62 vec, SSIM=0.9996, text=100.0%, 1.96ms vs 1043ms Chrome |
| `15_at_page_margin_boxes_counters` | PASS | 2 | 595.3x841.9 | 1461 | 22821 B, 2p, 595.3x841.9pt, 10 vec, SSIM=0.9967, text=100.0%, 1.46ms vs 1099ms Chrome |
| `16_stress_20page_invoice_batch` | PASS | 20 | 595.3x841.9 | 62160 | 192444 B, 20p, 595.3x841.9pt, 2020 vec, SSIM=0.9996, text=100.0%, 62.16ms vs 1483ms Chrome |
| `17_invoice_png_logo_and_svg_chart` | PASS | 1 | 595.3x841.9 | 3890 | 39901 B, 1p, 595.3x841.9pt, 125 vec, SSIM=0.9908, text=100.0%, 3.89ms vs 811ms Chrome |
| `18_jpeg_photo_catalog` | PASS | 1 | 595.3x841.9 | 2528 | 43449 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9862, text=100.0%, 2.53ms vs 816ms Chrome |
| `19_css_grid_kpi_dashboard` | PASS | 1 | 595.3x841.9 | 6572 | 41565 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9912, text=100.0%, 6.57ms vs 892ms Chrome |
| `20_position_absolute_stamp_and_page_counters` | PASS | 2 | 595.3x841.9 | 2375 | 36220 B, 2p, 595.3x841.9pt, 13 vec, SSIM=0.9825, text=100.0%, 2.38ms vs 728ms Chrome |
| `21_unicode_multilingual_ttf` | PASS | 1 | 595.3x841.9 | 6959 | 47591 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9951, text=100.0%, 6.96ms vs 752ms Chrome |
| `22_multipage_100row_ledger_thead_tfoot` | PASS | 3 | 595.3x841.9 | 20058 | 193317 B, 3p, 595.3x841.9pt, 2120 vec, SSIM=0.9954, text=100.0%, 20.06ms vs 775ms Chrome |
| `23_links_and_metadata` | PASS | 1 | 595.3x841.9 | 3335 | 34817 B, 1p, 595.3x841.9pt, 89 vec, SSIM=0.9879, text=100.0%, 3.33ms vs 913ms Chrome |
| `24_embedded_xml_attachment` | PASS | 1 | 595.3x841.9 | 2843 | 41704 B, 1p, 595.3x841.9pt, 70 vec, SSIM=0.9966, text=100.0%, 2.84ms vs 826ms Chrome |
| `25_at_font_face` | PASS | 1 | 595.3x841.9 | 5067 | 58548 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9801, text=100.0%, 5.07ms vs 753ms Chrome |
| `26_facturx_pdfa3_invoice` | PASS | 1 | 595.3x841.9 | 6917 | 59868 B, 1p, 595.3x841.9pt, 201 vec, SSIM=0.9902, text=100.0%, 6.92ms vs 646ms Chrome |
| `27_position_fixed_running_header_footer` | PASS | 4 | 595.3x841.9 | 5832 | 56332 B, 4p, 595.3x841.9pt, 20 vec, SSIM=0.9823, text=100.0%, 5.83ms vs 827ms Chrome |
| `28_table_rowspan_colspan_statement` | PASS | 1 | 595.3x841.9 | 4988 | 38935 B, 1p, 595.3x841.9pt, 173 vec, SSIM=0.9976, text=100.0%, 4.99ms vs 793ms Chrome |
| `29_rotated_watermark_and_opacity` | PASS | 1 | 595.3x841.9 | 2505 | 31528 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9966, text=97.0%, 2.50ms vs 809ms Chrome |
| `30_gradients_and_box_shadows` | PASS | 1 | 595.3x841.9 | 2432 | 41076 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9940, text=100.0%, 2.43ms vs 870ms Chrome |
| `31_overflow_hidden_clipping` | PASS | 1 | 595.3x841.9 | 2415 | 29158 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9936, text=100.0%, 2.42ms vs 715ms Chrome |
| `32_svg_complex_charts_and_paths` | PASS | 1 | 595.3x841.9 | 1770 | 28254 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9892, text=100.0%, 1.77ms vs 814ms Chrome |
| `33_toc_internal_anchor_links` | PASS | 3 | 595.3x841.9 | 2055 | 29629 B, 3p, 595.3x841.9pt, 9 vec, SSIM=0.9987, text=100.0%, 2.06ms vs 782ms Chrome |
| `34_complex_nested_flexbox_invoice` | PASS | 1 | 595.3x841.9 | 3930 | 50297 B, 1p, 595.3x841.9pt, 136 vec, SSIM=0.9828, text=100.0%, 3.93ms vs 774ms Chrome |
| `35_stress_50page_catalog` | PASS | 50 | 595.3x841.9 | 180940 | 970493 B, 50p, 595.3x841.9pt, 10650 vec, SSIM=0.9922, text=100.0%, 180.94ms vs 1400ms Chrome |
| `36_media_print_vs_screen` | PASS | 1 | 595.3x841.9 | 3470 | 41269 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9947, text=100.0%, 3.47ms vs 837ms Chrome |
| `37_dashed_dotted_double_borders` | PASS | 1 | 595.3x841.9 | 4216 | 34675 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9734, text=100.0%, 4.22ms vs 1293ms Chrome |
| `38_text_decoration_transform_spacing` | PASS | 1 | 595.3x841.9 | 5405 | 30097 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9992, text=100.0%, 5.41ms vs 819ms Chrome |
| `39_whitespace_pre_and_ellipsis` | PASS | 1 | 595.3x841.9 | 3445 | 39755 B, 1p, 595.3x841.9pt, 13 vec, SSIM=0.9849, text=100.0%, 3.44ms vs 1498ms Chrome |
| `40_flexbox_column_and_wrap` | PASS | 1 | 595.3x841.9 | 3425 | 41845 B, 1p, 595.3x841.9pt, 47 vec, SSIM=0.9913, text=100.0%, 3.42ms vs 1205ms Chrome |
| `41_multicolumn_terms_sheet` | PASS | 1 | 595.3x841.9 | 3928 | 41653 B, 1p, 595.3x841.9pt, 2 vec, SSIM=0.9957, text=100.0%, 3.93ms vs 6637ms Chrome |
| `42_css_counters_legal_contract` | PASS | 2 | 595.3x841.9 | 2633 | 36449 B, 2p, 595.3x841.9pt, 1 vec, SSIM=0.9910, text=100.0%, 2.63ms vs 1149ms Chrome |
| `43_background_image_certificate` | PASS | 1 | 595.3x841.9 | 2134 | 31361 B, 1p, 595.3x841.9pt, 3 vec, SSIM=0.9854, text=100.0%, 2.13ms vs 755ms Chrome |
| `44_separate_border_spacing_table` | PASS | 1 | 595.3x841.9 | 3492 | 47931 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9853, text=100.0%, 3.49ms vs 1200ms Chrome |
| `45_dense_b2b_french_quote` | PASS | 2 | 595.3x841.9 | 10259 | 82031 B, 2p, 595.3x841.9pt, 262 vec, SSIM=0.9841, text=100.0%, 10.26ms vs 1328ms Chrome |
| `46_medical_lab_report` | PASS | 1 | 595.3x841.9 | 9467 | 64786 B, 1p, 595.3x841.9pt, 247 vec, SSIM=0.9523, text=100.0%, 9.47ms vs 1171ms Chrome |
| `47_logistics_packing_manifest` | PASS | 2 | 841.9x595.3 | 27494 | 148798 B, 2p, 841.9x595.3pt, 1403 vec, SSIM=0.9900, text=100.0%, 27.49ms vs 794ms Chrome |
| `48_bookmarks_technical_manual` | PASS | 6 | 595.3x841.9 | 4197 | 65266 B, 6p, 595.3x841.9pt, 28 vec, SSIM=0.9853, text=100.0%, 4.20ms vs 998ms Chrome |
