#![forbid(unsafe_code)]

//! Pure-Rust HTML/CSS Paged Media to PDF 1.7 rendering engine.
//!
//! Pipeline:
//! 1. [`dom::parse`] builds a recovered HTML5 DOM tree and extracts `<style>` blocks.
//! 2. [`css::parse_stylesheet`] parses style rules, `@media print`, and `@page` rules.
//! 3. [`style::compute_all`] runs the CSS cascade, inheritance, `var()` substitution, and shorthand expansion.
//! 4. [`layout::LayoutEngine`] lays out blocks, inline runs, Flexbox, and Tables into paginated slices (repeating `<thead>`, `break-inside: avoid`, explicit page breaks).
//! 5. [`pdf::write_pdf`] emits deterministic ISO 32000-1 (PDF 1.7) bytes with WinAnsi-encoded Type1 fonts and vector graphics.

pub mod css;
pub mod dom;
pub mod entities;
pub mod fonts;
pub mod layout;
pub mod metrics_data;
pub mod pdf;
pub mod style;
pub mod values;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::css::{Declaration, PageRule, Stylesheet};
use crate::fonts::{Family, FontKey};
use crate::layout::{Item, LayoutEngine};
use crate::pdf::{PageGeometry, PdfInfo};
use crate::values::{parse_color, parse_length, split_components, Color, Len};

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("render failed: {0}")]
    InvalidInput(String),
}

/// Standard physical page sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PageSize {
    A4,
    Letter,
    Legal,
    A3,
    A5,
}

impl PageSize {
    /// Portrait dimensions `(width_pt, height_pt)` in PostScript points (1/72 in).
    pub fn dimensions_pt(self) -> (f64, f64) {
        match self {
            PageSize::A4 => (595.28, 841.89),
            PageSize::Letter => (612.0, 792.0),
            PageSize::Legal => (612.0, 1008.0),
            PageSize::A3 => (841.89, 1190.55),
            PageSize::A5 => (419.53, 595.28),
        }
    }

    /// Parse a named page size (case-insensitive).
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "a4" => Some(PageSize::A4),
            "letter" => Some(PageSize::Letter),
            "legal" => Some(PageSize::Legal),
            "a3" => Some(PageSize::A3),
            "a5" => Some(PageSize::A5),
            _ => None,
        }
    }
}

/// Rendering options controlling fallback page dimensions, margins, and overrides.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RenderOptions {
    pub width_pt: f64,
    pub height_pt: f64,
    /// `[top, right, bottom, left]` margins in PostScript points.
    pub margin_pt: [f64; 4],
    pub landscape: bool,
    /// When `true`, `width_pt`/`height_pt`/`landscape` override `@page { size: ... }`.
    pub override_page_size: bool,
    /// When `true`, `margin_pt` overrides `@page { margin: ... }`.
    pub override_margins: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        let (w, h) = PageSize::A4.dimensions_pt();
        // Default 10mm margins (~28.35 pt) when no @page margin is specified.
        let m = 10.0 * values::MM;
        Self {
            width_pt: w,
            height_pt: h,
            margin_pt: [m, m, m, m],
            landscape: false,
            override_page_size: false,
            override_margins: false,
        }
    }
}

impl RenderOptions {
    /// Parse a CSS length (e.g. `15mm`, `0.5in`, `36pt`) into PostScript points.
    pub fn parse_margin_pt(spec: &str) -> Result<f64, RenderError> {
        match parse_length(spec, 12.0, 12.0) {
            Some(Len::Pt(pt)) if pt >= 0.0 => Ok(pt),
            _ => Err(RenderError::InvalidInput(format!(
                "invalid margin length: '{spec}'"
            ))),
        }
    }
}

/// Complete output artifact of a render pass.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PdfArtifact {
    pub bytes: Vec<u8>,
    pub page_count: usize,
    pub page_width_pt: f64,
    pub page_height_pt: f64,
    pub extracted_text: String,
    pub vector_op_count: usize,
}

#[derive(Debug, Clone)]
struct MarginBoxSpec {
    slot: String,
    content: String,
    font: FontKey,
    size: f64,
    color: Color,
}

fn parse_page_size_decl(value: &str, cur_w: f64, cur_h: f64) -> Option<(f64, f64)> {
    let parts = split_components(value);
    if parts.is_empty() {
        return None;
    }
    let mut named: Option<(f64, f64)> = None;
    let mut lengths: Vec<f64> = Vec::new();
    let mut orient: Option<bool> = None; // Some(true) = landscape, Some(false) = portrait

    for p in &parts {
        let low = p.to_ascii_lowercase();
        if low == "landscape" {
            orient = Some(true);
        } else if low == "portrait" {
            orient = Some(false);
        } else if let Some(ps) = PageSize::parse(&low) {
            named = Some(ps.dimensions_pt());
        } else if low == "b5" {
            named = Some((498.90, 708.66));
        } else if let Some(Len::Pt(pt)) = parse_length(&low, 12.0, 12.0) {
            if pt > 1.0 {
                lengths.push(pt);
            }
        }
    }

    let (mut w, mut h) = if let Some(dims) = named {
        dims
    } else if lengths.len() >= 2 {
        (
            lengths.first().copied().unwrap_or(cur_w),
            lengths.get(1).copied().unwrap_or(cur_h),
        )
    } else if let Some(&s) = lengths.first() {
        (s, s)
    } else if orient.is_some() {
        (cur_w, cur_h)
    } else {
        return None;
    };

    match orient {
        Some(true) if w < h => std::mem::swap(&mut w, &mut h),
        Some(false) if w > h => std::mem::swap(&mut w, &mut h),
        _ => {}
    }

    Some((w, h))
}

fn apply_page_margin_decl(decl: &Declaration, margins: &mut [f64; 4], page_w: f64, page_h: f64) {
    let resolve = |s: &str, base: f64| -> Option<f64> {
        parse_length(s, 12.0, 12.0)
            .and_then(|l| l.resolve(base))
            .map(|v| v.max(0.0))
    };
    match decl.name.as_str() {
        "margin" => {
            let parts = split_components(&decl.value);
            let pick: [usize; 4] = match parts.len() {
                0 => return,
                1 => [0, 0, 0, 0],
                2 => [0, 1, 0, 1],
                3 => [0, 1, 2, 1],
                _ => [0, 1, 2, 3],
            };
            let bases = [page_h, page_w, page_h, page_w];
            for (side, &idx) in pick.iter().enumerate() {
                if let Some(tok) = parts.get(idx) {
                    if let Some(v) = resolve(tok, bases.get(side).copied().unwrap_or(page_w)) {
                        if let Some(slot) = margins.get_mut(side) {
                            *slot = v;
                        }
                    }
                }
            }
        }
        "margin-top" => {
            if let Some(v) = resolve(&decl.value, page_h) {
                margins[0] = v;
            }
        }
        "margin-right" => {
            if let Some(v) = resolve(&decl.value, page_w) {
                margins[1] = v;
            }
        }
        "margin-bottom" => {
            if let Some(v) = resolve(&decl.value, page_h) {
                margins[2] = v;
            }
        }
        "margin-left" => {
            if let Some(v) = resolve(&decl.value, page_w) {
                margins[3] = v;
            }
        }
        _ => {}
    }
}

fn parse_margin_box(slot: &str, decls: &[Declaration]) -> Option<MarginBoxSpec> {
    let mut content: Option<String> = None;
    let mut family = Family::Sans;
    let mut bold = false;
    let mut italic = false;
    let mut size = 9.0;
    let mut color = Color::rgb8(85, 85, 85);

    for d in decls {
        match d.name.as_str() {
            "content" => {
                let v = d.value.trim();
                if !v.eq_ignore_ascii_case("none") && !v.eq_ignore_ascii_case("normal") {
                    content = Some(v.to_string());
                }
            }
            "font-family" => family = fonts::resolve_family(&d.value),
            "font-size" => {
                if let Some(Len::Pt(pt)) = parse_length(&d.value, 9.0, 12.0) {
                    if pt > 0.0 {
                        size = pt;
                    }
                }
            }
            "font-weight" => {
                let l = d.value.trim().to_ascii_lowercase();
                bold = l == "bold" || l == "bolder" || l.parse::<f64>().is_ok_and(|w| w >= 600.0);
            }
            "font-style" => {
                let l = d.value.trim().to_ascii_lowercase();
                italic = l == "italic" || l == "oblique";
            }
            "color" => {
                if let Some(Some(c)) = parse_color(&d.value, color) {
                    color = c;
                }
            }
            _ => {}
        }
    }

    let content = content?;
    Some(MarginBoxSpec {
        slot: slot.to_string(),
        content,
        font: FontKey {
            family,
            bold,
            italic,
        },
        size,
        color,
    })
}

fn eval_margin_content(expr: &str, page_num: usize, total_pages: usize) -> String {
    let mut out = String::new();
    for tok in split_components(expr) {
        let t = tok.trim();
        if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
            || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
        {
            out.push_str(t.get(1..t.len() - 1).unwrap_or(""));
        } else {
            let low = t.to_ascii_lowercase();
            if low.starts_with("counter(") && low.ends_with(')') {
                let inner = low.get(8..low.len().saturating_sub(1)).unwrap_or("").trim();
                let name = inner.split(',').next().unwrap_or("").trim();
                match name {
                    "page" => out.push_str(&page_num.to_string()),
                    "pages" => out.push_str(&total_pages.to_string()),
                    _ => {}
                }
            }
        }
    }
    out
}

fn resolve_page_config(
    sheet: &Stylesheet,
    opts: &RenderOptions,
) -> (PageGeometry, Vec<MarginBoxSpec>) {
    let mut width = if opts.width_pt.is_finite() && opts.width_pt > 10.0 {
        opts.width_pt
    } else {
        595.28
    };
    let mut height = if opts.height_pt.is_finite() && opts.height_pt > 10.0 {
        opts.height_pt
    } else {
        841.89
    };
    if opts.landscape && width < height {
        std::mem::swap(&mut width, &mut height);
    }
    let mut margins = opts.margin_pt;
    let mut margin_boxes: Vec<MarginBoxSpec> = Vec::new();

    for rule in &sheet.pages {
        if !rule.selector.is_empty() {
            continue;
        }
        apply_page_rule(
            rule,
            opts,
            &mut width,
            &mut height,
            &mut margins,
            &mut margin_boxes,
        );
    }

    if opts.landscape && width < height {
        std::mem::swap(&mut width, &mut height);
    }

    // Clamp margins so content area stays positive.
    if margins[1] + margins[3] >= width - 10.0 {
        let scale = (width - 10.0).max(0.0) / (margins[1] + margins[3]).max(1.0);
        margins[1] *= scale;
        margins[3] *= scale;
    }
    if margins[0] + margins[2] >= height - 10.0 {
        let scale = (height - 10.0).max(0.0) / (margins[0] + margins[2]).max(1.0);
        margins[0] *= scale;
        margins[2] *= scale;
    }

    (
        PageGeometry {
            width_pt: width,
            height_pt: height,
            margin_pt: margins,
        },
        margin_boxes,
    )
}

fn apply_page_rule(
    rule: &PageRule,
    opts: &RenderOptions,
    width: &mut f64,
    height: &mut f64,
    margins: &mut [f64; 4],
    margin_boxes: &mut Vec<MarginBoxSpec>,
) {
    if !opts.override_page_size {
        for decl in &rule.declarations {
            if decl.name == "size" {
                if let Some((w, h)) = parse_page_size_decl(&decl.value, *width, *height) {
                    *width = w;
                    *height = h;
                }
            }
        }
    }
    if !opts.override_margins {
        for decl in &rule.declarations {
            apply_page_margin_decl(decl, margins, *width, *height);
        }
    }
    for (slot, decls) in &rule.margin_boxes {
        if let Some(spec) = parse_margin_box(slot, decls) {
            if let Some(existing) = margin_boxes.iter_mut().find(|m| m.slot == spec.slot) {
                *existing = spec;
            } else {
                margin_boxes.push(spec);
            }
        }
    }
}

fn build_margin_box_items(
    specs: &[MarginBoxSpec],
    geom: PageGeometry,
    page_count: usize,
) -> Vec<Vec<Item>> {
    if specs.is_empty() {
        return Vec::new();
    }
    let mut per_page = Vec::with_capacity(page_count);
    for idx in 0..page_count {
        let page_num = idx + 1;
        let mut items = Vec::new();
        for spec in specs {
            let text = eval_margin_content(&spec.content, page_num, page_count);
            if text.is_empty() {
                continue;
            }
            let tw = spec.font.text_width(&text, spec.size);
            let is_top = spec.slot.starts_with("top-");
            let is_bottom = spec.slot.starts_with("bottom-");
            if !is_top && !is_bottom {
                continue;
            }
            let y = if is_top {
                (geom.margin_pt[0] / 2.0 + spec.size * 0.35).min(geom.margin_pt[0] - 2.0)
            } else {
                (geom.height_pt - geom.margin_pt[2] / 2.0 + spec.size * 0.35)
                    .min(geom.height_pt - 2.0)
            };
            let x = if spec.slot.ends_with("-left") {
                geom.margin_pt[3]
            } else if spec.slot.ends_with("-right") {
                (geom.width_pt - geom.margin_pt[1] - tw).max(geom.margin_pt[3])
            } else {
                geom.margin_pt[3] + (geom.content_width() - tw).max(0.0) / 2.0
            };
            items.push(Item::Text {
                x,
                y: y.max(spec.size),
                font: spec.font,
                size: spec.size,
                color: spec.color,
                text,
            });
        }
        per_page.push(items);
    }
    per_page
}

fn collect_extracted_text(pages: &[Vec<Item>], margin_items: &[Vec<Item>]) -> String {
    let mut lines: Vec<String> = Vec::new();
    for (p_idx, page) in pages.iter().enumerate() {
        let mut cur_y: Option<f64> = None;
        let mut cur_line = String::new();
        let mslice = margin_items.get(p_idx).map_or(&[][..], Vec::as_slice);
        for item in page.iter().chain(mslice.iter()) {
            if let Item::Text { y, text, .. } = item {
                let same_line = cur_y.is_some_and(|py| (py - *y).abs() < 2.0);
                if same_line {
                    if !cur_line.is_empty() && !cur_line.ends_with(' ') && !text.starts_with(' ') {
                        cur_line.push(' ');
                    }
                    cur_line.push_str(text);
                } else {
                    if !cur_line.is_empty() {
                        lines.push(std::mem::take(&mut cur_line));
                    }
                    cur_line.push_str(text);
                    cur_y = Some(*y);
                }
            }
        }
        if !cur_line.is_empty() {
            lines.push(cur_line);
        }
    }
    lines.join("\n")
}

/// Render an HTML/CSS document into a deterministic PDF 1.7 [`PdfArtifact`].
pub fn render_html_to_pdf(html: &str, opts: &RenderOptions) -> Result<PdfArtifact, RenderError> {
    if !opts.width_pt.is_finite() || !opts.height_pt.is_finite() {
        return Err(RenderError::InvalidInput(
            "page dimensions must be finite".to_string(),
        ));
    }

    let doc = dom::parse(html);
    let combined_css = doc.styles.join("\n");
    let sheet = css::parse_stylesheet(&combined_css);
    let (geom, margin_specs) = resolve_page_config(&sheet, opts);
    let styles = style::compute_all(&doc, &sheet);

    let mut engine = LayoutEngine::new(&doc, &styles);
    let slices = engine.layout_root(geom.content_width());
    let mut paged = engine.paginate(&slices, geom.content_height());
    if paged.pages.is_empty() {
        paged.pages.push(Vec::new());
    }

    let page_count = paged.pages.len();
    let margin_items = build_margin_box_items(&margin_specs, geom, page_count);
    let extracted_text = collect_extracted_text(&paged.pages, &margin_items);
    let written = pdf::write_pdf(&paged.pages, &margin_items, geom, doc.title.as_deref());

    Ok(PdfArtifact {
        bytes: written.bytes,
        page_count,
        page_width_pt: geom.width_pt,
        page_height_pt: geom.height_pt,
        extracted_text,
        vector_op_count: written.vector_op_count,
    })
}

/// Inspect a raw PDF byte slice and return its structural [`PdfInfo`].
pub fn inspect_pdf(bytes: &[u8]) -> Result<PdfInfo, RenderError> {
    pdf::inspect_pdf(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn must_render(html: &str, opts: &RenderOptions) -> PdfArtifact {
        match render_html_to_pdf(html, opts) {
            Ok(a) => a,
            Err(e) => panic!("render failed unexpectedly: {e}"),
        }
    }

    #[test]
    fn renders_pdf_1_7_with_page_size_and_accents() {
        let html = r#"<!doctype html>
        <html><head><style>
            @page { size: A4; margin: 20mm; @bottom-center { content: "Page " counter(page) " / " counter(pages); } }
            body { font-family: sans-serif; font-size: 11pt; }
            table { width: 100%; border-collapse: collapse; }
            th, td { border: 1px solid #333; padding: 6px; }
        </style></head>
        <body>
            <h1>Facture N°2026-001 — Société Éclair</h1>
            <p>Montant total : 1 250,00 € (£1,080.00) — à régler sous 30 jours, reçu.</p>
            <table><thead><tr><th>SKU</th><th>Total</th></tr></thead>
            <tbody><tr><td>A-100</td><td>360,00 €</td></tr></tbody></table>
        </body></html>"#;

        let art = must_render(html, &RenderOptions::default());
        assert!(art.bytes.starts_with(b"%PDF-1.7\n"));
        assert_eq!(art.page_count, 1);
        assert!((art.page_width_pt - 595.28).abs() < 0.05);
        assert!((art.page_height_pt - 841.89).abs() < 0.05);
        assert!(art.vector_op_count > 0);
        assert!(art.extracted_text.contains("Société Éclair"));
        assert!(art.extracted_text.contains("360,00 €"));
        assert!(art.extracted_text.contains("Page 1 / 1"));

        let info = match inspect_pdf(&art.bytes) {
            Ok(i) => i,
            Err(e) => panic!("inspect failed: {e}"),
        };
        assert_eq!(info.version, "1.7");
        assert!(info.has_xref);
        assert!(info.has_eof);
        assert_eq!(info.page_count, 1);
    }

    #[test]
    fn deterministic_byte_for_byte_output() {
        let html = "<!doctype html><html><head><style>@page{size:Letter;margin:1in} .row{display:flex;justify-content:space-between}</style></head><body><div class='row'><span>Left</span><span>Right</span></div></body></html>";
        let a = must_render(html, &RenderOptions::default());
        let b = must_render(html, &RenderOptions::default());
        assert_eq!(a.bytes, b.bytes);
        assert!((a.page_width_pt - 612.0).abs() < 0.05);
        assert!((a.page_height_pt - 792.0).abs() < 0.05);
    }

    #[test]
    fn repeating_thead_across_pages() {
        let mut rows = String::new();
        for i in 1..=65 {
            rows.push_str(&format!(
                "<tr><td>ITEM-{i:03}</td><td>Widget precision line {i}</td><td>{i}</td><td>100.00 €</td></tr>"
            ));
        }
        let html = format!(
            "<!doctype html><html><head><style>@page {{ size: A4; margin: 15mm; }} body {{ font-family: sans-serif; font-size: 10pt; }} table {{ width: 100%; border-collapse: collapse; }} th, td {{ border: 1px solid #444; padding: 5px; }}</style></head><body><h1>Purchase Order</h1><table><thead><tr><th>CODE-HDR</th><th>Description</th><th>Qty</th><th>Price</th></tr></thead><tbody>{rows}</tbody></table></body></html>"
        );
        let art = must_render(&html, &RenderOptions::default());
        assert!(
            art.page_count >= 2,
            "expected >=2 pages, got {}",
            art.page_count
        );
        let header_occurrences = art.extracted_text.matches("CODE-HDR").count();
        assert_eq!(
            header_occurrences, art.page_count,
            "thead should repeat on every page ({header_occurrences} vs {})",
            art.page_count
        );
    }

    #[test]
    fn explicit_page_breaks_and_break_inside_avoid() {
        let html = r#"<!doctype html><html><head><style>
            @page { size: A4; margin: 15mm; }
            .pb { page-break-before: always; }
            .card { break-inside: avoid; border: 1px solid #222; padding: 12px; margin-bottom: 10px; }
        </style></head><body>
            <h1>Page One</h1>
            <div class="card"><p>Atomic Card Content</p></div>
            <div class="pb"><h1>Page Two</h1><p>Second page body</p></div>
        </body></html>"#;
        let art = must_render(html, &RenderOptions::default());
        assert_eq!(art.page_count, 2);
        assert!(art.extracted_text.contains("Page One"));
        assert!(art.extracted_text.contains("Atomic Card Content"));
        assert!(art.extracted_text.contains("Page Two"));
    }

    #[test]
    fn landscape_and_cli_overrides() {
        let html = "<!doctype html><html><head><style>@page { size: A4; margin: 20mm; }</style></head><body><p>Landscape test</p></body></html>";
        let opts = RenderOptions {
            width_pt: 612.0,
            height_pt: 792.0,
            landscape: true,
            override_page_size: true,
            ..RenderOptions::default()
        };
        let art = must_render(html, &opts);
        assert!((art.page_width_pt - 792.0).abs() < 0.05);
        assert!((art.page_height_pt - 612.0).abs() < 0.05);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn never_panics_and_produces_valid_pdf(html in "[\\PC\\n\\t]{0,512}") {
            let art = must_render(&html, &RenderOptions::default());
            prop_assert!(art.bytes.starts_with(b"%PDF-1.7\n"));
            prop_assert!(art.page_count >= 1);
            let info = inspect_pdf(&art.bytes);
            prop_assert!(info.is_ok());
            if let Ok(info) = info {
                prop_assert!(info.has_xref);
                prop_assert!(info.has_eof);
                prop_assert_eq!(info.page_count, art.page_count);
            }
        }

        #[test]
        fn malformed_nested_tags_never_crash(
            tags in prop::collection::vec(prop_oneof!["div", "p", "table", "tr", "td", "span", "ul", "li", "style"], 1..60),
            text in "[a-zA-Z0-9 éàç€£&;<>\"']{0,64}"
        ) {
            let mut html = String::new();
            for t in &tags {
                html.push('<');
                html.push_str(t);
                html.push('>');
            }
            html.push_str(&text);
            let art = must_render(&html, &RenderOptions::default());
            prop_assert!(art.bytes.starts_with(b"%PDF-1.7\n"));
            prop_assert!(art.page_count >= 1);
        }

        #[test]
        fn arbitrary_css_rules_never_crash(css in "[a-zA-Z0-9 .#:,;{}()@%\\-!/'\"+*~>]{0,400}") {
            let html = format!("<style>{css}</style><div class='a' id='b'><p>Hello</p></div>");
            let art = must_render(&html, &RenderOptions::default());
            prop_assert!(art.bytes.starts_with(b"%PDF-1.7\n"));
            prop_assert!(art.page_count >= 1);
        }
    }
}
