# Parity Scoreboard — html-css-pdf-rs

Upstream target: `Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF)`

**Recorded Corpus Score:** `176/176` (100.0%)

### Live Headless Chromium Oracle Summary

- **Oracle binary:** `google-chrome`
- **Page count parity:** `176/176` (100% match = true)
- **MediaBox parity (±1 pt):** `176/176`
- **Mean visual SSIM (96 DPI rasterized):** `0.9853` (min `0.9451`)
- **Mean `pdftotext` token recall vs Chromium:** `99.79%`
- **Total corpus latency:** Rust `1286.88 ms` vs Chromium `206735.7 ms` (**160.6x faster**)
- **Chromium peak RSS (mean per render):** `210.8 MB`

### Concurrent Gotenberg HTTP Load Benchmark (`html-css-pdf-rs serve`)

- **Endpoint:** `POST /forms/chromium/convert/html` (multipart/form-data A4 B2B invoice)
- **Concurrency:** `200 requests` across `8 threads` (`200/200` validated PDF 1.7 streams)
- **Throughput:** `488.5 PDFs/sec` (total `409.4 ms`)
- **Latency:** p50 `13.77 ms` · mean `15.14 ms` · p95 `29.06 ms` · p99 `34.27 ms`
- **Output size / Server peak RSS:** `34474 bytes` · `16.3 MB` peak RSS

| Case | Status | Pages | MediaBox (pt) | Time (us) | Detail |
|---|---|---:|---|---:|---|
| `01_a4_invoice_table` | PASS | 1 | 595.3x841.9 | 31534 | 35434 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9984, text=100.0%, 31.53ms vs 1215ms Chrome |
| `02_multipage_break` | PASS | 3 | 595.3x841.9 | 1084 | 18715 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9999, text=100.0%, 1.08ms vs 1234ms Chrome |
| `03_us_letter_report` | PASS | 1 | 612.0x792.0 | 23416 | 41344 B, 1p, 612.0x792.0pt, 2 vec, SSIM=0.9961, text=100.0%, 23.42ms vs 1657ms Chrome |
| `04_a4_landscape_schedule` | PASS | 1 | 841.9x595.3 | 6099 | 31896 B, 1p, 841.9x595.3pt, 122 vec, SSIM=0.9993, text=100.0%, 6.10ms vs 1392ms Chrome |
| `05_purchase_order_60rows_thead` | PASS | 2 | 595.3x841.9 | 25632 | 109106 B, 2p, 595.3x841.9pt, 1000 vec, SSIM=0.9952, text=100.0%, 25.63ms vs 1514ms Chrome |
| `06_break_inside_avoid_cards` | PASS | 2 | 595.3x841.9 | 6512 | 43951 B, 2p, 595.3x841.9pt, 24 vec, SSIM=0.9759, text=100.0%, 6.51ms vs 2152ms Chrome |
| `07_flexbox_header_footer` | PASS | 1 | 595.3x841.9 | 1857 | 24599 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9986, text=100.0%, 1.86ms vs 1156ms Chrome |
| `08_css_custom_properties_vars` | PASS | 1 | 595.3x841.9 | 1706 | 19281 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9997, text=100.0%, 1.71ms vs 1169ms Chrome |
| `09_utf8_european_accents_currency` | PASS | 1 | 595.3x841.9 | 2015 | 30312 B, 1p, 595.3x841.9pt, 37 vec, SSIM=0.9986, text=100.0%, 2.02ms vs 1364ms Chrome |
| `10_nested_borders_padding_colors` | PASS | 1 | 595.3x841.9 | 1412 | 23285 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9857, text=100.0%, 1.41ms vs 1136ms Chrome |
| `11_colspan_financial_table` | PASS | 1 | 595.3x841.9 | 5319 | 30607 B, 1p, 595.3x841.9pt, 120 vec, SSIM=0.9997, text=100.0%, 5.32ms vs 8351ms Chrome |
| `12_malformed_html_resilience` | PASS | 1 | 595.3x841.9 | 12105 | 26489 B, 1p, 595.3x841.9pt, 16 vec, SSIM=0.9882, text=100.0%, 12.11ms vs 1011ms Chrome |
| `13_typography_lists_monospace` | PASS | 1 | 595.3x841.9 | 12836 | 40111 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9869, text=100.0%, 12.84ms vs 969ms Chrome |
| `14_cascade_specificity_important` | PASS | 1 | 595.3x841.9 | 2568 | 26839 B, 1p, 595.3x841.9pt, 62 vec, SSIM=0.9996, text=100.0%, 2.57ms vs 777ms Chrome |
| `15_at_page_margin_boxes_counters` | PASS | 2 | 595.3x841.9 | 1449 | 29270 B, 2p, 595.3x841.9pt, 10 vec, SSIM=0.9995, text=100.0%, 1.45ms vs 746ms Chrome |
| `16_stress_20page_invoice_batch` | PASS | 20 | 595.3x841.9 | 38424 | 192444 B, 20p, 595.3x841.9pt, 2020 vec, SSIM=0.9996, text=100.0%, 38.42ms vs 768ms Chrome |
| `17_invoice_png_logo_and_svg_chart` | PASS | 1 | 595.3x841.9 | 4688 | 40806 B, 1p, 595.3x841.9pt, 125 vec, SSIM=0.9908, text=100.0%, 4.69ms vs 846ms Chrome |
| `18_jpeg_photo_catalog` | PASS | 1 | 595.3x841.9 | 2018 | 44401 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9862, text=100.0%, 2.02ms vs 700ms Chrome |
| `19_css_grid_kpi_dashboard` | PASS | 1 | 595.3x841.9 | 3379 | 42634 B, 1p, 595.3x841.9pt, 67 vec, SSIM=0.9912, text=100.0%, 3.38ms vs 679ms Chrome |
| `20_position_absolute_stamp_and_page_counters` | PASS | 2 | 595.3x841.9 | 3022 | 54905 B, 2p, 595.3x841.9pt, 13 vec, SSIM=0.9944, text=100.0%, 3.02ms vs 626ms Chrome |
| `21_unicode_multilingual_ttf` | PASS | 1 | 595.3x841.9 | 10689 | 48580 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9952, text=100.0%, 10.69ms vs 907ms Chrome |
| `22_multipage_100row_ledger_thead_tfoot` | PASS | 3 | 595.3x841.9 | 20739 | 194335 B, 3p, 595.3x841.9pt, 2120 vec, SSIM=0.9954, text=100.0%, 20.74ms vs 685ms Chrome |
| `23_links_and_metadata` | PASS | 1 | 595.3x841.9 | 8594 | 36396 B, 1p, 595.3x841.9pt, 91 vec, SSIM=0.9887, text=100.0%, 8.59ms vs 1048ms Chrome |
| `24_embedded_xml_attachment` | PASS | 1 | 595.3x841.9 | 3032 | 42768 B, 1p, 595.3x841.9pt, 70 vec, SSIM=0.9971, text=100.0%, 3.03ms vs 670ms Chrome |
| `25_at_font_face` | PASS | 1 | 595.3x841.9 | 4420 | 51960 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9896, text=100.0%, 4.42ms vs 1197ms Chrome |
| `26_facturx_pdfa3_invoice` | PASS | 1 | 595.3x841.9 | 7389 | 60222 B, 1p, 595.3x841.9pt, 201 vec, SSIM=0.9901, text=100.0%, 7.39ms vs 927ms Chrome |
| `27_position_fixed_running_header_footer` | PASS | 4 | 595.3x841.9 | 4902 | 57600 B, 4p, 595.3x841.9pt, 20 vec, SSIM=0.9823, text=100.0%, 4.90ms vs 6288ms Chrome |
| `28_table_rowspan_colspan_statement` | PASS | 1 | 595.3x841.9 | 3719 | 40068 B, 1p, 595.3x841.9pt, 173 vec, SSIM=0.9976, text=100.0%, 3.72ms vs 713ms Chrome |
| `29_rotated_watermark_and_opacity` | PASS | 1 | 595.3x841.9 | 3648 | 32434 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9966, text=97.0%, 3.65ms vs 819ms Chrome |
| `30_gradients_and_box_shadows` | PASS | 1 | 595.3x841.9 | 1984 | 43325 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9936, text=100.0%, 1.98ms vs 633ms Chrome |
| `31_overflow_hidden_clipping` | PASS | 1 | 595.3x841.9 | 1596 | 30045 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9937, text=100.0%, 1.60ms vs 496ms Chrome |
| `32_svg_complex_charts_and_paths` | PASS | 1 | 595.3x841.9 | 1406 | 29045 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9892, text=100.0%, 1.41ms vs 490ms Chrome |
| `33_toc_internal_anchor_links` | PASS | 3 | 595.3x841.9 | 1980 | 30959 B, 3p, 595.3x841.9pt, 11 vec, SSIM=0.9987, text=100.0%, 1.98ms vs 685ms Chrome |
| `34_complex_nested_flexbox_invoice` | PASS | 1 | 595.3x841.9 | 3442 | 51382 B, 1p, 595.3x841.9pt, 136 vec, SSIM=0.9828, text=100.0%, 3.44ms vs 570ms Chrome |
| `35_stress_50page_catalog` | PASS | 50 | 595.3x841.9 | 149207 | 971299 B, 50p, 595.3x841.9pt, 10650 vec, SSIM=0.9922, text=100.0%, 149.21ms vs 1023ms Chrome |
| `36_media_print_vs_screen` | PASS | 1 | 595.3x841.9 | 4819 | 42432 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9978, text=100.0%, 4.82ms vs 10442ms Chrome |
| `37_dashed_dotted_double_borders` | PASS | 1 | 595.3x841.9 | 6113 | 35704 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9750, text=100.0%, 6.11ms vs 1214ms Chrome |
| `38_text_decoration_transform_spacing` | PASS | 1 | 595.3x841.9 | 3973 | 31030 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9992, text=100.0%, 3.97ms vs 1183ms Chrome |
| `39_whitespace_pre_and_ellipsis` | PASS | 1 | 595.3x841.9 | 2940 | 40629 B, 1p, 595.3x841.9pt, 13 vec, SSIM=0.9970, text=100.0%, 2.94ms vs 1208ms Chrome |
| `40_flexbox_column_and_wrap` | PASS | 1 | 595.3x841.9 | 4179 | 42741 B, 1p, 595.3x841.9pt, 47 vec, SSIM=0.9913, text=100.0%, 4.18ms vs 995ms Chrome |
| `41_multicolumn_terms_sheet` | PASS | 1 | 595.3x841.9 | 4973 | 42949 B, 1p, 595.3x841.9pt, 2 vec, SSIM=0.9957, text=100.0%, 4.97ms vs 1626ms Chrome |
| `42_css_counters_legal_contract` | PASS | 2 | 595.3x841.9 | 3454 | 37645 B, 2p, 595.3x841.9pt, 1 vec, SSIM=0.9980, text=100.0%, 3.45ms vs 1609ms Chrome |
| `43_background_image_certificate` | PASS | 1 | 595.3x841.9 | 2574 | 32274 B, 1p, 595.3x841.9pt, 3 vec, SSIM=0.9869, text=100.0%, 2.57ms vs 1055ms Chrome |
| `44_separate_border_spacing_table` | PASS | 1 | 595.3x841.9 | 5802 | 48619 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9852, text=100.0%, 5.80ms vs 1221ms Chrome |
| `45_dense_b2b_french_quote` | PASS | 2 | 595.3x841.9 | 11260 | 83596 B, 2p, 595.3x841.9pt, 262 vec, SSIM=0.9858, text=100.0%, 11.26ms vs 1076ms Chrome |
| `46_medical_lab_report` | PASS | 1 | 595.3x841.9 | 6905 | 66262 B, 1p, 595.3x841.9pt, 247 vec, SSIM=0.9524, text=100.0%, 6.91ms vs 840ms Chrome |
| `47_logistics_packing_manifest` | PASS | 2 | 841.9x595.3 | 26547 | 151650 B, 2p, 841.9x595.3pt, 1403 vec, SSIM=0.9957, text=100.0%, 26.55ms vs 1608ms Chrome |
| `48_bookmarks_technical_manual` | PASS | 6 | 595.3x841.9 | 5398 | 67227 B, 6p, 595.3x841.9pt, 32 vec, SSIM=0.9912, text=100.0%, 5.40ms vs 715ms Chrome |
| `49_paginated_pos_rel_abs` | PASS | 2 | 595.3x841.9 | 4794 | 41546 B, 2p, 595.3x841.9pt, 38 vec, SSIM=0.9788, text=100.0%, 4.79ms vs 7120ms Chrome |
| `50_calc_nth_child_zebra_iban_wrap` | PASS | 1 | 595.3x841.9 | 6320 | 60148 B, 1p, 595.3x841.9pt, 178 vec, SSIM=0.9731, text=100.0%, 6.32ms vs 1421ms Chrome |
| `51_adversarial_resilience_corrupt_img_and_selectors` | PASS | 1 | 595.3x841.9 | 2075 | 29227 B, 1p, 595.3x841.9pt, 9 vec, SSIM=0.9856, text=96.8%, 2.08ms vs 3119ms Chrome |
| `52_multipage_saas_invoice_thead_tfoot_qr_page_counters` | PASS | 3 | 595.3x841.9 | 42496 | 180458 B, 3p, 595.3x841.9pt, 1153 vec, SSIM=0.9522, text=100.0%, 42.50ms vs 1472ms Chrome |
| `53_financial_quarterly_report_svg_bar_line_donut` | PASS | 1 | 595.3x841.9 | 3919 | 52306 B, 1p, 595.3x841.9pt, 35 vec, SSIM=0.9865, text=100.0%, 3.92ms vs 1210ms Chrome |
| `54_thermal_shipping_label_4x6_code128_barcode` | PASS | 1 | 288.0x432.0 | 5422 | 53840 B, 1p, 288.0x432.0pt, 122 vec, SSIM=0.9730, text=100.0%, 5.42ms vs 1842ms Chrome |
| `55_float_letterhead_and_clear_both_receipt` | PASS | 1 | 595.3x841.9 | 3776 | 39870 B, 1p, 595.3x841.9pt, 50 vec, SSIM=0.9890, text=100.0%, 3.78ms vs 970ms Chrome |
| `56_named_landscape_appendix_first_cover_break_after_avoid` | PASS | 3 | 595.3x841.9 | 7226 | 74903 B, 3p, 595.3x841.9pt, 170 vec, SSIM=0.9912, text=100.0%, 7.23ms vs 1154ms Chrome |
| `57_unicode_currency_european_typography_stress` | PASS | 1 | 595.3x841.9 | 8285 | 75327 B, 1p, 595.3x841.9pt, 105 vec, SSIM=0.9832, text=100.0%, 8.29ms vs 1129ms Chrome |
| `58_at_page_left_right_book_spread_margins` | PASS | 3 | 595.3x841.9 | 1236 | 32159 B, 3p, 595.3x841.9pt, 0 vec, SSIM=0.9981, text=100.0%, 1.24ms vs 832ms Chrome |
| `59_svg_nested_transforms_and_rotated_axis_charts` | PASS | 1 | 595.3x841.9 | 2099 | 28440 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9852, text=100.0%, 2.10ms vs 826ms Chrome |
| `60_boarding_pass_and_event_ticket_cutlines` | PASS | 1 | 595.3x419.5 | 5600 | 43380 B, 1p, 595.3x419.5pt, 112 vec, SSIM=0.9788, text=100.0%, 5.60ms vs 622ms Chrome |
| `61_float_three_column_magazine_and_callout_wrap` | PASS | 1 | 595.3x841.9 | 3122 | 43874 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9872, text=100.0%, 3.12ms vs 957ms Chrome |
| `62_hr_employment_offer_letter_margin_boxes` | PASS | 2 | 612.0x792.0 | 3306 | 51135 B, 2p, 612.0x792.0pt, 57 vec, SSIM=0.9964, text=100.0%, 3.31ms vs 636ms Chrome |
| `63_bank_monthly_statement_repeating_thead_tfoot` | PASS | 4 | 595.3x841.9 | 34959 | 191452 B, 4p, 595.3x841.9pt, 1325 vec, SSIM=0.9645, text=100.0%, 34.96ms vs 906ms Chrome |
| `64_pharma_batch_certificate_of_analysis_pdfa3` | PASS | 1 | 595.3x841.9 | 5184 | 60058 B, 1p, 595.3x841.9pt, 138 vec, SSIM=0.9901, text=100.0%, 5.18ms vs 1538ms Chrome |
| `65_real_estate_rental_lease_break_after_avoid` | PASS | 3 | 595.3x841.9 | 8061 | 66222 B, 3p, 595.3x841.9pt, 1 vec, SSIM=0.9796, text=100.0%, 8.06ms vs 751ms Chrome |
| `66_manufacturing_work_order_svg_diagram_and_bom` | PASS | 1 | 595.3x841.9 | 5752 | 61986 B, 1p, 595.3x841.9pt, 169 vec, SSIM=0.9798, text=100.0%, 5.75ms vs 944ms Chrome |
| `67_css_vars_tailwind_design_tokens_dashboard` | PASS | 1 | 595.3x841.9 | 3375 | 46520 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9922, text=100.0%, 3.38ms vs 1142ms Chrome |
| `68_modern_product_catalog_shadows_object_fit_zindex` | PASS | 1 | 595.3x841.9 | 3916 | 54953 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9884, text=100.0%, 3.92ms vs 877ms Chrome |
| `69_interactive_handbook_links_toc_outlines_metadata` | PASS | 3 | 595.3x841.9 | 2822 | 44515 B, 3p, 595.3x841.9pt, 20 vec, SSIM=0.9975, text=100.0%, 2.82ms vs 831ms Chrome |
| `70_at_font_face_data_uri_embedded_ttf` | PASS | 1 | 595.3x841.9 | 4174 | 40964 B, 1p, 595.3x841.9pt, 54 vec, SSIM=0.9888, text=100.0%, 4.17ms vs 1252ms Chrome |
| `71_multipage_saas_billing_statement_vars_and_links` | PASS | 3 | 595.3x841.9 | 25391 | 144385 B, 3p, 595.3x841.9pt, 903 vec, SSIM=0.9480, text=100.0%, 25.39ms vs 909ms Chrome |
| `72_executive_resume_cv_two_column_grid` | PASS | 1 | 595.3x841.9 | 6737 | 44038 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9865, text=100.0%, 6.74ms vs 998ms Chrome |
| `73_legal_sla_contract_multipage_counters_anchors` | PASS | 3 | 595.3x841.9 | 7887 | 89457 B, 3p, 595.3x841.9pt, 98 vec, SSIM=0.9606, text=100.0%, 7.89ms vs 983ms Chrome |
| `74_multi_chart_board_deck_landscape` | PASS | 3 | 841.9x595.3 | 6178 | 70634 B, 3p, 841.9x595.3pt, 80 vec, SSIM=0.9922, text=100.0%, 6.18ms vs 1101ms Chrome |
| `75_whitespace_nowrap_pre_line_code_changelog` | PASS | 1 | 595.3x841.9 | 3529 | 46282 B, 1p, 595.3x841.9pt, 46 vec, SSIM=0.9750, text=100.0%, 3.53ms vs 1051ms Chrome |
| `76_z_index_stacking_layers_and_inset_shadows` | PASS | 1 | 595.3x841.9 | 2577 | 40706 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9958, text=100.0%, 2.58ms vs 1235ms Chrome |
| `77_aspect_ratio_gallery_and_object_fit_modes` | PASS | 1 | 595.3x841.9 | 1826 | 28256 B, 1p, 595.3x841.9pt, 30 vec, SSIM=0.9874, text=100.0%, 1.83ms vs 644ms Chrome |
| `78_insurance_policy_schedule_multipage_tables` | PASS | 2 | 595.3x841.9 | 9650 | 97155 B, 2p, 595.3x841.9pt, 611 vec, SSIM=0.9945, text=100.0%, 9.65ms vs 600ms Chrome |
| `79_academic_research_paper_two_column_footnotes` | PASS | 1 | 595.3x841.9 | 10452 | 54044 B, 1p, 595.3x841.9pt, 19 vec, SSIM=0.9687, text=100.0%, 10.45ms vs 628ms Chrome |
| `80_restaurant_tasting_menu_elegant_serif_borders` | PASS | 1 | 595.3x841.9 | 3759 | 36302 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9861, text=100.0%, 3.76ms vs 1029ms Chrome |
| `81_devops_incident_postmortem_timeline_report` | PASS | 1 | 595.3x841.9 | 2929 | 37709 B, 1p, 595.3x841.9pt, 66 vec, SSIM=0.9929, text=100.0%, 2.93ms vs 741ms Chrome |
| `82_quarterly_investor_newsletter_mixed_portrait_landscape` | PASS | 2 | 595.3x841.9 | 6029 | 65673 B, 2p, 595.3x841.9pt, 204 vec, SSIM=0.9914, text=100.0%, 6.03ms vs 575ms Chrome |
| `83_transform_diagonal_watermark_invoice` | PASS | 2 | 595.3x841.9 | 11519 | 65894 B, 2p, 595.3x841.9pt, 380 vec, SSIM=0.9774, text=100.0%, 11.52ms vs 919ms Chrome |
| `84_rotated_corner_ribbon_and_callout_badges` | PASS | 1 | 595.3x841.9 | 2606 | 34206 B, 1p, 595.3x841.9pt, 12 vec, SSIM=0.9954, text=100.0%, 2.61ms vs 779ms Chrome |
| `85_rotated_table_headers_matrix` | PASS | 1 | 595.3x841.9 | 4974 | 36099 B, 1p, 595.3x841.9pt, 107 vec, SSIM=0.9881, text=91.8%, 4.97ms vs 1406ms Chrome |
| `86_multistop_linear_gradient_hero_report` | PASS | 1 | 595.3x841.9 | 2398 | 35252 B, 1p, 595.3x841.9pt, 7 vec, SSIM=0.9874, text=100.0%, 2.40ms vs 816ms Chrome |
| `87_radial_gradient_spotlight_cards` | PASS | 1 | 595.3x841.9 | 1919 | 28929 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9895, text=100.0%, 1.92ms vs 674ms Chrome |
| `88_table_colgroup_and_caption_top_bottom` | PASS | 1 | 595.3x841.9 | 6717 | 52687 B, 1p, 595.3x841.9pt, 175 vec, SSIM=0.9954, text=100.0%, 6.72ms vs 1038ms Chrome |
| `89_scientific_chemistry_sup_sub_formulas` | PASS | 1 | 595.3x841.9 | 4914 | 64102 B, 1p, 595.3x841.9pt, 80 vec, SSIM=0.9493, text=100.0%, 4.91ms vs 917ms Chrome |
| `90_definition_list_api_spec_sheet` | PASS | 1 | 595.3x841.9 | 4529 | 60600 B, 1p, 595.3x841.9pt, 22 vec, SSIM=0.9636, text=100.0%, 4.53ms vs 627ms Chrome |
| `91_typography_pricing_strikethrough_spacing` | PASS | 1 | 595.3x841.9 | 2784 | 33608 B, 1p, 595.3x841.9pt, 74 vec, SSIM=0.9970, text=100.0%, 2.78ms vs 582ms Chrome |
| `92_legal_agreement_full_list_styles` | PASS | 1 | 595.3x841.9 | 1727 | 38517 B, 1p, 595.3x841.9pt, 5 vec, SSIM=0.9876, text=100.0%, 1.73ms vs 652ms Chrome |
| `93_saas_annual_report_multipage` | PASS | 3 | 595.3x841.9 | 4545 | 62330 B, 3p, 595.3x841.9pt, 85 vec, SSIM=0.9939, text=100.0%, 4.54ms vs 704ms Chrome |
| `94_clinical_lab_panel_sup_sub_ranges` | PASS | 1 | 595.3x841.9 | 4243 | 40268 B, 1p, 595.3x841.9pt, 93 vec, SSIM=0.9580, text=100.0%, 4.24ms vs 703ms Chrome |
| `95_airline_boarding_pass_gradient_barcode` | PASS | 1 | 595.3x419.5 | 3350 | 36524 B, 1p, 595.3x419.5pt, 28 vec, SSIM=0.9800, text=96.2%, 3.35ms vs 1244ms Chrome |
| `96_academic_diploma_certificate_radial_seal` | PASS | 1 | 841.9x595.3 | 1521 | 40621 B, 1p, 841.9x595.3pt, 14 vec, SSIM=0.9823, text=100.0%, 1.52ms vs 1018ms Chrome |
| `97_real_estate_property_brochure_grid_gradients` | PASS | 1 | 595.3x841.9 | 1650 | 33834 B, 1p, 595.3x841.9pt, 5 vec, SSIM=0.9903, text=100.0%, 1.65ms vs 600ms Chrome |
| `98_ecommerce_wholesale_catalog_discounts` | PASS | 1 | 595.3x841.9 | 5049 | 44356 B, 1p, 595.3x841.9pt, 103 vec, SSIM=0.9907, text=99.2%, 5.05ms vs 664ms Chrome |
| `99_engineering_rfc_spec_dl_lists_sup` | PASS | 2 | 595.3x841.9 | 3965 | 57907 B, 2p, 595.3x841.9pt, 7 vec, SSIM=0.9837, text=100.0%, 3.96ms vs 690ms Chrome |
| `100_quarterly_tax_filing_colgroup_watermark` | PASS | 2 | 595.3x841.9 | 14710 | 96483 B, 2p, 595.3x841.9pt, 728 vec, SSIM=0.9941, text=99.1%, 14.71ms vs 705ms Chrome |
| `101_pharmaceutical_dosage_guide_sub_sup_dl` | PASS | 1 | 595.3x841.9 | 3267 | 39464 B, 1p, 595.3x841.9pt, 69 vec, SSIM=0.9779, text=100.0%, 3.27ms vs 1168ms Chrome |
| `102_executive_conference_badge_and_schedule` | PASS | 1 | 595.3x841.9 | 3155 | 42947 B, 1p, 595.3x841.9pt, 72 vec, SSIM=0.9968, text=100.0%, 3.15ms vs 662ms Chrome |
| `103_grid_template_areas_executive_dashboard` | PASS | 1 | 595.3x841.9 | 3757 | 40305 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9962, text=100.0%, 3.76ms vs 705ms Chrome |
| `104_grid_auto_fit_minmax_responsive_cards` | PASS | 1 | 595.3x841.9 | 6448 | 49274 B, 1p, 595.3x841.9pt, 53 vec, SSIM=0.9974, text=100.0%, 6.45ms vs 2416ms Chrome |
| `105_grid_explicit_row_span_justify_align_self` | PASS | 1 | 595.3x841.9 | 2769 | 47217 B, 1p, 595.3x841.9pt, 17 vec, SSIM=0.9933, text=100.0%, 2.77ms vs 590ms Chrome |
| `106_flexbox_order_align_self_priority_board` | PASS | 1 | 595.3x841.9 | 2830 | 40548 B, 1p, 595.3x841.9pt, 31 vec, SSIM=0.9714, text=100.0%, 2.83ms vs 624ms Chrome |
| `107_printable_w9_tax_form_controls` | PASS | 1 | 595.3x841.9 | 12095 | 49733 B, 1p, 595.3x841.9pt, 46 vec, SSIM=0.9713, text=100.0%, 12.10ms vs 986ms Chrome |
| `108_medical_patient_intake_form_and_progress` | PASS | 1 | 595.3x841.9 | 4814 | 50398 B, 1p, 595.3x841.9pt, 52 vec, SSIM=0.9705, text=100.0%, 4.81ms vs 631ms Chrome |
| `109_hr_onboarding_checklist_form_controls` | PASS | 1 | 595.3x841.9 | 3256 | 44859 B, 1p, 595.3x841.9pt, 44 vec, SSIM=0.9760, text=100.0%, 3.26ms vs 607ms Chrome |
| `110_svg_defs_symbol_use_icon_dashboard` | PASS | 1 | 595.3x841.9 | 3728 | 52538 B, 1p, 595.3x841.9pt, 40 vec, SSIM=0.9775, text=100.0%, 3.73ms vs 2383ms Chrome |
| `111_svg_clippath_masked_chart_and_dashoffset` | PASS | 1 | 595.3x841.9 | 4002 | 41711 B, 1p, 595.3x841.9pt, 40 vec, SSIM=0.9894, text=100.0%, 4.00ms vs 1029ms Chrome |
| `112_css_background_size_position_repeat_hero` | PASS | 1 | 595.3x841.9 | 3274 | 53008 B, 1p, 595.3x841.9pt, 144 vec, SSIM=0.9652, text=100.0%, 3.27ms vs 657ms Chrome |
| `113_css_outline_offset_callout_and_focus_cards` | PASS | 1 | 595.3x841.9 | 2656 | 46653 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9768, text=100.0%, 2.66ms vs 776ms Chrome |
| `114_restaurant_tasting_menu_grid_and_ornaments` | PASS | 1 | 595.3x841.9 | 3902 | 48533 B, 1p, 595.3x841.9pt, 21 vec, SSIM=0.9821, text=100.0%, 3.90ms vs 671ms Chrome |
| `115_event_ticket_qr_perforation_and_stub` | PASS | 1 | 595.3x841.9 | 2919 | 40425 B, 1p, 595.3x841.9pt, 25 vec, SSIM=0.9789, text=100.0%, 2.92ms vs 1210ms Chrome |
| `116_saas_enterprise_contract_signature_boxes` | PASS | 2 | 595.3x841.9 | 5565 | 73000 B, 2p, 595.3x841.9pt, 42 vec, SSIM=0.9661, text=100.0%, 5.57ms vs 1874ms Chrome |
| `117_multipage_inventory_packing_manifest` | PASS | 2 | 595.3x841.9 | 21819 | 153000 B, 2p, 595.3x841.9pt, 752 vec, SSIM=0.9787, text=100.0%, 21.82ms vs 839ms Chrome |
| `118_magazine_editorial_spread_grid_areas` | PASS | 1 | 595.3x841.9 | 8660 | 72405 B, 1p, 595.3x841.9pt, 10 vec, SSIM=0.9889, text=99.1%, 8.66ms vs 667ms Chrome |
| `119_software_release_scorecard_svg_rings_and_meters` | PASS | 1 | 595.3x841.9 | 3829 | 38127 B, 1p, 595.3x841.9pt, 31 vec, SSIM=0.9895, text=100.0%, 3.83ms vs 726ms Chrome |
| `120_corporate_expense_reimbursement_form` | PASS | 1 | 595.3x841.9 | 6450 | 53118 B, 1p, 595.3x841.9pt, 134 vec, SSIM=0.9785, text=100.0%, 6.45ms vs 1448ms Chrome |
| `121_real_estate_property_brochure_bg_and_grid` | PASS | 1 | 595.3x841.9 | 3444 | 41494 B, 1p, 595.3x841.9pt, 48 vec, SSIM=0.9929, text=100.0%, 3.44ms vs 715ms Chrome |
| `122_comprehensive_pass8_kitchen_sink` | PASS | 2 | 595.3x841.9 | 6360 | 66788 B, 2p, 595.3x841.9pt, 88 vec, SSIM=0.9716, text=100.0%, 6.36ms vs 1073ms Chrome |
| `123_nested_counters_legal_specification` | PASS | 2 | 595.3x841.9 | 4854 | 64260 B, 2p, 595.3x841.9pt, 3 vec, SSIM=0.9873, text=100.0%, 4.85ms vs 750ms Chrome |
| `124_multicolumn_newsletter_column_span_orphans_widows` | PASS | 1 | 595.3x841.9 | 6577 | 60250 B, 1p, 595.3x841.9pt, 9 vec, SSIM=0.9646, text=99.3%, 6.58ms vs 759ms Chrome |
| `125_writing_mode_vertical_rl_sidebar_and_table` | PASS | 1 | 595.3x841.9 | 5372 | 44942 B, 1p, 595.3x841.9pt, 203 vec, SSIM=0.9519, text=100.0%, 5.37ms vs 931ms Chrome |
| `126_interactive_acroform_fillable_tax_onboarding` | PASS | 1 | 595.3x841.9 | 3471 | 53337 B, 1p, 595.3x841.9pt, 48 vec, SSIM=0.9750, text=100.0%, 3.47ms vs 818ms Chrome |
| `127_interactive_acroform_pdfa3_compliance_form` | PASS | 1 | 595.3x841.9 | 4620 | 43416 B, 1p, 595.3x841.9pt, 27 vec, SSIM=0.9793, text=100.0%, 4.62ms vs 1130ms Chrome |
| `128_multicurrency_saas_billing_ledger` | PASS | 2 | 595.3x841.9 | 27864 | 115396 B, 2p, 595.3x841.9pt, 585 vec, SSIM=0.9675, text=100.0%, 27.86ms vs 1754ms Chrome |
| `129_pharma_lab_coa_specifications` | PASS | 1 | 595.3x841.9 | 11809 | 57598 B, 1p, 595.3x841.9pt, 201 vec, SSIM=0.9451, text=100.0%, 11.81ms vs 1360ms Chrome |
| `130_airline_eticket_itinerary_receipt` | PASS | 1 | 595.3x841.9 | 8931 | 47229 B, 1p, 595.3x841.9pt, 65 vec, SSIM=0.9836, text=100.0%, 8.93ms vs 1180ms Chrome |
| `131_engineering_datasheet_electrical_specs` | PASS | 1 | 595.3x841.9 | 5817 | 67321 B, 1p, 595.3x841.9pt, 191 vec, SSIM=0.9797, text=100.0%, 5.82ms vs 854ms Chrome |
| `132_architecture_blueprint_title_block` | PASS | 1 | 841.9x595.3 | 3787 | 35935 B, 1p, 841.9x595.3pt, 115 vec, SSIM=0.9669, text=100.0%, 3.79ms vs 961ms Chrome |
| `133_dark_mode_executive_pitch_deck` | PASS | 3 | 841.9x595.3 | 4314 | 46649 B, 3p, 841.9x595.3pt, 42 vec, SSIM=0.9922, text=100.0%, 4.31ms vs 1386ms Chrome |
| `134_academic_thesis_nested_counters_orphans` | PASS | 2 | 595.3x841.9 | 3436 | 46546 B, 2p, 595.3x841.9pt, 5 vec, SSIM=0.9862, text=100.0%, 3.44ms vs 755ms Chrome |
| `135_vertical_rl_magazine_feature_spread` | PASS | 1 | 595.3x841.9 | 4220 | 53550 B, 1p, 595.3x841.9pt, 4 vec, SSIM=0.9906, text=100.0%, 4.22ms vs 697ms Chrome |
| `136_comprehensive_pass9_enterprise_packet` | PASS | 2 | 595.3x841.9 | 5712 | 51635 B, 2p, 595.3x841.9pt, 26 vec, SSIM=0.9912, text=100.0%, 5.71ms vs 1468ms Chrome |
| `137_css_logical_properties_ltr_vs_rtl` | PASS | 1 | 595.3x841.9 | 3175 | 33220 B, 1p, 595.3x841.9pt, 46 vec, SSIM=0.9902, text=100.0%, 3.17ms vs 965ms Chrome |
| `138_rtl_hebrew_bilingual_invoice` | PASS | 1 | 595.3x841.9 | 4106 | 35445 B, 1p, 595.3x841.9pt, 32 vec, SSIM=0.9881, text=99.0%, 4.11ms vs 896ms Chrome |
| `139_rtl_arabic_bilingual_statement` | PASS | 1 | 595.3x841.9 | 5908 | 57089 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9900, text=95.0%, 5.91ms vs 686ms Chrome |
| `140_rtl_bidi_mixed_inline_technical_notes` | PASS | 1 | 595.3x841.9 | 3492 | 64667 B, 1p, 595.3x841.9pt, 18 vec, SSIM=0.9866, text=95.3%, 3.49ms vs 883ms Chrome |
| `141_multiscript_unicode_scientific_report` | PASS | 1 | 595.3x841.9 | 13512 | 88611 B, 1p, 595.3x841.9pt, 49 vec, SSIM=0.9868, text=100.0%, 13.51ms vs 4549ms Chrome |
| `142_multifont_fallback_code_and_box_drawing` | PASS | 1 | 595.3x841.9 | 6562 | 47032 B, 1p, 595.3x841.9pt, 5 vec, SSIM=0.9920, text=100.0%, 6.56ms vs 640ms Chrome |
| `143_saas_soc2_compliance_audit_report` | PASS | 2 | 595.3x841.9 | 7031 | 75035 B, 2p, 595.3x841.9pt, 89 vec, SSIM=0.9818, text=100.0%, 7.03ms vs 739ms Chrome |
| `144_logistics_ocean_bill_of_lading` | PASS | 1 | 595.3x841.9 | 5641 | 53786 B, 1p, 595.3x841.9pt, 118 vec, SSIM=0.9699, text=100.0%, 5.64ms vs 1129ms Chrome |
| `145_university_official_academic_transcript` | PASS | 1 | 595.3x841.9 | 7499 | 79473 B, 1p, 595.3x841.9pt, 77 vec, SSIM=0.9927, text=100.0%, 7.50ms vs 711ms Chrome |
| `146_multicolumn_financial_fund_prospectus` | PASS | 2 | 595.3x841.9 | 7460 | 70985 B, 2p, 595.3x841.9pt, 60 vec, SSIM=0.9838, text=100.0%, 7.46ms vs 850ms Chrome |
| `147_software_architecture_diagram_svg_grid_links` | PASS | 1 | 595.3x841.9 | 5810 | 60904 B, 1p, 595.3x841.9pt, 38 vec, SSIM=0.9882, text=100.0%, 5.81ms vs 1227ms Chrome |
| `148_international_customs_commercial_invoice` | PASS | 1 | 595.3x841.9 | 4728 | 52792 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9836, text=100.0%, 4.73ms vs 629ms Chrome |
| `149_rtl_flexbox_grid_and_table_showcase` | PASS | 1 | 595.3x841.9 | 3589 | 36059 B, 1p, 595.3x841.9pt, 63 vec, SSIM=0.9943, text=98.4%, 3.59ms vs 724ms Chrome |
| `150_clinical_trial_biostatistics_report` | PASS | 1 | 595.3x841.9 | 4356 | 51661 B, 1p, 595.3x841.9pt, 51 vec, SSIM=0.9901, text=100.0%, 4.36ms vs 824ms Chrome |
| `151_enterprise_cloud_sla_and_architecture_brief` | PASS | 1 | 595.3x841.9 | 4677 | 51880 B, 1p, 595.3x841.9pt, 58 vec, SSIM=0.9886, text=100.0%, 4.68ms vs 748ms Chrome |
| `152_comprehensive_pass10_global_enterprise_dossier` | PASS | 2 | 595.3x841.9 | 6759 | 92150 B, 2p, 595.3x841.9pt, 47 vec, SSIM=0.9930, text=97.8%, 6.76ms vs 753ms Chrome |
| `153_css_supports_progressive_enhancement` | PASS | 1 | 595.3x841.9 | 2791 | 41678 B, 1p, 595.3x841.9pt, 21 vec, SSIM=0.9932, text=100.0%, 2.79ms vs 685ms Chrome |
| `154_clip_path_circle_polygon_inset_avatars_badges` | PASS | 1 | 595.3x841.9 | 2496 | 32626 B, 1p, 595.3x841.9pt, 14 vec, SSIM=0.9925, text=100.0%, 2.50ms vs 1083ms Chrome |
| `155_filter_grayscale_opacity_monochrome_print_cards` | PASS | 1 | 595.3x841.9 | 4982 | 37850 B, 1p, 595.3x841.9pt, 33 vec, SSIM=0.9585, text=100.0%, 4.98ms vs 887ms Chrome |
| `156_encrypted_confidential_payslip_poppler_live` | PASS | 1 | 595.3x841.9 | 3933 | 36737 B, 1p, 595.3x841.9pt, 48 vec, SSIM=0.9885, text=100.0%, 3.93ms vs 624ms Chrome |
| `157_encrypted_medical_record_no_print_no_copy` | PASS | 1 | 595.3x841.9 | 5636 | 34980 B, 1p, 595.3x841.9pt, 29 vec, SSIM=0.9922, text=100.0%, 5.64ms vs 1051ms Chrome |
| `158_eu_multilingual_customs_declaration_cn23` | PASS | 1 | 595.3x841.9 | 4496 | 47114 B, 1p, 595.3x841.9pt, 121 vec, SSIM=0.9928, text=100.0%, 4.50ms vs 617ms Chrome |
| `159_enterprise_saas_invoice_qr_sepa_transfer_stub` | PASS | 1 | 595.3x841.9 | 4624 | 40961 B, 1p, 595.3x841.9pt, 52 vec, SSIM=0.9805, text=100.0%, 4.62ms vs 635ms Chrome |
| `160_stock_portfolio_quarterly_statement_svg_charts` | PASS | 1 | 595.3x841.9 | 6744 | 48107 B, 1p, 595.3x841.9pt, 81 vec, SSIM=0.9833, text=100.0%, 6.74ms vs 836ms Chrome |
| `161_conference_badge_sheet_clip_path_cutlines` | PASS | 1 | 595.3x841.9 | 6014 | 34543 B, 1p, 595.3x841.9pt, 44 vec, SSIM=0.9782, text=100.0%, 6.01ms vs 738ms Chrome |
| `162_clinical_trial_protocol_cover_and_schedule` | PASS | 2 | 595.3x841.9 | 12500 | 88526 B, 2p, 595.3x841.9pt, 488 vec, SSIM=0.9718, text=100.0%, 12.50ms vs 760ms Chrome |
| `163_museum_exhibition_catalog_grayscale_gallery` | PASS | 1 | 595.3x841.9 | 6281 | 42518 B, 1p, 595.3x841.9pt, 23 vec, SSIM=0.9732, text=100.0%, 6.28ms vs 856ms Chrome |
| `164_dense_three_column_financial_footnote_table` | PASS | 1 | 595.3x841.9 | 4413 | 45568 B, 1p, 595.3x841.9pt, 43 vec, SSIM=0.9592, text=100.0%, 4.41ms vs 830ms Chrome |
| `165_architectural_permit_cover_sheet_landscape` | PASS | 1 | 841.9x595.3 | 4278 | 42211 B, 1p, 841.9x595.3pt, 97 vec, SSIM=0.9839, text=100.0%, 4.28ms vs 999ms Chrome |
| `166_encrypted_board_resolution_minutes` | PASS | 1 | 595.3x841.9 | 3968 | 54950 B, 1p, 595.3x841.9pt, 73 vec, SSIM=0.9947, text=100.0%, 3.97ms vs 683ms Chrome |
| `167_clip_path_diagonal_hero_marketing_onesheet` | PASS | 1 | 595.3x841.9 | 2731 | 34141 B, 1p, 595.3x841.9pt, 13 vec, SSIM=0.9966, text=100.0%, 2.73ms vs 1846ms Chrome |
| `168_supports_grid_fallback_financial_summary` | PASS | 1 | 595.3x841.9 | 3036 | 31177 B, 1p, 595.3x841.9pt, 57 vec, SSIM=0.9935, text=100.0%, 3.04ms vs 1052ms Chrome |
| `169_supply_chain_cold_chain_temperature_log` | PASS | 1 | 595.3x841.9 | 3761 | 34037 B, 1p, 595.3x841.9pt, 43 vec, SSIM=0.9855, text=100.0%, 3.76ms vs 1023ms Chrome |
| `170_multipage_software_sbom_license_manifest` | PASS | 2 | 595.3x841.9 | 21749 | 97068 B, 2p, 595.3x841.9pt, 453 vec, SSIM=0.9712, text=100.0%, 21.75ms vs 1537ms Chrome |
| `171_patent_filing_abstract_and_svg_schematic` | PASS | 1 | 595.3x841.9 | 4006 | 44873 B, 1p, 595.3x841.9pt, 11 vec, SSIM=0.9828, text=100.0%, 4.01ms vs 1267ms Chrome |
| `172_maritime_charter_party_laytime_statement` | PASS | 1 | 595.3x841.9 | 4159 | 40070 B, 1p, 595.3x841.9pt, 56 vec, SSIM=0.9907, text=100.0%, 4.16ms vs 1280ms Chrome |
| `173_renewable_energy_solar_yield_audit_report` | PASS | 1 | 595.3x841.9 | 5146 | 41512 B, 1p, 595.3x841.9pt, 61 vec, SSIM=0.9878, text=100.0%, 5.15ms vs 1235ms Chrome |
| `174_cybersecurity_penetration_test_executive_brief` | PASS | 1 | 595.3x841.9 | 6166 | 47115 B, 1p, 595.3x841.9pt, 42 vec, SSIM=0.9938, text=100.0%, 6.17ms vs 1252ms Chrome |
| `175_multilingual_rtl_hebrew_arabic_customs_packing_list` | PASS | 1 | 595.3x841.9 | 3641 | 51322 B, 1p, 595.3x841.9pt, 35 vec, SSIM=0.9939, text=98.7%, 3.64ms vs 1243ms Chrome |
| `176_comprehensive_pass11_enterprise_release_dossier` | PASS | 1 | 595.3x841.9 | 4503 | 51897 B, 1p, 595.3x841.9pt, 27 vec, SSIM=0.9888, text=100.0%, 4.50ms vs 1317ms Chrome |
