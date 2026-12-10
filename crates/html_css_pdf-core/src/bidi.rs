//! Pure-Rust Unicode Bidirectional Algorithm (UAX #9) visual run ordering and
//! Arabic contextual shaping (Presentation Forms-B).
//!
//! Designed for fast, deterministic, panic-free PDF rendering of mixed LTR/RTL
//! lines (Hebrew, Arabic, Syriac, Thaana + LTR numbers, Latin words, and ISO
//! currency codes such as `1,250.00 EUR`).

/// Simplified Unicode Bidirectional Character Type (UAX #9 Table 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BidiClass {
    /// Left-to-Right (Latin, Greek, Cyrillic, CJK, etc.)
    L,
    /// Right-to-Left (Hebrew, NKo, etc.)
    R,
    /// Arabic Letter
    Al,
    /// European Number (`0`–`9`)
    En,
    /// European Separator (`+`, `-`)
    Es,
    /// European Terminator (`$`, `%`, `€`, `£`, `¥`, `₹`, `₪`, `#`, `°`, `±`, ...)
    Et,
    /// Arabic Number (`٠`–`٩`)
    An,
    /// Common Separator (`,`, `.`, `:`, `/`, NBSP)
    Cs,
    /// Nonspacing Mark (Hebrew niqqud, Arabic tashkil, combining diacritics)
    Nsm,
    /// Boundary Neutral / format control
    Bn,
    /// Whitespace (` `, `\t`, etc.)
    Ws,
    /// Other Neutral (punctuation, brackets, symbols, object replacement)
    On,
}

/// Classify a Unicode scalar value into its UAX #9 `BidiClass`.
pub fn bidi_class(c: char) -> BidiClass {
    let cp = c as u32;
    match cp {
        // ASCII fast path
        0x0041..=0x005A | 0x0061..=0x007A => BidiClass::L,
        0x0030..=0x0039 => BidiClass::En,
        0x0020 | 0x0009 | 0x000C => BidiClass::Ws,
        0x002B | 0x002D => BidiClass::Es,
        0x0023..=0x0025 => BidiClass::Et,
        0x002C | 0x002E | 0x002F | 0x003A => BidiClass::Cs,
        0x0000..=0x001F | 0x007F => BidiClass::Bn,
        0x0021..=0x007E => BidiClass::On,

        // Latin-1 Supplement
        0x00A0 => BidiClass::Cs,
        0x00A2..=0x00A5 | 0x00B0 | 0x00B1 => BidiClass::Et,
        0x00AA | 0x00B5 | 0x00BA | 0x00C0..=0x00D6 | 0x00D8..=0x00F6 | 0x00F8..=0x00FF => {
            BidiClass::L
        }
        0x00B2 | 0x00B3 | 0x00B9 => BidiClass::En,
        0x00A1..=0x00BF | 0x00D7 | 0x00F7 => BidiClass::On,

        // Combining Diacritical Marks
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF => BidiClass::Nsm,

        // Hebrew block (U+0590..=U+05FF) & Presentation Forms (U+FB1D..=U+FB4F)
        0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2 | 0x05C4..=0x05C5 | 0x05C7 => BidiClass::Nsm,
        0x0590..=0x05FF | 0xFB1D..=0xFB4F => BidiClass::R,

        // Arabic blocks
        0x0610..=0x061A
        | 0x064B..=0x065F
        | 0x0670
        | 0x06D6..=0x06DC
        | 0x06DF..=0x06E4
        | 0x06E7..=0x06E8
        | 0x06EA..=0x06ED => BidiClass::Nsm,
        0x0660..=0x0669 | 0x066B..=0x066C => BidiClass::An,
        0x066A => BidiClass::Et,
        0x06F0..=0x06F9 => BidiClass::En,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFC => {
            BidiClass::Al
        }

        // Syriac, Thaana, NKo, Samaritan, Mandaic
        0x0700..=0x074F | 0x0780..=0x07BF => BidiClass::Al,
        0x07C0..=0x085F => BidiClass::R,

        // General Punctuation, Spaces, Currency, Math, Symbols
        0x2000..=0x200A | 0x2028 | 0x205F | 0x3000 => BidiClass::Ws,
        0x200B..=0x200D | 0x2060..=0x206F | 0xFEFF => BidiClass::Bn,
        0x200E => BidiClass::L, // LRM
        0x200F => BidiClass::R, // RLM
        0x202F => BidiClass::Cs,
        0x20A0..=0x20CF => BidiClass::Et, // Currency symbols (€, ₹, ₪, ₽, ₩, ₺, ...)
        0x2212 => BidiClass::Es,          // MINUS SIGN
        0x2213 => BidiClass::Et,          // MINUS-OR-PLUS SIGN
        0x2010..=0x206F
        | 0x2190..=0x2BFF
        | 0x2E00..=0x2E7F
        | 0x3001..=0x3004
        | 0x3008..=0x3020
        | 0xFFFC => BidiClass::On,

        // Default: strong LTR (Latin Extended, Greek, Cyrillic, Devanagari, CJK, etc.)
        _ => BidiClass::L,
    }
}

/// True if `s` contains any strong right-to-left character (Hebrew, Arabic, etc.).
pub fn has_rtl_chars(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(bidi_class(c), BidiClass::R | BidiClass::Al))
}

/// Determine paragraph direction from the first strong directional character (HTML `dir="auto"`).
/// Returns `Some(true)` for RTL, `Some(false)` for LTR, or `None` if no strong char exists.
pub fn first_strong_is_rtl(s: &str) -> Option<bool> {
    for c in s.chars() {
        match bidi_class(c) {
            BidiClass::R | BidiClass::Al => return Some(true),
            BidiClass::L => return Some(false),
            _ => {}
        }
    }
    None
}

/// Mirror paired brackets/delimiters in RTL runs per UAX #9 rule L4.
pub fn mirror_char(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        '‹' => '›',
        '›' => '‹',
        '⟨' => '⟩',
        '⟩' => '⟨',
        '⟪' => '⟫',
        '⟫' => '⟪',
        '≤' => '≥',
        '≥' => '≤',
        _ => c,
    }
}

fn paired_closing_bracket(c: char) -> Option<char> {
    Some(match c {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '⟨' => '⟩',
        '⟪' => '⟫',
        _ => return None,
    })
}

fn is_paired_closing_bracket(c: char) -> bool {
    matches!(c, ')' | ']' | '}' | '⟩' | '⟫')
}

/// Resolve UAX #9 embedding levels for a single line of characters given base direction `base_rtl`.
///
/// Even levels (`0`, `2`) run left-to-right; odd levels (`1`) run right-to-left.
pub fn resolve_bidi_levels(chars: &[char], base_rtl: bool) -> Vec<u8> {
    let n = chars.len();
    if n == 0 {
        return Vec::new();
    }
    let base_level: u8 = u8::from(base_rtl);

    // Fast path: LTR base with zero RTL characters -> everything stays level 0.
    if !base_rtl
        && !chars
            .iter()
            .any(|&c| matches!(bidi_class(c), BidiClass::R | BidiClass::Al))
    {
        return vec![0u8; n];
    }

    let orig_types: Vec<BidiClass> = chars.iter().map(|&c| bidi_class(c)).collect();
    let mut types = orig_types.clone();

    let sos = if base_rtl { BidiClass::R } else { BidiClass::L };
    let eos = sos;

    // W1: Examine each nonspacing mark (NSM) and change its type to the previous type (or sos).
    let mut prev = sos;
    for t in &mut types {
        if *t == BidiClass::Nsm {
            *t = prev;
        } else {
            prev = *t;
        }
    }

    // W2: Search backward from each EN until the first strong type (R, L, AL, or sos).
    // If AL is found, change EN to AN.
    let mut last_strong = sos;
    for t in &mut types {
        match *t {
            BidiClass::L | BidiClass::R | BidiClass::Al => last_strong = *t,
            BidiClass::En if last_strong == BidiClass::Al => *t = BidiClass::An,
            _ => {}
        }
    }

    // W3: Change all ALs to R.
    for t in &mut types {
        if *t == BidiClass::Al {
            *t = BidiClass::R;
        }
    }

    // W4: A single ES between two ENs changes to EN.
    // A single CS between two numbers of the same type (EN..EN or AN..AN) changes to that type.
    if n >= 3 {
        for i in 1..(n - 1) {
            let cur = types.get(i).copied().unwrap_or(BidiClass::On);
            let p = types.get(i - 1).copied().unwrap_or(BidiClass::On);
            let nx = types.get(i + 1).copied().unwrap_or(BidiClass::On);
            if cur == BidiClass::Es && p == BidiClass::En && nx == BidiClass::En {
                if let Some(slot) = types.get_mut(i) {
                    *slot = BidiClass::En;
                }
            } else if cur == BidiClass::Cs
                && ((p == BidiClass::En && nx == BidiClass::En)
                    || (p == BidiClass::An && nx == BidiClass::An))
            {
                if let Some(slot) = types.get_mut(i) {
                    *slot = p;
                }
            }
        }
    }

    // W5: A sequence of ETs adjacent to ENs changes to all ENs.
    let mut i = 0;
    while i < n {
        if types.get(i).copied() == Some(BidiClass::Et) {
            let start = i;
            while i < n && types.get(i).copied() == Some(BidiClass::Et) {
                i += 1;
            }
            let before_en = start > 0 && types.get(start - 1).copied() == Some(BidiClass::En);
            let after_en = i < n && types.get(i).copied() == Some(BidiClass::En);
            if before_en || after_en {
                for slot in types.iter_mut().take(i).skip(start) {
                    *slot = BidiClass::En;
                }
            }
        } else {
            i += 1;
        }
    }

    // W6: Otherwise, separators and terminators change to Other Neutral.
    for t in &mut types {
        if matches!(*t, BidiClass::Es | BidiClass::Et | BidiClass::Cs) {
            *t = BidiClass::On;
        }
    }

    // W7: Search backward from each EN until the first strong type (R, L, or sos).
    // If L is found, change EN to L.
    let mut last_strong = sos;
    for t in &mut types {
        match *t {
            BidiClass::L | BidiClass::R => last_strong = *t,
            BidiClass::En if last_strong == BidiClass::L => *t = BidiClass::L,
            _ => {}
        }
    }

    // N0: Paired Bracket Algorithm (UAX #9 BD16 / N0, Unicode 6.3+).
    // For every matched bracket pair `(open, close)`, resolve both brackets together
    // based on enclosed strong types so e.g. `Item 1 (Rightmost)` inside RTL stays intact.
    let strong_for_neutral = |bc: BidiClass| -> Option<BidiClass> {
        match bc {
            BidiClass::L => Some(BidiClass::L),
            BidiClass::R | BidiClass::En | BidiClass::An => Some(BidiClass::R),
            _ => None,
        }
    };
    let emb_dir = if base_rtl { BidiClass::R } else { BidiClass::L };
    let opp_dir = if base_rtl { BidiClass::L } else { BidiClass::R };
    let mut bracket_stack: Vec<(usize, char)> = Vec::new();
    let mut bracket_pairs: Vec<(usize, usize)> = Vec::new();
    for (idx, &ch) in chars.iter().enumerate() {
        if types.get(idx).copied() != Some(BidiClass::On) {
            continue;
        }
        if let Some(closing) = paired_closing_bracket(ch) {
            if bracket_stack.len() < 63 {
                bracket_stack.push((idx, closing));
            }
        } else if is_paired_closing_bracket(ch) {
            if let Some(pos) = bracket_stack.iter().rposition(|&(_, exp)| exp == ch) {
                if let Some((open_idx, _)) = bracket_stack.get(pos).copied() {
                    bracket_pairs.push((open_idx, idx));
                    bracket_stack.truncate(pos);
                }
            }
        }
    }
    bracket_pairs.sort_unstable_by_key(|&(o, _)| o);
    for (open_idx, close_idx) in bracket_pairs {
        let mut saw_emb = false;
        let mut saw_opp = false;
        for &t in types.get(open_idx + 1..close_idx).unwrap_or(&[]) {
            if let Some(sd) = strong_for_neutral(t) {
                if sd == emb_dir {
                    saw_emb = true;
                } else {
                    saw_opp = true;
                }
            }
        }
        let chosen = if saw_emb {
            Some(emb_dir)
        } else if saw_opp {
            let mut ctx = sos;
            for &t in types.get(..open_idx).unwrap_or(&[]).iter().rev() {
                if let Some(sd) = strong_for_neutral(t) {
                    ctx = sd;
                    break;
                }
            }
            if ctx == opp_dir {
                Some(opp_dir)
            } else {
                Some(emb_dir)
            }
        } else {
            None
        };
        if let Some(dir) = chosen {
            if let Some(slot) = types.get_mut(open_idx) {
                *slot = dir;
            }
            if let Some(slot) = types.get_mut(close_idx) {
                *slot = dir;
            }
        }
    }

    // N1 & N2: Resolve remaining neutral sequences (WS, ON, BN).
    // For N1, EN and AN are treated as R.
    let mut i = 0;
    while i < n {
        if strong_for_neutral(types.get(i).copied().unwrap_or(BidiClass::On)).is_none() {
            let start = i;
            while i < n
                && strong_for_neutral(types.get(i).copied().unwrap_or(BidiClass::On)).is_none()
            {
                i += 1;
            }
            let left_dir = if start == 0 {
                sos
            } else {
                strong_for_neutral(types.get(start - 1).copied().unwrap_or(sos)).unwrap_or(sos)
            };
            let right_dir = if i >= n {
                eos
            } else {
                strong_for_neutral(types.get(i).copied().unwrap_or(eos)).unwrap_or(eos)
            };
            let resolved = if left_dir == right_dir {
                left_dir
            } else {
                emb_dir
            };
            for slot in types.iter_mut().take(i).skip(start) {
                *slot = resolved;
            }
        } else {
            i += 1;
        }
    }

    // I1 & I2: Assign implicit levels.
    let mut levels = vec![base_level; n];
    for (idx, &t) in types.iter().enumerate() {
        let lvl = if !base_rtl {
            // Even embedding level (0)
            match t {
                BidiClass::R => 1,
                BidiClass::An | BidiClass::En => 2,
                _ => 0,
            }
        } else {
            // Odd embedding level (1)
            match t {
                BidiClass::L | BidiClass::En | BidiClass::An => 2,
                _ => 1,
            }
        };
        if let Some(slot) = levels.get_mut(idx) {
            *slot = lvl;
        }
    }

    // L1: Reset trailing whitespace (WS/BN) at end of line to paragraph embedding level.
    for idx in (0..n).rev() {
        let orig = orig_types.get(idx).copied().unwrap_or(BidiClass::On);
        if matches!(orig, BidiClass::Ws | BidiClass::Bn) {
            if let Some(slot) = levels.get_mut(idx) {
                *slot = base_level;
            }
        } else {
            break;
        }
    }

    levels
}

/// Reorder indices `0..levels.len()` into visual left-to-right order per UAX #9 rule L2.
pub fn visual_order(levels: &[u8]) -> Vec<usize> {
    let n = levels.len();
    let mut order: Vec<usize> = (0..n).collect();
    if n <= 1 {
        return order;
    }
    let max_level = levels.iter().copied().max().unwrap_or(0);
    if max_level == 0 {
        return order;
    }
    let mut lvl = max_level;
    while lvl >= 1 {
        let mut i = 0;
        while i < n {
            let cur_lvl = order
                .get(i)
                .and_then(|&orig_idx| levels.get(orig_idx).copied())
                .unwrap_or(0);
            if cur_lvl >= lvl {
                let start = i;
                while i < n
                    && order
                        .get(i)
                        .and_then(|&orig_idx| levels.get(orig_idx).copied())
                        .unwrap_or(0)
                        >= lvl
                {
                    i += 1;
                }
                if let Some(slice) = order.get_mut(start..i) {
                    slice.reverse();
                }
            } else {
                i += 1;
            }
        }
        lvl -= 1;
    }
    order
}

/// Reorder a single string into visual left-to-right order (UAX #9 L2 + L4 bracket mirroring).
pub fn reorder_visual_str(text: &str, base_rtl: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let levels = resolve_bidi_levels(&chars, base_rtl);
    let order = visual_order(&levels);
    let mut out = String::with_capacity(text.len());
    for orig_idx in order {
        if let Some(&ch) = chars.get(orig_idx) {
            let lvl = levels.get(orig_idx).copied().unwrap_or(0);
            if lvl & 1 == 1 {
                out.push(mirror_char(ch));
            } else {
                out.push(ch);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Arabic contextual shaping (Presentation Forms-B, U+FE80..=U+FEFC)
// ---------------------------------------------------------------------------

/// Arabic joining type for contextual shaping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArabicJoin {
    /// Non-joining
    NonJoining,
    /// Right-joining only (connects to logical previous letter on its right, not next)
    Right,
    /// Dual-joining (connects to both logical previous and logical next letters)
    Dual,
    /// Transparent (combining diacritics / harakat)
    Transparent,
}

/// Presentation Form-B `(isolated, final, initial, medial)` tuple for an Arabic letter.
/// `0` indicates that form does not exist (right-joining letters have no initial/medial).
fn arabic_forms(c: char) -> Option<(ArabicJoin, u32, u32, u32, u32)> {
    Some(match c {
        '\u{0621}' => (ArabicJoin::NonJoining, 0xFE80, 0, 0, 0), // HAMZA
        '\u{0622}' => (ArabicJoin::Right, 0xFE81, 0xFE82, 0, 0), // ALEF WITH MADDA
        '\u{0623}' => (ArabicJoin::Right, 0xFE83, 0xFE84, 0, 0), // ALEF WITH HAMZA ABOVE
        '\u{0624}' => (ArabicJoin::Right, 0xFE85, 0xFE86, 0, 0), // WAW WITH HAMZA ABOVE
        '\u{0625}' => (ArabicJoin::Right, 0xFE87, 0xFE88, 0, 0), // ALEF WITH HAMZA BELOW
        '\u{0626}' => (ArabicJoin::Dual, 0xFE89, 0xFE8A, 0xFE8B, 0xFE8C), // YEH WITH HAMZA ABOVE
        '\u{0627}' => (ArabicJoin::Right, 0xFE8D, 0xFE8E, 0, 0), // ALEF
        '\u{0628}' => (ArabicJoin::Dual, 0xFE8F, 0xFE90, 0xFE91, 0xFE92), // BEH
        '\u{0629}' => (ArabicJoin::Right, 0xFE93, 0xFE94, 0, 0), // TEH MARBUTA
        '\u{062A}' => (ArabicJoin::Dual, 0xFE95, 0xFE96, 0xFE97, 0xFE98), // TEH
        '\u{062B}' => (ArabicJoin::Dual, 0xFE99, 0xFE9A, 0xFE9B, 0xFE9C), // THEH
        '\u{062C}' => (ArabicJoin::Dual, 0xFE9D, 0xFE9E, 0xFE9F, 0xFEA0), // JEEM
        '\u{062D}' => (ArabicJoin::Dual, 0xFEA1, 0xFEA2, 0xFEA3, 0xFEA4), // HAH
        '\u{062E}' => (ArabicJoin::Dual, 0xFEA5, 0xFEA6, 0xFEA7, 0xFEA8), // KHAH
        '\u{062F}' => (ArabicJoin::Right, 0xFEA9, 0xFEAA, 0, 0), // DAL
        '\u{0630}' => (ArabicJoin::Right, 0xFEAB, 0xFEAC, 0, 0), // THAL
        '\u{0631}' => (ArabicJoin::Right, 0xFEAD, 0xFEAE, 0, 0), // REH
        '\u{0632}' => (ArabicJoin::Right, 0xFEAF, 0xFEB0, 0, 0), // ZAIN
        '\u{0633}' => (ArabicJoin::Dual, 0xFEB1, 0xFEB2, 0xFEB3, 0xFEB4), // SEEN
        '\u{0634}' => (ArabicJoin::Dual, 0xFEB5, 0xFEB6, 0xFEB7, 0xFEB8), // SHEEN
        '\u{0635}' => (ArabicJoin::Dual, 0xFEB9, 0xFEBA, 0xFEBB, 0xFEBC), // SAD
        '\u{0636}' => (ArabicJoin::Dual, 0xFEBD, 0xFEBE, 0xFEBF, 0xFEC0), // DAD
        '\u{0637}' => (ArabicJoin::Dual, 0xFEC1, 0xFEC2, 0xFEC3, 0xFEC4), // TAH
        '\u{0638}' => (ArabicJoin::Dual, 0xFEC5, 0xFEC6, 0xFEC7, 0xFEC8), // ZAH
        '\u{0639}' => (ArabicJoin::Dual, 0xFEC9, 0xFECA, 0xFECB, 0xFECC), // AIN
        '\u{063A}' => (ArabicJoin::Dual, 0xFECD, 0xFECE, 0xFECF, 0xFED0), // GHAIN
        '\u{0640}' => (ArabicJoin::Dual, 0x0640, 0x0640, 0x0640, 0x0640), // TATWEEL
        '\u{0641}' => (ArabicJoin::Dual, 0xFED1, 0xFED2, 0xFED3, 0xFED4), // FEH
        '\u{0642}' => (ArabicJoin::Dual, 0xFED5, 0xFED6, 0xFED7, 0xFED8), // QAF
        '\u{0643}' => (ArabicJoin::Dual, 0xFED9, 0xFEDA, 0xFEDB, 0xFEDC), // KAF
        '\u{0644}' => (ArabicJoin::Dual, 0xFEDD, 0xFEDE, 0xFEDF, 0xFEE0), // LAM
        '\u{0645}' => (ArabicJoin::Dual, 0xFEE1, 0xFEE2, 0xFEE3, 0xFEE4), // MEEM
        '\u{0646}' => (ArabicJoin::Dual, 0xFEE5, 0xFEE6, 0xFEE7, 0xFEE8), // NOON
        '\u{0647}' => (ArabicJoin::Dual, 0xFEE9, 0xFEEA, 0xFEEB, 0xFEEC), // HEH
        '\u{0648}' => (ArabicJoin::Right, 0xFEED, 0xFEEE, 0, 0), // WAW
        '\u{0649}' => (ArabicJoin::Right, 0xFEEF, 0xFEF0, 0, 0), // ALEF MAKSURA
        '\u{064A}' => (ArabicJoin::Dual, 0xFEF1, 0xFEF2, 0xFEF3, 0xFEF4), // YEH
        _ => return None,
    })
}

fn arabic_join_type(c: char) -> ArabicJoin {
    if bidi_class(c) == BidiClass::Nsm {
        return ArabicJoin::Transparent;
    }
    arabic_forms(c).map_or(ArabicJoin::NonJoining, |f| f.0)
}

/// True if `s` contains any Arabic base letter in `U+0621..=U+064A`.
pub fn has_arabic_letters(s: &str) -> bool {
    s.chars().any(|c| ('\u{0621}'..='\u{064A}').contains(&c))
}

/// Return the contextual Presentation Form-B codepoint for `chars[idx]`, where
/// `chars` is in **visual left-to-right** order (so logical previous is `idx + 1`
/// and logical next is `idx - 1`) when `visual_rtl` is `true`, or in **logical**
/// order when `visual_rtl` is `false`.
///
/// Always returns `chars[idx]` unchanged for non-Arabic characters.
pub fn arabic_display_char(chars: &[char], idx: usize, visual_rtl: bool) -> char {
    let Some(&ch) = chars.get(idx) else {
        return '\0';
    };
    let Some((join, iso, fin, ini, med)) = arabic_forms(ch) else {
        return ch;
    };
    if join == ArabicJoin::NonJoining {
        return char::from_u32(iso).unwrap_or(ch);
    }

    // Find logical previous (skipping transparent combining marks).
    let prev_join = if visual_rtl {
        // Logical previous is to the RIGHT (higher index in visual order).
        let mut j = idx + 1;
        let mut found = ArabicJoin::NonJoining;
        while let Some(&pc) = chars.get(j) {
            let jt = arabic_join_type(pc);
            if jt != ArabicJoin::Transparent {
                found = jt;
                break;
            }
            j += 1;
        }
        found
    } else {
        // Logical previous is lower index.
        let mut found = ArabicJoin::NonJoining;
        let mut j = idx;
        while j > 0 {
            j -= 1;
            if let Some(&pc) = chars.get(j) {
                let jt = arabic_join_type(pc);
                if jt != ArabicJoin::Transparent {
                    found = jt;
                    break;
                }
            }
        }
        found
    };

    // Find logical next (skipping transparent combining marks).
    let next_join = if visual_rtl {
        // Logical next is to the LEFT (lower index in visual order).
        let mut found = ArabicJoin::NonJoining;
        let mut j = idx;
        while j > 0 {
            j -= 1;
            if let Some(&nc) = chars.get(j) {
                let jt = arabic_join_type(nc);
                if jt != ArabicJoin::Transparent {
                    found = jt;
                    break;
                }
            }
        }
        found
    } else {
        // Logical next is higher index.
        let mut j = idx + 1;
        let mut found = ArabicJoin::NonJoining;
        while let Some(&nc) = chars.get(j) {
            let jt = arabic_join_type(nc);
            if jt != ArabicJoin::Transparent {
                found = jt;
                break;
            }
            j += 1;
        }
        found
    };

    let connects_prev = prev_join == ArabicJoin::Dual;
    let connects_next =
        join == ArabicJoin::Dual && matches!(next_join, ArabicJoin::Dual | ArabicJoin::Right);

    let cp = match (connects_prev, connects_next) {
        (true, true) if med != 0 => med,
        (true, false) if fin != 0 => fin,
        (false, true) if ini != 0 => ini,
        _ => iso,
    };
    char::from_u32(cp).unwrap_or(ch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtl_hebrew_with_ltr_numbers_and_currency() {
        // Logical: "חשבונית 1,250.00 EUR"
        let s = "חשבונית 1,250.00 EUR";
        let vis = reorder_visual_str(s, true);
        // Per UAX #9: EUR (L, level 2) | ' ' (level 1) | 1,250.00 (EN, level 2) | ' ' | reversed Hebrew
        assert!(vis.starts_with("EUR 1,250.00 "), "got: {vis:?}");
        assert!(vis.ends_with("תינובשח"), "got: {vis:?}");
    }

    #[test]
    fn ltr_with_embedded_hebrew() {
        let s = "Hello שלום world";
        let vis = reorder_visual_str(s, false);
        assert_eq!(vis, "Hello םולש world");
    }

    #[test]
    fn rtl_mirrors_brackets() {
        let s = "שלום (123)";
        let vis = reorder_visual_str(s, true);
        assert_eq!(vis, "(123) םולש");
    }

    #[test]
    fn rtl_paired_bracket_n0_preserves_ltr_parenthesized_phrase() {
        let s = "Item 1 (Rightmost)";
        let vis = reorder_visual_str(s, true);
        assert_eq!(vis, "Item 1 (Rightmost)");
    }

    #[test]
    fn arabic_contextual_shaping_matches_logical_and_visual() {
        // Logical: "فاتورة" -> ف(init) ا(fin) ت(init) و(fin) ر(iso) ة(iso)
        let logical: Vec<char> = "فاتورة".chars().collect();
        let visual: Vec<char> = logical.iter().copied().rev().collect();
        for i in 0..logical.len() {
            let a = arabic_display_char(&logical, i, false);
            let b = arabic_display_char(&visual, logical.len() - 1 - i, true);
            assert_eq!(a, b, "mismatch at logical index {i}");
        }
        assert_eq!(arabic_display_char(&logical, 0, false), '\u{FED3}'); // initial FEH
        assert_eq!(arabic_display_char(&logical, 1, false), '\u{FE8E}'); // final ALEF
    }
}
