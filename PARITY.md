# Parity Scoreboard — html-css-pdf-rs

Upstream target: `Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF)`

**Recorded Corpus Score:** `82/82` (100.0%)

### Live Headless Chromium Oracle Summary

- **Oracle binary:** `google-chrome`
- **Page count parity:** `82/82` (100% match = true)
- **MediaBox parity (±1 pt):** `82/82`
- **Mean visual SSIM (96 DPI rasterized):** `0.9872` (min `0.9278`)
- **Mean `pdftotext` token recall vs Chromium:** `99.92%`
- **Total corpus latency:** Rust `535.30 ms` vs Chromium `45902.2 ms` (**85.7x faster**)
- **Chromium peak RSS (mean per render):** `210.7 MB`

### Concurrent Gotenberg HTTP Load Benchmark (`html-css-pdf-rs serve`)

- **Endpoint:** `POST /forms/chromium/convert/html` (multipart/form-data A4 B2B invoice)
- **Concurrency:** `200 requests` across `8 threads` (`200/200` validated PDF 1.7 streams)
- **Throughput:** `488.5 PDFs/sec` (total `409.4 ms`)
- **Latency:** p50 `13.77 ms` · mean `15.14 ms` · p95 `29.06 ms` · p99 `34.27 ms`
- **Output size / Server peak RSS:** `34474 bytes` · `16.3 MB` peak RSS

| Case | Status | Pages | MediaBox (pt) | Time (us) | Detail |
|---|---|---:|---|---:|---|
| `01_a4_invoice_table` | PASS | 1 | 595.3x841.9 | 15418 | 35434 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9984, text=100.0%, 15.42ms vs 480ms Chrome |
| `02_multipage_break` | PASS | 3 | 595.3x841.9 | 668 | 18715 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9999, text=100.0%, 0.67ms vs 552ms Chrome |
| `03_us_letter_report` | PASS | 1 | 612.0x792.0 | 9710 | 41344 B, 1p, 612.0x792.0pt, 2 vec, SSIM=0.9961, text=100.0%, 9.71ms vs 775ms Chrome |
| `04_a4_landscape_schedule` | PASS | 1 | 841.9x595.3 | 1908 | 31896 B, 1p, 841.9x595.3pt, 122 vec, SSIM=0.9993, text=100.0%, 1.91ms vs 526ms Chrome |
| `05_purchase_order_60rows_thead` | PASS | 2 | 595.3x841.9 | 10255 | 109106 B, 2p, 595.3x841.9pt, 1000 vec, SSIM=0.9952, text=100.0%, 10.26ms vs 498ms Chrome |
| `06_break_inside_avoid_cards` | PASS | 2 | 595.3x841.9 | 2572 | 43951 B, 2p, 595.3x841.9pt, 24 vec, SSIM=0.9759, text=100.0%, 2.57ms vs 531ms Chrome |
| `07_flexbox_header_footer` | PASS | 1 | 595.3x841.9 | 1589 | 24599 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9986, text=100.0%, 1.59ms vs 561ms Chrome |
| `08_css_custom_properties_vars` | PASS | 1 | 595.3x841.9 | 692 | 19281 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9997, text=100.0%, 0.69ms vs 515ms Chrome |
| `09_utf8_european_accents_currency` | PASS | 1 | 595.3x841.9 | 1637 | 30312 B, 1p, 595.3x841.9pt, 37 vec, SSIM=0.9986, text=100.0%, 1.64ms vs 526ms Chrome |
| `10_nested_borders_padding_colors` | PASS | 1 | 595.3x841.9 | 1056 | 23285 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9857, text=100.0%, 1.06ms vs 562ms Chrome |
| `11_colspan_financial_table` | PASS | 1 | 595.3x841.9 | 3291 | 30607 B, 1p, 595.3x841.9pt, 120 vec, SSIM=0.9997, text=100.0%, 3.29ms vs 677ms Chrome |
| `12_malformed_html_resilience` | PASS | 1 | 595.3x841.9 | 6998 | 26489 B, 1p, 595.3x841.9pt, 16 vec, SSIM=0.9882, text=100.0%, 7.00ms vs 459ms Chrome |
| `13_typography_lists_monospace` | PASS | 1 | 595.3x841.9 | 7910 | 40111 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9667, text=100.0%, 7.91ms vs 505ms Chrome |
| `14_cascade_specificity_important` | PASS | 1 | 595.3x841.9 | 1601 | 26839 B, 1p, 595.3x841.9pt, 62 vec, SSIM=0.9996, text=100.0%, 1.60ms vs 467ms Chrome |
| `15_at_page_margin_boxes_counters` | PASS | 2 | 595.3x841.9 | 1164 | 29270 B, 2p, 595.3x841.9pt, 10 vec, SSIM=0.9995, text=100.0%, 1.16ms vs 464ms Chrome |
| `16_stress_20page_invoice_batch` | PASS | 20 | 595.3x841.9 | 21659 | 192444 B, 20p, 595.3x841.9pt, 2020 vec, SSIM=0.9996, text=100.0%, 21.66ms vs 555ms Chrome |
| `17_invoice_png_logo_and_svg_chart` | PASS | 1 | 595.3x841.9 | 3126 | 40806 B, 1p, 595.3x841.9pt, 125 vec, SSIM=0.9908, text=100.0%, 3.13ms vs 603ms Chrome |
| `18_jpeg_photo_catalog` | PASS | 1 | 595.3x841.9 | 1556 | 44401 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9862, text=100.0%, 1.56ms vs 500ms Chrome |
| `19_css_grid_kpi_dashboard` | PASS | 1 | 595.3x841.9 | 2490 | 42634 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9912, text=100.0%, 2.49ms vs 433ms Chrome |
| `20_position_absolute_stamp_and_page_counters` | PASS | 2 | 595.3x841.9 | 1928 | 54905 B, 2p, 595.3x841.9pt, 13 vec, SSIM=0.9944, text=100.0%, 1.93ms vs 451ms Chrome |
| `21_unicode_multilingual_ttf` | PASS | 1 | 595.3x841.9 | 4651 | 48580 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9952, text=100.0%, 4.65ms vs 738ms Chrome |
| `22_multipage_100row_ledger_thead_tfoot` | PASS | 3 | 595.3x841.9 | 16991 | 194335 B, 3p, 595.3x841.9pt, 2120 vec, SSIM=0.9954, text=100.0%, 16.99ms vs 514ms Chrome |
| `23_links_and_metadata` | PASS | 1 | 595.3x841.9 | 2388 | 36342 B, 1p, 595.3x841.9pt, 90 vec, SSIM=0.9887, text=100.0%, 2.39ms vs 543ms Chrome |
| `24_embedded_xml_attachment` | PASS | 1 | 595.3x841.9 | 1757 | 42768 B, 1p, 595.3x841.9pt, 70 vec, SSIM=0.9971, text=100.0%, 1.76ms vs 623ms Chrome |
| `25_at_font_face` | PASS | 1 | 595.3x841.9 | 2989 | 59395 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9895, text=100.0%, 2.99ms vs 604ms Chrome |
| `26_facturx_pdfa3_invoice` | PASS | 1 | 595.3x841.9 | 3690 | 60222 B, 1p, 595.3x841.9pt, 201 vec, SSIM=0.9901, text=100.0%, 3.69ms vs 512ms Chrome |
| `27_position_fixed_running_header_footer` | PASS | 4 | 595.3x841.9 | 4122 | 57600 B, 4p, 595.3x841.9pt, 20 vec, SSIM=0.9823, text=100.0%, 4.12ms vs 584ms Chrome |
| `28_table_rowspan_colspan_statement` | PASS | 1 | 595.3x841.9 | 2669 | 40068 B, 1p, 595.3x841.9pt, 173 vec, SSIM=0.9976, text=100.0%, 2.67ms vs 514ms Chrome |
| `29_rotated_watermark_and_opacity` | PASS | 1 | 595.3x841.9 | 1668 | 32434 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9966, text=97.0%, 1.67ms vs 548ms Chrome |
| `30_gradients_and_box_shadows` | PASS | 1 | 595.3x841.9 | 2629 | 43325 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9936, text=100.0%, 2.63ms vs 589ms Chrome |
| `31_overflow_hidden_clipping` | PASS | 1 | 595.3x841.9 | 1428 | 30045 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9937, text=100.0%, 1.43ms vs 467ms Chrome |
| `32_svg_complex_charts_and_paths` | PASS | 1 | 595.3x841.9 | 1107 | 29045 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9892, text=100.0%, 1.11ms vs 470ms Chrome |
| `33_toc_internal_anchor_links` | PASS | 3 | 595.3x841.9 | 1909 | 30906 B, 3p, 595.3x841.9pt, 10 vec, SSIM=0.9987, text=100.0%, 1.91ms vs 546ms Chrome |
| `34_complex_nested_flexbox_invoice` | PASS | 1 | 595.3x841.9 | 4615 | 51382 B, 1p, 595.3x841.9pt, 136 vec, SSIM=0.9828, text=100.0%, 4.62ms vs 503ms Chrome |
| `35_stress_50page_catalog` | PASS | 50 | 595.3x841.9 | 178782 | 971299 B, 50p, 595.3x841.9pt, 10650 vec, SSIM=0.9922, text=100.0%, 178.78ms vs 1225ms Chrome |
| `36_media_print_vs_screen` | PASS | 1 | 595.3x841.9 | 2026 | 42432 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9978, text=100.0%, 2.03ms vs 537ms Chrome |
| `37_dashed_dotted_double_borders` | PASS | 1 | 595.3x841.9 | 3025 | 35704 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9750, text=100.0%, 3.02ms vs 530ms Chrome |
| `38_text_decoration_transform_spacing` | PASS | 1 | 595.3x841.9 | 1778 | 31030 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9992, text=100.0%, 1.78ms vs 458ms Chrome |
| `39_whitespace_pre_and_ellipsis` | PASS | 1 | 595.3x841.9 | 1718 | 40629 B, 1p, 595.3x841.9pt, 13 vec, SSIM=0.9970, text=100.0%, 1.72ms vs 630ms Chrome |
| `40_flexbox_column_and_wrap` | PASS | 1 | 595.3x841.9 | 2439 | 42741 B, 1p, 595.3x841.9pt, 47 vec, SSIM=0.9913, text=100.0%, 2.44ms vs 501ms Chrome |
| `41_multicolumn_terms_sheet` | PASS | 1 | 595.3x841.9 | 2819 | 42949 B, 1p, 595.3x841.9pt, 2 vec, SSIM=0.9957, text=100.0%, 2.82ms vs 461ms Chrome |
| `42_css_counters_legal_contract` | PASS | 2 | 595.3x841.9 | 1800 | 37645 B, 2p, 595.3x841.9pt, 1 vec, SSIM=0.9980, text=100.0%, 1.80ms vs 488ms Chrome |
| `43_background_image_certificate` | PASS | 1 | 595.3x841.9 | 1680 | 32266 B, 1p, 595.3x841.9pt, 3 vec, SSIM=0.9869, text=100.0%, 1.68ms vs 606ms Chrome |
| `44_separate_border_spacing_table` | PASS | 1 | 595.3x841.9 | 2494 | 48619 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9852, text=100.0%, 2.49ms vs 545ms Chrome |
| `45_dense_b2b_french_quote` | PASS | 2 | 595.3x841.9 | 5934 | 83596 B, 2p, 595.3x841.9pt, 262 vec, SSIM=0.9858, text=100.0%, 5.93ms vs 548ms Chrome |
| `46_medical_lab_report` | PASS | 1 | 595.3x841.9 | 4675 | 66262 B, 1p, 595.3x841.9pt, 247 vec, SSIM=0.9524, text=100.0%, 4.67ms vs 496ms Chrome |
| `47_logistics_packing_manifest` | PASS | 2 | 841.9x595.3 | 16509 | 151650 B, 2p, 841.9x595.3pt, 1403 vec, SSIM=0.9957, text=100.0%, 16.51ms vs 613ms Chrome |
| `48_bookmarks_technical_manual` | PASS | 6 | 595.3x841.9 | 4032 | 67121 B, 6p, 595.3x841.9pt, 30 vec, SSIM=0.9912, text=100.0%, 4.03ms vs 515ms Chrome |
| `49_paginated_pos_rel_abs` | PASS | 2 | 595.3x841.9 | 2214 | 41546 B, 2p, 595.3x841.9pt, 38 vec, SSIM=0.9788, text=100.0%, 2.21ms vs 483ms Chrome |
| `50_calc_nth_child_zebra_iban_wrap` | PASS | 1 | 595.3x841.9 | 4056 | 60148 B, 1p, 595.3x841.9pt, 178 vec, SSIM=0.9731, text=100.0%, 4.06ms vs 489ms Chrome |
| `51_adversarial_resilience_corrupt_img_and_selectors` | PASS | 1 | 595.3x841.9 | 1332 | 29227 B, 1p, 595.3x841.9pt, 9 vec, SSIM=0.9856, text=96.8%, 1.33ms vs 621ms Chrome |
| `52_multipage_saas_invoice_thead_tfoot_qr_page_counters` | PASS | 3 | 595.3x841.9 | 18018 | 180458 B, 3p, 595.3x841.9pt, 1153 vec, SSIM=0.9522, text=100.0%, 18.02ms vs 584ms Chrome |
| `53_financial_quarterly_report_svg_bar_line_donut` | PASS | 1 | 595.3x841.9 | 2109 | 52306 B, 1p, 595.3x841.9pt, 35 vec, SSIM=0.9805, text=100.0%, 2.11ms vs 494ms Chrome |
| `54_thermal_shipping_label_4x6_code128_barcode` | PASS | 1 | 288.0x432.0 | 2532 | 53840 B, 1p, 288.0x432.0pt, 122 vec, SSIM=0.9730, text=100.0%, 2.53ms vs 467ms Chrome |
| `55_float_letterhead_and_clear_both_receipt` | PASS | 1 | 595.3x841.9 | 3010 | 39870 B, 1p, 595.3x841.9pt, 50 vec, SSIM=0.9890, text=100.0%, 3.01ms vs 558ms Chrome |
| `56_named_landscape_appendix_first_cover_break_after_avoid` | PASS | 3 | 595.3x841.9 | 4598 | 74903 B, 3p, 595.3x841.9pt, 170 vec, SSIM=0.9912, text=100.0%, 4.60ms vs 501ms Chrome |
| `57_unicode_currency_european_typography_stress` | PASS | 1 | 595.3x841.9 | 7270 | 75335 B, 1p, 595.3x841.9pt, 105 vec, SSIM=0.9688, text=100.0%, 7.27ms vs 519ms Chrome |
| `58_at_page_left_right_book_spread_margins` | PASS | 3 | 595.3x841.9 | 1101 | 32159 B, 3p, 595.3x841.9pt, 0 vec, SSIM=0.9981, text=100.0%, 1.10ms vs 554ms Chrome |
| `59_svg_nested_transforms_and_rotated_axis_charts` | PASS | 1 | 595.3x841.9 | 1110 | 28440 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9852, text=100.0%, 1.11ms vs 776ms Chrome |
| `60_boarding_pass_and_event_ticket_cutlines` | PASS | 1 | 595.3x419.5 | 2333 | 43380 B, 1p, 595.3x419.5pt, 112 vec, SSIM=0.9788, text=100.0%, 2.33ms vs 696ms Chrome |
| `61_float_three_column_magazine_and_callout_wrap` | PASS | 1 | 595.3x841.9 | 2383 | 43874 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9872, text=100.0%, 2.38ms vs 517ms Chrome |
| `62_hr_employment_offer_letter_margin_boxes` | PASS | 2 | 612.0x792.0 | 3705 | 51135 B, 2p, 612.0x792.0pt, 57 vec, SSIM=0.9964, text=100.0%, 3.71ms vs 683ms Chrome |
| `63_bank_monthly_statement_repeating_thead_tfoot` | PASS | 4 | 595.3x841.9 | 24520 | 191452 B, 4p, 595.3x841.9pt, 1325 vec, SSIM=0.9645, text=100.0%, 24.52ms vs 529ms Chrome |
| `64_pharma_batch_certificate_of_analysis_pdfa3` | PASS | 1 | 595.3x841.9 | 2962 | 60058 B, 1p, 595.3x841.9pt, 138 vec, SSIM=0.9901, text=100.0%, 2.96ms vs 463ms Chrome |
| `65_real_estate_rental_lease_break_after_avoid` | PASS | 3 | 595.3x841.9 | 5648 | 66222 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9796, text=100.0%, 5.65ms vs 583ms Chrome |
| `66_manufacturing_work_order_svg_diagram_and_bom` | PASS | 1 | 595.3x841.9 | 3142 | 61986 B, 1p, 595.3x841.9pt, 169 vec, SSIM=0.9798, text=100.0%, 3.14ms vs 493ms Chrome |
| `67_css_vars_tailwind_design_tokens_dashboard` | PASS | 1 | 595.3x841.9 | 2020 | 46520 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9922, text=100.0%, 2.02ms vs 414ms Chrome |
| `68_modern_product_catalog_shadows_object_fit_zindex` | PASS | 1 | 595.3x841.9 | 3112 | 54953 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9884, text=100.0%, 3.11ms vs 860ms Chrome |
| `69_interactive_handbook_links_toc_outlines_metadata` | PASS | 3 | 595.3x841.9 | 1837 | 44409 B, 3p, 595.3x841.9pt, 18 vec, SSIM=0.9975, text=100.0%, 1.84ms vs 566ms Chrome |
| `70_at_font_face_data_uri_embedded_ttf` | PASS | 1 | 595.3x841.9 | 1956 | 48386 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9858, text=100.0%, 1.96ms vs 511ms Chrome |
| `71_multipage_saas_billing_statement_vars_and_links` | PASS | 3 | 595.3x841.9 | 14915 | 144385 B, 3p, 595.3x841.9pt, 903 vec, SSIM=0.9480, text=100.0%, 14.91ms vs 786ms Chrome |
| `72_executive_resume_cv_two_column_grid` | PASS | 1 | 595.3x841.9 | 2464 | 44038 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9865, text=100.0%, 2.46ms vs 496ms Chrome |
| `73_legal_sla_contract_multipage_counters_anchors` | PASS | 3 | 595.3x841.9 | 4650 | 88558 B, 3p, 595.3x841.9pt, 81 vec, SSIM=0.9605, text=100.0%, 4.65ms vs 517ms Chrome |
| `74_multi_chart_board_deck_landscape` | PASS | 3 | 841.9x595.3 | 3149 | 70634 B, 3p, 841.9x595.3pt, 80 vec, SSIM=0.9922, text=100.0%, 3.15ms vs 526ms Chrome |
| `75_whitespace_nowrap_pre_line_code_changelog` | PASS | 1 | 595.3x841.9 | 2642 | 46282 B, 1p, 595.3x841.9pt, 46 vec, SSIM=0.9750, text=100.0%, 2.64ms vs 472ms Chrome |
| `76_z_index_stacking_layers_and_inset_shadows` | PASS | 1 | 595.3x841.9 | 2715 | 40706 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9958, text=100.0%, 2.71ms vs 734ms Chrome |
| `77_aspect_ratio_gallery_and_object_fit_modes` | PASS | 1 | 595.3x841.9 | 2128 | 28256 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9874, text=100.0%, 2.13ms vs 599ms Chrome |
| `78_insurance_policy_schedule_multipage_tables` | PASS | 2 | 595.3x841.9 | 7905 | 97155 B, 2p, 595.3x841.9pt, 611 vec, SSIM=0.9945, text=100.0%, 7.91ms vs 553ms Chrome |
| `79_academic_research_paper_two_column_footnotes` | PASS | 1 | 595.3x841.9 | 6288 | 61070 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9278, text=100.0%, 6.29ms vs 573ms Chrome |
| `80_restaurant_tasting_menu_elegant_serif_borders` | PASS | 1 | 595.3x841.9 | 1858 | 36302 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9861, text=100.0%, 1.86ms vs 539ms Chrome |
| `81_devops_incident_postmortem_timeline_report` | PASS | 1 | 595.3x841.9 | 1844 | 37709 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9929, text=100.0%, 1.84ms vs 493ms Chrome |
| `82_quarterly_investor_newsletter_mixed_portrait_landscape` | PASS | 2 | 595.3x841.9 | 4226 | 65619 B, 2p, 595.3x841.9pt, 203 vec, SSIM=0.9914, text=100.0%, 4.23ms vs 709ms Chrome |
