//! CSS value parsing: lengths, colors and helper tokenizers.

/// RGB color with components in 0..=1 (alpha already composited on white).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

impl Color {
    pub const BLACK: Color = Color {
        r: 0.0,
        g: 0.0,
        b: 0.0,
    };
    pub const WHITE: Color = Color {
        r: 1.0,
        g: 1.0,
        b: 1.0,
    };

    pub fn rgb8(r: u8, g: u8, b: u8) -> Color {
        Color {
            r: f64::from(r) / 255.0,
            g: f64::from(g) / 255.0,
            b: f64::from(b) / 255.0,
        }
    }

    fn with_alpha_on_white(self, a: f64) -> Color {
        let a = a.clamp(0.0, 1.0);
        Color {
            r: self.r * a + (1.0 - a),
            g: self.g * a + (1.0 - a),
            b: self.b * a + (1.0 - a),
        }
    }

    /// Apply CSS `filter: grayscale(amount)` (`0.0..=1.0`) using the W3C Filter Effects Level 1
    /// Rec. 709 color matrix.
    pub fn apply_grayscale(self, amount: f64) -> Color {
        let p = amount.clamp(0.0, 1.0);
        if p <= 1e-4 {
            return self;
        }
        let a = 1.0 - p;
        Color {
            r: ((0.2126 + 0.7874 * a) * self.r
                + (0.7152 - 0.7152 * a) * self.g
                + (0.0722 - 0.0722 * a) * self.b)
                .clamp(0.0, 1.0),
            g: ((0.2126 - 0.2126 * a) * self.r
                + (0.7152 + 0.2848 * a) * self.g
                + (0.0722 - 0.0722 * a) * self.b)
                .clamp(0.0, 1.0),
            b: ((0.2126 - 0.2126 * a) * self.r
                + (0.7152 - 0.7152 * a) * self.g
                + (0.0722 + 0.9278 * a) * self.b)
                .clamp(0.0, 1.0),
        }
    }
}

/// A specified length before resolution against a containing block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Len {
    Auto,
    Pt(f64),
    Percent(f64),
    /// Linear combination `base * pct / 100.0 + pt` produced by CSS `calc(...)`.
    Calc {
        pct: f64,
        pt: f64,
    },
}

impl Len {
    pub fn resolve(self, base: f64) -> Option<f64> {
        match self {
            Len::Auto => None,
            Len::Pt(v) => Some(v),
            Len::Percent(p) => Some(base * p / 100.0),
            Len::Calc { pct, pt } => Some(base * pct / 100.0 + pt),
        }
    }

    pub fn resolve_or(self, base: f64, default: f64) -> f64 {
        self.resolve(base).unwrap_or(default)
    }

    pub fn is_auto(self) -> bool {
        matches!(self, Len::Auto)
    }
}

pub const PX: f64 = 0.75;
pub const MM: f64 = 72.0 / 25.4;

/// Maximum parenthesis / nested `calc()` depth accepted by the expression parser.
const MAX_CALC_DEPTH: usize = 32;

#[derive(Debug, Clone, Copy)]
enum CalcVal {
    Number(f64),
    Length { pct: f64, pt: f64 },
}

struct CalcParser<'a> {
    bytes: &'a [u8],
    src: &'a str,
    pos: usize,
    em: f64,
    rem: f64,
}

impl<'a> CalcParser<'a> {
    fn new(src: &'a str, em: f64, rem: f64) -> Self {
        Self {
            bytes: src.as_bytes(),
            src,
            pos: 0,
            em,
            rem,
        }
    }

    fn skip_ws(&mut self) -> bool {
        let start = self.pos;
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
        self.pos > start
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_sum(&mut self, depth: usize) -> Option<CalcVal> {
        if depth > MAX_CALC_DEPTH {
            return None;
        }
        let mut lhs = self.parse_product(depth)?;
        loop {
            let ws_before = self.skip_ws();
            let op = match self.peek() {
                Some(b'+') => b'+',
                Some(b'-') => b'-',
                _ => break,
            };
            // CSS Values & Units Level 3: `+` and `-` must be surrounded by whitespace.
            if !ws_before {
                return None;
            }
            self.pos += 1;
            let ws_after = self.skip_ws();
            if !ws_after {
                return None;
            }
            let rhs = self.parse_product(depth)?;
            lhs = match (lhs, rhs) {
                (CalcVal::Length { pct: p1, pt: t1 }, CalcVal::Length { pct: p2, pt: t2 }) => {
                    let (pct, pt) = if op == b'+' {
                        (p1 + p2, t1 + t2)
                    } else {
                        (p1 - p2, t1 - t2)
                    };
                    if !pct.is_finite() || !pt.is_finite() {
                        return None;
                    }
                    CalcVal::Length { pct, pt }
                }
                (CalcVal::Number(a), CalcVal::Number(b)) => {
                    let v = if op == b'+' { a + b } else { a - b };
                    if !v.is_finite() {
                        return None;
                    }
                    CalcVal::Number(v)
                }
                _ => return None,
            };
        }
        Some(lhs)
    }

    fn parse_product(&mut self, depth: usize) -> Option<CalcVal> {
        if depth > MAX_CALC_DEPTH {
            return None;
        }
        let mut lhs = self.parse_primary(depth)?;
        loop {
            let saved = self.pos;
            self.skip_ws();
            let op = match self.peek() {
                Some(b'*') => b'*',
                Some(b'/') => b'/',
                _ => {
                    self.pos = saved;
                    break;
                }
            };
            self.pos += 1;
            self.skip_ws();
            let rhs = self.parse_primary(depth)?;
            lhs = match (op, lhs, rhs) {
                (b'*', CalcVal::Number(a), CalcVal::Number(b)) => {
                    let v = a * b;
                    if !v.is_finite() {
                        return None;
                    }
                    CalcVal::Number(v)
                }
                (b'*', CalcVal::Length { pct, pt }, CalcVal::Number(n))
                | (b'*', CalcVal::Number(n), CalcVal::Length { pct, pt }) => {
                    let (pct, pt) = (pct * n, pt * n);
                    if !pct.is_finite() || !pt.is_finite() {
                        return None;
                    }
                    CalcVal::Length { pct, pt }
                }
                (b'/', CalcVal::Number(a), CalcVal::Number(b)) => {
                    if b == 0.0 {
                        return None;
                    }
                    let v = a / b;
                    if !v.is_finite() {
                        return None;
                    }
                    CalcVal::Number(v)
                }
                (b'/', CalcVal::Length { pct, pt }, CalcVal::Number(n)) => {
                    if n == 0.0 {
                        return None;
                    }
                    let (pct, pt) = (pct / n, pt / n);
                    if !pct.is_finite() || !pt.is_finite() {
                        return None;
                    }
                    CalcVal::Length { pct, pt }
                }
                _ => return None,
            };
        }
        Some(lhs)
    }

    fn parse_primary(&mut self, depth: usize) -> Option<CalcVal> {
        if depth > MAX_CALC_DEPTH {
            return None;
        }
        self.skip_ws();
        // Nested `calc(...)`
        if self
            .src
            .get(self.pos..)
            .is_some_and(|s| s.starts_with("calc("))
        {
            self.pos += 5;
            let v = self.parse_sum(depth + 1)?;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return None;
            }
            self.pos += 1;
            return Some(v);
        }
        // Parenthesized sub-expression `(...)`
        if self.peek() == Some(b'(') {
            self.pos += 1;
            let v = self.parse_sum(depth + 1)?;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return None;
            }
            self.pos += 1;
            return Some(v);
        }
        // Unary sign + number + optional unit / `%`
        let start = self.pos;
        if matches!(self.peek(), Some(b'+') | Some(b'-')) {
            self.pos += 1;
        }
        let mut saw_digit = false;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            saw_digit = true;
            self.pos += 1;
        }
        if self.peek() == Some(b'.')
            && self
                .bytes
                .get(self.pos + 1)
                .is_some_and(|b| b.is_ascii_digit())
        {
            self.pos += 1;
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                saw_digit = true;
                self.pos += 1;
            }
        }
        if !saw_digit {
            return None;
        }
        // Optional scientific exponent only when followed by digit or +/- digit (not `em`/`ex`).
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            let exp_start = self.pos;
            let mut j = exp_start + 1;
            if matches!(self.bytes.get(j), Some(b'+') | Some(b'-')) {
                j += 1;
            }
            if self.bytes.get(j).is_some_and(|b| b.is_ascii_digit()) {
                j += 1;
                while self.bytes.get(j).is_some_and(|b| b.is_ascii_digit()) {
                    j += 1;
                }
                self.pos = j;
            }
        }
        let num_str = self.src.get(start..self.pos)?;
        let num: f64 = num_str.parse().ok()?;
        if !num.is_finite() {
            return None;
        }
        if self.peek() == Some(b'%') {
            self.pos += 1;
            return Some(CalcVal::Length { pct: num, pt: 0.0 });
        }
        let unit_start = self.pos;
        while self.peek().is_some_and(|b| b.is_ascii_alphabetic()) {
            self.pos += 1;
        }
        let unit = self.src.get(unit_start..self.pos)?;
        if unit.is_empty() {
            return Some(CalcVal::Number(num));
        }
        let pt = length_unit_to_pt(num, unit, self.em, self.rem)?;
        Some(CalcVal::Length { pct: 0.0, pt })
    }
}

fn length_unit_to_pt(num: f64, unit: &str, em: f64, rem: f64) -> Option<f64> {
    let pt = match unit {
        "px" => num * PX,
        "pt" => num,
        "pc" => num * 12.0,
        "in" => num * 72.0,
        "cm" => num * 72.0 / 2.54,
        "mm" => num * MM,
        "q" => num * MM / 4.0,
        "em" => num * em,
        "rem" => num * rem,
        "ex" => num * em * 0.5,
        "ch" => num * em * 0.5,
        _ => return None,
    };
    pt.is_finite().then_some(pt)
}

fn parse_calc(inner: &str, em: f64, rem: f64) -> Option<Len> {
    let mut p = CalcParser::new(inner, em, rem);
    let val = p.parse_sum(0)?;
    p.skip_ws();
    if p.pos != p.bytes.len() {
        return None;
    }
    match val {
        CalcVal::Length { pct, pt } if pct.is_finite() && pt.is_finite() => {
            if pct.abs() < 1e-12 {
                Some(Len::Pt(pt))
            } else if pt.abs() < 1e-12 {
                Some(Len::Percent(pct))
            } else {
                Some(Len::Calc { pct, pt })
            }
        }
        _ => None,
    }
}

/// Parse a length. `em` is the font size (pt) used for `em`/`ex`/`ch`,
/// `rem` the root font size.
pub fn parse_length(v: &str, em: f64, rem: f64) -> Option<Len> {
    let v = v.trim().to_ascii_lowercase();
    if v == "auto" {
        return Some(Len::Auto);
    }
    if let Some(inner) = v.strip_prefix("calc(").and_then(|s| s.strip_suffix(')')) {
        return parse_calc(inner, em, rem);
    }
    if let Some(p) = v.strip_suffix('%') {
        return p
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|x| x.is_finite())
            .map(Len::Percent);
    }
    let split = v
        .char_indices()
        .find(|(_, c)| c.is_ascii_alphabetic())
        .map_or(v.len(), |(i, _)| i);
    let num: f64 = v.get(..split)?.trim().parse().ok()?;
    if !num.is_finite() {
        return None;
    }
    let unit = v.get(split..).unwrap_or("");
    let pt = if unit.is_empty() {
        if num == 0.0 {
            0.0
        } else {
            // Unitless non-zero lengths are invalid in standards mode.
            return None;
        }
    } else {
        length_unit_to_pt(num, unit, em, rem)?
    };
    Some(Len::Pt(pt))
}

/// Split a value into whitespace-separated components, keeping function
/// arguments (`rgb(1, 2, 3)`) and quoted strings together.
pub fn split_components(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for ch in v.chars() {
        if let Some(q) = quote {
            cur.push(ch);
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                cur.push(ch);
            }
            '(' => {
                depth += 1;
                cur.push(ch);
            }
            ')' => {
                depth -= 1;
                cur.push(ch);
            }
            c if c.is_whitespace() && depth <= 0 => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Split a value on top-level commas (outside parentheses and quotes).
pub fn split_commas(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for ch in v.chars() {
        if let Some(q) = quote {
            cur.push(ch);
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                cur.push(ch);
            }
            '(' => {
                depth += 1;
                cur.push(ch);
            }
            ')' => {
                depth -= 1;
                cur.push(ch);
            }
            ',' if depth <= 0 => {
                out.push(std::mem::take(&mut cur));
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() || !out.is_empty() {
        out.push(cur);
    }
    out
}

/// Parse a CSS angle (`deg`, `rad`, `grad`, `turn`, or `0`) into degrees.
pub fn parse_angle_deg(v: &str) -> Option<f64> {
    let s = v.trim().to_ascii_lowercase();
    if s == "0" {
        return Some(0.0);
    }
    if let Some(n) = s.strip_suffix("deg") {
        let val: f64 = n.trim().parse().ok()?;
        return val.is_finite().then_some(val);
    }
    if let Some(n) = s.strip_suffix("rad") {
        let val: f64 = n.trim().parse().ok()?;
        return val.is_finite().then_some(val.to_degrees());
    }
    if let Some(n) = s.strip_suffix("grad") {
        let val: f64 = n.trim().parse().ok()?;
        return val.is_finite().then_some(val * 0.9);
    }
    if let Some(n) = s.strip_suffix("turn") {
        let val: f64 = n.trim().parse().ok()?;
        return val.is_finite().then_some(val * 360.0);
    }
    None
}

fn hex_digit(c: u8) -> Option<u8> {
    (c as char).to_digit(16).and_then(|d| u8::try_from(d).ok())
}

fn parse_channel(s: &str) -> Option<f64> {
    let s = s.trim();
    if let Some(p) = s.strip_suffix('%') {
        let v: f64 = p.trim().parse().ok()?;
        return Some((v / 100.0).clamp(0.0, 1.0));
    }
    let v: f64 = s.parse().ok()?;
    if !v.is_finite() {
        return None;
    }
    Some((v / 255.0).clamp(0.0, 1.0))
}

fn parse_alpha(s: &str) -> Option<f64> {
    let s = s.trim();
    if let Some(p) = s.strip_suffix('%') {
        let v: f64 = p.trim().parse().ok()?;
        return Some((v / 100.0).clamp(0.0, 1.0));
    }
    let v: f64 = s.parse().ok()?;
    if !v.is_finite() {
        return None;
    }
    Some(v.clamp(0.0, 1.0))
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> Color {
    let h = ((h % 360.0) + 360.0) % 360.0 / 360.0;
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let f = |t: f64| {
        let t = if t < 0.0 {
            t + 1.0
        } else if t > 1.0 {
            t - 1.0
        } else {
            t
        };
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    Color {
        r: f(h + 1.0 / 3.0),
        g: f(h),
        b: f(h - 1.0 / 3.0),
    }
}

/// Parse a CSS color preserving its alpha channel in `0.0..=1.0`.
/// `None` = invalid; `Some(None)` = fully transparent (`alpha == 0`).
pub fn parse_color_alpha(v: &str, current: Color) -> Option<Option<(Color, f64)>> {
    let v = v.trim().to_ascii_lowercase();
    if v == "transparent" {
        return Some(None);
    }
    if v == "currentcolor" {
        return Some(Some((current, 1.0)));
    }
    if let Some(hex) = v.strip_prefix('#') {
        let b = hex.as_bytes();
        let digits: Option<Vec<u8>> = b.iter().map(|c| hex_digit(*c)).collect();
        let d = digits?;
        let get = |i: usize| d.get(i).copied().unwrap_or(0);
        let (r, g, bl, a) = match d.len() {
            3 => (get(0) * 17, get(1) * 17, get(2) * 17, 255),
            4 => (get(0) * 17, get(1) * 17, get(2) * 17, get(3) * 17),
            6 => (
                get(0) * 16 + get(1),
                get(2) * 16 + get(3),
                get(4) * 16 + get(5),
                255,
            ),
            8 => (
                get(0) * 16 + get(1),
                get(2) * 16 + get(3),
                get(4) * 16 + get(5),
                get(6) * 16 + get(7),
            ),
            _ => return None,
        };
        let c = Color::rgb8(r, g, bl);
        if a == 0 {
            return Some(None);
        }
        return Some(Some((c, f64::from(a) / 255.0)));
    }
    if let Some(open) = v.find('(') {
        let func = v.get(..open).unwrap_or("").trim();
        let inner = v.get(open + 1..)?.strip_suffix(')')?;
        let (main, slash_alpha) = match inner.split_once('/') {
            Some((m, a)) => (m, Some(a)),
            None => (inner, None),
        };
        let parts: Vec<&str> = if main.contains(',') {
            main.split(',').map(str::trim).collect()
        } else {
            main.split_whitespace().collect()
        };
        let alpha = match (slash_alpha, parts.get(3)) {
            (Some(a), _) => parse_alpha(a)?,
            (None, Some(a)) => parse_alpha(a)?,
            _ => 1.0,
        };
        let c = match func {
            "rgb" | "rgba" => Color {
                r: parse_channel(parts.first()?)?,
                g: parse_channel(parts.get(1)?)?,
                b: parse_channel(parts.get(2)?)?,
            },
            "hsl" | "hsla" => {
                let h: f64 = parts.first()?.trim_end_matches("deg").parse().ok()?;
                let s: f64 = parts.get(1)?.trim_end_matches('%').parse().ok()?;
                let l: f64 = parts.get(2)?.trim_end_matches('%').parse().ok()?;
                if !(h.is_finite() && s.is_finite() && l.is_finite()) {
                    return None;
                }
                hsl_to_rgb(h, (s / 100.0).clamp(0.0, 1.0), (l / 100.0).clamp(0.0, 1.0))
            }
            _ => return None,
        };
        if alpha <= 0.0 {
            return Some(None);
        }
        return Some(Some((c, alpha)));
    }
    named_color(&v).map(|c| Some((c, 1.0)))
}

/// Parse a CSS color (alpha pre-composited onto white). `None` = invalid; `Some(None)` = transparent.
pub fn parse_color(v: &str, current: Color) -> Option<Option<Color>> {
    parse_color_alpha(v, current).map(|opt| opt.map(|(c, a)| c.with_alpha_on_white(a)))
}

fn named_color(name: &str) -> Option<Color> {
    let idx = NAMED_COLORS.binary_search_by(|(n, _)| n.cmp(&name)).ok()?;
    let (_, hex) = NAMED_COLORS.get(idx)?;
    let r = ((hex >> 16) & 0xff) as u8;
    let g = ((hex >> 8) & 0xff) as u8;
    let b = (hex & 0xff) as u8;
    Some(Color::rgb8(r, g, b))
}

/// CSS named colors (sorted for binary search).
const NAMED_COLORS: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("black", 0x000000),
    ("blanchedalmond", 0xffebcd),
    ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("navy", 0x000080),
    ("oldlace", 0xfdf5e6),
    ("olive", 0x808000),
    ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_colors_sorted() {
        let mut v = NAMED_COLORS.to_vec();
        v.sort_by(|a, b| a.0.cmp(b.0));
        assert_eq!(v, NAMED_COLORS.to_vec());
    }

    #[test]
    fn parses_colors() {
        let red = Some(Some(Color::rgb8(255, 0, 0)));
        assert_eq!(parse_color("#f00", Color::BLACK), red);
        assert_eq!(parse_color("#FF0000", Color::BLACK), red);
        assert_eq!(parse_color("rgb(255, 0, 0)", Color::BLACK), red);
        assert_eq!(parse_color("rgb(255 0 0)", Color::BLACK), red);
        assert_eq!(parse_color("Red", Color::BLACK), red);
        assert_eq!(parse_color("transparent", Color::BLACK), Some(None));
        assert_eq!(parse_color("#zzz", Color::BLACK), None);
        assert_eq!(parse_color("nonsense", Color::BLACK), None);
        let half = parse_color("rgba(0,0,0,0.5)", Color::BLACK);
        assert!(matches!(half, Some(Some(c)) if (c.r - 0.5).abs() < 1e-9));
    }

    #[test]
    fn parses_lengths() {
        assert_eq!(parse_length("10px", 12.0, 12.0), Some(Len::Pt(7.5)));
        assert_eq!(parse_length("1in", 12.0, 12.0), Some(Len::Pt(72.0)));
        assert_eq!(parse_length("2em", 10.0, 12.0), Some(Len::Pt(20.0)));
        assert_eq!(parse_length("50%", 10.0, 12.0), Some(Len::Percent(50.0)));
        assert_eq!(parse_length("auto", 10.0, 12.0), Some(Len::Auto));
        assert!(
            matches!(parse_length("25.4mm", 1.0, 1.0), Some(Len::Pt(v)) if (v - 72.0).abs() < 1e-9)
        );
        assert_eq!(parse_length("abc", 1.0, 1.0), None);
    }

    #[test]
    fn parses_calc_lengths_and_rejects_invalid() {
        assert_eq!(
            parse_length("calc(10px + 20px)", 12.0, 12.0),
            Some(Len::Pt(22.5))
        );
        assert_eq!(
            parse_length("calc(2em + 4pt)", 10.0, 12.0),
            Some(Len::Pt(24.0))
        );
        assert_eq!(
            parse_length("calc(50% + 25%)", 12.0, 12.0),
            Some(Len::Percent(75.0))
        );
        let c = parse_length("calc(100% - 24pt)", 12.0, 12.0);
        assert_eq!(
            c,
            Some(Len::Calc {
                pct: 100.0,
                pt: -24.0
            })
        );
        assert_eq!(c.and_then(|l| l.resolve(400.0)), Some(376.0));
        let nested = parse_length("calc((100% - 16pt) / 2)", 12.0, 12.0);
        assert_eq!(nested.and_then(|l| l.resolve(216.0)), Some(100.0));
        let double_calc = parse_length("calc(calc(50% + 10pt) * 2)", 12.0, 12.0);
        assert_eq!(double_calc.and_then(|l| l.resolve(200.0)), Some(220.0));

        // Invalid calc() forms must return None without panicking.
        assert_eq!(parse_length("calc(10px / 0)", 12.0, 12.0), None);
        assert_eq!(parse_length("calc(10px * 10px)", 12.0, 12.0), None);
        assert_eq!(parse_length("calc(10px / 2px)", 12.0, 12.0), None);
        assert_eq!(parse_length("calc(10px + 5)", 12.0, 12.0), None);
        assert_eq!(parse_length("calc(100%-20px)", 12.0, 12.0), None);
        assert_eq!(parse_length("calc(1e308pt + 1e308pt)", 12.0, 12.0), None);
        let deep = format!("calc({}10px{})", "(".repeat(100), ")".repeat(100));
        assert_eq!(parse_length(&deep, 12.0, 12.0), None);
    }
}
