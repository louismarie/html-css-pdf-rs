//! Pure-Rust ISO 32000-1 `/ByteRange` SHA-256 tamper-evident PDF integrity seal
//! and verifier (`#![forbid(unsafe_code)]`, zero panics, 100% deterministic).
//!
//! Appends a clean ISO 32000-1 §7.5.6 incremental update containing:
//! - An updated `/Catalog` referencing `/IntegritySeal <sig_id> 0 R`
//! - An ISO 32000-1 §12.8 `/Type /Sig` seal dictionary with fixed-width `/ByteRange [0 L1 O2 L2]`
//!   and 64-hex-char SHA-256 `/Contents <...>` covering every single byte of the file outside
//!   the `/Contents` hex placeholder (`bytes[0..L1] || bytes[O2..O2+L2]`)
//! - Strict 20-byte incremental `xref` entries and `trailer` preserving `/Root`, `/Info`, `/ID`,
//!   and `/Prev`
//!
//! Verification detects ANY single-byte modification anywhere in the PDF (content streams,
//! text, images, metadata, `/ByteRange` itself, `xref`, `trailer`, or appended shadow bytes).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::merge::{merge_pdfs, parse_pdf_document_lenient, ParsedPdf, PdfObj};
use crate::pdf::{inspect_pdf, pdf_escape_winansi, sha256_slices_hex};
use crate::{PdfArtifact, RenderError};

/// Fixed 45-byte placeholder for `/ByteRange [0000000000 0000000000 0000000000 0000000000]`.
const BYTERANGE_PLACEHOLDER: &str = "[0000000000 0000000000 0000000000 0000000000]";
/// Fixed 66-byte placeholder for `/Contents <64-hex-chars>` (32-byte SHA-256 digest).
const CONTENTS_PLACEHOLDER: &str =
    "<0000000000000000000000000000000000000000000000000000000000000000>";

fn default_signer() -> String {
    "html-css-pdf-rs".to_string()
}

fn default_reason() -> String {
    "ISO 32000 SHA-256 Document Integrity Seal".to_string()
}

fn default_seal_date() -> String {
    "D:20260101000000Z".to_string()
}

/// Configuration options for embedding a deterministic SHA-256 PDF integrity seal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfSealOptions {
    /// Signer / issuer name written to `/Name (...)`.
    #[serde(default = "default_signer")]
    pub signer: String,
    /// Sealing purpose written to `/Reason (...)`.
    #[serde(default = "default_reason")]
    pub reason: String,
    /// Optional geographic or system location written to `/Location (...)`.
    #[serde(default)]
    pub location: Option<String>,
    /// Deterministic PDF date string (`D:YYYYMMDDHHmmSSZ`) written to `/M (...)`.
    #[serde(default = "default_seal_date")]
    pub date: String,
}

impl Default for PdfSealOptions {
    fn default() -> Self {
        Self {
            signer: default_signer(),
            reason: default_reason(),
            location: None,
            date: default_seal_date(),
        }
    }
}

/// Structured verification report returned by [`verify_pdf_seal`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfSealVerificationReport {
    /// `true` iff the PDF has a valid integrity seal covering 100% of bytes outside `/Contents`
    /// and the freshly computed SHA-256 digest matches the embedded `/Contents` digest.
    pub valid: bool,
    /// `true` if a `/Type /Sig` integrity seal dictionary was found in the PDF.
    pub sealed: bool,
    /// `true` if a seal was present but the bytes, `/ByteRange`, or SHA-256 digest were modified.
    pub tampered: bool,
    /// Declared digest algorithm (e.g. `"SHA-256"`).
    pub algorithm: Option<String>,
    /// Seal `/Filter` handler name (e.g. `"HtmlCssPdf.SHA256"`).
    pub filter: Option<String>,
    /// Seal `/SubFilter` identifier (e.g. `"sha256.byterange"`).
    pub sub_filter: Option<String>,
    /// Signer name from `/Name`.
    pub signer: Option<String>,
    /// Reason from `/Reason`.
    pub reason: Option<String>,
    /// Optional location from `/Location`.
    pub location: Option<String>,
    /// Signing date string from `/M`.
    pub timestamp: Option<String>,
    /// Parsed `/ByteRange [off1, len1, off2, len2]` array.
    pub byte_range: Option<[usize; 4]>,
    /// Total length of the inspected PDF file in bytes.
    pub file_size_bytes: usize,
    /// Total bytes covered by the SHA-256 `/ByteRange` digest (`len1 + len2`).
    pub covered_bytes: usize,
    /// Uppercase 64-char hex SHA-256 digest stored inside `/Contents <...>`.
    pub expected_sha256: Option<String>,
    /// Freshly computed uppercase 64-char hex SHA-256 digest over `/ByteRange`.
    pub computed_sha256: Option<String>,
    /// Detailed error messages (empty when `valid == true`).
    pub errors: Vec<String>,
}

fn format_pdf_text_string(s: &str) -> String {
    if s.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        format!("({})", pdf_escape_winansi(s.as_bytes()))
    } else {
        let mut out = String::with_capacity(s.len() * 4 + 8);
        out.push_str("<FEFF");
        for unit in s.encode_utf16() {
            let _ = write!(out, "{unit:04X}");
        }
        out.push('>');
        out
    }
}

fn serialize_pdf_obj(obj: &PdfObj, out: &mut Vec<u8>) {
    match obj {
        PdfObj::Null => out.extend_from_slice(b"null"),
        PdfObj::Bool(true) => out.extend_from_slice(b"true"),
        PdfObj::Bool(false) => out.extend_from_slice(b"false"),
        PdfObj::Int(n) => out.extend_from_slice(n.to_string().as_bytes()),
        PdfObj::Real(r) => {
            let v = if r.is_finite() { *r } else { 0.0 };
            let s = format!("{v:.6}");
            let trimmed = s.trim_end_matches('0').trim_end_matches('.');
            if trimmed.is_empty() || trimmed == "-0" {
                out.push(b'0');
            } else {
                out.extend_from_slice(trimmed.as_bytes());
            }
        }
        PdfObj::Name(n) => {
            out.push(b'/');
            out.extend_from_slice(n.as_bytes());
        }
        PdfObj::LiteralStr(raw) => {
            out.push(b'(');
            out.extend_from_slice(raw);
            out.push(b')');
        }
        PdfObj::HexStr(hex) => {
            out.push(b'<');
            out.extend_from_slice(hex);
            out.push(b'>');
        }
        PdfObj::Array(arr) => {
            out.push(b'[');
            for (idx, item) in arr.iter().enumerate() {
                if idx > 0 {
                    out.push(b' ');
                }
                serialize_pdf_obj(item, out);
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
                serialize_pdf_obj(v, out);
            }
            out.extend_from_slice(b" >>");
        }
        PdfObj::Stream { dict, data } => {
            serialize_pdf_obj(&PdfObj::Dict(dict.clone()), out);
            out.extend_from_slice(b"\nstream\n");
            out.extend_from_slice(data);
            out.extend_from_slice(b"\nendstream");
        }
        PdfObj::Ref(id, gen_num) => {
            out.extend_from_slice(format!("{id} {gen_num} R").as_bytes());
        }
    }
}

fn rfind_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

/// Find the byte offset reported by the final `startxref` token in `pdf_bytes`.
fn find_last_startxref(pdf_bytes: &[u8]) -> Option<usize> {
    let pos = rfind_subslice(pdf_bytes, b"startxref")?;
    let after = pdf_bytes.get(pos + 9..)?;
    let s = std::str::from_utf8(after).ok()?;
    s.split_whitespace().next()?.parse::<usize>().ok()
}

/// Extract the raw `/ID [...]` array bytes from the last classic `trailer` dict if present.
fn extract_last_trailer_id_fragment(pdf_bytes: &[u8]) -> Option<Vec<u8>> {
    let tpos = rfind_subslice(pdf_bytes, b"trailer")?;
    let tail = pdf_bytes.get(tpos..)?;
    let id_pos = tail.windows(3).position(|w| w == b"/ID")?;
    let after_id = tail.get(id_pos + 3..)?;
    let lb = after_id.iter().position(|&b| b == b'[')?;
    let rb = after_id.get(lb + 1..)?.iter().position(|&b| b == b']')?;
    let arr = after_id.get(lb..=lb + 1 + rb)?;
    Some(arr.to_vec())
}

fn has_classic_xref_at(pdf_bytes: &[u8], offset: usize) -> bool {
    let Some(tail) = pdf_bytes.get(offset..) else {
        return false;
    };
    let trimmed = tail
        .iter()
        .position(|&b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        .and_then(|i| tail.get(i..))
        .unwrap_or(&[]);
    trimmed.starts_with(b"xref")
}

/// Embed a deterministic ISO 32000-1 SHA-256 `/ByteRange` integrity seal into `pdf_bytes`
/// using an incremental update, returning the sealed PDF bytes.
pub fn seal_pdf_bytes(pdf_bytes: &[u8], opts: &PdfSealOptions) -> Result<Vec<u8>, RenderError> {
    if !pdf_bytes.starts_with(b"%PDF-") {
        return Err(RenderError::InvalidInput(
            "cannot seal non-PDF input (missing %PDF- header)".to_string(),
        ));
    }

    let first_parsed = parse_pdf_document_lenient(pdf_bytes, 0, true)?;
    if first_parsed.encrypted {
        return Err(RenderError::InvalidInput(
            "cannot seal an encrypted PDF; apply integrity seal before encryption or on unencrypted PDFs"
                .to_string(),
        ));
    }

    // If the input uses PDF 1.5+ `/XRef` streams rather than a classic `xref` table,
    // normalize to a clean classic PDF 1.7 layout first so the incremental `xref` table
    // and `/Prev` pointer remain 100% ISO 32000-1 + Poppler compliant.
    let owned_base: Vec<u8>;
    let (base, parsed): (&[u8], ParsedPdf) = match find_last_startxref(pdf_bytes) {
        Some(off) if has_classic_xref_at(pdf_bytes, off) => (pdf_bytes, first_parsed),
        _ => {
            let norm = merge_pdfs(&[pdf_bytes])?;
            owned_base = norm.bytes;
            let p = parse_pdf_document_lenient(&owned_base, 0, true)?;
            (&owned_base, p)
        }
    };

    let prev_xref = find_last_startxref(base).ok_or_else(|| {
        RenderError::InvalidInput("cannot locate startxref offset in PDF".to_string())
    })?;
    let catalog_dict = parsed
        .objects
        .get(&parsed.root_id)
        .and_then(PdfObj::as_dict)
        .ok_or_else(|| {
            RenderError::InvalidInput("PDF /Root does not resolve to a /Catalog dictionary".into())
        })?;

    let max_obj_id = parsed
        .objects
        .keys()
        .copied()
        .max()
        .unwrap_or(parsed.root_id)
        .max(parsed.root_id);
    let sig_id = max_obj_id.checked_add(1).ok_or_else(|| {
        RenderError::InvalidInput("PDF object ID overflow while allocating seal object".into())
    })?;

    let mut updated_catalog: BTreeMap<String, PdfObj> = catalog_dict.clone();
    updated_catalog.insert("IntegritySeal".to_string(), PdfObj::Ref(sig_id, 0));

    let signer_str = format_pdf_text_string(if opts.signer.trim().is_empty() {
        "html-css-pdf-rs"
    } else {
        opts.signer.trim()
    });
    let reason_str = format_pdf_text_string(if opts.reason.trim().is_empty() {
        "ISO 32000 SHA-256 Document Integrity Seal"
    } else {
        opts.reason.trim()
    });
    let date_str = format_pdf_text_string(if opts.date.trim().is_empty() {
        "D:20260101000000Z"
    } else {
        opts.date.trim()
    });
    let location_part = match opts
        .location
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(loc) => format!(" /Location {}", format_pdf_text_string(loc)),
        None => String::new(),
    };

    let mut out = Vec::with_capacity(base.len() + 1024);
    out.extend_from_slice(base);
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }

    // 1. Updated Catalog object in incremental update
    let root_obj_offset = out.len();
    out.extend_from_slice(format!("{} 0 obj\n", parsed.root_id).as_bytes());
    serialize_pdf_obj(&PdfObj::Dict(updated_catalog), &mut out);
    out.extend_from_slice(b"\nendobj\n");

    // 2. ISO 32000-1 /Type /Sig integrity seal dictionary with fixed-width placeholders
    let sig_obj_offset = out.len();
    out.extend_from_slice(format!("{sig_id} 0 obj\n").as_bytes());
    out.extend_from_slice(
        format!(
            "<< /Type /Sig /Filter /HtmlCssPdf.SHA256 /SubFilter /sha256.byterange /DigestMethod /SHA-256 /Name {signer_str} /Reason {reason_str}{location_part} /M {date_str} /ByteRange "
        )
        .as_bytes(),
    );
    let br_start = out.len();
    out.extend_from_slice(BYTERANGE_PLACEHOLDER.as_bytes());
    let br_end = out.len();
    out.extend_from_slice(b" /Contents ");
    let contents_lt = out.len();
    out.extend_from_slice(CONTENTS_PLACEHOLDER.as_bytes());
    let contents_gt_after = out.len();
    out.extend_from_slice(b" >>\nendobj\n");

    // 3. Incremental xref table + trailer pointing to /Prev
    let new_xref_offset = out.len();
    let new_size = sig_id.saturating_add(1);
    let info_part = match parsed.info_id {
        Some(iid) => format!(" /Info {iid} 0 R"),
        None => String::new(),
    };
    let id_part = match extract_last_trailer_id_fragment(base) {
        Some(id_arr) => format!(" /ID {}", String::from_utf8_lossy(&id_arr)),
        None => String::new(),
    };

    out.extend_from_slice(
        format!(
            "xref\n{} 1\n{root_obj_offset:010} 00000 n \n{sig_id} 1\n{sig_obj_offset:010} 00000 n \ntrailer\n<< /Size {new_size} /Root {} 0 R{info_part}{id_part} /Prev {prev_xref} >>\nstartxref\n{new_xref_offset}\n%%EOF\n",
            parsed.root_id,
            parsed.root_id
        )
        .as_bytes(),
    );

    // 4. Patch exact /ByteRange [0 len1 off2 len2] without shifting any byte offsets
    let len1 = contents_lt;
    let off2 = contents_gt_after;
    let len2 = out.len().saturating_sub(off2);
    let br_core = format!("[0 {len1} {off2} {len2}");
    let br_slot_len = br_end.saturating_sub(br_start);
    if br_core.len() + 1 > br_slot_len {
        return Err(RenderError::InvalidInput(
            "PDF size exceeds fixed-width /ByteRange slot capacity".to_string(),
        ));
    }
    let mut br_padded = String::with_capacity(br_slot_len);
    br_padded.push_str(&br_core);
    while br_padded.len() + 1 < br_slot_len {
        br_padded.push(' ');
    }
    br_padded.push(']');
    if let Some(slot) = out.get_mut(br_start..br_end) {
        slot.copy_from_slice(br_padded.as_bytes());
    }

    // 5. Compute SHA-256 over bytes[0..len1] || bytes[off2..off2 + len2] and patch /Contents <...>
    let slice1 = out.get(0..len1).unwrap_or(&[]);
    let slice2 = out.get(off2..off2.saturating_add(len2)).unwrap_or(&[]);
    let digest_hex = sha256_slices_hex(&[slice1, slice2]);
    if let Some(slot) = out.get_mut(contents_lt + 1..contents_gt_after.saturating_sub(1)) {
        if slot.len() == digest_hex.len() {
            slot.copy_from_slice(digest_hex.as_bytes());
        }
    }

    Ok(out)
}

/// Seal a PDF document and return a [`PdfArtifact`] with updated structural inspection metrics.
pub fn seal_pdf_document(
    pdf_bytes: &[u8],
    opts: &PdfSealOptions,
) -> Result<PdfArtifact, RenderError> {
    let sealed = seal_pdf_bytes(pdf_bytes, opts)?;
    let info = inspect_pdf(&sealed)?;
    let (page_width_pt, page_height_pt) = info
        .media_boxes
        .first()
        .map_or((595.28, 841.89), |mb| (mb[2] - mb[0], mb[3] - mb[1]));
    Ok(PdfArtifact {
        bytes: sealed,
        page_count: info.page_count,
        page_width_pt,
        page_height_pt,
        extracted_text: String::new(),
        vector_op_count: info.vector_op_count,
    })
}

fn resolve<'a>(doc: &'a ParsedPdf, obj: &'a PdfObj) -> Option<&'a PdfObj> {
    match obj {
        PdfObj::Ref(id, _) => doc.objects.get(id),
        other => Some(other),
    }
}

fn find_seal_dict(doc: &ParsedPdf) -> Option<&BTreeMap<String, PdfObj>> {
    if let Some(catalog) = doc.objects.get(&doc.root_id).and_then(PdfObj::as_dict) {
        if let Some(d) = catalog
            .get("IntegritySeal")
            .and_then(|o| resolve(doc, o))
            .and_then(PdfObj::as_dict)
        {
            return Some(d);
        }
    }
    // Fallback: locate the highest-numbered `/Type /Sig` object with `/ByteRange` and `/Contents`.
    for obj in doc.objects.values().rev() {
        if let Some(d) = obj.as_dict() {
            if d.get("Type").and_then(PdfObj::as_name) == Some("Sig")
                && d.contains_key("ByteRange")
                && d.contains_key("Contents")
            {
                return Some(d);
            }
        }
    }
    None
}

/// Verify an ISO 32000-1 SHA-256 `/ByteRange` PDF integrity seal.
///
/// Catches any single-byte edit anywhere in the PDF (content streams, metadata, `/ByteRange`,
/// `xref`, `trailer`, `/Contents`, or appended trailing bytes). Never panics on malformed inputs.
pub fn verify_pdf_seal(pdf_bytes: &[u8]) -> PdfSealVerificationReport {
    let mut report = PdfSealVerificationReport {
        valid: false,
        sealed: false,
        tampered: false,
        algorithm: None,
        filter: None,
        sub_filter: None,
        signer: None,
        reason: None,
        location: None,
        timestamp: None,
        byte_range: None,
        file_size_bytes: pdf_bytes.len(),
        covered_bytes: 0,
        expected_sha256: None,
        computed_sha256: None,
        errors: Vec::new(),
    };

    if !pdf_bytes.starts_with(b"%PDF-") {
        report
            .errors
            .push("[seal.header] input does not start with %PDF- magic".to_string());
        return report;
    }

    let doc = match parse_pdf_document_lenient(pdf_bytes, 0, true) {
        Ok(d) => d,
        Err(e) => {
            report
                .errors
                .push(format!("[seal.parse] failed to parse PDF structure: {e}"));
            return report;
        }
    };

    let Some(sig) = find_seal_dict(&doc) else {
        let catalog_references_seal = doc
            .objects
            .get(&doc.root_id)
            .and_then(PdfObj::as_dict)
            .is_some_and(|c| c.contains_key("IntegritySeal"));
        let raw_has_seal_marker = rfind_subslice(pdf_bytes, b"/IntegritySeal").is_some()
            || rfind_subslice(pdf_bytes, b"/HtmlCssPdf.SHA256").is_some();
        if catalog_references_seal || raw_has_seal_marker {
            report.sealed = true;
            report.tampered = true;
            report.errors.push(
                "[seal.corrupt] PDF references an integrity seal but its /Type /Sig dictionary is corrupted or unreadable (tamper detected)"
                    .to_string(),
            );
        } else {
            report.errors.push(
                "[seal.missing] PDF does not contain an ISO 32000 /Type /Sig integrity seal dictionary"
                    .to_string(),
            );
        }
        return report;
    };

    report.sealed = true;
    report.filter = sig
        .get("Filter")
        .and_then(PdfObj::as_name)
        .map(str::to_string);
    report.sub_filter = sig
        .get("SubFilter")
        .and_then(PdfObj::as_name)
        .map(str::to_string);
    report.algorithm = sig
        .get("DigestMethod")
        .and_then(PdfObj::as_name)
        .map(str::to_string)
        .or_else(|| Some("SHA-256".to_string()));
    report.signer = sig
        .get("Name")
        .and_then(|o| resolve(&doc, o))
        .and_then(PdfObj::decode_text_string);
    report.reason = sig
        .get("Reason")
        .and_then(|o| resolve(&doc, o))
        .and_then(PdfObj::decode_text_string);
    report.location = sig
        .get("Location")
        .and_then(|o| resolve(&doc, o))
        .and_then(PdfObj::decode_text_string);
    report.timestamp = sig
        .get("M")
        .and_then(|o| resolve(&doc, o))
        .and_then(PdfObj::decode_text_string);

    // Extract /ByteRange [off1, len1, off2, len2]
    let br_opt = sig
        .get("ByteRange")
        .and_then(|o| resolve(&doc, o))
        .and_then(PdfObj::as_array)
        .and_then(|arr| {
            if arr.len() != 4 {
                return None;
            }
            let mut vals = [0usize; 4];
            for (slot, item) in vals.iter_mut().zip(arr.iter()) {
                let n = item.as_int()?;
                if n < 0 {
                    return None;
                }
                *slot = usize::try_from(n).ok()?;
            }
            Some(vals)
        });
    let Some([off1, len1, off2, len2]) = br_opt else {
        report.tampered = true;
        report
            .errors
            .push("[seal.byterange] missing or invalid 4-integer /ByteRange array".to_string());
        return report;
    };
    report.byte_range = Some([off1, len1, off2, len2]);

    // Extract /Contents hex string from the parsed /Sig dictionary
    let stored_hex_opt = match sig.get("Contents").and_then(|o| resolve(&doc, o)) {
        Some(PdfObj::HexStr(h)) => std::str::from_utf8(h)
            .ok()
            .map(|s| s.trim().to_ascii_uppercase()),
        _ => None,
    };
    let Some(stored_hex) =
        stored_hex_opt.filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
    else {
        report.tampered = true;
        report.errors.push(
            "[seal.contents] /Contents must be a 64-hex-character SHA-256 hex string".to_string(),
        );
        return report;
    };
    report.expected_sha256 = Some(stored_hex.clone());

    // Strict ISO 32000 ByteRange boundary & full-file coverage checks (defeats shadow attacks!)
    let end2 = off2.checked_add(len2);
    if off1 != 0 || len1 >= off2 || end2 != Some(pdf_bytes.len()) {
        report.tampered = true;
        report.errors.push(format!(
            "[seal.coverage] /ByteRange [{off1} {len1} {off2} {len2}] does not cover full {} byte PDF",
            pdf_bytes.len()
        ));
        return report;
    }
    report.covered_bytes = len1.saturating_add(len2);

    // Verify that the ONLY bytes excluded from the SHA-256 hash are the exact `/Contents <64-hex>` token
    let gap = pdf_bytes.get(len1..off2).unwrap_or(&[]);
    let gap_ok = gap.len() == 66
        && gap.first() == Some(&b'<')
        && gap.last() == Some(&b'>')
        && gap
            .get(1..65)
            .and_then(|h| std::str::from_utf8(h).ok())
            .is_some_and(|h| h.eq_ignore_ascii_case(&stored_hex));
    if !gap_ok {
        report.tampered = true;
        report.errors.push(
            "[seal.gap] bytes excluded by /ByteRange do not strictly match /Contents <SHA-256>"
                .to_string(),
        );
        return report;
    }

    // Verify `/Contents` immediately precedes `len1` (skipping whitespace)
    let prefix = pdf_bytes.get(..len1).unwrap_or(&[]);
    let trimmed_prefix = prefix
        .iter()
        .rposition(|&b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        .and_then(|idx| prefix.get(..=idx))
        .unwrap_or(&[]);
    if !trimmed_prefix.ends_with(b"/Contents") {
        report.tampered = true;
        report.errors.push(
            "[seal.anchor] /ByteRange exclusion gap is not anchored immediately after /Contents"
                .to_string(),
        );
        return report;
    }

    // Recompute SHA-256 over the two covered byte ranges
    let slice1 = pdf_bytes.get(0..len1).unwrap_or(&[]);
    let slice2 = pdf_bytes
        .get(off2..off2.saturating_add(len2))
        .unwrap_or(&[]);
    let computed = sha256_slices_hex(&[slice1, slice2]);
    report.computed_sha256 = Some(computed.clone());

    if computed != stored_hex {
        report.tampered = true;
        report.errors.push(format!(
            "[seal.digest_mismatch] SHA-256 tamper detected: expected {stored_hex}, computed {computed}"
        ));
        return report;
    }

    report.valid = true;
    report.tampered = false;
    report
}

/// Strict integrity seal verification returning `Err(RenderError)` if the PDF is unsealed or tampered.
pub fn verify_pdf_seal_strict(pdf_bytes: &[u8]) -> Result<PdfSealVerificationReport, RenderError> {
    let report = verify_pdf_seal(pdf_bytes);
    if !report.valid {
        return Err(RenderError::InvalidInput(format!(
            "PDF integrity seal verification failed: {}",
            report.errors.join("; ")
        )));
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        encrypt_pdf_bytes, render_html_to_pdf, validate_pdfa3, validate_pdfua, PdfEncryption,
        RenderOptions,
    };
    use proptest::prelude::*;

    #[test]
    fn seals_and_verifies_pdf_deterministically() {
        let html = r#"<!doctype html><html lang="en-US"><head><title>Sealed Certificate</title></head>
            <body><h1>Certificate of Compliance</h1><p>Issued to Meridian Labs Inc.</p></body></html>"#;
        let art = match render_html_to_pdf(html, &RenderOptions::default()) {
            Ok(a) => a,
            Err(e) => panic!("render failed: {e}"),
        };
        let sopts = PdfSealOptions {
            signer: "Meridian Trust Authority".to_string(),
            reason: "Tamper-evident archival seal".to_string(),
            location: Some("Zurich, CH".to_string()),
            ..PdfSealOptions::default()
        };
        let s1 = match seal_pdf_bytes(&art.bytes, &sopts) {
            Ok(b) => b,
            Err(e) => panic!("seal 1 failed: {e}"),
        };
        let s2 = match seal_pdf_bytes(&art.bytes, &sopts) {
            Ok(b) => b,
            Err(e) => panic!("seal 2 failed: {e}"),
        };
        assert_eq!(s1, s2, "sealed PDF must be byte-for-byte deterministic");

        let rep = verify_pdf_seal(&s1);
        assert!(rep.valid, "errors: {:?}", rep.errors);
        assert!(rep.sealed);
        assert!(!rep.tampered);
        assert_eq!(rep.algorithm.as_deref(), Some("SHA-256"));
        assert_eq!(rep.signer.as_deref(), Some("Meridian Trust Authority"));
        assert_eq!(rep.reason.as_deref(), Some("Tamper-evident archival seal"));
        assert_eq!(rep.location.as_deref(), Some("Zurich, CH"));
        assert_eq!(rep.covered_bytes + 66, rep.file_size_bytes);
        assert_eq!(rep.expected_sha256, rep.computed_sha256);
        assert!(verify_pdf_seal_strict(&s1).is_ok());
    }

    #[test]
    fn detects_single_byte_tamper_anywhere_and_shadow_appends() {
        let html = "<!doctype html><html><head><title>Integrity Test</title></head><body><h1>Ledger</h1><p>Amount: 1000.00 EUR</p></body></html>";
        let opts = RenderOptions {
            seal: Some(PdfSealOptions::default()),
            ..RenderOptions::default()
        };
        let art = match render_html_to_pdf(html, &opts) {
            Ok(a) => a,
            Err(e) => panic!("render sealed failed: {e}"),
        };
        let baseline = verify_pdf_seal(&art.bytes);
        assert!(baseline.valid);
        let br = match baseline.byte_range {
            Some(b) => b,
            None => panic!("missing byte_range"),
        };

        // 1. Flip 1 byte in early body (range 1)
        let mut t1 = art.bytes.clone();
        t1[64] ^= 0x01;
        let r1 = verify_pdf_seal(&t1);
        assert!(!r1.valid && r1.tampered, "early body tamper missed: {r1:?}");

        // 2. Flip 1 byte right before /Contents <...> (end of range 1)
        let mut t2 = art.bytes.clone();
        t2[br[1].saturating_sub(15)] ^= 0x01;
        let r2 = verify_pdf_seal(&t2);
        assert!(
            !r2.valid && r2.tampered,
            "near-contents tamper missed: {r2:?}"
        );

        // 3. Flip 1 byte in incremental xref/trailer (range 2)
        let mut t3 = art.bytes.clone();
        let mid2 = br[2] + (br[3] / 2);
        t3[mid2] ^= 0x01;
        let r3 = verify_pdf_seal(&t3);
        assert!(!r3.valid && r3.tampered, "range 2 tamper missed: {r3:?}");

        // 4. Flip 1 hex digit inside /Contents <...>
        let mut t4 = art.bytes.clone();
        let hex_pos = br[1] + 5;
        t4[hex_pos] = if t4[hex_pos] == b'A' { b'B' } else { b'A' };
        let r4 = verify_pdf_seal(&t4);
        assert!(!r4.valid && r4.tampered, "digest tamper missed: {r4:?}");

        // 5. Shadow-attack trailing byte append after %%EOF
        let mut t5 = art.bytes.clone();
        t5.push(b'\n');
        let r5 = verify_pdf_seal(&t5);
        assert!(!r5.valid && r5.tampered, "shadow append missed: {r5:?}");

        // 6. Truncation by 1 byte
        let t6 = art.bytes[..art.bytes.len() - 1].to_vec();
        let r6 = verify_pdf_seal(&t6);
        assert!(!r6.valid && r6.tampered, "truncation missed: {r6:?}");
    }

    #[test]
    fn rejects_unsealed_and_encrypted_and_preserves_pdfa3_pdfua1() {
        let html = r#"<!doctype html><html lang="en-US"><head><title>Triple Compliance</title></head>
            <body><h1>Audited Statement</h1><h2>Summary</h2><p>All standards verified.</p></body></html>"#;

        // Unsealed PDF
        let plain = match render_html_to_pdf(html, &RenderOptions::default()) {
            Ok(a) => a,
            Err(e) => panic!("plain render failed: {e}"),
        };
        let unsealed = verify_pdf_seal(&plain.bytes);
        assert!(!unsealed.valid && !unsealed.sealed && !unsealed.tampered);

        // Encrypted PDF cannot be sealed directly
        let enc = match encrypt_pdf_bytes(
            &plain.bytes,
            &PdfEncryption {
                user_password: "secret".to_string(),
                ..PdfEncryption::default()
            },
        ) {
            Ok(b) => b,
            Err(e) => panic!("encrypt failed: {e}"),
        };
        assert!(seal_pdf_bytes(&enc, &PdfSealOptions::default()).is_err());

        // Combined PDF/A-3b + PDF/UA-1 + SHA-256 Integrity Seal
        let triple_opts = RenderOptions {
            pdfa3: true,
            pdfua: true,
            seal: Some(PdfSealOptions::default()),
            ..RenderOptions::default()
        };
        let triple = match render_html_to_pdf(html, &triple_opts) {
            Ok(a) => a,
            Err(e) => panic!("triple render failed: {e}"),
        };
        assert!(verify_pdf_seal(&triple.bytes).valid);
        assert!(validate_pdfa3(&triple.bytes).is_pdfa3b);
        assert!(validate_pdfua(&triple.bytes).is_pdfua1);
    }

    proptest! {
        #[test]
        fn proptest_seal_and_verify_never_panic_on_arbitrary_bytes(
            raw in prop::collection::vec(any::<u8>(), 0..512)
        ) {
            let rep = verify_pdf_seal(&raw);
            if raw.len() < 64 {
                prop_assert!(!rep.valid);
            }
            let _ = seal_pdf_bytes(&raw, &PdfSealOptions::default());
        }
    }
}
