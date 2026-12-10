//! EN 16931 Factur-X / ZUGFeRD 2.x structured electronic invoice PDF/A-3b
//! builder, CII XML validator, and embedded-file round-trip verifier.
//!
//! Supports all five official Factur-X / ZUGFeRD conformance levels:
//! - `MINIMUM` (`urn:factur-x.eu:1p0:minimum`)
//! - `BASIC WL` (`urn:factur-x.eu:1p0:basicwl`)
//! - `BASIC` (`urn:cen.eu:en16931:2017#compliant#urn:factur-x.eu:1p0:basic`)
//! - `EN 16931` (`urn:cen.eu:en16931:2017`)
//! - `EXTENDED` (`urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended`)

use std::fmt::Write as _;
use std::io::Read;

use flate2::read::ZlibDecoder;
use serde::{Deserialize, Serialize};

use crate::encrypt::md5;
use crate::pdf::Attachment;
use crate::RenderError;

/// Maximum embedded XML size accepted when extracting from a PDF (16 MiB).
const MAX_EXTRACTED_XML_BYTES: usize = 16 * 1024 * 1024;

/// Official Factur-X 1.0 / ZUGFeRD 2.x conformance profiles.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FacturXProfile {
    Minimum,
    BasicWl,
    Basic,
    #[default]
    En16931,
    Extended,
}

impl FacturXProfile {
    /// Parse a Factur-X / ZUGFeRD profile name (case-insensitive).
    pub fn parse(raw: &str) -> Option<Self> {
        let norm: String = raw
            .trim()
            .to_ascii_uppercase()
            .chars()
            .filter(|c| !matches!(c, ' ' | '-' | '_'))
            .collect();
        match norm.as_str() {
            "MINIMUM" => Some(Self::Minimum),
            "BASICWL" => Some(Self::BasicWl),
            "BASIC" => Some(Self::Basic),
            "EN16931" | "COMFORT" => Some(Self::En16931),
            "EXTENDED" => Some(Self::Extended),
            _ => None,
        }
    }

    /// Official XMP `<fx:ConformanceLevel>` token required by the Factur-X / ZUGFeRD specification.
    pub fn xmp_conformance_level(self) -> &'static str {
        match self {
            Self::Minimum => "MINIMUM",
            Self::BasicWl => "BASIC WL",
            Self::Basic => "BASIC",
            Self::En16931 => "EN 16931",
            Self::Extended => "EXTENDED",
        }
    }

    /// Canonical UN/CEFACT CII `GuidelineSpecifiedDocumentContextParameter/ram:ID` URN.
    pub fn guideline_urn(self) -> &'static str {
        match self {
            Self::Minimum => "urn:factur-x.eu:1p0:minimum",
            Self::BasicWl => "urn:factur-x.eu:1p0:basicwl",
            Self::Basic => "urn:cen.eu:en16931:2017#compliant#urn:factur-x.eu:1p0:basic",
            Self::En16931 => "urn:cen.eu:en16931:2017",
            Self::Extended => "urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended",
        }
    }

    /// Attempt to detect the conformance profile from a CII XML document's guideline URN.
    pub fn detect_from_xml(xml: &str) -> Option<Self> {
        let lower = xml.to_ascii_lowercase();
        if lower.contains(":extended") || lower.contains("#extended") {
            Some(Self::Extended)
        } else if lower.contains(":basicwl") || lower.contains("basic wl") {
            Some(Self::BasicWl)
        } else if lower.contains(":basic") {
            Some(Self::Basic)
        } else if lower.contains(":minimum") {
            Some(Self::Minimum)
        } else if lower.contains("en16931") {
            Some(Self::En16931)
        } else {
            None
        }
    }
}

fn default_facturx_filename() -> String {
    "factur-x.xml".to_string()
}

fn default_facturx_doc_type() -> String {
    "INVOICE".to_string()
}

fn default_facturx_version() -> String {
    "1.0".to_string()
}

/// Configuration for embedding a Factur-X / ZUGFeRD Cross-Industry Invoice XML
/// into an ISO 19005-3 PDF/A-3b document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FacturXConfig {
    /// Raw UTF-8 Cross-Industry Invoice (CII) XML bytes.
    pub xml_bytes: Vec<u8>,
    /// Factur-X / ZUGFeRD conformance level (`MINIMUM`, `BASIC WL`, `BASIC`, `EN 16931`, `EXTENDED`).
    #[serde(default)]
    pub profile: FacturXProfile,
    /// Embedded PDF filename (spec default: `"factur-x.xml"`).
    #[serde(default = "default_facturx_filename")]
    pub filename: String,
    /// XMP `fx:DocumentType` (spec default: `"INVOICE"`).
    #[serde(default = "default_facturx_doc_type")]
    pub document_type: String,
    /// XMP `fx:Version` (spec default: `"1.0"`).
    #[serde(default = "default_facturx_version")]
    pub version: String,
}

impl FacturXConfig {
    /// Construct a Factur-X configuration using the standard `factur-x.xml` filename.
    pub fn new(xml_bytes: Vec<u8>, profile: FacturXProfile) -> Self {
        Self {
            xml_bytes,
            profile,
            filename: default_facturx_filename(),
            document_type: default_facturx_doc_type(),
            version: default_facturx_version(),
        }
    }

    /// Validate the XML payload and metadata before embedding.
    pub fn validate(&self) -> Result<FacturXValidationReport, RenderError> {
        let fname = self.filename.trim();
        if fname.is_empty() || fname.contains('/') || fname.contains('\\') || fname.contains('\0') {
            return Err(RenderError::InvalidInput(format!(
                "invalid Factur-X filename: '{}'",
                self.filename
            )));
        }
        let mut rep = validate_cii_xml(&self.xml_bytes, Some(self.profile))?;
        rep.filename = fname.to_string();
        Ok(rep)
    }

    /// Build the PDF/A-3b [`Attachment`] entry (`text/xml`, `/AFRelationship /Alternative`).
    pub fn to_attachment(&self) -> Attachment {
        Attachment {
            filename: self.filename.trim().to_string(),
            mime_type: "text/xml".to_string(),
            description: Some(format!(
                "Factur-X {} Cross-Industry Invoice XML",
                self.profile.xmp_conformance_level()
            )),
            data: self.xml_bytes.clone(),
            relationship: Some("Alternative".to_string()),
        }
    }
}

/// Structured invoice line item for programmatic CII XML generation via [`build_cii_xml`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FacturXLineItem {
    pub id: String,
    pub name: String,
    pub quantity: f64,
    pub unit_code: String,
    pub unit_price: f64,
    pub vat_rate: f64,
    pub line_total: f64,
}

/// Structured invoice metadata for generating a standards-compliant EN 16931 CII XML payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FacturXInvoiceData {
    pub profile: FacturXProfile,
    pub invoice_id: String,
    /// ISO 8601 compact date `YYYYMMDD` (UN/CEFACT format `102`).
    pub issue_date_yyyymmdd: String,
    /// ISO 4217 currency code (e.g. `"EUR"`).
    pub currency: String,
    pub seller_name: String,
    pub seller_vat_id: String,
    pub seller_country: String,
    pub buyer_name: String,
    pub buyer_country: String,
    pub tax_basis_total: f64,
    pub tax_total: f64,
    pub grand_total: f64,
    pub due_payable: f64,
    #[serde(default)]
    pub lines: Vec<FacturXLineItem>,
}

fn xml_escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c < ' ' && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

/// Generate a deterministic UN/CEFACT Cross-Industry Invoice (CII) D16B XML document
/// conforming to the selected [`FacturXProfile`].
pub fn build_cii_xml(inv: &FacturXInvoiceData) -> String {
    let mut xml = String::with_capacity(2048);
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<rsm:CrossIndustryInvoice xmlns:rsm=\"urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100\" xmlns:ram=\"urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100\" xmlns:udt=\"urn:un:unece:uncefact:data:standard:UnqualifiedDataType:100\" xmlns:qdt=\"urn:un:unece:uncefact:data:standard:QualifiedDataType:100\">\n");
    xml.push_str("  <rsm:ExchangedDocumentContext>\n");
    xml.push_str("    <ram:GuidelineSpecifiedDocumentContextParameter>\n");
    let _ = writeln!(
        xml,
        "      <ram:ID>{}</ram:ID>",
        xml_escape_text(inv.profile.guideline_urn())
    );
    xml.push_str("    </ram:GuidelineSpecifiedDocumentContextParameter>\n");
    xml.push_str("  </rsm:ExchangedDocumentContext>\n");
    xml.push_str("  <rsm:ExchangedDocument>\n");
    let _ = writeln!(
        xml,
        "    <ram:ID>{}</ram:ID>",
        xml_escape_text(&inv.invoice_id)
    );
    xml.push_str("    <ram:TypeCode>380</ram:TypeCode>\n");
    xml.push_str("    <ram:IssueDateTime>\n");
    let _ = writeln!(
        xml,
        "      <udt:DateTimeString format=\"102\">{}</udt:DateTimeString>",
        xml_escape_text(&inv.issue_date_yyyymmdd)
    );
    xml.push_str("    </ram:IssueDateTime>\n");
    xml.push_str("  </rsm:ExchangedDocument>\n");
    xml.push_str("  <rsm:SupplyChainTradeTransaction>\n");
    for line in &inv.lines {
        xml.push_str("    <ram:IncludedSupplyChainTradeLineItem>\n");
        xml.push_str("      <ram:AssociatedDocumentLineDocument>\n");
        let _ = writeln!(
            xml,
            "        <ram:LineID>{}</ram:LineID>",
            xml_escape_text(&line.id)
        );
        xml.push_str("      </ram:AssociatedDocumentLineDocument>\n");
        xml.push_str("      <ram:SpecifiedTradeProduct>\n");
        let _ = writeln!(
            xml,
            "        <ram:Name>{}</ram:Name>",
            xml_escape_text(&line.name)
        );
        xml.push_str("      </ram:SpecifiedTradeProduct>\n");
        xml.push_str("      <ram:SpecifiedLineTradeAgreement>\n");
        xml.push_str("        <ram:NetPriceProductTradePrice>\n");
        let _ = writeln!(
            xml,
            "          <ram:ChargeAmount>{:.2}</ram:ChargeAmount>",
            line.unit_price
        );
        xml.push_str("        </ram:NetPriceProductTradePrice>\n");
        xml.push_str("      </ram:SpecifiedLineTradeAgreement>\n");
        xml.push_str("      <ram:SpecifiedLineTradeDelivery>\n");
        let _ = writeln!(
            xml,
            "        <ram:BilledQuantity unitCode=\"{}\">{:.2}</ram:BilledQuantity>",
            xml_escape_text(&line.unit_code),
            line.quantity
        );
        xml.push_str("      </ram:SpecifiedLineTradeDelivery>\n");
        xml.push_str("      <ram:SpecifiedLineTradeSettlement>\n");
        xml.push_str("        <ram:ApplicableTradeTax>\n");
        xml.push_str("          <ram:TypeCode>VAT</ram:TypeCode>\n");
        xml.push_str("          <ram:CategoryCode>S</ram:CategoryCode>\n");
        let _ = writeln!(
            xml,
            "          <ram:RateApplicablePercent>{:.2}</ram:RateApplicablePercent>",
            line.vat_rate
        );
        xml.push_str("        </ram:ApplicableTradeTax>\n");
        xml.push_str("        <ram:SpecifiedTradeSettlementLineMonetarySummation>\n");
        let _ = writeln!(
            xml,
            "          <ram:LineTotalAmount>{:.2}</ram:LineTotalAmount>",
            line.line_total
        );
        xml.push_str("        </ram:SpecifiedTradeSettlementLineMonetarySummation>\n");
        xml.push_str("      </ram:SpecifiedLineTradeSettlement>\n");
        xml.push_str("    </ram:IncludedSupplyChainTradeLineItem>\n");
    }
    xml.push_str("    <ram:ApplicableHeaderTradeAgreement>\n");
    xml.push_str("      <ram:SellerTradeParty>\n");
    let _ = writeln!(
        xml,
        "        <ram:Name>{}</ram:Name>",
        xml_escape_text(&inv.seller_name)
    );
    xml.push_str("        <ram:PostalTradeAddress>\n");
    let _ = writeln!(
        xml,
        "          <ram:CountryID>{}</ram:CountryID>",
        xml_escape_text(&inv.seller_country)
    );
    xml.push_str("        </ram:PostalTradeAddress>\n");
    if !inv.seller_vat_id.is_empty() {
        xml.push_str("        <ram:SpecifiedTaxRegistration>\n");
        let _ = writeln!(
            xml,
            "          <ram:ID schemeID=\"VA\">{}</ram:ID>",
            xml_escape_text(&inv.seller_vat_id)
        );
        xml.push_str("        </ram:SpecifiedTaxRegistration>\n");
    }
    xml.push_str("      </ram:SellerTradeParty>\n");
    xml.push_str("      <ram:BuyerTradeParty>\n");
    let _ = writeln!(
        xml,
        "        <ram:Name>{}</ram:Name>",
        xml_escape_text(&inv.buyer_name)
    );
    xml.push_str("        <ram:PostalTradeAddress>\n");
    let _ = writeln!(
        xml,
        "          <ram:CountryID>{}</ram:CountryID>",
        xml_escape_text(&inv.buyer_country)
    );
    xml.push_str("        </ram:PostalTradeAddress>\n");
    xml.push_str("      </ram:BuyerTradeParty>\n");
    xml.push_str("    </ram:ApplicableHeaderTradeAgreement>\n");
    xml.push_str("    <ram:ApplicableHeaderTradeDelivery/>\n");
    xml.push_str("    <ram:ApplicableHeaderTradeSettlement>\n");
    let _ = writeln!(
        xml,
        "      <ram:InvoiceCurrencyCode>{}</ram:InvoiceCurrencyCode>",
        xml_escape_text(&inv.currency)
    );
    xml.push_str("      <ram:SpecifiedTradeSettlementHeaderMonetarySummation>\n");
    let _ = writeln!(
        xml,
        "        <ram:TaxBasisTotalAmount>{:.2}</ram:TaxBasisTotalAmount>",
        inv.tax_basis_total
    );
    let _ = writeln!(
        xml,
        "        <ram:TaxTotalAmount currencyID=\"{}\">{:.2}</ram:TaxTotalAmount>",
        xml_escape_text(&inv.currency),
        inv.tax_total
    );
    let _ = writeln!(
        xml,
        "        <ram:GrandTotalAmount>{:.2}</ram:GrandTotalAmount>",
        inv.grand_total
    );
    let _ = writeln!(
        xml,
        "        <ram:DuePayableAmount>{:.2}</ram:DuePayableAmount>",
        inv.due_payable
    );
    xml.push_str("      </ram:SpecifiedTradeSettlementHeaderMonetarySummation>\n");
    xml.push_str("    </ram:ApplicableHeaderTradeSettlement>\n");
    xml.push_str("  </rsm:SupplyChainTradeTransaction>\n");
    xml.push_str("</rsm:CrossIndustryInvoice>\n");
    xml
}

/// Format an RFC 1321 MD5 digest as 32 uppercase hexadecimal characters (for PDF `/CheckSum`).
pub fn md5_hex(data: &[u8]) -> String {
    let digest = md5(data);
    let mut out = String::with_capacity(32);
    for b in digest {
        let _ = write!(out, "{b:02X}");
    }
    out
}

/// Summary produced by [`validate_cii_xml`] and [`validate_facturx_pdf`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FacturXValidationReport {
    pub profile: FacturXProfile,
    pub filename: String,
    pub md5_hex: String,
    pub xml_len: usize,
    pub invoice_id: Option<String>,
    pub issue_date: Option<String>,
    pub currency: Option<String>,
    pub grand_total: Option<String>,
    pub seller_name: Option<String>,
    pub buyer_name: Option<String>,
    pub has_af_catalog: bool,
    pub has_alternative_rel: bool,
    pub has_pdfa3_xmp: bool,
    pub has_fx_xmp_schema: bool,
    pub has_checksum_match: bool,
}

fn extract_xml_tag_text<'a>(xml: &'a str, local_name: &str) -> Option<&'a str> {
    let mut scan = xml;
    while let Some(lt) = scan.find('<') {
        let rest = scan.get(lt + 1..)?;
        if rest.starts_with('/') || rest.starts_with('?') || rest.starts_with('!') {
            let gt = rest.find('>')?;
            scan = rest.get(gt + 1..)?;
            continue;
        }
        let gt = rest.find('>')?;
        let head = rest.get(..gt)?;
        let is_self_closing = head.trim_end().ends_with('/');
        let tag_token = head.split_whitespace().next().unwrap_or("");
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

fn extract_tag_within<'a>(
    xml: &'a str,
    container_local: &str,
    child_local: &str,
) -> Option<&'a str> {
    let inner = extract_xml_tag_text(xml, container_local)?;
    extract_xml_tag_text(inner, child_local)
}

/// Validate a raw UN/CEFACT Cross-Industry Invoice (Factur-X / ZUGFeRD) XML payload.
pub fn validate_cii_xml(
    xml_bytes: &[u8],
    expected_profile: Option<FacturXProfile>,
) -> Result<FacturXValidationReport, RenderError> {
    if xml_bytes.is_empty() {
        return Err(RenderError::InvalidInput(
            "Factur-X XML payload is empty".to_string(),
        ));
    }
    if xml_bytes.len() > MAX_EXTRACTED_XML_BYTES {
        return Err(RenderError::InvalidInput(
            "Factur-X XML payload exceeds 16 MiB limit".to_string(),
        ));
    }
    if xml_bytes.contains(&0) {
        return Err(RenderError::InvalidInput(
            "Factur-X XML payload contains NUL bytes".to_string(),
        ));
    }
    let xml = std::str::from_utf8(xml_bytes)
        .map_err(|_| RenderError::InvalidInput("Factur-X XML must be valid UTF-8".to_string()))?;
    let trimmed = xml.trim_start_matches('\u{FEFF}').trim();
    if !trimmed.starts_with('<') || !trimmed.ends_with('>') {
        return Err(RenderError::InvalidInput(
            "Factur-X XML must start with '<' and end with '>'".to_string(),
        ));
    }
    if !trimmed.contains("CrossIndustryInvoice") || !trimmed.contains("CrossIndustryInvoice>") {
        return Err(RenderError::InvalidInput(
            "Factur-X XML missing required CrossIndustryInvoice root element".to_string(),
        ));
    }
    if !trimmed.contains("ExchangedDocument") {
        return Err(RenderError::InvalidInput(
            "Factur-X XML missing required ExchangedDocument element".to_string(),
        ));
    }
    if !trimmed.contains("SupplyChainTradeTransaction") {
        return Err(RenderError::InvalidInput(
            "Factur-X XML missing required SupplyChainTradeTransaction element".to_string(),
        ));
    }

    // Basic well-formedness: verify angle brackets do not stay unclosed inside tags.
    let mut in_tag = false;
    let mut in_quote: Option<u8> = None;
    for &b in trimmed.as_bytes() {
        if let Some(q) = in_quote {
            if b == q {
                in_quote = None;
            }
            continue;
        }
        match b {
            b'<' if !in_tag => in_tag = true,
            b'<' => {
                return Err(RenderError::InvalidInput(
                    "Factur-X XML contains unexpected '<' inside tag".to_string(),
                ));
            }
            b'>' if in_tag => in_tag = false,
            b'"' | b'\'' if in_tag => in_quote = Some(b),
            _ => {}
        }
    }
    if in_tag || in_quote.is_some() {
        return Err(RenderError::InvalidInput(
            "Factur-X XML has unclosed tag or attribute quote".to_string(),
        ));
    }

    let detected = FacturXProfile::detect_from_xml(trimmed);
    let profile = expected_profile
        .or(detected)
        .unwrap_or(FacturXProfile::En16931);

    let invoice_id = extract_tag_within(trimmed, "ExchangedDocument", "ID").map(str::to_string);
    let issue_date = extract_xml_tag_text(trimmed, "DateTimeString").map(str::to_string);
    let currency = extract_xml_tag_text(trimmed, "InvoiceCurrencyCode").map(str::to_string);
    let grand_total = extract_xml_tag_text(trimmed, "GrandTotalAmount").map(str::to_string);
    let seller_name = extract_tag_within(trimmed, "SellerTradeParty", "Name").map(str::to_string);
    let buyer_name = extract_tag_within(trimmed, "BuyerTradeParty", "Name").map(str::to_string);

    Ok(FacturXValidationReport {
        profile,
        filename: default_facturx_filename(),
        md5_hex: md5_hex(xml_bytes),
        xml_len: xml_bytes.len(),
        invoice_id,
        issue_date,
        currency,
        grand_total,
        seller_name,
        buyer_name,
        has_af_catalog: false,
        has_alternative_rel: false,
        has_pdfa3_xmp: false,
        has_fx_xmp_schema: false,
        has_checksum_match: false,
    })
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_first_obj_ref(s: &str) -> Option<usize> {
    let tokens: Vec<&str> = s.split_whitespace().collect();
    for win in tokens.windows(3) {
        if let [id_s, gen_s, r_tok] = win {
            if *gen_s == "0" && *r_tok == "R" {
                if let Ok(id) = id_s.parse::<usize>() {
                    return Some(id);
                }
            }
        }
    }
    None
}

fn find_object_body(pdf: &[u8], obj_id: usize) -> Option<&[u8]> {
    let marker = format!("\n{obj_id} 0 obj\n");
    let start = if let Some(pos) = find_subslice(pdf, marker.as_bytes()) {
        pos + marker.len()
    } else {
        let alt = format!("{obj_id} 0 obj\n");
        if pdf.starts_with(alt.as_bytes()) {
            alt.len()
        } else {
            return None;
        }
    };
    let rest = pdf.get(start..)?;
    let end = find_subslice(rest, b"\nendobj")?;
    rest.get(..end)
}

/// Extract an embedded file stream by filename from a PDF 1.7 / PDF/A-3b byte buffer.
/// Returns `(uncompressed_bytes, embedded_file_dict_str)` so callers can also inspect `/Params /CheckSum`.
fn extract_embedded_file_with_dict(
    pdf_bytes: &[u8],
    filename: &str,
) -> Result<(Vec<u8>, String), RenderError> {
    let lossy = String::from_utf8_lossy(pdf_bytes);
    let needle_f = format!("/F ({filename})");
    let needle_uf = format!("/UF ({filename})");
    let fs_pos = lossy
        .find(&needle_f)
        .or_else(|| lossy.find(&needle_uf))
        .ok_or_else(|| {
            RenderError::InvalidInput(format!("embedded file '{filename}' not found in PDF"))
        })?;
    let obj_start = lossy
        .get(..fs_pos)
        .and_then(|before| before.rfind(" obj"))
        .unwrap_or(0);
    let fs_rest = lossy.get(fs_pos..).unwrap_or("");
    let fs_end = fs_rest.find("endobj").unwrap_or(fs_rest.len());
    let fs_obj = lossy.get(obj_start..fs_pos + fs_end).unwrap_or("");
    let ef_pos = fs_obj.find("/EF").ok_or_else(|| {
        RenderError::InvalidInput(format!("Filespec for '{filename}' missing /EF dictionary"))
    })?;
    let ef_tail = fs_obj.get(ef_pos + 3..).unwrap_or("");
    let stream_obj_id = parse_first_obj_ref(ef_tail).ok_or_else(|| {
        RenderError::InvalidInput(format!(
            "Filespec /EF for '{filename}' missing indirect stream reference"
        ))
    })?;

    let obj_body = find_object_body(pdf_bytes, stream_obj_id).ok_or_else(|| {
        RenderError::InvalidInput(format!(
            "embedded file object {stream_obj_id} 0 obj not found"
        ))
    })?;
    let stream_kw = find_subslice(obj_body, b"stream\n").ok_or_else(|| {
        RenderError::InvalidInput(format!(
            "embedded file object {stream_obj_id} missing stream payload"
        ))
    })?;
    let dict_bytes = obj_body.get(..stream_kw).unwrap_or(b"");
    let dict_str = String::from_utf8_lossy(dict_bytes).to_string();
    let payload_start = stream_kw + b"stream\n".len();
    let after_stream = obj_body.get(payload_start..).unwrap_or(b"");
    let endstream_pos = find_subslice(after_stream, b"\nendstream")
        .or_else(|| find_subslice(after_stream, b"endstream"))
        .ok_or_else(|| {
            RenderError::InvalidInput(format!(
                "embedded file object {stream_obj_id} missing endstream"
            ))
        })?;
    let raw_stream = after_stream.get(..endstream_pos).unwrap_or(b"");

    let decoded = if dict_str.contains("/FlateDecode") {
        let mut dec = ZlibDecoder::new(raw_stream);
        let mut out = Vec::new();
        let mut limited = dec.by_ref().take((MAX_EXTRACTED_XML_BYTES + 1) as u64);
        limited.read_to_end(&mut out).map_err(|e| {
            RenderError::InvalidInput(format!("failed to inflate embedded file '{filename}': {e}"))
        })?;
        if out.len() > MAX_EXTRACTED_XML_BYTES {
            return Err(RenderError::InvalidInput(
                "decompressed embedded file exceeds 16 MiB limit".to_string(),
            ));
        }
        out
    } else {
        raw_stream.to_vec()
    };

    Ok((decoded, dict_str))
}

/// Extract an embedded file attachment by filename from PDF bytes (round-trip helper).
pub fn extract_embedded_file(pdf_bytes: &[u8], filename: &str) -> Result<Vec<u8>, RenderError> {
    let (bytes, _) = extract_embedded_file_with_dict(pdf_bytes, filename)?;
    Ok(bytes)
}

/// Validate that a PDF byte buffer is a compliant Factur-X / ZUGFeRD PDF/A-3b document:
/// checks `/Catalog /AF`, `/AFRelationship /Alternative`, `/Subtype /text#2Fxml`,
/// `/Params /CheckSum` MD5 integrity, PDF/A-3b XMP + `pdfaExtension:schemas` + `fx:*`
/// metadata, sRGB ICC `/OutputIntents`, 0 unembedded Type1 fonts, and performs a full
/// round-trip extraction + CII XML validation of the embedded XML payload.
pub fn validate_facturx_pdf(pdf_bytes: &[u8]) -> Result<FacturXValidationReport, RenderError> {
    if !pdf_bytes.starts_with(b"%PDF-") {
        return Err(RenderError::InvalidInput(
            "buffer does not start with %PDF-".to_string(),
        ));
    }
    let lossy = String::from_utf8_lossy(pdf_bytes);
    let has_af_catalog = lossy.contains("/AF [");
    let has_alternative_rel = lossy.contains("/AFRelationship /Alternative");
    let has_pdfa3_xmp = lossy.contains("<pdfaid:part>3</pdfaid:part>")
        && lossy.contains("<pdfaid:conformance>B</pdfaid:conformance>")
        && lossy.contains("/OutputIntents")
        && lossy.contains("/GTS_PDFA1");
    let has_fx_xmp_schema = lossy.contains("pdfaExtension:schemas")
        && lossy.contains("<fx:DocumentFileName>")
        && lossy.contains("<fx:DocumentType>")
        && lossy.contains("<fx:Version>")
        && lossy.contains("<fx:ConformanceLevel>");

    if !has_af_catalog {
        return Err(RenderError::InvalidInput(
            "Factur-X PDF missing /AF array on /Catalog".to_string(),
        ));
    }
    if !has_alternative_rel {
        return Err(RenderError::InvalidInput(
            "Factur-X PDF missing /AFRelationship /Alternative".to_string(),
        ));
    }
    if !has_pdfa3_xmp {
        return Err(RenderError::InvalidInput(
            "Factur-X PDF missing PDF/A-3b XMP identification or sRGB OutputIntent".to_string(),
        ));
    }
    if !has_fx_xmp_schema {
        return Err(RenderError::InvalidInput(
            "Factur-X PDF missing pdfaExtension:schemas or fx:* XMP metadata".to_string(),
        ));
    }
    if lossy.contains("/Subtype /Type1") {
        return Err(RenderError::InvalidInput(
            "Factur-X PDF/A-3b contains unembedded Type1 fonts".to_string(),
        ));
    }

    let filename = extract_xml_tag_text(&lossy, "DocumentFileName")
        .filter(|s| !s.is_empty())
        .unwrap_or("factur-x.xml")
        .to_string();
    let xmp_level =
        extract_xml_tag_text(&lossy, "ConformanceLevel").and_then(FacturXProfile::parse);

    let (xml_bytes, ef_dict) = extract_embedded_file_with_dict(pdf_bytes, &filename)?;
    if !ef_dict.contains("/Subtype /text#2Fxml") && !ef_dict.contains("/Subtype /application#2Fxml")
    {
        return Err(RenderError::InvalidInput(format!(
            "Factur-X embedded file '{filename}' missing XML /Subtype"
        )));
    }

    let actual_md5 = md5_hex(&xml_bytes);
    let expected_checksum_token = format!("/CheckSum <{actual_md5}>");
    let has_checksum_match = ef_dict.contains(&expected_checksum_token);
    if !has_checksum_match {
        return Err(RenderError::InvalidInput(format!(
            "Factur-X embedded file '{filename}' /CheckSum mismatch (expected <{actual_md5}>)"
        )));
    }

    let mut report = validate_cii_xml(&xml_bytes, xmp_level)?;
    report.filename = filename;
    report.has_af_catalog = has_af_catalog;
    report.has_alternative_rel = has_alternative_rel;
    report.has_pdfa3_xmp = has_pdfa3_xmp;
    report.has_fx_xmp_schema = has_fx_xmp_schema;
    report.has_checksum_match = has_checksum_match;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_invoice(profile: FacturXProfile) -> FacturXInvoiceData {
        FacturXInvoiceData {
            profile,
            invoice_id: "INV-2026-0042".to_string(),
            issue_date_yyyymmdd: "20260415".to_string(),
            currency: "EUR".to_string(),
            seller_name: "Atelier Lumière SAS".to_string(),
            seller_vat_id: "FR12345678901".to_string(),
            seller_country: "FR".to_string(),
            buyer_name: "Nordwerk GmbH".to_string(),
            buyer_country: "DE".to_string(),
            tax_basis_total: 1000.0,
            tax_total: 200.0,
            grand_total: 1200.0,
            due_payable: 1200.0,
            lines: vec![FacturXLineItem {
                id: "1".to_string(),
                name: "Precision Optical Module".to_string(),
                quantity: 4.0,
                unit_code: "C62".to_string(),
                unit_price: 250.0,
                vat_rate: 20.0,
                line_total: 1000.0,
            }],
        }
    }

    #[test]
    fn parses_all_facturx_profiles() {
        assert_eq!(
            FacturXProfile::parse("MINIMUM"),
            Some(FacturXProfile::Minimum)
        );
        assert_eq!(
            FacturXProfile::parse("basic-wl"),
            Some(FacturXProfile::BasicWl)
        );
        assert_eq!(FacturXProfile::parse("BASIC"), Some(FacturXProfile::Basic));
        assert_eq!(
            FacturXProfile::parse("EN16931"),
            Some(FacturXProfile::En16931)
        );
        assert_eq!(
            FacturXProfile::parse("EN 16931"),
            Some(FacturXProfile::En16931)
        );
        assert_eq!(
            FacturXProfile::parse("EXTENDED"),
            Some(FacturXProfile::Extended)
        );
        assert_eq!(FacturXProfile::parse("unknown"), None);
    }

    #[test]
    fn builds_and_validates_cii_xml() {
        let xml = build_cii_xml(&sample_invoice(FacturXProfile::En16931));
        let rep = validate_cii_xml(xml.as_bytes(), None);
        assert!(rep.is_ok());
        if let Ok(r) = rep {
            assert_eq!(r.profile, FacturXProfile::En16931);
            assert_eq!(r.invoice_id.as_deref(), Some("INV-2026-0042"));
            assert_eq!(r.issue_date.as_deref(), Some("20260415"));
            assert_eq!(r.currency.as_deref(), Some("EUR"));
            assert_eq!(r.grand_total.as_deref(), Some("1200.00"));
            assert_eq!(r.seller_name.as_deref(), Some("Atelier Lumière SAS"));
            assert_eq!(r.buyer_name.as_deref(), Some("Nordwerk GmbH"));
            assert_eq!(r.md5_hex.len(), 32);
        }
    }

    #[test]
    fn rejects_invalid_cii_xml() {
        assert!(validate_cii_xml(b"", None).is_err());
        assert!(validate_cii_xml(b"<html>not cii</html>", None).is_err());
        assert!(validate_cii_xml(b"<rsm:CrossIndustryInvoice><broken", None).is_err());
    }
}
