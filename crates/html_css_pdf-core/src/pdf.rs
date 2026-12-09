//! Deterministic PDF 1.7 writer and structural PDF inspector.
//!
//! Emits ISO 32000-1 (PDF 1.7) documents using the standard 14 Type1 fonts
//! with `/WinAnsiEncoding` and explicit `/Widths` arrays derived from the
//! Liberation metric tables in [`crate::metrics_data`], vector graphics
//! primitives (`re`, `m`, `l`, `c`, `f`, `S`), exact MediaBox dimensions,
//! and strict 20-byte `xref` entries.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::fonts::{self, Family, FontKey};
use crate::layout::Item;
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
}

/// Output of PDF serialization.
#[derive(Debug, Clone, PartialEq)]
pub struct WrittenPdf {
    pub bytes: Vec<u8>,
    pub vector_op_count: usize,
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

    // Start at bottom-left + r, moving counter-clockwise.
    let _ = writeln!(stream, "{} {} m", fmt_num(x0 + r), fmt_num(y0));
    // Bottom edge -> bottom-right corner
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
    // Right edge -> top-right corner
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
    // Top edge -> top-left corner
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
    // Left edge -> bottom-left corner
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

fn render_item(
    stream: &mut String,
    item: &Item,
    origin_x: f64,
    origin_y_top: f64,
    font_map: &BTreeMap<FontKey, usize>,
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
            let fid = font_map.get(font).copied().unwrap_or(0);
            let encoded = fonts::encode(text);
            let escaped = pdf_escape_winansi(&encoded);
            let _ = writeln!(
                stream,
                "BT {} rg /F{} {} Tf 1 0 0 1 {} {} Tm ({}) Tj ET",
                fmt_color(*color),
                fid,
                fmt_num(*size),
                fmt_num(tx(*x)),
                fmt_num(ty(*y)),
                escaped
            );
        }
    }
}

/// Serialize laid-out pages and optional per-page margin-box items into PDF 1.7 bytes.
///
/// `pages` items are in content-box coordinates (origin at `(margin_left, margin_top)`).
/// `margin_items` (one slice per page, if provided) are in full-page coordinates
/// (origin at `(0, 0)` top-left of the physical page, y downwards).
pub fn write_pdf(
    pages: &[Vec<Item>],
    margin_items: &[Vec<Item>],
    geom: PageGeometry,
    title: Option<&str>,
) -> WrittenPdf {
    // Collect all used fonts deterministically.
    let mut used_fonts: BTreeSet<FontKey> = BTreeSet::new();
    for page in pages.iter().chain(margin_items.iter()) {
        for item in page {
            if let Item::Text { font, .. } = item {
                used_fonts.insert(*font);
            }
        }
    }
    if used_fonts.is_empty() {
        used_fonts.insert(FontKey {
            family: Family::Sans,
            bold: false,
            italic: false,
        });
    }

    let font_list: Vec<FontKey> = used_fonts.into_iter().collect();
    let mut font_map: BTreeMap<FontKey, usize> = BTreeMap::new();
    for (idx, fk) in font_list.iter().enumerate() {
        font_map.insert(*fk, idx);
    }

    let page_count = pages.len().max(1);

    // Object numbering:
    // 1: Catalog
    // 2: Pages
    // 3: Info
    // 4 .. 4 + F - 1: Fonts
    // 4 + F + 2*i: Page i
    // 4 + F + 2*i + 1: Content stream i
    let first_font_id = 4usize;
    let first_page_id = first_font_id + font_list.len();

    let mut font_resources = String::new();
    for idx in 0..font_list.len() {
        if idx > 0 {
            font_resources.push(' ');
        }
        let _ = write!(font_resources, "/F{idx} {} 0 R", first_font_id + idx);
    }

    let mut kids = String::new();
    for i in 0..page_count {
        if i > 0 {
            kids.push(' ');
        }
        let _ = write!(kids, "{} 0 R", first_page_id + 2 * i);
    }

    let mut pdf: Vec<u8> = Vec::with_capacity(4096 + page_count * 1024);
    let mut offsets: Vec<usize> = Vec::with_capacity(3 + font_list.len() + 2 * page_count);

    // PDF 1.7 header with standard 4-byte binary comment.
    pdf.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");

    let mut write_obj = |id: usize, body: &[u8]| {
        offsets.push(pdf.len());
        let _ = write!(&mut String::new(), "");
        pdf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    };

    // 1: Catalog
    write_obj(1, b"<< /Type /Catalog /Pages 2 0 R >>");

    // 2: Pages
    let pages_dict = format!("<< /Type /Pages /Kids [ {kids} ] /Count {page_count} >>");
    write_obj(2, pages_dict.as_bytes());

    // 3: Info (deterministic, no timestamps)
    let info_dict = match title.filter(|t| !t.is_empty()) {
        Some(t) => {
            let enc = pdf_escape_winansi(&fonts::encode(t));
            format!(
                "<< /Producer (html-css-pdf-rs 0.1.0) /Creator (html-css-pdf-rs) /Title ({enc}) >>"
            )
        }
        None => "<< /Producer (html-css-pdf-rs 0.1.0) /Creator (html-css-pdf-rs) >>".to_string(),
    };
    write_obj(3, info_dict.as_bytes());

    // Fonts
    for (idx, fk) in font_list.iter().enumerate() {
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
        write_obj(first_font_id + idx, dict.as_bytes());
    }

    let mut total_vector_ops = 0usize;
    let media_box = format!(
        "[0 0 {} {}]",
        fmt_num(geom.width_pt),
        fmt_num(geom.height_pt)
    );

    for i in 0..page_count {
        let page_id = first_page_id + 2 * i;
        let content_id = page_id + 1;

        let mut stream = String::with_capacity(1024);
        if let Some(items) = pages.get(i) {
            for item in items {
                render_item(
                    &mut stream,
                    item,
                    geom.margin_pt[3],
                    geom.height_pt - geom.margin_pt[0],
                    &font_map,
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
                    &font_map,
                    &mut total_vector_ops,
                );
            }
        }

        let page_dict = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox {media_box} /Resources << /Font << {font_resources} >> >> /Contents {content_id} 0 R >>"
        );
        write_obj(page_id, page_dict.as_bytes());

        let content_bytes = stream.as_bytes();
        let mut content_obj = Vec::with_capacity(content_bytes.len() + 64);
        content_obj.extend_from_slice(
            format!("<< /Length {} >>\nstream\n", content_bytes.len()).as_bytes(),
        );
        content_obj.extend_from_slice(content_bytes);
        content_obj.extend_from_slice(b"endstream");
        write_obj(content_id, &content_obj);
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

    // Count /Type /Font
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
                font_count += 1;
            }
        }
        fscan = after;
    }

    // Count uncompressed stream vector/text ops
    let mut vector_op_count = 0usize;
    let mut text_op_count = 0usize;
    let mut sscan = lossy.as_ref();
    while let Some(st) = sscan.find("stream\n") {
        let body_start = sscan.get(st + 7..).unwrap_or("");
        let Some(en) = body_start.find("endstream") else {
            break;
        };
        let body = body_start.get(..en).unwrap_or("");
        for line in body.lines() {
            let trimmed = line.trim();
            if trimmed.contains(" re f")
                || trimmed.ends_with(" re")
                || trimmed == "f"
                || trimmed == "S Q"
                || trimmed == "S"
                || trimmed.ends_with(" l S Q")
                || trimmed.ends_with(" l S")
            {
                vector_op_count += 1;
            }
            if trimmed.contains(") Tj") || trimmed.contains("] TJ") {
                text_op_count += 1;
            }
        }
        sscan = body_start.get(en + 9..).unwrap_or("");
    }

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
        let written = write_pdf(&pages, &[], geom, Some("Test PDF"));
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
