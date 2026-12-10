//! Pure-Rust, `#![forbid(unsafe_code)]` CommonMark / GFM Markdown to HTML converter
//! and Gotenberg `POST /forms/chromium/convert/markdown` template renderer.
//!
//! Zero external crates, zero panics, 100% deterministic HTML output supporting:
//! - ATX (`#`–`######`) and Setext (`===` / `---`) headings with slug `id` attributes
//! - Paragraphs and hard line breaks (`  \n` / `\\\n`)
//! - Fenced code blocks (` ``` ` / `~~~`) with language classes
//! - Blockquotes (`> ...`)
//! - Unordered (`-`, `*`, `+`), ordered (`1.`), and GFM task lists (`- [x]` / `- [ ]`)
//! - GFM pipe tables with column alignment (`:---`, `:---:`, `---:`)
//! - Horizontal rules (`---`, `***`, `___`)
//! - Inline bold, italic, bold+italic, strikethrough (`~~`), inline code, links, images, and autolinks
//! - Gotenberg `{{ toHTML "file.md" }}` template interpolation

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::{
    render_html_to_pdf, render_html_to_pdf_with_cache, FontCache, PdfArtifact, RenderError,
    RenderOptions,
};

fn escape_html_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_html_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn sanitize_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("javascript:") || lower.starts_with("vbscript:") {
        "#".to_string()
    } else {
        escape_html_attr(trimmed)
    }
}

fn slugify(heading: &str) -> String {
    let mut out = String::with_capacity(heading.len());
    let mut prev_dash = false;
    for ch in heading.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if (ch.is_whitespace() || ch == '-' || ch == '_') && !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn is_horizontal_rule(line: &str) -> bool {
    let t = line.trim();
    if t.len() < 3 {
        return false;
    }
    let mut marker: Option<char> = None;
    let mut count = 0usize;
    for ch in t.chars() {
        if ch == ' ' || ch == '\t' {
            continue;
        }
        match ch {
            '-' | '*' | '_' => {
                if let Some(m) = marker {
                    if m != ch {
                        return false;
                    }
                } else {
                    marker = Some(ch);
                }
                count += 1;
            }
            _ => return false,
        }
    }
    count >= 3
}

fn parse_atx_heading(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_start();
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = trimmed.get(hashes..)?;
    if !rest.is_empty() && !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let content = rest.trim().trim_end_matches('#').trim_end();
    Some((hashes, content))
}

fn parse_fence_open(line: &str) -> Option<(u8, usize, String)> {
    let trimmed = line.trim_start();
    let first = *trimmed.as_bytes().first()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let count = trimmed.bytes().take_while(|&b| b == first).count();
    if count < 3 {
        return None;
    }
    let info = trimmed
        .get(count..)
        .unwrap_or("")
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string();
    Some((first, count, info))
}

fn is_fence_close(line: &str, ch: u8, min_len: usize) -> bool {
    let trimmed = line.trim();
    let count = trimmed.bytes().take_while(|&b| b == ch).count();
    count >= min_len && count == trimmed.len()
}

fn parse_unordered_item(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let first = *trimmed.as_bytes().first()?;
    if !matches!(first, b'-' | b'*' | b'+') {
        return None;
    }
    let rest = trimmed.get(1..)?;
    if rest.starts_with(' ') || rest.starts_with('\t') {
        Some(rest.trim_start())
    } else {
        None
    }
}

fn parse_ordered_item(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 9 {
        return None;
    }
    let after = trimmed.get(digits..)?;
    let sep = *after.as_bytes().first()?;
    if sep != b'.' && sep != b')' {
        return None;
    }
    let rest = after.get(1..)?;
    if rest.starts_with(' ') || rest.starts_with('\t') {
        Some(rest.trim_start())
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableAlign {
    Default,
    Left,
    Center,
    Right,
}

fn split_table_cells(line: &str) -> Vec<String> {
    let mut s = line.trim();
    if let Some(stripped) = s.strip_prefix('|') {
        s = stripped;
    }
    if let Some(stripped) = s.strip_suffix('|') {
        s = stripped;
    }
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut escaped = false;
    for ch in s.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '|' {
            cells.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    cells.push(cur.trim().to_string());
    cells
}

fn parse_table_separator(line: &str) -> Option<Vec<TableAlign>> {
    if !line.contains('|') && !line.contains('-') {
        return None;
    }
    let cells = split_table_cells(line);
    if cells.is_empty() {
        return None;
    }
    let mut aligns = Vec::with_capacity(cells.len());
    for cell in &cells {
        let c = cell.trim();
        if c.is_empty() {
            return None;
        }
        let left_colon = c.starts_with(':');
        let right_colon = c.ends_with(':');
        let inner = c.strip_prefix(':').unwrap_or(c);
        let inner = inner.strip_suffix(':').unwrap_or(inner);
        if inner.is_empty() || !inner.bytes().all(|b| b == b'-') {
            return None;
        }
        let align = match (left_colon, right_colon) {
            (true, true) => TableAlign::Center,
            (true, false) => TableAlign::Left,
            (false, true) => TableAlign::Right,
            (false, false) => TableAlign::Default,
        };
        aligns.push(align);
    }
    Some(aligns)
}

fn render_inline(src: &str) -> String {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len + 16);
    let mut i = 0usize;

    while i < len {
        let Some(&b) = bytes.get(i) else { break };

        // Backslash escape for ASCII punctuation.
        if b == b'\\' {
            if let Some(&nxt) = bytes.get(i + 1) {
                if nxt.is_ascii_punctuation() {
                    let s = src.get(i + 1..i + 2).unwrap_or("");
                    out.push_str(&escape_html_text(s));
                    i += 2;
                    continue;
                }
            }
        }

        // Inline code span: `...` or ``...``
        if b == b'`' {
            let ticks = bytes[i..].iter().take_while(|&&c| c == b'`').count();
            let rest = src.get(i + ticks..).unwrap_or("");
            let closing = "`".repeat(ticks);
            if let Some(end_rel) = rest.find(&closing) {
                let code_raw = rest.get(..end_rel).unwrap_or("");
                let code = if code_raw.len() >= 2
                    && code_raw.starts_with(' ')
                    && code_raw.ends_with(' ')
                    && !code_raw.trim().is_empty()
                {
                    code_raw.get(1..code_raw.len() - 1).unwrap_or(code_raw)
                } else {
                    code_raw
                };
                out.push_str("<code>");
                out.push_str(&escape_html_text(code));
                out.push_str("</code>");
                i += ticks + end_rel + ticks;
                continue;
            }
        }

        // Image: ![alt](url)
        if b == b'!' && bytes.get(i + 1) == Some(&b'[') {
            if let Some((alt, url, consumed)) = parse_link_or_image(src.get(i + 1..).unwrap_or(""))
            {
                let safe_url = sanitize_url(url);
                let safe_alt = escape_html_attr(alt);
                let _ = write!(out, "<img src=\"{safe_url}\" alt=\"{safe_alt}\">");
                i += 1 + consumed;
                continue;
            }
        }

        // Link: [label](url)
        if b == b'[' {
            if let Some((label, url, consumed)) = parse_link_or_image(src.get(i..).unwrap_or("")) {
                let safe_url = sanitize_url(url);
                let inner = render_inline(label);
                let _ = write!(out, "<a href=\"{safe_url}\">{inner}</a>");
                i += consumed;
                continue;
            }
        }

        // Autolink: <https://...> or <mailto:...>
        if b == b'<' {
            let rest = src.get(i + 1..).unwrap_or("");
            if let Some(gt) = rest.find('>') {
                let candidate = rest.get(..gt).unwrap_or("");
                if !candidate.contains(char::is_whitespace)
                    && (candidate.starts_with("http://")
                        || candidate.starts_with("https://")
                        || candidate.starts_with("mailto:"))
                {
                    let safe_url = sanitize_url(candidate);
                    let display =
                        escape_html_text(candidate.strip_prefix("mailto:").unwrap_or(candidate));
                    let _ = write!(out, "<a href=\"{safe_url}\">{display}</a>");
                    i += 1 + gt + 1;
                    continue;
                }
            }
        }

        // Bold + italic: ***...***
        if bytes.get(i..i + 3) == Some(b"***") {
            let rest = src.get(i + 3..).unwrap_or("");
            if let Some(end_rel) = rest.find("***") {
                if end_rel > 0 {
                    let inner = render_inline(rest.get(..end_rel).unwrap_or(""));
                    out.push_str("<strong><em>");
                    out.push_str(&inner);
                    out.push_str("</em></strong>");
                    i += 3 + end_rel + 3;
                    continue;
                }
            }
        }

        // Bold: **...** or __...__
        if bytes.get(i..i + 2) == Some(b"**") || bytes.get(i..i + 2) == Some(b"__") {
            let delim = src.get(i..i + 2).unwrap_or("**");
            let rest = src.get(i + 2..).unwrap_or("");
            if let Some(end_rel) = rest.find(delim) {
                if end_rel > 0 {
                    let inner = render_inline(rest.get(..end_rel).unwrap_or(""));
                    out.push_str("<strong>");
                    out.push_str(&inner);
                    out.push_str("</strong>");
                    i += 2 + end_rel + 2;
                    continue;
                }
            }
        }

        // Strikethrough: ~~...~~
        if bytes.get(i..i + 2) == Some(b"~~") {
            let rest = src.get(i + 2..).unwrap_or("");
            if let Some(end_rel) = rest.find("~~") {
                if end_rel > 0 {
                    let inner = render_inline(rest.get(..end_rel).unwrap_or(""));
                    out.push_str("<del>");
                    out.push_str(&inner);
                    out.push_str("</del>");
                    i += 2 + end_rel + 2;
                    continue;
                }
            }
        }

        // Italic: *...* or _..._ (avoid matching intraword underscores like `foo_bar_baz`)
        if b == b'*' || b == b'_' {
            let prev_is_alnum =
                i > 0 && bytes.get(i - 1).is_some_and(|&p| p.is_ascii_alphanumeric());
            let next_is_ws = bytes
                .get(i + 1)
                .is_none_or(|&n| n.is_ascii_whitespace() || n == b);
            if !(b == b'_' && prev_is_alnum) && !next_is_ws {
                let delim = if b == b'*' { '*' } else { '_' };
                let rest = src.get(i + 1..).unwrap_or("");
                if let Some(end_rel) = find_closing_emph(rest, delim) {
                    if end_rel > 0 {
                        let inner = render_inline(rest.get(..end_rel).unwrap_or(""));
                        out.push_str("<em>");
                        out.push_str(&inner);
                        out.push_str("</em>");
                        i += 1 + end_rel + 1;
                        continue;
                    }
                }
            }
        }

        // Regular UTF-8 character.
        let ch = src.get(i..).and_then(|s| s.chars().next()).unwrap_or(' ');
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
        i += ch.len_utf8();
    }

    out
}

fn find_closing_emph(rest: &str, delim: char) -> Option<usize> {
    let bytes = rest.as_bytes();
    let d_byte = delim as u8;
    let mut i = 0usize;
    while let Some(&b) = bytes.get(i) {
        if b == b'\\' {
            i += 2;
            continue;
        }
        if b == d_byte {
            let prev_ws = i > 0 && bytes.get(i - 1).is_some_and(u8::is_ascii_whitespace);
            let next_alnum =
                d_byte == b'_' && bytes.get(i + 1).is_some_and(u8::is_ascii_alphanumeric);
            if !prev_ws && !next_alnum && bytes.get(i + 1) != Some(&d_byte) {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn parse_link_or_image(s: &str) -> Option<(&str, &str, usize)> {
    if !s.starts_with('[') {
        return None;
    }
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut close_bracket = None;
    let mut i = 0usize;
    while let Some(&b) = bytes.get(i) {
        if b == b'\\' {
            i += 2;
            continue;
        }
        match b {
            b'[' => depth += 1,
            b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close_bracket = Some(i);
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let cb = close_bracket?;
    if bytes.get(cb + 1) != Some(&b'(') {
        return None;
    }
    let url_start = cb + 2;
    let mut p_depth = 1usize;
    let mut j = url_start;
    let mut close_paren = None;
    while let Some(&b) = bytes.get(j) {
        if b == b'\\' {
            j += 2;
            continue;
        }
        match b {
            b'(' => p_depth += 1,
            b')' => {
                p_depth = p_depth.saturating_sub(1);
                if p_depth == 0 {
                    close_paren = Some(j);
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    let cp = close_paren?;
    let label = s.get(1..cb)?;
    let url_raw = s.get(url_start..cp)?.trim();
    // Strip optional title `"..."` after whitespace in `(url "title")`.
    let url = url_raw
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_start_matches('<')
        .trim_end_matches('>');
    Some((label, url, cp + 1))
}

fn render_paragraph_lines(lines: &[&str]) -> String {
    let mut out = String::new();
    for (idx, &line) in lines.iter().enumerate() {
        let hard_break = line.ends_with("  ") || line.ends_with('\\');
        let cleaned = if let Some(s) = line.strip_suffix('\\') {
            s
        } else {
            line.trim_end()
        };
        out.push_str(&render_inline(cleaned.trim_start()));
        if idx + 1 < lines.len() {
            if hard_break {
                out.push_str("<br>\n");
            } else {
                out.push('\n');
            }
        }
    }
    out
}

/// Convert CommonMark / GFM Markdown text into deterministic HTML fragment markup.
pub fn markdown_to_html(md: &str) -> String {
    let normalized = md.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut out = String::with_capacity(md.len().saturating_mul(2).max(128));
    let mut i = 0usize;

    while i < lines.len() {
        let line = lines.get(i).copied().unwrap_or("");
        if line.trim().is_empty() {
            i += 1;
            continue;
        }

        // Fenced code block
        if let Some((fence_ch, fence_len, lang)) = parse_fence_open(line) {
            i += 1;
            let mut code = String::new();
            while i < lines.len() {
                let cur = lines.get(i).copied().unwrap_or("");
                if is_fence_close(cur, fence_ch, fence_len) {
                    i += 1;
                    break;
                }
                code.push_str(cur);
                code.push('\n');
                i += 1;
            }
            if lang.is_empty() {
                out.push_str("<pre><code>");
            } else {
                let _ = write!(
                    out,
                    "<pre><code class=\"language-{}\">",
                    escape_html_attr(&lang)
                );
            }
            out.push_str(&escape_html_text(&code));
            out.push_str("</code></pre>\n");
            continue;
        }

        // ATX heading
        if let Some((level, content)) = parse_atx_heading(line) {
            let slug = slugify(content);
            if slug.is_empty() {
                let _ = writeln!(out, "<h{level}>{}</h{level}>", render_inline(content));
            } else {
                let _ = writeln!(
                    out,
                    "<h{level} id=\"{}\">{}</h{level}>",
                    escape_html_attr(&slug),
                    render_inline(content)
                );
            }
            i += 1;
            continue;
        }

        // Horizontal rule
        if is_horizontal_rule(line) {
            out.push_str("<hr>\n");
            i += 1;
            continue;
        }

        // Blockquote
        if line.trim_start().starts_with('>') {
            let mut quote_lines = Vec::new();
            while i < lines.len() {
                let cur = lines.get(i).copied().unwrap_or("");
                let trimmed = cur.trim_start();
                if let Some(rest) = trimmed.strip_prefix('>') {
                    quote_lines.push(rest.strip_prefix(' ').unwrap_or(rest));
                    i += 1;
                } else {
                    break;
                }
            }
            let inner = markdown_to_html(&quote_lines.join("\n"));
            out.push_str("<blockquote>\n");
            out.push_str(&inner);
            out.push_str("</blockquote>\n");
            continue;
        }

        // GFM pipe table (header row + separator row)
        if line.contains('|') {
            if let Some(next_line) = lines.get(i + 1).copied() {
                if let Some(aligns) = parse_table_separator(next_line) {
                    let headers = split_table_cells(line);
                    i += 2;
                    out.push_str("<table>\n<thead>\n<tr>");
                    for (ci, h) in headers.iter().enumerate() {
                        let align_attr =
                            match aligns.get(ci).copied().unwrap_or(TableAlign::Default) {
                                TableAlign::Left => " style=\"text-align: left\"",
                                TableAlign::Center => " style=\"text-align: center\"",
                                TableAlign::Right => " style=\"text-align: right\"",
                                TableAlign::Default => "",
                            };
                        let _ = write!(out, "<th{align_attr}>{}</th>", render_inline(h));
                    }
                    out.push_str("</tr>\n</thead>\n<tbody>\n");
                    while i < lines.len() {
                        let cur = lines.get(i).copied().unwrap_or("");
                        if cur.trim().is_empty() || !cur.contains('|') {
                            break;
                        }
                        let row_cells = split_table_cells(cur);
                        out.push_str("<tr>");
                        let ncols = headers.len().max(row_cells.len());
                        for ci in 0..ncols {
                            let align_attr =
                                match aligns.get(ci).copied().unwrap_or(TableAlign::Default) {
                                    TableAlign::Left => " style=\"text-align: left\"",
                                    TableAlign::Center => " style=\"text-align: center\"",
                                    TableAlign::Right => " style=\"text-align: right\"",
                                    TableAlign::Default => "",
                                };
                            let val = row_cells.get(ci).map(String::as_str).unwrap_or("");
                            let _ = write!(out, "<td{align_attr}>{}</td>", render_inline(val));
                        }
                        out.push_str("</tr>\n");
                        i += 1;
                    }
                    out.push_str("</tbody>\n</table>\n");
                    continue;
                }
            }
        }

        // Unordered list (including GFM task checkboxes `- [x]` / `- [ ]`)
        if parse_unordered_item(line).is_some() {
            out.push_str("<ul>\n");
            while i < lines.len() {
                let cur = lines.get(i).copied().unwrap_or("");
                if let Some(item) = parse_unordered_item(cur) {
                    if let Some(rest) = item
                        .strip_prefix("[x] ")
                        .or_else(|| item.strip_prefix("[X] "))
                    {
                        let _ = writeln!(
                            out,
                            "<li class=\"task-item\">&#9745; {}</li>",
                            render_inline(rest)
                        );
                    } else if let Some(rest) = item.strip_prefix("[ ] ") {
                        let _ = writeln!(
                            out,
                            "<li class=\"task-item\">&#9744; {}</li>",
                            render_inline(rest)
                        );
                    } else {
                        let _ = writeln!(out, "<li>{}</li>", render_inline(item));
                    }
                    i += 1;
                } else {
                    break;
                }
            }
            out.push_str("</ul>\n");
            continue;
        }

        // Ordered list
        if parse_ordered_item(line).is_some() {
            out.push_str("<ol>\n");
            while i < lines.len() {
                let cur = lines.get(i).copied().unwrap_or("");
                if let Some(item) = parse_ordered_item(cur) {
                    let _ = writeln!(out, "<li>{}</li>", render_inline(item));
                    i += 1;
                } else {
                    break;
                }
            }
            out.push_str("</ol>\n");
            continue;
        }

        // Setext heading (`Title\n===` or `Title\n---`)
        if let Some(next_line) = lines.get(i + 1).copied() {
            let nt = next_line.trim();
            if nt.len() >= 2 && nt.bytes().all(|b| b == b'=') {
                let content = line.trim();
                let slug = slugify(content);
                if slug.is_empty() {
                    let _ = writeln!(out, "<h1>{}</h1>", render_inline(content));
                } else {
                    let _ = writeln!(
                        out,
                        "<h1 id=\"{}\">{}</h1>",
                        escape_html_attr(&slug),
                        render_inline(content)
                    );
                }
                i += 2;
                continue;
            }
            if nt.len() >= 2 && nt.bytes().all(|b| b == b'-') {
                let content = line.trim();
                let slug = slugify(content);
                if slug.is_empty() {
                    let _ = writeln!(out, "<h2>{}</h2>", render_inline(content));
                } else {
                    let _ = writeln!(
                        out,
                        "<h2 id=\"{}\">{}</h2>",
                        escape_html_attr(&slug),
                        render_inline(content)
                    );
                }
                i += 2;
                continue;
            }
        }

        // Paragraph: consume contiguous plain lines until blank line or block starter.
        let mut para_lines = vec![line];
        i += 1;
        while i < lines.len() {
            let cur = lines.get(i).copied().unwrap_or("");
            if cur.trim().is_empty()
                || parse_atx_heading(cur).is_some()
                || parse_fence_open(cur).is_some()
                || is_horizontal_rule(cur)
                || cur.trim_start().starts_with('>')
                || parse_unordered_item(cur).is_some()
                || parse_ordered_item(cur).is_some()
            {
                break;
            }
            para_lines.push(cur);
            i += 1;
        }
        let _ = writeln!(out, "<p>{}</p>", render_paragraph_lines(&para_lines));
    }

    out
}

/// Interpolate Gotenberg `{{ toHTML "file.md" }}` template expressions in `template_html`
/// using the supplied map of Markdown filenames (`file.md` -> Markdown source).
pub fn apply_gotenberg_markdown_template(
    template_html: &str,
    md_files: &BTreeMap<String, String>,
) -> String {
    let mut out = String::with_capacity(template_html.len() + 256);
    let mut rest = template_html;
    while let Some(open) = rest.find("{{") {
        out.push_str(rest.get(..open).unwrap_or(""));
        let after_open = rest.get(open + 2..).unwrap_or("");
        let Some(close) = after_open.find("}}") else {
            out.push_str(rest.get(open..).unwrap_or(""));
            return out;
        };
        let expr = after_open.get(..close).unwrap_or("").trim();
        let replaced = if let Some(arg) = expr
            .strip_prefix("toHTML")
            .or_else(|| expr.strip_prefix("toHtml"))
        {
            let fname = arg.trim().trim_matches('"').trim_matches('\'').trim();
            md_files
                .get(fname)
                .or_else(|| {
                    let base = fname.rsplit('/').next().unwrap_or(fname);
                    md_files
                        .iter()
                        .find(|(k, _)| k.rsplit('/').next().unwrap_or(k.as_str()) == base)
                        .map(|(_, v)| v)
                })
                .map(|md_src| markdown_to_html(md_src))
        } else {
            None
        };
        if let Some(html_frag) = replaced {
            out.push_str(&html_frag);
        } else {
            out.push_str("{{");
            out.push_str(after_open.get(..close).unwrap_or(""));
            out.push_str("}}");
        }
        rest = after_open.get(close + 2..).unwrap_or("");
    }
    out.push_str(rest);
    out
}

/// Wrap converted Markdown HTML in a clean, print-ready A4 HTML document.
pub fn wrap_markdown_html_document(body_html: &str, title: Option<&str>) -> String {
    let safe_title = escape_html_text(title.unwrap_or("Document"));
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>{safe_title}</title>
<style>
@page {{ size: A4; margin: 18mm; }}
* {{ box-sizing: border-box; }}
body {{
  font-family: "Liberation Sans", "DejaVu Sans", Arial, sans-serif;
  font-size: 10pt;
  line-height: 1.5;
  color: #1f2937;
  margin: 0;
}}
h1, h2, h3, h4 {{
  color: #0f172a;
  margin-top: 14pt;
  margin-bottom: 6pt;
  line-height: 1.25;
  break-after: avoid;
}}
h1 {{ font-size: 18pt; border-bottom: 1.5pt solid #e2e8f0; padding-bottom: 4pt; margin-top: 0; }}
h2 {{ font-size: 13.5pt; border-bottom: 0.75pt solid #e2e8f0; padding-bottom: 3pt; }}
h3 {{ font-size: 11.5pt; }}
p {{ margin: 0 0 8pt 0; }}
a {{ color: #1d4ed8; text-decoration: none; }}
code {{
  font-family: "Liberation Mono", "DejaVu Sans Mono", monospace;
  font-size: 8.8pt;
  background: #f1f5f9;
  padding: 1pt 3pt;
  border-radius: 2pt;
}}
pre {{
  background: #f8fafc;
  border: 0.75pt solid #cbd5e1;
  border-radius: 3pt;
  padding: 8pt 10pt;
  margin: 8pt 0;
  white-space: pre-wrap;
  break-inside: avoid;
}}
pre code {{ background: transparent; padding: 0; font-size: 8.5pt; }}
blockquote {{
  margin: 8pt 0;
  padding: 6pt 10pt;
  border-left: 3pt solid #3b82f6;
  background: #eff6ff;
  color: #1e3a8a;
}}
blockquote p:last-child {{ margin-bottom: 0; }}
ul, ol {{ margin: 4pt 0 8pt 0; padding-left: 18pt; }}
li {{ margin-bottom: 3pt; }}
table {{
  width: 100%;
  border-collapse: collapse;
  margin: 10pt 0;
  font-size: 9.2pt;
}}
th, td {{
  border: 0.75pt solid #cbd5e1;
  padding: 5pt 7pt;
}}
th {{ background: #f1f5f9; font-weight: 700; color: #0f172a; }}
hr {{ border: none; border-top: 1pt solid #cbd5e1; margin: 12pt 0; }}
</style>
</head>
<body>
{body_html}
</body>
</html>
"#
    )
}

/// Convert Markdown directly into a deterministic PDF 1.7 document.
pub fn render_markdown_to_pdf(
    markdown: &str,
    template_html: Option<&str>,
    opts: &RenderOptions,
) -> Result<PdfArtifact, RenderError> {
    let html = match template_html {
        Some(tpl) => {
            let mut map = BTreeMap::new();
            map.insert("file.md".to_string(), markdown.to_string());
            map.insert("content.md".to_string(), markdown.to_string());
            apply_gotenberg_markdown_template(tpl, &map)
        }
        None => wrap_markdown_html_document(&markdown_to_html(markdown), None),
    };
    render_html_to_pdf(&html, opts)
}

/// Convert Markdown into a PDF 1.7 document reusing an existing [`FontCache`].
pub fn render_markdown_to_pdf_with_cache(
    markdown: &str,
    template_html: Option<&str>,
    opts: &RenderOptions,
    cache: &FontCache,
) -> Result<PdfArtifact, RenderError> {
    let html = match template_html {
        Some(tpl) => {
            let mut map = BTreeMap::new();
            map.insert("file.md".to_string(), markdown.to_string());
            map.insert("content.md".to_string(), markdown.to_string());
            apply_gotenberg_markdown_template(tpl, &map)
        }
        None => wrap_markdown_html_document(&markdown_to_html(markdown), None),
    };
    render_html_to_pdf_with_cache(&html, opts, cache)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_gfm_markdown_headings_tables_lists_code_and_inline() {
        let md = "# Release Notes\n\n\
                  Welcome to **html-css-pdf-rs** with *pure Rust* and `zero unsafe`.\n\n\
                  > Deterministic PDF 1.7 output.\n\n\
                  - [x] PDF/A-3b preflight\n\
                  - [ ] Next milestone\n\n\
                  | Feature | Status | Score |\n\
                  | :--- | :---: | ---: |\n\
                  | Split | Ready | 100 |\n\
                  | Encrypt | Ready | 100 |\n\n\
                  ```rust\n\
                  let x = 1 < 2;\n\
                  ```\n";
        let html = markdown_to_html(md);
        assert!(html.contains("<h1 id=\"release-notes\">Release Notes</h1>"));
        assert!(html.contains("<strong>html-css-pdf-rs</strong>"));
        assert!(html.contains("<em>pure Rust</em>"));
        assert!(html.contains("<code>zero unsafe</code>"));
        assert!(html.contains("<blockquote>"));
        assert!(html.contains("&#9745; PDF/A-3b preflight"));
        assert!(html.contains("&#9744; Next milestone"));
        assert!(html.contains("<table>"));
        assert!(html.contains("text-align: right"));
        assert!(
            html.contains("<pre><code class=\"language-rust\">let x = 1 &lt; 2;\n</code></pre>")
        );
    }

    #[test]
    fn interpolates_gotenberg_tohtml_template() {
        let tpl = "<html><body><main>{{ toHTML \"intro.md\" }}</main><footer>{{ toHTML \"footer.md\" }}</footer></body></html>";
        let mut files = BTreeMap::new();
        files.insert("intro.md".to_string(), "# Hello\n\nWorld".to_string());
        files.insert("footer.md".to_string(), "*End*".to_string());
        let out = apply_gotenberg_markdown_template(tpl, &files);
        assert!(out.contains("<h1 id=\"hello\">Hello</h1>"));
        assert!(out.contains("<p>World</p>"));
        assert!(out.contains("<p><em>End</em></p>"));
    }

    #[test]
    fn sanitizes_javascript_urls_in_markdown() {
        let html = markdown_to_html("[click](javascript:alert(1))");
        assert!(html.contains("href=\"#\""));
        assert!(!html.contains("javascript:"));
    }

    #[test]
    fn renders_markdown_to_valid_pdf_deterministically() {
        let md = "# API Reference\n\n## Endpoints\n\n1. `/forms/pdfengines/split`\n2. `/forms/pdfengines/encrypt`\n3. `/forms/chromium/convert/markdown`\n";
        let a1 = render_markdown_to_pdf(md, None, &RenderOptions::default()).expect("md pdf 1");
        let a2 = render_markdown_to_pdf(md, None, &RenderOptions::default()).expect("md pdf 2");
        assert_eq!(a1.bytes, a2.bytes);
        assert_eq!(a1.page_count, 1);
        assert!(a1.extracted_text.contains("API Reference"));
        assert!(a1.extracted_text.contains("/forms/pdfengines/split"));
    }
}
