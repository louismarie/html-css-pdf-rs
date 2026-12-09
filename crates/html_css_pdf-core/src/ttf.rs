//! Pure-Rust TrueType font loader, Unicode glyph mapper, and PDF `/Type0`
//! (`/CIDFontType2` + `/Identity-H` + `/ToUnicode` CMap) serializer.
//!
//! Discovers system TrueType fonts (Liberation / DejaVu / Noto / FreeFont /
//! macOS Supplemental) or fonts from an explicit `--font-dir`, caches parsed
//! metrics and pre-compressed `/FontFile2` streams per process, and falls back
//! gracefully to standard PDF Type1 WinAnsi fonts in minimal containers with no
//! installed TTF files.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use flate2::write::ZlibEncoder;
use flate2::Compression;
use ttf_parser::{Face, GlyphId};

use crate::fonts::{self, Family, FontKey, LineMetrics};
use crate::metrics_data::VMetrics;

/// Identifies a font resource inside a PDF document: either one of the 12
/// primary `(Family, bold, italic)` faces or an auxiliary Unicode fallback face
/// (e.g. DejaVu Sans for symbols missing from Liberation such as `✓`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PdfFontRef {
    Primary(FontKey),
    Fallback { bold: bool },
}

/// A parsed, immutable TrueType face ready for measurement and PDF embedding.
#[derive(Debug)]
pub struct TtfFont {
    pub postscript_name: String,
    pub units_per_em: u16,
    pub ascent_1000: i32,
    pub descent_1000: i32,
    pub cap_height_1000: i32,
    pub bbox_1000: [i32; 4],
    pub italic_angle: f64,
    pub stem_v: i32,
    pub flags: u32,
    pub vmetrics: VMetrics,
    pub raw_len: usize,
    pub compressed_bytes: Vec<u8>,
    /// Sorted `(unicode_scalar, glyph_id)` table for fast binary-search lookup.
    cmap: Vec<(u32, u16)>,
    /// Exact advance widths in 1/1000 em indexed by GID.
    widths_exact: Vec<f64>,
    /// Rounded integer advance widths in 1/1000 em indexed by GID (for PDF `/W`).
    widths_pdf: Vec<u16>,
}

impl TtfFont {
    /// Parse a TrueType font from raw bytes and pre-compress its `/FontFile2`
    /// stream with deterministic zlib compression.
    pub fn from_bytes(bytes: &[u8], fallback_name: &str) -> Option<Self> {
        let face = Face::parse(bytes, 0).ok()?;
        let upem = face.units_per_em();
        if upem == 0 {
            return None;
        }
        let scale = 1000.0 / f64::from(upem);

        // Extract PostScript name (name ID 6), sanitizing to a valid PDF Name.
        let raw_ps = face
            .names()
            .into_iter()
            .find(|n| n.name_id == ttf_parser::name_id::POST_SCRIPT_NAME && n.is_unicode())
            .and_then(|n| n.to_string())
            .unwrap_or_else(|| fallback_name.to_string());
        let postscript_name = sanitize_pdf_name(&raw_ps, fallback_name);

        let asc_raw = f64::from(face.ascender());
        let desc_raw = f64::from(face.descender());
        let gap_raw = f64::from(face.line_gap());
        let ascent_1000 = (asc_raw * scale).round() as i32;
        let descent_1000 = (desc_raw * scale).round() as i32;
        let cap_height_1000 = face
            .capital_height()
            .map(|c| (f64::from(c) * scale).round() as i32)
            .unwrap_or((ascent_1000 as f64 * 0.72).round() as i32);

        let bb = face.global_bounding_box();
        let bbox_1000 = [
            (f64::from(bb.x_min) * scale).round() as i32,
            (f64::from(bb.y_min) * scale).round() as i32,
            (f64::from(bb.x_max) * scale).round() as i32,
            (f64::from(bb.y_max) * scale).round() as i32,
        ];

        let italic_angle = f64::from(face.italic_angle());
        let is_bold = face.is_bold();
        let is_italic = face.is_italic() || italic_angle.abs() > 0.1;
        let is_mono = face.is_monospaced();
        let stem_v = if is_bold { 140 } else { 80 };
        let mut flags = 32u32; // Nonsymbolic
        if is_mono {
            flags |= 1;
        }
        if is_italic {
            flags |= 64;
        }

        let vmetrics = VMetrics {
            ascent: asc_raw * scale,
            descent: (-desc_raw) * scale,
            line_gap: gap_raw * scale,
        };

        // Build complete Unicode -> GID map from all Unicode cmap subtables.
        let mut cmap_map: BTreeMap<u32, u16> = BTreeMap::new();
        if let Some(cmap_table) = face.tables().cmap {
            for subtable in cmap_table.subtables {
                if !subtable.is_unicode() {
                    continue;
                }
                subtable.codepoints(|cp| {
                    if let Some(gid) = subtable.glyph_index(cp) {
                        if gid.0 != 0 {
                            cmap_map.entry(cp).or_insert(gid.0);
                        }
                    }
                });
            }
        }
        let cmap: Vec<(u32, u16)> = cmap_map.into_iter().collect();

        // Collect per-glyph advance widths.
        let num_glyphs = usize::from(face.number_of_glyphs());
        let mut widths_exact = Vec::with_capacity(num_glyphs);
        let mut widths_pdf = Vec::with_capacity(num_glyphs);
        for g in 0..num_glyphs {
            let gid = GlyphId(g as u16);
            let adv = f64::from(face.glyph_hor_advance(gid).unwrap_or(0)) * scale;
            widths_exact.push(adv);
            widths_pdf.push(adv.round().clamp(0.0, f64::from(u16::MAX)) as u16);
        }

        // Pre-compress raw TTF stream deterministically with zlib.
        let compressed_bytes = zlib_compress(bytes)?;

        Some(Self {
            postscript_name,
            units_per_em: upem,
            ascent_1000,
            descent_1000,
            cap_height_1000,
            bbox_1000,
            italic_angle,
            stem_v,
            flags,
            vmetrics,
            raw_len: bytes.len(),
            compressed_bytes,
            cmap,
            widths_exact,
            widths_pdf,
        })
    }

    /// Look up the TrueType Glyph ID for a Unicode character.
    pub fn glyph_id(&self, c: char) -> Option<u16> {
        let mapped = match c {
            '\t' | '\n' | '\r' => ' ',
            '\u{202F}' | '\u{00A0}' => {
                if let Some(g) = self.lookup_cp(c as u32) {
                    return Some(g);
                }
                ' '
            }
            _ => c,
        };
        self.lookup_cp(mapped as u32)
    }

    fn lookup_cp(&self, cp: u32) -> Option<u16> {
        self.cmap
            .binary_search_by_key(&cp, |&(k, _)| k)
            .ok()
            .and_then(|idx| self.cmap.get(idx).map(|&(_, gid)| gid))
    }

    /// Exact advance width in 1/1000 em for a glyph ID.
    pub fn width_exact(&self, gid: u16) -> f64 {
        self.widths_exact
            .get(usize::from(gid))
            .copied()
            .unwrap_or(0.0)
    }

    /// Rounded PDF advance width in 1/1000 em for `/W`.
    pub fn width_pdf(&self, gid: u16) -> u16 {
        self.widths_pdf
            .get(usize::from(gid))
            .copied()
            .unwrap_or(500)
    }

    /// Blink-compatible rounded line metrics at `size_pt`.
    pub fn line_metrics(&self, size_pt: f64) -> LineMetrics {
        let px = size_pt / 0.75;
        let asc = (self.vmetrics.ascent * px / 1000.0).round();
        let desc = (self.vmetrics.descent * px / 1000.0).round();
        let gap = (self.vmetrics.line_gap * px / 1000.0).round();
        LineMetrics {
            ascent: asc * 0.75,
            descent: desc * 0.75,
            normal_line_height: (asc + desc + gap) * 0.75,
        }
    }
}

/// Deterministic zlib compression (pure Rust `flate2` + `miniz_oxide`).
pub fn zlib_compress(data: &[u8]) -> Option<Vec<u8>> {
    let mut enc = ZlibEncoder::new(Vec::with_capacity(data.len() / 2), Compression::fast());
    enc.write_all(data).ok()?;
    enc.finish().ok()
}

fn sanitize_pdf_name(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '.'))
        .collect();
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned
    }
}

/// A shaped text segment referencing a single PDF font resource.
#[derive(Debug, Clone)]
pub enum ShapedPayload {
    /// TrueType `/Identity-H` 16-bit glyph IDs with their source Unicode chars.
    Glyphs(Vec<(u16, char)>),
    /// Standard Type1 `/WinAnsiEncoding` bytes (fallback when no TTF is available).
    WinAnsi(Vec<u8>),
}

#[derive(Debug, Clone)]
pub struct ShapedRun {
    pub font_ref: PdfFontRef,
    pub payload: ShapedPayload,
    pub advance_pt: f64,
}

/// Lazily loaded TrueType face: path discovery happens once (~0.1 ms), while
/// disk read, `ttf-parser` indexing, and zlib compression happen only for faces
/// actually referenced by a document.
#[derive(Debug)]
struct LazyTtf {
    path: Option<PathBuf>,
    fallback_name: &'static str,
    loaded: OnceLock<Option<Arc<TtfFont>>>,
}

impl LazyTtf {
    fn empty(fallback_name: &'static str) -> Self {
        Self {
            path: None,
            fallback_name,
            loaded: OnceLock::new(),
        }
    }

    fn from_path(path: PathBuf, fallback_name: &'static str) -> Self {
        Self {
            path: Some(path),
            fallback_name,
            loaded: OnceLock::new(),
        }
    }

    fn from_loaded(font: Arc<TtfFont>, fallback_name: &'static str) -> Self {
        let lock = OnceLock::new();
        let _ = lock.set(Some(font));
        Self {
            path: None,
            fallback_name,
            loaded: lock,
        }
    }

    fn get(&self) -> Option<&TtfFont> {
        let opt = self.loaded.get_or_init(|| {
            let path = self.path.as_ref()?;
            let bytes = fs::read(path).ok()?;
            TtfFont::from_bytes(&bytes, self.fallback_name).map(Arc::new)
        });
        opt.as_deref()
    }
}

/// Loaded TrueType font registry for a render pass.
#[derive(Debug)]
pub struct FontRegistry {
    faces: [LazyTtf; 12],
    fallback_regular: LazyTtf,
    fallback_bold: LazyTtf,
}

impl Default for FontRegistry {
    fn default() -> Self {
        let keys = FontKey::all();
        let faces = std::array::from_fn(|i| {
            let name = keys.get(i).map_or("Helvetica", |k| k.base_font());
            LazyTtf::empty(name)
        });
        Self {
            faces,
            fallback_regular: LazyTtf::empty("UnicodeFallback"),
            fallback_bold: LazyTtf::empty("UnicodeFallback-Bold"),
        }
    }
}

impl FontRegistry {
    /// Empty registry that forces standard Type1 WinAnsi font fallback.
    pub fn empty() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Process-wide cached registry loaded from standard Linux/macOS font dirs.
    pub fn system_default() -> Arc<Self> {
        static SYSTEM: OnceLock<Arc<FontRegistry>> = OnceLock::new();
        Arc::clone(SYSTEM.get_or_init(|| Arc::new(Self::discover(None))))
    }

    /// Registry searching `font_dir` first, then standard system font dirs.
    pub fn for_font_dir(font_dir: Option<&Path>) -> Arc<Self> {
        let Some(dir) = font_dir else {
            return Self::system_default();
        };
        static CACHE: OnceLock<Mutex<BTreeMap<PathBuf, Arc<FontRegistry>>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| Mutex::new(BTreeMap::new()));
        if let Ok(guard) = cache.lock() {
            if let Some(reg) = guard.get(dir) {
                return Arc::clone(reg);
            }
        }
        let built = Arc::new(Self::discover(Some(dir)));
        if let Ok(mut guard) = cache.lock() {
            guard.insert(dir.to_path_buf(), Arc::clone(&built));
        }
        built
    }

    /// Construct a registry from a single in-memory TTF buffer (useful for tests).
    pub fn from_single_ttf(bytes: &[u8]) -> Option<Arc<Self>> {
        let font = Arc::new(TtfFont::from_bytes(bytes, "EmbeddedFont")?);
        let keys = FontKey::all();
        let faces = std::array::from_fn(|i| {
            let name = keys.get(i).map_or("EmbeddedFont", |k| k.base_font());
            LazyTtf::from_loaded(Arc::clone(&font), name)
        });
        Some(Arc::new(Self {
            faces,
            fallback_regular: LazyTtf::from_loaded(Arc::clone(&font), "EmbeddedFont"),
            fallback_bold: LazyTtf::from_loaded(font, "EmbeddedFont"),
        }))
    }

    fn discover(custom_dir: Option<&Path>) -> Self {
        let mut search_dirs: Vec<PathBuf> = Vec::new();
        if let Some(d) = custom_dir {
            search_dirs.push(d.to_path_buf());
        }
        for d in SYSTEM_FONT_DIRS {
            let p = PathBuf::from(d);
            if p.is_dir() {
                search_dirs.push(p);
            }
        }

        let mut face_paths: [Option<PathBuf>; 12] = std::array::from_fn(|_| None);

        // 1. Resolve explicit candidate filenames for all 12 slots (custom_dir first,
        //    then preferred candidate names across system dirs).
        for key in FontKey::all() {
            let candidates = candidate_filenames(key);
            let mut found = None;
            if let Some(cdir) = custom_dir {
                for name in candidates {
                    let p = cdir.join(name);
                    if p.is_file() {
                        found = Some(p);
                        break;
                    }
                }
            }
            if found.is_none() {
                'outer: for name in candidates {
                    for dir in &search_dirs {
                        let p = dir.join(name);
                        if p.is_file() {
                            found = Some(p);
                            break 'outer;
                        }
                    }
                }
            }
            if let Some(slot) = face_paths.get_mut(key.index()) {
                *slot = found;
            }
        }

        // 2. If custom_dir was provided and any slot is still empty, scan custom_dir
        //    deterministically for any `.ttf` files by internal font metadata.
        if let Some(cdir) = custom_dir {
            if cdir.is_dir() {
                let mut ttf_paths: Vec<PathBuf> = fs::read_dir(cdir)
                    .ok()
                    .into_iter()
                    .flatten()
                    .filter_map(|e| e.ok().map(|x| x.path()))
                    .filter(|p| {
                        p.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("ttf"))
                    })
                    .collect();
                ttf_paths.sort();
                for p in ttf_paths {
                    let Ok(bytes) = fs::read(&p) else { continue };
                    let Ok(face) = Face::parse(&bytes, 0) else {
                        continue;
                    };
                    let fam = if face.is_monospaced() {
                        Family::Mono
                    } else {
                        Family::Sans
                    };
                    let key = FontKey {
                        family: fam,
                        bold: face.is_bold(),
                        italic: face.is_italic(),
                    };
                    if let Some(slot) = face_paths.get_mut(key.index()) {
                        if slot.is_none() {
                            *slot = Some(p);
                        }
                    }
                }
            }
        }

        // 3. Within each family, fill missing bold/italic variants from regular if present.
        for fam in [Family::Sans, Family::Serif, Family::Mono] {
            let reg_key = FontKey {
                family: fam,
                bold: false,
                italic: false,
            };
            let regular = face_paths.get(reg_key.index()).and_then(Clone::clone);
            if let Some(base) = regular {
                for (bold, italic) in [(true, false), (false, true), (true, true)] {
                    let k = FontKey {
                        family: fam,
                        bold,
                        italic,
                    };
                    if let Some(slot) = face_paths.get_mut(k.index()) {
                        if slot.is_none() {
                            *slot = Some(base.clone());
                        }
                    }
                }
            }
        }

        // 4. Locate broad-coverage Unicode fallback fonts (preferring DejaVu Sans
        //    which includes checkmarks ✓, math symbols, Cyrillic, Greek, etc.).
        let find_fb = |candidates: &[&str]| -> Option<PathBuf> {
            for name in candidates {
                for dir in &search_dirs {
                    let p = dir.join(name);
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
            None
        };
        let fb_reg_path = find_fb(&[
            "DejaVuSans.ttf",
            "FreeSans.ttf",
            "NotoSans-Regular.ttf",
            "LiberationSans-Regular.ttf",
        ]);
        let fb_bold_path = find_fb(&[
            "DejaVuSans-Bold.ttf",
            "FreeSansBold.ttf",
            "NotoSans-Bold.ttf",
            "LiberationSans-Bold.ttf",
        ])
        .or_else(|| fb_reg_path.clone());

        let keys = FontKey::all();
        let faces = std::array::from_fn(|i| {
            let name = keys.get(i).map_or("Helvetica", |k| k.base_font());
            match face_paths.get(i).and_then(Clone::clone) {
                Some(p) => LazyTtf::from_path(p, name),
                None => LazyTtf::empty(name),
            }
        });
        let fallback_regular = match fb_reg_path {
            Some(p) => LazyTtf::from_path(p, "UnicodeFallback"),
            None => LazyTtf::empty("UnicodeFallback"),
        };
        let fallback_bold = match fb_bold_path {
            Some(p) => LazyTtf::from_path(p, "UnicodeFallback-Bold"),
            None => LazyTtf::empty("UnicodeFallback-Bold"),
        };

        Self {
            faces,
            fallback_regular,
            fallback_bold,
        }
    }

    /// Look up the embedded `TtfFont` for a `PdfFontRef`, loading lazily on first access.
    pub fn get(&self, font_ref: PdfFontRef) -> Option<&TtfFont> {
        match font_ref {
            PdfFontRef::Primary(key) => self.faces.get(key.index()).and_then(LazyTtf::get),
            PdfFontRef::Fallback { bold: true } => self
                .fallback_bold
                .get()
                .or_else(|| self.fallback_regular.get()),
            PdfFontRef::Fallback { bold: false } => self.fallback_regular.get(),
        }
    }

    /// True if at least the default sans face is backed by a real TTF font.
    pub fn has_ttf(&self, key: FontKey) -> bool {
        self.get(PdfFontRef::Primary(key)).is_some()
    }

    /// Measure a Unicode string at `size_pt`, using exact TTF metrics when
    /// available (including Unicode fallback glyphs) and WinAnsi metrics otherwise.
    pub fn text_width(&self, key: FontKey, text: &str, size_pt: f64) -> f64 {
        let Some(primary) = self.get(PdfFontRef::Primary(key)) else {
            return key.text_width(text, size_pt);
        };
        let mut fallback: Option<Option<&TtfFont>> = None;
        let mut units = 0.0f64;
        for ch in text.chars() {
            if let Some(gid) = primary.glyph_id(ch) {
                units += primary.width_exact(gid);
            } else {
                let fb = *fallback
                    .get_or_insert_with(|| self.get(PdfFontRef::Fallback { bold: key.bold }));
                if let Some(fb) = fb {
                    if let Some(gid) = fb.glyph_id(ch) {
                        units += fb.width_exact(gid);
                    } else {
                        units += primary.width_exact(0);
                    }
                } else {
                    units += primary.width_exact(0);
                }
            }
        }
        units * size_pt / 1000.0
    }

    /// Measure a single ASCII/space character at `size_pt`.
    pub fn char_width(&self, key: FontKey, ch: char, size_pt: f64) -> f64 {
        let Some(primary) = self.get(PdfFontRef::Primary(key)) else {
            return key.byte_width(fonts::encode_char(ch), size_pt);
        };
        if let Some(gid) = primary.glyph_id(ch) {
            return primary.width_exact(gid) * size_pt / 1000.0;
        }
        if let Some(fb) = self.get(PdfFontRef::Fallback { bold: key.bold }) {
            if let Some(gid) = fb.glyph_id(ch) {
                return fb.width_exact(gid) * size_pt / 1000.0;
            }
        }
        primary.width_exact(0) * size_pt / 1000.0
    }

    /// Line metrics matching Blink/Chromium for `key` at `size_pt`.
    pub fn line_metrics(&self, key: FontKey, size_pt: f64) -> LineMetrics {
        if let Some(primary) = self.get(PdfFontRef::Primary(key)) {
            primary.line_metrics(size_pt)
        } else {
            key.line_metrics(size_pt)
        }
    }

    /// Shape a text string into one or more contiguous runs, splitting onto the
    /// Unicode fallback face only for characters missing from the primary TTF.
    pub fn shape_runs(&self, key: FontKey, text: &str, size_pt: f64) -> Vec<ShapedRun> {
        let primary_ref = PdfFontRef::Primary(key);
        let Some(primary) = self.get(primary_ref) else {
            let bytes = fonts::encode(text);
            let adv = key.text_width(text, size_pt);
            return vec![ShapedRun {
                font_ref: primary_ref,
                payload: ShapedPayload::WinAnsi(bytes),
                advance_pt: adv,
            }];
        };

        let fb_ref = PdfFontRef::Fallback { bold: key.bold };
        let mut fallback: Option<Option<&TtfFont>> = None;
        let mut runs: Vec<ShapedRun> = Vec::new();
        let mut cur_ref = primary_ref;
        let mut cur_gids: Vec<(u16, char)> = Vec::new();
        let mut cur_units = 0.0f64;

        for ch in text.chars() {
            let (target_ref, gid, width_u) = if let Some(g) = primary.glyph_id(ch) {
                (primary_ref, g, primary.width_exact(g))
            } else {
                let fb = *fallback.get_or_insert_with(|| self.get(fb_ref));
                if let Some(fb) = fb {
                    if let Some(g) = fb.glyph_id(ch) {
                        (fb_ref, g, fb.width_exact(g))
                    } else {
                        (primary_ref, 0, primary.width_exact(0))
                    }
                } else {
                    (primary_ref, 0, primary.width_exact(0))
                }
            };

            if !cur_gids.is_empty() && target_ref != cur_ref {
                runs.push(ShapedRun {
                    font_ref: cur_ref,
                    payload: ShapedPayload::Glyphs(std::mem::take(&mut cur_gids)),
                    advance_pt: cur_units * size_pt / 1000.0,
                });
                cur_units = 0.0;
            }
            cur_ref = target_ref;
            cur_gids.push((gid, ch));
            cur_units += width_u;
        }

        if !cur_gids.is_empty() {
            runs.push(ShapedRun {
                font_ref: cur_ref,
                payload: ShapedPayload::Glyphs(cur_gids),
                advance_pt: cur_units * size_pt / 1000.0,
            });
        }

        runs
    }
}

const SYSTEM_FONT_DIRS: &[&str] = &[
    "/usr/share/fonts/truetype/liberation",
    "/usr/share/fonts/truetype/liberation2",
    "/usr/share/fonts/liberation",
    "/usr/share/fonts/liberation-sans",
    "/usr/share/fonts/liberation-serif",
    "/usr/share/fonts/liberation-mono",
    "/usr/share/fonts/truetype/dejavu",
    "/usr/share/fonts/dejavu",
    "/usr/share/fonts/truetype/noto",
    "/usr/share/fonts/noto",
    "/usr/share/fonts/truetype/freefont",
    "/usr/local/share/fonts",
    "/System/Library/Fonts/Supplemental",
    "/System/Library/Fonts",
    "/Library/Fonts",
];

fn candidate_filenames(key: FontKey) -> &'static [&'static str] {
    match (key.family, key.bold, key.italic) {
        (Family::Sans, false, false) => &[
            "LiberationSans-Regular.ttf",
            "DejaVuSans.ttf",
            "NotoSans-Regular.ttf",
            "FreeSans.ttf",
            "Arial.ttf",
        ],
        (Family::Sans, true, false) => &[
            "LiberationSans-Bold.ttf",
            "DejaVuSans-Bold.ttf",
            "NotoSans-Bold.ttf",
            "FreeSansBold.ttf",
            "Arial Bold.ttf",
        ],
        (Family::Sans, false, true) => &[
            "LiberationSans-Italic.ttf",
            "DejaVuSans-Oblique.ttf",
            "NotoSans-Italic.ttf",
            "FreeSansOblique.ttf",
            "Arial Italic.ttf",
        ],
        (Family::Sans, true, true) => &[
            "LiberationSans-BoldItalic.ttf",
            "DejaVuSans-BoldOblique.ttf",
            "NotoSans-BoldItalic.ttf",
            "FreeSansBoldOblique.ttf",
            "Arial Bold Italic.ttf",
        ],
        (Family::Serif, false, false) => &[
            "LiberationSerif-Regular.ttf",
            "DejaVuSerif.ttf",
            "NotoSerif-Regular.ttf",
            "FreeSerif.ttf",
            "Times New Roman.ttf",
        ],
        (Family::Serif, true, false) => &[
            "LiberationSerif-Bold.ttf",
            "DejaVuSerif-Bold.ttf",
            "NotoSerif-Bold.ttf",
            "FreeSerifBold.ttf",
            "Times New Roman Bold.ttf",
        ],
        (Family::Serif, false, true) => &[
            "LiberationSerif-Italic.ttf",
            "DejaVuSerif-Italic.ttf",
            "NotoSerif-Italic.ttf",
            "FreeSerifItalic.ttf",
            "Times New Roman Italic.ttf",
        ],
        (Family::Serif, true, true) => &[
            "LiberationSerif-BoldItalic.ttf",
            "DejaVuSerif-BoldItalic.ttf",
            "NotoSerif-BoldItalic.ttf",
            "FreeSerifBoldItalic.ttf",
            "Times New Roman Bold Italic.ttf",
        ],
        (Family::Mono, false, false) => &[
            "LiberationMono-Regular.ttf",
            "DejaVuSansMono.ttf",
            "NotoSansMono-Regular.ttf",
            "FreeMono.ttf",
            "Courier New.ttf",
        ],
        (Family::Mono, true, false) => &[
            "LiberationMono-Bold.ttf",
            "DejaVuSansMono-Bold.ttf",
            "NotoSansMono-Bold.ttf",
            "FreeMonoBold.ttf",
            "Courier New Bold.ttf",
        ],
        (Family::Mono, false, true) => &[
            "LiberationMono-Italic.ttf",
            "DejaVuSansMono-Oblique.ttf",
            "NotoSansMono-Regular.ttf",
            "FreeMonoOblique.ttf",
            "Courier New Italic.ttf",
        ],
        (Family::Mono, true, true) => &[
            "LiberationMono-BoldItalic.ttf",
            "DejaVuSansMono-BoldOblique.ttf",
            "NotoSansMono-Bold.ttf",
            "FreeMonoBoldOblique.ttf",
            "Courier New Bold Italic.ttf",
        ],
    }
}

/// Build the compact PDF `/W [ ... ]` widths array for the glyphs actually used
/// in a document (always including GID 0).
pub fn build_cid_widths_array(font: &TtfFont, used_gids: &BTreeMap<u16, char>) -> String {
    let mut gids: Vec<u16> = Vec::with_capacity(used_gids.len() + 1);
    gids.push(0);
    for &gid in used_gids.keys() {
        if gid != 0 {
            gids.push(gid);
        }
    }
    let mut out = String::with_capacity(gids.len() * 8);
    let mut i = 0usize;
    while i < gids.len() {
        let start = gids.get(i).copied().unwrap_or(0);
        let mut end = i;
        while end + 1 < gids.len()
            && gids.get(end + 1).copied().unwrap_or(0) == gids.get(end).copied().unwrap_or(0) + 1
        {
            end += 1;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        let _ = write!(out, "{start} [");
        for k in i..=end {
            if k > i {
                out.push(' ');
            }
            let g = gids.get(k).copied().unwrap_or(0);
            let _ = write!(out, "{}", font.width_pdf(g));
        }
        out.push(']');
        i = end + 1;
    }
    out
}

/// Build a standard Adobe-Identity-UCS `/ToUnicode` CMap stream mapping every
/// emitted 16-bit GID back to its exact UTF-16BE Unicode scalar(s).
pub fn build_tounicode_cmap(used_gids: &BTreeMap<u16, char>) -> String {
    let mut out = String::with_capacity(512 + used_gids.len() * 18);
    out.push_str("/CIDInit /ProcSet findresource begin\n");
    out.push_str("12 dict begin\n");
    out.push_str("begincmap\n");
    out.push_str("/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n");
    out.push_str("/CMapName /Adobe-Identity-UCS def\n");
    out.push_str("/CMapType 2 def\n");
    out.push_str("1 begincodespacerange\n");
    out.push_str("<0000> <FFFF>\n");
    out.push_str("endcodespacerange\n");

    let entries: Vec<(u16, char)> = used_gids.iter().map(|(&g, &c)| (g, c)).collect();
    // PDF spec limits each beginbfchar section to at most 100 entries.
    for chunk in entries.chunks(100) {
        let _ = writeln!(out, "{} beginbfchar", chunk.len());
        for &(gid, ch) in chunk {
            let mut buf = [0u16; 2];
            let units = ch.encode_utf16(&mut buf);
            let _ = write!(out, "<{gid:04X}> <");
            for u in units {
                let _ = write!(out, "{u:04X}");
            }
            out.push_str(">\n");
        }
        out.push_str("endbfchar\n");
    }

    out.push_str("endcmap\n");
    out.push_str("CMapName currentdict /CMap defineresource pop\n");
    out.push_str("end\n");
    out.push_str("end\n");
    out
}

/// Format a slice of `(gid, char)` pairs as a PDF hex string `<002B0048...>`.
pub fn encode_gids_hex(gids: &[(u16, char)]) -> String {
    let mut out = String::with_capacity(gids.len() * 4 + 2);
    out.push('<');
    for &(gid, _) in gids {
        let _ = write!(out, "{gid:04X}");
    }
    out.push('>');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_fonts_load_and_shape_unicode_including_checkmark() {
        let reg = FontRegistry::system_default();
        let key = FontKey {
            family: Family::Sans,
            bold: false,
            italic: false,
        };
        if reg.has_ttf(key) {
            let sample = "Éclair €120 — «qualité» Łódź Ω ✓";
            let runs = reg.shape_runs(key, sample, 12.0);
            assert!(!runs.is_empty());
            let total_adv: f64 = runs.iter().map(|r| r.advance_pt).sum();
            let direct = reg.text_width(key, sample, 12.0);
            assert!((total_adv - direct).abs() < 1e-6);
            // Every character should resolve to a non-zero GID via primary or fallback.
            for run in &runs {
                if let ShapedPayload::Glyphs(gids) = &run.payload {
                    for &(gid, ch) in gids {
                        assert!(gid != 0, "char '{ch}' mapped to .notdef");
                    }
                }
            }
        }
    }

    #[test]
    fn tounicode_cmap_handles_bmp_and_surrogates() {
        let mut map = BTreeMap::new();
        map.insert(42, '€');
        map.insert(99, '✓');
        map.insert(120, '😀');
        let cmap = build_tounicode_cmap(&map);
        assert!(cmap.contains("<002A> <20AC>"));
        assert!(cmap.contains("<0063> <2713>"));
        assert!(cmap.contains("<0078> <D83DDE00>"));
    }

    #[test]
    fn empty_registry_falls_back_to_winansi() {
        let reg = FontRegistry::empty();
        let key = FontKey {
            family: Family::Sans,
            bold: false,
            italic: false,
        };
        assert!(!reg.has_ttf(key));
        let runs = reg.shape_runs(key, "Facture €", 10.0);
        assert_eq!(runs.len(), 1);
        assert!(matches!(runs[0].payload, ShapedPayload::WinAnsi(_)));
    }

    #[test]
    fn malformed_ttf_bytes_never_panic() {
        assert!(TtfFont::from_bytes(b"", "Empty").is_none());
        assert!(TtfFont::from_bytes(b"not a font at all", "Bad").is_none());
    }
}
