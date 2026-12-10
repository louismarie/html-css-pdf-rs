//! Pure-Rust ISO 32000-1 §7.6 PDF Standard Security Handler encryption
//! (V=2, R=3, 128-bit RC4 — Algorithms 1, 2, 3, and 5).
//!
//! Zero `unsafe` code, zero external crypto crates, 100% deterministic output,
//! and verified live against Poppler (`pdfinfo`, `pdftotext`, `pdftoppm`).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::RenderError;

/// ISO 32000-1 Table 21 / §7.6.3.3 32-byte password padding string.
const PASSWORD_PADDING: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

fn default_true() -> bool {
    true
}

/// PDF Standard Security Handler encryption & permission settings (ISO 32000-1 V=2, R=3, 128-bit RC4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfEncryption {
    /// User password required to open the PDF (may be empty if only restricting permissions).
    #[serde(default)]
    pub user_password: String,
    /// Optional owner password granting full unrestricted access (when empty/omitted, defaults to
    /// `user_password`, or a deterministic non-empty owner key when `user_password` is also empty).
    #[serde(default)]
    pub owner_password: Option<String>,
    /// Allow printing the document (sets ISO 32000-1 `/P` bits 3 and 12; default `true`).
    #[serde(default = "default_true")]
    pub allow_print: bool,
    /// Allow copying/extracting text and graphics (sets ISO 32000-1 `/P` bits 5 and 10; default `true`).
    #[serde(default = "default_true")]
    pub allow_copy: bool,
}

impl Default for PdfEncryption {
    fn default() -> Self {
        Self {
            user_password: String::new(),
            owner_password: None,
            allow_print: true,
            allow_copy: true,
        }
    }
}

impl PdfEncryption {
    /// Compute the signed 32-bit ISO 32000-1 Table 22 `/P` permissions bitmask.
    pub fn permissions_flags(&self) -> i32 {
        // Bits 1-2 must be 0; bits 7-8 and 13-32 must be 1 (0xFFFFF0C0).
        // Bits 4 (modify), 6 (annotate), 9 (fill forms), 11 (assemble) remain enabled by default.
        let mut p: u32 = 0xFFFF_F0C0 | 8 | 32 | 256 | 1024;
        if self.allow_print {
            p |= 4 | 2048; // Bit 3 (print) + Bit 12 (high-res print)
        }
        if self.allow_copy {
            p |= 16 | 512; // Bit 5 (copy) + Bit 10 (accessibility extract)
        }
        p as i32
    }
}

// ---------------------------------------------------------------------------
// Pure-Rust RFC 1321 MD5
// ---------------------------------------------------------------------------

const MD5_S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

const MD5_K: [u32; 64] = [
    0xD76A_A478,
    0xE8C7_B756,
    0x2420_70DB,
    0xC1BD_CEEE,
    0xF57C_0FAF,
    0x4787_C62A,
    0xA830_4613,
    0xFD46_9501,
    0x6980_98D8,
    0x8B44_F7AF,
    0xFFFF_5BB1,
    0x895C_D7BE,
    0x6B90_1122,
    0xFD98_7193,
    0xA679_438E,
    0x49B4_0821,
    0xF61E_2562,
    0xC040_B340,
    0x265E_5A51,
    0xE9B6_C7AA,
    0xD62F_105D,
    0x0244_1453,
    0xD8A1_E681,
    0xE7D3_FBC8,
    0x21E1_CDE6,
    0xC337_07D6,
    0xF4D5_0D87,
    0x455A_14ED,
    0xA9E3_E905,
    0xFCEF_A3F8,
    0x676F_02D9,
    0x8D2A_4C8A,
    0xFFFA_3942,
    0x8771_F681,
    0x6D9D_6122,
    0xFDE5_380C,
    0xA4BE_EA44,
    0x4BDE_CFA9,
    0xF6BB_4B60,
    0xBEBF_BC70,
    0x289B_7EC6,
    0xEAA1_27FA,
    0xD4EF_3085,
    0x0488_1D05,
    0xD9D4_D039,
    0xE6DB_99E5,
    0x1FA2_7CF8,
    0xC4AC_5665,
    0xF429_2244,
    0x432A_FF97,
    0xAB94_23A7,
    0xFC93_A039,
    0x655B_59C3,
    0x8F0C_CC92,
    0xFFEF_F47D,
    0x8584_5DD1,
    0x6FA8_7E4F,
    0xFE2C_E6E0,
    0xA301_4314,
    0x4E08_11A1,
    0xF753_7E82,
    0xBD3A_F235,
    0x2AD7_D2BB,
    0xEB86_D391,
];

/// Compute RFC 1321 MD5 digest of `input`.
pub fn md5(input: &[u8]) -> [u8; 16] {
    let mut a0: u32 = 0x6745_2301;
    let mut b0: u32 = 0xEFCD_AB89;
    let mut c0: u32 = 0x98BA_DCFE;
    let mut d0: u32 = 0x1032_5476;

    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(input.len() + 72);
    padded.extend_from_slice(input);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0x00);
    }
    padded.extend_from_slice(&bit_len.to_le_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut m = [0u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            let off = i * 4;
            let b0_w = chunk.get(off).copied().unwrap_or(0);
            let b1_w = chunk.get(off + 1).copied().unwrap_or(0);
            let b2_w = chunk.get(off + 2).copied().unwrap_or(0);
            let b3_w = chunk.get(off + 3).copied().unwrap_or(0);
            *word = u32::from_le_bytes([b0_w, b1_w, b2_w, b3_w]);
        }

        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64usize {
            let (f, g) = if i < 16 {
                ((b & c) | ((!b) & d), i)
            } else if i < 32 {
                ((d & b) | ((!d) & c), (5 * i + 1) % 16)
            } else if i < 48 {
                (b ^ c ^ d, (3 * i + 5) % 16)
            } else {
                (c ^ (b | (!d)), (7 * i) % 16)
            };
            let mg = m.get(g).copied().unwrap_or(0);
            let ki = MD5_K.get(i).copied().unwrap_or(0);
            let si = MD5_S.get(i).copied().unwrap_or(0);
            let temp = d;
            d = c;
            c = b;
            let sum = a.wrapping_add(f).wrapping_add(ki).wrapping_add(mg);
            b = b.wrapping_add(sum.rotate_left(si));
            a = temp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

// ---------------------------------------------------------------------------
// Pure-Rust RC4 (ARCFOUR)
// ---------------------------------------------------------------------------

/// Encrypt or decrypt `data` in place with RC4 using `key`.
pub fn rc4_apply(key: &[u8], data: &mut [u8]) {
    if key.is_empty() || data.is_empty() {
        return;
    }
    let mut s = [0u8; 256];
    for (i, slot) in s.iter_mut().enumerate() {
        *slot = i as u8;
    }
    let mut j: u8 = 0;
    for i in 0..256usize {
        let si = s.get(i).copied().unwrap_or(0);
        let kb = key.get(i % key.len()).copied().unwrap_or(0);
        j = j.wrapping_add(si).wrapping_add(kb);
        s.swap(i, usize::from(j));
    }
    let mut i: u8 = 0;
    let mut j2: u8 = 0;
    for byte in data.iter_mut() {
        i = i.wrapping_add(1);
        let si = s.get(usize::from(i)).copied().unwrap_or(0);
        j2 = j2.wrapping_add(si);
        s.swap(usize::from(i), usize::from(j2));
        let si2 = s.get(usize::from(i)).copied().unwrap_or(0);
        let sj2 = s.get(usize::from(j2)).copied().unwrap_or(0);
        let k = s
            .get(usize::from(si2.wrapping_add(sj2)))
            .copied()
            .unwrap_or(0);
        *byte ^= k;
    }
}

// ---------------------------------------------------------------------------
// ISO 32000-1 §7.6.3 Standard Security Handler (V=2, R=3, 128-bit RC4)
// ---------------------------------------------------------------------------

fn pad_password(pw: &[u8]) -> [u8; 32] {
    let mut out = PASSWORD_PADDING;
    let n = pw.len().min(32);
    if let (Some(dst), Some(src)) = (out.get_mut(..n), pw.get(..n)) {
        dst.copy_from_slice(src);
    }
    if n < 32 {
        if let (Some(dst), Some(src)) = (out.get_mut(n..), PASSWORD_PADDING.get(..32 - n)) {
            dst.copy_from_slice(src);
        }
    }
    out
}

/// Computed encryption parameters ready to encrypt indirect objects and emit `/Encrypt`.
struct SecurityContext {
    file_key: [u8; 16],
    o_entry: [u8; 32],
    u_entry: [u8; 32],
    p_flags: i32,
    file_id: [u8; 16],
}

impl SecurityContext {
    fn new(enc: &PdfEncryption, file_id: [u8; 16]) -> Self {
        let user_bytes = enc.user_password.as_bytes();
        let owner_bytes: &[u8] = match enc.owner_password.as_deref() {
            Some(opw) if !opw.is_empty() => opw.as_bytes(),
            _ if !user_bytes.is_empty() => user_bytes,
            _ => b"html-css-pdf-rs-owner",
        };
        let p_flags = enc.permissions_flags();

        // Algorithm 3: Compute /O value (32 bytes, R=3, 128-bit)
        let mut o_key = md5(&pad_password(owner_bytes));
        for _ in 0..50 {
            o_key = md5(&o_key);
        }
        let mut o_entry = pad_password(user_bytes);
        rc4_apply(&o_key, &mut o_entry);
        for round in 1u8..=19u8 {
            let mut k = o_key;
            for b in &mut k {
                *b ^= round;
            }
            rc4_apply(&k, &mut o_entry);
        }

        // Algorithm 2: Compute 16-byte file encryption key (R=3, 128-bit)
        let mut key_buf = Vec::with_capacity(32 + 32 + 4 + 16);
        key_buf.extend_from_slice(&pad_password(user_bytes));
        key_buf.extend_from_slice(&o_entry);
        key_buf.extend_from_slice(&p_flags.to_le_bytes());
        key_buf.extend_from_slice(&file_id);
        let mut file_key = md5(&key_buf);
        for _ in 0..50 {
            file_key = md5(&file_key);
        }

        // Algorithm 5: Compute /U value (32 bytes, R=3)
        let mut u_in = [0u8; 48];
        u_in[..32].copy_from_slice(&PASSWORD_PADDING);
        u_in[32..48].copy_from_slice(&file_id);
        let mut u_head = md5(&u_in);
        rc4_apply(&file_key, &mut u_head);
        for round in 1u8..=19u8 {
            let mut k = file_key;
            for b in &mut k {
                *b ^= round;
            }
            rc4_apply(&k, &mut u_head);
        }
        let mut u_entry = [0u8; 32];
        u_entry[..16].copy_from_slice(&u_head);
        // Trailing 16 bytes of /U are deterministic padding for byte-for-byte reproducibility.

        Self {
            file_key,
            o_entry,
            u_entry,
            p_flags,
            file_id,
        }
    }

    /// Algorithm 1: Derive 16-byte per-object RC4 key for `(obj_num, gen_num)`.
    fn object_key(&self, obj_num: u32, gen_num: u16) -> [u8; 16] {
        let mut buf = [0u8; 21];
        buf[..16].copy_from_slice(&self.file_key);
        buf[16] = (obj_num & 0xFF) as u8;
        buf[17] = ((obj_num >> 8) & 0xFF) as u8;
        buf[18] = ((obj_num >> 16) & 0xFF) as u8;
        buf[19] = (gen_num & 0xFF) as u8;
        buf[20] = ((gen_num >> 8) & 0xFF) as u8;
        md5(&buf)
    }

    fn encrypt_dict_bytes(&self) -> Vec<u8> {
        format!(
            "<< /Filter /Standard /V 2 /R 3 /Length 128 /P {} /O <{}> /U <{}> >>",
            self.p_flags,
            to_upper_hex(&self.o_entry),
            to_upper_hex(&self.u_entry)
        )
        .into_bytes()
    }
}

fn to_upper_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        let _ = write!(s, "{b:02X}");
    }
    s
}

fn from_hex_bytes(raw: &[u8]) -> Vec<u8> {
    let mut nibbles = Vec::with_capacity(raw.len());
    for &b in raw {
        let v = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => continue,
        };
        nibbles.push(v);
    }
    let mut out = Vec::with_capacity(nibbles.len().div_ceil(2));
    let mut i = 0usize;
    while i < nibbles.len() {
        let hi = nibbles.get(i).copied().unwrap_or(0);
        let lo = nibbles.get(i + 1).copied().unwrap_or(0);
        out.push((hi << 4) | lo);
        i += 2;
    }
    out
}

/// Decode a PDF literal string body (between outer `(` and `)`) to raw bytes per ISO 32000-1 §7.3.4.2.
fn decode_pdf_literal_string(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0usize;
    while let Some(&b) = raw.get(i) {
        if b != b'\\' {
            out.push(b);
            i += 1;
            continue;
        }
        i += 1;
        let Some(&esc) = raw.get(i) else {
            break;
        };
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
                let mut val = u16::from(esc - b'0');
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
    }
    out
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn rfind_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

fn is_pdf_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0x0C | 0x00)
}

fn is_pdf_delim(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

/// Extract a direct integer `/Length N` (or indirect `/Length N 0 R`) from a PDF object dictionary prefix.
enum LengthSpec {
    Direct(usize),
    Indirect(u32),
}

fn parse_length_spec(dict_bytes: &[u8]) -> Option<LengthSpec> {
    let mut pos = 0usize;
    while pos < dict_bytes.len() {
        let rel = find_subslice(dict_bytes.get(pos..).unwrap_or(b""), b"/Length")?;
        let key_end = pos + rel + 7;
        // Ensure `/Length` is not a prefix of another name like `/Length1`
        if let Some(&next) = dict_bytes.get(key_end) {
            if !is_pdf_ws(next) && !is_pdf_delim(next) {
                pos = key_end;
                continue;
            }
        }
        let mut cur = key_end;
        while dict_bytes.get(cur).is_some_and(|&b| is_pdf_ws(b)) {
            cur += 1;
        }
        let num_start = cur;
        while dict_bytes.get(cur).is_some_and(u8::is_ascii_digit) {
            cur += 1;
        }
        if cur == num_start {
            pos = key_end;
            continue;
        }
        let first_num: usize = std::str::from_utf8(dict_bytes.get(num_start..cur).unwrap_or(b""))
            .ok()?
            .parse()
            .ok()?;
        let mut look = cur;
        while dict_bytes.get(look).is_some_and(|&b| is_pdf_ws(b)) {
            look += 1;
        }
        let g_start = look;
        while dict_bytes.get(look).is_some_and(u8::is_ascii_digit) {
            look += 1;
        }
        if look > g_start {
            while dict_bytes.get(look).is_some_and(|&b| is_pdf_ws(b)) {
                look += 1;
            }
            if dict_bytes.get(look) == Some(&b'R') {
                return Some(LengthSpec::Indirect(first_num as u32));
            }
        }
        return Some(LengthSpec::Direct(first_num));
    }
    None
}

/// Extract `N` from a trailer entry like `/Root 1 0 R` or `/Info 3 0 R`.
fn parse_trailer_ref(trailer: &[u8], key: &[u8]) -> Option<u32> {
    let rel = find_subslice(trailer, key)?;
    let mut cur = rel + key.len();
    while trailer.get(cur).is_some_and(|&b| is_pdf_ws(b)) {
        cur += 1;
    }
    let start = cur;
    while trailer.get(cur).is_some_and(u8::is_ascii_digit) {
        cur += 1;
    }
    if cur == start {
        return None;
    }
    std::str::from_utf8(trailer.get(start..cur).unwrap_or(b""))
        .ok()?
        .parse()
        .ok()
}

/// Extract the first 16-byte `/ID` hex entry if already present in `trailer`.
fn parse_trailer_id(trailer: &[u8]) -> Option<[u8; 16]> {
    let rel = find_subslice(trailer, b"/ID")?;
    let rest = trailer.get(rel + 3..)?;
    let lb = rest.iter().position(|&b| b == b'<')?;
    let after = rest.get(lb + 1..)?;
    let rb = after.iter().position(|&b| b == b'>')?;
    let bytes = from_hex_bytes(after.get(..rb)?);
    if bytes.len() == 16 {
        let mut id = [0u8; 16];
        id.copy_from_slice(&bytes);
        Some(id)
    } else {
        None
    }
}

/// Parse classic `xref` table at `xref_pos` returning `(obj_num -> (offset, gen_num))`.
fn parse_xref_table(
    pdf: &[u8],
    xref_pos: usize,
) -> Result<BTreeMap<u32, (usize, u16)>, RenderError> {
    let tail = pdf
        .get(xref_pos..)
        .ok_or_else(|| RenderError::InvalidInput("invalid xref offset".to_string()))?;
    if !tail.starts_with(b"xref") {
        return Err(RenderError::InvalidInput(
            "PDF encryption requires a standard xref table".to_string(),
        ));
    }
    let trailer_rel = find_subslice(tail, b"trailer")
        .ok_or_else(|| RenderError::InvalidInput("missing trailer after xref table".to_string()))?;
    let xref_text = std::str::from_utf8(tail.get(4..trailer_rel).unwrap_or(b""))
        .map_err(|_| RenderError::InvalidInput("non-UTF8 xref table".to_string()))?;

    let mut map = BTreeMap::new();
    let mut lines = xref_text.lines().map(str::trim).filter(|l| !l.is_empty());
    while let Some(header) = lines.next() {
        let mut parts = header.split_whitespace();
        let Some(start_s) = parts.next() else {
            continue;
        };
        let Some(count_s) = parts.next() else {
            continue;
        };
        let start_id: u32 = start_s
            .parse()
            .map_err(|_| RenderError::InvalidInput("malformed xref subsection".to_string()))?;
        let count: u32 = count_s
            .parse()
            .map_err(|_| RenderError::InvalidInput("malformed xref count".to_string()))?;
        for idx in 0..count {
            let Some(entry) = lines.next() else {
                break;
            };
            let mut ep = entry.split_whitespace();
            let (Some(off_s), Some(gen_s), Some(flag)) = (ep.next(), ep.next(), ep.next()) else {
                continue;
            };
            if flag == "n" {
                let off: usize = off_s
                    .parse()
                    .map_err(|_| RenderError::InvalidInput("malformed xref offset".to_string()))?;
                let gen_num: u16 = gen_s
                    .parse()
                    .map_err(|_| RenderError::InvalidInput("malformed xref gen".to_string()))?;
                map.insert(start_id.saturating_add(idx), (off, gen_num));
            }
        }
    }
    Ok(map)
}

/// Locate the body of indirect object `obj_num` starting at `offset` (between `N G obj` and `endobj`).
fn extract_object_body<'a>(
    pdf: &'a [u8],
    offset: usize,
    indirect_lengths: &BTreeMap<u32, usize>,
) -> Result<&'a [u8], RenderError> {
    let slice = pdf
        .get(offset..)
        .ok_or_else(|| RenderError::InvalidInput("object offset out of bounds".to_string()))?;
    let obj_kw = find_subslice(slice, b"obj")
        .ok_or_else(|| RenderError::InvalidInput("missing 'obj' keyword".to_string()))?;
    let mut body_start = obj_kw + 3;
    if slice.get(body_start) == Some(&b'\r') {
        body_start += 1;
    }
    if slice.get(body_start) == Some(&b'\n') {
        body_start += 1;
    }
    let after = slice.get(body_start..).unwrap_or(b"");

    // Scan tokens outside of strings to check whether this object has a `stream`.
    let mut i = 0usize;
    let mut paren_depth = 0usize;
    let mut in_comment = false;
    while let Some(&b) = after.get(i) {
        if in_comment {
            if b == b'\n' || b == b'\r' {
                in_comment = false;
            }
            i += 1;
            continue;
        }
        if paren_depth > 0 {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'(' {
                paren_depth += 1;
            } else if b == b')' {
                paren_depth -= 1;
            }
            i += 1;
            continue;
        }
        if b == b'%' {
            in_comment = true;
            i += 1;
            continue;
        }
        if b == b'(' {
            paren_depth = 1;
            i += 1;
            continue;
        }
        // Check `stream` keyword preceded by whitespace/delimiter
        let at_word_boundary = i == 0
            || after
                .get(i - 1)
                .is_some_and(|&p| is_pdf_ws(p) || is_pdf_delim(p));
        if at_word_boundary && after.get(i..i + 6) == Some(b"stream") {
            let after_kw = i + 6;
            let data_start = if after.get(after_kw..after_kw + 2) == Some(b"\r\n") {
                Some(after_kw + 2)
            } else if after.get(after_kw) == Some(&b'\n') {
                Some(after_kw + 1)
            } else {
                None
            };
            if let Some(ds) = data_start {
                let dict_part = after.get(..i).unwrap_or(b"");
                let stream_len = match parse_length_spec(dict_part) {
                    Some(LengthSpec::Direct(n)) => Some(n),
                    Some(LengthSpec::Indirect(id)) => indirect_lengths.get(&id).copied(),
                    None => None,
                };
                let search_from = match stream_len {
                    Some(len) if ds.saturating_add(len) <= after.len() => ds + len,
                    _ => ds,
                };
                let endstream_rel =
                    find_subslice(after.get(search_from..).unwrap_or(b""), b"endstream")
                        .ok_or_else(|| {
                            RenderError::InvalidInput("missing endstream".to_string())
                        })?;
                let after_es = search_from + endstream_rel + 9;
                let endobj_rel = find_subslice(after.get(after_es..).unwrap_or(b""), b"endobj")
                    .ok_or_else(|| RenderError::InvalidInput("missing endobj".to_string()))?;
                let body_end = after_es + endobj_rel;
                return Ok(trim_trailing_eol(after.get(..body_end).unwrap_or(b"")));
            }
        }
        if at_word_boundary && after.get(i..i + 6) == Some(b"endobj") {
            let next_ok = after
                .get(i + 6)
                .is_none_or(|&c| is_pdf_ws(c) || is_pdf_delim(c));
            if next_ok {
                return Ok(trim_trailing_eol(after.get(..i).unwrap_or(b"")));
            }
        }
        i += 1;
    }

    Err(RenderError::InvalidInput(
        "unterminated indirect object".to_string(),
    ))
}

fn trim_trailing_eol(mut s: &[u8]) -> &[u8] {
    while let Some(stripped) = s.strip_suffix(b"\n").or_else(|| s.strip_suffix(b"\r")) {
        s = stripped;
    }
    s
}

/// Encrypt all PDF strings (outside of streams) and any attached stream payload inside one
/// indirect object body using its per-object RC4 key (Algorithm 1).
fn encrypt_object_body(
    body: &[u8],
    obj_key: &[u8; 16],
    indirect_lengths: &BTreeMap<u32, usize>,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 32);
    let mut i = 0usize;
    while let Some(&b) = body.get(i) {
        // Comment
        if b == b'%' {
            let start = i;
            while body.get(i).is_some_and(|&c| c != b'\n' && c != b'\r') {
                i += 1;
            }
            out.extend_from_slice(body.get(start..i).unwrap_or(b""));
            continue;
        }
        // Literal string `(...)`
        if b == b'(' {
            let start = i + 1;
            i += 1;
            let mut depth = 1usize;
            while let Some(&c) = body.get(i) {
                if c == b'\\' {
                    i = (i + 2).min(body.len());
                    continue;
                }
                if c == b'(' {
                    depth += 1;
                } else if c == b')' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                i += 1;
            }
            let raw_inner = body.get(start..i).unwrap_or(b"");
            if i < body.len() {
                i += 1; // consume closing `)`
            }
            let mut decoded = decode_pdf_literal_string(raw_inner);
            rc4_apply(obj_key, &mut decoded);
            out.push(b'<');
            out.extend_from_slice(to_upper_hex(&decoded).as_bytes());
            out.push(b'>');
            continue;
        }
        // Dictionary delimiter `<<` or `>>`
        if (b == b'<' && body.get(i + 1) == Some(&b'<'))
            || (b == b'>' && body.get(i + 1) == Some(&b'>'))
        {
            out.push(b);
            out.push(b);
            i += 2;
            continue;
        }
        // Hex string `<...>`
        if b == b'<' {
            let start = i + 1;
            i += 1;
            while body.get(i).is_some_and(|&c| c != b'>') {
                i += 1;
            }
            let raw_hex = body.get(start..i).unwrap_or(b"");
            if i < body.len() {
                i += 1; // consume closing `>`
            }
            let mut decoded = from_hex_bytes(raw_hex);
            rc4_apply(obj_key, &mut decoded);
            out.push(b'<');
            out.extend_from_slice(to_upper_hex(&decoded).as_bytes());
            out.push(b'>');
            continue;
        }
        // Check `stream` keyword
        let at_boundary = i == 0
            || body
                .get(i - 1)
                .is_some_and(|&p| is_pdf_ws(p) || is_pdf_delim(p));
        if at_boundary && body.get(i..i + 6) == Some(b"stream") {
            let after_kw = i + 6;
            let data_start = if body.get(after_kw..after_kw + 2) == Some(b"\r\n") {
                Some(after_kw + 2)
            } else if body.get(after_kw) == Some(&b'\n') {
                Some(after_kw + 1)
            } else {
                None
            };
            if let Some(ds) = data_start {
                let dict_prefix = body.get(..i).unwrap_or(b"");
                let declared_len = match parse_length_spec(dict_prefix) {
                    Some(LengthSpec::Direct(n)) => Some(n),
                    Some(LengthSpec::Indirect(id)) => indirect_lengths.get(&id).copied(),
                    None => None,
                };
                let (stream_end, rest_start) = match declared_len {
                    Some(len) if ds.saturating_add(len) <= body.len() => {
                        let se = ds + len;
                        let es = find_subslice(body.get(se..).unwrap_or(b""), b"endstream")
                            .map(|r| se + r)
                            .unwrap_or(se);
                        (se, es)
                    }
                    _ => {
                        let es = find_subslice(body.get(ds..).unwrap_or(b""), b"endstream")
                            .map(|r| ds + r)
                            .unwrap_or(body.len());
                        let mut se = es;
                        if se > ds && body.get(se - 1) == Some(&b'\n') {
                            se -= 1;
                            if se > ds && body.get(se - 1) == Some(&b'\r') {
                                se -= 1;
                            }
                        }
                        (se, es)
                    }
                };
                let mut payload = body.get(ds..stream_end).unwrap_or(b"").to_vec();
                rc4_apply(obj_key, &mut payload);
                out.extend_from_slice(body.get(i..ds).unwrap_or(b""));
                out.extend_from_slice(&payload);
                // Preserve exact bytes between `stream_end` and `rest_start` (e.g. `\n`) + `endstream`
                if stream_end < rest_start {
                    out.extend_from_slice(body.get(stream_end..rest_start).unwrap_or(b""));
                }
                if let Some(rem) = body.get(rest_start..) {
                    out.extend_from_slice(rem);
                }
                return out;
            }
        }
        out.push(b);
        i += 1;
    }
    out
}

/// Encrypt a valid PDF 1.7 byte buffer using ISO 32000-1 §7.6 Standard Security Handler
/// (V=2, R=3, 128-bit RC4), encrypting all indirect object strings and streams, emitting
/// `/Encrypt` and deterministic `/ID`, and rebuilding the `xref` table.
pub fn encrypt_pdf_bytes(pdf: &[u8], enc: &PdfEncryption) -> Result<Vec<u8>, RenderError> {
    if !pdf.starts_with(b"%PDF-") {
        return Err(RenderError::InvalidInput(
            "cannot encrypt input: missing %PDF- header".to_string(),
        ));
    }
    let sx_pos = rfind_subslice(pdf, b"startxref")
        .ok_or_else(|| RenderError::InvalidInput("missing startxref".to_string()))?;
    let sx_tail = std::str::from_utf8(pdf.get(sx_pos + 9..).unwrap_or(b""))
        .map_err(|_| RenderError::InvalidInput("malformed startxref".to_string()))?;
    let xref_pos: usize = sx_tail
        .split_whitespace()
        .next()
        .ok_or_else(|| RenderError::InvalidInput("missing xref byte offset".to_string()))?
        .parse()
        .map_err(|_| RenderError::InvalidInput("invalid xref byte offset".to_string()))?;

    let xref = parse_xref_table(pdf, xref_pos)?;
    let trailer_pos = find_subslice(pdf.get(xref_pos..).unwrap_or(b""), b"trailer")
        .map(|r| xref_pos + r)
        .ok_or_else(|| RenderError::InvalidInput("missing trailer".to_string()))?;
    let trailer_slice = pdf.get(trailer_pos..sx_pos).unwrap_or(b"");

    if find_subslice(trailer_slice, b"/Encrypt").is_some() {
        return Err(RenderError::InvalidInput(
            "PDF is already encrypted".to_string(),
        ));
    }

    let root_id = parse_trailer_ref(trailer_slice, b"/Root")
        .ok_or_else(|| RenderError::InvalidInput("trailer missing /Root".to_string()))?;
    let info_id = parse_trailer_ref(trailer_slice, b"/Info");

    // Derive deterministic 16-byte /ID (reuse existing /ID if already present, else MD5 of input).
    let file_id = parse_trailer_id(trailer_slice).unwrap_or_else(|| md5(pdf));
    let ctx = SecurityContext::new(enc, file_id);

    // First pass: collect simple integer objects in case any stream uses an indirect `/Length N 0 R`.
    let mut indirect_lengths: BTreeMap<u32, usize> = BTreeMap::new();
    for (&obj_num, &(off, _)) in &xref {
        if obj_num == 0 {
            continue;
        }
        if let Some(slice) = pdf.get(off..) {
            if let Some(obj_kw) =
                find_subslice(slice.get(..slice.len().min(64)).unwrap_or(slice), b"obj")
            {
                let after = slice.get(obj_kw + 3..).unwrap_or(b"");
                if let Some(eo) =
                    find_subslice(after.get(..after.len().min(64)).unwrap_or(after), b"endobj")
                {
                    if let Ok(s) = std::str::from_utf8(after.get(..eo).unwrap_or(b"")) {
                        if let Ok(val) = s.trim().parse::<usize>() {
                            indirect_lengths.insert(obj_num, val);
                        }
                    }
                }
            }
        }
    }

    let max_id = xref.keys().copied().max().unwrap_or(0);
    let encrypt_obj_id = max_id.saturating_add(1);

    let mut out = Vec::with_capacity(pdf.len() + 512);
    out.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");

    let mut new_offsets: BTreeMap<u32, (usize, u16)> = BTreeMap::new();

    for (&obj_num, &(off, gen_num)) in &xref {
        if obj_num == 0 {
            continue;
        }
        let raw_body = extract_object_body(pdf, off, &indirect_lengths)?;
        let obj_key = ctx.object_key(obj_num, gen_num);
        let enc_body = encrypt_object_body(raw_body, &obj_key, &indirect_lengths);

        new_offsets.insert(obj_num, (out.len(), gen_num));
        out.extend_from_slice(format!("{obj_num} {gen_num} obj\n").as_bytes());
        out.extend_from_slice(&enc_body);
        out.extend_from_slice(b"\nendobj\n");
    }

    // Emit unencrypted `/Encrypt` dictionary object.
    new_offsets.insert(encrypt_obj_id, (out.len(), 0));
    out.extend_from_slice(format!("{encrypt_obj_id} 0 obj\n").as_bytes());
    out.extend_from_slice(&ctx.encrypt_dict_bytes());
    out.extend_from_slice(b"\nendobj\n");

    // Emit contiguous cross-reference table.
    let new_xref_pos = out.len();
    let size = usize::try_from(encrypt_obj_id).unwrap_or(0) + 1;
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for id in 1..=encrypt_obj_id {
        if let Some(&(off, gen_num)) = new_offsets.get(&id) {
            out.extend_from_slice(format!("{off:010} {gen_num:05} n \n").as_bytes());
        } else {
            out.extend_from_slice(b"0000000000 65535 f \n");
        }
    }

    let info_part = match info_id {
        Some(iid) => format!(" /Info {iid} 0 R"),
        None => String::new(),
    };
    let id_hex = to_upper_hex(&ctx.file_id);
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {size} /Root {root_id} 0 R{info_part} /Encrypt {encrypt_obj_id} 0 R /ID [<{id_hex}> <{id_hex}>] >>\nstartxref\n{new_xref_pos}\n%%EOF\n"
        )
        .as_bytes(),
    );

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_matches_rfc1321_vectors() {
        assert_eq!(to_upper_hex(&md5(b"")), "D41D8CD98F00B204E9800998ECF8427E");
        assert_eq!(to_upper_hex(&md5(b"a")), "0CC175B9C0F1B6A831C399E269772661");
        assert_eq!(
            to_upper_hex(&md5(b"abc")),
            "900150983CD24FB0D6963F7D28E17F72"
        );
        assert_eq!(
            to_upper_hex(&md5(b"message digest")),
            "F96B697D7CB7938D525A2F31AAF161D0"
        );
        assert_eq!(
            to_upper_hex(&md5(b"abcdefghijklmnopqrstuvwxyz")),
            "C3FCD3D76192E4007DFB496CCA67E13B"
        );
    }

    #[test]
    fn rc4_matches_standard_vector_and_roundtrips() {
        let mut buf = b"Plaintext".to_vec();
        rc4_apply(b"Key", &mut buf);
        assert_eq!(to_upper_hex(&buf), "BBF316E8D940AF0AD3");
        rc4_apply(b"Key", &mut buf);
        assert_eq!(&buf, b"Plaintext");
    }

    #[test]
    fn permissions_flags_toggle_print_and_copy() {
        let full = PdfEncryption::default().permissions_flags() as u32;
        assert_ne!(full & 4, 0);
        assert_ne!(full & 2048, 0);
        assert_ne!(full & 16, 0);
        assert_ne!(full & 512, 0);

        let restricted = PdfEncryption {
            allow_print: false,
            allow_copy: false,
            ..PdfEncryption::default()
        }
        .permissions_flags() as u32;
        assert_eq!(restricted & 4, 0);
        assert_eq!(restricted & 2048, 0);
        assert_eq!(restricted & 16, 0);
        assert_eq!(restricted & 512, 0);
    }

    #[test]
    fn decode_literal_string_escapes() {
        assert_eq!(decode_pdf_literal_string(b"a\\(b\\)\\n\\101"), b"a(b)\nA");
    }
}
