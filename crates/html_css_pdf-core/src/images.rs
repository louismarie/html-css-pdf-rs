//! Embedded raster image decoding (PNG and JPEG) for PDF `/XObject` emission.
//!
//! - Supports `data:image/png;base64,...`, `data:image/jpeg;base64,...`,
//!   `data:image/jpg;base64,...`, and local filesystem paths.
//! - Decodes PNG via the pure-Rust `png` crate into `/FlateDecode` RGB streams
//!   with an optional `/SMask` `/DeviceGray` alpha channel when transparency is
//!   present.
//! - Embeds JPEG directly as `/DCTDecode` with zero recompression.

use std::fs;
use std::io::Cursor;
use std::path::Path;

use crate::ttf::zlib_compress;

/// Maximum decoded image dimension on either axis (guards against OOM/bombs).
const MAX_IMAGE_DIM: u32 = 8192;
/// Maximum total pixel count (25 megapixels).
const MAX_IMAGE_PIXELS: u64 = 25_000_000;

/// PDF color space for pass-through `/DCTDecode` JPEG images.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JpegColorSpace {
    DeviceGray,
    DeviceRgb,
    DeviceCmyk,
}

impl JpegColorSpace {
    pub fn pdf_name(self) -> &'static str {
        match self {
            JpegColorSpace::DeviceGray => "/DeviceGray",
            JpegColorSpace::DeviceRgb => "/DeviceRGB",
            JpegColorSpace::DeviceCmyk => "/DeviceCMYK",
        }
    }
}

/// Decoded image payload ready to embed into a PDF `/XObject`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageEncoding {
    FlateRgb {
        compressed_rgb: Vec<u8>,
        compressed_alpha: Option<Vec<u8>>,
    },
    DctJpeg {
        raw_jpeg: Vec<u8>,
        color_space: JpegColorSpace,
    },
}

/// Complete decoded raster image with intrinsic pixel dimensions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub encoding: ImageEncoding,
}

/// CSS `object-fit` mode for replaced images.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ObjectFit {
    #[default]
    Fill,
    Contain,
    Cover,
    None,
    ScaleDown,
}

impl ObjectFit {
    pub fn parse(v: &str) -> Option<Self> {
        match v.trim().to_ascii_lowercase().as_str() {
            "fill" => Some(ObjectFit::Fill),
            "contain" => Some(ObjectFit::Contain),
            "cover" => Some(ObjectFit::Cover),
            "none" => Some(ObjectFit::None),
            "scale-down" => Some(ObjectFit::ScaleDown),
            _ => None,
        }
    }

    /// Compute the rendered `(draw_x, draw_y, draw_w, draw_h)` rectangle inside
    /// container box `(box_x, box_y, box_w, box_h)` for an image with intrinsic
    /// pixel dimensions `(img_w, img_h)` (converted at 96 DPI = 0.75 pt/px).
    pub fn fit_rect(
        self,
        box_x: f64,
        box_y: f64,
        box_w: f64,
        box_h: f64,
        img_w: u32,
        img_h: u32,
    ) -> (f64, f64, f64, f64) {
        if box_w <= 0.0 || box_h <= 0.0 || img_w == 0 || img_h == 0 {
            return (box_x, box_y, box_w.max(0.0), box_h.max(0.0));
        }
        let iw = f64::from(img_w) * 0.75;
        let ih = f64::from(img_h) * 0.75;
        match self {
            ObjectFit::Fill => (box_x, box_y, box_w, box_h),
            ObjectFit::Contain => {
                let scale = (box_w / iw).min(box_h / ih);
                let w = iw * scale;
                let h = ih * scale;
                (box_x + (box_w - w) / 2.0, box_y + (box_h - h) / 2.0, w, h)
            }
            ObjectFit::Cover => {
                let scale = (box_w / iw).max(box_h / ih);
                let w = iw * scale;
                let h = ih * scale;
                (box_x + (box_w - w) / 2.0, box_y + (box_h - h) / 2.0, w, h)
            }
            ObjectFit::None => (
                box_x + (box_w - iw) / 2.0,
                box_y + (box_h - ih) / 2.0,
                iw,
                ih,
            ),
            ObjectFit::ScaleDown => {
                if iw <= box_w && ih <= box_h {
                    ObjectFit::None.fit_rect(box_x, box_y, box_w, box_h, img_w, img_h)
                } else {
                    ObjectFit::Contain.fit_rect(box_x, box_y, box_w, box_h, img_w, img_h)
                }
            }
        }
    }
}

/// Pure-Rust, zero-panic Base64 decoder (ignores ASCII whitespace and tolerates
/// missing `=` padding).
pub fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = [0u8; 4];
    let mut n = 0usize;
    let mut pad = 0usize;

    for &b in input.as_bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            pad += 1;
            continue;
        }
        if pad > 0 {
            return None;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        if let Some(slot) = buf.get_mut(n) {
            *slot = val;
        }
        n += 1;
        if n == 4 {
            out.push((buf[0] << 2) | (buf[1] >> 4));
            out.push((buf[1] << 4) | (buf[2] >> 2));
            out.push((buf[2] << 6) | buf[3]);
            n = 0;
        }
    }

    match n {
        0 => Some(out),
        1 => None,
        2 => {
            out.push((buf[0] << 2) | (buf[1] >> 4));
            Some(out)
        }
        3 => {
            out.push((buf[0] << 2) | (buf[1] >> 4));
            out.push((buf[1] << 4) | (buf[2] >> 2));
            Some(out)
        }
        _ => None,
    }
}

/// Decode an image from an HTML `<img src="...">` value (data URI or local file).
pub fn load_image_src(src: &str, base_dir: Option<&Path>) -> Option<DecodedImage> {
    let src = src.trim();
    if src.is_empty() {
        return None;
    }

    if let Some(rest) = strip_ascii_prefix_ci(src, "data:") {
        let (meta, data) = rest.split_once(',')?;
        let meta_low = meta.to_ascii_lowercase();
        let is_base64 = meta_low.split(';').any(|p| p.trim() == "base64");
        if !is_base64 {
            return None;
        }
        let bytes = decode_base64(data)?;
        if meta_low.starts_with("image/png") {
            return decode_png(&bytes);
        }
        if meta_low.starts_with("image/jpeg") || meta_low.starts_with("image/jpg") {
            return decode_jpeg(&bytes);
        }
        return decode_bytes(&bytes);
    }

    // Ignore remote HTTP(S) URLs to keep rendering offline and deterministic.
    if strip_ascii_prefix_ci(src, "http://").is_some()
        || strip_ascii_prefix_ci(src, "https://").is_some()
    {
        return None;
    }

    let path_str = strip_ascii_prefix_ci(src, "file://").unwrap_or(src);
    let p = Path::new(path_str);
    let resolved = if p.is_absolute() {
        p.to_path_buf()
    } else if let Some(base) = base_dir {
        base.join(p)
    } else {
        p.to_path_buf()
    };
    let bytes = fs::read(&resolved).ok()?;
    decode_bytes(&bytes)
}

fn strip_ascii_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() < prefix.len() {
        return None;
    }
    let head = s.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        s.get(prefix.len()..)
    } else {
        None
    }
}

/// Detect PNG or JPEG from magic bytes and decode.
pub fn decode_bytes(bytes: &[u8]) -> Option<DecodedImage> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        decode_png(bytes)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        decode_jpeg(bytes)
    } else {
        None
    }
}

/// Decode a PNG image into zlib-compressed RGB + optional alpha SMask.
pub fn decode_png(bytes: &[u8]) -> Option<DecodedImage> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    let width = info.width;
    let height = info.height;
    let total_pixels = u64::from(width).checked_mul(u64::from(height))?;
    if width == 0
        || height == 0
        || width > MAX_IMAGE_DIM
        || height > MAX_IMAGE_DIM
        || total_pixels > MAX_IMAGE_PIXELS
    {
        return None;
    }
    let buf_size = reader.output_buffer_size();
    if buf_size == 0 || buf_size > (MAX_IMAGE_PIXELS as usize).saturating_mul(4) {
        return None;
    }
    let mut raw = vec![0u8; buf_size];
    let frame = reader.next_frame(&mut raw).ok()?;
    let pixels = raw.get(..frame.buffer_size())?;
    let n_px = usize::try_from(total_pixels).ok()?;

    let mut rgb = Vec::with_capacity(n_px.saturating_mul(3));
    let mut alpha = Vec::new();
    let mut has_alpha = false;

    match frame.color_type {
        png::ColorType::Rgb => {
            if pixels.len() < n_px.saturating_mul(3) {
                return None;
            }
            rgb.extend_from_slice(pixels.get(..n_px.saturating_mul(3))?);
        }
        png::ColorType::Rgba => {
            if pixels.len() < n_px.saturating_mul(4) {
                return None;
            }
            alpha.reserve(n_px);
            for &[r, g, b, a] in pixels.get(..n_px.saturating_mul(4))?.as_chunks::<4>().0 {
                rgb.push(r);
                rgb.push(g);
                rgb.push(b);
                alpha.push(a);
                if a < 255 {
                    has_alpha = true;
                }
            }
        }
        png::ColorType::Grayscale => {
            if pixels.len() < n_px {
                return None;
            }
            for &v in pixels.get(..n_px)? {
                rgb.push(v);
                rgb.push(v);
                rgb.push(v);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            if pixels.len() < n_px.saturating_mul(2) {
                return None;
            }
            alpha.reserve(n_px);
            for &[v, a] in pixels.get(..n_px.saturating_mul(2))?.as_chunks::<2>().0 {
                rgb.push(v);
                rgb.push(v);
                rgb.push(v);
                alpha.push(a);
                if a < 255 {
                    has_alpha = true;
                }
            }
        }
        png::ColorType::Indexed => return None,
    }

    let compressed_rgb = zlib_compress(&rgb)?;
    let compressed_alpha = if has_alpha {
        Some(zlib_compress(&alpha)?)
    } else {
        None
    };

    Some(DecodedImage {
        width,
        height,
        encoding: ImageEncoding::FlateRgb {
            compressed_rgb,
            compressed_alpha,
        },
    })
}

/// Parse JPEG header markers to extract `(width, height, color_space)` and
/// retain the raw JPEG bytes for zero-recompression `/DCTDecode` embedding.
pub fn decode_jpeg(bytes: &[u8]) -> Option<DecodedImage> {
    if bytes.len() < 12 || bytes.first() != Some(&0xFF) || bytes.get(1) != Some(&0xD8) {
        return None;
    }
    let mut i = 2usize;
    while i + 1 < bytes.len() {
        // Find next 0xFF marker prefix.
        while i < bytes.len() && bytes.get(i) != Some(&0xFF) {
            i += 1;
        }
        while i < bytes.len() && bytes.get(i) == Some(&0xFF) {
            i += 1;
        }
        let Some(&marker) = bytes.get(i) else {
            break;
        };
        i += 1;

        // Standalone markers without length field.
        if marker == 0x00 || marker == 0x01 || (0xD0..=0xD9).contains(&marker) {
            if marker == 0xD9 {
                break;
            }
            continue;
        }
        // Start of Scan: image data follows, SOF should already have been seen.
        if marker == 0xDA {
            break;
        }

        let hi = bytes.get(i).copied()?;
        let lo = bytes.get(i + 1).copied()?;
        let seg_len = usize::from(u16::from_be_bytes([hi, lo]));
        if seg_len < 2 || i + seg_len > bytes.len() {
            return None;
        }

        // SOF0..SOF15 (excluding DHT 0xC4, JPG 0xC8, DAC 0xCC)
        let is_sof = (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if is_sof && seg_len >= 8 {
            let h = u32::from(u16::from_be_bytes([
                bytes.get(i + 3).copied()?,
                bytes.get(i + 4).copied()?,
            ]));
            let w = u32::from(u16::from_be_bytes([
                bytes.get(i + 5).copied()?,
                bytes.get(i + 6).copied()?,
            ]));
            let comps = bytes.get(i + 7).copied()?;
            let total_pixels = u64::from(w).checked_mul(u64::from(h))?;
            if w == 0
                || h == 0
                || w > MAX_IMAGE_DIM
                || h > MAX_IMAGE_DIM
                || total_pixels > MAX_IMAGE_PIXELS
            {
                return None;
            }
            let color_space = match comps {
                1 => JpegColorSpace::DeviceGray,
                3 => JpegColorSpace::DeviceRgb,
                4 => JpegColorSpace::DeviceCmyk,
                _ => return None,
            };
            return Some(DecodedImage {
                width: w,
                height: h,
                encoding: ImageEncoding::DctJpeg {
                    raw_jpeg: bytes.to_vec(),
                    color_space,
                },
            });
        }

        i += seg_len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trip_and_errors() {
        assert_eq!(decode_base64("SGVsbG8=").as_deref(), Some(&b"Hello"[..]));
        assert_eq!(decode_base64("SGVs\nbG8").as_deref(), Some(&b"Hello"[..]));
        assert!(decode_base64("!!!invalid!!!").is_none());
        assert!(decode_base64("A").is_none());
    }

    #[test]
    fn decodes_minimal_rgba_png_with_alpha() {
        // Encode a tiny 2x2 RGBA PNG with one semi-transparent pixel.
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            if let Ok(mut w) = enc.write_header() {
                let data = [
                    255, 0, 0, 255, // red opaque
                    0, 255, 0, 128, // green 50%
                    0, 0, 255, 255, // blue opaque
                    255, 255, 0, 0, // transparent
                ];
                let _ = w.write_image_data(&data);
            }
        }
        let decoded = decode_png(&png_bytes);
        assert!(decoded.is_some());
        if let Some(img) = decoded {
            assert_eq!(img.width, 2);
            assert_eq!(img.height, 2);
            match img.encoding {
                ImageEncoding::FlateRgb {
                    compressed_rgb,
                    compressed_alpha,
                } => {
                    assert!(!compressed_rgb.is_empty());
                    assert!(compressed_alpha.is_some());
                }
                ImageEncoding::DctJpeg { .. } => panic!("expected PNG"),
            }
        }
    }

    #[test]
    fn decodes_minimal_jpeg_header() {
        // Minimal valid JPEG SOI + SOF0 (width=4, height=3, 3 components RGB) + EOI
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0x03, 0x00, 0x04, 0x03, 0x01, 0x11,
            0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xFF, 0xD9,
        ];
        let decoded = decode_jpeg(&jpeg);
        assert!(decoded.is_some());
        if let Some(img) = decoded {
            assert_eq!(img.width, 4);
            assert_eq!(img.height, 3);
            assert!(matches!(
                img.encoding,
                ImageEncoding::DctJpeg {
                    color_space: JpegColorSpace::DeviceRgb,
                    ..
                }
            ));
        }
    }

    #[test]
    fn malformed_images_never_panic() {
        assert!(decode_png(b"").is_none());
        assert!(decode_png(b"\x89PNG\r\n\x1a\nbad").is_none());
        assert!(decode_jpeg(b"").is_none());
        assert!(decode_jpeg(&[0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x01]).is_none());
        assert!(load_image_src("data:image/png;base64,@@@@", None).is_none());
    }
}
