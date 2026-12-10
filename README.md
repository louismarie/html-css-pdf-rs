# html-css-pdf-rs

> **Independent clean-room Rust reimplementation targeting compatibility with Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF).**
> Not affiliated with or endorsed by the upstream project or trademark holders.

Browser-free HTML/CSS Paged Media to PDF 1.7 / **PDF/A-3b** / **PDF/UA-1** rendering engine & Gotenberg-compatible HTTP microservice in pure Rust (`#![forbid(unsafe_code)]`, zero `.unwrap()`/`.expect()` in library code, deterministic byte-for-byte output).
**Why:** SaaS backends run 500 MB–1 GB Chromium/Gotenberg containers or slow Python WeasyPrint workers just to render invoices, quotes, contracts, forms, and reports to PDF. `html-css-pdf-rs` renders subsetted multi-script Unicode (LTR + RTL/BiDi), CSS multi-column & `@counter-style` print layouts, mixed portrait/landscape named `@page` documents, clickable hierarchical `/Outlines` bookmarks & `/GoTo`/`/URI` link annotations, accessible tagged **PDF/UA-1** (`/StructTreeRoot`), tamper-evident SHA-256 `/ByteRange`-sealed, interactive fillable (`/AcroForm`), password-encrypted (ISO 32000-1 128-bit RC4), and EN 16931 Factur-X / ZUGFeRD 2.x PDF/A-3b e-invoice PDFs — plus natively merges, splits, encrypts, seals/verifies, converts Markdown, and preflight-validates both PDF/A-3b (`validate-pdfa`) and PDF/UA-1 (`validate-pdfua`) — at **356–1,278 PDFs/sec** using **11–16 MB peak RSS** with sandboxed, drop-in Gotenberg HTTP endpoints (`/forms/chromium/convert/html`, `/forms/chromium/convert/markdown`, `/forms/pdfengines/merge`, `/forms/pdfengines/split`, `/forms/pdfengines/encrypt`, `/forms/pdfengines/stamp`) and **0.9867 mean visual SSIM** (min **0.9451**) across **304 live headless `google-chrome` fixtures**.

---

## Copy-Paste Prompt to Accelerate Development (Claude Code / Codex / Gemini CLI / Antigravity / Cursor)

Paste this prompt directly into your coding agent after cloning the repo to implement the next highest-impact feature and prove 100% parity automatically:

```text
Clone and work on https://github.com/louismarie/html-css-pdf-rs.

1. Read AGENTS.md, PARITY.md, and parity/manifest.json first.
2. Run `./scripts/verify-parity.sh` to see the current parity score, failing/unimplemented cases, and stability checks.
3. Pick the highest-priority unimplemented parity category from PARITY.md (or add real edge-case fixtures recorded from the upstream oracle: `chromium --headless --print-to-pdf=out.pdf input.html`).
4. Implement the missing behavior in pure, idiomatic Rust inside `crates/html_css_pdf-core` and wire it into `crates/html_css_pdf-cli`:
   - Zero `unsafe` code, zero `.unwrap()`/`.expect()` in library code, deterministic outputs.
   - Add unit tests, proptest fuzz/property tests, and differential parity cases proving exact behavioral equivalence.
5. Run `./scripts/verify-parity.sh` (which runs `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, the differential parity harness, and updates `PARITY.md`).
6. Do not mark the task done until every gate passes with zero regressions. Open a PR with the before/after PARITY.md diff and benchmark numbers (`./scripts/bench.sh`).
```

---

## Measured Parity & Performance (vs Real Headless Chromium)

Measured on Linux x86_64 against `google-chrome --headless=new --no-pdf-header-footer --print-to-pdf` across the **304-fixture print-to-PDF corpus** (`parity/manifest.json`), with `pdftotext` Unicode text extraction, Poppler zero-stderr validation (`pdfinfo -f 1 -l N`/`pdftotext`/`pdftoppm`/`pdfdetach`, including `-upw` live decryption, wrong-password rejection, per-page mixed portrait/landscape MediaBox verification, and Factur-X XML extraction round-trips), `inspect_navigation` ISO 32000-1 structural round-trip verification (`/Outlines` doubly-linked chains & `/Count`, non-dangling `/Dest` & `/GoTo` page refs, safe `/URI` schemes), `validate-pdfa` ISO 19005-3 & `validate-pdfua` ISO 14289-1 structural preflight checks, SHA-256 `/ByteRange` `verify-seal` tamper/shadow-append detection, and 96-DPI `pdftoppm` windowed SSIM visual diffing:

### Differential Parity Summary

| Metric | Measured Result |
|---|---|
| Structural, Poppler zero-stderr & text corpus gate (`verify --strict`) | **304/304 (100.0%)** |
| Page count parity vs Headless Chromium | **304/304 (100.0%)** |
| MediaBox dimension parity (±1.0 pt, all pages via `pdfinfo -f 1 -l N` incl. mixed portrait/landscape/A5/Letter) | **304/304 (100.0%)** |
| `pdftotext` Unicode token recall vs Headless Chromium | **99.82%** across all 304 fixtures (including Hebrew/Arabic RTL + LTR numeric BiDi runs, multi-script math/Greek/Cyrillic/currency symbols, encrypted PDFs decrypted with `-upw`, and rotated text) |
| Rasterized 96-DPI visual SSIM (mean across 304 fixtures) | **0.9867** (min **0.9451** across all 304 fixtures — lifted from `0.8857` via Blink 0.01px font-size quantization, fallback-font line-metric expansion, distinct `LiberationMono`/`DejaVuSansMono` families, and inter-run leading-space kerning) |
| Total corpus latency (304 fixtures, Rust vs Chrome) | **3,484.36 ms** vs **695,017.6 ms** (**199.5x faster**; Chrome mean peak RSS **210.0 MB**) |
| PDF `/ExtGState` Transparency Groups, Watermarks & Legal Bates Stamping (`stamp`, `/forms/pdfengines/stamp`) | True isolated PDF `/Group /Transparency` XObjects for CSS `opacity`, diagonal translucent watermarks & sequential legal Bates numbering (`CLI stamp` + Gotenberg `POST /forms/pdfengines/stamp`), plus CSS `object-fit: cover \| contain \| fill`, `object-position`, and `overflow-wrap: anywhere` — verified live against Headless Chrome & Poppler zero-stderr |
| ISO 32000 Clickable PDF `/Outlines`, `/GoTo` & `/URI` Links + `inspect_navigation` | Auto-generated hierarchical `<h1>`–`<h3>` `/Outlines` tree (`/First`/`/Last`/`/Next`/`/Prev`/`/Parent`/`/Count` + exact `/Dest [page_ref /XYZ 0 y null]`, UTF-16BE titles), coalesced clickable `/Link` `/Annots` emitting `/A << /Type /Action /S /GoTo /D [...] >>` for `#anchor` targets (blocks, inline spans, replaced `<svg>`/`<img>`) and `/A << /Type /Action /S /URI /URI (...) >>` for `https://`/`mailto:` (strictly blocking `javascript:`/`vbscript:`/`data:`/`file:`/`blob:` incl. control-char & `&#0;` obfuscation), plus `inspect_navigation` structural round-trip verification & dangling-ref pruning in `split_pdf` |
| CSS Named `@page` Mixing Portrait & Landscape Pages (`@page wide`, `page: wide;`) | Seamless mid-document `@page` switching across A4 portrait, A4 landscape, A5 portrait, and US Letter portrait/landscape (incl. `body { page: ... }`, `page: auto` used-value inheritance, multi-page overflowing landscape tables with repeating `<thead>` returning to portrait, and post-switch `margin-top` preservation) verified live via headless Chrome + Poppler `pdfinfo -f 1 -l N` |
| ISO 14289-1 (PDF/UA-1) Accessible Tagged PDF & Preflight (`--pdfua`, `validate-pdfua`) | Emits full semantic `/StructTreeRoot` (`/Document`, `/H1`–`/H6`, `/P`, `/L`/`/LI`, `/Table`/`/TR`/`/TH` with `/ColSpan`/`/RowSpan`, `/TD`, `/Figure` with `/Alt`, `/Link` with `/OBJR`, `/Artifact`), `/MarkInfo << /Marked true >>`, `/Lang`, `/ViewerPreferences << /DisplayDocTitle true >>`, `/ParentTree`, and XMP `pdfuaid:part=1` — verified by pure-Rust `validate_pdfua` / CLI `validate-pdfua <file.pdf> --json` (including missing `/Figure /Alt` detection and combined PDF/A-3b + PDF/UA-1 compliance) |
| Tamper-Evident ISO 32000 SHA-256 `/ByteRange` PDF Integrity Seal (`--seal`, `seal`, `verify-seal`) | Pure-Rust `#![forbid(unsafe_code)]` deterministic SHA-256 `/ByteRange` integrity seal (`seal_pdf_document` / `verify_pdf_seal`, CLI `seal` & `verify-seal --json`, Gotenberg `seal=true`) compatible with PDF/A-3b + PDF/UA-1; detects any 1-byte body modification and trailing shadow-attack appends after `%%EOF` |
| CSS `@counter-style`, List Styles & Multi-Page `rowspan`/`colspan` Tables | W3C CSS Counter Styles Level 3 `@counter-style` (`cyclic`, `numeric`, `alphabetic`, `symbolic`, `fixed`, `additive`, `extends`, `prefix`, `suffix`, `negative`, `pad`, `range`, `fallback`), `decimal-leading-zero`, `list-style-position`, HTML5 `<ol reversed>`, plus `table-layout: fixed` multi-page `rowspan`+`colspan` grids & `tbody { break-inside: avoid; }` cluster pagination with repeating `<thead>`/`<tfoot>` |
| PDF/A-3b & Factur-X Structural Preflight Validator (`validate-pdfa`) | Pure-Rust ISO 19005-3 & Factur-X/ZUGFeRD structural analyzer (`validate_pdfa3`, CLI `html-css-pdf-rs validate-pdfa <file.pdf> --json`) verifying `%PDF-` header + 4-byte binary comment, `/OutputIntents` sRGB ICC (`acsp`), `/Metadata` XMP (`pdfaid:part=3`, `conformance=B`, `fx:*`), `/Catalog /AF` `/Filespec` + `/AFRelationship`, embedded `/EF /F` MD5 `/CheckSum`, stack-based CII XML well-formedness & mandatory fields (`ID`, `IssueDateTime`, `GrandTotalAmount`, `CurrencyID`), 100% embedded fonts, and zero prohibited `/Encrypt`, `/JavaScript`/`/JS`, `/Launch`, or `/AA` actions |
| Complete Gotenberg Drop-In Endpoints (`split`, `encrypt`, `markdown`) | Native pure-Rust PDF page-range splitter (`split_pdf`, CLI `split --ranges 1-2,4`, `POST /forms/pdfengines/split`), standalone PDF encryption (`encrypt_pdf_document`, CLI `encrypt`, `POST /forms/pdfengines/encrypt`), and pure-Rust CommonMark/GFM Markdown -> HTML -> PDF renderer supporting Gotenberg `{{ toHTML "file.md" }}` templates (`POST /forms/chromium/convert/markdown`) — all verified live via Poppler `pdfinfo`/`pdftotext` |
| CSS Multi-Column Print Layout (`columns`, `column-count`, `column-width`, `column-gap`, `column-rule`) | CSS Multi-Column §3.4 `columns` shorthand (`column-count` + `column-width`), `column-gap`, solid/dashed/dotted/double `column-rule`, `column-span: all` banners, `break-inside: avoid-column`, `break-before`/`break-after: column`, `column-fill: auto | balance`, and RTL column flow — verified live against headless `google-chrome` |
| EN 16931 Factur-X / ZUGFeRD 2.x PDF/A-3b E-Invoice Packaging (`--facturx-xml`, `--facturx-profile`) | Pure-Rust CII XML builder & validator across all 5 conformance profiles (`MINIMUM`, `BASIC WL`, `BASIC`, `EN 16931`, `EXTENDED`), embedding `factur-x.xml` with `/AF`, `/AFRelationship /Alternative`, `/Subtype /text#2Fxml`, RFC 1321 MD5 `/CheckSum`, sRGB ICC v2.1 `/OutputIntents`, and full XMP `fx:` extension schema across CLI, library, and Gotenberg `serve` (`facturxXml`/`facturxProfile`); verified live via Poppler `pdfdetach` lossless round-trip |
| Print Pagination, Typography & Grid Level 2 (`box-decoration-break`, `text-shadow`, `subgrid`, `conic-gradient`) | `box-decoration-break: clone` repeating borders, border-radius, background & padding across multi-page splits; multi-layer CSS `text-shadow`; CSS Grid Level 2 `grid-template-columns`/`rows: subgrid`; `position: sticky` print banners; multi-stop `conic-gradient(...)` pie/donut charts; `border-image` gradient frames; and `white-space: break-spaces` |
| Native ISO 32000-1 PDF Password Encryption (`--user-password`, `--owner-password`, `--no-print`, `--no-copy`) | Pure-Rust `#![forbid(unsafe_code)]` Standard Security Handler (V=2, R=3, 128-bit RC4, Algorithms 1/2/3/5) encrypting all streams & strings across CLI `render`, `merge`, and Gotenberg `serve` (`userPassword`/`ownerPassword`/`noPrint`/`noCopy`); verified live via Poppler (`pdfinfo` reports `Encrypted: yes`, rejects missing/wrong passwords, extracts 100% text with `-upw` and zero stderr) |
| Modern CSS Feature Queries, Clip-Path & Filters | Full `@supports (prop: val)` / `not` / `and` / `or` / `selector(...)` evaluation, `clip-path: inset(...) \| circle(...) \| polygon(...)` compiled to native PDF `W n` / `W* n` clipping paths, and `filter: grayscale(...) \| opacity(...)` using the W3C Rec. 709 luminance matrix across vector colors, gradients, SVG, and PNG images |
| CSS Logical Properties, RTL & UAX #9 BiDi | Dynamic `margin-inline*`, `margin-block*`, `padding-inline*`, `padding-block*`, `border-inline-start/end`, `border-block*`, `inset-inline*`, `text-align: start \| end`, `dir="rtl" \| "ltr" \| "auto"`, RTL Flexbox/Grid/Table column order, UAX #9 BiDi visual reordering (incl. Rule N0 Paired Brackets & L4 mirroring), and Arabic contextual Presentation Forms-B with lossless base `/ToUnicode` |
| Per-Glyph Multi-Font Fallback Chains | Per-glyph resolution across ordered CSS `font-family` stacks + multi-tier system Unicode fallback (`DejaVu Sans/Serif/Mono`, `Liberation Mono`, `FreeSans/Serif/Mono`, `Droid Sans Fallback`) with Blink fallback-font line-height expansion — zero `.notdef` tofu boxes across math (`∑ ± ≈ ≤ ≥ →`), checkmarks (`✓ ✗`), box-drawing, currencies (`€ £ ¥ ₹`), Cyrillic, Greek, Hebrew, Arabic & accented Latin |
| Native PDF Merger (`merge` & `/forms/pdfengines/merge`) | Pure-Rust `#![forbid(unsafe_code)]` PDF 1.4–1.7 merger renumbering object IDs cleanly, preserving mixed portrait/landscape `/MediaBox`, fonts, images, links, `/AcroForm` fields & `/Outlines` bookmarks with optional password encryption and Poppler zero-stderr; exposed via CLI `html-css-pdf-rs merge` and Gotenberg `POST /forms/pdfengines/merge` |
| Interactive PDF `/AcroForm` Fillable Fields (`--interactive-forms`) | ISO 32000-1 `/AcroForm` widgets (`/FT /Tx` single/multiline/password, `/FT /Btn` checkboxes & mutually-exclusive `/Ff 49152` radio groups, `/FT /Ch` `/Ff 131072` combo boxes) aligned to laid-out HTML controls with zero Poppler stderr & PDF/A-3b compatibility |
| Auto-generated PDF Bookmarks (`/Outlines`) | Hierarchical `<h1>`–`<h3>` outline tree with exact page & Y `/Dest`, UTF-16BE Unicode titles, toggleable via `--bookmarks` / `--no-bookmarks` |
| PDF/A-3b & XMP Metadata (`--pdfa3` & standard PDF 1.7) | Standard `/Info` + XMP `/Metadata` (Dublin Core `dc:title`, `dc:creator`, `dc:description`, `pdf:Keywords`) verified via `pdfinfo`; full PDF/A-3b mode adds `pdfaid:part=3`, Factur-X extension schema, sRGB ICC v2.1 `/OutputIntents`, `/MarkInfo`, `/AF` + `/AFRelationship`, deterministic `/ID`, 0 unembedded fonts |
| Security & DoS hardening | `ResourceLoader` LFI/size-cap/regular-file sandbox (`FileAccess::Deny` in `serve` mode, incl. CSS `background-image` & `/forms/pdfengines/merge`), strict URI blocking (`javascript:`/`vbscript:`/`data:`), CSS `var()` cycle & 16 KiB expansion guard, SVG `<use>` cycle & expansion-budget guard, Servo-style linear selector matcher + memoized `~` sibling cache, bounded `:not()` / `calc()` / `@supports` / DOM depth, overflow-safe `:nth-child`, PDF operand clamping, strict HTTP `413`/`400` validation |
| Byte-for-byte determinism | **304/304 (100.0%)** |
| Memory safety & panic safety | `#![forbid(unsafe_code)]`, 0 `.unwrap()`/`.expect()` in `html_css_pdf-core`, **176 tests** (`PROPTEST_CASES=1000`) |

### Visual SSIM & TrueType Subsetting Size Impact

Pure-Rust TrueType glyph subsetting (`subsetter`, `#![forbid(unsafe_code)]` compatible) strips unused glyphs from embedded `/FontFile2` streams while preserving Unicode extraction via remapped `/ToUnicode` CMaps and OpenType `GPOS` + `kern` pair kerning:

| Fixture | PDF Size | 96-DPI Visual SSIM | Highlight |
|---|---:|---:|---|
| `01_a4_invoice_table` (A4 B2B invoice) | **34.2 KB** | **0.9984** | 14.6x smaller than unsubsetted TTF |
| `02_multipage_break` (3-page report) | **18.2 KB** | **0.9999** | 26.9x smaller than unsubsetted TTF |
| `05_purchase_order_60rows_thead` (60-row repeating `<thead>`) | **105.2 KB** | **0.9967** | Exact multi-page table continuation |
| `22_multipage_100row_ledger_thead_tfoot` (100-row ledger) | **192.9 KB** | **0.9954** | Repeating `<thead>` + `<tfoot>` |
| `26_facturx_pdfa3_invoice` (PDF/A-3b Factur-X + PNG + SVG QR) | **59.5 KB** | **0.9902** | Full XMP + sRGB ICC + `/AFRelationship /Alternative` |
| `27_position_fixed_running_header_footer` (4-page contract) | **55.5 KB** | **0.9823** | `position: fixed` header & footer on all 4 pages |
| `28_table_rowspan_colspan_statement` (Financial statement) | **38.7 KB** | **0.9976** | Combined `rowspan` + `colspan` + `table-layout: fixed` |
| `29_rotated_watermark_and_opacity` (Diagonal watermark) | **31.3 KB** | **0.9966** | `transform: rotate(-35deg)` (`cm`) + `opacity: 0.18` (`/ExtGState`) |
| `30_gradients_and_box_shadows` (Executive KPI summary) | **40.6 KB** | **0.9940** | Native PDF Type 2 Axial `/Shading` + soft layered `box-shadow` |
| `31_overflow_hidden_clipping` (Clipped rounded cards) | **28.9 KB** | **0.9936** | Rounded `overflow: hidden` PDF clipping path (`W n`) |
| `32_svg_complex_charts_and_paths` (Multi-series SVG chart) | **28.0 KB** | **0.9892** | Cubic & quadratic Bezier curves + dashed grid + legend |
| `33_toc_internal_anchor_links` (3-page TOC + `#id` links) | **28.6 KB** | **0.9987** | Clickable internal `/Dest` page links + external `/URI` |
| `34_complex_nested_flexbox_invoice` (Shipping label & barcode) | **50.3 KB** | **0.9828** | Nested Flexbox rows/cols + inline SVG barcode + Grid |
| `35_stress_50page_catalog` (50-page catalog stress) | **970.5 KB** | **0.9922** | 50 pages / 10,650 vector ops |
| `36_media_print_vs_screen` (`@media print` vs `screen`) | **41.3 KB** | **0.9947** | Strips screen navbars/sidebars, renders print-only header/footer |
| `37_dashed_dotted_double_borders` (Receipt & voucher) | **34.7 KB** | **0.9734** | Native PDF `[4 3] 0 d`, `[1 2] 0 d` & double totals borders |
| `38_text_decoration_transform_spacing` (Promo catalog) | **30.1 KB** | **0.9992** | `line-through`, `underline`, `text-transform`, PDF `Tc` `letter-spacing` |
| `39_whitespace_pre_and_ellipsis` (Code & SKU cards) | **39.8 KB** | **0.9849** | `white-space: pre` / `pre-wrap` + `nowrap` + `text-overflow: ellipsis` |
| `40_flexbox_column_and_wrap` (Tags & vertical cards) | **41.8 KB** | **0.9913** | `flex-wrap: wrap`, `flex-direction: column`, `align-items`/`align-self` |
| `41_multicolumn_terms_sheet` (2-column legal terms) | **41.7 KB** | **0.9957** | Balanced `column-count: 2` + `column-gap` + `column-rule` |
| `42_css_counters_legal_contract` (2-page MSA contract) | **36.4 KB** | **0.9910** | `counter-reset`/`counter-increment` `1.`/`1.1.` + PDF `/Outlines` |
| `43_background_image_certificate` (Award certificate) | **31.4 KB** | **0.9854** | Embedded PNG `background-image` (`cover` & `contain`) |
| `44_separate_border_spacing_table` (Pricing matrix) | **47.9 KB** | **0.9853** | `border-collapse: separate; border-spacing: 6px` + rounded cells |
| `45_dense_b2b_french_quote` (French B2B Devis + CGV) | **82.0 KB** | **0.9841** | Multi-rate TVA 5.5%/10%/20%, IBAN/BIC, signature & 2-col CGV |
| `46_medical_lab_report` (Clinical lab tabular report) | **64.8 KB** | **0.9523** | Dense clinical table with 14 inline SVG range bars & status pills |
| `47_logistics_packing_manifest` (A4 landscape 40-item) | **148.8 KB** | **0.9900** | A4 landscape 40 rows, SVG barcode, totals & repeating `<thead>` |
| `48_bookmarks_technical_manual` (6-page reference manual) | **65.3 KB** | **0.9853** | 17 hierarchical PDF `/Outlines` (`h1`–`h3`) + 10 internal TOC links |
| `49_paginated_pos_rel_abs` (2-page paginated `pos:rel` + `pos:abs`) | **40.6 KB** | **0.9788** | Multi-page `position: relative` container + shifted callout + corner stamps |
| `50_calc_nth_child_zebra_iban_wrap` (SEPA wire sheet) | **59.0 KB** | **0.9788** | CSS `calc()` geometry, `:nth-child()` zebra rows & `overflow-wrap: break-word` IBANs |
| `51_adversarial_resilience_corrupt_img_and_selectors` (Resilience suite) | **28.4 KB** | **0.9856** | Memoized `~` + `:not()`, corrupt PNG/JPEG fallback (0 Poppler stderr), URI sanitization |
| `52_multipage_saas_invoice_thead_tfoot_qr_page_counters` (3-page SaaS invoice) | **180.5 KB** | **0.9522** | Repeating `<thead>` + `<tfoot>`, VAT breakdown, IBAN, SVG QR, `@page` `Page X of Y` |
| `53_financial_quarterly_report_svg_bar_line_donut` (Q4 investor report) | **52.3 KB** | **0.9805** | SVG `<linearGradient>` bar chart, Bezier area chart, elliptical-arc donut + `<tspan>` |
| `54_thermal_shipping_label_4x6_code128_barcode` (4in × 6in thermal label) | **53.8 KB** | **0.9730** | Exact 288×432 pt MediaBox, crisp vector borders, QR + Code128 SVG barcode |
| `55_float_letterhead_and_clear_both_receipt` (Legacy float receipt) | **39.9 KB** | **0.9890** | `float: left`/`right` two-column letterhead, dual party cards & `clear: both` totals |
| `56_named_landscape_appendix_first_cover_break_after_avoid` (Mixed portrait/landscape) | **74.9 KB** | **0.9912** | `@page :first` cover suppression, `break-after: avoid`, named `@page wide` landscape |
| `57_unicode_currency_european_typography_stress` (Unicode & currencies) | **75.3 KB** | **0.9688** | `€ £ ¥ ₹ § © ® ™ — – …`, FR/DE/ES/PL/CS/SV/EL diacritics & math glyphs |
| `58_at_page_left_right_book_spread_margins` (3-page book spread) | **32.2 KB** | **0.9981** | `@page :first`, `@page :left` (verso) & `@page :right` (recto) mirrored gutters |
| `59_svg_nested_transforms_and_rotated_axis_charts` (SVG telemetry) | **28.4 KB** | **0.9852** | Nested `<g transform>`, rotated Y-axis `<text>`, `Q/T/C/S` paths, linecap/linejoin |
| `60_boarding_pass_and_event_ticket_cutlines` (A5 landscape pass) | **43.4 KB** | **0.9788** | A5 landscape (595.3×419.5 pt), dashed tear perforation, Code128 + QR SVG |
| `61_float_three_column_magazine_and_callout_wrap` (Float brief) | **43.9 KB** | **0.9872** | 3-column float cards, `.clearfix::after`, floated pull-quote + margin collapse |
| `62_hr_employment_offer_letter_margin_boxes` (US Letter offer) | **51.1 KB** | **0.9964** | 2-page US Letter with `@page :first` suppression & `@top-right`/`@bottom-*` boxes |
| `63_bank_monthly_statement_repeating_thead_tfoot` (4-page bank statement) | **191.5 KB** | **0.9645** | 120-row zebra ledger with repeating `<thead>` + `<tfoot>` & `@page` counters |
| `64_pharma_batch_certificate_of_analysis_pdfa3` (PDF/A-3b Pharma CoA) | **60.1 KB** | **0.9901** | PDF/A-3b + embedded GMP XML attachment + SVG `<linearGradient>` HPLC chromatogram |
| `65_real_estate_rental_lease_break_after_avoid` (3-page lease) | **66.2 KB** | **0.9796** | 16 clauses with `break-after: avoid` headings, CSS article counters & `/Outlines` |
| `66_manufacturing_work_order_svg_diagram_and_bom` (Shop-floor work order) | **62.0 KB** | **0.9798** | Inline SVG CAD blueprint (`<path A>` fillets, dashed centerlines), Code128 & BOM |
| `67_css_vars_tailwind_design_tokens_dashboard` (Design-token SaaS dashboard) | **46.5 KB** | **0.9922** | `:root` tokens, `var()` inside `calc()`, computed inheritance, inline `--accent` & cycle guard |
| `68_modern_product_catalog_shadows_object_fit_zindex` (Product catalog) | **55.0 KB** | **0.9884** | Multi-layer & `inset` `box-shadow`, `object-fit` clipping, `aspect-ratio: 16/9`, `z-index` badges |
| `69_interactive_handbook_links_toc_outlines_metadata` (3-page interactive handbook) | **44.4 KB** | **0.9975** | `/URI` + internal `/Dest /XYZ` links, blocked `javascript:`/`vbscript:`/`data:`, `/Outlines`, XMP + `pdfinfo` |
| `70_at_font_face_data_uri_embedded_ttf` (`@font-face` data-URI TTF) | **48.4 KB** | **0.9858** | Inline `data:font/ttf;base64,...` + fallback `url()` list + automatic glyph subsetting |
| `71_multipage_saas_billing_statement_vars_and_links` (3-page billing statement) | **144.4 KB** | **0.9480** | CSS variable theming, 85-row repeating `<thead>`/`<tfoot>`, clickable payment links & counters |
| `72_executive_resume_cv_two_column_grid` (Executive CV / resume) | **44.0 KB** | **0.9865** | Two-column CSS Grid, circular `border-radius: 50%; object-fit: cover` avatar & clickable links |
| `73_legal_sla_contract_multipage_counters_anchors` (3-page legal SLA) | **88.6 KB** | **0.9605** | Hierarchical CSS counters, `break-after: avoid`, 8+ `#exhibit-a` cross-ref links & `/Outlines` |
| `74_multi_chart_board_deck_landscape` (3-slide A4 landscape board deck) | **70.6 KB** | **0.9922** | Landscape slides with CSS variable themes, SVG bar/line/donut suite & `box-shadow` KPI cards |
| `75_whitespace_nowrap_pre_line_code_changelog` (API release notes) | **46.3 KB** | **0.9750** | `white-space: nowrap` pills/cells, `white-space: pre-line`, `pre` code blocks & `ellipsis` |
| `76_z_index_stacking_layers_and_inset_shadows` (Stacking & shadow matrix) | **40.7 KB** | **0.9958** | CSS `z-index` paint-order sorting across positioned layers + crisp, layered & `inset` shadows |
| `77_aspect_ratio_gallery_and_object_fit_modes` (`aspect-ratio` & `object-fit`) | **28.3 KB** | **0.9874** | `16/9`, `4/3`, `1/1` containers with `cover`/`contain`/`fill`/`scale-down` & `border-radius: 50%` |
| `78_insurance_policy_schedule_multipage_tables` (2-page insurance schedule) | **97.2 KB** | **0.9945** | `rowspan`/`colspan` summary, 32-row repeating `<thead>` endorsements & `break-inside: avoid` |
| `79_academic_research_paper_two_column_footnotes` (Two-column CS paper) | **54.0 KB** | **0.9687** | `column-count: 2`, `column-span: all` abstract, inherited-serif SVG pipeline & `#ref` links |
| `80_restaurant_tasting_menu_elegant_serif_borders` (Fine-dining menu) | **36.3 KB** | **0.9861** | Double & dashed decorative borders, CSS variable palette, serif/italic typography & shadows |
| `81_devops_incident_postmortem_timeline_report` (SRE postmortem) | **37.7 KB** | **0.9929** | `white-space: pre-line` timeline, `nowrap` severity pills, SVG latency spike & runbook `/URI` links |
| `82_quarterly_investor_newsletter_mixed_portrait_landscape` (Mixed-orientation update) | **65.7 KB** | **0.9914** | A4 portrait narrative + named `@page wide` landscape appendix, SVG sparklines & `#fin-appendix` jump |
| `83_transform_diagonal_watermark_invoice` (2-page watermark invoice) | **65.9 KB** | **0.9774** | Centered `position: fixed` `translate(-50%,-50%) rotate(-35deg)` watermark + rotated `PAID` stamp |
| `84_rotated_corner_ribbon_and_callout_badges` (SaaS pricing ribbons) | **34.2 KB** | **0.9954** | `overflow: hidden` 45° corner ribbons, `scale()` callout badge & `skewX()` banner via PDF `cm` |
| `85_rotated_table_headers_matrix` (Compliance matrix) | **36.1 KB** | **0.9881** | Rotated table column headers (`rotate(-35deg)`, `transform-origin: bottom left`) + `vertical-align: bottom` |
| `86_multistop_linear_gradient_hero_report` (Multi-stop linear gradients) | **35.3 KB** | **0.9874** | Arbitrary angles (`45deg`, `135deg`, `to bottom right`, 5-stop spectrum) via PDF Type 2 `/Shading` |
| `87_radial_gradient_spotlight_cards` (Radial gradient showcase) | **28.9 KB** | **0.9895** | Native PDF Type 3 Radial `/Shading` (`circle`/`ellipse`, off-center `at 35% 30%`) clipped to `border-radius` |
| `88_table_colgroup_and_caption_top_bottom` (Balance sheet `<colgroup>`/`<caption>`) | **52.7 KB** | **0.9954** | `<colgroup>`/`<col style="width: ...">` auto sizing, `<col>` column tinting, `caption-side: top \| bottom` |
| `89_scientific_chemistry_sup_sub_formulas` (Chemistry & physics formulas) | **64.1 KB** | **0.9493** | Blink-calibrated `<sup>`/`<sub>` (`H₂O`, `H₂SO₄`, `E = mc²`, `Nₐ = 6.022×10²³`) + superscript footnotes |
| `90_definition_list_api_spec_sheet` (REST API `<dl>`/`<dt>`/`<dd>`) | **60.6 KB** | **0.9615** | Semantic `<dl>`/`<dt>`/`<dd>` parameter & status reference with monospace badges |
| `91_typography_pricing_strikethrough_spacing` (Promo typography table) | **33.6 KB** | **0.9970** | `text-decoration: line-through`/`underline` with `text-decoration-color`, `letter-spacing`, `word-spacing`, `text-indent`, `text-transform` |
| `92_legal_agreement_full_list_styles` (All 9 `list-style-type` modes) | **38.5 KB** | **0.9876** | Nested `upper-roman`, `upper-alpha`, `decimal`, `lower-alpha`, `lower-roman`, `disc`, `circle`, `square`, `none` |
| `93_saas_annual_report_multipage` (3-page SaaS annual report) | **62.3 KB** | **0.9939** | Multi-stop linear + radial cover, SVG ARR bar chart, `<colgroup>` regional table & `@page` counters |
| `94_clinical_lab_panel_sup_sub_ranges` (Clinical electrolyte panel) | **40.3 KB** | **0.9580** | `10⁹/L`, `HCO₃⁻`, `Ca²⁺`, `CO₂`, `<colgroup>`, bottom `<caption>` & SVG reference range bars |
| `95_airline_boarding_pass_gradient_barcode` (A5 landscape boarding pass) | **36.5 KB** | **0.9800** | Linear + radial gradients, rotated `PRIORITY` badge, dashed tear cutline & vector barcode |
| `96_academic_diploma_certificate_radial_seal` (A4 landscape diploma) | **40.6 KB** | **0.9823** | Double ornamental border, Type 3 radial-gradient gold seal, rotated `OFFICIAL` stamp & wide serif tracking |
| `97_real_estate_property_brochure_grid_gradients` (Property dossier) | **33.8 KB** | **0.9903** | Linear + radial callouts, red strikethrough reduced price, 2-column description & `<dl>` property grid |
| `98_ecommerce_wholesale_catalog_discounts` (Wholesale catalog) | **44.4 KB** | **0.9907** | Clipped 45° `-30%` sale ribbons, red `line-through` MSRP, `<colgroup>` order table & `<dl>` terms |
| `99_engineering_rfc_spec_dl_lists_sup` (2-page engineering RFC) | **57.9 KB** | **0.9837** | `<dl>` glossary, mixed Roman/decimal/alpha requirements, `2⁶⁴` / `u₆₄` notation, `text-indent` & `#id` links |
| `100_quarterly_tax_filing_colgroup_watermark` (2-page tax schedule) | **96.5 KB** | **0.9941** | Multi-page `DRAFT` watermark, `<colgroup>` ledger with repeating `<thead>`/`<tfoot>` & `@page` counters |
| `101_pharmaceutical_dosage_guide_sub_sup_dl` (Pharmaceutical monograph) | **39.5 KB** | **0.9779** | `C₈H₉NO₂`, `mg/m²`, `t½`, warning linear gradient, `<colgroup>` dosing table & `<dl>` pharmacology |
| `102_executive_conference_badge_and_schedule` (Speaker pass & timetable) | **42.9 KB** | **0.9968** | Radial-gradient pass header, 45° `VIP SPEAKER` ribbon, `word-spacing` & `<colgroup>` Day 1 schedule |
| `103_grid_template_areas_executive_dashboard` (Executive dashboard) | **40.3 KB** | **0.9962** | `grid-template-areas` + `grid-area` named placement, `minmax()` tracks & multi-row sidebar |
| `104_grid_auto_fit_minmax_responsive_cards` (Responsive service catalog) | **49.3 KB** | **0.9974** | `repeat(auto-fit, minmax(140px, 1fr))` empty-track collapse vs `repeat(auto-fill, ...)` |
| `105_grid_explicit_row_span_justify_align_self` (Operations matrix) | **47.2 KB** | **0.9933** | Explicit `grid-row: 2 / span 2`, `grid-column: 1 / -1`, `align-self`/`justify-self` & `order` |
| `106_flexbox_order_align_self_priority_board` (Sprint priority strip) | **40.5 KB** | **0.9714** | Flexbox `order` (`-2..3`) & per-item `align-self` in both row and column containers |
| `107_printable_w9_tax_form_controls` (Printable W-9 tax form) | **49.7 KB** | **0.9713** | Printable `<input type="text\|email\|date\|checkbox\|radio">`, `<select>` & `<textarea>` |
| `108_medical_patient_intake_form_and_progress` (Medical intake record) | **50.4 KB** | **0.9705** | Patient form controls + `<progress>` completion bars & 3-zone `<meter>` clinical risk gauges |
| `109_hr_onboarding_checklist_form_controls` (HR onboarding packet) | **44.9 KB** | **0.9760** | Custom `accent-color` checkboxes/radios/progress bar, department `<select>` & `<textarea>` |
| `110_svg_defs_symbol_use_icon_dashboard` (SVG sprite dashboard) | **52.5 KB** | **0.9775** | Document-wide SVG `<defs>`/`<symbol>`/`<use href="#id" x y width height>` icon reuse |
| `111_svg_clippath_masked_chart_and_dashoffset` (SVG clipPath & donuts) | **41.7 KB** | **0.9894** | `<clipPath>` masked chart/emblem, `stroke-dashoffset` KPI rings & `preserveAspectRatio` modes |
| `112_css_background_size_position_repeat_hero` (Background gallery) | **53.0 KB** | **0.9652** | `background-image: url(...)` with `cover`/`contain`/explicit size, `position` & `no-repeat`/`repeat-x`/`repeat-y`/`repeat` |
| `113_css_outline_offset_callout_and_focus_cards` (Outline gallery) | **46.7 KB** | **0.9768** | CSS `outline` (`solid`/`dashed`/`dotted`/`double`) + positive & negative `outline-offset` |
| `114_restaurant_tasting_menu_grid_and_ornaments` (Tasting menu) | **48.5 KB** | **0.9821** | `grid-template-areas` menu, SVG `<symbol>`/`<use>` ornaments & negative `outline-offset` inner border |
| `115_event_ticket_qr_perforation_and_stub` (Event ticket + stub) | **40.4 KB** | **0.9789** | `grid-template-areas` ticket/stub, SVG QR, dashed perforation line & `outline-offset` VIP pass |
| `116_saas_enterprise_contract_signature_boxes` (2-page SaaS MSA) | **73.0 KB** | **0.9661** | Multi-page MSA with schedule checkboxes, governing-law `<select>` & dual signature boxes |
| `117_multipage_inventory_packing_manifest` (2-page warehouse manifest) | **153.0 KB** | **0.9787** | 38-item repeating `<thead>`/`<tfoot>`, SVG `<symbol>` handling icons, QC checkboxes & pallet `<progress>` |
| `118_magazine_editorial_spread_grid_areas` (Editorial spread) | **72.4 KB** | **0.9889** | Magazine `grid-template-areas` layout, asymmetric `minmax()` tracks & `<clipPath>` author emblem |
| `119_software_release_scorecard_svg_rings_and_meters` (Release scorecard) | **38.1 KB** | **0.9895** | SVG `stroke-dashoffset` rings, `repeat(auto-fit, minmax())` cards, `<progress>` & `<meter>` bars |
| `120_corporate_expense_reimbursement_form` (Expense claim form) | **53.1 KB** | **0.9785** | Printable expense ledger with text/email/date/checkbox/radio, `<select>` dropdowns & `<textarea>` |
| `121_real_estate_property_brochure_bg_and_grid` (Property brochure) | **41.5 KB** | **0.9929** | `background-size: cover` hero + `repeat-x` accent strip, `grid-template-areas`, SVG `<use>` & `outline-offset` |
| `122_comprehensive_pass8_kitchen_sink` (2-page Pass 8 packet) | **66.8 KB** | **0.9716** | Combined stress packet exercising all Pass 8 Grid, Form, SVG, Background & Outline features |
| `123_nested_counters_legal_specification` (2-page legal spec) | **64.3 KB** | **0.9873** | Hierarchical nested `counters(section, ".", decimal)` (`1`, `1.1`, `1.1.1`, `2.1`, `3.1.2`) + `break-before: page` |
| `124_multicolumn_newsletter_column_span_orphans_widows` (3-col digest) | **60.3 KB** | **0.9646** | 3-column newsletter with `column-span: all` masthead/pull-quote/banners, `align-items: baseline` & `orphans: 3`/`widows: 3` |
| `125_writing_mode_vertical_rl_sidebar_and_table` (Vertical matrix) | **44.9 KB** | **0.9519** | `writing-mode: vertical-rl` side spine + rotated table headers (`th { writing-mode: vertical-rl; }`) |
| `126_interactive_acroform_fillable_tax_onboarding` (Fillable `/AcroForm`) | **53.3 KB** | **0.9750** | Interactive `/AcroForm` `/FT /Tx` (single + multiline), `/FT /Btn` (checkbox + radio group), `/FT /Ch` combo (Poppler 0-stderr) |
| `127_interactive_acroform_pdfa3_compliance_form` (PDF/A-3b + `/AcroForm`) | **43.4 KB** | **0.9793** | Combined ISO 19005-3 PDF/A-3b archival output + interactive `/AcroForm` widgets with 0 unembedded Type1 fonts |
| `128_multicurrency_saas_billing_ledger` (2-page FX ledger) | **115.4 KB** | **0.9675** | Multi-currency EUR/USD/GBP/CHF billing ledger with repeating `<thead>`/`<tfoot>` & KPI summary |
| `129_pharma_lab_coa_specifications` (Pharma analytical COA) | **57.6 KB** | **0.9451** | cGMP analytical COA with `<sub>`/`<sup>` assays, pass badges & dual QA sign-off blocks |
| `130_airline_eticket_itinerary_receipt` (Airline e-ticket) | **47.2 KB** | **0.9836** | International multi-segment itinerary, SVG barcode, baggage cards & fare breakdown |
| `131_engineering_datasheet_electrical_specs` (IC datasheet) | **67.3 KB** | **0.9797** | Semiconductor datasheet with SVG QFN-16 pinout diagram & electrical specification table |
| `132_architecture_blueprint_title_block` (A4 landscape blueprint) | **35.9 KB** | **0.9669** | Landscape structural floorplan schematic, `flex: 1` centered drawing area, revision log & ISO title block |
| `133_dark_mode_executive_pitch_deck` (3-slide dark pitch deck) | **46.6 KB** | **0.9922** | 3-page landscape dark-mode executive slides via `break-before: page`, gradients & SVG ARR chart |
| `134_academic_thesis_nested_counters_orphans` (2-page thesis) | **46.5 KB** | **0.9862** | Academic chapters combining `§` nested `counters(sec, ".")`, `orphans: 3`/`widows: 3` & `break-before: page` |
| `135_vertical_rl_magazine_feature_spread` (Editorial spread) | **53.6 KB** | **0.9906** | Magazine feature combining `writing-mode: vertical-rl` spine, 2-column prose & `column-span: all` pull-quote |
| `136_comprehensive_pass9_enterprise_packet` (2-page Pass 9 packet) | **51.6 KB** | **0.9791** | Combined Pass 9 stress packet: `/AcroForm`, nested `counters()`, `vertical-rl`, `column-span: all`, `orphans`/`widows` & `break-before` |
| `137_css_logical_properties_ltr_vs_rtl` (Logical CSS LTR vs RTL) | **33.2 KB** | **0.9902** | Dynamic `margin-inline*`, `padding-block*`, `border-inline-start/end`, `text-align: start/end` & RTL flex order |
| `138_rtl_hebrew_bilingual_invoice` (RTL Hebrew tax invoice) | **35.4 KB** | **0.9881** | Full `dir="rtl"` Hebrew/English invoice with RTL flex header, RTL table columns & `1,250.00 EUR` BiDi runs |
| `139_rtl_arabic_bilingual_statement` (RTL Arabic statement) | **57.1 KB** | **0.9900** | `dir="rtl"` Arabic contextual Presentation Forms-B shaping, fallback line metrics & RTL tables |
| `140_rtl_bidi_mixed_inline_technical_notes` (Mixed BiDi notes) | **64.7 KB** | **0.9866** | UAX #9 mixed LTR/RTL inline spans, Rule N0 paired brackets & Hebrew/Arabic phrases with ISO codes |
| `141_multiscript_unicode_scientific_report` (Multi-script science) | **88.6 KB** | **0.9868** | Per-glyph fallback chain covering math (`∑ ± ≈ ≤ ≥ → ∞`), checkmarks (`✓ ✗`), `€ £ ¥ ₹ ₽`, Cyrillic, Greek, Hebrew & Arabic |
| `142_multifont_fallback_code_and_box_drawing` (CLI box-drawing) | **47.0 KB** | **0.9920** | Distinct `LiberationMono` + `DejaVuSansMono` + symbol per-glyph fallback with box-drawing diagram & `✓`/`✗` |
| `143_saas_soc2_compliance_audit_report` (2-page SOC 2 Type II) | **75.0 KB** | **0.9815** | Trust Services Criteria matrix (`CC6.1`–`C1.1`), `✓` pass badges, logical callouts & auditor attestation |
| `144_logistics_ocean_bill_of_lading` (Ocean Bill of Lading) | **53.8 KB** | **0.9699** | Shipper/consignee CSS Grid, container seal & weight manifest, Incoterms badges & inline SVG barcode |
| `145_university_official_academic_transcript` (University transcript) | **79.5 KB** | **0.9927** | SVG university seal crest, semester tables, `λ`/`∇`/`Σ`/`≥` honors notation & GPA summary KPI grid |
| `146_multicolumn_financial_fund_prospectus` (2-page prospectus) | **71.0 KB** | **0.9838** | 2-column CSS editorial flow with `column-span: all` banners, SVG allocation chart & `€ £ ¥ ₹` fee table |
| `147_software_architecture_diagram_svg_grid_links` (ADR spec) | **60.9 KB** | **0.9882** | Rich SVG microservices topology diagram, CSS Grid SLA cards & clickable `/URI` + `#refs` PDF `/Link`s |
| `148_international_customs_commercial_invoice` (Customs invoice) | **52.8 KB** | **0.9836** | HS codes, `€ £ ¥ ₹` totals, accented European/Cyrillic/Greek consignees & logical CSS spacing |
| `149_rtl_flexbox_grid_and_table_showcase` (RTL layout showcase) | **36.1 KB** | **0.9943** | `dir="rtl"` Flexbox, CSS Grid `2fr 1fr 1fr`, collapsed-border `colspan` table & RTL markers |
| `150_clinical_trial_biostatistics_report` (Phase III biostats) | **51.7 KB** | **0.9901** | Statistical Unicode notation (`α`, `β`, `μ ± σ`, `χ²`, `∑`, `≈`, `≥`), SVG Kaplan-Meier curve & `✓` endpoints |
| `151_enterprise_cloud_sla_and_architecture_brief` (Cloud SLA) | **51.9 KB** | **0.9886** | Multi-region failover SVG topology, CSS Grid availability tiers, logical borders & `/Link` references |
| `152_comprehensive_pass10_global_enterprise_dossier` (2-page Pass 10) | **92.2 KB** | **0.9930** | Combined Pass 10 dossier: logical properties, LTR+RTL Hebrew/Arabic BiDi, multi-font fallback, SVG, Grid & `/Link` |
| `153_css_supports_progressive_enhancement` (`@supports` queries) | **41.7 KB** | **0.9932** | `@supports` `(prop: val)`, `and`/`or`/`not`, `selector(...)` & unsupported fallback exclusion |
| `154_clip_path_circle_polygon_inset_avatars_badges` (`clip-path` showcase) | **32.6 KB** | **0.9925** | `clip-path: circle()`, `polygon()` hexagons/chevrons & `inset(... round ...)` via native PDF `W n` |
| `155_filter_grayscale_opacity_monochrome_print_cards` (`filter:` cards) | **37.9 KB** | **0.9585** | `filter: grayscale(100%)`, `grayscale(50%)` & `opacity()` across gradients, SVG & PNG swatches |
| `156_encrypted_confidential_payslip_poppler_live` (Encrypted payslip) | **36.7 KB** | **0.9885** | ISO 32000-1 128-bit RC4 `--user-password` + `--no-print` verified live via Poppler (`pdfinfo` + `pdftotext -upw`) |
| `157_encrypted_medical_record_no_print_no_copy` (Encrypted medical record) | **35.0 KB** | **0.9922** | Password-encrypted discharge summary enforcing both `print:no` and `copy:no` permission flags |
| `158_eu_multilingual_customs_declaration_cn23` (EU customs CN23) | **47.1 KB** | **0.9928** | Multi-language EN/FR/DE/ES/PL customs declaration with HS tariff codes, EUR.1 clause & logical borders |
| `159_enterprise_saas_invoice_qr_sepa_transfer_stub` (SaaS invoice + QR stub) | **41.0 KB** | **0.9805** | Annual SaaS invoice with SVG EPC/SEPA QR code, clickable payment `/Link` & perforated remittance stub |
| `160_stock_portfolio_quarterly_statement_svg_charts` (Portfolio statement) | **48.1 KB** | **0.9833** | Wealth management Q4 statement with SVG NAV line chart, sector bar chart & holdings ledger |
| `161_conference_badge_sheet_clip_path_cutlines` (4-up badge sheet) | **34.5 KB** | **0.9782** | 4-up conference attendee badges with `clip-path: circle()` avatars, polygon ribbons & dashed cutlines |
| `162_clinical_trial_protocol_cover_and_schedule` (2-page clinical protocol) | **88.5 KB** | **0.9718** | Phase III protocol synopsis + 48-visit repeating `<thead>` schedule with Greek/math endpoints |
| `163_museum_exhibition_catalog_grayscale_gallery` (Exhibition catalog) | **42.5 KB** | **0.9732** | Color vs `filter: grayscale(100%)` archival plates with `clip-path: inset()` frames & serif typography |
| `164_dense_three_column_financial_footnote_table` (3-col IFRS footnotes) | **45.6 KB** | **0.9592** | Dense 3-column CSS multi-column footnotes (`column-rule`, `column-span: all`) + IFRS schedule table |
| `165_architectural_permit_cover_sheet_landscape` (Permit cover A4 landscape) | **42.2 KB** | **0.9839** | Landscape building permit cover sheet with SVG site parcel plan, zoning table & engineering title block |
| `166_encrypted_board_resolution_minutes` (Encrypted board minutes) | **55.0 KB** | **0.9947** | Password-encrypted board resolution voting record verified live with Poppler `-upw` |
| `167_clip_path_diagonal_hero_marketing_onesheet` (Diagonal hero one-sheet) | **34.1 KB** | **0.9966** | `clip-path: polygon()` diagonal hero banner, `inset()` CTA card & clickable link |
| `168_supports_grid_fallback_financial_summary` (`@supports` grid fallback) | **31.2 KB** | **0.9935** | Nested `@supports ((display: grid) and (border-radius: 4pt))` financial summary & negative query guard |
| `169_supply_chain_cold_chain_temperature_log` (Cold-chain audit) | **34.0 KB** | **0.9855** | Pharma GDP telemetry audit with SVG 48-hour temperature chart, dashed thresholds & checkpoint ledger |
| `170_multipage_software_sbom_license_manifest` (2-page SBOM manifest) | **97.1 KB** | **0.9712** | Multi-page CycloneDX SBOM with repeating `<thead>`, 56 dependencies & clickable SPDX `/Link`s |
| `171_patent_filing_abstract_and_svg_schematic` (Patent specification) | **44.9 KB** | **0.9828** | Numbered `counter-increment` claims in 2 columns + crisp SVG architectural schematic diagram |
| `172_maritime_charter_party_laytime_statement` (Laytime statement) | **40.1 KB** | **0.9907** | Maritime charter party laytime & demurrage settlement statement with port time-log ledger |
| `173_renewable_energy_solar_yield_audit_report` (Solar yield audit) | **41.5 KB** | **0.9878** | Utility PV plant annual audit with SVG 12-month yield bar chart, KPI cards & feed-in tariff table |
| `174_cybersecurity_penetration_test_executive_brief` (Pentest brief) | **47.1 KB** | **0.9938** | Pentest brief with `clip-path` polygon severity chevron bar, CVSS badges & remediation table |
| `175_multilingual_rtl_hebrew_arabic_customs_packing_list` (RTL packing list) | **51.3 KB** | **0.9939** | Bilingual RTL Hebrew/Arabic customs packing list with LTR SKUs, weights & logical spacing |
| `176_comprehensive_pass11_enterprise_release_dossier` (Pass 11 dossier) | **51.9 KB** | **0.9888** | Combined Pass 11 dossier: `@supports`, `clip-path`, `filter: grayscale`, ISO 32000 encryption & `/Link` |
| `177_facturx_en16931_french_german_b2b_einvoice` (Factur-X EN 16931) | **54.4 KB** | **0.9708** | PDF/A-3b B2B e-invoice with `factur-x.xml`, MD5 `/CheckSum`, XMP `fx:` schema & `pdfdetach` round-trip |
| `178_zugferd_extended_german_industrial_einvoice` (ZUGFeRD EXTENDED) | **45.2 KB** | **0.9855** | German industrial invoice (19%/7% MwSt) with ZUGFeRD 2.x `EXTENDED` XML & XMP conformance |
| `179_facturx_basic_utility_billing_einvoice` (Factur-X BASIC) | **41.3 KB** | **0.9915** | Utility billing PDF/A-3b e-invoice with Factur-X `BASIC` XML payload & meter breakdown |
| `180_box_decoration_break_clone_multipage_callout` (`box-decoration-break: clone`) | **52.2 KB** | **0.9554** | Multi-page callout & code blocks cloning borders, radius, background & padding on every page split |
| `181_text_shadow_poster_cover_typography` (`text-shadow` cover) | **32.5 KB** | **0.9915** | Editorial cover typography with crisp offset & multi-layer `text-shadow` over dark gradient hero |
| `182_css_subgrid_nested_kpi_matrix` (CSS `subgrid` KPI matrix) | **34.5 KB** | **0.9951** | Nested `grid-template-rows: subgrid` & `grid-template-columns: subgrid` aligned KPI cards |
| `183_position_sticky_section_headers_report` (`position: sticky` report) | **61.9 KB** | **0.9904** | 2-page compliance report with `position: sticky` section banners & repeating table headers |
| `184_conic_gradient_and_border_image_analytics` (`conic-gradient` + `border-image`) | **35.0 KB** | **0.9860** | Multi-stop CSS `conic-gradient` pie/donut allocation charts & `border-image` gradient accent frames |
| `185_whitespace_break_spaces_code_diff_sheet` (`white-space: break-spaces`) | **25.4 KB** | **0.9900** | Technical spec showcasing `white-space: break-spaces` wrapping alongside `pre-wrap` & code diffs |
| `186_saas_annual_subscription_renewal_quote` (SaaS renewal quote) | **41.4 KB** | **0.9809** | Enterprise SaaS renewal quote with tiered seat pricing, multi-year discounts & signature block |
| `187_multipage_audit_compliance_matrix` (2-page audit matrix) | **82.3 KB** | **0.9825** | Multi-page SOC 2 / ISO 27001 compliance matrix with 36 control tests & repeating `<thead>` |
| `188_clinical_lab_hematology_chart` (Clinical hematology) | **54.7 KB** | **0.9898** | Clinical CBC hematology report with inline SVG reference-range charts & abnormal flags |
| `189_freight_commercial_invoice_and_packing_list` (2-page freight packet) | **67.3 KB** | **0.9849** | International freight invoice & container packing list with HS codes, Incoterms CIF & CBM totals |
| `190_real_estate_commercial_lease_agreement` (2-page commercial lease) | **100.6 KB** | **0.9928** | Commercial real-estate lease with `break-after: avoid` headings, rent escalation & dual signatures |
| `191_academic_ieee_two_column_paper_math_refs` (IEEE 2-col paper) | **70.8 KB** | **0.9979** | Two-column IEEE paper with `column-span: all` title/abstract, Unicode math & numbered references |
| `192_restaurant_allergen_matrix_menu` (EU allergen matrix menu) | **70.3 KB** | **0.9752** | Fine-dining tasting menu paired with a 10-allergen EU compliance matrix & dietary badges |
| `193_payroll_payslip_plain_standard` (European payroll payslip) | **40.5 KB** | **0.9866** | Monthly payroll payslip with base salary, social security deductions, withholding tax & YTD summary |
| `194_payroll_payslip_password_encrypted` (Encrypted payroll payslip) | **40.9 KB** | **0.9866** | ISO 32000-1 128-bit RC4 password-encrypted payslip with `no_copy` restriction verified via `-upw` |
| `195_museum_gallery_floorplan_svg` (Museum SVG floorplan) | **33.5 KB** | **0.9863** | Architectural museum gallery floorplan with inline SVG rooms, circulation path & legend |
| `196_dark_mode_telemetry_observability_report` (Dark SRE telemetry) | **37.8 KB** | **0.9785** | Dark-mode cloud SRE observability report with high-contrast KPI tiles, SVG latency chart & incidents |
| `197_airline_boarding_pass_pair_cutlines` (Dual boarding pass) | **46.9 KB** | **0.9911** | Dual-leg airline boarding pass pair with dashed tear-off stubs & inline SVG Code128 + QR barcodes |
| `198_insurance_commercial_policy_schedule` (2-page insurance policy) | **63.5 KB** | **0.9781** | Commercial property & cyber insurance schedule with limits, deductibles & 30-row repeating `<thead>` |
| `199_pharma_cold_chain_temperature_excursion_log` (GDP excursion log) | **41.5 KB** | **0.9873** | Pharma cold-chain excursion log with inline SVG 2–8°C sensor chart & QA batch release table |
| `200_construction_boq_cost_estimate_multipage` (2-page construction BOQ) | **100.2 KB** | **0.9616** | Construction Bill of Quantities cost estimate with 34 line items, repeating `<thead>` & `<tfoot>` |
| `201_eu_energy_efficiency_building_certificate` (EU Energy EPC) | **40.9 KB** | **0.9906** | EU Building Energy Performance Certificate with A–G efficiency ladder, SVG gauge & retrofit table |
| `202_comprehensive_pass12_facturx_subgrid_print_showcase` (Pass 12 showcase) | **53.0 KB** | **0.9881** | Unified Pass 12 showcase: Factur-X EN 16931 PDF/A-3b, `text-shadow`, `subgrid`, `conic-gradient`, `border-image` & `break-spaces` |
| `203_multicolumn_2col_magazine_editorial_rule_banner` (2-col magazine) | **57.9 KB** | **0.9841** | Two-column print magazine feature with `column-rule`, `column-span: all` hero & pull-quote, and `break-inside: avoid-column` |
| `204_multicolumn_3col_newspaper_broadsheet_double_rule` (3-col broadsheet) | **61.0 KB** | **0.9893** | Three-column newspaper front page with `3pt double` `column-rule` dividers & full-width `column-span: all` masthead |
| `205_multicolumn_pharma_patient_leaflet_3col` (3-col pharma PIL) | **50.6 KB** | **0.9619** | Dense 3-column pharmaceutical patient leaflet (`columns: 155pt 3`, dashed `column-rule`, `break-inside: avoid-column` warnings) |
| `206_multicolumn_legal_contract_terms_avoid_column` (2-col legal MSA) | **71.2 KB** | **0.9917** | Two-column Master Services Agreement with `break-inside: avoid-column` clauses & `column-span: all` execution signatures |
| `207_multicolumn_quarterly_investor_letter` (Investor letter) | **43.2 KB** | **0.9601** | Quarterly investor letter combining `column-span: all` KPI strip, 2-col commentary & `break-before: column` section start |
| `208_multicolumn_academic_journal_column_width` (Academic `column-width`) | **71.5 KB** | **0.9917** | Academic archival computing paper using CSS `columns: 220pt` auto-computed column count & `column-span: all` abstract |
| `209_facturx_minimum_einvoice_preflight_pdfa3b` (Factur-X `MINIMUM`) | **39.4 KB** | **0.9964** | Factur-X `MINIMUM` PDF/A-3b e-invoice verified by `validate-pdfa` preflight & Poppler zero-stderr |
| `210_facturx_basic_einvoice_preflight_pdfa3b` (Factur-X `BASIC`) | **47.1 KB** | **0.9926** | Factur-X `BASIC` PDF/A-3b e-invoice with 4 line items & MD5 `/CheckSum` verified by `validate-pdfa` |
| `211_facturx_en16931_einvoice_preflight_pdfa3b` (Factur-X `EN16931`) | **46.3 KB** | **0.9916** | Factur-X `EN 16931` B2B industrial PDF/A-3b e-invoice with SEPA wire instructions verified by `validate-pdfa` |
| `212_facturx_extended_einvoice_preflight_pdfa3b` (Factur-X `EXTENDED`) | **47.8 KB** | **0.9932** | Factur-X `EXTENDED` cross-border EU PDF/A-3b e-invoice verified by `validate-pdfa` structural preflight |
| `213_architectural_spec_sheet_elevation_svg` (Architectural spec) | **46.4 KB** | **0.9790** | Architectural facade elevation spec sheet with inline SVG drawing, dimension ticks & material schedule |
| `214_technical_api_reference_book_multipage` (2-page API manual) | **77.1 KB** | **0.9913** | Two-page Gotenberg REST API reference book with hierarchical `h1`–`h3` `/Outlines` bookmarks & JSON payloads |
| `215_multilingual_eu_shipping_manifest_barcodes` (EU shipping manifest) | **56.0 KB** | **0.9965** | Multilingual Latin/French/German/Greek/Cyrillic EU customs manifest with HS tariff codes & inline SVG barcode |
| `216_svg_gantt_project_timeline_roadmap` (SVG Gantt roadmap) | **42.8 KB** | **0.9819** | Enterprise Q1–Q4 engineering Gantt chart built with crisp inline SVG bars, milestones & exit-criteria table |
| `217_financial_balance_sheet_footnote_annotations` (IFRS balance sheet) | **67.1 KB** | **0.9829** | Audited IFRS consolidated balance sheet with comparative columns, `3pt double` grand totals & superscript footnotes |
| `218_markdown_rendered_engineering_rfc_report` (Markdown RFC report) | **59.3 KB** | **0.9870** | Engineering RFC matching the pure-Rust Markdown->HTML->PDF pipeline (GFM tables, code fences, blockquotes, checklists) |
| `219_clinical_trial_protocol_summary_3col` (3-col clinical protocol) | **51.9 KB** | **0.9834** | Clinical trial Phase III protocol synopsis with 3-column criteria cards (`break-inside: avoid-column`) & dosing table |
| `220_supply_chain_bill_of_lading_landscape` (Landscape Bill of Lading) | **41.7 KB** | **0.9976** | A4 landscape ocean freight Bill of Lading with container seal manifest & inline SVG barcode |
| `221_cybersecurity_soc2_audit_attestation_pdfa3` (PDF/A-3b SOC 2) | **53.5 KB** | **0.9971** | Archival PDF/A-3b SOC 2 Type II attestation certificate verified by `validate-pdfa` with embedded JSON evidence |
| `222_saas_annual_pricing_matrix_encrypted` (Encrypted pricing matrix) | **40.7 KB** | **0.9936** | Confidential enterprise volume pricing schedule encrypted with ISO 32000-1 RC4 (`no_copy`) verified live via `-upw` |
| `223_university_course_catalog_2col_multipage` (2-page 2-col catalog) | **58.9 KB** | **0.9934** | Two-page university course catalog in 2-col layout with `column-rule`, `column-span: all` department banners & cards |
| `224_real_estate_commercial_appraisal_report` (CRE appraisal report) | **46.3 KB** | **0.9909** | Commercial property valuation & comparable sales report with inline SVG cap-rate yield chart |
| `225_aerospace_maintenance_checklist_acroform` (Aerospace `/AcroForm`) | **58.6 KB** | **0.9542** | Interactive ISO 32000-1 `/AcroForm` EASA Part-145 line maintenance inspection log with fillable fields & checkboxes |
| `226_pass13_comprehensive_pdfa3_multicol_showcase` (Pass 13 showcase) | **57.3 KB** | **0.9794** | Pass 13 milestone showcase uniting `validate-pdfa` Factur-X EN 16931 PDF/A-3b, 3-col print layout & SVG sparkline |
| `227_pdfua_accessible_annual_report` (PDF/UA-1 annual report) | **53.8 KB** | **0.9922** | ISO 14289-1 tagged annual sustainability report with `/StructTreeRoot`, `/Lang en-US`, `/Figure /Alt`, `/Link` & `validate-pdfua` |
| `228_pdfua_accessible_government_tax_form` (PDF/UA-1 tax form) | **44.3 KB** | **0.9871** | Accessible French government tax declaration (`fr-FR`) with interactive `/AcroForm` widgets & `validate-pdfua` pass |
| `229_pdfua_accessible_medical_discharge_summary` (PDF/UA-1 medical) | **48.8 KB** | **0.9878** | Accessible hospital discharge summary (`en-GB`), SVG vitals chart `/Alt`, dosage table & monotonic `H1`–`H3` tree |
| `230_pdfua_negative_missing_figure_alt_check` (PDF/UA-1 negative check) | **37.4 KB** | **0.9941** | Negative accessibility fixture confirming `validate-pdfua` catches missing `/Figure /Alt` with Poppler zero-stderr |
| `231_pdfua_eu_banking_statement_pdfa3_combined` (PDF/A-3b + PDF/UA-1) | **45.4 KB** | **0.9697** | Combined ISO 19005-3 PDF/A-3b + ISO 14289-1 PDF/UA-1 German banking statement + CSV ledger verified by both validators |
| `232_pdfua_university_academic_transcript_multipage` (2-page PDF/UA-1) | **132.7 KB** | **0.9971** | Two-page accessible university transcript with repeating `<thead>` and multi-page `/StructTreeRoot` |
| `233_pdfua_insurance_benefits_guide_links` (PDF/UA-1 `/OBJR` links) | **43.9 KB** | **0.9963** | Accessible employee benefits guide binding internal TOC `#id` & external `/URI` annotations via `/Link` `/OBJR` |
| `234_pdfua_public_transit_accessibility_notice` (PDF/UA-1 `es-ES`) | **38.5 KB** | **0.9755** | Spanish municipal transit accessibility notice (`es-ES`) with `scope` headers and SVG `<title>` mapped to `/Figure /Alt` |
| `235_sealed_iso_quality_certificate_sha256` (Sealed ISO 9001 cert) | **40.2 KB** | **0.9657** | SHA-256 `/ByteRange` sealed ISO 9001 certificate with `verify-seal`, 1-byte tamper & shadow-append rejection + PDF/UA-1 |
| `236_sealed_academic_degree_diploma_landscape` (Sealed diploma) | **41.2 KB** | **0.9811** | Landscape A4 SHA-256 sealed engineering diploma combining PDF/A-3b archival conformance with `verify-seal` protection |
| `237_sealed_notarized_board_resolution` (Sealed board resolution) | **41.2 KB** | **0.9973** | SHA-256 sealed corporate board resolution with PDF/UA-1 tags, `upper-roman` recitals & director voting ledger |
| `238_sealed_audited_financial_attestation_pdfa3_pdfua` (Triple-compliant) | **49.6 KB** | **0.9762** | Triple-compliant auditor attestation passing `validate-pdfa`, `validate-pdfua`, and `verify-seal` tamper verification |
| `239_sealed_pharmaceutical_gmp_release_cert` (Sealed EU-GMP cert) | **39.6 KB** | **0.9916** | SHA-256 sealed pharmaceutical EU-GMP batch release certificate with assay table & QA release attestation |
| `240_counter_style_engineering_requirements_spec` (`@counter-style` spec) | **31.9 KB** | **0.9900** | Engineering spec exercising `@counter-style` `extends`, `numeric` `pad`, `prefix`/`suffix` & `decimal-leading-zero` |
| `241_legal_contract_roman_alpha_list_styles` (Legal list styles) | **32.0 KB** | **0.9946** | Share purchase agreement using `upper-roman`, `lower-roman`, `upper-alpha`, `lower-alpha`, `decimal-leading-zero` & `@counter-style` |
| `242_counter_style_cyclic_fixed_release_notes` (`cyclic`/`fixed`/`reversed`) | **34.2 KB** | **0.9863** | Release notes exercising `@counter-style` `cyclic`, `fixed` with `fallback`, `decimal-leading-zero` & `<ol reversed>` |
| `243_counter_style_iso_standard_clauses_multipage` (2-page ISO clauses) | **62.5 KB** | **0.9932** | Two-page technical standard with `@counter-style` clause prefixes continuing cleanly across page breaks |
| `244_counter_style_additive_and_pad_audit_checklist` (`pad` + `CHK-`) | **42.7 KB** | **0.9978** | Security audit checklist with `@counter-style` padded `CHK-` prefixes, `lower-roman` sub-items & evidence table |
| `245_counter_style_patent_claims_and_definitions` (Patent claims) | **29.6 KB** | **0.9868** | Patent claims sheet combining `@counter-style` `Claim` prefix with `decimal-leading-zero` & `lower-alpha` dependent claims |
| `246_multipage_financial_consolidation_rowspan_colspan` (2-page IFRS rowspan) | **92.6 KB** | **0.9975** | Two-page IFRS schedule with `table-layout: fixed`, repeating 2-row `rowspan`/`colspan` `thead`, `tfoot` & `rowspan=3` groups |
| `247_multipage_budget_variance_fixed_rowspan_grid` (2-page budget grid) | **71.0 KB** | **0.9975** | Two-page departmental budget vs actual matrix with `table-layout: fixed`, 2-row `thead` & `rowspan=4` cost-center blocks |
| `248_logistics_multimodal_freight_matrix_rowspan` (Freight rowspan matrix) | **44.1 KB** | **0.9961** | Multimodal ocean/rail tariff matrix with 2-row `colspan`/`rowspan` header, `table-layout: fixed` & nested corridor groups |
| `249_clinical_trial_cohort_matrix_rowspan_colspan` (Clinical PDF/UA grid) | **49.8 KB** | **0.9960** | Phase III cohort efficacy matrix combining `table-layout: fixed`, `rowspan`/`colspan` headers & PDF/UA-1 `/ColSpan`/`/RowSpan` |
| `250_quarterly_saas_cohort_retention_fixed_grid` (Landscape cohort grid) | **48.6 KB** | **0.9991** | Landscape A4 SaaS net-dollar-retention cohort matrix with `table-layout: fixed`, `rowspan` segments & `colspan` quarters |
| `251_manufacturing_bom_assembly_rowspan_multipage` (2-page BOM rowspan) | **91.1 KB** | **0.9969** | Two-page manufacturing BOM with `table-layout: fixed`, repeating `thead` & 11 `rowspan=3` sub-assembly roll-up clusters |
| `252_pass14_comprehensive_pdfua_seal_counter_rowspan_showcase` (Pass 14 showcase) | **58.6 KB** | **0.9920** | Pass 14 showcase uniting PDF/UA-1 (`validate-pdfua`), PDF/A-3b (`validate-pdfa`), SHA-256 `/ByteRange` seal (`verify-seal`), `@counter-style` & `rowspan`/`colspan` |
| `253_interactive_handbook_outlines_goto_uri_links` (4-page interactive handbook) | **58.5 KB** | **0.9978** | 4-page technical handbook with hierarchical `h1`–`h3` `/Outlines`, clickable TOC `/GoTo` links, `/URI` citations & blocked `javascript:`/`vbscript:`/`data:`/`file:` |
| `254_mixed_portrait_landscape_financial_report` (Mixed P→L→P financial report) | **109.7 KB** | **0.9893** | A4 portrait narrative → A4 landscape 12-month P&L matrix (`@page wide`) → A4 portrait legal signatures verified via `pdfinfo -f 1 -l 3` |
| `255_mixed_portrait_landscape_gantt_project_plan` (Mixed P→L→P Gantt plan) | **56.9 KB** | **0.9836** | Portrait project charter → landscape SVG Q1–Q4 Gantt schedule → portrait risk register with cross-orientation `/GoTo` links |
| `256_mixed_three_sizes_a4_landscape_a5_executive_pack` (3-geometry pack) | **47.3 KB** | **0.9964** | Four-page briefing combining A4 portrait, A4 landscape, A5 portrait pocket card & A4 portrait appendix in one PDF |
| `257_mixed_portrait_multipage_landscape_ledger_portrait` (P→2×L→P ledger) | **105.8 KB** | **0.9786** | Portrait summary → 2-page overflowing A4 landscape repeating-`<thead>` ledger → portrait attestation (4 pages: P, L, L, P) |
| `258_soc2_type2_compliance_audit_outlines_links` (2-page SOC 2 audit) | **54.8 KB** | **0.9873** | SOC 2 Type II compliance audit with Trust Services Criteria `/Outlines`, clickable `#criteria-matrix` `/GoTo` & auditor `/URI` |
| `259_board_deck_landscape_print_pack` (4-slide landscape board deck) | **55.8 KB** | **0.9939** | 4-slide A4 landscape board deck with KPI cards, SVG ARR chart, unit economics table & slide-level `/Outlines` |
| `260_engineering_rfc_syntax_highlighted_diffs` (2-page RFC + code diffs) | **67.2 KB** | **0.9931** | Engineering RFC with clickable TOC `/GoTo` links, color-coded unified diffs, SVG architecture diagram & `/Outlines` |
| `261_maritime_ocean_bill_of_lading_enterprise` (Ocean Bill of Lading) | **52.6 KB** | **0.9789** | Maritime Ocean Bill of Lading with shipper/consignee grid, container seal manifest, SVG barcode & carrier tracking `/URI` |
| `262_international_customs_commercial_invoice` (Customs commercial invoice) | **49.7 KB** | **0.9812** | International customs invoice with HS codes, EUR.1 preferential origin clause, Incoterms CIF & verification `/URI` |
| `263_multicolumn_newsletter_pull_quotes_outlines` (2-page 2-col newsletter) | **54.3 KB** | **0.9897** | Multi-column quarterly newsletter with `column-span: all` masthead, styled pull quote, SVG benchmark chart & `/GoTo` links |
| `264_pdfua_facturx_outlines_goto_uri_combined_showcase` (4-standard showcase) | **73.7 KB** | **0.9950** | Combined PDF/UA-1 (`validate-pdfua`) + Factur-X EN 16931 PDF/A-3b (`validate-pdfa` + `pdfdetach`) + `/Outlines` + `/GoTo`/`/URI` + SHA-256 seal |
| `265_api_reference_manual_deep_outlines_goto` (3-page API reference) | **60.6 KB** | **0.9985** | REST/GraphQL API reference manual with 3-level `h1`/`h2`/`h3` `/Outlines`, clickable endpoint index `/GoTo` & OpenAPI `/URI` |
| `266_clinical_study_report_mixed_landscape_tables` (Mixed clinical report) | **53.2 KB** | **0.9988** | Phase III clinical interim report: portrait synopsis → landscape 10-column efficacy/AE matrix → portrait IRB sign-off |
| `267_saas_enterprise_msa_toc_crossrefs_outlines` (3-page SaaS MSA) | **37.9 KB** | **0.9938** | Multi-page SaaS MSA with clickable clause TOC `/GoTo` cross-references, nested CSS counters & hierarchical `/Outlines` |
| `268_mixed_letter_portrait_landscape_budget_pack` (Mixed US Letter P→L→P) | **50.9 KB** | **0.9951** | US Letter portrait narrative → US Letter landscape 12-department annual operating budget → US Letter portrait CFO sign-off |
| `269_devops_runbook_toc_incident_links_outlines` (2-page SRE runbook) | **51.1 KB** | **0.9972** | SRE production incident runbook with clickable severity triage `/GoTo` table, Grafana/status `/URI` links & CLI blocks |
| `270_architectural_schedule_mixed_landscape_plans` (Mixed arch dossier) | **44.7 KB** | **0.9930** | Portrait architectural spec → landscape SVG floorplan schematic & room finish schedule → portrait contractor handover |
| `271_academic_journal_paper_citations_goto_uri` (2-col academic paper) | **46.5 KB** | **0.9939** | Two-column research paper with clickable inline `[1]`–`[3]` `/GoTo` bibliography citations, DOI `/URI` links & `/Outlines` |
| `272_supply_chain_air_waybill_customs_pack` (IATA Air Waybill) | **43.1 KB** | **0.9786** | International IATA Air Waybill with CDG→HND routing grid, chargeable weight calculation & live tracking `/URI` |
| `273_quarterly_esg_sustainability_mixed_report` (Mixed ESG report) | **50.1 KB** | **0.9903** | Portrait ESG narrative → landscape Scope 1/2/3 GHG emissions matrix + SVG trend chart → portrait GRI assurance statement |
| `274_corporate_policy_handbook_outlines_back_to_top` (3-page policy handbook) | **44.0 KB** | **0.9953** | Corporate security policy handbook with bi-directional TOC ↔ chapter `/GoTo` navigation & hierarchical `/Outlines` |
| `275_pdfa3_mixed_landscape_audit_financial_dossier` (PDF/A-3b mixed dossier) | **56.0 KB** | **0.9938** | ISO 19005-3 PDF/A-3b audit dossier combining portrait/landscape named `@page`, embedded JSON manifest, `/Outlines` & `/GoTo` |
| `276_pass15_flagship_outlines_goto_uri_mixed_pages_pdfua_facturx` (Pass 15 flagship) | **71.0 KB** | **0.9961** | Pass 15 flagship uniting mixed P→L→P `@page`, 3-level `/Outlines`, `/GoTo` + safe `/URI`, PDF/UA-1, Factur-X PDF/A-3b & SHA-256 seal |

### Latency, Throughput & Peak RSS Benchmarks (`bench-server` & `./scripts/bench.sh`)

| Workload | `html-css-pdf-rs` | Headless Chromium / Gotenberg | Speedup / RAM Savings |
|---|---:|---:|---|
| **Gotenberg HTTP load test (`bench-server`)**: 200 concurrent multipart requests (`POST /forms/chromium/convert/html`, 8 threads) | **488.5–1,277.7 PDFs/sec** · **14.6–16.3 MB peak RSS** (200/200 validated) | ~1–3 PDFs/s per Chrome tab · 500 MB–1 GB+ container | Drop-in Gotenberg replacement |
| 1-page A4 B2B Invoice (in-process `FontCache`, 100x mean) | **2.81 ms** (p50 **2.84 ms**, 356 PDFs/s single-thread) | 991.2 ms / 212.0 MB RSS | **353x faster** in-process |
| 1-page A4 B2B Invoice (cold CLI process) | **24.24 ms** · **11.50 MB peak RSS** | 991.2 ms / 212.0 MB RSS | **40.9x faster** · **18.4x less RAM** |
| 20-page Invoice Batch Stress (in-process / cold CLI) | **32.12 ms** (1.61 ms/page) / **64.17 ms** (**12.95 MB RSS**) | 1,027.3 ms / 217.6 MB RSS | **32x faster** in-process · **16.8x less RAM** |
| 50-page Product Catalog Stress (in-process, 10,650 vector ops) | **158.60 ms** (3.17 ms/page, 971 KB) | ~2,400+ ms / ~220 MB RSS | **15x+ faster** · **0.9922 SSIM** |
| **100-page Enterprise Financial Book Stress** (2,000 ledger rows, gradients, `<colgroup>`, `@page` counters) | **556.61 ms** (5.57 ms/page, 2.86 MB) / cold CLI **689.26 ms** (**89.11 MB RSS**) | Poppler zero-stderr: **PASS** | Sub-second 100-page book |

See [PARITY.md](./PARITY.md) for the live auto-generated per-fixture scoreboard.

---

## CLI, Gotenberg-Compatible HTTP Server & Library Usage

### Gotenberg Drop-In HTTP Microservice (`html-css-pdf-rs serve`)

Start a lightweight, zero-browser HTTP server reusing an in-memory `FontCache` across concurrent requests:

```bash
# Start listening on http://127.0.0.1:3000 (preloads common system TTF faces)
html-css-pdf-rs serve --host 127.0.0.1 --port 3000

# Health check -> {"status":"up"}
curl http://127.0.0.1:3000/health

# Direct HTML -> PDF endpoint
curl -X POST http://127.0.0.1:3000/render \
  -H "Content-Type: text/html; charset=utf-8" \
  --data-binary @invoice.html -o invoice.pdf

# Drop-in Gotenberg endpoint (multipart/form-data: index.html + optional header.html, footer.html,
# paperWidth, paperHeight, marginTop/Bottom/Left/Right, landscape, printBackground, preferCssPageSize,
# scale, pdfa=PDF/A-3b, pdfua=true, seal=true, facturxXml/facturxProfile or factur-x.xml, and companion image/font assets)
curl -X POST http://127.0.0.1:3000/forms/chromium/convert/html \
  -F "files=@index.html" \
  -F "files=@header.html" \
  -F "files=@footer.html" \
  -F "files=@factur-x.xml" \
  -F "facturxProfile=EN16931" \
  -F "marginTop=0.8" \
  -F "marginBottom=0.8" \
  -F "printBackground=true" \
  -F "pdfa=PDF/A-3b" \
  -F "pdfua=true" \
  -F "seal=true" \
  -o invoice.pdf

# Drop-in Gotenberg PDF merge endpoint (merges uploaded PDFs sorted lexicographically by filename;
# preserves mixed portrait/landscape MediaBoxes, fonts, images, links, /AcroForm & /Outlines)
curl -X POST http://127.0.0.1:3000/forms/pdfengines/merge \
  -F "files=@1_cover.pdf" \
  -F "files=@2_landscape_ledger.pdf" \
  -F "files=@3_appendix.pdf" \
  -o merged.pdf

# Drop-in Gotenberg PDF split endpoint (extracts 1-based page ranges into a clean PDF 1.7)
curl -X POST http://127.0.0.1:3000/forms/pdfengines/split \
  -F "files=@book.pdf" \
  -F "ranges=1-2,4" \
  -o excerpt.pdf

# Drop-in Gotenberg PDF encrypt endpoint (ISO 32000-1 128-bit RC4 password & permission flags)
curl -X POST http://127.0.0.1:3000/forms/pdfengines/encrypt \
  -F "files=@invoice.pdf" \
  -F "userPassword=secret" \
  -F "noCopy=true" \
  -o protected.pdf

# Drop-in Gotenberg Markdown -> HTML -> PDF endpoint (supports {{ toHTML "file.md" }} templates or standalone .md)
curl -X POST http://127.0.0.1:3000/forms/chromium/convert/markdown \
  -F "files=@index.html" \
  -F "files=@file.md" \
  -o release-notes.pdf
```

### CLI (`html-css-pdf-rs`)

```bash
# Render an HTML/CSS document to PDF 1.7 (honors @page size & margins, auto-generates /Outlines bookmarks from <h1>-<h3>)
cargo run --release -p html_css_pdf-cli -- render invoice.html -o invoice.pdf

# Merge N PDFs (mixed portrait/landscape, preserving fonts, images, links & /Outlines) into one PDF 1.7
cargo run --release -p html_css_pdf-cli -- merge cover.pdf ledger.pdf appendix.pdf -o packet.pdf

# Split a PDF by 1-based page ranges (e.g. 1-2,4, 3-, -2, all)
cargo run --release -p html_css_pdf-cli -- split book.pdf --ranges 1-2,4 -o excerpt.pdf

# Encrypt an existing PDF with ISO 32000-1 128-bit RC4 passwords & permission restrictions
cargo run --release -p html_css_pdf-cli -- encrypt invoice.pdf -o protected.pdf --user-password "secret" --no-copy

# Preflight-validate any PDF against ISO 19005-3 PDF/A-3b & Factur-X / ZUGFeRD conformance (JSON or text)
cargo run --release -p html_css_pdf-cli -- validate-pdfa facturx.pdf --json --require-facturx

# Emit an ISO 14289-1 (PDF/UA-1) accessible tagged PDF with SHA-256 /ByteRange integrity seal
cargo run --release -p html_css_pdf-cli -- render report.html -o report.pdf \
  --pdfua --seal --seal-signer "Compliance Office" --seal-reason "Official Release"

# Preflight-validate any PDF against ISO 14289-1 (PDF/UA-1) accessibility conformance
cargo run --release -p html_css_pdf-cli -- validate-pdfua report.pdf --json

# Seal an existing PDF with an ISO 32000-1 SHA-256 /ByteRange integrity seal & verify tamper-evidence
cargo run --release -p html_css_pdf-cli -- seal report.pdf -o report-sealed.pdf --signer "Compliance Office"
cargo run --release -p html_css_pdf-cli -- verify-seal report-sealed.pdf --json

# Disable automatic PDF /Outlines bookmarks if desired
cargo run --release -p html_css_pdf-cli -- render invoice.html -o invoice.pdf --no-bookmarks

# Emit ISO 19005-3 PDF/A-3b Factur-X / ZUGFeRD 2.x e-invoice (validated CII XML, MD5 /CheckSum, XMP fx: schema, sRGB ICC + /AF; implies --pdfa3)
cargo run --release -p html_css_pdf-cli -- render invoice.html -o facturx.pdf \
  --facturx-xml factur-x.xml --facturx-profile EN16931

# Emit an interactive fillable PDF with ISO 32000-1 /AcroForm widgets (/FT /Tx, /FT /Btn, /FT /Ch)
cargo run --release -p html_css_pdf-cli -- render form.html -o fillable-form.pdf --interactive-forms

# Encrypt output PDF (or merged PDF) with ISO 32000-1 128-bit RC4 passwords & permission restrictions
cargo run --release -p html_css_pdf-cli -- render payslip.html -o payslip.pdf \
  --user-password "employee-secret" --owner-password "hr-admin" --no-print --no-copy

# Override page size, orientation, uniform margin, filesystem policy, or custom TrueType font directory
cargo run --release -p html_css_pdf-cli -- render report.html -o report.pdf \
  --page-size Letter --landscape --margin 15mm --file-access base-dir --font-dir /usr/share/fonts/truetype/liberation

# Inspect any PDF's structure (version, MediaBox, pages, links, attachments, xref/EOF, vector & text ops)
cargo run --release -p html_css_pdf-cli -- inspect facturx.pdf
```

### Rust Library (`html_css_pdf-core`)

```rust
use html_css_pdf_core::{render_html_to_pdf_with_cache, Attachment, FontCache, RenderOptions};

// Create once and reuse across threads/requests for sub-2ms renders:
let cache = FontCache::new();
cache.preload_common();

let opts = RenderOptions {
    pdfa3: true,
    attachments: vec![Attachment {
        filename: "factur-x.xml".into(),
        mime_type: "application/xml".into(),
        description: Some("Factur-X e-invoice payload".into()),
        data: b"<CrossIndustryInvoice/>".to_vec(),
        relationship: Some("Alternative".into()),
    }],
    ..RenderOptions::default()
};

let artifact = render_html_to_pdf_with_cache(
    "<!doctype html><html><head><title>Invoice #1</title><meta name=\"author\" content=\"Billing\"></head><body><h1>Invoice #1</h1><p><a href=\"https://pay.example.com\">Pay Online</a></p></body></html>",
    &opts,
    &cache,
)?;
std::fs::write("out.pdf", &artifact.bytes)?;
```

---

## Parity & Stability Verification Harness

Every feature in this repository is gated by a **differential parity harness** (`crates/html_css_pdf-parity`) and **property-based stability tests** (`proptest`):

- **Oracle:** Headless Chromium (`--print-to-pdf`) + `pdftotext` extraction + `pdftoppm` 96-DPI rasterization + windowed SSIM visual diff + PDF 1.7 structure/MediaBox/links/attachments/vector verification
- **Modes:**
  - `cargo run -p html_css_pdf-parity -- verify --strict` — runs the Rust engine against all 276 recorded fixtures, Poppler zero-stderr & `pdfinfo -f 1 -l N`/`pdfdetach` checks (including live password-decryption, `inspect_navigation` structural `/Outlines`/`/GoTo`/`/URI` round-trip validation, `validate-pdfa` & `validate-pdfua` preflight, `verify-seal` tamper/shadow-append checks, & Factur-X XML round-trip checks), & invariants, regenerates `PARITY.md` and `parity/parity-report.json`.
  - `cargo run --release -p html_css_pdf-parity -- verify --strict --live-oracle` — runs both headless Chromium and the Rust engine side-by-side and compares page count, MediaBox, `pdftotext` recall, 96-DPI SSIM, latency, and peak RSS.
  - `cargo run --release -p html_css_pdf-parity -- bench-server` — boots `html-css-pdf-rs serve`, fires 200 concurrent Gotenberg multipart requests across 8 threads, validates every returned PDF, and measures throughput, p50/p99 latency, and peak server RSS.
  - `./scripts/verify-parity.sh` — full local & CI quality gate (`fmt`, `clippy -D warnings`, unit tests, live HTTP server integration tests, `proptest` fuzzing, parity harness, release build).
  - `./scripts/bench.sh` — reproducible 100-render latency, 20-page, 50-page & 100-page enterprise financial book stress, and peak-RSS comparison against headless Chromium.

### Parity Matrix Status

- [x] HTML5 parsing (implied tags, `<dl>`/`<dt>`/`<dd>` definition lists, entity decoding, malformed recovery, bounded nesting depth, Quirks Mode table/margin rules) + Servo-style linear CSS selector cascade with memoized `~` sibling cache, tag-bucketed `RuleIndex`, specificity, `!important`, inheritance, **CSS Custom Properties (`--*` & `var(--name, fallback)` with element-level computed inheritance, `calc()` substitution, nested fallbacks, `initial`/`inherit`/`unset`, and strict cycle + expansion-cap detection)**, **`calc()` expressions**, shorthands, `@media print` vs `@media screen` (including `<style media="...">` and `@media not screen`), `::before` / `::after` pseudo-elements, and **CSS Counters** (`counter-reset`, `counter-increment`, `counter-set`, `counter()`, `counters()`)
- [x] CSS Paged Media (`@page`, size A4/Letter/Legal/A3/A5/custom `in`/`mm`/`pt`, margins, landscape/portrait, `:root` `var()` & `font-family` inheritance, **`@page :first` / `:left` / `:right`**, **named pages** `@page wide { size: A4 landscape; }` via `page: wide;` with per-page `/MediaBox`, margin boxes `@top-left`/`@top-center`/`@top-right`/`@bottom-left`/`@bottom-center`/`@bottom-right` with `counter(page)`/`counter(pages)`/roman/alpha/`string-set`, `page-break-before`/`break-before: page`/`break-after`, **`break-after: avoid`** orphan heading prevention, `break-inside: avoid`, **`orphans` / `widows`** configurable fragmentation guards)
- [x] Modern & Legacy CSS Layout & Visual Effects: Block, Inline, **`writing-mode: vertical-rl | vertical-lr | sideways-rl | sideways-lr`** (rotated vertical sidebars & table column headers), **`float: left | right` + `clear: left | right | both`** (including BFC/clearfix containment & margin collapsing), full **Flexbox** (`flex-direction: row | column`, `flex-wrap: wrap`, `justify-content`, `align-items` incl. **`baseline`**, `align-self`, **`order`**, `gap`, `margin: auto`, definite cross-axis height propagation), **CSS Multi-Column** (`column-count`, `column-gap`, `column-rule`, **`column-span: all`** with proper margin collapsing), full **CSS Grid** (`grid-template-columns`, **`grid-template-rows`**, **`grid-auto-rows`**, **`grid-template-areas` + `grid-area`** named placement, **`minmax(min, max)`**, **`repeat(auto-fit, ...)` & `repeat(auto-fill, ...)`**, explicit **`grid-row` / `grid-column`** start/end/span & negative lines `1 / -1`, **`align-self`**, **`justify-self` / `justify-items`**, **`place-items` / `place-self`**, **`order`**, `gap`), **Printable & Interactive `/AcroForm` HTML Form Controls** (`<input type="text|email|number|date|password|checkbox|radio|submit|button|reset|hidden">`, `<select><option selected>`, `<textarea>`, `<progress value max>`, `<meter value min max low high optimum>`, **`accent-color`**, plus opt-in **`--interactive-forms` / `RenderOptions::interactive_forms`** emitting ISO 32000-1 `/AcroForm` widgets), **`aspect-ratio`** (`16 / 9`, `4 / 3`, `1`) with percentage `height: 100%` resolution, paginated `position: relative` / `position: absolute` / **`position: fixed`** (repeated on every page) with **hierarchical CSS `z-index` stacking-context paint-order sorting**, Table (collapsed with CSS 2.1 §17.6.2.1 border tie-breaking & **`border-collapse: separate` + `border-spacing`**, **`<caption>` (`caption-side: top | bottom`)**, **`<colgroup>`/`<col style="width: ...">`** explicit column sizing & tinting in both `auto` & `fixed` layout, `colspan` + **`rowspan`**, repeating `<thead>` & **`<tfoot>`**), **dashed/dotted/double borders** (native PDF `[4 3] 0 d` / `[1 2] 0 d` dash operators), **CSS `outline` + `outline-offset`** (solid/dashed/dotted/double, positive & negative offset, rounded corners, zero layout shift), **`background-image: url(...)`** with **`background-size: cover | contain | <len>`**, **`background-position`**, and **`background-repeat: no-repeat | repeat-x | repeat-y | repeat`** (strictly honoring `FileAccess` sandbox), multi-stop **`linear-gradient(...)`** (arbitrary angles & aspect-aware `to bottom right` via native PDF Type 2 Axial `/Shading`) & **`radial-gradient(...)`** (`circle`/`ellipse`, `closest-side`/`farthest-corner`, `at <position>` via native PDF Type 3 Radial `/Shading` clipped to `border-radius`), **`box-shadow`** (layered soft `/ExtGState` alpha, reverse CSS paint order, outer `border-radius` `W* n` cutout clipping, & **`inset`** shadows via `f*`), **`transform` & `transform-origin`** (`rotate`, `translate`, `translateX/Y`, `scale`, `scaleX/Y`, `skew`, `matrix` via scoped PDF `q ... cm ... Q` matrices), **`opacity`** (`/ExtGState` `/ca` & `/CA`), **`overflow: hidden`** (PDF `W n` clipping paths including `border-radius` & percentage `border-radius: 50%`)
- [x] Typography & Text Control: TrueType glyph subsetting via pure-Rust `subsetter` (15x–27x smaller PDFs), `/Type0` + `/CIDFontType2` + `/Identity-H` + remapped `/W` & `/ToUnicode` CMap, OpenType **`GPOS` PairPos (Format 1 & 2)** + legacy `kern` Format 0 kerning (`TJ`) including inter-word space kerning, reusable thread-safe `FontCache`, **`@font-face`** loading from inline **`data:font/ttf;base64,...`**, fallback `url()` lists, & sandboxed local `.ttf` files, `--font-dir`, **`<sup>`/`<sub>`** Blink-calibrated baseline shift + scaled font size, **`text-decoration: underline | line-through | overline`** with **`text-decoration-color`**, **`text-transform: uppercase | lowercase | capitalize`**, **`letter-spacing`** (PDF `Tc`), **`word-spacing`**, **`text-indent`**, full **`list-style-type`** (`decimal`, `lower-alpha`, `upper-alpha`, `lower-roman`, `upper-roman`, `disc`, `circle`, `square`, `none`), **`white-space: pre | pre-wrap | pre-line | nowrap`**, **`overflow-wrap: break-word | anywhere`** / **`word-break: break-all`**, and **`text-overflow: ellipsis`**
- [x] Embedded Raster Images, Sandbox & Rich Inline Vector Graphics: PNG (`/FlateDecode` RGB + `/SMask` alpha) & structurally validated JPEG (`/DCTDecode` zero-recompression) via base64 data URIs, in-memory multipart assets, or policy-sandboxed local paths (`FileAccess::Unrestricted | BaseDirOnly | Deny`, regular files only, size-capped) with **`object-fit: cover | contain | fill | none | scale-down`** (with rectangular & `border-radius` PDF clipping) and `background-size`/`background-repeat`; native inline `<svg>` (inheriting CSS `color` & `font-family`, **`<defs>`**, **`<symbol>`**, **`<use href="#id" x y width height>`** with cycle & expansion-budget guards + document-level SVG sprite sheets, **`<clipPath>`** (`userSpaceOnUse` & `objectBoundingBox`), **`preserveAspectRatio`** (`none`, `xMin/Mid/Max YMin/Mid/Max`, `meet`/`slice`), `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, full `<path>` `M/L/H/V/C/S/Q/T/A/Z` with exact cubic Bezier elliptical arcs, nested `<g transform="translate/scale/rotate/matrix">`, **`<linearGradient>`** native PDF axial shading fills, **`<text>` & `<tspan>`** with `text-anchor` and rotated axis labels, `stroke-dasharray`, **`stroke-dashoffset`**, **`stroke-linecap`**, **`stroke-linejoin`**, true PDF **`fill-opacity`/`stroke-opacity`**)
- [x] **CSS Logical Properties, RTL & Unicode BiDi (UAX #9)**: `dir="rtl" | "ltr" | "auto"`, `direction: ltr | rtl`, dynamic logical properties (`margin-inline*`, `margin-block*`, `padding-inline*`, `padding-block*`, `border-inline-start/end`, `border-block*`, `inset-inline*`, `inline-size`, `block-size`, `text-align: start | end`), RTL Flexbox (`row`/`row-reverse`), RTL CSS Grid & RTL collapsed-border Table column ordering, RTL list marker placement, UAX #9 BiDi visual run ordering (incl. Rule N0 Paired Bracket Algorithm & L4 mirroring for mixed Hebrew/Arabic + LTR numeric/ISO currency lines), and Arabic contextual Presentation Forms-B shaping with lossless base `/ToUnicode` extraction
- [x] **Per-Glyph Multi-Font Fallback Chains & Rich Symbol Coverage**: Ordered CSS `font-family` stack resolution (`"FontA", "FontB", sans-serif`) + multi-tier system Unicode fallback (`DejaVu Sans/Serif`, `FreeSans/Serif/Mono`, `Droid Sans Fallback`) resolving missing glyphs per codepoint with zero `.notdef` tofu boxes across math operators (`∑ ± ≈ ≤ ≥ → ← ↔ ≠ ∞`), checkmarks (`✓ ✗`), box-drawing (`┌─┐ │ └─┘`), currencies (`€ £ ¥ ₹ ₽ ₪ ₩`), Cyrillic, Greek, Hebrew, Arabic, and accented Latin
- [x] Production B2B PDF 1.7, **PDF/A-3b** & **Native PDF Merger**: pure-Rust `#![forbid(unsafe_code)]` PDF 1.4–1.7 document merger (`merge_pdfs`, CLI `html-css-pdf-rs merge`, and Gotenberg **`POST /forms/pdfengines/merge`** renumbering object IDs cleanly while preserving mixed `/MediaBox`, fonts, images, links, `/AcroForm` widgets & `/Outlines` bookmarks with Poppler zero-stderr), **auto-generated hierarchical PDF Bookmarks / Document Outline (`/Outlines`)** from `<h1>`–`<h3>` (`--bookmarks` / `--no-bookmarks`), sanitized clickable `<a href="...">` external `/URI` (blocking `javascript:`/`vbscript:`/`data:`) and internal `<a href="#id">` **`/Dest [ pageRef /XYZ left top null ]`** block & inline anchor links across paginated pages, PDF `/Info` + XMP `/Metadata` (verified via `pdfinfo`), full **PDF/A-3b** mode (`--pdfa3` / `pdfa=PDF/A-3b`: XMP `/Metadata` with Factur-X extension schema, embedded sRGB ICC v2.1 `/OutputIntents`, `/MarkInfo`, deterministic `/ID`, `/AF` + `/EmbeddedFiles` + `/AFRelationship /Alternative`, 100% embedded fonts), and full drop-in Gotenberg HTTP microservice mode (`serve`, `GET /health`, `POST /forms/chromium/convert/html` with `paperWidth`/`paperHeight`/`margin*`/`landscape`/`printBackground`/`preferCssPageSize`/`scale`/`header.html`/`footer.html`/`pdfa`, `POST /forms/pdfengines/merge`, strict `FileAccess::Deny` LFI sandbox & `413`/`400` validation)
- [x] **Native ISO 32000-1 PDF Password Encryption & Modern CSS Print Polish**: pure-Rust `#![forbid(unsafe_code)]` PDF Standard Security Handler (V=2, R=3, 128-bit RC4, Algorithms 1/2/3/5) wired into CLI `render`/`merge` (`--user-password`, `--owner-password`, `--no-print`, `--no-copy`), Gotenberg `serve` (`userPassword`/`ownerPassword`/`noPrint`/`noCopy`), and `inspect`, verified live with Poppler (`pdfinfo`, `pdftotext -upw`, `pdftoppm -upw`, wrong-password rejection); CSS `@supports` feature queries (`not`, `and`, `or`, `selector(...)`), `clip-path: inset(...) | circle(...) | polygon(...)` compiled to native PDF `W n`/`W* n` clipping paths, and `filter: grayscale(...) | opacity(...)` via W3C Rec. 709 color transformation across vector fills, gradients, SVG, and PNG images
- [x] **EN 16931 Factur-X / ZUGFeRD 2.x PDF/A-3b Packaging & Pass 12 Print CSS**: pure-Rust CII XML builder (`FacturXInvoice`) & structural validator covering all 5 official conformance profiles (`MINIMUM`, `BASIC WL`, `BASIC`, `EN 16931`, `EXTENDED`), `/AF` + `/AFRelationship /Alternative` + `/Subtype /text#2Fxml` + MD5 `/CheckSum` + full Factur-X XMP extension schema wired into CLI (`--facturx-xml`, `--facturx-profile`), library (`FacturXConfig`), and Gotenberg `serve` (`facturxXml`, `facturxProfile`, or uploaded `factur-x.xml`/`zugferd-invoice.xml`) with live Poppler `pdfdetach` round-trip verification; plus `box-decoration-break: clone` across page splits, multi-layer `text-shadow`, CSS Grid Level 2 `subgrid` (`grid-template-columns`/`rows: subgrid`), `position: sticky` print section banners, multi-stop `conic-gradient(...)`, `border-image` gradient frames, and `white-space: break-spaces`
- [x] **PDF/A-3b & Factur-X Structural Preflight Validator, Complete Gotenberg Endpoints & CSS Multi-Column Print Layout (Pass 13)**: pure-Rust ISO 19005-3 PDF/A-3b + Factur-X/ZUGFeRD structural preflight validator (`validate_pdfa3` / `validate_pdfa3_strict` / CLI `validate-pdfa <file.pdf> --json`) verifying binary header, sRGB ICC `/OutputIntents`, XMP `pdfaid:part=3` + `fx:*`, `/Catalog /AF` `/Filespec` + `/AFRelationship`, embedded XML MD5 `/CheckSum`, stack-based CII XML well-formedness & mandatory fields, 100% embedded fonts, and zero prohibited `/Encrypt`/`/JavaScript`/`/Launch`/`/AA`; native pure-Rust PDF page-range splitter (`split_pdf`, CLI `split --ranges`, `POST /forms/pdfengines/split`), standalone PDF encryption (`encrypt_pdf_document`, CLI `encrypt`, `POST /forms/pdfengines/encrypt`), and pure-Rust CommonMark/GFM Markdown -> HTML -> PDF (`markdown_to_html`, `POST /forms/chromium/convert/markdown` with `{{ toHTML "file.md" }}` templates); enhanced CSS Multi-Column Print Layout (`columns` shorthand with `column-width` + `column-count`, `column-gap`, `column-rule`, `column-span: all`, `break-inside: avoid-column`, `break-before`/`break-after: column`, `column-fill`, RTL columns)
- [x] **PDF/UA-1 Accessible Tagged PDF, Tamper-Evident SHA-256 `/ByteRange` Integrity Seal, CSS `@counter-style` & Multi-Page `rowspan`/`colspan` Polish (Pass 14)**: ISO 14289-1 (PDF/UA-1) semantic `/StructTreeRoot` (`/Document`, `/H1`–`/H6`, `/P`, `/L`/`/LI`, `/Table`/`/TR`/`/TH` with `/ColSpan`/`/RowSpan`, `/TD`, `/Figure` with `/Alt`, `/Link` with `/OBJR`, `/Artifact`), `/MarkInfo`, `/Lang`, `/ViewerPreferences`, `/ParentTree`, XMP `pdfuaid:part=1` & pure-Rust `validate-pdfua` preflight validator (wired into CLI `--pdfua`/`validate-pdfua` and Gotenberg `pdfua=true`); deterministic pure-Rust ISO 32000-1 SHA-256 `/ByteRange` tamper-evident PDF integrity seal (`seal_pdf_document`/`verify_pdf_seal`, CLI `--seal`/`seal`/`verify-seal`, Gotenberg `seal=true`, compatible with PDF/A-3b + PDF/UA-1, catching 1-byte tampering and shadow appends); W3C CSS Counter Styles Level 3 `@counter-style` (`cyclic`, `numeric`, `alphabetic`, `symbolic`, `fixed`, `additive`, `extends`, `prefix`, `suffix`, `negative`, `pad`, `range`, `fallback`), `decimal-leading-zero`, `list-style-position`, `<ol reversed>`; `table-layout: fixed` multi-page `rowspan`+`colspan` grids & `tbody { break-inside: avoid; }`; and inter-run leading-space kerning
- [x] **Clickable PDF `/Outlines` Bookmarks, ISO 32000 `/GoTo` & `/URI` Link Annotations, Mixed Portrait/Landscape Named `@page`, & Structural Navigation Round-Trip Verification (Pass 15)**: hierarchical `<h1>`–`<h3>` `/Outlines` tree (`/First`/`/Last`/`/Next`/`/Prev`/`/Parent`/`/Count` + exact `/Dest [page_ref /XYZ 0 y null]`, UTF-16BE titles); coalesced clickable `/Link` `/Annots` emitting `/A << /Type /Action /S /GoTo /D [...] >>` for `#anchor` targets (blocks, inline spans, replaced `<svg>`/`<img>`) and `/A << /Type /Action /S /URI /URI (...) >>` for safe `https://`/`mailto:` schemes (strictly rejecting `javascript:`/`vbscript:`/`data:`/`file:`/`blob:` incl. control-char & `&#0;` obfuscation); pure-Rust `inspect_navigation` structural round-trip verifier & dangling-ref pruning in `split_pdf`; CSS named `@page` mixed portrait/landscape/A5/Letter layouts (`body { page: ... }`, `page: auto` used-value inheritance, multi-page overflowing landscape tables returning to portrait, post-switch `margin-top` preservation) verified live via headless Chrome + Poppler `pdfinfo -f 1 -l N` across **276/276 live Chrome fixtures (0.9863 mean SSIM)**
- [ ] WOFF2/OTF web font decoding

## Workspace Layout

```text
html-css-pdf-rs/
├── crates/
│   ├── html_css_pdf-core/     # Pure Rust HTML/CSS layout, Multi-Column, @counter-style, BiDi/RTL, Markdown, TTF subsetter/FontCache, PNG/JPEG/SVG, Factur-X/ZUGFeRD, PDF/A-3b & PDF/UA-1 preflight validators, SHA-256 /ByteRange seal, PDF 1.7 writer/merger/splitter/encryptor
│   ├── html_css_pdf-cli/      # CLI binary (`render`, `merge`, `split`, `encrypt`, `seal`, `verify-seal`, `validate-pdfa`, `validate-pdfua`, `serve` Gotenberg-compatible HTTP server, `inspect`)
│   └── html_css_pdf-parity/   # Differential Chromium oracle runner, SSIM diff, PARITY.md generator
├── parity/
│   ├── manifest.json          # 276-fixture registry, descriptions, oracle command
│   └── fixtures/              # Realistic B2B HTML/CSS Paged Media fixtures (PDF/UA-1 tagged reports/forms/transcripts, SHA-256 /ByteRange sealed certs/diplomas/attestations, @counter-style specs/contracts/checklists, multi-page rowspan+colspan fixed tables, 2-col/3-col magazines/newspapers/leaflets/legal contracts, Factur-X MINIMUM/BASIC/EN16931/EXTENDED PDF/A-3b e-invoices, Markdown RFC, SVG Gantt & architectural elevation, IFRS balance sheet, SOC 2 PDF/A-3b, box-decoration-break: clone, text-shadow, subgrid, conic-gradient, border-image, position: sticky, break-spaces, ISO 32000 encrypted PDFs, @supports, clip-path, filter: grayscale/opacity, CSS logical properties, RTL Hebrew/Arabic BiDi, multi-script Unicode fallback, interactive /AcroForm, nested counters(), writing-mode: vertical-rl, Grid areas/auto-fit, outlines, flexbox, TOC, 50p stress)
├── scripts/
│   ├── verify-parity.sh       # Complete verification gate (used by CI & agents)
│   ├── bench.sh               # Headless Chromium vs Rust performance & peak RSS benchmark
│   └── gen-font-metrics.py    # Liberation font metric table generator
├── AGENTS.md                  # Rules & workflow for AI coding agents
├── PARITY.md                  # Auto-generated parity scoreboard
└── .github/workflows/
    ├── ci.yml                 # Automated CI parity & clippy gate
    └── release.yml            # Cross-platform release binaries (Linux/macOS/Windows)
```

## Quickstart

```bash
cargo test --workspace
./scripts/verify-parity.sh
cargo run --release -p html_css_pdf-parity -- verify --strict --live-oracle
cargo run --release -p html_css_pdf-parity -- bench-server
./scripts/bench.sh
```

## License

[MIT](./LICENSE)
