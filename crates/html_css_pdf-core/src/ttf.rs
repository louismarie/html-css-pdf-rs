//! Pure-Rust TrueType font loader, Unicode glyph mapper, and PDF `/Type0`
//! (`/CIDFontType2` + `/Identity-H` + `/ToUnicode` CMap) serializer.
//!
//! Discovers system TrueType fonts (Liberation / DejaVu / Noto / FreeFont /
//! macOS Supplemental) or fonts from an explicit `--font-dir`, caches parsed
//! metrics and pre-compressed `/FontFile2` streams per process, and falls back
//! gracefully to standard PDF Type1 WinAnsi fonts in minimal containers with no
//! installed TTF files.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use flate2::write::ZlibEncoder;
use flate2::Compression;
use subsetter::GlyphRemapper;
use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};
use ttf_parser::opentype_layout::{ClassDefinition, Coverage};
use ttf_parser::{Face, GlyphId, Tag};

use crate::fonts::{self, Family, FontKey, FontStack, LineMetrics};
use crate::metrics_data::VMetrics;

/// Identifies a font resource inside a PDF document: either one of the 12
/// primary `(Family, bold, italic)` faces or an auxiliary Unicode fallback face
/// (e.g. DejaVu Sans for symbols missing from Liberation such as `✓`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PdfFontRef {
    Primary(FontKey),
    Fallback { bold: bool },
}

/// Compact class-based OpenType GPOS PairPos Format 2 subtable.
#[derive(Debug)]
struct GposClassKern {
    /// Sorted inclusive `(start_gid, end_gid)` coverage ranges for the first glyph.
    coverage_ranges: Vec<(u16, u16)>,
    /// Sorted `(start_gid, end_gid, class)` ranges for glyph 1.
    class1_ranges: Vec<(u16, u16, u16)>,
    /// Sorted `(start_gid, end_gid, class)` ranges for glyph 2.
    class2_ranges: Vec<(u16, u16, u16)>,
    /// Sorted `((class1, class2), kern_1000)` non-zero adjustments.
    matrix: Vec<((u16, u16), f64)>,
}

impl GposClassKern {
    fn is_covered(&self, gid: u16) -> bool {
        let idx = self
            .coverage_ranges
            .partition_point(|&(start, _)| start <= gid);
        if idx == 0 {
            return false;
        }
        self.coverage_ranges
            .get(idx - 1)
            .is_some_and(|&(start, end)| gid >= start && gid <= end)
    }

    fn lookup_class(ranges: &[(u16, u16, u16)], gid: u16) -> u16 {
        let idx = ranges.partition_point(|&(start, _, _)| start <= gid);
        if idx == 0 {
            return 0;
        }
        ranges
            .get(idx - 1)
            .filter(|&&(start, end, _)| gid >= start && gid <= end)
            .map_or(0, |&(_, _, cls)| cls)
    }

    fn kern_1000(&self, left: u16, right: u16) -> Option<f64> {
        if !self.is_covered(left) {
            return None;
        }
        let c1 = Self::lookup_class(&self.class1_ranges, left);
        let c2 = Self::lookup_class(&self.class2_ranges, right);
        self.matrix
            .binary_search_by_key(&(c1, c2), |&(k, _)| k)
            .ok()
            .and_then(|idx| self.matrix.get(idx).map(|&(_, v)| v))
    }
}

fn extract_coverage_ranges(cov: Coverage<'_>) -> Vec<(u16, u16)> {
    let mut raw: Vec<(u16, u16)> = Vec::new();
    match cov {
        Coverage::Format1 { glyphs } => {
            for g in glyphs {
                if let Some(last) = raw.last_mut() {
                    if g.0 <= last.1.saturating_add(1) {
                        last.1 = last.1.max(g.0);
                        continue;
                    }
                }
                raw.push((g.0, g.0));
            }
        }
        Coverage::Format2 { records } => {
            for r in records {
                raw.push((r.start.0, r.end.0));
            }
        }
    }
    raw.sort_unstable();
    raw
}

fn extract_class_ranges(cd: ClassDefinition<'_>) -> (Vec<(u16, u16, u16)>, u16) {
    let mut out: Vec<(u16, u16, u16)> = Vec::new();
    let mut max_cls = 0u16;
    match cd {
        ClassDefinition::Format1 { start, classes } => {
            for (i, cls) in classes.into_iter().enumerate() {
                if cls == 0 {
                    continue;
                }
                let gid = start.0.saturating_add(i as u16);
                max_cls = max_cls.max(cls);
                if let Some(last) = out.last_mut() {
                    if last.2 == cls && gid == last.1.saturating_add(1) {
                        last.1 = gid;
                        continue;
                    }
                }
                out.push((gid, gid, cls));
            }
        }
        ClassDefinition::Format2 { records } => {
            for r in records {
                if r.value == 0 {
                    continue;
                }
                max_cls = max_cls.max(r.value);
                out.push((r.start.0, r.end.0, r.value));
            }
        }
        ClassDefinition::Empty => {}
    }
    out.sort_unstable_by_key(|&(s, _, _)| s);
    (out, max_cls)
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
    /// Raw TrueType font bytes kept in memory for fast per-document glyph subsetting.
    pub raw_bytes: Arc<Vec<u8>>,
    /// Sorted `(unicode_scalar, glyph_id)` table for fast binary-search lookup.
    cmap: Vec<(u32, u16)>,
    /// Exact advance widths in 1/1000 em indexed by GID.
    widths_exact: Vec<f64>,
    /// Rounded integer advance widths in 1/1000 em indexed by GID (for PDF `/W`).
    widths_pdf: Vec<u16>,
    /// Sorted `((left_gid, right_gid), kern_1000)` horizontal pair kerning in 1/1000 em.
    kerning: Vec<((u16, u16), f64)>,
    /// OpenType GPOS class-based PairPos Format 2 kerning subtables.
    gpos_class_kern: Vec<GposClassKern>,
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

        // Collect horizontal pair kerning: prefer OpenType GPOS `kern` feature
        // (PairPos Format 1 + Format 2), falling back to legacy TrueType `kern` Format 0
        // when no GPOS `kern` subtable is present (matching HarfBuzz/Chromium).
        let mut kern_map: BTreeMap<(u16, u16), i16> = BTreeMap::new();
        let mut gpos_class_kern: Vec<GposClassKern> = Vec::new();
        let mut has_gpos_kern = false;

        if let Some(gpos) = face.tables().gpos {
            let kern_tag = Tag::from_bytes(b"kern");
            let mut lookup_ids: BTreeSet<u16> = BTreeSet::new();
            for feat in gpos.features {
                if feat.tag == kern_tag {
                    for li in feat.lookup_indices {
                        lookup_ids.insert(li);
                    }
                }
            }
            let mapped_gids: Vec<u16> = cmap
                .iter()
                .map(|&(_, g)| g)
                .collect::<BTreeSet<u16>>()
                .into_iter()
                .collect();

            for li in lookup_ids {
                let Some(lookup) = gpos.lookups.get(li) else {
                    continue;
                };
                for sub in lookup.subtables.into_iter::<PositioningSubtable>() {
                    let PositioningSubtable::Pair(pair) = sub else {
                        continue;
                    };
                    has_gpos_kern = true;
                    match pair {
                        PairAdjustment::Format1 { coverage, sets } => {
                            for &first_gid in &mapped_gids {
                                let Some(cov_idx) = coverage.get(GlyphId(first_gid)) else {
                                    continue;
                                };
                                let Some(pset) = sets.get(cov_idx) else {
                                    continue;
                                };
                                for &second_gid in &mapped_gids {
                                    if let Some((v1, _)) = pset.get(GlyphId(second_gid)) {
                                        if v1.x_advance != 0 {
                                            kern_map
                                                .entry((first_gid, second_gid))
                                                .or_insert(v1.x_advance);
                                        }
                                    }
                                }
                            }
                        }
                        PairAdjustment::Format2 {
                            coverage,
                            classes: (c1_def, c2_def),
                            matrix,
                        } => {
                            let coverage_ranges = extract_coverage_ranges(coverage);
                            let (class1_ranges, max_c1) = extract_class_ranges(c1_def);
                            let (class2_ranges, max_c2) = extract_class_ranges(c2_def);
                            let mut mat_entries: Vec<((u16, u16), f64)> = Vec::new();
                            let lim1 = max_c1.min(512);
                            let lim2 = max_c2.min(512);
                            for c1 in 0..=lim1 {
                                for c2 in 0..=lim2 {
                                    if let Some((v1, _)) = matrix.get((c1, c2)) {
                                        if v1.x_advance != 0 {
                                            mat_entries
                                                .push(((c1, c2), f64::from(v1.x_advance) * scale));
                                        }
                                    }
                                }
                            }
                            if !mat_entries.is_empty() {
                                gpos_class_kern.push(GposClassKern {
                                    coverage_ranges,
                                    class1_ranges,
                                    class2_ranges,
                                    matrix: mat_entries,
                                });
                            }
                        }
                    }
                }
            }
        }

        if !has_gpos_kern {
            if let Some(kern_table) = face.tables().kern {
                for sub in kern_table.subtables {
                    if sub.horizontal && !sub.variable && !sub.has_cross_stream {
                        if let ttf_parser::kern::Format::Format0(f0) = sub.format {
                            for pair in f0.pairs {
                                if pair.value != 0 {
                                    kern_map
                                        .entry((pair.left().0, pair.right().0))
                                        .or_insert(pair.value);
                                }
                            }
                        }
                    }
                }
            }
        }
        let kerning: Vec<((u16, u16), f64)> = kern_map
            .into_iter()
            .map(|(k, v)| (k, f64::from(v) * scale))
            .collect();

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
            raw_bytes: Arc::new(bytes.to_vec()),
            cmap,
            widths_exact,
            widths_pdf,
            kerning,
            gpos_class_kern,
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

    /// Horizontal pair kerning adjustment in 1/1000 em (negative = tighter).
    pub fn kern_1000(&self, left: u16, right: u16) -> f64 {
        if let Ok(idx) = self
            .kerning
            .binary_search_by_key(&(left, right), |&(k, _)| k)
        {
            if let Some(&(_, v)) = self.kerning.get(idx) {
                return v;
            }
        }
        for sub in &self.gpos_class_kern {
            if let Some(v) = sub.kern_1000(left, right) {
                return v;
            }
        }
        0.0
    }

    /// Blink-compatible rounded line metrics at `size_pt`.
    pub fn line_metrics(&self, size_pt: f64) -> LineMetrics {
        // Blink quantizes computed font-size in CSS px to 0.01 px (`floor(px * 100) / 100`).
        let px = ((size_pt / 0.75) * 100.0 + 1e-6).floor() / 100.0;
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
/// disk read and `ttf-parser` indexing happen only once per face across all
/// renders sharing a [`FontCache`].
#[derive(Debug, Clone)]
struct LazyTtf {
    path: Option<PathBuf>,
    fallback_name: &'static str,
    loaded: Arc<OnceLock<Option<Arc<TtfFont>>>>,
}

impl LazyTtf {
    fn empty(fallback_name: &'static str) -> Self {
        Self {
            path: None,
            fallback_name,
            loaded: Arc::new(OnceLock::new()),
        }
    }

    fn from_path(path: PathBuf, fallback_name: &'static str) -> Self {
        Self {
            path: Some(path),
            fallback_name,
            loaded: Arc::new(OnceLock::new()),
        }
    }

    fn from_loaded(font: Arc<TtfFont>, fallback_name: &'static str) -> Self {
        let lock = OnceLock::new();
        let _ = lock.set(Some(font));
        Self {
            path: None,
            fallback_name,
            loaded: Arc::new(lock),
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

/// Number of broad-coverage system fallback families indexed by `Family::System(0..8)`.
const NUM_SYSTEM_FAMILIES: usize = 8;

/// Loaded TrueType font registry for a render pass. Cheap to clone: all system
/// face slots share the same parsed `Arc<TtfFont>` instances via [`FontCache`].
#[derive(Debug, Clone)]
pub struct FontRegistry {
    faces: [LazyTtf; 12],
    fallback_regular: LazyTtf,
    fallback_bold: LazyTtf,
    /// Broad-coverage system families (`[regular, bold, italic, bold_italic]`):
    /// 0=DejaVuSans, 1=DejaVuSerif, 2=FreeSans, 3=FreeSerif, 4=FreeMono,
    /// 5=DroidSansFallback, 6=LiberationMono, 7=DejaVuSansMono.
    system_families: [[LazyTtf; 4]; NUM_SYSTEM_FAMILIES],
    /// Per-custom-family `[regular, bold, italic, bold_italic]` faces loaded from `@font-face`.
    custom_families: Vec<[Option<Arc<TtfFont>>; 4]>,
}

impl Default for FontRegistry {
    fn default() -> Self {
        let keys = FontKey::all();
        let faces = std::array::from_fn(|i| {
            let name = keys.get(i).map_or("Helvetica", |k| k.base_font());
            LazyTtf::empty(name)
        });
        let system_families =
            std::array::from_fn(|_| std::array::from_fn(|_| LazyTtf::empty("SystemFallback")));
        Self {
            faces,
            fallback_regular: LazyTtf::empty("UnicodeFallback"),
            fallback_bold: LazyTtf::empty("UnicodeFallback-Bold"),
            system_families,
            custom_families: Vec::new(),
        }
    }
}

/// Thread-safe, reusable in-memory font cache for batch and HTTP server rendering.
///
/// Discovers system TrueType fonts once, parses each referenced `.ttf` face at
/// most once, and caches `@font-face` files by path across renders.
#[derive(Debug)]
pub struct FontCache {
    base: FontRegistry,
    custom_files: Mutex<BTreeMap<crate::resources::ResourceKey, Option<Arc<TtfFont>>>>,
}

impl Default for FontCache {
    fn default() -> Self {
        Self::new()
    }
}

impl FontCache {
    /// Create a fresh font cache discovering standard system TrueType directories.
    pub fn new() -> Self {
        Self {
            base: FontRegistry::discover(None),
            custom_files: Mutex::new(BTreeMap::new()),
        }
    }

    /// Create a font cache searching `font_dir` before standard system directories.
    pub fn with_font_dir(font_dir: &Path) -> Self {
        Self {
            base: FontRegistry::discover(Some(font_dir)),
            custom_files: Mutex::new(BTreeMap::new()),
        }
    }

    /// Process-wide shared default system font cache.
    pub fn system_default() -> Arc<Self> {
        static SYSTEM: OnceLock<Arc<FontCache>> = OnceLock::new();
        Arc::clone(SYSTEM.get_or_init(|| Arc::new(Self::new())))
    }

    /// Process-wide cache for an optional explicit `--font-dir`.
    pub fn for_font_dir(font_dir: Option<&Path>) -> Arc<Self> {
        let Some(dir) = font_dir else {
            return Self::system_default();
        };
        static CACHE: OnceLock<Mutex<BTreeMap<PathBuf, Arc<FontCache>>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| Mutex::new(BTreeMap::new()));
        if let Ok(guard) = cache.lock() {
            if let Some(fc) = guard.get(dir) {
                return Arc::clone(fc);
            }
        }
        let built = Arc::new(Self::with_font_dir(dir));
        if let Ok(mut guard) = cache.lock() {
            guard.insert(dir.to_path_buf(), Arc::clone(&built));
        }
        built
    }

    /// Eagerly parse the most common system faces (Sans/Serif/Mono regular & bold)
    /// so even the very first HTTP/batch render runs without cold disk I/O.
    pub fn preload_common(&self) {
        for fam in [Family::Sans, Family::Serif, Family::Mono] {
            for bold in [false, true] {
                let _ = self.base.get(PdfFontRef::Primary(FontKey {
                    family: fam,
                    bold,
                    italic: false,
                }));
            }
        }
        let _ = self.base.get(PdfFontRef::Fallback { bold: false });
    }

    /// Load and cache a custom TrueType font file (used by `@font-face`).
    ///
    /// Only regular files up to [`crate::resources::MAX_FONT_FILE_BYTES`] are read, so device
    /// nodes such as `/dev/zero` or FIFOs can never hang the render or exhaust memory.
    pub fn load_font_file(&self, path: &Path, fallback_name: &str) -> Option<Arc<TtfFont>> {
        let loader = crate::resources::ResourceLoader::default();
        let src = path.to_string_lossy();
        let (key, bytes) = loader.fetch(&src, crate::resources::MAX_FONT_FILE_BYTES)?;
        self.load_font_bytes(key, &bytes, fallback_name)
    }

    /// Parse and cache a custom TrueType font from already-fetched bytes keyed by `key`
    /// (canonical path or in-memory asset name).
    pub fn load_font_bytes(
        &self,
        key: crate::resources::ResourceKey,
        bytes: &[u8],
        fallback_name: &str,
    ) -> Option<Arc<TtfFont>> {
        if let Ok(guard) = self.custom_files.lock() {
            if let Some(entry) = guard.get(&key) {
                return entry.clone();
            }
        }
        let loaded = TtfFont::from_bytes(bytes, fallback_name).map(Arc::new);
        // In-memory assets are per-request and untrusted: never let them pollute the shared
        // cache (a later request could otherwise reuse another tenant's font by name).
        if matches!(key, crate::resources::ResourceKey::File(_)) {
            if let Ok(mut guard) = self.custom_files.lock() {
                guard.insert(key, loaded.clone());
            }
        }
        loaded
    }

    /// Return a lightweight [`FontRegistry`] handle backed by this cache.
    pub fn registry(&self) -> FontRegistry {
        self.base.clone()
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
        let system_families =
            std::array::from_fn(|_| std::array::from_fn(|_| LazyTtf::empty("SystemFallback")));
        Some(Arc::new(Self {
            faces,
            fallback_regular: LazyTtf::from_loaded(Arc::clone(&font), "EmbeddedFont"),
            fallback_bold: LazyTtf::from_loaded(font, "EmbeddedFont"),
            system_families,
            custom_families: Vec::new(),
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

        // 5. Discover broad-coverage multi-tier system Unicode fallback families
        //    (DejaVu Sans, DejaVu Serif, FreeSans, FreeSerif, FreeMono, Droid Sans Fallback)
        //    for per-glyph multi-font fallback chains with zero `.notdef` tofu boxes.
        const SYS_SPECS: [(&str, [&[&str]; 4]); NUM_SYSTEM_FAMILIES] = [
            (
                "DejaVuSans",
                [
                    &["DejaVuSans.ttf", "NotoSans-Regular.ttf"],
                    &["DejaVuSans-Bold.ttf", "NotoSans-Bold.ttf"],
                    &["DejaVuSans-Oblique.ttf", "DejaVuSans.ttf"],
                    &["DejaVuSans-BoldOblique.ttf", "DejaVuSans-Bold.ttf"],
                ],
            ),
            (
                "DejaVuSerif",
                [
                    &["DejaVuSerif.ttf", "NotoSerif-Regular.ttf"],
                    &["DejaVuSerif-Bold.ttf", "NotoSerif-Bold.ttf"],
                    &["DejaVuSerif-Italic.ttf", "DejaVuSerif.ttf"],
                    &["DejaVuSerif-BoldItalic.ttf", "DejaVuSerif-Bold.ttf"],
                ],
            ),
            (
                "FreeSans",
                [
                    &["FreeSans.ttf"],
                    &["FreeSansBold.ttf"],
                    &["FreeSansOblique.ttf"],
                    &["FreeSansBoldOblique.ttf"],
                ],
            ),
            (
                "FreeSerif",
                [
                    &["FreeSerif.ttf", "STIXTwoText.ttf"],
                    &["FreeSerifBold.ttf"],
                    &["FreeSerifItalic.ttf", "STIXTwoText-Italic.ttf"],
                    &["FreeSerifBoldItalic.ttf"],
                ],
            ),
            (
                "FreeMono",
                [
                    &["FreeMono.ttf"],
                    &["FreeMonoBold.ttf"],
                    &["FreeMonoOblique.ttf"],
                    &["FreeMonoBoldOblique.ttf"],
                ],
            ),
            (
                "DroidSansFallback",
                [
                    &["DroidSansFallbackFull.ttf", "Arial Unicode.ttf"],
                    &["DroidSansFallbackFull.ttf"],
                    &["DroidSansFallbackFull.ttf"],
                    &["DroidSansFallbackFull.ttf"],
                ],
            ),
            (
                "LiberationMono",
                [
                    &["LiberationMono-Regular.ttf"],
                    &["LiberationMono-Bold.ttf"],
                    &["LiberationMono-Italic.ttf"],
                    &["LiberationMono-BoldItalic.ttf"],
                ],
            ),
            (
                "DejaVuSansMono",
                [
                    &["DejaVuSansMono.ttf"],
                    &["DejaVuSansMono-Bold.ttf"],
                    &["DejaVuSansMono-Oblique.ttf"],
                    &["DejaVuSansMono-BoldOblique.ttf"],
                ],
            ),
        ];
        let system_families: [[LazyTtf; 4]; NUM_SYSTEM_FAMILIES] = std::array::from_fn(|fam_idx| {
            let Some(&(ps_name, slot_cands)) = SYS_SPECS.get(fam_idx) else {
                return std::array::from_fn(|_| LazyTtf::empty("SystemFallback"));
            };
            let reg_path = slot_cands.first().and_then(|c| find_fb(c));
            std::array::from_fn(|slot| {
                let p = slot_cands
                    .get(slot)
                    .and_then(|c| find_fb(c))
                    .or_else(|| reg_path.clone());
                match p {
                    Some(path) => LazyTtf::from_path(path, ps_name),
                    None => LazyTtf::empty(ps_name),
                }
            })
        });

        Self {
            faces,
            fallback_regular,
            fallback_bold,
            system_families,
            custom_families: Vec::new(),
        }
    }

    /// Register a loaded `@font-face` TrueType font under custom family ID `id`.
    pub fn register_custom_face(&mut self, id: u16, bold: bool, italic: bool, font: Arc<TtfFont>) {
        let idx = usize::from(id);
        if self.custom_families.len() <= idx {
            self.custom_families
                .resize_with(idx + 1, || [None, None, None, None]);
        }
        let slot = usize::from(bold) + 2 * usize::from(italic);
        if let Some(fam) = self.custom_families.get_mut(idx) {
            if let Some(s) = fam.get_mut(slot) {
                *s = Some(font);
            }
        }
    }

    /// Look up the embedded `TtfFont` for a `PdfFontRef`, loading lazily on first access.
    pub fn get(&self, font_ref: PdfFontRef) -> Option<&TtfFont> {
        match font_ref {
            PdfFontRef::Primary(key) => match key.family {
                Family::Custom(id) => {
                    let fam = self.custom_families.get(usize::from(id))?;
                    let slot = usize::from(key.bold) + 2 * usize::from(key.italic);
                    fam.get(slot)
                        .and_then(Option::as_deref)
                        .or_else(|| fam.first().and_then(Option::as_deref))
                        .or_else(|| fam.iter().find_map(Option::as_deref))
                }
                Family::System(id) => {
                    let fam = self.system_families.get(usize::from(id))?;
                    let slot = usize::from(key.bold) + 2 * usize::from(key.italic);
                    fam.get(slot)
                        .and_then(LazyTtf::get)
                        .or_else(|| fam.first().and_then(LazyTtf::get))
                }
                _ => self.faces.get(key.index()).and_then(LazyTtf::get),
            },
            PdfFontRef::Fallback { bold: true } => self
                .fallback_bold
                .get()
                .or_else(|| self.fallback_regular.get()),
            PdfFontRef::Fallback { bold: false } => self.fallback_regular.get(),
        }
    }

    /// Resolve a single Unicode glyph across the ordered CSS `FontStack` and then
    /// the multi-tier system Unicode fallback chain (DejaVu Sans/Serif, FreeSans/Serif/Mono,
    /// Droid Sans Fallback). Returns the first face providing a non-zero GID.
    fn resolve_glyph_in_stack(
        &self,
        stack: FontStack,
        glyph_ch: char,
    ) -> Option<(PdfFontRef, &TtfFont, u16)> {
        let primary_ref = PdfFontRef::Primary(stack.primary);
        if let Some(tf) = self.get(primary_ref) {
            if let Some(gid) = tf.glyph_id(glyph_ch) {
                return Some((primary_ref, tf, gid));
            }
        }
        // Walk explicit CSS `font-family` fallback entries in declaration order.
        for fam in stack.fallbacks.into_iter().flatten() {
            let fk = FontKey {
                family: fam,
                bold: stack.primary.bold,
                italic: stack.primary.italic,
            };
            let fref = PdfFontRef::Primary(fk);
            if let Some(tf) = self.get(fref) {
                if let Some(gid) = tf.glyph_id(glyph_ch) {
                    return Some((fref, tf, gid));
                }
            }
        }
        // Walk multi-tier system Unicode fallback families matched to generic style.
        let tiers: &[u8] = match stack.primary.family {
            Family::Serif | Family::System(1 | 3) => &[1, 3, 0, 2, 5],
            Family::Mono | Family::System(4 | 6 | 7) => &[7, 4, 0, 2, 3, 5],
            _ => &[0, 2, 3, 5],
        };
        for &tier in tiers {
            let fk = FontKey {
                family: Family::System(tier),
                bold: stack.primary.bold,
                italic: stack.primary.italic,
            };
            let fref = PdfFontRef::Primary(fk);
            if let Some(tf) = self.get(fref) {
                if let Some(gid) = tf.glyph_id(glyph_ch) {
                    return Some((fref, tf, gid));
                }
            }
        }
        // Final fallback for single-TTF test registries.
        let fb_ref = PdfFontRef::Fallback {
            bold: stack.primary.bold,
        };
        if let Some(fb) = self.get(fb_ref) {
            if let Some(gid) = fb.glyph_id(glyph_ch) {
                return Some((fb_ref, fb, gid));
            }
        }
        None
    }

    /// Resolve the first available primary/fallback face for `stack` (used for `.notdef`
    /// fallback width and WinAnsi check).
    fn first_available_face(&self, stack: FontStack) -> Option<(PdfFontRef, &TtfFont)> {
        let primary_ref = PdfFontRef::Primary(stack.primary);
        if let Some(tf) = self.get(primary_ref) {
            return Some((primary_ref, tf));
        }
        for fam in stack.fallbacks.into_iter().flatten() {
            let fref = PdfFontRef::Primary(FontKey {
                family: fam,
                bold: stack.primary.bold,
                italic: stack.primary.italic,
            });
            if let Some(tf) = self.get(fref) {
                return Some((fref, tf));
            }
        }
        None
    }

    /// True if at least the default sans face is backed by a real TTF font.
    pub fn has_ttf(&self, key: FontKey) -> bool {
        self.get(PdfFontRef::Primary(key)).is_some()
    }

    /// Kerning adjustment in pt between two adjacent characters in the primary face.
    pub fn kern_pair(&self, key: FontKey, left: char, right: char, size_pt: f64) -> f64 {
        let Some(primary) = self.get(PdfFontRef::Primary(key)) else {
            return 0.0;
        };
        let (Some(lg), Some(rg)) = (primary.glyph_id(left), primary.glyph_id(right)) else {
            return 0.0;
        };
        primary.kern_1000(lg, rg) * size_pt / 1000.0
    }

    /// Measure a Unicode string at `size_pt` using per-glyph multi-font fallback
    /// across `stack` (logical order for Arabic contextual shaping when `visual_rtl` is false,
    /// visual left-to-right order when `visual_rtl` is true).
    pub fn text_width_stack_dir(
        &self,
        stack: FontStack,
        text: &str,
        size_pt: f64,
        visual_rtl: bool,
    ) -> f64 {
        let Some((_, base_face)) = self.first_available_face(stack) else {
            return stack.primary.text_width(text, size_pt);
        };
        let has_arabic = crate::bidi::has_arabic_letters(text);
        let chars: Vec<char> = if has_arabic {
            text.chars().collect()
        } else {
            Vec::new()
        };
        let mut units = 0.0f64;
        let mut prev: Option<(PdfFontRef, &TtfFont, u16)> = None;
        for (idx, ch) in text.chars().enumerate() {
            let shaped_ch = if has_arabic {
                crate::bidi::arabic_display_char(&chars, idx, visual_rtl)
            } else {
                ch
            };
            let resolved = self.resolve_glyph_in_stack(stack, shaped_ch).or_else(|| {
                if shaped_ch != ch {
                    self.resolve_glyph_in_stack(stack, ch)
                } else {
                    None
                }
            });
            if let Some((fref, tf, gid)) = resolved {
                if let Some((prev_ref, prev_tf, prev_gid)) = prev {
                    if prev_ref == fref {
                        units += prev_tf.kern_1000(prev_gid, gid);
                    }
                }
                units += tf.width_exact(gid);
                prev = Some((fref, tf, gid));
            } else {
                units += base_face.width_exact(0);
                prev = None;
            }
        }
        units * size_pt / 1000.0
    }

    /// Measure a Unicode string at `size_pt` across an ordered CSS `FontStack` (logical order).
    pub fn text_width_stack(&self, stack: FontStack, text: &str, size_pt: f64) -> f64 {
        self.text_width_stack_dir(stack, text, size_pt, false)
    }

    /// Measure a Unicode string at `size_pt` in visual left-to-right order across `stack`.
    pub fn text_width_stack_visual(&self, stack: FontStack, text: &str, size_pt: f64) -> f64 {
        self.text_width_stack_dir(stack, text, size_pt, true)
    }

    /// Measure a Unicode string at `size_pt`, using exact TTF metrics when
    /// available (including multi-tier Unicode fallback glyphs) and WinAnsi metrics otherwise.
    pub fn text_width(&self, key: FontKey, text: &str, size_pt: f64) -> f64 {
        self.text_width_stack(FontStack::single(key), text, size_pt)
    }

    /// Measure a single character at `size_pt` using per-glyph fallback across `stack`.
    pub fn char_width_stack(&self, stack: FontStack, ch: char, size_pt: f64) -> f64 {
        let Some((_, base_face)) = self.first_available_face(stack) else {
            return stack.primary.byte_width(fonts::encode_char(ch), size_pt);
        };
        if let Some((_, tf, gid)) = self.resolve_glyph_in_stack(stack, ch) {
            return tf.width_exact(gid) * size_pt / 1000.0;
        }
        base_face.width_exact(0) * size_pt / 1000.0
    }

    /// Measure a single ASCII/space character at `size_pt`.
    pub fn char_width(&self, key: FontKey, ch: char, size_pt: f64) -> f64 {
        self.char_width_stack(FontStack::single(key), ch, size_pt)
    }

    /// Line metrics matching Blink/Chromium for `key` at `size_pt`.
    pub fn line_metrics(&self, key: FontKey, size_pt: f64) -> LineMetrics {
        if let Some(primary) = self.get(PdfFontRef::Primary(key)) {
            primary.line_metrics(size_pt)
        } else {
            key.line_metrics(size_pt)
        }
    }

    /// Collect `LineMetrics` of any distinct fallback fonts actually used to render `text`
    /// with `stack` at `size_pt`. Fast path returns empty when all glyphs are covered by the
    /// primary face and no Arabic contextual shaping applies.
    pub fn used_fallback_line_metrics(
        &self,
        stack: FontStack,
        text: &str,
        size_pt: f64,
    ) -> Vec<LineMetrics> {
        let primary_ref = PdfFontRef::Primary(stack.primary);
        let Some(primary_tf) = self.get(primary_ref) else {
            return Vec::new();
        };
        let has_arabic = crate::bidi::has_arabic_letters(text);
        if !has_arabic && text.chars().all(|c| primary_tf.glyph_id(c).is_some()) {
            return Vec::new();
        }
        let chars: Vec<char> = if has_arabic {
            text.chars().collect()
        } else {
            Vec::new()
        };
        let mut seen: Vec<PdfFontRef> = Vec::new();
        let mut out: Vec<LineMetrics> = Vec::new();
        for (idx, ch) in text.chars().enumerate() {
            let shaped_ch = if has_arabic {
                crate::bidi::arabic_display_char(&chars, idx, true)
            } else {
                ch
            };
            let resolved = self.resolve_glyph_in_stack(stack, shaped_ch).or_else(|| {
                if shaped_ch != ch {
                    self.resolve_glyph_in_stack(stack, ch)
                } else {
                    None
                }
            });
            if let Some((fref, tf, _)) = resolved {
                if fref != primary_ref && !seen.contains(&fref) {
                    seen.push(fref);
                    out.push(tf.line_metrics(size_pt));
                }
            }
        }
        out
    }

    /// Shape a visual left-to-right text string into one or more contiguous runs,
    /// falling back per glyph across the CSS `FontStack` and system Unicode fallback
    /// chain (and applying Arabic contextual Presentation Forms-B while preserving
    /// base Unicode scalars for `/ToUnicode` extraction).
    pub fn shape_runs_stack(&self, stack: FontStack, text: &str, size_pt: f64) -> Vec<ShapedRun> {
        let primary_ref = PdfFontRef::Primary(stack.primary);
        let Some((base_ref, base_face)) = self.first_available_face(stack) else {
            let bytes = fonts::encode(text);
            let adv = stack.primary.text_width(text, size_pt);
            return vec![ShapedRun {
                font_ref: primary_ref,
                payload: ShapedPayload::WinAnsi(bytes),
                advance_pt: adv,
            }];
        };

        let has_arabic = crate::bidi::has_arabic_letters(text);
        let chars: Vec<char> = if has_arabic {
            text.chars().collect()
        } else {
            Vec::new()
        };

        let mut runs: Vec<ShapedRun> = Vec::new();
        let mut cur_ref = base_ref;
        let mut cur_gids: Vec<(u16, char)> = Vec::new();
        let mut cur_units = 0.0f64;

        for (idx, ch) in text.chars().enumerate() {
            let shaped_ch = if has_arabic {
                crate::bidi::arabic_display_char(&chars, idx, true)
            } else {
                ch
            };
            let resolved = self.resolve_glyph_in_stack(stack, shaped_ch).or_else(|| {
                if shaped_ch != ch {
                    self.resolve_glyph_in_stack(stack, ch)
                } else {
                    None
                }
            });
            let (target_ref, target_tf, gid, width_u) = match resolved {
                Some((fref, tf, g)) => (fref, tf, g, tf.width_exact(g)),
                None => (base_ref, base_face, 0, base_face.width_exact(0)),
            };

            if !cur_gids.is_empty() && target_ref != cur_ref {
                runs.push(ShapedRun {
                    font_ref: cur_ref,
                    payload: ShapedPayload::Glyphs(std::mem::take(&mut cur_gids)),
                    advance_pt: cur_units * size_pt / 1000.0,
                });
                cur_units = 0.0;
            }
            if let Some(&(prev_gid, _)) = cur_gids.last() {
                cur_units += target_tf.kern_1000(prev_gid, gid);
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

    /// Shape a text string into one or more contiguous runs using a single `FontKey`
    /// plus automatic multi-tier Unicode fallback.
    pub fn shape_runs(&self, key: FontKey, text: &str, size_pt: f64) -> Vec<ShapedRun> {
        self.shape_runs_stack(FontStack::single(key), text, size_pt)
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
    "/usr/share/fonts/truetype/droid",
    "/usr/local/share/fonts",
    "/System/Library/Fonts/Supplemental",
    "/System/Library/Fonts",
    "/Library/Fonts",
];

fn candidate_filenames(key: FontKey) -> &'static [&'static str] {
    match (key.family, key.bold, key.italic) {
        (Family::Sans | Family::Custom(_) | Family::System(_), false, false) => &[
            "LiberationSans-Regular.ttf",
            "DejaVuSans.ttf",
            "NotoSans-Regular.ttf",
            "FreeSans.ttf",
            "Arial.ttf",
        ],
        (Family::Sans | Family::Custom(_) | Family::System(_), true, false) => &[
            "LiberationSans-Bold.ttf",
            "DejaVuSans-Bold.ttf",
            "NotoSans-Bold.ttf",
            "FreeSansBold.ttf",
            "Arial Bold.ttf",
        ],
        (Family::Sans | Family::Custom(_) | Family::System(_), false, true) => &[
            "LiberationSans-Italic.ttf",
            "DejaVuSans-Oblique.ttf",
            "NotoSans-Italic.ttf",
            "FreeSansOblique.ttf",
            "Arial Italic.ttf",
        ],
        (Family::Sans | Family::Custom(_) | Family::System(_), true, true) => &[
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
            "DejaVuSansMono.ttf",
            "LiberationMono-Regular.ttf",
            "NotoSansMono-Regular.ttf",
            "FreeMono.ttf",
            "Courier New.ttf",
        ],
        (Family::Mono, true, false) => &[
            "DejaVuSansMono-Bold.ttf",
            "LiberationMono-Bold.ttf",
            "NotoSansMono-Bold.ttf",
            "FreeMonoBold.ttf",
            "Courier New Bold.ttf",
        ],
        (Family::Mono, false, true) => &[
            "DejaVuSansMono-Oblique.ttf",
            "LiberationMono-Italic.ttf",
            "NotoSansMono-Regular.ttf",
            "FreeMonoOblique.ttf",
            "Courier New Italic.ttf",
        ],
        (Family::Mono, true, true) => &[
            "DejaVuSansMono-BoldOblique.ttf",
            "LiberationMono-BoldItalic.ttf",
            "NotoSansMono-Bold.ttf",
            "FreeMonoBoldOblique.ttf",
            "Courier New Bold Italic.ttf",
        ],
    }
}

/// Result of subsetting a [`TtfFont`] to only the glyphs used in a document.
#[derive(Debug, Clone)]
pub struct SubsetFont {
    /// ISO 32000-1 subset-tagged PostScript name (`ABCDEF+FontName`), or plain name on fallback.
    pub base_font_name: String,
    /// Uncompressed length of the embedded TrueType stream (`/Length1`).
    pub raw_len: usize,
    /// Zlib-compressed `/FontFile2` payload.
    pub compressed_bytes: Vec<u8>,
    /// Mapping from original font GID -> subsetted (remapped) GID.
    pub old_to_new: BTreeMap<u16, u16>,
    /// Compact `/W [ ... ]` widths array indexed by subsetted GID.
    pub widths_array: String,
    /// `/ToUnicode` CMap stream mapping subsetted GIDs -> UTF-16BE Unicode scalars.
    pub tounicode_cmap: String,
}

/// Deterministic 6-letter uppercase PDF subset prefix (`A..=Z`) derived from FNV-1a hash.
fn subset_tag(postscript_name: &str, used_gids: &BTreeMap<u16, char>) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in postscript_name.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    for &gid in used_gids.keys() {
        h ^= u64::from(gid);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    let mut tag = String::with_capacity(6);
    for _ in 0..6 {
        let letter = b'A' + (h % 26) as u8;
        tag.push(char::from(letter));
        h /= 26;
    }
    tag
}

/// Subset `font` to contain only the glyphs in `used_gids` (plus `.notdef` GID 0)
/// using pure-Rust `subsetter`, falling back gracefully to the full font if subsetting fails.
pub fn subset_font(font: &TtfFont, used_gids: &BTreeMap<u16, char>) -> SubsetFont {
    let mut remapper = GlyphRemapper::new();
    for &old_gid in used_gids.keys() {
        remapper.remap(old_gid);
    }

    if let Ok(sub_bytes) = subsetter::subset(&font.raw_bytes, 0, &remapper) {
        if let Some(compressed) = zlib_compress(&sub_bytes) {
            let mut old_to_new: BTreeMap<u16, u16> = BTreeMap::new();
            let mut new_to_char: BTreeMap<u16, char> = BTreeMap::new();
            let mut widths_out = String::with_capacity(usize::from(remapper.num_gids()) * 5 + 8);
            widths_out.push_str("0 [");
            for (new_idx, old_gid) in remapper.remapped_gids().enumerate() {
                let new_gid = new_idx as u16;
                old_to_new.insert(old_gid, new_gid);
                if let Some(&ch) = used_gids.get(&old_gid) {
                    new_to_char.insert(new_gid, ch);
                }
                if new_idx > 0 {
                    widths_out.push(' ');
                }
                let _ = write!(widths_out, "{}", font.width_pdf(old_gid));
            }
            widths_out.push(']');

            let tag = subset_tag(&font.postscript_name, used_gids);
            let base_font_name = format!("{tag}+{}", font.postscript_name);
            let tounicode_cmap = build_tounicode_cmap(&new_to_char);
            return SubsetFont {
                base_font_name,
                raw_len: sub_bytes.len(),
                compressed_bytes: compressed,
                old_to_new,
                widths_array: widths_out,
                tounicode_cmap,
            };
        }
    }

    // Graceful fallback: embed full font with identity GIDs.
    let compressed = zlib_compress(&font.raw_bytes).unwrap_or_default();
    let old_to_new: BTreeMap<u16, u16> = used_gids.keys().map(|&g| (g, g)).collect();
    let widths_array = build_cid_widths_array(font, used_gids);
    let tounicode_cmap = build_tounicode_cmap(used_gids);
    SubsetFont {
        base_font_name: font.postscript_name.clone(),
        raw_len: font.raw_bytes.len(),
        compressed_bytes: compressed,
        old_to_new,
        widths_array,
        tounicode_cmap,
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

/// Format a glyph run with optional TrueType pair kerning as either `<HEX> Tj`
/// (when no pair has kerning) or `[<HEX1> adj <HEX2> ...] TJ` (PDF 1.7 §9.4.3).
pub fn encode_gids_pdf_op(
    gids: &[(u16, char)],
    font: &TtfFont,
    remap: Option<&BTreeMap<u16, u16>>,
) -> String {
    let map_gid = |g: u16| -> u16 { remap.and_then(|m| m.get(&g).copied()).unwrap_or(g) };
    let mut has_kern = false;
    for win in gids.windows(2) {
        if let [a, b] = win {
            if font.kern_1000(a.0, b.0).abs() > 1e-4 {
                has_kern = true;
                break;
            }
        }
    }
    if !has_kern {
        let mut out = String::with_capacity(gids.len() * 4 + 6);
        out.push('<');
        for &(gid, _) in gids {
            let _ = write!(out, "{:04X}", map_gid(gid));
        }
        out.push_str("> Tj");
        return out;
    }
    let mut out = String::with_capacity(gids.len() * 6 + 16);
    out.push_str("[<");
    for (idx, &(gid, _)) in gids.iter().enumerate() {
        if idx > 0 {
            if let Some(&(prev_gid, _)) = gids.get(idx - 1) {
                let k = font.kern_1000(prev_gid, gid);
                if k.abs() > 1e-4 {
                    // PDF TJ subtracts the number (in 1/1000 text space units) from x.
                    let adj = (-k).round() as i32;
                    if adj != 0 {
                        let _ = write!(out, "> {adj} <");
                    }
                }
            }
        }
        let _ = write!(out, "{:04X}", map_gid(gid));
    }
    out.push_str(">] TJ");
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
