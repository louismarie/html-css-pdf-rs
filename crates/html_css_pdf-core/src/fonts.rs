//! Font selection, WinAnsi encoding and text measurement.
//!
//! The PDF uses the standard 14 Type1 fonts (Helvetica, Times, Courier) with
//! `/WinAnsiEncoding` and an explicit `/Widths` array, so the advance widths
//! used for line breaking are exactly the ones every PDF viewer uses to place
//! glyphs. Widths and vertical metrics come from the metric-compatible
//! Liberation faces, which is what headless Chromium on Linux substitutes for
//! Helvetica/Arial, Times and Courier New, giving line-break parity.

use std::collections::BTreeMap;

use crate::metrics_data::{self as md, VMetrics};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Family {
    Sans,
    Serif,
    Mono,
    /// Custom family registered via `@font-face` (index into `FontRegistry::custom_families`).
    Custom(u16),
    /// Broad-coverage system font family (0=DejaVuSans, 1=DejaVuSerif, 2=FreeSans,
    /// 3=FreeSerif, 4=FreeMono, 5=DroidSansFallback, 6=LiberationMono, 7=DejaVuSansMono).
    System(u8),
}

/// Ordered CSS `font-family` stack (`primary` + up to 3 explicit fallback families)
/// used for per-glyph multi-font fallback resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontStack {
    pub primary: FontKey,
    pub fallbacks: [Option<Family>; 3],
}

impl FontStack {
    pub const fn single(primary: FontKey) -> Self {
        Self {
            primary,
            fallbacks: [None, None, None],
        }
    }

    pub const fn new(primary: FontKey, fallbacks: [Option<Family>; 3]) -> Self {
        Self { primary, fallbacks }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontKey {
    pub family: Family,
    pub bold: bool,
    pub italic: bool,
}

impl FontKey {
    /// Stable index 0..12 used for the 12 built-in font slots.
    pub fn index(self) -> usize {
        let fam = match self.family {
            Family::Sans | Family::Custom(_) | Family::System(0 | 2 | 5) => 0,
            Family::Serif | Family::System(1 | 3) => 4,
            Family::Mono | Family::System(4 | 6 | 7) => 8,
            Family::System(_) => 0,
        };
        fam + usize::from(self.bold) + 2 * usize::from(self.italic)
    }

    pub fn all() -> [FontKey; 12] {
        let mut out = [FontKey {
            family: Family::Sans,
            bold: false,
            italic: false,
        }; 12];
        for (slot, fam) in [Family::Sans, Family::Serif, Family::Mono]
            .into_iter()
            .enumerate()
        {
            for k in 0..4 {
                if let Some(o) = out.get_mut(slot * 4 + k) {
                    *o = FontKey {
                        family: fam,
                        bold: k & 1 == 1,
                        italic: k & 2 == 2,
                    };
                }
            }
        }
        out
    }

    pub fn base_font(self) -> &'static str {
        match (self.family, self.bold, self.italic) {
            (Family::Sans | Family::Custom(_) | Family::System(0 | 2 | 5), false, false) => {
                "Helvetica"
            }
            (Family::Sans | Family::Custom(_) | Family::System(0 | 2 | 5), true, false) => {
                "Helvetica-Bold"
            }
            (Family::Sans | Family::Custom(_) | Family::System(0 | 2 | 5), false, true) => {
                "Helvetica-Oblique"
            }
            (Family::Sans | Family::Custom(_) | Family::System(0 | 2 | 5), true, true) => {
                "Helvetica-BoldOblique"
            }
            (Family::Serif | Family::System(1 | 3), false, false) => "Times-Roman",
            (Family::Serif | Family::System(1 | 3), true, false) => "Times-Bold",
            (Family::Serif | Family::System(1 | 3), false, true) => "Times-Italic",
            (Family::Serif | Family::System(1 | 3), true, true) => "Times-BoldItalic",
            (Family::Mono | Family::System(4 | 6 | 7), false, false) => "Courier",
            (Family::Mono | Family::System(4 | 6 | 7), true, false) => "Courier-Bold",
            (Family::Mono | Family::System(4 | 6 | 7), false, true) => "Courier-Oblique",
            (Family::Mono | Family::System(4 | 6 | 7), true, true) => "Courier-BoldOblique",
            (Family::System(_), false, false) => "Helvetica",
            (Family::System(_), true, false) => "Helvetica-Bold",
            (Family::System(_), false, true) => "Helvetica-Oblique",
            (Family::System(_), true, true) => "Helvetica-BoldOblique",
        }
    }

    pub fn widths(self) -> &'static [f64; 256] {
        match (self.family, self.bold, self.italic) {
            (Family::Sans | Family::Custom(_) | Family::System(0 | 2 | 5), false, false) => {
                &md::SANS_REGULAR_WIDTHS
            }
            (Family::Sans | Family::Custom(_) | Family::System(0 | 2 | 5), true, false) => {
                &md::SANS_BOLD_WIDTHS
            }
            (Family::Sans | Family::Custom(_) | Family::System(0 | 2 | 5), false, true) => {
                &md::SANS_ITALIC_WIDTHS
            }
            (Family::Sans | Family::Custom(_) | Family::System(0 | 2 | 5), true, true) => {
                &md::SANS_BOLD_ITALIC_WIDTHS
            }
            (Family::Serif | Family::System(1 | 3), false, false) => &md::SERIF_REGULAR_WIDTHS,
            (Family::Serif | Family::System(1 | 3), true, false) => &md::SERIF_BOLD_WIDTHS,
            (Family::Serif | Family::System(1 | 3), false, true) => &md::SERIF_ITALIC_WIDTHS,
            (Family::Serif | Family::System(1 | 3), true, true) => &md::SERIF_BOLD_ITALIC_WIDTHS,
            (Family::Mono | Family::System(4 | 6 | 7), false, false) => &md::MONO_REGULAR_WIDTHS,
            (Family::Mono | Family::System(4 | 6 | 7), true, false) => &md::MONO_BOLD_WIDTHS,
            (Family::Mono | Family::System(4 | 6 | 7), false, true) => &md::MONO_ITALIC_WIDTHS,
            (Family::Mono | Family::System(4 | 6 | 7), true, true) => &md::MONO_BOLD_ITALIC_WIDTHS,
            (Family::System(_), false, false) => &md::SANS_REGULAR_WIDTHS,
            (Family::System(_), true, false) => &md::SANS_BOLD_WIDTHS,
            (Family::System(_), false, true) => &md::SANS_ITALIC_WIDTHS,
            (Family::System(_), true, true) => &md::SANS_BOLD_ITALIC_WIDTHS,
        }
    }

    pub fn vmetrics(self) -> VMetrics {
        match self.family {
            Family::Sans | Family::Custom(_) | Family::System(0 | 2 | 5) => {
                md::SANS_REGULAR_VMETRICS
            }
            Family::Serif | Family::System(1 | 3) => md::SERIF_REGULAR_VMETRICS,
            Family::Mono | Family::System(4 | 6 | 7) => md::MONO_REGULAR_VMETRICS,
            Family::System(_) => md::SANS_REGULAR_VMETRICS,
        }
    }

    /// Advance width of a single WinAnsi byte at `size` pt.
    pub fn byte_width(self, b: u8, size: f64) -> f64 {
        self.widths().get(usize::from(b)).copied().unwrap_or(0.0) * size / 1000.0
    }

    /// Width of a Unicode string at `size` pt (after WinAnsi mapping).
    pub fn text_width(self, s: &str, size: f64) -> f64 {
        let w = self.widths();
        let units: f64 = s
            .chars()
            .map(|c| w.get(usize::from(encode_char(c))).copied().unwrap_or(0.0))
            .sum();
        units * size / 1000.0
    }

    /// Rounded font metrics in pt, mimicking Blink: ascent, descent and line
    /// gap are each rounded to whole CSS pixels.
    pub fn line_metrics(self, size_pt: f64) -> LineMetrics {
        let vm = self.vmetrics();
        let px = ((size_pt / 0.75) * 100.0 + 1e-6).floor() / 100.0;
        let asc = (vm.ascent * px / 1000.0).round();
        let desc = (vm.descent * px / 1000.0).round();
        let gap = (vm.line_gap * px / 1000.0).round();
        LineMetrics {
            ascent: asc * 0.75,
            descent: desc * 0.75,
            normal_line_height: (asc + desc + gap) * 0.75,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineMetrics {
    pub ascent: f64,
    pub descent: f64,
    pub normal_line_height: f64,
}

/// Map a Unicode scalar to a WinAnsi (cp1252) byte; unmappable characters
/// become `?`.
pub fn encode_char(c: char) -> u8 {
    let cp = c as u32;
    match cp {
        0x20..=0x7E => cp as u8,
        0xA0..=0xFF => cp as u8,
        _ => match c {
            '€' => 0x80,
            '‚' => 0x82,
            'ƒ' => 0x83,
            '„' => 0x84,
            '…' => 0x85,
            '†' => 0x86,
            '‡' => 0x87,
            'ˆ' => 0x88,
            '‰' => 0x89,
            'Š' => 0x8A,
            '‹' => 0x8B,
            'Œ' => 0x8C,
            'Ž' => 0x8E,
            '‘' => 0x91,
            '’' => 0x92,
            '“' => 0x93,
            '”' => 0x94,
            '•' => 0x95,
            '–' => 0x96,
            '—' => 0x97,
            '˜' => 0x98,
            '™' => 0x99,
            'š' => 0x9A,
            '›' => 0x9B,
            'œ' => 0x9C,
            'ž' => 0x9E,
            'Ÿ' => 0x9F,
            '\t' | '\n' | '\r' => b' ',
            '\u{2002}' | '\u{2003}' | '\u{2009}' | '\u{200A}' | '\u{2007}' | '\u{2008}' => b' ',
            '\u{202F}' => 0xA0,
            '\u{2212}' | '\u{2010}' | '\u{2011}' => b'-',
            '\u{2032}' => b'\'',
            '\u{2033}' => b'"',
            '\u{25CF}' => 0x95,
            _ => b'?',
        },
    }
}

/// Encode a string to WinAnsi bytes.
pub fn encode(s: &str) -> Vec<u8> {
    s.chars().map(encode_char).collect()
}

fn resolve_single_family(name: &str, custom: &BTreeMap<String, u16>) -> Option<Family> {
    if let Some(&id) = custom.get(name) {
        return Some(Family::Custom(id));
    }
    match name {
        "helvetica" | "arial" | "helvetica neue" | "liberation sans" | "sans-serif"
        | "system-ui" | "-apple-system" | "segoe ui" | "roboto" | "inter" | "verdana"
        | "tahoma" | "nimbus sans" | "open sans" => Some(Family::Sans),
        "times" | "times new roman" | "liberation serif" | "serif" | "georgia" | "nimbus roman"
        | "cambria" => Some(Family::Serif),
        "courier" | "courier new" | "monospace" | "consolas" | "menlo" | "monaco"
        | "nimbus mono ps" => Some(Family::Mono),
        "liberation mono" => Some(Family::System(6)),
        "dejavu sans mono" => Some(Family::System(7)),
        "dejavu sans" => Some(Family::System(0)),
        "dejavu serif" => Some(Family::System(1)),
        "freesans" | "free sans" => Some(Family::System(2)),
        "freeserif" | "free serif" => Some(Family::System(3)),
        "freemono" | "free mono" => Some(Family::System(4)),
        "droid sans fallback" | "noto sans cjk" => Some(Family::System(5)),
        _ => None,
    }
}

/// Resolve a CSS `font-family` list into a primary family plus up to 3 distinct
/// fallback families in CSS declaration priority order for per-glyph fallback.
pub fn resolve_family_chain_with_custom(
    list: &str,
    custom: &BTreeMap<String, u16>,
) -> (Family, [Option<Family>; 3]) {
    let mut chain: [Option<Family>; 4] = [None; 4];
    let mut len = 0usize;
    for raw in list.split(',') {
        if len >= 4 {
            break;
        }
        let name = raw
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .to_ascii_lowercase();
        if let Some(fam) = resolve_single_family(&name, custom) {
            if !chain.iter().take(len).any(|&f| f == Some(fam)) {
                if let Some(slot) = chain.get_mut(len) {
                    *slot = Some(fam);
                    len += 1;
                }
            }
        }
    }
    let primary = chain[0].unwrap_or(Family::Serif);
    (primary, [chain[1], chain[2], chain[3]])
}

/// Resolve a CSS `font-family` list to a built-in or `@font-face` custom family.
pub fn resolve_family_with_custom(list: &str, custom: &BTreeMap<String, u16>) -> Family {
    resolve_family_chain_with_custom(list, custom).0
}

/// Resolve a CSS `font-family` list to one of the three metric families.
pub fn resolve_family(list: &str) -> Family {
    resolve_family_with_custom(list, &BTreeMap::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_winansi() {
        assert_eq!(encode("Aé€"), vec![b'A', 0xE9, 0x80]);
        assert_eq!(encode("中"), vec![b'?']);
        assert_eq!(encode("–—’"), vec![0x96, 0x97, 0x92]);
    }

    #[test]
    fn measures_text() {
        let f = FontKey {
            family: Family::Sans,
            bold: false,
            italic: false,
        };
        // 'H' is 722/1000 em in Helvetica/Arial metrics.
        let w = f.text_width("H", 10.0);
        assert!((w - 7.22).abs() < 0.01, "{w}");
        let m = FontKey {
            family: Family::Mono,
            ..f
        };
        assert!((m.text_width("abc", 10.0) - 18.0).abs() < 0.01);
    }

    #[test]
    fn line_metrics_round_like_blink() {
        let f = FontKey {
            family: Family::Sans,
            bold: false,
            italic: false,
        };
        // 16px Arial: ascent 14px, descent 3px, gap 1px -> 18px normal line height.
        let lm = f.line_metrics(12.0);
        assert!((lm.normal_line_height - 13.5).abs() < 1e-9);
    }

    #[test]
    fn resolves_families() {
        assert_eq!(resolve_family("Helvetica, Arial, sans-serif"), Family::Sans);
        assert_eq!(resolve_family("\"Courier New\", monospace"), Family::Mono);
        assert_eq!(resolve_family("Unknown"), Family::Serif);
        assert_eq!(resolve_family("Unknown, Georgia"), Family::Serif);
    }

    #[test]
    fn all_keys_have_unique_indices() {
        let mut idx: Vec<usize> = FontKey::all().iter().map(|k| k.index()).collect();
        idx.sort_unstable();
        assert_eq!(idx, (0..12).collect::<Vec<_>>());
    }
}
