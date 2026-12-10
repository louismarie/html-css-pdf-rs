//! Embedded raster image decoding (PNG and JPEG) for PDF `/XObject` emission.
//!
//! - Supports `data:image/png;base64,...`, `data:image/jpeg;base64,...`,
//!   `data:image/jpg;base64,...`, in-memory assets, and sandboxed local filesystem paths
//!   (see [`crate::resources`]).
//! - Decodes PNG via the pure-Rust `png` crate into `/FlateDecode` RGB streams
//!   with an optional `/SMask` `/DeviceGray` alpha channel when transparency is
//!   present.
//! - Embeds JPEG directly as `/DCTDecode` with zero recompression.

use std::io::{Cursor, Read as _};

use crate::resources::{ResourceLoader, MAX_IMAGE_FILE_BYTES};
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

impl DecodedImage {
    /// Return a copy of this image with CSS `filter: grayscale(amount)` (`0.0..=1.0`) applied
    /// to RGB pixel data (for Flate-encoded PNG images).
    pub fn with_grayscale(&self, amount: f64) -> DecodedImage {
        let p = amount.clamp(0.0, 1.0);
        if p <= 1e-4 {
            return self.clone();
        }
        let ImageEncoding::FlateRgb {
            compressed_rgb,
            compressed_alpha,
        } = &self.encoding
        else {
            return self.clone();
        };
        let mut decoder = flate2::read::ZlibDecoder::new(compressed_rgb.as_slice());
        let mut rgb = Vec::new();
        if decoder.read_to_end(&mut rgb).is_err() {
            return self.clone();
        }
        let a = 1.0 - p;
        for [pr, pg, pb] in rgb.as_chunks_mut::<3>().0 {
            let r = f64::from(*pr);
            let g = f64::from(*pg);
            let b = f64::from(*pb);
            *pr =
                ((0.2126 + 0.7874 * a) * r + (0.7152 - 0.7152 * a) * g + (0.0722 - 0.0722 * a) * b)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            *pg =
                ((0.2126 - 0.2126 * a) * r + (0.7152 + 0.2848 * a) * g + (0.0722 - 0.0722 * a) * b)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            *pb =
                ((0.2126 - 0.2126 * a) * r + (0.7152 - 0.7152 * a) * g + (0.0722 + 0.9278 * a) * b)
                    .round()
                    .clamp(0.0, 255.0) as u8;
        }
        let Some(recompressed) = zlib_compress(&rgb) else {
            return self.clone();
        };
        DecodedImage {
            width: self.width,
            height: self.height,
            encoding: ImageEncoding::FlateRgb {
                compressed_rgb: recompressed,
                compressed_alpha: compressed_alpha.clone(),
            },
        }
    }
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

/// Decode an image from an HTML `<img src="...">` value (data URI, in-memory asset, or local
/// file allowed by the [`ResourceLoader`] sandbox policy).
pub fn load_image_src(src: &str, loader: &ResourceLoader<'_>) -> Option<DecodedImage> {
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

    // Remote HTTP(S) URLs are never fetched (offline, deterministic, no SSRF); local paths are
    // resolved through the sandboxed loader (regular files only, size-capped).
    let (_, bytes) = loader.fetch(src, MAX_IMAGE_FILE_BYTES)?;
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
///
/// The marker walk validates the structure a DCT decoder needs before anything is
/// embedded: a self-consistent SOF (length == 8 + 3·components, sampling factors 1..=4,
/// quantization table ids < 4), at least one DQT, and an SOS whose header is well formed
/// and is followed by entropy-coded data. Truncated or corrupt files are rejected (rendered
/// as a broken image, like Chromium) instead of producing a `/DCTDecode` stream that PDF
/// viewers report as "Corrupt JPEG data".
pub fn decode_jpeg(bytes: &[u8]) -> Option<DecodedImage> {
    if bytes.len() < 12 || bytes.first() != Some(&0xFF) || bytes.get(1) != Some(&0xD8) {
        return None;
    }
    let mut frame: Option<(u32, u32, u8)> = None;
    let mut saw_dqt = false;
    let mut i = 2usize;
    loop {
        // Markers must start with 0xFF (optionally padded with fill bytes 0xFF).
        if bytes.get(i) != Some(&0xFF) {
            return None;
        }
        while bytes.get(i) == Some(&0xFF) {
            i += 1;
        }
        let marker = *bytes.get(i)?;
        i += 1;

        // Standalone markers without a length field (TEM, RSTn, SOI).
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        // EOI / stuffed zero before any SOS: no image data.
        if marker == 0xD9 || marker == 0x00 {
            return None;
        }

        let hi = *bytes.get(i)?;
        let lo = *bytes.get(i + 1)?;
        let seg_len = usize::from(u16::from_be_bytes([hi, lo]));
        if seg_len < 2 || i + seg_len > bytes.len() {
            return None;
        }
        let seg = bytes.get(i + 2..i + seg_len)?;

        match marker {
            // DQT
            0xDB => saw_dqt = true,
            // SOF0..SOF15 (excluding DHT 0xC4, JPG 0xC8, DAC 0xCC)
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                if frame.is_some() || seg.len() < 6 {
                    return None;
                }
                let precision = *seg.first()?;
                let h = u32::from(u16::from_be_bytes([*seg.get(1)?, *seg.get(2)?]));
                let w = u32::from(u16::from_be_bytes([*seg.get(3)?, *seg.get(4)?]));
                let comps = *seg.get(5)?;
                if !matches!(precision, 8 | 12) || seg.len() != 6 + 3 * usize::from(comps) {
                    return None;
                }
                for c in 0..usize::from(comps) {
                    let sampling = *seg.get(6 + 3 * c + 1)?;
                    let (hs, vs) = (sampling >> 4, sampling & 0x0F);
                    let tq = *seg.get(6 + 3 * c + 2)?;
                    if !(1..=4).contains(&hs) || !(1..=4).contains(&vs) || tq > 3 {
                        return None;
                    }
                }
                let total_pixels = u64::from(w).checked_mul(u64::from(h))?;
                if w == 0
                    || h == 0
                    || w > MAX_IMAGE_DIM
                    || h > MAX_IMAGE_DIM
                    || total_pixels > MAX_IMAGE_PIXELS
                {
                    return None;
                }
                frame = Some((w, h, comps));
            }
            // SOS: validate the scan header, then require entropy-coded data.
            0xDA => {
                let (w, h, comps) = frame?;
                if !saw_dqt {
                    return None;
                }
                let ns = usize::from(*seg.first()?);
                if ns == 0 || ns > 4 || ns > usize::from(comps) || seg.len() != 4 + 2 * ns {
                    return None;
                }
                let data_start = i + seg_len;
                if bytes.len() <= data_start + 2 {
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
            _ => {}
        }
        i += seg_len;
    }
}

#[cfg(test)]
pub(crate) mod tests {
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

    /// Structurally complete baseline JPEG skeleton: SOI, DQT, SOF0 (`w`x`h`, 3 comps), SOS,
    /// entropy bytes, EOI.
    pub(crate) fn minimal_jpeg(w: u16, h: u16) -> Vec<u8> {
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xDB, 0x00, 0x43, 0x00];
        j.extend(std::iter::repeat_n(1u8, 64));
        j.extend([0xFF, 0xC0, 0x00, 0x11, 0x08]);
        j.extend(h.to_be_bytes());
        j.extend(w.to_be_bytes());
        j.extend([0x03, 0x01, 0x11, 0x00, 0x02, 0x11, 0x00, 0x03, 0x11, 0x00]);
        j.extend([
            0xFF, 0xDA, 0x00, 0x0C, 0x03, 0x01, 0x00, 0x02, 0x11, 0x03, 0x11, 0x00, 0x3F, 0x00,
        ]);
        j.extend([0x00, 0x00, 0x00, 0x00, 0xFF, 0xD9]);
        j
    }

    #[test]
    fn decodes_minimal_jpeg_header() {
        let jpeg = minimal_jpeg(4, 3);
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
    fn rejects_structurally_corrupt_jpegs() {
        // SOF-only header without DQT/SOS (previously embedded -> "Corrupt JPEG data").
        let sof_only = [
            0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0x03, 0x00, 0x04, 0x03, 0x01, 0x11,
            0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xFF, 0xD9,
        ];
        assert!(decode_jpeg(&sof_only).is_none());
        let good = minimal_jpeg(4, 3);
        // Truncated right after the SOS header (no entropy-coded data).
        let sos_end = good.len() - 6;
        assert!(decode_jpeg(&good[..sos_end]).is_none());
        // Zero dimensions.
        assert!(decode_jpeg(&minimal_jpeg(0, 3)).is_none());
        // Inconsistent SOF length.
        let mut bad_len = good.clone();
        if let Some(b) = bad_len.get_mut(74) {
            *b = 0x12;
        }
        assert!(decode_jpeg(&bad_len).is_none());
        // Garbage between segments.
        let mut garbage = good.clone();
        garbage.insert(71, 0x42);
        assert!(decode_jpeg(&garbage).is_none());
        // Every truncation of a valid file must be handled without panicking.
        for n in 0..good.len() {
            let _ = decode_jpeg(&good[..n]);
        }
    }

    #[test]
    fn malformed_images_never_panic() {
        assert!(decode_png(b"").is_none());
        assert!(decode_png(b"\x89PNG\r\n\x1a\nbad").is_none());
        assert!(decode_jpeg(b"").is_none());
        assert!(decode_jpeg(&[0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x01]).is_none());
        assert!(load_image_src("data:image/png;base64,@@@@", &ResourceLoader::default()).is_none());
    }
}
