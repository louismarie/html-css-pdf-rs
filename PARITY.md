# Parity Scoreboard — html-css-pdf-rs

Upstream target: `Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF)`

**Recorded Corpus Score:** `122/122` (100.0%)

### Live Headless Chromium Oracle Summary

- **Oracle binary:** `google-chrome`
- **Page count parity:** `122/122` (100% match = true)
- **MediaBox parity (±1 pt):** `122/122`
- **Mean visual SSIM (96 DPI rasterized):** `0.9829` (min `0.8450`)
- **Mean `pdftotext` token recall vs Chromium:** `99.78%`
- **Total corpus latency:** Rust `806.08 ms` vs Chromium `76616.8 ms` (**95.0x faster**)
- **Chromium peak RSS (mean per render):** `211.4 MB`

### Concurrent Gotenberg HTTP Load Benchmark (`html-css-pdf-rs serve`)

- **Endpoint:** `POST /forms/chromium/convert/html` (multipart/form-data A4 B2B invoice)
- **Concurrency:** `200 requests` across `8 threads` (`200/200` validated PDF 1.7 streams)
- **Throughput:** `488.5 PDFs/sec` (total `409.4 ms`)
- **Latency:** p50 `13.77 ms` · mean `15.14 ms` · p95 `29.06 ms` · p99 `34.27 ms`
- **Output size / Server peak RSS:** `34474 bytes` · `16.3 MB` peak RSS

| Case | Status | Pages | MediaBox (pt) | Time (us) | Detail |
|---|---|---:|---|---:|---|
| `01_a4_invoice_table` | PASS | 1 | 595.3x841.9 | 56004 | 35434 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9984, text=100.0%, 56.00ms vs 1428ms Chrome |
| `02_multipage_break` | PASS | 3 | 595.3x841.9 | 1208 | 18715 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9999, text=100.0%, 1.21ms vs 1078ms Chrome |
| `03_us_letter_report` | PASS | 1 | 612.0x792.0 | 19086 | 41344 B, 1p, 612.0x792.0pt, 2 vec, SSIM=0.9961, text=100.0%, 19.09ms vs 830ms Chrome |
| `04_a4_landscape_schedule` | PASS | 1 | 841.9x595.3 | 3965 | 31896 B, 1p, 841.9x595.3pt, 122 vec, SSIM=0.9993, text=100.0%, 3.96ms vs 886ms Chrome |
| `05_purchase_order_60rows_thead` | PASS | 2 | 595.3x841.9 | 18090 | 109106 B, 2p, 595.3x841.9pt, 1000 vec, SSIM=0.9952, text=100.0%, 18.09ms vs 746ms Chrome |
| `06_break_inside_avoid_cards` | PASS | 2 | 595.3x841.9 | 5829 | 43951 B, 2p, 595.3x841.9pt, 24 vec, SSIM=0.9759, text=100.0%, 5.83ms vs 1107ms Chrome |
| `07_flexbox_header_footer` | PASS | 1 | 595.3x841.9 | 1469 | 24599 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9986, text=100.0%, 1.47ms vs 695ms Chrome |
| `08_css_custom_properties_vars` | PASS | 1 | 595.3x841.9 | 1270 | 19281 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9997, text=100.0%, 1.27ms vs 887ms Chrome |
| `09_utf8_european_accents_currency` | PASS | 1 | 595.3x841.9 | 2008 | 30312 B, 1p, 595.3x841.9pt, 37 vec, SSIM=0.9986, text=100.0%, 2.01ms vs 927ms Chrome |
| `10_nested_borders_padding_colors` | PASS | 1 | 595.3x841.9 | 2816 | 23285 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9857, text=100.0%, 2.82ms vs 919ms Chrome |
| `11_colspan_financial_table` | PASS | 1 | 595.3x841.9 | 3630 | 30607 B, 1p, 595.3x841.9pt, 120 vec, SSIM=0.9997, text=100.0%, 3.63ms vs 758ms Chrome |
| `12_malformed_html_resilience` | PASS | 1 | 595.3x841.9 | 8975 | 26489 B, 1p, 595.3x841.9pt, 16 vec, SSIM=0.9882, text=100.0%, 8.97ms vs 653ms Chrome |
| `13_typography_lists_monospace` | PASS | 1 | 595.3x841.9 | 11353 | 40111 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9869, text=100.0%, 11.35ms vs 936ms Chrome |
| `14_cascade_specificity_important` | PASS | 1 | 595.3x841.9 | 4736 | 26839 B, 1p, 595.3x841.9pt, 62 vec, SSIM=0.9996, text=100.0%, 4.74ms vs 913ms Chrome |
| `15_at_page_margin_boxes_counters` | PASS | 2 | 595.3x841.9 | 1718 | 29270 B, 2p, 595.3x841.9pt, 10 vec, SSIM=0.9995, text=100.0%, 1.72ms vs 646ms Chrome |
| `16_stress_20page_invoice_batch` | PASS | 20 | 595.3x841.9 | 39984 | 192444 B, 20p, 595.3x841.9pt, 2020 vec, SSIM=0.9996, text=100.0%, 39.98ms vs 911ms Chrome |
| `17_invoice_png_logo_and_svg_chart` | PASS | 1 | 595.3x841.9 | 3484 | 40806 B, 1p, 595.3x841.9pt, 125 vec, SSIM=0.9908, text=100.0%, 3.48ms vs 1026ms Chrome |
| `18_jpeg_photo_catalog` | PASS | 1 | 595.3x841.9 | 1873 | 44401 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9862, text=100.0%, 1.87ms vs 567ms Chrome |
| `19_css_grid_kpi_dashboard` | PASS | 1 | 595.3x841.9 | 2899 | 42634 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9912, text=100.0%, 2.90ms vs 512ms Chrome |
| `20_position_absolute_stamp_and_page_counters` | PASS | 2 | 595.3x841.9 | 2113 | 54905 B, 2p, 595.3x841.9pt, 13 vec, SSIM=0.9944, text=100.0%, 2.11ms vs 488ms Chrome |
| `21_unicode_multilingual_ttf` | PASS | 1 | 595.3x841.9 | 4177 | 48580 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9952, text=100.0%, 4.18ms vs 494ms Chrome |
| `22_multipage_100row_ledger_thead_tfoot` | PASS | 3 | 595.3x841.9 | 19331 | 194335 B, 3p, 595.3x841.9pt, 2120 vec, SSIM=0.9954, text=100.0%, 19.33ms vs 634ms Chrome |
| `23_links_and_metadata` | PASS | 1 | 595.3x841.9 | 3220 | 36396 B, 1p, 595.3x841.9pt, 91 vec, SSIM=0.9887, text=100.0%, 3.22ms vs 492ms Chrome |
| `24_embedded_xml_attachment` | PASS | 1 | 595.3x841.9 | 2530 | 42768 B, 1p, 595.3x841.9pt, 70 vec, SSIM=0.9971, text=100.0%, 2.53ms vs 502ms Chrome |
| `25_at_font_face` | PASS | 1 | 595.3x841.9 | 4413 | 59395 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9895, text=100.0%, 4.41ms vs 489ms Chrome |
| `26_facturx_pdfa3_invoice` | PASS | 1 | 595.3x841.9 | 4824 | 60222 B, 1p, 595.3x841.9pt, 201 vec, SSIM=0.9901, text=100.0%, 4.82ms vs 469ms Chrome |
| `27_position_fixed_running_header_footer` | PASS | 4 | 595.3x841.9 | 4623 | 57600 B, 4p, 595.3x841.9pt, 20 vec, SSIM=0.9823, text=100.0%, 4.62ms vs 578ms Chrome |
| `28_table_rowspan_colspan_statement` | PASS | 1 | 595.3x841.9 | 2698 | 40068 B, 1p, 595.3x841.9pt, 173 vec, SSIM=0.9976, text=100.0%, 2.70ms vs 528ms Chrome |
| `29_rotated_watermark_and_opacity` | PASS | 1 | 595.3x841.9 | 1903 | 32434 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9966, text=97.0%, 1.90ms vs 479ms Chrome |
| `30_gradients_and_box_shadows` | PASS | 1 | 595.3x841.9 | 2260 | 43325 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9936, text=100.0%, 2.26ms vs 565ms Chrome |
| `31_overflow_hidden_clipping` | PASS | 1 | 595.3x841.9 | 2604 | 30045 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9937, text=100.0%, 2.60ms vs 638ms Chrome |
| `32_svg_complex_charts_and_paths` | PASS | 1 | 595.3x841.9 | 1716 | 29045 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9892, text=100.0%, 1.72ms vs 531ms Chrome |
| `33_toc_internal_anchor_links` | PASS | 3 | 595.3x841.9 | 1412 | 30959 B, 3p, 595.3x841.9pt, 11 vec, SSIM=0.9987, text=100.0%, 1.41ms vs 549ms Chrome |
| `34_complex_nested_flexbox_invoice` | PASS | 1 | 595.3x841.9 | 4279 | 51382 B, 1p, 595.3x841.9pt, 136 vec, SSIM=0.9828, text=100.0%, 4.28ms vs 859ms Chrome |
| `35_stress_50page_catalog` | PASS | 50 | 595.3x841.9 | 143697 | 971299 B, 50p, 595.3x841.9pt, 10650 vec, SSIM=0.9922, text=100.0%, 143.70ms vs 1165ms Chrome |
| `36_media_print_vs_screen` | PASS | 1 | 595.3x841.9 | 2267 | 42432 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9978, text=100.0%, 2.27ms vs 549ms Chrome |
| `37_dashed_dotted_double_borders` | PASS | 1 | 595.3x841.9 | 4008 | 35704 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9750, text=100.0%, 4.01ms vs 637ms Chrome |
| `38_text_decoration_transform_spacing` | PASS | 1 | 595.3x841.9 | 2492 | 31030 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9992, text=100.0%, 2.49ms vs 499ms Chrome |
| `39_whitespace_pre_and_ellipsis` | PASS | 1 | 595.3x841.9 | 2240 | 40629 B, 1p, 595.3x841.9pt, 13 vec, SSIM=0.9970, text=100.0%, 2.24ms vs 543ms Chrome |
| `40_flexbox_column_and_wrap` | PASS | 1 | 595.3x841.9 | 2752 | 42741 B, 1p, 595.3x841.9pt, 47 vec, SSIM=0.9913, text=100.0%, 2.75ms vs 519ms Chrome |
| `41_multicolumn_terms_sheet` | PASS | 1 | 595.3x841.9 | 3151 | 42949 B, 1p, 595.3x841.9pt, 2 vec, SSIM=0.9957, text=100.0%, 3.15ms vs 496ms Chrome |
| `42_css_counters_legal_contract` | PASS | 2 | 595.3x841.9 | 1948 | 37645 B, 2p, 595.3x841.9pt, 1 vec, SSIM=0.9980, text=100.0%, 1.95ms vs 481ms Chrome |
| `43_background_image_certificate` | PASS | 1 | 595.3x841.9 | 2491 | 32274 B, 1p, 595.3x841.9pt, 3 vec, SSIM=0.9869, text=100.0%, 2.49ms vs 500ms Chrome |
| `44_separate_border_spacing_table` | PASS | 1 | 595.3x841.9 | 3127 | 48619 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9852, text=100.0%, 3.13ms vs 465ms Chrome |
| `45_dense_b2b_french_quote` | PASS | 2 | 595.3x841.9 | 7469 | 83596 B, 2p, 595.3x841.9pt, 262 vec, SSIM=0.9858, text=100.0%, 7.47ms vs 585ms Chrome |
| `46_medical_lab_report` | PASS | 1 | 595.3x841.9 | 8491 | 66262 B, 1p, 595.3x841.9pt, 247 vec, SSIM=0.9524, text=100.0%, 8.49ms vs 561ms Chrome |
| `47_logistics_packing_manifest` | PASS | 2 | 841.9x595.3 | 20790 | 151650 B, 2p, 841.9x595.3pt, 1403 vec, SSIM=0.9957, text=100.0%, 20.79ms vs 558ms Chrome |
| `48_bookmarks_technical_manual` | PASS | 6 | 595.3x841.9 | 4458 | 67227 B, 6p, 595.3x841.9pt, 32 vec, SSIM=0.9912, text=100.0%, 4.46ms vs 526ms Chrome |
| `49_paginated_pos_rel_abs` | PASS | 2 | 595.3x841.9 | 4516 | 41546 B, 2p, 595.3x841.9pt, 38 vec, SSIM=0.9788, text=100.0%, 4.52ms vs 493ms Chrome |
| `50_calc_nth_child_zebra_iban_wrap` | PASS | 1 | 595.3x841.9 | 3294 | 60148 B, 1p, 595.3x841.9pt, 178 vec, SSIM=0.9731, text=100.0%, 3.29ms vs 536ms Chrome |
| `51_adversarial_resilience_corrupt_img_and_selectors` | PASS | 1 | 595.3x841.9 | 1609 | 29227 B, 1p, 595.3x841.9pt, 9 vec, SSIM=0.9856, text=96.8%, 1.61ms vs 454ms Chrome |
| `52_multipage_saas_invoice_thead_tfoot_qr_page_counters` | PASS | 3 | 595.3x841.9 | 22631 | 180458 B, 3p, 595.3x841.9pt, 1153 vec, SSIM=0.9522, text=100.0%, 22.63ms vs 761ms Chrome |
| `53_financial_quarterly_report_svg_bar_line_donut` | PASS | 1 | 595.3x841.9 | 3580 | 52306 B, 1p, 595.3x841.9pt, 35 vec, SSIM=0.9805, text=100.0%, 3.58ms vs 723ms Chrome |
| `54_thermal_shipping_label_4x6_code128_barcode` | PASS | 1 | 288.0x432.0 | 3400 | 53840 B, 1p, 288.0x432.0pt, 122 vec, SSIM=0.9730, text=100.0%, 3.40ms vs 674ms Chrome |
| `55_float_letterhead_and_clear_both_receipt` | PASS | 1 | 595.3x841.9 | 2993 | 39870 B, 1p, 595.3x841.9pt, 50 vec, SSIM=0.9890, text=100.0%, 2.99ms vs 614ms Chrome |
| `56_named_landscape_appendix_first_cover_break_after_avoid` | PASS | 3 | 595.3x841.9 | 4277 | 74903 B, 3p, 595.3x841.9pt, 170 vec, SSIM=0.9912, text=100.0%, 4.28ms vs 523ms Chrome |
| `57_unicode_currency_european_typography_stress` | PASS | 1 | 595.3x841.9 | 8775 | 75327 B, 1p, 595.3x841.9pt, 105 vec, SSIM=0.9832, text=100.0%, 8.78ms vs 744ms Chrome |
| `58_at_page_left_right_book_spread_margins` | PASS | 3 | 595.3x841.9 | 1368 | 32159 B, 3p, 595.3x841.9pt, 0 vec, SSIM=0.9981, text=100.0%, 1.37ms vs 593ms Chrome |
| `59_svg_nested_transforms_and_rotated_axis_charts` | PASS | 1 | 595.3x841.9 | 1384 | 28440 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9852, text=100.0%, 1.38ms vs 563ms Chrome |
| `60_boarding_pass_and_event_ticket_cutlines` | PASS | 1 | 595.3x419.5 | 3872 | 43380 B, 1p, 595.3x419.5pt, 112 vec, SSIM=0.9788, text=100.0%, 3.87ms vs 560ms Chrome |
| `61_float_three_column_magazine_and_callout_wrap` | PASS | 1 | 595.3x841.9 | 3474 | 43874 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9872, text=100.0%, 3.47ms vs 581ms Chrome |
| `62_hr_employment_offer_letter_margin_boxes` | PASS | 2 | 612.0x792.0 | 2611 | 51135 B, 2p, 612.0x792.0pt, 57 vec, SSIM=0.9964, text=100.0%, 2.61ms vs 735ms Chrome |
| `63_bank_monthly_statement_repeating_thead_tfoot` | PASS | 4 | 595.3x841.9 | 36466 | 191452 B, 4p, 595.3x841.9pt, 1325 vec, SSIM=0.9645, text=100.0%, 36.47ms vs 741ms Chrome |
| `64_pharma_batch_certificate_of_analysis_pdfa3` | PASS | 1 | 595.3x841.9 | 5195 | 60058 B, 1p, 595.3x841.9pt, 138 vec, SSIM=0.9901, text=100.0%, 5.20ms vs 740ms Chrome |
| `65_real_estate_rental_lease_break_after_avoid` | PASS | 3 | 595.3x841.9 | 7110 | 66222 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9796, text=100.0%, 7.11ms vs 558ms Chrome |
| `66_manufacturing_work_order_svg_diagram_and_bom` | PASS | 1 | 595.3x841.9 | 3731 | 61986 B, 1p, 595.3x841.9pt, 169 vec, SSIM=0.9798, text=100.0%, 3.73ms vs 684ms Chrome |
| `67_css_vars_tailwind_design_tokens_dashboard` | PASS | 1 | 595.3x841.9 | 2557 | 46520 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9922, text=100.0%, 2.56ms vs 563ms Chrome |
| `68_modern_product_catalog_shadows_object_fit_zindex` | PASS | 1 | 595.3x841.9 | 5400 | 54953 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9884, text=100.0%, 5.40ms vs 735ms Chrome |
| `69_interactive_handbook_links_toc_outlines_metadata` | PASS | 3 | 595.3x841.9 | 3188 | 44515 B, 3p, 595.3x841.9pt, 20 vec, SSIM=0.9975, text=100.0%, 3.19ms vs 708ms Chrome |
| `70_at_font_face_data_uri_embedded_ttf` | PASS | 1 | 595.3x841.9 | 2282 | 48386 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9858, text=100.0%, 2.28ms vs 672ms Chrome |
| `71_multipage_saas_billing_statement_vars_and_links` | PASS | 3 | 595.3x841.9 | 16445 | 144385 B, 3p, 595.3x841.9pt, 903 vec, SSIM=0.9480, text=100.0%, 16.45ms vs 579ms Chrome |
| `72_executive_resume_cv_two_column_grid` | PASS | 1 | 595.3x841.9 | 3809 | 44038 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9865, text=100.0%, 3.81ms vs 744ms Chrome |
| `73_legal_sla_contract_multipage_counters_anchors` | PASS | 3 | 595.3x841.9 | 8488 | 89457 B, 3p, 595.3x841.9pt, 98 vec, SSIM=0.9606, text=100.0%, 8.49ms vs 508ms Chrome |
| `74_multi_chart_board_deck_landscape` | PASS | 3 | 841.9x595.3 | 4931 | 70634 B, 3p, 841.9x595.3pt, 80 vec, SSIM=0.9922, text=100.0%, 4.93ms vs 636ms Chrome |
| `75_whitespace_nowrap_pre_line_code_changelog` | PASS | 1 | 595.3x841.9 | 2017 | 46282 B, 1p, 595.3x841.9pt, 46 vec, SSIM=0.9750, text=100.0%, 2.02ms vs 515ms Chrome |
| `76_z_index_stacking_layers_and_inset_shadows` | PASS | 1 | 595.3x841.9 | 2812 | 40706 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9958, text=100.0%, 2.81ms vs 513ms Chrome |
| `77_aspect_ratio_gallery_and_object_fit_modes` | PASS | 1 | 595.3x841.9 | 2350 | 28256 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9874, text=100.0%, 2.35ms vs 468ms Chrome |
| `78_insurance_policy_schedule_multipage_tables` | PASS | 2 | 595.3x841.9 | 11589 | 97155 B, 2p, 595.3x841.9pt, 611 vec, SSIM=0.9945, text=100.0%, 11.59ms vs 739ms Chrome |
| `79_academic_research_paper_two_column_footnotes` | PASS | 1 | 595.3x841.9 | 7633 | 54044 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9687, text=100.0%, 7.63ms vs 671ms Chrome |
| `80_restaurant_tasting_menu_elegant_serif_borders` | PASS | 1 | 595.3x841.9 | 2212 | 36302 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9861, text=100.0%, 2.21ms vs 543ms Chrome |
| `81_devops_incident_postmortem_timeline_report` | PASS | 1 | 595.3x841.9 | 2531 | 37709 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9929, text=100.0%, 2.53ms vs 507ms Chrome |
| `82_quarterly_investor_newsletter_mixed_portrait_landscape` | PASS | 2 | 595.3x841.9 | 4134 | 65673 B, 2p, 595.3x841.9pt, 204 vec, SSIM=0.9914, text=100.0%, 4.13ms vs 584ms Chrome |
| `83_transform_diagonal_watermark_invoice` | PASS | 2 | 595.3x841.9 | 8256 | 65894 B, 2p, 595.3x841.9pt, 380 vec, SSIM=0.9774, text=100.0%, 8.26ms vs 581ms Chrome |
| `84_rotated_corner_ribbon_and_callout_badges` | PASS | 1 | 595.3x841.9 | 2085 | 34206 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9954, text=100.0%, 2.08ms vs 529ms Chrome |
| `85_rotated_table_headers_matrix` | PASS | 1 | 595.3x841.9 | 2652 | 36099 B, 1p, 595.3x841.9pt, 107 vec, SSIM=0.9881, text=91.8%, 2.65ms vs 563ms Chrome |
| `86_multistop_linear_gradient_hero_report` | PASS | 1 | 595.3x841.9 | 2284 | 35252 B, 1p, 595.3x841.9pt, 7 vec, SSIM=0.9874, text=100.0%, 2.28ms vs 459ms Chrome |
| `87_radial_gradient_spotlight_cards` | PASS | 1 | 595.3x841.9 | 1673 | 28929 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9895, text=100.0%, 1.67ms vs 510ms Chrome |
| `88_table_colgroup_and_caption_top_bottom` | PASS | 1 | 595.3x841.9 | 4064 | 52687 B, 1p, 595.3x841.9pt, 175 vec, SSIM=0.9954, text=100.0%, 4.06ms vs 512ms Chrome |
| `89_scientific_chemistry_sup_sub_formulas` | PASS | 1 | 595.3x841.9 | 2632 | 64102 B, 1p, 595.3x841.9pt, 80 vec, SSIM=0.9493, text=100.0%, 2.63ms vs 710ms Chrome |
| `90_definition_list_api_spec_sheet` | PASS | 1 | 595.3x841.9 | 2690 | 60600 B, 1p, 595.3x841.9pt, 22 vec, SSIM=0.9615, text=100.0%, 2.69ms vs 539ms Chrome |
| `91_typography_pricing_strikethrough_spacing` | PASS | 1 | 595.3x841.9 | 3348 | 33608 B, 1p, 595.3x841.9pt, 74 vec, SSIM=0.9970, text=100.0%, 3.35ms vs 568ms Chrome |
| `92_legal_agreement_full_list_styles` | PASS | 1 | 595.3x841.9 | 2116 | 38517 B, 1p, 595.3x841.9pt, 5 vec, SSIM=0.9876, text=100.0%, 2.12ms vs 588ms Chrome |
| `93_saas_annual_report_multipage` | PASS | 3 | 595.3x841.9 | 3809 | 62330 B, 3p, 595.3x841.9pt, 85 vec, SSIM=0.9939, text=100.0%, 3.81ms vs 624ms Chrome |
| `94_clinical_lab_panel_sup_sub_ranges` | PASS | 1 | 595.3x841.9 | 2900 | 40268 B, 1p, 595.3x841.9pt, 93 vec, SSIM=0.9580, text=100.0%, 2.90ms vs 621ms Chrome |
| `95_airline_boarding_pass_gradient_barcode` | PASS | 1 | 595.3x419.5 | 3157 | 36524 B, 1p, 595.3x419.5pt, 28 vec, SSIM=0.9800, text=96.2%, 3.16ms vs 721ms Chrome |
| `96_academic_diploma_certificate_radial_seal` | PASS | 1 | 841.9x595.3 | 2156 | 40621 B, 1p, 841.9x595.3pt, 14 vec, SSIM=0.9823, text=100.0%, 2.16ms vs 501ms Chrome |
| `97_real_estate_property_brochure_grid_gradients` | PASS | 1 | 595.3x841.9 | 2269 | 33834 B, 1p, 595.3x841.9pt, 5 vec, SSIM=0.9903, text=100.0%, 2.27ms vs 603ms Chrome |
| `98_ecommerce_wholesale_catalog_discounts` | PASS | 1 | 595.3x841.9 | 3774 | 44356 B, 1p, 595.3x841.9pt, 103 vec, SSIM=0.9907, text=99.2%, 3.77ms vs 571ms Chrome |
| `99_engineering_rfc_spec_dl_lists_sup` | PASS | 2 | 595.3x841.9 | 2946 | 57907 B, 2p, 595.3x841.9pt, 7 vec, SSIM=0.9837, text=100.0%, 2.95ms vs 488ms Chrome |
| `100_quarterly_tax_filing_colgroup_watermark` | PASS | 2 | 595.3x841.9 | 9129 | 96483 B, 2p, 595.3x841.9pt, 728 vec, SSIM=0.9941, text=99.1%, 9.13ms vs 484ms Chrome |
| `101_pharmaceutical_dosage_guide_sub_sup_dl` | PASS | 1 | 595.3x841.9 | 2165 | 39464 B, 1p, 595.3x841.9pt, 69 vec, SSIM=0.9779, text=100.0%, 2.17ms vs 545ms Chrome |
| `102_executive_conference_badge_and_schedule` | PASS | 1 | 595.3x841.9 | 2751 | 42947 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9968, text=100.0%, 2.75ms vs 554ms Chrome |
| `103_grid_template_areas_executive_dashboard` | PASS | 1 | 595.3x841.9 | 2992 | 40305 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9962, text=100.0%, 2.99ms vs 582ms Chrome |
| `104_grid_auto_fit_minmax_responsive_cards` | PASS | 1 | 595.3x841.9 | 2704 | 49274 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9974, text=100.0%, 2.70ms vs 533ms Chrome |
| `105_grid_explicit_row_span_justify_align_self` | PASS | 1 | 595.3x841.9 | 2422 | 47217 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9933, text=100.0%, 2.42ms vs 489ms Chrome |
| `106_flexbox_order_align_self_priority_board` | PASS | 1 | 595.3x841.9 | 2088 | 40548 B, 1p, 595.3x841.9pt, 31 vec, SSIM=0.9714, text=100.0%, 2.09ms vs 773ms Chrome |
| `107_printable_w9_tax_form_controls` | PASS | 1 | 595.3x841.9 | 4495 | 49914 B, 1p, 595.3x841.9pt, 46 vec, SSIM=0.8450, text=98.9%, 4.50ms vs 609ms Chrome |
| `108_medical_patient_intake_form_and_progress` | PASS | 1 | 595.3x841.9 | 5679 | 50232 B, 1p, 595.3x841.9pt, 52 vec, SSIM=0.8857, text=99.1%, 5.68ms vs 680ms Chrome |
| `109_hr_onboarding_checklist_form_controls` | PASS | 1 | 595.3x841.9 | 2672 | 44823 B, 1p, 595.3x841.9pt, 44 vec, SSIM=0.9348, text=99.1%, 2.67ms vs 540ms Chrome |
| `110_svg_defs_symbol_use_icon_dashboard` | PASS | 1 | 595.3x841.9 | 2814 | 52538 B, 1p, 595.3x841.9pt, 40 vec, SSIM=0.9775, text=100.0%, 2.81ms vs 713ms Chrome |
| `111_svg_clippath_masked_chart_and_dashoffset` | PASS | 1 | 595.3x841.9 | 2604 | 41711 B, 1p, 595.3x841.9pt, 40 vec, SSIM=0.9894, text=100.0%, 2.60ms vs 546ms Chrome |
| `112_css_background_size_position_repeat_hero` | PASS | 1 | 595.3x841.9 | 3005 | 53008 B, 1p, 595.3x841.9pt, 144 vec, SSIM=0.9652, text=100.0%, 3.00ms vs 572ms Chrome |
| `113_css_outline_offset_callout_and_focus_cards` | PASS | 1 | 595.3x841.9 | 1637 | 46653 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9768, text=100.0%, 1.64ms vs 640ms Chrome |
| `114_restaurant_tasting_menu_grid_and_ornaments` | PASS | 1 | 595.3x841.9 | 2456 | 48533 B, 1p, 595.3x841.9pt, 21 vec, SSIM=0.9821, text=100.0%, 2.46ms vs 539ms Chrome |
| `115_event_ticket_qr_perforation_and_stub` | PASS | 1 | 595.3x841.9 | 3199 | 40425 B, 1p, 595.3x841.9pt, 25 vec, SSIM=0.9807, text=100.0%, 3.20ms vs 548ms Chrome |
| `116_saas_enterprise_contract_signature_boxes` | PASS | 2 | 595.3x841.9 | 5864 | 73000 B, 2p, 595.3x841.9pt, 42 vec, SSIM=0.9044, text=99.5%, 5.86ms vs 540ms Chrome |
| `117_multipage_inventory_packing_manifest` | PASS | 2 | 595.3x841.9 | 13569 | 153030 B, 2p, 595.3x841.9pt, 752 vec, SSIM=0.9788, text=100.0%, 13.57ms vs 558ms Chrome |
| `118_magazine_editorial_spread_grid_areas` | PASS | 1 | 595.3x841.9 | 3258 | 72405 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9889, text=99.1%, 3.26ms vs 510ms Chrome |
| `119_software_release_scorecard_svg_rings_and_meters` | PASS | 1 | 595.3x841.9 | 1805 | 38042 B, 1p, 595.3x841.9pt, 31 vec, SSIM=0.9844, text=100.0%, 1.80ms vs 438ms Chrome |
| `120_corporate_expense_reimbursement_form` | PASS | 1 | 595.3x841.9 | 4855 | 53044 B, 1p, 595.3x841.9pt, 134 vec, SSIM=0.9224, text=97.8%, 4.86ms vs 586ms Chrome |
| `121_real_estate_property_brochure_bg_and_grid` | PASS | 1 | 595.3x841.9 | 2361 | 41494 B, 1p, 595.3x841.9pt, 48 vec, SSIM=0.9929, text=100.0%, 2.36ms vs 527ms Chrome |
| `122_comprehensive_pass8_kitchen_sink` | PASS | 2 | 595.3x841.9 | 4200 | 66741 B, 2p, 595.3x841.9pt, 88 vec, SSIM=0.9400, text=99.2%, 4.20ms vs 651ms Chrome |
