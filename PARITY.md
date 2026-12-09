# Parity Scoreboard — html-css-pdf-rs

Upstream target: `Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF)`

**Recorded Corpus Score:** `102/102` (100.0%)

### Live Headless Chromium Oracle Summary

- **Oracle binary:** `google-chrome`
- **Page count parity:** `102/102` (100% match = true)
- **MediaBox parity (±1 pt):** `102/102`
- **Mean visual SSIM (96 DPI rasterized):** `0.9873` (min `0.9480`)
- **Mean `pdftotext` token recall vs Chromium:** `99.80%`
- **Total corpus latency:** Rust `763.82 ms` vs Chromium `104578.4 ms` (**136.9x faster**)
- **Chromium peak RSS (mean per render):** `210.9 MB`

### Concurrent Gotenberg HTTP Load Benchmark (`html-css-pdf-rs serve`)

- **Endpoint:** `POST /forms/chromium/convert/html` (multipart/form-data A4 B2B invoice)
- **Concurrency:** `200 requests` across `8 threads` (`200/200` validated PDF 1.7 streams)
- **Throughput:** `488.5 PDFs/sec` (total `409.4 ms`)
- **Latency:** p50 `13.77 ms` · mean `15.14 ms` · p95 `29.06 ms` · p99 `34.27 ms`
- **Output size / Server peak RSS:** `34474 bytes` · `16.3 MB` peak RSS

| Case | Status | Pages | MediaBox (pt) | Time (us) | Detail |
|---|---|---:|---|---:|---|
| `01_a4_invoice_table` | PASS | 1 | 595.3x841.9 | 25388 | 35434 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9984, text=100.0%, 25.39ms vs 1308ms Chrome |
| `02_multipage_break` | PASS | 3 | 595.3x841.9 | 1399 | 18715 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9999, text=100.0%, 1.40ms vs 1012ms Chrome |
| `03_us_letter_report` | PASS | 1 | 612.0x792.0 | 15924 | 41344 B, 1p, 612.0x792.0pt, 2 vec, SSIM=0.9961, text=100.0%, 15.92ms vs 1184ms Chrome |
| `04_a4_landscape_schedule` | PASS | 1 | 841.9x595.3 | 6167 | 31896 B, 1p, 841.9x595.3pt, 122 vec, SSIM=0.9993, text=100.0%, 6.17ms vs 1082ms Chrome |
| `05_purchase_order_60rows_thead` | PASS | 2 | 595.3x841.9 | 25429 | 109106 B, 2p, 595.3x841.9pt, 1000 vec, SSIM=0.9952, text=100.0%, 25.43ms vs 1086ms Chrome |
| `06_break_inside_avoid_cards` | PASS | 2 | 595.3x841.9 | 5573 | 43951 B, 2p, 595.3x841.9pt, 24 vec, SSIM=0.9759, text=100.0%, 5.57ms vs 1198ms Chrome |
| `07_flexbox_header_footer` | PASS | 1 | 595.3x841.9 | 2885 | 24599 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9986, text=100.0%, 2.88ms vs 1372ms Chrome |
| `08_css_custom_properties_vars` | PASS | 1 | 595.3x841.9 | 1248 | 19281 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9997, text=100.0%, 1.25ms vs 1124ms Chrome |
| `09_utf8_european_accents_currency` | PASS | 1 | 595.3x841.9 | 2237 | 30312 B, 1p, 595.3x841.9pt, 37 vec, SSIM=0.9986, text=100.0%, 2.24ms vs 1261ms Chrome |
| `10_nested_borders_padding_colors` | PASS | 1 | 595.3x841.9 | 2304 | 23285 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9857, text=100.0%, 2.30ms vs 1206ms Chrome |
| `11_colspan_financial_table` | PASS | 1 | 595.3x841.9 | 4472 | 30607 B, 1p, 595.3x841.9pt, 120 vec, SSIM=0.9997, text=100.0%, 4.47ms vs 1153ms Chrome |
| `12_malformed_html_resilience` | PASS | 1 | 595.3x841.9 | 9810 | 26489 B, 1p, 595.3x841.9pt, 16 vec, SSIM=0.9882, text=100.0%, 9.81ms vs 1289ms Chrome |
| `13_typography_lists_monospace` | PASS | 1 | 595.3x841.9 | 17320 | 40111 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9869, text=100.0%, 17.32ms vs 1187ms Chrome |
| `14_cascade_specificity_important` | PASS | 1 | 595.3x841.9 | 2788 | 26839 B, 1p, 595.3x841.9pt, 62 vec, SSIM=0.9996, text=100.0%, 2.79ms vs 1402ms Chrome |
| `15_at_page_margin_boxes_counters` | PASS | 2 | 595.3x841.9 | 2328 | 29270 B, 2p, 595.3x841.9pt, 10 vec, SSIM=0.9995, text=100.0%, 2.33ms vs 1271ms Chrome |
| `16_stress_20page_invoice_batch` | PASS | 20 | 595.3x841.9 | 47500 | 192444 B, 20p, 595.3x841.9pt, 2020 vec, SSIM=0.9996, text=100.0%, 47.50ms vs 1389ms Chrome |
| `17_invoice_png_logo_and_svg_chart` | PASS | 1 | 595.3x841.9 | 6251 | 40806 B, 1p, 595.3x841.9pt, 125 vec, SSIM=0.9908, text=100.0%, 6.25ms vs 1108ms Chrome |
| `18_jpeg_photo_catalog` | PASS | 1 | 595.3x841.9 | 4819 | 44401 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9862, text=100.0%, 4.82ms vs 1152ms Chrome |
| `19_css_grid_kpi_dashboard` | PASS | 1 | 595.3x841.9 | 4681 | 42634 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9912, text=100.0%, 4.68ms vs 1166ms Chrome |
| `20_position_absolute_stamp_and_page_counters` | PASS | 2 | 595.3x841.9 | 4312 | 54905 B, 2p, 595.3x841.9pt, 13 vec, SSIM=0.9944, text=100.0%, 4.31ms vs 1313ms Chrome |
| `21_unicode_multilingual_ttf` | PASS | 1 | 595.3x841.9 | 4973 | 48580 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9952, text=100.0%, 4.97ms vs 612ms Chrome |
| `22_multipage_100row_ledger_thead_tfoot` | PASS | 3 | 595.3x841.9 | 31108 | 194335 B, 3p, 595.3x841.9pt, 2120 vec, SSIM=0.9954, text=100.0%, 31.11ms vs 763ms Chrome |
| `23_links_and_metadata` | PASS | 1 | 595.3x841.9 | 3529 | 36396 B, 1p, 595.3x841.9pt, 91 vec, SSIM=0.9887, text=100.0%, 3.53ms vs 724ms Chrome |
| `24_embedded_xml_attachment` | PASS | 1 | 595.3x841.9 | 2836 | 42768 B, 1p, 595.3x841.9pt, 70 vec, SSIM=0.9971, text=100.0%, 2.84ms vs 10016ms Chrome |
| `25_at_font_face` | PASS | 1 | 595.3x841.9 | 4659 | 59395 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9895, text=100.0%, 4.66ms vs 730ms Chrome |
| `26_facturx_pdfa3_invoice` | PASS | 1 | 595.3x841.9 | 5152 | 60222 B, 1p, 595.3x841.9pt, 201 vec, SSIM=0.9901, text=100.0%, 5.15ms vs 880ms Chrome |
| `27_position_fixed_running_header_footer` | PASS | 4 | 595.3x841.9 | 6462 | 57600 B, 4p, 595.3x841.9pt, 20 vec, SSIM=0.9823, text=100.0%, 6.46ms vs 1092ms Chrome |
| `28_table_rowspan_colspan_statement` | PASS | 1 | 595.3x841.9 | 2654 | 40068 B, 1p, 595.3x841.9pt, 173 vec, SSIM=0.9976, text=100.0%, 2.65ms vs 1154ms Chrome |
| `29_rotated_watermark_and_opacity` | PASS | 1 | 595.3x841.9 | 2377 | 32434 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9966, text=97.0%, 2.38ms vs 1097ms Chrome |
| `30_gradients_and_box_shadows` | PASS | 1 | 595.3x841.9 | 3886 | 43325 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9936, text=100.0%, 3.89ms vs 1147ms Chrome |
| `31_overflow_hidden_clipping` | PASS | 1 | 595.3x841.9 | 2026 | 30045 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9937, text=100.0%, 2.03ms vs 686ms Chrome |
| `32_svg_complex_charts_and_paths` | PASS | 1 | 595.3x841.9 | 3328 | 29045 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9892, text=100.0%, 3.33ms vs 1017ms Chrome |
| `33_toc_internal_anchor_links` | PASS | 3 | 595.3x841.9 | 2561 | 30959 B, 3p, 595.3x841.9pt, 11 vec, SSIM=0.9987, text=100.0%, 2.56ms vs 2683ms Chrome |
| `34_complex_nested_flexbox_invoice` | PASS | 1 | 595.3x841.9 | 4213 | 51382 B, 1p, 595.3x841.9pt, 136 vec, SSIM=0.9828, text=100.0%, 4.21ms vs 727ms Chrome |
| `35_stress_50page_catalog` | PASS | 50 | 595.3x841.9 | 107227 | 971299 B, 50p, 595.3x841.9pt, 10650 vec, SSIM=0.9922, text=100.0%, 107.23ms vs 2697ms Chrome |
| `36_media_print_vs_screen` | PASS | 1 | 595.3x841.9 | 3277 | 42432 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9978, text=100.0%, 3.28ms vs 1219ms Chrome |
| `37_dashed_dotted_double_borders` | PASS | 1 | 595.3x841.9 | 3746 | 35704 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9750, text=100.0%, 3.75ms vs 622ms Chrome |
| `38_text_decoration_transform_spacing` | PASS | 1 | 595.3x841.9 | 2447 | 31030 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9992, text=100.0%, 2.45ms vs 819ms Chrome |
| `39_whitespace_pre_and_ellipsis` | PASS | 1 | 595.3x841.9 | 1648 | 40629 B, 1p, 595.3x841.9pt, 13 vec, SSIM=0.9970, text=100.0%, 1.65ms vs 642ms Chrome |
| `40_flexbox_column_and_wrap` | PASS | 1 | 595.3x841.9 | 3167 | 42741 B, 1p, 595.3x841.9pt, 47 vec, SSIM=0.9913, text=100.0%, 3.17ms vs 769ms Chrome |
| `41_multicolumn_terms_sheet` | PASS | 1 | 595.3x841.9 | 3100 | 42949 B, 1p, 595.3x841.9pt, 2 vec, SSIM=0.9957, text=100.0%, 3.10ms vs 683ms Chrome |
| `42_css_counters_legal_contract` | PASS | 2 | 595.3x841.9 | 2659 | 37645 B, 2p, 595.3x841.9pt, 1 vec, SSIM=0.9980, text=100.0%, 2.66ms vs 925ms Chrome |
| `43_background_image_certificate` | PASS | 1 | 595.3x841.9 | 3933 | 32266 B, 1p, 595.3x841.9pt, 3 vec, SSIM=0.9869, text=100.0%, 3.93ms vs 1010ms Chrome |
| `44_separate_border_spacing_table` | PASS | 1 | 595.3x841.9 | 4596 | 48619 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9852, text=100.0%, 4.60ms vs 1186ms Chrome |
| `45_dense_b2b_french_quote` | PASS | 2 | 595.3x841.9 | 9256 | 83596 B, 2p, 595.3x841.9pt, 262 vec, SSIM=0.9858, text=100.0%, 9.26ms vs 1045ms Chrome |
| `46_medical_lab_report` | PASS | 1 | 595.3x841.9 | 8457 | 66262 B, 1p, 595.3x841.9pt, 247 vec, SSIM=0.9524, text=100.0%, 8.46ms vs 781ms Chrome |
| `47_logistics_packing_manifest` | PASS | 2 | 841.9x595.3 | 21965 | 151650 B, 2p, 841.9x595.3pt, 1403 vec, SSIM=0.9957, text=100.0%, 21.96ms vs 709ms Chrome |
| `48_bookmarks_technical_manual` | PASS | 6 | 595.3x841.9 | 8268 | 67227 B, 6p, 595.3x841.9pt, 32 vec, SSIM=0.9912, text=100.0%, 8.27ms vs 1102ms Chrome |
| `49_paginated_pos_rel_abs` | PASS | 2 | 595.3x841.9 | 3506 | 41546 B, 2p, 595.3x841.9pt, 38 vec, SSIM=0.9788, text=100.0%, 3.51ms vs 650ms Chrome |
| `50_calc_nth_child_zebra_iban_wrap` | PASS | 1 | 595.3x841.9 | 5504 | 60148 B, 1p, 595.3x841.9pt, 178 vec, SSIM=0.9731, text=100.0%, 5.50ms vs 651ms Chrome |
| `51_adversarial_resilience_corrupt_img_and_selectors` | PASS | 1 | 595.3x841.9 | 1930 | 29227 B, 1p, 595.3x841.9pt, 9 vec, SSIM=0.9856, text=96.8%, 1.93ms vs 772ms Chrome |
| `52_multipage_saas_invoice_thead_tfoot_qr_page_counters` | PASS | 3 | 595.3x841.9 | 23963 | 180458 B, 3p, 595.3x841.9pt, 1153 vec, SSIM=0.9522, text=100.0%, 23.96ms vs 697ms Chrome |
| `53_financial_quarterly_report_svg_bar_line_donut` | PASS | 1 | 595.3x841.9 | 3555 | 52306 B, 1p, 595.3x841.9pt, 35 vec, SSIM=0.9805, text=100.0%, 3.56ms vs 702ms Chrome |
| `54_thermal_shipping_label_4x6_code128_barcode` | PASS | 1 | 288.0x432.0 | 4879 | 53840 B, 1p, 288.0x432.0pt, 122 vec, SSIM=0.9730, text=100.0%, 4.88ms vs 1000ms Chrome |
| `55_float_letterhead_and_clear_both_receipt` | PASS | 1 | 595.3x841.9 | 3712 | 39870 B, 1p, 595.3x841.9pt, 50 vec, SSIM=0.9890, text=100.0%, 3.71ms vs 682ms Chrome |
| `56_named_landscape_appendix_first_cover_break_after_avoid` | PASS | 3 | 595.3x841.9 | 7494 | 74903 B, 3p, 595.3x841.9pt, 170 vec, SSIM=0.9912, text=100.0%, 7.49ms vs 744ms Chrome |
| `57_unicode_currency_european_typography_stress` | PASS | 1 | 595.3x841.9 | 8397 | 75327 B, 1p, 595.3x841.9pt, 105 vec, SSIM=0.9832, text=100.0%, 8.40ms vs 657ms Chrome |
| `58_at_page_left_right_book_spread_margins` | PASS | 3 | 595.3x841.9 | 1432 | 32159 B, 3p, 595.3x841.9pt, 0 vec, SSIM=0.9981, text=100.0%, 1.43ms vs 698ms Chrome |
| `59_svg_nested_transforms_and_rotated_axis_charts` | PASS | 1 | 595.3x841.9 | 1813 | 28440 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9852, text=100.0%, 1.81ms vs 744ms Chrome |
| `60_boarding_pass_and_event_ticket_cutlines` | PASS | 1 | 595.3x419.5 | 3596 | 43380 B, 1p, 595.3x419.5pt, 112 vec, SSIM=0.9788, text=100.0%, 3.60ms vs 671ms Chrome |
| `61_float_three_column_magazine_and_callout_wrap` | PASS | 1 | 595.3x841.9 | 2866 | 43874 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9872, text=100.0%, 2.87ms vs 852ms Chrome |
| `62_hr_employment_offer_letter_margin_boxes` | PASS | 2 | 612.0x792.0 | 4071 | 51135 B, 2p, 612.0x792.0pt, 57 vec, SSIM=0.9964, text=100.0%, 4.07ms vs 670ms Chrome |
| `63_bank_monthly_statement_repeating_thead_tfoot` | PASS | 4 | 595.3x841.9 | 31189 | 191452 B, 4p, 595.3x841.9pt, 1325 vec, SSIM=0.9645, text=100.0%, 31.19ms vs 797ms Chrome |
| `64_pharma_batch_certificate_of_analysis_pdfa3` | PASS | 1 | 595.3x841.9 | 4271 | 60058 B, 1p, 595.3x841.9pt, 138 vec, SSIM=0.9901, text=100.0%, 4.27ms vs 749ms Chrome |
| `65_real_estate_rental_lease_break_after_avoid` | PASS | 3 | 595.3x841.9 | 17095 | 66222 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9796, text=100.0%, 17.09ms vs 1662ms Chrome |
| `66_manufacturing_work_order_svg_diagram_and_bom` | PASS | 1 | 595.3x841.9 | 3593 | 61986 B, 1p, 595.3x841.9pt, 169 vec, SSIM=0.9798, text=100.0%, 3.59ms vs 770ms Chrome |
| `67_css_vars_tailwind_design_tokens_dashboard` | PASS | 1 | 595.3x841.9 | 3588 | 46520 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9922, text=100.0%, 3.59ms vs 975ms Chrome |
| `68_modern_product_catalog_shadows_object_fit_zindex` | PASS | 1 | 595.3x841.9 | 5680 | 54953 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9884, text=100.0%, 5.68ms vs 1390ms Chrome |
| `69_interactive_handbook_links_toc_outlines_metadata` | PASS | 3 | 595.3x841.9 | 2643 | 44515 B, 3p, 595.3x841.9pt, 20 vec, SSIM=0.9975, text=100.0%, 2.64ms vs 749ms Chrome |
| `70_at_font_face_data_uri_embedded_ttf` | PASS | 1 | 595.3x841.9 | 2704 | 48386 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9858, text=100.0%, 2.70ms vs 935ms Chrome |
| `71_multipage_saas_billing_statement_vars_and_links` | PASS | 3 | 595.3x841.9 | 15572 | 144385 B, 3p, 595.3x841.9pt, 903 vec, SSIM=0.9480, text=100.0%, 15.57ms vs 837ms Chrome |
| `72_executive_resume_cv_two_column_grid` | PASS | 1 | 595.3x841.9 | 3816 | 44038 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9865, text=100.0%, 3.82ms vs 674ms Chrome |
| `73_legal_sla_contract_multipage_counters_anchors` | PASS | 3 | 595.3x841.9 | 9888 | 89457 B, 3p, 595.3x841.9pt, 98 vec, SSIM=0.9606, text=100.0%, 9.89ms vs 944ms Chrome |
| `74_multi_chart_board_deck_landscape` | PASS | 3 | 841.9x595.3 | 4883 | 70634 B, 3p, 841.9x595.3pt, 80 vec, SSIM=0.9922, text=100.0%, 4.88ms vs 906ms Chrome |
| `75_whitespace_nowrap_pre_line_code_changelog` | PASS | 1 | 595.3x841.9 | 4140 | 46282 B, 1p, 595.3x841.9pt, 46 vec, SSIM=0.9750, text=100.0%, 4.14ms vs 930ms Chrome |
| `76_z_index_stacking_layers_and_inset_shadows` | PASS | 1 | 595.3x841.9 | 1811 | 40706 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9958, text=100.0%, 1.81ms vs 885ms Chrome |
| `77_aspect_ratio_gallery_and_object_fit_modes` | PASS | 1 | 595.3x841.9 | 2492 | 28256 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9874, text=100.0%, 2.49ms vs 667ms Chrome |
| `78_insurance_policy_schedule_multipage_tables` | PASS | 2 | 595.3x841.9 | 11886 | 97155 B, 2p, 595.3x841.9pt, 611 vec, SSIM=0.9945, text=100.0%, 11.89ms vs 1102ms Chrome |
| `79_academic_research_paper_two_column_footnotes` | PASS | 1 | 595.3x841.9 | 9183 | 54044 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9687, text=100.0%, 9.18ms vs 615ms Chrome |
| `80_restaurant_tasting_menu_elegant_serif_borders` | PASS | 1 | 595.3x841.9 | 3237 | 36302 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9861, text=100.0%, 3.24ms vs 820ms Chrome |
| `81_devops_incident_postmortem_timeline_report` | PASS | 1 | 595.3x841.9 | 3447 | 37709 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9929, text=100.0%, 3.45ms vs 1113ms Chrome |
| `82_quarterly_investor_newsletter_mixed_portrait_landscape` | PASS | 2 | 595.3x841.9 | 3755 | 65673 B, 2p, 595.3x841.9pt, 204 vec, SSIM=0.9914, text=100.0%, 3.75ms vs 675ms Chrome |
| `83_transform_diagonal_watermark_invoice` | PASS | 2 | 595.3x841.9 | 12214 | 65894 B, 2p, 595.3x841.9pt, 380 vec, SSIM=0.9774, text=100.0%, 12.21ms vs 741ms Chrome |
| `84_rotated_corner_ribbon_and_callout_badges` | PASS | 1 | 595.3x841.9 | 6635 | 34206 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9954, text=100.0%, 6.63ms vs 780ms Chrome |
| `85_rotated_table_headers_matrix` | PASS | 1 | 595.3x841.9 | 3318 | 36099 B, 1p, 595.3x841.9pt, 107 vec, SSIM=0.9881, text=91.8%, 3.32ms vs 640ms Chrome |
| `86_multistop_linear_gradient_hero_report` | PASS | 1 | 595.3x841.9 | 2615 | 35252 B, 1p, 595.3x841.9pt, 7 vec, SSIM=0.9874, text=100.0%, 2.62ms vs 873ms Chrome |
| `87_radial_gradient_spotlight_cards` | PASS | 1 | 595.3x841.9 | 1186 | 28929 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9895, text=100.0%, 1.19ms vs 618ms Chrome |
| `88_table_colgroup_and_caption_top_bottom` | PASS | 1 | 595.3x841.9 | 3589 | 52687 B, 1p, 595.3x841.9pt, 175 vec, SSIM=0.9954, text=100.0%, 3.59ms vs 611ms Chrome |
| `89_scientific_chemistry_sup_sub_formulas` | PASS | 1 | 595.3x841.9 | 5247 | 64102 B, 1p, 595.3x841.9pt, 80 vec, SSIM=0.9493, text=100.0%, 5.25ms vs 845ms Chrome |
| `90_definition_list_api_spec_sheet` | PASS | 1 | 595.3x841.9 | 4405 | 60600 B, 1p, 595.3x841.9pt, 22 vec, SSIM=0.9615, text=100.0%, 4.41ms vs 943ms Chrome |
| `91_typography_pricing_strikethrough_spacing` | PASS | 1 | 595.3x841.9 | 1935 | 33608 B, 1p, 595.3x841.9pt, 74 vec, SSIM=0.9970, text=100.0%, 1.94ms vs 640ms Chrome |
| `92_legal_agreement_full_list_styles` | PASS | 1 | 595.3x841.9 | 2333 | 38517 B, 1p, 595.3x841.9pt, 5 vec, SSIM=0.9876, text=100.0%, 2.33ms vs 608ms Chrome |
| `93_saas_annual_report_multipage` | PASS | 3 | 595.3x841.9 | 7460 | 62330 B, 3p, 595.3x841.9pt, 85 vec, SSIM=0.9939, text=100.0%, 7.46ms vs 909ms Chrome |
| `94_clinical_lab_panel_sup_sub_ranges` | PASS | 1 | 595.3x841.9 | 4133 | 40268 B, 1p, 595.3x841.9pt, 93 vec, SSIM=0.9580, text=100.0%, 4.13ms vs 588ms Chrome |
| `95_airline_boarding_pass_gradient_barcode` | PASS | 1 | 595.3x419.5 | 3085 | 36524 B, 1p, 595.3x419.5pt, 28 vec, SSIM=0.9800, text=96.2%, 3.08ms vs 670ms Chrome |
| `96_academic_diploma_certificate_radial_seal` | PASS | 1 | 841.9x595.3 | 1752 | 40621 B, 1p, 841.9x595.3pt, 14 vec, SSIM=0.9823, text=100.0%, 1.75ms vs 781ms Chrome |
| `97_real_estate_property_brochure_grid_gradients` | PASS | 1 | 595.3x841.9 | 3557 | 33834 B, 1p, 595.3x841.9pt, 5 vec, SSIM=0.9903, text=100.0%, 3.56ms vs 993ms Chrome |
| `98_ecommerce_wholesale_catalog_discounts` | PASS | 1 | 595.3x841.9 | 3639 | 44356 B, 1p, 595.3x841.9pt, 103 vec, SSIM=0.9907, text=99.2%, 3.64ms vs 603ms Chrome |
| `99_engineering_rfc_spec_dl_lists_sup` | PASS | 2 | 595.3x841.9 | 3477 | 57907 B, 2p, 595.3x841.9pt, 7 vec, SSIM=0.9837, text=100.0%, 3.48ms vs 941ms Chrome |
| `100_quarterly_tax_filing_colgroup_watermark` | PASS | 2 | 595.3x841.9 | 9984 | 96483 B, 2p, 595.3x841.9pt, 728 vec, SSIM=0.9941, text=99.1%, 9.98ms vs 570ms Chrome |
| `101_pharmaceutical_dosage_guide_sub_sup_dl` | PASS | 1 | 595.3x841.9 | 3005 | 39464 B, 1p, 595.3x841.9pt, 69 vec, SSIM=0.9779, text=100.0%, 3.00ms vs 531ms Chrome |
| `102_executive_conference_badge_and_schedule` | PASS | 1 | 595.3x841.9 | 2314 | 42947 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9968, text=100.0%, 2.31ms vs 502ms Chrome |
