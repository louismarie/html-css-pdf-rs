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

use crate::fonts::{self, Family, FontKey};
use crate::images::{DecodedImage, ImageEncoding};
use crate::layout::{Item, PathOp};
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

/// PDF `/Info` document metadata extracted from `<title>` and `<meta>` tags.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfMetadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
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
    pub attachment_count: usize,
}

fn fmt_num(v: f64) -> String {
    let v = if v.is_finite() { v } else { 0.0 };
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
    vector_ops: &mut usize,
) {
    let tx = |x: f64| origin_x + x;
    let ty = |y: f64| origin_y_top - y;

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
        } => {
            if *w <= 0.0 || *h <= 0.0 || *width <= 0.0 {
                return;
            }
            let _ = writeln!(stream, "q {} RG {} w", fmt_color(*color), fmt_num(*width));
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
            fill_even_odd,
            stroke,
            clip,
        } => {
            if ops.is_empty() || (fill.is_none() && stroke.is_none()) {
                return;
            }
            stream.push_str("q\n");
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
            if let Some(fc) = fill {
                let _ = writeln!(stream, "{} rg", fmt_color(*fc));
            }
            if let Some((sc, sw, dash)) = stroke {
                let _ = write!(stream, "{} RG {} w", fmt_color(*sc), fmt_num(*sw));
                if let Some(d) = dash {
                    if !d.is_empty() {
                        stream.push_str(" [");
                        for (idx, v) in d.iter().enumerate() {
                            if idx > 0 {
                                stream.push(' ');
                            }
                            let _ = write!(stream, "{}", fmt_num(*v));
                        }
                        stream.push_str("] 0 d");
                    }
                }
                stream.push('\n');
            }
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
            size,
            color,
            text,
        } => {
            if text.is_empty() || *size <= 0.0 {
                return;
            }
            let runs = fonts.shape_runs(*font, text, *size);
            let mut cur_x = *x;
            for run in runs {
                let fid = font_map.get(&run.font_ref).copied().unwrap_or(0);
                match run.payload {
                    ShapedPayload::Glyphs(gids) => {
                        let remap = font_remaps.get(&run.font_ref);
                        let op = match fonts.get(run.font_ref) {
                            Some(tf) => ttf::encode_gids_pdf_op(&gids, tf, remap),
                            None => format!("{} Tj", ttf::encode_gids_hex(&gids)),
                        };
                        let _ = writeln!(
                            stream,
                            "BT {} rg /F{} {} Tf 1 0 0 1 {} {} Tm {} ET",
                            fmt_color(*color),
                            fid,
                            fmt_num(*size),
                            fmt_num(tx(cur_x)),
                            fmt_num(ty(*y)),
                            op
                        );
                    }
                    ShapedPayload::WinAnsi(encoded) => {
                        let escaped = pdf_escape_winansi(&encoded);
                        let _ = writeln!(
                            stream,
                            "BT {} rg /F{} {} Tf 1 0 0 1 {} {} Tm ({}) Tj ET",
                            fmt_color(*color),
                            fid,
                            fmt_num(*size),
                            fmt_num(tx(cur_x)),
                            fmt_num(ty(*y)),
                            escaped
                        );
                    }
                }
                cur_x += run.advance_pt;
            }
        }
        Item::Link { .. } => {
            // Non-painting interactive annotation; emitted in page `/Annots`.
        }
    }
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
    // 1. Collect all used font refs, per-font used GID->char maps, and used images deterministically.
    let mut used_fonts: BTreeSet<PdfFontRef> = BTreeSet::new();
    let mut used_gids: BTreeMap<PdfFontRef, BTreeMap<u16, char>> = BTreeMap::new();
    let mut used_images: BTreeSet<usize> = BTreeSet::new();

    for page in pages.iter().chain(margin_items.iter()) {
        for item in page {
            match item {
                Item::Text {
                    font, size, text, ..
                } if !text.is_empty() && *size > 0.0 => {
                    for run in fonts.shape_runs(*font, text, *size) {
                        used_fonts.insert(run.font_ref);
                        if let ShapedPayload::Glyphs(gids) = run.payload {
                            let entry = used_gids.entry(run.font_ref).or_default();
                            for (gid, ch) in gids {
                                entry.entry(gid).or_insert(ch);
                            }
                        }
                    }
                }
                Item::Image { image_id, .. } if *image_id < images.len() => {
                    used_images.insert(*image_id);
                }
                _ => {}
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

    let image_list: Vec<usize> = used_images.into_iter().collect();
    let mut image_map: BTreeMap<usize, usize> = BTreeMap::new();
    for (idx, &img_id) in image_list.iter().enumerate() {
        image_map.insert(img_id, idx);
    }

    let page_count = pages.len().max(1);

    // 2. Allocate deterministic object IDs.
    //    1: Catalog
    //    2: Pages
    //    3: Info
    //    4..: Fonts (1 obj for Type1, 5 objs for Type0/CIDFontType2/Descriptor/FontFile2/ToUnicode)
    //    ...: Images (1 obj for RGB/JPEG, 2 objs if PNG has SMask alpha)
    //    ...: Pages (2 objs per page: Page dict + Content stream)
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

    // Collect per-page interactive URI link annotations in PDF coordinates.
    let origin_x = geom.origin_x_pt();
    let origin_y_top = geom.origin_y_top_pt();
    let mut page_links: Vec<Vec<([f64; 4], String)>> = Vec::with_capacity(page_count);
    for i in 0..page_count {
        let mut links = Vec::new();
        if let Some(items) = pages.get(i) {
            for item in items {
                if let Item::Link { x, y, w, h, uri } = item {
                    if *w > 0.0 && *h > 0.0 && !uri.is_empty() {
                        let x0 = origin_x + *x;
                        let y0 = origin_y_top - (*y + *h);
                        let x1 = origin_x + *x + *w;
                        let y1 = origin_y_top - *y;
                        links.push(([x0, y0, x1, y1], uri.clone()));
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
        for att in sorted_attachments {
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

    let resources_dict = if xobject_resources.is_empty() {
        format!("<< /Font << {font_resources} >> >>")
    } else {
        format!("<< /Font << {font_resources} >> /XObject << {xobject_resources} >> >>")
    };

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
    let catalog_dict = if let Some(nid) = names_id {
        let mut af = String::new();
        for (i, ao) in att_objs.iter().enumerate() {
            if i > 0 {
                af.push(' ');
            }
            let _ = write!(af, "{} 0 R", ao.filespec_id);
        }
        format!("<< /Type /Catalog /Pages 2 0 R /Names {nid} 0 R /AF [ {af} ] >>")
    } else {
        "<< /Type /Catalog /Pages 2 0 R >>".to_string()
    };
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

    // Pages + content streams
    let mut total_vector_ops = 0usize;
    let media_box = format!(
        "[0 0 {} {}]",
        fmt_num(geom.width_pt),
        fmt_num(geom.height_pt)
    );

    for (i, po) in page_objs.iter().enumerate() {
        let mut stream = String::with_capacity(1024);
        if let Some(items) = pages.get(i) {
            for item in items {
                render_item(
                    &mut stream,
                    item,
                    origin_x,
                    origin_y_top,
                    fonts,
                    &font_map,
                    &font_remaps,
                    &image_map,
                    &mut total_vector_ops,
                );
            }
        }
        if let Some(mitems) = margin_items.get(i) {
            for item in mitems {
                render_item(
                    &mut stream,
                    item,
                    0.0,
                    geom.height_pt,
                    fonts,
                    &font_map,
                    &font_remaps,
                    &image_map,
                    &mut total_vector_ops,
                );
            }
        }

        let annots_entry = if po.annot_ids.is_empty() {
            String::new()
        } else {
            let mut refs = String::new();
            for (idx, aid) in po.annot_ids.iter().enumerate() {
                if idx > 0 {
                    refs.push(' ');
                }
                let _ = write!(refs, "{aid} 0 R");
            }
            format!(" /Annots [ {refs} ]")
        };

        let page_dict = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox {media_box} /Resources {resources_dict}{annots_entry} /Contents {} 0 R >>",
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
            for (aid, (rect, uri)) in po.annot_ids.iter().zip(links.iter()) {
                let uri_esc = pdf_escape_winansi(uri.as_bytes());
                let annot = format!(
                    "<< /Type /Annot /Subtype /Link /Rect [ {} {} {} {} ] /Border [ 0 0 0 ] /A << /Type /Action /S /URI /URI ({uri_esc}) >> >>",
                    fmt_num(rect[0]),
                    fmt_num(rect[1]),
                    fmt_num(rect[2]),
                    fmt_num(rect[3])
                );
                write_obj(*aid, annot.as_bytes());
            }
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
            let fs_dict = format!(
                "<< /Type /Filespec /F ({fname_ascii}) /UF {fname_uf}{desc_part} /AFRelationship /Data /EF << /F {} 0 R /UF {} 0 R >> >>",
                ao.stream_id, ao.stream_id
            );
            write_obj(ao.filespec_id, fs_dict.as_bytes());

            let mime_name = encode_pdf_name(&ao.att.mime_type);
            let compressed = ttf::zlib_compress(&ao.att.data).unwrap_or_default();
            let mut ef_obj = Vec::with_capacity(compressed.len() + 160);
            ef_obj.extend_from_slice(
                format!(
                    "<< /Type /EmbeddedFile /Subtype /{mime_name} /Filter /FlateDecode /Params << /Size {} >> /Length {} >>\nstream\n",
                    ao.att.data.len(),
                    compressed.len()
                )
                .as_bytes(),
            );
            ef_obj.extend_from_slice(&compressed);
            ef_obj.extend_from_slice(b"\nendstream");
            write_obj(ao.stream_id, &ef_obj);
        }
    }

    // Cross-reference table
    let xref_pos = pdf.len();
    let size = offsets.len() + 1;
    pdf.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for off in &offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {size} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n"
        )
        .as_bytes(),
    );

    WrittenPdf {
        bytes: pdf,
        vector_op_count: total_vector_ops,
    }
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
    let attachment_count =
        lossy.matches("/Type /EmbeddedFile").count() + lossy.matches("/Type/EmbeddedFile").count();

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
        attachment_count,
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
