#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("render failed: {0}")]
    InvalidInput(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RenderOptions {
    pub width_pt: f64,
    pub height_pt: f64,
}

impl Default for RenderOptions {
    fn default() -> Self {
        // A4 in PostScript points (210mm x 297mm)
        Self {
            width_pt: 595.28,
            height_pt: 841.89,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PdfArtifact {
    pub bytes: Vec<u8>,
    pub page_count: usize,
    pub extracted_text: String,
}

fn strip_html_to_lines(html: &str) -> Vec<String> {
    // Strip <style>...</style> blocks first
    let mut cleaned = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(s) = rest.find("<style") {
        cleaned.push_str(&rest[..s]);
        if let Some(e) = rest[s..].find("</style>") {
            rest = &rest[s + e + 8..];
        } else {
            rest = "";
            break;
        }
    }
    cleaned.push_str(rest);

    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut in_tag = false;
    for ch in cleaned.chars() {
        match ch {
            '<' => {
                in_tag = true;
                let t = cur.trim();
                if !t.is_empty() {
                    lines.push(t.to_string());
                }
                cur.clear();
            }
            '>' => in_tag = false,
            _ if !in_tag => cur.push(ch),
            _ => {}
        }
    }
    let t = cur.trim();
    if !t.is_empty() {
        lines.push(t.to_string());
    }
    lines
}

fn pdf_escape(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '(' => "\\(".to_string(),
            ')' => "\\)".to_string(),
            '\\' => "\\\\".to_string(),
            c if c.is_ascii() => c.to_string(),
            _ => "?".to_string(),
        })
        .collect()
}

pub fn render_html_to_pdf(html: &str, opts: &RenderOptions) -> Result<PdfArtifact, RenderError> {
    let chunks: Vec<&str> = html.split("class=\"pb\"").collect();
    let mut page_texts: Vec<Vec<String>> = chunks.into_iter().map(strip_html_to_lines).collect();
    if page_texts.is_empty() {
        page_texts.push(vec![]);
    }
    let page_count = page_texts.len();
    let extracted_text = page_texts
        .iter()
        .flat_map(|p| p.iter().cloned())
        .collect::<Vec<_>>()
        .join("\n");

    // Minimal structurally valid PDF 1.4 writer (multi-page)
    let mut pdf = Vec::<u8>::new();
    let mut offsets = Vec::<usize>::new();
    pdf.extend_from_slice(b"%PDF-1.4\n");

    // Object 1: Catalog, Object 2: Pages, Object 3: Helvetica Font
    // Per page i: Page obj = 4 + 2*i, Content obj = 5 + 2*i
    let kids: String = (0..page_count)
        .map(|i| format!("{} 0 R", 4 + 2 * i))
        .collect::<Vec<_>>()
        .join(" ");

    let mut write_obj = |id: usize, body: &str| {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{id} 0 obj\n{body}\nendobj\n").as_bytes());
    };

    write_obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
    write_obj(
        2,
        &format!("<< /Type /Pages /Kids [ {kids} ] /Count {page_count} >>"),
    );
    write_obj(3, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");

    for (i, lines) in page_texts.iter().enumerate() {
        let page_id = 4 + 2 * i;
        let content_id = 5 + 2 * i;
        let mut stream = String::from("BT /F1 11 Tf 56 780 Td 15 TL\n");
        for line in lines {
            stream.push_str(&format!("({}) Tj T*\n", pdf_escape(line)));
        }
        stream.push_str("ET\n");
        write_obj(
            page_id,
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F1 3 0 R >> >> /Contents {content_id} 0 R >>",
                opts.width_pt, opts.height_pt
            ),
        );
        write_obj(
            content_id,
            &format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()),
        );
    }

    let xref_pos = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes(),
    );
    for off in &offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );

    Ok(PdfArtifact {
        bytes: pdf,
        page_count,
        extracted_text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn produces_valid_pdf_header_and_pages() {
        let art = render_html_to_pdf(
            "<h1>Invoice</h1><div class=\"pb\"><h2>Page 2</h2></div>",
            &RenderOptions::default(),
        )
        .expect("ok");
        assert!(art.bytes.starts_with(b"%PDF-1.4"));
        assert_eq!(art.page_count, 2);
        assert!(art.extracted_text.contains("Invoice"));
    }

    proptest! {
        #[test]
        fn always_starts_with_pdf_magic(html in ".*") {
            let art = render_html_to_pdf(&html, &RenderOptions::default()).expect("ok");
            prop_assert!(art.bytes.starts_with(b"%PDF-1.4"));
            prop_assert!(art.page_count >= 1);
        }
    }
}
