//! CSS stylesheet parser: style rules with selector lists and specificity,
//! declarations with `!important`, `@media` (print/all honoured, screen
//! dropped), and `@page` rules including margin-box at-rules such as
//! `@bottom-center { content: "Page " counter(page) }`.

use std::collections::BTreeMap;

use crate::dom::{Document, NodeId};

#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
    pub name: String,
    pub value: String,
    pub important: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Specificity(pub u32, pub u32, pub u32);

#[derive(Debug, Clone, PartialEq)]
pub enum Combinator {
    Descendant,
    Child,
    Adjacent,
    Sibling,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AttrOp {
    Exists,
    Equals(String),
    Contains(String),
    Prefix(String),
    Suffix(String),
    Word(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pseudo {
    Root,
    FirstChild,
    LastChild,
    OnlyChild,
    NthChild(i32, i32),
    NthLastChild(i32, i32),
    Not(Box<Compound>),
    /// Unsupported or dynamic pseudo-class/element: never matches.
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PseudoElement {
    Before,
    After,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Compound {
    pub tag: Option<String>,
    pub ids: Vec<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<(String, AttrOp)>,
    pub pseudos: Vec<Pseudo>,
    pub pseudo_element: Option<PseudoElement>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Selector {
    /// Rightmost compound first; each entry carries the combinator that links
    /// it to the next (leftward) compound.
    pub parts: Vec<(Compound, Option<Combinator>)>,
    pub specificity: Specificity,
    pub pseudo_element: Option<PseudoElement>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StyleRule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<Declaration>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PageRule {
    /// Page selector such as `:first` (empty for the default page).
    pub selector: String,
    pub declarations: Vec<Declaration>,
    /// `(box name, declarations)`, e.g. `("bottom-center", [...])`.
    pub margin_boxes: Vec<(String, Vec<Declaration>)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FontFaceRule {
    pub family: String,
    pub src: String,
    /// All `url(...)` candidates from `src:` in declaration order (fallback list).
    pub srcs: Vec<String>,
    pub bold: bool,
    pub italic: bool,
}

/// W3C CSS Counter Styles Level 3 `system` algorithm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CounterSystem {
    Cyclic,
    Numeric,
    Alphabetic,
    Symbolic,
    Fixed(i64),
    Additive,
    Extends(String),
}

/// Parsed CSS `@counter-style <name> { ... }` rule (CSS Counter Styles Level 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CounterStyleRule {
    pub name: String,
    pub system: CounterSystem,
    pub symbols: Vec<String>,
    pub additive_symbols: Vec<(i64, String)>,
    pub prefix: Option<String>,
    pub suffix: Option<String>,
    pub negative: Option<(String, String)>,
    pub pad: Option<(usize, String)>,
    pub fallback: Option<String>,
    pub range: Option<(Option<i64>, Option<i64>)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stylesheet {
    pub rules: Vec<StyleRule>,
    pub pages: Vec<PageRule>,
    pub font_faces: Vec<FontFaceRule>,
    pub counter_styles: BTreeMap<String, CounterStyleRule>,
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(s) = rest.find("/*") {
        out.push_str(rest.get(..s).unwrap_or(""));
        match rest.get(s + 2..).and_then(|r| r.find("*/")) {
            Some(e) => rest = rest.get(s + 2 + e + 2..).unwrap_or(""),
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Find the index of the `}` matching the `{` at `open` (byte index), honouring
/// strings and nested blocks.
fn matching_brace(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let bytes = s.as_bytes();
    let mut i = open;
    while let Some(&b) = bytes.get(i) {
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// Split on a byte separator at nesting depth 0, outside strings/parens.
fn split_top(s: &str, sep: u8) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut start = 0;
    let bytes = s.as_bytes();
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
        } else {
            match b {
                b'"' | b'\'' => quote = Some(b),
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                _ if b == sep && depth <= 0 => {
                    out.push(s.get(start..i).unwrap_or(""));
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    out.push(s.get(start..).unwrap_or(""));
    out
}

pub fn parse_declarations(block: &str) -> Vec<Declaration> {
    let mut out = Vec::new();
    for part in split_top(block, b';') {
        let Some(colon) = part.find(':') else {
            continue;
        };
        let name = part.get(..colon).unwrap_or("").trim();
        let mut value = part.get(colon + 1..).unwrap_or("").trim().to_string();
        if name.is_empty() || name.contains(|c: char| c.is_whitespace() || c == '{' || c == '}') {
            continue;
        }
        let mut important = false;
        if let Some(bang) = value.to_ascii_lowercase().rfind("!important") {
            if value
                .get(bang + "!important".len()..)
                .is_some_and(|t| t.trim().is_empty())
            {
                important = true;
                value = value.get(..bang).unwrap_or("").trim().to_string();
            }
        }
        let name = if name.starts_with("--") {
            name.to_string()
        } else {
            name.to_ascii_lowercase()
        };
        if value.is_empty() && !name.starts_with("--") {
            continue;
        }
        out.push(Declaration {
            name,
            value,
            important,
        });
    }
    out
}

fn parse_nth(arg: &str) -> Option<(i32, i32)> {
    let a = arg.trim().to_ascii_lowercase().replace(' ', "");
    match a.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    if let Some(npos) = a.find('n') {
        let coef = a.get(..npos).unwrap_or("");
        let step = match coef {
            "" | "+" => 1,
            "-" => -1,
            c => c.parse().ok()?,
        };
        let rest = a.get(npos + 1..).unwrap_or("");
        let off = if rest.is_empty() {
            0
        } else {
            rest.parse().ok()?
        };
        Some((step, off))
    } else {
        a.parse().ok().map(|b| (0, b))
    }
}

fn ident_end(s: &str) -> usize {
    s.char_indices()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '-' || *c == '_' || !c.is_ascii()))
        .map_or(s.len(), |(i, _)| i)
}

/// Maximum `:not()` nesting depth accepted by the parser (deeper selectors are invalid and
/// dropped, preventing stack exhaustion on adversarial `:not(:not(:not(...)))` chains).
const MAX_NOT_NESTING: usize = 16;
/// Maximum number of compound selectors in one complex selector.
const MAX_SELECTOR_COMPOUNDS: usize = 256;

fn parse_compound(s: &str) -> Option<Compound> {
    parse_compound_depth(s, 0)
}

fn parse_compound_depth(s: &str, depth: usize) -> Option<Compound> {
    if depth > MAX_NOT_NESTING {
        return None;
    }
    let mut c = Compound::default();
    let mut rest = s;
    if rest.starts_with('*') {
        rest = rest.get(1..).unwrap_or("");
    } else {
        let e = ident_end(rest);
        if e > 0 {
            c.tag = Some(rest.get(..e).unwrap_or("").to_ascii_lowercase());
            rest = rest.get(e..).unwrap_or("");
        }
    }
    while !rest.is_empty() {
        let first = rest.chars().next()?;
        match first {
            '.' | '#' => {
                let body = rest.get(1..).unwrap_or("");
                let e = ident_end(body);
                if e == 0 {
                    return None;
                }
                let name = body.get(..e).unwrap_or("").to_string();
                if first == '.' {
                    c.classes.push(name);
                } else {
                    c.ids.push(name);
                }
                rest = body.get(e..).unwrap_or("");
            }
            '[' => {
                let close = rest.find(']')?;
                let inner = rest.get(1..close).unwrap_or("").trim();
                rest = rest.get(close + 1..).unwrap_or("");
                let ops = ["~=", "^=", "$=", "*=", "|=", "="];
                let mut parsed = None;
                for op in ops {
                    if let Some(p) = inner.find(op) {
                        let name = inner.get(..p).unwrap_or("").trim().to_ascii_lowercase();
                        let val = inner
                            .get(p + op.len()..)
                            .unwrap_or("")
                            .trim()
                            .trim_matches(|c| c == '"' || c == '\'')
                            .to_string();
                        let aop = match op {
                            "~=" => AttrOp::Word(val),
                            "^=" => AttrOp::Prefix(val),
                            "$=" => AttrOp::Suffix(val),
                            "*=" => AttrOp::Contains(val),
                            "|=" => AttrOp::Prefix(val),
                            _ => AttrOp::Equals(val),
                        };
                        parsed = Some((name, aop));
                        break;
                    }
                }
                c.attrs
                    .push(parsed.unwrap_or_else(|| (inner.to_ascii_lowercase(), AttrOp::Exists)));
            }
            ':' => {
                let is_element = rest.starts_with("::");
                let body = rest.trim_start_matches(':');
                let e = ident_end(body);
                let name = body.get(..e).unwrap_or("").to_ascii_lowercase();
                rest = body.get(e..).unwrap_or("");
                let mut arg = None;
                if rest.starts_with('(') {
                    let mut depth = 0;
                    let mut close = None;
                    for (i, ch) in rest.char_indices() {
                        if ch == '(' {
                            depth += 1;
                        } else if ch == ')' {
                            depth -= 1;
                            if depth == 0 {
                                close = Some(i);
                                break;
                            }
                        }
                    }
                    let close = close?;
                    arg = Some(rest.get(1..close).unwrap_or("").to_string());
                    rest = rest.get(close + 1..).unwrap_or("");
                }
                if (name == "before" || name == "after") && arg.is_none() {
                    c.pseudo_element = Some(if name == "before" {
                        PseudoElement::Before
                    } else {
                        PseudoElement::After
                    });
                    continue;
                }
                let p = if is_element {
                    Pseudo::Never
                } else {
                    match (name.as_str(), arg) {
                        ("root", None) => Pseudo::Root,
                        ("first-child", None) => Pseudo::FirstChild,
                        ("last-child", None) => Pseudo::LastChild,
                        ("only-child", None) => Pseudo::OnlyChild,
                        ("nth-child", Some(a)) => match parse_nth(&a) {
                            Some((x, y)) => Pseudo::NthChild(x, y),
                            None => return None,
                        },
                        ("nth-last-child", Some(a)) => match parse_nth(&a) {
                            Some((x, y)) => Pseudo::NthLastChild(x, y),
                            None => return None,
                        },
                        ("not", Some(a)) => {
                            Pseudo::Not(Box::new(parse_compound_depth(a.trim(), depth + 1)?))
                        }
                        ("link" | "visited" | "hover" | "active" | "focus", None) => Pseudo::Never,
                        _ => Pseudo::Never,
                    }
                };
                c.pseudos.push(p);
            }
            _ => return None,
        }
    }
    Some(c)
}

fn compound_specificity(c: &Compound) -> Specificity {
    let mut s = Specificity(c.ids.len() as u32, 0, 0);
    s.1 += (c.classes.len() + c.attrs.len()) as u32;
    for p in &c.pseudos {
        match p {
            Pseudo::Not(inner) => {
                let i = compound_specificity(inner);
                s.0 = s.0.saturating_add(i.0);
                s.1 = s.1.saturating_add(i.1);
                s.2 = s.2.saturating_add(i.2);
            }
            _ => s.1 = s.1.saturating_add(1),
        }
    }
    if c.tag.is_some() {
        s.2 += 1;
    }
    if c.pseudo_element.is_some() {
        s.2 += 1;
    }
    s
}

pub fn parse_selector(text: &str) -> Option<Selector> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    // Tokenize into compounds and combinators.
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut depth = 0;
    let mut bracket = false;
    let mut pending_ws = false;
    for ch in text.chars() {
        if bracket {
            cur.push(ch);
            if ch == ']' {
                bracket = false;
            }
            continue;
        }
        if depth > 0 {
            cur.push(ch);
            if ch == '(' {
                depth += 1;
            } else if ch == ')' {
                depth -= 1;
            }
            continue;
        }
        match ch {
            '[' => {
                if pending_ws && !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                    tokens.push(" ".into());
                }
                pending_ws = false;
                bracket = true;
                cur.push(ch);
            }
            '(' => {
                depth += 1;
                cur.push(ch);
            }
            '>' | '+' | '~' => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
                pending_ws = false;
                tokens.push(ch.to_string());
            }
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                    pending_ws = true;
                }
            }
            _ => {
                if pending_ws {
                    if let Some(last) = tokens.last() {
                        if !matches!(last.as_str(), ">" | "+" | "~" | " ") {
                            tokens.push(" ".into());
                        }
                    }
                    pending_ws = false;
                }
                cur.push(ch);
            }
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    let mut compounds: Vec<Compound> = Vec::new();
    let mut combs: Vec<Combinator> = Vec::new();
    let mut expect_compound = true;
    for t in tokens {
        let comb = match t.as_str() {
            " " => Some(Combinator::Descendant),
            ">" => Some(Combinator::Child),
            "+" => Some(Combinator::Adjacent),
            "~" => Some(Combinator::Sibling),
            _ => None,
        };
        match comb {
            Some(c) => {
                if expect_compound {
                    return None;
                }
                combs.push(c);
                expect_compound = true;
            }
            None => {
                if !expect_compound {
                    combs.push(Combinator::Descendant);
                }
                compounds.push(parse_compound(&t)?);
                expect_compound = false;
            }
        }
    }
    if expect_compound || compounds.is_empty() || compounds.len() > MAX_SELECTOR_COMPOUNDS {
        return None;
    }
    let mut spec = Specificity(0, 0, 0);
    for c in &compounds {
        let s = compound_specificity(c);
        spec.0 += s.0;
        spec.1 += s.1;
        spec.2 += s.2;
    }
    let n = compounds.len();
    let pseudo_element = compounds.last().and_then(|c| c.pseudo_element);
    if compounds
        .iter()
        .take(n.saturating_sub(1))
        .any(|c| c.pseudo_element.is_some())
    {
        return None;
    }
    let mut parts = Vec::with_capacity(n);
    for (i, c) in compounds.into_iter().enumerate().rev() {
        let comb = if i == 0 {
            None
        } else {
            combs.get(i - 1).cloned()
        };
        parts.push((c, comb));
    }
    Some(Selector {
        parts,
        specificity: spec,
        pseudo_element,
    })
}

fn eval_media_feature(feat: &str) -> bool {
    let inner = feat
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .trim();
    if let Some((name, val)) = inner.split_once(':') {
        let n = name.trim();
        let v = val.trim();
        match n {
            "prefers-color-scheme" => v == "light",
            "color-gamut" => v == "srgb",
            "hover" => v == "none",
            _ => true,
        }
    } else {
        !matches!(inner, "monochrome")
    }
}

fn media_applies(query: &str) -> bool {
    let q = query.to_ascii_lowercase();
    let q = q.trim();
    if q.is_empty() {
        return true;
    }
    q.split(',').any(|raw| {
        let mut m = raw.trim();
        let negated = if let Some(rest) = m.strip_prefix("not ") {
            m = rest.trim_start();
            true
        } else {
            false
        };
        if let Some(rest) = m.strip_prefix("only ") {
            m = rest.trim_start();
        }
        let base = m.split_whitespace().next().unwrap_or("");
        let type_hit = if base.starts_with('(') {
            true
        } else {
            matches!(base, "print" | "all")
        };
        let features_hit = if !type_hit {
            false
        } else {
            // Check any parenthesized media features joined by `and`.
            let mut ok = true;
            let mut scan = m;
            while let Some(open) = scan.find('(') {
                let after = scan.get(open..).unwrap_or("");
                if let Some(close) = after.find(')') {
                    let feat = after.get(..=close).unwrap_or("");
                    if !eval_media_feature(feat) {
                        ok = false;
                        break;
                    }
                    scan = after.get(close + 1..).unwrap_or("");
                } else {
                    break;
                }
            }
            ok
        };
        features_hit != negated
    })
}

/// Extract all `url(...)` targets from a CSS value (quote-aware so `data:` URIs
/// containing special characters are preserved intact).
pub fn extract_all_urls(val: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = val;
    while let Some(pos) = rest.to_ascii_lowercase().find("url(") {
        let after = rest.get(pos + 4..).unwrap_or("");
        let mut close = None;
        let mut quote: Option<char> = None;
        let mut escaped = false;
        for (i, ch) in after.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if let Some(q) = quote {
                if ch == '\\' {
                    escaped = true;
                } else if ch == q {
                    quote = None;
                }
                continue;
            }
            match ch {
                '"' | '\'' => quote = Some(ch),
                ')' => {
                    close = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let Some(close) = close else {
            break;
        };
        let raw = after
            .get(..close)
            .unwrap_or("")
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .trim();
        if !raw.is_empty() {
            out.push(raw.to_string());
        }
        rest = after.get(close + 1..).unwrap_or("");
    }
    out
}

pub fn extract_first_url(val: &str) -> Option<String> {
    extract_all_urls(val).into_iter().next()
}

fn unescape_css_quoted_token(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.peek().copied() {
            None => break,
            Some(h) if h.is_ascii_hexdigit() => {
                let mut hex = String::new();
                for _ in 0..6 {
                    if let Some(&d) = chars.peek() {
                        if d.is_ascii_hexdigit() {
                            hex.push(d);
                            chars.next();
                            continue;
                        }
                    }
                    break;
                }
                if chars.peek().is_some_and(|w| w.is_whitespace()) {
                    chars.next();
                }
                if let Ok(cp) = u32::from_str_radix(&hex, 16) {
                    if let Some(ch) = char::from_u32(cp) {
                        out.push(ch);
                    }
                }
            }
            Some(esc) => {
                chars.next();
                out.push(esc);
            }
        }
    }
    out
}

fn split_counter_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while let Some(&b) = bytes.get(i) {
            if b.is_ascii_whitespace() {
                i += 1;
            } else {
                break;
            }
        }
        let Some(&first) = bytes.get(i) else {
            break;
        };
        if first == b'"' || first == b'\'' {
            let q = first;
            i += 1;
            let start = i;
            let mut end = bytes.len();
            while let Some(&b) = bytes.get(i) {
                if b == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if b == q {
                    end = i;
                    i += 1;
                    break;
                }
                i += 1;
            }
            let inner = s.get(start..end).unwrap_or("");
            out.push(unescape_css_quoted_token(inner));
        } else {
            let start = i;
            while let Some(&b) = bytes.get(i) {
                if b.is_ascii_whitespace() || b == b',' {
                    break;
                }
                i += 1;
            }
            if let Some(tok) = s.get(start..i) {
                if !tok.is_empty() {
                    out.push(unescape_css_quoted_token(tok));
                }
            }
            if bytes.get(i) == Some(&b',') {
                i += 1;
            }
        }
    }
    out
}

fn parse_counter_style_string(val: &str) -> Option<String> {
    let t = val.trim();
    if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
        || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
    {
        return Some(unescape_css_quoted_token(
            t.get(1..t.len() - 1).unwrap_or(""),
        ));
    }
    None
}

fn parse_counter_style_block(name_raw: &str, body: &str, sheet: &mut Stylesheet) {
    let name = name_raw.trim().to_ascii_lowercase();
    if name.is_empty()
        || matches!(
            name.as_str(),
            "none" | "initial" | "inherit" | "unset" | "decimal" | "disc" | "circle" | "square"
        )
    {
        return;
    }
    let decls = parse_declarations(body);
    let mut system = CounterSystem::Symbolic;
    let mut symbols: Vec<String> = Vec::new();
    let mut additive_symbols: Vec<(i64, String)> = Vec::new();
    let mut prefix: Option<String> = None;
    let mut suffix: Option<String> = None;
    let mut negative: Option<(String, String)> = None;
    let mut pad: Option<(usize, String)> = None;
    let mut fallback: Option<String> = None;
    let mut range: Option<(Option<i64>, Option<i64>)> = None;

    for d in &decls {
        match d.name.as_str() {
            "system" => {
                let parts: Vec<&str> = d.value.split_whitespace().collect();
                match parts.first().map(|s| s.to_ascii_lowercase()).as_deref() {
                    Some("cyclic") => system = CounterSystem::Cyclic,
                    Some("numeric") => system = CounterSystem::Numeric,
                    Some("alphabetic") => system = CounterSystem::Alphabetic,
                    Some("symbolic") => system = CounterSystem::Symbolic,
                    Some("fixed") => {
                        let start = parts
                            .get(1)
                            .and_then(|s| s.parse::<i64>().ok())
                            .unwrap_or(1);
                        system = CounterSystem::Fixed(start);
                    }
                    Some("additive") => system = CounterSystem::Additive,
                    Some("extends") => {
                        if let Some(base) = parts.get(1) {
                            let b = base.trim().to_ascii_lowercase();
                            if !b.is_empty() {
                                system = CounterSystem::Extends(b);
                            }
                        }
                    }
                    _ => {}
                }
            }
            "symbols" => {
                let syms = split_counter_tokens(&d.value);
                if !syms.is_empty() {
                    symbols = syms;
                }
            }
            "additive-symbols" => {
                let mut pairs: Vec<(i64, String)> = Vec::new();
                for entry in split_top(&d.value, b',') {
                    let toks = split_counter_tokens(entry);
                    if toks.len() >= 2 {
                        if let (Ok(w), Some(sym)) = (
                            toks.first().map_or("", String::as_str).parse::<i64>(),
                            toks.get(1),
                        ) {
                            if w >= 0 {
                                pairs.push((w, sym.clone()));
                            }
                        }
                    }
                }
                pairs.sort_by_key(|a| std::cmp::Reverse(a.0));
                if !pairs.is_empty() {
                    additive_symbols = pairs;
                }
            }
            "prefix" => {
                if let Some(s) = parse_counter_style_string(&d.value) {
                    prefix = Some(s);
                } else {
                    let toks = split_counter_tokens(&d.value);
                    if let Some(first) = toks.first() {
                        prefix = Some(first.clone());
                    }
                }
            }
            "suffix" => {
                if let Some(s) = parse_counter_style_string(&d.value) {
                    suffix = Some(s);
                } else {
                    let toks = split_counter_tokens(&d.value);
                    if let Some(first) = toks.first() {
                        suffix = Some(first.clone());
                    }
                }
            }
            "negative" => {
                let toks = split_counter_tokens(&d.value);
                if let Some(neg_pre) = toks.first() {
                    let neg_suf = toks.get(1).cloned().unwrap_or_default();
                    negative = Some((neg_pre.clone(), neg_suf));
                }
            }
            "pad" => {
                let toks = split_counter_tokens(&d.value);
                if toks.len() >= 2 {
                    if let (Ok(min_len), Some(sym)) = (
                        toks.first().map_or("", String::as_str).parse::<usize>(),
                        toks.get(1),
                    ) {
                        pad = Some((min_len.min(32), sym.clone()));
                    } else if let (Some(sym), Ok(min_len)) = (
                        toks.first(),
                        toks.get(1).map_or("", String::as_str).parse::<usize>(),
                    ) {
                        pad = Some((min_len.min(32), sym.clone()));
                    }
                }
            }
            "fallback" => {
                let fb = d.value.trim().to_ascii_lowercase();
                if !fb.is_empty() {
                    fallback = Some(fb);
                }
            }
            "range" => {
                let low_v = d.value.trim().to_ascii_lowercase();
                if low_v == "auto" {
                    range = None;
                } else {
                    let parts: Vec<&str> = low_v.split_whitespace().collect();
                    if parts.len() >= 2 {
                        let parse_bound = |tok: &str| -> Option<Option<i64>> {
                            if tok == "infinite" {
                                Some(None)
                            } else {
                                tok.parse::<i64>().ok().map(Some)
                            }
                        };
                        if let (Some(lo), Some(hi)) = (
                            parts.first().and_then(|t| parse_bound(t)),
                            parts.get(1).and_then(|t| parse_bound(t)),
                        ) {
                            range = Some((lo, hi));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    sheet.counter_styles.insert(
        name.clone(),
        CounterStyleRule {
            name,
            system,
            symbols,
            additive_symbols,
            prefix,
            suffix,
            negative,
            pad,
            fallback,
            range,
        },
    );
}

fn parse_font_face_block(body: &str, sheet: &mut Stylesheet) {
    let decls = parse_declarations(body);
    let mut family = String::new();
    let mut srcs: Vec<String> = Vec::new();
    let mut bold = false;
    let mut italic = false;
    for d in &decls {
        match d.name.as_str() {
            "font-family" => {
                family = d
                    .value
                    .trim()
                    .trim_matches(|c| c == '"' || c == '\'')
                    .trim()
                    .to_string();
            }
            "src" => {
                let urls = extract_all_urls(&d.value);
                if !urls.is_empty() {
                    srcs = urls;
                }
            }
            "font-weight" => {
                let l = d.value.trim().to_ascii_lowercase();
                bold = l == "bold" || l == "bolder" || l.parse::<f64>().is_ok_and(|w| w >= 600.0);
            }
            "font-style" => {
                let l = d.value.trim().to_ascii_lowercase();
                italic = l == "italic" || l == "oblique";
            }
            _ => {}
        }
    }
    if let Some(first_src) = srcs.first().cloned() {
        if !family.is_empty() {
            sheet.font_faces.push(FontFaceRule {
                family,
                src: first_src,
                srcs,
                bold,
                italic,
            });
        }
    }
}

fn parse_page_block(selector: &str, body: &str, sheet: &mut Stylesheet) {
    let mut decl_text = String::new();
    let mut margin_boxes: Vec<(String, Vec<Declaration>)> = Vec::new();
    let mut rest = body;
    while let Some(at) = rest.find('@') {
        decl_text.push_str(rest.get(..at).unwrap_or(""));
        let after = rest.get(at..).unwrap_or("");
        let Some(open) = after.find('{') else {
            rest = "";
            break;
        };
        let name = after.get(1..open).unwrap_or("").trim().to_ascii_lowercase();
        let close = matching_brace(after, open).unwrap_or(after.len().saturating_sub(1));
        let inner = after.get(open + 1..close).unwrap_or("");
        margin_boxes.push((name, parse_declarations(inner)));
        rest = after.get(close + 1..).unwrap_or("");
    }
    decl_text.push_str(rest);
    let declarations = parse_declarations(&decl_text);
    let trimmed = selector.trim();
    if trimmed.is_empty() {
        sheet.pages.push(PageRule {
            selector: String::new(),
            declarations,
            margin_boxes,
        });
    } else {
        for sel in split_top(trimmed, b',') {
            let s = sel.trim();
            if s.is_empty() {
                continue;
            }
            sheet.pages.push(PageRule {
                selector: s.to_string(),
                declarations: declarations.clone(),
                margin_boxes: margin_boxes.clone(),
            });
        }
    }
}

fn parse_into(css: &str, sheet: &mut Stylesheet, depth: usize) {
    if depth > 8 {
        return;
    }
    let mut rest = css;
    loop {
        let trimmed = rest.trim_start();
        if trimmed.is_empty() {
            break;
        }
        rest = trimmed;
        if rest.starts_with('@') {
            let brace = rest.find('{');
            let semi = rest.find(';');
            match (brace, semi) {
                (Some(b), Some(s)) if s < b => {
                    // @import / @charset: skip statement.
                    rest = rest.get(s + 1..).unwrap_or("");
                    continue;
                }
                (None, Some(s)) => {
                    rest = rest.get(s + 1..).unwrap_or("");
                    continue;
                }
                (None, None) => break,
                _ => {}
            }
            let Some(b) = brace else { break };
            let prelude = rest.get(1..b).unwrap_or("").trim();
            let close = matching_brace(rest, b).unwrap_or(rest.len().saturating_sub(1));
            let body = rest.get(b + 1..close).unwrap_or("");
            let (kw, args) = prelude
                .split_once(|c: char| c.is_whitespace() || c == ':')
                .map(|(k, a)| {
                    let a = if prelude.get(k.len()..).is_some_and(|r| r.starts_with(':')) {
                        prelude.get(k.len()..).unwrap_or("")
                    } else {
                        a
                    };
                    (k, a)
                })
                .unwrap_or((prelude, ""));
            match kw.to_ascii_lowercase().as_str() {
                "media" => {
                    if media_applies(args) {
                        parse_into(body, sheet, depth + 1);
                    }
                }
                "supports" => {
                    if supports_applies(args) {
                        parse_into(body, sheet, depth + 1);
                    }
                }
                "layer" | "document" => parse_into(body, sheet, depth + 1),
                "page" => parse_page_block(args, body, sheet),
                "font-face" => parse_font_face_block(body, sheet),
                "counter-style" => parse_counter_style_block(args, body, sheet),
                _ => {}
            }
            rest = rest.get(close + 1..).unwrap_or("");
            continue;
        }
        let Some(b) = rest.find('{') else { break };
        let prelude = rest.get(..b).unwrap_or("");
        let close = matching_brace(rest, b).unwrap_or(rest.len().saturating_sub(1));
        let body = rest.get(b + 1..close).unwrap_or("");
        let selectors: Vec<Selector> = split_top(prelude, b',')
            .into_iter()
            .filter_map(parse_selector)
            .collect();
        // Per CSS, one invalid selector invalidates the whole list.
        let all_valid = split_top(prelude, b',')
            .into_iter()
            .all(|s| parse_selector(s).is_some());
        if all_valid && !selectors.is_empty() {
            sheet.rules.push(StyleRule {
                selectors,
                declarations: parse_declarations(body),
            });
        }
        rest = rest.get(close + 1..).unwrap_or("");
    }
}

/// Evaluate a CSS `@supports` feature query (`not`, `and`, `or`, parenthesized
/// `(property: value)` declarations, and `selector(...)` checks).
pub fn supports_applies(cond: &str) -> bool {
    eval_supports(cond.trim(), 0).unwrap_or(false)
}

const MAX_SUPPORTS_DEPTH: usize = 32;

fn strip_outer_parens(s: &str) -> Option<&str> {
    let t = s.trim();
    if !t.starts_with('(') || !t.ends_with(')') {
        return None;
    }
    let bytes = t.as_bytes();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut i = 0usize;
    while let Some(&b) = bytes.get(i) {
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
        } else {
            match b {
                b'"' | b'\'' => quote = Some(b),
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return if i + 1 == bytes.len() {
                            t.get(1..i)
                        } else {
                            None
                        };
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

/// Split `s` on a top-level ASCII keyword (`and` or `or`) bounded by whitespace or parens.
fn split_supports_op<'a>(s: &'a str, kw: &str) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let bytes = s.as_bytes();
    let kw_len = kw.len();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut start = 0usize;
    let mut i = 0usize;
    while let Some(&b) = bytes.get(i) {
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ if depth == 0 => {
                if let Some(cand) = s.get(i..i + kw_len) {
                    if cand.eq_ignore_ascii_case(kw) {
                        let prev_ok = i > 0
                            && bytes
                                .get(i - 1)
                                .is_some_and(|&c| c.is_ascii_whitespace() || c == b')');
                        let next_ok = bytes
                            .get(i + kw_len)
                            .is_some_and(|&c| c.is_ascii_whitespace() || c == b'(');
                        if prev_ok && next_ok {
                            parts.push(s.get(start..i).unwrap_or("").trim());
                            start = i + kw_len;
                            i = start;
                            continue;
                        }
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(s.get(start..).unwrap_or("").trim());
    parts
}

fn eval_supports(expr: &str, depth: usize) -> Option<bool> {
    if depth > MAX_SUPPORTS_DEPTH {
        return None;
    }
    let t = expr.trim();
    if t.is_empty() {
        return None;
    }
    // Check top-level `or` / `and` before stripping outer parens.
    let or_parts = split_supports_op(t, "or");
    if or_parts.len() > 1 {
        let mut any_true = false;
        for p in or_parts {
            if eval_supports(p, depth + 1)? {
                any_true = true;
            }
        }
        return Some(any_true);
    }
    let and_parts = split_supports_op(t, "and");
    if and_parts.len() > 1 {
        let mut all_true = true;
        for p in and_parts {
            if !eval_supports(p, depth + 1)? {
                all_true = false;
            }
        }
        return Some(all_true);
    }
    // Prefix `not (...)`
    if let Some(head) = t.get(..3) {
        if head.eq_ignore_ascii_case("not") {
            let rest = t.get(3..).unwrap_or("");
            if rest
                .as_bytes()
                .first()
                .is_some_and(|&b| b.is_ascii_whitespace() || b == b'(')
            {
                return eval_supports(rest.trim(), depth + 1).map(|v| !v);
            }
        }
    }
    // `selector(...)`
    if t.len() > 10 {
        if let Some(head) = t.get(..9) {
            if head.eq_ignore_ascii_case("selector(") && t.ends_with(')') {
                let inner = t.get(9..t.len() - 1).unwrap_or("").trim();
                return Some(!inner.is_empty() && parse_selector(inner).is_some());
            }
        }
    }
    // Parenthesized group or `(property: value)` declaration
    if let Some(inner) = strip_outer_parens(t) {
        let inner = inner.trim();
        // If inner starts with `not`, `(`, `selector(`, or contains top-level `and`/`or`, recurse.
        let inner_low = inner.to_ascii_lowercase();
        let is_compound = inner.starts_with('(')
            || inner_low.starts_with("not ")
            || inner_low.starts_with("not(")
            || inner_low.starts_with("selector(")
            || split_supports_op(inner, "and").len() > 1
            || split_supports_op(inner, "or").len() > 1;
        if is_compound {
            return eval_supports(inner, depth + 1);
        }
        if let Some(colon) = inner.find(':') {
            let prop = inner.get(..colon).unwrap_or("").trim();
            let val = inner.get(colon + 1..).unwrap_or("").trim();
            return Some(supports_declaration(prop, val));
        }
        return Some(false);
    }
    Some(false)
}

fn supports_declaration(raw_prop: &str, raw_val: &str) -> bool {
    if raw_prop.is_empty() || raw_prop.contains(|c: char| c.is_whitespace() || c == '{' || c == '}')
    {
        return false;
    }
    let mut val = raw_val.trim();
    if let Some(bang) = val.to_ascii_lowercase().rfind("!important") {
        if val
            .get(bang + "!important".len()..)
            .is_some_and(|t| t.trim().is_empty())
        {
            val = val.get(..bang).unwrap_or("").trim();
        }
    }
    if val.is_empty() {
        return false;
    }
    if raw_prop.starts_with("--") {
        return true;
    }
    let prop = raw_prop.to_ascii_lowercase();
    let vlow = val.to_ascii_lowercase();
    if matches!(vlow.as_str(), "inherit" | "initial" | "unset") {
        return is_supported_property(&prop);
    }
    match prop.as_str() {
        "display" => matches!(
            vlow.as_str(),
            "block"
                | "inline"
                | "inline-block"
                | "flex"
                | "inline-flex"
                | "grid"
                | "inline-grid"
                | "table"
                | "inline-table"
                | "table-row"
                | "table-cell"
                | "table-row-group"
                | "table-header-group"
                | "table-footer-group"
                | "table-column"
                | "table-column-group"
                | "table-caption"
                | "list-item"
                | "none"
                | "flow-root"
                | "contents"
        ),
        "position" => matches!(
            vlow.as_str(),
            "static" | "relative" | "absolute" | "fixed" | "sticky"
        ),
        "writing-mode" => matches!(
            vlow.as_str(),
            "horizontal-tb" | "vertical-rl" | "vertical-lr"
        ),
        "direction" => matches!(vlow.as_str(), "ltr" | "rtl"),
        "clip-path" | "-webkit-clip-path" => {
            vlow == "none"
                || vlow.starts_with("inset(")
                || vlow.starts_with("circle(")
                || vlow.starts_with("polygon(")
        }
        "filter" => vlow == "none" || vlow.contains("grayscale(") || vlow.contains("opacity("),
        "grid-template-columns" | "grid-template-rows" => vlow != "masonry",
        "box-decoration-break" | "-webkit-box-decoration-break" => {
            matches!(vlow.as_str(), "slice" | "clone")
        }
        "text-shadow" => !vlow.is_empty(),
        "object-fit" => matches!(
            vlow.as_str(),
            "fill" | "contain" | "cover" | "none" | "scale-down"
        ),
        "box-sizing" => matches!(vlow.as_str(), "content-box" | "border-box"),
        "float" => matches!(
            vlow.as_str(),
            "none" | "left" | "right" | "inline-start" | "inline-end"
        ),
        "clear" => matches!(
            vlow.as_str(),
            "none" | "left" | "right" | "both" | "inline-start" | "inline-end"
        ),
        "table-layout" => matches!(vlow.as_str(), "auto" | "fixed"),
        "border-collapse" => matches!(vlow.as_str(), "collapse" | "separate"),
        _ => is_supported_property(&prop),
    }
}

fn is_supported_property(prop: &str) -> bool {
    matches!(
        prop,
        "display"
            | "position"
            | "z-index"
            | "top"
            | "right"
            | "bottom"
            | "left"
            | "inset"
            | "inset-inline"
            | "inset-inline-start"
            | "inset-inline-end"
            | "inset-block"
            | "inset-block-start"
            | "inset-block-end"
            | "width"
            | "min-width"
            | "max-width"
            | "height"
            | "min-height"
            | "max-height"
            | "inline-size"
            | "min-inline-size"
            | "max-inline-size"
            | "block-size"
            | "min-block-size"
            | "max-block-size"
            | "aspect-ratio"
            | "box-sizing"
            | "margin"
            | "margin-top"
            | "margin-right"
            | "margin-bottom"
            | "margin-left"
            | "margin-inline"
            | "margin-inline-start"
            | "margin-inline-end"
            | "margin-block"
            | "margin-block-start"
            | "margin-block-end"
            | "padding"
            | "padding-top"
            | "padding-right"
            | "padding-bottom"
            | "padding-left"
            | "padding-inline"
            | "padding-inline-start"
            | "padding-inline-end"
            | "padding-block"
            | "padding-block-start"
            | "padding-block-end"
            | "border"
            | "border-width"
            | "border-style"
            | "border-color"
            | "border-radius"
            | "border-top"
            | "border-right"
            | "border-bottom"
            | "border-left"
            | "border-top-width"
            | "border-right-width"
            | "border-bottom-width"
            | "border-left-width"
            | "border-top-style"
            | "border-right-style"
            | "border-bottom-style"
            | "border-left-style"
            | "border-top-color"
            | "border-right-color"
            | "border-bottom-color"
            | "border-left-color"
            | "border-inline"
            | "border-inline-start"
            | "border-inline-end"
            | "border-block"
            | "border-block-start"
            | "border-block-end"
            | "border-collapse"
            | "border-spacing"
            | "border-image"
            | "border-image-source"
            | "box-decoration-break"
            | "-webkit-box-decoration-break"
            | "outline"
            | "outline-width"
            | "outline-style"
            | "outline-color"
            | "outline-offset"
            | "color"
            | "background"
            | "background-color"
            | "background-image"
            | "background-size"
            | "background-position"
            | "background-repeat"
            | "box-shadow"
            | "text-shadow"
            | "opacity"
            | "filter"
            | "clip-path"
            | "-webkit-clip-path"
            | "transform"
            | "transform-origin"
            | "font"
            | "font-family"
            | "font-size"
            | "font-weight"
            | "font-style"
            | "line-height"
            | "text-align"
            | "text-decoration"
            | "text-decoration-line"
            | "text-decoration-color"
            | "text-transform"
            | "text-indent"
            | "text-overflow"
            | "letter-spacing"
            | "word-spacing"
            | "white-space"
            | "overflow"
            | "overflow-x"
            | "overflow-y"
            | "overflow-wrap"
            | "word-wrap"
            | "word-break"
            | "vertical-align"
            | "visibility"
            | "float"
            | "clear"
            | "flex"
            | "flex-direction"
            | "flex-wrap"
            | "flex-flow"
            | "flex-grow"
            | "flex-shrink"
            | "flex-basis"
            | "justify-content"
            | "justify-items"
            | "justify-self"
            | "align-items"
            | "align-self"
            | "align-content"
            | "place-items"
            | "place-self"
            | "order"
            | "gap"
            | "row-gap"
            | "column-gap"
            | "grid-gap"
            | "grid-template-columns"
            | "grid-template-rows"
            | "grid-template-areas"
            | "grid-auto-rows"
            | "grid-column"
            | "grid-column-start"
            | "grid-column-end"
            | "grid-row"
            | "grid-row-start"
            | "grid-row-end"
            | "grid-area"
            | "columns"
            | "column-count"
            | "column-width"
            | "column-fill"
            | "column-rule"
            | "column-rule-width"
            | "column-rule-style"
            | "column-rule-color"
            | "column-span"
            | "break-before"
            | "break-after"
            | "break-inside"
            | "page-break-before"
            | "page-break-after"
            | "page-break-inside"
            | "orphans"
            | "widows"
            | "page"
            | "writing-mode"
            | "direction"
            | "list-style"
            | "list-style-type"
            | "list-style-position"
            | "table-layout"
            | "caption-side"
            | "object-fit"
            | "object-position"
            | "accent-color"
            | "counter-reset"
            | "counter-increment"
            | "counter-set"
            | "content"
            | "string-set"
    )
}

pub fn parse_stylesheet(css: &str) -> Stylesheet {
    let mut sheet = Stylesheet::default();
    parse_into(&strip_comments(css), &mut sheet, 0);
    sheet
}

/// `an+b` membership test in 64-bit arithmetic (no overflow/`MIN % -1` panic for extreme
/// author-supplied coefficients).
fn nth_matches(a: i32, b: i32, idx: u32) -> bool {
    let (a, b, idx) = (i64::from(a), i64::from(b), i64::from(idx));
    if a == 0 {
        return idx == b;
    }
    let diff = idx - b;
    diff % a == 0 && diff / a >= 0
}

pub fn compound_matches(doc: &Document, id: NodeId, c: &Compound) -> bool {
    let Some(name) = doc.element_name(id) else {
        return false;
    };
    if let Some(t) = &c.tag {
        if t != name {
            return false;
        }
    }
    for i in &c.ids {
        if doc.attr(id, "id") != Some(i.as_str()) {
            return false;
        }
    }
    for cl in &c.classes {
        if !doc.has_class(id, cl) {
            return false;
        }
    }
    for (a, op) in &c.attrs {
        let Some(v) = doc.attr(id, a) else {
            return false;
        };
        let ok = match op {
            AttrOp::Exists => true,
            AttrOp::Equals(x) => v == x,
            AttrOp::Contains(x) => v.contains(x.as_str()),
            AttrOp::Prefix(x) => v.starts_with(x.as_str()),
            AttrOp::Suffix(x) => v.ends_with(x.as_str()),
            AttrOp::Word(x) => v.split_ascii_whitespace().any(|w| w == x),
        };
        if !ok {
            return false;
        }
    }
    for p in &c.pseudos {
        let ok = match p {
            Pseudo::Root => id == doc.html,
            Pseudo::FirstChild => doc.sibling_position(id).index == 1,
            Pseudo::LastChild => doc.sibling_position(id).index_from_end == 1,
            Pseudo::OnlyChild => {
                let s = doc.sibling_position(id);
                s.index == 1 && s.index_from_end == 1
            }
            Pseudo::NthChild(a, b) => nth_matches(*a, *b, doc.sibling_position(id).index),
            Pseudo::NthLastChild(a, b) => {
                nth_matches(*a, *b, doc.sibling_position(id).index_from_end)
            }
            Pseudo::Not(inner) => !compound_matches(doc, id, inner),
            Pseudo::Never => false,
        };
        if !ok {
            return false;
        }
    }
    true
}

/// Outcome of matching a complex selector suffix, used to prune the search space
/// (the classic Servo/WebKit strategy). Without it, descendant combinators backtrack
/// exponentially: `div div div ... div` (N compounds) against a deep tree is `O(C(depth, N))`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MatchResult {
    Matched,
    /// Retry with a later sibling of the closest `~` anchor.
    RestartFromClosestLaterSibling,
    /// Give up the current `~`/`+` chain and retry from the closest descendant combinator.
    RestartFromClosestDescendant,
    /// No ancestor/sibling can satisfy the remaining selector: abort entirely.
    NotMatchedGlobally,
}

impl MatchResult {
    fn encode(self) -> u8 {
        match self {
            MatchResult::Matched => 1,
            MatchResult::RestartFromClosestLaterSibling => 2,
            MatchResult::RestartFromClosestDescendant => 3,
            MatchResult::NotMatchedGlobally => 4,
        }
    }

    fn decode(v: u8) -> Option<Self> {
        match v {
            1 => Some(MatchResult::Matched),
            2 => Some(MatchResult::RestartFromClosestLaterSibling),
            3 => Some(MatchResult::RestartFromClosestDescendant),
            4 => Some(MatchResult::NotMatchedGlobally),
            _ => None,
        }
    }
}

/// Memo for `~` (subsequent-sibling) scans, keyed by `(selector suffix address, suffix length)`
/// with a dense `NodeId`-indexed table per suffix. Turns `.x ~ p` over N siblings from `O(N^2)`
/// into strict `O(N)` with O(1) lookups. Keys never influence output order, so pointer-derived
/// keys keep rendering deterministic.
#[derive(Debug, Default)]
pub struct MatchCache {
    /// Small list of `(suffix_key, per_node_result)` tables — stylesheets rarely have more than a
    /// handful of `~` combinators, so scanning this slice avoids BTreeMap overhead in hot loops.
    sibling_scans: Vec<((usize, usize), Vec<u8>)>,
    /// Reusable scratch buffer for `sibling_scan` chains (zero per-call heap allocations).
    scratch_chain: Vec<NodeId>,
}

impl MatchCache {
    pub fn new() -> Self {
        Self::default()
    }

    fn slot_index(&mut self, suffix_key: (usize, usize), doc_len: usize) -> usize {
        if let Some(pos) = self
            .sibling_scans
            .iter()
            .position(|(k, _)| *k == suffix_key)
        {
            if let Some((_, slots)) = self.sibling_scans.get_mut(pos) {
                if slots.len() < doc_len {
                    slots.resize(doc_len, 0);
                }
            }
            return pos;
        }
        let pos = self.sibling_scans.len();
        self.sibling_scans.push((suffix_key, vec![0u8; doc_len]));
        pos
    }

    fn get_sibling_at(&self, slot_idx: usize, node: NodeId) -> Option<MatchResult> {
        self.sibling_scans
            .get(slot_idx)
            .and_then(|(_, slots)| slots.get(node).copied())
            .and_then(MatchResult::decode)
    }
}

type Parts = [(Compound, Option<Combinator>)];

fn match_complex(doc: &Document, id: NodeId, parts: &Parts, cache: &mut MatchCache) -> MatchResult {
    let Some(((c, comb), rest)) = parts.split_first() else {
        return MatchResult::Matched;
    };
    if !compound_matches(doc, id, c) {
        return MatchResult::RestartFromClosestLaterSibling;
    }
    let Some(comb) = comb else {
        return MatchResult::Matched;
    };
    match comb {
        Combinator::Sibling => sibling_scan(doc, id, rest, cache),
        Combinator::Adjacent => match doc.sibling_position(id).prev_element {
            Some(prev) => match_complex(doc, prev, rest, cache),
            None => MatchResult::RestartFromClosestDescendant,
        },
        Combinator::Child => match doc.parent(id).filter(|p| doc.element_name(*p).is_some()) {
            Some(parent) => match match_complex(doc, parent, rest, cache) {
                r @ (MatchResult::Matched | MatchResult::NotMatchedGlobally) => r,
                _ => MatchResult::RestartFromClosestDescendant,
            },
            None => MatchResult::NotMatchedGlobally,
        },
        Combinator::Descendant => {
            let mut cur = id;
            loop {
                let Some(next) = doc.parent(cur).filter(|p| doc.element_name(*p).is_some()) else {
                    return MatchResult::NotMatchedGlobally;
                };
                if let r @ (MatchResult::Matched | MatchResult::NotMatchedGlobally) =
                    match_complex(doc, next, rest, cache)
                {
                    return r;
                }
                cur = next;
            }
        }
    }
}

/// Scan previous element siblings of `anchor` for a match of `rest` (the `~` combinator),
/// iteratively and memoized per anchor.
fn sibling_scan(
    doc: &Document,
    anchor: NodeId,
    rest: &Parts,
    cache: &mut MatchCache,
) -> MatchResult {
    let suffix_key = (rest.as_ptr() as usize, rest.len());
    let slot_idx = cache.slot_index(suffix_key, doc.nodes.len());
    if let Some(r) = cache.get_sibling_at(slot_idx, anchor) {
        return r;
    }
    let chain_start = cache.scratch_chain.len();
    let mut n = anchor;
    let result = loop {
        if let Some(r) = cache.get_sibling_at(slot_idx, n) {
            break r;
        }
        cache.scratch_chain.push(n);
        let Some(prev) = doc.sibling_position(n).prev_element else {
            break MatchResult::RestartFromClosestDescendant;
        };
        match match_complex(doc, prev, rest, cache) {
            MatchResult::RestartFromClosestLaterSibling => n = prev,
            decisive => break decisive,
        }
    };
    let code = result.encode();
    if let Some((_, slots)) = cache.sibling_scans.get_mut(slot_idx) {
        for &c in cache.scratch_chain.get(chain_start..).unwrap_or(&[]) {
            if let Some(slot) = slots.get_mut(c) {
                *slot = code;
            }
        }
    }
    cache.scratch_chain.truncate(chain_start);
    result
}

pub fn selector_matches(doc: &Document, id: NodeId, sel: &Selector) -> bool {
    selector_matches_cached(doc, id, sel, &mut MatchCache::new())
}

/// [`selector_matches`] reusing a [`MatchCache`] across many elements of one cascade pass.
pub fn selector_matches_cached(
    doc: &Document,
    id: NodeId,
    sel: &Selector,
    cache: &mut MatchCache,
) -> bool {
    match_complex(doc, id, &sel.parts, cache) == MatchResult::Matched
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom;

    #[test]
    fn parses_rules_and_specificity() {
        let s = parse_stylesheet(
            "/* c */ h1, .a > p.b { color: red !important; margin: 0 } #x td { padding: 2px; }",
        );
        assert_eq!(s.rules.len(), 2);
        let r0 = &s.rules[0];
        assert_eq!(r0.selectors.len(), 2);
        assert_eq!(r0.selectors[0].specificity, Specificity(0, 0, 1));
        assert_eq!(r0.selectors[1].specificity, Specificity(0, 2, 1));
        assert!(r0.declarations[0].important);
        assert_eq!(r0.declarations[0].value, "red");
        assert_eq!(s.rules[1].selectors[0].specificity, Specificity(1, 0, 1));
    }

    #[test]
    fn parses_page_and_margin_boxes() {
        let s = parse_stylesheet(
            "@page { size: A4 landscape; margin: 12mm; @bottom-center { content: \"Page \" counter(page); } } @media screen { p { color: red } } @media print { p { color: blue } }",
        );
        assert_eq!(s.pages.len(), 1);
        assert_eq!(s.pages[0].declarations.len(), 2);
        assert_eq!(s.pages[0].margin_boxes[0].0, "bottom-center");
        assert_eq!(s.rules.len(), 1);
        assert_eq!(s.rules[0].declarations[0].value, "blue");
    }

    #[test]
    fn matches_combinators() {
        let d = dom::parse(
            "<div class='a'><p class='b'>x</p><section><p class='b'>y</p></section></div>",
        );
        let div = d.element_children(d.body).next().unwrap_or(0);
        let p1 = d.element_children(div).next().unwrap_or(0);
        let sec = d.element_children(div).nth(1).unwrap_or(0);
        let p2 = d.element_children(sec).next().unwrap_or(0);
        let child = parse_selector(".a > p.b");
        let desc = parse_selector(".a p");
        let (Some(child), Some(desc)) = (child, desc) else {
            panic!("selectors must parse");
        };
        assert!(selector_matches(&d, p1, &child));
        assert!(!selector_matches(&d, p2, &child));
        assert!(selector_matches(&d, p2, &desc));
        let root = parse_selector(":root");
        assert!(root.is_some_and(|r| selector_matches(&d, d.html, &r)));
        let nth = parse_selector("p:nth-child(2n+1)");
        assert!(nth.is_some_and(|r| selector_matches(&d, p1, &r)));
    }

    #[test]
    fn invalid_selector_drops_rule() {
        let s = parse_stylesheet("p, a[ { color: red } div { color: blue }");
        assert!(s.rules.iter().all(|r| r.declarations[0].value == "blue"));
    }
}
