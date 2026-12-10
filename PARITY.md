# Parity Scoreboard — html-css-pdf-rs

Upstream target: `Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF)`

**Recorded Corpus Score:** `136/136` (100.0%)

### Live Headless Chromium Oracle Summary

- **Oracle binary:** `google-chrome`
- **Page count parity:** `136/136` (100% match = true)
- **MediaBox parity (±1 pt):** `136/136`
- **Mean visual SSIM (96 DPI rasterized):** `0.9851` (min `0.9451`)
- **Mean `pdftotext` token recall vs Chromium:** `99.84%`
- **Total corpus latency:** Rust `757.16 ms` vs Chromium `76879.1 ms` (**101.5x faster**)
- **Chromium peak RSS (mean per render):** `210.8 MB`

### Concurrent Gotenberg HTTP Load Benchmark (`html-css-pdf-rs serve`)

- **Endpoint:** `POST /forms/chromium/convert/html` (multipart/form-data A4 B2B invoice)
- **Concurrency:** `200 requests` across `8 threads` (`200/200` validated PDF 1.7 streams)
- **Throughput:** `488.5 PDFs/sec` (total `409.4 ms`)
- **Latency:** p50 `13.77 ms` · mean `15.14 ms` · p95 `29.06 ms` · p99 `34.27 ms`
- **Output size / Server peak RSS:** `34474 bytes` · `16.3 MB` peak RSS

| Case | Status | Pages | MediaBox (pt) | Time (us) | Detail |
|---|---|---:|---|---:|---|
| `01_a4_invoice_table` | PASS | 1 | 595.3x841.9 | 16713 | 35434 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9984, text=100.0%, 16.71ms vs 688ms Chrome |
| `02_multipage_break` | PASS | 3 | 595.3x841.9 | 664 | 18715 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9999, text=100.0%, 0.66ms vs 468ms Chrome |
| `03_us_letter_report` | PASS | 1 | 612.0x792.0 | 10698 | 41344 B, 1p, 612.0x792.0pt, 2 vec, SSIM=0.9961, text=100.0%, 10.70ms vs 517ms Chrome |
| `04_a4_landscape_schedule` | PASS | 1 | 841.9x595.3 | 2176 | 31896 B, 1p, 841.9x595.3pt, 122 vec, SSIM=0.9993, text=100.0%, 2.18ms vs 502ms Chrome |
| `05_purchase_order_60rows_thead` | PASS | 2 | 595.3x841.9 | 19257 | 109106 B, 2p, 595.3x841.9pt, 1000 vec, SSIM=0.9952, text=100.0%, 19.26ms vs 717ms Chrome |
| `06_break_inside_avoid_cards` | PASS | 2 | 595.3x841.9 | 3413 | 43951 B, 2p, 595.3x841.9pt, 24 vec, SSIM=0.9759, text=100.0%, 3.41ms vs 523ms Chrome |
| `07_flexbox_header_footer` | PASS | 1 | 595.3x841.9 | 1287 | 24599 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9986, text=100.0%, 1.29ms vs 439ms Chrome |
| `08_css_custom_properties_vars` | PASS | 1 | 595.3x841.9 | 844 | 19281 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9997, text=100.0%, 0.84ms vs 602ms Chrome |
| `09_utf8_european_accents_currency` | PASS | 1 | 595.3x841.9 | 1538 | 30312 B, 1p, 595.3x841.9pt, 37 vec, SSIM=0.9986, text=100.0%, 1.54ms vs 502ms Chrome |
| `10_nested_borders_padding_colors` | PASS | 1 | 595.3x841.9 | 1391 | 23285 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9857, text=100.0%, 1.39ms vs 540ms Chrome |
| `11_colspan_financial_table` | PASS | 1 | 595.3x841.9 | 2340 | 30607 B, 1p, 595.3x841.9pt, 120 vec, SSIM=0.9997, text=100.0%, 2.34ms vs 519ms Chrome |
| `12_malformed_html_resilience` | PASS | 1 | 595.3x841.9 | 9368 | 26489 B, 1p, 595.3x841.9pt, 16 vec, SSIM=0.9882, text=100.0%, 9.37ms vs 521ms Chrome |
| `13_typography_lists_monospace` | PASS | 1 | 595.3x841.9 | 10747 | 40111 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9869, text=100.0%, 10.75ms vs 574ms Chrome |
| `14_cascade_specificity_important` | PASS | 1 | 595.3x841.9 | 1902 | 26839 B, 1p, 595.3x841.9pt, 62 vec, SSIM=0.9996, text=100.0%, 1.90ms vs 466ms Chrome |
| `15_at_page_margin_boxes_counters` | PASS | 2 | 595.3x841.9 | 1202 | 29270 B, 2p, 595.3x841.9pt, 10 vec, SSIM=0.9995, text=100.0%, 1.20ms vs 462ms Chrome |
| `16_stress_20page_invoice_batch` | PASS | 20 | 595.3x841.9 | 24795 | 192444 B, 20p, 595.3x841.9pt, 2020 vec, SSIM=0.9996, text=100.0%, 24.80ms vs 692ms Chrome |
| `17_invoice_png_logo_and_svg_chart` | PASS | 1 | 595.3x841.9 | 2672 | 40806 B, 1p, 595.3x841.9pt, 125 vec, SSIM=0.9908, text=100.0%, 2.67ms vs 534ms Chrome |
| `18_jpeg_photo_catalog` | PASS | 1 | 595.3x841.9 | 2502 | 44401 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9862, text=100.0%, 2.50ms vs 562ms Chrome |
| `19_css_grid_kpi_dashboard` | PASS | 1 | 595.3x841.9 | 3010 | 42634 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9912, text=100.0%, 3.01ms vs 603ms Chrome |
| `20_position_absolute_stamp_and_page_counters` | PASS | 2 | 595.3x841.9 | 2478 | 54905 B, 2p, 595.3x841.9pt, 13 vec, SSIM=0.9944, text=100.0%, 2.48ms vs 481ms Chrome |
| `21_unicode_multilingual_ttf` | PASS | 1 | 595.3x841.9 | 4675 | 48580 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9952, text=100.0%, 4.67ms vs 460ms Chrome |
| `22_multipage_100row_ledger_thead_tfoot` | PASS | 3 | 595.3x841.9 | 30794 | 194335 B, 3p, 595.3x841.9pt, 2120 vec, SSIM=0.9954, text=100.0%, 30.79ms vs 786ms Chrome |
| `23_links_and_metadata` | PASS | 1 | 595.3x841.9 | 1956 | 36396 B, 1p, 595.3x841.9pt, 91 vec, SSIM=0.9887, text=100.0%, 1.96ms vs 611ms Chrome |
| `24_embedded_xml_attachment` | PASS | 1 | 595.3x841.9 | 2198 | 42768 B, 1p, 595.3x841.9pt, 70 vec, SSIM=0.9971, text=100.0%, 2.20ms vs 561ms Chrome |
| `25_at_font_face` | PASS | 1 | 595.3x841.9 | 3514 | 59395 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9895, text=100.0%, 3.51ms vs 495ms Chrome |
| `26_facturx_pdfa3_invoice` | PASS | 1 | 595.3x841.9 | 4187 | 60222 B, 1p, 595.3x841.9pt, 201 vec, SSIM=0.9901, text=100.0%, 4.19ms vs 477ms Chrome |
| `27_position_fixed_running_header_footer` | PASS | 4 | 595.3x841.9 | 4372 | 57600 B, 4p, 595.3x841.9pt, 20 vec, SSIM=0.9823, text=100.0%, 4.37ms vs 525ms Chrome |
| `28_table_rowspan_colspan_statement` | PASS | 1 | 595.3x841.9 | 3839 | 40068 B, 1p, 595.3x841.9pt, 173 vec, SSIM=0.9976, text=100.0%, 3.84ms vs 560ms Chrome |
| `29_rotated_watermark_and_opacity` | PASS | 1 | 595.3x841.9 | 2256 | 32434 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9966, text=97.0%, 2.26ms vs 501ms Chrome |
| `30_gradients_and_box_shadows` | PASS | 1 | 595.3x841.9 | 2752 | 43325 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9936, text=100.0%, 2.75ms vs 476ms Chrome |
| `31_overflow_hidden_clipping` | PASS | 1 | 595.3x841.9 | 2148 | 30045 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9937, text=100.0%, 2.15ms vs 512ms Chrome |
| `32_svg_complex_charts_and_paths` | PASS | 1 | 595.3x841.9 | 1408 | 29045 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9892, text=100.0%, 1.41ms vs 499ms Chrome |
| `33_toc_internal_anchor_links` | PASS | 3 | 595.3x841.9 | 1891 | 30959 B, 3p, 595.3x841.9pt, 11 vec, SSIM=0.9987, text=100.0%, 1.89ms vs 472ms Chrome |
| `34_complex_nested_flexbox_invoice` | PASS | 1 | 595.3x841.9 | 3702 | 51382 B, 1p, 595.3x841.9pt, 136 vec, SSIM=0.9828, text=100.0%, 3.70ms vs 594ms Chrome |
| `35_stress_50page_catalog` | PASS | 50 | 595.3x841.9 | 112354 | 971299 B, 50p, 595.3x841.9pt, 10650 vec, SSIM=0.9922, text=100.0%, 112.35ms vs 882ms Chrome |
| `36_media_print_vs_screen` | PASS | 1 | 595.3x841.9 | 2732 | 42432 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9978, text=100.0%, 2.73ms vs 460ms Chrome |
| `37_dashed_dotted_double_borders` | PASS | 1 | 595.3x841.9 | 2681 | 35704 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9750, text=100.0%, 2.68ms vs 443ms Chrome |
| `38_text_decoration_transform_spacing` | PASS | 1 | 595.3x841.9 | 2660 | 31030 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9992, text=100.0%, 2.66ms vs 617ms Chrome |
| `39_whitespace_pre_and_ellipsis` | PASS | 1 | 595.3x841.9 | 1572 | 40629 B, 1p, 595.3x841.9pt, 13 vec, SSIM=0.9970, text=100.0%, 1.57ms vs 551ms Chrome |
| `40_flexbox_column_and_wrap` | PASS | 1 | 595.3x841.9 | 3124 | 42741 B, 1p, 595.3x841.9pt, 47 vec, SSIM=0.9913, text=100.0%, 3.12ms vs 553ms Chrome |
| `41_multicolumn_terms_sheet` | PASS | 1 | 595.3x841.9 | 3016 | 42949 B, 1p, 595.3x841.9pt, 2 vec, SSIM=0.9957, text=100.0%, 3.02ms vs 518ms Chrome |
| `42_css_counters_legal_contract` | PASS | 2 | 595.3x841.9 | 2060 | 37645 B, 2p, 595.3x841.9pt, 1 vec, SSIM=0.9980, text=100.0%, 2.06ms vs 497ms Chrome |
| `43_background_image_certificate` | PASS | 1 | 595.3x841.9 | 1629 | 32274 B, 1p, 595.3x841.9pt, 3 vec, SSIM=0.9869, text=100.0%, 1.63ms vs 496ms Chrome |
| `44_separate_border_spacing_table` | PASS | 1 | 595.3x841.9 | 3296 | 48619 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9852, text=100.0%, 3.30ms vs 518ms Chrome |
| `45_dense_b2b_french_quote` | PASS | 2 | 595.3x841.9 | 6479 | 83596 B, 2p, 595.3x841.9pt, 262 vec, SSIM=0.9858, text=100.0%, 6.48ms vs 686ms Chrome |
| `46_medical_lab_report` | PASS | 1 | 595.3x841.9 | 7789 | 66262 B, 1p, 595.3x841.9pt, 247 vec, SSIM=0.9524, text=100.0%, 7.79ms vs 670ms Chrome |
| `47_logistics_packing_manifest` | PASS | 2 | 841.9x595.3 | 18380 | 151650 B, 2p, 841.9x595.3pt, 1403 vec, SSIM=0.9957, text=100.0%, 18.38ms vs 471ms Chrome |
| `48_bookmarks_technical_manual` | PASS | 6 | 595.3x841.9 | 5570 | 67227 B, 6p, 595.3x841.9pt, 32 vec, SSIM=0.9912, text=100.0%, 5.57ms vs 608ms Chrome |
| `49_paginated_pos_rel_abs` | PASS | 2 | 595.3x841.9 | 2794 | 41546 B, 2p, 595.3x841.9pt, 38 vec, SSIM=0.9788, text=100.0%, 2.79ms vs 632ms Chrome |
| `50_calc_nth_child_zebra_iban_wrap` | PASS | 1 | 595.3x841.9 | 5798 | 60148 B, 1p, 595.3x841.9pt, 178 vec, SSIM=0.9731, text=100.0%, 5.80ms vs 691ms Chrome |
| `51_adversarial_resilience_corrupt_img_and_selectors` | PASS | 1 | 595.3x841.9 | 2171 | 29227 B, 1p, 595.3x841.9pt, 9 vec, SSIM=0.9856, text=96.8%, 2.17ms vs 619ms Chrome |
| `52_multipage_saas_invoice_thead_tfoot_qr_page_counters` | PASS | 3 | 595.3x841.9 | 27518 | 180458 B, 3p, 595.3x841.9pt, 1153 vec, SSIM=0.9522, text=100.0%, 27.52ms vs 803ms Chrome |
| `53_financial_quarterly_report_svg_bar_line_donut` | PASS | 1 | 595.3x841.9 | 4213 | 52306 B, 1p, 595.3x841.9pt, 35 vec, SSIM=0.9865, text=100.0%, 4.21ms vs 673ms Chrome |
| `54_thermal_shipping_label_4x6_code128_barcode` | PASS | 1 | 288.0x432.0 | 4581 | 53840 B, 1p, 288.0x432.0pt, 122 vec, SSIM=0.9730, text=100.0%, 4.58ms vs 846ms Chrome |
| `55_float_letterhead_and_clear_both_receipt` | PASS | 1 | 595.3x841.9 | 3517 | 39870 B, 1p, 595.3x841.9pt, 50 vec, SSIM=0.9890, text=100.0%, 3.52ms vs 675ms Chrome |
| `56_named_landscape_appendix_first_cover_break_after_avoid` | PASS | 3 | 595.3x841.9 | 7217 | 74903 B, 3p, 595.3x841.9pt, 170 vec, SSIM=0.9912, text=100.0%, 7.22ms vs 804ms Chrome |
| `57_unicode_currency_european_typography_stress` | PASS | 1 | 595.3x841.9 | 8033 | 75327 B, 1p, 595.3x841.9pt, 105 vec, SSIM=0.9832, text=100.0%, 8.03ms vs 673ms Chrome |
| `58_at_page_left_right_book_spread_margins` | PASS | 3 | 595.3x841.9 | 2060 | 32159 B, 3p, 595.3x841.9pt, 0 vec, SSIM=0.9981, text=100.0%, 2.06ms vs 586ms Chrome |
| `59_svg_nested_transforms_and_rotated_axis_charts` | PASS | 1 | 595.3x841.9 | 1911 | 28440 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9852, text=100.0%, 1.91ms vs 610ms Chrome |
| `60_boarding_pass_and_event_ticket_cutlines` | PASS | 1 | 595.3x419.5 | 5234 | 43380 B, 1p, 595.3x419.5pt, 112 vec, SSIM=0.9788, text=100.0%, 5.23ms vs 616ms Chrome |
| `61_float_three_column_magazine_and_callout_wrap` | PASS | 1 | 595.3x841.9 | 3354 | 43874 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9872, text=100.0%, 3.35ms vs 623ms Chrome |
| `62_hr_employment_offer_letter_margin_boxes` | PASS | 2 | 612.0x792.0 | 4728 | 51135 B, 2p, 612.0x792.0pt, 57 vec, SSIM=0.9964, text=100.0%, 4.73ms vs 891ms Chrome |
| `63_bank_monthly_statement_repeating_thead_tfoot` | PASS | 4 | 595.3x841.9 | 31021 | 191452 B, 4p, 595.3x841.9pt, 1325 vec, SSIM=0.9645, text=100.0%, 31.02ms vs 847ms Chrome |
| `64_pharma_batch_certificate_of_analysis_pdfa3` | PASS | 1 | 595.3x841.9 | 4822 | 60058 B, 1p, 595.3x841.9pt, 138 vec, SSIM=0.9901, text=100.0%, 4.82ms vs 616ms Chrome |
| `65_real_estate_rental_lease_break_after_avoid` | PASS | 3 | 595.3x841.9 | 5548 | 66222 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9796, text=100.0%, 5.55ms vs 532ms Chrome |
| `66_manufacturing_work_order_svg_diagram_and_bom` | PASS | 1 | 595.3x841.9 | 3312 | 61986 B, 1p, 595.3x841.9pt, 169 vec, SSIM=0.9798, text=100.0%, 3.31ms vs 528ms Chrome |
| `67_css_vars_tailwind_design_tokens_dashboard` | PASS | 1 | 595.3x841.9 | 1959 | 46520 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9922, text=100.0%, 1.96ms vs 525ms Chrome |
| `68_modern_product_catalog_shadows_object_fit_zindex` | PASS | 1 | 595.3x841.9 | 2431 | 54953 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9884, text=100.0%, 2.43ms vs 518ms Chrome |
| `69_interactive_handbook_links_toc_outlines_metadata` | PASS | 3 | 595.3x841.9 | 2074 | 44515 B, 3p, 595.3x841.9pt, 20 vec, SSIM=0.9975, text=100.0%, 2.07ms vs 507ms Chrome |
| `70_at_font_face_data_uri_embedded_ttf` | PASS | 1 | 595.3x841.9 | 2610 | 48386 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9858, text=100.0%, 2.61ms vs 586ms Chrome |
| `71_multipage_saas_billing_statement_vars_and_links` | PASS | 3 | 595.3x841.9 | 14960 | 144385 B, 3p, 595.3x841.9pt, 903 vec, SSIM=0.9480, text=100.0%, 14.96ms vs 666ms Chrome |
| `72_executive_resume_cv_two_column_grid` | PASS | 1 | 595.3x841.9 | 2976 | 44038 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9865, text=100.0%, 2.98ms vs 479ms Chrome |
| `73_legal_sla_contract_multipage_counters_anchors` | PASS | 3 | 595.3x841.9 | 6422 | 89457 B, 3p, 595.3x841.9pt, 98 vec, SSIM=0.9606, text=100.0%, 6.42ms vs 472ms Chrome |
| `74_multi_chart_board_deck_landscape` | PASS | 3 | 841.9x595.3 | 4131 | 70634 B, 3p, 841.9x595.3pt, 80 vec, SSIM=0.9922, text=100.0%, 4.13ms vs 685ms Chrome |
| `75_whitespace_nowrap_pre_line_code_changelog` | PASS | 1 | 595.3x841.9 | 1877 | 46282 B, 1p, 595.3x841.9pt, 46 vec, SSIM=0.9750, text=100.0%, 1.88ms vs 521ms Chrome |
| `76_z_index_stacking_layers_and_inset_shadows` | PASS | 1 | 595.3x841.9 | 1610 | 40706 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9958, text=100.0%, 1.61ms vs 464ms Chrome |
| `77_aspect_ratio_gallery_and_object_fit_modes` | PASS | 1 | 595.3x841.9 | 1642 | 28256 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9874, text=100.0%, 1.64ms vs 483ms Chrome |
| `78_insurance_policy_schedule_multipage_tables` | PASS | 2 | 595.3x841.9 | 9888 | 97155 B, 2p, 595.3x841.9pt, 611 vec, SSIM=0.9945, text=100.0%, 9.89ms vs 608ms Chrome |
| `79_academic_research_paper_two_column_footnotes` | PASS | 1 | 595.3x841.9 | 5371 | 54044 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9687, text=100.0%, 5.37ms vs 450ms Chrome |
| `80_restaurant_tasting_menu_elegant_serif_borders` | PASS | 1 | 595.3x841.9 | 1739 | 36302 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9861, text=100.0%, 1.74ms vs 485ms Chrome |
| `81_devops_incident_postmortem_timeline_report` | PASS | 1 | 595.3x841.9 | 2867 | 37709 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9929, text=100.0%, 2.87ms vs 546ms Chrome |
| `82_quarterly_investor_newsletter_mixed_portrait_landscape` | PASS | 2 | 595.3x841.9 | 4846 | 65673 B, 2p, 595.3x841.9pt, 204 vec, SSIM=0.9914, text=100.0%, 4.85ms vs 604ms Chrome |
| `83_transform_diagonal_watermark_invoice` | PASS | 2 | 595.3x841.9 | 6505 | 65894 B, 2p, 595.3x841.9pt, 380 vec, SSIM=0.9774, text=100.0%, 6.50ms vs 542ms Chrome |
| `84_rotated_corner_ribbon_and_callout_badges` | PASS | 1 | 595.3x841.9 | 2338 | 34206 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9954, text=100.0%, 2.34ms vs 463ms Chrome |
| `85_rotated_table_headers_matrix` | PASS | 1 | 595.3x841.9 | 3854 | 36099 B, 1p, 595.3x841.9pt, 107 vec, SSIM=0.9881, text=91.8%, 3.85ms vs 512ms Chrome |
| `86_multistop_linear_gradient_hero_report` | PASS | 1 | 595.3x841.9 | 1445 | 35252 B, 1p, 595.3x841.9pt, 7 vec, SSIM=0.9874, text=100.0%, 1.45ms vs 469ms Chrome |
| `87_radial_gradient_spotlight_cards` | PASS | 1 | 595.3x841.9 | 1533 | 28929 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9895, text=100.0%, 1.53ms vs 514ms Chrome |
| `88_table_colgroup_and_caption_top_bottom` | PASS | 1 | 595.3x841.9 | 3987 | 52687 B, 1p, 595.3x841.9pt, 175 vec, SSIM=0.9954, text=100.0%, 3.99ms vs 618ms Chrome |
| `89_scientific_chemistry_sup_sub_formulas` | PASS | 1 | 595.3x841.9 | 2781 | 64102 B, 1p, 595.3x841.9pt, 80 vec, SSIM=0.9493, text=100.0%, 2.78ms vs 474ms Chrome |
| `90_definition_list_api_spec_sheet` | PASS | 1 | 595.3x841.9 | 3860 | 60600 B, 1p, 595.3x841.9pt, 22 vec, SSIM=0.9615, text=100.0%, 3.86ms vs 503ms Chrome |
| `91_typography_pricing_strikethrough_spacing` | PASS | 1 | 595.3x841.9 | 1936 | 33608 B, 1p, 595.3x841.9pt, 74 vec, SSIM=0.9970, text=100.0%, 1.94ms vs 534ms Chrome |
| `92_legal_agreement_full_list_styles` | PASS | 1 | 595.3x841.9 | 1682 | 38517 B, 1p, 595.3x841.9pt, 5 vec, SSIM=0.9876, text=100.0%, 1.68ms vs 468ms Chrome |
| `93_saas_annual_report_multipage` | PASS | 3 | 595.3x841.9 | 2777 | 62330 B, 3p, 595.3x841.9pt, 85 vec, SSIM=0.9939, text=100.0%, 2.78ms vs 456ms Chrome |
| `94_clinical_lab_panel_sup_sub_ranges` | PASS | 1 | 595.3x841.9 | 3429 | 40268 B, 1p, 595.3x841.9pt, 93 vec, SSIM=0.9580, text=100.0%, 3.43ms vs 464ms Chrome |
| `95_airline_boarding_pass_gradient_barcode` | PASS | 1 | 595.3x419.5 | 2448 | 36524 B, 1p, 595.3x419.5pt, 28 vec, SSIM=0.9800, text=96.2%, 2.45ms vs 441ms Chrome |
| `96_academic_diploma_certificate_radial_seal` | PASS | 1 | 841.9x595.3 | 2119 | 40621 B, 1p, 841.9x595.3pt, 14 vec, SSIM=0.9823, text=100.0%, 2.12ms vs 485ms Chrome |
| `97_real_estate_property_brochure_grid_gradients` | PASS | 1 | 595.3x841.9 | 1584 | 33834 B, 1p, 595.3x841.9pt, 5 vec, SSIM=0.9903, text=100.0%, 1.58ms vs 562ms Chrome |
| `98_ecommerce_wholesale_catalog_discounts` | PASS | 1 | 595.3x841.9 | 2463 | 44356 B, 1p, 595.3x841.9pt, 103 vec, SSIM=0.9907, text=99.2%, 2.46ms vs 614ms Chrome |
| `99_engineering_rfc_spec_dl_lists_sup` | PASS | 2 | 595.3x841.9 | 2489 | 57907 B, 2p, 595.3x841.9pt, 7 vec, SSIM=0.9837, text=100.0%, 2.49ms vs 609ms Chrome |
| `100_quarterly_tax_filing_colgroup_watermark` | PASS | 2 | 595.3x841.9 | 11924 | 96483 B, 2p, 595.3x841.9pt, 728 vec, SSIM=0.9941, text=99.1%, 11.92ms vs 659ms Chrome |
| `101_pharmaceutical_dosage_guide_sub_sup_dl` | PASS | 1 | 595.3x841.9 | 2107 | 39464 B, 1p, 595.3x841.9pt, 69 vec, SSIM=0.9779, text=100.0%, 2.11ms vs 466ms Chrome |
| `102_executive_conference_badge_and_schedule` | PASS | 1 | 595.3x841.9 | 2452 | 42947 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9968, text=100.0%, 2.45ms vs 484ms Chrome |
| `103_grid_template_areas_executive_dashboard` | PASS | 1 | 595.3x841.9 | 2644 | 40305 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9962, text=100.0%, 2.64ms vs 479ms Chrome |
| `104_grid_auto_fit_minmax_responsive_cards` | PASS | 1 | 595.3x841.9 | 2755 | 49274 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9974, text=100.0%, 2.75ms vs 1055ms Chrome |
| `105_grid_explicit_row_span_justify_align_self` | PASS | 1 | 595.3x841.9 | 2302 | 47217 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9933, text=100.0%, 2.30ms vs 579ms Chrome |
| `106_flexbox_order_align_self_priority_board` | PASS | 1 | 595.3x841.9 | 2105 | 40548 B, 1p, 595.3x841.9pt, 31 vec, SSIM=0.9714, text=100.0%, 2.10ms vs 550ms Chrome |
| `107_printable_w9_tax_form_controls` | PASS | 1 | 595.3x841.9 | 3391 | 49733 B, 1p, 595.3x841.9pt, 46 vec, SSIM=0.9713, text=100.0%, 3.39ms vs 487ms Chrome |
| `108_medical_patient_intake_form_and_progress` | PASS | 1 | 595.3x841.9 | 4861 | 50398 B, 1p, 595.3x841.9pt, 52 vec, SSIM=0.9705, text=100.0%, 4.86ms vs 463ms Chrome |
| `109_hr_onboarding_checklist_form_controls` | PASS | 1 | 595.3x841.9 | 2505 | 44859 B, 1p, 595.3x841.9pt, 44 vec, SSIM=0.9760, text=100.0%, 2.50ms vs 483ms Chrome |
| `110_svg_defs_symbol_use_icon_dashboard` | PASS | 1 | 595.3x841.9 | 2735 | 52538 B, 1p, 595.3x841.9pt, 40 vec, SSIM=0.9775, text=100.0%, 2.73ms vs 492ms Chrome |
| `111_svg_clippath_masked_chart_and_dashoffset` | PASS | 1 | 595.3x841.9 | 2098 | 41711 B, 1p, 595.3x841.9pt, 40 vec, SSIM=0.9894, text=100.0%, 2.10ms vs 511ms Chrome |
| `112_css_background_size_position_repeat_hero` | PASS | 1 | 595.3x841.9 | 2850 | 53008 B, 1p, 595.3x841.9pt, 144 vec, SSIM=0.9652, text=100.0%, 2.85ms vs 537ms Chrome |
| `113_css_outline_offset_callout_and_focus_cards` | PASS | 1 | 595.3x841.9 | 1981 | 46653 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9768, text=100.0%, 1.98ms vs 554ms Chrome |
| `114_restaurant_tasting_menu_grid_and_ornaments` | PASS | 1 | 595.3x841.9 | 3289 | 48533 B, 1p, 595.3x841.9pt, 21 vec, SSIM=0.9821, text=100.0%, 3.29ms vs 478ms Chrome |
| `115_event_ticket_qr_perforation_and_stub` | PASS | 1 | 595.3x841.9 | 2373 | 40425 B, 1p, 595.3x841.9pt, 25 vec, SSIM=0.9789, text=100.0%, 2.37ms vs 426ms Chrome |
| `116_saas_enterprise_contract_signature_boxes` | PASS | 2 | 595.3x841.9 | 4661 | 73000 B, 2p, 595.3x841.9pt, 42 vec, SSIM=0.9661, text=100.0%, 4.66ms vs 472ms Chrome |
| `117_multipage_inventory_packing_manifest` | PASS | 2 | 595.3x841.9 | 16364 | 153000 B, 2p, 595.3x841.9pt, 752 vec, SSIM=0.9787, text=100.0%, 16.36ms vs 692ms Chrome |
| `118_magazine_editorial_spread_grid_areas` | PASS | 1 | 595.3x841.9 | 3011 | 72405 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9889, text=99.1%, 3.01ms vs 656ms Chrome |
| `119_software_release_scorecard_svg_rings_and_meters` | PASS | 1 | 595.3x841.9 | 2339 | 38127 B, 1p, 595.3x841.9pt, 31 vec, SSIM=0.9895, text=100.0%, 2.34ms vs 541ms Chrome |
| `120_corporate_expense_reimbursement_form` | PASS | 1 | 595.3x841.9 | 5143 | 53118 B, 1p, 595.3x841.9pt, 134 vec, SSIM=0.9785, text=100.0%, 5.14ms vs 527ms Chrome |
| `121_real_estate_property_brochure_bg_and_grid` | PASS | 1 | 595.3x841.9 | 3465 | 41494 B, 1p, 595.3x841.9pt, 48 vec, SSIM=0.9929, text=100.0%, 3.46ms vs 505ms Chrome |
| `122_comprehensive_pass8_kitchen_sink` | PASS | 2 | 595.3x841.9 | 3612 | 66788 B, 2p, 595.3x841.9pt, 88 vec, SSIM=0.9716, text=100.0%, 3.61ms vs 488ms Chrome |
| `123_nested_counters_legal_specification` | PASS | 2 | 595.3x841.9 | 4209 | 64260 B, 2p, 595.3x841.9pt, 3 vec, SSIM=0.9873, text=100.0%, 4.21ms vs 504ms Chrome |
| `124_multicolumn_newsletter_column_span_orphans_widows` | PASS | 1 | 595.3x841.9 | 3191 | 60250 B, 1p, 595.3x841.9pt, 9 vec, SSIM=0.9646, text=99.3%, 3.19ms vs 826ms Chrome |
| `125_writing_mode_vertical_rl_sidebar_and_table` | PASS | 1 | 595.3x841.9 | 6042 | 44942 B, 1p, 595.3x841.9pt, 203 vec, SSIM=0.9519, text=100.0%, 6.04ms vs 494ms Chrome |
| `126_interactive_acroform_fillable_tax_onboarding` | PASS | 1 | 595.3x841.9 | 4957 | 53337 B, 1p, 595.3x841.9pt, 48 vec, SSIM=0.9750, text=100.0%, 4.96ms vs 543ms Chrome |
| `127_interactive_acroform_pdfa3_compliance_form` | PASS | 1 | 595.3x841.9 | 4626 | 43416 B, 1p, 595.3x841.9pt, 27 vec, SSIM=0.9793, text=100.0%, 4.63ms vs 670ms Chrome |
| `128_multicurrency_saas_billing_ledger` | PASS | 2 | 595.3x841.9 | 10395 | 115396 B, 2p, 595.3x841.9pt, 585 vec, SSIM=0.9675, text=100.0%, 10.39ms vs 645ms Chrome |
| `129_pharma_lab_coa_specifications` | PASS | 1 | 595.3x841.9 | 4504 | 57598 B, 1p, 595.3x841.9pt, 201 vec, SSIM=0.9451, text=100.0%, 4.50ms vs 506ms Chrome |
| `130_airline_eticket_itinerary_receipt` | PASS | 1 | 595.3x841.9 | 3115 | 47229 B, 1p, 595.3x841.9pt, 65 vec, SSIM=0.9836, text=100.0%, 3.12ms vs 520ms Chrome |
| `131_engineering_datasheet_electrical_specs` | PASS | 1 | 595.3x841.9 | 6136 | 67321 B, 1p, 595.3x841.9pt, 191 vec, SSIM=0.9797, text=100.0%, 6.14ms vs 536ms Chrome |
| `132_architecture_blueprint_title_block` | PASS | 1 | 841.9x595.3 | 3745 | 35935 B, 1p, 841.9x595.3pt, 115 vec, SSIM=0.9669, text=100.0%, 3.75ms vs 669ms Chrome |
| `133_dark_mode_executive_pitch_deck` | PASS | 3 | 841.9x595.3 | 2629 | 46649 B, 3p, 841.9x595.3pt, 42 vec, SSIM=0.9922, text=100.0%, 2.63ms vs 560ms Chrome |
| `134_academic_thesis_nested_counters_orphans` | PASS | 2 | 595.3x841.9 | 2261 | 46546 B, 2p, 595.3x841.9pt, 5 vec, SSIM=0.9862, text=100.0%, 2.26ms vs 577ms Chrome |
| `135_vertical_rl_magazine_feature_spread` | PASS | 1 | 595.3x841.9 | 2910 | 53550 B, 1p, 595.3x841.9pt, 4 vec, SSIM=0.9906, text=100.0%, 2.91ms vs 548ms Chrome |
| `136_comprehensive_pass9_enterprise_packet` | PASS | 2 | 595.3x841.9 | 2980 | 51635 B, 2p, 595.3x841.9pt, 26 vec, SSIM=0.9791, text=100.0%, 2.98ms vs 696ms Chrome |
