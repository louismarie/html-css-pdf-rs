# Parity Scoreboard — html-css-pdf-rs

Upstream target: `Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF)`

**Recorded Corpus Score:** `202/202` (100.0%)

### Live Headless Chromium Oracle Summary

- **Oracle binary:** `google-chrome`
- **Page count parity:** `202/202` (100% match = true)
- **MediaBox parity (±1 pt):** `202/202`
- **Mean visual SSIM (96 DPI rasterized):** `0.9852` (min `0.9451`)
- **Mean `pdftotext` token recall vs Chromium:** `99.80%`
- **Total corpus latency:** Rust `2909.80 ms` vs Chromium `327102.2 ms` (**112.4x faster**)
- **Chromium peak RSS (mean per render):** `211.4 MB`

### Concurrent Gotenberg HTTP Load Benchmark (`html-css-pdf-rs serve`)

- **Endpoint:** `POST /forms/chromium/convert/html` (multipart/form-data A4 B2B invoice)
- **Concurrency:** `200 requests` across `8 threads` (`200/200` validated PDF 1.7 streams)
- **Throughput:** `488.5 PDFs/sec` (total `409.4 ms`)
- **Latency:** p50 `13.77 ms` · mean `15.14 ms` · p95 `29.06 ms` · p99 `34.27 ms`
- **Output size / Server peak RSS:** `34474 bytes` · `16.3 MB` peak RSS

| Case | Status | Pages | MediaBox (pt) | Time (us) | Detail |
|---|---|---:|---|---:|---|
| `01_a4_invoice_table` | PASS | 1 | 595.3x841.9 | 14474 | 35434 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9984, text=100.0%, 14.47ms vs 864ms Chrome |
| `02_multipage_break` | PASS | 3 | 595.3x841.9 | 1065 | 18715 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9999, text=100.0%, 1.06ms vs 1025ms Chrome |
| `03_us_letter_report` | PASS | 1 | 612.0x792.0 | 13302 | 41344 B, 1p, 612.0x792.0pt, 2 vec, SSIM=0.9961, text=100.0%, 13.30ms vs 889ms Chrome |
| `04_a4_landscape_schedule` | PASS | 1 | 841.9x595.3 | 3456 | 31896 B, 1p, 841.9x595.3pt, 122 vec, SSIM=0.9993, text=100.0%, 3.46ms vs 886ms Chrome |
| `05_purchase_order_60rows_thead` | PASS | 2 | 595.3x841.9 | 33301 | 109106 B, 2p, 595.3x841.9pt, 1000 vec, SSIM=0.9952, text=100.0%, 33.30ms vs 869ms Chrome |
| `06_break_inside_avoid_cards` | PASS | 2 | 595.3x841.9 | 5486 | 43951 B, 2p, 595.3x841.9pt, 24 vec, SSIM=0.9759, text=100.0%, 5.49ms vs 804ms Chrome |
| `07_flexbox_header_footer` | PASS | 1 | 595.3x841.9 | 3262 | 24599 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9986, text=100.0%, 3.26ms vs 831ms Chrome |
| `08_css_custom_properties_vars` | PASS | 1 | 595.3x841.9 | 846 | 19281 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9997, text=100.0%, 0.85ms vs 1122ms Chrome |
| `09_utf8_european_accents_currency` | PASS | 1 | 595.3x841.9 | 7936 | 30312 B, 1p, 595.3x841.9pt, 37 vec, SSIM=0.9986, text=100.0%, 7.94ms vs 843ms Chrome |
| `10_nested_borders_padding_colors` | PASS | 1 | 595.3x841.9 | 1751 | 23285 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9857, text=100.0%, 1.75ms vs 787ms Chrome |
| `11_colspan_financial_table` | PASS | 1 | 595.3x841.9 | 2930 | 30607 B, 1p, 595.3x841.9pt, 120 vec, SSIM=0.9997, text=100.0%, 2.93ms vs 736ms Chrome |
| `12_malformed_html_resilience` | PASS | 1 | 595.3x841.9 | 13883 | 26489 B, 1p, 595.3x841.9pt, 16 vec, SSIM=0.9882, text=100.0%, 13.88ms vs 768ms Chrome |
| `13_typography_lists_monospace` | PASS | 1 | 595.3x841.9 | 12855 | 40111 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9869, text=100.0%, 12.86ms vs 735ms Chrome |
| `14_cascade_specificity_important` | PASS | 1 | 595.3x841.9 | 2362 | 26839 B, 1p, 595.3x841.9pt, 62 vec, SSIM=0.9996, text=100.0%, 2.36ms vs 828ms Chrome |
| `15_at_page_margin_boxes_counters` | PASS | 2 | 595.3x841.9 | 1425 | 29270 B, 2p, 595.3x841.9pt, 10 vec, SSIM=0.9995, text=100.0%, 1.43ms vs 752ms Chrome |
| `16_stress_20page_invoice_batch` | PASS | 20 | 595.3x841.9 | 45806 | 192444 B, 20p, 595.3x841.9pt, 2020 vec, SSIM=0.9996, text=100.0%, 45.81ms vs 947ms Chrome |
| `17_invoice_png_logo_and_svg_chart` | PASS | 1 | 595.3x841.9 | 5995 | 40806 B, 1p, 595.3x841.9pt, 125 vec, SSIM=0.9908, text=100.0%, 6.00ms vs 940ms Chrome |
| `18_jpeg_photo_catalog` | PASS | 1 | 595.3x841.9 | 3422 | 44401 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9862, text=100.0%, 3.42ms vs 899ms Chrome |
| `19_css_grid_kpi_dashboard` | PASS | 1 | 595.3x841.9 | 13977 | 42634 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9912, text=100.0%, 13.98ms vs 1035ms Chrome |
| `20_position_absolute_stamp_and_page_counters` | PASS | 2 | 595.3x841.9 | 8026 | 54905 B, 2p, 595.3x841.9pt, 13 vec, SSIM=0.9944, text=100.0%, 8.03ms vs 1276ms Chrome |
| `21_unicode_multilingual_ttf` | PASS | 1 | 595.3x841.9 | 17319 | 48580 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9952, text=100.0%, 17.32ms vs 1095ms Chrome |
| `22_multipage_100row_ledger_thead_tfoot` | PASS | 3 | 595.3x841.9 | 72143 | 194335 B, 3p, 595.3x841.9pt, 2120 vec, SSIM=0.9954, text=100.0%, 72.14ms vs 1422ms Chrome |
| `23_links_and_metadata` | PASS | 1 | 595.3x841.9 | 5578 | 36396 B, 1p, 595.3x841.9pt, 91 vec, SSIM=0.9887, text=100.0%, 5.58ms vs 1153ms Chrome |
| `24_embedded_xml_attachment` | PASS | 1 | 595.3x841.9 | 9879 | 42813 B, 1p, 595.3x841.9pt, 70 vec, SSIM=0.9971, text=100.0%, 9.88ms vs 1308ms Chrome |
| `25_at_font_face` | PASS | 1 | 595.3x841.9 | 6556 | 51960 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9896, text=100.0%, 6.56ms vs 1243ms Chrome |
| `26_facturx_pdfa3_invoice` | PASS | 1 | 595.3x841.9 | 13806 | 60301 B, 1p, 595.3x841.9pt, 201 vec, SSIM=0.9901, text=100.0%, 13.81ms vs 1126ms Chrome |
| `27_position_fixed_running_header_footer` | PASS | 4 | 595.3x841.9 | 14023 | 57600 B, 4p, 595.3x841.9pt, 20 vec, SSIM=0.9823, text=100.0%, 14.02ms vs 1296ms Chrome |
| `28_table_rowspan_colspan_statement` | PASS | 1 | 595.3x841.9 | 5395 | 40068 B, 1p, 595.3x841.9pt, 173 vec, SSIM=0.9976, text=100.0%, 5.39ms vs 1173ms Chrome |
| `29_rotated_watermark_and_opacity` | PASS | 1 | 595.3x841.9 | 3458 | 32434 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9966, text=97.0%, 3.46ms vs 1222ms Chrome |
| `30_gradients_and_box_shadows` | PASS | 1 | 595.3x841.9 | 4896 | 43325 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9936, text=100.0%, 4.90ms vs 1325ms Chrome |
| `31_overflow_hidden_clipping` | PASS | 1 | 595.3x841.9 | 3510 | 30045 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9937, text=100.0%, 3.51ms vs 1123ms Chrome |
| `32_svg_complex_charts_and_paths` | PASS | 1 | 595.3x841.9 | 2371 | 29045 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9892, text=100.0%, 2.37ms vs 1204ms Chrome |
| `33_toc_internal_anchor_links` | PASS | 3 | 595.3x841.9 | 2788 | 30959 B, 3p, 595.3x841.9pt, 11 vec, SSIM=0.9987, text=100.0%, 2.79ms vs 1080ms Chrome |
| `34_complex_nested_flexbox_invoice` | PASS | 1 | 595.3x841.9 | 14204 | 51382 B, 1p, 595.3x841.9pt, 136 vec, SSIM=0.9828, text=100.0%, 14.20ms vs 1151ms Chrome |
| `35_stress_50page_catalog` | PASS | 50 | 595.3x841.9 | 440824 | 971299 B, 50p, 595.3x841.9pt, 10650 vec, SSIM=0.9922, text=100.0%, 440.82ms vs 2430ms Chrome |
| `36_media_print_vs_screen` | PASS | 1 | 595.3x841.9 | 10794 | 42432 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9978, text=100.0%, 10.79ms vs 1535ms Chrome |
| `37_dashed_dotted_double_borders` | PASS | 1 | 595.3x841.9 | 5409 | 35704 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9750, text=100.0%, 5.41ms vs 1519ms Chrome |
| `38_text_decoration_transform_spacing` | PASS | 1 | 595.3x841.9 | 11036 | 31030 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9992, text=100.0%, 11.04ms vs 1538ms Chrome |
| `39_whitespace_pre_and_ellipsis` | PASS | 1 | 595.3x841.9 | 5369 | 40629 B, 1p, 595.3x841.9pt, 13 vec, SSIM=0.9970, text=100.0%, 5.37ms vs 1500ms Chrome |
| `40_flexbox_column_and_wrap` | PASS | 1 | 595.3x841.9 | 18250 | 42741 B, 1p, 595.3x841.9pt, 47 vec, SSIM=0.9913, text=100.0%, 18.25ms vs 1758ms Chrome |
| `41_multicolumn_terms_sheet` | PASS | 1 | 595.3x841.9 | 8500 | 42949 B, 1p, 595.3x841.9pt, 2 vec, SSIM=0.9957, text=100.0%, 8.50ms vs 1653ms Chrome |
| `42_css_counters_legal_contract` | PASS | 2 | 595.3x841.9 | 2989 | 37645 B, 2p, 595.3x841.9pt, 1 vec, SSIM=0.9980, text=100.0%, 2.99ms vs 1595ms Chrome |
| `43_background_image_certificate` | PASS | 1 | 595.3x841.9 | 2561 | 32274 B, 1p, 595.3x841.9pt, 3 vec, SSIM=0.9869, text=100.0%, 2.56ms vs 2358ms Chrome |
| `44_separate_border_spacing_table` | PASS | 1 | 595.3x841.9 | 21536 | 48619 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9852, text=100.0%, 21.54ms vs 2368ms Chrome |
| `45_dense_b2b_french_quote` | PASS | 2 | 595.3x841.9 | 26388 | 83596 B, 2p, 595.3x841.9pt, 262 vec, SSIM=0.9858, text=100.0%, 26.39ms vs 2365ms Chrome |
| `46_medical_lab_report` | PASS | 1 | 595.3x841.9 | 30225 | 66262 B, 1p, 595.3x841.9pt, 247 vec, SSIM=0.9524, text=100.0%, 30.23ms vs 15266ms Chrome |
| `47_logistics_packing_manifest` | PASS | 2 | 841.9x595.3 | 52499 | 151650 B, 2p, 841.9x595.3pt, 1403 vec, SSIM=0.9957, text=100.0%, 52.50ms vs 1567ms Chrome |
| `48_bookmarks_technical_manual` | PASS | 6 | 595.3x841.9 | 38278 | 67227 B, 6p, 595.3x841.9pt, 32 vec, SSIM=0.9912, text=100.0%, 38.28ms vs 1766ms Chrome |
| `49_paginated_pos_rel_abs` | PASS | 2 | 595.3x841.9 | 5974 | 41546 B, 2p, 595.3x841.9pt, 38 vec, SSIM=0.9788, text=100.0%, 5.97ms vs 1166ms Chrome |
| `50_calc_nth_child_zebra_iban_wrap` | PASS | 1 | 595.3x841.9 | 14836 | 60148 B, 1p, 595.3x841.9pt, 178 vec, SSIM=0.9731, text=100.0%, 14.84ms vs 3903ms Chrome |
| `51_adversarial_resilience_corrupt_img_and_selectors` | PASS | 1 | 595.3x841.9 | 4297 | 29227 B, 1p, 595.3x841.9pt, 9 vec, SSIM=0.9856, text=96.8%, 4.30ms vs 1207ms Chrome |
| `52_multipage_saas_invoice_thead_tfoot_qr_page_counters` | PASS | 3 | 595.3x841.9 | 86133 | 180458 B, 3p, 595.3x841.9pt, 1153 vec, SSIM=0.9522, text=100.0%, 86.13ms vs 1852ms Chrome |
| `53_financial_quarterly_report_svg_bar_line_donut` | PASS | 1 | 595.3x841.9 | 8127 | 52306 B, 1p, 595.3x841.9pt, 35 vec, SSIM=0.9865, text=100.0%, 8.13ms vs 1485ms Chrome |
| `54_thermal_shipping_label_4x6_code128_barcode` | PASS | 1 | 288.0x432.0 | 7280 | 53840 B, 1p, 288.0x432.0pt, 122 vec, SSIM=0.9730, text=100.0%, 7.28ms vs 1277ms Chrome |
| `55_float_letterhead_and_clear_both_receipt` | PASS | 1 | 595.3x841.9 | 10985 | 39870 B, 1p, 595.3x841.9pt, 50 vec, SSIM=0.9890, text=100.0%, 10.98ms vs 1155ms Chrome |
| `56_named_landscape_appendix_first_cover_break_after_avoid` | PASS | 3 | 595.3x841.9 | 27606 | 74903 B, 3p, 595.3x841.9pt, 170 vec, SSIM=0.9912, text=100.0%, 27.61ms vs 1358ms Chrome |
| `57_unicode_currency_european_typography_stress` | PASS | 1 | 595.3x841.9 | 17321 | 75327 B, 1p, 595.3x841.9pt, 105 vec, SSIM=0.9832, text=100.0%, 17.32ms vs 1390ms Chrome |
| `58_at_page_left_right_book_spread_margins` | PASS | 3 | 595.3x841.9 | 14496 | 32159 B, 3p, 595.3x841.9pt, 0 vec, SSIM=0.9981, text=100.0%, 14.50ms vs 1209ms Chrome |
| `59_svg_nested_transforms_and_rotated_axis_charts` | PASS | 1 | 595.3x841.9 | 2376 | 28440 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9852, text=100.0%, 2.38ms vs 1144ms Chrome |
| `60_boarding_pass_and_event_ticket_cutlines` | PASS | 1 | 595.3x419.5 | 19892 | 43380 B, 1p, 595.3x419.5pt, 112 vec, SSIM=0.9788, text=100.0%, 19.89ms vs 2175ms Chrome |
| `61_float_three_column_magazine_and_callout_wrap` | PASS | 1 | 595.3x841.9 | 6777 | 43874 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9872, text=100.0%, 6.78ms vs 1296ms Chrome |
| `62_hr_employment_offer_letter_margin_boxes` | PASS | 2 | 612.0x792.0 | 6777 | 51135 B, 2p, 612.0x792.0pt, 57 vec, SSIM=0.9964, text=100.0%, 6.78ms vs 6614ms Chrome |
| `63_bank_monthly_statement_repeating_thead_tfoot` | PASS | 4 | 595.3x841.9 | 91974 | 191452 B, 4p, 595.3x841.9pt, 1325 vec, SSIM=0.9645, text=100.0%, 91.97ms vs 5686ms Chrome |
| `64_pharma_batch_certificate_of_analysis_pdfa3` | PASS | 1 | 595.3x841.9 | 11170 | 60137 B, 1p, 595.3x841.9pt, 138 vec, SSIM=0.9901, text=100.0%, 11.17ms vs 1478ms Chrome |
| `65_real_estate_rental_lease_break_after_avoid` | PASS | 3 | 595.3x841.9 | 24452 | 66222 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9796, text=100.0%, 24.45ms vs 1181ms Chrome |
| `66_manufacturing_work_order_svg_diagram_and_bom` | PASS | 1 | 595.3x841.9 | 13196 | 61986 B, 1p, 595.3x841.9pt, 169 vec, SSIM=0.9798, text=100.0%, 13.20ms vs 1228ms Chrome |
| `67_css_vars_tailwind_design_tokens_dashboard` | PASS | 1 | 595.3x841.9 | 7863 | 46520 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9922, text=100.0%, 7.86ms vs 1182ms Chrome |
| `68_modern_product_catalog_shadows_object_fit_zindex` | PASS | 1 | 595.3x841.9 | 7951 | 54953 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9884, text=100.0%, 7.95ms vs 1322ms Chrome |
| `69_interactive_handbook_links_toc_outlines_metadata` | PASS | 3 | 595.3x841.9 | 3343 | 44515 B, 3p, 595.3x841.9pt, 20 vec, SSIM=0.9975, text=100.0%, 3.34ms vs 974ms Chrome |
| `70_at_font_face_data_uri_embedded_ttf` | PASS | 1 | 595.3x841.9 | 12945 | 40964 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9888, text=100.0%, 12.95ms vs 1695ms Chrome |
| `71_multipage_saas_billing_statement_vars_and_links` | PASS | 3 | 595.3x841.9 | 45207 | 144385 B, 3p, 595.3x841.9pt, 903 vec, SSIM=0.9480, text=100.0%, 45.21ms vs 1873ms Chrome |
| `72_executive_resume_cv_two_column_grid` | PASS | 1 | 595.3x841.9 | 5454 | 44038 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9865, text=100.0%, 5.45ms vs 2037ms Chrome |
| `73_legal_sla_contract_multipage_counters_anchors` | PASS | 3 | 595.3x841.9 | 13579 | 89457 B, 3p, 595.3x841.9pt, 98 vec, SSIM=0.9606, text=100.0%, 13.58ms vs 1500ms Chrome |
| `74_multi_chart_board_deck_landscape` | PASS | 3 | 841.9x595.3 | 7142 | 70634 B, 3p, 841.9x595.3pt, 80 vec, SSIM=0.9922, text=100.0%, 7.14ms vs 1639ms Chrome |
| `75_whitespace_nowrap_pre_line_code_changelog` | PASS | 1 | 595.3x841.9 | 9213 | 46282 B, 1p, 595.3x841.9pt, 46 vec, SSIM=0.9750, text=100.0%, 9.21ms vs 1672ms Chrome |
| `76_z_index_stacking_layers_and_inset_shadows` | PASS | 1 | 595.3x841.9 | 10036 | 40706 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9958, text=100.0%, 10.04ms vs 2080ms Chrome |
| `77_aspect_ratio_gallery_and_object_fit_modes` | PASS | 1 | 595.3x841.9 | 3587 | 28256 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9874, text=100.0%, 3.59ms vs 2083ms Chrome |
| `78_insurance_policy_schedule_multipage_tables` | PASS | 2 | 595.3x841.9 | 56837 | 97155 B, 2p, 595.3x841.9pt, 611 vec, SSIM=0.9945, text=100.0%, 56.84ms vs 2344ms Chrome |
| `79_academic_research_paper_two_column_footnotes` | PASS | 1 | 595.3x841.9 | 69027 | 54044 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9687, text=100.0%, 69.03ms vs 1311ms Chrome |
| `80_restaurant_tasting_menu_elegant_serif_borders` | PASS | 1 | 595.3x841.9 | 4861 | 36302 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9861, text=100.0%, 4.86ms vs 1189ms Chrome |
| `81_devops_incident_postmortem_timeline_report` | PASS | 1 | 595.3x841.9 | 5873 | 37709 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9929, text=100.0%, 5.87ms vs 1745ms Chrome |
| `82_quarterly_investor_newsletter_mixed_portrait_landscape` | PASS | 2 | 595.3x841.9 | 27694 | 65673 B, 2p, 595.3x841.9pt, 204 vec, SSIM=0.9914, text=100.0%, 27.69ms vs 1779ms Chrome |
| `83_transform_diagonal_watermark_invoice` | PASS | 2 | 595.3x841.9 | 29681 | 65894 B, 2p, 595.3x841.9pt, 380 vec, SSIM=0.9774, text=100.0%, 29.68ms vs 1908ms Chrome |
| `84_rotated_corner_ribbon_and_callout_badges` | PASS | 1 | 595.3x841.9 | 11187 | 34206 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9954, text=100.0%, 11.19ms vs 1894ms Chrome |
| `85_rotated_table_headers_matrix` | PASS | 1 | 595.3x841.9 | 9743 | 36099 B, 1p, 595.3x841.9pt, 107 vec, SSIM=0.9881, text=91.8%, 9.74ms vs 1993ms Chrome |
| `86_multistop_linear_gradient_hero_report` | PASS | 1 | 595.3x841.9 | 6476 | 35252 B, 1p, 595.3x841.9pt, 7 vec, SSIM=0.9874, text=100.0%, 6.48ms vs 1711ms Chrome |
| `87_radial_gradient_spotlight_cards` | PASS | 1 | 595.3x841.9 | 6918 | 28929 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9895, text=100.0%, 6.92ms vs 1597ms Chrome |
| `88_table_colgroup_and_caption_top_bottom` | PASS | 1 | 595.3x841.9 | 31426 | 52687 B, 1p, 595.3x841.9pt, 175 vec, SSIM=0.9954, text=100.0%, 31.43ms vs 2400ms Chrome |
| `89_scientific_chemistry_sup_sub_formulas` | PASS | 1 | 595.3x841.9 | 21501 | 64102 B, 1p, 595.3x841.9pt, 80 vec, SSIM=0.9493, text=100.0%, 21.50ms vs 2015ms Chrome |
| `90_definition_list_api_spec_sheet` | PASS | 1 | 595.3x841.9 | 18581 | 60600 B, 1p, 595.3x841.9pt, 22 vec, SSIM=0.9636, text=100.0%, 18.58ms vs 2395ms Chrome |
| `91_typography_pricing_strikethrough_spacing` | PASS | 1 | 595.3x841.9 | 11608 | 33608 B, 1p, 595.3x841.9pt, 74 vec, SSIM=0.9970, text=100.0%, 11.61ms vs 2495ms Chrome |
| `92_legal_agreement_full_list_styles` | PASS | 1 | 595.3x841.9 | 2538 | 38517 B, 1p, 595.3x841.9pt, 5 vec, SSIM=0.9876, text=100.0%, 2.54ms vs 1541ms Chrome |
| `93_saas_annual_report_multipage` | PASS | 3 | 595.3x841.9 | 7382 | 62330 B, 3p, 595.3x841.9pt, 85 vec, SSIM=0.9939, text=100.0%, 7.38ms vs 1575ms Chrome |
| `94_clinical_lab_panel_sup_sub_ranges` | PASS | 1 | 595.3x841.9 | 15887 | 40268 B, 1p, 595.3x841.9pt, 93 vec, SSIM=0.9580, text=100.0%, 15.89ms vs 1558ms Chrome |
| `95_airline_boarding_pass_gradient_barcode` | PASS | 1 | 595.3x419.5 | 16133 | 36524 B, 1p, 595.3x419.5pt, 28 vec, SSIM=0.9800, text=96.2%, 16.13ms vs 1943ms Chrome |
| `96_academic_diploma_certificate_radial_seal` | PASS | 1 | 841.9x595.3 | 17961 | 40621 B, 1p, 841.9x595.3pt, 14 vec, SSIM=0.9823, text=100.0%, 17.96ms vs 1678ms Chrome |
| `97_real_estate_property_brochure_grid_gradients` | PASS | 1 | 595.3x841.9 | 10698 | 33834 B, 1p, 595.3x841.9pt, 5 vec, SSIM=0.9903, text=100.0%, 10.70ms vs 1878ms Chrome |
| `98_ecommerce_wholesale_catalog_discounts` | PASS | 1 | 595.3x841.9 | 4256 | 44356 B, 1p, 595.3x841.9pt, 103 vec, SSIM=0.9907, text=99.2%, 4.26ms vs 1958ms Chrome |
| `99_engineering_rfc_spec_dl_lists_sup` | PASS | 2 | 595.3x841.9 | 12915 | 57907 B, 2p, 595.3x841.9pt, 7 vec, SSIM=0.9837, text=100.0%, 12.91ms vs 2596ms Chrome |
| `100_quarterly_tax_filing_colgroup_watermark` | PASS | 2 | 595.3x841.9 | 41865 | 96483 B, 2p, 595.3x841.9pt, 728 vec, SSIM=0.9941, text=99.1%, 41.87ms vs 2160ms Chrome |
| `101_pharmaceutical_dosage_guide_sub_sup_dl` | PASS | 1 | 595.3x841.9 | 14412 | 39464 B, 1p, 595.3x841.9pt, 69 vec, SSIM=0.9779, text=100.0%, 14.41ms vs 2903ms Chrome |
| `102_executive_conference_badge_and_schedule` | PASS | 1 | 595.3x841.9 | 10796 | 42947 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9968, text=100.0%, 10.80ms vs 2262ms Chrome |
| `103_grid_template_areas_executive_dashboard` | PASS | 1 | 595.3x841.9 | 6802 | 40305 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9962, text=100.0%, 6.80ms vs 2184ms Chrome |
| `104_grid_auto_fit_minmax_responsive_cards` | PASS | 1 | 595.3x841.9 | 12822 | 49274 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9974, text=100.0%, 12.82ms vs 2002ms Chrome |
| `105_grid_explicit_row_span_justify_align_self` | PASS | 1 | 595.3x841.9 | 13490 | 47217 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9933, text=100.0%, 13.49ms vs 2050ms Chrome |
| `106_flexbox_order_align_self_priority_board` | PASS | 1 | 595.3x841.9 | 7343 | 40548 B, 1p, 595.3x841.9pt, 31 vec, SSIM=0.9714, text=100.0%, 7.34ms vs 1811ms Chrome |
| `107_printable_w9_tax_form_controls` | PASS | 1 | 595.3x841.9 | 21159 | 49733 B, 1p, 595.3x841.9pt, 46 vec, SSIM=0.9713, text=100.0%, 21.16ms vs 1224ms Chrome |
| `108_medical_patient_intake_form_and_progress` | PASS | 1 | 595.3x841.9 | 6098 | 50398 B, 1p, 595.3x841.9pt, 52 vec, SSIM=0.9705, text=100.0%, 6.10ms vs 1311ms Chrome |
| `109_hr_onboarding_checklist_form_controls` | PASS | 1 | 595.3x841.9 | 15248 | 44859 B, 1p, 595.3x841.9pt, 44 vec, SSIM=0.9760, text=100.0%, 15.25ms vs 1338ms Chrome |
| `110_svg_defs_symbol_use_icon_dashboard` | PASS | 1 | 595.3x841.9 | 3404 | 52538 B, 1p, 595.3x841.9pt, 40 vec, SSIM=0.9775, text=100.0%, 3.40ms vs 1306ms Chrome |
| `111_svg_clippath_masked_chart_and_dashoffset` | PASS | 1 | 595.3x841.9 | 2874 | 41711 B, 1p, 595.3x841.9pt, 40 vec, SSIM=0.9894, text=100.0%, 2.87ms vs 1181ms Chrome |
| `112_css_background_size_position_repeat_hero` | PASS | 1 | 595.3x841.9 | 5791 | 53008 B, 1p, 595.3x841.9pt, 144 vec, SSIM=0.9652, text=100.0%, 5.79ms vs 1198ms Chrome |
| `113_css_outline_offset_callout_and_focus_cards` | PASS | 1 | 595.3x841.9 | 4920 | 46653 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9768, text=100.0%, 4.92ms vs 1423ms Chrome |
| `114_restaurant_tasting_menu_grid_and_ornaments` | PASS | 1 | 595.3x841.9 | 34838 | 48533 B, 1p, 595.3x841.9pt, 21 vec, SSIM=0.9821, text=100.0%, 34.84ms vs 1203ms Chrome |
| `115_event_ticket_qr_perforation_and_stub` | PASS | 1 | 595.3x841.9 | 18213 | 40425 B, 1p, 595.3x841.9pt, 25 vec, SSIM=0.9789, text=100.0%, 18.21ms vs 1399ms Chrome |
| `116_saas_enterprise_contract_signature_boxes` | PASS | 2 | 595.3x841.9 | 20944 | 73000 B, 2p, 595.3x841.9pt, 42 vec, SSIM=0.9661, text=100.0%, 20.94ms vs 1344ms Chrome |
| `117_multipage_inventory_packing_manifest` | PASS | 2 | 595.3x841.9 | 61503 | 153000 B, 2p, 595.3x841.9pt, 752 vec, SSIM=0.9787, text=100.0%, 61.50ms vs 1162ms Chrome |
| `118_magazine_editorial_spread_grid_areas` | PASS | 1 | 595.3x841.9 | 21767 | 72405 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9889, text=99.1%, 21.77ms vs 22191ms Chrome |
| `119_software_release_scorecard_svg_rings_and_meters` | PASS | 1 | 595.3x841.9 | 10325 | 38127 B, 1p, 595.3x841.9pt, 31 vec, SSIM=0.9895, text=100.0%, 10.32ms vs 1590ms Chrome |
| `120_corporate_expense_reimbursement_form` | PASS | 1 | 595.3x841.9 | 9500 | 53118 B, 1p, 595.3x841.9pt, 134 vec, SSIM=0.9785, text=100.0%, 9.50ms vs 1302ms Chrome |
| `121_real_estate_property_brochure_bg_and_grid` | PASS | 1 | 595.3x841.9 | 6510 | 41494 B, 1p, 595.3x841.9pt, 48 vec, SSIM=0.9929, text=100.0%, 6.51ms vs 1318ms Chrome |
| `122_comprehensive_pass8_kitchen_sink` | PASS | 2 | 595.3x841.9 | 13495 | 66788 B, 2p, 595.3x841.9pt, 88 vec, SSIM=0.9716, text=100.0%, 13.49ms vs 1707ms Chrome |
| `123_nested_counters_legal_specification` | PASS | 2 | 595.3x841.9 | 16935 | 64260 B, 2p, 595.3x841.9pt, 3 vec, SSIM=0.9873, text=100.0%, 16.93ms vs 1388ms Chrome |
| `124_multicolumn_newsletter_column_span_orphans_widows` | PASS | 1 | 595.3x841.9 | 12985 | 60250 B, 1p, 595.3x841.9pt, 9 vec, SSIM=0.9646, text=99.3%, 12.98ms vs 1457ms Chrome |
| `125_writing_mode_vertical_rl_sidebar_and_table` | PASS | 1 | 595.3x841.9 | 24548 | 44942 B, 1p, 595.3x841.9pt, 203 vec, SSIM=0.9519, text=100.0%, 24.55ms vs 1162ms Chrome |
| `126_interactive_acroform_fillable_tax_onboarding` | PASS | 1 | 595.3x841.9 | 12072 | 53337 B, 1p, 595.3x841.9pt, 48 vec, SSIM=0.9750, text=100.0%, 12.07ms vs 933ms Chrome |
| `127_interactive_acroform_pdfa3_compliance_form` | PASS | 1 | 595.3x841.9 | 6854 | 43416 B, 1p, 595.3x841.9pt, 27 vec, SSIM=0.9793, text=100.0%, 6.85ms vs 1028ms Chrome |
| `128_multicurrency_saas_billing_ledger` | PASS | 2 | 595.3x841.9 | 37541 | 115396 B, 2p, 595.3x841.9pt, 585 vec, SSIM=0.9675, text=100.0%, 37.54ms vs 1272ms Chrome |
| `129_pharma_lab_coa_specifications` | PASS | 1 | 595.3x841.9 | 11868 | 57598 B, 1p, 595.3x841.9pt, 201 vec, SSIM=0.9451, text=100.0%, 11.87ms vs 2526ms Chrome |
| `130_airline_eticket_itinerary_receipt` | PASS | 1 | 595.3x841.9 | 11421 | 47229 B, 1p, 595.3x841.9pt, 65 vec, SSIM=0.9836, text=100.0%, 11.42ms vs 1047ms Chrome |
| `131_engineering_datasheet_electrical_specs` | PASS | 1 | 595.3x841.9 | 14209 | 67321 B, 1p, 595.3x841.9pt, 191 vec, SSIM=0.9797, text=100.0%, 14.21ms vs 989ms Chrome |
| `132_architecture_blueprint_title_block` | PASS | 1 | 841.9x595.3 | 7359 | 35935 B, 1p, 841.9x595.3pt, 115 vec, SSIM=0.9669, text=100.0%, 7.36ms vs 3506ms Chrome |
| `133_dark_mode_executive_pitch_deck` | PASS | 3 | 841.9x595.3 | 13329 | 46649 B, 3p, 841.9x595.3pt, 42 vec, SSIM=0.9922, text=100.0%, 13.33ms vs 991ms Chrome |
| `134_academic_thesis_nested_counters_orphans` | PASS | 2 | 595.3x841.9 | 10741 | 46546 B, 2p, 595.3x841.9pt, 5 vec, SSIM=0.9862, text=100.0%, 10.74ms vs 1294ms Chrome |
| `135_vertical_rl_magazine_feature_spread` | PASS | 1 | 595.3x841.9 | 8744 | 53550 B, 1p, 595.3x841.9pt, 4 vec, SSIM=0.9906, text=100.0%, 8.74ms vs 1066ms Chrome |
| `136_comprehensive_pass9_enterprise_packet` | PASS | 2 | 595.3x841.9 | 13067 | 51635 B, 2p, 595.3x841.9pt, 26 vec, SSIM=0.9912, text=100.0%, 13.07ms vs 1616ms Chrome |
| `137_css_logical_properties_ltr_vs_rtl` | PASS | 1 | 595.3x841.9 | 3567 | 33220 B, 1p, 595.3x841.9pt, 46 vec, SSIM=0.9902, text=100.0%, 3.57ms vs 5161ms Chrome |
| `138_rtl_hebrew_bilingual_invoice` | PASS | 1 | 595.3x841.9 | 3618 | 35445 B, 1p, 595.3x841.9pt, 32 vec, SSIM=0.9881, text=99.0%, 3.62ms vs 652ms Chrome |
| `139_rtl_arabic_bilingual_statement` | PASS | 1 | 595.3x841.9 | 4480 | 57089 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9900, text=95.0%, 4.48ms vs 824ms Chrome |
| `140_rtl_bidi_mixed_inline_technical_notes` | PASS | 1 | 595.3x841.9 | 3679 | 64667 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9866, text=95.3%, 3.68ms vs 2089ms Chrome |
| `141_multiscript_unicode_scientific_report` | PASS | 1 | 595.3x841.9 | 10563 | 88611 B, 1p, 595.3x841.9pt, 49 vec, SSIM=0.9868, text=100.0%, 10.56ms vs 702ms Chrome |
| `142_multifont_fallback_code_and_box_drawing` | PASS | 1 | 595.3x841.9 | 5067 | 47032 B, 1p, 595.3x841.9pt, 5 vec, SSIM=0.9920, text=100.0%, 5.07ms vs 574ms Chrome |
| `143_saas_soc2_compliance_audit_report` | PASS | 2 | 595.3x841.9 | 8594 | 75035 B, 2p, 595.3x841.9pt, 89 vec, SSIM=0.9818, text=100.0%, 8.59ms vs 839ms Chrome |
| `144_logistics_ocean_bill_of_lading` | PASS | 1 | 595.3x841.9 | 7541 | 53786 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9699, text=100.0%, 7.54ms vs 955ms Chrome |
| `145_university_official_academic_transcript` | PASS | 1 | 595.3x841.9 | 9460 | 79473 B, 1p, 595.3x841.9pt, 77 vec, SSIM=0.9927, text=100.0%, 9.46ms vs 948ms Chrome |
| `146_multicolumn_financial_fund_prospectus` | PASS | 2 | 595.3x841.9 | 10605 | 70985 B, 2p, 595.3x841.9pt, 60 vec, SSIM=0.9838, text=100.0%, 10.61ms vs 907ms Chrome |
| `147_software_architecture_diagram_svg_grid_links` | PASS | 1 | 595.3x841.9 | 4184 | 60904 B, 1p, 595.3x841.9pt, 38 vec, SSIM=0.9882, text=100.0%, 4.18ms vs 611ms Chrome |
| `148_international_customs_commercial_invoice` | PASS | 1 | 595.3x841.9 | 5128 | 52792 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9836, text=100.0%, 5.13ms vs 624ms Chrome |
| `149_rtl_flexbox_grid_and_table_showcase` | PASS | 1 | 595.3x841.9 | 3453 | 36059 B, 1p, 595.3x841.9pt, 63 vec, SSIM=0.9943, text=98.4%, 3.45ms vs 618ms Chrome |
| `150_clinical_trial_biostatistics_report` | PASS | 1 | 595.3x841.9 | 4933 | 51661 B, 1p, 595.3x841.9pt, 51 vec, SSIM=0.9901, text=100.0%, 4.93ms vs 1026ms Chrome |
| `151_enterprise_cloud_sla_and_architecture_brief` | PASS | 1 | 595.3x841.9 | 4322 | 51880 B, 1p, 595.3x841.9pt, 58 vec, SSIM=0.9886, text=100.0%, 4.32ms vs 713ms Chrome |
| `152_comprehensive_pass10_global_enterprise_dossier` | PASS | 2 | 595.3x841.9 | 6124 | 92150 B, 2p, 595.3x841.9pt, 47 vec, SSIM=0.9930, text=97.8%, 6.12ms vs 565ms Chrome |
| `153_css_supports_progressive_enhancement` | PASS | 1 | 595.3x841.9 | 15074 | 41678 B, 1p, 595.3x841.9pt, 21 vec, SSIM=0.9932, text=100.0%, 15.07ms vs 1281ms Chrome |
| `154_clip_path_circle_polygon_inset_avatars_badges` | PASS | 1 | 595.3x841.9 | 3403 | 32626 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9925, text=100.0%, 3.40ms vs 1329ms Chrome |
| `155_filter_grayscale_opacity_monochrome_print_cards` | PASS | 1 | 595.3x841.9 | 6093 | 37850 B, 1p, 595.3x841.9pt, 33 vec, SSIM=0.9585, text=100.0%, 6.09ms vs 1666ms Chrome |
| `156_encrypted_confidential_payslip_poppler_live` | PASS | 1 | 595.3x841.9 | 3835 | 36737 B, 1p, 595.3x841.9pt, 48 vec, SSIM=0.9885, text=100.0%, 3.83ms vs 943ms Chrome |
| `157_encrypted_medical_record_no_print_no_copy` | PASS | 1 | 595.3x841.9 | 5722 | 34980 B, 1p, 595.3x841.9pt, 29 vec, SSIM=0.9922, text=100.0%, 5.72ms vs 1055ms Chrome |
| `158_eu_multilingual_customs_declaration_cn23` | PASS | 1 | 595.3x841.9 | 4331 | 47114 B, 1p, 595.3x841.9pt, 121 vec, SSIM=0.9928, text=100.0%, 4.33ms vs 1242ms Chrome |
| `159_enterprise_saas_invoice_qr_sepa_transfer_stub` | PASS | 1 | 595.3x841.9 | 4222 | 40961 B, 1p, 595.3x841.9pt, 52 vec, SSIM=0.9805, text=100.0%, 4.22ms vs 1027ms Chrome |
| `160_stock_portfolio_quarterly_statement_svg_charts` | PASS | 1 | 595.3x841.9 | 5129 | 48107 B, 1p, 595.3x841.9pt, 81 vec, SSIM=0.9833, text=100.0%, 5.13ms vs 853ms Chrome |
| `161_conference_badge_sheet_clip_path_cutlines` | PASS | 1 | 595.3x841.9 | 3528 | 34543 B, 1p, 595.3x841.9pt, 44 vec, SSIM=0.9782, text=100.0%, 3.53ms vs 854ms Chrome |
| `162_clinical_trial_protocol_cover_and_schedule` | PASS | 2 | 595.3x841.9 | 15124 | 88526 B, 2p, 595.3x841.9pt, 488 vec, SSIM=0.9718, text=100.0%, 15.12ms vs 1327ms Chrome |
| `163_museum_exhibition_catalog_grayscale_gallery` | PASS | 1 | 595.3x841.9 | 2759 | 42518 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9732, text=100.0%, 2.76ms vs 989ms Chrome |
| `164_dense_three_column_financial_footnote_table` | PASS | 1 | 595.3x841.9 | 4404 | 45568 B, 1p, 595.3x841.9pt, 43 vec, SSIM=0.9592, text=100.0%, 4.40ms vs 588ms Chrome |
| `165_architectural_permit_cover_sheet_landscape` | PASS | 1 | 841.9x595.3 | 4331 | 42211 B, 1p, 841.9x595.3pt, 97 vec, SSIM=0.9839, text=100.0%, 4.33ms vs 548ms Chrome |
| `166_encrypted_board_resolution_minutes` | PASS | 1 | 595.3x841.9 | 4006 | 54950 B, 1p, 595.3x841.9pt, 73 vec, SSIM=0.9947, text=100.0%, 4.01ms vs 1310ms Chrome |
| `167_clip_path_diagonal_hero_marketing_onesheet` | PASS | 1 | 595.3x841.9 | 2358 | 34141 B, 1p, 595.3x841.9pt, 13 vec, SSIM=0.9966, text=100.0%, 2.36ms vs 815ms Chrome |
| `168_supports_grid_fallback_financial_summary` | PASS | 1 | 595.3x841.9 | 3153 | 31177 B, 1p, 595.3x841.9pt, 57 vec, SSIM=0.9935, text=100.0%, 3.15ms vs 812ms Chrome |
| `169_supply_chain_cold_chain_temperature_log` | PASS | 1 | 595.3x841.9 | 3416 | 34037 B, 1p, 595.3x841.9pt, 43 vec, SSIM=0.9855, text=100.0%, 3.42ms vs 606ms Chrome |
| `170_multipage_software_sbom_license_manifest` | PASS | 2 | 595.3x841.9 | 21724 | 97068 B, 2p, 595.3x841.9pt, 453 vec, SSIM=0.9712, text=100.0%, 21.72ms vs 765ms Chrome |
| `171_patent_filing_abstract_and_svg_schematic` | PASS | 1 | 595.3x841.9 | 2924 | 44873 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9828, text=100.0%, 2.92ms vs 781ms Chrome |
| `172_maritime_charter_party_laytime_statement` | PASS | 1 | 595.3x841.9 | 6572 | 40070 B, 1p, 595.3x841.9pt, 56 vec, SSIM=0.9907, text=100.0%, 6.57ms vs 832ms Chrome |
| `173_renewable_energy_solar_yield_audit_report` | PASS | 1 | 595.3x841.9 | 5996 | 41512 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9878, text=100.0%, 6.00ms vs 738ms Chrome |
| `174_cybersecurity_penetration_test_executive_brief` | PASS | 1 | 595.3x841.9 | 2661 | 47115 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9938, text=100.0%, 2.66ms vs 600ms Chrome |
| `175_multilingual_rtl_hebrew_arabic_customs_packing_list` | PASS | 1 | 595.3x841.9 | 3085 | 51322 B, 1p, 595.3x841.9pt, 35 vec, SSIM=0.9939, text=98.7%, 3.08ms vs 644ms Chrome |
| `176_comprehensive_pass11_enterprise_release_dossier` | PASS | 1 | 595.3x841.9 | 4384 | 51897 B, 1p, 595.3x841.9pt, 27 vec, SSIM=0.9888, text=100.0%, 4.38ms vs 4234ms Chrome |
| `177_facturx_en16931_french_german_b2b_einvoice` | PASS | 1 | 595.3x841.9 | 6311 | 54442 B, 1p, 595.3x841.9pt, 93 vec, SSIM=0.9708, text=100.0%, 6.31ms vs 823ms Chrome |
| `178_zugferd_extended_german_industrial_einvoice` | PASS | 1 | 595.3x841.9 | 4587 | 45177 B, 1p, 595.3x841.9pt, 70 vec, SSIM=0.9855, text=100.0%, 4.59ms vs 707ms Chrome |
| `179_facturx_basic_utility_billing_einvoice` | PASS | 1 | 595.3x841.9 | 4706 | 41322 B, 1p, 595.3x841.9pt, 32 vec, SSIM=0.9915, text=100.0%, 4.71ms vs 1090ms Chrome |
| `180_box_decoration_break_clone_multipage_callout` | PASS | 2 | 595.3x841.9 | 6301 | 52183 B, 2p, 595.3x841.9pt, 28 vec, SSIM=0.9554, text=100.0%, 6.30ms vs 1494ms Chrome |
| `181_text_shadow_poster_cover_typography` | PASS | 1 | 595.3x841.9 | 2413 | 32525 B, 1p, 595.3x841.9pt, 7 vec, SSIM=0.9915, text=100.0%, 2.41ms vs 1001ms Chrome |
| `182_css_subgrid_nested_kpi_matrix` | PASS | 1 | 595.3x841.9 | 3211 | 34491 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9951, text=100.0%, 3.21ms vs 3741ms Chrome |
| `183_position_sticky_section_headers_report` | PASS | 2 | 595.3x841.9 | 12949 | 61922 B, 2p, 595.3x841.9pt, 304 vec, SSIM=0.9904, text=100.0%, 12.95ms vs 10335ms Chrome |
| `184_conic_gradient_and_border_image_analytics` | PASS | 1 | 595.3x841.9 | 2697 | 34973 B, 1p, 595.3x841.9pt, 81 vec, SSIM=0.9860, text=100.0%, 2.70ms vs 729ms Chrome |
| `185_whitespace_break_spaces_code_diff_sheet` | PASS | 1 | 595.3x841.9 | 1362 | 25373 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9900, text=100.0%, 1.36ms vs 535ms Chrome |
| `186_saas_annual_subscription_renewal_quote` | PASS | 1 | 595.3x841.9 | 5004 | 41353 B, 1p, 595.3x841.9pt, 50 vec, SSIM=0.9809, text=100.0%, 5.00ms vs 869ms Chrome |
| `187_multipage_audit_compliance_matrix` | PASS | 2 | 595.3x841.9 | 15997 | 82268 B, 2p, 595.3x841.9pt, 328 vec, SSIM=0.9825, text=100.0%, 16.00ms vs 1007ms Chrome |
| `188_clinical_lab_hematology_chart` | PASS | 1 | 595.3x841.9 | 6769 | 54736 B, 1p, 595.3x841.9pt, 153 vec, SSIM=0.9898, text=100.0%, 6.77ms vs 869ms Chrome |
| `189_freight_commercial_invoice_and_packing_list` | PASS | 2 | 595.3x841.9 | 12277 | 67258 B, 2p, 595.3x841.9pt, 287 vec, SSIM=0.9849, text=100.0%, 12.28ms vs 1245ms Chrome |
| `190_real_estate_commercial_lease_agreement` | PASS | 2 | 595.3x841.9 | 8284 | 100581 B, 2p, 595.3x841.9pt, 86 vec, SSIM=0.9928, text=100.0%, 8.28ms vs 557ms Chrome |
| `191_academic_ieee_two_column_paper_math_refs` | PASS | 1 | 595.3x841.9 | 4965 | 70815 B, 1p, 595.3x841.9pt, 4 vec, SSIM=0.9979, text=100.0%, 4.96ms vs 2210ms Chrome |
| `192_restaurant_allergen_matrix_menu` | PASS | 1 | 595.3x841.9 | 4267 | 70294 B, 1p, 595.3x841.9pt, 207 vec, SSIM=0.9752, text=100.0%, 4.27ms vs 701ms Chrome |
| `193_payroll_payslip_plain_standard` | PASS | 1 | 595.3x841.9 | 4448 | 40543 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9866, text=100.0%, 4.45ms vs 584ms Chrome |
| `194_payroll_payslip_password_encrypted` | PASS | 1 | 595.3x841.9 | 3704 | 40927 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9866, text=100.0%, 3.70ms vs 564ms Chrome |
| `195_museum_gallery_floorplan_svg` | PASS | 1 | 595.3x841.9 | 2351 | 33468 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9863, text=97.0%, 2.35ms vs 775ms Chrome |
| `196_dark_mode_telemetry_observability_report` | PASS | 1 | 595.3x841.9 | 3437 | 37836 B, 1p, 595.3x841.9pt, 48 vec, SSIM=0.9785, text=100.0%, 3.44ms vs 705ms Chrome |
| `197_airline_boarding_pass_pair_cutlines` | PASS | 1 | 595.3x841.9 | 6362 | 46926 B, 1p, 595.3x841.9pt, 123 vec, SSIM=0.9911, text=100.0%, 6.36ms vs 646ms Chrome |
| `198_insurance_commercial_policy_schedule` | PASS | 2 | 595.3x841.9 | 10963 | 63485 B, 2p, 595.3x841.9pt, 269 vec, SSIM=0.9781, text=100.0%, 10.96ms vs 731ms Chrome |
| `199_pharma_cold_chain_temperature_excursion_log` | PASS | 1 | 595.3x841.9 | 4597 | 41529 B, 1p, 595.3x841.9pt, 43 vec, SSIM=0.9873, text=100.0%, 4.60ms vs 720ms Chrome |
| `200_construction_boq_cost_estimate_multipage` | PASS | 2 | 595.3x841.9 | 18494 | 100156 B, 2p, 595.3x841.9pt, 614 vec, SSIM=0.9616, text=100.0%, 18.49ms vs 890ms Chrome |
| `201_eu_energy_efficiency_building_certificate` | PASS | 1 | 595.3x841.9 | 4021 | 40896 B, 1p, 595.3x841.9pt, 31 vec, SSIM=0.9906, text=100.0%, 4.02ms vs 1020ms Chrome |
| `202_comprehensive_pass12_facturx_subgrid_print_showcase` | PASS | 1 | 595.3x841.9 | 4665 | 52975 B, 1p, 595.3x841.9pt, 39 vec, SSIM=0.9881, text=100.0%, 4.67ms vs 731ms Chrome |
