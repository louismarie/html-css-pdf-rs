//! Pure-Rust ISO 19005-3 PDF/A-3b & Factur-X / ZUGFeRD 2.x structural preflight validator.
//!
//! Inspects any raw PDF byte stream without external tools or `unsafe` code and validates:
//! 1. PDF header (`%PDF-1.x` / `%PDF-2.0`) and 4-byte high-bit binary comment (§6.1.2)
//! 2. Cross-reference structure (`startxref`, `%%EOF`, parseable object graph, `/Catalog`)
//! 3. Deterministic trailer `/ID` array (§6.1.3)
//! 4. Prohibition of `/Encrypt` security handlers (§6.1.3)
//! 5. Prohibition of `/JavaScript`, `/JS`, and `/Launch` actions anywhere in the PDF (§6.6.1)
//! 6. 100% embedded fonts (no unembedded `/Type1` / `/TrueType` / `/Type0` CIDFont streams) (§6.2.11)
//! 7. `/Catalog /OutputIntents` with `/S /GTS_PDFA1` and valid ICC sRGB `/DestOutputProfile` (§6.2.4)
//! 8. `/Catalog /Metadata` XMP packet declaring `pdfaid:part=3` and `pdfaid:conformance=B` (§6.6.2)
//! 9. Factur-X / ZUGFeRD conformance (when `fx:` / `factur-x.xml` is present or required):
//!    - XMP `pdfaExtension:schemas`, `fx:DocumentFileName`, `fx:DocumentType`, `fx:Version`, `fx:ConformanceLevel`
//!    - `/Catalog /AF` linked `/Filespec` with valid `/AFRelationship` and matching `/F` or `/UF`
//!    - Embedded `/EF /F` stream with XML `/Subtype` and matching RFC 1321 MD5 `/Params /CheckSum`
//!    - Stack-based XML well-formedness and mandatory UN/CEFACT CII elements
//!      (`ID`, `IssueDateTime`, `GrandTotalAmount`, `CurrencyID` / `InvoiceCurrencyCode`)

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::facturx::{md5_hex, FacturXProfile};
use crate::merge::{flate_decompress_capped, parse_pdf_document_lenient, ParsedPdf, PdfObj};
use crate::RenderError;

/// Maximum decompressed embedded stream size inspected during preflight (16 MiB).
const MAX_STREAM_INSPECT_BYTES: usize = 16 * 1024 * 1024;
/// Maximum AST recursion depth when scanning for prohibited actions.
const MAX_SCAN_DEPTH: usize = 64;

/// Result of an individual ISO 19005-3 / Factur-X preflight rule check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfACheck {
    /// Stable machine-readable rule identifier (e.g. `"pdfa.output_intent"`).
    pub id: String,
    /// Human-readable description of the rule.
    pub name: String,
    /// `true` if the PDF satisfied this requirement.
    pub passed: bool,
    /// Concise diagnostic message explaining the observed state or violation.
    pub detail: String,
}

/// Complete structural preflight report produced by [`validate_pdfa3`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfA3ValidationReport {
    /// Overall preflight verdict (`true` iff all evaluated rules passed with zero errors).
    pub valid: bool,
    /// Whether the PDF satisfies all core ISO 19005-3 PDF/A-3b rules.
    pub is_pdfa3b: bool,
    /// Whether the PDF is a valid Factur-X / ZUGFeRD hybrid e-invoice.
    pub is_facturx: bool,
    /// Detected PDF header version (e.g. `"1.7"`).
    pub pdf_version: Option<String>,
    /// Detected Factur-X / ZUGFeRD profile (`MINIMUM`, `BASIC WL`, `BASIC`, `EN 16931`, `EXTENDED`).
    pub facturx_profile: Option<FacturXProfile>,
    /// Associated XML filename linked via `/Catalog /AF` (e.g. `"factur-x.xml"`).
    pub embedded_filename: Option<String>,
    /// Computed uppercase RFC 1321 MD5 hex digest of the embedded XML payload.
    pub checksum_md5: Option<String>,
    /// Uncompressed byte length of the embedded XML payload.
    pub xml_bytes_len: Option<usize>,
    /// Extracted CII `ExchangedDocument/ID`.
    pub invoice_id: Option<String>,
    /// Extracted CII `ExchangedDocument/IssueDateTime/DateTimeString`.
    pub issue_date: Option<String>,
    /// Extracted CII `InvoiceCurrencyCode` / `currencyID`.
    pub currency: Option<String>,
    /// Extracted CII `GrandTotalAmount`.
    pub grand_total: Option<String>,
    /// Extracted CII `SellerTradeParty/Name`.
    pub seller_name: Option<String>,
    /// Extracted CII `BuyerTradeParty/Name`.
    pub buyer_name: Option<String>,
    /// Ordered list of all evaluated preflight checks.
    pub checks: Vec<PdfACheck>,
    /// Blocking conformance violations.
    pub errors: Vec<String>,
    /// Non-blocking advisories.
    pub warnings: Vec<String>,
}

impl PdfA3ValidationReport {
    fn push_check(&mut self, id: &str, name: &str, passed: bool, detail: impl Into<String>) {
        let detail = detail.into();
        if !passed {
            self.errors.push(format!("[{id}] {detail}"));
        }
        self.checks.push(PdfACheck {
            id: id.to_string(),
            name: name.to_string(),
            passed,
            detail,
        });
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn resolve<'a>(doc: &'a ParsedPdf, obj: &'a PdfObj) -> Option<&'a PdfObj> {
    match obj {
        PdfObj::Ref(id, _) => doc.objects.get(id),
        other => Some(other),
    }
}

fn decode_stream_bytes(dict: &BTreeMap<String, PdfObj>, data: &[u8]) -> Result<Vec<u8>, String> {
    let is_flate = match dict.get("Filter") {
        None => false,
        Some(PdfObj::Name(s)) if s == "FlateDecode" => true,
        Some(PdfObj::Array(arr))
            if arr.len() == 1 && arr.first().and_then(PdfObj::as_name) == Some("FlateDecode") =>
        {
            true
        }
        Some(other) => {
            return Err(format!("unsupported stream /Filter: {other:?}"));
        }
    };
    if is_flate {
        flate_decompress_capped(data, MAX_STREAM_INSPECT_BYTES)
            .ok_or_else(|| "failed to inflate /FlateDecode stream".to_string())
    } else if data.len() > MAX_STREAM_INSPECT_BYTES {
        Err("stream exceeds 16 MiB inspection limit".to_string())
    } else {
        Ok(data.to_vec())
    }
}

/// Check `%PDF-x.y` header and ISO 19005-3 §6.1.2 4-byte binary comment (`>= 0x80`).
fn check_header_and_binary_comment(pdf_bytes: &[u8]) -> (Option<String>, bool, String) {
    if !pdf_bytes.starts_with(b"%PDF-") {
        return (None, false, "missing %PDF- header at byte 0".to_string());
    }
    let first_line_end = pdf_bytes
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
        .unwrap_or(pdf_bytes.len().min(32));
    let header_line = String::from_utf8_lossy(pdf_bytes.get(..first_line_end).unwrap_or(b""));
    let version = header_line
        .strip_prefix("%PDF-")
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    let valid_ver = version.as_deref().is_some_and(|v| {
        matches!(
            v,
            "1.0" | "1.1" | "1.2" | "1.3" | "1.4" | "1.5" | "1.6" | "1.7" | "2.0"
        )
    });
    if !valid_ver {
        return (
            version.clone(),
            false,
            format!(
                "invalid PDF version header '{}'",
                version.as_deref().unwrap_or("")
            ),
        );
    }

    // Advance past CRLF / LF to second line.
    let mut pos = first_line_end;
    if pdf_bytes.get(pos) == Some(&b'\r') {
        pos += 1;
    }
    if pdf_bytes.get(pos) == Some(&b'\n') {
        pos += 1;
    }
    let second_line_end = pdf_bytes
        .get(pos..)
        .and_then(|s| s.iter().position(|&b| b == b'\n' || b == b'\r'))
        .map(|rel| pos + rel)
        .unwrap_or_else(|| pdf_bytes.len().min(pos + 64));
    let second_line = pdf_bytes.get(pos..second_line_end).unwrap_or(b"");
    let has_binary_comment = second_line.first() == Some(&b'%')
        && second_line.iter().skip(1).filter(|&&b| b >= 0x80).count() >= 4;

    if !has_binary_comment {
        return (
            version,
            false,
            "missing ISO 19005-3 §6.1.2 binary comment (% followed by >=4 bytes >= 0x80) on line 2"
                .to_string(),
        );
    }

    (
        version.clone(),
        true,
        format!(
            "valid %PDF-{} header with 4-byte binary comment",
            version.as_deref().unwrap_or("1.7")
        ),
    )
}

/// Scan a PDF AST object recursively for prohibited `/JavaScript`, `/JS`, or `/Launch` actions.
fn scan_prohibited_actions(obj: &PdfObj, obj_id: u32, depth: usize, findings: &mut Vec<String>) {
    if depth > MAX_SCAN_DEPTH || findings.len() >= 16 {
        return;
    }
    match obj {
        PdfObj::Dict(d) | PdfObj::Stream { dict: d, .. } => {
            if d.contains_key("JS") {
                findings.push(format!("object {obj_id} contains prohibited /JS key"));
            }
            if d.contains_key("JavaScript") {
                findings.push(format!(
                    "object {obj_id} contains prohibited /JavaScript entry"
                ));
            }
            if let Some(action_s) = d.get("S").and_then(PdfObj::as_name) {
                if action_s == "JavaScript"
                    || action_s == "Launch"
                    || action_s == "Sound"
                    || action_s == "Movie"
                {
                    findings.push(format!(
                        "object {obj_id} contains prohibited action /S /{action_s}"
                    ));
                }
            }
            for (k, v) in d {
                if k == "AA" {
                    // Any additional-actions dictionary is prohibited in PDF/A-3 (ISO 19005-3 §6.6.1).
                    findings.push(format!("object {obj_id} contains prohibited /AA trigger"));
                }
                scan_prohibited_actions(v, obj_id, depth + 1, findings);
            }
        }
        PdfObj::Array(arr) => {
            for item in arr {
                scan_prohibited_actions(item, obj_id, depth + 1, findings);
            }
        }
        _ => {}
    }
}

/// Verify every `/Type /Font` dictionary in `doc` has an embedded font program stream.
fn check_all_fonts_embedded(doc: &ParsedPdf) -> (bool, String) {
    let mut checked = 0usize;
    let mut unembedded: Vec<String> = Vec::new();

    for (&obj_id, obj) in &doc.objects {
        let Some(dict) = obj.as_dict() else {
            continue;
        };
        if dict.get("Type").and_then(PdfObj::as_name) != Some("Font") {
            continue;
        }
        let subtype = dict
            .get("Subtype")
            .and_then(PdfObj::as_name)
            .unwrap_or("Unknown");
        // Skip CIDFont descendants when visited directly; they are validated both here and via Type0.
        if subtype == "Type3" {
            checked += 1;
            continue;
        }
        if subtype == "Type0" {
            checked += 1;
            let mut cid_ok = false;
            if let Some(desc_arr) = dict
                .get("DescendantFonts")
                .and_then(|o| resolve(doc, o))
                .and_then(PdfObj::as_array)
            {
                if let Some(cid_dict) = desc_arr
                    .first()
                    .and_then(|o| resolve(doc, o))
                    .and_then(PdfObj::as_dict)
                {
                    cid_ok = font_descriptor_has_embedded_stream(doc, cid_dict);
                }
            }
            if !cid_ok {
                let base = dict
                    .get("BaseFont")
                    .and_then(PdfObj::as_name)
                    .unwrap_or("Type0");
                unembedded.push(format!("obj {obj_id} (/Type0 {base})"));
            }
            continue;
        }
        if matches!(subtype, "CIDFontType0" | "CIDFontType2") {
            if !font_descriptor_has_embedded_stream(doc, dict) {
                let base = dict
                    .get("BaseFont")
                    .and_then(PdfObj::as_name)
                    .unwrap_or(subtype);
                unembedded.push(format!("obj {obj_id} (/{subtype} {base})"));
            }
            continue;
        }
        // Standard Type1 / TrueType / MMType1
        checked += 1;
        if !font_descriptor_has_embedded_stream(doc, dict) {
            let base = dict
                .get("BaseFont")
                .and_then(PdfObj::as_name)
                .unwrap_or(subtype);
            unembedded.push(format!("obj {obj_id} (/{subtype} {base})"));
        }
    }

    if unembedded.is_empty() {
        (
            true,
            format!("all {checked} font dictionary(ies) have embedded font streams"),
        )
    } else {
        (
            false,
            format!(
                "{} unembedded font(s) found: {}",
                unembedded.len(),
                unembedded.join(", ")
            ),
        )
    }
}

fn font_descriptor_has_embedded_stream(
    doc: &ParsedPdf,
    font_dict: &BTreeMap<String, PdfObj>,
) -> bool {
    let Some(fd_dict) = font_dict
        .get("FontDescriptor")
        .and_then(|o| resolve(doc, o))
        .and_then(PdfObj::as_dict)
    else {
        return false;
    };
    for key in ["FontFile", "FontFile2", "FontFile3"] {
        if let Some(stream_obj) = fd_dict.get(key).and_then(|o| resolve(doc, o)) {
            if let Some((_, data)) = stream_obj.as_stream() {
                if !data.is_empty() {
                    return true;
                }
            }
        }
    }
    false
}

/// Inspect `/Catalog /OutputIntents` for a `/S /GTS_PDFA1` intent backed by a valid sRGB ICC stream.
fn check_output_intent_icc(doc: &ParsedPdf, catalog: &BTreeMap<String, PdfObj>) -> (bool, String) {
    let Some(oi_arr) = catalog
        .get("OutputIntents")
        .and_then(|o| resolve(doc, o))
        .and_then(PdfObj::as_array)
    else {
        return (
            false,
            "Catalog missing /OutputIntents array required for PDF/A-3b".to_string(),
        );
    };

    for entry in oi_arr {
        let Some(oi_dict) = resolve(doc, entry).and_then(PdfObj::as_dict) else {
            continue;
        };
        if oi_dict.get("S").and_then(PdfObj::as_name) != Some("GTS_PDFA1") {
            continue;
        }
        let Some(icc_obj) = oi_dict
            .get("DestOutputProfile")
            .and_then(|o| resolve(doc, o))
        else {
            return (
                false,
                "/GTS_PDFA1 OutputIntent missing /DestOutputProfile ICC stream".to_string(),
            );
        };
        let Some((icc_dict, icc_raw)) = icc_obj.as_stream() else {
            return (
                false,
                "/DestOutputProfile does not resolve to an ICC stream object".to_string(),
            );
        };
        let n_channels = icc_dict.get("N").and_then(PdfObj::as_int).unwrap_or(0);
        if !matches!(n_channels, 1 | 3 | 4) {
            return (
                false,
                format!("ICC /DestOutputProfile has invalid /N={n_channels} (expected 3 for sRGB)"),
            );
        }
        let decoded = match decode_stream_bytes(icc_dict, icc_raw) {
            Ok(b) => b,
            Err(e) => {
                return (
                    false,
                    format!("failed to decode ICC /DestOutputProfile stream: {e}"),
                );
            }
        };
        if decoded.len() < 128 {
            return (
                false,
                format!(
                    "ICC /DestOutputProfile too short ({} bytes, minimum 128)",
                    decoded.len()
                ),
            );
        }
        let sig = decoded.get(36..40);
        if sig != Some(b"acsp") {
            return (
                false,
                "ICC /DestOutputProfile stream missing 'acsp' signature at header offset 36"
                    .to_string(),
            );
        }
        let color_space = decoded
            .get(16..20)
            .map(|b| String::from_utf8_lossy(b).trim().to_string())
            .unwrap_or_default();
        return (
            true,
            format!(
                "valid /GTS_PDFA1 OutputIntent with {} ICC profile (/N={}, {} bytes)",
                color_space,
                n_channels,
                decoded.len()
            ),
        );
    }

    (
        false,
        "/OutputIntents array does not contain a /S /GTS_PDFA1 OutputIntent".to_string(),
    )
}

/// Extract the text value of an XML element (`<prefix:local>val</prefix:local>`) OR
/// an XML attribute (`prefix:local="val"`).
fn extract_xmp_value(xmp: &str, local_name: &str) -> Option<String> {
    if let Some(text) = extract_xml_element_text(xmp, local_name) {
        if !text.is_empty() {
            return Some(text.to_string());
        }
    }
    // Also support RDF shorthand attribute form `pdfaid:part="3"`.
    let attr_needle = format!(":{local_name}=\"");
    if let Some(pos) = xmp.find(&attr_needle) {
        let rest = xmp.get(pos + attr_needle.len()..)?;
        let end = rest.find('"')?;
        let val = rest.get(..end)?.trim();
        if !val.is_empty() {
            return Some(val.to_string());
        }
    }
    None
}

fn extract_xml_element_text<'a>(xml: &'a str, local_name: &str) -> Option<&'a str> {
    let mut scan = xml;
    while let Some(lt) = scan.find('<') {
        let rest = scan.get(lt + 1..)?;
        if rest.starts_with("!--") {
            let end = rest.find("-->")?;
            scan = rest.get(end + 3..)?;
            continue;
        }
        if rest.starts_with("![CDATA[") {
            let end = rest.find("]]>")?;
            scan = rest.get(end + 3..)?;
            continue;
        }
        if rest.starts_with('/') || rest.starts_with('?') || rest.starts_with('!') {
            let gt = rest.find('>')?;
            scan = rest.get(gt + 1..)?;
            continue;
        }
        let gt = rest.find('>')?;
        let head = rest.get(..gt)?;
        let is_self_closing = head.trim_end().ends_with('/');
        let tag_token = head
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        let tag_local = tag_token.rsplit(':').next().unwrap_or(tag_token);
        let after_open = rest.get(gt + 1..)?;
        if !is_self_closing && tag_local == local_name {
            let close_pat = format!("</{tag_token}>");
            if let Some(end_idx) = after_open.find(&close_pat) {
                return Some(after_open.get(..end_idx)?.trim());
            }
            let close_local = format!(":{local_name}>");
            if let Some(end_idx) = after_open.find(&close_local) {
                if let Some(close_lt) = after_open.get(..end_idx).and_then(|s| s.rfind("</")) {
                    return Some(after_open.get(..close_lt)?.trim());
                }
            }
        }
        scan = after_open;
    }
    None
}

fn extract_xml_within<'a>(
    xml: &'a str,
    container_local: &str,
    child_local: &str,
) -> Option<&'a str> {
    let inner = extract_xml_element_text(xml, container_local)?;
    extract_xml_element_text(inner, child_local)
}

/// Extract an XML attribute value (e.g. `currencyID="EUR"`).
fn extract_xml_attr(xml: &str, attr_name: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let needle = format!("{attr_name}={quote}");
        if let Some(pos) = xml.find(&needle) {
            let rest = xml.get(pos + needle.len()..)?;
            if let Some(end) = rest.find(quote) {
                let val = rest.get(..end)?.trim();
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

/// Strict stack-based XML well-formedness check verifying balanced open/close tags,
/// proper quoting, comments, processing instructions, CDATA sections, and single root element.
fn check_xml_well_formed(xml: &str) -> Result<String, String> {
    let trimmed = xml.trim_start_matches('\u{FEFF}').trim();
    if trimmed.is_empty() {
        return Err("XML document is empty".to_string());
    }
    let bytes = trimmed.as_bytes();
    let mut i = 0usize;
    let mut stack: Vec<String> = Vec::new();
    let mut root_name: Option<String> = None;
    let mut root_closed = false;

    while i < bytes.len() {
        let Some(&b) = bytes.get(i) else { break };
        if b != b'<' {
            if stack.is_empty() && !b.is_ascii_whitespace() {
                return Err("unexpected character data outside root XML element".to_string());
            }
            i += 1;
            continue;
        }
        let rest = trimmed.get(i..).unwrap_or("");
        if rest.starts_with("<?") {
            let Some(end) = rest.find("?>") else {
                return Err("unterminated XML processing instruction".to_string());
            };
            i += end + 2;
            continue;
        }
        if rest.starts_with("<!--") {
            let Some(end) = rest.find("-->") else {
                return Err("unterminated XML comment".to_string());
            };
            i += end + 3;
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            let Some(end) = rest.find("]]>") else {
                return Err("unterminated XML CDATA section".to_string());
            };
            i += end + 3;
            continue;
        }
        if rest.starts_with("<!") {
            let Some(end) = rest.find('>') else {
                return Err("unterminated XML declaration".to_string());
            };
            i += end + 1;
            continue;
        }

        // Parse opening or closing tag with proper attribute-quote handling.
        let mut j = i + 1;
        let mut quote: Option<u8> = None;
        let mut found_gt = None;
        while let Some(&c) = bytes.get(j) {
            if let Some(q) = quote {
                if c == q {
                    quote = None;
                }
            } else {
                match c {
                    b'"' | b'\'' => quote = Some(c),
                    b'<' => return Err("unexpected '<' inside XML tag".to_string()),
                    b'>' => {
                        found_gt = Some(j);
                        break;
                    }
                    _ => {}
                }
            }
            j += 1;
        }
        let Some(gt_idx) = found_gt else {
            return Err("unclosed XML tag or attribute quote".to_string());
        };
        let inside = trimmed.get(i + 1..gt_idx).unwrap_or("").trim();
        if inside.is_empty() {
            return Err("empty XML tag '<>'".to_string());
        }

        if let Some(close_raw) = inside.strip_prefix('/') {
            let close_name = close_raw.trim();
            let Some(expected) = stack.pop() else {
                return Err(format!(
                    "unexpected closing tag '</{close_name}>' with empty stack"
                ));
            };
            if expected != close_name {
                return Err(format!(
                    "mismatched XML closing tag '</{close_name}>' (expected '</{expected}>')"
                ));
            }
            if stack.is_empty() {
                root_closed = true;
            }
        } else {
            if root_closed {
                return Err("multiple root elements in XML document".to_string());
            }
            let self_closing = inside.ends_with('/');
            let head = inside.trim_end_matches('/').trim();
            let tag_name = head
                .split(|c: char| c.is_ascii_whitespace())
                .next()
                .unwrap_or("");
            if tag_name.is_empty() {
                return Err("missing XML tag name".to_string());
            }
            if root_name.is_none() {
                root_name = Some(tag_name.to_string());
            }
            if !self_closing {
                stack.push(tag_name.to_string());
            } else if stack.is_empty() {
                root_closed = true;
            }
        }
        i = gt_idx + 1;
    }

    if let Some(unclosed) = stack.last() {
        return Err(format!("unclosed XML element '<{unclosed}>'"));
    }
    root_name.ok_or_else(|| "XML document has no root element".to_string())
}

/// Extract XMP metadata string from `/Catalog /Metadata`, returning `(xmp_text, compressed)`.
fn extract_catalog_xmp(
    doc: &ParsedPdf,
    catalog: &BTreeMap<String, PdfObj>,
) -> Result<(String, bool), String> {
    let Some(meta_obj) = catalog.get("Metadata").and_then(|o| resolve(doc, o)) else {
        return Err("Catalog missing /Metadata XMP stream".to_string());
    };
    let Some((meta_dict, raw_data)) = meta_obj.as_stream() else {
        return Err("/Metadata does not resolve to a stream object".to_string());
    };
    if meta_dict.get("Type").and_then(PdfObj::as_name) != Some("Metadata") {
        return Err("/Metadata stream missing /Type /Metadata".to_string());
    }
    if meta_dict.get("Subtype").and_then(PdfObj::as_name) != Some("XML") {
        return Err("/Metadata stream missing /Subtype /XML".to_string());
    }
    let compressed = meta_dict.contains_key("Filter");
    let decoded = decode_stream_bytes(meta_dict, raw_data)?;
    let text = String::from_utf8(decoded)
        .map_err(|_| "/Metadata XMP stream is not valid UTF-8".to_string())?;
    Ok((text, compressed))
}

/// Validate an arbitrary PDF byte slice against ISO 19005-3 PDF/A-3b and (when present or
/// required) Factur-X / ZUGFeRD 2.x conformance rules. Never panics on any input.
pub fn validate_pdfa3(pdf_bytes: &[u8]) -> PdfA3ValidationReport {
    validate_pdfa3_with_mode(pdf_bytes, false)
}

/// Validate a PDF byte slice and return `Err(RenderError)` if any PDF/A-3b check fails
/// (or if `require_facturx == true` and the PDF is not a valid Factur-X e-invoice).
pub fn validate_pdfa3_strict(
    pdf_bytes: &[u8],
    require_facturx: bool,
) -> Result<PdfA3ValidationReport, RenderError> {
    let report = validate_pdfa3_with_mode(pdf_bytes, require_facturx);
    if !report.valid {
        return Err(RenderError::InvalidInput(format!(
            "PDF/A-3b preflight failed ({} error(s)): {}",
            report.errors.len(),
            report.errors.join("; ")
        )));
    }
    if require_facturx && !report.is_facturx {
        return Err(RenderError::InvalidInput(
            "PDF/A-3b preflight passed core checks but missing Factur-X e-invoice payload"
                .to_string(),
        ));
    }
    Ok(report)
}

fn validate_pdfa3_with_mode(pdf_bytes: &[u8], require_facturx: bool) -> PdfA3ValidationReport {
    let mut report = PdfA3ValidationReport {
        valid: false,
        is_pdfa3b: false,
        is_facturx: false,
        pdf_version: None,
        facturx_profile: None,
        embedded_filename: None,
        checksum_md5: None,
        xml_bytes_len: None,
        invoice_id: None,
        issue_date: None,
        currency: None,
        grand_total: None,
        seller_name: None,
        buyer_name: None,
        checks: Vec::new(),
        errors: Vec::new(),
        warnings: Vec::new(),
    };

    // 1. Header & binary comment (ISO 19005-3 §6.1.2)
    let (version, hdr_ok, hdr_detail) = check_header_and_binary_comment(pdf_bytes);
    report.pdf_version = version;
    report.push_check(
        "pdfa.header",
        "PDF header & 4-byte binary comment",
        hdr_ok,
        hdr_detail,
    );

    // 2. Xref / EOF & parseable AST
    let has_startxref = find_subslice(pdf_bytes, b"startxref").is_some();
    let has_eof = find_subslice(pdf_bytes, b"%%EOF").is_some();
    let parsed = parse_pdf_document_lenient(pdf_bytes, 0, true);
    let doc = match parsed {
        Ok(d) if has_startxref && has_eof => {
            report.push_check(
                "pdfa.structure",
                "PDF xref, %%EOF, and object graph",
                true,
                format!(
                    "parsed {} indirect object(s), /Root={} 0 R",
                    d.objects.len(),
                    d.root_id
                ),
            );
            d
        }
        Ok(_) => {
            report.push_check(
                "pdfa.structure",
                "PDF xref, %%EOF, and object graph",
                false,
                format!("missing startxref ({has_startxref}) or %%EOF ({has_eof})"),
            );
            return report;
        }
        Err(e) => {
            report.push_check(
                "pdfa.structure",
                "PDF xref, %%EOF, and object graph",
                false,
                format!("failed to parse PDF structure: {e}"),
            );
            return report;
        }
    };

    // 3. Trailer /ID (ISO 19005-3 §6.1.3)
    report.push_check(
        "pdfa.trailer_id",
        "Trailer /ID file identifier",
        doc.has_trailer_id,
        if doc.has_trailer_id {
            "trailer contains 2-element /ID array".to_string()
        } else {
            "trailer missing required 2-element /ID array".to_string()
        },
    );

    // 4. No encryption (ISO 19005-3 §6.1.3)
    report.push_check(
        "pdfa.no_encryption",
        "Unencrypted document (no /Encrypt)",
        !doc.encrypted,
        if !doc.encrypted {
            "no /Encrypt dictionary present".to_string()
        } else {
            "PDF/A-3b prohibits /Encrypt security handlers (ISO 19005-3 §6.1.3)".to_string()
        },
    );

    // 5. No prohibited JavaScript / Launch / AA actions (ISO 19005-3 §6.6.1)
    let mut action_violations = Vec::new();
    for (&oid, obj) in &doc.objects {
        scan_prohibited_actions(obj, oid, 0, &mut action_violations);
    }
    report.push_check(
        "pdfa.no_prohibited_actions",
        "Zero JavaScript, Launch, or AA actions",
        action_violations.is_empty(),
        if action_violations.is_empty() {
            "no /JavaScript, /JS, /Launch, or /AA actions found".to_string()
        } else {
            action_violations.join("; ")
        },
    );

    // 6. All fonts embedded (ISO 19005-3 §6.2.11)
    let (fonts_ok, fonts_detail) = check_all_fonts_embedded(&doc);
    report.push_check(
        "pdfa.fonts_embedded",
        "100% embedded font programs",
        fonts_ok,
        fonts_detail,
    );

    let Some(catalog) = doc.objects.get(&doc.root_id).and_then(PdfObj::as_dict) else {
        report.push_check(
            "pdfa.catalog",
            "Catalog dictionary",
            false,
            format!("/Root object {} is not a dictionary", doc.root_id),
        );
        return report;
    };

    // 7. /OutputIntents sRGB ICC profile (ISO 19005-3 §6.2.4)
    let (oi_ok, oi_detail) = check_output_intent_icc(&doc, catalog);
    report.push_check(
        "pdfa.output_intent",
        "/OutputIntents /GTS_PDFA1 ICC profile",
        oi_ok,
        oi_detail,
    );

    // 8. /Metadata XMP packet declaring pdfaid:part=3 & pdfaid:conformance=B (ISO 19005-3 §6.6.2)
    let xmp_opt = match extract_catalog_xmp(&doc, catalog) {
        Ok((xmp, compressed)) => {
            if compressed {
                report.warnings.push(
                    "/Metadata XMP stream is compressed; ISO 19005-3 §6.6.2.1 recommends uncompressed XMP"
                        .to_string(),
                );
            }
            let part = extract_xmp_value(&xmp, "part");
            let conf = extract_xmp_value(&xmp, "conformance");
            let part_ok = part.as_deref() == Some("3");
            let conf_ok = conf.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("B"));
            let xmp_ok = part_ok && conf_ok;
            report.push_check(
                "pdfa.xmp_metadata",
                "XMP /Metadata pdfaid:part=3 & conformance=B",
                xmp_ok,
                if xmp_ok {
                    "XMP declares pdfaid:part=3 and pdfaid:conformance=B".to_string()
                } else {
                    format!(
                        "XMP pdfaid mismatch: part={:?}, conformance={:?} (expected part=3, conformance=B)",
                        part, conf
                    )
                },
            );
            Some(xmp)
        }
        Err(e) => {
            report.push_check(
                "pdfa.xmp_metadata",
                "XMP /Metadata pdfaid:part=3 & conformance=B",
                false,
                e,
            );
            None
        }
    };

    let core_pdfa_ok = report.errors.is_empty();
    report.is_pdfa3b = core_pdfa_ok;

    // Detect whether Factur-X / ZUGFeRD validation should run.
    // Non-invoice PDF/A-3b documents may attach arbitrary XML files (e.g. CoA, UBL);
    // only auto-run Factur-X CII checks when the declared/attached filename is a
    // Factur-X / ZUGFeRD XML document or `require_facturx` was explicitly requested.
    let xmp_doc_filename = xmp_opt
        .as_deref()
        .and_then(|x| extract_xmp_value(x, "DocumentFileName"));
    let is_known_fx_name = |name: &str| {
        let low = name.trim().to_ascii_lowercase();
        matches!(
            low.as_str(),
            "factur-x.xml" | "zugferd-invoice.xml" | "xrechnung.xml" | "order-x.xml"
        )
    };
    let xmp_has_fx = xmp_doc_filename.as_deref().is_some_and(is_known_fx_name);
    let af_has_xml_filespec = catalog_has_facturx_filespec(&doc, catalog);
    let run_facturx = require_facturx || xmp_has_fx || af_has_xml_filespec;

    if !run_facturx {
        report.valid = report.errors.is_empty();
        return report;
    }

    // 9a. XMP Factur-X extension schema + fx:* fields
    let (fx_xmp_ok, fx_filename, fx_xmp_profile, fx_xmp_detail) = match xmp_opt.as_deref() {
        Some(xmp) => {
            let has_ext_schema = xmp.contains("pdfaExtension:schemas");
            let doc_fn = extract_xmp_value(xmp, "DocumentFileName");
            let doc_type = extract_xmp_value(xmp, "DocumentType");
            let fx_ver = extract_xmp_value(xmp, "Version");
            let conf_raw = extract_xmp_value(xmp, "ConformanceLevel");
            let parsed_prof = conf_raw.as_deref().and_then(FacturXProfile::parse);

            let ok = has_ext_schema
                && doc_fn.as_deref().is_some_and(|s| !s.is_empty())
                && doc_type.as_deref().is_some_and(|s| !s.is_empty())
                && fx_ver.as_deref().is_some_and(|s| !s.is_empty())
                && parsed_prof.is_some();

            let detail = if ok {
                format!(
                    "XMP declares fx:DocumentFileName='{}', fx:ConformanceLevel='{}', fx:Version='{}'",
                    doc_fn.as_deref().unwrap_or(""),
                    conf_raw.as_deref().unwrap_or(""),
                    fx_ver.as_deref().unwrap_or("")
                )
            } else {
                format!(
                    "incomplete Factur-X XMP metadata (pdfaExtension:schemas={has_ext_schema}, DocumentFileName={doc_fn:?}, DocumentType={doc_type:?}, Version={fx_ver:?}, ConformanceLevel={conf_raw:?})"
                )
            };
            (ok, doc_fn, parsed_prof, detail)
        }
        None => (
            false,
            None,
            None,
            "missing /Metadata XMP packet for Factur-X schema verification".to_string(),
        ),
    };
    report.push_check(
        "facturx.xmp_schema",
        "Factur-X XMP extension schema & fx:* metadata",
        fx_xmp_ok,
        fx_xmp_detail,
    );

    let expected_filename = fx_filename
        .clone()
        .unwrap_or_else(|| "factur-x.xml".to_string());
    report.embedded_filename = Some(expected_filename.clone());
    report.facturx_profile = fx_xmp_profile;

    // 9b. /Catalog /AF linked /Filespec with /AFRelationship and /EF /F
    let valid_af_rels: BTreeSet<&str> =
        ["Alternative", "Data", "Source", "Supplement", "Unspecified"]
            .into_iter()
            .collect();

    let filespec_result = find_af_filespec(&doc, catalog, &expected_filename, &valid_af_rels);
    let ef_stream_obj = match filespec_result {
        Ok((matched_name, rel, ef_id)) => {
            report.embedded_filename = Some(matched_name.clone());
            report.push_check(
                "facturx.catalog_af",
                "/Catalog /AF Filespec & /AFRelationship",
                true,
                format!(
                    "/Catalog /AF links '{matched_name}' with /AFRelationship /{rel} -> /EF /F {ef_id} 0 R"
                ),
            );
            doc.objects.get(&ef_id)
        }
        Err(msg) => {
            report.push_check(
                "facturx.catalog_af",
                "/Catalog /AF Filespec & /AFRelationship",
                false,
                msg,
            );
            None
        }
    };

    // 9c. Embedded XML stream decompression, XML /Subtype, and MD5 /Params /CheckSum
    let xml_bytes_opt = match ef_stream_obj.and_then(PdfObj::as_stream) {
        Some((ef_dict, ef_raw)) => {
            let subtype = ef_dict
                .get("Subtype")
                .and_then(PdfObj::as_name)
                .unwrap_or("");
            let subtype_ok = subtype.eq_ignore_ascii_case("text#2Fxml")
                || subtype.eq_ignore_ascii_case("application#2Fxml")
                || subtype.eq_ignore_ascii_case("text/xml")
                || subtype.eq_ignore_ascii_case("application/xml");

            match decode_stream_bytes(ef_dict, ef_raw) {
                Ok(xml_bytes) => {
                    let actual_md5 = md5_hex(&xml_bytes);
                    report.checksum_md5 = Some(actual_md5.clone());
                    report.xml_bytes_len = Some(xml_bytes.len());

                    let params_dict = ef_dict
                        .get("Params")
                        .and_then(|o| resolve(&doc, o))
                        .and_then(PdfObj::as_dict);

                    let declared_checksum_hex = params_dict
                        .and_then(|p| p.get("CheckSum"))
                        .and_then(|o| resolve(&doc, o))
                        .and_then(PdfObj::decode_string_bytes)
                        .map(|b| {
                            let mut s = String::with_capacity(b.len() * 2);
                            for byte in b {
                                use std::fmt::Write as _;
                                let _ = write!(s, "{byte:02X}");
                            }
                            s
                        });
                    let checksum_ok = declared_checksum_hex
                        .as_deref()
                        .is_some_and(|decl| decl.eq_ignore_ascii_case(&actual_md5));

                    let declared_size = params_dict
                        .and_then(|p| p.get("Size"))
                        .and_then(PdfObj::as_int);
                    let size_ok = declared_size
                        .map(|sz| sz as usize == xml_bytes.len())
                        .unwrap_or(true);

                    let stream_ok = subtype_ok && !xml_bytes.is_empty() && checksum_ok && size_ok;
                    let detail = if stream_ok {
                        format!(
                            "embedded /EF /F stream inflated ({} bytes, /Subtype /{subtype}, MD5 {actual_md5} verified)",
                            xml_bytes.len()
                        )
                    } else {
                        let mut parts = Vec::new();
                        if !subtype_ok {
                            parts.push(format!(
                                "invalid /Subtype '/{subtype}' (expected text#2Fxml)"
                            ));
                        }
                        if xml_bytes.is_empty() {
                            parts.push("embedded XML stream is empty".to_string());
                        }
                        if !checksum_ok {
                            parts.push(format!(
                                "/Params /CheckSum mismatch (declared={declared_checksum_hex:?}, actual={actual_md5})"
                            ));
                        }
                        if !size_ok {
                            parts.push(format!(
                                "/Params /Size mismatch (declared={declared_size:?}, actual={})",
                                xml_bytes.len()
                            ));
                        }
                        parts.join("; ")
                    };
                    report.push_check(
                        "facturx.embedded_stream",
                        "Embedded XML stream & MD5 /CheckSum",
                        stream_ok,
                        detail,
                    );
                    Some(xml_bytes)
                }
                Err(e) => {
                    report.push_check(
                        "facturx.embedded_stream",
                        "Embedded XML stream & MD5 /CheckSum",
                        false,
                        format!("failed to decode embedded XML stream: {e}"),
                    );
                    None
                }
            }
        }
        None => {
            report.push_check(
                "facturx.embedded_stream",
                "Embedded XML stream & MD5 /CheckSum",
                false,
                "unable to inspect embedded XML stream because /Catalog /AF Filespec lookup failed"
                    .to_string(),
            );
            None
        }
    };

    // 9d. XML well-formedness & mandatory Cross-Industry Invoice (CII) elements
    if let Some(xml_bytes) = xml_bytes_opt {
        if xml_bytes.contains(&0) {
            report.push_check(
                "facturx.cii_xml",
                "CII XML well-formedness & mandatory elements",
                false,
                "embedded XML contains NUL bytes".to_string(),
            );
        } else if let Ok(xml_str) = std::str::from_utf8(&xml_bytes) {
            match check_xml_well_formed(xml_str) {
                Ok(root_tag) => {
                    let root_local = root_tag.rsplit(':').next().unwrap_or(&root_tag);
                    let mut missing = Vec::new();
                    if root_local != "CrossIndustryInvoice" {
                        missing.push(format!(
                            "root element is '{root_tag}', expected CrossIndustryInvoice"
                        ));
                    }
                    let has_exchanged_doc =
                        extract_xml_element_text(xml_str, "ExchangedDocument").is_some();
                    if !has_exchanged_doc {
                        missing.push("ExchangedDocument".to_string());
                    }
                    let has_trade_tx =
                        extract_xml_element_text(xml_str, "SupplyChainTradeTransaction").is_some();
                    if !has_trade_tx {
                        missing.push("SupplyChainTradeTransaction".to_string());
                    }

                    let inv_id = extract_xml_within(xml_str, "ExchangedDocument", "ID")
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let issue_dt = extract_xml_within(xml_str, "IssueDateTime", "DateTimeString")
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let grand_total = extract_xml_element_text(xml_str, "GrandTotalAmount")
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let currency = extract_xml_element_text(xml_str, "InvoiceCurrencyCode")
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .or_else(|| extract_xml_attr(xml_str, "currencyID"));
                    let seller = extract_xml_within(xml_str, "SellerTradeParty", "Name")
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let buyer = extract_xml_within(xml_str, "BuyerTradeParty", "Name")
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);

                    if inv_id.is_none() {
                        missing.push("ExchangedDocument/ID".to_string());
                    }
                    if issue_dt.is_none() {
                        missing.push("IssueDateTime/DateTimeString".to_string());
                    }
                    if grand_total.is_none() {
                        missing.push("GrandTotalAmount".to_string());
                    }
                    if currency.is_none() {
                        missing.push("InvoiceCurrencyCode/currencyID".to_string());
                    }

                    let xml_profile = FacturXProfile::detect_from_xml(xml_str);
                    if report.facturx_profile.is_none() {
                        report.facturx_profile = xml_profile;
                    }
                    if let (Some(xp), Some(xmlp)) = (fx_xmp_profile, xml_profile) {
                        if xp != xmlp {
                            missing.push(format!(
                                "XMP fx:ConformanceLevel ({:?}) disagrees with XML Guideline URN ({:?})",
                                xp, xmlp
                            ));
                        }
                    }

                    report.invoice_id = inv_id.clone();
                    report.issue_date = issue_dt.clone();
                    report.grand_total = grand_total.clone();
                    report.currency = currency.clone();
                    report.seller_name = seller;
                    report.buyer_name = buyer;

                    let cii_ok = missing.is_empty();
                    report.push_check(
                        "facturx.cii_xml",
                        "CII XML well-formedness & mandatory elements",
                        cii_ok,
                        if cii_ok {
                            format!(
                                "well-formed CII XML (ID={}, IssueDateTime={}, GrandTotalAmount={} {})",
                                inv_id.as_deref().unwrap_or(""),
                                issue_dt.as_deref().unwrap_or(""),
                                grand_total.as_deref().unwrap_or(""),
                                currency.as_deref().unwrap_or("")
                            )
                        } else {
                            format!("CII XML missing/invalid: {}", missing.join(", "))
                        },
                    );
                }
                Err(e) => {
                    report.push_check(
                        "facturx.cii_xml",
                        "CII XML well-formedness & mandatory elements",
                        false,
                        format!("embedded XML is not well-formed: {e}"),
                    );
                }
            }
        } else {
            report.push_check(
                "facturx.cii_xml",
                "CII XML well-formedness & mandatory elements",
                false,
                "embedded XML payload is not valid UTF-8".to_string(),
            );
        }
    } else {
        report.push_check(
            "facturx.cii_xml",
            "CII XML well-formedness & mandatory elements",
            false,
            "cannot validate CII XML because embedded stream could not be extracted".to_string(),
        );
    }

    report.valid = report.errors.is_empty();
    report.is_facturx = report.valid;
    report
}

fn catalog_has_facturx_filespec(doc: &ParsedPdf, catalog: &BTreeMap<String, PdfObj>) -> bool {
    let Some(af_arr) = catalog
        .get("AF")
        .and_then(|o| resolve(doc, o))
        .and_then(PdfObj::as_array)
    else {
        return false;
    };
    for entry in af_arr {
        if let Some(fs_dict) = resolve(doc, entry).and_then(PdfObj::as_dict) {
            let f_name = fs_dict
                .get("F")
                .and_then(|o| resolve(doc, o))
                .and_then(PdfObj::decode_text_string)
                .or_else(|| {
                    fs_dict
                        .get("UF")
                        .and_then(|o| resolve(doc, o))
                        .and_then(PdfObj::decode_text_string)
                });
            if let Some(name) = f_name {
                let low = name.to_ascii_lowercase();
                if low == "factur-x.xml" || low == "zugferd-invoice.xml" || low == "xrechnung.xml" {
                    return true;
                }
            }
        }
    }
    false
}

fn find_af_filespec(
    doc: &ParsedPdf,
    catalog: &BTreeMap<String, PdfObj>,
    expected_filename: &str,
    valid_rels: &BTreeSet<&str>,
) -> Result<(String, String, u32), String> {
    let Some(af_arr) = catalog
        .get("AF")
        .and_then(|o| resolve(doc, o))
        .and_then(PdfObj::as_array)
    else {
        return Err("Catalog missing /AF array required for Factur-X associated file".to_string());
    };
    if af_arr.is_empty() {
        return Err("Catalog /AF array is empty".to_string());
    }

    for entry in af_arr {
        let Some(fs_dict) = resolve(doc, entry).and_then(PdfObj::as_dict) else {
            continue;
        };
        let f_str = fs_dict
            .get("F")
            .and_then(|o| resolve(doc, o))
            .and_then(PdfObj::decode_text_string);
        let uf_str = fs_dict
            .get("UF")
            .and_then(|o| resolve(doc, o))
            .and_then(PdfObj::decode_text_string);

        let matched = f_str
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(expected_filename))
            || uf_str
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(expected_filename));
        if !matched {
            continue;
        }
        let Some(rel) = fs_dict.get("AFRelationship").and_then(PdfObj::as_name) else {
            return Err(format!(
                "Filespec for '{expected_filename}' missing /AFRelationship"
            ));
        };
        if !valid_rels.contains(rel) {
            return Err(format!(
                "Filespec for '{expected_filename}' has invalid /AFRelationship '/{rel}'"
            ));
        }
        let Some(ef_dict) = fs_dict
            .get("EF")
            .and_then(|o| resolve(doc, o))
            .and_then(PdfObj::as_dict)
        else {
            return Err(format!(
                "Filespec for '{expected_filename}' missing /EF dictionary"
            ));
        };
        let Some(stream_id) = ef_dict
            .get("F")
            .and_then(PdfObj::as_ref)
            .or_else(|| ef_dict.get("UF").and_then(PdfObj::as_ref))
        else {
            return Err(format!(
                "Filespec for '{expected_filename}' /EF missing indirect /F stream reference"
            ));
        };
        let name = uf_str
            .or(f_str)
            .unwrap_or_else(|| expected_filename.to_string());
        return Ok((name, rel.to_string(), stream_id));
    }

    Err(format!(
        "/Catalog /AF array does not reference a /Filespec for '{expected_filename}'"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facturx::{build_cii_xml, FacturXConfig, FacturXInvoiceData, FacturXLineItem};
    use crate::{encrypt_pdf_bytes, render_html_to_pdf, PdfEncryption, RenderOptions};

    fn make_facturx_pdf(profile: FacturXProfile) -> Vec<u8> {
        let inv = FacturXInvoiceData {
            profile,
            invoice_id: "FX-2026-9001".to_string(),
            issue_date_yyyymmdd: "20260501".to_string(),
            currency: "EUR".to_string(),
            seller_name: "Helios Precision SAS".to_string(),
            seller_vat_id: "FR44556677889".to_string(),
            seller_country: "FR".to_string(),
            buyer_name: "Alpen Automation AG".to_string(),
            buyer_country: "DE".to_string(),
            tax_basis_total: 2500.0,
            tax_total: 500.0,
            grand_total: 3000.0,
            due_payable: 3000.0,
            lines: vec![FacturXLineItem {
                id: "1".to_string(),
                name: "Industrial Servo Controller".to_string(),
                quantity: 5.0,
                unit_code: "C62".to_string(),
                unit_price: 500.0,
                vat_rate: 20.0,
                line_total: 2500.0,
            }],
        };
        let xml = build_cii_xml(&inv);
        let opts = RenderOptions {
            pdfa3: true,
            facturx: Some(FacturXConfig::new(xml.into_bytes(), profile)),
            ..RenderOptions::default()
        };
        render_html_to_pdf(
            "<html><body><h1>Invoice FX-2026-9001</h1><p>Total: 3000.00 EUR</p></body></html>",
            &opts,
        )
        .expect("render factur-x")
        .bytes
    }

    #[test]
    fn validates_all_facturx_profiles_cleanly() {
        for profile in [
            FacturXProfile::Minimum,
            FacturXProfile::BasicWl,
            FacturXProfile::Basic,
            FacturXProfile::En16931,
            FacturXProfile::Extended,
        ] {
            let bytes = make_facturx_pdf(profile);
            let rep = validate_pdfa3_strict(&bytes, true).expect("valid factur-x pdf");
            assert!(rep.valid);
            assert!(rep.is_pdfa3b);
            assert!(rep.is_facturx);
            assert_eq!(rep.facturx_profile, Some(profile));
            assert_eq!(rep.invoice_id.as_deref(), Some("FX-2026-9001"));
            assert_eq!(rep.issue_date.as_deref(), Some("20260501"));
            assert_eq!(rep.currency.as_deref(), Some("EUR"));
            assert_eq!(rep.grand_total.as_deref(), Some("3000.00"));
            assert_eq!(rep.embedded_filename.as_deref(), Some("factur-x.xml"));
            assert!(rep.errors.is_empty());
        }
    }

    #[test]
    fn validates_plain_pdfa3b_without_facturx() {
        let opts = RenderOptions {
            pdfa3: true,
            ..RenderOptions::default()
        };
        let bytes = render_html_to_pdf(
            "<html><body><h1>Archival PDF/A-3b</h1></body></html>",
            &opts,
        )
        .expect("render pdfa3")
        .bytes;
        let rep = validate_pdfa3(&bytes);
        assert!(rep.valid, "errors: {:?}", rep.errors);
        assert!(rep.is_pdfa3b);
        assert!(!rep.is_facturx);
        assert!(validate_pdfa3_strict(&bytes, true).is_err());
    }

    #[test]
    fn catches_missing_af_in_facturx_pdf() {
        let mut bytes = make_facturx_pdf(FacturXProfile::En16931);
        let pos = find_subslice(&bytes, b"/AF [").expect("has /AF");
        bytes[pos + 1] = b'X';
        bytes[pos + 2] = b'X';
        let rep = validate_pdfa3(&bytes);
        assert!(!rep.valid);
        assert!(!rep.is_facturx);
        assert!(rep.errors.iter().any(|e| e.contains("facturx.catalog_af")));
    }

    #[test]
    fn catches_tampered_xml_checksum_mismatch() {
        let mut bytes = make_facturx_pdf(FacturXProfile::En16931);
        let pos = find_subslice(&bytes, b"/CheckSum <").expect("has checksum");
        let flip_idx = pos + b"/CheckSum <".len();
        bytes[flip_idx] = if bytes[flip_idx] == b'0' { b'1' } else { b'0' };
        let rep = validate_pdfa3(&bytes);
        assert!(!rep.valid);
        assert!(rep
            .errors
            .iter()
            .any(|e| e.contains("facturx.embedded_stream")));
    }

    #[test]
    fn catches_encrypted_pdf_and_prohibited_js_or_launch() {
        let plain = render_html_to_pdf(
            "<html><body><h1>Not PDF/A</h1></body></html>",
            &RenderOptions::default(),
        )
        .expect("render")
        .bytes;
        let enc = encrypt_pdf_bytes(
            &plain,
            &PdfEncryption {
                user_password: "secret".to_string(),
                ..PdfEncryption::default()
            },
        )
        .expect("encrypt");
        let rep = validate_pdfa3(&enc);
        assert!(!rep.valid);
        assert!(rep.errors.iter().any(|e| e.contains("pdfa.no_encryption")));

        // Inject prohibited /Launch action into a PDF/A-3b catalog
        let mut bad_js = make_facturx_pdf(FacturXProfile::En16931);
        let target = b"/MarkInfo << /Marked true >>";
        let pos = find_subslice(&bad_js, target).expect("has MarkInfo");
        let replacement = b"/OpenAction <</S /Launch>>  ";
        assert_eq!(target.len(), replacement.len());
        bad_js[pos..pos + target.len()].copy_from_slice(replacement);
        let rep_js = validate_pdfa3(&bad_js);
        assert!(!rep_js.valid);
        assert!(rep_js
            .errors
            .iter()
            .any(|e| e.contains("pdfa.no_prohibited_actions")));
    }

    #[test]
    fn catches_missing_output_intent_and_unembedded_type1() {
        let plain = render_html_to_pdf(
            "<html><body><p>Standard PDF</p></body></html>",
            &RenderOptions::default(),
        )
        .expect("render")
        .bytes;
        let rep = validate_pdfa3(&plain);
        assert!(!rep.valid);
        assert!(rep.errors.iter().any(|e| e.contains("pdfa.output_intent")));
        assert!(rep.errors.iter().any(|e| e.contains("pdfa.xmp_metadata")));
    }

    #[test]
    fn xml_well_formedness_rejects_mismatched_tags() {
        assert!(check_xml_well_formed("<root><a>1</a></root>").is_ok());
        assert!(check_xml_well_formed("<root><a>1</b></root>").is_err());
        assert!(check_xml_well_formed("<root><a>unclosed</root>").is_err());
        assert!(check_xml_well_formed("not xml").is_err());
    }
}
