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
pub mod images;
pub mod layout;
pub mod metrics_data;
pub mod pdf;
pub mod resources;
pub mod style;
pub mod svg;
pub mod ttf;
pub mod values;

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::css::{Declaration, PageRule, Stylesheet};
use crate::fonts::{Family, FontKey};
use crate::layout::{Item, LayoutEngine};
use crate::pdf::PageGeometry;
pub use crate::pdf::{Attachment, PdfInfo, PdfMetadata};
pub use crate::resources::FileAccess;
use crate::resources::ResourceLoader;
pub use crate::ttf::FontCache;
use crate::ttf::FontRegistry;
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
    /// Optional explicit directory searched first for TrueType (`.ttf`) fonts.
    #[serde(default)]
    pub font_dir: Option<PathBuf>,
    /// Optional base directory for resolving relative `<img src="...">` and `@font-face` paths.
    #[serde(default)]
    pub base_dir: Option<PathBuf>,
    /// Optional embedded file attachments (e.g. Factur-X / ZUGFeRD XML, CSV).
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// Emit ISO 19005-3 PDF/A-3b compliant output (XMP Metadata, sRGB ICC OutputIntent,
    /// `/MarkInfo`, deterministic `/ID`, `/AFRelationship`, and 100% embedded fonts).
    #[serde(default)]
    pub pdfa3: bool,
    /// Auto-generate hierarchical PDF `/Outlines` bookmarks from `<h1>`–`<h3>` headings
    /// (enabled by default when headings are present).
    #[serde(default = "default_bookmarks")]
    pub bookmarks: bool,
    /// Local filesystem access policy for `<img>`, `background-image`, and `@font-face`
    /// (`Unrestricted` for the CLI; `Deny` for the HTTP server rendering untrusted HTML).
    #[serde(default)]
    pub file_access: FileAccess,
    /// In-memory assets (e.g. Gotenberg multipart uploads such as `logo.png`, `font.ttf`)
    /// resolvable by relative name or basename from `<img src>` / `url()` references.
    #[serde(default)]
    pub assets: BTreeMap<String, Vec<u8>>,
}

fn default_bookmarks() -> bool {
    true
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
            font_dir: None,
            base_dir: None,
            attachments: Vec::new(),
            pdfa3: false,
            bookmarks: true,
            file_access: FileAccess::Unrestricted,
            assets: BTreeMap::new(),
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

fn parse_margin_box(
    slot: &str,
    decls: &[Declaration],
    custom_families: &BTreeMap<String, u16>,
) -> Option<MarginBoxSpec> {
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
            "font-family" => family = fonts::resolve_family_with_custom(&d.value, custom_families),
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
    custom_families: &BTreeMap<String, u16>,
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
            custom_families,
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
    custom_families: &BTreeMap<String, u16>,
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
        if let Some(spec) = parse_margin_box(slot, decls, custom_families) {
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
    fonts: &FontRegistry,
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
            let tw = fonts.text_width(spec.font, &text, spec.size);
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
                letter_spacing: 0.0,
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

/// Render an HTML/CSS document into a deterministic PDF 1.7 [`PdfArtifact`],
/// reusing a shared process-level [`FontCache`].
pub fn render_html_to_pdf(html: &str, opts: &RenderOptions) -> Result<PdfArtifact, RenderError> {
    let cache = FontCache::for_font_dir(opts.font_dir.as_deref());
    render_html_to_pdf_with_cache(html, opts, &cache)
}

/// Render an HTML/CSS document into a deterministic PDF 1.7 [`PdfArtifact`]
/// using an explicit reusable [`FontCache`] (recommended for batch workers and
/// HTTP servers).
pub fn render_html_to_pdf_with_cache(
    html: &str,
    opts: &RenderOptions,
    cache: &FontCache,
) -> Result<PdfArtifact, RenderError> {
    if !opts.width_pt.is_finite() || !opts.height_pt.is_finite() {
        return Err(RenderError::InvalidInput(
            "page dimensions must be finite".to_string(),
        ));
    }

    let mut fonts = cache.registry();
    let doc = dom::parse(html);
    let combined_css = doc.styles.join("\n");
    let sheet = css::parse_stylesheet(&combined_css);

    // Every external read (fonts + images) goes through the sandboxed resource loader.
    let resources = ResourceLoader::new(
        opts.file_access,
        opts.base_dir.as_deref(),
        Some(&opts.assets),
    );

    // Load any `@font-face` TTF faces (in-memory assets or policy-allowed local files)
    // via the shared `FontCache`.
    let mut custom_families: BTreeMap<String, u16> = BTreeMap::new();
    for ff in &sheet.font_faces {
        let Some((key, bytes)) = resources.fetch(&ff.src, resources::MAX_FONT_FILE_BYTES) else {
            continue;
        };
        if let Some(loaded) = cache.load_font_bytes(key, &bytes, &ff.family) {
            let key = ff.family.to_ascii_lowercase();
            let next_id = custom_families.len() as u16;
            let fam_id = *custom_families.entry(key).or_insert(next_id);
            fonts.register_custom_face(fam_id, ff.bold, ff.italic, loaded);
        }
    }

    let (geom, margin_specs) = resolve_page_config(&sheet, opts, &custom_families);
    let styles = style::compute_all_with_fonts(&doc, &sheet, &custom_families);
    let pseudos = style::compute_pseudo_and_counters(&doc, &sheet, &styles, &custom_families);

    let mut engine =
        LayoutEngine::new_with_resources(&doc, &styles, Some(&pseudos), &fonts, resources);
    let slices = engine.layout_root_sized(geom.content_width(), geom.content_height());
    let mut paged = engine.paginate(&slices, geom.content_height());
    if paged.pages.is_empty() {
        paged.pages.push(Vec::new());
    }

    let page_count = paged.pages.len();
    let margin_items = build_margin_box_items(&margin_specs, geom, page_count, &fonts);
    let extracted_text = collect_extracted_text(&paged.pages, &margin_items);
    let meta = PdfMetadata {
        title: doc.title.clone(),
        author: doc.meta.author.clone(),
        subject: doc.meta.subject.clone(),
        keywords: doc.meta.keywords.clone(),
    };
    let written = pdf::write_pdf_full(
        &paged.pages,
        &margin_items,
        &engine.images,
        &fonts,
        geom,
        &meta,
        &opts.attachments,
        opts.pdfa3,
        opts.bookmarks,
    )?;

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
    use std::path::Path;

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

    #[test]
    fn embeds_png_with_alpha_smask_and_jpeg_dctdecode() {
        // 2x2 RGBA PNG with transparency + minimal valid JPEG header
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            if let Ok(mut w) = enc.write_header() {
                let _ = w.write_image_data(&[
                    255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 255, 255, 255, 255, 0,
                ]);
            }
        }
        let b64_encode = |data: &[u8]| -> String {
            const TBL: &[u8; 64] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut out = String::new();
            for chunk in data.chunks(3) {
                let b0 = u32::from(chunk.first().copied().unwrap_or(0));
                let b1 = u32::from(chunk.get(1).copied().unwrap_or(0));
                let b2 = u32::from(chunk.get(2).copied().unwrap_or(0));
                let n = (b0 << 16) | (b1 << 8) | b2;
                out.push(char::from(TBL[((n >> 18) & 63) as usize]));
                out.push(char::from(TBL[((n >> 12) & 63) as usize]));
                out.push(if chunk.len() > 1 {
                    char::from(TBL[((n >> 6) & 63) as usize])
                } else {
                    '='
                });
                out.push(if chunk.len() > 2 {
                    char::from(TBL[(n & 63) as usize])
                } else {
                    '='
                });
            }
            out
        };
        let png_b64 = b64_encode(&png_bytes);
        let jpeg_bytes = crate::images::tests::minimal_jpeg(4, 4);
        let jpg_b64 = b64_encode(&jpeg_bytes);
        let html = format!(
            "<!doctype html><html><body>\
             <img src=\"data:image/png;base64,{png_b64}\" width=\"60\" height=\"40\">\
             <img src=\"data:image/jpeg;base64,{jpg_b64}\" style=\"width:80px;height:60px;object-fit:cover\">\
             </body></html>"
        );
        let art = must_render(&html, &RenderOptions::default());
        let art2 = must_render(&html, &RenderOptions::default());
        assert_eq!(art.bytes, art2.bytes);
        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(lossy.contains("/Subtype /Image"));
        assert!(lossy.contains("/SMask "));
        assert!(lossy.contains("/Filter /DCTDecode"));
        assert!(lossy.contains("/Im0 Do"));
        assert!(lossy.contains("/Im1 Do"));
    }

    #[test]
    fn renders_inline_svg_vectors_and_text() {
        let html = r##"<!doctype html><html><body>
            <svg width="240" height="100" viewBox="0 0 240 100">
                <rect x="4" y="4" width="232" height="92" rx="6" fill="#f8fafc" stroke="#334155" stroke-width="1.5"/>
                <g transform="translate(12, 12)">
                    <circle cx="20" cy="20" r="14" fill="#2563eb"/>
                    <ellipse cx="70" cy="20" rx="18" ry="10" fill="#16a34a"/>
                    <line x1="0" y1="55" x2="210" y2="55" stroke="#94a3b8" stroke-width="1"/>
                    <polyline points="10,45 50,25 90,38 140,12" fill="none" stroke="#f59e0b" stroke-width="2"/>
                    <polygon points="180,10 200,40 160,40" fill="#7c3aed"/>
                    <path d="M 10 70 Q 100 50 200 70" fill="none" stroke="#0f172a" stroke-width="1.5"/>
                    <text x="110" y="78" text-anchor="middle" font-size="11" fill="#0f172a">SVG Vector Chart</text>
                </g>
            </svg>
        </body></html>"##;
        let art = must_render(html, &RenderOptions::default());
        assert!(art.bytes.starts_with(b"%PDF-1.7\n"));
        assert!(art.vector_op_count >= 7);
        assert!(art.extracted_text.contains("SVG Vector Chart"));
    }

    #[test]
    fn renders_css_grid_position_absolute_and_page_counters() {
        let html = r##"<!doctype html><html><head><style>
            @page {
                size: A4;
                margin: 20mm;
                @top-left { content: "HEADER-LEFT"; }
                @bottom-right { content: "Page " counter(page) " / " counter(pages); }
            }
            .hdr { position: relative; border: 1px solid #333; border-radius: 6pt; padding: 12pt; }
            .stamp { position: absolute; top: 6pt; right: 8pt; background: #dcfce7; padding: 3pt 6pt; border-radius: 3pt; }
            .grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 10pt; margin-top: 10pt; }
            .card { border: 1px solid #94a3b8; border-radius: 4pt; padding: 8pt; }
        </style></head><body>
            <div class="hdr"><h1>Dashboard</h1><div class="stamp">APPROVED</div></div>
            <div class="grid">
                <div class="card">KPI One</div>
                <div class="card">KPI Two</div>
                <div class="card">KPI Three</div>
            </div>
        </body></html>"##;
        let art = must_render(html, &RenderOptions::default());
        assert_eq!(art.page_count, 1);
        assert!(art.extracted_text.contains("HEADER-LEFT"));
        assert!(art.extracted_text.contains("Page 1 / 1"));
        assert!(art.extracted_text.contains("APPROVED"));
        assert!(art.extracted_text.contains("KPI Three"));
    }

    #[test]
    fn renders_unicode_multilingual_with_ttf_or_clean_fallback() {
        let html = "<!doctype html><html><head><meta charset=\"utf-8\"></head>\
                    <body><p>Éclair €120 £95 ¥500 — «qualité» Łódź Ω ✓ ± × ÷</p></body></html>";
        let art = must_render(html, &RenderOptions::default());
        assert!(art.bytes.starts_with(b"%PDF-1.7\n"));
        assert!(art.extracted_text.contains("Łódź"));
        assert!(art.extracted_text.contains("✓"));
        let reg = FontRegistry::system_default();
        if reg.has_ttf(FontKey {
            family: Family::Serif,
            bold: false,
            italic: false,
        }) {
            let lossy = String::from_utf8_lossy(&art.bytes);
            assert!(lossy.contains("/Subtype /Type0"));
            assert!(lossy.contains("/Subtype /CIDFontType2"));
            assert!(lossy.contains("/Encoding /Identity-H"));
            assert!(lossy.contains("/ToUnicode "));
            assert!(lossy.contains("/FontFile2 "));
            // Subsetting keeps a 1-line Unicode PDF far smaller than the raw ~400KB TTF.
            assert!(
                art.bytes.len() < 80_000,
                "expected subsetted PDF < 80 KB, got {} B",
                art.bytes.len()
            );
        }
    }

    #[test]
    fn emits_clickable_links_and_pdf_metadata() {
        let html = r#"<!doctype html><html><head>
            <title>Q4 Billing Statement</title>
            <meta name="author" content="Acme Billing Engine">
            <meta name="subject" content="Monthly SaaS Invoice">
            <meta name="keywords" content="invoice, b2b, pdf, rust">
        </head><body>
            <h1>Invoice Portal</h1>
            <p>Pay online at <a href="https://pay.example.com/inv/2026-001">Billing Portal</a> or email
               <a href="mailto:billing@example.com">billing@example.com</a>.</p>
            <p>Ignored unsafe link: <a href="javascript:alert(1)">no-op</a></p>
        </body></html>"#;

        let art = must_render(html, &RenderOptions::default());
        let art2 = must_render(html, &RenderOptions::default());
        assert_eq!(art.bytes, art2.bytes);

        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(lossy.contains("/Title (Q4 Billing Statement)"));
        assert!(lossy.contains("/Author (Acme Billing Engine)"));
        assert!(lossy.contains("/Subject (Monthly SaaS Invoice)"));
        assert!(lossy.contains("/Keywords (invoice, b2b, pdf, rust)"));
        assert!(lossy.contains("/Annots ["));
        assert!(lossy.contains("/Type /Annot /Subtype /Link"));
        assert!(lossy.contains("/S /URI /URI (https://pay.example.com/inv/2026-001)"));
        assert!(lossy.contains("/S /URI /URI (mailto:billing@example.com)"));
        assert!(!lossy.contains("javascript:alert"));

        let info = match inspect_pdf(&art.bytes) {
            Ok(i) => i,
            Err(e) => panic!("inspect failed: {e}"),
        };
        assert_eq!(info.link_count, 2);
        assert!(info.has_xref && info.has_eof);
    }

    #[test]
    fn embeds_xml_and_csv_file_attachments_pdf_a3_style() {
        let xml = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><rsm:CrossIndustryInvoice><ID>INV-2026-99</ID></rsm:CrossIndustryInvoice>";
        let csv = b"sku,qty,price\nA-100,2,45.00\n";
        let opts = RenderOptions {
            attachments: vec![
                Attachment {
                    filename: "factur-x.xml".to_string(),
                    mime_type: "application/xml".to_string(),
                    description: Some("Factur-X e-invoice XML payload".to_string()),
                    data: xml.to_vec(),
                    relationship: None,
                },
                Attachment {
                    filename: "lines.csv".to_string(),
                    mime_type: "text/csv".to_string(),
                    description: None,
                    data: csv.to_vec(),
                    relationship: None,
                },
            ],
            ..RenderOptions::default()
        };
        let html = "<!doctype html><html><body><h1>E-Invoice #INV-2026-99</h1></body></html>";
        let art = must_render(html, &opts);
        let art2 = must_render(html, &opts);
        assert_eq!(art.bytes, art2.bytes);

        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(lossy.contains("/Names "));
        assert!(lossy.contains("/EmbeddedFiles "));
        assert!(lossy.contains("/AF ["));
        assert!(lossy.contains("/Type /Filespec /F (factur-x.xml)"));
        assert!(lossy.contains("/Type /Filespec /F (lines.csv)"));
        assert!(lossy.contains("/Type /EmbeddedFile /Subtype /application#2Fxml"));
        assert!(lossy.contains("/Type /EmbeddedFile /Subtype /text#2Fcsv"));
        assert!(lossy.contains("/AFRelationship /Data"));

        let info = match inspect_pdf(&art.bytes) {
            Ok(i) => i,
            Err(e) => panic!("inspect failed: {e}"),
        };
        assert_eq!(info.attachment_count, 2);
        assert!(info.has_xref && info.has_eof);
    }

    #[test]
    fn loads_at_font_face_local_ttf_and_reuses_font_cache() {
        let candidates = [
            "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/truetype/liberation2/LiberationMono-Regular.ttf",
        ];
        let Some(ttf_path) = candidates.iter().find(|p| Path::new(p).is_file()) else {
            return;
        };
        let html = format!(
            "<!doctype html><html><head><style>\
             @font-face {{ font-family: 'BrandCustomFont'; src: url(\"{ttf_path}\"); font-weight: normal; }}\
             body {{ font-family: 'BrandCustomFont', sans-serif; font-size: 11pt; }}\
             </style></head><body><p>Custom @font-face rendering test — 100% pure Rust!</p></body></html>"
        );
        let cache = FontCache::new();
        let art1 = match render_html_to_pdf_with_cache(&html, &RenderOptions::default(), &cache) {
            Ok(a) => a,
            Err(e) => panic!("render 1 failed: {e}"),
        };
        let art2 = match render_html_to_pdf_with_cache(&html, &RenderOptions::default(), &cache) {
            Ok(a) => a,
            Err(e) => panic!("render 2 failed: {e}"),
        };
        assert_eq!(art1.bytes, art2.bytes);
        assert!(art1
            .extracted_text
            .contains("Custom @font-face rendering test"));
        let lossy = String::from_utf8_lossy(&art1.bytes);
        assert!(lossy.contains("/Subtype /Type0"));
        assert!(lossy.contains("Mono") || lossy.contains("BrandCustomFont"));
    }

    #[test]
    fn emits_pdf_a3b_with_xmp_icc_af_id_and_embedded_fonts() {
        let reg = FontRegistry::system_default();
        let key = FontKey {
            family: Family::Sans,
            bold: false,
            italic: false,
        };
        if !reg.has_ttf(key) {
            return;
        }
        let xml = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><CrossIndustryInvoice><ID>INV-PDFA3</ID></CrossIndustryInvoice>";
        let html = r#"<!doctype html><html><head><meta charset="utf-8">
            <title>PDF/A-3b Factur-X Invoice</title>
            <meta name="author" content="Acme EU SAS">
            <meta name="subject" content="EN 16931 Invoice">
            <meta name="keywords" content="pdfa3, factur-x">
            <style>@page { size: A4; margin: 16mm; } body { font-family: sans-serif; font-size: 10pt; }</style>
            </head><body><h1>Facture #INV-PDFA3</h1><p>Montant TTC : 1 200,00 €</p></body></html>"#;
        let opts = RenderOptions {
            pdfa3: true,
            attachments: vec![Attachment {
                filename: "factur-x.xml".to_string(),
                mime_type: "application/xml".to_string(),
                description: Some("Factur-X EN 16931 XML".to_string()),
                data: xml.to_vec(),
                relationship: Some("Alternative".to_string()),
            }],
            ..RenderOptions::default()
        };
        let art1 = must_render(html, &opts);
        let art2 = must_render(html, &opts);
        assert_eq!(
            art1.bytes, art2.bytes,
            "PDF/A-3b output must be deterministic"
        );

        let info = match inspect_pdf(&art1.bytes) {
            Ok(i) => i,
            Err(e) => panic!("inspect failed: {e}"),
        };
        assert!(info.has_xref && info.has_eof);
        assert!(info.has_xmp_metadata);
        assert!(info.has_output_intent);
        assert!(info.has_trailer_id);
        assert_eq!(info.unembedded_font_count, 0);
        assert_eq!(info.attachment_count, 1);

        let lossy = String::from_utf8_lossy(&art1.bytes);
        assert!(lossy.contains("/Type /Metadata /Subtype /XML"));
        assert!(lossy.contains("<pdfaid:part>3</pdfaid:part>"));
        assert!(lossy.contains("<pdfaid:conformance>B</pdfaid:conformance>"));
        assert!(lossy.contains("pdfaExtension:schemas"));
        assert!(lossy.contains("<fx:DocumentFileName>factur-x.xml</fx:DocumentFileName>"));
        assert!(lossy.contains("/OutputIntents"));
        assert!(lossy.contains("/S /GTS_PDFA1"));
        assert!(lossy.contains("/OutputConditionIdentifier (sRGB)"));
        assert!(lossy.contains("/MarkInfo << /Marked true >>"));
        assert!(lossy.contains("/AFRelationship /Alternative"));
        assert!(lossy.contains("/ID [<"));

        // Verify PDF/A-3b strictly rejects unembedded Type1 fonts when no TTF is loaded.
        let empty = FontRegistry::empty();
        let res = pdf::write_pdf_with_options(
            &[vec![Item::Text {
                x: 0.0,
                y: 12.0,
                font: key,
                size: 10.0,
                color: Color::BLACK,
                text: "No TTF".to_string(),
                letter_spacing: 0.0,
            }]],
            &[],
            &[],
            &empty,
            PageGeometry {
                width_pt: 595.28,
                height_pt: 841.89,
                margin_pt: [28.35; 4],
            },
            &PdfMetadata::default(),
            &[],
            true,
        );
        assert!(res.is_err());
    }

    #[test]
    fn renders_pass3_css_fixed_rowspan_gradients_shadows_transforms_opacity_clip_and_anchors() {
        let html = r##"<!doctype html><html><head><meta charset="utf-8"><style>
            @page { size: A4; margin: 16mm; }
            body { font-family: Helvetica, Arial, sans-serif; font-size: 10pt; margin: 0; }
            .fixed-hdr { position: fixed; top: 0; left: 0; right: 0; height: 18pt; background: #f1f5f9; }
            .banner {
                background: linear-gradient(135deg, #0f172a 0%, #2563eb 50%, #0ea5e9 100%);
                color: #fff; padding: 12pt; border-radius: 6pt;
                box-shadow: 0 3pt 8pt rgba(15, 23, 42, 0.16);
                margin-top: 24pt;
            }
            .watermark {
                position: fixed; top: 300pt; left: 80pt;
                opacity: 0.18; transform: rotate(-35deg) scale(1.1);
                font-size: 40pt; color: #dc2626;
            }
            .clipped { width: 160pt; height: 24pt; overflow: hidden; border-radius: 6pt; border: 1px solid #334155; }
            table { width: 100%; border-collapse: collapse; table-layout: fixed; margin-top: 10pt; }
            th, td { border: 1px solid #94a3b8; padding: 4pt 6pt; }
            .pb { page-break-before: always; padding-top: 24pt; }
        </style></head><body>
            <div class="fixed-hdr">RUNNING-FIXED-HDR</div>
            <div class="watermark">DRAFT</div>
            <div class="banner"><h1>Executive Summary</h1><p><a href="#sec-2">Jump to Section 2</a></p></div>
            <div class="clipped"><p style="width:320pt;">Wide clipped inner text</p></div>
            <table>
                <thead><tr><th rowspan="2">Group</th><th colspan="2">Values</th></tr><tr><th>H1</th><th>H2</th></tr></thead>
                <tbody>
                    <tr><td rowspan="2">Core</td><td>100</td><td>200</td></tr>
                    <tr><td>150</td><td>250</td></tr>
                </tbody>
            </table>
            <div class="pb" id="sec-2"><h2>Section 2 Target</h2><p>Page 2 content</p></div>
            <div class="pb"><h2>Section 3</h2><p>Page 3 content</p></div>
        </body></html>"##;

        let art = must_render(html, &RenderOptions::default());
        assert_eq!(art.page_count, 3);
        assert_eq!(art.extracted_text.matches("RUNNING-FIXED-HDR").count(), 3);
        assert_eq!(art.extracted_text.matches("DRAFT").count(), 3);

        let info = match inspect_pdf(&art.bytes) {
            Ok(i) => i,
            Err(e) => panic!("inspect failed: {e}"),
        };
        assert!(info.has_xref && info.has_eof);
        assert!(info.shading_count >= 1, "expected Type 2 axial shading");
        assert!(
            info.extgstate_count >= 2,
            "expected ExtGState for opacity & box-shadow"
        );
        assert!(
            info.internal_link_count >= 1,
            "expected internal /Dest anchor link"
        );

        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(lossy.contains("/ShadingType 2"));
        assert!(lossy.contains("/FunctionType 3"));
        assert!(lossy.contains("/Sh0 sh"));
        assert!(lossy.contains("/ca 0.18"));
        assert!(lossy.contains("cm"));
        assert!(lossy.contains("W n"));
        assert!(lossy.contains("/Dest ["));
    }

    #[test]
    fn ttf_gpos_or_kern_kerning_applies_to_classic_pairs() {
        let reg = FontRegistry::system_default();
        let key = FontKey {
            family: Family::Sans,
            bold: false,
            italic: false,
        };
        if let Some(tf) = reg.get(ttf::PdfFontRef::Primary(key)) {
            if let (Some(a), Some(v)) = (tf.glyph_id('A'), tf.glyph_id('V')) {
                let k = tf.kern_1000(a, v);
                assert!(
                    k < 0.0,
                    "expected negative kerning for 'AV' in {}, got {k}",
                    tf.postscript_name
                );
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn arbitrary_pass3_css_features_never_panic(
            angle in -720i32..720i32,
            opacity in -1.0f64..2.0f64,
            rot in -360i32..360i32,
            scale in -3.0f64..3.0f64,
            rowspan in 0usize..6usize,
            colspan in 0usize..5usize,
            blur in 0u32..30u32,
            anchor in "[a-zA-Z0-9_-]{1,16}",
        ) {
            let html = format!(
                "<!doctype html><html><head><style>\
                 .f {{ position: fixed; top: 0; left: 0; opacity: {opacity}; transform: rotate({rot}deg) scale({scale}); }}\
                 .g {{ background: linear-gradient({angle}deg, #112233, #445566 50%, #778899); box-shadow: 2pt 3pt {blur}pt rgba(0,0,0,0.2); overflow: hidden; border-radius: 6pt; }}\
                 table {{ width: 100%; table-layout: fixed; border-collapse: collapse; }}\
                 </style></head><body>\
                 <div class=\"f\">Fixed</div>\
                 <div class=\"g\"><a href=\"#{anchor}\">Link</a></div>\
                 <table><tr><td rowspan=\"{rowspan}\" colspan=\"{colspan}\">A</td><td>B</td></tr><tr><td>C</td></tr></table>\
                 <div id=\"{anchor}\">Target</div>\
                 </body></html>"
            );
            let art = must_render(&html, &RenderOptions::default());
            prop_assert!(art.bytes.starts_with(b"%PDF-1.7\n"));
            prop_assert!(art.page_count >= 1);
            let info = inspect_pdf(&art.bytes);
            prop_assert!(info.is_ok());
            if let Ok(info) = info {
                prop_assert!(info.has_xref && info.has_eof);
            }
        }

        #[test]
        fn arbitrary_links_metadata_and_attachments_never_panic(
            href in "[a-zA-Z0-9:/._?#=&%()\\\\-]{0,80}",
            meta_val in "[\\PC]{0,60}",
            fname in "[a-zA-Z0-9._-]{1,24}",
            mime in "[a-z]+/[a-z0-9.+\\-]{1,20}",
            payload in prop::collection::vec(any::<u8>(), 0..128),
        ) {
            let html = format!(
                "<!doctype html><html><head><title>{meta_val}</title>\
                 <meta name=\"author\" content=\"{meta_val}\">\
                 <meta name=\"subject\" content=\"{meta_val}\">\
                 <meta name=\"keywords\" content=\"{meta_val}\">\
                 <style>@font-face {{ font-family: 'X'; src: url(\"{fname}\"); }}</style>\
                 </head><body><a href=\"{href}\">Link</a></body></html>"
            );
            let opts = RenderOptions {
                attachments: vec![Attachment {
                    filename: fname,
                    mime_type: mime,
                    description: Some(meta_val),
                    data: payload,
                    relationship: None,
                }],
                ..RenderOptions::default()
            };
            let art = must_render(&html, &opts);
            prop_assert!(art.bytes.starts_with(b"%PDF-1.7\n"));
            let info = inspect_pdf(&art.bytes);
            prop_assert!(info.is_ok());
            if let Ok(info) = info {
                prop_assert!(info.has_xref && info.has_eof);
                prop_assert_eq!(info.attachment_count, 1);
            }
        }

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

        #[test]
        fn malformed_png_and_jpeg_data_uris_never_panic(
            mime in prop_oneof!["image/png", "image/jpeg", "image/jpg", "image/unknown"],
            payload in "[A-Za-z0-9+/= \\n!@#]{0,200}",
            fit in prop_oneof!["fill", "contain", "cover", "none", "scale-down", "bogus"]
        ) {
            let html = format!(
                "<img src=\"data:{mime};base64,{payload}\" style=\"width:100px;height:60px;object-fit:{fit}\">"
            );
            let art = must_render(&html, &RenderOptions::default());
            prop_assert!(art.bytes.starts_with(b"%PDF-1.7\n"));
            prop_assert!(art.page_count >= 1);
            let info = inspect_pdf(&art.bytes);
            prop_assert!(info.is_ok());
        }

        #[test]
        fn malformed_svg_paths_and_transforms_never_panic(
            vb in "[0-9 .\\-,a-z]{0,40}",
            tf in "[a-zA-Z0-9(),.\\- ]{0,60}",
            d in "[MLHVCSQTAZmlhvcsqtaz0-9.,\\- eE+]{0,160}"
        ) {
            let html = format!(
                "<svg width=\"200\" height=\"100\" viewBox=\"{vb}\"><g transform=\"{tf}\"><path d=\"{d}\" fill=\"#123456\" stroke=\"#000\"/></g></svg>"
            );
            let art = must_render(&html, &RenderOptions::default());
            prop_assert!(art.bytes.starts_with(b"%PDF-1.7\n"));
            prop_assert!(art.page_count >= 1);
            let info = inspect_pdf(&art.bytes);
            prop_assert!(info.is_ok());
        }

        #[test]
        fn arbitrary_grid_position_and_at_page_counters_never_panic(
            cols in "[0-9a-zA-Z(),.% \\-]{0,60}",
            gap in "[0-9.%a-z\\-]{0,16}",
            top in "[0-9.%a-z\\-]{0,16}",
            right in "[0-9.%a-z\\-]{0,16}",
            radius in "[0-9.%a-z\\-]{0,16}",
            page_content in "[a-zA-Z0-9 ()\"'/:\\-]{0,60}"
        ) {
            let html = format!(
                "<style>@page {{ size: A4; margin: 15mm; @bottom-right {{ content: {page_content}; }} }}\
                 .g {{ display: grid; grid-template-columns: {cols}; gap: {gap}; position: relative; border-radius: {radius}; }}\
                 .a {{ position: absolute; top: {top}; right: {right}; }}\
                 </style><div class=\"g\"><div>1</div><div>2</div><div class=\"a\">Badge</div></div>"
            );
            let art = must_render(&html, &RenderOptions::default());
            prop_assert!(art.bytes.starts_with(b"%PDF-1.7\n"));
            prop_assert!(art.page_count >= 1);
            let info = inspect_pdf(&art.bytes);
            prop_assert!(info.is_ok());
        }

        #[test]
        fn arbitrary_pass4_features_never_panic(
            col_count in 0u8..6u8,
            col_gap in "[0-9.a-z]{0,12}",
            bstyle in prop_oneof!["solid", "dashed", "dotted", "double", "none", "bogus"],
            ls in "[-0-9.]{0,6}(px|pt|em|)",
            ws in prop_oneof!["normal", "nowrap", "pre", "pre-wrap", "pre-line"],
            heading in "[a-zA-Z0-9 éàç€—]{0,40}",
            counter_expr in "[a-zA-Z0-9 ()\"'.,:-]{0,50}",
            bookmarks in any::<bool>()
        ) {
            let html = format!(
                "<style>\
                @media screen {{ .hide {{ display: block; }} }}\
                @media print {{ .hide {{ display: none; }} }}\
                body {{ counter-reset: sec; }}\
                h2 {{ counter-increment: sec; }}\
                h2::before {{ content: {counter_expr}; }}\
                .cols {{ column-count: {col_count}; column-gap: {col_gap}; column-rule: 1px {bstyle} #64748b; }}\
                .trunc {{ width: 90pt; white-space: {ws}; overflow: hidden; text-overflow: ellipsis; letter-spacing: {ls}; text-decoration: line-through underline; }}\
                .fl {{ display: flex; flex-direction: column; align-items: center; justify-content: space-between; height: 80pt; }}\
                </style>\
                <h1>{heading}</h1>\
                <div class=\"hide\">Hidden</div>\
                <div class=\"cols\"><h2>Section</h2><h3>Sub</h3><p class=\"trunc\">Long text {heading} 0123456789</p></div>\
                <div class=\"fl\"><div>A</div><div>B</div></div>"
            );
            let opts = RenderOptions {
                bookmarks,
                ..RenderOptions::default()
            };
            let art = must_render(&html, &opts);
            prop_assert!(art.bytes.starts_with(b"%PDF-1.7\n"));
            prop_assert!(art.page_count >= 1);
            let info = inspect_pdf(&art.bytes);
            prop_assert!(info.is_ok());
            if let Ok(info) = info {
                prop_assert!(info.has_xref && info.has_eof);
                if !bookmarks {
                    prop_assert!(!info.has_outlines);
                    prop_assert_eq!(info.outline_count, 0);
                }
            }
        }
    }

    #[test]
    fn emits_hierarchical_pdf_outlines_and_respects_bookmarks_toggle() {
        let html = r#"<!doctype html>
        <html><head><style>
            @page { size: A4; margin: 18mm; }
            body { font-family: Helvetica, Arial, sans-serif; font-size: 10pt; counter-reset: sec; }
            h2 { counter-reset: sub; counter-increment: sec; }
            h2::before { content: counter(sec) ". "; }
            h3 { counter-increment: sub; }
            h3::before { content: counter(sec) "." counter(sub) " "; }
            .pb { page-break-before: always; }
        </style></head><body>
            <h1>Technical Manual — Spécification</h1>
            <h2>Overview</h2>
            <p>Intro text.</p>
            <h3>Architecture</h3>
            <p>Details.</p>
            <h2 class="pb">Deployment</h2>
            <p>Page 2 text.</p>
            <h3>Verification</h3>
            <p>Checks.</p>
        </body></html>"#;

        let art = must_render(html, &RenderOptions::default());
        let Ok(info) = inspect_pdf(&art.bytes) else {
            panic!("valid PDF");
        };
        assert_eq!(info.page_count, 2);
        assert!(info.has_outlines, "expected /Type /Outlines in PDF");
        assert_eq!(
            info.outline_count, 5,
            "expected 1 h1 + 2 h2 + 2 h3 bookmarks"
        );
        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(lossy.contains("/Outlines "));
        assert!(lossy.contains("/PageMode /UseOutlines"));
        assert!(lossy.contains("/Type /Outlines"));
        assert!(lossy.contains("/Title (1. Overview)"));
        assert!(lossy.contains("/Title (1.1 Architecture)"));
        assert!(lossy.contains("/Title (2. Deployment)"));
        assert!(lossy.contains("/Title (2.1 Verification)"));
        // Non-ASCII h1 title is UTF-16BE encoded with BOM
        assert!(lossy.contains("/Title <FEFF"));

        // Toggling bookmarks off must omit /Outlines completely
        let no_bm = must_render(
            html,
            &RenderOptions {
                bookmarks: false,
                ..RenderOptions::default()
            },
        );
        let Ok(no_bm_info) = inspect_pdf(&no_bm.bytes) else {
            panic!("valid PDF");
        };
        assert!(!no_bm_info.has_outlines);
        assert_eq!(no_bm_info.outline_count, 0);
    }

    #[test]
    fn renders_pass4_media_borders_text_flex_multicolumn_counters_bgimage_and_separate_tables() {
        // 4x4 solid blue PNG data URI
        const PNG_1X1: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAFElEQVR4nGOUc1jPAANMDEgANwcANP0BFXoquZgAAAAASUVORK5CYII=";
        let html = format!(
            r#"<!doctype html>
        <html><head>
        <style media="screen">.screen-style-only {{ display: block; }}</style>
        <style>
            @page {{ size: A4; margin: 16mm; }}
            body {{ font-family: Helvetica, Arial, sans-serif; font-size: 10pt; counter-reset: clause; }}
            @media screen {{ .nav-bar {{ display: block; }} .print-banner {{ display: none; }} }}
            @media print {{ .nav-bar {{ display: none; }} .print-banner {{ display: block; }} }}
            .dashed-box {{ border: 1.5px dashed #334155; padding: 6pt; }}
            .dotted-box {{ border: 1px dotted #475569; padding: 6pt; }}
            .double-box {{ border: 4px double #0f172a; padding: 6pt; }}
            .strike {{ text-decoration: line-through; }}
            .tracked {{ text-transform: uppercase; letter-spacing: 2px; }}
            .trunc {{ width: 70pt; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }}
            .code {{ white-space: pre; font-family: monospace; }}
            .col-flex {{ display: flex; flex-direction: column; align-items: center; justify-content: space-between; height: 90pt; }}
            .wrap-flex {{ display: flex; flex-wrap: wrap; gap: 4pt; width: 120pt; }}
            .pill {{ width: 50pt; }}
            .cols {{ column-count: 2; column-gap: 16pt; column-rule: 1px dashed #94a3b8; }}
            .clause {{ counter-increment: clause; }}
            .clause::before {{ content: "Art. " counter(clause, upper-roman) " - "; font-weight: bold; }}
            .cert {{ background-image: url("{PNG_1X1}"); background-size: cover; background-position: center; height: 40pt; }}
            table.sep {{ border-collapse: separate; border-spacing: 6px; width: 100%; }}
            table.sep td {{ border: 1px solid #cbd5e1; border-radius: 4px; padding: 4pt; background: #f8fafc; }}
        </style></head><body>
            <div class="nav-bar">SCREEN_NAV_MUST_NOT_APPEAR</div>
            <div class="print-banner tracked">Print Edition Header</div>
            <div class="dashed-box">Dashed coupon border</div>
            <div class="dotted-box">Dotted divider border</div>
            <div class="double-box"><span class="strike">199.00 EUR</span> 149.00 EUR</div>
            <div class="trunc">SUPER-LONG-SKU-IDENTIFIER-THAT-MUST-ELLIPSIZE</div>
            <pre class="code">line1
    indented</pre>
            <div class="col-flex"><div>Top</div><div style="align-self: flex-end;">Bottom</div></div>
            <div class="wrap-flex"><div class="pill">A</div><div class="pill">B</div><div class="pill">C</div></div>
            <div class="cols">
                <p class="clause">First clause text flowing cleanly across two balanced columns.</p>
                <p class="clause">Second clause text with column rule separator between columns.</p>
            </div>
            <div class="cert">Certificate Badge</div>
            <table class="sep"><tr><td>Alpha</td><td>Beta</td></tr></table>
        </body></html>"#
        );

        let art = must_render(&html, &RenderOptions::default());
        let Ok(info) = inspect_pdf(&art.bytes) else {
            panic!("valid PDF");
        };
        assert!(info.has_xref && info.has_eof);
        assert!(art.extracted_text.contains("PRINT EDITION HEADER"));
        assert!(!art.extracted_text.contains("SCREEN_NAV_MUST_NOT_APPEAR"));
        assert!(art.extracted_text.contains("Art. I -"));
        assert!(art.extracted_text.contains("Art. II -"));
        assert!(
            art.extracted_text.contains('\u{2026}'),
            "expected ellipsis truncation in extracted text: {}",
            art.extracted_text
        );
        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(
            lossy.contains("[4 3] 0 d"),
            "expected dashed PDF operator [4 3] 0 d"
        );
        assert!(
            lossy.contains("[1 2] 0 d"),
            "expected dotted PDF operator [1 2] 0 d"
        );
        assert!(
            lossy.contains("Tc "),
            "expected PDF letter-spacing Tc operator"
        );
        assert!(
            lossy.contains("/Subtype /Image"),
            "expected embedded background-image XObject"
        );
    }

    #[test]
    fn selector_bomb_completes_under_100ms() {
        // Classic exponential-backtracking descendant selector bomb + deep `:not()` + extreme `nth-child`.
        let mut html = String::from("<!doctype html><html><head><style>");
        html.push_str(
            "div div div div div div div div div div div div div div div div div div div div .never { color: red; }\n",
        );
        html.push_str("div:nth-child(2147483647n-2147483648) { color: blue; }\n");
        let deep_not = format!(
            "{}div{} {{ color: green; }}\n",
            ":not(".repeat(40),
            ")".repeat(40)
        );
        html.push_str(&deep_not);
        html.push_str("</style></head><body>");
        for _ in 0..120 {
            html.push_str("<div>");
        }
        html.push_str("Selector Bomb Survived");
        for _ in 0..120 {
            html.push_str("</div>");
        }
        html.push_str("</body></html>");

        let t0 = std::time::Instant::now();
        let art = must_render(&html, &RenderOptions::default());
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(
            elapsed_ms < 100.0,
            "selector bomb took {elapsed_ms:.2}ms (expected < 100ms)"
        );
        assert!(art.extracted_text.contains("Selector Bomb Survived"));
    }

    #[test]
    fn general_sibling_20k_nodes_under_100ms() {
        let mut html = String::with_capacity(20_000 * 10 + 512);
        html.push_str(
            "<!doctype html><html><head><style>\
             .trigger ~ p { color: #123456; }\
             .missing ~ p { background: #ff0000; }\
             .missing ~ p::before { content: \"X\"; }\
             </style></head><body><div><span class=\"trigger\"></span>",
        );
        for _ in 0..20_000 {
            html.push_str("<p></p>");
        }
        html.push_str("</div></body></html>");

        let doc = dom::parse(&html);
        let sheet = css::parse_stylesheet(&doc.styles.join("\n"));
        let custom = BTreeMap::new();

        let t0 = std::time::Instant::now();
        let mut mc = css::MatchCache::new();
        let mut raw_matches = 0usize;
        for id in 0..doc.nodes.len() {
            for r in &sheet.rules {
                for s in &r.selectors {
                    if css::selector_matches_cached(&doc, id, s, &mut mc) {
                        raw_matches += 1;
                    }
                }
            }
        }
        let sel_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(raw_matches, 20_000);
        assert!(
            sel_ms < 100.0,
            "20k general-sibling selector pass took {sel_ms:.2}ms (expected < 100ms)"
        );
        let styles = style::compute_all_with_fonts(&doc, &sheet, &custom);
        let t2 = std::time::Instant::now();
        let pseudos = style::compute_pseudo_and_counters(&doc, &sheet, &styles, &custom);
        let pseudo_ms = t2.elapsed().as_secs_f64() * 1000.0;
        assert!(
            pseudo_ms < 100.0,
            "20k general-sibling pseudo pass took {pseudo_ms:.2}ms (expected < 100ms)"
        );
        assert!(pseudos.before.is_empty());
        let target_color = Color::rgb8(0x12, 0x34, 0x56);
        let matched_ps = (0..doc.nodes.len())
            .filter(|&id| {
                doc.element_name(id) == Some("p")
                    && styles.get(id).is_some_and(|s| s.color == target_color)
            })
            .count();
        assert_eq!(matched_ps, 20_000);
    }

    #[test]
    fn deep_2000_nested_divs_no_stack_overflow() {
        let mut html = String::with_capacity(2000 * 12 + 128);
        html.push_str("<!doctype html><html><body>");
        for _ in 0..2000 {
            html.push_str("<div>");
        }
        html.push_str("Deep Nesting Leaf");
        for _ in 0..2000 {
            html.push_str("</div>");
        }
        html.push_str("</body></html>");

        let art = must_render(&html, &RenderOptions::default());
        let Ok(info) = inspect_pdf(&art.bytes) else {
            panic!("valid PDF expected for 2000-deep divs");
        };
        assert!(info.has_xref && info.has_eof);
        assert!(info.page_count >= 1);
    }

    #[test]
    fn corrupt_png_and_jpeg_graceful_fallback() {
        let html = "<!doctype html><html><body>\
            <p>Before corrupt images</p>\
            <img src=\"data:image/png;base64,iVBORw0KGgoAAAANSUhEUg==\" width=\"40\" height=\"40\">\
            <img src=\"data:image/jpeg;base64,/9j/wAARCAADAAQDAxERAQIRAAER/9k=\" width=\"40\" height=\"40\">\
            <img src=\"data:image/jpeg;base64,/9j/2w==\" width=\"40\" height=\"40\">\
            <p>After corrupt images</p>\
            </body></html>";
        let art = must_render(html, &RenderOptions::default());
        let Ok(info) = inspect_pdf(&art.bytes) else {
            panic!("valid PDF expected");
        };
        assert!(info.has_xref && info.has_eof);
        assert!(art.extracted_text.contains("Before corrupt images"));
        assert!(art.extracted_text.contains("After corrupt images"));
        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(
            !lossy.contains("/DCTDecode"),
            "corrupt JPEG must not be embedded as /DCTDecode"
        );
        assert!(
            !lossy.contains("/Subtype /Image"),
            "corrupt PNG/JPEG must not be embedded as /XObject /Image"
        );
    }

    #[test]
    fn paginated_pos_rel_abs_offsets_and_multipage() {
        // 1. Multi-page `position: relative` container with `top` landing on page 2 and `bottom` on page 2.
        let mut items_html = String::new();
        for i in 1..=35 {
            items_html.push_str(&format!("<p style=\"margin:0 0 18pt 0;\">Row {i:02}</p>"));
        }
        let html = format!(
            "<!doctype html><html><head><style>\
             @page {{ size: A4; margin: 20mm; }}\
             body {{ margin: 0; font-family: sans-serif; font-size: 10pt; }}\
             .shifted {{ position: relative; top: 20pt; border: 1pt solid #000; background: #eee; padding: 8pt; }}\
             .shifted-badge {{ position: absolute; top: 4pt; right: 4pt; }}\
             .multi {{ position: relative; border: 1pt solid #333; padding: 8pt; }}\
             .top-p1 {{ position: absolute; top: 4pt; right: 4pt; }}\
             .mid-p2 {{ position: absolute; top: 800pt; right: 4pt; }}\
             .bot-p2 {{ position: absolute; bottom: 4pt; right: 4pt; }}\
             </style></head><body>\
             <div class=\"shifted\"><div class=\"shifted-badge\">SHIFTED_BADGE</div>Shifted Text</div>\
             <div class=\"multi\">\
               <div class=\"top-p1\">TOP_P1</div>\
               <div class=\"mid-p2\">MID_P2</div>\
               <div class=\"bot-p2\">BOT_P2</div>\
               {items_html}\
             </div>\
             </body></html>"
        );
        let doc = dom::parse(&html);
        let sheet = css::parse_stylesheet(&doc.styles.join("\n"));
        let custom = BTreeMap::new();
        let styles = style::compute_all_with_fonts(&doc, &sheet, &custom);
        let fonts = FontRegistry::default();
        let mut eng = LayoutEngine::new(&doc, &styles, &fonts, None);
        let page_h = 728.0;
        let slices = eng.layout_root_sized(480.0, page_h);
        let paged = eng.paginate(&slices, page_h);
        assert!(
            paged.pages.len() >= 2,
            "expected >= 2 pages, got {}",
            paged.pages.len()
        );
        let page_has = |pi: usize, needle: &str| -> Option<f64> {
            paged.pages.get(pi)?.iter().find_map(|it| match it {
                Item::Text { text, y, .. } if text.contains(needle) => Some(*y),
                _ => None,
            })
        };
        assert!(page_has(0, "TOP_P1").is_some(), "TOP_P1 must be on page 1");
        let mid_y = page_has(1, "MID_P2");
        assert!(
            mid_y.is_some_and(|y| y >= 0.0 && y < page_h),
            "MID_P2 (top: 800pt) must paginate onto page 2 within bounds, got {mid_y:?}"
        );
        let bot_y = page_has(1, "BOT_P2");
        assert!(
            bot_y.is_some_and(|y| y > 0.0 && y < page_h),
            "BOT_P2 (bottom: 4pt) must land on page 2, got {bot_y:?}"
        );
        // Check `shifted` background rect and `SHIFTED_BADGE` both include the +20pt relative offset.
        let shifted_badge_y = page_has(0, "SHIFTED_BADGE");
        assert!(
            shifted_badge_y.is_some_and(|y| y > 24.0),
            "SHIFTED_BADGE must include parent position:relative top:20pt offset, got {shifted_badge_y:?}"
        );
    }

    #[test]
    fn calc_nth_child_zebra_and_long_iban_break_word() {
        let html = "<!doctype html><html><head><style>\
            @page { size: A4; margin: 16mm; }\
            body { margin: 0; font-family: sans-serif; font-size: 10pt; }\
            .box { width: calc(100% - 40pt); margin-left: calc(20pt + 0px); }\
            .iban { width: 80pt; font-family: monospace; font-size: 9pt; overflow-wrap: break-word; }\
            tr:nth-child(even) { background: #e2e8f0; }\
            </style></head><body>\
            <div class=\"box\">\
              <div class=\"iban\">FR7630006000011234567890189EXTRA9999</div>\
              <table><tr><td>R1</td></tr><tr><td>R2</td></tr><tr><td>R3</td></tr><tr><td>R4</td></tr></table>\
            </div>\
            </body></html>";
        let doc = dom::parse(html);
        let sheet = css::parse_stylesheet(&doc.styles.join("\n"));
        let custom = BTreeMap::new();
        let styles = style::compute_all_with_fonts(&doc, &sheet, &custom);
        let fonts = FontRegistry::default();
        let mut eng = LayoutEngine::new(&doc, &styles, &fonts, None);
        let slices = eng.layout_root_sized(500.0, 750.0);
        let paged = eng.paginate(&slices, 750.0);
        let Some(p0) = paged.pages.first() else {
            panic!("expected page 0");
        };
        // The 36-char monospace IBAN inside an 80pt box must wrap onto >= 2 distinct lines.
        let mut iban_ys: Vec<f64> = Vec::new();
        let mut reconstructed = String::new();
        for it in p0 {
            if let Item::Text { text, y, x, .. } = it {
                if text.starts_with("FR76") || text.contains("1234") || text.contains("EXTRA") {
                    assert!(
                        *x >= 19.5 && *x <= 21.0,
                        "expected calc(20pt) left offset, got x={x}"
                    );
                    if !iban_ys.iter().any(|py| (py - y).abs() < 1.0) {
                        iban_ys.push(*y);
                    }
                    reconstructed.push_str(text);
                }
            }
        }
        assert!(
            iban_ys.len() >= 2,
            "expected long IBAN to wrap onto >= 2 lines with overflow-wrap: break-word, got {} lines ({reconstructed})",
            iban_ys.len()
        );
        // Verify :nth-child(even) zebra background matched 2 rows (R2, R4).
        let zebra = Color::rgb8(0xe2, 0xe8, 0xf0);
        let zebra_rows = (0..doc.nodes.len())
            .filter(|&id| {
                doc.element_name(id) == Some("tr")
                    && styles.get(id).is_some_and(|s| s.background == Some(zebra))
            })
            .count();
        assert_eq!(zebra_rows, 2);
    }

    #[test]
    fn obfuscated_javascript_uri_and_extreme_pdf_numbers_clamped() {
        let html = "<!doctype html><html><body>\
            <a href=\"jav&#9;ascript:alert(1)\">Bad1</a>\
            <a href=\" \tVBScript:msgbox(1)\">Bad2</a>\
            <a href=\"https://example.org/ok\">Good</a>\
            <svg width=\"40\" height=\"40\"><rect x=\"0\" y=\"0\" width=\"20\" height=\"20\" rx=\"1e308\" fill=\"#000\"/></svg>\
            <div style=\"transform: scale(1e300);\">Scaled</div>\
            </body></html>";
        let art = must_render(html, &RenderOptions::default());
        let Ok(info) = inspect_pdf(&art.bytes) else {
            panic!("valid PDF expected");
        };
        assert!(info.has_xref && info.has_eof);
        assert_eq!(
            info.link_count, 1,
            "only the https link should be emitted; obfuscated javascript:/vbscript: must be stripped"
        );
        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(
            !lossy.contains("00000000000000000000"),
            "extreme SVG/CSS numbers must be clamped in PDF stream"
        );
    }
}
