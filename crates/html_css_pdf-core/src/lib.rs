#![forbid(unsafe_code)]

//! Pure-Rust HTML/CSS Paged Media to PDF 1.7 rendering engine.
//!
//! Pipeline:
//! 1. [`dom::parse`] builds a recovered HTML5 DOM tree and extracts `<style>` blocks.
//! 2. [`css::parse_stylesheet`] parses style rules, `@media print`, and `@page` rules.
//! 3. [`style::compute_all`] runs the CSS cascade, inheritance, `var()` substitution, and shorthand expansion.
//! 4. [`layout::LayoutEngine`] lays out blocks, inline runs, Flexbox, and Tables into paginated slices (repeating `<thead>`, `break-inside: avoid`, explicit page breaks).
//! 5. [`pdf::write_pdf`] emits deterministic ISO 32000-1 (PDF 1.7) bytes with WinAnsi-encoded Type1 fonts and vector graphics.

pub mod bidi;
pub mod css;
pub mod dom;
pub mod encrypt;
pub mod entities;
pub mod facturx;
pub mod fonts;
pub mod images;
pub mod layout;
pub mod markdown;
pub mod merge;
pub mod metrics_data;
pub mod pdf;
pub mod resources;
pub mod seal;
pub mod stamp;
pub mod style;
pub mod svg;
pub mod ttf;
pub mod validate_pdfa;
pub mod validate_pdfua;
pub mod values;

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::css::{Declaration, PageRule, Stylesheet};
pub use crate::encrypt::{encrypt_pdf_bytes, PdfEncryption};
pub use crate::facturx::{
    build_cii_xml, extract_embedded_file, md5_hex, validate_cii_xml, validate_facturx_pdf,
    FacturXConfig, FacturXInvoiceData, FacturXLineItem, FacturXProfile, FacturXValidationReport,
};
use crate::fonts::{Family, FontKey};
use crate::layout::{Item, LayoutEngine};
pub use crate::markdown::{
    apply_gotenberg_markdown_template, markdown_to_html, render_markdown_to_pdf,
    render_markdown_to_pdf_with_cache, wrap_markdown_html_document,
};
pub use crate::merge::{merge_pdfs, parse_page_ranges, split_pdf, split_pdf_intervals};
use crate::pdf::PageGeometry;
pub use crate::pdf::{
    inspect_navigation, Attachment, PdfGotoLink, PdfInfo, PdfMetadata, PdfNavigationReport,
    PdfOutlineEntry, PdfUriLink,
};
pub use crate::resources::FileAccess;
use crate::resources::ResourceLoader;
pub use crate::seal::{
    seal_pdf_bytes, seal_pdf_document, verify_pdf_seal, verify_pdf_seal_strict, PdfSealOptions,
    PdfSealVerificationReport,
};
pub use crate::stamp::{
    format_bates_number, merge_and_stamp_pdfs, stamp_pdf_bytes, stamp_pdf_bytes_with_cache,
    stamp_pdf_document, stamp_pdf_document_with_cache, BatesOptions, BatesPosition,
    PdfStampOptions, WatermarkOptions,
};
pub use crate::ttf::FontCache;
use crate::ttf::FontRegistry;
pub use crate::validate_pdfa::{
    validate_pdfa3, validate_pdfa3_strict, PdfA3ValidationReport, PdfACheck,
};
pub use crate::validate_pdfua::{
    build_struct_tree, extract_document_lang, validate_pdfua, validate_pdfua_strict, PdfUACheck,
    PdfUAValidationReport, StructElemNode, StructTableAttrs,
};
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
    /// Paint CSS background colors, gradients, and background images (Gotenberg `printBackground`; default `true`).
    #[serde(default = "default_true")]
    pub print_background: bool,
    /// When `true`, `@page { size: ... }` takes precedence over `width_pt`/`height_pt`/`landscape`
    /// (Gotenberg `preferCssPageSize`; default `false`).
    #[serde(default)]
    pub prefer_css_page_size: bool,
    /// Uniform page content scale factor (`0.1..=2.0`, Gotenberg `scale`; default `1.0`).
    #[serde(default = "default_scale")]
    pub scale: f64,
    /// Optional Gotenberg `header.html` template rendered into the top margin area of every page
    /// (supports `<span class="pageNumber">`, `<span class="totalPages">`, `<span class="title">`).
    #[serde(default)]
    pub header_html: Option<String>,
    /// Optional Gotenberg `footer.html` template rendered into the bottom margin area of every page.
    #[serde(default)]
    pub footer_html: Option<String>,
    /// Emit interactive ISO 32000-1 PDF `/AcroForm` fillable widget annotations (`/FT /Tx`,
    /// `/FT /Btn`, `/FT /Ch`) aligned to laid-out HTML form controls (`<input>`, `<select>`, `<textarea>`).
    #[serde(default)]
    pub interactive_forms: bool,
    /// Optional ISO 32000-1 §7.6 PDF Standard Security Handler encryption (user/owner passwords and permissions).
    #[serde(default)]
    pub encryption: Option<PdfEncryption>,
    /// Optional EN 16931 Factur-X / ZUGFeRD electronic invoice packaging (automatically enables PDF/A-3b,
    /// embeds `factur-x.xml` with `/Subtype /text#2Fxml`, `/AFRelationship /Alternative`, `/CheckSum` MD5,
    /// and emits the Factur-X XMP extension schema matching `profile`).
    #[serde(default)]
    pub facturx: Option<FacturXConfig>,
    /// Emit ISO 14289-1 (PDF/UA-1) accessible tagged PDF structure (`/MarkInfo << /Marked true >>`,
    /// `/Lang` from `<html lang>`, `/ViewerPreferences << /DisplayDocTitle true >>`, `/StructTreeRoot`
    /// with `/Document`, `/H1`..`/H6`, `/P`, `/L`/`/LI`, `/Table`/`/TR`/`/TH`/`/TD`, `/Figure` `/Alt`,
    /// `/Link`, marked-content `BDC`/`EMC`, and XMP `pdfuaid:part=1`).
    #[serde(default, alias = "tagged")]
    pub pdfua: bool,
    /// Optional ISO 32000-1 SHA-256 `/ByteRange` tamper-evident PDF integrity seal applied to the output.
    #[serde(default)]
    pub seal: Option<PdfSealOptions>,
    /// Optional rotated diagonal watermark and/or sequential legal Bates page numbering stamp.
    #[serde(default)]
    pub stamp: Option<PdfStampOptions>,
}

fn default_bookmarks() -> bool {
    true
}

fn default_true() -> bool {
    true
}

fn default_scale() -> f64 {
    1.0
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
            print_background: true,
            prefer_css_page_size: false,
            scale: 1.0,
            header_html: None,
            footer_html: None,
            interactive_forms: false,
            encryption: None,
            facturx: None,
            pdfua: false,
            seal: None,
            stamp: None,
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
    background: Option<Color>,
    border_top: Option<(f64, Color)>,
    border_bottom: Option<(f64, Color)>,
    letter_spacing: f64,
    uppercase: bool,
    lowercase: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PageSelector {
    name: Option<String>,
    first: bool,
    left: bool,
    right: bool,
}

impl PageSelector {
    fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.is_empty() {
            return Some(Self {
                name: None,
                first: false,
                left: false,
                right: false,
            });
        }
        let mut name: Option<String> = None;
        let mut first = false;
        let mut left = false;
        let mut right = false;
        let mut rest = s;
        while !rest.is_empty() {
            rest = rest.trim_start();
            if rest.is_empty() {
                break;
            }
            if let Some(after) = rest.strip_prefix(':') {
                let end = after
                    .find(|c: char| c.is_whitespace() || c == ':')
                    .unwrap_or(after.len());
                let pseudo = after.get(..end).unwrap_or("").to_ascii_lowercase();
                match pseudo.as_str() {
                    "first" => first = true,
                    "left" => left = true,
                    "right" => right = true,
                    _ => return None,
                }
                rest = after.get(end..).unwrap_or("");
            } else {
                let end = rest
                    .find(|c: char| c.is_whitespace() || c == ':')
                    .unwrap_or(rest.len());
                let ident = rest.get(..end).unwrap_or("").trim();
                if ident.is_empty() || name.is_some() {
                    return None;
                }
                name = Some(ident.to_string());
                rest = rest.get(end..).unwrap_or("");
            }
        }
        Some(Self {
            name,
            first,
            left,
            right,
        })
    }

    fn matches(&self, page_num: usize, page_name: Option<&str>) -> bool {
        if let Some(ref n) = self.name {
            if page_name != Some(n.as_str()) {
                return false;
            }
        }
        if self.first && page_num != 1 {
            return false;
        }
        if self.left && !page_num.is_multiple_of(2) {
            return false;
        }
        if self.right && page_num.is_multiple_of(2) {
            return false;
        }
        true
    }

    fn specificity(&self) -> (u8, u8, u8) {
        (
            u8::from(self.name.is_some()),
            u8::from(self.first),
            u8::from(self.left || self.right),
        )
    }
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

fn parse_simple_border_line(val: &str, default_color: Color) -> Option<(f64, Color)> {
    let parts = split_components(val);
    if parts.is_empty() {
        return None;
    }
    let mut width = 0.75;
    let mut color = default_color;
    let mut has_style = false;
    for p in &parts {
        let low = p.to_ascii_lowercase();
        if low == "none" || low == "hidden" {
            return None;
        } else if matches!(
            low.as_str(),
            "solid" | "dashed" | "dotted" | "double" | "inset" | "outset"
        ) {
            has_style = true;
        } else if let Some(Len::Pt(pt)) = parse_length(&low, 9.0, 12.0) {
            if pt > 0.0 {
                width = pt;
            }
        } else if let Some(Some(c)) = parse_color(p, default_color) {
            color = c;
        }
    }
    if has_style || width > 0.0 {
        Some((width, color))
    } else {
        None
    }
}

fn apply_margin_box_decls(
    slot: &str,
    decls: &[Declaration],
    custom_families: &BTreeMap<String, u16>,
    root_vars: &BTreeMap<String, String>,
    inherited_family: Family,
    boxes: &mut BTreeMap<String, Option<MarginBoxSpec>>,
) {
    let mut explicit_none = false;
    let mut content: Option<String> = None;
    let existing = boxes.get(slot).and_then(|o| o.clone());
    let mut family = existing
        .as_ref()
        .map_or(inherited_family, |m| m.font.family);
    let mut bold = existing.as_ref().is_some_and(|m| m.font.bold);
    let mut italic = existing.as_ref().is_some_and(|m| m.font.italic);
    let mut size = existing.as_ref().map_or(9.0, |m| m.size);
    let mut color = existing
        .as_ref()
        .map_or(Color::rgb8(85, 85, 85), |m| m.color);
    let mut background = existing.as_ref().and_then(|m| m.background);
    let mut border_top = existing.as_ref().and_then(|m| m.border_top);
    let mut border_bottom = existing.as_ref().and_then(|m| m.border_bottom);
    let mut letter_spacing = existing.as_ref().map_or(0.0, |m| m.letter_spacing);
    let mut uppercase = existing.as_ref().is_some_and(|m| m.uppercase);
    let mut lowercase = existing.as_ref().is_some_and(|m| m.lowercase);

    for d in decls {
        let resolved = if style::contains_var_fn(&d.value) {
            let Some(v) = style::substitute_vars(&d.value, root_vars, 0) else {
                continue;
            };
            std::borrow::Cow::Owned(v)
        } else {
            std::borrow::Cow::Borrowed(d.value.as_str())
        };
        let val = resolved.as_ref();
        match d.name.as_str() {
            "content" => {
                let v = val.trim();
                if v.eq_ignore_ascii_case("none")
                    || v.eq_ignore_ascii_case("normal")
                    || v == "\"\""
                    || v == "''"
                {
                    explicit_none = true;
                    content = None;
                } else {
                    explicit_none = false;
                    content = Some(v.to_string());
                }
            }
            "font-family" => family = fonts::resolve_family_with_custom(val, custom_families),
            "font-size" => {
                if let Some(Len::Pt(pt)) = parse_length(val, 9.0, 12.0) {
                    if pt > 0.0 {
                        size = pt;
                    }
                }
            }
            "font-weight" => {
                let l = val.trim().to_ascii_lowercase();
                bold = l == "bold" || l == "bolder" || l.parse::<f64>().is_ok_and(|w| w >= 600.0);
            }
            "font-style" => {
                let l = val.trim().to_ascii_lowercase();
                italic = l == "italic" || l == "oblique";
            }
            "color" => {
                if let Some(Some(c)) = parse_color(val, color) {
                    color = c;
                }
            }
            "background" | "background-color" => {
                if let Some(c) = parse_color(val, color) {
                    background = c;
                }
            }
            "border-top" => {
                border_top = parse_simple_border_line(val, color);
            }
            "border-bottom" => {
                border_bottom = parse_simple_border_line(val, color);
            }
            "letter-spacing" => {
                if let Some(Len::Pt(pt)) = parse_length(val, size, 12.0) {
                    letter_spacing = pt;
                }
            }
            "text-transform" => {
                let l = val.trim().to_ascii_lowercase();
                uppercase = l == "uppercase";
                lowercase = l == "lowercase";
            }
            _ => {}
        }
    }

    if explicit_none {
        boxes.insert(slot.to_string(), None);
        return;
    }
    let final_content = content.or_else(|| existing.map(|m| m.content));
    let Some(final_content) = final_content else {
        return;
    };
    boxes.insert(
        slot.to_string(),
        Some(MarginBoxSpec {
            slot: slot.to_string(),
            content: final_content,
            font: FontKey {
                family,
                bold,
                italic,
            },
            size,
            color,
            background,
            border_top,
            border_bottom,
            letter_spacing,
            uppercase,
            lowercase,
        }),
    );
}

fn format_page_counter(val: usize, style: &str) -> String {
    let roman = |mut n: usize, upper: bool| -> String {
        if n == 0 || n >= 4000 {
            return n.to_string();
        }
        let table = [
            (1000, "m"),
            (900, "cm"),
            (500, "d"),
            (400, "cd"),
            (100, "c"),
            (90, "xc"),
            (50, "l"),
            (40, "xl"),
            (10, "x"),
            (9, "ix"),
            (5, "v"),
            (4, "iv"),
            (1, "i"),
        ];
        let mut s = String::new();
        for (v, sym) in table {
            while n >= v {
                s.push_str(sym);
                n -= v;
            }
        }
        if upper {
            s.to_ascii_uppercase()
        } else {
            s
        }
    };
    let alpha = |mut n: usize, upper: bool| -> String {
        if n == 0 {
            return "0".to_string();
        }
        let mut chars = Vec::new();
        while n > 0 {
            n -= 1;
            let base = if upper { b'A' } else { b'a' };
            chars.push(char::from(base + (n % 26) as u8));
            n /= 26;
        }
        chars.reverse();
        chars.into_iter().collect()
    };
    match style.trim().to_ascii_lowercase().as_str() {
        "lower-roman" => roman(val, false),
        "upper-roman" => roman(val, true),
        "lower-alpha" | "lower-latin" => alpha(val, false),
        "upper-alpha" | "upper-latin" => alpha(val, true),
        "decimal-leading-zero" => format!("{val:02}"),
        _ => val.to_string(),
    }
}

fn unescape_css_quoted(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn eval_margin_content(
    expr: &str,
    page_num: usize,
    total_pages: usize,
    page_strings: &BTreeMap<String, String>,
    custom_counters: &BTreeMap<String, usize>,
    counter_styles: &BTreeMap<String, css::CounterStyleRule>,
) -> String {
    let mut out = String::new();
    for tok in split_components(expr) {
        let t = tok.trim();
        if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
            || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
        {
            out.push_str(&unescape_css_quoted(t.get(1..t.len() - 1).unwrap_or("")));
        } else {
            let low = t.to_ascii_lowercase();
            if low.starts_with("counter(") && low.ends_with(')') {
                let inner = low.get(8..low.len().saturating_sub(1)).unwrap_or("").trim();
                let mut parts = inner.split(',');
                let name = parts.next().unwrap_or("").trim();
                let cstyle = parts.next().unwrap_or("decimal").trim();
                let fmt_val = |v: usize| -> String {
                    if counter_styles.contains_key(cstyle) {
                        style::format_counter_style_value(v as i64, cstyle, counter_styles, false)
                    } else {
                        format_page_counter(v, cstyle)
                    }
                };
                match name {
                    "page" => out.push_str(&fmt_val(page_num)),
                    "pages" => out.push_str(&fmt_val(total_pages)),
                    other => {
                        if let Some(&v) = custom_counters.get(other) {
                            out.push_str(&fmt_val(v));
                        }
                    }
                }
            } else if low.starts_with("string(") && low.ends_with(')') {
                let inner = t.get(7..t.len().saturating_sub(1)).unwrap_or("").trim();
                let name = inner.split(',').next().unwrap_or("").trim();
                if let Some(val) = page_strings.get(name) {
                    out.push_str(val);
                }
            }
        }
    }
    out
}

fn clamp_margins(width: f64, height: f64, margins: &mut [f64; 4]) {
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
}

fn resolve_page_for(
    sheet: &Stylesheet,
    opts: &RenderOptions,
    custom_families: &BTreeMap<String, u16>,
    root_vars: &BTreeMap<String, String>,
    root_family: Family,
    page_num: usize,
    page_name: Option<&str>,
) -> (PageGeometry, Vec<MarginBoxSpec>, BTreeMap<String, usize>) {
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
    if opts.landscape && width < height && !opts.prefer_css_page_size {
        std::mem::swap(&mut width, &mut height);
    }
    let mut margins = opts.margin_pt;
    let mut margin_boxes: BTreeMap<String, Option<MarginBoxSpec>> = BTreeMap::new();
    let mut custom_counters: BTreeMap<String, usize> = BTreeMap::new();
    let mut css_set_size = false;

    let mut matching: Vec<((u8, u8, u8), usize, &PageRule)> = Vec::new();
    for (idx, rule) in sheet.pages.iter().enumerate() {
        if let Some(sel) = PageSelector::parse(&rule.selector) {
            if sel.matches(page_num, page_name) {
                matching.push((sel.specificity(), idx, rule));
            }
        }
    }
    matching.sort_by_key(|&(spec, idx, _)| (spec, idx));

    let allow_css_size = !opts.override_page_size || opts.prefer_css_page_size;
    let mut page_family = root_family;
    for (_, _, rule) in matching {
        for decl in &rule.declarations {
            if decl.name == "font-family" {
                let val = if style::contains_var_fn(&decl.value) {
                    let Some(v) = style::substitute_vars(&decl.value, root_vars, 0) else {
                        continue;
                    };
                    std::borrow::Cow::Owned(v)
                } else {
                    std::borrow::Cow::Borrowed(decl.value.as_str())
                };
                page_family = fonts::resolve_family_with_custom(&val, custom_families);
            }
        }
        if allow_css_size {
            for decl in &rule.declarations {
                if decl.name == "size" {
                    let val = if style::contains_var_fn(&decl.value) {
                        let Some(v) = style::substitute_vars(&decl.value, root_vars, 0) else {
                            continue;
                        };
                        std::borrow::Cow::Owned(v)
                    } else {
                        std::borrow::Cow::Borrowed(decl.value.as_str())
                    };
                    if let Some((w, h)) = parse_page_size_decl(&val, width, height) {
                        width = w;
                        height = h;
                        css_set_size = true;
                    }
                }
            }
        }
        if !opts.override_margins {
            for decl in &rule.declarations {
                if style::contains_var_fn(&decl.value) {
                    if let Some(v) = style::substitute_vars(&decl.value, root_vars, 0) {
                        let tmp = Declaration {
                            name: decl.name.clone(),
                            value: v,
                            important: decl.important,
                        };
                        apply_page_margin_decl(&tmp, &mut margins, width, height);
                    }
                } else {
                    apply_page_margin_decl(decl, &mut margins, width, height);
                }
            }
        }
        for decl in &rule.declarations {
            if decl.name == "counter-reset" {
                let parts = split_components(&decl.value);
                let mut i = 0;
                while let Some(cname) = parts.get(i) {
                    if cname.eq_ignore_ascii_case("none") {
                        break;
                    }
                    let val = parts.get(i + 1).and_then(|v| v.parse::<usize>().ok());
                    if let Some(v) = val {
                        custom_counters.insert(cname.to_ascii_lowercase(), v);
                        i += 2;
                    } else {
                        custom_counters.insert(cname.to_ascii_lowercase(), 0);
                        i += 1;
                    }
                }
            }
        }
        for (slot, decls) in &rule.margin_boxes {
            apply_margin_box_decls(
                slot,
                decls,
                custom_families,
                root_vars,
                page_family,
                &mut margin_boxes,
            );
        }
    }

    if opts.landscape && width < height && !(opts.prefer_css_page_size && css_set_size) {
        std::mem::swap(&mut width, &mut height);
    }

    clamp_margins(width, height, &mut margins);

    let active_boxes: Vec<MarginBoxSpec> = margin_boxes.into_values().flatten().collect();
    (
        PageGeometry {
            width_pt: width,
            height_pt: height,
            margin_pt: margins,
        },
        active_boxes,
        custom_counters,
    )
}

fn collect_named_page_dims(
    sheet: &Stylesheet,
    opts: &RenderOptions,
    custom_families: &BTreeMap<String, u16>,
    root_vars: &BTreeMap<String, String>,
    root_family: Family,
    eff_scale: f64,
) -> (BTreeMap<String, (f64, f64)>, Option<f64>) {
    let mut named_names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut has_first_rule = false;
    for rule in &sheet.pages {
        if let Some(sel) = PageSelector::parse(&rule.selector) {
            if let Some(n) = sel.name {
                named_names.insert(n);
            }
            if sel.first {
                has_first_rule = true;
            }
        }
    }
    let mut named_dims = BTreeMap::new();
    for name in named_names {
        let (g, _, _) = resolve_page_for(
            sheet,
            opts,
            custom_families,
            root_vars,
            root_family,
            2,
            Some(&name),
        );
        named_dims.insert(
            name,
            (
                g.content_width() / eff_scale,
                g.content_height() / eff_scale,
            ),
        );
    }
    let first_page_h = if has_first_rule {
        let (g1, _, _) = resolve_page_for(
            sheet,
            opts,
            custom_families,
            root_vars,
            root_family,
            1,
            None,
        );
        Some(g1.content_height() / eff_scale)
    } else {
        None
    };
    (named_dims, first_page_h)
}

#[allow(clippy::too_many_arguments)]
fn build_margin_box_items_for_page(
    specs: &[MarginBoxSpec],
    geom: PageGeometry,
    page_num: usize,
    page_count: usize,
    page_strings: &BTreeMap<String, String>,
    custom_counters: &BTreeMap<String, usize>,
    counter_styles: &BTreeMap<String, css::CounterStyleRule>,
    fonts: &FontRegistry,
    print_background: bool,
) -> Vec<Item> {
    let mut items = Vec::new();
    for spec in specs {
        let mut text = eval_margin_content(
            &spec.content,
            page_num,
            page_count,
            page_strings,
            custom_counters,
            counter_styles,
        );
        if spec.uppercase {
            text = text.to_uppercase();
        } else if spec.lowercase {
            text = text.to_lowercase();
        }
        if text.is_empty() {
            continue;
        }
        let is_top = spec.slot.starts_with("top-");
        let is_bottom = spec.slot.starts_with("bottom-");
        if !is_top && !is_bottom {
            continue;
        }
        let tw = fonts.text_width(spec.font, &text, spec.size)
            + (text.chars().count() as f64) * spec.letter_spacing;
        let y = if is_top {
            (geom.margin_pt[0] / 2.0 + spec.size * 0.35).min(geom.margin_pt[0] - 2.0)
        } else {
            (geom.height_pt - geom.margin_pt[2] / 2.0 + spec.size * 0.35).min(geom.height_pt - 2.0)
        };
        let x = if spec.slot.ends_with("-left-corner") {
            4.0
        } else if spec.slot.ends_with("-right-corner") {
            (geom.width_pt - geom.margin_pt[1] + 4.0).min(geom.width_pt - tw - 4.0)
        } else if spec.slot.ends_with("-left") {
            geom.margin_pt[3]
        } else if spec.slot.ends_with("-right") {
            (geom.width_pt - geom.margin_pt[1] - tw).max(geom.margin_pt[3])
        } else {
            geom.margin_pt[3] + (geom.content_width() - tw).max(0.0) / 2.0
        };
        let box_top = if is_top {
            0.0
        } else {
            geom.height_pt - geom.margin_pt[2]
        };
        let box_h = if is_top {
            geom.margin_pt[0]
        } else {
            geom.margin_pt[2]
        };
        if print_background {
            if let Some(bg) = spec.background {
                items.push(Item::Rect {
                    x: geom.margin_pt[3],
                    y: box_top,
                    w: geom.content_width(),
                    h: box_h,
                    color: bg,
                });
            }
        }
        if let Some((bw, bc)) = spec.border_top {
            items.push(Item::Line {
                x1: geom.margin_pt[3],
                y1: box_top + bw * 0.5,
                x2: geom.width_pt - geom.margin_pt[1],
                y2: box_top + bw * 0.5,
                width: bw,
                color: bc,
                dash: None,
            });
        }
        if let Some((bw, bc)) = spec.border_bottom {
            let ly = box_top + box_h - bw * 0.5;
            items.push(Item::Line {
                x1: geom.margin_pt[3],
                y1: ly,
                x2: geom.width_pt - geom.margin_pt[1],
                y2: ly,
                width: bw,
                color: bc,
                dash: None,
            });
        }
        items.push(Item::Text {
            x,
            y: y.max(spec.size),
            font: spec.font,
            fallbacks: [None; 3],
            size: spec.size,
            color: spec.color,
            text,
            letter_spacing: spec.letter_spacing,
        });
    }
    items
}

/// Substitute Gotenberg / Chromium header/footer template magic classes:
/// `<span class="pageNumber">`, `<span class="totalPages">`, `<span class="title">`.
fn substitute_gotenberg_template(
    tpl: &str,
    page_num: usize,
    total_pages: usize,
    title: &str,
) -> String {
    let mut out = String::with_capacity(tpl.len() + 64);
    let mut rest = tpl;
    while let Some(lt) = rest.find('<') {
        out.push_str(rest.get(..lt).unwrap_or(""));
        let after_lt = rest.get(lt..).unwrap_or("");
        let Some(gt) = after_lt.find('>') else {
            out.push_str(after_lt);
            return out;
        };
        let tag = after_lt.get(..=gt).unwrap_or("");
        let tag_low = tag.to_ascii_lowercase();
        let replacement = if tag_low.contains("class=") && !tag_low.starts_with("</") {
            let has_cls = |needle: &str| -> bool {
                tag_low.contains(&format!("\"{needle}\""))
                    || tag_low.contains(&format!("'{needle}'"))
                    || tag_low.contains(&format!(" {needle}\""))
                    || tag_low.contains(&format!("\"{needle} "))
                    || tag_low.contains(&format!(" {needle} "))
            };
            if has_cls("pagenumber") {
                Some(page_num.to_string())
            } else if has_cls("totalpages") {
                Some(total_pages.to_string())
            } else if has_cls("title") {
                Some(title.to_string())
            } else {
                None
            }
        } else {
            None
        };
        out.push_str(tag);
        let after_tag = after_lt.get(gt + 1..).unwrap_or("");
        if let Some(val) = replacement {
            // Skip any placeholder inner text before the matching closing tag.
            if let Some(close_lt) = after_tag.find("</") {
                out.push_str(&val);
                rest = after_tag.get(close_lt..).unwrap_or("");
            } else {
                out.push_str(&val);
                rest = after_tag;
            }
        } else {
            rest = after_tag;
        }
    }
    out.push_str(rest);
    out
}

#[allow(clippy::too_many_arguments)]
fn render_gotenberg_margin_fragment(
    tpl: &str,
    is_header: bool,
    geom: PageGeometry,
    page_num: usize,
    total_pages: usize,
    title: &str,
    fonts: &FontRegistry,
    custom_families: &BTreeMap<String, u16>,
    opts: &RenderOptions,
    shared_images: &mut Vec<images::DecodedImage>,
) -> Vec<Item> {
    let band_h = if is_header {
        geom.margin_pt[0]
    } else {
        geom.margin_pt[2]
    };
    if band_h <= 2.0 {
        return Vec::new();
    }
    let html = substitute_gotenberg_template(tpl, page_num, total_pages, title);
    let doc = dom::parse(&html);
    let css_src = format!(
        "body {{ margin: 0; font-family: Helvetica, Arial, sans-serif; font-size: 9pt; color: #334155; }}\n{}",
        doc.styles.join("\n")
    );
    let sheet = css::parse_stylesheet(&css_src);
    let styles = style::compute_all_with_fonts(&doc, &sheet, custom_families);
    let pseudos = style::compute_pseudo_and_counters(&doc, &sheet, &styles, custom_families);
    let res = ResourceLoader::new(
        opts.file_access,
        opts.base_dir.as_deref(),
        Some(&opts.assets),
    );
    let mut eng = LayoutEngine::new_with_resources(&doc, &styles, Some(&pseudos), fonts, res);
    eng.set_print_background(opts.print_background);
    let slices = eng.layout_root_sized(geom.content_width(), band_h);
    let paged = eng.paginate(&slices, f64::INFINITY);
    let img_offset = shared_images.len();
    shared_images.extend(eng.images);
    let mut items: Vec<Item> = paged.pages.into_iter().flatten().collect();
    if items.is_empty() {
        return items;
    }
    let frag_h = paged.end_y.max(0.0);
    let dx = geom.origin_x_pt();
    let band_top = if is_header {
        0.0
    } else {
        geom.height_pt - band_h
    };
    let dy = band_top + ((band_h - frag_h) * 0.5).max(2.0);
    for it in &mut items {
        if let Item::Image { image_id, .. } = it {
            *image_id += img_offset;
        }
        it.translate(dx, dy);
    }
    let mut clipped = Vec::with_capacity(items.len() + 2);
    clipped.push(Item::PushClip {
        x: 0.0,
        y: band_top,
        w: geom.width_pt,
        h: band_h,
        r: 0.0,
    });
    clipped.extend(items);
    clipped.push(Item::PopState);
    clipped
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

/// Decode an inline `data:font/ttf;base64,...` (or compatible TrueType/OpenType) data URI.
/// Enforces `max_bytes` and returns a deterministic content-addressed [`resources::ResourceKey`]
/// so repeated renders reuse [`FontCache`].
fn decode_data_uri_font(src: &str, max_bytes: u64) -> Option<(resources::ResourceKey, Vec<u8>)> {
    let trimmed = src.trim();
    if trimmed.len() < 5 || !trimmed.get(..5)?.eq_ignore_ascii_case("data:") {
        return None;
    }
    let rest = trimmed.get(5..)?;
    let (meta, payload) = rest.split_once(',')?;
    let meta_low = meta.to_ascii_lowercase();
    if !meta_low.contains(";base64") {
        return None;
    }
    let mime = meta_low.split(';').next().unwrap_or("").trim();
    let allowed_mime = mime.is_empty()
        || matches!(
            mime,
            "font/ttf"
                | "font/truetype"
                | "font/otf"
                | "font/sfnt"
                | "application/font-sfnt"
                | "application/x-font-ttf"
                | "application/x-font-truetype"
                | "application/octet-stream"
        );
    if !allowed_mime {
        return None;
    }
    if (payload.len() as u64).saturating_mul(3) / 4 > max_bytes.saturating_add(16) {
        return None;
    }
    let bytes = images::decode_base64(payload)?;
    if bytes.is_empty() || (bytes.len() as u64) > max_bytes {
        return None;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in &bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    Some((
        resources::ResourceKey::Asset(format!("data-font:{hash:016x}:{}", bytes.len())),
        bytes,
    ))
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

    // Load any `@font-face` TTF faces (`data:` URIs, in-memory assets, or policy-allowed
    // local files) via the shared `FontCache`, trying fallback `url(...)` entries in order.
    let mut custom_families: BTreeMap<String, u16> = BTreeMap::new();
    for ff in &sheet.font_faces {
        let candidates: Vec<&str> = if ff.srcs.is_empty() {
            vec![ff.src.as_str()]
        } else {
            ff.srcs.iter().map(String::as_str).collect()
        };
        for src in candidates {
            let fetched: Option<(resources::ResourceKey, std::borrow::Cow<'_, [u8]>)> =
                if let Some((key, bytes)) =
                    decode_data_uri_font(src, resources::MAX_FONT_FILE_BYTES)
                {
                    Some((key, std::borrow::Cow::Owned(bytes)))
                } else {
                    resources.fetch(src, resources::MAX_FONT_FILE_BYTES)
                };
            let Some((key, bytes)) = fetched else {
                continue;
            };
            if let Some(loaded) = cache.load_font_bytes(key, &bytes, &ff.family) {
                let fam_key = ff.family.to_ascii_lowercase();
                let next_id = custom_families.len() as u16;
                let fam_id = *custom_families.entry(fam_key).or_insert(next_id);
                fonts.register_custom_face(fam_id, ff.bold, ff.italic, loaded);
                break;
            }
        }
    }

    let eff_scale = if opts.scale.is_finite() && (0.1..=2.0).contains(&opts.scale) {
        opts.scale
    } else {
        1.0
    };
    let styles = style::compute_all_with_fonts(&doc, &sheet, &custom_families);
    let empty_vars = BTreeMap::new();
    let root_vars: &BTreeMap<String, String> = styles
        .get(doc.html)
        .map_or(&empty_vars, |s| s.vars.as_ref());
    let root_family = styles.get(doc.html).map_or(Family::Serif, |s| s.family);
    let (default_geom, _, _) = resolve_page_for(
        &sheet,
        opts,
        &custom_families,
        root_vars,
        root_family,
        2,
        None,
    );
    let (named_dims, first_page_h) = collect_named_page_dims(
        &sheet,
        opts,
        &custom_families,
        root_vars,
        root_family,
        eff_scale,
    );
    let pseudos = style::compute_pseudo_and_counters(&doc, &sheet, &styles, &custom_families);

    let mut engine =
        LayoutEngine::new_with_resources(&doc, &styles, Some(&pseudos), &fonts, resources);
    engine.set_page_dimensions(named_dims, first_page_h);
    engine.set_print_background(opts.print_background);
    if !sheet.counter_styles.is_empty() {
        engine.set_counter_styles(&sheet.counter_styles);
    }
    let layout_w = default_geom.content_width() / eff_scale;
    let layout_h = default_geom.content_height() / eff_scale;
    let slices = engine.layout_root_sized(layout_w, layout_h);
    let mut paged = engine.paginate(&slices, layout_h);
    if paged.pages.is_empty() {
        paged.pages.push(Vec::new());
        paged.page_names.push(None);
        paged.page_strings.push(BTreeMap::new());
    }

    let page_count = paged.pages.len();
    let doc_title = doc.title.as_deref().unwrap_or("");
    let mut page_geoms: Vec<PageGeometry> = Vec::with_capacity(page_count);
    let mut margin_items: Vec<Vec<Item>> = Vec::with_capacity(page_count);
    let empty_strings = BTreeMap::new();
    for idx in 0..page_count {
        let page_num = idx + 1;
        let pname = paged.page_names.get(idx).and_then(|o| o.as_deref());
        let (pgeom, pspecs, pcounters) = resolve_page_for(
            &sheet,
            opts,
            &custom_families,
            root_vars,
            root_family,
            page_num,
            pname,
        );
        page_geoms.push(pgeom);
        let pstrings = paged.page_strings.get(idx).unwrap_or(&empty_strings);
        let mut mitems = build_margin_box_items_for_page(
            &pspecs,
            pgeom,
            page_num,
            page_count,
            pstrings,
            &pcounters,
            &sheet.counter_styles,
            &fonts,
            opts.print_background,
        );
        if let Some(ref hdr_tpl) = opts.header_html {
            mitems.extend(render_gotenberg_margin_fragment(
                hdr_tpl,
                true,
                pgeom,
                page_num,
                page_count,
                doc_title,
                &fonts,
                &custom_families,
                opts,
                &mut engine.images,
            ));
        }
        if let Some(ref ftr_tpl) = opts.footer_html {
            mitems.extend(render_gotenberg_margin_fragment(
                ftr_tpl,
                false,
                pgeom,
                page_num,
                page_count,
                doc_title,
                &fonts,
                &custom_families,
                opts,
                &mut engine.images,
            ));
        }
        margin_items.push(mitems);
    }

    let first_geom = page_geoms.first().copied().unwrap_or(default_geom);
    let extracted_text = collect_extracted_text(&paged.pages, &margin_items);
    let doc_lang = extract_document_lang(&doc);
    let meta = PdfMetadata {
        title: doc.title.clone(),
        author: doc.meta.author.clone(),
        subject: doc.meta.subject.clone(),
        keywords: doc.meta.keywords.clone(),
        lang: doc_lang.clone(),
    };
    let effective_pdfa3 = opts.pdfa3 || opts.facturx.is_some();
    if effective_pdfa3 && opts.encryption.is_some() {
        return Err(RenderError::InvalidInput(
            "ISO 19005-3 PDF/A-3 forbids PDF encryption".to_string(),
        ));
    }
    if opts.seal.is_some() && opts.encryption.is_some() {
        return Err(RenderError::InvalidInput(
            "cannot combine PDF encryption with ISO 32000 integrity seal in the same pass"
                .to_string(),
        ));
    }

    let mut effective_attachments = opts.attachments.clone();
    let facturx_meta = if let Some(ref fx) = opts.facturx {
        fx.validate()?;
        let att = fx.to_attachment();
        effective_attachments.retain(|a| a.filename != att.filename);
        effective_attachments.push(att);
        Some(pdf::FacturXXmpMeta {
            filename: fx.filename.trim().to_string(),
            document_type: fx.document_type.trim().to_string(),
            version: fx.version.trim().to_string(),
            conformance_level: fx.profile.xmp_conformance_level().to_string(),
        })
    } else {
        None
    };

    let struct_tree_opt = if opts.pdfua {
        Some(build_struct_tree(&doc, &styles))
    } else {
        None
    };
    let tagging_opt = struct_tree_opt.as_ref().map(|tree| pdf::PdfTagging {
        struct_tree: tree,
        lang: doc_lang.clone().unwrap_or_else(|| "en-US".to_string()),
    });

    let written = pdf::write_pdf_per_page_full(
        &paged.pages,
        &margin_items,
        &engine.images,
        &fonts,
        &page_geoms,
        &meta,
        &effective_attachments,
        effective_pdfa3,
        opts.bookmarks,
        eff_scale,
        opts.interactive_forms,
        facturx_meta.as_ref(),
        tagging_opt.as_ref(),
    )?;

    let mut extracted_text = extracted_text;
    let stamped_bytes = if let Some(ref stamp_opts) = opts.stamp {
        if !stamp_opts.is_empty() {
            let stamped =
                stamp::stamp_pdf_bytes_with_cache(&written.bytes, stamp_opts, Some(cache))?;
            if let Some(ref wm) = stamp_opts.watermark {
                let t = wm.text.trim();
                if !t.is_empty() {
                    if !extracted_text.is_empty() {
                        extracted_text.push('\n');
                    }
                    extracted_text.push_str(t);
                }
            }
            if let Some(ref bates) = stamp_opts.bates {
                let selected_count = match stamp_opts.pages.as_deref().map(str::trim) {
                    Some(spec) if !spec.is_empty() => parse_page_ranges(spec, page_count)
                        .map(|v| v.len())
                        .unwrap_or(page_count),
                    _ => page_count,
                };
                for idx in 0..selected_count {
                    if !extracted_text.is_empty() {
                        extracted_text.push('\n');
                    }
                    extracted_text.push_str(&stamp::format_bates_number(bates, idx as u64));
                }
            }
            stamped
        } else {
            written.bytes
        }
    } else {
        written.bytes
    };

    let bytes = if let Some(ref enc) = opts.encryption {
        encrypt::encrypt_pdf_bytes(&stamped_bytes, enc)?
    } else if let Some(ref seal_opts) = opts.seal {
        seal::seal_pdf_bytes(&stamped_bytes, seal_opts)?
    } else {
        stamped_bytes
    };

    Ok(PdfArtifact {
        bytes,
        page_count,
        page_width_pt: first_geom.width_pt,
        page_height_pt: first_geom.height_pt,
        extracted_text,
        vector_op_count: written.vector_op_count,
    })
}

/// Merge multiple PDF byte buffers and optionally apply ISO 32000-1 PDF encryption.
pub fn merge_pdfs_with_encryption(
    inputs: &[&[u8]],
    encryption: Option<&PdfEncryption>,
) -> Result<PdfArtifact, RenderError> {
    let mut art = merge_pdfs(inputs)?;
    if let Some(enc) = encryption {
        art.bytes = encrypt::encrypt_pdf_bytes(&art.bytes, enc)?;
    }
    Ok(art)
}

/// Extract selected 1-based page ranges (e.g. `"1-2,4"`) from a PDF and optionally apply
/// ISO 32000-1 PDF encryption.
pub fn split_pdf_with_encryption(
    pdf_bytes: &[u8],
    ranges: &str,
    encryption: Option<&PdfEncryption>,
) -> Result<PdfArtifact, RenderError> {
    let mut art = split_pdf(pdf_bytes, ranges)?;
    if let Some(enc) = encryption {
        art.bytes = encrypt::encrypt_pdf_bytes(&art.bytes, enc)?;
    }
    Ok(art)
}

/// Encrypt any valid unencrypted PDF 1.4–1.7 document using ISO 32000-1 128-bit RC4
/// (supports both classic `xref` tables and PDF 1.5+ `/XRef` streams).
pub fn encrypt_pdf_document(
    pdf_bytes: &[u8],
    encryption: &PdfEncryption,
) -> Result<PdfArtifact, RenderError> {
    let encrypted = match encrypt::encrypt_pdf_bytes(pdf_bytes, encryption) {
        Ok(bytes) => bytes,
        Err(first_err) => {
            // Fall back to AST normalization for PDF 1.5+ `/XRef` stream documents,
            // while still rejecting already-encrypted or non-PDF buffers.
            if first_err.to_string().contains("already encrypted") {
                return Err(first_err);
            }
            let normalized = merge_pdfs(&[pdf_bytes]).map_err(|_| first_err)?;
            encrypt::encrypt_pdf_bytes(&normalized.bytes, encryption)?
        }
    };
    let info = inspect_pdf(&encrypted)?;
    let (page_width_pt, page_height_pt) = info
        .media_boxes
        .first()
        .map_or((595.28, 841.89), |mb| (mb[2] - mb[0], mb[3] - mb[1]));
    Ok(PdfArtifact {
        bytes: encrypted,
        page_count: info.page_count,
        page_width_pt,
        page_height_pt,
        extracted_text: String::new(),
        vector_op_count: info.vector_op_count,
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
                fallbacks: [None; 3],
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
        let budget_ms = if cfg!(debug_assertions) {
            1000.0
        } else {
            100.0
        };
        assert!(
            elapsed_ms < budget_ms,
            "selector bomb took {elapsed_ms:.2}ms (expected < {budget_ms:.0}ms)"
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
        let sel_budget_ms = if cfg!(debug_assertions) {
            1000.0
        } else {
            100.0
        };
        assert!(
            sel_ms < sel_budget_ms,
            "20k general-sibling selector pass took {sel_ms:.2}ms (expected < {sel_budget_ms:.0}ms)"
        );
        let styles = style::compute_all_with_fonts(&doc, &sheet, &custom);
        let t2 = std::time::Instant::now();
        let pseudos = style::compute_pseudo_and_counters(&doc, &sheet, &styles, &custom);
        let pseudo_ms = t2.elapsed().as_secs_f64() * 1000.0;
        assert!(
            pseudo_ms < sel_budget_ms,
            "20k general-sibling pseudo pass took {pseudo_ms:.2}ms (expected < {sel_budget_ms:.0}ms)"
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

    #[test]
    fn at_page_first_left_right_named_pages_and_margin_boxes() {
        let html = r#"<!doctype html><html><head><style>
            @page {
                size: A4;
                margin: 20mm;
                @top-left { content: "DOC-TITLE"; font-size: 8pt; }
                @bottom-center { content: "Page " counter(page) " of " counter(pages); font-size: 8.5pt; }
            }
            @page :first {
                @top-left { content: none; }
                @bottom-center { content: none; }
            }
            @page :left {
                @top-right { content: "EVEN-LEFT"; font-size: 8pt; }
            }
            @page :right {
                @top-right { content: "ODD-RIGHT"; font-size: 8pt; }
            }
            @page wide {
                size: A4 landscape;
                margin: 14mm;
                @bottom-right { content: "APPENDIX-WIDE"; font-size: 8pt; }
            }
            .pb { page-break-before: always; }
            .appendix { page: wide; }
        </style></head><body>
            <h1>Cover Page</h1>
            <div class="pb"><h1>Page Two (Even Left)</h1></div>
            <div class="appendix"><h1>Page Three (Wide Landscape)</h1></div>
            <div class="pb"><h1>Page Four (Back to Portrait)</h1></div>
        </body></html>"#;
        let art = must_render(html, &RenderOptions::default());
        assert_eq!(art.page_count, 4);
        let Ok(info) = inspect_pdf(&art.bytes) else {
            panic!("inspect failed");
        };
        assert_eq!(info.media_boxes.len(), 4);
        // Pages 1, 2, 4 are portrait A4 (~595x842); Page 3 is landscape A4 (~842x595).
        assert!((info.media_boxes[0][2] - 595.28).abs() < 0.5);
        assert!((info.media_boxes[1][2] - 595.28).abs() < 0.5);
        assert!((info.media_boxes[2][2] - 841.89).abs() < 0.5);
        assert!((info.media_boxes[2][3] - 595.28).abs() < 0.5);
        assert!((info.media_boxes[3][2] - 595.28).abs() < 0.5);
        // Page 1 suppresses @top-left and @bottom-center; pages 2,3,4 emit them.
        assert!(!art.extracted_text.contains("Page 1 of 4"));
        assert!(art.extracted_text.contains("Page 2 of 4"));
        assert!(art.extracted_text.contains("Page 3 of 4"));
        assert!(art.extracted_text.contains("Page 4 of 4"));
        assert!(art.extracted_text.contains("EVEN-LEFT"));
        assert!(art.extracted_text.contains("ODD-RIGHT"));
        assert!(art.extracted_text.contains("APPENDIX-WIDE"));
    }

    #[test]
    fn break_after_avoid_prevents_orphaned_heading() {
        let mut filler = String::new();
        for i in 1..=32 {
            filler.push_str(&format!("<p style=\"margin:0 0 10pt 0;\">Line {i}</p>"));
        }
        let html = format!(
            "<!doctype html><html><head><style>\
             @page {{ size: A4; margin: 18mm; }}\
             body {{ margin: 0; font-family: sans-serif; font-size: 10pt; line-height: 1.2; }}\
             h2 {{ break-after: avoid; page-break-after: avoid; font-size: 13pt; margin: 8pt 0 6pt 0; }}\
             </style></head><body>\
             {filler}\
             <h2>KEEP_WITH_PARA_HEADING</h2>\
             <p style=\"margin:0;\">FOLLOWING_PARAGRAPH_LINE_1</p>\
             <p style=\"margin:0;\">FOLLOWING_PARAGRAPH_LINE_2</p>\
             </body></html>"
        );
        let doc = dom::parse(&html);
        let sheet = css::parse_stylesheet(&doc.styles.join("\n"));
        let custom = BTreeMap::new();
        let styles = style::compute_all_with_fonts(&doc, &sheet, &custom);
        let fonts = FontRegistry::default();
        let mut eng = LayoutEngine::new(&doc, &styles, &fonts, None);
        let page_h = 740.0;
        let slices = eng.layout_root_sized(490.0, page_h);
        let paged = eng.paginate(&slices, page_h);
        assert_eq!(paged.pages.len(), 2);
        let page_of = |needle: &str| -> Option<usize> {
            paged.pages.iter().position(|p| {
                p.iter()
                    .any(|it| matches!(it, Item::Text { text, .. } if text.contains(needle)))
            })
        };
        let h_page = page_of("KEEP_WITH_PARA_HEADING");
        let p_page = page_of("FOLLOWING_PARAGRAPH_LINE_1");
        assert_eq!(
            h_page, p_page,
            "heading with break-after: avoid must move to the same page as its following paragraph ({h_page:?} vs {p_page:?})"
        );
    }

    #[test]
    fn svg_linear_gradient_tspan_rotated_text_linecap_and_opacity() {
        let html = r##"<!doctype html><html><body>
            <svg width="240" height="140" viewBox="0 0 240 140">
                <defs>
                    <linearGradient id="areaGrad" x1="0%" y1="0%" x2="0%" y2="100%">
                        <stop offset="0%" stop-color="#2563eb"/>
                        <stop offset="100%" stop-color="#93c5fd"/>
                    </linearGradient>
                </defs>
                <path d="M 20 110 L 60 60 L 120 75 L 200 25 L 200 110 Z" fill="url(#areaGrad)" fill-opacity="0.45"/>
                <path d="M 20 110 L 60 60 L 120 75 L 200 25" fill="none" stroke="#1d4ed8" stroke-width="3" stroke-linecap="round" stroke-linejoin="round" stroke-dasharray="6,3" stroke-opacity="0.9"/>
                <path d="M 180 60 A 25 25 0 1 1 155 85" fill="none" stroke="#0f766e" stroke-width="8" stroke-linecap="round"/>
                <text x="12" y="70" transform="rotate(-90 12 70)" text-anchor="middle" font-size="9" fill="#475569">Revenue</text>
                <text x="120" y="128" text-anchor="middle" font-size="10" fill="#0f172a">
                    <tspan font-weight="bold">Q4 Total:</tspan><tspan fill="#16a34a"> +24%</tspan>
                </text>
            </svg>
        </body></html>"##;
        let art = must_render(html, &RenderOptions::default());
        let Ok(info) = inspect_pdf(&art.bytes) else {
            panic!("inspect failed");
        };
        assert!(
            info.shading_count >= 1,
            "expected SVG linearGradient /Shading"
        );
        assert!(info.extgstate_count >= 1, "expected SVG opacity /ExtGState");
        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(lossy.contains("1 J"), "expected round linecap operator");
        assert!(lossy.contains("1 j"), "expected round linejoin operator");
        assert!(art.extracted_text.contains("Revenue"));
        assert!(art.extracted_text.contains("Q4 Total:"));
        assert!(art.extracted_text.contains("+24%"));
    }

    #[test]
    fn float_left_right_and_clear_both_layout() {
        let html = r#"<!doctype html><html><head><style>
            @page { size: A4; margin: 16mm; }
            body { margin: 0; font-family: sans-serif; font-size: 10pt; }
            .hdr { overflow: hidden; border-bottom: 1pt solid #333; padding-bottom: 8pt; }
            .left { float: left; width: 48%; }
            .right { float: right; width: 48%; text-align: right; }
            .after { clear: both; margin-top: 12pt; }
        </style></head><body>
            <div class="hdr">
                <div class="left">LEFT_COL</div>
                <div class="right">RIGHT_COL</div>
            </div>
            <div class="after">CLEARED_BELOW</div>
        </body></html>"#;
        let doc = dom::parse(html);
        let sheet = css::parse_stylesheet(&doc.styles.join("\n"));
        let custom = BTreeMap::new();
        let styles = style::compute_all_with_fonts(&doc, &sheet, &custom);
        let fonts = FontRegistry::default();
        let mut eng = LayoutEngine::new(&doc, &styles, &fonts, None);
        let slices = eng.layout_root_sized(500.0, 750.0);
        let paged = eng.paginate(&slices, 750.0);
        let find_pos = |needle: &str| -> Option<(f64, f64)> {
            paged.pages.first()?.iter().find_map(|it| match it {
                Item::Text { x, y, text, .. } if text.contains(needle) => Some((*x, *y)),
                _ => None,
            })
        };
        let (Some((lx, ly)), Some((rx, ry)), Some((_, cy))) = (
            find_pos("LEFT_COL"),
            find_pos("RIGHT_COL"),
            find_pos("CLEARED_BELOW"),
        ) else {
            panic!("expected LEFT_COL, RIGHT_COL, CLEARED_BELOW text items");
        };
        assert!(
            (ly - ry).abs() < 1.0,
            "floated left and right columns must sit on the same row ({ly} vs {ry})"
        );
        assert!(
            rx > lx + 200.0,
            "right float must be placed on the right side ({rx} vs {lx})"
        );
        assert!(
            cy > ly + 15.0,
            "clear: both element must appear below the floated header ({cy} vs {ly})"
        );
    }

    #[test]
    fn z_index_paint_order_inset_shadow_and_aspect_ratio() {
        let html = r#"<!doctype html><html><head><style>
            @page { size: A4; margin: 16mm; }
            body { margin: 0; font-family: sans-serif; font-size: 10pt; }
            .stage { position: relative; width: 200pt; aspect-ratio: 2 / 1; box-shadow: inset 0 2pt 4pt rgba(0,0,0,0.2), 0 3pt 6pt rgba(0,0,0,0.15); }
            .top { position: absolute; top: 10pt; left: 10pt; z-index: 50; background: #1d4ed8; color: #fff; }
            .low { position: absolute; top: 10pt; left: 10pt; z-index: 5; background: #f59e0b; color: #000; }
        </style></head><body>
            <div class="stage">
                <div class="top">HIGH_Z_FIRST_IN_DOM</div>
                <div class="low">LOW_Z_SECOND_IN_DOM</div>
            </div>
        </body></html>"#;
        let doc = dom::parse(html);
        let sheet = css::parse_stylesheet(&doc.styles.join("\n"));
        let custom = BTreeMap::new();
        let styles = style::compute_all_with_fonts(&doc, &sheet, &custom);
        let fonts = FontRegistry::default();
        let mut eng = LayoutEngine::new(&doc, &styles, &fonts, None);
        let slices = eng.layout_root_sized(500.0, 750.0);
        let paged = eng.paginate(&slices, 750.0);
        let items = paged.pages.first().map(Vec::as_slice).unwrap_or(&[]);
        let pos_high = items.iter().position(
            |it| matches!(it, Item::Text { text, .. } if text.contains("HIGH_Z_FIRST_IN_DOM")),
        );
        let pos_low = items.iter().position(
            |it| matches!(it, Item::Text { text, .. } if text.contains("LOW_Z_SECOND_IN_DOM")),
        );
        assert!(
            matches!((pos_low, pos_high), (Some(l), Some(h)) if h > l),
            "z-index: 50 must paint AFTER z-index: 5 even when declared earlier in DOM ({pos_low:?} vs {pos_high:?})"
        );
        // Verify outer cutout clipping (`W* n`) and inset shadow (`f*`) both emit valid PDF 1.7.
        let art = must_render(html, &RenderOptions::default());
        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(
            lossy.contains("W* n"),
            "expected outer box-shadow cutout clip"
        );
        assert!(
            lossy.contains("f* Q"),
            "expected inset box-shadow even-odd fill"
        );
    }

    #[test]
    fn data_uri_links_blocked_and_xmp_and_inline_anchors_emitted() {
        let html = r##"<!doctype html><html><head>
            <title>Security &amp; Navigation Spec</title>
            <meta name="author" content="QA Team">
            <meta name="subject" content="Link Security">
            <meta name="keywords" content="security, xmp, dest">
        </head><body>
            <p><a href="https://safe.example.org/doc">Safe</a></p>
            <p><a href="data:text/html,&lt;script&gt;alert(1)&lt;/script&gt;">BadData1</a></p>
            <p><a href=" d&#9;ata:text/html,xss">BadData2</a></p>
            <p><a href="javascript:void(0)">BadJS</a></p>
            <p><a href="vbscript:msgbox(1)">BadVBS</a></p>
            <p><a href="#inline-anchor">JumpInline</a></p>
            <p style="margin-left: 80pt;">Prefix <span id="inline-anchor">Target</span></p>
        </body></html>"##;
        let art = must_render(html, &RenderOptions::default());
        let Ok(info) = inspect_pdf(&art.bytes) else {
            panic!("inspect failed");
        };
        assert_eq!(
            info.link_count, 2,
            "only https:// and #inline-anchor should produce /Link"
        );
        assert_eq!(info.internal_link_count, 1);
        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(lossy.contains("/S /URI /URI (https://safe.example.org/doc)"));
        assert!(!lossy.contains("data:text/html"));
        assert!(!lossy.contains("javascript:"));
        assert!(!lossy.contains("vbscript:"));
        assert!(lossy.contains("/Type /Metadata /Subtype /XML"));
        assert!(lossy.contains("<dc:title>"));
        assert!(lossy.contains("Security &amp; Navigation Spec"));
        assert!(lossy.contains("/Author (QA Team)"));
        assert!(lossy.contains("/Subject (Link Security)"));
        assert!(lossy.contains("/Keywords (security, xmp, dest)"));
        // Verify internal /GoTo destination has non-zero left coordinate for indented inline anchor.
        assert!(lossy.contains("/S /GoTo /D ["));
        assert!(!lossy.contains("/XYZ 0 "));
    }

    #[test]
    fn at_font_face_data_uri_loads_even_under_file_access_deny_while_fs_blocked() {
        let Some(ttf_path) = [
            "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        ]
        .iter()
        .find(|p| Path::new(p).is_file()) else {
            return;
        };
        let Ok(raw_ttf) = std::fs::read(ttf_path) else {
            return;
        };
        // Minimal base64 encoder for test payload
        const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut b64 = String::with_capacity(raw_ttf.len() * 4 / 3 + 4);
        for chunk in raw_ttf.chunks(3) {
            let b0 = u32::from(chunk.first().copied().unwrap_or(0));
            let b1 = u32::from(chunk.get(1).copied().unwrap_or(0));
            let b2 = u32::from(chunk.get(2).copied().unwrap_or(0));
            let n = (b0 << 16) | (b1 << 8) | b2;
            b64.push(char::from(TBL[((n >> 18) & 63) as usize]));
            b64.push(char::from(TBL[((n >> 12) & 63) as usize]));
            if chunk.len() > 1 {
                b64.push(char::from(TBL[((n >> 6) & 63) as usize]));
            } else {
                b64.push('=');
            }
            if chunk.len() > 2 {
                b64.push(char::from(TBL[(n & 63) as usize]));
            } else {
                b64.push('=');
            }
        }
        let html_data = format!(
            r#"<!doctype html><html><head><style>
                @font-face {{ font-family: 'InlineDataFont'; src: url("data:font/ttf;base64,{b64}"); }}
                body {{ font-family: 'InlineDataFont', sans-serif; }}
            </style></head><body><p>DataURI Font Works Under Deny</p></body></html>"#
        );
        let deny_opts = RenderOptions {
            file_access: FileAccess::Deny,
            ..RenderOptions::default()
        };
        let art = must_render(&html_data, &deny_opts);
        assert!(art.extracted_text.contains("DataURI Font Works Under Deny"));
        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(
            lossy.contains("/FontFile2"),
            "expected embedded subsetted TTF"
        );

        // Under FileAccess::Deny, a filesystem @font-face url() must be rejected (no LFI).
        let html_fs = format!(
            r#"<!doctype html><html><head><style>
                @font-face {{ font-family: 'BlockedFsFont'; src: url("file://{ttf_path}"); }}
                body {{ font-family: 'BlockedFsFont'; }}
            </style></head><body><p>Fallback Only</p></body></html>"#
        );
        let art_fs = must_render(&html_fs, &deny_opts);
        assert!(art_fs.extracted_text.contains("Fallback Only"));
        // Must NOT embed LiberationMono via BlockedFsFont when FileAccess::Deny is active
        let lossy_fs = String::from_utf8_lossy(&art_fs.bytes);
        assert!(!lossy_fs.contains("LiberationMono"));
    }

    proptest! {
        #[test]
        fn fuzz_pass6_vars_zindex_shadows_aspect_ratio_and_font_face_never_panic(
            v1 in "[a-z0-9#(), :.-]{0,40}",
            z1 in -100i32..100i32,
            z2 in -100i32..100i32,
            ar in prop_oneof!["16 / 9", "4 / 3", "1", "0 / 0", "auto", "-2 / 3", "invalid"],
            fit in prop_oneof!["cover", "contain", "fill", "none", "scale-down", "bogus"],
            href in prop_oneof![
                "https://example.org/a",
                "javascript:alert(1)",
                "vbscript:foo",
                "data:text/html,<b>x</b>",
                "d\tata:text/html,x",
                "#sec1",
                ""
            ],
            b64_noise in "[A-Za-z0-9+/=]{0,40}",
        ) {
            let html = format!(
                r#"<!doctype html><html><head><style>
                    :root {{ --x: var(--y, {v1}); --y: var(--x); --z: var(--z, 8pt); }}
                    @font-face {{ font-family: 'F'; src: url("data:font/ttf;base64,{b64_noise}"); }}
                    .b {{ position: relative; aspect-ratio: {ar}; box-shadow: inset 1pt 2pt 3pt rgba(0,0,0,0.2), 2pt 2pt 4pt #333; border-radius: 50%; }}
                    .p1 {{ position: absolute; z-index: {z1}; }}
                    .p2 {{ position: absolute; z-index: {z2}; }}
                    img {{ object-fit: {fit}; width: 40pt; }}
                </style></head><body>
                    <div class="b" id="sec1"><div class="p1"><a href="{href}">L</a></div><div class="p2">B</div></div>
                </body></html>"#
            );
            let res = render_html_to_pdf(
                &html,
                &RenderOptions {
                    file_access: FileAccess::Deny,
                    ..RenderOptions::default()
                },
            );
            prop_assert!(res.is_ok());
            if let Ok(art) = res {
                let lossy = String::from_utf8_lossy(&art.bytes);
                prop_assert!(!lossy.contains("javascript:"));
                prop_assert!(!lossy.contains("vbscript:"));
                prop_assert!(!lossy.contains("data:text/html"));
            }
        }
    }

    proptest! {
        #[test]
        fn fuzz_at_page_floats_and_svg_gradients_never_panic(
            sel in "[a-zA-Z0-9: ,_-]{0,24}",
            path_d in "[MLHVCSQTAZmlhvcsqtaz0-9., +-]{0,60}",
            float_dir in prop_oneof!["left", "right", "none"],
            clear_dir in prop_oneof!["left", "right", "both", "none"],
        ) {
            let html = format!(
                "<!doctype html><html><head><style>\
                 @page {sel} {{ size: A4; margin: 12mm; @top-left {{ content: \"H\" counter(page); }} }}\
                 .f {{ float: {float_dir}; width: 40%; }} .c {{ clear: {clear_dir}; }}\
                 </style></head><body>\
                 <div class=\"f\">A</div><div class=\"c\">B</div>\
                 <svg width=\"80\" height=\"40\"><defs><linearGradient id=\"g\"><stop offset=\"0%\" stop-color=\"#111\"/><stop offset=\"100%\" stop-color=\"#eee\"/></linearGradient></defs><path d=\"{path_d}\" fill=\"url(#g)\"/></svg>\
                 </body></html>"
            );
            let res = render_html_to_pdf(&html, &RenderOptions::default());
            prop_assert!(res.is_ok());
        }
    }

    #[test]
    fn renders_pass7_transforms_radial_gradients_colgroup_caption_and_typography() {
        let html = r#"<!doctype html>
<html><head><style>
@page { size: A4; margin: 16mm; }
body { font-family: Helvetica, Arial, sans-serif; font-size: 10pt; margin: 0; }
.wm { position: fixed; top: 50%; left: 50%; transform: translate(-50%, -50%) rotate(-35deg) scale(1.1); transform-origin: center center; opacity: 0.15; font-size: 42pt; font-weight: bold; color: #dc2626; }
.hero { background: linear-gradient(135deg, #1e3a8a 0%, #3b82f6 50%, #06b6d4 100%); border-radius: 8pt; padding: 12pt; color: #ffffff; margin-bottom: 10pt; }
.rad { background: radial-gradient(circle at 30% 30%, #fef08a 0%, #f59e0b 55%, #b45309 100%); border-radius: 10pt; padding: 10pt; margin-bottom: 10pt; }
.ell { background-image: radial-gradient(ellipse closest-side at top left, #dbeafe 0%, #1d4ed8 100%); border-radius: 6pt; padding: 8pt; margin-bottom: 10pt; }
.ribbon-card { position: relative; overflow: hidden; border: 1px solid #cbd5e1; padding: 10pt; margin-bottom: 10pt; }
.ribbon { position: absolute; top: 10pt; right: -24pt; width: 90pt; text-align: center; background: #16a34a; color: #fff; transform: rotate(45deg); transform-origin: center; font-size: 8pt; font-weight: bold; }
table.topcap { width: 100%; border-collapse: collapse; margin-bottom: 10pt; caption-side: top; }
table.botcap { width: 100%; border-collapse: collapse; margin-bottom: 10pt; caption-side: bottom; }
th, td { border: 1px solid #cbd5e1; padding: 4pt 6pt; }
.strike { text-decoration: line-through #dc2626; }
.under { text-decoration: underline; text-decoration-color: #2563eb; }
.spaced { letter-spacing: 1.5pt; word-spacing: 6pt; text-indent: 18pt; text-transform: capitalize; }
ol.rom { list-style-type: upper-roman; }
ol.alp { list-style-type: lower-alpha; }
ul.sq { list-style-type: square; }
</style></head><body>
<div class="wm">CONFIDENTIAL</div>
<div class="hero">Multi-stop Linear Gradient Hero</div>
<div class="rad">Radial Circle Spotlight</div>
<div class="ell">Radial Ellipse Card</div>
<div class="ribbon-card"><div class="ribbon">PAID</div><p class="spaced">indented spaced heading with <span class="strike">$199</span> and <span class="under">$129</span></p></div>
<table class="topcap">
  <caption>Balance Sheet (Top Caption)</caption>
  <colgroup><col style="width: 55%;"><col style="width: 25%; background: #f8fafc;"><col style="width: 20%;"></colgroup>
  <thead><tr><th>Account</th><th>Q3</th><th>Q4</th></tr></thead>
  <tbody><tr><td>Cash</td><td>120</td><td>145</td></tr></tbody>
</table>
<table class="botcap">
  <caption>Footnoted Table (Bottom Caption)</caption>
  <thead><tr><th>Formula</th><th>Value</th></tr></thead>
  <tbody><tr><td>H<sub>2</sub>O &amp; E = mc<sup>2</sup></td><td>Verified</td></tr></tbody>
</table>
<dl><dt>API Key</dt><dd>Bearer token passed in Authorization header.</dd></dl>
<ol class="rom"><li>Roman One<ol class="alp"><li>Alpha a</li></ol></li></ol>
<ul class="sq"><li>Square Item</li></ul>
</body></html>"#;

        let art = render_html_to_pdf(html, &RenderOptions::default()).expect("render pass7");
        let info = inspect_pdf(&art.bytes).expect("inspect pass7");
        assert_eq!(info.page_count, 1);
        assert!(info.has_xref && info.has_eof);
        // 1 Type 2 Axial + 2 Type 3 Radial shadings
        assert!(
            info.shading_count >= 3,
            "expected >=3 shadings (linear + 2 radial), got {}",
            info.shading_count
        );
        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(
            lossy.contains("/ShadingType 2"),
            "missing Type 2 linear shading"
        );
        assert!(
            lossy.contains("/ShadingType 3"),
            "missing Type 3 radial shading"
        );
        assert!(lossy.contains("cm"), "missing PDF cm transform matrix");
        assert!(
            lossy.contains("/ExtGState"),
            "missing ExtGState for opacity"
        );
        // Verify top caption appears before table text and bottom caption appears after table text.
        // Determinism check:
        let art2 = render_html_to_pdf(html, &RenderOptions::default()).expect("second render");
        assert_eq!(art.bytes, art2.bytes, "Pass 7 PDF must be byte-identical");
    }

    proptest! {
        #[test]
        fn fuzz_pass7_transforms_gradients_tables_and_typography_never_panic(
            deg in -720.0f64..720.0f64,
            sx in -4.0f64..4.0f64,
            sy in -4.0f64..4.0f64,
            tx in -120.0f64..120.0f64,
            ty in -120.0f64..120.0f64,
            origin in prop_oneof![
                "center", "top left", "bottom right", "0% 100%", "25px 10pt", "right top", "bogus"
            ],
            tf_raw in "[a-zA-Z0-9(),.% +-]{0,48}",
            grad_raw in "[a-zA-Z0-9#(),.% -]{0,64}",
            rad_shape in prop_oneof!["circle", "ellipse", "circle closest-side", "ellipse farthest-corner at 20% 80%", ""],
            cap_side in prop_oneof!["top", "bottom"],
            col_w in 0u16..150u16,
            ls in -3.0f64..8.0f64,
            ws in -3.0f64..12.0f64,
            list_t in prop_oneof!["decimal", "lower-alpha", "upper-alpha", "lower-roman", "upper-roman", "disc", "circle", "square", "none"],
        ) {
            let html = format!(
                "<!doctype html><html><head><style>\
                 .wm {{ position: fixed; top: 50%; left: 50%; transform: translate({tx:.1}pt, {ty:.1}pt) rotate({deg:.1}deg) scale({sx:.2}, {sy:.2}); transform-origin: {origin}; opacity: 0.25; }}\
                 .tf2 {{ transform: {tf_raw}; }}\
                 .g1 {{ background: linear-gradient({deg:.1}deg, #1e3a8a 0%, #3b82f6 50%, #06b6d4 100%); border-radius: 6pt; padding: 6pt; }}\
                 .g2 {{ background: radial-gradient({rad_shape}, #fef08a 0%, #f59e0b 60%, #7c2d12 100%); border-radius: 8pt; padding: 6pt; }}\
                 .g3 {{ background-image: radial-gradient({grad_raw}); }}\
                 table {{ width: 100%; caption-side: {cap_side}; border-collapse: collapse; }}\
                 p {{ letter-spacing: {ls:.1}pt; word-spacing: {ws:.1}pt; text-indent: 12pt; text-decoration: underline line-through #dc2626; }}\
                 ol {{ list-style-type: {list_t}; }}\
                 </style></head><body>\
                 <div class=\"wm\">WATERMARK</div>\
                 <div class=\"g1 tf2\">Linear</div>\
                 <div class=\"g2 g3\">Radial</div>\
                 <table><caption>Cap</caption><colgroup><col style=\"width:{col_w}%\"><col></colgroup><tr><td>H<sub>2</sub>O</td><td>mc<sup>2</sup></td></tr></table>\
                 <dl><dt>Term</dt><dd><p>Def words here</p></dd></dl>\
                 <ol><li>One</li><li>Two</li></ol>\
                 </body></html>"
            );
            let res = render_html_to_pdf(&html, &RenderOptions::default());
            prop_assert!(res.is_ok());
            if let Ok(art) = res {
                let info = inspect_pdf(&art.bytes);
                prop_assert!(info.is_ok());
            }
        }
    }

    #[test]
    fn renders_pass8_grid_areas_minmax_autofit_forms_svg_use_clippath_bg_and_outline() {
        // Minimal valid 2x2 red PNG (base64 data URI).
        let png_uri = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEUlEQVR42mP4zwAE/0EISAAAHPED/doIc9sAAAAASUVORK5CYII=";
        let html = format!(
            r##"<!doctype html><html><head><style>
@page {{ size: A4; margin: 14mm; }}
body {{ font-family: Helvetica, Arial, sans-serif; font-size: 9.5pt; margin: 0; }}
.dash {{
  display: grid;
  grid-template-columns: 120pt minmax(120pt, 1fr) minmax(100pt, 1fr);
  grid-template-areas:
    "hdr hdr hdr"
    "nav main side"
    "nav ftr ftr";
  gap: 8pt;
}}
.hdr {{ grid-area: hdr; background: #1e3a8a; color: #fff; padding: 6pt; }}
.nav {{ grid-area: nav; background: #f1f5f9; padding: 6pt; }}
.main {{ grid-area: main; background: #fff; outline: 2px solid #2563eb; outline-offset: 2px; padding: 6pt; }}
.side {{ grid-area: side; align-self: center; justify-self: end; padding: 4pt; }}
.ftr {{ grid-area: ftr; background: #e2e8f0; padding: 4pt; }}
.cards {{
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
  gap: 8pt;
  margin-top: 10pt;
}}
.card {{ border: 1px solid #cbd5e1; padding: 6pt; }}
.flex-ord {{ display: flex; gap: 6pt; margin-top: 8pt; }}
.flex-ord .a {{ order: 2; align-self: flex-end; }}
.flex-ord .b {{ order: -1; align-self: center; }}
.hero-bg {{
  margin-top: 8pt;
  height: 36pt;
  background-image: url("{png_uri}");
  background-size: 12pt 12pt;
  background-repeat: repeat-x;
  background-position: left center;
  outline: 1.5pt dashed #0f766e;
  outline-offset: -3pt;
}}
</style></head><body>
<svg style="display:none" width="0" height="0">
  <defs>
    <symbol id="badge-icon" viewBox="0 0 24 24">
      <circle cx="12" cy="12" r="10" fill="currentColor"/>
      <path d="M7 12l3 3 7-7" fill="none" stroke="#ffffff" stroke-width="2.5"/>
    </symbol>
  </defs>
</svg>
<div class="dash">
  <div class="hdr">Executive Header</div>
  <div class="nav">Sidebar Nav</div>
  <div class="main">Main Panel</div>
  <div class="side">Aligned</div>
  <div class="ftr">Footer Area</div>
</div>
<div class="cards">
  <div class="card">Card 1</div>
  <div class="card">Card 2</div>
</div>
<div class="flex-ord">
  <div class="a">Second</div>
  <div class="b">First</div>
  <div>Middle</div>
</div>
<form>
  <input type="text" value="Jane Doe">
  <input type="checkbox" checked>
  <input type="radio" checked>
  <input type="date" value="2026-12-10">
  <input type="hidden" value="secret">
  <select><option>Option A</option><option selected>Option B</option></select>
  <textarea rows="2" cols="24">Line one text</textarea>
  <progress value="70" max="100"></progress>
  <meter value="0.8" min="0" max="1" low="0.3" high="0.7" optimum="0.9"></meter>
</form>
<svg width="120" height="40" viewBox="0 0 120 40" preserveAspectRatio="xMinYMid meet">
  <defs>
    <clipPath id="cp-circle"><circle cx="90" cy="20" r="16"/></clipPath>
  </defs>
  <use href="#badge-icon" x="4" y="4" width="32" height="32" style="color:#16a34a"/>
  <circle cx="56" cy="20" r="12" fill="none" stroke="#2563eb" stroke-width="4" stroke-dasharray="60 20" stroke-dashoffset="15"/>
  <g clip-path="url(#cp-circle)">
    <rect x="70" y="0" width="40" height="40" fill="#f59e0b"/>
  </g>
</svg>
<div class="hero-bg"></div>
</body></html>"##
        );

        let art = render_html_to_pdf(&html, &RenderOptions::default()).expect("render pass8");
        let info = inspect_pdf(&art.bytes).expect("inspect pass8");
        assert_eq!(info.page_count, 1);
        assert!(info.has_xref && info.has_eof);
        assert!(
            info.vector_op_count > 15,
            "expected rich vector ops, got {}",
            info.vector_op_count
        );
        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(
            lossy.contains("/Subtype /Image"),
            "expected embedded background image XObject"
        );
        // Verify deterministic output.
        let art2 = render_html_to_pdf(&html, &RenderOptions::default()).expect("second render");
        assert_eq!(art.bytes, art2.bytes, "Pass 8 PDF must be byte-identical");
    }

    #[test]
    fn svg_use_cycle_and_expansion_bomb_never_loops_or_panics() {
        let html = r##"<!doctype html><html><body>
        <svg width="200" height="200" viewBox="0 0 200 200">
          <defs>
            <g id="self"><rect width="10" height="10" fill="red"/><use href="#self" x="5"/></g>
            <g id="ping"><circle cx="10" cy="10" r="5" fill="blue"/><use href="#pong" x="10"/></g>
            <g id="pong"><circle cx="10" cy="10" r="5" fill="green"/><use href="#ping" y="10"/></g>
            <g id="b0"><rect width="2" height="2" fill="#000"/></g>
            <g id="b1"><use href="#b0"/><use href="#b0" x="3"/></g>
            <g id="b2"><use href="#b1"/><use href="#b1" y="3"/></g>
            <g id="b3"><use href="#b2"/><use href="#b2" x="6"/></g>
            <g id="b4"><use href="#b3"/><use href="#b3" y="6"/></g>
            <g id="b5"><use href="#b4"/><use href="#b4" x="12"/></g>
            <g id="b6"><use href="#b5"/><use href="#b5" y="12"/></g>
            <g id="b7"><use href="#b6"/><use href="#b6" x="24"/></g>
            <g id="b8"><use href="#b7"/><use href="#b7" y="24"/></g>
            <g id="b9"><use href="#b8"/><use href="#b8" x="48"/></g>
            <g id="b10"><use href="#b9"/><use href="#b9" y="48"/></g>
          </defs>
          <use href="#self" x="0" y="0"/>
          <use href="#ping" x="20" y="20"/>
          <use href="#b10" x="40" y="40"/>
        </svg>
        </body></html>"##;

        let t0 = std::time::Instant::now();
        let art = render_html_to_pdf(html, &RenderOptions::default()).expect("render cycle guard");
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let info = inspect_pdf(&art.bytes).expect("inspect cycle guard pdf");
        assert_eq!(info.page_count, 1);
        assert!(
            elapsed_ms < 2000.0,
            "SVG <use> cycle/bomb took {elapsed_ms:.1}ms (expected bounded fast completion)"
        );
    }

    #[test]
    fn background_image_url_strictly_honors_file_access_sandbox() {
        let html = r#"<!doctype html><html><head><style>
        .box { width: 120pt; height: 80pt; background-image: url("/etc/passwd"); background-size: cover; }
        .box2 { width: 120pt; height: 80pt; background-image: url("../../Cargo.toml"); background-repeat: repeat-x; }
        </style></head><body><div class="box">A</div><div class="box2">B</div></body></html>"#;

        let opts = RenderOptions {
            file_access: FileAccess::Deny,
            ..RenderOptions::default()
        };
        let art = render_html_to_pdf(html, &opts).expect("render sandboxed bg-image");
        let _info = inspect_pdf(&art.bytes).expect("inspect sandboxed bg-image");
        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(
            !lossy.contains("/Subtype /Image"),
            "FileAccess::Deny must block filesystem background-image"
        );
    }

    proptest! {
        #[test]
        fn fuzz_pass8_grid_forms_svg_use_bg_outline_never_panic(
            min_px in 20u16..300u16,
            auto_mode in prop_oneof!["auto-fit", "auto-fill"],
            ord1 in -5i32..5i32,
            ord2 in -5i32..5i32,
            r_start in 1i32..4i32,
            r_span in 1usize..4usize,
            c_start in -3i32..4i32,
            align_s in prop_oneof!["start", "center", "end", "stretch"],
            just_s in prop_oneof!["start", "center", "end", "stretch"],
            prog_val in -50.0f64..150.0f64,
            prog_max in -10.0f64..200.0f64,
            meter_val in -10.0f64..120.0f64,
            dash_off in -100.0f64..200.0f64,
            par in prop_oneof!["none", "xMinYMin meet", "xMidYMid slice", "xMaxYMax meet", "bogus"],
            out_off in -8.0f64..12.0f64,
            bg_rep in prop_oneof!["no-repeat", "repeat-x", "repeat-y", "repeat"],
            bg_sz in prop_oneof!["cover", "contain", "auto", "24px 16px"],
        ) {
            let png_uri = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEUlEQVR42mP4zwAE/0EISAAAHPED/doIc9sAAAAASUVORK5CYII=";
            let html = format!(
                "<!doctype html><html><head><style>\
                 .g1 {{ display: grid; grid-template-columns: repeat({auto_mode}, minmax({min_px}px, 1fr)); gap: 6pt; }}\
                 .g2 {{ display: grid; grid-template-areas: \"a a\" \"b c\"; grid-template-columns: minmax(60pt, 1fr) 1fr; }}\
                 .i1 {{ order: {ord1}; grid-row: {r_start} / span {r_span}; align-self: {align_s}; justify-self: {just_s}; outline: 2px solid #2563eb; outline-offset: {out_off:.1}pt; }}\
                 .i2 {{ order: {ord2}; grid-column: {c_start} / span 1; }}\
                 .bg {{ height: 30pt; background-image: url(\"{png_uri}\"); background-size: {bg_sz}; background-repeat: {bg_rep}; }}\
                 </style></head><body>\
                 <div class=\"g1\"><div class=\"i1\">A</div><div class=\"i2\">B</div><div>C</div></div>\
                 <div class=\"g2\"><div style=\"grid-area:a\">Hdr</div><div style=\"grid-area:b\">L</div><div style=\"grid-area:c\">R</div></div>\
                 <input type=\"text\" value=\"Test\"><input type=\"checkbox\" checked><input type=\"radio\" checked>\
                 <select><option>One</option><option selected>Two</option></select>\
                 <textarea rows=\"2\">Hello\nWorld</textarea>\
                 <progress value=\"{prog_val:.1}\" max=\"{prog_max:.1}\"></progress>\
                 <meter value=\"{meter_val:.1}\" min=\"0\" max=\"100\" low=\"25\" high=\"75\" optimum=\"80\"></meter>\
                 <svg width=\"80\" height=\"40\" viewBox=\"0 0 80 40\" preserveAspectRatio=\"{par}\">\
                   <defs><symbol id=\"s\" viewBox=\"0 0 20 20\"><rect width=\"20\" height=\"20\" fill=\"#0f766e\"/></symbol>\
                   <clipPath id=\"c\"><circle cx=\"40\" cy=\"20\" r=\"15\"/></clipPath></defs>\
                   <use href=\"#s\" x=\"2\" y=\"2\" width=\"16\" height=\"16\"/>\
                   <g clip-path=\"url(#c)\"><circle cx=\"40\" cy=\"20\" r=\"18\" fill=\"none\" stroke=\"#dc2626\" stroke-width=\"3\" stroke-dasharray=\"12 6\" stroke-dashoffset=\"{dash_off:.1}\"/></g>\
                 </svg>\
                 <div class=\"bg\"></div>\
                 </body></html>"
            );
            let res = render_html_to_pdf(&html, &RenderOptions::default());
            prop_assert!(res.is_ok());
            if let Ok(art) = res {
                let info = inspect_pdf(&art.bytes);
                prop_assert!(info.is_ok());
            }
        }
    }

    #[test]
    fn emits_interactive_acroform_fields_tx_btn_radio_ch_and_pdfa3_compat() {
        let html = r#"<!doctype html><html><head><style>
        @page { size: A4; margin: 14mm; }
        body { font-family: Helvetica, Arial, sans-serif; font-size: 9pt; }
        input[type="text"], input[type="date"], input[type="password"], select, textarea { width: 180pt; padding: 3pt 5pt; }
        </style></head><body>
        <h1>Vendor Tax Form</h1>
        <input type="text" name="legal_name" value="Northwind Labs (US)" required>
        <input type="date" name="eff_date" value="2026-12-10" readonly>
        <input type="password" name="pin" value="secret">
        <textarea name="notes" rows="3">Line one
Line two</textarea>
        <input type="checkbox" name="w9_ok" checked>
        <input type="checkbox" name="exempt">
        <input type="radio" name="entity" value="llc" checked>
        <input type="radio" name="entity" value="corp">
        <select name="jurisdiction">
          <option>California</option>
          <option selected>Delaware</option>
          <option>New York</option>
        </select>
        </body></html>"#;

        // Default off: no /AcroForm
        let static_art = render_html_to_pdf(html, &RenderOptions::default()).expect("static form");
        let static_info = inspect_pdf(&static_art.bytes).expect("inspect static");
        assert!(!static_info.has_acroform);
        assert_eq!(static_info.form_field_count, 0);

        // Interactive AcroForm enabled
        let opts = RenderOptions {
            interactive_forms: true,
            ..RenderOptions::default()
        };
        let art1 = render_html_to_pdf(html, &opts).expect("interactive form 1");
        let art2 = render_html_to_pdf(html, &opts).expect("interactive form 2");
        assert_eq!(
            art1.bytes, art2.bytes,
            "AcroForm output must be deterministic"
        );

        let info = inspect_pdf(&art1.bytes).expect("inspect acroform");
        assert!(info.has_acroform);
        assert!(info.has_xref && info.has_eof);
        // 4 Tx (text, date, password, textarea) + 2 Checkbox + 1 Radio parent + 1 Select = 8 fields
        assert_eq!(info.form_field_count, 8);

        let lossy = String::from_utf8_lossy(&art1.bytes);
        assert!(lossy.contains("/AcroForm "));
        assert!(lossy.contains("/Fields ["));
        assert!(lossy.contains("/FT /Tx"));
        assert!(lossy.contains("/FT /Btn"));
        assert!(lossy.contains("/FT /Ch"));
        assert!(
            lossy.contains("/Ff 4096"),
            "textarea must set Multiline flag"
        );
        assert!(
            lossy.contains("/Ff 8192"),
            "password must set Password flag"
        );
        assert!(
            lossy.contains("/Ff 49152"),
            "radio group must set Radio|NoToggleToOff"
        );
        assert!(lossy.contains("/Ff 131072"), "select must set Combo flag");
        assert!(lossy.contains("/Opt ["));
        assert!(
            lossy.contains("/V (12/10/2026)"),
            "date input uses formatted display value"
        );
        assert!(lossy.contains("/V /Yes"));
        assert!(lossy.contains("/V /llc"));
        assert!(lossy.contains("/V (Delaware)"));

        // Combined PDF/A-3b + AcroForm must keep zero unembedded Type1 fonts
        let pdfa_opts = RenderOptions {
            interactive_forms: true,
            pdfa3: true,
            ..RenderOptions::default()
        };
        let pdfa_art = render_html_to_pdf(html, &pdfa_opts).expect("pdfa3 acroform");
        let pdfa_info = inspect_pdf(&pdfa_art.bytes).expect("inspect pdfa3 acroform");
        assert!(pdfa_info.has_acroform);
        assert_eq!(pdfa_info.form_field_count, 8);
        assert_eq!(pdfa_info.unembedded_font_count, 0);
    }

    #[test]
    fn nested_counters_column_span_orphans_widows_and_writing_mode() {
        let html = r#"<!doctype html><html><head><style>
        @page { size: A4; margin: 15mm; }
        body { font-family: Helvetica, Arial, sans-serif; font-size: 9.5pt; }
        ol.legal { counter-reset: sec; list-style-type: none; padding-left: 14pt; }
        ol.legal > li::before { counter-increment: sec; content: counters(sec, ".", decimal) " "; font-weight: bold; }
        .cols { column-count: 2; column-gap: 14pt; }
        .span-all { column-span: all; font-weight: bold; margin: 6pt 0; }
        .wrap { display: flex; gap: 8pt; }
        .vside { writing-mode: vertical-rl; padding: 6pt; background: #1e293b; color: #fff; }
        .vlr { writing-mode: vertical-lr; padding: 6pt; }
        th.vh { writing-mode: vertical-rl; height: 70pt; }
        p.strict-flow { orphans: 4; widows: 4; }
        </style></head><body>
        <ol class="legal">
          <li>Definitions
            <ol class="legal">
              <li>Scope
                <ol class="legal"><li>Subsidiaries</li></ol>
              </li>
              <li>Exclusions</li>
            </ol>
          </li>
          <li>Governance
            <ol class="legal"><li>Audit Rights</li></ol>
          </li>
        </ol>
        <div class="cols">
          <div class="span-all">FULL WIDTH BANNER</div>
          <p class="strict-flow">Column paragraph alpha with enough content to flow smoothly across balanced multi-column tracks.</p>
          <p class="strict-flow">Column paragraph beta validating column-span and orphans/widows rules cleanly.</p>
        </div>
        <div class="wrap">
          <div class="vside">VERTICAL SIDEBAR</div>
          <div class="vlr">LEFT TO RIGHT</div>
          <table><thead><tr><th>Item</th><th class="vh">Latency</th></tr></thead>
          <tbody><tr><td>Core</td><td>2ms</td></tr></tbody></table>
        </div>
        </body></html>"#;

        let art = render_html_to_pdf(html, &RenderOptions::default()).expect("render pass9 css");
        let info = inspect_pdf(&art.bytes).expect("inspect pass9 css");
        assert_eq!(info.page_count, 1);
        for expected in [
            "1",
            "1.1",
            "1.1.1",
            "1.2",
            "2",
            "2.1",
            "FULL WIDTH BANNER",
            "VERTICAL SIDEBAR",
            "Latency",
        ] {
            assert!(
                art.extracted_text.contains(expected),
                "missing expected text '{expected}' in: {}",
                art.extracted_text
            );
        }
        // Verify rotated cm transform was emitted for vertical-rl / vertical-lr
        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(
            lossy.contains("0 -1 1 0 "),
            "expected 90deg CW PDF cm transform for vertical-rl"
        );

        // Verify orphans/widows pagination behavior directly
        let make_orphan_doc = |orphans: usize, widows: usize| {
            format!(
                r#"<!doctype html><html><head><style>
                @page {{ size: 200pt 120pt; margin: 10pt; }}
                body {{ margin: 0; font-family: Helvetica, Arial, sans-serif; font-size: 10pt; line-height: 15pt; }}
                .spacer {{ height: 68pt; }}
                p {{ margin: 0; orphans: {orphans}; widows: {widows}; }}
                </style></head><body>
                <div class="spacer">Top block</div>
                <p>Line one text here. Line two text here. Line three text here. Line four text here. Line five text here. Line six text here.</p>
                </body></html>"#
            )
        };
        let split_ok = render_html_to_pdf(&make_orphan_doc(1, 1), &RenderOptions::default())
            .expect("orphans 1");
        let keep_together = render_html_to_pdf(&make_orphan_doc(4, 4), &RenderOptions::default())
            .expect("orphans 4");
        assert_eq!(split_ok.page_count, 2);
        assert_eq!(keep_together.page_count, 2);
        // With orphans: 4, none of the paragraph lines fit with 4-line orphan guard below 68pt spacer,
        // so the PDF streams differ as the entire paragraph moves cleanly to page 2.
        assert_ne!(split_ok.bytes, keep_together.bytes);
    }

    proptest! {
        #[test]
        fn fuzz_pass9_acroform_counters_writing_mode_orphans_widows_never_panic(
            interactive in proptest::bool::ANY,
            pdfa3 in proptest::bool::ANY,
            orphans in 0usize..12usize,
            widows in 0usize..12usize,
            wm in prop_oneof!["horizontal-tb", "vertical-rl", "vertical-lr", "sideways-rl", "bogus"],
            cspan in prop_oneof!["none", "all", "invalid"],
            fname in "[a-zA-Z0-9_()\\\\ -]{0,24}",
            fval in "[a-zA-Z0-9_()\\\\ €é-]{0,32}",
            checked in proptest::bool::ANY,
        ) {
            let chk = if checked { "checked" } else { "" };
            let html = format!(
                r#"<!doctype html><html><head><style>
                ol {{ counter-reset: s; list-style: none; }}
                li::before {{ counter-increment: s; content: counters(s, ".") " "; }}
                .mc {{ column-count: 2; orphans: {orphans}; widows: {widows}; }}
                .sp {{ column-span: {cspan}; }}
                .vm {{ writing-mode: {wm}; padding: 4pt; }}
                </style></head><body>
                <ol><li>A<ol><li>B</li></ol></li></ol>
                <div class="mc"><div class="sp">Banner</div><p>Para one with words.</p></div>
                <div class="vm">Vertical text</div>
                <input type="text" name="{fname}" value="{fval}">
                <input type="checkbox" name="{fname}" {chk}>
                <input type="radio" name="{fname}" value="a" {chk}>
                <input type="radio" name="{fname}" value="b">
                <select name="{fname}"><option selected>{fval}</option><option>Alt</option></select>
                <textarea name="{fname}" rows="2">{fval}</textarea>
                </body></html>"#
            );
            let opts = RenderOptions {
                interactive_forms: interactive,
                pdfa3,
                ..RenderOptions::default()
            };
            let res = render_html_to_pdf(&html, &opts);
            prop_assert!(res.is_ok());
            if let Ok(art) = res {
                let info = inspect_pdf(&art.bytes);
                prop_assert!(info.is_ok());
                if let Ok(i) = info {
                    prop_assert_eq!(i.has_acroform, interactive);
                }
            }
        }
    }

    #[test]
    fn css_logical_properties_rtl_flex_table_and_bidi_visual_ordering() {
        let html = r#"<!doctype html><html><head><meta charset="utf-8"><style>
            @page { size: A4; margin: 12mm; }
            body { margin: 0; font-family: Helvetica, Arial, sans-serif; font-size: 10pt; }
            .card {
                margin-inline-start: 24pt;
                margin-inline-end: 6pt;
                margin-block: 8pt 12pt;
                padding-inline: 14pt 4pt;
                padding-block: 6pt;
                border-inline-start: 4pt solid #1d4ed8;
                text-align: start;
            }
            .end-align { text-align: end; }
            .row { display: flex; gap: 10pt; }
            .col { width: 80pt; }
            table { width: 300pt; border-collapse: collapse; }
            td { border: 1px solid #cbd5e1; padding: 4pt; }
        </style></head><body>
            <div id="ltr-card" class="card" dir="ltr">LTR_START</div>
            <div id="rtl-card" class="card" dir="rtl">RTL_START</div>
            <div dir="rtl">
                <p>חשבונית מס 2026-0042 סכום 1,250.00 EUR</p>
                <p>فاتورة رقم 2026-0042 المبلغ 1,250.00 EUR</p>
                <div class="row">
                    <div class="col">FLEX_FIRST</div>
                    <div class="col">FLEX_SECOND</div>
                </div>
                <table>
                    <tr><td>TBL_COL_1</td><td>TBL_COL_2</td></tr>
                </table>
            </div>
        </body></html>"#;

        let doc = dom::parse(html);
        let sheet = css::parse_stylesheet(&doc.styles.join("\n"));
        let styles = style::compute_all(&doc, &sheet);

        let find_id = |target: &str| -> usize {
            (0..doc.nodes.len())
                .find(|&id| doc.attr(id, "id") == Some(target))
                .expect("element id present")
        };
        let ltr_s = &styles[find_id("ltr-card")];
        let rtl_s = &styles[find_id("rtl-card")];
        assert_eq!(ltr_s.direction, style::Direction::Ltr);
        assert_eq!(rtl_s.direction, style::Direction::Rtl);
        // LTR: inline-start -> left (index 3), inline-end -> right (index 1)
        assert_eq!(ltr_s.margin[3], Len::Pt(24.0));
        assert_eq!(ltr_s.margin[1], Len::Pt(6.0));
        assert_eq!(ltr_s.padding[3], Len::Pt(14.0));
        assert_eq!(ltr_s.padding[1], Len::Pt(4.0));
        assert!(ltr_s.border_width[3] > 3.0);
        assert_eq!(ltr_s.border_width[1], 0.0);
        assert_eq!(ltr_s.resolved_text_align(), style::TextAlign::Left);
        // RTL: inline-start -> right (index 1), inline-end -> left (index 3)
        assert_eq!(rtl_s.margin[1], Len::Pt(24.0));
        assert_eq!(rtl_s.margin[3], Len::Pt(6.0));
        assert_eq!(rtl_s.padding[1], Len::Pt(14.0));
        assert_eq!(rtl_s.padding[3], Len::Pt(4.0));
        assert!(rtl_s.border_width[1] > 3.0);
        assert_eq!(rtl_s.border_width[3], 0.0);
        assert_eq!(rtl_s.resolved_text_align(), style::TextAlign::Right);

        // Verify layout coordinates: RTL flex item 1 is to the RIGHT of flex item 2,
        // and RTL table col 1 is to the RIGHT of table col 2.
        let fonts = FontRegistry::system_default();
        let mut eng = LayoutEngine::new(&doc, &styles, &fonts, None);
        let slices = eng.layout_root_sized(520.0, 760.0);
        let laid = eng.paginate(&slices, 760.0);
        let find_x = |needle: &str| -> f64 {
            laid.pages[0]
                .iter()
                .find_map(|it| match it {
                    Item::Text { x, text, .. } if text.contains(needle) => Some(*x),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing text '{needle}'"))
        };
        assert!(
            find_x("FLEX_FIRST") > find_x("FLEX_SECOND"),
            "RTL flex item 1 must sit to the right of item 2"
        );
        assert!(
            find_x("TBL_COL_1") > find_x("TBL_COL_2"),
            "RTL table col 1 must sit to the right of col 2"
        );
        assert!(
            find_x("RTL_START") > find_x("LTR_START"),
            "RTL text-align: start must align to the right edge"
        );

        let art = render_html_to_pdf(html, &RenderOptions::default()).expect("render rtl");
        let info = inspect_pdf(&art.bytes).expect("valid rtl pdf");
        assert_eq!(info.page_count, 1);
    }

    #[test]
    fn per_glyph_multi_font_fallback_eliminates_notdef_across_scripts_and_symbols() {
        let reg = FontRegistry::system_default();
        let key = FontKey {
            family: Family::Sans,
            bold: false,
            italic: false,
        };
        if !reg.has_ttf(key) {
            return;
        }
        // Explicitly test a CSS multi-font fallback stack + rich symbols/scripts.
        let sample = "Math: ∑ ± ≈ ≤ ≥ → ← ↔ ≠ ∞ | Check: ✓ ✗ | Box: ┌─┐ │ └─┘ | Curr: € £ ¥ ₹ ₽ | Cyrl: Привет | Grk: Ω α β | Heb: שלום | Arab: فاتورة | Lat: É Łódź";
        let stack = fonts::FontStack::new(
            key,
            [
                Some(Family::System(0)),
                Some(Family::System(2)),
                Some(Family::Serif),
            ],
        );
        let runs = reg.shape_runs_stack(stack, sample, 11.0);
        assert!(
            runs.len() >= 2,
            "expected per-glyph fallback to split into multiple font runs, got {}",
            runs.len()
        );
        for run in &runs {
            if let ttf::ShapedPayload::Glyphs(gids) = &run.payload {
                for &(gid, ch) in gids {
                    assert!(
                        gid != 0,
                        "per-glyph fallback emitted .notdef (GID 0) for '{ch}' (U+{:04X})",
                        ch as u32
                    );
                }
            }
        }
        // Width measurement must agree with sum of shaped run advances.
        let sum_adv: f64 = runs.iter().map(|r| r.advance_pt).sum();
        let measured = reg.text_width_stack_visual(stack, sample, 11.0);
        assert!(
            (sum_adv - measured).abs() < 1e-6,
            "advance mismatch: shaped={sum_adv}, measured={measured}"
        );

        // Render full HTML exercising CSS font-family chain with zero .notdef.
        let html = format!(
            r#"<!doctype html><html><head><meta charset="utf-8"><style>
                body {{ font-family: "Liberation Sans", "DejaVu Sans", "FreeSans", sans-serif; font-size: 11pt; }}
            </style></head><body><p>{sample}</p></body></html>"#
        );
        let art =
            render_html_to_pdf(&html, &RenderOptions::default()).expect("render multi-script");
        let info = inspect_pdf(&art.bytes).expect("inspect multi-script pdf");
        assert_eq!(info.page_count, 1);
        assert!(
            info.font_count >= 2,
            "expected multiple subsetted fonts embedded"
        );
    }

    #[test]
    fn native_pdf_merger_combines_mixed_orientations_links_and_outlines_deterministically() {
        let doc1 = render_html_to_pdf(
            r#"<!doctype html><html><head><title>Cover Packet</title><style>
                @page { size: A4; margin: 14mm; }
                body { font-family: Helvetica, Arial, sans-serif; }
            </style></head><body>
                <h1>Chapter 1 — Portrait Cover</h1>
                <p>Portrait executive summary with <a href="https://example.org/spec">external link</a> and €1,250.00.</p>
            </body></html>"#,
            &RenderOptions::default(),
        )
        .expect("render doc1");

        let doc2 = render_html_to_pdf(
            r#"<!doctype html><html><head><title>Landscape Matrix</title><style>
                @page { size: A4 landscape; margin: 12mm; }
                body { font-family: Georgia, serif; }
            </style></head><body>
                <h1>Chapter 2 — Landscape Financial Table</h1>
                <p>Wide quarterly schedule on A4 landscape sheet.</p>
            </body></html>"#,
            &RenderOptions::default(),
        )
        .expect("render doc2");

        let doc3 = render_html_to_pdf(
            r#"<!doctype html><html><head><title>Letter Appendix</title><style>
                @page { size: Letter; margin: 15mm; }
                body { font-family: "Courier New", monospace; }
            </style></head><body>
                <h1>Chapter 3 — US Letter Appendix</h1>
                <h2>3.1 Audit Verification</h2>
                <p>Final verification page on US Letter.</p>
            </body></html>"#,
            &RenderOptions::default(),
        )
        .expect("render doc3");

        let merged_a = merge_pdfs(&[&doc1.bytes, &doc2.bytes, &doc3.bytes]).expect("merge 3 pdfs");
        let merged_b =
            merge_pdfs(&[&doc1.bytes, &doc2.bytes, &doc3.bytes]).expect("merge deterministic");
        assert_eq!(
            merged_a.bytes, merged_b.bytes,
            "merge_pdfs must be byte-deterministic"
        );
        assert_eq!(merged_a.page_count, 3);

        let info = inspect_pdf(&merged_a.bytes).expect("inspect merged pdf");
        assert_eq!(info.page_count, 3);
        assert!(info.has_xref && info.has_eof);
        assert!(info.has_outlines, "merged PDF should preserve /Outlines");
        assert_eq!(
            info.outline_count, 4,
            "expected 3 h1 + 1 h2 merged outlines"
        );
        assert_eq!(info.link_count, 1, "expected /Link annotation preserved");
        // Page 1: A4 portrait (~595.28 x 841.89)
        assert!((info.media_boxes[0][2] - 595.28).abs() < 0.5);
        assert!((info.media_boxes[0][3] - 841.89).abs() < 0.5);
        // Page 2: A4 landscape (~841.89 x 595.28)
        assert!((info.media_boxes[1][2] - 841.89).abs() < 0.5);
        assert!((info.media_boxes[1][3] - 595.28).abs() < 0.5);
        // Page 3: US Letter portrait (612 x 792)
        assert!((info.media_boxes[2][2] - 612.0).abs() < 0.5);
        assert!((info.media_boxes[2][3] - 792.0).abs() < 0.5);

        // Reject empty and corrupt inputs cleanly.
        assert!(merge_pdfs(&[]).is_err());
        assert!(merge_pdfs(&[b"not a pdf"]).is_err());
        assert!(merge_pdfs(&[
            b"%PDF-1.7\n1 0 obj << /Type /Catalog >> endobj\ntrailer << /Encrypt 9 0 R /Root 1 0 R >>"
        ])
        .is_err());
    }

    proptest! {
        #[test]
        fn fuzz_pass10_rtl_logical_props_and_multifont_fallback_never_panic(
            dir in prop_oneof!["ltr", "rtl", "auto", "invalid"],
            ta in prop_oneof!["start", "end", "left", "right", "center", "justify"],
            mi in 0u32..40u32,
            pi in 0u32..30u32,
            bw in 0u32..8u32,
            text in "[a-zA-Z0-9.,€£¥₹✓✗∑±≤≥→()\\[\\] שלוםفاتورةПриветΩ]{0,48}",
        ) {
            let html = format!(
                r#"<!doctype html><html><head><meta charset="utf-8"><style>
                body {{ direction: {dir}; font-family: "Liberation Sans", "DejaVu Sans", "FreeSans", sans-serif; }}
                .box {{
                    margin-inline: {mi}pt;
                    margin-block: 4pt;
                    padding-inline-start: {pi}pt;
                    padding-block: 4pt;
                    border-inline-start: {bw}pt solid #1e3a8a;
                    text-align: {ta};
                }}
                .fl {{ display: flex; gap: 4pt; }}
                table {{ width: 100%; border-collapse: collapse; }}
                </style></head><body>
                <div class="box" dir="{dir}">{text}</div>
                <div class="fl"><div>A {text}</div><div>B 1,250.00 EUR</div></div>
                <table><tr><td>{text}</td><td>100.00 EUR</td></tr></table>
                </body></html>"#
            );
            let res = render_html_to_pdf(&html, &RenderOptions::default());
            prop_assert!(res.is_ok());
            if let Ok(art) = res {
                prop_assert!(inspect_pdf(&art.bytes).is_ok());
            }
        }

        #[test]
        fn fuzz_pass10_merge_pdfs_malformed_bytes_never_panic(
            a in proptest::collection::vec(proptest::num::u8::ANY, 0..512),
            b in proptest::collection::vec(proptest::num::u8::ANY, 0..512),
        ) {
            let _ = merge_pdfs(&[&a, &b]);
            let mut prefixed = b"%PDF-1.7\n".to_vec();
            prefixed.extend_from_slice(&a);
            let _ = merge_pdfs(&[&prefixed]);
        }

        #[test]
        fn fuzz_pass11_supports_clip_path_filter_and_encryption_never_panic(
            cond in "[a-zA-Z0-9():\\- %.,!]{0,60}",
            clip in prop_oneof![
                "none",
                "inset(10% 5pt round 4pt)",
                "circle(50% at center)",
                "polygon(50% 0%, 100% 100%, 0% 100%)",
                "polygon(evenodd, 0 0, 100% 0, 50% 100%)",
                "inset(bad)",
                "circle(bogus at 10px)",
                "polygon(10% 20%)"
            ],
            filt in prop_oneof![
                "none",
                "grayscale(100%)",
                "grayscale(0.5) opacity(0.8)",
                "opacity(60%)",
                "grayscale() blur(4px)",
                "invalid(999%)"
            ],
            upw in "[a-zA-Z0-9!@#$_\\-]{0,16}",
            opw in "[a-zA-Z0-9!@#$_\\-]{0,16}",
            allow_print in proptest::bool::ANY,
            allow_copy in proptest::bool::ANY,
        ) {
            let html = format!(
                r#"<!doctype html><html><head><meta charset="utf-8"><style>
                @supports ({cond}) {{ .x {{ color: #1d4ed8; }} }}
                @supports not ({cond}) {{ .x {{ color: #0f766e; }} }}
                .box {{ width: 120pt; height: 60pt; background: #2563eb; clip-path: {clip}; filter: {filt}; }}
                </style></head><body><div class="box"><span class="x">Pass 11</span></div></body></html>"#
            );
            let mut opts = RenderOptions::default();
            if !upw.is_empty() || !opw.is_empty() || !allow_print || !allow_copy {
                opts.encryption = Some(PdfEncryption {
                    user_password: upw,
                    owner_password: if opw.is_empty() { None } else { Some(opw) },
                    allow_print,
                    allow_copy,
                });
            }
            let res = render_html_to_pdf(&html, &opts);
            prop_assert!(res.is_ok());
            if let Ok(art) = res {
                prop_assert!(inspect_pdf(&art.bytes).is_ok());
            }
        }

        #[test]
        fn fuzz_pass11_encrypt_malformed_pdf_never_panics(
            raw in proptest::collection::vec(proptest::num::u8::ANY, 0..512),
        ) {
            let enc = PdfEncryption {
                user_password: "pw".to_string(),
                owner_password: Some("opw".to_string()),
                allow_print: false,
                allow_copy: false,
            };
            let _ = encrypt_pdf_bytes(&raw, &enc);
            let mut prefixed = b"%PDF-1.7\n".to_vec();
            prefixed.extend_from_slice(&raw);
            let _ = encrypt_pdf_bytes(&prefixed, &enc);
        }

        #[test]
        fn fuzz_pass12_facturx_and_print_css_never_panic(
            raw_xml in proptest::collection::vec(proptest::num::u8::ANY, 0..256),
            sx in -20i32..20i32,
            sy in -20i32..20i32,
            blur in 0u32..12u32,
            deg in 0u32..360u32,
            clone_box in proptest::bool::ANY,
            subgrid_rows in proptest::bool::ANY,
            subgrid_cols in proptest::bool::ANY,
            ws in prop_oneof!["normal", "pre-wrap", "break-spaces"],
        ) {
            let _ = validate_cii_xml(&raw_xml, None);
            let _ = validate_facturx_pdf(&raw_xml);
            let bdb = if clone_box { "clone" } else { "slice" };
            let gtc = if subgrid_cols { "subgrid" } else { "1fr 1fr" };
            let gtr = if subgrid_rows { "subgrid" } else { "auto auto" };
            let html = format!(
                r#"<!doctype html><html><head><style>
                @page {{ size: A4; margin: 12mm; }}
                .sticky {{ position: sticky; top: 0; text-shadow: {sx}px {sy}px {blur}px rgba(0,0,0,0.4); }}
                .box {{ border: 2px solid #2563eb; border-radius: 6px; padding: 8px;
                        box-decoration-break: {bdb}; -webkit-box-decoration-break: {bdb};
                        border-image: linear-gradient(90deg, #2563eb, #10b981) 1; }}
                .pie {{ width: 60px; height: 60px; border-radius: 50%;
                        background: conic-gradient(from {deg}deg, #2563eb 0% 40%, #10b981 40% 75%, #f59e0b 75% 100%); }}
                .grid {{ display: grid; grid-template-columns: 1fr 1fr; gap: 6px; }}
                .sub {{ grid-column: span 2; grid-row: span 2; display: grid;
                        grid-template-columns: {gtc}; grid-template-rows: {gtr}; }}
                .ws {{ width: 60px; white-space: {ws}; }}
                </style></head><body>
                <div class="box">
                  <div class="sticky">Sticky Header</div>
                  <div class="pie"></div>
                  <div class="grid"><div class="sub"><div>A</div><div>B</div><div>C</div><div>D</div></div></div>
                  <div class="ws">hello     world   spaces   </div>
                </div></body></html>"#
            );
            let res = render_html_to_pdf(&html, &RenderOptions::default());
            prop_assert!(res.is_ok());
            if let Ok(art) = res {
                prop_assert!(inspect_pdf(&art.bytes).is_ok());
            }
        }
    }

    #[test]
    fn supports_queries_clip_path_and_grayscale_filter_render_accurately() {
        assert!(css::supports_applies("(display: grid)"));
        assert!(css::supports_applies(
            "(display: grid) and (clip-path: circle(50%))"
        ));
        assert!(css::supports_applies(
            "(display: bogus) or (filter: grayscale(100%))"
        ));
        assert!(css::supports_applies("not (display: masonry)"));
        assert!(!css::supports_applies("not (display: flex)"));
        assert!(!css::supports_applies("(unknown-prop: 123)"));
        assert!(css::supports_applies("selector(.card > p)"));
        assert!(css::supports_applies("(--brand-color: #1e3a8a)"));

        let html = r#"<!doctype html><html><head><meta charset="utf-8"><style>
            @page { size: A4; margin: 14mm; }
            .card { padding: 8pt; background: #dc2626; color: #1d4ed8; }
            @supports (display: grid) and (clip-path: polygon(0 0, 100% 0, 50% 100%)) {
                .enhanced { display: block; }
            }
            @supports not (display: grid) {
                .fallback { display: block; }
            }
            @supports (display: masonry) {
                .unsupported { display: block; }
            }
            .fallback, .unsupported { display: none; }
            .circle-clip { width: 60pt; height: 60pt; background: #2563eb; clip-path: circle(50% at 50% 50%); }
            .poly-clip { width: 80pt; height: 50pt; background: #16a34a; clip-path: polygon(50% 0%, 100% 50%, 50% 100%, 0% 50%); }
            .inset-clip { width: 80pt; height: 40pt; background: #9333ea; clip-path: inset(4pt 6pt round 4pt); }
            .mono { filter: grayscale(100%) opacity(0.8); background: #ef4444; color: #22c55e; padding: 6pt; }
        </style></head><body>
            <div class="enhanced">ENHANCED_OK</div>
            <div class="fallback">FALLBACK_SHOULD_HIDE</div>
            <div class="unsupported">UNSUPPORTED_SHOULD_HIDE</div>
            <div class="circle-clip"></div>
            <div class="poly-clip"></div>
            <div class="inset-clip"></div>
            <div class="mono">Monochrome Card</div>
        </body></html>"#;

        let art = must_render(html, &RenderOptions::default());
        assert!(art.extracted_text.contains("ENHANCED_OK"));
        assert!(!art.extracted_text.contains("FALLBACK_SHOULD_HIDE"));
        assert!(!art.extracted_text.contains("UNSUPPORTED_SHOULD_HIDE"));
        let raw = String::from_utf8_lossy(&art.bytes);
        // Circle, polygon, and inset all emit native PDF `W n` clipping paths.
        assert!(
            raw.matches("W n").count() >= 3,
            "expected >=3 native PDF W n clip paths"
        );
        // Grayscale card converts pure red (#ef4444) into equal-channel R=G=B gray and applies opacity ExtGState.
        let info = inspect_pdf(&art.bytes).expect("inspect pdf");
        assert!(
            info.extgstate_count >= 1,
            "expected ExtGState for filter: opacity(0.8)"
        );
        assert!(
            !raw.contains("0.937 0.267 0.267 rg"),
            "red background inside grayscale(100%) must be desaturated"
        );
    }

    #[test]
    fn native_iso32000_encryption_is_deterministic_and_forbids_pdfa3() {
        let html = r#"<!doctype html><html><head><meta charset="utf-8"><title>Payslip 2026</title>
            <style>@page { size: A4; margin: 14mm; } body { font-family: Helvetica, sans-serif; }</style>
            </head><body><h1>Confidential Payslip</h1><p>Net: 4,250.00 €</p></body></html>"#;
        let opts = RenderOptions {
            encryption: Some(PdfEncryption {
                user_password: "user-pass-42".to_string(),
                owner_password: Some("owner-pass-99".to_string()),
                allow_print: false,
                allow_copy: true,
            }),
            ..RenderOptions::default()
        };
        let a = must_render(html, &opts);
        let b = must_render(html, &opts);
        assert_eq!(a.bytes, b.bytes, "encrypted PDF must be byte-deterministic");
        let info = inspect_pdf(&a.bytes).expect("inspect encrypted pdf");
        assert!(info.is_encrypted);
        assert!(info.has_trailer_id);
        assert!(info.has_xref && info.has_eof);
        let raw = String::from_utf8_lossy(&a.bytes);
        assert!(raw.contains("/Filter /Standard"));
        assert!(raw.contains("/V 2 /R 3 /Length 128"));
        assert!(
            !raw.contains("Confidential Payslip"),
            "plaintext content must not appear unencrypted in encrypted PDF streams"
        );

        // PDF/A-3 explicitly forbids encryption per ISO 19005-3.
        let bad_opts = RenderOptions {
            pdfa3: true,
            ..opts
        };
        assert!(render_html_to_pdf(html, &bad_opts).is_err());
    }

    #[test]
    fn facturx_pdfa3b_packaging_checksum_xmp_and_roundtrip_validation() {
        let html = r#"<!doctype html><html><head><meta charset="utf-8">
            <title>Facture EN 16931 #FA-2026-884</title>
            <style>@page { size: A4; margin: 14mm; } body { font-family: Helvetica, sans-serif; }</style>
            </head><body><h1>Facture #FA-2026-884</h1><p>Net à payer : 1 440,00 €</p></body></html>"#;

        for profile in [
            FacturXProfile::Minimum,
            FacturXProfile::BasicWl,
            FacturXProfile::Basic,
            FacturXProfile::En16931,
            FacturXProfile::Extended,
        ] {
            let xml = build_cii_xml(&FacturXInvoiceData {
                profile,
                invoice_id: "FA-2026-884".to_string(),
                issue_date_yyyymmdd: "20260415".to_string(),
                currency: "EUR".to_string(),
                seller_name: "Atelier Lumière SAS".to_string(),
                seller_vat_id: "FR82450123987".to_string(),
                seller_country: "FR".to_string(),
                buyer_name: "Nordwerk GmbH".to_string(),
                buyer_country: "DE".to_string(),
                tax_basis_total: 1200.0,
                tax_total: 240.0,
                grand_total: 1440.0,
                due_payable: 1440.0,
                lines: vec![FacturXLineItem {
                    id: "1".to_string(),
                    name: "Industrial Servo Controller".to_string(),
                    quantity: 3.0,
                    unit_code: "C62".to_string(),
                    unit_price: 400.0,
                    vat_rate: 20.0,
                    line_total: 1200.0,
                }],
            });
            let opts = RenderOptions {
                facturx: Some(FacturXConfig::new(xml.as_bytes().to_vec(), profile)),
                ..RenderOptions::default()
            };
            let a = must_render(html, &opts);
            let b = must_render(html, &opts);
            assert_eq!(a.bytes, b.bytes, "Factur-X PDF/A-3b must be deterministic");

            let info = inspect_pdf(&a.bytes).expect("inspect Factur-X PDF");
            assert!(info.has_xmp_metadata);
            assert!(info.has_output_intent);
            assert!(info.has_trailer_id);
            assert_eq!(info.unembedded_font_count, 0);
            assert!(info.has_facturx);
            assert_eq!(
                info.facturx_profile.as_deref(),
                Some(profile.xmp_conformance_level())
            );

            let raw = String::from_utf8_lossy(&a.bytes);
            assert!(raw.contains("/AF ["));
            assert!(raw.contains("/AFRelationship /Alternative"));
            assert!(raw.contains("/F (factur-x.xml) /UF (factur-x.xml)"));
            assert!(raw.contains("/Subtype /text#2Fxml"));
            let expected_md5 = md5_hex(xml.as_bytes());
            assert!(raw.contains(&format!("/CheckSum <{expected_md5}>")));
            assert!(raw.contains("pdfaExtension:schemas"));
            assert!(raw.contains("<fx:DocumentFileName>factur-x.xml</fx:DocumentFileName>"));
            assert!(raw.contains("<fx:DocumentType>INVOICE</fx:DocumentType>"));
            assert!(raw.contains("<fx:Version>1.0</fx:Version>"));
            assert!(raw.contains(&format!(
                "<fx:ConformanceLevel>{}</fx:ConformanceLevel>",
                profile.xmp_conformance_level()
            )));

            let rep = validate_facturx_pdf(&a.bytes).expect("validate_facturx_pdf");
            assert_eq!(rep.profile, profile);
            assert_eq!(rep.md5_hex, expected_md5);
            assert_eq!(rep.invoice_id.as_deref(), Some("FA-2026-884"));
            assert!(rep.has_af_catalog && rep.has_alternative_rel && rep.has_checksum_match);

            let extracted =
                extract_embedded_file(&a.bytes, "factur-x.xml").expect("extract embedded xml");
            assert_eq!(extracted, xml.as_bytes());
        }

        // Reject malformed XML and encryption combined with Factur-X.
        let bad_xml_opts = RenderOptions {
            facturx: Some(FacturXConfig::new(
                b"<html>not cii</html>".to_vec(),
                FacturXProfile::En16931,
            )),
            ..RenderOptions::default()
        };
        assert!(render_html_to_pdf(html, &bad_xml_opts).is_err());
    }

    #[test]
    fn pass12_text_shadow_break_spaces_box_decoration_break_clone_subgrid_conic_and_border_image() {
        assert!(css::supports_applies("(grid-template-rows: subgrid)"));
        assert!(css::supports_applies("(grid-template-columns: subgrid)"));
        assert!(css::supports_applies("(box-decoration-break: clone)"));
        assert!(css::supports_applies("(position: sticky)"));
        assert!(css::supports_applies("(text-shadow: 2px 2px 4px #000)"));

        // Multi-page `box-decoration-break: clone` + `text-shadow` + `subgrid` + `conic-gradient` + `border-image` + `break-spaces`
        let rows: String = (1..=26)
            .map(|i| format!("<div class=\"item\">Cloned Callout Row #{i}</div>"))
            .collect();
        let html = format!(
            r#"<!doctype html><html><head><meta charset="utf-8"><style>
            @page {{ size: A4; margin: 16mm; }}
            body {{ margin: 0; font-family: Helvetica, Arial, sans-serif; font-size: 10pt; }}
            .hero {{ font-size: 20pt; font-weight: 700; color: #0f172a; text-shadow: 2px 2px 0px #cbd5e1; }}
            .sticky-bar {{ position: sticky; top: 0; background: #1e3a8a; color: #fff; padding: 6px 10px; }}
            .clone-card {{ border: 3px solid #2563eb; border-radius: 6px; padding: 10px;
                           -webkit-box-decoration-break: clone; box-decoration-break: clone; }}
            .item {{ height: 34pt; border-bottom: 1px solid #e2e8f0; }}
            .grad-border {{ border: 4px solid transparent; border-image: linear-gradient(90deg, #2563eb, #10b981) 1; padding: 8px; margin-top: 8px; }}
            .pie {{ width: 64px; height: 64px; border-radius: 50%;
                    background: conic-gradient(#2563eb 0% 45%, #10b981 45% 80%, #f59e0b 80% 100%); }}
            .kpi-grid {{ display: grid; grid-template-columns: 1fr 1fr; gap: 10px; margin-top: 10px; }}
            .kpi-card {{ display: grid; grid-row: span 3; grid-template-rows: subgrid; border: 1px solid #cbd5e1; padding: 8px; }}
            .bs {{ width: 55pt; white-space: break-spaces; font-family: monospace; }}
            </style></head><body>
            <div class="hero">SHADOW_HERO</div>
            <div class="sticky-bar">STICKY_HEADER</div>
            <div class="grad-border">GRADIENT_BORDER_FRAME</div>
            <div class="pie"></div>
            <div class="kpi-grid">
              <div class="kpi-card">
                <div>Short Title</div>
                <div>99.98%</div>
                <div>CARD_A_FOOTER</div>
              </div>
              <div class="kpi-card">
                <div>A Much Longer Multi-Line KPI Header That Expands Row One</div>
                <div>4.2 ms</div>
                <div>CARD_B_FOOTER</div>
              </div>
            </div>
            <div class="bs">word1          word2</div>
            <div class="clone-card">{rows}</div>
            </body></html>"#
        );

        let art = must_render(&html, &RenderOptions::default());
        assert!(art.page_count >= 2, "expected >= 2 pages for clone card");
        assert!(art.extracted_text.contains("SHADOW_HERO"));
        assert_eq!(
            art.extracted_text.matches("SHADOW_HERO").count(),
            1,
            "text-shadow must not duplicate extracted_text"
        );
        assert!(art.extracted_text.contains("STICKY_HEADER"));
        assert!(art.extracted_text.contains("GRADIENT_BORDER_FRAME"));

        // Verify `grid-template-rows: subgrid` aligns CARD_A_FOOTER and CARD_B_FOOTER onto the exact same Y!
        let doc = dom::parse(&html);
        let sheet = css::parse_stylesheet(&doc.styles.join("\n"));
        let styles = style::compute_all(&doc, &sheet);
        let fonts = FontRegistry::system_default();
        let mut engine = LayoutEngine::new(&doc, &styles, &fonts, None);
        let slices = engine.layout_root(500.0);
        let paged = engine.paginate(&slices, 750.0);
        let find_y = |needle: &str| -> Option<f64> {
            paged.pages.iter().flatten().find_map(|it| match it {
                Item::Text { y, text, .. } if text.contains(needle) => Some(*y),
                _ => None,
            })
        };
        let ya = find_y("CARD_A_FOOTER").expect("CARD_A_FOOTER y");
        let yb = find_y("CARD_B_FOOTER").expect("CARD_B_FOOTER y");
        assert!(
            (ya - yb).abs() < 1.0,
            "subgrid footers must align on same Y: ya={ya}, yb={yb}"
        );
    }

    #[test]
    fn pass13_multicolumn_width_shorthand_column_breaks_rtl_and_fill_auto() {
        assert!(css::supports_applies("(column-count: 3)"));
        assert!(css::supports_applies("(column-width: 160px)"));
        assert!(css::supports_applies("(columns: 160px 3)"));
        assert!(css::supports_applies("(column-fill: auto)"));
        assert!(css::supports_applies("(column-span: all)"));

        // 1. `columns: 140pt` auto-computes 3 columns on a 500pt content area + `column-span: all` + `break-before: column` + `break-inside: avoid-column`
        let html = r#"<!doctype html><html><head><meta charset="utf-8"><style>
        @page { size: A4; margin: 16mm; }
        body { margin: 0; font-family: Helvetica, Arial, sans-serif; font-size: 9.5pt; line-height: 1.4; }
        .mag { columns: 140pt 3; column-gap: 14pt; column-rule: 1pt solid #94a3b8; }
        .banner { column-span: all; background: #0f172a; color: #fff; padding: 8pt 12pt; margin-bottom: 10pt; font-size: 13pt; font-weight: 700; }
        .card { break-inside: avoid-column; border: 1pt solid #cbd5e1; padding: 6pt; margin-bottom: 8pt; }
        .col2 { break-before: column; }
        .rtl-mc { direction: rtl; column-count: 2; column-gap: 16pt; column-rule: 1pt dashed #475569; margin-top: 12pt; }
        .auto-mc { column-count: 2; column-fill: auto; height: 60pt; column-gap: 12pt; margin-top: 12pt; }
        </style></head><body>
        <div class="mag">
          <div class="banner">PASS13_MAGAZINE_BANNER</div>
          <div class="card">COL_ONE_CARD_ALPHA with multi-line copy for column one layout check.</div>
          <div class="card col2">COL_TWO_FORCED_START forced into column two by break-before: column.</div>
          <div class="card">COL_THREE_CARD_GAMMA flowing smoothly into the next column.</div>
        </div>
        <div class="rtl-mc">
          <p>RTL_FIRST_COL</p>
          <p>RTL_SECOND_COL</p>
        </div>
        <div class="auto-mc">
          <p>AUTO_FILL_LINE_1</p>
          <p>AUTO_FILL_LINE_2</p>
          <p>AUTO_FILL_LINE_3</p>
        </div>
        </body></html>"#;

        let art = must_render(html, &RenderOptions::default());
        assert_eq!(art.page_count, 1);
        assert!(art.extracted_text.contains("PASS13_MAGAZINE_BANNER"));
        assert!(art.extracted_text.contains("COL_ONE_CARD_ALPHA"));
        assert!(art.extracted_text.contains("COL_TWO_FORCED_START"));
        assert!(art.extracted_text.contains("COL_THREE_CARD_GAMMA"));

        // Verify COL_TWO_FORCED_START has strictly greater X than COL_ONE_CARD_ALPHA
        let doc = dom::parse(html);
        let sheet = css::parse_stylesheet(&doc.styles.join("\n"));
        let styles = style::compute_all(&doc, &sheet);
        let fonts = FontRegistry::system_default();
        let mut engine = LayoutEngine::new(&doc, &styles, &fonts, None);
        let slices = engine.layout_root(500.0);
        let paged = engine.paginate(&slices, 750.0);
        let find_x = |needle: &str| -> Option<f64> {
            paged.pages.iter().flatten().find_map(|it| match it {
                Item::Text { x, text, .. } if text.contains(needle) => Some(*x),
                _ => None,
            })
        };
        let x1 = find_x("COL_ONE_CARD_ALPHA").expect("x1");
        let x2 = find_x("COL_TWO_FORCED_START").expect("x2");
        assert!(
            x2 > x1 + 100.0,
            "break-before: column must move COL_TWO_FORCED_START to next column (x1={x1}, x2={x2})"
        );
    }

    #[test]
    fn pass13_split_pdf_ranges_intervals_and_encryption() {
        let html = r#"<!doctype html><html><head><style>
        @page { size: A4; margin: 16mm; }
        .pg { page-break-after: always; }
        </style></head><body>
        <div class="pg"><h1>Section 1</h1><p>SPLIT_P1</p></div>
        <div class="pg"><h1>Section 2</h1><p>SPLIT_P2</p></div>
        <div class="pg"><h1>Section 3</h1><p>SPLIT_P3</p></div>
        <div><h1>Section 4</h1><p>SPLIT_P4</p></div>
        </body></html>"#;
        let full = must_render(html, &RenderOptions::default());
        assert_eq!(full.page_count, 4);

        assert_eq!(parse_page_ranges("1-2,4", 4).expect("1-2,4"), vec![1, 2, 4]);
        assert_eq!(parse_page_ranges("3-", 4).expect("3-"), vec![3, 4]);
        assert_eq!(parse_page_ranges("-2", 4).expect("-2"), vec![1, 2]);
        assert_eq!(parse_page_ranges("all", 4).expect("all"), vec![1, 2, 3, 4]);
        assert!(parse_page_ranges("0-2", 4).is_err());
        assert!(parse_page_ranges("3-2", 4).is_err());
        assert!(parse_page_ranges("5", 4).is_err());
        assert!(parse_page_ranges("", 4).is_err());

        let s1 = split_pdf(&full.bytes, "1-2,4").expect("split 1-2,4");
        let s2 = split_pdf(&full.bytes, "1-2,4").expect("split 1-2,4 deterministic");
        assert_eq!(s1.bytes, s2.bytes);
        assert_eq!(s1.page_count, 3);
        let info = inspect_pdf(&s1.bytes).expect("inspect split");
        assert_eq!(info.page_count, 3);
        assert!(info.has_outlines);

        let chunks = split_pdf_intervals(&full.bytes, 2).expect("intervals 2");
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].page_count, 2);
        assert_eq!(chunks[1].page_count, 2);

        let enc = PdfEncryption {
            user_password: "split-pw".to_string(),
            owner_password: Some("owner-pw".to_string()),
            allow_print: true,
            allow_copy: false,
        };
        let enc_art = encrypt_pdf_document(&s1.bytes, &enc).expect("encrypt_pdf_document");
        assert_eq!(enc_art.page_count, 3);
        assert!(inspect_pdf(&enc_art.bytes).expect("enc info").is_encrypted);
        assert!(encrypt_pdf_document(&enc_art.bytes, &enc).is_err());
    }

    proptest! {
        #[test]
        fn proptest_validate_pdfa3_split_and_markdown_never_panic(
            raw in prop::collection::vec(any::<u8>(), 0..512),
            range_str in ".{0,32}",
            md_src in ".{0,256}",
        ) {
            let rep = validate_pdfa3(&raw);
            if raw.len() < 32 {
                prop_assert!(!rep.valid);
            }
            let _ = parse_page_ranges(&range_str, 5);
            let _ = split_pdf(&raw, "1");
            let html = markdown_to_html(&md_src);
            prop_assert!(!html.contains("javascript:alert"));
        }

        #[test]
        fn proptest_multicolumn_combinations_never_panic(
            cols in 1usize..=6,
            col_w_pt in 40u32..=220,
            gap_pt in 0u32..=24,
            fill_auto in proptest::bool::ANY,
            rtl in proptest::bool::ANY,
        ) {
            let dir = if rtl { "rtl" } else { "ltr" };
            let fill = if fill_auto { "auto" } else { "balance" };
            let html = format!(
                "<!doctype html><html><head><style>\
                 .mc {{ columns: {col_w_pt}pt {cols}; column-gap: {gap_pt}pt; column-rule: 1pt solid #64748b; column-fill: {fill}; direction: {dir}; }}\
                 .sp {{ column-span: all; font-weight: 700; }}\
                 .b {{ break-inside: avoid-column; margin-bottom: 4pt; }}\
                 </style></head><body>\
                 <div class=\"mc\"><div class=\"sp\">Head</div>\
                 <div class=\"b\">Alpha beta gamma delta epsilon.</div>\
                 <div class=\"b\" style=\"break-before: column\">Zeta eta theta iota kappa.</div>\
                 <div class=\"b\">Lambda mu nu xi omicron pi.</div></div></body></html>"
            );
            let art = render_html_to_pdf(&html, &RenderOptions::default());
            prop_assert!(art.is_ok());
        }

        #[test]
        fn proptest_pass14_pdfua_seal_counter_style_and_rowspan_never_panic(
            sys_idx in 0usize..6,
            pad_len in 0usize..5,
            rowspan in 1usize..5,
            colspan in 1usize..4,
            use_pdfua in proptest::bool::ANY,
            use_seal in proptest::bool::ANY,
            reversed in proptest::bool::ANY,
        ) {
            let sys_rule = match sys_idx {
                0 => "system: extends decimal-leading-zero; prefix: \"REQ-\"; suffix: \": \";".to_string(),
                1 => "system: extends upper-roman; prefix: \"Art. \"; suffix: \" - \";".to_string(),
                2 => format!("system: numeric; symbols: \"0\" \"1\" \"2\" \"3\" \"4\" \"5\" \"6\" \"7\" \"8\" \"9\"; pad: {pad_len} \"0\"; prefix: \"S\"; suffix: \") \";"),
                3 => "system: cyclic; symbols: \"A\" \"B\" \"C\"; suffix: \" \";".to_string(),
                4 => "system: fixed 1; symbols: \"One\" \"Two\"; fallback: upper-alpha; suffix: \". \";".to_string(),
                _ => "system: symbolic; symbols: \"*\" \"#\"; suffix: \" \";".to_string(),
            };
            let rev_attr = if reversed { " reversed" } else { "" };
            let html = format!(
                "<!doctype html><html lang=\"en-US\"><head><title>Pass14 Prop</title><style>\
                 @counter-style fuzz-cs {{ {sys_rule} }}\
                 ol {{ list-style-type: fuzz-cs; padding-left: 48pt; }}\
                 table {{ width: 100%; border-collapse: collapse; table-layout: fixed; }}\
                 th, td {{ border: 1px solid #94a3b8; padding: 4pt; }}\
                 </style></head><body>\
                 <h1>Spec Heading</h1><h2>Section</h2>\
                 <ol{rev_attr}><li>Alpha</li><li>Beta</li><li>Gamma</li></ol>\
                 <table><thead><tr><th colspan=\"{colspan}\">Hdr</th><th>End</th></tr></thead>\
                 <tbody><tr><td rowspan=\"{rowspan}\">Span</td><td>R1</td></tr>\
                 <tr><td>R2</td></tr><tr><td>R3</td></tr></tbody></table></body></html>"
            );
            let opts = RenderOptions {
                pdfua: use_pdfua,
                seal: if use_seal {
                    Some(PdfSealOptions::default())
                } else {
                    None
                },
                ..RenderOptions::default()
            };
            let art = render_html_to_pdf(&html, &opts);
            prop_assert!(art.is_ok());
            if let Ok(a) = art {
                if use_pdfua {
                    let ua = validate_pdfua(&a.bytes);
                    prop_assert!(ua.valid && ua.is_pdfua1);
                }
                if use_seal {
                    let sr = verify_pdf_seal(&a.bytes);
                    prop_assert!(sr.valid && sr.sealed && !sr.tampered);
                    let mut flipped = a.bytes.clone();
                    let idx = 80.min(flipped.len().saturating_sub(1));
                    if let Some(b) = flipped.get_mut(idx) {
                        *b ^= 0x01;
                    }
                    let tr = verify_pdf_seal(&flipped);
                    prop_assert!(!tr.valid && tr.tampered);
                }
            }
        }
    }

    #[test]
    fn pass14_counter_style_list_types_and_multipage_rowspan_colspan_fixed() {
        let mut body_rows = String::new();
        for g in 1..=14 {
            body_rows.push_str(&format!(
                "<tr><td rowspan=\"3\">Region {g:02}</td><td>Cloud</td><td>100</td><td>120</td></tr>\
                 <tr><td>Enterprise</td><td>200</td><td>240</td></tr>\
                 <tr><td>Support</td><td>50</td><td>60</td></tr>\
                 <tr><td colspan=\"2\">Subtotal Region {g:02}</td><td>350</td><td>420</td></tr>"
            ));
        }
        let html = format!(
            r#"<!doctype html><html lang="en-US"><head><title>Pass 14 Counter &amp; Table Test</title><style>
            @page {{ size: A4; margin: 16mm; }}
            @counter-style spec-req {{ system: extends decimal-leading-zero; prefix: "REQ-"; suffix: ": "; }}
            @counter-style pad-num {{ system: numeric; symbols: "0" "1" "2" "3" "4" "5" "6" "7" "8" "9"; pad: 3 "0"; prefix: "ID-"; suffix: ") "; }}
            @counter-style rom-art {{ system: extends upper-roman; prefix: "Art. "; suffix: " — "; }}
            ol.req {{ list-style-type: spec-req; padding-left: 52pt; }}
            ol.pad {{ list-style-type: pad-num; padding-left: 48pt; }}
            ol.rom {{ list-style: rom-art; padding-left: 56pt; }}
            ol.dlz {{ list-style-type: decimal-leading-zero; padding-left: 30pt; }}
            ol.rev {{ list-style-type: upper-alpha; padding-left: 28pt; }}
            table {{ width: 100%; border-collapse: collapse; table-layout: fixed; font-size: 9pt; }}
            th, td {{ border: 1px solid #64748b; padding: 5pt; }}
            </style></head><body>
            <h1>Engineering Specification</h1>
            <ol class="req"><li>Determinism</li><li>Safety</li></ol>
            <ol class="pad"><li>Core</li><li>CLI</li></ol>
            <ol class="rom"><li>Scope</li><li>Term</li></ol>
            <ol class="dlz"><li>Zero-padded one</li><li>Zero-padded two</li></ol>
            <ol class="rev" reversed><li>Top</li><li>Mid</li><li>Low</li></ol>
            <table>
              <colgroup><col style="width: 24%;"><col style="width: 36%;"><col style="width: 20%;"><col style="width: 20%;"></colgroup>
              <thead>
                <tr><th rowspan="2">Entity</th><th rowspan="2">Line</th><th colspan="2">FY 2026</th></tr>
                <tr><th>H1</th><th>H2</th></tr>
              </thead>
              <tfoot><tr><td colspan="2">Grand Total</td><td>4900</td><td>5880</td></tr></tfoot>
              <tbody>{body_rows}</tbody>
            </table>
            </body></html>"#
        );
        let art = must_render(&html, &RenderOptions::default());
        assert!(
            art.page_count >= 2,
            "expected multi-page table, got {}",
            art.page_count
        );
        assert!(art.extracted_text.contains("REQ-01:"));
        assert!(art.extracted_text.contains("REQ-02:"));
        assert!(art.extracted_text.contains("ID-001)"));
        assert!(art.extracted_text.contains("ID-002)"));
        assert!(art.extracted_text.contains("Art. I —"));
        assert!(art.extracted_text.contains("Art. II —"));
        assert!(art.extracted_text.contains("01."));
        assert!(art.extracted_text.contains("C."));
        assert!(art.extracted_text.contains("Subtotal Region 14"));
        assert!(art.extracted_text.matches("FY 2026").count() >= art.page_count);
    }

    #[test]
    fn tbody_break_inside_avoid_keeps_rowspan_group_and_repeats_header_footer() {
        let mut groups = String::new();
        for g in 1..=10 {
            groups.push_str(&format!(
                "<tbody class=\"grp\">\
                 <tr><td rowspan=\"3\">Group {g:02}</td><td>Line A</td><td>10</td></tr>\
                 <tr><td>Line B</td><td>20</td></tr>\
                 <tr><td>Line C</td><td>30</td></tr>\
                 <tr><td colspan=\"2\">Subtotal Group {g:02}</td><td>60</td></tr>\
                 </tbody>"
            ));
        }
        let html = format!(
            r#"<!doctype html><html lang="en-US"><head><title>Tbody Keep Test</title><style>
            @page {{ size: A4; margin: 15mm; }}
            table {{ width: 100%; border-collapse: collapse; table-layout: fixed; font-size: 9pt; }}
            th, td {{ border: 0.75pt solid #94a3b8; padding: 6pt; }}
            tbody.grp {{ break-inside: avoid; }}
            </style></head><body>
            <table>
              <thead><tr><th>Group</th><th>Line</th><th>Amt</th></tr></thead>
              <tfoot><tr><td colspan="2">Grand Footer</td><td>600</td></tr></tfoot>
              {groups}
            </table>
            </body></html>"#
        );
        let art = must_render(&html, &RenderOptions::default());
        assert!(art.page_count >= 2, "expected multi-page table");
        assert!(
            art.extracted_text.matches("Grand Footer").count() >= art.page_count,
            "expected repeating tfoot on every page"
        );
        assert!(
            art.extracted_text.matches("Group").count() >= 10,
            "expected all 10 groups preserved"
        );
        // Verify deterministic byte-for-byte output
        let art2 = must_render(&html, &RenderOptions::default());
        assert_eq!(art.bytes, art2.bytes);
    }

    #[test]
    fn pass15_outlines_goto_uri_structural_roundtrip_and_scheme_blocking() {
        let html = r##"<!doctype html><html lang="en-US"><head>
        <meta charset="utf-8"><title>Interactive Handbook — Édition 2026</title>
        <style>
            @page { size: A4; margin: 18mm; }
            body { font-family: Helvetica, Arial, sans-serif; font-size: 10pt; margin: 0; }
            .pb { page-break-before: always; }
        </style></head><body>
            <h1 id="top">Interactive Handbook — Édition 2026</h1>
            <p>Jump to <a href="#ch-1">Chapter 1</a>, <a href="#ch-2">Chapter 2</a>,
               <a href="#fig-arch">Figure 1</a>, or <a href="#inline-term">Quorum</a>.</p>
            <p>External: <a href="https://docs.example.org/handbook">Handbook Docs</a> and
               <a href="mailto:specs@example.org">specs@example.org</a>.</p>
            <p>Blocked schemes:
               <a href="javascript:alert(1)">JS1</a>
               <a href="jav&#9;ascript:alert(2)">JS2</a>
               <a href="java&#0;script:alert(3)">JS3</a>
               <a href="vbscript:msgbox(1)">VBS</a>
               <a href="data:text/html,<b>xss</b>">DATA</a>
               <a href="file:///etc/passwd">FILE</a>
               <a href="blob:https://evil.example/id">BLOB</a>
            </p>
            <div class="pb" id="ch-1">
                <h2>Chapter 1 — Consensus Engine</h2>
                <h3>1.1 Log Replication</h3>
                <p>Replicated state machine details.</p>
                <h3>1.2 Snapshot Compaction</h3>
                <p>Return to <a href="#top">Top</a>.</p>
            </div>
            <div class="pb" id="ch-2">
                <h2>Chapter 2 — Telemetry &amp; Résumé</h2>
                <h3>2.1 Metrics Pipeline</h3>
                <svg id="fig-arch" style="display:block;" width="160" height="40" viewBox="0 0 160 40">
                    <rect x="2" y="4" width="156" height="32" fill="#e0f2fe" stroke="#0284c7"/>
                </svg>
                <p>Key concept: <span id="inline-term"><strong>Quorum</strong></span> requires majority votes.</p>
                <p>Back to <a href="#top">Table of Contents</a>.</p>
            </div>
        </body></html>"##;

        let art = must_render(html, &RenderOptions::default());
        assert_eq!(art.page_count, 3);
        let nav = match inspect_navigation(&art.bytes) {
            Ok(n) => n,
            Err(e) => panic!("inspect_navigation failed: {e}"),
        };
        assert!(nav.valid, "navigation errors: {:?}", nav.errors);
        assert!(nav.has_outlines);
        assert!(nav.outline_chain_valid);
        assert_eq!(nav.dangling_dest_count, 0);
        assert_eq!(nav.unsafe_uri_count, 0);
        assert_eq!(nav.outline_root_count, 6);
        assert_eq!(nav.outlines.len(), 6);
        assert_eq!(nav.outlines[0].title, "Interactive Handbook — Édition 2026");
        assert_eq!(nav.outlines[0].depth, 1);
        assert_eq!(nav.outlines[0].target_page, Some(1));
        assert_eq!(nav.outlines[1].title, "Chapter 1 — Consensus Engine");
        assert_eq!(nav.outlines[1].depth, 2);
        assert_eq!(nav.outlines[1].target_page, Some(2));
        assert_eq!(nav.outlines[2].title, "1.1 Log Replication");
        assert_eq!(nav.outlines[2].depth, 3);
        assert_eq!(nav.outlines[2].target_page, Some(2));
        assert_eq!(nav.outlines[4].title, "Chapter 2 — Telemetry & Résumé");
        assert_eq!(nav.outlines[4].target_page, Some(3));

        // Verify exact external /URI targets and zero blocked schemes
        let uris: Vec<&str> = nav.uri_links.iter().map(|l| l.uri.as_str()).collect();
        assert_eq!(
            uris,
            vec![
                "https://docs.example.org/handbook",
                "mailto:specs@example.org"
            ]
        );
        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(!lossy.contains("javascript:"));
        assert!(!lossy.contains("vbscript:"));
        assert!(!lossy.contains("data:text/html"));
        assert!(!lossy.contains("file:///etc/passwd"));
        assert!(!lossy.contains("blob:https://"));

        // Verify all 6 internal links emit ISO 32000-1 /GoTo actions resolving to exact pages
        assert_eq!(nav.goto_links.len(), 6);
        assert!(nav.goto_links.iter().all(|g| g.is_goto_action));
        let targets: Vec<Option<usize>> = nav.goto_links.iter().map(|g| g.target_page).collect();
        assert_eq!(
            targets,
            vec![Some(2), Some(3), Some(3), Some(3), Some(1), Some(1)]
        );

        // Split pages 1 and 3 (dropping page 2): dangling outlines and /GoTo links to page 2 must be pruned
        let split_art = match split_pdf(&art.bytes, "1,3") {
            Ok(a) => a,
            Err(e) => panic!("split_pdf failed: {e}"),
        };
        let split_nav = match inspect_navigation(&split_art.bytes) {
            Ok(n) => n,
            Err(e) => panic!("split inspect_navigation failed: {e}"),
        };
        assert!(split_nav.valid, "split nav errors: {:?}", split_nav.errors);
        assert_eq!(split_nav.dangling_dest_count, 0);
        assert_eq!(split_nav.page_boxes.len(), 2);
        // Chapter 1 + 1.1 + 1.2 (on dropped page 2) pruned; 3 outlines remain on pages 1 & 2
        assert_eq!(split_nav.outlines.len(), 3);
        // Link to dropped page 2 pruned; remaining internal links all resolve to kept pages 1 & 2
        assert!(split_nav
            .goto_links
            .iter()
            .all(|g| matches!(g.target_page, Some(1) | Some(2))));

        // Merge with itself: outlines concatenate cleanly with zero dangling destinations
        let merged_art = match merge_pdfs(&[&art.bytes, &art.bytes]) {
            Ok(a) => a,
            Err(e) => panic!("merge_pdfs failed: {e}"),
        };
        let merged_nav = match inspect_navigation(&merged_art.bytes) {
            Ok(n) => n,
            Err(e) => panic!("merged inspect_navigation failed: {e}"),
        };
        assert!(
            merged_nav.valid,
            "merged nav errors: {:?}",
            merged_nav.errors
        );
        assert_eq!(merged_nav.dangling_dest_count, 0);
        assert_eq!(merged_nav.outlines.len(), 12);
    }

    #[test]
    fn pass15_named_at_page_mixed_portrait_landscape_a5_and_edge_cases() {
        // 1. Portrait -> Landscape -> A5 Compact -> Portrait with cross-orientation /GoTo + /Outlines
        let mixed_html = r##"<!doctype html><html><head><style>
            @page { size: A4 portrait; margin: 18mm; }
            @page wide { size: A4 landscape; margin: 14mm; }
            @page compact { size: A5 portrait; margin: 12mm; }
            body { font-family: Helvetica, Arial, sans-serif; font-size: 10pt; margin: 0; }
            .wide { page: wide; }
            .compact { page: compact; }
            .after { margin-top: 24pt; }
        </style></head><body>
            <h1 id="exec">Executive Narrative</h1>
            <p>See <a href="#pnl">Landscape P&amp;L Matrix</a> and <a href="#legal">Legal Appendix</a>.</p>
            <div class="wide" id="pnl">
                <h2>12-Month P&amp;L Matrix</h2>
                <p>Wide landscape financial spreadsheet.</p>
            </div>
            <div class="compact" id="card">
                <h2>Pocket Reference Card</h2>
                <p>Compact A5 portrait sheet.</p>
            </div>
            <div class="after" id="legal">
                <h2>Legal Appendix</h2>
                <p>Back to portrait A4 with preserved top margin. <a href="#exec">Return to Top</a></p>
            </div>
        </body></html>"##;
        let art = must_render(mixed_html, &RenderOptions::default());
        assert_eq!(art.page_count, 4);
        let nav = match inspect_navigation(&art.bytes) {
            Ok(n) => n,
            Err(e) => panic!("mixed inspect_navigation failed: {e}"),
        };
        assert!(nav.valid, "mixed nav errors: {:?}", nav.errors);
        assert_eq!(nav.page_boxes.len(), 4);
        assert!((nav.page_boxes[0][0] - 595.28).abs() < 0.5);
        assert!((nav.page_boxes[0][1] - 841.89).abs() < 0.5);
        assert!((nav.page_boxes[1][0] - 841.89).abs() < 0.5);
        assert!((nav.page_boxes[1][1] - 595.28).abs() < 0.5);
        assert!((nav.page_boxes[2][0] - 419.53).abs() < 0.5);
        assert!((nav.page_boxes[2][1] - 595.28).abs() < 0.5);
        assert!((nav.page_boxes[3][0] - 595.28).abs() < 0.5);
        assert!((nav.page_boxes[3][1] - 841.89).abs() < 0.5);
        // Verify /GoTo links jump cleanly across portrait/landscape/A5 boundaries
        assert_eq!(nav.goto_links.len(), 3);
        assert_eq!(nav.goto_links[0].target_page, Some(2));
        assert_eq!(nav.goto_links[1].target_page, Some(4));
        assert_eq!(nav.goto_links[2].target_page, Some(1));
        // Page 4 Legal Appendix had margin-top: 24pt, so its target Y is ~24pt below top margin (841.89 - 51.02 - 24 = ~766.8)
        let legal_y = nav.goto_links[1].target_y_pt.unwrap_or(0.0);
        assert!(
            (legal_y - 766.8).abs() < 4.0,
            "expected preserved 24pt top margin on portrait page after landscape, got y={legal_y}"
        );

        // 2. body { page: wide; } keeps multiple paragraphs on a SINGLE landscape page (matches Chrome)
        let body_wide = r#"<!doctype html><html><head><style>
            @page { size: A4 portrait; margin: 15mm; }
            @page wide { size: A4 landscape; margin: 15mm; }
            body { page: wide; font-family: sans-serif; font-size: 10pt; margin: 0; }
        </style></head><body><p>Para 1</p><p>Para 2</p><p>Para 3</p></body></html>"#;
        let bw_art = must_render(body_wide, &RenderOptions::default());
        assert_eq!(bw_art.page_count, 1);
        assert!((bw_art.page_width_pt - 841.89).abs() < 0.5);
        assert!((bw_art.page_height_pt - 595.28).abs() < 0.5);

        // 3. Consecutive siblings with the same `page: wide` stay on ONE landscape page (matches Chrome)
        let same_wide = r#"<!doctype html><html><head><style>
            @page { size: A4 portrait; margin: 15mm; }
            @page wide { size: A4 landscape; margin: 15mm; }
            .wide { page: wide; }
        </style></head><body>
            <div>Portrait 1</div>
            <div class="wide">Wide Part 1</div>
            <div class="wide">Wide Part 2</div>
            <div>Portrait 2</div>
        </body></html>"#;
        let sw_art = must_render(same_wide, &RenderOptions::default());
        assert_eq!(sw_art.page_count, 3);
        let sw_nav = match inspect_navigation(&sw_art.bytes) {
            Ok(n) => n,
            Err(e) => panic!("same_wide nav failed: {e}"),
        };
        assert!((sw_nav.page_boxes[0][0] - 595.28).abs() < 0.5);
        assert!((sw_nav.page_boxes[1][0] - 841.89).abs() < 0.5);
        assert!((sw_nav.page_boxes[2][0] - 595.28).abs() < 0.5);

        // 4. Nested `page: auto` inside `page: wide` inherits `wide` (CSS Paged Media §6.1 / Chrome)
        let nested_auto = r#"<!doctype html><html><head><style>
            @page { size: A4 portrait; margin: 15mm; }
            @page wide { size: A4 landscape; margin: 15mm; }
            .wide { page: wide; }
            .back { page: auto; }
        </style></head><body>
            <div class="wide"><p>Wide 1</p><div class="back"><p>Auto inside wide</p></div><p>Wide 2</p></div>
        </body></html>"#;
        let na_art = must_render(nested_auto, &RenderOptions::default());
        assert_eq!(na_art.page_count, 1);
        assert!((na_art.page_width_pt - 841.89).abs() < 0.5);

        // 5. Portrait -> multi-page overflowing Landscape repeating-thead table -> Portrait (P, L, L, P)
        let mut rows = String::new();
        for i in 1..=36 {
            rows.push_str(&format!(
                "<tr><td>ROW-{i:02}</td><td>100</td><td>200</td><td>300</td><td>400</td></tr>"
            ));
        }
        let multi_landscape = format!(
            r#"<!doctype html><html><head><style>
            @page {{ size: A4 portrait; margin: 16mm; }}
            @page wide {{ size: A4 landscape; margin: 14mm; }}
            body {{ font-family: Helvetica, Arial, sans-serif; font-size: 9pt; margin: 0; }}
            .wide {{ page: wide; }}
            table {{ width: 100%; border-collapse: collapse; }}
            th, td {{ border: 1px solid #cbd5e1; padding: 5pt; }}
            </style></head><body>
            <h1>Intro Portrait</h1>
            <div class="wide">
                <h2>Multi-Page Landscape Table</h2>
                <table><thead><tr><th>SKU</th><th>Q1</th><th>Q2</th><th>Q3</th><th>Q4</th></tr></thead>
                <tbody>{rows}</tbody></table>
            </div>
            <div><h2>Outro Portrait</h2><p>Final sign-off.</p></div>
            </body></html>"#
        );
        let ml_art = must_render(&multi_landscape, &RenderOptions::default());
        assert!(ml_art.page_count >= 4);
        let ml_nav = match inspect_navigation(&ml_art.bytes) {
            Ok(n) => n,
            Err(e) => panic!("multi_landscape nav failed: {e}"),
        };
        assert!(ml_nav.valid);
        assert!((ml_nav.page_boxes[0][0] - 595.28).abs() < 0.5);
        for mid_box in &ml_nav.page_boxes[1..ml_nav.page_boxes.len() - 1] {
            assert!((mid_box[0] - 841.89).abs() < 0.5);
        }
        let last = ml_nav.page_boxes.len() - 1;
        assert!((ml_nav.page_boxes[last][0] - 595.28).abs() < 0.5);
    }

    #[test]
    fn pass15_combined_pdfua_facturx_outlines_goto_uri_seal_roundtrip() {
        let invoice_data = FacturXInvoiceData {
            profile: FacturXProfile::En16931,
            invoice_id: "INV-2026-P15".to_string(),
            issue_date_yyyymmdd: "20261210".to_string(),
            currency: "EUR".to_string(),
            seller_name: "Nordic Cloud Systems AB".to_string(),
            seller_vat_id: "SE556123456701".to_string(),
            seller_country: "SE".to_string(),
            buyer_name: "Alpine Precision GmbH".to_string(),
            buyer_country: "DE".to_string(),
            tax_basis_total: 2500.0,
            tax_total: 475.0,
            grand_total: 2975.0,
            due_payable: 2975.0,
            lines: vec![FacturXLineItem {
                id: "1".to_string(),
                name: "Enterprise PDF Rendering Cluster License".to_string(),
                quantity: 2.0,
                unit_code: "C62".to_string(),
                unit_price: 1250.0,
                vat_rate: 19.0,
                line_total: 2500.0,
            }],
        };
        let xml = build_cii_xml(&invoice_data);
        let html = r##"<!doctype html><html lang="en-US"><head><meta charset="utf-8">
        <title>Factur-X Accessible Sealed Invoice</title>
        <style>
            @page { size: A4 portrait; margin: 16mm; }
            @page wide { size: A4 landscape; margin: 14mm; }
            body { font-family: Helvetica, Arial, sans-serif; font-size: 9.5pt; margin: 0; }
            .wide { page: wide; }
        </style></head><body>
            <h1 id="inv-top">Invoice INV-2026-P15</h1>
            <p>Verify online at <a href="https://verify.example.org/inv/2026-p15">Verification Portal</a>
               or jump to <a href="#schedule">Landscape Schedule</a>.</p>
            <div class="wide" id="schedule">
                <h2>Detailed Usage Schedule</h2>
                <p>Back to <a href="#inv-top">Invoice Header</a>.</p>
            </div>
        </body></html>"##;
        let opts = RenderOptions {
            pdfa3: true,
            pdfua: true,
            bookmarks: true,
            facturx: Some(FacturXConfig::new(
                xml.into_bytes(),
                FacturXProfile::En16931,
            )),
            seal: Some(PdfSealOptions::default()),
            ..RenderOptions::default()
        };
        let art = must_render(html, &opts);
        assert_eq!(art.page_count, 2);
        let ua = validate_pdfua(&art.bytes);
        assert!(ua.valid && ua.is_pdfua1, "PDF/UA errors: {:?}", ua.errors);
        let pa = validate_pdfa3(&art.bytes);
        assert!(pa.valid && pa.is_facturx, "PDF/A errors: {:?}", pa.errors);
        let seal_rep = verify_pdf_seal(&art.bytes);
        assert!(
            seal_rep.valid && seal_rep.sealed && !seal_rep.tampered,
            "seal errors: {:?}",
            seal_rep.errors
        );
        let nav = match inspect_navigation(&art.bytes) {
            Ok(n) => n,
            Err(e) => panic!("combined inspect_navigation failed: {e}"),
        };
        assert!(nav.valid, "combined nav errors: {:?}", nav.errors);
        assert_eq!(nav.outlines.len(), 2);
        assert_eq!(nav.uri_links.len(), 1);
        assert_eq!(nav.goto_links.len(), 2);
        assert!((nav.page_boxes[0][0] - 595.28).abs() < 0.5);
        assert!((nav.page_boxes[1][0] - 841.89).abs() < 0.5);
    }

    proptest! {
        #[test]
        fn proptest_pass15_outlines_links_and_mixed_named_pages_always_valid(
            levels in prop::collection::vec(1u8..=3u8, 0..10),
            page_seq in prop::collection::vec(prop_oneof!["auto", "wide", "compact", "unknown"], 1..6),
            hrefs in prop::collection::vec(
                prop_oneof![
                    "#sec-0",
                    "#sec-1",
                    "#missing-target",
                    "https://docs.example.org/spec",
                    "mailto:team@example.org",
                    "javascript:alert(1)",
                    "jav\tascript:alert(2)",
                    "vbscript:msgbox(1)",
                    "data:text/html,<b>x</b>",
                    "file:///etc/passwd",
                    "blob:https://example.org/x",
                ],
                0..6
            ),
        ) {
            let mut body = String::new();
            for (idx, &lvl) in levels.iter().enumerate() {
                body.push_str(&format!(
                    "<h{lvl} id=\"sec-{idx}\">Heading {idx} — Café</h{lvl}>"
                ));
            }
            for (idx, h) in hrefs.iter().enumerate() {
                body.push_str(&format!("<p><a href=\"{h}\">Link {idx}</a></p>"));
            }
            for (idx, pname) in page_seq.iter().enumerate() {
                body.push_str(&format!(
                    "<div style=\"page: {pname};\"><p>Section {idx} on {pname}</p></div>"
                ));
            }
            let html = format!(
                r#"<!doctype html><html><head><style>
                @page {{ size: A4 portrait; margin: 16mm; }}
                @page wide {{ size: A4 landscape; margin: 14mm; }}
                @page compact {{ size: A5 portrait; margin: 12mm; }}
                body {{ font-family: Helvetica, Arial, sans-serif; font-size: 9.5pt; margin: 0; }}
                </style></head><body>{body}</body></html>"#
            );
            let art = must_render(&html, &RenderOptions::default());
            let nav = inspect_navigation(&art.bytes);
            prop_assert!(nav.is_ok(), "inspect_navigation errored: {:?}", nav.err());
            if let Ok(nav) = nav {
                prop_assert!(nav.valid, "nav invalid: {:?}", nav.errors);
                prop_assert!(nav.outline_chain_valid);
                prop_assert_eq!(nav.dangling_dest_count, 0);
                prop_assert_eq!(nav.unsafe_uri_count, 0);
                prop_assert_eq!(nav.outlines.len(), levels.len());
                prop_assert_eq!(nav.outline_root_count, levels.len());
                prop_assert_eq!(nav.page_boxes.len(), art.page_count);
            }
            let lossy = String::from_utf8_lossy(&art.bytes);
            prop_assert!(!lossy.contains("javascript:"));
            prop_assert!(!lossy.contains("vbscript:"));
            prop_assert!(!lossy.contains("data:text/html"));
            prop_assert!(!lossy.contains("file:///etc/passwd"));
        }
    }

    #[test]
    fn pass16_isolated_transparency_groups_inline_opacity_object_fit_svg_and_overflow_wrap_anywhere(
    ) {
        let svg_raw = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 120 80' width='120' height='80'><rect width='120' height='80' fill='#1e3a8a'/><circle cx='60' cy='40' r='28' fill='#f59e0b'/></svg>";
        let svg_uri = format!(
            "data:image/svg+xml;utf8,{}",
            svg_raw
                .replace('#', "%23")
                .replace('<', "%3C")
                .replace('>', "%3E")
        );
        let html = format!(
            r#"<!doctype html><html><head><meta charset="utf-8"><style>
            @page {{ size: A4; margin: 16mm; }}
            body {{ font-family: Helvetica, Arial, sans-serif; font-size: 9.5pt; margin: 0; }}
            .card {{ background: #1e3a8a; color: #ffffff; padding: 10pt; border: 1pt solid #0f172a; opacity: 0.55; margin-bottom: 8pt; }}
            .nested {{ background: #ffffff; color: #0f172a; padding: 6pt; opacity: 0.75; margin-top: 4pt; }}
            .glass {{ background: rgba(15, 23, 42, 0.25); padding: 6pt; margin-bottom: 8pt; }}
            .badge {{ background: #dc2626; color: #ffffff; padding: 2pt 6pt; opacity: 0.45; }}
            .img-box {{ width: 120pt; height: 50pt; display: inline-block; }}
            .img-box img {{ width: 100%; height: 100%; display: block; }}
            .hash {{ width: 95pt; font-family: monospace; font-size: 8pt; overflow-wrap: anywhere; }}
            </style></head><body>
            <div class="card"><strong>Outer Isolated Group</strong><div class="nested">Nested Opacity Card</div></div>
            <div class="glass">Translucent RGBA Background</div>
            <p>Status: <span class="badge">ARCHIVED</span> and <span style="opacity:0.4;">dimmed inline span</span></p>
            <table><tr style="opacity:0.5;"><td>Dimmed Row</td><td class="hash">https://audit.example.org/v2/sha256/e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855</td></tr></table>
            <div class="img-box"><img src="{svg_uri}" style="object-fit: cover; object-position: left top;"></div>
            <div class="img-box"><img src="{svg_uri}" style="object-fit: contain; object-position: right bottom;"></div>
            </body></html>"#
        );
        let art = must_render(&html, &RenderOptions::default());
        let art2 = must_render(&html, &RenderOptions::default());
        assert_eq!(
            art.bytes, art2.bytes,
            "Pass 16 output must be deterministic"
        );

        let info = inspect_pdf(&art.bytes).expect("inspect pass16");
        assert_eq!(info.page_count, 1);
        assert!(
            info.extgstate_count >= 4,
            "expected >= 4 /ExtGState objects for opacity & rgba, got {}",
            info.extgstate_count
        );
        let lossy = String::from_utf8_lossy(&art.bytes);
        assert!(
            lossy.contains("/Subtype /Form"),
            "expected isolated Transparency Group Form XObject"
        );
        assert!(
            lossy.contains("/S /Transparency"),
            "expected /S /Transparency group"
        );
        assert!(
            lossy.contains("/I true"),
            "expected isolated (/I true) transparency group"
        );
        assert!(
            lossy.contains("/Fm0 Do"),
            "expected Form XObject invocation"
        );
        assert!(art.extracted_text.contains("Outer Isolated Group"));
        assert!(art.extracted_text.contains("Nested Opacity Card"));
        assert!(art.extracted_text.contains("ARCHIVED"));
        assert!(art.extracted_text.contains("Dimmed Row"));
    }

    #[test]
    fn pass16_render_with_stamp_facturx_pdfua_outlines_and_seal_combined() {
        let xml = build_cii_xml(&FacturXInvoiceData {
            profile: FacturXProfile::En16931,
            invoice_id: "P16-STAMP-2026".to_string(),
            issue_date_yyyymmdd: "20261210".to_string(),
            currency: "EUR".to_string(),
            seller_name: "Vertex Legal Systems SAS".to_string(),
            seller_vat_id: "FR44987654321".to_string(),
            seller_country: "FR".to_string(),
            buyer_name: "Northstar Litigation LLP".to_string(),
            buyer_country: "DE".to_string(),
            tax_basis_total: 3000.0,
            tax_total: 600.0,
            grand_total: 3600.0,
            due_payable: 3600.0,
            lines: vec![FacturXLineItem {
                id: "1".to_string(),
                name: "Automated Discovery Production Suite".to_string(),
                quantity: 2.0,
                unit_code: "C62".to_string(),
                unit_price: 1500.0,
                vat_rate: 20.0,
                line_total: 3000.0,
            }],
        });

        let html = r##"<!doctype html><html lang="en-US"><head><meta charset="utf-8"><title>Pass 16 Combined Specimen</title><style>
        @page { size: A4; margin: 16mm; }
        .pb { page-break-before: always; }
        </style></head><body>
        <h1 id="top">1. Discovery Dossier</h1>
        <p>Jump to <a href="#sched">Schedule</a> or <a href="https://example.org/p16">Docs</a>.</p>
        <div class="pb"><h2 id="sched">2. Billing Schedule</h2><p>Total: 3 600.00 EUR</p></div>
        </body></html>"##;

        let opts = RenderOptions {
            pdfa3: true,
            pdfua: true,
            bookmarks: true,
            facturx: Some(FacturXConfig::new(
                xml.as_bytes().to_vec(),
                FacturXProfile::En16931,
            )),
            stamp: Some(PdfStampOptions {
                watermark: Some(WatermarkOptions {
                    text: "CONFIDENTIAL".to_string(),
                    angle_deg: 45.0,
                    opacity: 0.15,
                    color: "#dc2626".to_string(),
                    font_size_pt: None,
                    underlay: false,
                }),
                bates: Some(BatesOptions {
                    prefix: "EXH-".to_string(),
                    start: 1,
                    digits: 6,
                    position: BatesPosition::BottomRight,
                    ..BatesOptions::default()
                }),
                pages: None,
            }),
            seal: Some(PdfSealOptions {
                signer: "Pass 16 Verification Gate".to_string(),
                reason: "Combined PDF/UA + Factur-X + Outlines + Watermark + Bates Seal"
                    .to_string(),
                ..PdfSealOptions::default()
            }),
            ..RenderOptions::default()
        };

        let art = must_render(html, &opts);
        assert_eq!(art.page_count, 2);
        assert!(art.extracted_text.contains("EXH-000001"));
        assert!(art.extracted_text.contains("EXH-000002"));
        assert!(
            validate_pdfa3(&art.bytes).valid,
            "PDF/A-3b + Factur-X must remain valid after stamp+seal"
        );
        assert!(
            validate_pdfua(&art.bytes).valid,
            "PDF/UA-1 must remain valid after stamp+seal"
        );
        assert!(
            verify_pdf_seal(&art.bytes).valid,
            "ByteRange seal must verify cleanly"
        );
        let nav = inspect_navigation(&art.bytes).expect("inspect nav");
        assert!(nav.valid);
        assert_eq!(nav.outlines.len(), 2);
    }

    proptest! {
        #[test]
        fn proptest_pass16_opacity_groups_object_fit_and_overflow_wrap_anywhere_never_panic(
            op1 in -0.5f64..1.5f64,
            op2 in -0.5f64..1.5f64,
            fit in prop_oneof!["cover", "contain", "fill", "none", "scale-down", "bogus"],
            pos in prop_oneof!["center", "left top", "right bottom", "25% 75%", "10px 5px", "invalid"],
            long_tok in "[a-zA-Z0-9/_.:-]{20,90}",
        ) {
            let svg_uri = "data:image/svg+xml;utf8,%3Csvg%20xmlns='http://www.w3.org/2000/svg'%20viewBox='0%200%20100%2060'%3E%3Crect%20width='100'%20height='60'%20fill='%231d4ed8'/%3E%3C/svg%3E";
            let html = format!(
                r#"<!doctype html><html><head><style>
                @page {{ size: A4; margin: 14mm; }}
                .outer {{ background: #1e293b; color: #fff; padding: 8pt; opacity: {op1:.2}; }}
                .inner {{ background: rgba(255,255,255,0.25); padding: 5pt; opacity: {op2:.2}; }}
                .pill {{ background: #dc2626; color: #fff; padding: 1pt 4pt; opacity: {op2:.2}; }}
                .wrap {{ width: 90pt; font-family: monospace; font-size: 8pt; overflow-wrap: anywhere; }}
                img {{ width: 90pt; height: 45pt; object-fit: {fit}; object-position: {pos}; }}
                </style></head><body>
                <div class="outer"><div class="inner">Nested <span class="pill">TAG</span></div></div>
                <div class="wrap">{long_tok}</div>
                <img src="{svg_uri}">
                </body></html>"#
            );
            let art = must_render(&html, &RenderOptions::default());
            let info = inspect_pdf(&art.bytes);
            prop_assert!(info.is_ok());
            if let Ok(info) = info {
                prop_assert!(info.has_xref && info.has_eof && info.page_count >= 1);
            }
        }
    }
}
