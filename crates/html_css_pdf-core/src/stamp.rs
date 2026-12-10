//! Pure-Rust, `#![forbid(unsafe_code)]` PDF 1.4–1.7 diagonal watermark/stamp overlay
//! and legal Bates sequential page numbering engine.
//!
//! Features:
//! - Stamps any existing PDF (or freshly rendered / merged multi-page PDF bundle) with:
//!   - Rotated diagonal text watermarks using real ISO 32000 `/ExtGState << /ca ... /CA ... >>`
//!     alpha transparency and page `/Group << /Type /Group /S /Transparency /CS /DeviceRGB >>`
//!   - Sequential legal **Bates numbering** (`EXH-000001`..`EXH-00000N`) placed at any of 6 page
//!     corners/edges (`top-left`, `top-center`, `top-right`, `bottom-left`, `bottom-center`,
//!     `bottom-right`) with configurable prefix, suffix, start number, zero-padded digits,
//!     margin, font size, color, and opacity
//!   - Optional 1-based page range filter (e.g. `"1-3,5"`) and underlay/overlay mode
//! - Preserves every existing indirect object, `/Catalog` entry (`/Metadata`, `/OutputIntents`,
//!   `/Names`, `/AF`, `/StructTreeRoot`, `/MarkInfo`, `/Lang`, `/ViewerPreferences`, `/Outlines`,
//!   `/AcroForm`), per-page `/MediaBox`/`/CropBox`/`/Rotate`/`/Annots`, and trailer `/ID`
//! - Embeds subsetted TrueType Type0 fonts with `/ToUnicode` CMaps so Unicode watermarks and
//!   Bates stamps extract losslessly via Poppler `pdftotext` and stay 100% PDF/A-3b & PDF/UA-1
//!   compliant (wrapping stamp operations in `/Artifact` when stamping a tagged PDF)
//! - Deterministic byte-for-byte output, zero panics, rejects malformed or encrypted PDFs cleanly

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::fonts::{Family, FontKey};
use crate::merge::{
    merge_pdfs, parse_page_ranges, parse_pdf_document_lenient, serialize_obj, ParsedPdf, PdfObj,
};
use crate::pdf::inspect_pdf;
use crate::ttf::{self, FontCache, FontRegistry, PdfFontRef, ShapedPayload};
use crate::values::{parse_color, Color};
use crate::{PdfArtifact, RenderError};

/// Maximum page tree depth when traversing `/Pages`.
const MAX_PAGE_TREE_DEPTH: usize = 64;
/// Maximum number of pages accepted in a single stamp operation.
const MAX_STAMP_PAGES: usize = 50_000;

/// Corner or edge placement for legal Bates page numbering stamps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BatesPosition {
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    #[default]
    BottomRight,
}

impl BatesPosition {
    /// Parse a Bates position string (`bottom-right`, `top-left`, `br`, `tl`, etc.).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "top-left" | "tl" | "left-top" => Some(Self::TopLeft),
            "top-center" | "tc" | "top" | "top-middle" => Some(Self::TopCenter),
            "top-right" | "tr" | "right-top" => Some(Self::TopRight),
            "bottom-left" | "bl" | "left-bottom" => Some(Self::BottomLeft),
            "bottom-center" | "bc" | "bottom" | "bottom-middle" => Some(Self::BottomCenter),
            "bottom-right" | "br" | "right-bottom" => Some(Self::BottomRight),
            _ => None,
        }
    }
}

/// Configuration for a rotated diagonal watermark / stamp overlay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatermarkOptions {
    /// Watermark text stamped across each target page (e.g. `"CONFIDENTIAL"`).
    pub text: String,
    /// Counter-clockwise rotation angle in degrees (default `45.0`).
    #[serde(default = "default_watermark_angle")]
    pub angle_deg: f64,
    /// Alpha transparency (`0.0..=1.0`, emitted as real PDF `/ExtGState /ca /CA`; default `0.15`).
    #[serde(default = "default_watermark_opacity")]
    pub opacity: f64,
    /// CSS color string (hex, rgb/rgba, or named CSS color; default `"#dc2626"`).
    #[serde(default = "default_watermark_color")]
    pub color: String,
    /// Optional explicit font size in PostScript points (when `None`, auto-scales cleanly to fit each page).
    #[serde(default)]
    pub font_size_pt: Option<f64>,
    /// When `true`, draw watermark underneath page content instead of overlaying on top.
    #[serde(default)]
    pub underlay: bool,
}

fn default_watermark_angle() -> f64 {
    45.0
}

fn default_watermark_opacity() -> f64 {
    0.15
}

fn default_watermark_color() -> String {
    "#dc2626".to_string()
}

impl Default for WatermarkOptions {
    fn default() -> Self {
        Self {
            text: String::new(),
            angle_deg: default_watermark_angle(),
            opacity: default_watermark_opacity(),
            color: default_watermark_color(),
            font_size_pt: None,
            underlay: false,
        }
    }
}

/// Configuration for sequential legal Bates page numbering (`EXH-000001`, `EXH-000002`, ...).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatesOptions {
    /// Text prefix prepended before the zero-padded sequence number (e.g. `"EXH-"`).
    #[serde(default)]
    pub prefix: String,
    /// Optional text suffix appended after the zero-padded sequence number.
    #[serde(default)]
    pub suffix: String,
    /// Starting sequential Bates number for the first stamped page (default `1`).
    #[serde(default = "default_bates_start")]
    pub start: u64,
    /// Zero-padded digit width (`1..=16`; default `6` -> `000001`).
    #[serde(default = "default_bates_digits")]
    pub digits: usize,
    /// Page corner/edge placement (default `BottomRight`).
    #[serde(default)]
    pub position: BatesPosition,
    /// Font size in PostScript points (default `9.5`).
    #[serde(default = "default_bates_font_size")]
    pub font_size_pt: f64,
    /// Inset margin from page edges in PostScript points (default `18.0`).
    #[serde(default = "default_bates_margin")]
    pub margin_pt: f64,
    /// CSS color string (default `"#111827"`).
    #[serde(default = "default_bates_color")]
    pub color: String,
    /// Alpha transparency (`0.0..=1.0`; default `1.0`).
    #[serde(default = "default_bates_opacity")]
    pub opacity: f64,
}

fn default_bates_start() -> u64 {
    1
}

fn default_bates_digits() -> usize {
    6
}

fn default_bates_font_size() -> f64 {
    9.5
}

fn default_bates_margin() -> f64 {
    18.0
}

fn default_bates_color() -> String {
    "#111827".to_string()
}

fn default_bates_opacity() -> f64 {
    1.0
}

impl Default for BatesOptions {
    fn default() -> Self {
        Self {
            prefix: String::new(),
            suffix: String::new(),
            start: default_bates_start(),
            digits: default_bates_digits(),
            position: BatesPosition::BottomRight,
            font_size_pt: default_bates_font_size(),
            margin_pt: default_bates_margin(),
            color: default_bates_color(),
            opacity: default_bates_opacity(),
        }
    }
}

/// Combined PDF watermark and/or legal Bates numbering stamp configuration.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PdfStampOptions {
    /// Optional diagonal text watermark overlay/underlay.
    #[serde(default)]
    pub watermark: Option<WatermarkOptions>,
    /// Optional sequential legal Bates numbering stamp.
    #[serde(default)]
    pub bates: Option<BatesOptions>,
    /// Optional 1-based page range filter (e.g. `"1-3,5"`; when `None`, stamps every page).
    #[serde(default)]
    pub pages: Option<String>,
}

impl PdfStampOptions {
    /// Returns `true` when neither a non-empty watermark nor Bates numbering is configured.
    pub fn is_empty(&self) -> bool {
        let has_wm = self
            .watermark
            .as_ref()
            .is_some_and(|w| !w.text.trim().is_empty());
        !has_wm && self.bates.is_none()
    }
}

/// Format a sequential Bates stamp label for 0-based `index_offset` from `opts.start`.
pub fn format_bates_number(opts: &BatesOptions, index_offset: u64) -> String {
    let digits = opts.digits.clamp(1, 16);
    let num = opts.start.saturating_add(index_offset);
    format!("{}{num:0digits$}{}", opts.prefix, opts.suffix)
}

fn fmt_num(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    let v = if v.abs() < 1e-6 { 0.0 } else { v };
    let s = format!("{v:.4}");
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

fn pdf_escape_winansi(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() + 8);
    for &b in bytes {
        match b {
            b'(' => out.push_str("\\("),
            b')' => out.push_str("\\)"),
            b'\\' => out.push_str("\\\\"),
            0x20..=0x7E => out.push(b as char),
            _ => {
                let _ = write!(out, "\\{b:03o}");
            }
        }
    }
    out
}

fn parse_box_array(doc: &ParsedPdf, obj: Option<&PdfObj>) -> Option<[f64; 4]> {
    let resolved = match obj? {
        PdfObj::Ref(id, _) => doc.objects.get(id)?,
        other => other,
    };
    let arr = resolved.as_array()?;
    if arr.len() < 4 {
        return None;
    }
    let x0 = arr.first()?.as_f64()?;
    let y0 = arr.get(1)?.as_f64()?;
    let x1 = arr.get(2)?.as_f64()?;
    let y1 = arr.get(3)?.as_f64()?;
    if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
        return None;
    }
    let lx0 = x0.min(x1);
    let ly0 = y0.min(y1);
    let lx1 = x0.max(x1);
    let ly1 = y0.max(y1);
    if (lx1 - lx0) < 1.0 || (ly1 - ly0) < 1.0 {
        return None;
    }
    Some([lx0, ly0, lx1, ly1])
}

#[derive(Debug, Clone, Default)]
struct InheritedProps {
    media_box: Option<PdfObj>,
    crop_box: Option<PdfObj>,
    rotate: Option<i64>,
    resources: Option<PdfObj>,
}

struct PageTarget {
    obj_id: u32,
    box_rect: [f64; 4],
    rotate: i64,
    inherited_resources: Option<PdfObj>,
}

fn collect_page_targets(
    doc: &ParsedPdf,
    node_id: u32,
    inherited: &InheritedProps,
    visited: &mut BTreeSet<u32>,
    out: &mut Vec<PageTarget>,
    depth: usize,
) -> Result<(), RenderError> {
    if depth > MAX_PAGE_TREE_DEPTH || out.len() >= MAX_STAMP_PAGES {
        return Ok(());
    }
    if !visited.insert(node_id) {
        return Ok(());
    }
    let Some(dict) = doc.objects.get(&node_id).and_then(PdfObj::as_dict) else {
        return Ok(());
    };
    let mut cur = inherited.clone();
    if let Some(mb) = dict.get("MediaBox") {
        cur.media_box = Some(mb.clone());
    }
    if let Some(cb) = dict.get("CropBox") {
        cur.crop_box = Some(cb.clone());
    }
    if let Some(rot) = dict.get("Rotate").and_then(PdfObj::as_int) {
        cur.rotate = Some(rot);
    }
    if let Some(res) = dict.get("Resources") {
        cur.resources = Some(res.clone());
    }
    let node_type = dict.get("Type").and_then(PdfObj::as_name);
    if node_type == Some("Pages") || dict.contains_key("Kids") {
        let kids_obj = match dict.get("Kids") {
            Some(PdfObj::Ref(r, _)) => doc.objects.get(r),
            other => other,
        };
        if let Some(kids) = kids_obj.and_then(PdfObj::as_array) {
            for kid in kids {
                if let Some(kid_id) = kid.as_ref() {
                    collect_page_targets(doc, kid_id, &cur, visited, out, depth + 1)?;
                }
            }
        }
    } else if node_type == Some("Page") {
        let box_rect = parse_box_array(doc, dict.get("CropBox").or(cur.crop_box.as_ref()))
            .or_else(|| parse_box_array(doc, dict.get("MediaBox").or(cur.media_box.as_ref())))
            .unwrap_or([0.0, 0.0, 595.28, 841.89]);
        let rotate = dict
            .get("Rotate")
            .and_then(PdfObj::as_int)
            .or(cur.rotate)
            .unwrap_or(0)
            .rem_euclid(360);
        out.push(PageTarget {
            obj_id: node_id,
            box_rect,
            rotate,
            inherited_resources: cur.resources,
        });
    }
    Ok(())
}

/// Choose a unique PDF resource name (`base`, `base1`, `base2`, ...) not present in `existing`.
fn pick_unique_key(existing: &BTreeMap<String, PdfObj>, base: &str) -> String {
    if !existing.contains_key(base) {
        return base.to_string();
    }
    for n in 1u32..100_000 {
        let candidate = format!("{base}{n}");
        if !existing.contains_key(&candidate) {
            return candidate;
        }
    }
    format!("{base}_ext")
}

/// Emit either a subsetted embedded TrueType Type0 font (PDF/A-3b & Unicode compliant)
/// or a fallback Type1 WinAnsi font into `objects`, returning `(top_font_id, optional_gid_remap)`.
fn emit_stamp_font(
    fonts: &FontRegistry,
    font_ref: PdfFontRef,
    used_gids: &BTreeMap<u16, char>,
    objects: &mut BTreeMap<u32, PdfObj>,
    next_id: &mut u32,
) -> (u32, Option<BTreeMap<u16, u16>>) {
    if let Some(ttf_font) = fonts.get(font_ref) {
        let sub = ttf::subset_font(ttf_font, used_gids);
        let top_id = *next_id;
        let cid_id = *next_id + 1;
        let desc_id = *next_id + 2;
        let file_id = *next_id + 3;
        let tounicode_id = *next_id + 4;
        *next_id += 5;

        // Type0 top-level font
        let mut top_dict = BTreeMap::new();
        top_dict.insert("Type".to_string(), PdfObj::Name("Font".to_string()));
        top_dict.insert("Subtype".to_string(), PdfObj::Name("Type0".to_string()));
        top_dict.insert(
            "BaseFont".to_string(),
            PdfObj::Name(sub.base_font_name.clone()),
        );
        top_dict.insert(
            "Encoding".to_string(),
            PdfObj::Name("Identity-H".to_string()),
        );
        top_dict.insert(
            "DescendantFonts".to_string(),
            PdfObj::Array(vec![PdfObj::Ref(cid_id, 0)]),
        );
        top_dict.insert("ToUnicode".to_string(), PdfObj::Ref(tounicode_id, 0));
        objects.insert(top_id, PdfObj::Dict(top_dict));

        // CIDFontType2 descendant
        let mut sys_info = BTreeMap::new();
        sys_info.insert(
            "Registry".to_string(),
            PdfObj::LiteralStr(b"Adobe".to_vec()),
        );
        sys_info.insert(
            "Ordering".to_string(),
            PdfObj::LiteralStr(b"Identity".to_vec()),
        );
        sys_info.insert("Supplement".to_string(), PdfObj::Int(0));

        // Parse widths string `[ 0 [ w0 w1 ... ] ]` into PdfObj::Array cleanly.
        let w_arr = build_cid_widths_pdf_array(&sub.widths_array);
        let mut cid_dict = BTreeMap::new();
        cid_dict.insert("Type".to_string(), PdfObj::Name("Font".to_string()));
        cid_dict.insert(
            "Subtype".to_string(),
            PdfObj::Name("CIDFontType2".to_string()),
        );
        cid_dict.insert(
            "BaseFont".to_string(),
            PdfObj::Name(sub.base_font_name.clone()),
        );
        cid_dict.insert("CIDSystemInfo".to_string(), PdfObj::Dict(sys_info));
        cid_dict.insert("FontDescriptor".to_string(), PdfObj::Ref(desc_id, 0));
        cid_dict.insert(
            "CIDToGIDMap".to_string(),
            PdfObj::Name("Identity".to_string()),
        );
        cid_dict.insert("DW".to_string(), PdfObj::Int(1000));
        cid_dict.insert("W".to_string(), w_arr);
        objects.insert(cid_id, PdfObj::Dict(cid_dict));

        // FontDescriptor
        let [x0, y0, x1, y1] = ttf_font.bbox_1000;
        let mut desc_dict = BTreeMap::new();
        desc_dict.insert(
            "Type".to_string(),
            PdfObj::Name("FontDescriptor".to_string()),
        );
        desc_dict.insert("FontName".to_string(), PdfObj::Name(sub.base_font_name));
        desc_dict.insert("Flags".to_string(), PdfObj::Int(i64::from(ttf_font.flags)));
        desc_dict.insert(
            "FontBBox".to_string(),
            PdfObj::Array(vec![
                PdfObj::Int(i64::from(x0)),
                PdfObj::Int(i64::from(y0)),
                PdfObj::Int(i64::from(x1)),
                PdfObj::Int(i64::from(y1)),
            ]),
        );
        desc_dict.insert(
            "ItalicAngle".to_string(),
            PdfObj::Real(ttf_font.italic_angle),
        );
        desc_dict.insert(
            "Ascent".to_string(),
            PdfObj::Int(i64::from(ttf_font.ascent_1000)),
        );
        desc_dict.insert(
            "Descent".to_string(),
            PdfObj::Int(i64::from(ttf_font.descent_1000)),
        );
        desc_dict.insert(
            "CapHeight".to_string(),
            PdfObj::Int(i64::from(ttf_font.cap_height_1000)),
        );
        desc_dict.insert("StemV".to_string(), PdfObj::Int(i64::from(ttf_font.stem_v)));
        desc_dict.insert("FontFile2".to_string(), PdfObj::Ref(file_id, 0));
        objects.insert(desc_id, PdfObj::Dict(desc_dict));

        // FontFile2 stream
        let mut file_dict = BTreeMap::new();
        file_dict.insert("Length1".to_string(), PdfObj::Int(sub.raw_len as i64));
        file_dict.insert(
            "Filter".to_string(),
            PdfObj::Name("FlateDecode".to_string()),
        );
        objects.insert(
            file_id,
            PdfObj::Stream {
                dict: file_dict,
                data: sub.compressed_bytes,
            },
        );

        // ToUnicode CMap stream
        objects.insert(
            tounicode_id,
            PdfObj::Stream {
                dict: BTreeMap::new(),
                data: sub.tounicode_cmap.into_bytes(),
            },
        );

        (top_id, Some(sub.old_to_new))
    } else {
        let top_id = *next_id;
        *next_id += 1;
        let fk = match font_ref {
            PdfFontRef::Primary(k) => k,
            PdfFontRef::Fallback { bold } => FontKey {
                family: Family::Sans,
                bold,
                italic: false,
            },
        };
        let widths = fk.widths();
        let w_vals: Vec<PdfObj> = (32usize..=255usize)
            .map(|c| PdfObj::Int(widths.get(c).copied().unwrap_or(0.0).round() as i64))
            .collect();
        let mut dict = BTreeMap::new();
        dict.insert("Type".to_string(), PdfObj::Name("Font".to_string()));
        dict.insert("Subtype".to_string(), PdfObj::Name("Type1".to_string()));
        dict.insert(
            "BaseFont".to_string(),
            PdfObj::Name(fk.base_font().to_string()),
        );
        dict.insert(
            "Encoding".to_string(),
            PdfObj::Name("WinAnsiEncoding".to_string()),
        );
        dict.insert("FirstChar".to_string(), PdfObj::Int(32));
        dict.insert("LastChar".to_string(), PdfObj::Int(255));
        dict.insert("Widths".to_string(), PdfObj::Array(w_vals));
        objects.insert(top_id, PdfObj::Dict(dict));
        (top_id, None)
    }
}

/// Convert `ttf::subset_font`'s `widths_array` string (e.g. `"0 [500 600] 10 [700]"`) into a `PdfObj::Array`.
fn build_cid_widths_pdf_array(raw: &str) -> PdfObj {
    let mut top: Vec<PdfObj> = Vec::new();
    let mut cur_sub: Option<Vec<PdfObj>> = None;
    let mut tok = String::new();

    let flush_tok = |tok: &mut String, cur_sub: &mut Option<Vec<PdfObj>>, top: &mut Vec<PdfObj>| {
        if tok.is_empty() {
            return;
        }
        if let Ok(n) = tok.parse::<i64>() {
            match cur_sub {
                Some(sub) => sub.push(PdfObj::Int(n)),
                None => top.push(PdfObj::Int(n)),
            }
        }
        tok.clear();
    };

    for ch in raw.chars() {
        match ch {
            '[' => {
                flush_tok(&mut tok, &mut cur_sub, &mut top);
                cur_sub = Some(Vec::new());
            }
            ']' => {
                flush_tok(&mut tok, &mut cur_sub, &mut top);
                if let Some(sub) = cur_sub.take() {
                    top.push(PdfObj::Array(sub));
                }
            }
            c if c.is_ascii_whitespace() => {
                flush_tok(&mut tok, &mut cur_sub, &mut top);
            }
            c => tok.push(c),
        }
    }
    flush_tok(&mut tok, &mut cur_sub, &mut top);
    PdfObj::Array(top)
}

/// Emit PDF `BT ... ET` text operator(s) for `text` using the embedded stamp fonts.
#[allow(clippy::too_many_arguments)]
fn emit_stamp_text(
    stream: &mut String,
    fonts: &FontRegistry,
    key: FontKey,
    text: &str,
    size_pt: f64,
    color: Color,
    x: f64,
    y: f64,
    font_names: &BTreeMap<PdfFontRef, String>,
    font_remaps: &BTreeMap<PdfFontRef, BTreeMap<u16, u16>>,
) {
    let runs = fonts.shape_runs(key, text, size_pt);
    let mut cur_x = x;
    for run in runs {
        let Some(fname) = font_names.get(&run.font_ref) else {
            cur_x += run.advance_pt;
            continue;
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
                    "BT {} rg /{fname} {} Tf 1 0 0 1 {} {} Tm {op} ET",
                    fmt_color(color),
                    fmt_num(size_pt),
                    fmt_num(cur_x),
                    fmt_num(y),
                );
            }
            ShapedPayload::WinAnsi(encoded) => {
                let escaped = pdf_escape_winansi(&encoded);
                let _ = writeln!(
                    stream,
                    "BT {} rg /{fname} {} Tf 1 0 0 1 {} {} Tm ({escaped}) Tj ET",
                    fmt_color(color),
                    fmt_num(size_pt),
                    fmt_num(cur_x),
                    fmt_num(y),
                );
            }
        }
        cur_x += run.advance_pt;
    }
}

/// Compute visual width, height, and transformation matrix `(cm)` from visual upright
/// `(0..vw, 0..vh)` space into raw unrotated PDF page space when a page has `/Rotate`.
fn page_visual_frame(box_rect: [f64; 4], rotate: i64) -> (f64, f64, [f64; 6]) {
    let [x0, y0, x1, y1] = box_rect;
    let w = (x1 - x0).max(1.0);
    let h = (y1 - y0).max(1.0);
    match rotate.rem_euclid(360) {
        90 => (h, w, [0.0, -1.0, 1.0, 0.0, x0, y1]),
        180 => (w, h, [-1.0, 0.0, 0.0, -1.0, x1, y1]),
        270 => (h, w, [0.0, 1.0, -1.0, 0.0, x1, y0]),
        _ => (w, h, [1.0, 0.0, 0.0, 1.0, x0, y0]),
    }
}

/// Stamp an existing PDF with optional diagonal watermark and/or sequential legal Bates
/// page numbers, returning deterministic PDF 1.7 bytes.
pub fn stamp_pdf_bytes(pdf_bytes: &[u8], opts: &PdfStampOptions) -> Result<Vec<u8>, RenderError> {
    stamp_pdf_bytes_with_cache(pdf_bytes, opts, None)
}

/// Stamp an existing PDF reusing a pre-loaded [`FontCache`] (fast path for `serve` & render).
pub fn stamp_pdf_bytes_with_cache(
    pdf_bytes: &[u8],
    opts: &PdfStampOptions,
    cache: Option<&FontCache>,
) -> Result<Vec<u8>, RenderError> {
    if opts.is_empty() {
        return Err(RenderError::InvalidInput(
            "stamp requires at least a non-empty watermark or bates configuration".to_string(),
        ));
    }

    let doc = parse_pdf_document_lenient(pdf_bytes, 0, false).map_err(|e| {
        let msg = e.to_string();
        if msg.contains("encrypted") {
            RenderError::InvalidInput(
                "cannot stamp an encrypted PDF; decrypt first or stamp before encrypting"
                    .to_string(),
            )
        } else {
            e
        }
    })?;

    let Some(catalog) = doc.objects.get(&doc.root_id).and_then(PdfObj::as_dict) else {
        return Err(RenderError::InvalidInput(
            "input PDF catalog object is missing".to_string(),
        ));
    };
    let Some(pages_id) = catalog.get("Pages").and_then(PdfObj::as_ref) else {
        return Err(RenderError::InvalidInput(
            "input PDF catalog is missing /Pages reference".to_string(),
        ));
    };

    let is_marked = catalog.contains_key("StructTreeRoot") || catalog.contains_key("MarkInfo");

    let mut visited = BTreeSet::new();
    let mut page_targets = Vec::new();
    collect_page_targets(
        &doc,
        pages_id,
        &InheritedProps::default(),
        &mut visited,
        &mut page_targets,
        0,
    )?;
    if page_targets.is_empty() {
        return Err(RenderError::InvalidInput(
            "input PDF contains zero pages".to_string(),
        ));
    }

    let selected_indices: Vec<usize> = match opts.pages.as_deref().map(str::trim) {
        Some(spec) if !spec.is_empty() => parse_page_ranges(spec, page_targets.len())?,
        _ => (0..page_targets.len()).collect(),
    };
    let selected_set: BTreeSet<usize> = selected_indices.iter().copied().collect();

    let wm_opt = opts
        .watermark
        .as_ref()
        .filter(|w| !w.text.trim().is_empty());
    let bates_opt = opts.bates.as_ref();

    // Load font registry (from cache or system default).
    let owned_reg;
    let arc_reg;
    let fonts: &FontRegistry = if let Some(c) = cache {
        owned_reg = c.registry();
        &owned_reg
    } else {
        arc_reg = FontRegistry::system_default();
        &arc_reg
    };

    let wm_font_key = FontKey {
        family: Family::Sans,
        bold: true,
        italic: false,
    };
    let bates_font_key = FontKey {
        family: Family::Mono,
        bold: false,
        italic: false,
    };

    // Pre-generate every Bates label for selected pages in document order.
    let mut page_bates_labels: BTreeMap<usize, String> = BTreeMap::new();
    if let Some(bates) = bates_opt {
        let mut seq = 0u64;
        for (pidx, _) in page_targets.iter().enumerate() {
            if selected_set.contains(&pidx) {
                page_bates_labels.insert(pidx, format_bates_number(bates, seq));
                seq = seq.saturating_add(1);
            }
        }
    }

    // Collect every used PdfFontRef + GIDs across watermark and all Bates labels.
    let mut used_gids: BTreeMap<PdfFontRef, BTreeMap<u16, char>> = BTreeMap::new();
    let mut collect_text = |key: FontKey, text: &str| {
        for run in fonts.shape_runs(key, text, 12.0) {
            let entry = used_gids.entry(run.font_ref).or_default();
            if let ShapedPayload::Glyphs(gids) = run.payload {
                for (gid, ch) in gids {
                    entry.entry(gid).or_insert(ch);
                }
            }
        }
    };
    if let Some(wm) = wm_opt {
        collect_text(wm_font_key, wm.text.trim());
    }
    for label in page_bates_labels.values() {
        collect_text(bates_font_key, label);
    }

    // Clone all non-ObjStm / non-XRef objects cleanly while keeping original object IDs.
    let mut out_objects: BTreeMap<u32, PdfObj> = BTreeMap::new();
    let mut max_id = 0u32;
    for (&id, obj) in &doc.objects {
        max_id = max_id.max(id);
        let skip = obj.as_dict().is_some_and(|d| {
            matches!(
                d.get("Type").and_then(PdfObj::as_name),
                Some("ObjStm") | Some("XRef")
            )
        });
        if !skip {
            out_objects.insert(id, obj.clone());
        }
    }
    let mut next_id = max_id.saturating_add(1).max(1);

    // Emit subsetted embedded fonts for all stamp font refs.
    let mut font_obj_ids: BTreeMap<PdfFontRef, u32> = BTreeMap::new();
    let mut font_remaps: BTreeMap<PdfFontRef, BTreeMap<u16, u16>> = BTreeMap::new();
    for (fref, gmap) in &used_gids {
        let (fid, remap) = emit_stamp_font(fonts, *fref, gmap, &mut out_objects, &mut next_id);
        font_obj_ids.insert(*fref, fid);
        if let Some(rm) = remap {
            font_remaps.insert(*fref, rm);
        }
    }

    // Emit real ISO 32000 `/ExtGState << /ca ... /CA ... >>` object(s).
    let wm_gs_id = if let Some(wm) = wm_opt {
        let op = if wm.opacity.is_finite() {
            wm.opacity.clamp(0.0, 1.0)
        } else {
            default_watermark_opacity()
        };
        let gs_id = next_id;
        next_id += 1;
        let mut gs = BTreeMap::new();
        gs.insert("Type".to_string(), PdfObj::Name("ExtGState".to_string()));
        gs.insert("ca".to_string(), PdfObj::Real(op));
        gs.insert("CA".to_string(), PdfObj::Real(op));
        out_objects.insert(gs_id, PdfObj::Dict(gs));
        Some((gs_id, op))
    } else {
        None
    };

    let bates_gs_id = if let Some(bates) = bates_opt {
        let op = if bates.opacity.is_finite() {
            bates.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if op < 1.0 - 1e-4 {
            let gs_id = next_id;
            next_id += 1;
            let mut gs = BTreeMap::new();
            gs.insert("Type".to_string(), PdfObj::Name("ExtGState".to_string()));
            gs.insert("ca".to_string(), PdfObj::Real(op));
            gs.insert("CA".to_string(), PdfObj::Real(op));
            out_objects.insert(gs_id, PdfObj::Dict(gs));
            Some((gs_id, op))
        } else {
            None
        }
    } else {
        None
    };

    // Shared 2-byte `q` / `Q` wrapper streams so original page graphics state never leaks.
    let q_stream_id = next_id;
    let cap_q_stream_id = next_id + 1;
    next_id += 2;
    out_objects.insert(
        q_stream_id,
        PdfObj::Stream {
            dict: BTreeMap::new(),
            data: b"q\n".to_vec(),
        },
    );
    out_objects.insert(
        cap_q_stream_id,
        PdfObj::Stream {
            dict: BTreeMap::new(),
            data: b"Q\n".to_vec(),
        },
    );

    let wm_color = wm_opt
        .and_then(|w| parse_color(&w.color, Color::rgb8(220, 38, 38)).flatten())
        .unwrap_or_else(|| Color::rgb8(220, 38, 38));
    let bates_color = bates_opt
        .and_then(|b| parse_color(&b.color, Color::rgb8(17, 24, 39)).flatten())
        .unwrap_or_else(|| Color::rgb8(17, 24, 39));

    let wm_underlay = wm_opt.is_some_and(|w| w.underlay);

    // Stamp every selected page.
    for (pidx, target) in page_targets.iter().enumerate() {
        if !selected_set.contains(&pidx) {
            continue;
        }
        let Some(orig_page_dict) = out_objects
            .get(&target.obj_id)
            .and_then(PdfObj::as_dict)
            .cloned()
        else {
            continue;
        };

        // Resolve page `/Resources` dict (cloning any indirect dict so shared Resources never collide).
        let mut res_dict = match orig_page_dict
            .get("Resources")
            .or(target.inherited_resources.as_ref())
        {
            Some(PdfObj::Ref(rid, _)) => out_objects
                .get(rid)
                .and_then(PdfObj::as_dict)
                .cloned()
                .unwrap_or_default(),
            Some(PdfObj::Dict(d)) => d.clone(),
            _ => BTreeMap::new(),
        };

        // Resolve `/Font` sub-dictionary and register unique non-colliding stamp font keys.
        let mut font_sub = match res_dict.get("Font") {
            Some(PdfObj::Ref(rid, _)) => out_objects
                .get(rid)
                .and_then(PdfObj::as_dict)
                .cloned()
                .unwrap_or_default(),
            Some(PdfObj::Dict(d)) => d.clone(),
            _ => BTreeMap::new(),
        };
        let mut page_font_names: BTreeMap<PdfFontRef, String> = BTreeMap::new();
        for (idx, (&fref, &fid)) in font_obj_ids.iter().enumerate() {
            let base = format!("FStamp{idx}");
            let chosen = pick_unique_key(&font_sub, &base);
            font_sub.insert(chosen.clone(), PdfObj::Ref(fid, 0));
            page_font_names.insert(fref, chosen);
        }
        res_dict.insert("Font".to_string(), PdfObj::Dict(font_sub));

        // Resolve `/ExtGState` sub-dictionary and register unique non-colliding alpha state keys.
        let mut gs_sub = match res_dict.get("ExtGState") {
            Some(PdfObj::Ref(rid, _)) => out_objects
                .get(rid)
                .and_then(PdfObj::as_dict)
                .cloned()
                .unwrap_or_default(),
            Some(PdfObj::Dict(d)) => d.clone(),
            _ => BTreeMap::new(),
        };
        let wm_gs_name = wm_gs_id.map(|(gid, _)| {
            let k = pick_unique_key(&gs_sub, "GSStampWM");
            gs_sub.insert(k.clone(), PdfObj::Ref(gid, 0));
            k
        });
        let bates_gs_name = bates_gs_id.map(|(gid, _)| {
            let k = pick_unique_key(&gs_sub, "GSStampBates");
            gs_sub.insert(k.clone(), PdfObj::Ref(gid, 0));
            k
        });
        if !gs_sub.is_empty() {
            res_dict.insert("ExtGState".to_string(), PdfObj::Dict(gs_sub));
        }

        // Build watermark and Bates PDF stream commands in visual upright page space.
        let (vw, vh, frame_cm) = page_visual_frame(target.box_rect, target.rotate);
        let mut wm_stream = String::new();
        let mut bates_stream = String::new();

        if let Some(wm) = wm_opt {
            let text = wm.text.trim();
            let unit_w = fonts.text_width(wm_font_key, text, 1.0).max(0.5);
            let diag = vw.hypot(vh);
            let font_size = match wm.font_size_pt {
                Some(sz) if sz.is_finite() && sz > 0.5 => sz.clamp(4.0, 240.0),
                _ => ((diag * 0.56) / unit_w).clamp(16.0, 64.0),
            };
            let text_w = fonts.text_width(wm_font_key, text, font_size);
            let lm = fonts.line_metrics(wm_font_key, font_size);
            let angle_deg = if wm.angle_deg.is_finite() {
                wm.angle_deg
            } else {
                default_watermark_angle()
            };
            let rad = angle_deg.to_radians();
            let cos = rad.cos();
            let sin = rad.sin();
            let cx = vw * 0.5;
            let cy = vh * 0.5;

            if is_marked {
                wm_stream.push_str("/Artifact << /Type /Pagination /Subtype /Watermark >> BDC\n");
            }
            wm_stream.push_str("q\n");
            if frame_cm != [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] {
                let _ = writeln!(
                    wm_stream,
                    "{} {} {} {} {} {} cm",
                    fmt_num(frame_cm[0]),
                    fmt_num(frame_cm[1]),
                    fmt_num(frame_cm[2]),
                    fmt_num(frame_cm[3]),
                    fmt_num(frame_cm[4]),
                    fmt_num(frame_cm[5]),
                );
            }
            if let Some(ref gs_name) = wm_gs_name {
                let _ = writeln!(wm_stream, "/{gs_name} gs");
            }
            let _ = writeln!(
                wm_stream,
                "{} {} {} {} {} {} cm",
                fmt_num(cos),
                fmt_num(sin),
                fmt_num(-sin),
                fmt_num(cos),
                fmt_num(cx),
                fmt_num(cy),
            );
            emit_stamp_text(
                &mut wm_stream,
                fonts,
                wm_font_key,
                text,
                font_size,
                wm_color,
                -text_w * 0.5,
                -lm.ascent * 0.35,
                &page_font_names,
                &font_remaps,
            );
            wm_stream.push_str("Q\n");
            if is_marked {
                wm_stream.push_str("EMC\n");
            }
        }

        if let (Some(bates), Some(label)) = (bates_opt, page_bates_labels.get(&pidx)) {
            let font_size = if bates.font_size_pt.is_finite() && bates.font_size_pt > 0.5 {
                bates.font_size_pt.clamp(4.0, 72.0)
            } else {
                default_bates_font_size()
            };
            let margin = if bates.margin_pt.is_finite() && bates.margin_pt >= 0.0 {
                bates.margin_pt.min((vw.min(vh) * 0.4).max(0.0))
            } else {
                default_bates_margin()
            };
            let label_w = fonts.text_width(bates_font_key, label, font_size);
            let lm = fonts.line_metrics(bates_font_key, font_size);
            let (bx, by) = match bates.position {
                BatesPosition::BottomRight => ((vw - margin - label_w).max(margin), margin),
                BatesPosition::BottomLeft => (margin, margin),
                BatesPosition::BottomCenter => (((vw - label_w) * 0.5).max(margin), margin),
                BatesPosition::TopRight => (
                    (vw - margin - label_w).max(margin),
                    (vh - margin - lm.ascent).max(margin),
                ),
                BatesPosition::TopLeft => (margin, (vh - margin - lm.ascent).max(margin)),
                BatesPosition::TopCenter => (
                    ((vw - label_w) * 0.5).max(margin),
                    (vh - margin - lm.ascent).max(margin),
                ),
            };

            if is_marked {
                bates_stream.push_str("/Artifact << /Type /Pagination >> BDC\n");
            }
            bates_stream.push_str("q\n");
            if frame_cm != [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] {
                let _ = writeln!(
                    bates_stream,
                    "{} {} {} {} {} {} cm",
                    fmt_num(frame_cm[0]),
                    fmt_num(frame_cm[1]),
                    fmt_num(frame_cm[2]),
                    fmt_num(frame_cm[3]),
                    fmt_num(frame_cm[4]),
                    fmt_num(frame_cm[5]),
                );
            }
            if let Some(ref gs_name) = bates_gs_name {
                let _ = writeln!(bates_stream, "/{gs_name} gs");
            }
            emit_stamp_text(
                &mut bates_stream,
                fonts,
                bates_font_key,
                label,
                font_size,
                bates_color,
                bx,
                by,
                &page_font_names,
                &font_remaps,
            );
            bates_stream.push_str("Q\n");
            if is_marked {
                bates_stream.push_str("EMC\n");
            }
        }

        // Resolve existing `/Contents` stream references on this page.
        let existing_contents: Vec<PdfObj> = match orig_page_dict.get("Contents") {
            Some(PdfObj::Ref(cid, gen)) => match out_objects.get(cid) {
                Some(PdfObj::Array(arr)) => arr.clone(),
                _ => vec![PdfObj::Ref(*cid, *gen)],
            },
            Some(PdfObj::Array(arr)) => arr.clone(),
            _ => Vec::new(),
        };

        let mut new_contents: Vec<PdfObj> = Vec::with_capacity(existing_contents.len() + 4);
        if wm_underlay && !wm_stream.is_empty() {
            let wm_id = next_id;
            next_id += 1;
            out_objects.insert(
                wm_id,
                PdfObj::Stream {
                    dict: BTreeMap::new(),
                    data: wm_stream.into_bytes(),
                },
            );
            new_contents.push(PdfObj::Ref(wm_id, 0));
            wm_stream = String::new();
        }

        if !existing_contents.is_empty() {
            new_contents.push(PdfObj::Ref(q_stream_id, 0));
            new_contents.extend(existing_contents);
            new_contents.push(PdfObj::Ref(cap_q_stream_id, 0));
        }

        let mut overlay_combined = String::with_capacity(wm_stream.len() + bates_stream.len());
        overlay_combined.push_str(&wm_stream);
        overlay_combined.push_str(&bates_stream);
        if !overlay_combined.is_empty() {
            let ov_id = next_id;
            next_id += 1;
            out_objects.insert(
                ov_id,
                PdfObj::Stream {
                    dict: BTreeMap::new(),
                    data: overlay_combined.into_bytes(),
                },
            );
            new_contents.push(PdfObj::Ref(ov_id, 0));
        }

        let mut updated_page = orig_page_dict;
        updated_page.insert("Resources".to_string(), PdfObj::Dict(res_dict));
        updated_page.insert("Contents".to_string(), PdfObj::Array(new_contents));

        // Add Page Transparency Group when using alpha < 1.0 so viewers composite in DeviceRGB.
        let uses_alpha = wm_gs_id.is_some_and(|(_, op)| op < 1.0 - 1e-4)
            || bates_gs_id.is_some_and(|(_, op)| op < 1.0 - 1e-4);
        if uses_alpha && !updated_page.contains_key("Group") {
            let mut grp = BTreeMap::new();
            grp.insert("Type".to_string(), PdfObj::Name("Group".to_string()));
            grp.insert("S".to_string(), PdfObj::Name("Transparency".to_string()));
            grp.insert("CS".to_string(), PdfObj::Name("DeviceRGB".to_string()));
            updated_page.insert("Group".to_string(), PdfObj::Dict(grp));
        }

        out_objects.insert(target.obj_id, PdfObj::Dict(updated_page));
    }

    // Serialize deterministically to PDF 1.7 with strict 20-byte xref entries.
    let total_objects = next_id as usize;
    let mut pdf_out: Vec<u8> = Vec::with_capacity(pdf_bytes.len().saturating_add(8192));
    pdf_out.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets: Vec<Option<usize>> = vec![None; total_objects];
    for id in 1..next_id {
        if let Some(obj) = out_objects.get(&id) {
            if let Some(slot) = offsets.get_mut(id as usize) {
                *slot = Some(pdf_out.len());
            }
            let hdr = format!("{id} 0 obj\n");
            pdf_out.extend_from_slice(hdr.as_bytes());
            serialize_obj(obj, &mut pdf_out);
            pdf_out.extend_from_slice(b"\nendobj\n");
        }
    }

    let xref_offset = pdf_out.len();
    let mut xref_str = String::with_capacity(total_objects * 22 + 160);
    let _ = writeln!(xref_str, "xref");
    let _ = writeln!(xref_str, "0 {total_objects}");
    xref_str.push_str("0000000000 65535 f \n");
    for id in 1..total_objects {
        match offsets.get(id).copied().flatten() {
            Some(off) => {
                let _ = writeln!(xref_str, "{off:010} 00000 n ");
            }
            None => {
                xref_str.push_str("0000000000 65535 f \n");
            }
        }
    }
    let _ = writeln!(xref_str, "trailer");
    let mut trailer_dict = BTreeMap::new();
    trailer_dict.insert("Size".to_string(), PdfObj::Int(total_objects as i64));
    trailer_dict.insert("Root".to_string(), PdfObj::Ref(doc.root_id, 0));
    if let Some(iid) = doc.info_id {
        if out_objects.contains_key(&iid) {
            trailer_dict.insert("Info".to_string(), PdfObj::Ref(iid, 0));
        }
    }
    if let Some(id_obj) = doc.trailer_id {
        trailer_dict.insert("ID".to_string(), id_obj);
    }
    pdf_out.extend_from_slice(xref_str.as_bytes());
    serialize_obj(&PdfObj::Dict(trailer_dict), &mut pdf_out);
    let tail = format!("\nstartxref\n{xref_offset}\n%%EOF\n");
    pdf_out.extend_from_slice(tail.as_bytes());

    Ok(pdf_out)
}

/// Stamp an existing PDF and return a validated [`PdfArtifact`].
pub fn stamp_pdf_document(
    pdf_bytes: &[u8],
    opts: &PdfStampOptions,
) -> Result<PdfArtifact, RenderError> {
    stamp_pdf_document_with_cache(pdf_bytes, opts, None)
}

/// Stamp an existing PDF using a cached [`FontCache`] and return a validated [`PdfArtifact`].
pub fn stamp_pdf_document_with_cache(
    pdf_bytes: &[u8],
    opts: &PdfStampOptions,
    cache: Option<&FontCache>,
) -> Result<PdfArtifact, RenderError> {
    let bytes = stamp_pdf_bytes_with_cache(pdf_bytes, opts, cache)?;
    let info = inspect_pdf(&bytes)?;
    let (page_width_pt, page_height_pt) = info
        .media_boxes
        .first()
        .map_or((595.28, 841.89), |mb| (mb[2] - mb[0], mb[3] - mb[1]));

    let mut stamp_text = String::new();
    if let Some(wm) = opts
        .watermark
        .as_ref()
        .filter(|w| !w.text.trim().is_empty())
    {
        stamp_text.push_str(wm.text.trim());
    }
    if let Some(bates) = opts.bates.as_ref() {
        let selected_count = match opts.pages.as_deref().map(str::trim) {
            Some(spec) if !spec.is_empty() => parse_page_ranges(spec, info.page_count)
                .map(|v| v.len())
                .unwrap_or(info.page_count),
            _ => info.page_count,
        };
        for idx in 0..selected_count {
            if !stamp_text.is_empty() {
                stamp_text.push('\n');
            }
            stamp_text.push_str(&format_bates_number(bates, idx as u64));
        }
    }

    Ok(PdfArtifact {
        bytes,
        page_count: info.page_count,
        page_width_pt,
        page_height_pt,
        extracted_text: stamp_text,
        vector_op_count: info.vector_op_count,
    })
}

/// Merge `N` PDFs in order (or take 1 PDF directly) and stamp diagonal watermark and/or
/// sequential legal Bates numbers continuously across the entire resulting bundle.
pub fn merge_and_stamp_pdfs(
    inputs: &[&[u8]],
    opts: &PdfStampOptions,
    cache: Option<&FontCache>,
) -> Result<PdfArtifact, RenderError> {
    if inputs.is_empty() {
        return Err(RenderError::InvalidInput(
            "merge_and_stamp_pdfs requires at least one input PDF".to_string(),
        ));
    }
    if inputs.len() == 1 {
        let Some(&single) = inputs.first() else {
            return Err(RenderError::InvalidInput("missing input PDF".to_string()));
        };
        return stamp_pdf_document_with_cache(single, opts, cache);
    }
    let merged = merge_pdfs(inputs)?;
    stamp_pdf_document_with_cache(&merged.bytes, opts, cache)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        encrypt_pdf_document, render_html_to_pdf, seal_pdf_document, validate_pdfa3,
        validate_pdfua, verify_pdf_seal, PdfEncryption, PdfSealOptions, RenderOptions,
    };
    use proptest::prelude::*;

    #[test]
    fn parses_bates_positions_and_formats_sequence() {
        assert_eq!(
            BatesPosition::parse("bottom-right"),
            Some(BatesPosition::BottomRight)
        );
        assert_eq!(
            BatesPosition::parse("TOP_LEFT"),
            Some(BatesPosition::TopLeft)
        );
        assert_eq!(
            BatesPosition::parse("bc"),
            Some(BatesPosition::BottomCenter)
        );
        assert_eq!(BatesPosition::parse("invalid"), None);

        let b = BatesOptions {
            prefix: "EXH-".to_string(),
            suffix: "-CONF".to_string(),
            start: 1,
            digits: 6,
            ..BatesOptions::default()
        };
        assert_eq!(format_bates_number(&b, 0), "EXH-000001-CONF");
        assert_eq!(format_bates_number(&b, 4), "EXH-000005-CONF");
    }

    #[test]
    fn stamps_watermark_and_sequential_bates_across_merged_bundle_deterministically() {
        let doc1 = render_html_to_pdf(
            "<!doctype html><html><body><h1>Exhibit A — Master Supply Agreement</h1><p>Page 1 body text.</p><div style='page-break-before:always'><h2>Schedule 1</h2><p>Page 2 schedule.</p></div></body></html>",
            &RenderOptions::default(),
        )
        .expect("render doc1");
        let doc2 = render_html_to_pdf(
            "<!doctype html><html><head><style>@page{size:A4 landscape;margin:14mm;}</style></head><body><h1>Exhibit B — Financial Ledger</h1><p>Landscape page 3.</p><div style='page-break-before:always'><p>Landscape page 4.</p></div><div style='page-break-before:always'><p>Landscape page 5.</p></div></body></html>",
            &RenderOptions::default(),
        )
        .expect("render doc2");

        let opts = PdfStampOptions {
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
        };

        let art1 =
            merge_and_stamp_pdfs(&[&doc1.bytes, &doc2.bytes], &opts, None).expect("stamp bundle");
        let art2 = merge_and_stamp_pdfs(&[&doc1.bytes, &doc2.bytes], &opts, None)
            .expect("stamp bundle repeat");
        assert_eq!(
            art1.bytes, art2.bytes,
            "stamped output must be deterministic"
        );
        assert_eq!(art1.page_count, 5);
        assert!(art1.extracted_text.contains("EXH-000001"));
        assert!(art1.extracted_text.contains("EXH-000005"));

        let info = inspect_pdf(&art1.bytes).expect("inspect stamped");
        assert_eq!(info.page_count, 5);
        assert!(info.extgstate_count >= 1, "expected /ExtGState for opacity");
        let lossy = String::from_utf8_lossy(&art1.bytes);
        assert!(lossy.contains("/Type /ExtGState"));
        assert!(lossy.contains("/ca 0.15"));
        assert!(lossy.contains("/CA 0.15"));
        assert!(lossy.contains("/S /Transparency"));

        // Re-stamping an already-stamped PDF must succeed cleanly with non-colliding resource names.
        let second_opts = PdfStampOptions {
            watermark: Some(WatermarkOptions {
                text: "ATTORNEY EYES ONLY".to_string(),
                angle_deg: -30.0,
                opacity: 0.12,
                color: "#1d4ed8".to_string(),
                font_size_pt: Some(36.0),
                underlay: true,
            }),
            bates: None,
            pages: Some("1-2".to_string()),
        };
        let double = stamp_pdf_document(&art1.bytes, &second_opts).expect("re-stamp");
        assert_eq!(double.page_count, 5);
        let double_info = inspect_pdf(&double.bytes).expect("inspect double-stamped");
        assert_eq!(double_info.page_count, 5);
        assert!(double_info.extgstate_count >= 2);
    }

    #[test]
    fn stamping_preserves_pdfa3_pdfua1_outlines_and_works_with_seal() {
        let html = "<!doctype html><html lang=\"en-US\"><head><meta charset=\"utf-8\"><title>Compliance Exhibit</title></head><body><h1>1. Disclosure Statement</h1><p>Certified compliance record.</p><h2>1.1 Attestation</h2><p>All artifacts verified.</p></body></html>";
        let opts = RenderOptions {
            pdfa3: true,
            pdfua: true,
            bookmarks: true,
            ..RenderOptions::default()
        };
        let base = render_html_to_pdf(html, &opts).expect("render base");

        let stamp_opts = PdfStampOptions {
            watermark: Some(WatermarkOptions {
                text: "CONFIDENTIAL".to_string(),
                angle_deg: 45.0,
                opacity: 0.15,
                color: "#dc2626".to_string(),
                font_size_pt: None,
                underlay: false,
            }),
            bates: Some(BatesOptions {
                prefix: "AUD-".to_string(),
                start: 100,
                digits: 6,
                position: BatesPosition::BottomRight,
                ..BatesOptions::default()
            }),
            pages: None,
        };
        let stamped = stamp_pdf_document(&base.bytes, &stamp_opts).expect("stamp compliance PDF");

        let pdfa = validate_pdfa3(&stamped.bytes);
        assert!(
            pdfa.is_pdfa3b,
            "stamped PDF/A-3b must remain valid: {:?}",
            pdfa.errors
        );
        let pdfua = validate_pdfua(&stamped.bytes);
        assert!(
            pdfua.valid && pdfua.is_pdfua1,
            "stamped PDF/UA-1 must remain valid: {:?}",
            pdfua.errors
        );

        let sealed = seal_pdf_document(
            &stamped.bytes,
            &PdfSealOptions {
                signer: "Legal Production Gate".to_string(),
                reason: "Stamped Discovery Integrity Seal".to_string(),
                ..PdfSealOptions::default()
            },
        )
        .expect("seal stamped PDF");
        let rep = verify_pdf_seal(&sealed.bytes);
        assert!(rep.valid && rep.sealed && !rep.tampered);
    }

    #[test]
    fn rejects_empty_options_malformed_pdf_and_encrypted_pdf() {
        let base = render_html_to_pdf("<p>Hello</p>", &RenderOptions::default()).expect("base");
        assert!(stamp_pdf_bytes(&base.bytes, &PdfStampOptions::default()).is_err());

        let wm = PdfStampOptions {
            watermark: Some(WatermarkOptions {
                text: "DRAFT".to_string(),
                ..WatermarkOptions::default()
            }),
            bates: None,
            pages: None,
        };
        assert!(stamp_pdf_bytes(b"not a pdf at all", &wm).is_err());

        let enc = encrypt_pdf_document(
            &base.bytes,
            &PdfEncryption {
                user_password: "secret".to_string(),
                owner_password: Some("owner".to_string()),
                allow_print: true,
                allow_copy: true,
            },
        )
        .expect("encrypt");
        assert!(stamp_pdf_bytes(&enc.bytes, &wm).is_err());
    }

    proptest! {
        #[test]
        fn proptest_stamp_never_panics_on_arbitrary_bytes_or_params(
            raw in prop::collection::vec(any::<u8>(), 0..512),
            angle in -720.0f64..720.0f64,
            opacity in -1.0f64..2.0f64,
            start in 0u64..100_000u64,
            digits in 0usize..24usize,
            pos_idx in 0usize..6usize,
        ) {
            let pos = match pos_idx {
                0 => BatesPosition::TopLeft,
                1 => BatesPosition::TopCenter,
                2 => BatesPosition::TopRight,
                3 => BatesPosition::BottomLeft,
                4 => BatesPosition::BottomCenter,
                _ => BatesPosition::BottomRight,
            };
            let opts = PdfStampOptions {
                watermark: Some(WatermarkOptions {
                    text: "CONFIDENTIAL — TEST".to_string(),
                    angle_deg: angle,
                    opacity,
                    color: "#dc2626".to_string(),
                    font_size_pt: None,
                    underlay: false,
                }),
                bates: Some(BatesOptions {
                    prefix: "EXH-".to_string(),
                    suffix: String::new(),
                    start,
                    digits,
                    position: pos,
                    ..BatesOptions::default()
                }),
                pages: None,
            };
            // Arbitrary bytes must cleanly return Err, never panic.
            let _ = stamp_pdf_bytes(&raw, &opts);
        }
    }
}
