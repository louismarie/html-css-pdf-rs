# Parity Scoreboard — html-css-pdf-rs

Upstream target: `Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF)`

**Recorded Corpus Score:** `66/66` (100.0%)

### Live Headless Chromium Oracle Summary

- **Oracle binary:** `google-chrome`
- **Page count parity:** `66/66` (100% match = true)
- **MediaBox parity (±1 pt):** `66/66`
- **Mean visual SSIM (96 DPI rasterized):** `0.9878` (min `0.9447`)
- **Mean `pdftotext` token recall vs Chromium:** `99.91%`
- **Total corpus latency:** Rust `514.01 ms` vs Chromium `79800.9 ms` (**155.3x faster**)
- **Chromium peak RSS (mean per render):** `211.5 MB`

### Concurrent Gotenberg HTTP Load Benchmark (`html-css-pdf-rs serve`)

- **Endpoint:** `POST /forms/chromium/convert/html` (multipart/form-data A4 B2B invoice)
- **Concurrency:** `200 requests` across `8 threads` (`200/200` validated PDF 1.7 streams)
- **Throughput:** `488.5 PDFs/sec` (total `409.4 ms`)
- **Latency:** p50 `13.77 ms` · mean `15.14 ms` · p95 `29.06 ms` · p99 `34.27 ms`
- **Output size / Server peak RSS:** `34474 bytes` · `16.3 MB` peak RSS

| Case | Status | Pages | MediaBox (pt) | Time (us) | Detail |
|---|---|---:|---|---:|---|
| `01_a4_invoice_table` | PASS | 1 | 595.3x841.9 | 25979 | 34474 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9984, text=100.0%, 25.98ms vs 1182ms Chrome |
| `02_multipage_break` | PASS | 3 | 595.3x841.9 | 1109 | 18715 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9999, text=100.0%, 1.11ms vs 1007ms Chrome |
| `03_us_letter_report` | PASS | 1 | 612.0x792.0 | 13243 | 40560 B, 1p, 612.0x792.0pt, 2 vec, SSIM=0.9961, text=100.0%, 13.24ms vs 951ms Chrome |
| `04_a4_landscape_schedule` | PASS | 1 | 841.9x595.3 | 3828 | 31785 B, 1p, 841.9x595.3pt, 122 vec, SSIM=0.9993, text=100.0%, 3.83ms vs 993ms Chrome |
| `05_purchase_order_60rows_thead` | PASS | 2 | 595.3x841.9 | 10780 | 105437 B, 2p, 595.3x841.9pt, 1000 vec, SSIM=0.9967, text=100.0%, 10.78ms vs 825ms Chrome |
| `06_break_inside_avoid_cards` | PASS | 2 | 595.3x841.9 | 4767 | 43951 B, 2p, 595.3x841.9pt, 24 vec, SSIM=0.9759, text=100.0%, 4.77ms vs 951ms Chrome |
| `07_flexbox_header_footer` | PASS | 1 | 595.3x841.9 | 1496 | 24421 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9982, text=100.0%, 1.50ms vs 570ms Chrome |
| `08_css_custom_properties_vars` | PASS | 1 | 595.3x841.9 | 861 | 19281 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9997, text=100.0%, 0.86ms vs 710ms Chrome |
| `09_utf8_european_accents_currency` | PASS | 1 | 595.3x841.9 | 2996 | 30192 B, 1p, 595.3x841.9pt, 37 vec, SSIM=0.9955, text=100.0%, 3.00ms vs 1377ms Chrome |
| `10_nested_borders_padding_colors` | PASS | 1 | 595.3x841.9 | 4764 | 23285 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9857, text=100.0%, 4.76ms vs 802ms Chrome |
| `11_colspan_financial_table` | PASS | 1 | 595.3x841.9 | 2344 | 30607 B, 1p, 595.3x841.9pt, 120 vec, SSIM=0.9997, text=100.0%, 2.34ms vs 978ms Chrome |
| `12_malformed_html_resilience` | PASS | 1 | 595.3x841.9 | 9137 | 26443 B, 1p, 595.3x841.9pt, 16 vec, SSIM=0.9882, text=100.0%, 9.14ms vs 982ms Chrome |
| `13_typography_lists_monospace` | PASS | 1 | 595.3x841.9 | 10516 | 40111 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9667, text=100.0%, 10.52ms vs 936ms Chrome |
| `14_cascade_specificity_important` | PASS | 1 | 595.3x841.9 | 2010 | 26839 B, 1p, 595.3x841.9pt, 62 vec, SSIM=0.9996, text=100.0%, 2.01ms vs 717ms Chrome |
| `15_at_page_margin_boxes_counters` | PASS | 2 | 595.3x841.9 | 1124 | 22821 B, 2p, 595.3x841.9pt, 10 vec, SSIM=0.9967, text=100.0%, 1.12ms vs 8888ms Chrome |
| `16_stress_20page_invoice_batch` | PASS | 20 | 595.3x841.9 | 24002 | 192444 B, 20p, 595.3x841.9pt, 2020 vec, SSIM=0.9996, text=100.0%, 24.00ms vs 750ms Chrome |
| `17_invoice_png_logo_and_svg_chart` | PASS | 1 | 595.3x841.9 | 5537 | 39901 B, 1p, 595.3x841.9pt, 125 vec, SSIM=0.9908, text=100.0%, 5.54ms vs 1494ms Chrome |
| `18_jpeg_photo_catalog` | PASS | 1 | 595.3x841.9 | 2594 | 43449 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9862, text=100.0%, 2.59ms vs 1721ms Chrome |
| `19_css_grid_kpi_dashboard` | PASS | 1 | 595.3x841.9 | 3456 | 41565 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9912, text=100.0%, 3.46ms vs 1430ms Chrome |
| `20_position_absolute_stamp_and_page_counters` | PASS | 2 | 595.3x841.9 | 2435 | 36275 B, 2p, 595.3x841.9pt, 13 vec, SSIM=0.9868, text=100.0%, 2.44ms vs 1292ms Chrome |
| `21_unicode_multilingual_ttf` | PASS | 1 | 595.3x841.9 | 8151 | 47591 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9951, text=100.0%, 8.15ms vs 812ms Chrome |
| `22_multipage_100row_ledger_thead_tfoot` | PASS | 3 | 595.3x841.9 | 42006 | 193317 B, 3p, 595.3x841.9pt, 2120 vec, SSIM=0.9954, text=100.0%, 42.01ms vs 1186ms Chrome |
| `23_links_and_metadata` | PASS | 1 | 595.3x841.9 | 2972 | 34858 B, 1p, 595.3x841.9pt, 89 vec, SSIM=0.9879, text=100.0%, 2.97ms vs 840ms Chrome |
| `24_embedded_xml_attachment` | PASS | 1 | 595.3x841.9 | 2780 | 41704 B, 1p, 595.3x841.9pt, 70 vec, SSIM=0.9966, text=100.0%, 2.78ms vs 883ms Chrome |
| `25_at_font_face` | PASS | 1 | 595.3x841.9 | 6963 | 58535 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9892, text=100.0%, 6.96ms vs 3364ms Chrome |
| `26_facturx_pdfa3_invoice` | PASS | 1 | 595.3x841.9 | 6516 | 59868 B, 1p, 595.3x841.9pt, 201 vec, SSIM=0.9902, text=100.0%, 6.52ms vs 1321ms Chrome |
| `27_position_fixed_running_header_footer` | PASS | 4 | 595.3x841.9 | 5706 | 56332 B, 4p, 595.3x841.9pt, 20 vec, SSIM=0.9823, text=100.0%, 5.71ms vs 898ms Chrome |
| `28_table_rowspan_colspan_statement` | PASS | 1 | 595.3x841.9 | 3622 | 38935 B, 1p, 595.3x841.9pt, 173 vec, SSIM=0.9976, text=100.0%, 3.62ms vs 1378ms Chrome |
| `29_rotated_watermark_and_opacity` | PASS | 1 | 595.3x841.9 | 2504 | 31528 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9966, text=97.0%, 2.50ms vs 1445ms Chrome |
| `30_gradients_and_box_shadows` | PASS | 1 | 595.3x841.9 | 2452 | 41116 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9940, text=100.0%, 2.45ms vs 675ms Chrome |
| `31_overflow_hidden_clipping` | PASS | 1 | 595.3x841.9 | 1966 | 29158 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9936, text=100.0%, 1.97ms vs 823ms Chrome |
| `32_svg_complex_charts_and_paths` | PASS | 1 | 595.3x841.9 | 1680 | 28254 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9892, text=100.0%, 1.68ms vs 756ms Chrome |
| `33_toc_internal_anchor_links` | PASS | 3 | 595.3x841.9 | 1796 | 29629 B, 3p, 595.3x841.9pt, 9 vec, SSIM=0.9987, text=100.0%, 1.80ms vs 1071ms Chrome |
| `34_complex_nested_flexbox_invoice` | PASS | 1 | 595.3x841.9 | 4111 | 50297 B, 1p, 595.3x841.9pt, 136 vec, SSIM=0.9828, text=100.0%, 4.11ms vs 748ms Chrome |
| `35_stress_50page_catalog` | PASS | 50 | 595.3x841.9 | 115669 | 970493 B, 50p, 595.3x841.9pt, 10650 vec, SSIM=0.9922, text=100.0%, 115.67ms vs 948ms Chrome |
| `36_media_print_vs_screen` | PASS | 1 | 595.3x841.9 | 1805 | 41269 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9947, text=100.0%, 1.80ms vs 608ms Chrome |
| `37_dashed_dotted_double_borders` | PASS | 1 | 595.3x841.9 | 3660 | 34675 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9734, text=100.0%, 3.66ms vs 682ms Chrome |
| `38_text_decoration_transform_spacing` | PASS | 1 | 595.3x841.9 | 1592 | 30097 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9992, text=100.0%, 1.59ms vs 772ms Chrome |
| `39_whitespace_pre_and_ellipsis` | PASS | 1 | 595.3x841.9 | 1759 | 39825 B, 1p, 595.3x841.9pt, 13 vec, SSIM=0.9970, text=100.0%, 1.76ms vs 544ms Chrome |
| `40_flexbox_column_and_wrap` | PASS | 1 | 595.3x841.9 | 2429 | 41845 B, 1p, 595.3x841.9pt, 47 vec, SSIM=0.9913, text=100.0%, 2.43ms vs 676ms Chrome |
| `41_multicolumn_terms_sheet` | PASS | 1 | 595.3x841.9 | 4148 | 41667 B, 1p, 595.3x841.9pt, 2 vec, SSIM=0.9957, text=100.0%, 4.15ms vs 668ms Chrome |
| `42_css_counters_legal_contract` | PASS | 2 | 595.3x841.9 | 1999 | 36453 B, 2p, 595.3x841.9pt, 1 vec, SSIM=0.9981, text=100.0%, 2.00ms vs 759ms Chrome |
| `43_background_image_certificate` | PASS | 1 | 595.3x841.9 | 2023 | 31361 B, 1p, 595.3x841.9pt, 3 vec, SSIM=0.9854, text=100.0%, 2.02ms vs 555ms Chrome |
| `44_separate_border_spacing_table` | PASS | 1 | 595.3x841.9 | 3343 | 47931 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9853, text=100.0%, 3.34ms vs 512ms Chrome |
| `45_dense_b2b_french_quote` | PASS | 2 | 595.3x841.9 | 8682 | 81976 B, 2p, 595.3x841.9pt, 262 vec, SSIM=0.9859, text=100.0%, 8.68ms vs 643ms Chrome |
| `46_medical_lab_report` | PASS | 1 | 595.3x841.9 | 7443 | 64786 B, 1p, 595.3x841.9pt, 247 vec, SSIM=0.9523, text=100.0%, 7.44ms vs 728ms Chrome |
| `47_logistics_packing_manifest` | PASS | 2 | 841.9x595.3 | 16874 | 148798 B, 2p, 841.9x595.3pt, 1403 vec, SSIM=0.9900, text=100.0%, 16.87ms vs 606ms Chrome |
| `48_bookmarks_technical_manual` | PASS | 6 | 595.3x841.9 | 5785 | 65307 B, 6p, 595.3x841.9pt, 28 vec, SSIM=0.9912, text=100.0%, 5.79ms vs 569ms Chrome |
| `49_paginated_pos_rel_abs` | PASS | 2 | 595.3x841.9 | 3750 | 40620 B, 2p, 595.3x841.9pt, 38 vec, SSIM=0.9788, text=100.0%, 3.75ms vs 753ms Chrome |
| `50_calc_nth_child_zebra_iban_wrap` | PASS | 1 | 595.3x841.9 | 3461 | 59002 B, 1p, 595.3x841.9pt, 178 vec, SSIM=0.9788, text=100.0%, 3.46ms vs 581ms Chrome |
| `51_adversarial_resilience_corrupt_img_and_selectors` | PASS | 1 | 595.3x841.9 | 1280 | 28365 B, 1p, 595.3x841.9pt, 9 vec, SSIM=0.9856, text=96.8%, 1.28ms vs 10834ms Chrome |
| `52_multipage_saas_invoice_thead_tfoot_qr_page_counters` | PASS | 3 | 595.3x841.9 | 16484 | 163855 B, 3p, 595.3x841.9pt, 1153 vec, SSIM=0.9447, text=100.0%, 16.48ms vs 774ms Chrome |
| `53_financial_quarterly_report_svg_bar_line_donut` | PASS | 1 | 595.3x841.9 | 2746 | 43256 B, 1p, 595.3x841.9pt, 35 vec, SSIM=0.9786, text=100.0%, 2.75ms vs 480ms Chrome |
| `54_thermal_shipping_label_4x6_code128_barcode` | PASS | 1 | 288.0x432.0 | 3931 | 52616 B, 1p, 288.0x432.0pt, 122 vec, SSIM=0.9730, text=100.0%, 3.93ms vs 640ms Chrome |
| `55_float_letterhead_and_clear_both_receipt` | PASS | 1 | 595.3x841.9 | 3724 | 38580 B, 1p, 595.3x841.9pt, 50 vec, SSIM=0.9891, text=100.0%, 3.72ms vs 569ms Chrome |
| `56_named_landscape_appendix_first_cover_break_after_avoid` | PASS | 3 | 595.3x841.9 | 8559 | 59435 B, 3p, 595.3x841.9pt, 170 vec, SSIM=0.9895, text=100.0%, 8.56ms vs 627ms Chrome |
| `57_unicode_currency_european_typography_stress` | PASS | 1 | 595.3x841.9 | 5523 | 74307 B, 1p, 595.3x841.9pt, 105 vec, SSIM=0.9659, text=100.0%, 5.52ms vs 698ms Chrome |
| `58_at_page_left_right_book_spread_margins` | PASS | 3 | 595.3x841.9 | 2068 | 41239 B, 3p, 595.3x841.9pt, 0 vec, SSIM=0.9969, text=100.0%, 2.07ms vs 677ms Chrome |
| `59_svg_nested_transforms_and_rotated_axis_charts` | PASS | 1 | 595.3x841.9 | 1831 | 27577 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9852, text=100.0%, 1.83ms vs 976ms Chrome |
| `60_boarding_pass_and_event_ticket_cutlines` | PASS | 1 | 595.3x419.5 | 3977 | 42494 B, 1p, 595.3x419.5pt, 112 vec, SSIM=0.9788, text=100.0%, 3.98ms vs 707ms Chrome |
| `61_float_three_column_magazine_and_callout_wrap` | PASS | 1 | 595.3x841.9 | 1859 | 42960 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9872, text=100.0%, 1.86ms vs 651ms Chrome |
| `62_hr_employment_offer_letter_margin_boxes` | PASS | 2 | 612.0x792.0 | 3394 | 40415 B, 2p, 612.0x792.0pt, 57 vec, SSIM=0.9942, text=100.0%, 3.39ms vs 692ms Chrome |
| `63_bank_monthly_statement_repeating_thead_tfoot` | PASS | 4 | 595.3x841.9 | 29889 | 172758 B, 4p, 595.3x841.9pt, 1325 vec, SSIM=0.9581, text=100.0%, 29.89ms vs 2879ms Chrome |
| `64_pharma_batch_certificate_of_analysis_pdfa3` | PASS | 1 | 595.3x841.9 | 3078 | 50536 B, 1p, 595.3x841.9pt, 138 vec, SSIM=0.9871, text=100.0%, 3.08ms vs 823ms Chrome |
| `65_real_estate_rental_lease_break_after_avoid` | PASS | 3 | 595.3x841.9 | 10599 | 72390 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9727, text=100.0%, 10.60ms vs 1409ms Chrome |
| `66_manufacturing_work_order_svg_diagram_and_bom` | PASS | 1 | 595.3x841.9 | 4440 | 53801 B, 1p, 595.3x841.9pt, 169 vec, SSIM=0.9791, text=100.0%, 4.44ms vs 1008ms Chrome |
