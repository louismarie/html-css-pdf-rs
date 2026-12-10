# Parity Scoreboard — html-css-pdf-rs

Upstream target: `Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF)`

**Recorded Corpus Score:** `226/226` (100.0%)

### Live Headless Chromium Oracle Summary

- **Oracle binary:** `google-chrome`
- **Page count parity:** `226/226` (100% match = true)
- **MediaBox parity (±1 pt):** `226/226`
- **Mean visual SSIM (96 DPI rasterized):** `0.9853` (min `0.9451`)
- **Mean `pdftotext` token recall vs Chromium:** `99.82%`
- **Total corpus latency:** Rust `1748.77 ms` vs Chromium `252666.3 ms` (**144.5x faster**)
- **Chromium peak RSS (mean per render):** `211.7 MB`

### Concurrent Gotenberg HTTP Load Benchmark (`html-css-pdf-rs serve`)

- **Endpoint:** `POST /forms/chromium/convert/html` (multipart/form-data A4 B2B invoice)
- **Concurrency:** `200 requests` across `8 threads` (`200/200` validated PDF 1.7 streams)
- **Throughput:** `488.5 PDFs/sec` (total `409.4 ms`)
- **Latency:** p50 `13.77 ms` · mean `15.14 ms` · p95 `29.06 ms` · p99 `34.27 ms`
- **Output size / Server peak RSS:** `34474 bytes` · `16.3 MB` peak RSS

| Case | Status | Pages | MediaBox (pt) | Time (us) | Detail |
|---|---|---:|---|---:|---|
| `01_a4_invoice_table` | PASS | 1 | 595.3x841.9 | 24406 | 35434 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9984, text=100.0%, 24.41ms vs 824ms Chrome |
| `02_multipage_break` | PASS | 3 | 595.3x841.9 | 1304 | 18715 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9999, text=100.0%, 1.30ms vs 907ms Chrome |
| `03_us_letter_report` | PASS | 1 | 612.0x792.0 | 16709 | 41344 B, 1p, 612.0x792.0pt, 2 vec, SSIM=0.9961, text=100.0%, 16.71ms vs 869ms Chrome |
| `04_a4_landscape_schedule` | PASS | 1 | 841.9x595.3 | 2858 | 31896 B, 1p, 841.9x595.3pt, 122 vec, SSIM=0.9993, text=100.0%, 2.86ms vs 961ms Chrome |
| `05_purchase_order_60rows_thead` | PASS | 2 | 595.3x841.9 | 24530 | 109106 B, 2p, 595.3x841.9pt, 1000 vec, SSIM=0.9952, text=100.0%, 24.53ms vs 1067ms Chrome |
| `06_break_inside_avoid_cards` | PASS | 2 | 595.3x841.9 | 3924 | 43951 B, 2p, 595.3x841.9pt, 24 vec, SSIM=0.9759, text=100.0%, 3.92ms vs 764ms Chrome |
| `07_flexbox_header_footer` | PASS | 1 | 595.3x841.9 | 1762 | 24599 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9986, text=100.0%, 1.76ms vs 703ms Chrome |
| `08_css_custom_properties_vars` | PASS | 1 | 595.3x841.9 | 1183 | 19281 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9997, text=100.0%, 1.18ms vs 791ms Chrome |
| `09_utf8_european_accents_currency` | PASS | 1 | 595.3x841.9 | 2178 | 30312 B, 1p, 595.3x841.9pt, 37 vec, SSIM=0.9986, text=100.0%, 2.18ms vs 680ms Chrome |
| `10_nested_borders_padding_colors` | PASS | 1 | 595.3x841.9 | 1401 | 23285 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9857, text=100.0%, 1.40ms vs 788ms Chrome |
| `11_colspan_financial_table` | PASS | 1 | 595.3x841.9 | 3443 | 30607 B, 1p, 595.3x841.9pt, 120 vec, SSIM=0.9997, text=100.0%, 3.44ms vs 827ms Chrome |
| `12_malformed_html_resilience` | PASS | 1 | 595.3x841.9 | 8732 | 26489 B, 1p, 595.3x841.9pt, 16 vec, SSIM=0.9882, text=100.0%, 8.73ms vs 828ms Chrome |
| `13_typography_lists_monospace` | PASS | 1 | 595.3x841.9 | 11333 | 40111 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9869, text=100.0%, 11.33ms vs 759ms Chrome |
| `14_cascade_specificity_important` | PASS | 1 | 595.3x841.9 | 2888 | 26839 B, 1p, 595.3x841.9pt, 62 vec, SSIM=0.9996, text=100.0%, 2.89ms vs 954ms Chrome |
| `15_at_page_margin_boxes_counters` | PASS | 2 | 595.3x841.9 | 2570 | 29270 B, 2p, 595.3x841.9pt, 10 vec, SSIM=0.9995, text=100.0%, 2.57ms vs 816ms Chrome |
| `16_stress_20page_invoice_batch` | PASS | 20 | 595.3x841.9 | 41644 | 192444 B, 20p, 595.3x841.9pt, 2020 vec, SSIM=0.9996, text=100.0%, 41.64ms vs 972ms Chrome |
| `17_invoice_png_logo_and_svg_chart` | PASS | 1 | 595.3x841.9 | 5640 | 40806 B, 1p, 595.3x841.9pt, 125 vec, SSIM=0.9908, text=100.0%, 5.64ms vs 1011ms Chrome |
| `18_jpeg_photo_catalog` | PASS | 1 | 595.3x841.9 | 2815 | 44401 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9862, text=100.0%, 2.81ms vs 864ms Chrome |
| `19_css_grid_kpi_dashboard` | PASS | 1 | 595.3x841.9 | 3627 | 42634 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9912, text=100.0%, 3.63ms vs 807ms Chrome |
| `20_position_absolute_stamp_and_page_counters` | PASS | 2 | 595.3x841.9 | 4327 | 54905 B, 2p, 595.3x841.9pt, 13 vec, SSIM=0.9944, text=100.0%, 4.33ms vs 973ms Chrome |
| `21_unicode_multilingual_ttf` | PASS | 1 | 595.3x841.9 | 8694 | 48580 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9952, text=100.0%, 8.69ms vs 877ms Chrome |
| `22_multipage_100row_ledger_thead_tfoot` | PASS | 3 | 595.3x841.9 | 50001 | 194335 B, 3p, 595.3x841.9pt, 2120 vec, SSIM=0.9954, text=100.0%, 50.00ms vs 1248ms Chrome |
| `23_links_and_metadata` | PASS | 1 | 595.3x841.9 | 3971 | 36396 B, 1p, 595.3x841.9pt, 91 vec, SSIM=0.9887, text=100.0%, 3.97ms vs 810ms Chrome |
| `24_embedded_xml_attachment` | PASS | 1 | 595.3x841.9 | 3394 | 42813 B, 1p, 595.3x841.9pt, 70 vec, SSIM=0.9971, text=100.0%, 3.39ms vs 936ms Chrome |
| `25_at_font_face` | PASS | 1 | 595.3x841.9 | 8385 | 51960 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9896, text=100.0%, 8.38ms vs 1025ms Chrome |
| `26_facturx_pdfa3_invoice` | PASS | 1 | 595.3x841.9 | 4710 | 60301 B, 1p, 595.3x841.9pt, 201 vec, SSIM=0.9901, text=100.0%, 4.71ms vs 981ms Chrome |
| `27_position_fixed_running_header_footer` | PASS | 4 | 595.3x841.9 | 10305 | 57600 B, 4p, 595.3x841.9pt, 20 vec, SSIM=0.9823, text=100.0%, 10.30ms vs 938ms Chrome |
| `28_table_rowspan_colspan_statement` | PASS | 1 | 595.3x841.9 | 6895 | 40068 B, 1p, 595.3x841.9pt, 173 vec, SSIM=0.9976, text=100.0%, 6.89ms vs 998ms Chrome |
| `29_rotated_watermark_and_opacity` | PASS | 1 | 595.3x841.9 | 2800 | 32434 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9966, text=97.0%, 2.80ms vs 873ms Chrome |
| `30_gradients_and_box_shadows` | PASS | 1 | 595.3x841.9 | 2782 | 43325 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9936, text=100.0%, 2.78ms vs 1060ms Chrome |
| `31_overflow_hidden_clipping` | PASS | 1 | 595.3x841.9 | 2154 | 30045 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9937, text=100.0%, 2.15ms vs 846ms Chrome |
| `32_svg_complex_charts_and_paths` | PASS | 1 | 595.3x841.9 | 1903 | 29045 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9892, text=100.0%, 1.90ms vs 928ms Chrome |
| `33_toc_internal_anchor_links` | PASS | 3 | 595.3x841.9 | 2503 | 30959 B, 3p, 595.3x841.9pt, 11 vec, SSIM=0.9987, text=100.0%, 2.50ms vs 1003ms Chrome |
| `34_complex_nested_flexbox_invoice` | PASS | 1 | 595.3x841.9 | 4850 | 51382 B, 1p, 595.3x841.9pt, 136 vec, SSIM=0.9828, text=100.0%, 4.85ms vs 895ms Chrome |
| `35_stress_50page_catalog` | PASS | 50 | 595.3x841.9 | 202752 | 971299 B, 50p, 595.3x841.9pt, 10650 vec, SSIM=0.9922, text=100.0%, 202.75ms vs 1727ms Chrome |
| `36_media_print_vs_screen` | PASS | 1 | 595.3x841.9 | 5098 | 42432 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9978, text=100.0%, 5.10ms vs 1335ms Chrome |
| `37_dashed_dotted_double_borders` | PASS | 1 | 595.3x841.9 | 5137 | 35704 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9750, text=100.0%, 5.14ms vs 1285ms Chrome |
| `38_text_decoration_transform_spacing` | PASS | 1 | 595.3x841.9 | 2625 | 31030 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9992, text=100.0%, 2.62ms vs 1081ms Chrome |
| `39_whitespace_pre_and_ellipsis` | PASS | 1 | 595.3x841.9 | 4005 | 40629 B, 1p, 595.3x841.9pt, 13 vec, SSIM=0.9970, text=100.0%, 4.00ms vs 1284ms Chrome |
| `40_flexbox_column_and_wrap` | PASS | 1 | 595.3x841.9 | 3639 | 42741 B, 1p, 595.3x841.9pt, 47 vec, SSIM=0.9913, text=100.0%, 3.64ms vs 1142ms Chrome |
| `41_multicolumn_terms_sheet` | PASS | 1 | 595.3x841.9 | 4317 | 42949 B, 1p, 595.3x841.9pt, 2 vec, SSIM=0.9957, text=100.0%, 4.32ms vs 1165ms Chrome |
| `42_css_counters_legal_contract` | PASS | 2 | 595.3x841.9 | 2999 | 37645 B, 2p, 595.3x841.9pt, 1 vec, SSIM=0.9980, text=100.0%, 3.00ms vs 2004ms Chrome |
| `43_background_image_certificate` | PASS | 1 | 595.3x841.9 | 2591 | 32274 B, 1p, 595.3x841.9pt, 3 vec, SSIM=0.9869, text=100.0%, 2.59ms vs 1043ms Chrome |
| `44_separate_border_spacing_table` | PASS | 1 | 595.3x841.9 | 3764 | 48619 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9852, text=100.0%, 3.76ms vs 1413ms Chrome |
| `45_dense_b2b_french_quote` | PASS | 2 | 595.3x841.9 | 9940 | 83596 B, 2p, 595.3x841.9pt, 262 vec, SSIM=0.9858, text=100.0%, 9.94ms vs 1175ms Chrome |
| `46_medical_lab_report` | PASS | 1 | 595.3x841.9 | 9399 | 66262 B, 1p, 595.3x841.9pt, 247 vec, SSIM=0.9524, text=100.0%, 9.40ms vs 1418ms Chrome |
| `47_logistics_packing_manifest` | PASS | 2 | 841.9x595.3 | 22646 | 151650 B, 2p, 841.9x595.3pt, 1403 vec, SSIM=0.9957, text=100.0%, 22.65ms vs 1244ms Chrome |
| `48_bookmarks_technical_manual` | PASS | 6 | 595.3x841.9 | 10029 | 67227 B, 6p, 595.3x841.9pt, 32 vec, SSIM=0.9912, text=100.0%, 10.03ms vs 1348ms Chrome |
| `49_paginated_pos_rel_abs` | PASS | 2 | 595.3x841.9 | 8471 | 41546 B, 2p, 595.3x841.9pt, 38 vec, SSIM=0.9788, text=100.0%, 8.47ms vs 1368ms Chrome |
| `50_calc_nth_child_zebra_iban_wrap` | PASS | 1 | 595.3x841.9 | 11559 | 60148 B, 1p, 595.3x841.9pt, 178 vec, SSIM=0.9731, text=100.0%, 11.56ms vs 1209ms Chrome |
| `51_adversarial_resilience_corrupt_img_and_selectors` | PASS | 1 | 595.3x841.9 | 1998 | 29227 B, 1p, 595.3x841.9pt, 9 vec, SSIM=0.9856, text=96.8%, 2.00ms vs 1320ms Chrome |
| `52_multipage_saas_invoice_thead_tfoot_qr_page_counters` | PASS | 3 | 595.3x841.9 | 34747 | 180458 B, 3p, 595.3x841.9pt, 1153 vec, SSIM=0.9522, text=100.0%, 34.75ms vs 1513ms Chrome |
| `53_financial_quarterly_report_svg_bar_line_donut` | PASS | 1 | 595.3x841.9 | 5547 | 52306 B, 1p, 595.3x841.9pt, 35 vec, SSIM=0.9865, text=100.0%, 5.55ms vs 1374ms Chrome |
| `54_thermal_shipping_label_4x6_code128_barcode` | PASS | 1 | 288.0x432.0 | 5093 | 53840 B, 1p, 288.0x432.0pt, 122 vec, SSIM=0.9730, text=100.0%, 5.09ms vs 1355ms Chrome |
| `55_float_letterhead_and_clear_both_receipt` | PASS | 1 | 595.3x841.9 | 7626 | 39870 B, 1p, 595.3x841.9pt, 50 vec, SSIM=0.9890, text=100.0%, 7.63ms vs 1266ms Chrome |
| `56_named_landscape_appendix_first_cover_break_after_avoid` | PASS | 3 | 595.3x841.9 | 14965 | 74903 B, 3p, 595.3x841.9pt, 170 vec, SSIM=0.9912, text=100.0%, 14.96ms vs 1267ms Chrome |
| `57_unicode_currency_european_typography_stress` | PASS | 1 | 595.3x841.9 | 9766 | 75327 B, 1p, 595.3x841.9pt, 105 vec, SSIM=0.9832, text=100.0%, 9.77ms vs 1138ms Chrome |
| `58_at_page_left_right_book_spread_margins` | PASS | 3 | 595.3x841.9 | 1879 | 32159 B, 3p, 595.3x841.9pt, 0 vec, SSIM=0.9981, text=100.0%, 1.88ms vs 1430ms Chrome |
| `59_svg_nested_transforms_and_rotated_axis_charts` | PASS | 1 | 595.3x841.9 | 2686 | 28440 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9852, text=100.0%, 2.69ms vs 1324ms Chrome |
| `60_boarding_pass_and_event_ticket_cutlines` | PASS | 1 | 595.3x419.5 | 5477 | 43380 B, 1p, 595.3x419.5pt, 112 vec, SSIM=0.9788, text=100.0%, 5.48ms vs 1245ms Chrome |
| `61_float_three_column_magazine_and_callout_wrap` | PASS | 1 | 595.3x841.9 | 3139 | 43874 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9872, text=100.0%, 3.14ms vs 1466ms Chrome |
| `62_hr_employment_offer_letter_margin_boxes` | PASS | 2 | 612.0x792.0 | 4683 | 51135 B, 2p, 612.0x792.0pt, 57 vec, SSIM=0.9964, text=100.0%, 4.68ms vs 1443ms Chrome |
| `63_bank_monthly_statement_repeating_thead_tfoot` | PASS | 4 | 595.3x841.9 | 54788 | 191452 B, 4p, 595.3x841.9pt, 1325 vec, SSIM=0.9645, text=100.0%, 54.79ms vs 1364ms Chrome |
| `64_pharma_batch_certificate_of_analysis_pdfa3` | PASS | 1 | 595.3x841.9 | 6326 | 60137 B, 1p, 595.3x841.9pt, 138 vec, SSIM=0.9901, text=100.0%, 6.33ms vs 1323ms Chrome |
| `65_real_estate_rental_lease_break_after_avoid` | PASS | 3 | 595.3x841.9 | 8587 | 66222 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9796, text=100.0%, 8.59ms vs 1258ms Chrome |
| `66_manufacturing_work_order_svg_diagram_and_bom` | PASS | 1 | 595.3x841.9 | 5979 | 61986 B, 1p, 595.3x841.9pt, 169 vec, SSIM=0.9798, text=100.0%, 5.98ms vs 1498ms Chrome |
| `67_css_vars_tailwind_design_tokens_dashboard` | PASS | 1 | 595.3x841.9 | 3072 | 46520 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9922, text=100.0%, 3.07ms vs 1103ms Chrome |
| `68_modern_product_catalog_shadows_object_fit_zindex` | PASS | 1 | 595.3x841.9 | 4231 | 54953 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9884, text=100.0%, 4.23ms vs 1380ms Chrome |
| `69_interactive_handbook_links_toc_outlines_metadata` | PASS | 3 | 595.3x841.9 | 3110 | 44515 B, 3p, 595.3x841.9pt, 20 vec, SSIM=0.9975, text=100.0%, 3.11ms vs 943ms Chrome |
| `70_at_font_face_data_uri_embedded_ttf` | PASS | 1 | 595.3x841.9 | 3359 | 40964 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9888, text=100.0%, 3.36ms vs 1311ms Chrome |
| `71_multipage_saas_billing_statement_vars_and_links` | PASS | 3 | 595.3x841.9 | 32974 | 144385 B, 3p, 595.3x841.9pt, 903 vec, SSIM=0.9480, text=100.0%, 32.97ms vs 1356ms Chrome |
| `72_executive_resume_cv_two_column_grid` | PASS | 1 | 595.3x841.9 | 5300 | 44038 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9865, text=100.0%, 5.30ms vs 1031ms Chrome |
| `73_legal_sla_contract_multipage_counters_anchors` | PASS | 3 | 595.3x841.9 | 10400 | 89457 B, 3p, 595.3x841.9pt, 98 vec, SSIM=0.9606, text=100.0%, 10.40ms vs 955ms Chrome |
| `74_multi_chart_board_deck_landscape` | PASS | 3 | 841.9x595.3 | 5437 | 70634 B, 3p, 841.9x595.3pt, 80 vec, SSIM=0.9922, text=100.0%, 5.44ms vs 1183ms Chrome |
| `75_whitespace_nowrap_pre_line_code_changelog` | PASS | 1 | 595.3x841.9 | 2921 | 46282 B, 1p, 595.3x841.9pt, 46 vec, SSIM=0.9750, text=100.0%, 2.92ms vs 1057ms Chrome |
| `76_z_index_stacking_layers_and_inset_shadows` | PASS | 1 | 595.3x841.9 | 3461 | 40706 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9958, text=100.0%, 3.46ms vs 1203ms Chrome |
| `77_aspect_ratio_gallery_and_object_fit_modes` | PASS | 1 | 595.3x841.9 | 2475 | 28256 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9874, text=100.0%, 2.48ms vs 1225ms Chrome |
| `78_insurance_policy_schedule_multipage_tables` | PASS | 2 | 595.3x841.9 | 17937 | 97155 B, 2p, 595.3x841.9pt, 611 vec, SSIM=0.9945, text=100.0%, 17.94ms vs 995ms Chrome |
| `79_academic_research_paper_two_column_footnotes` | PASS | 1 | 595.3x841.9 | 8835 | 54044 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9687, text=100.0%, 8.84ms vs 1113ms Chrome |
| `80_restaurant_tasting_menu_elegant_serif_borders` | PASS | 1 | 595.3x841.9 | 3180 | 36302 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9861, text=100.0%, 3.18ms vs 1159ms Chrome |
| `81_devops_incident_postmortem_timeline_report` | PASS | 1 | 595.3x841.9 | 3452 | 37709 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9929, text=100.0%, 3.45ms vs 1162ms Chrome |
| `82_quarterly_investor_newsletter_mixed_portrait_landscape` | PASS | 2 | 595.3x841.9 | 5851 | 65673 B, 2p, 595.3x841.9pt, 204 vec, SSIM=0.9914, text=100.0%, 5.85ms vs 1054ms Chrome |
| `83_transform_diagonal_watermark_invoice` | PASS | 2 | 595.3x841.9 | 11527 | 65894 B, 2p, 595.3x841.9pt, 380 vec, SSIM=0.9774, text=100.0%, 11.53ms vs 1111ms Chrome |
| `84_rotated_corner_ribbon_and_callout_badges` | PASS | 1 | 595.3x841.9 | 2641 | 34206 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9954, text=100.0%, 2.64ms vs 1103ms Chrome |
| `85_rotated_table_headers_matrix` | PASS | 1 | 595.3x841.9 | 4377 | 36099 B, 1p, 595.3x841.9pt, 107 vec, SSIM=0.9881, text=91.8%, 4.38ms vs 1004ms Chrome |
| `86_multistop_linear_gradient_hero_report` | PASS | 1 | 595.3x841.9 | 2351 | 35252 B, 1p, 595.3x841.9pt, 7 vec, SSIM=0.9874, text=100.0%, 2.35ms vs 1179ms Chrome |
| `87_radial_gradient_spotlight_cards` | PASS | 1 | 595.3x841.9 | 2081 | 28929 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9895, text=100.0%, 2.08ms vs 1113ms Chrome |
| `88_table_colgroup_and_caption_top_bottom` | PASS | 1 | 595.3x841.9 | 4598 | 52687 B, 1p, 595.3x841.9pt, 175 vec, SSIM=0.9954, text=100.0%, 4.60ms vs 1210ms Chrome |
| `89_scientific_chemistry_sup_sub_formulas` | PASS | 1 | 595.3x841.9 | 5287 | 64102 B, 1p, 595.3x841.9pt, 80 vec, SSIM=0.9493, text=100.0%, 5.29ms vs 803ms Chrome |
| `90_definition_list_api_spec_sheet` | PASS | 1 | 595.3x841.9 | 4475 | 60600 B, 1p, 595.3x841.9pt, 22 vec, SSIM=0.9636, text=100.0%, 4.47ms vs 905ms Chrome |
| `91_typography_pricing_strikethrough_spacing` | PASS | 1 | 595.3x841.9 | 4971 | 33608 B, 1p, 595.3x841.9pt, 74 vec, SSIM=0.9970, text=100.0%, 4.97ms vs 1026ms Chrome |
| `92_legal_agreement_full_list_styles` | PASS | 1 | 595.3x841.9 | 2459 | 38517 B, 1p, 595.3x841.9pt, 5 vec, SSIM=0.9876, text=100.0%, 2.46ms vs 1112ms Chrome |
| `93_saas_annual_report_multipage` | PASS | 3 | 595.3x841.9 | 4662 | 62330 B, 3p, 595.3x841.9pt, 85 vec, SSIM=0.9939, text=100.0%, 4.66ms vs 1262ms Chrome |
| `94_clinical_lab_panel_sup_sub_ranges` | PASS | 1 | 595.3x841.9 | 4481 | 40268 B, 1p, 595.3x841.9pt, 93 vec, SSIM=0.9580, text=100.0%, 4.48ms vs 883ms Chrome |
| `95_airline_boarding_pass_gradient_barcode` | PASS | 1 | 595.3x419.5 | 5972 | 36524 B, 1p, 595.3x419.5pt, 28 vec, SSIM=0.9800, text=96.2%, 5.97ms vs 987ms Chrome |
| `96_academic_diploma_certificate_radial_seal` | PASS | 1 | 841.9x595.3 | 2094 | 40621 B, 1p, 841.9x595.3pt, 14 vec, SSIM=0.9823, text=100.0%, 2.09ms vs 1029ms Chrome |
| `97_real_estate_property_brochure_grid_gradients` | PASS | 1 | 595.3x841.9 | 2464 | 33834 B, 1p, 595.3x841.9pt, 5 vec, SSIM=0.9903, text=100.0%, 2.46ms vs 872ms Chrome |
| `98_ecommerce_wholesale_catalog_discounts` | PASS | 1 | 595.3x841.9 | 4067 | 44356 B, 1p, 595.3x841.9pt, 103 vec, SSIM=0.9907, text=99.2%, 4.07ms vs 1175ms Chrome |
| `99_engineering_rfc_spec_dl_lists_sup` | PASS | 2 | 595.3x841.9 | 4077 | 57907 B, 2p, 595.3x841.9pt, 7 vec, SSIM=0.9837, text=100.0%, 4.08ms vs 1118ms Chrome |
| `100_quarterly_tax_filing_colgroup_watermark` | PASS | 2 | 595.3x841.9 | 12971 | 96483 B, 2p, 595.3x841.9pt, 728 vec, SSIM=0.9941, text=99.1%, 12.97ms vs 929ms Chrome |
| `101_pharmaceutical_dosage_guide_sub_sup_dl` | PASS | 1 | 595.3x841.9 | 5103 | 39464 B, 1p, 595.3x841.9pt, 69 vec, SSIM=0.9779, text=100.0%, 5.10ms vs 1138ms Chrome |
| `102_executive_conference_badge_and_schedule` | PASS | 1 | 595.3x841.9 | 3345 | 42947 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9968, text=100.0%, 3.35ms vs 960ms Chrome |
| `103_grid_template_areas_executive_dashboard` | PASS | 1 | 595.3x841.9 | 4313 | 40305 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9962, text=100.0%, 4.31ms vs 1042ms Chrome |
| `104_grid_auto_fit_minmax_responsive_cards` | PASS | 1 | 595.3x841.9 | 4258 | 49274 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9974, text=100.0%, 4.26ms vs 1055ms Chrome |
| `105_grid_explicit_row_span_justify_align_self` | PASS | 1 | 595.3x841.9 | 3283 | 47217 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9933, text=100.0%, 3.28ms vs 1166ms Chrome |
| `106_flexbox_order_align_self_priority_board` | PASS | 1 | 595.3x841.9 | 2773 | 40548 B, 1p, 595.3x841.9pt, 31 vec, SSIM=0.9714, text=100.0%, 2.77ms vs 1011ms Chrome |
| `107_printable_w9_tax_form_controls` | PASS | 1 | 595.3x841.9 | 6296 | 49733 B, 1p, 595.3x841.9pt, 46 vec, SSIM=0.9713, text=100.0%, 6.30ms vs 1009ms Chrome |
| `108_medical_patient_intake_form_and_progress` | PASS | 1 | 595.3x841.9 | 4930 | 50398 B, 1p, 595.3x841.9pt, 52 vec, SSIM=0.9705, text=100.0%, 4.93ms vs 1052ms Chrome |
| `109_hr_onboarding_checklist_form_controls` | PASS | 1 | 595.3x841.9 | 5302 | 44859 B, 1p, 595.3x841.9pt, 44 vec, SSIM=0.9760, text=100.0%, 5.30ms vs 1159ms Chrome |
| `110_svg_defs_symbol_use_icon_dashboard` | PASS | 1 | 595.3x841.9 | 3624 | 52538 B, 1p, 595.3x841.9pt, 40 vec, SSIM=0.9775, text=100.0%, 3.62ms vs 1154ms Chrome |
| `111_svg_clippath_masked_chart_and_dashoffset` | PASS | 1 | 595.3x841.9 | 4861 | 41711 B, 1p, 595.3x841.9pt, 40 vec, SSIM=0.9894, text=100.0%, 4.86ms vs 1003ms Chrome |
| `112_css_background_size_position_repeat_hero` | PASS | 1 | 595.3x841.9 | 3856 | 53008 B, 1p, 595.3x841.9pt, 144 vec, SSIM=0.9652, text=100.0%, 3.86ms vs 1275ms Chrome |
| `113_css_outline_offset_callout_and_focus_cards` | PASS | 1 | 595.3x841.9 | 5807 | 46653 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9768, text=100.0%, 5.81ms vs 1173ms Chrome |
| `114_restaurant_tasting_menu_grid_and_ornaments` | PASS | 1 | 595.3x841.9 | 4767 | 48533 B, 1p, 595.3x841.9pt, 21 vec, SSIM=0.9821, text=100.0%, 4.77ms vs 859ms Chrome |
| `115_event_ticket_qr_perforation_and_stub` | PASS | 1 | 595.3x841.9 | 3265 | 40425 B, 1p, 595.3x841.9pt, 25 vec, SSIM=0.9789, text=100.0%, 3.27ms vs 1171ms Chrome |
| `116_saas_enterprise_contract_signature_boxes` | PASS | 2 | 595.3x841.9 | 9784 | 73000 B, 2p, 595.3x841.9pt, 42 vec, SSIM=0.9661, text=100.0%, 9.78ms vs 1217ms Chrome |
| `117_multipage_inventory_packing_manifest` | PASS | 2 | 595.3x841.9 | 25208 | 153000 B, 2p, 595.3x841.9pt, 752 vec, SSIM=0.9787, text=100.0%, 25.21ms vs 1061ms Chrome |
| `118_magazine_editorial_spread_grid_areas` | PASS | 1 | 595.3x841.9 | 4745 | 72405 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9889, text=99.1%, 4.75ms vs 1016ms Chrome |
| `119_software_release_scorecard_svg_rings_and_meters` | PASS | 1 | 595.3x841.9 | 3075 | 38127 B, 1p, 595.3x841.9pt, 31 vec, SSIM=0.9895, text=100.0%, 3.08ms vs 1040ms Chrome |
| `120_corporate_expense_reimbursement_form` | PASS | 1 | 595.3x841.9 | 6185 | 53118 B, 1p, 595.3x841.9pt, 134 vec, SSIM=0.9785, text=100.0%, 6.18ms vs 935ms Chrome |
| `121_real_estate_property_brochure_bg_and_grid` | PASS | 1 | 595.3x841.9 | 10757 | 41494 B, 1p, 595.3x841.9pt, 48 vec, SSIM=0.9929, text=100.0%, 10.76ms vs 1149ms Chrome |
| `122_comprehensive_pass8_kitchen_sink` | PASS | 2 | 595.3x841.9 | 5792 | 66788 B, 2p, 595.3x841.9pt, 88 vec, SSIM=0.9716, text=100.0%, 5.79ms vs 1160ms Chrome |
| `123_nested_counters_legal_specification` | PASS | 2 | 595.3x841.9 | 5711 | 64260 B, 2p, 595.3x841.9pt, 3 vec, SSIM=0.9873, text=100.0%, 5.71ms vs 1061ms Chrome |
| `124_multicolumn_newsletter_column_span_orphans_widows` | PASS | 1 | 595.3x841.9 | 7387 | 60245 B, 1p, 595.3x841.9pt, 9 vec, SSIM=0.9646, text=99.3%, 7.39ms vs 1276ms Chrome |
| `125_writing_mode_vertical_rl_sidebar_and_table` | PASS | 1 | 595.3x841.9 | 11214 | 44942 B, 1p, 595.3x841.9pt, 203 vec, SSIM=0.9519, text=100.0%, 11.21ms vs 1186ms Chrome |
| `126_interactive_acroform_fillable_tax_onboarding` | PASS | 1 | 595.3x841.9 | 5514 | 53337 B, 1p, 595.3x841.9pt, 48 vec, SSIM=0.9750, text=100.0%, 5.51ms vs 1169ms Chrome |
| `127_interactive_acroform_pdfa3_compliance_form` | PASS | 1 | 595.3x841.9 | 3554 | 43416 B, 1p, 595.3x841.9pt, 27 vec, SSIM=0.9793, text=100.0%, 3.55ms vs 1230ms Chrome |
| `128_multicurrency_saas_billing_ledger` | PASS | 2 | 595.3x841.9 | 19350 | 115396 B, 2p, 595.3x841.9pt, 585 vec, SSIM=0.9675, text=100.0%, 19.35ms vs 1218ms Chrome |
| `129_pharma_lab_coa_specifications` | PASS | 1 | 595.3x841.9 | 9927 | 57598 B, 1p, 595.3x841.9pt, 201 vec, SSIM=0.9451, text=100.0%, 9.93ms vs 1149ms Chrome |
| `130_airline_eticket_itinerary_receipt` | PASS | 1 | 595.3x841.9 | 8299 | 47229 B, 1p, 595.3x841.9pt, 65 vec, SSIM=0.9836, text=100.0%, 8.30ms vs 1168ms Chrome |
| `131_engineering_datasheet_electrical_specs` | PASS | 1 | 595.3x841.9 | 6816 | 67321 B, 1p, 595.3x841.9pt, 191 vec, SSIM=0.9797, text=100.0%, 6.82ms vs 1134ms Chrome |
| `132_architecture_blueprint_title_block` | PASS | 1 | 841.9x595.3 | 5254 | 35935 B, 1p, 841.9x595.3pt, 115 vec, SSIM=0.9669, text=100.0%, 5.25ms vs 1008ms Chrome |
| `133_dark_mode_executive_pitch_deck` | PASS | 3 | 841.9x595.3 | 4307 | 46649 B, 3p, 841.9x595.3pt, 42 vec, SSIM=0.9922, text=100.0%, 4.31ms vs 1085ms Chrome |
| `134_academic_thesis_nested_counters_orphans` | PASS | 2 | 595.3x841.9 | 3669 | 46546 B, 2p, 595.3x841.9pt, 5 vec, SSIM=0.9862, text=100.0%, 3.67ms vs 1217ms Chrome |
| `135_vertical_rl_magazine_feature_spread` | PASS | 1 | 595.3x841.9 | 3956 | 53550 B, 1p, 595.3x841.9pt, 4 vec, SSIM=0.9906, text=100.0%, 3.96ms vs 996ms Chrome |
| `136_comprehensive_pass9_enterprise_packet` | PASS | 2 | 595.3x841.9 | 4884 | 51635 B, 2p, 595.3x841.9pt, 26 vec, SSIM=0.9912, text=100.0%, 4.88ms vs 1223ms Chrome |
| `137_css_logical_properties_ltr_vs_rtl` | PASS | 1 | 595.3x841.9 | 3168 | 33220 B, 1p, 595.3x841.9pt, 46 vec, SSIM=0.9902, text=100.0%, 3.17ms vs 1128ms Chrome |
| `138_rtl_hebrew_bilingual_invoice` | PASS | 1 | 595.3x841.9 | 6886 | 35445 B, 1p, 595.3x841.9pt, 32 vec, SSIM=0.9881, text=99.0%, 6.89ms vs 813ms Chrome |
| `139_rtl_arabic_bilingual_statement` | PASS | 1 | 595.3x841.9 | 4373 | 57089 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9900, text=95.0%, 4.37ms vs 1109ms Chrome |
| `140_rtl_bidi_mixed_inline_technical_notes` | PASS | 1 | 595.3x841.9 | 4849 | 64667 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9866, text=95.3%, 4.85ms vs 1279ms Chrome |
| `141_multiscript_unicode_scientific_report` | PASS | 1 | 595.3x841.9 | 13822 | 88611 B, 1p, 595.3x841.9pt, 49 vec, SSIM=0.9868, text=100.0%, 13.82ms vs 1211ms Chrome |
| `142_multifont_fallback_code_and_box_drawing` | PASS | 1 | 595.3x841.9 | 5263 | 47032 B, 1p, 595.3x841.9pt, 5 vec, SSIM=0.9920, text=100.0%, 5.26ms vs 1119ms Chrome |
| `143_saas_soc2_compliance_audit_report` | PASS | 2 | 595.3x841.9 | 8015 | 75035 B, 2p, 595.3x841.9pt, 89 vec, SSIM=0.9818, text=100.0%, 8.02ms vs 1090ms Chrome |
| `144_logistics_ocean_bill_of_lading` | PASS | 1 | 595.3x841.9 | 6300 | 53786 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9699, text=100.0%, 6.30ms vs 1140ms Chrome |
| `145_university_official_academic_transcript` | PASS | 1 | 595.3x841.9 | 6787 | 79473 B, 1p, 595.3x841.9pt, 77 vec, SSIM=0.9927, text=100.0%, 6.79ms vs 1146ms Chrome |
| `146_multicolumn_financial_fund_prospectus` | PASS | 2 | 595.3x841.9 | 7946 | 70985 B, 2p, 595.3x841.9pt, 60 vec, SSIM=0.9838, text=100.0%, 7.95ms vs 1151ms Chrome |
| `147_software_architecture_diagram_svg_grid_links` | PASS | 1 | 595.3x841.9 | 3878 | 60904 B, 1p, 595.3x841.9pt, 38 vec, SSIM=0.9882, text=100.0%, 3.88ms vs 1156ms Chrome |
| `148_international_customs_commercial_invoice` | PASS | 1 | 595.3x841.9 | 7615 | 52792 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9836, text=100.0%, 7.62ms vs 1186ms Chrome |
| `149_rtl_flexbox_grid_and_table_showcase` | PASS | 1 | 595.3x841.9 | 5507 | 36059 B, 1p, 595.3x841.9pt, 63 vec, SSIM=0.9943, text=98.4%, 5.51ms vs 1064ms Chrome |
| `150_clinical_trial_biostatistics_report` | PASS | 1 | 595.3x841.9 | 4309 | 51661 B, 1p, 595.3x841.9pt, 51 vec, SSIM=0.9901, text=100.0%, 4.31ms vs 1189ms Chrome |
| `151_enterprise_cloud_sla_and_architecture_brief` | PASS | 1 | 595.3x841.9 | 4950 | 51880 B, 1p, 595.3x841.9pt, 58 vec, SSIM=0.9886, text=100.0%, 4.95ms vs 1188ms Chrome |
| `152_comprehensive_pass10_global_enterprise_dossier` | PASS | 2 | 595.3x841.9 | 10036 | 92150 B, 2p, 595.3x841.9pt, 47 vec, SSIM=0.9930, text=97.8%, 10.04ms vs 1160ms Chrome |
| `153_css_supports_progressive_enhancement` | PASS | 1 | 595.3x841.9 | 2784 | 41678 B, 1p, 595.3x841.9pt, 21 vec, SSIM=0.9932, text=100.0%, 2.78ms vs 1624ms Chrome |
| `154_clip_path_circle_polygon_inset_avatars_badges` | PASS | 1 | 595.3x841.9 | 2523 | 32626 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9925, text=100.0%, 2.52ms vs 1038ms Chrome |
| `155_filter_grayscale_opacity_monochrome_print_cards` | PASS | 1 | 595.3x841.9 | 3133 | 37850 B, 1p, 595.3x841.9pt, 33 vec, SSIM=0.9585, text=100.0%, 3.13ms vs 1230ms Chrome |
| `156_encrypted_confidential_payslip_poppler_live` | PASS | 1 | 595.3x841.9 | 5562 | 36737 B, 1p, 595.3x841.9pt, 48 vec, SSIM=0.9885, text=100.0%, 5.56ms vs 956ms Chrome |
| `157_encrypted_medical_record_no_print_no_copy` | PASS | 1 | 595.3x841.9 | 3455 | 34980 B, 1p, 595.3x841.9pt, 29 vec, SSIM=0.9922, text=100.0%, 3.46ms vs 1103ms Chrome |
| `158_eu_multilingual_customs_declaration_cn23` | PASS | 1 | 595.3x841.9 | 8195 | 47114 B, 1p, 595.3x841.9pt, 121 vec, SSIM=0.9928, text=100.0%, 8.20ms vs 1052ms Chrome |
| `159_enterprise_saas_invoice_qr_sepa_transfer_stub` | PASS | 1 | 595.3x841.9 | 5158 | 40961 B, 1p, 595.3x841.9pt, 52 vec, SSIM=0.9805, text=100.0%, 5.16ms vs 1093ms Chrome |
| `160_stock_portfolio_quarterly_statement_svg_charts` | PASS | 1 | 595.3x841.9 | 7030 | 48107 B, 1p, 595.3x841.9pt, 81 vec, SSIM=0.9833, text=100.0%, 7.03ms vs 1207ms Chrome |
| `161_conference_badge_sheet_clip_path_cutlines` | PASS | 1 | 595.3x841.9 | 3532 | 34543 B, 1p, 595.3x841.9pt, 44 vec, SSIM=0.9782, text=100.0%, 3.53ms vs 1018ms Chrome |
| `162_clinical_trial_protocol_cover_and_schedule` | PASS | 2 | 595.3x841.9 | 26729 | 88526 B, 2p, 595.3x841.9pt, 488 vec, SSIM=0.9718, text=100.0%, 26.73ms vs 980ms Chrome |
| `163_museum_exhibition_catalog_grayscale_gallery` | PASS | 1 | 595.3x841.9 | 2727 | 42518 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9732, text=100.0%, 2.73ms vs 1106ms Chrome |
| `164_dense_three_column_financial_footnote_table` | PASS | 1 | 595.3x841.9 | 4802 | 45578 B, 1p, 595.3x841.9pt, 43 vec, SSIM=0.9592, text=100.0%, 4.80ms vs 1154ms Chrome |
| `165_architectural_permit_cover_sheet_landscape` | PASS | 1 | 841.9x595.3 | 4540 | 42211 B, 1p, 841.9x595.3pt, 97 vec, SSIM=0.9839, text=100.0%, 4.54ms vs 897ms Chrome |
| `166_encrypted_board_resolution_minutes` | PASS | 1 | 595.3x841.9 | 4136 | 54950 B, 1p, 595.3x841.9pt, 73 vec, SSIM=0.9947, text=100.0%, 4.14ms vs 1044ms Chrome |
| `167_clip_path_diagonal_hero_marketing_onesheet` | PASS | 1 | 595.3x841.9 | 5119 | 34141 B, 1p, 595.3x841.9pt, 13 vec, SSIM=0.9966, text=100.0%, 5.12ms vs 920ms Chrome |
| `168_supports_grid_fallback_financial_summary` | PASS | 1 | 595.3x841.9 | 3078 | 31177 B, 1p, 595.3x841.9pt, 57 vec, SSIM=0.9935, text=100.0%, 3.08ms vs 1000ms Chrome |
| `169_supply_chain_cold_chain_temperature_log` | PASS | 1 | 595.3x841.9 | 4075 | 34037 B, 1p, 595.3x841.9pt, 43 vec, SSIM=0.9855, text=100.0%, 4.08ms vs 996ms Chrome |
| `170_multipage_software_sbom_license_manifest` | PASS | 2 | 595.3x841.9 | 16111 | 97068 B, 2p, 595.3x841.9pt, 453 vec, SSIM=0.9712, text=100.0%, 16.11ms vs 1025ms Chrome |
| `171_patent_filing_abstract_and_svg_schematic` | PASS | 1 | 595.3x841.9 | 3074 | 44873 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9828, text=100.0%, 3.07ms vs 1645ms Chrome |
| `172_maritime_charter_party_laytime_statement` | PASS | 1 | 595.3x841.9 | 4134 | 40070 B, 1p, 595.3x841.9pt, 56 vec, SSIM=0.9907, text=100.0%, 4.13ms vs 1247ms Chrome |
| `173_renewable_energy_solar_yield_audit_report` | PASS | 1 | 595.3x841.9 | 6337 | 41512 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9878, text=100.0%, 6.34ms vs 1516ms Chrome |
| `174_cybersecurity_penetration_test_executive_brief` | PASS | 1 | 595.3x841.9 | 7335 | 47115 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9938, text=100.0%, 7.33ms vs 1486ms Chrome |
| `175_multilingual_rtl_hebrew_arabic_customs_packing_list` | PASS | 1 | 595.3x841.9 | 5922 | 51322 B, 1p, 595.3x841.9pt, 35 vec, SSIM=0.9939, text=98.7%, 5.92ms vs 1609ms Chrome |
| `176_comprehensive_pass11_enterprise_release_dossier` | PASS | 1 | 595.3x841.9 | 4828 | 51897 B, 1p, 595.3x841.9pt, 27 vec, SSIM=0.9888, text=100.0%, 4.83ms vs 1154ms Chrome |
| `177_facturx_en16931_french_german_b2b_einvoice` | PASS | 1 | 595.3x841.9 | 6589 | 54442 B, 1p, 595.3x841.9pt, 93 vec, SSIM=0.9708, text=100.0%, 6.59ms vs 1045ms Chrome |
| `178_zugferd_extended_german_industrial_einvoice` | PASS | 1 | 595.3x841.9 | 4663 | 45177 B, 1p, 595.3x841.9pt, 70 vec, SSIM=0.9855, text=100.0%, 4.66ms vs 1202ms Chrome |
| `179_facturx_basic_utility_billing_einvoice` | PASS | 1 | 595.3x841.9 | 5312 | 41322 B, 1p, 595.3x841.9pt, 32 vec, SSIM=0.9915, text=100.0%, 5.31ms vs 661ms Chrome |
| `180_box_decoration_break_clone_multipage_callout` | PASS | 2 | 595.3x841.9 | 5368 | 52183 B, 2p, 595.3x841.9pt, 28 vec, SSIM=0.9554, text=100.0%, 5.37ms vs 833ms Chrome |
| `181_text_shadow_poster_cover_typography` | PASS | 1 | 595.3x841.9 | 2255 | 32525 B, 1p, 595.3x841.9pt, 7 vec, SSIM=0.9915, text=100.0%, 2.25ms vs 534ms Chrome |
| `182_css_subgrid_nested_kpi_matrix` | PASS | 1 | 595.3x841.9 | 2990 | 34491 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9951, text=100.0%, 2.99ms vs 517ms Chrome |
| `183_position_sticky_section_headers_report` | PASS | 2 | 595.3x841.9 | 8412 | 61922 B, 2p, 595.3x841.9pt, 304 vec, SSIM=0.9904, text=100.0%, 8.41ms vs 752ms Chrome |
| `184_conic_gradient_and_border_image_analytics` | PASS | 1 | 595.3x841.9 | 2399 | 34973 B, 1p, 595.3x841.9pt, 81 vec, SSIM=0.9860, text=100.0%, 2.40ms vs 567ms Chrome |
| `185_whitespace_break_spaces_code_diff_sheet` | PASS | 1 | 595.3x841.9 | 1601 | 25373 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9900, text=100.0%, 1.60ms vs 542ms Chrome |
| `186_saas_annual_subscription_renewal_quote` | PASS | 1 | 595.3x841.9 | 3503 | 41353 B, 1p, 595.3x841.9pt, 50 vec, SSIM=0.9809, text=100.0%, 3.50ms vs 599ms Chrome |
| `187_multipage_audit_compliance_matrix` | PASS | 2 | 595.3x841.9 | 11547 | 82268 B, 2p, 595.3x841.9pt, 328 vec, SSIM=0.9825, text=100.0%, 11.55ms vs 613ms Chrome |
| `188_clinical_lab_hematology_chart` | PASS | 1 | 595.3x841.9 | 6625 | 54736 B, 1p, 595.3x841.9pt, 153 vec, SSIM=0.9898, text=100.0%, 6.62ms vs 733ms Chrome |
| `189_freight_commercial_invoice_and_packing_list` | PASS | 2 | 595.3x841.9 | 12537 | 67258 B, 2p, 595.3x841.9pt, 287 vec, SSIM=0.9849, text=100.0%, 12.54ms vs 987ms Chrome |
| `190_real_estate_commercial_lease_agreement` | PASS | 2 | 595.3x841.9 | 7924 | 100581 B, 2p, 595.3x841.9pt, 86 vec, SSIM=0.9928, text=100.0%, 7.92ms vs 768ms Chrome |
| `191_academic_ieee_two_column_paper_math_refs` | PASS | 1 | 595.3x841.9 | 8451 | 70815 B, 1p, 595.3x841.9pt, 4 vec, SSIM=0.9979, text=100.0%, 8.45ms vs 882ms Chrome |
| `192_restaurant_allergen_matrix_menu` | PASS | 1 | 595.3x841.9 | 6121 | 70294 B, 1p, 595.3x841.9pt, 207 vec, SSIM=0.9752, text=100.0%, 6.12ms vs 786ms Chrome |
| `193_payroll_payslip_plain_standard` | PASS | 1 | 595.3x841.9 | 4552 | 40543 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9866, text=100.0%, 4.55ms vs 777ms Chrome |
| `194_payroll_payslip_password_encrypted` | PASS | 1 | 595.3x841.9 | 8821 | 40927 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9866, text=100.0%, 8.82ms vs 966ms Chrome |
| `195_museum_gallery_floorplan_svg` | PASS | 1 | 595.3x841.9 | 2264 | 33468 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9863, text=97.0%, 2.26ms vs 1087ms Chrome |
| `196_dark_mode_telemetry_observability_report` | PASS | 1 | 595.3x841.9 | 3338 | 37836 B, 1p, 595.3x841.9pt, 48 vec, SSIM=0.9785, text=100.0%, 3.34ms vs 759ms Chrome |
| `197_airline_boarding_pass_pair_cutlines` | PASS | 1 | 595.3x841.9 | 6532 | 46926 B, 1p, 595.3x841.9pt, 123 vec, SSIM=0.9911, text=100.0%, 6.53ms vs 1304ms Chrome |
| `198_insurance_commercial_policy_schedule` | PASS | 2 | 595.3x841.9 | 12200 | 63485 B, 2p, 595.3x841.9pt, 269 vec, SSIM=0.9781, text=100.0%, 12.20ms vs 814ms Chrome |
| `199_pharma_cold_chain_temperature_excursion_log` | PASS | 1 | 595.3x841.9 | 2576 | 41529 B, 1p, 595.3x841.9pt, 43 vec, SSIM=0.9873, text=100.0%, 2.58ms vs 1843ms Chrome |
| `200_construction_boq_cost_estimate_multipage` | PASS | 2 | 595.3x841.9 | 22153 | 100156 B, 2p, 595.3x841.9pt, 614 vec, SSIM=0.9616, text=100.0%, 22.15ms vs 1046ms Chrome |
| `201_eu_energy_efficiency_building_certificate` | PASS | 1 | 595.3x841.9 | 3608 | 40896 B, 1p, 595.3x841.9pt, 31 vec, SSIM=0.9906, text=100.0%, 3.61ms vs 776ms Chrome |
| `202_comprehensive_pass12_facturx_subgrid_print_showcase` | PASS | 1 | 595.3x841.9 | 5167 | 52975 B, 1p, 595.3x841.9pt, 39 vec, SSIM=0.9881, text=100.0%, 5.17ms vs 952ms Chrome |
| `203_multicolumn_2col_magazine_editorial_rule_banner` | PASS | 1 | 595.3x841.9 | 5556 | 57889 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9841, text=100.0%, 5.56ms vs 1178ms Chrome |
| `204_multicolumn_3col_newspaper_broadsheet_double_rule` | PASS | 1 | 595.3x841.9 | 6434 | 60969 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9893, text=100.0%, 6.43ms vs 1130ms Chrome |
| `205_multicolumn_pharma_patient_leaflet_3col` | PASS | 1 | 595.3x841.9 | 5011 | 50573 B, 1p, 595.3x841.9pt, 68 vec, SSIM=0.9619, text=100.0%, 5.01ms vs 1241ms Chrome |
| `206_multicolumn_legal_contract_terms_avoid_column` | PASS | 1 | 595.3x841.9 | 6776 | 71203 B, 1p, 595.3x841.9pt, 13 vec, SSIM=0.9917, text=100.0%, 6.78ms vs 1309ms Chrome |
| `207_multicolumn_quarterly_investor_letter` | PASS | 1 | 595.3x841.9 | 3612 | 43178 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9601, text=100.0%, 3.61ms vs 890ms Chrome |
| `208_multicolumn_academic_journal_column_width` | PASS | 1 | 595.3x841.9 | 3412 | 71541 B, 1p, 595.3x841.9pt, 7 vec, SSIM=0.9917, text=100.0%, 3.41ms vs 894ms Chrome |
| `209_facturx_minimum_einvoice_preflight_pdfa3b` | PASS | 1 | 595.3x841.9 | 3379 | 39410 B, 1p, 595.3x841.9pt, 48 vec, SSIM=0.9964, text=100.0%, 3.38ms vs 657ms Chrome |
| `210_facturx_basic_einvoice_preflight_pdfa3b` | PASS | 1 | 595.3x841.9 | 9241 | 47104 B, 1p, 595.3x841.9pt, 134 vec, SSIM=0.9926, text=100.0%, 9.24ms vs 1990ms Chrome |
| `211_facturx_en16931_einvoice_preflight_pdfa3b` | PASS | 1 | 595.3x841.9 | 4853 | 46314 B, 1p, 595.3x841.9pt, 99 vec, SSIM=0.9916, text=100.0%, 4.85ms vs 7591ms Chrome |
| `212_facturx_extended_einvoice_preflight_pdfa3b` | PASS | 1 | 595.3x841.9 | 3047 | 47793 B, 1p, 595.3x841.9pt, 95 vec, SSIM=0.9932, text=100.0%, 3.05ms vs 545ms Chrome |
| `213_architectural_spec_sheet_elevation_svg` | PASS | 1 | 595.3x841.9 | 4894 | 46425 B, 1p, 595.3x841.9pt, 111 vec, SSIM=0.9790, text=100.0%, 4.89ms vs 1094ms Chrome |
| `214_technical_api_reference_book_multipage` | PASS | 2 | 595.3x841.9 | 5498 | 77101 B, 2p, 595.3x841.9pt, 113 vec, SSIM=0.9913, text=100.0%, 5.50ms vs 1199ms Chrome |
| `215_multilingual_eu_shipping_manifest_barcodes` | PASS | 1 | 595.3x841.9 | 5921 | 55960 B, 1p, 595.3x841.9pt, 144 vec, SSIM=0.9965, text=100.0%, 5.92ms vs 1373ms Chrome |
| `216_svg_gantt_project_timeline_roadmap` | PASS | 1 | 595.3x841.9 | 4117 | 42780 B, 1p, 595.3x841.9pt, 120 vec, SSIM=0.9819, text=100.0%, 4.12ms vs 902ms Chrome |
| `217_financial_balance_sheet_footnote_annotations` | PASS | 1 | 595.3x841.9 | 6291 | 67146 B, 1p, 595.3x841.9pt, 144 vec, SSIM=0.9829, text=100.0%, 6.29ms vs 863ms Chrome |
| `218_markdown_rendered_engineering_rfc_report` | PASS | 1 | 595.3x841.9 | 9134 | 59321 B, 1p, 595.3x841.9pt, 70 vec, SSIM=0.9870, text=100.0%, 9.13ms vs 895ms Chrome |
| `219_clinical_trial_protocol_summary_3col` | PASS | 1 | 595.3x841.9 | 6706 | 51947 B, 1p, 595.3x841.9pt, 117 vec, SSIM=0.9834, text=100.0%, 6.71ms vs 3648ms Chrome |
| `220_supply_chain_bill_of_lading_landscape` | PASS | 1 | 841.9x595.3 | 15785 | 41718 B, 1p, 841.9x595.3pt, 129 vec, SSIM=0.9976, text=100.0%, 15.79ms vs 582ms Chrome |
| `221_cybersecurity_soc2_audit_attestation_pdfa3` | PASS | 1 | 595.3x841.9 | 4802 | 53533 B, 1p, 595.3x841.9pt, 88 vec, SSIM=0.9971, text=100.0%, 4.80ms vs 1017ms Chrome |
| `222_saas_annual_pricing_matrix_encrypted` | PASS | 1 | 595.3x841.9 | 3469 | 40676 B, 1p, 595.3x841.9pt, 75 vec, SSIM=0.9936, text=100.0%, 3.47ms vs 794ms Chrome |
| `223_university_course_catalog_2col_multipage` | PASS | 2 | 595.3x841.9 | 5450 | 58871 B, 2p, 595.3x841.9pt, 32 vec, SSIM=0.9934, text=100.0%, 5.45ms vs 646ms Chrome |
| `224_real_estate_commercial_appraisal_report` | PASS | 1 | 595.3x841.9 | 4303 | 46275 B, 1p, 595.3x841.9pt, 117 vec, SSIM=0.9909, text=100.0%, 4.30ms vs 1071ms Chrome |
| `225_aerospace_maintenance_checklist_acroform` | PASS | 1 | 595.3x841.9 | 5046 | 58633 B, 1p, 595.3x841.9pt, 114 vec, SSIM=0.9542, text=100.0%, 5.05ms vs 1119ms Chrome |
| `226_pass13_comprehensive_pdfa3_multicol_showcase` | PASS | 1 | 595.3x841.9 | 4902 | 57252 B, 1p, 595.3x841.9pt, 84 vec, SSIM=0.9794, text=100.0%, 4.90ms vs 1085ms Chrome |
