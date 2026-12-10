//! Deterministic PDF 1.7 writer and structural PDF inspector.
//!
//! Emits ISO 32000-1 (PDF 1.7) documents with:
//! - Embedded TrueType fonts (`/Type0`, `/CIDFontType2`, `/Identity-H`,
//!   `/CIDToGIDMap /Identity`, exact `/W` glyph widths, zlib-compressed
//!   `/FontFile2`, and complete `/ToUnicode` CMaps for 100% Unicode text
//!   extraction), with graceful fallback to standard Type1 WinAnsi fonts.
//! - Embedded raster images (`/XObject` `/Subtype /Image`): `/FlateDecode`
//!   RGB + optional `/SMask` alpha for PNG, and zero-recompression `/DCTDecode`
//!   for JPEG.
//! - Native vector paths (`re`, `m`, `l`, `c`, `h`, `f`, `f*`, `S`, `B`, `B*`)
//!   for CSS boxes, rounded borders, and inline `<svg>`.
//! - Exact MediaBox dimensions and strict 20-byte `xref` entries.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::fonts::{self, Family, FontKey, FontStack};
use crate::images::{DecodedImage, ImageEncoding};
use crate::layout::{FormFieldKind, Item, LinkTarget, PathOp};
use crate::style::{BoxShadow, GradientStop};
use crate::ttf::{self, FontRegistry, PdfFontRef, ShapedPayload};
use crate::values::Color;
use crate::RenderError;

/// Kappa constant for quarter-circle cubic Bezier approximation: 4*(sqrt(2)-1)/3.
const KAPPA: f64 = 0.552_284_749_830_793_6;

/// Page geometry in PostScript points (1 pt = 1/72 in).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageGeometry {
    pub width_pt: f64,
    pub height_pt: f64,
    /// `[top, right, bottom, left]` margins in pt.
    pub margin_pt: [f64; 4],
}

impl PageGeometry {
    pub fn content_width(self) -> f64 {
        (self.width_pt - self.margin_pt[1] - self.margin_pt[3]).max(1.0)
    }

    pub fn content_height(self) -> f64 {
        (self.height_pt - self.margin_pt[0] - self.margin_pt[2]).max(1.0)
    }

    /// Left page content origin snapped to whole CSS pixels (0.75 pt), matching Chromium.
    pub fn origin_x_pt(self) -> f64 {
        (self.margin_pt[3] / crate::values::PX).round() * crate::values::PX
    }

    /// Top page content origin (in PDF bottom-up y) snapped to whole CSS pixels (0.75 pt).
    pub fn origin_y_top_pt(self) -> f64 {
        let top = (self.margin_pt[0] / crate::values::PX).round() * crate::values::PX;
        self.height_pt - top
    }
}

/// Output of PDF serialization.
#[derive(Debug, Clone, PartialEq)]
pub struct WrittenPdf {
    pub bytes: Vec<u8>,
    pub vector_op_count: usize,
}

/// PDF `/Info` document metadata extracted from `<title>`, `<html lang>`, and `<meta>` tags.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfMetadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    #[serde(default)]
    pub lang: Option<String>,
}

/// An embedded file attachment (PDF 1.7 `/EmbeddedFiles` + PDF/A-3 `/AF`),
/// suitable for e-invoicing payloads such as Factur-X / ZUGFeRD XML or CSV.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub filename: String,
    pub mime_type: String,
    #[serde(default)]
    pub description: Option<String>,
    pub data: Vec<u8>,
    /// Optional PDF/A-3 `/AFRelationship` (e.g. `Alternative`, `Data`, `Source`, `Supplement`).
    #[serde(default)]
    pub relationship: Option<String>,
}

/// Structural metadata extracted by [`inspect_pdf`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PdfInfo {
    pub version: String,
    pub byte_len: usize,
    pub has_xref: bool,
    pub has_eof: bool,
    pub page_count: usize,
    pub media_boxes: Vec<[f64; 4]>,
    pub font_count: usize,
    pub vector_op_count: usize,
    pub text_op_count: usize,
    #[serde(default)]
    pub link_count: usize,
    #[serde(default)]
    pub internal_link_count: usize,
    #[serde(default)]
    pub attachment_count: usize,
    #[serde(default)]
    pub has_xmp_metadata: bool,
    #[serde(default)]
    pub has_output_intent: bool,
    #[serde(default)]
    pub has_trailer_id: bool,
    #[serde(default)]
    pub unembedded_font_count: usize,
    #[serde(default)]
    pub shading_count: usize,
    #[serde(default)]
    pub extgstate_count: usize,
    #[serde(default)]
    pub has_outlines: bool,
    #[serde(default)]
    pub outline_count: usize,
    #[serde(default)]
    pub has_acroform: bool,
    #[serde(default)]
    pub form_field_count: usize,
    #[serde(default)]
    pub is_encrypted: bool,
    #[serde(default)]
    pub has_facturx: bool,
    #[serde(default)]
    pub facturx_profile: Option<String>,
    #[serde(default)]
    pub is_tagged: bool,
    #[serde(default)]
    pub has_struct_tree: bool,
    #[serde(default)]
    pub has_pdfua_xmp: bool,
    #[serde(default)]
    pub doc_lang: Option<String>,
    #[serde(default)]
    pub has_integrity_seal: bool,
}

/// Decoded PDF `/Outlines` bookmark entry returned by [`inspect_navigation`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PdfOutlineEntry {
    /// Decoded bookmark title (ASCII/PDFDocEncoding or UTF-16BE).
    pub title: String,
    /// Nesting depth (`1` for top-level outline items directly under `/Outlines`).
    pub depth: usize,
    /// 1-based target page number (`None` if `/Dest` was missing or dangling).
    pub target_page: Option<usize>,
    /// Target Y coordinate in PDF points from bottom of page (if `/XYZ` specified it).
    pub target_y_pt: Option<f64>,
    /// Number of direct child outline items.
    pub child_count: usize,
    /// Declared `/Count` entry on this outline item (`None` for leaf items).
    pub declared_count: Option<i64>,
}

/// Decoded external `/URI` link annotation returned by [`inspect_navigation`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PdfUriLink {
    /// 1-based page number hosting this link annotation.
    pub page: usize,
    /// Link rectangle `[x0, y0, x1, y1]` in PDF points.
    pub rect: [f64; 4],
    /// Decoded `/URI` target string.
    pub uri: String,
}

/// Decoded internal `/GoTo` (or direct `/Dest`) link annotation returned by [`inspect_navigation`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PdfGotoLink {
    /// 1-based page number hosting this link annotation.
    pub page: usize,
    /// Link rectangle `[x0, y0, x1, y1]` in PDF points.
    pub rect: [f64; 4],
    /// 1-based resolved target page number (`None` if dangling).
    pub target_page: Option<usize>,
    /// Target X coordinate in PDF points (if `/XYZ` specified it).
    pub target_x_pt: Option<f64>,
    /// Target Y coordinate in PDF points (if `/XYZ` specified it).
    pub target_y_pt: Option<f64>,
    /// `true` when emitted via ISO 32000-1 `/A << /Type /Action /S /GoTo /D [...] >>`.
    pub is_goto_action: bool,
}

/// Complete structural round-trip inspection report for PDF `/Outlines` bookmarks,
/// internal `/GoTo` & external `/URI` `/Link` annotations, and per-page `/MediaBox` geometry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PdfNavigationReport {
    /// `true` iff outline chains, `/Count` totals, `/Dest` & `/GoTo` page refs, `/Rect`s, and `/URI` schemes are all valid.
    pub valid: bool,
    /// Per-page `[width_pt, height_pt]` in document page-tree order.
    pub page_boxes: Vec<[f64; 2]>,
    /// Whether `/Catalog /Outlines` is present.
    pub has_outlines: bool,
    /// Declared `/Count` on the `/Outlines` root dictionary (`0` if absent).
    pub outline_root_count: usize,
    /// `true` iff `/First`, `/Last`, `/Next`, `/Prev`, `/Parent`, and `/Count` invariants hold across every outline node.
    pub outline_chain_valid: bool,
    /// Depth-first list of decoded outline entries.
    pub outlines: Vec<PdfOutlineEntry>,
    /// All external `/URI` link annotations across all pages.
    pub uri_links: Vec<PdfUriLink>,
    /// All internal `/GoTo` / `/Dest` link annotations across all pages.
    pub goto_links: Vec<PdfGotoLink>,
    /// Number of outline or link destinations pointing to a missing or non-`/Page` object.
    pub dangling_dest_count: usize,
    /// Number of link annotations carrying a disallowed URI/action scheme (`javascript:`, `vbscript:`, `data:`, `file:`, `blob:`).
    pub unsafe_uri_count: usize,
    /// Structural validation errors (empty when `valid == true`).
    pub errors: Vec<String>,
}

/// Sanitize an HTML `<a href="...">` value following WHATWG URL control-character stripping.
/// Returns `Some(cleaned)` for valid `#anchor` fragments and safe external URIs (`https://`,
/// `http://`, `mailto:`, `tel:`, etc.), while strictly rejecting `javascript:`, `vbscript:`,
/// `data:`, `file:`, and `blob:` schemes (including control-char/whitespace obfuscation).
pub(crate) fn sanitize_link_href(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|&c| c >= ' ')
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(anchor) = trimmed.strip_prefix('#') {
        return if anchor.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    if !is_safe_external_uri(trimmed) {
        return None;
    }
    Some(trimmed.to_string())
}

/// Defense-in-depth check ensuring an external PDF `/URI` target never carries an unsafe scheme.
pub(crate) fn is_safe_external_uri(uri: &str) -> bool {
    let trimmed = uri.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return false;
    }
    if let Some(colon_pos) = trimmed.find(':') {
        let before_colon = trimmed.get(..colon_pos).unwrap_or("");
        if !before_colon.contains('/') && !before_colon.contains('?') && !before_colon.contains('#')
        {
            // Reject control characters or U+FFFD replacement chars obfuscating a scheme (e.g. `java&#0;script:`).
            if before_colon.chars().any(|c| c == '\u{FFFD}' || c < ' ') {
                return false;
            }
            let scheme: String = before_colon
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
                .map(|c| c.to_ascii_lowercase())
                .collect();
            if matches!(
                scheme.as_str(),
                "javascript" | "vbscript" | "data" | "file" | "blob"
            ) {
                return false;
            }
        }
    }
    true
}

/// Optional ISO 14289-1 (PDF/UA-1) logical structure tagging configuration.
#[derive(Debug, Clone)]
pub struct PdfTagging<'a> {
    pub struct_tree: &'a crate::validate_pdfua::StructElemNode,
    pub lang: String,
}

/// Optional Factur-X / ZUGFeRD XMP extension metadata emitted in PDF/A-3b `/Metadata`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacturXXmpMeta {
    pub filename: String,
    pub document_type: String,
    pub version: String,
    pub conformance_level: String,
}

/// Largest magnitude emitted for any PDF number operand. Anything beyond ±10^7 pt (≈3.5 km)
/// is far off-page; clamping keeps every operand a short, finite real well within the
/// ISO 32000-1 Annex C / PDF/A implementation limits (adversarial CSS such as
/// `rx="1e308"` or `scale(1e300)` would otherwise print 300-digit numbers).
const MAX_PDF_NUMBER: f64 = 1.0e7;

fn fmt_num(v: f64) -> String {
    let v = if v.is_finite() {
        v.clamp(-MAX_PDF_NUMBER, MAX_PDF_NUMBER)
    } else {
        0.0
    };
    let v = if v.abs() < 1e-6 { 0.0 } else { v };
    let s = format!("{v:.3}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn fmt_color(c: Color) -> String {
    format!(
        "{} {} {}",
        fmt_num(c.r.clamp(0.0, 1.0)),
        fmt_num(c.g.clamp(0.0, 1.0)),
        fmt_num(c.b.clamp(0.0, 1.0))
    )
}

/// Escape WinAnsi bytes into a pure-ASCII PDF literal string body (without outer parens).
pub fn pdf_escape_winansi(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() + 8);
    for &b in bytes {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'(' => out.push_str("\\("),
            b')' => out.push_str("\\)"),
            b'\r' => out.push_str("\\r"),
            b'\n' => out.push_str("\\n"),
            0x20..=0x7E => out.push(char::from(b)),
            _ => {
                let _ = write!(out, "\\{b:03o}");
            }
        }
    }
    out
}

/// Format a UTF-8 string as a PDF text string: ASCII literal `(...)` when all
/// characters are printable ASCII, or UTF-16BE with BOM `<FEFF...>` for full
/// Unicode fidelity in `/Info`, `/Filespec /UF`, and `/Desc`.
fn format_pdf_text_string(s: &str) -> String {
    if s.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        format!("({})", pdf_escape_winansi(s.as_bytes()))
    } else {
        let mut out = String::with_capacity(s.len() * 4 + 8);
        out.push_str("<FEFF");
        for unit in s.encode_utf16() {
            let _ = write!(out, "{unit:04X}");
        }
        out.push('>');
        out
    }
}

/// Encode a PDF Name token (escaping `/` and non-regular chars as `#XX` per PDF 1.7 §7.3.5).
fn encode_pdf_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 4);
    for b in raw.bytes() {
        let regular = (0x21..=0x7E).contains(&b)
            && !matches!(
                b,
                b'#' | b'/' | b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'%'
            );
        if regular {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "#{b:02X}");
        }
    }
    if out.is_empty() {
        "application#2Foctet-stream".to_string()
    } else {
        out
    }
}

/// Append a rounded-rectangle path in PDF coordinates `(x, y)` = bottom-left.
fn push_round_rect_path(stream: &mut String, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    if r <= 1e-3 {
        let _ = writeln!(
            stream,
            "{} {} {} {} re",
            fmt_num(x),
            fmt_num(y),
            fmt_num(w),
            fmt_num(h)
        );
        return;
    }
    let k = r * KAPPA;
    let x0 = x;
    let x1 = x + w;
    let y0 = y;
    let y1 = y + h;

    let _ = writeln!(stream, "{} {} m", fmt_num(x0 + r), fmt_num(y0));
    let _ = writeln!(stream, "{} {} l", fmt_num(x1 - r), fmt_num(y0));
    let _ = writeln!(
        stream,
        "{} {} {} {} {} {} c",
        fmt_num(x1 - r + k),
        fmt_num(y0),
        fmt_num(x1),
        fmt_num(y0 + r - k),
        fmt_num(x1),
        fmt_num(y0 + r)
    );
    let _ = writeln!(stream, "{} {} l", fmt_num(x1), fmt_num(y1 - r));
    let _ = writeln!(
        stream,
        "{} {} {} {} {} {} c",
        fmt_num(x1),
        fmt_num(y1 - r + k),
        fmt_num(x1 - r + k),
        fmt_num(y1),
        fmt_num(x1 - r),
        fmt_num(y1)
    );
    let _ = writeln!(stream, "{} {} l", fmt_num(x0 + r), fmt_num(y1));
    let _ = writeln!(
        stream,
        "{} {} {} {} {} {} c",
        fmt_num(x0 + r - k),
        fmt_num(y1),
        fmt_num(x0),
        fmt_num(y1 - r + k),
        fmt_num(x0),
        fmt_num(y1 - r)
    );
    let _ = writeln!(stream, "{} {} l", fmt_num(x0), fmt_num(y0 + r));
    let _ = writeln!(
        stream,
        "{} {} {} {} {} {} c",
        fmt_num(x0),
        fmt_num(y0 + r - k),
        fmt_num(x0 + r - k),
        fmt_num(y0),
        fmt_num(x0 + r),
        fmt_num(y0)
    );
    stream.push_str("h\n");
}

fn push_circle_path(stream: &mut String, cx: f64, cy: f64, r: f64) {
    let k = r * KAPPA;
    let _ = writeln!(stream, "{} {} m", fmt_num(cx + r), fmt_num(cy));
    let _ = writeln!(
        stream,
        "{} {} {} {} {} {} c",
        fmt_num(cx + r),
        fmt_num(cy + k),
        fmt_num(cx + k),
        fmt_num(cy + r),
        fmt_num(cx),
        fmt_num(cy + r)
    );
    let _ = writeln!(
        stream,
        "{} {} {} {} {} {} c",
        fmt_num(cx - k),
        fmt_num(cy + r),
        fmt_num(cx - r),
        fmt_num(cy + k),
        fmt_num(cx - r),
        fmt_num(cy)
    );
    let _ = writeln!(
        stream,
        "{} {} {} {} {} {} c",
        fmt_num(cx - r),
        fmt_num(cy - k),
        fmt_num(cx - k),
        fmt_num(cy - r),
        fmt_num(cx),
        fmt_num(cy - r)
    );
    let _ = writeln!(
        stream,
        "{} {} {} {} {} {} c",
        fmt_num(cx + k),
        fmt_num(cy - r),
        fmt_num(cx + r),
        fmt_num(cy - k),
        fmt_num(cx + r),
        fmt_num(cy)
    );
    stream.push_str("h\n");
}

fn alpha_key(a: f64) -> u16 {
    (a.clamp(0.0, 1.0) * 1000.0).round() as u16
}

/// Soft concentric shadow layers `(expand_pt, alpha_factor)` approximating Gaussian blur.
const SHADOW_BLUR_LAYERS: [(f64, f64); 5] = [
    (0.60, 0.12),
    (0.35, 0.18),
    (0.15, 0.24),
    (0.00, 0.28),
    (-0.15, 0.32),
];

fn shadow_layers(shadow: &BoxShadow, parent_alpha: f64) -> Vec<(f64, f64)> {
    if shadow.blur <= 0.5 {
        return vec![(0.0, (shadow.alpha * parent_alpha).clamp(0.0, 1.0))];
    }
    SHADOW_BLUR_LAYERS
        .iter()
        .map(|&(exp_f, a_f)| {
            (
                shadow.blur * exp_f,
                (shadow.alpha * a_f * parent_alpha).clamp(0.0, 1.0),
            )
        })
        .collect()
}

/// Build a PDF Type 2 (2-stop) or Type 3 stitching (multi-stop) interpolation `/Function`.
fn build_gradient_function_dict(stops: &[GradientStop]) -> String {
    let mut segs: Vec<(f64, f64, Color, Color)> = Vec::new();
    if let Some(first) = stops.first() {
        if first.pos > 1e-4 {
            segs.push((0.0, first.pos, first.color, first.color));
        }
        for pair in stops.windows(2) {
            if let [a, b] = pair {
                if b.pos > a.pos + 1e-4 {
                    segs.push((a.pos, b.pos, a.color, b.color));
                }
            }
        }
        if let Some(last) = stops.last() {
            if last.pos < 1.0 - 1e-4 {
                segs.push((last.pos, 1.0, last.color, last.color));
            }
        }
    }
    if segs.is_empty() {
        let c0 = stops.first().map_or(Color::WHITE, |s| s.color);
        let c1 = stops.last().map_or(c0, |s| s.color);
        segs.push((0.0, 1.0, c0, c1));
    }

    if segs.len() == 1 {
        let (_, _, c0, c1) =
            segs.first()
                .copied()
                .unwrap_or((0.0, 1.0, Color::WHITE, Color::WHITE));
        format!(
            "<< /FunctionType 2 /Domain [0 1] /C0 [{}] /C1 [{}] /N 1 >>",
            fmt_color(c0),
            fmt_color(c1)
        )
    } else {
        let mut funcs = String::new();
        let mut bounds = String::new();
        let mut encode = String::new();
        for (i, &(_, b_end, c0, c1)) in segs.iter().enumerate() {
            if i > 0 {
                funcs.push(' ');
                encode.push(' ');
            }
            let _ = write!(
                funcs,
                "<< /FunctionType 2 /Domain [0 1] /C0 [{}] /C1 [{}] /N 1 >>",
                fmt_color(c0),
                fmt_color(c1)
            );
            encode.push_str("0 1");
            if i + 1 < segs.len() {
                if !bounds.is_empty() {
                    bounds.push(' ');
                }
                let _ = write!(bounds, "{}", fmt_num(b_end));
            }
        }
        format!(
            "<< /FunctionType 3 /Domain [0 1] /Functions [ {funcs} ] /Bounds [ {bounds} ] /Encode [ {encode} ] >>"
        )
    }
}

/// Format a PDF Type 2 Axial `/Shading` dictionary from explicit PDF coordinates `(px0, py0) -> (px1, py1)`.
fn build_axial_shading_dict(
    px0: f64,
    py0: f64,
    px1: f64,
    py1: f64,
    stops: &[GradientStop],
) -> String {
    let fn_dict = build_gradient_function_dict(stops);
    format!(
        "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [ {} {} {} {} ] /Function {fn_dict} /Extend [ true true ] >>",
        fmt_num(px0),
        fmt_num(py0),
        fmt_num(px1),
        fmt_num(py1)
    )
}

/// Format a PDF Type 3 Radial `/Shading` dictionary centered at `(cx_pdf, cy_pdf)` with ending radius `radius`.
fn build_radial_gradient_shading_dict(
    cx_pdf: f64,
    cy_pdf: f64,
    radius: f64,
    stops: &[GradientStop],
) -> String {
    let fn_dict = build_gradient_function_dict(stops);
    format!(
        "<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [ {} {} 0 {} {} {} ] /Function {fn_dict} /Extend [ true true ] >>",
        fmt_num(cx_pdf),
        fmt_num(cy_pdf),
        fmt_num(cx_pdf),
        fmt_num(cy_pdf),
        fmt_num(radius.max(1e-3))
    )
}

/// Format a PDF Type 2 Axial `/Shading` dictionary for a CSS linear gradient.
fn build_linear_gradient_shading_dict(
    x0: f64,
    y0: f64,
    w: f64,
    h: f64,
    angle_deg: f64,
    stops: &[GradientStop],
) -> String {
    let rad = angle_deg.to_radians();
    let dx = rad.sin();
    let dy = rad.cos();
    let len = (w * dx.abs() + h * dy.abs()).max(1e-3);
    let half = len * 0.5;
    let cx = x0 + w * 0.5;
    let cy = y0 + h * 0.5;
    let px0 = cx - dx * half;
    let py0 = cy - dy * half;
    let px1 = cx + dx * half;
    let py1 = cy + dy * half;
    build_axial_shading_dict(px0, py0, px1, py1, stops)
}

/// Compute FIPS 180-4 SHA-256 digest of `data` in pure Rust (`#![forbid(unsafe_code)]`).
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    sha256_slices(&[data])
}

/// Compute FIPS 180-4 SHA-256 over a sequence of byte slices without copying the entire payload.
pub fn sha256_slices(slices: &[&[u8]]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let total_len: usize = slices.iter().map(|s| s.len()).sum();
    let bit_len = (total_len as u64).wrapping_mul(8);
    let mut buf = [0u8; 64];
    let mut buf_len = 0usize;

    let compress = |h: &mut [u32; 8], block: &[u8; 64]| {
        let mut w = [0u32; 64];
        for (i, slot) in w.iter_mut().enumerate().take(16) {
            let base = i * 4;
            *slot = u32::from_be_bytes([
                block[base],
                block[base + 1],
                block[base + 2],
                block[base + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    };

    for &slice in slices {
        let mut pos = 0usize;
        while pos < slice.len() {
            let take = (64 - buf_len).min(slice.len() - pos);
            if let (Some(dst), Some(src)) = (
                buf.get_mut(buf_len..buf_len + take),
                slice.get(pos..pos + take),
            ) {
                dst.copy_from_slice(src);
            }
            buf_len += take;
            pos += take;
            if buf_len == 64 {
                compress(&mut h, &buf);
                buf_len = 0;
            }
        }
    }

    if let Some(slot) = buf.get_mut(buf_len) {
        *slot = 0x80;
    }
    buf_len += 1;
    if buf_len > 56 {
        if let Some(tail) = buf.get_mut(buf_len..) {
            tail.fill(0);
        }
        compress(&mut h, &buf);
        buf.fill(0);
    } else if let Some(mid) = buf.get_mut(buf_len..56) {
        mid.fill(0);
    }
    buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
    compress(&mut h, &buf);

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// Format a 32-byte SHA-256 digest as 64 uppercase hexadecimal characters.
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = sha256_bytes(data);
    let mut hex = String::with_capacity(64);
    for b in digest {
        let _ = write!(hex, "{b:02X}");
    }
    hex
}

/// Format a SHA-256 digest over multiple byte slices as 64 uppercase hexadecimal characters.
pub fn sha256_slices_hex(slices: &[&[u8]]) -> String {
    let digest = sha256_slices(slices);
    let mut hex = String::with_capacity(64);
    for b in digest {
        let _ = write!(hex, "{b:02X}");
    }
    hex
}

/// Deterministic pure-Rust SHA-256 returning the first 16 bytes formatted as 32 uppercase hex chars
/// (for PDF trailer `/ID [<hex> <hex>]`).
fn deterministic_pdf_id_hex(data: &[u8]) -> String {
    let full = sha256_hex(data);
    full.get(..32).unwrap_or("").to_string()
}

/// Build a compact, spec-valid sRGB IEC61966-2.1 ICC v2.1 profile (976 bytes)
/// for PDF/A-3b `/OutputIntents`.
fn build_srgb_icc_profile() -> Vec<u8> {
    let s15f16 = |v: f64| -> [u8; 4] { ((v * 65536.0).round() as i32).to_be_bytes() };
    let xyz_tag = |x: f64, y: f64, z: f64| -> Vec<u8> {
        let mut b = Vec::with_capacity(20);
        b.extend_from_slice(b"XYZ ");
        b.extend_from_slice(&[0u8; 4]);
        b.extend_from_slice(&s15f16(x));
        b.extend_from_slice(&s15f16(y));
        b.extend_from_slice(&s15f16(z));
        b
    };
    let desc_tag = |text: &str| -> Vec<u8> {
        let bytes = text.as_bytes();
        let len = (bytes.len() + 1) as u32;
        let mut b = Vec::with_capacity(12 + bytes.len() + 76);
        b.extend_from_slice(b"desc");
        b.extend_from_slice(&[0u8; 4]);
        b.extend_from_slice(&len.to_be_bytes());
        b.extend_from_slice(bytes);
        b.push(0);
        b.extend_from_slice(&[0u8; 75]);
        while b.len() % 4 != 0 {
            b.push(0);
        }
        b
    };
    let text_tag = |text: &str| -> Vec<u8> {
        let mut b = Vec::with_capacity(12 + text.len());
        b.extend_from_slice(b"text");
        b.extend_from_slice(&[0u8; 4]);
        b.extend_from_slice(text.as_bytes());
        b.push(0);
        while b.len() % 4 != 0 {
            b.push(0);
        }
        b
    };
    let mut trc = Vec::with_capacity(12 + 512);
    trc.extend_from_slice(b"curv");
    trc.extend_from_slice(&[0u8; 4]);
    trc.extend_from_slice(&256u32.to_be_bytes());
    for i in 0..256u32 {
        let u = f64::from(i) / 255.0;
        let lin = if u <= 0.04045 {
            u / 12.92
        } else {
            ((u + 0.055) / 1.055).powf(2.4)
        };
        let v = (lin * 65535.0).round().clamp(0.0, 65535.0) as u16;
        trc.extend_from_slice(&v.to_be_bytes());
    }

    let tags_data: [([u8; 4], Vec<u8>); 6] = [
        (*b"desc", desc_tag("sRGB IEC61966-2.1")),
        (*b"cprt", text_tag("Public Domain")),
        (*b"wtpt", xyz_tag(0.95045, 1.00000, 1.08905)),
        (*b"rXYZ", xyz_tag(0.43607, 0.22249, 0.01392)),
        (*b"gXYZ", xyz_tag(0.38515, 0.71687, 0.09708)),
        (*b"bXYZ", xyz_tag(0.14307, 0.06061, 0.71410)),
    ];
    let tag_count = (tags_data.len() + 3) as u32;
    let base_offset = 128u32 + 4 + 12 * tag_count;
    let mut records: Vec<([u8; 4], u32, u32)> = Vec::with_capacity(tag_count as usize);
    let mut payload: Vec<u8> = Vec::with_capacity(800);
    for (sig, data) in tags_data {
        let off = base_offset + payload.len() as u32;
        records.push((sig, off, data.len() as u32));
        payload.extend_from_slice(&data);
    }
    let trc_off = base_offset + payload.len() as u32;
    let trc_len = trc.len() as u32;
    payload.extend_from_slice(&trc);
    for sig in [*b"rTRC", *b"gTRC", *b"bTRC"] {
        records.push((sig, trc_off, trc_len));
    }

    let total_size = base_offset + payload.len() as u32;
    let mut header = [0u8; 128];
    header[0..4].copy_from_slice(&total_size.to_be_bytes());
    header[8..12].copy_from_slice(&0x0210_0000u32.to_be_bytes()); // ICC v2.1.0
    header[12..16].copy_from_slice(b"mntr");
    header[16..20].copy_from_slice(b"RGB ");
    header[20..24].copy_from_slice(b"XYZ ");
    // Deterministic creation date: 2026-01-01 00:00:00
    header[24..26].copy_from_slice(&2026u16.to_be_bytes());
    header[26..28].copy_from_slice(&1u16.to_be_bytes());
    header[28..30].copy_from_slice(&1u16.to_be_bytes());
    header[36..40].copy_from_slice(b"acsp");
    // D50 PCS illuminant
    header[68..72].copy_from_slice(&0x0000_F6D6i32.to_be_bytes());
    header[72..76].copy_from_slice(&0x0001_0000i32.to_be_bytes());
    header[76..80].copy_from_slice(&0x0000_D32Di32.to_be_bytes());

    let mut out = Vec::with_capacity(total_size as usize);
    out.extend_from_slice(&header);
    out.extend_from_slice(&tag_count.to_be_bytes());
    for (sig, off, len) in records {
        out.extend_from_slice(&sig);
        out.extend_from_slice(&off.to_be_bytes());
        out.extend_from_slice(&len.to_be_bytes());
    }
    out.extend_from_slice(&payload);
    out
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c < ' ' && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

/// Build an XMP metadata packet containing Dublin Core (`dc:title`, `dc:creator`,
/// `dc:description`), `pdf:Producer`, `pdf:Keywords`, and `xmp:CreatorTool`.
/// When `pdfa3` is `true`, also includes ISO 19005-3 (`pdfaid:part=3`, `pdfaid:conformance=B`)
/// and the Factur-X / ZUGFeRD PDF/A extension schema.
/// When `pdfua` is `true`, also includes ISO 14289-1 (`pdfuaid:part=1`).
fn build_xmp_metadata(
    meta: &PdfMetadata,
    attachments: &[&Attachment],
    pdfa3: bool,
    pdfua: bool,
    facturx_meta: Option<&FacturXXmpMeta>,
) -> String {
    let title = xml_escape(
        meta.title
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(if pdfa3 || pdfua { "Document" } else { "" }),
    );
    let author = xml_escape(
        meta.author
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(if pdfa3 { "html-css-pdf-rs" } else { "" }),
    );
    let subject = xml_escape(meta.subject.as_deref().unwrap_or(""));
    let keywords = xml_escape(meta.keywords.as_deref().unwrap_or(""));
    let xml_att = attachments
        .iter()
        .find(|a| a.mime_type.to_ascii_lowercase().contains("xml"));

    let mut xmp = String::with_capacity(if pdfa3 || pdfua { 2400 } else { 1024 });
    xmp.push_str("<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n");
    xmp.push_str("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n");
    xmp.push_str("  <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n");
    if pdfa3 {
        xmp.push_str(
            "    <rdf:Description rdf:about=\"\" xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\">\n",
        );
        xmp.push_str("      <pdfaid:part>3</pdfaid:part>\n");
        xmp.push_str("      <pdfaid:conformance>B</pdfaid:conformance>\n");
        xmp.push_str("    </rdf:Description>\n");
    }
    if pdfua {
        xmp.push_str(
            "    <rdf:Description rdf:about=\"\" xmlns:pdfuaid=\"http://www.aiim.org/pdfua/ns/id/\">\n",
        );
        xmp.push_str("      <pdfuaid:part>1</pdfuaid:part>\n");
        xmp.push_str("    </rdf:Description>\n");
    }

    if !title.is_empty() || !author.is_empty() || !subject.is_empty() {
        xmp.push_str(
            "    <rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n",
        );
        if !title.is_empty() {
            let _ = writeln!(
                xmp,
                "      <dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{title}</rdf:li></rdf:Alt></dc:title>"
            );
        }
        if !author.is_empty() {
            let _ = writeln!(
                xmp,
                "      <dc:creator><rdf:Seq><rdf:li>{author}</rdf:li></rdf:Seq></dc:creator>"
            );
        }
        if !subject.is_empty() {
            let _ = writeln!(
                xmp,
                "      <dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">{subject}</rdf:li></rdf:Alt></dc:description>"
            );
        }
        xmp.push_str("    </rdf:Description>\n");
    }

    xmp.push_str("    <rdf:Description rdf:about=\"\" xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\">\n");
    xmp.push_str("      <pdf:Producer>html-css-pdf-rs 0.1.0</pdf:Producer>\n");
    if !keywords.is_empty() {
        let _ = writeln!(xmp, "      <pdf:Keywords>{keywords}</pdf:Keywords>");
    }
    xmp.push_str("      <xmp:CreatorTool>html-css-pdf-rs</xmp:CreatorTool>\n");
    xmp.push_str("    </rdf:Description>\n");

    if pdfa3 {
        // PDF/A-3 Extension Schema for Factur-X / ZUGFeRD associated XML attachments.
        xmp.push_str("    <rdf:Description rdf:about=\"\" xmlns:pdfaExtension=\"http://www.aiim.org/pdfa/ns/extension/\" xmlns:pdfaSchema=\"http://www.aiim.org/pdfa/ns/schema#\" xmlns:pdfaProperty=\"http://www.aiim.org/pdfa/ns/property#\">\n");
        xmp.push_str("      <pdfaExtension:schemas>\n");
        xmp.push_str("        <rdf:Bag>\n");
        xmp.push_str("          <rdf:li rdf:parseType=\"Resource\">\n");
        xmp.push_str(
            "            <pdfaSchema:schema>Factur-X PDFA Extension Schema</pdfaSchema:schema>\n",
        );
        xmp.push_str("            <pdfaSchema:namespaceURI>urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#</pdfaSchema:namespaceURI>\n");
        xmp.push_str("            <pdfaSchema:prefix>fx</pdfaSchema:prefix>\n");
        xmp.push_str("            <pdfaSchema:property>\n");
        xmp.push_str("              <rdf:Seq>\n");
        for (name, vtype, desc) in [
            (
                "DocumentFileName",
                "Text",
                "The name of the embedded XML document",
            ),
            ("DocumentType", "Text", "The type of the hybrid document"),
            ("Version", "Text", "The version of the Factur-X standard"),
            (
                "ConformanceLevel",
                "Text",
                "The conformance level of the embedded XML",
            ),
        ] {
            xmp.push_str("                <rdf:li rdf:parseType=\"Resource\">\n");
            let _ = writeln!(
                xmp,
                "                  <pdfaProperty:name>{name}</pdfaProperty:name>"
            );
            let _ = writeln!(
                xmp,
                "                  <pdfaProperty:valueType>{vtype}</pdfaProperty:valueType>"
            );
            xmp.push_str(
                "                  <pdfaProperty:category>external</pdfaProperty:category>\n",
            );
            let _ = writeln!(
                xmp,
                "                  <pdfaProperty:description>{desc}</pdfaProperty:description>"
            );
            xmp.push_str("                </rdf:li>\n");
        }
        xmp.push_str("              </rdf:Seq>\n");
        xmp.push_str("            </pdfaSchema:property>\n");
        xmp.push_str("          </rdf:li>\n");
        if pdfua {
            xmp.push_str("          <rdf:li rdf:parseType=\"Resource\">\n");
            xmp.push_str(
                "            <pdfaSchema:schema>PDF/UA Universal Accessibility Schema</pdfaSchema:schema>\n",
            );
            xmp.push_str(
                "            <pdfaSchema:namespaceURI>http://www.aiim.org/pdfua/ns/id/</pdfaSchema:namespaceURI>\n",
            );
            xmp.push_str("            <pdfaSchema:prefix>pdfuaid</pdfaSchema:prefix>\n");
            xmp.push_str("            <pdfaSchema:property>\n");
            xmp.push_str("              <rdf:Seq>\n");
            xmp.push_str("                <rdf:li rdf:parseType=\"Resource\">\n");
            xmp.push_str("                  <pdfaProperty:name>part</pdfaProperty:name>\n");
            xmp.push_str(
                "                  <pdfaProperty:valueType>Integer</pdfaProperty:valueType>\n",
            );
            xmp.push_str(
                "                  <pdfaProperty:category>internal</pdfaProperty:category>\n",
            );
            xmp.push_str("                  <pdfaProperty:description>Part of ISO 14289 standard</pdfaProperty:description>\n");
            xmp.push_str("                </rdf:li>\n");
            xmp.push_str("              </rdf:Seq>\n");
            xmp.push_str("            </pdfaSchema:property>\n");
            xmp.push_str("          </rdf:li>\n");
        }
        xmp.push_str("        </rdf:Bag>\n");
        xmp.push_str("      </pdfaExtension:schemas>\n");
        xmp.push_str("    </rdf:Description>\n");

        if let Some(fx) = facturx_meta {
            let fname = xml_escape(&fx.filename);
            let dtype = xml_escape(&fx.document_type);
            let ver = xml_escape(&fx.version);
            let level = xml_escape(&fx.conformance_level);
            xmp.push_str("    <rdf:Description rdf:about=\"\" xmlns:fx=\"urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#\">\n");
            let _ = writeln!(xmp, "      <fx:DocumentType>{dtype}</fx:DocumentType>");
            let _ = writeln!(
                xmp,
                "      <fx:DocumentFileName>{fname}</fx:DocumentFileName>"
            );
            let _ = writeln!(xmp, "      <fx:Version>{ver}</fx:Version>");
            let _ = writeln!(
                xmp,
                "      <fx:ConformanceLevel>{level}</fx:ConformanceLevel>"
            );
            xmp.push_str("    </rdf:Description>\n");
        } else if let Some(att) = xml_att {
            let fname = xml_escape(&att.filename);
            let detected = std::str::from_utf8(&att.data)
                .ok()
                .and_then(crate::facturx::FacturXProfile::detect_from_xml)
                .unwrap_or(crate::facturx::FacturXProfile::En16931);
            let level = detected.xmp_conformance_level();
            xmp.push_str("    <rdf:Description rdf:about=\"\" xmlns:fx=\"urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#\">\n");
            xmp.push_str("      <fx:DocumentType>INVOICE</fx:DocumentType>\n");
            let _ = writeln!(
                xmp,
                "      <fx:DocumentFileName>{fname}</fx:DocumentFileName>"
            );
            xmp.push_str("      <fx:Version>1.0</fx:Version>\n");
            let _ = writeln!(
                xmp,
                "      <fx:ConformanceLevel>{level}</fx:ConformanceLevel>"
            );
            xmp.push_str("    </rdf:Description>\n");
        }
    }

    xmp.push_str("  </rdf:RDF>\n");
    xmp.push_str("</x:xmpmeta>\n");
    xmp.push_str("<?xpacket end=\"w\"?>\n");
    xmp
}

#[allow(clippy::too_many_arguments)]
fn render_item(
    stream: &mut String,
    item: &Item,
    origin_x: f64,
    origin_y_top: f64,
    fonts: &FontRegistry,
    font_map: &BTreeMap<PdfFontRef, usize>,
    font_remaps: &BTreeMap<PdfFontRef, BTreeMap<u16, u16>>,
    image_map: &BTreeMap<usize, usize>,
    gs_map: &BTreeMap<(u16, u16), usize>,
    shading_cursor: &mut usize,
    alpha_stack: &mut Vec<f64>,
    vector_ops: &mut usize,
) {
    let tx = |x: f64| origin_x + x;
    let ty = |y: f64| origin_y_top - y;
    let cur_alpha = alpha_stack.last().copied().unwrap_or(1.0);

    match item {
        Item::Rect { x, y, w, h, color } => {
            if *w <= 0.0 || *h <= 0.0 {
                return;
            }
            let _ = writeln!(
                stream,
                "{} rg {} {} {} {} re f",
                fmt_color(*color),
                fmt_num(tx(*x)),
                fmt_num(ty(*y + *h)),
                fmt_num(*w),
                fmt_num(*h)
            );
            *vector_ops += 1;
        }
        Item::RoundRect {
            x,
            y,
            w,
            h,
            r,
            color,
        } => {
            if *w <= 0.0 || *h <= 0.0 {
                return;
            }
            let _ = writeln!(stream, "{} rg", fmt_color(*color));
            push_round_rect_path(stream, tx(*x), ty(*y + *h), *w, *h, *r);
            stream.push_str("f\n");
            *vector_ops += 1;
        }
        Item::RoundStroke {
            x,
            y,
            w,
            h,
            r,
            width,
            color,
            dash,
        } => {
            if *w <= 0.0 || *h <= 0.0 || *width <= 0.0 {
                return;
            }
            let _ = write!(stream, "q {} RG {} w", fmt_color(*color), fmt_num(*width));
            if let Some((d1, d2)) = dash {
                let _ = write!(stream, " [{} {}] 0 d", fmt_num(*d1), fmt_num(*d2));
            }
            stream.push('\n');
            push_round_rect_path(stream, tx(*x), ty(*y + *h), *w, *h, *r);
            stream.push_str("S Q\n");
            *vector_ops += 1;
        }
        Item::Line {
            x1,
            y1,
            x2,
            y2,
            width,
            color,
            dash,
        } => {
            if *width <= 0.0 {
                return;
            }
            let _ = write!(stream, "q {} RG {} w ", fmt_color(*color), fmt_num(*width));
            if let Some((d1, d2)) = dash {
                let _ = write!(stream, "[{} {}] 0 d ", fmt_num(*d1), fmt_num(*d2));
            }
            let _ = writeln!(
                stream,
                "{} {} m {} {} l S Q",
                fmt_num(tx(*x1)),
                fmt_num(ty(*y1)),
                fmt_num(tx(*x2)),
                fmt_num(ty(*y2))
            );
            *vector_ops += 1;
        }
        Item::Circle {
            cx,
            cy,
            r,
            fill,
            width,
            color,
        } => {
            if *r <= 0.0 {
                return;
            }
            if *fill {
                let _ = writeln!(stream, "{} rg", fmt_color(*color));
                push_circle_path(stream, tx(*cx), ty(*cy), *r);
                stream.push_str("f\n");
            } else if *width > 0.0 {
                let _ = writeln!(stream, "q {} RG {} w", fmt_color(*color), fmt_num(*width));
                push_circle_path(stream, tx(*cx), ty(*cy), *r);
                stream.push_str("S Q\n");
            }
            *vector_ops += 1;
        }
        Item::Path {
            ops,
            fill,
            fill_opacity,
            fill_gradient,
            fill_even_odd,
            stroke,
            clip,
        } => {
            let has_grad = fill_gradient.as_ref().is_some_and(|pg| pg.stops.len() >= 2);
            if ops.is_empty() || (fill.is_none() && !has_grad && stroke.is_none()) {
                return;
            }
            let emit_ops = |stream: &mut String| {
                for op in ops {
                    match op {
                        PathOp::MoveTo(x, y) => {
                            let _ = writeln!(stream, "{} {} m", fmt_num(tx(*x)), fmt_num(ty(*y)));
                        }
                        PathOp::LineTo(x, y) => {
                            let _ = writeln!(stream, "{} {} l", fmt_num(tx(*x)), fmt_num(ty(*y)));
                        }
                        PathOp::CurveTo(x1, y1, x2, y2, x3, y3) => {
                            let _ = writeln!(
                                stream,
                                "{} {} {} {} {} {} c",
                                fmt_num(tx(*x1)),
                                fmt_num(ty(*y1)),
                                fmt_num(tx(*x2)),
                                fmt_num(ty(*y2)),
                                fmt_num(tx(*x3)),
                                fmt_num(ty(*y3))
                            );
                        }
                        PathOp::Close => stream.push_str("h\n"),
                    }
                }
            };
            let emit_clip = |stream: &mut String| {
                if let Some([cx, cy, cw, ch]) = clip {
                    if *cw > 0.0 && *ch > 0.0 {
                        let _ = writeln!(
                            stream,
                            "{} {} {} {} re W n",
                            fmt_num(tx(*cx)),
                            fmt_num(ty(*cy + *ch)),
                            fmt_num(*cw),
                            fmt_num(*ch)
                        );
                    }
                }
            };
            let emit_stroke_state = |stream: &mut String, st: &crate::layout::PathStroke| {
                let _ = write!(stream, "{} RG {} w", fmt_color(st.color), fmt_num(st.width));
                if st.linecap != 0 {
                    let _ = write!(stream, " {} J", st.linecap.min(2));
                }
                if st.linejoin != 0 {
                    let _ = write!(stream, " {} j", st.linejoin.min(2));
                }
                if let Some(d) = &st.dash {
                    if !d.is_empty() {
                        stream.push_str(" [");
                        for (idx, v) in d.iter().enumerate() {
                            if idx > 0 {
                                stream.push(' ');
                            }
                            let _ = write!(stream, "{}", fmt_num(*v));
                        }
                        let period: f64 = if d.len().is_multiple_of(2) {
                            d.iter().sum()
                        } else {
                            d.iter().sum::<f64>() * 2.0
                        };
                        let phase = if period > 1e-6 && st.dash_offset.is_finite() {
                            st.dash_offset.rem_euclid(period)
                        } else {
                            0.0
                        };
                        let _ = write!(stream, "] {} d", fmt_num(phase));
                    }
                }
                stream.push('\n');
            };

            if has_grad {
                let sh_idx = *shading_cursor;
                *shading_cursor += 1;
                stream.push_str("q\n");
                emit_clip(stream);
                let eff_fa = (cur_alpha * fill_opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
                if eff_fa < 1.0 - 1e-4 {
                    let key = (alpha_key(eff_fa), alpha_key(cur_alpha));
                    if let Some(&gs_idx) = gs_map.get(&key) {
                        let _ = writeln!(stream, "/GS{gs_idx} gs");
                    }
                }
                emit_ops(stream);
                let clip_op = if *fill_even_odd { "W*" } else { "W" };
                let _ = writeln!(stream, "{clip_op} n /Sh{sh_idx} sh Q");
                *vector_ops += 1;
                if let Some(st) = stroke {
                    stream.push_str("q\n");
                    emit_clip(stream);
                    let eff_sa = (cur_alpha * st.opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
                    if eff_sa < 1.0 - 1e-4 {
                        let key = (alpha_key(cur_alpha), alpha_key(eff_sa));
                        if let Some(&gs_idx) = gs_map.get(&key) {
                            let _ = writeln!(stream, "/GS{gs_idx} gs");
                        }
                    }
                    emit_stroke_state(stream, st);
                    emit_ops(stream);
                    stream.push_str("S Q\n");
                    *vector_ops += 1;
                }
            } else {
                stream.push_str("q\n");
                emit_clip(stream);
                let eff_fa = if fill.is_some() {
                    (cur_alpha * fill_opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0)
                } else {
                    cur_alpha
                };
                let eff_sa = if let Some(st) = stroke {
                    (cur_alpha * st.opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0)
                } else {
                    cur_alpha
                };
                if eff_fa < 1.0 - 1e-4 || eff_sa < 1.0 - 1e-4 {
                    let key = (alpha_key(eff_fa), alpha_key(eff_sa));
                    if let Some(&gs_idx) = gs_map.get(&key) {
                        let _ = writeln!(stream, "/GS{gs_idx} gs");
                    }
                }
                if let Some(fc) = fill {
                    let _ = writeln!(stream, "{} rg", fmt_color(*fc));
                }
                if let Some(st) = stroke {
                    emit_stroke_state(stream, st);
                }
                emit_ops(stream);
                let paint_op = match (fill.is_some(), stroke.is_some(), *fill_even_odd) {
                    (true, true, true) => "B*",
                    (true, true, false) => "B",
                    (true, false, true) => "f*",
                    (true, false, false) => "f",
                    (false, true, _) => "S",
                    (false, false, _) => "n",
                };
                let _ = writeln!(stream, "{paint_op} Q");
                *vector_ops += 1;
            }
        }
        Item::Image {
            x,
            y,
            w,
            h,
            image_id,
            clip,
        } => {
            if *w <= 0.0 || *h <= 0.0 {
                return;
            }
            let Some(&res_idx) = image_map.get(image_id) else {
                return;
            };
            stream.push_str("q ");
            if let Some([cx, cy, cw, ch]) = clip {
                if *cw > 0.0 && *ch > 0.0 {
                    let _ = write!(
                        stream,
                        "{} {} {} {} re W n ",
                        fmt_num(tx(*cx)),
                        fmt_num(ty(*cy + *ch)),
                        fmt_num(*cw),
                        fmt_num(*ch)
                    );
                }
            }
            let _ = writeln!(
                stream,
                "{} 0 0 {} {} {} cm /Im{} Do Q",
                fmt_num(*w),
                fmt_num(*h),
                fmt_num(tx(*x)),
                fmt_num(ty(*y + *h)),
                res_idx
            );
            *vector_ops += 1;
        }
        Item::Text {
            x,
            y,
            font,
            fallbacks,
            size,
            color,
            text,
            letter_spacing,
        } => {
            if text.is_empty() || *size <= 0.0 {
                return;
            }
            // Match Blink/Skia integer CSS-pixel baseline snapping (`0.23999999 * 3.125` scale).
            let snapped_y = (*y / crate::values::PX).round() * crate::values::PX - 0.002;
            let runs = fonts.shape_runs_stack(FontStack::new(*font, *fallbacks), text, *size);
            let has_ls = letter_spacing.abs() > 1e-4;
            let (tc_set, tc_reset) = if has_ls {
                (format!("{} Tc ", fmt_num(*letter_spacing)), " 0 Tc")
            } else {
                (String::new(), "")
            };
            let mut cur_x = *x;
            for run in runs {
                let fid = font_map.get(&run.font_ref).copied().unwrap_or(0);
                let char_count = match &run.payload {
                    ShapedPayload::Glyphs(g) => g.len(),
                    ShapedPayload::WinAnsi(b) => b.len(),
                };
                match run.payload {
                    ShapedPayload::Glyphs(gids) => {
                        let remap = font_remaps.get(&run.font_ref);
                        let op = match fonts.get(run.font_ref) {
                            Some(tf) => ttf::encode_gids_pdf_op(&gids, tf, remap),
                            None => format!("{} Tj", ttf::encode_gids_hex(&gids)),
                        };
                        let _ = writeln!(
                            stream,
                            "BT {} rg /F{} {} Tf {tc_set}1 0 0 1 {} {} Tm {op}{tc_reset} ET",
                            fmt_color(*color),
                            fid,
                            fmt_num(*size),
                            fmt_num(tx(cur_x)),
                            fmt_num(ty(snapped_y)),
                        );
                    }
                    ShapedPayload::WinAnsi(encoded) => {
                        let escaped = pdf_escape_winansi(&encoded);
                        let _ = writeln!(
                            stream,
                            "BT {} rg /F{} {} Tf {tc_set}1 0 0 1 {} {} Tm ({escaped}) Tj{tc_reset} ET",
                            fmt_color(*color),
                            fid,
                            fmt_num(*size),
                            fmt_num(tx(cur_x)),
                            fmt_num(ty(snapped_y)),
                        );
                    }
                }
                cur_x += run.advance_pt + (char_count as f64) * (*letter_spacing);
            }
        }
        Item::TextShadow {
            x,
            y,
            font,
            fallbacks,
            size,
            color,
            alpha,
            blur,
            text,
            letter_spacing,
        } => {
            if text.is_empty() || *size <= 0.0 {
                return;
            }
            let base_alpha = (cur_alpha * alpha.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            if base_alpha <= 0.001 {
                return;
            }
            let snapped_y = (*y / crate::values::PX).round() * crate::values::PX - 0.002;
            let runs = fonts.shape_runs_stack(FontStack::new(*font, *fallbacks), text, *size);
            let has_ls = letter_spacing.abs() > 1e-4;
            let (tc_set, tc_reset) = if has_ls {
                (format!("{} Tc ", fmt_num(*letter_spacing)), " 0 Tc")
            } else {
                (String::new(), "")
            };
            let passes: Vec<(f64, f64, f64)> = if *blur <= 0.5 {
                vec![(0.0, 0.0, base_alpha)]
            } else {
                let d = (*blur * 0.28).clamp(0.25, 3.0);
                vec![
                    (-d, 0.0, base_alpha * 0.22),
                    (d, 0.0, base_alpha * 0.22),
                    (0.0, -d, base_alpha * 0.22),
                    (0.0, d, base_alpha * 0.22),
                    (0.0, 0.0, base_alpha * 0.42),
                ]
            };
            for (ox_off, oy_off, pa) in passes {
                if pa <= 0.001 {
                    continue;
                }
                let use_gs = pa < 1.0 - 1e-4;
                if use_gs {
                    let ak = alpha_key(pa);
                    if let Some(&gs_idx) = gs_map.get(&(ak, ak)) {
                        let _ = writeln!(stream, "q /GS{gs_idx} gs");
                    } else {
                        stream.push_str("q\n");
                    }
                }
                let mut cur_x = *x + ox_off;
                let py = snapped_y + oy_off;
                for run in &runs {
                    let fid = font_map.get(&run.font_ref).copied().unwrap_or(0);
                    let char_count = match &run.payload {
                        ShapedPayload::Glyphs(g) => g.len(),
                        ShapedPayload::WinAnsi(b) => b.len(),
                    };
                    match &run.payload {
                        ShapedPayload::Glyphs(gids) => {
                            let remap = font_remaps.get(&run.font_ref);
                            let op = match fonts.get(run.font_ref) {
                                Some(tf) => ttf::encode_gids_pdf_op(gids, tf, remap),
                                None => format!("{} Tj", ttf::encode_gids_hex(gids)),
                            };
                            let _ = writeln!(
                                stream,
                                "BT {} rg /F{} {} Tf {tc_set}1 0 0 1 {} {} Tm {op}{tc_reset} ET",
                                fmt_color(*color),
                                fid,
                                fmt_num(*size),
                                fmt_num(tx(cur_x)),
                                fmt_num(ty(py)),
                            );
                        }
                        ShapedPayload::WinAnsi(encoded) => {
                            let escaped = pdf_escape_winansi(encoded);
                            let _ = writeln!(
                                stream,
                                "BT {} rg /F{} {} Tf {tc_set}1 0 0 1 {} {} Tm ({escaped}) Tj{tc_reset} ET",
                                fmt_color(*color),
                                fid,
                                fmt_num(*size),
                                fmt_num(tx(cur_x)),
                                fmt_num(ty(py)),
                            );
                        }
                    }
                    cur_x += run.advance_pt + (char_count as f64) * (*letter_spacing);
                }
                if use_gs {
                    stream.push_str("Q\n");
                }
            }
        }
        Item::LinearGradient {
            x,
            y,
            w,
            h,
            r,
            stops,
            ..
        } => {
            if *w <= 0.0 || *h <= 0.0 || stops.len() < 2 {
                return;
            }
            let sh_idx = *shading_cursor;
            *shading_cursor += 1;
            stream.push_str("q\n");
            push_round_rect_path(stream, tx(*x), ty(*y + *h), *w, *h, *r);
            let _ = writeln!(stream, "W n /Sh{sh_idx} sh Q");
            *vector_ops += 1;
        }
        Item::RadialGradient {
            x,
            y,
            w,
            h,
            r,
            cy,
            rx,
            ry,
            stops,
            ..
        } => {
            if *w <= 0.0 || *h <= 0.0 || stops.len() < 2 {
                return;
            }
            let sh_idx = *shading_cursor;
            *shading_cursor += 1;
            stream.push_str("q\n");
            push_round_rect_path(stream, tx(*x), ty(*y + *h), *w, *h, *r);
            stream.push_str("W n\n");
            let eff_rx = rx.max(1e-3);
            let eff_ry = ry.max(1e-3);
            let sy = eff_ry / eff_rx;
            if (sy - 1.0).abs() > 1e-4 {
                let cy_pdf = ty(*cy);
                let _ = writeln!(
                    stream,
                    "1 0 0 {} 0 {} cm",
                    fmt_num(sy),
                    fmt_num(cy_pdf * (1.0 - sy))
                );
            }
            let _ = writeln!(stream, "/Sh{sh_idx} sh Q");
            *vector_ops += 1;
        }
        Item::BoxShadow {
            x,
            y,
            w,
            h,
            r,
            shadow,
        } => {
            if *w <= 0.0 || *h <= 0.0 {
                return;
            }
            if shadow.inset {
                // Inset shadow: clip to inner padding box and fill between an outer bounding box
                // and each blurred/spread inner cutout using the even-odd rule (`f*`).
                stream.push_str("q\n");
                push_round_rect_path(stream, tx(*x), ty(*y + *h), *w, *h, *r);
                stream.push_str("W n\n");
                let pad = 4.0;
                for (exp, layer_alpha) in shadow_layers(shadow, cur_alpha) {
                    if layer_alpha <= 0.001 {
                        continue;
                    }
                    let inset_d = shadow.spread + exp;
                    let cx = *x + shadow.offset_x + inset_d;
                    let cy = *y + shadow.offset_y + inset_d;
                    let cw = (*w - 2.0 * inset_d).max(0.0);
                    let ch = (*h - 2.0 * inset_d).max(0.0);
                    let cr = (*r - inset_d).max(0.0);
                    let ak = alpha_key(layer_alpha);
                    if let Some(&gs_idx) = gs_map.get(&(ak, ak)) {
                        let _ = writeln!(stream, "q /GS{gs_idx} gs {} rg", fmt_color(shadow.color));
                        let _ = writeln!(
                            stream,
                            "{} {} {} {} re",
                            fmt_num(tx(*x - pad)),
                            fmt_num(ty(*y + *h + pad)),
                            fmt_num(*w + 2.0 * pad),
                            fmt_num(*h + 2.0 * pad)
                        );
                        if cw > 0.0 && ch > 0.0 {
                            push_round_rect_path(stream, tx(cx), ty(cy + ch), cw, ch, cr);
                        }
                        stream.push_str("f* Q\n");
                        *vector_ops += 1;
                    }
                }
                stream.push_str("Q\n");
                return;
            }
            let base_x = *x + shadow.offset_x - shadow.spread;
            let base_y = *y + shadow.offset_y - shadow.spread;
            let base_w = (*w + 2.0 * shadow.spread).max(0.0);
            let base_h = (*h + 2.0 * shadow.spread).max(0.0);
            let base_r = if *r > 0.0 {
                (*r + shadow.spread).max(0.0)
            } else {
                0.0
            };
            // Clip OUT the element's border box via even-odd rule (`W* n`) so outer shadows
            // never bleed through transparent or semi-transparent backgrounds.
            let pad = shadow.offset_x.abs()
                + shadow.offset_y.abs()
                + shadow.spread.abs()
                + shadow.blur * 2.0
                + 4.0;
            stream.push_str("q\n");
            let _ = writeln!(
                stream,
                "{} {} {} {} re",
                fmt_num(tx(*x - pad)),
                fmt_num(ty(*y + *h + pad)),
                fmt_num(*w + 2.0 * pad),
                fmt_num(*h + 2.0 * pad)
            );
            push_round_rect_path(stream, tx(*x), ty(*y + *h), *w, *h, *r);
            stream.push_str("W* n\n");
            for (exp, layer_alpha) in shadow_layers(shadow, cur_alpha) {
                let lw = (base_w + 2.0 * exp).max(0.0);
                let lh = (base_h + 2.0 * exp).max(0.0);
                if lw <= 0.0 || lh <= 0.0 || layer_alpha <= 0.001 {
                    continue;
                }
                let lx = base_x - exp;
                let ly = base_y - exp;
                let lr = if base_r > 0.0 || exp > 0.0 {
                    (base_r + exp.max(0.0)).max(0.0)
                } else {
                    0.0
                };
                let ak = alpha_key(layer_alpha);
                if let Some(&gs_idx) = gs_map.get(&(ak, ak)) {
                    let _ = writeln!(stream, "q /GS{gs_idx} gs {} rg", fmt_color(shadow.color));
                    push_round_rect_path(stream, tx(lx), ty(ly + lh), lw, lh, lr);
                    stream.push_str("f Q\n");
                    *vector_ops += 1;
                }
            }
            stream.push_str("Q\n");
        }
        Item::PushState { opacity, transform } => {
            let eff_alpha = (cur_alpha * opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            alpha_stack.push(eff_alpha);
            stream.push('q');
            if eff_alpha < 1.0 - 1e-4 {
                let ak = alpha_key(eff_alpha);
                if let Some(&gs_idx) = gs_map.get(&(ak, ak)) {
                    let _ = write!(stream, " /GS{gs_idx} gs");
                }
            }
            if let Some([a, b, c, d, e, f]) = transform {
                // Convert CSS affine (y-down) to PDF `cm` (y-up) preserving pivot in page coords.
                let pa = *a;
                let pb = -*b;
                let pc = -*c;
                let pd = *d;
                let pe = origin_x - a * origin_x + c * origin_y_top + e;
                let pf = origin_y_top + b * origin_x - d * origin_y_top - f;
                let _ = write!(
                    stream,
                    " {} {} {} {} {} {} cm",
                    fmt_num(pa),
                    fmt_num(pb),
                    fmt_num(pc),
                    fmt_num(pd),
                    fmt_num(pe),
                    fmt_num(pf)
                );
            }
            stream.push('\n');
        }
        Item::PushClip { x, y, w, h, r } => {
            alpha_stack.push(cur_alpha);
            stream.push_str("q\n");
            if *w > 0.0 && *h > 0.0 {
                push_round_rect_path(stream, tx(*x), ty(*y + *h), *w, *h, *r);
                stream.push_str("W n\n");
            }
        }
        Item::PushPathClip { ops, even_odd } => {
            alpha_stack.push(cur_alpha);
            stream.push_str("q\n");
            if !ops.is_empty() {
                for op in ops {
                    match op {
                        PathOp::MoveTo(x, y) => {
                            let _ = writeln!(stream, "{} {} m", fmt_num(tx(*x)), fmt_num(ty(*y)));
                        }
                        PathOp::LineTo(x, y) => {
                            let _ = writeln!(stream, "{} {} l", fmt_num(tx(*x)), fmt_num(ty(*y)));
                        }
                        PathOp::CurveTo(x1, y1, x2, y2, x3, y3) => {
                            let _ = writeln!(
                                stream,
                                "{} {} {} {} {} {} c",
                                fmt_num(tx(*x1)),
                                fmt_num(ty(*y1)),
                                fmt_num(tx(*x2)),
                                fmt_num(ty(*y2)),
                                fmt_num(tx(*x3)),
                                fmt_num(ty(*y3))
                            );
                        }
                        PathOp::Close => stream.push_str("h\n"),
                    }
                }
                let clip_op = if *even_odd { "W*" } else { "W" };
                let _ = writeln!(stream, "{clip_op} n");
            }
        }
        Item::PopState => {
            alpha_stack.pop();
            stream.push_str("Q\n");
        }
        Item::Link { .. }
        | Item::Anchor { .. }
        | Item::Bookmark { .. }
        | Item::FormField { .. }
        | Item::PushGrayscale(_)
        | Item::PopGrayscale => {
            // Non-painting interactive annotation, destination, outline, or AcroForm field marker.
        }
    }
}

/// Find the matching `Item::PopState` index for a `PushState`/`PushClip`/`PushPathClip` at `start_idx`.
fn find_matching_pop(items: &[Item], start_idx: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, item) in items.iter().enumerate().skip(start_idx) {
        match item {
            Item::PushState { .. } | Item::PushClip { .. } | Item::PushPathClip { .. } => {
                depth += 1;
            }
            Item::PopState => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}

/// Return `true` when `slice` contains at least two painting operations (so CSS `opacity < 1`
/// requires an isolated ISO 32000 Transparency Group Form XObject to match Chromium compositing).
fn has_multiple_paint_items(slice: &[Item]) -> bool {
    let mut count = 0usize;
    for item in slice {
        match item {
            Item::Rect { .. }
            | Item::RoundRect { .. }
            | Item::RoundStroke { .. }
            | Item::Line { .. }
            | Item::Circle { .. }
            | Item::Path { .. }
            | Item::Image { .. }
            | Item::Text { .. }
            | Item::TextShadow { .. }
            | Item::LinearGradient { .. }
            | Item::RadialGradient { .. }
            | Item::BoxShadow { .. } => {
                count += 1;
                if count >= 2 {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Build a PDF `/Resources` dictionary string with optional extra `/FmN` Form XObject entries.
fn build_resources_dict(
    font_resources: &str,
    image_xobject_resources: &str,
    extra_forms: &[(usize, usize)],
    gs_resources: &str,
    shading_resources: &str,
) -> String {
    let mut dict = format!("<< /Font << {font_resources} >>");
    if !image_xobject_resources.is_empty() || !extra_forms.is_empty() {
        let mut xobjs = image_xobject_resources.to_string();
        for &(fm_idx, fm_oid) in extra_forms {
            if !xobjs.is_empty() {
                xobjs.push(' ');
            }
            let _ = write!(xobjs, "/Fm{fm_idx} {fm_oid} 0 R");
        }
        let _ = write!(dict, " /XObject << {xobjs} >>");
    }
    if !gs_resources.is_empty() {
        let _ = write!(dict, " /ExtGState << {gs_resources} >>");
    }
    if !shading_resources.is_empty() {
        let _ = write!(dict, " /Shading << {shading_resources} >>");
    }
    dict.push_str(" >>");
    dict
}

#[allow(clippy::too_many_arguments)]
fn render_slice_with_groups(
    slice: &[Item],
    stream: &mut String,
    origin_x: f64,
    origin_y_top: f64,
    bbox_w: f64,
    bbox_h: f64,
    fonts: &FontRegistry,
    font_map: &BTreeMap<PdfFontRef, usize>,
    font_remaps: &BTreeMap<PdfFontRef, BTreeMap<u16, u16>>,
    image_map: &BTreeMap<usize, usize>,
    gs_map: &BTreeMap<(u16, u16), usize>,
    font_resources: &str,
    image_xobject_resources: &str,
    gs_resources: &str,
    shading_resources: &str,
    shading_cursor: &mut usize,
    alpha_stack: &mut Vec<f64>,
    vector_ops: &mut usize,
    form_group_obj_ids: &[usize],
    form_cursor: &mut usize,
    emitted_form_groups: &mut [Option<(usize, Vec<u8>)>],
) -> Vec<(usize, usize)> {
    let mut direct_forms: Vec<(usize, usize)> = Vec::new();
    let mut idx = 0usize;
    while idx < slice.len() {
        if let Some(Item::PushState { opacity, transform }) = slice.get(idx) {
            if *opacity < 1.0 - 1e-4 {
                if let Some(end_idx) = find_matching_pop(slice, idx) {
                    let inner_slice = slice.get(idx + 1..end_idx).unwrap_or(&[]);
                    if has_multiple_paint_items(inner_slice) {
                        let fm_idx = *form_cursor;
                        if let Some(&fm_obj_id) = form_group_obj_ids.get(fm_idx) {
                            *form_cursor += 1;
                            let cur_alpha = alpha_stack.last().copied().unwrap_or(1.0);
                            let invoke_alpha =
                                (cur_alpha * opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
                            let mut inner_stream = String::with_capacity(256);
                            if let Some([a, b, c, d, e, f]) = transform {
                                let pa = *a;
                                let pb = -*b;
                                let pc = -*c;
                                let pd = *d;
                                let pe = origin_x - a * origin_x + c * origin_y_top + e;
                                let pf = origin_y_top + b * origin_x - d * origin_y_top - f;
                                let _ = writeln!(
                                    inner_stream,
                                    "q {} {} {} {} {} {} cm",
                                    fmt_num(pa),
                                    fmt_num(pb),
                                    fmt_num(pc),
                                    fmt_num(pd),
                                    fmt_num(pe),
                                    fmt_num(pf)
                                );
                            }
                            let mut inner_alpha_stack = vec![1.0f64];
                            let child_forms = render_slice_with_groups(
                                inner_slice,
                                &mut inner_stream,
                                origin_x,
                                origin_y_top,
                                bbox_w,
                                bbox_h,
                                fonts,
                                font_map,
                                font_remaps,
                                image_map,
                                gs_map,
                                font_resources,
                                image_xobject_resources,
                                gs_resources,
                                shading_resources,
                                shading_cursor,
                                &mut inner_alpha_stack,
                                vector_ops,
                                form_group_obj_ids,
                                form_cursor,
                                emitted_form_groups,
                            );
                            if transform.is_some() {
                                inner_stream.push_str("Q\n");
                            }
                            let form_res = build_resources_dict(
                                font_resources,
                                image_xobject_resources,
                                &child_forms,
                                gs_resources,
                                shading_resources,
                            );
                            let inner_bytes = inner_stream.as_bytes();
                            let mut form_obj = Vec::with_capacity(inner_bytes.len() + 256);
                            form_obj.extend_from_slice(
                                format!(
                                    "<< /Type /XObject /Subtype /Form /FormType 1 /BBox [ 0 0 {} {} ] /Group << /Type /Group /S /Transparency /CS /DeviceRGB /I true /K false >> /Resources {form_res} /Length {} >>\nstream\n",
                                    fmt_num(bbox_w),
                                    fmt_num(bbox_h),
                                    inner_bytes.len()
                                )
                                .as_bytes(),
                            );
                            form_obj.extend_from_slice(inner_bytes);
                            form_obj.extend_from_slice(b"endstream");
                            if let Some(slot) = emitted_form_groups.get_mut(fm_idx) {
                                *slot = Some((fm_obj_id, form_obj));
                            }
                            let ak = alpha_key(invoke_alpha);
                            if let Some(&gs_idx) = gs_map.get(&(ak, ak)) {
                                let _ = writeln!(stream, "q /GS{gs_idx} gs /Fm{fm_idx} Do Q");
                            } else {
                                let _ = writeln!(stream, "q /Fm{fm_idx} Do Q");
                            }
                            direct_forms.push((fm_idx, fm_obj_id));
                            idx = end_idx + 1;
                            continue;
                        }
                    }
                }
            }
        }
        if let Some(item) = slice.get(idx) {
            render_item(
                stream,
                item,
                origin_x,
                origin_y_top,
                fonts,
                font_map,
                font_remaps,
                image_map,
                gs_map,
                shading_cursor,
                alpha_stack,
                vector_ops,
            );
        }
        idx += 1;
    }
    direct_forms
}

/// Serialize laid-out pages, optional per-page margin-box items, fonts,
/// raster images, link annotations, metadata, and file attachments into
/// deterministic PDF 1.7 bytes.
#[allow(clippy::too_many_arguments)]
pub fn write_pdf(
    pages: &[Vec<Item>],
    margin_items: &[Vec<Item>],
    images: &[DecodedImage],
    fonts: &FontRegistry,
    geom: PageGeometry,
    meta: &PdfMetadata,
    attachments: &[Attachment],
) -> WrittenPdf {
    write_pdf_with_options(
        pages,
        margin_items,
        images,
        fonts,
        geom,
        meta,
        attachments,
        false,
    )
    .unwrap_or(WrittenPdf {
        bytes: Vec::new(),
        vector_op_count: 0,
    })
}

/// Serialize laid-out pages into deterministic PDF 1.7 (or ISO 19005-3 PDF/A-3b
/// when `pdfa3 == true`) bytes.
#[allow(clippy::too_many_arguments)]
pub fn write_pdf_with_options(
    pages: &[Vec<Item>],
    margin_items: &[Vec<Item>],
    images: &[DecodedImage],
    fonts: &FontRegistry,
    geom: PageGeometry,
    meta: &PdfMetadata,
    attachments: &[Attachment],
    pdfa3: bool,
) -> Result<WrittenPdf, RenderError> {
    write_pdf_full(
        pages,
        margin_items,
        images,
        fonts,
        geom,
        meta,
        attachments,
        pdfa3,
        true,
    )
}

/// Serialize laid-out pages into deterministic PDF 1.7 (or PDF/A-3b) with
/// configurable PDF `/Outlines` bookmark generation.
#[allow(clippy::too_many_arguments)]
pub fn write_pdf_full(
    pages: &[Vec<Item>],
    margin_items: &[Vec<Item>],
    images: &[DecodedImage],
    fonts: &FontRegistry,
    geom: PageGeometry,
    meta: &PdfMetadata,
    attachments: &[Attachment],
    pdfa3: bool,
    emit_bookmarks: bool,
) -> Result<WrittenPdf, RenderError> {
    let page_count = pages.len().max(1);
    let geoms = vec![geom; page_count];
    write_pdf_per_page(
        pages,
        margin_items,
        images,
        fonts,
        &geoms,
        meta,
        attachments,
        pdfa3,
        emit_bookmarks,
        1.0,
        false,
    )
}

/// Serialize laid-out pages with per-page [`PageGeometry`] (for named `@page` rules,
/// `@page :first`/`:left`/`:right`, and mixed portrait/landscape documents), optional
/// uniform content `scale`, and optional interactive PDF `/AcroForm` fillable fields.
#[allow(clippy::too_many_arguments)]
pub fn write_pdf_per_page(
    pages: &[Vec<Item>],
    margin_items: &[Vec<Item>],
    images: &[DecodedImage],
    fonts: &FontRegistry,
    page_geoms: &[PageGeometry],
    meta: &PdfMetadata,
    attachments: &[Attachment],
    pdfa3: bool,
    emit_bookmarks: bool,
    scale: f64,
    interactive_forms: bool,
) -> Result<WrittenPdf, RenderError> {
    write_pdf_per_page_with_facturx(
        pages,
        margin_items,
        images,
        fonts,
        page_geoms,
        meta,
        attachments,
        pdfa3,
        emit_bookmarks,
        scale,
        interactive_forms,
        None,
    )
}

/// Serialize laid-out pages with optional explicit Factur-X / ZUGFeRD XMP extension metadata.
#[allow(clippy::too_many_arguments)]
pub fn write_pdf_per_page_with_facturx(
    pages: &[Vec<Item>],
    margin_items: &[Vec<Item>],
    images: &[DecodedImage],
    fonts: &FontRegistry,
    page_geoms: &[PageGeometry],
    meta: &PdfMetadata,
    attachments: &[Attachment],
    pdfa3: bool,
    emit_bookmarks: bool,
    scale: f64,
    interactive_forms: bool,
    facturx_meta: Option<&FacturXXmpMeta>,
) -> Result<WrittenPdf, RenderError> {
    write_pdf_per_page_full(
        pages,
        margin_items,
        images,
        fonts,
        page_geoms,
        meta,
        attachments,
        pdfa3,
        emit_bookmarks,
        scale,
        interactive_forms,
        facturx_meta,
        None,
    )
}

/// Serialize laid-out pages with full compliance options: per-page geometry, PDF/A-3b,
/// Factur-X / ZUGFeRD XMP metadata, interactive `/AcroForm`, and ISO 14289-1 (PDF/UA-1)
/// logical structure tagging (`/StructTreeRoot`, `/MarkInfo`, `/Lang`, `/ViewerPreferences`,
/// `BDC`/`EMC` marked-content sequences, and XMP `pdfuaid:part=1`).
#[allow(clippy::too_many_arguments)]
pub fn write_pdf_per_page_full(
    pages: &[Vec<Item>],
    margin_items: &[Vec<Item>],
    images: &[DecodedImage],
    fonts: &FontRegistry,
    page_geoms: &[PageGeometry],
    meta: &PdfMetadata,
    attachments: &[Attachment],
    pdfa3: bool,
    emit_bookmarks: bool,
    scale: f64,
    interactive_forms: bool,
    facturx_meta: Option<&FacturXXmpMeta>,
    tagging: Option<&PdfTagging<'_>>,
) -> Result<WrittenPdf, RenderError> {
    let is_tagged = tagging.is_some();
    let fallback_geom = page_geoms.first().copied().unwrap_or(PageGeometry {
        width_pt: 595.28,
        height_pt: 841.89,
        margin_pt: [28.35; 4],
    });
    let geom_at =
        |i: usize| -> PageGeometry { page_geoms.get(i).copied().unwrap_or(fallback_geom) };
    let eff_scale = if scale.is_finite() && scale > 0.05 {
        scale
    } else {
        1.0
    };
    let has_scale = (eff_scale - 1.0).abs() > 1e-4;
    let page_count = pages.len().max(1);

    // 1. Collect all used font refs, per-font used GID->char maps, used images,
    //    `/ExtGState` alpha keys, `/Shading` definitions, internal `#id` anchors,
    //    and `<h1>`–`<h3>` bookmark entries.
    let mut used_fonts: BTreeSet<PdfFontRef> = BTreeSet::new();
    let mut used_gids: BTreeMap<PdfFontRef, BTreeMap<u16, char>> = BTreeMap::new();
    let mut used_images: BTreeSet<usize> = BTreeSet::new();
    let mut used_alphas: BTreeSet<(u16, u16)> = BTreeSet::new();
    let mut shading_dicts: Vec<String> = Vec::new();
    let mut anchors: BTreeMap<String, (usize, f64, f64)> = BTreeMap::new();
    let mut raw_bookmarks: Vec<(u8, String, usize, f64)> = Vec::new();
    let mut page_has_transparency: Vec<bool> = vec![false; page_count];
    let use_transparency_groups = !is_tagged;
    let mut form_group_count = 0usize;

    for i in 0..page_count {
        let pg = geom_at(i);
        let origin_x = pg.origin_x_pt();
        let origin_y_top = pg.origin_y_top_pt();
        let slices: [(&[Item], f64, f64, f64); 2] = [
            (
                pages.get(i).map_or(&[][..], Vec::as_slice),
                origin_x,
                origin_y_top,
                eff_scale,
            ),
            (
                margin_items.get(i).map_or(&[][..], Vec::as_slice),
                0.0,
                pg.height_pt,
                1.0,
            ),
        ];
        for (items, ox, oy, sc) in slices {
            let mut alpha_stack: Vec<f64> = Vec::new();
            for (item_idx, item) in items.iter().enumerate() {
                let cur_alpha = alpha_stack.last().copied().unwrap_or(1.0);
                match item {
                    Item::Text {
                        font,
                        fallbacks,
                        size,
                        text,
                        ..
                    } if !text.is_empty() && *size > 0.0 => {
                        for run in
                            fonts.shape_runs_stack(FontStack::new(*font, *fallbacks), text, *size)
                        {
                            used_fonts.insert(run.font_ref);
                            if let ShapedPayload::Glyphs(gids) = run.payload {
                                let entry = used_gids.entry(run.font_ref).or_default();
                                for (gid, ch) in gids {
                                    entry.entry(gid).or_insert(ch);
                                }
                            }
                        }
                    }
                    Item::TextShadow {
                        font,
                        fallbacks,
                        size,
                        alpha,
                        blur,
                        text,
                        ..
                    } if !text.is_empty() && *size > 0.0 => {
                        for run in
                            fonts.shape_runs_stack(FontStack::new(*font, *fallbacks), text, *size)
                        {
                            used_fonts.insert(run.font_ref);
                            if let ShapedPayload::Glyphs(gids) = run.payload {
                                let entry = used_gids.entry(run.font_ref).or_default();
                                for (gid, ch) in gids {
                                    entry.entry(gid).or_insert(ch);
                                }
                            }
                        }
                        let base_alpha = (cur_alpha * alpha.clamp(0.0, 1.0)).clamp(0.0, 1.0);
                        if *blur <= 0.5 {
                            if base_alpha < 1.0 - 1e-4 {
                                let ak = alpha_key(base_alpha);
                                used_alphas.insert((ak, ak));
                                if let Some(slot) = page_has_transparency.get_mut(i) {
                                    *slot = true;
                                }
                            }
                        } else {
                            for mult in [0.22, 0.42] {
                                let pa = (base_alpha * mult).clamp(0.0, 1.0);
                                if pa < 1.0 - 1e-4 {
                                    let ak = alpha_key(pa);
                                    used_alphas.insert((ak, ak));
                                    if let Some(slot) = page_has_transparency.get_mut(i) {
                                        *slot = true;
                                    }
                                }
                            }
                        }
                    }
                    Item::Image { image_id, .. } if *image_id < images.len() => {
                        used_images.insert(*image_id);
                        if images.get(*image_id).is_some_and(|img| {
                            matches!(
                                img.encoding,
                                ImageEncoding::FlateRgb {
                                    compressed_alpha: Some(_),
                                    ..
                                }
                            )
                        }) {
                            if let Some(slot) = page_has_transparency.get_mut(i) {
                                *slot = true;
                            }
                        }
                    }
                    Item::LinearGradient {
                        x,
                        y,
                        w,
                        h,
                        angle_deg,
                        stops,
                        ..
                    } if *w > 0.0 && *h > 0.0 && stops.len() >= 2 => {
                        shading_dicts.push(build_linear_gradient_shading_dict(
                            ox + *x,
                            oy - (*y + *h),
                            *w,
                            *h,
                            *angle_deg,
                            stops,
                        ));
                    }
                    Item::RadialGradient {
                        w,
                        h,
                        cx,
                        cy,
                        rx,
                        stops,
                        ..
                    } if *w > 0.0 && *h > 0.0 && stops.len() >= 2 => {
                        shading_dicts.push(build_radial_gradient_shading_dict(
                            ox + *cx,
                            oy - *cy,
                            *rx,
                            stops,
                        ));
                    }
                    Item::Path {
                        ops,
                        fill,
                        fill_opacity,
                        fill_gradient,
                        stroke,
                        ..
                    } if !ops.is_empty() => {
                        let has_grad = fill_gradient.as_ref().is_some_and(|pg| pg.stops.len() >= 2);
                        if let Some(pg) = fill_gradient {
                            if pg.stops.len() >= 2 {
                                shading_dicts.push(build_axial_shading_dict(
                                    ox + pg.x0,
                                    oy - pg.y0,
                                    ox + pg.x1,
                                    oy - pg.y1,
                                    &pg.stops,
                                ));
                                let eff_fa =
                                    (cur_alpha * fill_opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
                                if eff_fa < 1.0 - 1e-4 {
                                    used_alphas.insert((alpha_key(eff_fa), alpha_key(cur_alpha)));
                                    if let Some(slot) = page_has_transparency.get_mut(i) {
                                        *slot = true;
                                    }
                                }
                                if let Some(st) = stroke {
                                    let eff_sa =
                                        (cur_alpha * st.opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
                                    if eff_sa < 1.0 - 1e-4 {
                                        used_alphas
                                            .insert((alpha_key(cur_alpha), alpha_key(eff_sa)));
                                        if let Some(slot) = page_has_transparency.get_mut(i) {
                                            *slot = true;
                                        }
                                    }
                                }
                            }
                        }
                        if !has_grad && (fill.is_some() || stroke.is_some()) {
                            let eff_fa = if fill.is_some() {
                                (cur_alpha * fill_opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0)
                            } else {
                                cur_alpha
                            };
                            let eff_sa = if let Some(st) = stroke {
                                (cur_alpha * st.opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0)
                            } else {
                                cur_alpha
                            };
                            if eff_fa < 1.0 - 1e-4 || eff_sa < 1.0 - 1e-4 {
                                used_alphas.insert((alpha_key(eff_fa), alpha_key(eff_sa)));
                                if let Some(slot) = page_has_transparency.get_mut(i) {
                                    *slot = true;
                                }
                            }
                        }
                    }
                    Item::BoxShadow { w, h, shadow, .. } if *w > 0.0 && *h > 0.0 => {
                        for (_, layer_alpha) in shadow_layers(shadow, cur_alpha) {
                            if layer_alpha > 0.001 {
                                let ak = alpha_key(layer_alpha);
                                used_alphas.insert((ak, ak));
                                if let Some(slot) = page_has_transparency.get_mut(i) {
                                    *slot = true;
                                }
                            }
                        }
                    }
                    Item::PushState { opacity, .. } => {
                        let is_isolated_group = use_transparency_groups
                            && *opacity < 1.0 - 1e-4
                            && find_matching_pop(items, item_idx).is_some_and(|end_idx| {
                                has_multiple_paint_items(
                                    items.get(item_idx + 1..end_idx).unwrap_or(&[]),
                                )
                            });
                        let eff = (cur_alpha * opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
                        if eff < 1.0 - 1e-4 {
                            let ak = alpha_key(eff);
                            used_alphas.insert((ak, ak));
                            if let Some(slot) = page_has_transparency.get_mut(i) {
                                *slot = true;
                            }
                        }
                        if is_isolated_group {
                            form_group_count += 1;
                            // Inside an isolated Transparency Group Form XObject, compositing starts at full opacity.
                            alpha_stack.push(1.0);
                        } else {
                            alpha_stack.push(eff);
                        }
                    }
                    Item::PushClip { .. } | Item::PushPathClip { .. } => {
                        alpha_stack.push(cur_alpha);
                    }
                    Item::PopState => {
                        alpha_stack.pop();
                    }
                    Item::Anchor { id, x, y } => {
                        let pdf_x = (ox + *x * sc).clamp(0.0, pg.width_pt);
                        let pdf_y = (oy - *y * sc).clamp(0.0, pg.height_pt);
                        anchors.entry(id.clone()).or_insert((i, pdf_x, pdf_y));
                    }
                    Item::Bookmark { level, title, y } if emit_bookmarks && !title.is_empty() => {
                        let pdf_y = (oy - *y * sc).clamp(0.0, pg.height_pt);
                        raw_bookmarks.push((*level, title.clone(), i, pdf_y));
                    }
                    _ => {}
                }
            }
        }
    }
    if used_fonts.is_empty() {
        used_fonts.insert(PdfFontRef::Primary(FontKey {
            family: Family::Sans,
            bold: false,
            italic: false,
        }));
    }

    let font_list: Vec<PdfFontRef> = used_fonts.into_iter().collect();
    let mut font_map: BTreeMap<PdfFontRef, usize> = BTreeMap::new();
    for (idx, fr) in font_list.iter().enumerate() {
        font_map.insert(*fr, idx);
    }

    if pdfa3 {
        for &fr in &font_list {
            if fonts.get(fr).is_none() {
                return Err(RenderError::InvalidInput(
                    "PDF/A-3b requires 100% embedded TrueType fonts; install system TTF fonts or pass --font-dir"
                        .to_string(),
                ));
            }
        }
    }

    let image_list: Vec<usize> = used_images.into_iter().collect();
    let mut image_map: BTreeMap<usize, usize> = BTreeMap::new();
    for (idx, &img_id) in image_list.iter().enumerate() {
        image_map.insert(img_id, idx);
    }

    let alpha_list: Vec<(u16, u16)> = used_alphas.into_iter().collect();
    let mut gs_map: BTreeMap<(u16, u16), usize> = BTreeMap::new();
    for (idx, &ak) in alpha_list.iter().enumerate() {
        gs_map.insert(ak, idx);
    }

    // 2. Allocate deterministic object IDs.
    //    1: Catalog
    //    2: Pages
    //    3: Info
    //    4..: Fonts, Images, ExtGStates, Shadings, Pages (+ Annots), Attachments, PDF/A-3b Metadata & ICC
    let mut next_id = 4usize;

    struct FontObjIds {
        font_ref: PdfFontRef,
        top_id: usize,
        /// `(cid_id, desc_id, file_id, tounicode_id)` when embedded as TrueType Type0.
        ttf_ids: Option<(usize, usize, usize, usize)>,
    }
    let mut font_objs: Vec<FontObjIds> = Vec::with_capacity(font_list.len());
    for &fr in &font_list {
        let top_id = next_id;
        next_id += 1;
        let ttf_ids = if fonts.get(fr).is_some() {
            let ids = (next_id, next_id + 1, next_id + 2, next_id + 3);
            next_id += 4;
            Some(ids)
        } else {
            None
        };
        font_objs.push(FontObjIds {
            font_ref: fr,
            top_id,
            ttf_ids,
        });
    }

    struct ImageObjIds {
        image_id: usize,
        xobj_id: usize,
        smask_id: Option<usize>,
    }
    let mut image_objs: Vec<ImageObjIds> = Vec::with_capacity(image_list.len());
    for &img_id in &image_list {
        let xobj_id = next_id;
        next_id += 1;
        let has_alpha = images.get(img_id).is_some_and(|img| {
            matches!(
                img.encoding,
                ImageEncoding::FlateRgb {
                    compressed_alpha: Some(_),
                    ..
                }
            )
        });
        let smask_id = if has_alpha {
            let sid = next_id;
            next_id += 1;
            Some(sid)
        } else {
            None
        };
        image_objs.push(ImageObjIds {
            image_id: img_id,
            xobj_id,
            smask_id,
        });
    }

    let mut gs_obj_ids: Vec<((u16, u16), usize)> = Vec::with_capacity(alpha_list.len());
    for &ak in &alpha_list {
        gs_obj_ids.push((ak, next_id));
        next_id += 1;
    }

    let mut shading_obj_ids: Vec<usize> = Vec::with_capacity(shading_dicts.len());
    for _ in &shading_dicts {
        shading_obj_ids.push(next_id);
        next_id += 1;
    }

    // Collect per-page interactive URI and internal `#id` link annotations in PDF coordinates.
    let mut page_links: Vec<Vec<([f64; 4], LinkTarget)>> = Vec::with_capacity(page_count);
    for i in 0..page_count {
        let pg = geom_at(i);
        let origin_x = pg.origin_x_pt();
        let origin_y_top = pg.origin_y_top_pt();
        let mut links: Vec<([f64; 4], LinkTarget)> = Vec::new();
        if let Some(items) = pages.get(i) {
            for item in items {
                if let Item::Link { x, y, w, h, target } = item {
                    if *w > 0.0 && *h > 0.0 {
                        let keep = match target {
                            LinkTarget::Uri(u) => is_safe_external_uri(u),
                            LinkTarget::Internal(id) => anchors.contains_key(id),
                        };
                        if keep {
                            let x0 = origin_x + *x * eff_scale;
                            let y0 = origin_y_top - (*y + *h) * eff_scale;
                            let x1 = origin_x + (*x + *w) * eff_scale;
                            let y1 = origin_y_top - *y * eff_scale;
                            // Coalesce contiguous same-line fragments of the same `<a href>`
                            // (e.g. kerning-split words or inline `<strong>` spans) into one
                            // seamless clickable `/Link` rectangle.
                            let merged = if let Some((prev_rect, prev_target)) = links.last_mut() {
                                if prev_target == target
                                    && (prev_rect[1] - y0).abs() <= 2.5
                                    && (prev_rect[3] - y1).abs() <= 2.5
                                    && x0 >= prev_rect[0] - 1.0
                                    && x0 <= prev_rect[2] + 10.0
                                {
                                    prev_rect[0] = prev_rect[0].min(x0);
                                    prev_rect[1] = prev_rect[1].min(y0);
                                    prev_rect[2] = prev_rect[2].max(x1);
                                    prev_rect[3] = prev_rect[3].max(y1);
                                    true
                                } else {
                                    false
                                }
                            } else {
                                false
                            };
                            if !merged {
                                links.push(([x0, y0, x1, y1], target.clone()));
                            }
                        }
                    }
                }
            }
        }
        page_links.push(links);
    }

    struct PageObjIds {
        page_id: usize,
        content_id: usize,
        annot_ids: Vec<usize>,
    }
    let mut page_objs: Vec<PageObjIds> = Vec::with_capacity(page_count);
    for links in &page_links {
        let page_id = next_id;
        let content_id = next_id + 1;
        next_id += 2;
        let mut annot_ids = Vec::with_capacity(links.len());
        for _ in links {
            annot_ids.push(next_id);
            next_id += 1;
        }
        page_objs.push(PageObjIds {
            page_id,
            content_id,
            annot_ids,
        });
    }

    // Isolated Transparency Group Form XObjects (`/Subtype /Form /Group << /S /Transparency /I true >>`)
    let mut form_group_obj_ids: Vec<usize> = Vec::with_capacity(form_group_count);
    for _ in 0..form_group_count {
        form_group_obj_ids.push(next_id);
        next_id += 1;
    }

    // Sort attachments deterministically by filename for the PDF `/EmbeddedFiles` name tree.
    let mut sorted_attachments: Vec<&Attachment> = attachments.iter().collect();
    sorted_attachments.sort_by(|a, b| a.filename.cmp(&b.filename));

    struct AttachmentObjIds<'a> {
        att: &'a Attachment,
        filespec_id: usize,
        stream_id: usize,
    }
    let (names_id, ef_tree_id, att_objs) = if sorted_attachments.is_empty() {
        (None, None, Vec::new())
    } else {
        let nid = next_id;
        let tid = next_id + 1;
        next_id += 2;
        let mut list = Vec::with_capacity(sorted_attachments.len());
        for att in &sorted_attachments {
            let fs_id = next_id;
            let st_id = next_id + 1;
            next_id += 2;
            list.push(AttachmentObjIds {
                att,
                filespec_id: fs_id,
                stream_id: st_id,
            });
        }
        (Some(nid), Some(tid), list)
    };

    let has_doc_meta = meta.title.as_deref().is_some_and(|s| !s.is_empty())
        || meta.author.as_deref().is_some_and(|s| !s.is_empty())
        || meta.subject.as_deref().is_some_and(|s| !s.is_empty())
        || meta.keywords.as_deref().is_some_and(|s| !s.is_empty());
    let metadata_id = if pdfa3 || is_tagged || has_doc_meta {
        let mid = next_id;
        next_id += 1;
        Some(mid)
    } else {
        None
    };
    let icc_profile_id = if pdfa3 {
        let icc = next_id;
        next_id += 1;
        Some(icc)
    } else {
        None
    };

    // Build hierarchical `/Outlines` bookmark tree from `<h1>`–`<h3>` entries.
    struct OutlineNode {
        obj_id: usize,
        title: String,
        page_idx: usize,
        pdf_y: f64,
        parent: Option<usize>,
        children: Vec<usize>,
        descendant_count: usize,
    }
    let (outlines_root_id, outline_root_children, outline_nodes) = if raw_bookmarks.is_empty() {
        (None, Vec::new(), Vec::new())
    } else {
        let root_id = next_id;
        next_id += 1;
        let mut nodes: Vec<OutlineNode> = Vec::with_capacity(raw_bookmarks.len());
        let mut root_children: Vec<usize> = Vec::new();
        let mut stack: Vec<(u8, usize)> = Vec::new();
        for (level, title, page_idx, pdf_y) in raw_bookmarks {
            while stack.last().is_some_and(|&(lvl, _)| lvl >= level) {
                stack.pop();
            }
            let parent = stack.last().map(|&(_, idx)| idx);
            let idx = nodes.len();
            let obj_id = next_id;
            next_id += 1;
            nodes.push(OutlineNode {
                obj_id,
                title,
                page_idx,
                pdf_y,
                parent,
                children: Vec::new(),
                descendant_count: 0,
            });
            if let Some(p) = parent {
                if let Some(pnode) = nodes.get_mut(p) {
                    pnode.children.push(idx);
                }
            } else {
                root_children.push(idx);
            }
            stack.push((level, idx));
        }
        for idx in (0..nodes.len()).rev() {
            let child_ids: Vec<usize> = nodes.get(idx).map_or(Vec::new(), |n| n.children.clone());
            let mut desc = child_ids.len();
            for c in child_ids {
                desc += nodes.get(c).map_or(0, |cn| cn.descendant_count);
            }
            if let Some(n) = nodes.get_mut(idx) {
                n.descendant_count = desc;
            }
        }
        (Some(root_id), root_children, nodes)
    };

    // Build optional ISO 32000-1 `/AcroForm` fillable field & widget annotation structures.
    struct StandaloneFieldObj {
        obj_id: usize,
        page_idx: usize,
        rect: [f64; 4],
        name: String,
        read_only: bool,
        required: bool,
        kind: FormFieldKind,
    }
    struct RadioWidgetObj {
        obj_id: usize,
        page_idx: usize,
        rect: [f64; 4],
        on_name: String,
        checked: bool,
    }
    struct RadioGroupObj {
        parent_id: usize,
        name: String,
        read_only: bool,
        required: bool,
        selected_on_name: Option<String>,
        widgets: Vec<RadioWidgetObj>,
    }

    let sanitize_pdf_name = |raw: &str, fallback: &str| -> String {
        let mut out = String::new();
        for ch in raw.chars() {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                out.push(ch);
            } else if ch.is_whitespace() {
                out.push('_');
            }
        }
        if out.is_empty() || out.eq_ignore_ascii_case("Off") {
            fallback.to_string()
        } else {
            out
        }
    };

    let mut page_form_annots: Vec<Vec<usize>> = vec![Vec::new(); page_count];
    let mut acroform_id: Option<usize> = None;
    let mut acro_helv_obj: Option<usize> = None;
    let mut acro_helv_ref_id: usize = 0;
    let mut acro_ap_id: Option<usize> = None;
    let mut radio_groups: Vec<RadioGroupObj> = Vec::new();
    let mut standalone_fields: Vec<StandaloneFieldObj> = Vec::new();
    let mut acro_root_field_ids: Vec<usize> = Vec::new();

    struct RawRadioEntry {
        page_idx: usize,
        rect: [f64; 4],
        option_value: String,
        checked: bool,
        read_only: bool,
        required: bool,
    }
    struct RawStandaloneEntry {
        page_idx: usize,
        rect: [f64; 4],
        name: String,
        read_only: bool,
        required: bool,
        kind: FormFieldKind,
    }

    if interactive_forms {
        let mut raw_standalone: Vec<RawStandaloneEntry> = Vec::new();
        let mut raw_radio_order: Vec<String> = Vec::new();
        let mut raw_radios: BTreeMap<String, Vec<RawRadioEntry>> = BTreeMap::new();
        let mut used_names: BTreeMap<String, usize> = BTreeMap::new();
        let mut anon_counter = 0usize;

        for i in 0..page_count {
            let pg = geom_at(i);
            let origin_x = pg.origin_x_pt();
            let origin_y_top = pg.origin_y_top_pt();
            if let Some(items) = pages.get(i) {
                for item in items {
                    if let Item::FormField {
                        x,
                        y,
                        w,
                        h,
                        name,
                        read_only,
                        required,
                        kind,
                    } = item
                    {
                        if *w <= 0.0 || *h <= 0.0 {
                            continue;
                        }
                        let x0 = origin_x + *x * eff_scale;
                        let y0 = origin_y_top - (*y + *h) * eff_scale;
                        let x1 = origin_x + (*x + *w) * eff_scale;
                        let y1 = origin_y_top - *y * eff_scale;
                        let rect = [x0, y0, x1, y1];
                        match kind {
                            FormFieldKind::Radio {
                                group,
                                option_value,
                                checked,
                            } => {
                                if !raw_radios.contains_key(group) {
                                    raw_radio_order.push(group.clone());
                                }
                                raw_radios
                                    .entry(group.clone())
                                    .or_default()
                                    .push(RawRadioEntry {
                                        page_idx: i,
                                        rect,
                                        option_value: option_value.clone(),
                                        checked: *checked,
                                        read_only: *read_only,
                                        required: *required,
                                    });
                            }
                            _ => {
                                let base = if name.trim().is_empty() {
                                    anon_counter += 1;
                                    format!("field_{anon_counter}")
                                } else {
                                    name.trim().to_string()
                                };
                                let count = used_names.entry(base.clone()).or_insert(0);
                                *count += 1;
                                let unique = if *count == 1 {
                                    base
                                } else {
                                    format!("{base}_{count}")
                                };
                                raw_standalone.push(RawStandaloneEntry {
                                    page_idx: i,
                                    rect,
                                    name: unique,
                                    read_only: *read_only,
                                    required: *required,
                                    kind: kind.clone(),
                                });
                            }
                        }
                    }
                }
            }
        }

        if !raw_standalone.is_empty() || !raw_radio_order.is_empty() {
            let af_id = next_id;
            next_id += 1;
            acroform_id = Some(af_id);

            if pdfa3 || is_tagged {
                if let Some(first_font) = font_objs.first() {
                    acro_helv_ref_id = first_font.top_id;
                } else {
                    let hid = next_id;
                    next_id += 1;
                    acro_helv_obj = Some(hid);
                    acro_helv_ref_id = hid;
                }
            } else {
                let hid = next_id;
                next_id += 1;
                acro_helv_obj = Some(hid);
                acro_helv_ref_id = hid;
            }

            let ap_id = next_id;
            next_id += 1;
            acro_ap_id = Some(ap_id);

            for group_name in raw_radio_order {
                if let Some(entries) = raw_radios.remove(&group_name) {
                    let parent_id = next_id;
                    next_id += 1;
                    acro_root_field_ids.push(parent_id);
                    let mut widgets = Vec::with_capacity(entries.len());
                    let mut selected_on_name: Option<String> = None;
                    let mut group_ro = false;
                    let mut group_req = false;
                    let mut used_opt_names: BTreeMap<String, usize> = BTreeMap::new();
                    for (idx, entry) in entries.into_iter().enumerate() {
                        let wid = next_id;
                        next_id += 1;
                        if let Some(slot) = page_form_annots.get_mut(entry.page_idx) {
                            slot.push(wid);
                        }
                        let base_on =
                            sanitize_pdf_name(&entry.option_value, &format!("Opt{}", idx + 1));
                        let cnt = used_opt_names.entry(base_on.clone()).or_insert(0);
                        *cnt += 1;
                        let on_name = if *cnt == 1 {
                            base_on
                        } else {
                            format!("{base_on}_{cnt}")
                        };
                        if entry.checked {
                            selected_on_name = Some(on_name.clone());
                        }
                        group_ro |= entry.read_only;
                        group_req |= entry.required;
                        widgets.push(RadioWidgetObj {
                            obj_id: wid,
                            page_idx: entry.page_idx,
                            rect: entry.rect,
                            on_name,
                            checked: entry.checked,
                        });
                    }
                    radio_groups.push(RadioGroupObj {
                        parent_id,
                        name: group_name,
                        read_only: group_ro,
                        required: group_req,
                        selected_on_name,
                        widgets,
                    });
                }
            }

            for entry in raw_standalone {
                let wid = next_id;
                next_id += 1;
                acro_root_field_ids.push(wid);
                if let Some(slot) = page_form_annots.get_mut(entry.page_idx) {
                    slot.push(wid);
                }
                standalone_fields.push(StandaloneFieldObj {
                    obj_id: wid,
                    page_idx: entry.page_idx,
                    rect: entry.rect,
                    name: entry.name,
                    read_only: entry.read_only,
                    required: entry.required,
                    kind: entry.kind,
                });
            }
        }
    }

    // Build optional ISO 14289-1 (PDF/UA-1) `/StructTreeRoot`, `/ParentTree`, and `/StructElem` IDs.
    struct FlatStructElem {
        obj_id: usize,
        parent_obj_id: usize,
        role: String,
        alt: Option<String>,
        lang: Option<String>,
        table_attrs: Option<crate::validate_pdfua::StructTableAttrs>,
        text_content: String,
        link_href: Option<String>,
        child_obj_ids: Vec<usize>,
        mcids: Vec<(usize, usize)>,
        objrs: Vec<(usize, usize)>,
    }
    struct StructTreeState {
        root_id: usize,
        parent_tree_id: usize,
        lang: String,
        elems: Vec<FlatStructElem>,
        text_leaf_indices: Vec<usize>,
        figure_indices: Vec<usize>,
        link_indices: Vec<usize>,
        page_mcid_owners: Vec<Vec<usize>>,
        annot_parent_entries: Vec<(usize, usize)>,
        next_annot_parent_key: usize,
    }
    fn flatten_struct_node(
        node: &crate::validate_pdfua::StructElemNode,
        parent_obj_id: usize,
        next_id: &mut usize,
        elems: &mut Vec<FlatStructElem>,
        text_leaf_indices: &mut Vec<usize>,
        figure_indices: &mut Vec<usize>,
        link_indices: &mut Vec<usize>,
    ) -> usize {
        let obj_id = *next_id;
        *next_id += 1;
        let idx = elems.len();
        let is_figure = node.role == "Figure";
        let is_link = node.role == "Link";
        elems.push(FlatStructElem {
            obj_id,
            parent_obj_id,
            role: node.role.clone(),
            alt: node.alt.clone(),
            lang: node.lang.clone(),
            table_attrs: node.table_attrs.clone(),
            text_content: node.text_content.clone(),
            link_href: node.link_href.clone(),
            child_obj_ids: Vec::with_capacity(node.children.len()),
            mcids: Vec::new(),
            objrs: Vec::new(),
        });
        if is_figure {
            figure_indices.push(idx);
        } else if is_link {
            link_indices.push(idx);
        }
        let mut child_ids = Vec::with_capacity(node.children.len());
        for ch in &node.children {
            let cid = flatten_struct_node(
                ch,
                obj_id,
                next_id,
                elems,
                text_leaf_indices,
                figure_indices,
                link_indices,
            );
            child_ids.push(cid);
        }
        if let Some(slot) = elems.get_mut(idx) {
            slot.child_obj_ids = child_ids;
        }
        if !is_figure && !node.text_content.is_empty() && (node.children.is_empty() || is_link) {
            text_leaf_indices.push(idx);
        }
        obj_id
    }

    let mut struct_state: Option<StructTreeState> = tagging.map(|tag_cfg| {
        let root_id = next_id;
        let parent_tree_id = next_id + 1;
        next_id += 2;
        let mut elems = Vec::new();
        let mut text_leaf_indices = Vec::new();
        let mut figure_indices = Vec::new();
        let mut link_indices = Vec::new();
        flatten_struct_node(
            tag_cfg.struct_tree,
            root_id,
            &mut next_id,
            &mut elems,
            &mut text_leaf_indices,
            &mut figure_indices,
            &mut link_indices,
        );
        StructTreeState {
            root_id,
            parent_tree_id,
            lang: tag_cfg.lang.clone(),
            elems,
            text_leaf_indices,
            figure_indices,
            link_indices,
            page_mcid_owners: vec![Vec::new(); page_count],
            annot_parent_entries: Vec::new(),
            next_annot_parent_key: page_count,
        }
    });

    // 3. Build shared Resource dictionaries.
    let mut font_resources = String::new();
    for (idx, fo) in font_objs.iter().enumerate() {
        if idx > 0 {
            font_resources.push(' ');
        }
        let _ = write!(font_resources, "/F{idx} {} 0 R", fo.top_id);
    }

    let mut xobject_resources = String::new();
    for (idx, io) in image_objs.iter().enumerate() {
        if idx > 0 {
            xobject_resources.push(' ');
        }
        let _ = write!(xobject_resources, "/Im{idx} {} 0 R", io.xobj_id);
    }

    let mut gs_resources = String::new();
    for (idx, &(_, oid)) in gs_obj_ids.iter().enumerate() {
        if idx > 0 {
            gs_resources.push(' ');
        }
        let _ = write!(gs_resources, "/GS{idx} {oid} 0 R");
    }

    let mut shading_resources = String::new();
    for (idx, &oid) in shading_obj_ids.iter().enumerate() {
        if idx > 0 {
            shading_resources.push(' ');
        }
        let _ = write!(shading_resources, "/Sh{idx} {oid} 0 R");
    }

    let mut resources_dict = format!("<< /Font << {font_resources} >>");
    if !xobject_resources.is_empty() {
        let _ = write!(resources_dict, " /XObject << {xobject_resources} >>");
    }
    if !gs_resources.is_empty() {
        let _ = write!(resources_dict, " /ExtGState << {gs_resources} >>");
    }
    if !shading_resources.is_empty() {
        let _ = write!(resources_dict, " /Shading << {shading_resources} >>");
    }
    resources_dict.push_str(" >>");

    let mut kids = String::new();
    for (i, po) in page_objs.iter().enumerate() {
        if i > 0 {
            kids.push(' ');
        }
        let _ = write!(kids, "{} 0 R", po.page_id);
    }

    let mut pdf: Vec<u8> = Vec::with_capacity(8192 + page_count * 1024);
    let mut offsets: Vec<usize> = Vec::with_capacity(next_id);

    // PDF 1.7 header with standard 4-byte binary comment.
    pdf.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");

    let mut write_obj = |id: usize, body: &[u8]| {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    };

    // 1: Catalog
    let mut catalog_dict = "<< /Type /Catalog /Pages 2 0 R".to_string();
    if let Some(nid) = names_id {
        let mut af = String::new();
        for (i, ao) in att_objs.iter().enumerate() {
            if i > 0 {
                af.push(' ');
            }
            let _ = write!(af, "{} 0 R", ao.filespec_id);
        }
        let _ = write!(catalog_dict, " /Names {nid} 0 R /AF [ {af} ]");
    }
    if let Some(mid) = metadata_id {
        let _ = write!(catalog_dict, " /Metadata {mid} 0 R");
    }
    if pdfa3 || struct_state.is_some() {
        catalog_dict.push_str(" /MarkInfo << /Marked true >>");
    }
    if let Some(ref st) = struct_state {
        let _ = write!(
            catalog_dict,
            " /Lang {} /ViewerPreferences << /DisplayDocTitle true >> /StructTreeRoot {} 0 R",
            format_pdf_text_string(&st.lang),
            st.root_id
        );
    }
    if let Some(icc_id) = icc_profile_id {
        let _ = write!(
            catalog_dict,
            " /OutputIntents [ << /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) /RegistryName (http://www.color.org) /Info (sRGB IEC61966-2.1) /DestOutputProfile {icc_id} 0 R >> ]"
        );
    }
    if let Some(oid) = outlines_root_id {
        let _ = write!(catalog_dict, " /Outlines {oid} 0 R /PageMode /UseOutlines");
    }
    if let Some(af_id) = acroform_id {
        let _ = write!(catalog_dict, " /AcroForm {af_id} 0 R");
    }
    catalog_dict.push_str(" >>");
    write_obj(1, catalog_dict.as_bytes());

    // 2: Pages
    let pages_dict = format!("<< /Type /Pages /Kids [ {kids} ] /Count {page_count} >>");
    write_obj(2, pages_dict.as_bytes());

    // 3: Info (deterministic, no timestamps)
    let mut info_dict =
        "<< /Producer (html-css-pdf-rs 0.1.0) /Creator (html-css-pdf-rs)".to_string();
    if let Some(t) = meta.title.as_deref().filter(|s| !s.is_empty()) {
        let _ = write!(info_dict, " /Title {}", format_pdf_text_string(t));
    }
    if let Some(a) = meta.author.as_deref().filter(|s| !s.is_empty()) {
        let _ = write!(info_dict, " /Author {}", format_pdf_text_string(a));
    }
    if let Some(s) = meta.subject.as_deref().filter(|s| !s.is_empty()) {
        let _ = write!(info_dict, " /Subject {}", format_pdf_text_string(s));
    }
    if let Some(k) = meta.keywords.as_deref().filter(|s| !s.is_empty()) {
        let _ = write!(info_dict, " /Keywords {}", format_pdf_text_string(k));
    }
    info_dict.push_str(" >>");
    write_obj(3, info_dict.as_bytes());

    // 4+: Fonts (subsetting each embedded TTF to only the glyphs used in this document)
    let mut font_remaps: BTreeMap<PdfFontRef, BTreeMap<u16, u16>> = BTreeMap::new();
    for fo in &font_objs {
        if let (Some((cid_id, desc_id, file_id, tounicode_id)), Some(ttf_font)) =
            (fo.ttf_ids, fonts.get(fo.font_ref))
        {
            let empty_map = BTreeMap::new();
            let gmap = used_gids.get(&fo.font_ref).unwrap_or(&empty_map);
            let sub = ttf::subset_font(ttf_font, gmap);
            font_remaps.insert(fo.font_ref, sub.old_to_new);

            // Type0 top-level font
            let type0 = format!(
                "<< /Type /Font /Subtype /Type0 /BaseFont /{} /Encoding /Identity-H /DescendantFonts [ {cid_id} 0 R ] /ToUnicode {tounicode_id} 0 R >>",
                sub.base_font_name
            );
            write_obj(fo.top_id, type0.as_bytes());

            // CIDFontType2 descendant
            let cid = format!(
                "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {desc_id} 0 R /CIDToGIDMap /Identity /DW 1000 /W [ {} ] >>",
                sub.base_font_name, sub.widths_array
            );
            write_obj(cid_id, cid.as_bytes());

            // FontDescriptor
            let [x0, y0, x1, y1] = ttf_font.bbox_1000;
            let desc = format!(
                "<< /Type /FontDescriptor /FontName /{} /Flags {} /FontBBox [ {x0} {y0} {x1} {y1} ] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /StemV {} /FontFile2 {file_id} 0 R >>",
                sub.base_font_name,
                ttf_font.flags,
                fmt_num(ttf_font.italic_angle),
                ttf_font.ascent_1000,
                ttf_font.descent_1000,
                ttf_font.cap_height_1000,
                ttf_font.stem_v
            );
            write_obj(desc_id, desc.as_bytes());

            // FontFile2 stream (subsetted + zlib compressed)
            let mut file_obj = Vec::with_capacity(sub.compressed_bytes.len() + 96);
            file_obj.extend_from_slice(
                format!(
                    "<< /Length {} /Length1 {} /Filter /FlateDecode >>\nstream\n",
                    sub.compressed_bytes.len(),
                    sub.raw_len
                )
                .as_bytes(),
            );
            file_obj.extend_from_slice(&sub.compressed_bytes);
            file_obj.extend_from_slice(b"\nendstream");
            write_obj(file_id, &file_obj);

            // ToUnicode CMap stream
            let cmap_bytes = sub.tounicode_cmap.as_bytes();
            let mut cmap_obj = Vec::with_capacity(cmap_bytes.len() + 64);
            cmap_obj.extend_from_slice(
                format!("<< /Length {} >>\nstream\n", cmap_bytes.len()).as_bytes(),
            );
            cmap_obj.extend_from_slice(cmap_bytes);
            cmap_obj.extend_from_slice(b"endstream");
            write_obj(tounicode_id, &cmap_obj);
        } else {
            // Fallback standard Type1 WinAnsi font
            let fk = match fo.font_ref {
                PdfFontRef::Primary(k) => k,
                PdfFontRef::Fallback { bold } => FontKey {
                    family: Family::Sans,
                    bold,
                    italic: false,
                },
            };
            let widths = fk.widths();
            let mut w_str = String::with_capacity(224 * 6);
            for code in 32usize..=255usize {
                if code > 32 {
                    w_str.push(' ');
                }
                let w = widths.get(code).copied().unwrap_or(0.0).round() as i64;
                let _ = write!(w_str, "{w}");
            }
            let dict = format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /{} /Encoding /WinAnsiEncoding /FirstChar 32 /LastChar 255 /Widths [ {w_str} ] >>",
                fk.base_font()
            );
            write_obj(fo.top_id, dict.as_bytes());
        }
    }

    // Images (/XObject)
    for io in &image_objs {
        let Some(img) = images.get(io.image_id) else {
            continue;
        };
        match &img.encoding {
            ImageEncoding::FlateRgb {
                compressed_rgb,
                compressed_alpha,
            } => {
                let smask_entry = match io.smask_id {
                    Some(sid) => format!(" /SMask {sid} 0 R"),
                    None => String::new(),
                };
                let mut xobj = Vec::with_capacity(compressed_rgb.len() + 160);
                xobj.extend_from_slice(
                    format!(
                        "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode{smask_entry} /Length {} >>\nstream\n",
                        img.width,
                        img.height,
                        compressed_rgb.len()
                    )
                    .as_bytes(),
                );
                xobj.extend_from_slice(compressed_rgb);
                xobj.extend_from_slice(b"\nendstream");
                write_obj(io.xobj_id, &xobj);

                if let (Some(sid), Some(alpha_bytes)) = (io.smask_id, compressed_alpha.as_ref()) {
                    let mut sobj = Vec::with_capacity(alpha_bytes.len() + 140);
                    sobj.extend_from_slice(
                        format!(
                            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
                            img.width,
                            img.height,
                            alpha_bytes.len()
                        )
                        .as_bytes(),
                    );
                    sobj.extend_from_slice(alpha_bytes);
                    sobj.extend_from_slice(b"\nendstream");
                    write_obj(sid, &sobj);
                }
            }
            ImageEncoding::DctJpeg {
                raw_jpeg,
                color_space,
            } => {
                let mut xobj = Vec::with_capacity(raw_jpeg.len() + 160);
                xobj.extend_from_slice(
                    format!(
                        "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {} /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
                        img.width,
                        img.height,
                        color_space.pdf_name(),
                        raw_jpeg.len()
                    )
                    .as_bytes(),
                );
                xobj.extend_from_slice(raw_jpeg);
                xobj.extend_from_slice(b"\nendstream");
                write_obj(io.xobj_id, &xobj);
            }
        }
    }

    // ExtGState (/ExtGState) for opacity & soft box-shadow alpha
    for &((fa, sa), oid) in &gs_obj_ids {
        let fa_s = fmt_num(f64::from(fa) / 1000.0);
        let sa_s = fmt_num(f64::from(sa) / 1000.0);
        let gs = format!("<< /Type /ExtGState /ca {fa_s} /CA {sa_s} >>");
        write_obj(oid, gs.as_bytes());
    }

    // Shadings (/Shading) for CSS linear-gradient Type 2 axial shadings
    for (oid, sdict) in shading_obj_ids.iter().zip(shading_dicts.iter()) {
        write_obj(*oid, sdict.as_bytes());
    }

    // Pages + content streams
    let mut total_vector_ops = 0usize;
    let mut shading_cursor = 0usize;
    let mut form_cursor = 0usize;
    let mut emitted_form_groups: Vec<Option<(usize, Vec<u8>)>> = vec![None; form_group_count];
    let mut struct_text_cursor = 0usize;
    let mut struct_fig_cursor = 0usize;
    let mut struct_link_cursor = 0usize;

    let find_text_match =
        |st: &StructTreeState, start: usize, raw_text: &str| -> Option<(usize, usize)> {
            let trimmed = raw_text.trim();
            if trimmed.is_empty() || st.text_leaf_indices.is_empty() {
                return None;
            }
            let probe: String = trimmed
                .split_whitespace()
                .take(3)
                .collect::<Vec<_>>()
                .join(" ");
            let max_scan = (start + 24).min(st.text_leaf_indices.len());
            for pos in start..max_scan {
                if let Some(&eidx) = st.text_leaf_indices.get(pos) {
                    if let Some(el) = st.elems.get(eidx) {
                        if !probe.is_empty() && el.text_content.contains(probe.as_str()) {
                            return Some((pos, eidx));
                        }
                    }
                }
            }
            let first_word = trimmed.split_whitespace().next().unwrap_or("");
            if first_word.len() >= 2 {
                for pos in start..max_scan {
                    if let Some(&eidx) = st.text_leaf_indices.get(pos) {
                        if let Some(el) = st.elems.get(eidx) {
                            if el.text_content.contains(first_word) {
                                return Some((pos, eidx));
                            }
                        }
                    }
                }
            }
            None
        };

    for (i, po) in page_objs.iter().enumerate() {
        let pg = geom_at(i);
        let origin_x = pg.origin_x_pt();
        let origin_y_top = pg.origin_y_top_pt();
        let media_box = format!("[0 0 {} {}]", fmt_num(pg.width_pt), fmt_num(pg.height_pt));
        let mut stream = String::with_capacity(1024);
        let mut next_mcid = 0usize;
        let mut page_direct_forms: Vec<(usize, usize)> = Vec::new();
        let bbox_w = if has_scale && eff_scale < 1.0 {
            (pg.width_pt / eff_scale).max(pg.width_pt)
        } else {
            pg.width_pt
        };
        let bbox_h = if has_scale && eff_scale < 1.0 {
            (pg.height_pt / eff_scale).max(pg.height_pt)
        } else {
            pg.height_pt
        };
        if let Some(items) = pages.get(i) {
            if has_scale {
                let _ = writeln!(
                    stream,
                    "q {} 0 0 {} {} {} cm",
                    fmt_num(eff_scale),
                    fmt_num(eff_scale),
                    fmt_num(origin_x * (1.0 - eff_scale)),
                    fmt_num(origin_y_top * (1.0 - eff_scale))
                );
            }
            let mut alpha_stack = Vec::new();
            if struct_state.is_none() {
                let forms = render_slice_with_groups(
                    items,
                    &mut stream,
                    origin_x,
                    origin_y_top,
                    bbox_w,
                    bbox_h,
                    fonts,
                    &font_map,
                    &font_remaps,
                    &image_map,
                    &gs_map,
                    &font_resources,
                    &xobject_resources,
                    &gs_resources,
                    &shading_resources,
                    &mut shading_cursor,
                    &mut alpha_stack,
                    &mut total_vector_ops,
                    &form_group_obj_ids,
                    &mut form_cursor,
                    &mut emitted_form_groups,
                );
                page_direct_forms.extend(forms);
            } else {
                for (item_idx, item) in items.iter().enumerate() {
                    if let Some(ref mut st) = struct_state {
                        match item {
                            Item::Text { y, text, size, .. } if !text.is_empty() && *size > 0.0 => {
                                let eidx = if let Some((pos, idx)) =
                                    find_text_match(st, struct_text_cursor, text)
                                {
                                    struct_text_cursor = pos;
                                    idx
                                } else {
                                    // Generated prefix/list-marker text (e.g. `REQ-01:` or `1.`):
                                    // look ahead to the next text run on the same baseline so markers
                                    // bind cleanly to their owning `/LI` or `/P` element.
                                    let next_same_line = items
                                        .get(item_idx + 1..)
                                        .unwrap_or(&[])
                                        .iter()
                                        .take(4)
                                        .find_map(|nxt| match nxt {
                                            Item::Text {
                                                y: ny,
                                                text: nt,
                                                size: ns,
                                                ..
                                            } if !nt.is_empty()
                                                && *ns > 0.0
                                                && (ny - y).abs() < 2.5 =>
                                            {
                                                find_text_match(st, struct_text_cursor, nt)
                                            }
                                            _ => None,
                                        });
                                    if let Some((pos, idx)) = next_same_line {
                                        struct_text_cursor = pos;
                                        idx
                                    } else {
                                        st.text_leaf_indices
                                            .get(struct_text_cursor)
                                            .copied()
                                            .unwrap_or(0)
                                    }
                                };
                                let (role_name, elem_obj_id) = st
                                    .elems
                                    .get(eidx)
                                    .map(|el| (el.role.clone(), el.obj_id))
                                    .unwrap_or_else(|| ("P".to_string(), st.root_id));
                                let mcid = next_mcid;
                                next_mcid += 1;
                                if let Some(el) = st.elems.get_mut(eidx) {
                                    el.mcids.push((i, mcid));
                                }
                                if let Some(owners) = st.page_mcid_owners.get_mut(i) {
                                    owners.push(elem_obj_id);
                                }
                                let _ = writeln!(stream, "/{role_name} << /MCID {mcid} >> BDC");
                                render_item(
                                    &mut stream,
                                    item,
                                    origin_x,
                                    origin_y_top,
                                    fonts,
                                    &font_map,
                                    &font_remaps,
                                    &image_map,
                                    &gs_map,
                                    &mut shading_cursor,
                                    &mut alpha_stack,
                                    &mut total_vector_ops,
                                );
                                stream.push_str("EMC\n");
                            }
                            Item::Image { w, h, image_id, .. }
                                if *w > 0.0 && *h > 0.0 && image_map.contains_key(image_id) =>
                            {
                                if let Some(&fidx) = st.figure_indices.get(struct_fig_cursor) {
                                    struct_fig_cursor += 1;
                                    let elem_obj_id =
                                        st.elems.get(fidx).map_or(st.root_id, |el| el.obj_id);
                                    let mcid = next_mcid;
                                    next_mcid += 1;
                                    if let Some(el) = st.elems.get_mut(fidx) {
                                        el.mcids.push((i, mcid));
                                    }
                                    if let Some(owners) = st.page_mcid_owners.get_mut(i) {
                                        owners.push(elem_obj_id);
                                    }
                                    let _ = writeln!(stream, "/Figure << /MCID {mcid} >> BDC");
                                    render_item(
                                        &mut stream,
                                        item,
                                        origin_x,
                                        origin_y_top,
                                        fonts,
                                        &font_map,
                                        &font_remaps,
                                        &image_map,
                                        &gs_map,
                                        &mut shading_cursor,
                                        &mut alpha_stack,
                                        &mut total_vector_ops,
                                    );
                                    stream.push_str("EMC\n");
                                } else {
                                    stream.push_str("/Artifact BMC\n");
                                    render_item(
                                        &mut stream,
                                        item,
                                        origin_x,
                                        origin_y_top,
                                        fonts,
                                        &font_map,
                                        &font_remaps,
                                        &image_map,
                                        &gs_map,
                                        &mut shading_cursor,
                                        &mut alpha_stack,
                                        &mut total_vector_ops,
                                    );
                                    stream.push_str("EMC\n");
                                }
                            }
                            Item::Rect { .. }
                            | Item::RoundRect { .. }
                            | Item::RoundStroke { .. }
                            | Item::LinearGradient { .. }
                            | Item::RadialGradient { .. }
                            | Item::BoxShadow { .. }
                            | Item::Line { .. }
                            | Item::Circle { .. }
                            | Item::Path { .. }
                            | Item::TextShadow { .. } => {
                                stream.push_str("/Artifact BMC\n");
                                render_item(
                                    &mut stream,
                                    item,
                                    origin_x,
                                    origin_y_top,
                                    fonts,
                                    &font_map,
                                    &font_remaps,
                                    &image_map,
                                    &gs_map,
                                    &mut shading_cursor,
                                    &mut alpha_stack,
                                    &mut total_vector_ops,
                                );
                                stream.push_str("EMC\n");
                            }
                            _ => {
                                render_item(
                                    &mut stream,
                                    item,
                                    origin_x,
                                    origin_y_top,
                                    fonts,
                                    &font_map,
                                    &font_remaps,
                                    &image_map,
                                    &gs_map,
                                    &mut shading_cursor,
                                    &mut alpha_stack,
                                    &mut total_vector_ops,
                                );
                            }
                        }
                    }
                }
            }
            if has_scale {
                stream.push_str("Q\n");
            }
        }
        if let Some(mitems) = margin_items.get(i) {
            let mut alpha_stack = Vec::new();
            if struct_state.is_none() {
                let forms = render_slice_with_groups(
                    mitems,
                    &mut stream,
                    0.0,
                    pg.height_pt,
                    pg.width_pt,
                    pg.height_pt,
                    fonts,
                    &font_map,
                    &font_remaps,
                    &image_map,
                    &gs_map,
                    &font_resources,
                    &xobject_resources,
                    &gs_resources,
                    &shading_resources,
                    &mut shading_cursor,
                    &mut alpha_stack,
                    &mut total_vector_ops,
                    &form_group_obj_ids,
                    &mut form_cursor,
                    &mut emitted_form_groups,
                );
                page_direct_forms.extend(forms);
            } else {
                for item in mitems {
                    let wrap_pagination = !matches!(
                        item,
                        Item::PushState { .. }
                            | Item::PushClip { .. }
                            | Item::PushPathClip { .. }
                            | Item::PopState
                            | Item::Link { .. }
                            | Item::Anchor { .. }
                            | Item::Bookmark { .. }
                            | Item::FormField { .. }
                            | Item::PushGrayscale(_)
                            | Item::PopGrayscale
                    );
                    if wrap_pagination {
                        stream.push_str("/Artifact << /Type /Pagination >> BDC\n");
                    }
                    render_item(
                        &mut stream,
                        item,
                        0.0,
                        pg.height_pt,
                        fonts,
                        &font_map,
                        &font_remaps,
                        &image_map,
                        &gs_map,
                        &mut shading_cursor,
                        &mut alpha_stack,
                        &mut total_vector_ops,
                    );
                    if wrap_pagination {
                        stream.push_str("EMC\n");
                    }
                }
            }
        }

        let form_annots = page_form_annots.get(i).map_or(&[][..], Vec::as_slice);
        let annots_entry = if po.annot_ids.is_empty() && form_annots.is_empty() {
            String::new()
        } else {
            let mut refs = String::new();
            for (idx, aid) in po.annot_ids.iter().chain(form_annots.iter()).enumerate() {
                if idx > 0 {
                    refs.push(' ');
                }
                let _ = write!(refs, "{aid} 0 R");
            }
            format!(" /Annots [ {refs} ]")
        };

        let struct_page_entry = if struct_state.is_some() {
            format!(" /StructParents {i} /Tabs /S")
        } else {
            String::new()
        };

        let group_entry = if page_has_transparency.get(i).copied().unwrap_or(false) {
            " /Group << /Type /Group /S /Transparency /CS /DeviceRGB >>"
        } else {
            ""
        };

        let page_resources = if page_direct_forms.is_empty() {
            resources_dict.clone()
        } else {
            build_resources_dict(
                &font_resources,
                &xobject_resources,
                &page_direct_forms,
                &gs_resources,
                &shading_resources,
            )
        };

        let page_dict = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox {media_box} /Resources {page_resources}{group_entry}{annots_entry}{struct_page_entry} /Contents {} 0 R >>",
            po.content_id
        );
        write_obj(po.page_id, page_dict.as_bytes());

        let content_bytes = stream.as_bytes();
        let mut content_obj = Vec::with_capacity(content_bytes.len() + 64);
        content_obj.extend_from_slice(
            format!("<< /Length {} >>\nstream\n", content_bytes.len()).as_bytes(),
        );
        content_obj.extend_from_slice(content_bytes);
        content_obj.extend_from_slice(b"endstream");
        write_obj(po.content_id, &content_obj);

        if let Some(links) = page_links.get(i) {
            for (aid, (rect, target)) in po.annot_ids.iter().zip(links.iter()) {
                let struct_parent_part = if let Some(ref mut st) = struct_state {
                    let target_href = match target {
                        LinkTarget::Uri(u) => u.clone(),
                        LinkTarget::Internal(id) => format!("#{id}"),
                    };
                    let mut chosen: Option<usize> = None;
                    let max_scan = (struct_link_cursor + 16).min(st.link_indices.len());
                    for pos in struct_link_cursor..max_scan {
                        if let Some(&lidx) = st.link_indices.get(pos) {
                            if st.elems.get(lidx).and_then(|el| el.link_href.as_deref())
                                == Some(target_href.as_str())
                            {
                                chosen = Some(lidx);
                                struct_link_cursor = pos + 1;
                                break;
                            }
                        }
                    }
                    if chosen.is_none() {
                        if let Some(&lidx) = st.link_indices.get(struct_link_cursor) {
                            chosen = Some(lidx);
                            struct_link_cursor += 1;
                        }
                    }
                    if let Some(lidx) = chosen {
                        let key = st.next_annot_parent_key;
                        st.next_annot_parent_key += 1;
                        if let Some(el) = st.elems.get_mut(lidx) {
                            el.objrs.push((po.page_id, *aid));
                            st.annot_parent_entries.push((key, el.obj_id));
                        }
                        format!(" /StructParent {key}")
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                };
                let annot = match target {
                    LinkTarget::Uri(uri) => {
                        let uri_esc = pdf_escape_winansi(uri.as_bytes());
                        let contents_str = format_pdf_text_string(uri);
                        format!(
                            "<< /Type /Annot /Subtype /Link /F 4 /Contents {contents_str}{struct_parent_part} /Rect [ {} {} {} {} ] /Border [ 0 0 0 ] /A << /Type /Action /S /URI /URI ({uri_esc}) >> >>",
                            fmt_num(rect[0]),
                            fmt_num(rect[1]),
                            fmt_num(rect[2]),
                            fmt_num(rect[3])
                        )
                    }
                    LinkTarget::Internal(anchor_id) => {
                        let (target_page_idx, target_x, target_y) = anchors
                            .get(anchor_id)
                            .copied()
                            .unwrap_or((0, 0.0, pg.height_pt));
                        let target_page_obj = page_objs
                            .get(target_page_idx)
                            .map_or(po.page_id, |p| p.page_id);
                        let contents_str = format_pdf_text_string(anchor_id);
                        format!(
                            "<< /Type /Annot /Subtype /Link /F 4 /Contents {contents_str}{struct_parent_part} /Rect [ {} {} {} {} ] /Border [ 0 0 0 ] /A << /Type /Action /S /GoTo /D [ {target_page_obj} 0 R /XYZ {} {} null ] >> >>",
                            fmt_num(rect[0]),
                            fmt_num(rect[1]),
                            fmt_num(rect[2]),
                            fmt_num(rect[3]),
                            fmt_num(target_x),
                            fmt_num(target_y)
                        )
                    }
                };
                write_obj(*aid, annot.as_bytes());
            }
        }
    }

    // Emit isolated Transparency Group Form XObjects in exact ascending object ID order.
    for (fm_idx, &oid) in form_group_obj_ids.iter().enumerate() {
        if let Some(Some((_, bytes))) = emitted_form_groups.get(fm_idx) {
            write_obj(oid, bytes);
        } else {
            write_obj(
                oid,
                b"<< /Type /XObject /Subtype /Form /FormType 1 /BBox [ 0 0 1 1 ] /Resources << >> /Length 0 >>\nstream\n\nendstream",
            );
        }
    }

    // Embedded file attachments (`/Names` -> `/EmbeddedFiles` + `/AF`)
    if let (Some(nid), Some(tid)) = (names_id, ef_tree_id) {
        let names_dict = format!("<< /EmbeddedFiles {tid} 0 R >>");
        write_obj(nid, names_dict.as_bytes());

        let mut tree_entries = String::new();
        for (idx, ao) in att_objs.iter().enumerate() {
            if idx > 0 {
                tree_entries.push(' ');
            }
            let _ = write!(
                tree_entries,
                "{} {} 0 R",
                format_pdf_text_string(&ao.att.filename),
                ao.filespec_id
            );
        }
        let tree_dict = format!("<< /Names [ {tree_entries} ] >>");
        write_obj(tid, tree_dict.as_bytes());

        for ao in &att_objs {
            let fname_ascii = pdf_escape_winansi(&fonts::encode(&ao.att.filename));
            let fname_uf = format_pdf_text_string(&ao.att.filename);
            let desc_part = match ao.att.description.as_deref().filter(|s| !s.is_empty()) {
                Some(d) => format!(" /Desc {}", format_pdf_text_string(d)),
                None => String::new(),
            };
            let rel = ao
                .att
                .relationship
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    if pdfa3 && ao.att.mime_type.to_ascii_lowercase().contains("xml") {
                        "Alternative"
                    } else {
                        "Data"
                    }
                });
            let rel_name = encode_pdf_name(rel);
            let fs_dict = format!(
                "<< /Type /Filespec /F ({fname_ascii}) /UF {fname_uf}{desc_part} /AFRelationship /{rel_name} /EF << /F {} 0 R /UF {} 0 R >> >>",
                ao.stream_id, ao.stream_id
            );
            write_obj(ao.filespec_id, fs_dict.as_bytes());

            let mime_name = encode_pdf_name(&ao.att.mime_type);
            let compressed = ttf::zlib_compress(&ao.att.data).unwrap_or_default();
            let checksum_hex = crate::facturx::md5_hex(&ao.att.data);
            let params_dict = if pdfa3 {
                format!(
                    "<< /Size {} /CheckSum <{checksum_hex}> /CreationDate (D:20260101000000Z) /ModDate (D:20260101000000Z) >>",
                    ao.att.data.len()
                )
            } else {
                format!(
                    "<< /Size {} /CheckSum <{checksum_hex}> >>",
                    ao.att.data.len()
                )
            };
            let mut ef_obj = Vec::with_capacity(compressed.len() + 180);
            ef_obj.extend_from_slice(
                format!(
                    "<< /Type /EmbeddedFile /Subtype /{mime_name} /Filter /FlateDecode /Params {params_dict} /Length {} >>\nstream\n",
                    compressed.len()
                )
                .as_bytes(),
            );
            ef_obj.extend_from_slice(&compressed);
            ef_obj.extend_from_slice(b"\nendstream");
            write_obj(ao.stream_id, &ef_obj);
        }
    }

    // XMP Metadata stream (uncompressed XML per ISO 19005-3 / ISO 14289-1 / PDF 1.7)
    if let Some(mid) = metadata_id {
        let xmp = build_xmp_metadata(meta, &sorted_attachments, pdfa3, is_tagged, facturx_meta);
        let xmp_bytes = xmp.as_bytes();
        let mut xmp_obj = Vec::with_capacity(xmp_bytes.len() + 96);
        xmp_obj.extend_from_slice(
            format!(
                "<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n",
                xmp_bytes.len()
            )
            .as_bytes(),
        );
        xmp_obj.extend_from_slice(xmp_bytes);
        xmp_obj.extend_from_slice(b"endstream");
        write_obj(mid, &xmp_obj);
    }

    // PDF/A-3b sRGB ICC v2.1 OutputIntent profile
    if let Some(icc_id) = icc_profile_id {
        let icc_raw = build_srgb_icc_profile();
        let icc_compressed = ttf::zlib_compress(&icc_raw).unwrap_or(icc_raw);
        let mut icc_obj = Vec::with_capacity(icc_compressed.len() + 128);
        icc_obj.extend_from_slice(
            format!(
                "<< /N 3 /Filter /FlateDecode /Length {} >>\nstream\n",
                icc_compressed.len()
            )
            .as_bytes(),
        );
        icc_obj.extend_from_slice(&icc_compressed);
        icc_obj.extend_from_slice(b"\nendstream");
        write_obj(icc_id, &icc_obj);
    }

    // Document Outline (`/Outlines` hierarchical bookmark tree)
    if let Some(root_id) = outlines_root_id {
        let first_id = outline_root_children
            .first()
            .and_then(|&i| outline_nodes.get(i))
            .map_or(root_id, |n| n.obj_id);
        let last_id = outline_root_children
            .last()
            .and_then(|&i| outline_nodes.get(i))
            .map_or(root_id, |n| n.obj_id);
        let root_dict = format!(
            "<< /Type /Outlines /First {first_id} 0 R /Last {last_id} 0 R /Count {} >>",
            outline_nodes.len()
        );
        write_obj(root_id, root_dict.as_bytes());

        for (idx, node) in outline_nodes.iter().enumerate() {
            let parent_obj = node
                .parent
                .and_then(|p| outline_nodes.get(p))
                .map_or(root_id, |p| p.obj_id);
            let siblings: &[usize] = match node.parent {
                Some(p) => outline_nodes
                    .get(p)
                    .map_or(&[][..], |pn| pn.children.as_slice()),
                None => outline_root_children.as_slice(),
            };
            let pos = siblings.iter().position(|&s| s == idx).unwrap_or(0);
            let prev_part = if pos > 0 {
                siblings
                    .get(pos - 1)
                    .and_then(|&s| outline_nodes.get(s))
                    .map(|n| format!(" /Prev {} 0 R", n.obj_id))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let next_part = siblings
                .get(pos + 1)
                .and_then(|&s| outline_nodes.get(s))
                .map(|n| format!(" /Next {} 0 R", n.obj_id))
                .unwrap_or_default();
            let kids_part = if !node.children.is_empty() {
                let cf = node
                    .children
                    .first()
                    .and_then(|&c| outline_nodes.get(c))
                    .map_or(node.obj_id, |n| n.obj_id);
                let cl = node
                    .children
                    .last()
                    .and_then(|&c| outline_nodes.get(c))
                    .map_or(node.obj_id, |n| n.obj_id);
                format!(
                    " /First {cf} 0 R /Last {cl} 0 R /Count {}",
                    node.descendant_count
                )
            } else {
                String::new()
            };
            let target_page_obj = page_objs
                .get(node.page_idx)
                .or_else(|| page_objs.first())
                .map_or(2, |p| p.page_id);
            let item_dict = format!(
                "<< /Title {} /Parent {parent_obj} 0 R{prev_part}{next_part}{kids_part} /Dest [ {target_page_obj} 0 R /XYZ 0 {} null ] >>",
                format_pdf_text_string(&node.title),
                fmt_num(node.pdf_y)
            );
            write_obj(node.obj_id, item_dict.as_bytes());
        }
    }

    // Interactive `/AcroForm` dictionary, `/DR` font, shared empty normal `/AP`, and widgets
    if let (Some(af_id), Some(ap_id)) = (acroform_id, acro_ap_id) {
        let mut fields_refs = String::new();
        for (idx, fid) in acro_root_field_ids.iter().enumerate() {
            if idx > 0 {
                fields_refs.push(' ');
            }
            let _ = write!(fields_refs, "{fid} 0 R");
        }
        let af_dict = format!(
            "<< /Fields [ {fields_refs} ] /DA (/Helv 9 Tf 0 0 0 rg) /DR << /Font << /Helv {acro_helv_ref_id} 0 R >> >> >>"
        );
        write_obj(af_id, af_dict.as_bytes());

        if let Some(hid) = acro_helv_obj {
            write_obj(
                hid,
                b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
            );
        }

        write_obj(
            ap_id,
            b"<< /Type /XObject /Subtype /Form /BBox [ 0 0 1 1 ] /Resources << >> /Length 0 >>\nstream\n\nendstream",
        );

        for rg in &radio_groups {
            let mut kids_refs = String::new();
            for (idx, w) in rg.widgets.iter().enumerate() {
                if idx > 0 {
                    kids_refs.push(' ');
                }
                let _ = write!(kids_refs, "{} 0 R", w.obj_id);
            }
            // Radio (bit 16 = 32768) | NoToggleToOff (bit 15 = 16384) = 49152
            let mut ff: u32 = 49152;
            if rg.read_only {
                ff |= 1;
            }
            if rg.required {
                ff |= 2;
            }
            let val_part = match rg.selected_on_name.as_deref() {
                Some(on) => format!(" /V /{on} /DV /{on}"),
                None => " /V /Off /DV /Off".to_string(),
            };
            let parent_dict = format!(
                "<< /FT /Btn /Ff {ff} /T {}{val_part} /Kids [ {kids_refs} ] >>",
                format_pdf_text_string(&rg.name)
            );
            write_obj(rg.parent_id, parent_dict.as_bytes());

            for w in &rg.widgets {
                let page_id = page_objs
                    .get(w.page_idx)
                    .or_else(|| page_objs.first())
                    .map_or(2, |p| p.page_id);
                let as_state = if w.checked { w.on_name.as_str() } else { "Off" };
                let wdict = format!(
                    "<< /Type /Annot /Subtype /Widget /Parent {} 0 R /P {page_id} 0 R /F 4 /Border [ 0 0 0 ] /Rect [ {} {} {} {} ] /AS /{as_state} /AP << /N << /{} {ap_id} 0 R /Off {ap_id} 0 R >> >> >>",
                    rg.parent_id,
                    fmt_num(w.rect[0]),
                    fmt_num(w.rect[1]),
                    fmt_num(w.rect[2]),
                    fmt_num(w.rect[3]),
                    w.on_name
                );
                write_obj(w.obj_id, wdict.as_bytes());
            }
        }

        for sf in &standalone_fields {
            let page_id = page_objs
                .get(sf.page_idx)
                .or_else(|| page_objs.first())
                .map_or(2, |p| p.page_id);
            let rect_s = format!(
                "[ {} {} {} {} ]",
                fmt_num(sf.rect[0]),
                fmt_num(sf.rect[1]),
                fmt_num(sf.rect[2]),
                fmt_num(sf.rect[3])
            );
            let t_str = format_pdf_text_string(&sf.name);
            let mut base_ff: u32 = 0;
            if sf.read_only {
                base_ff |= 1;
            }
            if sf.required {
                base_ff |= 2;
            }
            let dict = match &sf.kind {
                FormFieldKind::Text {
                    value,
                    multiline,
                    password,
                    font_size,
                    color,
                } => {
                    let mut ff = base_ff;
                    if *multiline {
                        ff |= 4096;
                    }
                    if *password {
                        ff |= 8192;
                    }
                    let v_str = format_pdf_text_string(value);
                    let da = format!(
                        "/Helv {} Tf {} {} {} rg",
                        fmt_num(font_size.clamp(4.0, 48.0)),
                        fmt_num(color.r),
                        fmt_num(color.g),
                        fmt_num(color.b)
                    );
                    let ff_part = if ff != 0 {
                        format!(" /Ff {ff}")
                    } else {
                        String::new()
                    };
                    format!(
                        "<< /Type /Annot /Subtype /Widget /FT /Tx /T {t_str} /V {v_str} /DV {v_str} /DA ({da}){ff_part} /P {page_id} 0 R /F 4 /Border [ 0 0 0 ] /Rect {rect_s} /AP << /N {ap_id} 0 R >> >>"
                    )
                }
                FormFieldKind::Checkbox { checked } => {
                    let st = if *checked { "Yes" } else { "Off" };
                    let ff_part = if base_ff != 0 {
                        format!(" /Ff {base_ff}")
                    } else {
                        String::new()
                    };
                    format!(
                        "<< /Type /Annot /Subtype /Widget /FT /Btn /T {t_str} /V /{st} /DV /{st} /AS /{st}{ff_part} /P {page_id} 0 R /F 4 /Border [ 0 0 0 ] /Rect {rect_s} /AP << /N << /Yes {ap_id} 0 R /Off {ap_id} 0 R >> >> >>"
                    )
                }
                FormFieldKind::Select {
                    options,
                    selected,
                    font_size,
                    color,
                } => {
                    // Combo flag (bit 18 = 131072)
                    let ff = base_ff | 131072;
                    let mut opt_arr = String::new();
                    for (idx, opt) in options.iter().enumerate() {
                        if idx > 0 {
                            opt_arr.push(' ');
                        }
                        opt_arr.push_str(&format_pdf_text_string(opt));
                    }
                    let v_str = format_pdf_text_string(selected);
                    let da = format!(
                        "/Helv {} Tf {} {} {} rg",
                        fmt_num(font_size.clamp(4.0, 48.0)),
                        fmt_num(color.r),
                        fmt_num(color.g),
                        fmt_num(color.b)
                    );
                    format!(
                        "<< /Type /Annot /Subtype /Widget /FT /Ch /Ff {ff} /T {t_str} /Opt [ {opt_arr} ] /V {v_str} /DV {v_str} /DA ({da}) /P {page_id} 0 R /F 4 /Border [ 0 0 0 ] /Rect {rect_s} /AP << /N {ap_id} 0 R >> >>"
                    )
                }
                FormFieldKind::Radio { .. } => String::new(),
            };
            if !dict.is_empty() {
                write_obj(sf.obj_id, dict.as_bytes());
            }
        }
    }

    // ISO 14289-1 (PDF/UA-1) `/StructTreeRoot`, `/ParentTree`, and `/StructElem` hierarchy
    if let Some(ref st) = struct_state {
        let doc_elem_id = st.elems.first().map_or(st.root_id, |e| e.obj_id);
        let root_dict = format!(
            "<< /Type /StructTreeRoot /K [ {doc_elem_id} 0 R ] /ParentTree {} 0 R /ParentTreeNextKey {} /RoleMap << >> >>",
            st.parent_tree_id, st.next_annot_parent_key
        );
        write_obj(st.root_id, root_dict.as_bytes());

        let mut nums = String::new();
        for (pidx, owners) in st.page_mcid_owners.iter().enumerate() {
            if !nums.is_empty() {
                nums.push(' ');
            }
            let _ = write!(nums, "{pidx} [");
            for oid in owners {
                let _ = write!(nums, " {oid} 0 R");
            }
            nums.push_str(" ]");
        }
        for &(akey, oid) in &st.annot_parent_entries {
            if !nums.is_empty() {
                nums.push(' ');
            }
            let _ = write!(nums, "{akey} {oid} 0 R");
        }
        let parent_tree_dict = format!("<< /Nums [ {nums} ] >>");
        write_obj(st.parent_tree_id, parent_tree_dict.as_bytes());

        let first_page_obj = page_objs.first().map_or(2, |p| p.page_id);
        for el in &st.elems {
            let role_name = encode_pdf_name(&el.role);
            let mut sdict = format!(
                "<< /Type /StructElem /S /{role_name} /P {} 0 R",
                el.parent_obj_id
            );
            if let Some(ref alt) = el.alt {
                let _ = write!(sdict, " /Alt {}", format_pdf_text_string(alt));
            }
            if let Some(ref lang) = el.lang {
                let _ = write!(sdict, " /Lang {}", format_pdf_text_string(lang));
            }
            if let Some(ref ta) = el.table_attrs {
                let mut attr_s = "<< /O /Table".to_string();
                if let Some(scope) = ta.scope {
                    let _ = write!(attr_s, " /Scope /{scope}");
                }
                if ta.col_span > 1 {
                    let _ = write!(attr_s, " /ColSpan {}", ta.col_span);
                }
                if ta.row_span > 1 {
                    let _ = write!(attr_s, " /RowSpan {}", ta.row_span);
                }
                attr_s.push_str(" >>");
                let _ = write!(sdict, " /A {attr_s}");
            }

            let first_mcid_page = el.mcids.first().map(|&(p, _)| p);
            let all_same_page =
                first_mcid_page.is_some_and(|p0| el.mcids.iter().all(|&(p, _)| p == p0));
            if let Some(p0) = first_mcid_page {
                if all_same_page {
                    let pg_obj = page_objs.get(p0).map_or(first_page_obj, |p| p.page_id);
                    let _ = write!(sdict, " /Pg {pg_obj} 0 R");
                }
            } else if el.role == "Figure" {
                let _ = write!(sdict, " /Pg {first_page_obj} 0 R");
            }

            let mut k_parts: Vec<String> = Vec::new();
            for &cid in &el.child_obj_ids {
                k_parts.push(format!("{cid} 0 R"));
            }
            for &(pidx, mcid) in &el.mcids {
                if all_same_page {
                    k_parts.push(mcid.to_string());
                } else {
                    let pg_obj = page_objs.get(pidx).map_or(first_page_obj, |p| p.page_id);
                    k_parts.push(format!("<< /Type /MCR /Pg {pg_obj} 0 R /MCID {mcid} >>"));
                }
            }
            for &(pg_obj, annot_obj) in &el.objrs {
                k_parts.push(format!(
                    "<< /Type /OBJR /Pg {pg_obj} 0 R /Obj {annot_obj} 0 R >>"
                ));
            }
            if !k_parts.is_empty() {
                let _ = write!(sdict, " /K [ {} ]", k_parts.join(" "));
            }
            sdict.push_str(" >>");
            write_obj(el.obj_id, sdict.as_bytes());
        }
    }

    // Cross-reference table
    let xref_pos = pdf.len();
    let size = offsets.len() + 1;
    let id_part = if pdfa3 || is_tagged {
        let id_hex = deterministic_pdf_id_hex(&pdf);
        format!(" /ID [<{id_hex}> <{id_hex}>]")
    } else {
        String::new()
    };
    pdf.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for off in &offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {size} /Root 1 0 R /Info 3 0 R{id_part} >>\nstartxref\n{xref_pos}\n%%EOF\n"
        )
        .as_bytes(),
    );

    Ok(WrittenPdf {
        bytes: pdf,
        vector_op_count: total_vector_ops,
    })
}

/// Inspect a PDF byte slice and return structural metadata (header version,
/// xref/EOF presence, page count, MediaBox dimensions, fonts, drawing ops).
pub fn inspect_pdf(bytes: &[u8]) -> Result<PdfInfo, RenderError> {
    if !bytes.starts_with(b"%PDF-") {
        return Err(RenderError::InvalidInput(
            "input does not start with %PDF- magic".to_string(),
        ));
    }
    let header_end = bytes
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
        .unwrap_or(bytes.len().min(16));
    let version = String::from_utf8_lossy(bytes.get(5..header_end).unwrap_or(b""))
        .trim()
        .to_string();

    let lossy = String::from_utf8_lossy(bytes);
    let has_xref = lossy.contains("\nxref\n")
        || lossy.contains("\rxref\r")
        || lossy.contains("\nxref\r")
        || lossy.contains("/Type /XRef")
        || lossy.contains("/Type/XRef");
    let has_eof = lossy.trim_end().ends_with("%%EOF");

    // Extract /MediaBox [ x0 y0 x1 y1 ] entries
    let mut media_boxes = Vec::new();
    let mut scan = lossy.as_ref();
    while let Some(pos) = scan.find("/MediaBox") {
        let after = scan.get(pos + 9..).unwrap_or("");
        if let Some(lb) = after.find('[') {
            if let Some(rb) = after.get(lb + 1..).and_then(|s| s.find(']')) {
                let inner = after.get(lb + 1..lb + 1 + rb).unwrap_or("");
                let nums: Vec<f64> = inner
                    .split_whitespace()
                    .filter_map(|t| t.parse::<f64>().ok())
                    .filter(|n| n.is_finite())
                    .collect();
                if nums.len() == 4 {
                    if let (Some(&a), Some(&b), Some(&c), Some(&d)) =
                        (nums.first(), nums.get(1), nums.get(2), nums.get(3))
                    {
                        media_boxes.push([a, b, c, d]);
                    }
                }
                scan = after.get(lb + 1 + rb + 1..).unwrap_or("");
                continue;
            }
        }
        scan = after;
    }

    // Count /Type /Page (not /Pages)
    let mut page_count = 0usize;
    let mut pscan = lossy.as_ref();
    while let Some(pos) = pscan.find("/Type") {
        let after = pscan.get(pos + 5..).unwrap_or("").trim_start();
        if let Some(rest) = after.strip_prefix("/Page") {
            let next_is_delim = rest
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
            if next_is_delim {
                page_count += 1;
            }
        }
        pscan = after;
    }
    if page_count == 0 {
        page_count = media_boxes.len();
    }

    // Count top-level /Type /Font (excluding descendant /CIDFontType2 dictionaries)
    let mut font_count = 0usize;
    let mut fscan = lossy.as_ref();
    while let Some(pos) = fscan.find("/Type") {
        let after = fscan.get(pos + 5..).unwrap_or("").trim_start();
        if let Some(rest) = after.strip_prefix("/Font") {
            let next_is_delim = rest
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
            if next_is_delim {
                let head = rest.get(..rest.len().min(48)).unwrap_or("");
                if !head.contains("/CIDFontType") {
                    font_count += 1;
                }
            }
        }
        fscan = after;
    }

    // Count uncompressed stream vector/text ops (skipping filtered binary streams)
    let mut vector_op_count = 0usize;
    let mut text_op_count = 0usize;
    let mut sscan = lossy.as_ref();
    while let Some(st) = sscan.find("stream\n") {
        let before = sscan.get(..st).unwrap_or("");
        let dict_tail = before.get(before.len().saturating_sub(240)..).unwrap_or("");
        let is_filtered = dict_tail.contains("/Filter");
        let body_start = sscan.get(st + 7..).unwrap_or("");
        let Some(en) = body_start.find("endstream") else {
            break;
        };
        if !is_filtered {
            let body = body_start.get(..en).unwrap_or("");
            for line in body.lines() {
                let trimmed = line.trim();
                if trimmed.contains(" re f")
                    || trimmed.ends_with(" re")
                    || trimmed == "f"
                    || trimmed == "f*"
                    || trimmed == "f Q"
                    || trimmed == "f* Q"
                    || trimmed == "B Q"
                    || trimmed == "B* Q"
                    || trimmed == "S Q"
                    || trimmed == "S"
                    || trimmed.ends_with(" l S Q")
                    || trimmed.ends_with(" l S")
                    || trimmed.ends_with(" Do Q")
                    || trimmed.ends_with(" sh Q")
                    || trimmed.ends_with(" f Q")
                {
                    vector_op_count += 1;
                }
                if trimmed.contains(") Tj") || trimmed.contains("> Tj") || trimmed.contains("] TJ")
                {
                    text_op_count += 1;
                }
            }
        }
        sscan = body_start.get(en + 9..).unwrap_or("");
    }

    let link_count =
        lossy.matches("/Subtype /Link").count() + lossy.matches("/Subtype/Link").count();
    let mut internal_link_count = 0usize;
    let mut outline_count = 0usize;
    for line in lossy.lines() {
        if (line.contains("/Subtype /Link") || line.contains("/Subtype/Link"))
            && (line.contains("/S /GoTo")
                || line.contains("/S/GoTo")
                || line.contains("/Dest [")
                || line.contains("/Dest["))
        {
            internal_link_count += 1;
        }
        if line.contains("/Title ") && line.contains("/Parent ") && line.contains("/Dest [") {
            outline_count += 1;
        }
    }
    let has_outlines = lossy.contains("/Type /Outlines") || lossy.contains("/Type/Outlines");
    let has_acroform = lossy.contains("/AcroForm ") || lossy.contains("/AcroForm<");
    let form_field_count = lossy.matches("/FT /Tx").count()
        + lossy.matches("/FT /Btn").count()
        + lossy.matches("/FT /Ch").count();
    let attachment_count =
        lossy.matches("/Type /EmbeddedFile").count() + lossy.matches("/Type/EmbeddedFile").count();
    let has_xmp_metadata = lossy.contains("/Type /Metadata") && lossy.contains("pdfaid:part>3<");
    let has_output_intent = lossy.contains("/OutputIntents") && lossy.contains("/GTS_PDFA1");
    let has_trailer_id = lossy.contains("/ID [<") || lossy.contains("/ID [ <");
    let unembedded_font_count = lossy.matches("/Subtype /Type1").count();
    let shading_count =
        lossy.matches("/ShadingType 2").count() + lossy.matches("/ShadingType 3").count();
    let extgstate_count = lossy.matches("/Type /ExtGState").count();
    let is_encrypted = lossy.contains("/Encrypt ")
        || lossy.contains("/Encrypt<")
        || lossy.contains("/Filter /Standard");
    let facturx_profile = lossy.find("<fx:ConformanceLevel>").and_then(|start| {
        let rest = lossy.get(start + "<fx:ConformanceLevel>".len()..)?;
        let end = rest.find("</fx:ConformanceLevel>")?;
        let val = rest.get(..end)?.trim();
        if val.is_empty() {
            None
        } else {
            Some(val.to_string())
        }
    });
    let has_facturx = has_xmp_metadata
        && has_output_intent
        && attachment_count > 0
        && lossy.contains("/AF [")
        && lossy.contains("/AFRelationship /Alternative")
        && lossy.contains("pdfaExtension:schemas")
        && facturx_profile.is_some();
    let has_struct_tree =
        lossy.contains("/StructTreeRoot ") || lossy.contains("/Type /StructTreeRoot");
    let is_tagged = has_struct_tree
        && (lossy.contains("/Marked true") || lossy.contains("/MarkInfo << /Marked true >>"));
    let has_pdfua_xmp = lossy.contains("pdfuaid:part>1<") || lossy.contains("pdfuaid:part=\"1\"");
    let doc_lang = lossy.find("/Lang (").and_then(|start| {
        let rest = lossy.get(start + 7..)?;
        let end = rest.find(')')?;
        let val = rest.get(..end)?.trim();
        if val.is_empty() {
            None
        } else {
            Some(val.to_string())
        }
    });
    let has_integrity_seal = (lossy.contains("/Type /Sig") || lossy.contains("/Type/Sig"))
        && lossy.contains("/ByteRange");

    Ok(PdfInfo {
        version,
        byte_len: bytes.len(),
        has_xref,
        has_eof,
        page_count,
        media_boxes,
        font_count,
        vector_op_count,
        text_op_count,
        link_count,
        internal_link_count,
        attachment_count,
        has_xmp_metadata,
        has_output_intent,
        has_trailer_id,
        unembedded_font_count,
        shading_count,
        extgstate_count,
        has_outlines,
        outline_count,
        has_acroform,
        form_field_count,
        is_encrypted,
        has_facturx,
        facturx_profile,
        is_tagged,
        has_struct_tree,
        has_pdfua_xmp,
        doc_lang,
        has_integrity_seal,
    })
}

fn decode_pdf_text_obj(obj: &crate::merge::PdfObj) -> Option<String> {
    let raw = obj.decode_string_bytes()?;
    if raw.len() >= 2 && raw.first() == Some(&0xFE) && raw.get(1) == Some(&0xFF) {
        let mut units = Vec::with_capacity((raw.len().saturating_sub(2)) / 2);
        let mut i = 2usize;
        while i + 1 < raw.len() {
            let hi = raw.get(i).copied().unwrap_or(0);
            let lo = raw.get(i + 1).copied().unwrap_or(0);
            units.push(u16::from_be_bytes([hi, lo]));
            i += 2;
        }
        let decoded: String = char::decode_utf16(units)
            .map(|r| r.unwrap_or('\u{FFFD}'))
            .collect();
        Some(decoded)
    } else {
        Some(String::from_utf8_lossy(&raw).into_owned())
    }
}

fn parse_mediabox_wh(obj: &crate::merge::PdfObj) -> Option<[f64; 2]> {
    let arr = obj.as_array()?;
    if arr.len() < 4 {
        return None;
    }
    let x0 = arr.first()?.as_f64()?;
    let y0 = arr.get(1)?.as_f64()?;
    let x1 = arr.get(2)?.as_f64()?;
    let y1 = arr.get(3)?.as_f64()?;
    let w = (x1 - x0).abs();
    let h = (y1 - y0).abs();
    if w > 0.0 && h > 0.0 {
        Some([w, h])
    } else {
        None
    }
}

fn collect_nav_pages(
    parsed: &crate::merge::ParsedPdf,
    node_id: u32,
    inherited_box: Option<[f64; 2]>,
    visited: &mut BTreeSet<u32>,
    depth: usize,
    out: &mut Vec<(u32, [f64; 2])>,
) {
    if depth > 64 || !visited.insert(node_id) {
        return;
    }
    let Some(dict) = parsed.objects.get(&node_id).and_then(|o| o.as_dict()) else {
        return;
    };
    let cur_box = dict
        .get("MediaBox")
        .and_then(|mb| match mb {
            crate::merge::PdfObj::Ref(rid, _) => parsed.objects.get(rid),
            other => Some(other),
        })
        .and_then(parse_mediabox_wh)
        .or(inherited_box);
    match dict.get("Type").and_then(|o| o.as_name()) {
        Some("Pages") => {
            if let Some(kids) = dict.get("Kids").and_then(|k| match k {
                crate::merge::PdfObj::Ref(rid, _) => {
                    parsed.objects.get(rid).and_then(|o| o.as_array())
                }
                other => other.as_array(),
            }) {
                for kid in kids {
                    if let Some(kid_id) = kid.as_ref() {
                        collect_nav_pages(parsed, kid_id, cur_box, visited, depth + 1, out);
                    }
                }
            }
        }
        Some("Page") => {
            out.push((node_id, cur_box.unwrap_or([0.0, 0.0])));
        }
        _ => {}
    }
}

fn resolve_dest_array(
    parsed: &crate::merge::ParsedPdf,
    dest_obj: &crate::merge::PdfObj,
    page_map: &BTreeMap<u32, (usize, [f64; 2])>,
) -> (Option<usize>, Option<f64>, Option<f64>, Option<String>) {
    let resolved = match dest_obj {
        crate::merge::PdfObj::Ref(rid, _) => parsed.objects.get(rid).unwrap_or(dest_obj),
        other => other,
    };
    let Some(arr) = resolved.as_array() else {
        return (
            None,
            None,
            None,
            Some("destination is not an array".to_string()),
        );
    };
    let Some(target_pid) = arr.first().and_then(|o| o.as_ref()) else {
        return (
            None,
            None,
            None,
            Some("destination missing indirect page reference".to_string()),
        );
    };
    let Some(&(page_num, [pw, ph])) = page_map.get(&target_pid) else {
        return (
            None,
            None,
            None,
            Some(format!(
                "dangling destination page reference {target_pid} 0 R"
            )),
        );
    };
    let fit = arr.get(1).and_then(|o| o.as_name());
    let (tx, ty) = if fit == Some("XYZ") {
        (
            arr.get(2).and_then(|o| o.as_f64()),
            arr.get(3).and_then(|o| o.as_f64()),
        )
    } else {
        (None, None)
    };
    if let Some(x) = tx {
        if !x.is_finite() || x < -1.0 || x > pw + 1.0 {
            return (
                Some(page_num),
                tx,
                ty,
                Some(format!(
                    "destination X={x:.2} outside page {page_num} width [0, {pw:.2}]"
                )),
            );
        }
    }
    if let Some(y) = ty {
        if !y.is_finite() || y < -1.0 || y > ph + 1.0 {
            return (
                Some(page_num),
                tx,
                ty,
                Some(format!(
                    "destination Y={y:.2} outside page {page_num} height [0, {ph:.2}]"
                )),
            );
        }
    }
    (Some(page_num), tx, ty, None)
}

#[allow(clippy::too_many_arguments)]
fn walk_outline_chain(
    parsed: &crate::merge::ParsedPdf,
    parent_id: u32,
    first_id: u32,
    expected_last_id: u32,
    depth: usize,
    page_map: &BTreeMap<u32, (usize, [f64; 2])>,
    visited: &mut BTreeSet<u32>,
    outlines: &mut Vec<PdfOutlineEntry>,
    dangling_dest_count: &mut usize,
    chain_valid: &mut bool,
    errors: &mut Vec<String>,
) -> (usize, usize) {
    if depth > 64 {
        *chain_valid = false;
        errors.push("outline nesting depth exceeded 64".to_string());
        return (0, 0);
    }
    let mut cur = Some(first_id);
    let mut prev: Option<u32> = None;
    let mut direct_count = 0usize;
    let mut visible_total = 0usize;

    while let Some(oid) = cur {
        if !visited.insert(oid) {
            *chain_valid = false;
            errors.push(format!("cycle detected in /Outlines at object {oid} 0 R"));
            break;
        }
        let Some(dict) = parsed.objects.get(&oid).and_then(|o| o.as_dict()) else {
            *chain_valid = false;
            errors.push(format!("dangling outline item reference {oid} 0 R"));
            break;
        };
        direct_count += 1;
        visible_total += 1;

        if dict.get("Parent").and_then(|o| o.as_ref()) != Some(parent_id) {
            *chain_valid = false;
            errors.push(format!(
                "outline item {oid} 0 R has invalid /Parent (expected {parent_id} 0 R)"
            ));
        }
        if dict.get("Prev").and_then(|o| o.as_ref()) != prev {
            *chain_valid = false;
            errors.push(format!(
                "outline item {oid} 0 R has broken /Prev link (expected {:?})",
                prev
            ));
        }
        let title = match dict.get("Title").and_then(decode_pdf_text_obj) {
            Some(t) if !t.is_empty() => t,
            _ => {
                *chain_valid = false;
                errors.push(format!("outline item {oid} 0 R missing non-empty /Title"));
                String::new()
            }
        };

        let (target_page, target_y) = if let Some(dest) = dict.get("Dest") {
            let (tp, _, ty, err) = resolve_dest_array(parsed, dest, page_map);
            if let Some(msg) = err {
                if tp.is_none() {
                    *dangling_dest_count += 1;
                }
                errors.push(format!("outline item {oid} 0 R: {msg}"));
            }
            (tp, ty)
        } else if let Some(act) = dict.get("A") {
            let act_resolved = match act {
                crate::merge::PdfObj::Ref(rid, _) => parsed.objects.get(rid).unwrap_or(act),
                other => other,
            };
            if let Some(ad) = act_resolved.as_dict() {
                if ad.get("S").and_then(|o| o.as_name()) == Some("GoTo") {
                    if let Some(d) = ad.get("D") {
                        let (tp, _, ty, err) = resolve_dest_array(parsed, d, page_map);
                        if let Some(msg) = err {
                            if tp.is_none() {
                                *dangling_dest_count += 1;
                            }
                            errors.push(format!("outline item {oid} 0 R /GoTo: {msg}"));
                        }
                        (tp, ty)
                    } else {
                        *dangling_dest_count += 1;
                        errors.push(format!("outline item {oid} 0 R /GoTo missing /D"));
                        (None, None)
                    }
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        let child_first = dict.get("First").and_then(|o| o.as_ref());
        let child_last = dict.get("Last").and_then(|o| o.as_ref());
        let declared_count = dict.get("Count").and_then(|o| o.as_int());

        let entry_idx = outlines.len();
        outlines.push(PdfOutlineEntry {
            title,
            depth,
            target_page,
            target_y_pt: target_y,
            child_count: 0,
            declared_count,
        });

        match (child_first, child_last) {
            (Some(cf), Some(cl)) => {
                let (cdirect, cvis) = walk_outline_chain(
                    parsed,
                    oid,
                    cf,
                    cl,
                    depth + 1,
                    page_map,
                    visited,
                    outlines,
                    dangling_dest_count,
                    chain_valid,
                    errors,
                );
                if let Some(slot) = outlines.get_mut(entry_idx) {
                    slot.child_count = cdirect;
                }
                match declared_count {
                    Some(cnt) if cnt > 0 => {
                        if (cnt as usize) != cvis {
                            *chain_valid = false;
                            errors.push(format!(
                                "outline item {oid} 0 R /Count={cnt} != visible descendants {cvis}"
                            ));
                        }
                        visible_total += cvis;
                    }
                    Some(cnt) if cnt < 0 => {
                        let abs_cnt = cnt.unsigned_abs() as usize;
                        if abs_cnt != cvis {
                            *chain_valid = false;
                            errors.push(format!(
                                "outline item {oid} 0 R closed /Count={cnt} != descendants {cvis}"
                            ));
                        }
                    }
                    _ => {
                        *chain_valid = false;
                        errors.push(format!(
                            "outline item {oid} 0 R has children but missing/zero /Count"
                        ));
                    }
                }
            }
            (None, None) => {}
            _ => {
                *chain_valid = false;
                errors.push(format!(
                    "outline item {oid} 0 R has asymmetric /First and /Last"
                ));
            }
        }

        let next = dict.get("Next").and_then(|o| o.as_ref());
        prev = Some(oid);
        cur = next;
    }

    if prev != Some(expected_last_id) {
        *chain_valid = false;
        errors.push(format!(
            "outline parent {parent_id} 0 R /Last ({expected_last_id} 0 R) does not match chain tail ({:?})",
            prev
        ));
    }

    (direct_count, visible_total)
}

/// Structurally parse a PDF byte buffer and verify all ISO 32000-1 navigation objects:
/// - `/Catalog /Outlines` doubly-linked tree (`/First`, `/Last`, `/Prev`, `/Next`, `/Parent`, `/Count`)
///   and non-dangling `/Dest` page references & Y coordinates;
/// - Per-page `/Annots` `/Subtype /Link` rectangles, external `/S /URI` safety (rejecting `javascript:`
///   / `vbscript:` / `data:` / `file:` / `blob:`), and internal `/S /GoTo` (or `/Dest`) non-dangling
///   target page & `(x, y)` coordinates;
/// - Per-page `/MediaBox` `[width_pt, height_pt]` in document page order.
pub fn inspect_navigation(bytes: &[u8]) -> Result<PdfNavigationReport, RenderError> {
    let parsed = crate::merge::parse_pdf_document_lenient(bytes, 0, true)?;
    if parsed.encrypted {
        return Err(RenderError::InvalidInput(
            "cannot inspect navigation structures on encrypted PDF without decryption".to_string(),
        ));
    }
    let catalog = parsed
        .objects
        .get(&parsed.root_id)
        .and_then(|o| o.as_dict())
        .ok_or_else(|| RenderError::InvalidInput("missing PDF /Catalog object".to_string()))?;

    let mut page_order: Vec<(u32, [f64; 2])> = Vec::new();
    if let Some(pages_id) = catalog.get("Pages").and_then(|o| o.as_ref()) {
        let mut vis = BTreeSet::new();
        collect_nav_pages(&parsed, pages_id, None, &mut vis, 0, &mut page_order);
    }
    let page_boxes: Vec<[f64; 2]> = page_order.iter().map(|&(_, b)| b).collect();
    let mut page_map: BTreeMap<u32, (usize, [f64; 2])> = BTreeMap::new();
    for (idx, &(pid, pbox)) in page_order.iter().enumerate() {
        page_map.insert(pid, (idx + 1, pbox));
    }

    let mut errors: Vec<String> = Vec::new();
    let mut outlines: Vec<PdfOutlineEntry> = Vec::new();
    let mut has_outlines = false;
    let mut outline_root_count = 0usize;
    let mut outline_chain_valid = true;
    let mut dangling_dest_count = 0usize;
    let mut unsafe_uri_count = 0usize;

    if let Some(outlines_ref) = catalog.get("Outlines") {
        has_outlines = true;
        let outlines_id = outlines_ref.as_ref();
        match outlines_id.and_then(|oid| parsed.objects.get(&oid).map(|obj| (oid, obj))) {
            Some((oid, obj)) => {
                if let Some(od) = obj.as_dict() {
                    if let Some(t) = od.get("Type").and_then(|v| v.as_name()) {
                        if t != "Outlines" {
                            outline_chain_valid = false;
                            errors.push(format!("/Outlines object {oid} 0 R has /Type /{t}"));
                        }
                    }
                    let first = od.get("First").and_then(|v| v.as_ref());
                    let last = od.get("Last").and_then(|v| v.as_ref());
                    let declared = od.get("Count").and_then(|v| v.as_int());
                    match (first, last) {
                        (Some(fid), Some(lid)) => {
                            let mut visited = BTreeSet::new();
                            let (_, total_vis) = walk_outline_chain(
                                &parsed,
                                oid,
                                fid,
                                lid,
                                1,
                                &page_map,
                                &mut visited,
                                &mut outlines,
                                &mut dangling_dest_count,
                                &mut outline_chain_valid,
                                &mut errors,
                            );
                            match declared {
                                Some(cnt) if cnt >= 0 => {
                                    outline_root_count = cnt as usize;
                                    if (cnt as usize) != total_vis {
                                        outline_chain_valid = false;
                                        errors.push(format!(
                                            "/Outlines root /Count={cnt} != total visible items {total_vis}"
                                        ));
                                    }
                                }
                                Some(cnt) => {
                                    outline_chain_valid = false;
                                    errors
                                        .push(format!("/Outlines root has negative /Count={cnt}"));
                                }
                                None => {
                                    outline_chain_valid = false;
                                    errors.push("/Outlines root missing /Count entry".to_string());
                                }
                            }
                        }
                        (None, None) => {
                            outline_root_count = declared.unwrap_or(0).max(0) as usize;
                        }
                        _ => {
                            outline_chain_valid = false;
                            errors
                                .push("/Outlines root has asymmetric /First and /Last".to_string());
                        }
                    }
                } else {
                    outline_chain_valid = false;
                    errors.push(format!("/Outlines target {oid} 0 R is not a dictionary"));
                }
            }
            None => {
                outline_chain_valid = false;
                errors.push("/Catalog /Outlines reference is dangling".to_string());
            }
        }
    }

    let mut uri_links: Vec<PdfUriLink> = Vec::new();
    let mut goto_links: Vec<PdfGotoLink> = Vec::new();

    for (pidx, &(pid, _)) in page_order.iter().enumerate() {
        let page_num = pidx + 1;
        let Some(pdict) = parsed.objects.get(&pid).and_then(|o| o.as_dict()) else {
            continue;
        };
        let Some(annots_obj) = pdict.get("Annots") else {
            continue;
        };
        let annots_resolved = match annots_obj {
            crate::merge::PdfObj::Ref(rid, _) => parsed.objects.get(rid).unwrap_or(annots_obj),
            other => other,
        };
        let Some(annots) = annots_resolved.as_array() else {
            errors.push(format!("page {page_num} /Annots is not an array"));
            continue;
        };
        for annot_entry in annots {
            let adict_opt = match annot_entry {
                crate::merge::PdfObj::Ref(rid, _) => {
                    match parsed.objects.get(rid).and_then(|o| o.as_dict()) {
                        Some(d) => Some(d),
                        None => {
                            errors.push(format!(
                                "page {page_num} has dangling /Annots reference {rid} 0 R"
                            ));
                            None
                        }
                    }
                }
                crate::merge::PdfObj::Dict(d) => Some(d),
                _ => None,
            };
            let Some(adict) = adict_opt else {
                continue;
            };
            if adict.get("Subtype").and_then(|v| v.as_name()) != Some("Link") {
                continue;
            }
            let rect = match adict.get("Rect").and_then(|v| v.as_array()) {
                Some(r) if r.len() >= 4 => {
                    let x0 = r.first().and_then(|v| v.as_f64());
                    let y0 = r.get(1).and_then(|v| v.as_f64());
                    let x1 = r.get(2).and_then(|v| v.as_f64());
                    let y1 = r.get(3).and_then(|v| v.as_f64());
                    match (x0, y0, x1, y1) {
                        (Some(a), Some(b), Some(c), Some(d))
                            if (c - a).abs() > 0.0 && (d - b).abs() > 0.0 =>
                        {
                            [a, b, c, d]
                        }
                        _ => {
                            errors.push(format!("page {page_num} /Link has invalid/empty /Rect"));
                            [0.0, 0.0, 0.0, 0.0]
                        }
                    }
                }
                _ => {
                    errors.push(format!("page {page_num} /Link missing /Rect"));
                    [0.0, 0.0, 0.0, 0.0]
                }
            };

            let has_action = adict.contains_key("A");
            let has_dest = adict.contains_key("Dest");
            if has_action && has_dest {
                errors.push(format!(
                    "page {page_num} /Link specifies both /A and /Dest (forbidden by ISO 32000-1 Table 173)"
                ));
            }
            if let Some(act_obj) = adict.get("A") {
                let act_resolved = match act_obj {
                    crate::merge::PdfObj::Ref(rid, _) => parsed.objects.get(rid).unwrap_or(act_obj),
                    other => other,
                };
                if let Some(act_dict) = act_resolved.as_dict() {
                    match act_dict.get("S").and_then(|v| v.as_name()) {
                        Some("URI") => {
                            let uri = act_dict
                                .get("URI")
                                .and_then(decode_pdf_text_obj)
                                .unwrap_or_default();
                            if !is_safe_external_uri(&uri) {
                                unsafe_uri_count += 1;
                                errors.push(format!(
                                    "page {page_num} /Link contains disallowed URI scheme: '{uri}'"
                                ));
                            }
                            uri_links.push(PdfUriLink {
                                page: page_num,
                                rect,
                                uri,
                            });
                        }
                        Some("GoTo") => {
                            if let Some(d_obj) = act_dict.get("D") {
                                let (tp, tx, ty, err) =
                                    resolve_dest_array(&parsed, d_obj, &page_map);
                                if let Some(msg) = err {
                                    if tp.is_none() {
                                        dangling_dest_count += 1;
                                    }
                                    errors.push(format!("page {page_num} /Link /GoTo: {msg}"));
                                }
                                goto_links.push(PdfGotoLink {
                                    page: page_num,
                                    rect,
                                    target_page: tp,
                                    target_x_pt: tx,
                                    target_y_pt: ty,
                                    is_goto_action: true,
                                });
                            } else {
                                dangling_dest_count += 1;
                                errors.push(format!("page {page_num} /Link /GoTo missing /D"));
                            }
                        }
                        Some(other_s) if other_s == "JavaScript" || other_s == "Launch" => {
                            unsafe_uri_count += 1;
                            errors.push(format!(
                                "page {page_num} /Link contains prohibited /{other_s} action"
                            ));
                        }
                        Some(other_s) => {
                            errors.push(format!(
                                "page {page_num} /Link has unsupported action subtype /{other_s}"
                            ));
                        }
                        None => {
                            errors.push(format!("page {page_num} /Link /A missing /S subtype"));
                        }
                    }
                } else {
                    errors.push(format!("page {page_num} /Link /A is not a dictionary"));
                }
            } else if let Some(dest_obj) = adict.get("Dest") {
                let (tp, tx, ty, err) = resolve_dest_array(&parsed, dest_obj, &page_map);
                if let Some(msg) = err {
                    if tp.is_none() {
                        dangling_dest_count += 1;
                    }
                    errors.push(format!("page {page_num} /Link /Dest: {msg}"));
                }
                goto_links.push(PdfGotoLink {
                    page: page_num,
                    rect,
                    target_page: tp,
                    target_x_pt: tx,
                    target_y_pt: ty,
                    is_goto_action: false,
                });
            } else {
                errors.push(format!("page {page_num} /Link missing both /A and /Dest"));
            }
        }
    }

    let valid = outline_chain_valid
        && dangling_dest_count == 0
        && unsafe_uri_count == 0
        && errors.is_empty();

    Ok(PdfNavigationReport {
        valid,
        page_boxes,
        has_outlines,
        outline_root_count,
        outline_chain_valid,
        outlines,
        uri_links,
        goto_links,
        dangling_dest_count,
        unsafe_uri_count,
        errors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_winansi_and_specials() {
        let enc = fonts::encode("Facture (éàç) €\\1");
        let esc = pdf_escape_winansi(&enc);
        assert!(esc.contains("\\("));
        assert!(esc.contains("\\)"));
        assert!(esc.contains("\\\\"));
        assert!(esc.contains("\\200")); // Euro 0x80
        assert!(esc.contains("\\351")); // eacute 0xE9
        assert!(esc.is_ascii());
    }

    #[test]
    fn writes_and_inspects_valid_pdf_1_7() {
        let geom = PageGeometry {
            width_pt: 595.28,
            height_pt: 841.89,
            margin_pt: [56.69, 56.69, 56.69, 56.69],
        };
        let pages = vec![vec![
            Item::Rect {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 20.0,
                color: Color::rgb8(240, 240, 240),
            },
            Item::Text {
                x: 4.0,
                y: 14.0,
                font: FontKey {
                    family: Family::Sans,
                    bold: true,
                    italic: false,
                },
                size: 12.0,
                color: Color::BLACK,
                text: "Total: 120,00 €".to_string(),
                fallbacks: [None; 3],
                letter_spacing: 0.0,
            },
        ]];
        let reg = FontRegistry::system_default();
        let meta = PdfMetadata {
            title: Some("Test PDF".to_string()),
            ..PdfMetadata::default()
        };
        let written = write_pdf(&pages, &[], &[], &reg, geom, &meta, &[]);
        assert!(written.bytes.starts_with(b"%PDF-1.7\n"));
        assert_eq!(written.vector_op_count, 1);
        let info = inspect_pdf(&written.bytes).ok();
        assert!(info.is_some());
        if let Some(info) = info {
            assert_eq!(info.version, "1.7");
            assert!(info.has_xref);
            assert!(info.has_eof);
            assert_eq!(info.page_count, 1);
            assert_eq!(info.media_boxes.len(), 1);
            assert!((info.media_boxes[0][2] - 595.28).abs() < 0.01);
            assert!((info.media_boxes[0][3] - 841.89).abs() < 0.01);
            assert_eq!(info.font_count, 1);
            assert!(info.vector_op_count >= 1);
            assert_eq!(info.text_op_count, 1);
        }
    }
}
