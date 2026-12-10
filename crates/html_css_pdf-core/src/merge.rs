//! Pure-Rust, `#![forbid(unsafe_code)]` PDF 1.4–1.7 document merger.
//!
//! Combines `N` valid PDF documents into a single deterministic multi-page PDF 1.7:
//! - Cleanly renumbers all indirect object IDs with zero collisions
//! - Preserves per-page `/MediaBox`, `/CropBox`, `/Rotate`, `/Resources` (fonts,
//!   images, shadings, ExtGStates), `/Contents`, and `/Annots` (links & form widgets)
//! - Preserves and concatenates hierarchical `/Outlines` bookmarks across merged PDFs
//! - Supports classic `xref`/`trailer` tables, PDF 1.5+ `/XRef` streams, and
//!   `/FlateDecode` compressed `/ObjStm` object streams
//! - Rejects malformed or encrypted PDFs cleanly via typed [`RenderError`] with zero panics

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::io::Read as _;

use flate2::read::ZlibDecoder;

use crate::pdf::inspect_pdf;
use crate::{PdfArtifact, RenderError};

/// Maximum nesting depth for PDF arrays/dictionaries/page trees/outlines.
const MAX_NESTING_DEPTH: usize = 64;
/// Maximum decompressed size for a single `/ObjStm` stream (32 MiB).
const MAX_OBJSTM_DECOMPRESSED_BYTES: usize = 32 * 1024 * 1024;
/// Maximum total pages accepted in a single merge operation (safety guard).
const MAX_MERGED_PAGES: usize = 50_000;

/// Parsed PDF object AST (ISO 32000-1 §7.3).
#[derive(Debug, Clone)]
pub(crate) enum PdfObj {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    /// Raw PDF Name bytes after `/` (preserving any `#XX` escapes verbatim).
    Name(String),
    /// Raw literal string content between `(` and `)` (escapes preserved verbatim).
    LiteralStr(Vec<u8>),
    /// Raw hex string content between `<` and `>` (ASCII hex digits).
    HexStr(Vec<u8>),
    Array(Vec<PdfObj>),
    Dict(BTreeMap<String, PdfObj>),
    Stream {
        dict: BTreeMap<String, PdfObj>,
        data: Vec<u8>,
    },
    Ref(u32, u16),
}

impl PdfObj {
    pub(crate) fn as_dict(&self) -> Option<&BTreeMap<String, PdfObj>> {
        match self {
            PdfObj::Dict(d) | PdfObj::Stream { dict: d, .. } => Some(d),
            _ => None,
        }
    }

    pub(crate) fn as_name(&self) -> Option<&str> {
        match self {
            PdfObj::Name(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub(crate) fn as_int(&self) -> Option<i64> {
        match self {
            PdfObj::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self {
            PdfObj::Real(f) if f.is_finite() => Some(*f),
            PdfObj::Int(n) => Some(*n as f64),
            _ => None,
        }
    }

    pub(crate) fn as_ref(&self) -> Option<u32> {
        match self {
            PdfObj::Ref(id, _) => Some(*id),
            _ => None,
        }
    }

    pub(crate) fn as_array(&self) -> Option<&[PdfObj]> {
        match self {
            PdfObj::Array(a) => Some(a.as_slice()),
            _ => None,
        }
    }

    pub(crate) fn as_stream(&self) -> Option<(&BTreeMap<String, PdfObj>, &[u8])> {
        match self {
            PdfObj::Stream { dict, data } => Some((dict, data.as_slice())),
            _ => None,
        }
    }

    /// Decode a PDF literal string `(...)` or hex string `<...>` into raw bytes.
    pub(crate) fn decode_string_bytes(&self) -> Option<Vec<u8>> {
        match self {
            PdfObj::LiteralStr(raw) => {
                let mut out = Vec::with_capacity(raw.len());
                let mut i = 0usize;
                while let Some(&b) = raw.get(i) {
                    if b == b'\\' {
                        i += 1;
                        let Some(&esc) = raw.get(i) else { break };
                        match esc {
                            b'n' => {
                                out.push(b'\n');
                                i += 1;
                            }
                            b'r' => {
                                out.push(b'\r');
                                i += 1;
                            }
                            b't' => {
                                out.push(b'\t');
                                i += 1;
                            }
                            b'b' => {
                                out.push(0x08);
                                i += 1;
                            }
                            b'f' => {
                                out.push(0x0C);
                                i += 1;
                            }
                            b'(' | b')' | b'\\' => {
                                out.push(esc);
                                i += 1;
                            }
                            b'\r' => {
                                i += 1;
                                if raw.get(i) == Some(&b'\n') {
                                    i += 1;
                                }
                            }
                            b'\n' => {
                                i += 1;
                            }
                            b'0'..=b'7' => {
                                let mut val: u16 = u16::from(esc - b'0');
                                i += 1;
                                for _ in 0..2 {
                                    if let Some(&d) = raw.get(i) {
                                        if (b'0'..=b'7').contains(&d) {
                                            val = val * 8 + u16::from(d - b'0');
                                            i += 1;
                                            continue;
                                        }
                                    }
                                    break;
                                }
                                out.push((val & 0xFF) as u8);
                            }
                            other => {
                                out.push(other);
                                i += 1;
                            }
                        }
                    } else {
                        out.push(b);
                        i += 1;
                    }
                }
                Some(out)
            }
            PdfObj::HexStr(hex) => {
                let mut out = Vec::with_capacity(hex.len().div_ceil(2));
                let mut i = 0usize;
                while i < hex.len() {
                    let hi = hex_nibble(hex.get(i).copied().unwrap_or(b'0'));
                    let lo = hex_nibble(hex.get(i + 1).copied().unwrap_or(b'0'));
                    out.push((hi << 4) | lo);
                    i += 2;
                }
                Some(out)
            }
            _ => None,
        }
    }

    /// Decode a PDF text string (ASCII/PDFDocEncoding or UTF-16BE with FE FF BOM) to `String`.
    pub(crate) fn decode_text_string(&self) -> Option<String> {
        let bytes = self.decode_string_bytes()?;
        if bytes.starts_with(&[0xFE, 0xFF]) {
            let mut u16s = Vec::with_capacity((bytes.len().saturating_sub(2)) / 2);
            let mut i = 2usize;
            while i + 1 < bytes.len() {
                let hi = bytes.get(i).copied().unwrap_or(0);
                let lo = bytes.get(i + 1).copied().unwrap_or(0);
                u16s.push(u16::from_be_bytes([hi, lo]));
                i += 2;
            }
            Some(String::from_utf16_lossy(&u16s))
        } else {
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
    }
}

fn hex_nibble(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => 0,
    }
}

fn is_ws(b: u8) -> bool {
    matches!(b, 0x00 | b'\t' | b'\n' | 0x0C | b'\r' | b' ')
}

fn is_delim(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

/// Cursor-based zero-panic PDF byte parser.
struct PdfCursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> PdfCursor<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos: pos.min(data.len()),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.data.get(self.pos.saturating_add(offset)).copied()
    }

    fn remaining(&self) -> &'a [u8] {
        self.data.get(self.pos..).unwrap_or(&[])
    }

    fn skip_ws_and_comments(&mut self) {
        while let Some(b) = self.peek() {
            if is_ws(b) {
                self.pos += 1;
            } else if b == b'%' {
                while let Some(c) = self.peek() {
                    self.pos += 1;
                    if c == b'\n' || c == b'\r' {
                        break;
                    }
                }
            } else {
                break;
            }
        }
    }

    fn read_token(&mut self) -> &'a [u8] {
        self.skip_ws_and_comments();
        let start = self.pos;
        while let Some(b) = self.peek() {
            if is_ws(b) || is_delim(b) {
                break;
            }
            self.pos += 1;
        }
        self.data.get(start..self.pos).unwrap_or(&[])
    }

    fn parse_name(&mut self) -> Option<String> {
        if self.peek() != Some(b'/') {
            return None;
        }
        self.pos += 1;
        let start = self.pos;
        while let Some(b) = self.peek() {
            if is_ws(b) || is_delim(b) {
                break;
            }
            self.pos += 1;
        }
        let raw = self.data.get(start..self.pos).unwrap_or(&[]);
        Some(String::from_utf8_lossy(raw).into_owned())
    }

    fn parse_literal_string(&mut self) -> Option<Vec<u8>> {
        if self.peek() != Some(b'(') {
            return None;
        }
        self.pos += 1;
        let start = self.pos;
        let mut depth = 1usize;
        let mut escaped = false;
        while let Some(b) = self.peek() {
            if escaped {
                escaped = false;
                self.pos += 1;
                continue;
            }
            match b {
                b'\\' => {
                    escaped = true;
                    self.pos += 1;
                }
                b'(' => {
                    depth = depth.saturating_add(1);
                    self.pos += 1;
                }
                b')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        let out = self.data.get(start..self.pos).unwrap_or(&[]).to_vec();
                        self.pos += 1;
                        return Some(out);
                    }
                    self.pos += 1;
                }
                _ => {
                    self.pos += 1;
                }
            }
        }
        // Unterminated literal string: return what was read without panicking.
        Some(self.data.get(start..self.pos).unwrap_or(&[]).to_vec())
    }

    fn parse_hex_string(&mut self) -> Option<Vec<u8>> {
        if self.peek() != Some(b'<') {
            return None;
        }
        self.pos += 1;
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b == b'>' {
                let raw = self.data.get(start..self.pos).unwrap_or(&[]);
                self.pos += 1;
                let cleaned: Vec<u8> = raw
                    .iter()
                    .copied()
                    .filter(|c| c.is_ascii_hexdigit())
                    .collect();
                return Some(cleaned);
            }
            self.pos += 1;
        }
        None
    }

    fn parse_dict(&mut self, depth: usize) -> Option<BTreeMap<String, PdfObj>> {
        if depth > MAX_NESTING_DEPTH {
            return None;
        }
        if self.peek() != Some(b'<') || self.peek_at(1) != Some(b'<') {
            return None;
        }
        self.pos += 2;
        let mut map = BTreeMap::new();
        loop {
            self.skip_ws_and_comments();
            if self.peek().is_none() {
                break;
            }
            if self.peek() == Some(b'>') && self.peek_at(1) == Some(b'>') {
                self.pos += 2;
                return Some(map);
            }
            let key = self.parse_name()?;
            let val = self.parse_obj(depth + 1)?;
            map.insert(key, val);
        }
        Some(map)
    }

    fn parse_array(&mut self, depth: usize) -> Option<Vec<PdfObj>> {
        if depth > MAX_NESTING_DEPTH {
            return None;
        }
        if self.peek() != Some(b'[') {
            return None;
        }
        self.pos += 1;
        let mut items = Vec::new();
        loop {
            self.skip_ws_and_comments();
            match self.peek() {
                None => break,
                Some(b']') => {
                    self.pos += 1;
                    return Some(items);
                }
                _ => {
                    let obj = self.parse_obj(depth + 1)?;
                    items.push(obj);
                }
            }
        }
        Some(items)
    }

    fn parse_obj(&mut self, depth: usize) -> Option<PdfObj> {
        if depth > MAX_NESTING_DEPTH {
            return None;
        }
        self.skip_ws_and_comments();
        let b = self.peek()?;
        match b {
            b'/' => self.parse_name().map(PdfObj::Name),
            b'(' => self.parse_literal_string().map(PdfObj::LiteralStr),
            b'<' => {
                if self.peek_at(1) == Some(b'<') {
                    self.parse_dict(depth + 1).map(PdfObj::Dict)
                } else {
                    self.parse_hex_string().map(PdfObj::HexStr)
                }
            }
            b'[' => self.parse_array(depth + 1).map(PdfObj::Array),
            _ => {
                let tok = self.read_token();
                if tok.is_empty() {
                    return None;
                }
                if tok == b"null" {
                    return Some(PdfObj::Null);
                }
                if tok == b"true" {
                    return Some(PdfObj::Bool(true));
                }
                if tok == b"false" {
                    return Some(PdfObj::Bool(false));
                }
                let s = std::str::from_utf8(tok).ok()?;
                if let Ok(n) = s.parse::<i64>() {
                    // Check lookahead for indirect reference `<id> <gen> R`.
                    if n > 0 && n <= i64::from(u32::MAX) {
                        let saved = self.pos;
                        let g_tok = self.read_token();
                        let r_tok = self.read_token();
                        if r_tok == b"R" {
                            if let Ok(gen_str) = std::str::from_utf8(g_tok) {
                                if let Ok(gen) = gen_str.parse::<u16>() {
                                    return Some(PdfObj::Ref(n as u32, gen));
                                }
                            }
                        }
                        self.pos = saved;
                    }
                    return Some(PdfObj::Int(n));
                }
                if let Ok(f) = s.parse::<f64>() {
                    if f.is_finite() {
                        return Some(PdfObj::Real(f));
                    }
                }
                None
            }
        }
    }

    /// Parse an indirect object body (handling optional `stream ... endstream` after a Dict).
    fn parse_indirect_body(&mut self) -> Option<PdfObj> {
        let obj = self.parse_obj(0)?;
        if let PdfObj::Dict(dict) = obj {
            let saved = self.pos;
            let next_tok = self.read_token();
            if next_tok == b"stream" {
                // ISO 32000-1 §7.3.8.1: `stream` is followed by `\r\n` or `\n` (never bare `\r`
                // unless non-compliant; tolerate `\r\n`, `\n`, or `\r`).
                if self.peek() == Some(b'\r') && self.peek_at(1) == Some(b'\n') {
                    self.pos += 2;
                } else if matches!(self.peek(), Some(b'\n' | b'\r')) {
                    self.pos += 1;
                }
                let stream_start = self.pos;
                let direct_len = dict
                    .get("Length")
                    .and_then(PdfObj::as_int)
                    .filter(|&l| l >= 0)
                    .map(|l| l as usize);

                // Fast path: direct `/Length` lands right on `endstream`.
                if let Some(len) = direct_len {
                    if let Some(end_pos) = stream_start.checked_add(len) {
                        if end_pos <= self.data.len() {
                            let mut probe = end_pos;
                            while probe < self.data.len()
                                && matches!(
                                    self.data.get(probe).copied(),
                                    Some(b'\r' | b'\n' | b' ')
                                )
                            {
                                probe += 1;
                            }
                            if self.data.get(probe..probe.saturating_add(9)) == Some(b"endstream") {
                                let stream_bytes =
                                    self.data.get(stream_start..end_pos).unwrap_or(&[]).to_vec();
                                self.pos = probe + 9;
                                return Some(PdfObj::Stream {
                                    dict,
                                    data: stream_bytes,
                                });
                            }
                        }
                    }
                }

                // Fallback: scan for `endstream` (handles indirect `/Length N 0 R`).
                let rem = self.remaining();
                if let Some(rel) = find_subslice(rem, b"endstream") {
                    let mut raw_end = stream_start + rel;
                    // Trim the single EOL right before `endstream` if present.
                    if raw_end >= stream_start + 2
                        && self.data.get(raw_end - 2..raw_end) == Some(b"\r\n")
                    {
                        raw_end -= 2;
                    } else if raw_end > stream_start
                        && matches!(self.data.get(raw_end - 1).copied(), Some(b'\n' | b'\r'))
                    {
                        raw_end -= 1;
                    }
                    let stream_bytes = self.data.get(stream_start..raw_end).unwrap_or(&[]).to_vec();
                    self.pos = stream_start + rel + 9;
                    return Some(PdfObj::Stream {
                        dict,
                        data: stream_bytes,
                    });
                }
                return None;
            }
            self.pos = saved;
            return Some(PdfObj::Dict(dict));
        }
        Some(obj)
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[derive(Debug)]
pub(crate) struct ParsedPdf {
    pub(crate) objects: BTreeMap<u32, PdfObj>,
    pub(crate) root_id: u32,
    pub(crate) info_id: Option<u32>,
    pub(crate) encrypted: bool,
    pub(crate) has_trailer_id: bool,
    pub(crate) trailer_id: Option<PdfObj>,
}

/// Decompress a `/FlateDecode` stream with a hard upper bound on output bytes.
pub(crate) fn flate_decompress_capped(data: &[u8], cap: usize) -> Option<Vec<u8>> {
    let mut dec = ZlibDecoder::new(data);
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = dec.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        if out.len().saturating_add(n) > cap {
            return None;
        }
        out.extend_from_slice(buf.get(..n).unwrap_or(&[]));
    }
    Some(out)
}

/// Unpack a PDF 1.5+ `/ObjStm` compressed object stream into `objects`.
fn unpack_objstm(
    dict: &BTreeMap<String, PdfObj>,
    raw_data: &[u8],
    objects: &mut BTreeMap<u32, PdfObj>,
) {
    let Some(n_objs) = dict.get("N").and_then(PdfObj::as_int).filter(|&n| n > 0) else {
        return;
    };
    let Some(first) = dict
        .get("First")
        .and_then(PdfObj::as_int)
        .filter(|&f| f >= 0)
    else {
        return;
    };
    let is_flate = match dict.get("Filter") {
        Some(PdfObj::Name(s)) => s == "FlateDecode",
        Some(PdfObj::Array(arr)) => {
            arr.len() == 1 && arr.first().and_then(PdfObj::as_name) == Some("FlateDecode")
        }
        None => false,
        _ => return,
    };
    let decoded_owned;
    let payload: &[u8] = if is_flate {
        let Some(d) = flate_decompress_capped(raw_data, MAX_OBJSTM_DECOMPRESSED_BYTES) else {
            return;
        };
        decoded_owned = d;
        &decoded_owned
    } else if dict.get("Filter").is_none() {
        raw_data
    } else {
        return;
    };

    let first_off = first as usize;
    if first_off > payload.len() {
        return;
    }
    let mut hdr = PdfCursor::new(payload.get(..first_off).unwrap_or(&[]), 0);
    let mut entries: Vec<(u32, usize)> = Vec::new();
    for _ in 0..(n_objs.min(100_000) as usize) {
        let Some(PdfObj::Int(oid)) = hdr.parse_obj(0) else {
            break;
        };
        let Some(PdfObj::Int(rel_off)) = hdr.parse_obj(0) else {
            break;
        };
        if oid > 0 && oid <= i64::from(u32::MAX) && rel_off >= 0 {
            entries.push((oid as u32, rel_off as usize));
        }
    }
    for (oid, rel_off) in entries {
        let abs_off = first_off.saturating_add(rel_off);
        if abs_off < payload.len() {
            let mut cur = PdfCursor::new(payload, abs_off);
            if let Some(obj) = cur.parse_obj(0) {
                // Only fill if not overridden by an uncompressed incremental object.
                objects.entry(oid).or_insert(obj);
            }
        }
    }
}

/// Parse an input PDF byte buffer into indirect objects and its catalog `/Root`.
/// When `allow_encrypted` is `true`, encrypted PDFs still return a `ParsedPdf` with
/// `encrypted = true` (used by structural preflight validators).
pub(crate) fn parse_pdf_document_lenient(
    bytes: &[u8],
    doc_idx: usize,
    allow_encrypted: bool,
) -> Result<ParsedPdf, RenderError> {
    let header_window = bytes.get(..bytes.len().min(1024)).unwrap_or(&[]);
    if find_subslice(header_window, b"%PDF-").is_none() {
        return Err(RenderError::InvalidInput(format!(
            "input PDF #{idx} is missing %PDF- header",
            idx = doc_idx + 1
        )));
    }

    let mut objects: BTreeMap<u32, PdfObj> = BTreeMap::new();
    let mut root_id: Option<u32> = None;
    let mut info_id: Option<u32> = None;
    let mut encrypted = false;
    let mut has_trailer_id = false;
    let mut trailer_id: Option<PdfObj> = None;

    let mut cur = PdfCursor::new(bytes, 0);
    while cur.pos < bytes.len() {
        cur.skip_ws_and_comments();
        if cur.pos >= bytes.len() {
            break;
        }
        let tok_start = cur.pos;
        let tok = cur.read_token();
        if tok.is_empty() {
            // Skip delimiter byte so we always make forward progress.
            cur.pos = tok_start.saturating_add(1);
            continue;
        }

        if tok == b"trailer" {
            cur.skip_ws_and_comments();
            if let Some(dict) = cur.parse_dict(0) {
                if dict.contains_key("Encrypt") {
                    encrypted = true;
                }
                if let Some(id_obj) = dict.get("ID") {
                    if let Some(id_arr) = id_obj.as_array() {
                        if id_arr.len() >= 2
                            && id_arr
                                .iter()
                                .take(2)
                                .all(|o| o.decode_string_bytes().is_some_and(|b| !b.is_empty()))
                        {
                            has_trailer_id = true;
                            trailer_id = Some(id_obj.clone());
                        }
                    }
                }
                if let Some(r) = dict.get("Root").and_then(PdfObj::as_ref) {
                    root_id = Some(r);
                }
                if let Some(i) = dict.get("Info").and_then(PdfObj::as_ref) {
                    info_id = Some(i);
                }
            }
            continue;
        }

        // Check for indirect object header `<obj_num> <gen_num> obj`.
        if tok.iter().all(u8::is_ascii_digit) {
            if let Ok(id_str) = std::str::from_utf8(tok) {
                if let Ok(obj_num) = id_str.parse::<u32>() {
                    let saved = cur.pos;
                    let g_tok = cur.read_token();
                    let kw_tok = cur.read_token();
                    if kw_tok == b"obj"
                        && !g_tok.is_empty()
                        && g_tok.iter().all(u8::is_ascii_digit)
                        && obj_num > 0
                    {
                        if let Some(obj) = cur.parse_indirect_body() {
                            // Extract trailer info from PDF 1.5+ `/XRef` streams if present.
                            if let Some(d) = obj.as_dict() {
                                if d.get("Type").and_then(PdfObj::as_name) == Some("XRef") {
                                    if d.contains_key("Encrypt") {
                                        encrypted = true;
                                    }
                                    if let Some(id_obj) = d.get("ID") {
                                        if let Some(id_arr) = id_obj.as_array() {
                                            if id_arr.len() >= 2
                                                && id_arr.iter().take(2).all(|o| {
                                                    o.decode_string_bytes()
                                                        .is_some_and(|b| !b.is_empty())
                                                })
                                            {
                                                has_trailer_id = true;
                                                trailer_id = Some(id_obj.clone());
                                            }
                                        }
                                    }
                                    if let Some(r) = d.get("Root").and_then(PdfObj::as_ref) {
                                        root_id = Some(r);
                                    }
                                    if let Some(i) = d.get("Info").and_then(PdfObj::as_ref) {
                                        info_id = Some(i);
                                    }
                                }
                            }
                            objects.insert(obj_num, obj);
                            // Consume optional `endobj`.
                            let after_body = cur.pos;
                            if cur.read_token() != b"endobj" {
                                cur.pos = after_body;
                            }
                            continue;
                        }
                    }
                    cur.pos = saved;
                }
            }
        }
    }

    if encrypted && !allow_encrypted {
        return Err(RenderError::InvalidInput(format!(
            "input PDF #{idx} is encrypted and cannot be merged",
            idx = doc_idx + 1
        )));
    }

    // Unpack any PDF 1.5+ `/ObjStm` compressed object streams (skip when encrypted).
    if !encrypted {
        let objstms: Vec<(BTreeMap<String, PdfObj>, Vec<u8>)> = objects
            .values()
            .filter_map(|o| match o {
                PdfObj::Stream { dict, data }
                    if dict.get("Type").and_then(PdfObj::as_name) == Some("ObjStm") =>
                {
                    Some((dict.clone(), data.clone()))
                }
                _ => None,
            })
            .collect();
        for (dict, data) in objstms {
            unpack_objstm(&dict, &data, &mut objects);
        }
    }

    // Fallback: if trailer didn't specify `/Root`, look for `/Type /Catalog`.
    let root_id = root_id.or_else(|| {
        objects.iter().find_map(|(&id, o)| {
            o.as_dict()
                .filter(|d| d.get("Type").and_then(PdfObj::as_name) == Some("Catalog"))
                .map(|_| id)
        })
    });

    let Some(root_id) = root_id else {
        return Err(RenderError::InvalidInput(format!(
            "input PDF #{idx} has no valid /Root catalog",
            idx = doc_idx + 1
        )));
    };

    Ok(ParsedPdf {
        objects,
        root_id,
        info_id,
        encrypted,
        has_trailer_id,
        trailer_id,
    })
}

fn parse_pdf_document(bytes: &[u8], doc_idx: usize) -> Result<ParsedPdf, RenderError> {
    parse_pdf_document_lenient(bytes, doc_idx, false)
}

#[derive(Debug, Clone, Default)]
struct InheritedPageProps {
    media_box: Option<PdfObj>,
    crop_box: Option<PdfObj>,
    rotate: Option<PdfObj>,
    resources: Option<PdfObj>,
}

struct CollectedPage {
    old_id: u32,
    dict: BTreeMap<String, PdfObj>,
}

fn collect_pages_rec(
    doc: &ParsedPdf,
    node_id: u32,
    inherited: &InheritedPageProps,
    visited: &mut BTreeSet<u32>,
    pages_nodes: &mut BTreeSet<u32>,
    out: &mut Vec<CollectedPage>,
    depth: usize,
) -> Result<(), RenderError> {
    if depth > MAX_NESTING_DEPTH || out.len() >= MAX_MERGED_PAGES {
        return Ok(());
    }
    if !visited.insert(node_id) {
        return Ok(());
    }
    let Some(dict) = doc.objects.get(&node_id).and_then(PdfObj::as_dict) else {
        return Ok(());
    };
    let node_type = dict.get("Type").and_then(PdfObj::as_name);
    let mut cur_inh = inherited.clone();
    if let Some(mb) = dict.get("MediaBox") {
        cur_inh.media_box = Some(mb.clone());
    }
    if let Some(cb) = dict.get("CropBox") {
        cur_inh.crop_box = Some(cb.clone());
    }
    if let Some(rot) = dict.get("Rotate") {
        cur_inh.rotate = Some(rot.clone());
    }
    if let Some(res) = dict.get("Resources") {
        cur_inh.resources = Some(res.clone());
    }

    if node_type == Some("Pages") || dict.contains_key("Kids") {
        pages_nodes.insert(node_id);
        let kids_obj = match dict.get("Kids") {
            Some(PdfObj::Ref(r, _)) => doc.objects.get(r),
            other => other,
        };
        if let Some(kids) = kids_obj.and_then(PdfObj::as_array) {
            for kid in kids {
                if let Some(kid_id) = kid.as_ref() {
                    collect_pages_rec(doc, kid_id, &cur_inh, visited, pages_nodes, out, depth + 1)?;
                }
            }
        }
    } else if node_type == Some("Page") {
        let mut page_dict = dict.clone();
        if !page_dict.contains_key("MediaBox") {
            if let Some(mb) = cur_inh.media_box {
                page_dict.insert("MediaBox".to_string(), mb);
            }
        }
        if !page_dict.contains_key("CropBox") {
            if let Some(cb) = cur_inh.crop_box {
                page_dict.insert("CropBox".to_string(), cb);
            }
        }
        if !page_dict.contains_key("Rotate") {
            if let Some(rot) = cur_inh.rotate {
                page_dict.insert("Rotate".to_string(), rot);
            }
        }
        if !page_dict.contains_key("Resources") {
            if let Some(res) = cur_inh.resources {
                page_dict.insert("Resources".to_string(), res);
            }
        }
        // Remove parent / structure back-pointers that belong to the old document tree.
        page_dict.remove("Parent");
        page_dict.remove("StructParents");
        page_dict.remove("B");
        out.push(CollectedPage {
            old_id: node_id,
            dict: page_dict,
        });
    }
    Ok(())
}

/// Collect every indirect object ID referenced anywhere inside `obj`.
fn collect_refs(obj: &PdfObj, out: &mut Vec<u32>, depth: usize) {
    if depth > MAX_NESTING_DEPTH {
        return;
    }
    match obj {
        PdfObj::Ref(id, _) => out.push(*id),
        PdfObj::Array(arr) => {
            for item in arr {
                collect_refs(item, out, depth + 1);
            }
        }
        PdfObj::Dict(d) | PdfObj::Stream { dict: d, .. } => {
            for (k, v) in d {
                if k == "Parent" || k == "StructTreeRoot" {
                    continue;
                }
                collect_refs(v, out, depth + 1);
            }
        }
        _ => {}
    }
}

/// Rewrite all indirect object references in `obj` using `id_map`, dropping references
/// to excluded or nonexistent objects by replacing them with `PdfObj::Null`.
fn remap_obj(obj: &PdfObj, id_map: &BTreeMap<u32, u32>, depth: usize) -> PdfObj {
    if depth > MAX_NESTING_DEPTH {
        return PdfObj::Null;
    }
    match obj {
        PdfObj::Null => PdfObj::Null,
        PdfObj::Bool(b) => PdfObj::Bool(*b),
        PdfObj::Int(n) => PdfObj::Int(*n),
        PdfObj::Real(f) => PdfObj::Real(*f),
        PdfObj::Name(s) => PdfObj::Name(s.clone()),
        PdfObj::LiteralStr(b) => PdfObj::LiteralStr(b.clone()),
        PdfObj::HexStr(b) => PdfObj::HexStr(b.clone()),
        PdfObj::Ref(id, _) => match id_map.get(id) {
            Some(&new_id) => PdfObj::Ref(new_id, 0),
            None => PdfObj::Null,
        },
        PdfObj::Array(arr) => PdfObj::Array(
            arr.iter()
                .map(|v| remap_obj(v, id_map, depth + 1))
                .collect(),
        ),
        PdfObj::Dict(d) => {
            let mut out = BTreeMap::new();
            for (k, v) in d {
                out.insert(k.clone(), remap_obj(v, id_map, depth + 1));
            }
            PdfObj::Dict(out)
        }
        PdfObj::Stream { dict, data } => {
            let mut out = BTreeMap::new();
            for (k, v) in dict {
                if k == "Length" {
                    continue;
                }
                out.insert(k.clone(), remap_obj(v, id_map, depth + 1));
            }
            out.insert("Length".to_string(), PdfObj::Int(data.len() as i64));
            PdfObj::Stream {
                dict: out,
                data: data.clone(),
            }
        }
    }
}

/// Extracted outline bookmark item ready to be linked into the merged `/Outlines` tree.
struct OutlineItem {
    title: PdfObj,
    dest: Option<PdfObj>,
    action: Option<PdfObj>,
    color: Option<PdfObj>,
    flags: Option<PdfObj>,
    children: Vec<OutlineItem>,
}

fn collect_outline_siblings(
    doc: &ParsedPdf,
    first_id: u32,
    visited: &mut BTreeSet<u32>,
    depth: usize,
) -> Vec<OutlineItem> {
    let mut items = Vec::new();
    if depth > MAX_NESTING_DEPTH {
        return items;
    }
    let mut cur = Some(first_id);
    while let Some(id) = cur {
        if !visited.insert(id) {
            break;
        }
        let Some(dict) = doc.objects.get(&id).and_then(PdfObj::as_dict) else {
            break;
        };
        let next_id = dict.get("Next").and_then(PdfObj::as_ref);
        if let Some(title) = dict.get("Title").cloned() {
            let children = match dict.get("First").and_then(PdfObj::as_ref) {
                Some(child_first) => collect_outline_siblings(doc, child_first, visited, depth + 1),
                None => Vec::new(),
            };
            items.push(OutlineItem {
                title,
                dest: dict.get("Dest").cloned(),
                action: dict.get("A").cloned(),
                color: dict.get("C").cloned(),
                flags: dict.get("F").cloned(),
                children,
            });
        }
        cur = next_id;
    }
    items
}

fn remap_outline_item(item: &OutlineItem, id_map: &BTreeMap<u32, u32>) -> OutlineItem {
    OutlineItem {
        title: remap_obj(&item.title, id_map, 0),
        dest: item.dest.as_ref().map(|d| remap_obj(d, id_map, 0)),
        action: item.action.as_ref().map(|a| remap_obj(a, id_map, 0)),
        color: item.color.as_ref().map(|c| remap_obj(c, id_map, 0)),
        flags: item.flags.as_ref().map(|f| remap_obj(f, id_map, 0)),
        children: item
            .children
            .iter()
            .map(|c| remap_outline_item(c, id_map))
            .collect(),
    }
}

fn collect_outline_refs(item: &OutlineItem, out: &mut Vec<u32>) {
    collect_refs(&item.title, out, 0);
    if let Some(d) = &item.dest {
        collect_refs(d, out, 0);
    }
    if let Some(a) = &item.action {
        collect_refs(a, out, 0);
    }
    for c in &item.children {
        collect_outline_refs(c, out);
    }
}

/// Emit a list of sibling `OutlineItem`s into `out_objects`, returning `(first_id, last_id, total_visible_count)`.
fn emit_outline_level(
    items: &[OutlineItem],
    parent_id: u32,
    next_id: &mut u32,
    out_objects: &mut BTreeMap<u32, PdfObj>,
) -> Option<(u32, u32, usize)> {
    if items.is_empty() {
        return None;
    }
    let ids: Vec<u32> = items
        .iter()
        .map(|_| {
            let id = *next_id;
            *next_id += 1;
            id
        })
        .collect();
    let mut total_count = items.len();
    for (idx, item) in items.iter().enumerate() {
        let Some(&my_id) = ids.get(idx) else {
            continue;
        };
        let mut d = BTreeMap::new();
        d.insert("Title".to_string(), item.title.clone());
        d.insert("Parent".to_string(), PdfObj::Ref(parent_id, 0));
        if idx > 0 {
            if let Some(&prev_id) = ids.get(idx - 1) {
                d.insert("Prev".to_string(), PdfObj::Ref(prev_id, 0));
            }
        }
        if let Some(&nxt_id) = ids.get(idx + 1) {
            d.insert("Next".to_string(), PdfObj::Ref(nxt_id, 0));
        }
        if let Some(dest) = &item.dest {
            d.insert("Dest".to_string(), dest.clone());
        }
        if let Some(action) = &item.action {
            d.insert("A".to_string(), action.clone());
        }
        if let Some(color) = &item.color {
            d.insert("C".to_string(), color.clone());
        }
        if let Some(flags) = &item.flags {
            d.insert("F".to_string(), flags.clone());
        }
        if let Some((c_first, c_last, c_count)) =
            emit_outline_level(&item.children, my_id, next_id, out_objects)
        {
            d.insert("First".to_string(), PdfObj::Ref(c_first, 0));
            d.insert("Last".to_string(), PdfObj::Ref(c_last, 0));
            d.insert("Count".to_string(), PdfObj::Int(c_count as i64));
            total_count += c_count;
        }
        out_objects.insert(my_id, PdfObj::Dict(d));
    }
    let first_id = ids.first().copied()?;
    let last_id = ids.last().copied()?;
    Some((first_id, last_id, total_count))
}

fn format_real(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    let v = if v.abs() < 1e-6 { 0.0 } else { v };
    let s = format!("{v:.4}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn serialize_obj(obj: &PdfObj, out: &mut Vec<u8>) {
    match obj {
        PdfObj::Null => out.extend_from_slice(b"null"),
        PdfObj::Bool(true) => out.extend_from_slice(b"true"),
        PdfObj::Bool(false) => out.extend_from_slice(b"false"),
        PdfObj::Int(n) => {
            let s = n.to_string();
            out.extend_from_slice(s.as_bytes());
        }
        PdfObj::Real(f) => {
            let s = format_real(*f);
            out.extend_from_slice(s.as_bytes());
        }
        PdfObj::Name(name) => {
            out.push(b'/');
            out.extend_from_slice(name.as_bytes());
        }
        PdfObj::LiteralStr(bytes) => {
            out.push(b'(');
            out.extend_from_slice(bytes);
            out.push(b')');
        }
        PdfObj::HexStr(bytes) => {
            out.push(b'<');
            out.extend_from_slice(bytes);
            out.push(b'>');
        }
        PdfObj::Ref(id, gen) => {
            let s = format!("{id} {gen} R");
            out.extend_from_slice(s.as_bytes());
        }
        PdfObj::Array(arr) => {
            out.push(b'[');
            for (i, item) in arr.iter().enumerate() {
                if i > 0 {
                    out.push(b' ');
                }
                serialize_obj(item, out);
            }
            out.push(b']');
        }
        PdfObj::Dict(map) => {
            out.extend_from_slice(b"<<");
            for (k, v) in map {
                out.push(b' ');
                out.push(b'/');
                out.extend_from_slice(k.as_bytes());
                out.push(b' ');
                serialize_obj(v, out);
            }
            out.extend_from_slice(b" >>");
        }
        PdfObj::Stream { dict, data } => {
            out.extend_from_slice(b"<<");
            for (k, v) in dict {
                if k == "Length" {
                    continue;
                }
                out.push(b' ');
                out.push(b'/');
                out.extend_from_slice(k.as_bytes());
                out.push(b' ');
                serialize_obj(v, out);
            }
            let len_entry = format!(" /Length {} >>\nstream\n", data.len());
            out.extend_from_slice(len_entry.as_bytes());
            out.extend_from_slice(data);
            out.extend_from_slice(b"\nendstream");
        }
    }
}

/// Merge `N` rendered PDF byte slices into a single deterministic ISO 32000-1 (PDF 1.7)
/// multi-page document.
///
/// Preserves per-page `/MediaBox` (including mixed portrait/landscape), embedded fonts,
/// images, vector graphics, `/Link` annotations, `/AcroForm` widgets, and `/Outlines`
/// bookmarks. Passes Poppler (`pdfinfo`, `pdftotext`, `pdftoppm`) with zero stderr.
pub fn merge_pdfs(inputs: &[&[u8]]) -> Result<PdfArtifact, RenderError> {
    if inputs.is_empty() {
        return Err(RenderError::InvalidInput(
            "merge_pdfs requires at least one input PDF".to_string(),
        ));
    }

    // Object 1 = unified Catalog, Object 2 = unified Pages root.
    let catalog_id: u32 = 1;
    let pages_root_id: u32 = 2;
    let mut next_id: u32 = 3;

    let mut out_objects: BTreeMap<u32, PdfObj> = BTreeMap::new();
    let mut merged_page_ids: Vec<u32> = Vec::new();
    let mut merged_outlines: Vec<OutlineItem> = Vec::new();
    let mut merged_acroform_fields: Vec<PdfObj> = Vec::new();
    let mut merged_acroform_dr: Option<PdfObj> = None;
    let mut merged_acroform_da: Option<PdfObj> = None;
    let mut first_info_dict: Option<BTreeMap<String, PdfObj>> = None;

    for (doc_idx, raw_pdf) in inputs.iter().enumerate() {
        let doc = parse_pdf_document(raw_pdf, doc_idx)?;
        let Some(catalog) = doc.objects.get(&doc.root_id).and_then(PdfObj::as_dict) else {
            return Err(RenderError::InvalidInput(format!(
                "input PDF #{idx} catalog object {} is missing",
                doc.root_id,
                idx = doc_idx + 1
            )));
        };
        let Some(pages_id) = catalog.get("Pages").and_then(PdfObj::as_ref) else {
            return Err(RenderError::InvalidInput(format!(
                "input PDF #{idx} catalog is missing /Pages reference",
                idx = doc_idx + 1
            )));
        };

        let mut visited_pages = BTreeSet::new();
        let mut old_pages_nodes = BTreeSet::new();
        let mut collected_pages = Vec::new();
        collect_pages_rec(
            &doc,
            pages_id,
            &InheritedPageProps::default(),
            &mut visited_pages,
            &mut old_pages_nodes,
            &mut collected_pages,
            0,
        )?;
        if collected_pages.is_empty() {
            return Err(RenderError::InvalidInput(format!(
                "input PDF #{idx} contains zero pages",
                idx = doc_idx + 1
            )));
        }
        if merged_page_ids.len().saturating_add(collected_pages.len()) > MAX_MERGED_PAGES {
            return Err(RenderError::InvalidInput(format!(
                "merged PDF exceeds maximum page limit ({MAX_MERGED_PAGES})"
            )));
        }

        // Preserve first document's non-reference `/Info` metadata entries (Title/Author/etc.).
        if first_info_dict.is_none() {
            if let Some(iid) = doc.info_id {
                if let Some(idict) = doc.objects.get(&iid).and_then(PdfObj::as_dict) {
                    let mut clean_info = BTreeMap::new();
                    for (k, v) in idict {
                        if !matches!(v, PdfObj::Ref(_, _)) {
                            clean_info.insert(k.clone(), v.clone());
                        }
                    }
                    if !clean_info.is_empty() {
                        first_info_dict = Some(clean_info);
                    }
                }
            }
        }

        // Pre-allocate new IDs for every page in this document so intra-document links
        // and `/Outlines` destinations remap to the exact right merged page ID.
        let mut id_map: BTreeMap<u32, u32> = BTreeMap::new();
        let mut excluded: BTreeSet<u32> = old_pages_nodes;
        excluded.insert(doc.root_id);
        if let Some(st) = catalog.get("StructTreeRoot").and_then(PdfObj::as_ref) {
            excluded.insert(st);
        }

        for page in &collected_pages {
            let new_pid = next_id;
            next_id += 1;
            id_map.insert(page.old_id, new_pid);
            merged_page_ids.push(new_pid);
        }

        // Seed reachability queue from all collected page dictionaries.
        let mut queue: VecDeque<u32> = VecDeque::new();
        let mut enqueued: BTreeSet<u32> = BTreeSet::new();
        for page in &collected_pages {
            enqueued.insert(page.old_id);
            let mut refs = Vec::new();
            for v in page.dict.values() {
                collect_refs(v, &mut refs, 0);
            }
            for r in refs {
                if !excluded.contains(&r) && doc.objects.contains_key(&r) && enqueued.insert(r) {
                    id_map.entry(r).or_insert_with(|| {
                        let id = next_id;
                        next_id += 1;
                        id
                    });
                    queue.push_back(r);
                }
            }
        }

        // Also seed reachability from this document's `/Outlines` (bookmarks) and `/AcroForm`.
        let doc_outlines: Vec<OutlineItem> = catalog
            .get("Outlines")
            .and_then(PdfObj::as_ref)
            .and_then(|oid| doc.objects.get(&oid).and_then(PdfObj::as_dict))
            .and_then(|od| od.get("First").and_then(PdfObj::as_ref))
            .map(|first_id| {
                let mut vis = BTreeSet::new();
                collect_outline_siblings(&doc, first_id, &mut vis, 0)
            })
            .unwrap_or_default();

        for item in &doc_outlines {
            let mut refs = Vec::new();
            collect_outline_refs(item, &mut refs);
            for r in refs {
                if !excluded.contains(&r) && doc.objects.contains_key(&r) && enqueued.insert(r) {
                    id_map.entry(r).or_insert_with(|| {
                        let id = next_id;
                        next_id += 1;
                        id
                    });
                    queue.push_back(r);
                }
            }
        }

        // Seed `/AcroForm` fields & default resources if present.
        let doc_acroform_dict: Option<BTreeMap<String, PdfObj>> = match catalog.get("AcroForm") {
            Some(PdfObj::Ref(r, _)) => doc.objects.get(r).and_then(PdfObj::as_dict).cloned(),
            Some(PdfObj::Dict(d)) => Some(d.clone()),
            _ => None,
        };
        if let Some(ref af) = doc_acroform_dict {
            let mut refs = Vec::new();
            if let Some(fields) = af.get("Fields") {
                collect_refs(fields, &mut refs, 0);
            }
            if let Some(dr) = af.get("DR") {
                collect_refs(dr, &mut refs, 0);
            }
            for r in refs {
                if !excluded.contains(&r) && doc.objects.contains_key(&r) && enqueued.insert(r) {
                    id_map.entry(r).or_insert_with(|| {
                        let id = next_id;
                        next_id += 1;
                        id
                    });
                    queue.push_back(r);
                }
            }
        }

        // BFS copy all reachable dependent objects with remapped IDs.
        while let Some(old_id) = queue.pop_front() {
            let Some(orig_obj) = doc.objects.get(&old_id) else {
                continue;
            };
            let mut refs = Vec::new();
            collect_refs(orig_obj, &mut refs, 0);
            for r in refs {
                if !excluded.contains(&r) && doc.objects.contains_key(&r) && enqueued.insert(r) {
                    id_map.entry(r).or_insert_with(|| {
                        let id = next_id;
                        next_id += 1;
                        id
                    });
                    queue.push_back(r);
                }
            }
            if let Some(&new_id) = id_map.get(&old_id) {
                let remapped = remap_obj(orig_obj, &id_map, 0);
                out_objects.insert(new_id, remapped);
            }
        }

        // Emit remapped `/Page` objects pointing to the unified `/Pages` root.
        for page in collected_pages {
            if let Some(&new_pid) = id_map.get(&page.old_id) {
                let mut remapped_dict = match remap_obj(&PdfObj::Dict(page.dict), &id_map, 0) {
                    PdfObj::Dict(d) => d,
                    _ => BTreeMap::new(),
                };
                remapped_dict.insert("Type".to_string(), PdfObj::Name("Page".to_string()));
                remapped_dict.insert("Parent".to_string(), PdfObj::Ref(pages_root_id, 0));
                out_objects.insert(new_pid, PdfObj::Dict(remapped_dict));
            }
        }

        // Append remapped outlines.
        for item in &doc_outlines {
            merged_outlines.push(remap_outline_item(item, &id_map));
        }

        // Append remapped `/AcroForm` fields.
        if let Some(af) = doc_acroform_dict {
            if let Some(fields_arr) = match af.get("Fields") {
                Some(PdfObj::Ref(r, _)) => doc.objects.get(r).and_then(PdfObj::as_array),
                Some(PdfObj::Array(a)) => Some(a.as_slice()),
                _ => None,
            } {
                for f in fields_arr {
                    let rf = remap_obj(f, &id_map, 0);
                    if !matches!(rf, PdfObj::Null) {
                        merged_acroform_fields.push(rf);
                    }
                }
            }
            if merged_acroform_dr.is_none() {
                if let Some(dr) = af.get("DR") {
                    merged_acroform_dr = Some(remap_obj(dr, &id_map, 0));
                }
            }
            if merged_acroform_da.is_none() {
                if let Some(da) = af.get("DA") {
                    merged_acroform_da = Some(remap_obj(da, &id_map, 0));
                }
            }
        }
    }

    // Build unified `/Pages` object (ID 2).
    let mut pages_dict = BTreeMap::new();
    pages_dict.insert("Type".to_string(), PdfObj::Name("Pages".to_string()));
    pages_dict.insert(
        "Kids".to_string(),
        PdfObj::Array(
            merged_page_ids
                .iter()
                .map(|&id| PdfObj::Ref(id, 0))
                .collect(),
        ),
    );
    pages_dict.insert(
        "Count".to_string(),
        PdfObj::Int(merged_page_ids.len() as i64),
    );
    out_objects.insert(pages_root_id, PdfObj::Dict(pages_dict));

    // Build unified `/Outlines` tree if any input PDF had bookmarks.
    let outlines_root_id = if !merged_outlines.is_empty() {
        let root_oid = next_id;
        next_id += 1;
        if let Some((first_id, last_id, total)) =
            emit_outline_level(&merged_outlines, root_oid, &mut next_id, &mut out_objects)
        {
            let mut od = BTreeMap::new();
            od.insert("Type".to_string(), PdfObj::Name("Outlines".to_string()));
            od.insert("First".to_string(), PdfObj::Ref(first_id, 0));
            od.insert("Last".to_string(), PdfObj::Ref(last_id, 0));
            od.insert("Count".to_string(), PdfObj::Int(total as i64));
            out_objects.insert(root_oid, PdfObj::Dict(od));
            Some(root_oid)
        } else {
            None
        }
    } else {
        None
    };

    // Build unified `/Catalog` (ID 1).
    let mut catalog_dict = BTreeMap::new();
    catalog_dict.insert("Type".to_string(), PdfObj::Name("Catalog".to_string()));
    catalog_dict.insert("Pages".to_string(), PdfObj::Ref(pages_root_id, 0));
    if let Some(oid) = outlines_root_id {
        catalog_dict.insert("Outlines".to_string(), PdfObj::Ref(oid, 0));
    }
    if !merged_acroform_fields.is_empty() {
        let mut af = BTreeMap::new();
        af.insert("Fields".to_string(), PdfObj::Array(merged_acroform_fields));
        af.insert("NeedAppearances".to_string(), PdfObj::Bool(true));
        if let Some(dr) = merged_acroform_dr {
            af.insert("DR".to_string(), dr);
        }
        if let Some(da) = merged_acroform_da {
            af.insert("DA".to_string(), da);
        }
        catalog_dict.insert("AcroForm".to_string(), PdfObj::Dict(af));
    }
    out_objects.insert(catalog_id, PdfObj::Dict(catalog_dict));

    // Optional `/Info` dictionary.
    let info_obj_id = {
        let mut info = first_info_dict.unwrap_or_default();
        info.insert(
            "Producer".to_string(),
            PdfObj::LiteralStr(b"html-css-pdf-rs".to_vec()),
        );
        let id = next_id;
        next_id += 1;
        out_objects.insert(id, PdfObj::Dict(info));
        id
    };

    // Deterministic PDF 1.7 serialization with strict 20-byte xref entries.
    let total_objects = next_id as usize;
    let mut pdf_bytes: Vec<u8> = Vec::with_capacity(4096);
    pdf_bytes.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets: Vec<Option<usize>> = vec![None; total_objects];
    for id in 1..next_id {
        if let Some(obj) = out_objects.get(&id) {
            if let Some(slot) = offsets.get_mut(id as usize) {
                *slot = Some(pdf_bytes.len());
            }
            let hdr = format!("{id} 0 obj\n");
            pdf_bytes.extend_from_slice(hdr.as_bytes());
            serialize_obj(obj, &mut pdf_bytes);
            pdf_bytes.extend_from_slice(b"\nendobj\n");
        }
    }

    let xref_offset = pdf_bytes.len();
    let mut xref_str = String::with_capacity(total_objects * 22 + 128);
    let _ = writeln!(xref_str, "xref");
    let _ = writeln!(xref_str, "0 {total_objects}");
    xref_str.push_str("0000000000 65535 f \n");
    for id in 1..total_objects {
        match offsets.get(id).copied().flatten() {
            Some(off) => {
                let _ = writeln!(xref_str, "{off:010} 00000 n ");
            }
            None => {
                xref_str.push_str("0000000000 65535 f \n");
            }
        }
    }
    let _ = writeln!(xref_str, "trailer");
    let _ = writeln!(
        xref_str,
        "<< /Size {total_objects} /Root {catalog_id} 0 R /Info {info_obj_id} 0 R >>"
    );
    let _ = writeln!(xref_str, "startxref");
    let _ = writeln!(xref_str, "{xref_offset}");
    xref_str.push_str("%%EOF\n");
    pdf_bytes.extend_from_slice(xref_str.as_bytes());

    let info = inspect_pdf(&pdf_bytes)?;
    let (page_width_pt, page_height_pt) = info
        .media_boxes
        .first()
        .map_or((595.28, 841.89), |mb| (mb[2] - mb[0], mb[3] - mb[1]));

    Ok(PdfArtifact {
        bytes: pdf_bytes,
        page_count: merged_page_ids.len(),
        page_width_pt,
        page_height_pt,
        extracted_text: String::new(),
        vector_op_count: info.vector_op_count,
    })
}

/// Parse a 1-based inclusive page-range expression such as `"1-2,4"`, `"3-"`, `"-2"`,
/// or `"all"` against `total_pages`.
pub fn parse_page_ranges(ranges: &str, total_pages: usize) -> Result<Vec<usize>, RenderError> {
    if total_pages == 0 {
        return Err(RenderError::InvalidInput(
            "cannot select page ranges from a zero-page PDF".to_string(),
        ));
    }
    let trimmed = ranges.trim();
    if trimmed.is_empty() {
        return Err(RenderError::InvalidInput(
            "page ranges specification is empty".to_string(),
        ));
    }
    if trimmed.eq_ignore_ascii_case("all") || trimmed == "*" {
        return Ok((1..=total_pages).collect());
    }

    let mut pages = Vec::new();
    for part in trimmed.split(',') {
        let tok = part.trim();
        if tok.is_empty() {
            return Err(RenderError::InvalidInput(format!(
                "invalid empty segment in page ranges '{ranges}'"
            )));
        }
        if let Some((start_raw, end_raw)) = tok.split_once('-') {
            let s_str = start_raw.trim();
            let e_str = end_raw.trim();
            if s_str.is_empty() && e_str.is_empty() {
                return Err(RenderError::InvalidInput(format!(
                    "invalid page range '-' in '{ranges}'"
                )));
            }
            let start: usize = if s_str.is_empty() {
                1
            } else {
                s_str.parse().map_err(|_| {
                    RenderError::InvalidInput(format!(
                        "invalid range start '{s_str}' in '{ranges}'"
                    ))
                })?
            };
            let end: usize = if e_str.is_empty() {
                total_pages
            } else {
                e_str.parse().map_err(|_| {
                    RenderError::InvalidInput(format!("invalid range end '{e_str}' in '{ranges}'"))
                })?
            };
            if start == 0 || end == 0 || start > end || end > total_pages {
                return Err(RenderError::InvalidInput(format!(
                    "page range '{tok}' out of bounds for {total_pages}-page PDF"
                )));
            }
            for p in start..=end {
                pages.push(p);
                if pages.len() > MAX_MERGED_PAGES {
                    return Err(RenderError::InvalidInput(format!(
                        "selected pages exceed maximum limit ({MAX_MERGED_PAGES})"
                    )));
                }
            }
        } else {
            let p: usize = tok.parse().map_err(|_| {
                RenderError::InvalidInput(format!("invalid page number '{tok}' in '{ranges}'"))
            })?;
            if p == 0 || p > total_pages {
                return Err(RenderError::InvalidInput(format!(
                    "page {p} out of bounds for {total_pages}-page PDF"
                )));
            }
            pages.push(p);
            if pages.len() > MAX_MERGED_PAGES {
                return Err(RenderError::InvalidInput(format!(
                    "selected pages exceed maximum limit ({MAX_MERGED_PAGES})"
                )));
            }
        }
    }

    if pages.is_empty() {
        return Err(RenderError::InvalidInput(
            "page ranges selected zero pages".to_string(),
        ));
    }
    Ok(pages)
}

/// Extract the target page object ID from a PDF `/Dest` array or `/A << /S /GoTo /D [...] >>` action.
fn dest_or_action_page_ref(
    doc: &ParsedPdf,
    dest: Option<&PdfObj>,
    action: Option<&PdfObj>,
) -> Option<u32> {
    fn resolve<'a>(doc: &'a ParsedPdf, obj: &'a PdfObj) -> &'a PdfObj {
        match obj {
            PdfObj::Ref(id, _) => doc.objects.get(id).unwrap_or(obj),
            _ => obj,
        }
    }
    if let Some(d) = dest {
        if let Some(arr) = resolve(doc, d).as_array() {
            if let Some(pid) = arr.first().and_then(PdfObj::as_ref) {
                return Some(pid);
            }
        }
    }
    if let Some(a) = action {
        if let Some(ad) = resolve(doc, a).as_dict() {
            if ad.get("S").and_then(PdfObj::as_name) == Some("GoTo") {
                if let Some(d) = ad.get("D") {
                    if let Some(arr) = resolve(doc, d).as_array() {
                        if let Some(pid) = arr.first().and_then(PdfObj::as_ref) {
                            return Some(pid);
                        }
                    }
                }
            }
        }
    }
    None
}

/// Filter an outline item tree so only items targeting pages present in `kept_pages`
/// (or non-page actions) survive into the split document.
fn filter_outline_items(
    doc: &ParsedPdf,
    items: &[OutlineItem],
    kept_pages: &BTreeSet<u32>,
) -> Vec<OutlineItem> {
    let mut out = Vec::new();
    for item in items {
        let dest_ok = dest_or_action_page_ref(doc, item.dest.as_ref(), item.action.as_ref())
            .is_none_or(|pid| kept_pages.contains(&pid));
        let kept_children = filter_outline_items(doc, &item.children, kept_pages);
        if dest_ok {
            out.push(OutlineItem {
                title: item.title.clone(),
                dest: item.dest.clone(),
                action: item.action.clone(),
                color: item.color.clone(),
                flags: item.flags.clone(),
                children: kept_children,
            });
        } else {
            out.extend(kept_children);
        }
    }
    out
}

/// Filter a page dictionary's `/Annots` array during `split_pdf`, removing any `/Link`
/// annotation whose `/Dest` or `/GoTo` target points to an unselected (dropped) page.
fn filter_page_dict_for_split(
    doc: &ParsedPdf,
    page_dict: &BTreeMap<String, PdfObj>,
    kept_pages: &BTreeSet<u32>,
) -> BTreeMap<String, PdfObj> {
    let mut out = page_dict.clone();
    let annots_arr: Option<Vec<PdfObj>> = match out.get("Annots") {
        Some(PdfObj::Array(arr)) => Some(arr.clone()),
        Some(PdfObj::Ref(id, _)) => doc
            .objects
            .get(id)
            .and_then(PdfObj::as_array)
            .map(|a| a.to_vec()),
        _ => None,
    };
    if let Some(arr) = annots_arr {
        let mut kept_annots = Vec::with_capacity(arr.len());
        for entry in arr {
            let dict_opt = match &entry {
                PdfObj::Ref(id, _) => doc.objects.get(id).and_then(PdfObj::as_dict),
                PdfObj::Dict(d) => Some(d),
                _ => None,
            };
            let drop_link = dict_opt.is_some_and(|d| {
                d.get("Subtype").and_then(PdfObj::as_name) == Some("Link")
                    && dest_or_action_page_ref(doc, d.get("Dest"), d.get("A"))
                        .is_some_and(|pid| !kept_pages.contains(&pid))
            });
            if !drop_link {
                kept_annots.push(entry);
            }
        }
        if kept_annots.is_empty() {
            out.remove("Annots");
        } else {
            out.insert("Annots".to_string(), PdfObj::Array(kept_annots));
        }
    }
    out
}

/// Extract the selected 1-based `selected_pages` from an already-parsed PDF document
/// into a standalone deterministic ISO 32000-1 (PDF 1.7) document.
fn emit_selected_pages(
    doc: &ParsedPdf,
    catalog: &BTreeMap<String, PdfObj>,
    all_pages: &[CollectedPage],
    old_pages_nodes: &BTreeSet<u32>,
    selected_pages: &[usize],
) -> Result<PdfArtifact, RenderError> {
    let catalog_id: u32 = 1;
    let pages_root_id: u32 = 2;
    let mut next_id: u32 = 3;

    let mut out_objects: BTreeMap<u32, PdfObj> = BTreeMap::new();
    let mut split_page_ids: Vec<u32> = Vec::with_capacity(selected_pages.len());

    let mut excluded: BTreeSet<u32> = old_pages_nodes.clone();
    excluded.insert(doc.root_id);
    if let Some(st) = catalog.get("StructTreeRoot").and_then(PdfObj::as_ref) {
        excluded.insert(st);
    }

    // Map each distinct selected old page ID to its first emitted output page ID (for outlines/links),
    // while allocating fresh page object IDs for every entry in `selected_pages` (supporting duplicates).
    let mut id_map: BTreeMap<u32, u32> = BTreeMap::new();
    let mut kept_old_page_ids: BTreeSet<u32> = BTreeSet::new();
    let mut emitted_pages: Vec<(u32, &CollectedPage)> = Vec::with_capacity(selected_pages.len());

    for &page_num in selected_pages {
        let Some(page) = all_pages.get(page_num.saturating_sub(1)) else {
            return Err(RenderError::InvalidInput(format!(
                "page {page_num} out of bounds"
            )));
        };
        let new_pid = next_id;
        next_id += 1;
        id_map.entry(page.old_id).or_insert(new_pid);
        kept_old_page_ids.insert(page.old_id);
        split_page_ids.push(new_pid);
        emitted_pages.push((new_pid, page));
    }

    // Exclude unselected page objects so internal links don't pull dropped pages into output.
    for page in all_pages {
        if !kept_old_page_ids.contains(&page.old_id) {
            excluded.insert(page.old_id);
        }
    }

    let filtered_pages: Vec<(u32, u32, BTreeMap<String, PdfObj>)> = emitted_pages
        .iter()
        .map(|&(new_pid, page)| {
            (
                new_pid,
                page.old_id,
                filter_page_dict_for_split(doc, &page.dict, &kept_old_page_ids),
            )
        })
        .collect();

    let mut queue: VecDeque<u32> = VecDeque::new();
    let mut enqueued: BTreeSet<u32> = BTreeSet::new();
    for &(_, old_pid, ref pdict) in &filtered_pages {
        enqueued.insert(old_pid);
        let mut refs = Vec::new();
        for v in pdict.values() {
            collect_refs(v, &mut refs, 0);
        }
        for r in refs {
            if !excluded.contains(&r) && doc.objects.contains_key(&r) && enqueued.insert(r) {
                id_map.entry(r).or_insert_with(|| {
                    let id = next_id;
                    next_id += 1;
                    id
                });
                queue.push_back(r);
            }
        }
    }

    // Filter `/Outlines` to bookmarks pointing to retained pages.
    let raw_outlines: Vec<OutlineItem> = catalog
        .get("Outlines")
        .and_then(PdfObj::as_ref)
        .and_then(|oid| doc.objects.get(&oid).and_then(PdfObj::as_dict))
        .and_then(|od| od.get("First").and_then(PdfObj::as_ref))
        .map(|first_id| {
            let mut vis = BTreeSet::new();
            collect_outline_siblings(doc, first_id, &mut vis, 0)
        })
        .unwrap_or_default();
    let kept_outlines = filter_outline_items(doc, &raw_outlines, &kept_old_page_ids);
    for item in &kept_outlines {
        let mut refs = Vec::new();
        collect_outline_refs(item, &mut refs);
        for r in refs {
            if !excluded.contains(&r) && doc.objects.contains_key(&r) && enqueued.insert(r) {
                id_map.entry(r).or_insert_with(|| {
                    let id = next_id;
                    next_id += 1;
                    id
                });
                queue.push_back(r);
            }
        }
    }

    // BFS copy all reachable dependent objects.
    while let Some(old_id) = queue.pop_front() {
        let Some(orig_obj) = doc.objects.get(&old_id) else {
            continue;
        };
        let mut refs = Vec::new();
        collect_refs(orig_obj, &mut refs, 0);
        for r in refs {
            if !excluded.contains(&r) && doc.objects.contains_key(&r) && enqueued.insert(r) {
                id_map.entry(r).or_insert_with(|| {
                    let id = next_id;
                    next_id += 1;
                    id
                });
                queue.push_back(r);
            }
        }
        if let Some(&new_id) = id_map.get(&old_id) {
            let remapped = remap_obj(orig_obj, &id_map, 0);
            out_objects.insert(new_id, remapped);
        }
    }

    // Emit each selected `/Page` object pointing to unified `/Pages` root.
    for (new_pid, _, pdict) in filtered_pages {
        let mut remapped_dict = match remap_obj(&PdfObj::Dict(pdict), &id_map, 0) {
            PdfObj::Dict(d) => d,
            _ => BTreeMap::new(),
        };
        remapped_dict.insert("Type".to_string(), PdfObj::Name("Page".to_string()));
        remapped_dict.insert("Parent".to_string(), PdfObj::Ref(pages_root_id, 0));
        out_objects.insert(new_pid, PdfObj::Dict(remapped_dict));
    }

    // Unified `/Pages` root (ID 2).
    let mut pages_dict = BTreeMap::new();
    pages_dict.insert("Type".to_string(), PdfObj::Name("Pages".to_string()));
    pages_dict.insert(
        "Kids".to_string(),
        PdfObj::Array(
            split_page_ids
                .iter()
                .map(|&id| PdfObj::Ref(id, 0))
                .collect(),
        ),
    );
    pages_dict.insert(
        "Count".to_string(),
        PdfObj::Int(split_page_ids.len() as i64),
    );
    out_objects.insert(pages_root_id, PdfObj::Dict(pages_dict));

    // Remapped `/Outlines` if any survived.
    let remapped_outlines: Vec<OutlineItem> = kept_outlines
        .iter()
        .map(|it| remap_outline_item(it, &id_map))
        .collect();
    let outlines_root_id = if !remapped_outlines.is_empty() {
        let root_oid = next_id;
        next_id += 1;
        if let Some((first_id, last_id, total)) =
            emit_outline_level(&remapped_outlines, root_oid, &mut next_id, &mut out_objects)
        {
            let mut od = BTreeMap::new();
            od.insert("Type".to_string(), PdfObj::Name("Outlines".to_string()));
            od.insert("First".to_string(), PdfObj::Ref(first_id, 0));
            od.insert("Last".to_string(), PdfObj::Ref(last_id, 0));
            od.insert("Count".to_string(), PdfObj::Int(total as i64));
            out_objects.insert(root_oid, PdfObj::Dict(od));
            Some(root_oid)
        } else {
            None
        }
    } else {
        None
    };

    // Unified `/Catalog` (ID 1).
    let mut catalog_dict = BTreeMap::new();
    catalog_dict.insert("Type".to_string(), PdfObj::Name("Catalog".to_string()));
    catalog_dict.insert("Pages".to_string(), PdfObj::Ref(pages_root_id, 0));
    if let Some(oid) = outlines_root_id {
        catalog_dict.insert("Outlines".to_string(), PdfObj::Ref(oid, 0));
    }
    out_objects.insert(catalog_id, PdfObj::Dict(catalog_dict));

    // Preserve non-reference `/Info` metadata.
    let info_obj_id = {
        let mut info = BTreeMap::new();
        if let Some(iid) = doc.info_id {
            if let Some(idict) = doc.objects.get(&iid).and_then(PdfObj::as_dict) {
                for (k, v) in idict {
                    if !matches!(v, PdfObj::Ref(_, _)) {
                        info.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        info.insert(
            "Producer".to_string(),
            PdfObj::LiteralStr(b"html-css-pdf-rs".to_vec()),
        );
        let id = next_id;
        next_id += 1;
        out_objects.insert(id, PdfObj::Dict(info));
        id
    };

    // Deterministic PDF 1.7 serialization with strict 20-byte xref entries.
    let total_objects = next_id as usize;
    let mut pdf_bytes: Vec<u8> = Vec::with_capacity(4096);
    pdf_bytes.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets: Vec<Option<usize>> = vec![None; total_objects];
    for id in 1..next_id {
        if let Some(obj) = out_objects.get(&id) {
            if let Some(slot) = offsets.get_mut(id as usize) {
                *slot = Some(pdf_bytes.len());
            }
            let hdr = format!("{id} 0 obj\n");
            pdf_bytes.extend_from_slice(hdr.as_bytes());
            serialize_obj(obj, &mut pdf_bytes);
            pdf_bytes.extend_from_slice(b"\nendobj\n");
        }
    }

    let xref_offset = pdf_bytes.len();
    let mut xref_str = String::with_capacity(total_objects * 22 + 128);
    let _ = writeln!(xref_str, "xref");
    let _ = writeln!(xref_str, "0 {total_objects}");
    xref_str.push_str("0000000000 65535 f \n");
    for id in 1..total_objects {
        match offsets.get(id).copied().flatten() {
            Some(off) => {
                let _ = writeln!(xref_str, "{off:010} 00000 n ");
            }
            None => {
                xref_str.push_str("0000000000 65535 f \n");
            }
        }
    }
    let _ = writeln!(xref_str, "trailer");
    let _ = writeln!(
        xref_str,
        "<< /Size {total_objects} /Root {catalog_id} 0 R /Info {info_obj_id} 0 R >>"
    );
    let _ = writeln!(xref_str, "startxref");
    let _ = writeln!(xref_str, "{xref_offset}");
    xref_str.push_str("%%EOF\n");
    pdf_bytes.extend_from_slice(xref_str.as_bytes());

    let info = inspect_pdf(&pdf_bytes)?;
    let (page_width_pt, page_height_pt) = info
        .media_boxes
        .first()
        .map_or((595.28, 841.89), |mb| (mb[2] - mb[0], mb[3] - mb[1]));

    Ok(PdfArtifact {
        bytes: pdf_bytes,
        page_count: split_page_ids.len(),
        page_width_pt,
        page_height_pt,
        extracted_text: String::new(),
        vector_op_count: info.vector_op_count,
    })
}

/// Extract a page-range subset (e.g. `"1-2,4"`, `"2-"`, `"all"`) from a PDF 1.4–1.7
/// byte buffer into a clean deterministic PDF 1.7 document.
pub fn split_pdf(pdf_bytes: &[u8], ranges: &str) -> Result<PdfArtifact, RenderError> {
    let doc = parse_pdf_document(pdf_bytes, 0)?;
    let Some(catalog) = doc.objects.get(&doc.root_id).and_then(PdfObj::as_dict) else {
        return Err(RenderError::InvalidInput(format!(
            "input PDF catalog object {} is missing",
            doc.root_id
        )));
    };
    let Some(pages_id) = catalog.get("Pages").and_then(PdfObj::as_ref) else {
        return Err(RenderError::InvalidInput(
            "input PDF catalog is missing /Pages reference".to_string(),
        ));
    };

    let mut visited_pages = BTreeSet::new();
    let mut old_pages_nodes = BTreeSet::new();
    let mut all_pages = Vec::new();
    collect_pages_rec(
        &doc,
        pages_id,
        &InheritedPageProps::default(),
        &mut visited_pages,
        &mut old_pages_nodes,
        &mut all_pages,
        0,
    )?;
    if all_pages.is_empty() {
        return Err(RenderError::InvalidInput(
            "input PDF contains zero pages".to_string(),
        ));
    }

    let selected = parse_page_ranges(ranges, all_pages.len())?;
    emit_selected_pages(&doc, catalog, &all_pages, &old_pages_nodes, &selected)
}

/// Split a PDF into consecutive chunks of `interval` pages each (Gotenberg `splitMode=intervals`).
pub fn split_pdf_intervals(
    pdf_bytes: &[u8],
    interval: usize,
) -> Result<Vec<PdfArtifact>, RenderError> {
    if interval == 0 {
        return Err(RenderError::InvalidInput(
            "split interval must be >= 1".to_string(),
        ));
    }
    let doc = parse_pdf_document(pdf_bytes, 0)?;
    let Some(catalog) = doc.objects.get(&doc.root_id).and_then(PdfObj::as_dict) else {
        return Err(RenderError::InvalidInput(format!(
            "input PDF catalog object {} is missing",
            doc.root_id
        )));
    };
    let Some(pages_id) = catalog.get("Pages").and_then(PdfObj::as_ref) else {
        return Err(RenderError::InvalidInput(
            "input PDF catalog is missing /Pages reference".to_string(),
        ));
    };
    let mut visited_pages = BTreeSet::new();
    let mut old_pages_nodes = BTreeSet::new();
    let mut all_pages = Vec::new();
    collect_pages_rec(
        &doc,
        pages_id,
        &InheritedPageProps::default(),
        &mut visited_pages,
        &mut old_pages_nodes,
        &mut all_pages,
        0,
    )?;
    if all_pages.is_empty() {
        return Err(RenderError::InvalidInput(
            "input PDF contains zero pages".to_string(),
        ));
    }

    let mut out = Vec::new();
    let mut start = 1usize;
    while start <= all_pages.len() {
        let end = (start + interval - 1).min(all_pages.len());
        let chunk: Vec<usize> = (start..=end).collect();
        out.push(emit_selected_pages(
            &doc,
            catalog,
            &all_pages,
            &old_pages_nodes,
            &chunk,
        )?);
        start = end + 1;
    }
    Ok(out)
}
