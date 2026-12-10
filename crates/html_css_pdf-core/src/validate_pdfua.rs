//! Pure-Rust ISO 14289-1 (PDF/UA-1) tagged PDF structure tree builder and preflight validator.
//!
//! Provides two tightly integrated capabilities with `#![forbid(unsafe_code)]` and zero panics:
//! 1. [`build_struct_tree`]: Converts an HTML5 [`Document`] + computed [`ComputedStyle`]s into a
//!    deterministic ISO 32000-1 §14.7 / ISO 14289-1 logical structure hierarchy (`/Document` ->
//!    `/H1`..`/H6`, `/P`, `/L`/`/LI`, `/Table`/`/THead`/`/TBody`/`/TFoot`/`/TR`/`/TH`/`/TD`,
//!    `/Figure` with `/Alt`, `/Link`, `/BlockQuote`, `/Caption`, `/Code`, `/Sect`).
//! 2. [`validate_pdfua`]: Structural ISO 14289-1 preflight validator inspecting any raw PDF byte
//!    stream for:
//!    - Valid PDF header, xref, `%%EOF`, and `/Catalog`
//!    - `/Catalog /MarkInfo << /Marked true >>`
//!    - `/Catalog /Lang` non-empty BCP-47 language tag
//!    - `/Catalog /ViewerPreferences << /DisplayDocTitle true >>`
//!    - Non-empty document title (`dc:title` in XMP and/or `/Info /Title`)
//!    - XMP `/Catalog /Metadata` declaring `pdfuaid:part=1`
//!    - `/Catalog /StructTreeRoot` with reachable `/Type /StructElem` tree
//!    - Heading-level monotonicity across `/H1`..`/H6` (warns on skipped levels such as `H1 -> H4`)
//!    - `/Figure` alternative text verification (fails on any `/Figure` missing non-empty `/Alt`)
//!    - 100% embedded fonts (ISO 14289-1 §7.21.4.1)
//!    - Page `/Tabs /S` reading-order advisory

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::dom::{Document, NodeId};
use crate::merge::{flate_decompress_capped, parse_pdf_document_lenient, ParsedPdf, PdfObj};
use crate::style::{ComputedStyle, Display};
use crate::RenderError;

/// Maximum decompressed XMP stream size inspected during validation (16 MiB).
const MAX_XMP_INSPECT_BYTES: usize = 16 * 1024 * 1024;
/// Maximum structure tree traversal depth (cycle / adversarial bomb guard).
const MAX_STRUCT_DEPTH: usize = 128;
/// Maximum total structure elements visited during validation.
const MAX_STRUCT_NODES: usize = 100_000;

/// Optional ISO 32000-1 §14.8.5.7 `/O /Table` standard structure attributes for `/TH` and `/TD`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructTableAttrs {
    /// Table header scope (`"Column"`, `"Row"`, or `"Both"`), emitted on `/TH`.
    pub scope: Option<&'static str>,
    /// Column span (`> 1` emitted as `/ColSpan N`).
    pub col_span: usize,
    /// Row span (`> 1` emitted as `/RowSpan M`).
    pub row_span: usize,
}

/// Logical PDF/UA-1 structure tree node built from the HTML DOM prior to PDF emission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructElemNode {
    /// Standard ISO 32000-1 structure role (`Document`, `H1`..`H6`, `P`, `L`, `LI`, `Table`, etc.).
    pub role: String,
    /// Optional alternative text (`/Alt`), populated from `<img alt="...">`, `<svg aria-label>`,
    /// `<svg><title>`, or `<a aria-label/title>`.
    pub alt: Option<String>,
    /// Optional element-level BCP-47 language override (`/Lang`), from HTML `lang="..."`.
    pub lang: Option<String>,
    /// Optional `/O /Table` attributes (`/Scope`, `/ColSpan`, `/RowSpan`).
    pub table_attrs: Option<StructTableAttrs>,
    /// Normalized descendant text used to correlate laid-out `Item::Text` runs to leaf elements.
    pub text_content: String,
    /// Optional href target for `/Link` nodes (used to bind `/Annot /Subtype /Link` via `/OBJR`).
    pub link_href: Option<String>,
    /// Child structure elements in document order.
    pub children: Vec<StructElemNode>,
}

impl StructElemNode {
    fn new(role: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            alt: None,
            lang: None,
            table_attrs: None,
            text_content: String::new(),
            link_href: None,
            children: Vec::new(),
        }
    }
}

fn normalize_ws(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_hidden_from_a11y(doc: &Document, styles: &[ComputedStyle], id: NodeId) -> bool {
    if styles.get(id).is_some_and(|s| s.display == Display::None) {
        return true;
    }
    if doc
        .attr(id, "aria-hidden")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
    {
        return true;
    }
    if let Some(name) = doc.element_name(id) {
        if matches!(
            name,
            "head"
                | "style"
                | "script"
                | "title"
                | "meta"
                | "link"
                | "base"
                | "template"
                | "noscript"
                | "colgroup"
                | "col"
        ) {
            return true;
        }
    }
    false
}

fn is_decorative_role(doc: &Document, id: NodeId) -> bool {
    doc.attr(id, "role").is_some_and(|r| {
        let low = r.trim().to_ascii_lowercase();
        low == "presentation" || low == "none"
    })
}

fn find_svg_title(doc: &Document, svg_id: NodeId) -> Option<String> {
    for &child in doc.children(svg_id) {
        if doc.element_name(child) == Some("title") {
            let txt = normalize_ws(&doc.text_content(child));
            if !txt.is_empty() {
                return Some(txt);
            }
        }
    }
    None
}

fn extract_visible_text(
    doc: &Document,
    styles: &[ComputedStyle],
    id: NodeId,
    depth: usize,
) -> String {
    if depth > MAX_STRUCT_DEPTH {
        return String::new();
    }
    if let Some(t) = doc.text(id) {
        return t.to_string();
    }
    if is_hidden_from_a11y(doc, styles, id) {
        return String::new();
    }
    let mut out = String::new();
    for &c in doc.children(id) {
        let part = extract_visible_text(doc, styles, c, depth + 1);
        if !part.is_empty() {
            if !out.is_empty()
                && !out.ends_with(char::is_whitespace)
                && !part.starts_with(char::is_whitespace)
            {
                out.push(' ');
            }
            out.push_str(&part);
        }
    }
    normalize_ws(&out)
}

fn extract_lang_attr(doc: &Document, id: NodeId) -> Option<String> {
    doc.attr(id, "lang")
        .or_else(|| doc.attr(id, "xml:lang"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Extract the document's root language from `<html lang="...">` (or `<body lang="...">`).
pub fn extract_document_lang(doc: &Document) -> Option<String> {
    extract_lang_attr(doc, doc.html).or_else(|| extract_lang_attr(doc, doc.body))
}

fn flush_inline_text(buf: &mut String, out: &mut Vec<StructElemNode>) {
    let trimmed = normalize_ws(buf);
    buf.clear();
    if !trimmed.is_empty() {
        let mut p = StructElemNode::new("P");
        p.text_content = trimmed;
        out.push(p);
    }
}

fn collect_struct_children(
    doc: &Document,
    styles: &[ComputedStyle],
    parent_id: NodeId,
    in_figure: bool,
    wrap_loose_text_in_p: bool,
    depth: usize,
) -> Vec<StructElemNode> {
    if depth > MAX_STRUCT_DEPTH {
        return Vec::new();
    }
    let mut out: Vec<StructElemNode> = Vec::new();
    let mut loose_text = String::new();

    for &child in doc.children(parent_id) {
        if let Some(t) = doc.text(child) {
            if wrap_loose_text_in_p && !t.trim().is_empty() {
                if !loose_text.is_empty() {
                    loose_text.push(' ');
                }
                loose_text.push_str(t.trim());
            }
            continue;
        }
        if is_hidden_from_a11y(doc, styles, child) {
            continue;
        }
        let Some(tag) = doc.element_name(child) else {
            continue;
        };

        // Inline formatting wrappers inside a block that wraps loose text:
        // flush if they contain links or images, otherwise accumulate their text.
        if wrap_loose_text_in_p
            && matches!(
                tag,
                "span"
                    | "strong"
                    | "b"
                    | "em"
                    | "i"
                    | "u"
                    | "s"
                    | "del"
                    | "ins"
                    | "mark"
                    | "small"
                    | "big"
                    | "sub"
                    | "sup"
                    | "code"
                    | "kbd"
                    | "samp"
                    | "abbr"
                    | "cite"
                    | "time"
                    | "label"
                    | "br"
            )
        {
            let nested = collect_struct_children(doc, styles, child, in_figure, false, depth + 1);
            if nested.is_empty() {
                let txt = extract_visible_text(doc, styles, child, depth + 1);
                if !txt.is_empty() {
                    if !loose_text.is_empty() {
                        loose_text.push(' ');
                    }
                    loose_text.push_str(&txt);
                }
                continue;
            }
        }

        match tag {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                flush_inline_text(&mut loose_text, &mut out);
                let role = tag.to_ascii_uppercase();
                let mut node = StructElemNode::new(role);
                node.lang = extract_lang_attr(doc, child);
                node.text_content = extract_visible_text(doc, styles, child, depth + 1);
                node.children =
                    collect_struct_children(doc, styles, child, false, false, depth + 1);
                out.push(node);
            }
            "p" => {
                flush_inline_text(&mut loose_text, &mut out);
                let mut node = StructElemNode::new("P");
                node.lang = extract_lang_attr(doc, child);
                node.text_content = extract_visible_text(doc, styles, child, depth + 1);
                node.children =
                    collect_struct_children(doc, styles, child, false, false, depth + 1);
                if !node.text_content.is_empty() || !node.children.is_empty() {
                    out.push(node);
                }
            }
            "blockquote" => {
                flush_inline_text(&mut loose_text, &mut out);
                let mut node = StructElemNode::new("BlockQuote");
                node.lang = extract_lang_attr(doc, child);
                node.children = collect_struct_children(doc, styles, child, false, true, depth + 1);
                if node.children.is_empty() {
                    node.text_content = extract_visible_text(doc, styles, child, depth + 1);
                }
                if !node.text_content.is_empty() || !node.children.is_empty() {
                    out.push(node);
                }
            }
            "pre" => {
                flush_inline_text(&mut loose_text, &mut out);
                let mut node = StructElemNode::new("Code");
                node.lang = extract_lang_attr(doc, child);
                node.text_content = extract_visible_text(doc, styles, child, depth + 1);
                if !node.text_content.is_empty() {
                    out.push(node);
                }
            }
            "caption" | "figcaption" => {
                flush_inline_text(&mut loose_text, &mut out);
                let mut node = StructElemNode::new("Caption");
                node.lang = extract_lang_attr(doc, child);
                node.text_content = extract_visible_text(doc, styles, child, depth + 1);
                if !node.text_content.is_empty() {
                    out.push(node);
                }
            }
            "ul" | "ol" | "dl" => {
                flush_inline_text(&mut loose_text, &mut out);
                let mut node = StructElemNode::new("L");
                node.lang = extract_lang_attr(doc, child);
                node.children =
                    collect_struct_children(doc, styles, child, false, false, depth + 1);
                if !node.children.is_empty() {
                    out.push(node);
                }
            }
            "li" | "dt" | "dd" => {
                flush_inline_text(&mut loose_text, &mut out);
                let mut node = StructElemNode::new("LI");
                node.lang = extract_lang_attr(doc, child);
                node.children =
                    collect_struct_children(doc, styles, child, false, false, depth + 1);
                node.text_content = extract_visible_text(doc, styles, child, depth + 1);
                if !node.text_content.is_empty() || !node.children.is_empty() {
                    out.push(node);
                }
            }
            "table" => {
                flush_inline_text(&mut loose_text, &mut out);
                let mut node = StructElemNode::new("Table");
                node.lang = extract_lang_attr(doc, child);
                if let Some(summary) = doc
                    .attr(child, "aria-label")
                    .or_else(|| doc.attr(child, "summary"))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    node.alt = Some(summary.to_string());
                }
                node.children =
                    collect_struct_children(doc, styles, child, false, false, depth + 1);
                if !node.children.is_empty() {
                    out.push(node);
                }
            }
            "thead" | "tbody" | "tfoot" => {
                flush_inline_text(&mut loose_text, &mut out);
                let role = match tag {
                    "thead" => "THead",
                    "tfoot" => "TFoot",
                    _ => "TBody",
                };
                let mut node = StructElemNode::new(role);
                node.children =
                    collect_struct_children(doc, styles, child, false, false, depth + 1);
                if !node.children.is_empty() {
                    out.push(node);
                }
            }
            "tr" => {
                flush_inline_text(&mut loose_text, &mut out);
                let mut node = StructElemNode::new("TR");
                node.children =
                    collect_struct_children(doc, styles, child, false, false, depth + 1);
                if !node.children.is_empty() {
                    out.push(node);
                }
            }
            "th" | "td" => {
                flush_inline_text(&mut loose_text, &mut out);
                let is_th = tag == "th";
                let mut node = StructElemNode::new(if is_th { "TH" } else { "TD" });
                node.lang = extract_lang_attr(doc, child);
                let col_span = doc
                    .attr(child, "colspan")
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, 1000);
                let row_span = doc
                    .attr(child, "rowspan")
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, 1000);
                let scope = if is_th {
                    match doc
                        .attr(child, "scope")
                        .map(|s| s.trim().to_ascii_lowercase())
                        .as_deref()
                    {
                        Some("row") | Some("rowgroup") => Some("Row"),
                        Some("both") => Some("Both"),
                        _ => Some("Column"),
                    }
                } else {
                    None
                };
                if scope.is_some() || col_span > 1 || row_span > 1 {
                    node.table_attrs = Some(StructTableAttrs {
                        scope,
                        col_span,
                        row_span,
                    });
                }
                node.children =
                    collect_struct_children(doc, styles, child, false, false, depth + 1);
                node.text_content = extract_visible_text(doc, styles, child, depth + 1);
                out.push(node);
            }
            "img" => {
                flush_inline_text(&mut loose_text, &mut out);
                if is_decorative_role(doc, child) {
                    continue;
                }
                let mut node = StructElemNode::new("Figure");
                node.lang = extract_lang_attr(doc, child);
                // Preserve HTML `alt="..."` (or `aria-label`) as PDF/UA `/Alt (...)`.
                // Intentionally leave `alt: None` when `alt` is absent or blank so
                // `validate-pdfua` accurately detects missing `/Alt` accessibility violations.
                node.alt = doc
                    .attr(child, "alt")
                    .or_else(|| doc.attr(child, "aria-label"))
                    .map(normalize_ws)
                    .filter(|s| !s.is_empty());
                out.push(node);
            }
            "svg" => {
                flush_inline_text(&mut loose_text, &mut out);
                if is_decorative_role(doc, child) {
                    continue;
                }
                let explicit_img_role = doc
                    .attr(child, "role")
                    .is_some_and(|r| r.trim().eq_ignore_ascii_case("img"));
                let aria_label = doc
                    .attr(child, "aria-label")
                    .or_else(|| doc.attr(child, "alt"))
                    .map(normalize_ws)
                    .filter(|s| !s.is_empty());
                let svg_title = find_svg_title(doc, child);
                let alt = aria_label.or(svg_title);
                if explicit_img_role || alt.is_some() || in_figure {
                    let mut node = StructElemNode::new("Figure");
                    node.lang = extract_lang_attr(doc, child);
                    node.alt = alt;
                    out.push(node);
                }
            }
            "a" => {
                if let Some(href) = doc
                    .attr(child, "href")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    flush_inline_text(&mut loose_text, &mut out);
                    let mut node = StructElemNode::new("Link");
                    node.lang = extract_lang_attr(doc, child);
                    node.link_href = Some(href.to_string());
                    node.alt = doc
                        .attr(child, "aria-label")
                        .or_else(|| doc.attr(child, "title"))
                        .map(normalize_ws)
                        .filter(|s| !s.is_empty());
                    node.text_content = extract_visible_text(doc, styles, child, depth + 1);
                    node.children =
                        collect_struct_children(doc, styles, child, false, false, depth + 1);
                    out.push(node);
                } else {
                    let children = collect_struct_children(
                        doc,
                        styles,
                        child,
                        in_figure,
                        wrap_loose_text_in_p,
                        depth + 1,
                    );
                    out.extend(children);
                }
            }
            "figure" => {
                flush_inline_text(&mut loose_text, &mut out);
                let children = collect_struct_children(doc, styles, child, true, false, depth + 1);
                out.extend(children);
            }
            "section" | "article" | "main" | "nav" | "aside" => {
                flush_inline_text(&mut loose_text, &mut out);
                let children = collect_struct_children(doc, styles, child, false, true, depth + 1);
                if !children.is_empty() {
                    let mut sect = StructElemNode::new("Sect");
                    sect.lang = extract_lang_attr(doc, child);
                    sect.children = children;
                    out.push(sect);
                }
            }
            _ => {
                // Layout containers (`div`, `header`, `footer`, `form`, `fieldset`, `span`, ...):
                // traverse transparently while preserving any direct text as `/P` when inside a
                // block context.
                let children = collect_struct_children(
                    doc,
                    styles,
                    child,
                    in_figure,
                    wrap_loose_text_in_p,
                    depth + 1,
                );
                if !children.is_empty() {
                    flush_inline_text(&mut loose_text, &mut out);
                    out.extend(children);
                }
            }
        }
    }

    flush_inline_text(&mut loose_text, &mut out);
    out
}

/// Build an ISO 14289-1 `/Document` logical structure tree from an HTML5 [`Document`]
/// and its resolved [`ComputedStyle`]s.
pub fn build_struct_tree(doc: &Document, styles: &[ComputedStyle]) -> StructElemNode {
    let mut root = StructElemNode::new("Document");
    root.lang = extract_document_lang(doc);
    root.children = collect_struct_children(doc, styles, doc.body, false, true, 0);
    root
}

// ===========================================================================
// ISO 14289-1 (PDF/UA-1) Structural Preflight Validator
// ===========================================================================

/// Result of an individual ISO 14289-1 PDF/UA-1 accessibility preflight check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfUACheck {
    /// Stable machine-readable rule identifier (e.g. `"pdfua.figure_alt"`).
    pub id: String,
    /// Human-readable description of the rule.
    pub name: String,
    /// `"error"` for blocking PDF/UA-1 conformance requirements, `"warning"` for advisories.
    pub severity: String,
    /// `true` if the PDF satisfied this requirement.
    pub passed: bool,
    /// Concise diagnostic message describing the observed state or violation.
    pub detail: String,
}

/// Complete ISO 14289-1 (PDF/UA-1) preflight report produced by [`validate_pdfua`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfUAValidationReport {
    /// Overall preflight verdict (`true` iff all blocking PDF/UA-1 checks passed with zero errors).
    pub valid: bool,
    /// `true` iff the PDF passes all blocking PDF/UA-1 checks AND has zero warnings (strict EAA ready).
    pub is_pdfua1: bool,
    /// Detected PDF header version (e.g. `"1.7"`).
    pub pdf_version: Option<String>,
    /// Whether `/Catalog /MarkInfo << /Marked true >>` is set.
    pub marked: bool,
    /// Extracted `/Catalog /Lang` BCP-47 language tag (e.g. `"en-US"`).
    pub lang: Option<String>,
    /// Whether `/Catalog /ViewerPreferences << /DisplayDocTitle true >>` is set.
    pub display_doc_title: bool,
    /// Extracted document title from XMP `dc:title` or `/Info /Title`.
    pub title: Option<String>,
    /// Whether XMP `/Catalog /Metadata` declares `pdfuaid:part=1`.
    pub has_pdfua_xmp: bool,
    /// Whether `/Catalog /StructTreeRoot` resolves to a valid structure tree.
    pub has_struct_tree: bool,
    /// Total number of `/Type /StructElem` nodes visited in the structure tree.
    pub struct_elem_count: usize,
    /// Deterministic count of structure roles observed (`BTreeMap` ordered by role name).
    pub role_counts: BTreeMap<String, usize>,
    /// Heading levels (`1..=6`) observed in document order across the structure tree.
    pub heading_levels: Vec<u8>,
    /// `true` iff heading levels never skip a level (no `H1 -> H4` jumps, first heading <= `H1`).
    pub heading_hierarchy_monotonic: bool,
    /// Total number of `/Figure` structure elements found.
    pub figure_count: usize,
    /// Number of `/Figure` elements missing non-empty `/Alt` (or `/ActualText`) text.
    pub figures_missing_alt: usize,
    /// Ordered list of all evaluated preflight checks.
    pub checks: Vec<PdfUACheck>,
    /// Blocking PDF/UA-1 conformance errors.
    pub errors: Vec<String>,
    /// Non-blocking accessibility warnings (e.g. skipped heading level `H1 -> H4`).
    pub warnings: Vec<String>,
}

impl PdfUAValidationReport {
    fn push_error_check(&mut self, id: &str, name: &str, passed: bool, detail: impl Into<String>) {
        let detail = detail.into();
        if !passed {
            self.errors.push(format!("[{id}] {detail}"));
        }
        self.checks.push(PdfUACheck {
            id: id.to_string(),
            name: name.to_string(),
            severity: "error".to_string(),
            passed,
            detail,
        });
    }

    fn push_warn_check(&mut self, id: &str, name: &str, passed: bool, detail: impl Into<String>) {
        let detail = detail.into();
        if !passed {
            self.warnings.push(format!("[{id}] {detail}"));
        }
        self.checks.push(PdfUACheck {
            id: id.to_string(),
            name: name.to_string(),
            severity: "warning".to_string(),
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

fn decode_xmp_stream(dict: &BTreeMap<String, PdfObj>, raw: &[u8]) -> Result<String, String> {
    let is_flate = match dict.get("Filter") {
        None => false,
        Some(PdfObj::Name(s)) if s == "FlateDecode" => true,
        Some(PdfObj::Array(arr))
            if arr.len() == 1 && arr.first().and_then(PdfObj::as_name) == Some("FlateDecode") =>
        {
            true
        }
        Some(other) => return Err(format!("unsupported /Metadata /Filter: {other:?}")),
    };
    let bytes = if is_flate {
        flate_decompress_capped(raw, MAX_XMP_INSPECT_BYTES)
            .ok_or_else(|| "failed to inflate /Metadata stream".to_string())?
    } else if raw.len() > MAX_XMP_INSPECT_BYTES {
        return Err("/Metadata stream exceeds 16 MiB limit".to_string());
    } else {
        raw.to_vec()
    };
    String::from_utf8(bytes).map_err(|_| "/Metadata stream is not valid UTF-8".to_string())
}

fn extract_xmp_tag_or_attr(xmp: &str, prefix: &str, local: &str) -> Option<String> {
    let open = format!("<{prefix}:{local}");
    if let Some(pos) = xmp.find(&open) {
        let rest = xmp.get(pos + open.len()..)?;
        if let Some(gt) = rest.find('>') {
            let after = rest.get(gt + 1..)?;
            let close = format!("</{prefix}:{local}>");
            if let Some(end) = after.find(&close) {
                let inner = after.get(..end)?.trim();
                // Unwrap `<rdf:Alt><rdf:li ...>Title</rdf:li></rdf:Alt>` when present.
                if let Some(li_pos) = inner.find("<rdf:li") {
                    let li_rest = inner.get(li_pos..)?;
                    if let Some(li_gt) = li_rest.find('>') {
                        let li_body = li_rest.get(li_gt + 1..)?;
                        if let Some(li_end) = li_body.find("</rdf:li>") {
                            let val = li_body.get(..li_end)?.trim();
                            if !val.is_empty() {
                                return Some(val.to_string());
                            }
                        }
                    }
                }
                if !inner.is_empty() {
                    return Some(inner.to_string());
                }
            }
        }
    }
    for quote in ['"', '\''] {
        let attr = format!("{prefix}:{local}={quote}");
        if let Some(pos) = xmp.find(&attr) {
            let rest = xmp.get(pos + attr.len()..)?;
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

fn is_valid_bcp47_lang(lang: &str) -> bool {
    let trimmed = lang.trim();
    if trimmed.len() < 2 || trimmed.len() > 35 {
        return false;
    }
    let mut parts = trimmed.split(['-', '_']);
    let Some(primary) = parts.next() else {
        return false;
    };
    if primary.len() < 2 || primary.len() > 8 || !primary.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    parts.all(|sub| {
        !sub.is_empty() && sub.len() <= 8 && sub.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

fn heading_level_of_role(role: &str) -> Option<u8> {
    match role {
        "H1" => Some(1),
        "H2" => Some(2),
        "H3" => Some(3),
        "H4" => Some(4),
        "H5" => Some(5),
        "H6" => Some(6),
        _ => None,
    }
}

fn font_descriptor_has_stream(doc: &ParsedPdf, font_dict: &BTreeMap<String, PdfObj>) -> bool {
    let Some(fd) = font_dict
        .get("FontDescriptor")
        .and_then(|o| resolve(doc, o))
        .and_then(PdfObj::as_dict)
    else {
        return false;
    };
    for key in ["FontFile", "FontFile2", "FontFile3"] {
        if let Some(st) = fd.get(key).and_then(|o| resolve(doc, o)) {
            if let Some((_, data)) = st.as_stream() {
                if !data.is_empty() {
                    return true;
                }
            }
        }
    }
    false
}

fn check_fonts_embedded(doc: &ParsedPdf) -> (bool, String) {
    let mut checked = 0usize;
    let mut unembedded = Vec::new();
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
        if subtype == "Type3" {
            checked += 1;
            continue;
        }
        if subtype == "Type0" {
            checked += 1;
            let ok = dict
                .get("DescendantFonts")
                .and_then(|o| resolve(doc, o))
                .and_then(PdfObj::as_array)
                .and_then(|a| a.first())
                .and_then(|o| resolve(doc, o))
                .and_then(PdfObj::as_dict)
                .is_some_and(|cid| font_descriptor_has_stream(doc, cid));
            if !ok {
                let base = dict
                    .get("BaseFont")
                    .and_then(PdfObj::as_name)
                    .unwrap_or("Type0");
                unembedded.push(format!("obj {obj_id} (/Type0 {base})"));
            }
            continue;
        }
        if matches!(subtype, "CIDFontType0" | "CIDFontType2") {
            if !font_descriptor_has_stream(doc, dict) {
                let base = dict
                    .get("BaseFont")
                    .and_then(PdfObj::as_name)
                    .unwrap_or(subtype);
                unembedded.push(format!("obj {obj_id} (/{subtype} {base})"));
            }
            continue;
        }
        checked += 1;
        if !font_descriptor_has_stream(doc, dict) {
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
                "{} unembedded font(s): {}",
                unembedded.len(),
                unembedded.join(", ")
            ),
        )
    }
}

struct StructWalkState {
    visited: BTreeSet<u32>,
    role_map: BTreeMap<String, String>,
    elem_count: usize,
    role_counts: BTreeMap<String, usize>,
    heading_levels: Vec<u8>,
    figure_count: usize,
    figures_missing_alt: usize,
    missing_alt_details: Vec<String>,
}

impl StructWalkState {
    fn mapped_role<'a>(&'a self, raw: &'a str) -> &'a str {
        let mut cur = raw;
        for _ in 0..8 {
            if let Some(next) = self.role_map.get(cur) {
                cur = next.as_str();
            } else {
                break;
            }
        }
        cur
    }

    fn walk_k(&mut self, doc: &ParsedPdf, k_obj: &PdfObj, depth: usize) {
        if depth > MAX_STRUCT_DEPTH || self.elem_count >= MAX_STRUCT_NODES {
            return;
        }
        match k_obj {
            PdfObj::Ref(id, _) => {
                if !self.visited.insert(*id) {
                    return;
                }
                if let Some(target) = doc.objects.get(id) {
                    self.visit_elem(doc, Some(*id), target, depth + 1);
                }
            }
            PdfObj::Array(arr) => {
                for item in arr {
                    self.walk_k(doc, item, depth + 1);
                }
            }
            PdfObj::Dict(_) => {
                self.visit_elem(doc, None, k_obj, depth + 1);
            }
            _ => {}
        }
    }

    fn visit_elem(&mut self, doc: &ParsedPdf, obj_id: Option<u32>, obj: &PdfObj, depth: usize) {
        if depth > MAX_STRUCT_DEPTH || self.elem_count >= MAX_STRUCT_NODES {
            return;
        }
        let Some(dict) = obj.as_dict() else {
            return;
        };
        // Ignore MCR / OBJR leaf dictionaries inside /K.
        if let Some(t) = dict.get("Type").and_then(PdfObj::as_name) {
            if t == "MCR" || t == "OBJR" {
                return;
            }
        }
        if let Some(raw_role) = dict.get("S").and_then(PdfObj::as_name) {
            self.elem_count += 1;
            let role = self.mapped_role(raw_role).to_string();
            *self.role_counts.entry(role.clone()).or_insert(0) += 1;

            if let Some(lvl) = heading_level_of_role(&role) {
                self.heading_levels.push(lvl);
            }
            if role == "Figure" {
                self.figure_count += 1;
                let has_alt = dict
                    .get("Alt")
                    .and_then(|o| resolve(doc, o))
                    .and_then(PdfObj::decode_text_string)
                    .is_some_and(|s| !s.trim().is_empty());
                let has_actual = dict
                    .get("ActualText")
                    .and_then(|o| resolve(doc, o))
                    .and_then(PdfObj::decode_text_string)
                    .is_some_and(|s| !s.trim().is_empty());
                if !has_alt && !has_actual {
                    self.figures_missing_alt += 1;
                    if self.missing_alt_details.len() < 16 {
                        self.missing_alt_details.push(match obj_id {
                            Some(id) => format!("obj {id} (/Figure missing /Alt)"),
                            None => "inline /Figure missing /Alt".to_string(),
                        });
                    }
                }
            }
        }
        if let Some(k) = dict.get("K") {
            self.walk_k(doc, k, depth + 1);
        }
    }
}

/// Validate an arbitrary PDF byte slice against ISO 14289-1 (PDF/UA-1) accessibility
/// requirements. Never panics on malformed or adversarial inputs.
pub fn validate_pdfua(pdf_bytes: &[u8]) -> PdfUAValidationReport {
    let mut report = PdfUAValidationReport {
        valid: false,
        is_pdfua1: false,
        pdf_version: None,
        marked: false,
        lang: None,
        display_doc_title: false,
        title: None,
        has_pdfua_xmp: false,
        has_struct_tree: false,
        struct_elem_count: 0,
        role_counts: BTreeMap::new(),
        heading_levels: Vec::new(),
        heading_hierarchy_monotonic: true,
        figure_count: 0,
        figures_missing_alt: 0,
        checks: Vec::new(),
        errors: Vec::new(),
        warnings: Vec::new(),
    };

    // 1. PDF Header, xref/%%EOF, and object graph
    if !pdf_bytes.starts_with(b"%PDF-") {
        report.push_error_check(
            "pdfua.header",
            "PDF header & parseable object graph",
            false,
            "missing %PDF- header at byte 0",
        );
        return report;
    }
    let first_end = pdf_bytes
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
        .unwrap_or(pdf_bytes.len().min(32));
    let header_line = String::from_utf8_lossy(pdf_bytes.get(..first_end).unwrap_or(b""));
    report.pdf_version = header_line
        .strip_prefix("%PDF-")
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);

    let has_startxref = find_subslice(pdf_bytes, b"startxref").is_some();
    let has_eof = find_subslice(pdf_bytes, b"%%EOF").is_some();
    let doc = match parse_pdf_document_lenient(pdf_bytes, 0, true) {
        Ok(d) if has_startxref && has_eof => {
            report.push_error_check(
                "pdfua.header",
                "PDF header & parseable object graph",
                true,
                format!(
                    "valid %PDF-{} ({} object(s), /Root={} 0 R)",
                    report.pdf_version.as_deref().unwrap_or("1.7"),
                    d.objects.len(),
                    d.root_id
                ),
            );
            d
        }
        Ok(_) => {
            report.push_error_check(
                "pdfua.header",
                "PDF header & parseable object graph",
                false,
                format!("missing startxref ({has_startxref}) or %%EOF ({has_eof})"),
            );
            return report;
        }
        Err(e) => {
            report.push_error_check(
                "pdfua.header",
                "PDF header & parseable object graph",
                false,
                format!("failed to parse PDF structure: {e}"),
            );
            return report;
        }
    };

    let Some(catalog) = doc.objects.get(&doc.root_id).and_then(PdfObj::as_dict) else {
        report.push_error_check(
            "pdfua.catalog",
            "Document /Catalog dictionary",
            false,
            format!(
                "/Root {} 0 R does not resolve to a /Catalog dictionary",
                doc.root_id
            ),
        );
        return report;
    };

    // 2. /MarkInfo << /Marked true >>
    let marked = catalog
        .get("MarkInfo")
        .and_then(|o| resolve(&doc, o))
        .and_then(PdfObj::as_dict)
        .and_then(|d| d.get("Marked"))
        .is_some_and(|v| matches!(v, PdfObj::Bool(true)));
    report.marked = marked;
    report.push_error_check(
        "pdfua.mark_info",
        "/Catalog /MarkInfo << /Marked true >>",
        marked,
        if marked {
            "/MarkInfo specifies /Marked true".to_string()
        } else {
            "Catalog missing /MarkInfo << /Marked true >>".to_string()
        },
    );

    // 3. /Catalog /Lang
    let lang_val = catalog
        .get("Lang")
        .and_then(|o| resolve(&doc, o))
        .and_then(PdfObj::decode_text_string)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let lang_ok = lang_val.as_deref().is_some_and(is_valid_bcp47_lang);
    report.lang = lang_val.clone();
    report.push_error_check(
        "pdfua.lang",
        "/Catalog /Lang natural language specification",
        lang_ok,
        match lang_val {
            Some(ref l) if lang_ok => format!("/Catalog /Lang = '{l}'"),
            Some(ref l) => format!("/Catalog /Lang '{l}' is not a valid BCP-47 language tag"),
            None => "Catalog missing required /Lang entry (ISO 14289-1 §7.2)".to_string(),
        },
    );

    // 4. /Catalog /ViewerPreferences << /DisplayDocTitle true >>
    let display_doc_title = catalog
        .get("ViewerPreferences")
        .and_then(|o| resolve(&doc, o))
        .and_then(PdfObj::as_dict)
        .and_then(|d| d.get("DisplayDocTitle"))
        .is_some_and(|v| matches!(v, PdfObj::Bool(true)));
    report.display_doc_title = display_doc_title;
    report.push_error_check(
        "pdfua.display_doc_title",
        "/ViewerPreferences << /DisplayDocTitle true >>",
        display_doc_title,
        if display_doc_title {
            "/ViewerPreferences specifies /DisplayDocTitle true".to_string()
        } else {
            "Catalog missing /ViewerPreferences << /DisplayDocTitle true >> (ISO 14289-1 §7.1)"
                .to_string()
        },
    );

    // 5. XMP /Metadata with pdfuaid:part=1 & dc:title
    let mut xmp_title: Option<String> = None;
    let mut pdfua_part_ok = false;
    let xmp_detail = match catalog.get("Metadata").and_then(|o| resolve(&doc, o)) {
        Some(meta_obj) => match meta_obj.as_stream() {
            Some((mdict, mraw)) => match decode_xmp_stream(mdict, mraw) {
                Ok(xmp_xml) => {
                    xmp_title = extract_xmp_tag_or_attr(&xmp_xml, "dc", "title");
                    let part = extract_xmp_tag_or_attr(&xmp_xml, "pdfuaid", "part");
                    let has_ns = xmp_xml.contains("http://www.aiim.org/pdfua/ns/id/");
                    if part.as_deref() == Some("1") && has_ns {
                        pdfua_part_ok = true;
                        "XMP /Metadata declares pdfuaid:part=1 (http://www.aiim.org/pdfua/ns/id/)"
                            .to_string()
                    } else if part.as_deref() == Some("1") {
                        pdfua_part_ok = true;
                        "XMP /Metadata declares pdfuaid:part=1".to_string()
                    } else {
                        format!(
                            "XMP /Metadata missing pdfuaid:part=1 (observed: {:?})",
                            part
                        )
                    }
                }
                Err(e) => e,
            },
            None => "/Catalog /Metadata does not resolve to an XML stream".to_string(),
        },
        None => "Catalog missing /Metadata XMP stream declaring pdfuaid:part=1".to_string(),
    };
    report.has_pdfua_xmp = pdfua_part_ok;
    report.push_error_check(
        "pdfua.xmp_pdfuaid",
        "XMP pdfuaid:part=1 identification schema",
        pdfua_part_ok,
        xmp_detail,
    );

    // 6. Document Title (XMP dc:title or /Info /Title)
    let info_title = doc
        .info_id
        .and_then(|iid| doc.objects.get(&iid))
        .and_then(PdfObj::as_dict)
        .and_then(|d| d.get("Title"))
        .and_then(|o| resolve(&doc, o))
        .and_then(PdfObj::decode_text_string)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let doc_title = xmp_title.clone().or(info_title);
    let title_ok = doc_title.as_deref().is_some_and(|s| !s.trim().is_empty());
    report.title = doc_title.clone();
    report.push_error_check(
        "pdfua.doc_title",
        "Non-empty document title (XMP dc:title / Info /Title)",
        title_ok,
        match doc_title {
            Some(ref t) => format!("document title = '{t}'"),
            None => "missing non-empty document title in XMP dc:title and /Info /Title".to_string(),
        },
    );

    // 7. /StructTreeRoot & logical structure tree walk
    let struct_root_dict = catalog
        .get("StructTreeRoot")
        .and_then(|o| resolve(&doc, o))
        .and_then(PdfObj::as_dict);

    let mut walk = StructWalkState {
        visited: BTreeSet::new(),
        role_map: BTreeMap::new(),
        elem_count: 0,
        role_counts: BTreeMap::new(),
        heading_levels: Vec::new(),
        figure_count: 0,
        figures_missing_alt: 0,
        missing_alt_details: Vec::new(),
    };

    if let Some(sr) = struct_root_dict {
        if let Some(rm) = sr
            .get("RoleMap")
            .and_then(|o| resolve(&doc, o))
            .and_then(PdfObj::as_dict)
        {
            for (k, v) in rm {
                if let Some(target) = v.as_name() {
                    walk.role_map.insert(k.clone(), target.to_string());
                }
            }
        }
        if let Some(k) = sr.get("K") {
            walk.walk_k(&doc, k, 0);
        }
    }

    let struct_tree_ok = struct_root_dict.is_some() && walk.elem_count > 0;
    report.has_struct_tree = struct_tree_ok;
    report.struct_elem_count = walk.elem_count;
    report.role_counts = walk.role_counts;
    report.heading_levels = walk.heading_levels.clone();
    report.figure_count = walk.figure_count;
    report.figures_missing_alt = walk.figures_missing_alt;

    report.push_error_check(
        "pdfua.struct_tree_root",
        "/Catalog /StructTreeRoot logical structure hierarchy",
        struct_tree_ok,
        if struct_tree_ok {
            format!(
                "/StructTreeRoot contains {} structure element(s) across {} distinct role(s)",
                report.struct_elem_count,
                report.role_counts.len()
            )
        } else if struct_root_dict.is_some() {
            "/StructTreeRoot exists but contains 0 reachable /StructElem nodes".to_string()
        } else {
            "Catalog missing /StructTreeRoot required for PDF/UA-1 tagged PDF".to_string()
        },
    );

    // 8. Heading-level monotonicity (detect skipped levels such as H1 -> H4)
    let mut heading_skips: Vec<String> = Vec::new();
    let mut prev_h: Option<u8> = None;
    for &lvl in &report.heading_levels {
        if let Some(prev) = prev_h {
            if lvl > prev.saturating_add(1) {
                heading_skips.push(format!("H{prev} -> H{lvl}"));
            }
        } else if lvl > 1 {
            heading_skips.push(format!("starts at H{lvl} without H1"));
        }
        prev_h = Some(lvl);
    }
    report.heading_hierarchy_monotonic = heading_skips.is_empty();
    let h_detail = if report.heading_levels.is_empty() {
        "no numbered headings (/H1../H6) present".to_string()
    } else if heading_skips.is_empty() {
        let seq: Vec<String> = report
            .heading_levels
            .iter()
            .map(|l| format!("H{l}"))
            .collect();
        format!(
            "monotonic heading hierarchy ({} heading(s): {})",
            report.heading_levels.len(),
            seq.join(" -> ")
        )
    } else {
        format!(
            "non-monotonic heading hierarchy: skipped {}",
            heading_skips.join(", ")
        )
    };
    report.push_warn_check(
        "pdfua.heading_hierarchy",
        "Heading-level monotonicity (no skipped levels e.g. H1 -> H4)",
        heading_skips.is_empty(),
        h_detail,
    );

    // 9. /Figure alternative text check (ISO 14289-1 §7.3)
    let fig_ok = report.figures_missing_alt == 0;
    let fig_detail = if report.figure_count == 0 {
        "no /Figure elements present".to_string()
    } else if fig_ok {
        format!(
            "all {} /Figure element(s) carry non-empty /Alt text",
            report.figure_count
        )
    } else {
        format!(
            "{} of {} /Figure element(s) missing non-empty /Alt text ({})",
            report.figures_missing_alt,
            report.figure_count,
            walk.missing_alt_details.join("; ")
        )
    };
    report.push_error_check(
        "pdfua.figure_alt",
        "/Figure elements provide non-empty /Alt alternative text",
        fig_ok,
        fig_detail,
    );

    // 10. All fonts embedded (ISO 14289-1 §7.21.4.1)
    let (fonts_ok, fonts_detail) = check_fonts_embedded(&doc);
    report.push_error_check(
        "pdfua.fonts_embedded",
        "100% embedded font programs",
        fonts_ok,
        fonts_detail,
    );

    // 11. Page /Tabs /S reading-order advisory (ISO 14289-1 §7.18.3)
    let mut total_pages = 0usize;
    let mut pages_without_tabs_s = 0usize;
    for obj in doc.objects.values() {
        if let Some(d) = obj.as_dict() {
            if d.get("Type").and_then(PdfObj::as_name) == Some("Page") {
                total_pages += 1;
                if d.get("Tabs").and_then(PdfObj::as_name) != Some("S") {
                    pages_without_tabs_s += 1;
                }
            }
        }
    }
    let tabs_ok = pages_without_tabs_s == 0;
    report.push_warn_check(
        "pdfua.tabs_order",
        "Page /Tabs /S structure tab order",
        tabs_ok,
        if tabs_ok {
            format!("all {total_pages} page(s) set /Tabs /S")
        } else {
            format!("{pages_without_tabs_s} of {total_pages} page(s) missing /Tabs /S")
        },
    );

    report.valid = report.errors.is_empty();
    report.is_pdfua1 = report.valid && report.warnings.is_empty();
    report
}

/// Strict PDF/UA-1 preflight validation returning `Err(RenderError)` if any blocking
/// accessibility error is detected.
pub fn validate_pdfua_strict(pdf_bytes: &[u8]) -> Result<PdfUAValidationReport, RenderError> {
    let report = validate_pdfua(pdf_bytes);
    if !report.valid {
        return Err(RenderError::InvalidInput(format!(
            "PDF/UA-1 preflight failed ({} error(s)): {}",
            report.errors.len(),
            report.errors.join("; ")
        )));
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{render_html_to_pdf, validate_pdfa3, RenderOptions};
    use proptest::prelude::*;

    // Minimal 1x1 solid red PNG data URI (68 bytes).
    const TINY_PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";

    #[test]
    fn validates_pdfua1_tagged_document_with_full_semantic_tree() {
        let html = format!(
            r#"<!doctype html>
            <html lang="en-US">
            <head><meta charset="utf-8"><title>Accessible Annual Sustainability Report</title></head>
            <body>
              <h1>Sustainability Report 2026</h1>
              <h2>Environmental Metrics</h2>
              <p>Read the <a href="https://example.org/methodology">methodology notes</a>.</p>
              <h3>Emissions Breakdown</h3>
              <ul><li>Scope 1 direct emissions</li><li>Scope 2 electricity</li></ul>
              <table>
                <thead><tr><th scope="col">Year</th><th scope="col">tCO2e</th></tr></thead>
                <tbody><tr><td>2025</td><td>1420</td></tr><tr><td>2026</td><td>1180</td></tr></tbody>
              </table>
              <figure>
                <img src="{TINY_PNG}" width="40" height="40" alt="Emissions reduction chart 2025-2026">
                <figcaption>Figure 1: Annual CO2 reduction</figcaption>
              </figure>
            </body></html>"#
        );
        let opts = RenderOptions {
            pdfua: true,
            ..RenderOptions::default()
        };
        let art = match render_html_to_pdf(&html, &opts) {
            Ok(a) => a,
            Err(e) => panic!("render failed: {e}"),
        };
        let rep = validate_pdfua(&art.bytes);
        assert!(
            rep.valid,
            "errors: {:?} warnings: {:?}",
            rep.errors, rep.warnings
        );
        assert!(rep.is_pdfua1, "warnings: {:?}", rep.warnings);
        assert!(rep.marked);
        assert_eq!(rep.lang.as_deref(), Some("en-US"));
        assert!(rep.display_doc_title);
        assert_eq!(
            rep.title.as_deref(),
            Some("Accessible Annual Sustainability Report")
        );
        assert!(rep.has_pdfua_xmp);
        assert!(rep.has_struct_tree);
        assert!(rep.heading_hierarchy_monotonic);
        assert_eq!(rep.heading_levels, vec![1, 2, 3]);
        assert_eq!(rep.figure_count, 1);
        assert_eq!(rep.figures_missing_alt, 0);
        assert!(rep.role_counts.get("Document").copied().unwrap_or(0) >= 1);
        assert!(rep.role_counts.get("H1").copied().unwrap_or(0) == 1);
        assert!(rep.role_counts.get("H2").copied().unwrap_or(0) == 1);
        assert!(rep.role_counts.get("H3").copied().unwrap_or(0) == 1);
        assert!(rep.role_counts.get("P").copied().unwrap_or(0) >= 1);
        assert!(rep.role_counts.get("L").copied().unwrap_or(0) == 1);
        assert!(rep.role_counts.get("LI").copied().unwrap_or(0) == 2);
        assert!(rep.role_counts.get("Table").copied().unwrap_or(0) == 1);
        assert!(rep.role_counts.get("TH").copied().unwrap_or(0) == 2);
        assert!(rep.role_counts.get("TD").copied().unwrap_or(0) == 4);
        assert!(rep.role_counts.get("Figure").copied().unwrap_or(0) == 1);
        assert!(rep.role_counts.get("Link").copied().unwrap_or(0) == 1);
        assert!(validate_pdfua_strict(&art.bytes).is_ok());

        // Determinism check
        let art2 = match render_html_to_pdf(&html, &opts) {
            Ok(a) => a,
            Err(e) => panic!("second render failed: {e}"),
        };
        assert_eq!(art.bytes, art2.bytes);
    }

    #[test]
    fn rejects_figure_missing_alt_text() {
        let html = format!(
            r#"<!doctype html><html lang="en-GB"><head><title>Missing Alt Test</title></head>
            <body><h1>Report</h1><p>Chart below lacks alternative text:</p>
            <img src="{TINY_PNG}" width="30" height="30"></body></html>"#
        );
        let opts = RenderOptions {
            pdfua: true,
            ..RenderOptions::default()
        };
        let art = match render_html_to_pdf(&html, &opts) {
            Ok(a) => a,
            Err(e) => panic!("render failed: {e}"),
        };
        let rep = validate_pdfua(&art.bytes);
        assert!(!rep.valid);
        assert!(!rep.is_pdfua1);
        assert_eq!(rep.figure_count, 1);
        assert_eq!(rep.figures_missing_alt, 1);
        assert!(rep.errors.iter().any(|e| e.contains("pdfua.figure_alt")));
        assert!(validate_pdfua_strict(&art.bytes).is_err());
    }

    #[test]
    fn warns_on_skipped_heading_levels_h1_to_h4() {
        let html = r#"<!doctype html><html lang="fr-FR"><head><title>Heading Skip Check</title></head>
            <body><h1>Main Title</h1><h4>Skipped Directly To H4</h4><p>Body text.</p></body></html>"#;
        let opts = RenderOptions {
            pdfua: true,
            ..RenderOptions::default()
        };
        let art = match render_html_to_pdf(html, &opts) {
            Ok(a) => a,
            Err(e) => panic!("render failed: {e}"),
        };
        let rep = validate_pdfua(&art.bytes);
        assert_eq!(rep.lang.as_deref(), Some("fr-FR"));
        assert_eq!(rep.heading_levels, vec![1, 4]);
        assert!(!rep.heading_hierarchy_monotonic);
        assert!(rep.warnings.iter().any(|w| w.contains("H1 -> H4")));
        assert!(!rep.is_pdfua1);
    }

    #[test]
    fn rejects_untagged_pdf_and_validates_combined_pdfa3_pdfua1() {
        let html = r#"<!doctype html><html lang="de-DE"><head><title>Kombinierter Bericht</title></head>
            <body><h1>Bericht 2026</h1><h2>Abschnitt 1</h2><p>Inhalt mit Umlauten: äöüß €.</p></body></html>"#;

        // Untagged PDF must fail validate_pdfua
        let untagged = match render_html_to_pdf(html, &RenderOptions::default()) {
            Ok(a) => a,
            Err(e) => panic!("render failed: {e}"),
        };
        let bad = validate_pdfua(&untagged.bytes);
        assert!(!bad.valid);
        assert!(!bad.marked);
        assert!(!bad.has_struct_tree);
        assert!(!bad.display_doc_title);
        assert!(!bad.has_pdfua_xmp);

        // Combined PDF/A-3b + PDF/UA-1 must pass BOTH validators simultaneously
        let both_opts = RenderOptions {
            pdfa3: true,
            pdfua: true,
            ..RenderOptions::default()
        };
        let combined = match render_html_to_pdf(html, &both_opts) {
            Ok(a) => a,
            Err(e) => panic!("combined render failed: {e}"),
        };
        let ua_rep = validate_pdfua(&combined.bytes);
        let a3_rep = validate_pdfa3(&combined.bytes);
        assert!(ua_rep.valid && ua_rep.is_pdfua1, "ua: {:?}", ua_rep.errors);
        assert!(a3_rep.valid && a3_rep.is_pdfa3b, "a3: {:?}", a3_rep.errors);
        assert_eq!(ua_rep.lang.as_deref(), Some("de-DE"));
    }

    proptest! {
        #[test]
        fn proptest_validate_pdfua_never_panics_on_arbitrary_bytes(
            raw in prop::collection::vec(any::<u8>(), 0..512)
        ) {
            let rep = validate_pdfua(&raw);
            if raw.len() < 32 {
                prop_assert!(!rep.valid);
            }
        }
    }
}
