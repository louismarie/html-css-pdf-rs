//! HTML5-flavoured tokenizer and tree builder.
//!
//! This is not a full WHATWG parser, but it implements the parts that matter
//! for real documents: implied `<html>`/`<head>`/`<body>`, void elements,
//! raw-text elements (`<style>`, `<script>`, `<title>`, `<textarea>`),
//! comments/doctype, character references, implied end tags for `p`, `li`,
//! table parts and headings, implicit `<tbody>`/`<tr>` insertion and a
//! bounded nesting depth (deeply nested input is flattened instead of
//! overflowing the stack).

use crate::entities;

pub type NodeId = usize;

/// Maximum element nesting depth; deeper elements become siblings.
pub const MAX_DEPTH: usize = 192;

#[derive(Debug, Clone, PartialEq)]
pub enum NodeData {
    Document,
    Element {
        name: String,
        attrs: Vec<(String, String)>,
    },
    Text(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub data: NodeData,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DocumentMeta {
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub nodes: Vec<Node>,
    pub html: NodeId,
    pub head: NodeId,
    pub body: NodeId,
    /// Contents of every `<style>` element, in document order.
    pub styles: Vec<String>,
    pub title: Option<String>,
    /// Extracted `<meta name="author|subject|keywords">` document metadata.
    pub meta: DocumentMeta,
    /// True when no `<!doctype ...>` declaration was encountered (HTML5 Quirks Mode).
    pub quirks_mode: bool,
    /// Per-node element-sibling index used by selector matching in O(1):
    /// `(1-based position among element siblings, position from the end, previous element
    /// sibling)`. Filled by [`parse`]; empty for hand-built documents (callers fall back to
    /// scanning).
    pub sibling_info: Vec<SiblingInfo>,
}

/// Precomputed element-sibling position of a node (see [`Document::sibling_info`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SiblingInfo {
    /// 1-based index among element siblings (`:nth-child`).
    pub index: u32,
    /// 1-based index counted from the last element sibling (`:nth-last-child`).
    pub index_from_end: u32,
    /// Previous element sibling (`+` / `~` combinators).
    pub prev_element: Option<NodeId>,
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

const RAW_TEXT: &[&str] = &["style", "script", "title", "textarea", "xmp", "noscript"];

const HEAD_ONLY: &[&str] = &[
    "meta", "title", "style", "link", "base", "script", "noscript",
];

/// Start tags that implicitly close an open `<p>`.
const CLOSES_P: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "div",
    "dl",
    "fieldset",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
];

pub fn is_void(name: &str) -> bool {
    VOID.contains(&name)
}

impl Document {
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id)
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        self.nodes.get(id).map_or(&[], |n| n.children.as_slice())
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes.get(id).and_then(|n| n.parent)
    }

    pub fn element_name(&self, id: NodeId) -> Option<&str> {
        match self.nodes.get(id).map(|n| &n.data) {
            Some(NodeData::Element { name, .. }) => Some(name.as_str()),
            _ => None,
        }
    }

    pub fn text(&self, id: NodeId) -> Option<&str> {
        match self.nodes.get(id).map(|n| &n.data) {
            Some(NodeData::Text(t)) => Some(t.as_str()),
            _ => None,
        }
    }

    pub fn attr(&self, id: NodeId, attr: &str) -> Option<&str> {
        match self.nodes.get(id).map(|n| &n.data) {
            Some(NodeData::Element { attrs, .. }) => attrs
                .iter()
                .find(|(k, _)| k == attr)
                .map(|(_, v)| v.as_str()),
            _ => None,
        }
    }

    pub fn has_class(&self, id: NodeId, class: &str) -> bool {
        self.attr(id, "class")
            .is_some_and(|c| c.split_ascii_whitespace().any(|x| x == class))
    }

    /// Element children only (skipping text).
    /// Element-sibling position of `id`: `(index, index_from_end, prev_element_sibling)`.
    /// O(1) when [`Document::sibling_info`] is populated, O(siblings) otherwise.
    pub fn sibling_position(&self, id: NodeId) -> SiblingInfo {
        if let Some(info) = self.sibling_info.get(id) {
            if info.index > 0 {
                return *info;
            }
        }
        let Some(parent) = self.parent(id) else {
            return SiblingInfo {
                index: 1,
                index_from_end: 1,
                prev_element: None,
            };
        };
        let mut index = 0u32;
        let mut total = 0u32;
        let mut prev = None;
        let mut last_elem = None;
        for c in self.element_children(parent) {
            total = total.saturating_add(1);
            if c == id {
                index = total;
                prev = last_elem;
            }
            last_elem = Some(c);
        }
        SiblingInfo {
            index: index.max(1),
            index_from_end: total.saturating_sub(index).saturating_add(1),
            prev_element: prev,
        }
    }

    fn build_sibling_info(&mut self) {
        let mut info = vec![SiblingInfo::default(); self.nodes.len()];
        for node in &self.nodes {
            let elems: Vec<NodeId> = node
                .children
                .iter()
                .copied()
                .filter(|c| self.element_name(*c).is_some())
                .collect();
            let total = u32::try_from(elems.len()).unwrap_or(u32::MAX);
            let mut prev = None;
            for (i, c) in elems.iter().enumerate() {
                let index = u32::try_from(i).unwrap_or(u32::MAX).saturating_add(1);
                if let Some(slot) = info.get_mut(*c) {
                    *slot = SiblingInfo {
                        index,
                        index_from_end: total.saturating_sub(index).saturating_add(1),
                        prev_element: prev,
                    };
                }
                prev = Some(*c);
            }
        }
        if let Some(root) = info.get_mut(self.html) {
            if root.index == 0 {
                root.index = 1;
                root.index_from_end = 1;
            }
        }
        self.sibling_info = info;
    }

    pub fn element_children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.children(id)
            .iter()
            .copied()
            .filter(move |c| self.element_name(*c).is_some())
    }

    /// Concatenated descendant text (used by tests and the title).
    pub fn text_content(&self, id: NodeId) -> String {
        let mut out = String::new();
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            if let Some(t) = self.text(n) {
                out.push_str(t);
            }
            for c in self.children(n).iter().rev() {
                stack.push(*c);
            }
        }
        out
    }
}

#[derive(Debug)]
enum Token {
    Start {
        name: String,
        attrs: Vec<(String, String)>,
        self_closing: bool,
    },
    End {
        name: String,
    },
    Text(String),
}

struct Tokenizer<'a> {
    src: &'a str,
    pos: usize,
    saw_doctype: bool,
}

impl<'a> Tokenizer<'a> {
    fn new(src: &'a str) -> Self {
        let src = src.strip_prefix('\u{feff}').unwrap_or(src);
        Self {
            src,
            pos: 0,
            saw_doctype: false,
        }
    }

    fn rest(&self) -> &'a str {
        self.src.get(self.pos..).unwrap_or("")
    }

    fn starts_with_ci(hay: &str, needle: &str) -> bool {
        hay.len() >= needle.len()
            && hay
                .as_bytes()
                .iter()
                .zip(needle.as_bytes())
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
    }

    /// Read raw text until `</name` (case-insensitive).
    fn raw_text(&mut self, name: &str) -> String {
        let rest = self.rest();
        let bytes = rest.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes.get(i) == Some(&b'<')
                && bytes.get(i + 1) == Some(&b'/')
                && Self::starts_with_ci(rest.get(i + 2..).unwrap_or(""), name)
            {
                let text = rest.get(..i).unwrap_or("").to_string();
                self.pos += i;
                return text;
            }
            i += 1;
        }
        self.pos = self.src.len();
        rest.to_string()
    }

    fn next_token(&mut self) -> Option<Token> {
        loop {
            let rest = self.rest();
            if rest.is_empty() {
                return None;
            }
            if let Some(after) = rest.strip_prefix('<') {
                if let Some(c) = after.strip_prefix("!--") {
                    let end = c.find("-->").map_or(rest.len(), |e| 4 + e + 3);
                    self.pos += end;
                    continue;
                }
                if after.starts_with('!') || after.starts_with('?') {
                    if after.starts_with('!')
                        && Self::starts_with_ci(after.get(1..).unwrap_or(""), "doctype")
                    {
                        self.saw_doctype = true;
                    }
                    let end = rest.find('>').map_or(rest.len(), |e| e + 1);
                    self.pos += end;
                    continue;
                }
                if let Some(end_body) = after.strip_prefix('/') {
                    if end_body.starts_with(|c: char| c.is_ascii_alphabetic()) {
                        let close = rest.find('>').map_or(rest.len(), |e| e + 1);
                        let name: String = end_body
                            .chars()
                            .take_while(|c| !c.is_whitespace() && *c != '>' && *c != '/')
                            .collect::<String>()
                            .to_ascii_lowercase();
                        self.pos += close;
                        return Some(Token::End { name });
                    }
                    if end_body.starts_with('>') {
                        self.pos += 3;
                        continue;
                    }
                    // `</` followed by garbage: bogus comment.
                    let close = rest.find('>').map_or(rest.len(), |e| e + 1);
                    self.pos += close;
                    continue;
                }
                if after.starts_with(|c: char| c.is_ascii_alphabetic()) {
                    return Some(self.start_tag());
                }
                // A literal '<'.
                self.pos += 1;
                return Some(Token::Text("<".to_string()));
            }
            let end = rest.find('<').unwrap_or(rest.len());
            let text = rest.get(..end).unwrap_or("");
            self.pos += end;
            return Some(Token::Text(entities::decode(text)));
        }
    }

    fn start_tag(&mut self) -> Token {
        // self.rest() starts with '<' + alpha.
        let rest = self.rest();
        let mut chars = rest.char_indices().skip(1).peekable();
        let mut name = String::new();
        let mut end_idx = rest.len();
        while let Some(&(_, c)) = chars.peek() {
            if c.is_whitespace() || c == '>' || c == '/' {
                break;
            }
            name.push(c.to_ascii_lowercase());
            chars.next();
        }
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut self_closing = false;
        loop {
            // skip whitespace
            while let Some(&(_, c)) = chars.peek() {
                if c.is_whitespace() {
                    chars.next();
                } else {
                    break;
                }
            }
            let Some(&(i, c)) = chars.peek() else {
                break;
            };
            if c == '>' {
                end_idx = i + 1;
                break;
            }
            if c == '/' {
                chars.next();
                if let Some(&(j, '>')) = chars.peek() {
                    self_closing = true;
                    end_idx = j + 1;
                    break;
                }
                continue;
            }
            // attribute name
            let mut aname = String::new();
            while let Some(&(_, c)) = chars.peek() {
                if c.is_whitespace() || c == '=' || c == '>' || (c == '/' && !aname.is_empty()) {
                    break;
                }
                aname.push(c.to_ascii_lowercase());
                chars.next();
            }
            while let Some(&(_, c)) = chars.peek() {
                if c.is_whitespace() {
                    chars.next();
                } else {
                    break;
                }
            }
            let mut value = String::new();
            if let Some(&(_, '=')) = chars.peek() {
                chars.next();
                while let Some(&(_, c)) = chars.peek() {
                    if c.is_whitespace() {
                        chars.next();
                    } else {
                        break;
                    }
                }
                match chars.peek() {
                    Some(&(_, q)) if q == '"' || q == '\'' => {
                        chars.next();
                        for (_, c) in chars.by_ref() {
                            if c == q {
                                break;
                            }
                            value.push(c);
                        }
                    }
                    _ => {
                        while let Some(&(_, c)) = chars.peek() {
                            if c.is_whitespace() || c == '>' {
                                break;
                            }
                            value.push(c);
                            chars.next();
                        }
                    }
                }
            }
            if !aname.is_empty() && !attrs.iter().any(|(k, _)| *k == aname) {
                attrs.push((aname, entities::decode(&value)));
            }
        }
        self.pos += end_idx;
        Token::Start {
            name,
            attrs,
            self_closing,
        }
    }
}

struct Builder {
    doc: Document,
    stack: Vec<NodeId>,
    in_body: bool,
}

impl Builder {
    fn new() -> Self {
        let mut nodes = vec![Node {
            data: NodeData::Document,
            parent: None,
            children: vec![],
        }];
        let mk = |nodes: &mut Vec<Node>, name: &str, parent: NodeId| -> NodeId {
            let id = nodes.len();
            nodes.push(Node {
                data: NodeData::Element {
                    name: name.to_string(),
                    attrs: vec![],
                },
                parent: Some(parent),
                children: vec![],
            });
            if let Some(p) = nodes.get_mut(parent) {
                p.children.push(id);
            }
            id
        };
        let html = mk(&mut nodes, "html", 0);
        let head = mk(&mut nodes, "head", html);
        let body = mk(&mut nodes, "body", html);
        Self {
            doc: Document {
                nodes,
                html,
                head,
                body,
                styles: vec![],
                title: None,
                meta: DocumentMeta::default(),
                quirks_mode: false,
                sibling_info: Vec::new(),
            },
            stack: vec![html, body],
            in_body: false,
        }
    }

    fn current(&self) -> NodeId {
        self.stack.last().copied().unwrap_or(self.doc.body)
    }

    fn name_of(&self, id: NodeId) -> &str {
        self.doc.element_name(id).unwrap_or("")
    }

    fn append(&mut self, parent: NodeId, data: NodeData) -> NodeId {
        let id = self.doc.nodes.len();
        self.doc.nodes.push(Node {
            data,
            parent: Some(parent),
            children: vec![],
        });
        if let Some(p) = self.doc.nodes.get_mut(parent) {
            p.children.push(id);
        }
        id
    }

    fn append_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if !self.in_body && text.trim().is_empty() {
            return;
        }
        self.in_body = true;
        let parent = self.current();
        // Text directly inside table structure is foster-parented before the table
        // in browsers; for whitespace we simply drop it.
        let pname = self.name_of(parent);
        if matches!(pname, "table" | "thead" | "tbody" | "tfoot" | "tr") {
            if text.trim().is_empty() {
                return;
            }
            let table = self
                .stack
                .iter()
                .rev()
                .copied()
                .find(|n| self.name_of(*n) == "table");
            if let Some(t) = table {
                if let Some(gp) = self.doc.parent(t) {
                    // insert before table
                    let id = self.doc.nodes.len();
                    self.doc.nodes.push(Node {
                        data: NodeData::Text(text.to_string()),
                        parent: Some(gp),
                        children: vec![],
                    });
                    if let Some(g) = self.doc.nodes.get_mut(gp) {
                        let pos = g.children.iter().position(|c| *c == t).unwrap_or(0);
                        g.children.insert(pos, id);
                    }
                    return;
                }
            }
        }
        // Merge with previous text sibling.
        let last_child = self.doc.children(parent).last().copied();
        if let Some(lc) = last_child {
            if let Some(Node {
                data: NodeData::Text(t),
                ..
            }) = self.doc.nodes.get_mut(lc)
            {
                t.push_str(text);
                return;
            }
        }
        self.append(parent, NodeData::Text(text.to_string()));
    }

    fn in_scope(&self, name: &str, stop: &[&str]) -> Option<usize> {
        for (i, n) in self.stack.iter().enumerate().rev() {
            let nn = self.name_of(*n);
            if nn == name {
                return Some(i);
            }
            if stop.contains(&nn) {
                return None;
            }
        }
        None
    }

    fn pop_to(&mut self, idx: usize) {
        // Never pop html/body (indices 0 and 1).
        let keep = idx.max(2);
        self.stack.truncate(keep);
    }

    fn close_element(&mut self, name: &str, stop: &[&str]) {
        if let Some(i) = self.in_scope(name, stop) {
            self.pop_to(i);
        }
    }

    fn start(&mut self, name: String, attrs: Vec<(String, String)>, self_closing: bool) {
        match name.as_str() {
            "html" => {
                // Merge attributes onto the root.
                if let Some(Node {
                    data: NodeData::Element { attrs: a, .. },
                    ..
                }) = self.doc.nodes.get_mut(self.doc.html)
                {
                    for (k, v) in attrs {
                        if !a.iter().any(|(x, _)| *x == k) {
                            a.push((k, v));
                        }
                    }
                }
                return;
            }
            "head" => return,
            "body" => {
                self.in_body = true;
                if let Some(Node {
                    data: NodeData::Element { attrs: a, .. },
                    ..
                }) = self.doc.nodes.get_mut(self.doc.body)
                {
                    for (k, v) in attrs {
                        if !a.iter().any(|(x, _)| *x == k) {
                            a.push((k, v));
                        }
                    }
                }
                return;
            }
            _ => {}
        }
        let head_only = HEAD_ONLY.contains(&name.as_str());
        if !self.in_body && !head_only {
            self.in_body = true;
        }
        // Implied end tags.
        let table_stop: &[&str] = &["table"];
        if CLOSES_P.contains(&name.as_str()) {
            self.close_element("p", &["button", "table", "td", "th", "li"]);
        }
        match name.as_str() {
            "li" => self.close_element("li", &["ul", "ol", "table"]),
            "dt" | "dd" => {
                self.close_element("dt", &["dl", "table"]);
                self.close_element("dd", &["dl", "table"]);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let cur = self.name_of(self.current()).to_string();
                if matches!(cur.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
                    let len = self.stack.len();
                    self.pop_to(len.saturating_sub(1));
                }
            }
            "td" | "th" => {
                self.close_element("td", table_stop);
                self.close_element("th", table_stop);
                let cur = self.name_of(self.current()).to_string();
                if matches!(cur.as_str(), "table" | "tbody" | "thead" | "tfoot") {
                    self.start("tr".to_string(), vec![], false);
                }
            }
            "tr" => {
                self.close_element("td", table_stop);
                self.close_element("th", table_stop);
                self.close_element("tr", table_stop);
                if self.name_of(self.current()) == "table" {
                    self.start("tbody".to_string(), vec![], false);
                }
            }
            "thead" | "tbody" | "tfoot" => {
                self.close_element("td", table_stop);
                self.close_element("th", table_stop);
                self.close_element("tr", table_stop);
                self.close_element("thead", table_stop);
                self.close_element("tbody", table_stop);
                self.close_element("tfoot", table_stop);
            }
            "option" => self.close_element("option", &["select"]),
            _ => {}
        }
        if name == "meta" {
            let mut meta_name: Option<&str> = None;
            let mut meta_content: Option<&str> = None;
            for (k, v) in &attrs {
                if k == "name" {
                    meta_name = Some(v.as_str());
                } else if k == "content" {
                    meta_content = Some(v.as_str());
                }
            }
            if let (Some(mn), Some(mc)) = (meta_name, meta_content) {
                let val = mc.split_whitespace().collect::<Vec<_>>().join(" ");
                if !val.is_empty() {
                    match mn.trim().to_ascii_lowercase().as_str() {
                        "author" if self.doc.meta.author.is_none() => {
                            self.doc.meta.author = Some(val);
                        }
                        "subject" if self.doc.meta.subject.is_none() => {
                            self.doc.meta.subject = Some(val);
                        }
                        "keywords" if self.doc.meta.keywords.is_none() => {
                            self.doc.meta.keywords = Some(val);
                        }
                        _ => {}
                    }
                }
            }
        }
        let parent = if head_only && !self.in_body {
            self.doc.head
        } else {
            self.current()
        };
        let id = self.append(
            parent,
            NodeData::Element {
                name: name.clone(),
                attrs,
            },
        );
        if RAW_TEXT.contains(&name.as_str()) {
            // handled by caller (raw text consumption)
            self.stack.push(id);
            return;
        }
        if is_void(&name) || self_closing {
            return;
        }
        if parent == self.current() && self.stack.len() < MAX_DEPTH {
            self.stack.push(id);
        }
    }

    fn end(&mut self, name: &str) {
        match name {
            "html" | "body" | "head" => {}
            "p" => self.close_element("p", &["button", "table", "td", "th"]),
            "li" => self.close_element("li", &["ul", "ol"]),
            "td" | "th" | "tr" | "thead" | "tbody" | "tfoot" => {
                self.close_element(name, &["table"]);
            }
            _ => {
                if let Some(i) = self.in_scope(name, &[]) {
                    self.pop_to(i);
                }
            }
        }
    }
}

/// Parse an HTML document. Never fails: malformed markup is recovered.
pub fn parse(html: &str) -> Document {
    let mut tok = Tokenizer::new(html);
    let mut b = Builder::new();
    while let Some(t) = tok.next_token() {
        match t {
            Token::Text(s) => b.append_text(&s),
            Token::Start {
                name,
                attrs,
                self_closing,
            } => {
                let raw = RAW_TEXT.contains(&name.as_str());
                let lname = name.clone();
                b.start(name, attrs, self_closing);
                if raw {
                    let text = tok.raw_text(&lname);
                    let id = b.current();
                    match lname.as_str() {
                        "style" => {
                            let wrapped = match b.doc.attr(id, "media").map(str::trim) {
                                Some(m) if !m.is_empty() => format!("@media {m} {{\n{text}\n}}"),
                                _ => text,
                            };
                            b.doc.styles.push(wrapped);
                        }
                        "title" => {
                            let t = entities::decode(&text);
                            let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
                            if b.in_scope("svg", &[]).is_some() {
                                if !t.is_empty() {
                                    b.append(id, NodeData::Text(t));
                                }
                            } else if b.doc.title.is_none() {
                                b.doc.title = Some(t);
                            }
                        }
                        "textarea" => {
                            let t = entities::decode(&text);
                            b.append(id, NodeData::Text(t));
                        }
                        _ => {}
                    }
                    // Consume the end tag.
                    if let Some(Token::End { .. }) = tok.next_token() {}
                    let len = b.stack.len();
                    if b.stack.last() == Some(&id) {
                        b.stack.truncate(len.saturating_sub(1).max(2));
                    }
                }
            }
            Token::End { name } => b.end(&name),
        }
    }
    b.doc.quirks_mode = !tok.saw_doctype;
    b.doc.build_sibling_info();
    b.doc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(doc: &Document, id: NodeId) -> Vec<String> {
        doc.element_children(id)
            .filter_map(|c| doc.element_name(c).map(str::to_string))
            .collect()
    }

    #[test]
    fn builds_implied_structure() {
        let d = parse("<p>Hello <b>world</b>");
        assert_eq!(names(&d, d.html), vec!["head", "body"]);
        assert_eq!(names(&d, d.body), vec!["p"]);
        assert_eq!(d.text_content(d.body), "Hello world");
    }

    #[test]
    fn extracts_style_and_title() {
        let d = parse(
            "<html><head><title>Inv &amp; Co</title><style>p{color:red}</style></head><body>x</body></html>",
        );
        assert_eq!(d.styles, vec!["p{color:red}".to_string()]);
        assert_eq!(d.title.as_deref(), Some("Inv & Co"));
        assert_eq!(d.text_content(d.body), "x");
    }

    #[test]
    fn implied_end_tags() {
        let d = parse("<ul><li>a<li>b</ul><p>one<p>two<div>three</div>");
        assert_eq!(names(&d, d.body), vec!["ul", "p", "p", "div"]);
        let ul = d.element_children(d.body).next().unwrap_or(0);
        assert_eq!(names(&d, ul), vec!["li", "li"]);
    }

    #[test]
    fn table_implied_tbody_and_rows() {
        let d = parse("<table><tr><td>1<td>2<tr><td>3</table>");
        let table = d.element_children(d.body).next().unwrap_or(0);
        assert_eq!(names(&d, table), vec!["tbody"]);
        let tbody = d.element_children(table).next().unwrap_or(0);
        assert_eq!(names(&d, tbody), vec!["tr", "tr"]);
    }

    #[test]
    fn attributes_and_void_and_script() {
        let d = parse(
            "<DIV CLASS=box id='a' data-x=\"1&amp;2\">x<br/>y<script>if (a<b) {}</script></DIV>",
        );
        let div = d.element_children(d.body).next().unwrap_or(0);
        assert_eq!(d.attr(div, "class"), Some("box"));
        assert_eq!(d.attr(div, "id"), Some("a"));
        assert_eq!(d.attr(div, "data-x"), Some("1&2"));
        assert_eq!(names(&d, div), vec!["br", "script"]);
        assert_eq!(d.text_content(div), "xy");
    }

    #[test]
    fn deep_nesting_is_bounded() {
        let html = "<div>".repeat(5000) + "x";
        let d = parse(&html);
        let mut depth = 0;
        let mut cur = d.body;
        while let Some(c) = d.element_children(cur).next() {
            depth += 1;
            cur = c;
        }
        assert!(depth <= MAX_DEPTH);
    }
}
