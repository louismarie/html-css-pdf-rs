//! Native inline `<svg>` vector renderer producing PDF path and text primitives.
//!
//! Supports `<svg width height viewBox>`, `<g transform="...">`, `<rect>`,
//! `<circle>`, `<ellipse>`, `<line>`, `<polyline>`, `<polygon>`, `<path>`
//! (`M/m`, `L/l`, `H/h`, `V/v`, `C/c`, `S/s`, `Q/q`, `T/t`, `A/a`, `Z/z`),
//! and `<text>` / `<tspan>`, with presentation attributes (`fill`, `stroke`,
//! `stroke-width`, `stroke-dasharray`, `opacity`, `fill-opacity`,
//! `stroke-opacity`, `text-anchor`, `font-size`, `font-weight`, `font-family`).

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;

use crate::css;
use crate::dom::{Document, NodeData, NodeId};
use crate::fonts::{self, Family, FontKey};
use crate::layout::{Item, PathGradient, PathOp, PathStroke};
use crate::style::GradientStop;
use crate::ttf::FontRegistry;
use crate::values::{parse_color, parse_length, Color, Len, PX};

/// Kappa constant for quarter-circle cubic Bezier approximation.
const KAPPA: f64 = 0.552_284_749_830_793_6;
const MAX_SVG_DEPTH: usize = 64;
const MAX_SVG_USE_EXPANSIONS: usize = 512;

/// 2D affine transform `[a, b, c, d, e, f]`:
/// `x' = a*x + c*y + e`, `y' = b*x + d*y + f`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Matrix {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Matrix {
    const IDENTITY: Matrix = Matrix {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    fn mul(self, rhs: Matrix) -> Matrix {
        Matrix {
            a: self.a * rhs.a + self.c * rhs.b,
            b: self.b * rhs.a + self.d * rhs.b,
            c: self.a * rhs.c + self.c * rhs.d,
            d: self.b * rhs.c + self.d * rhs.d,
            e: self.a * rhs.e + self.c * rhs.f + self.e,
            f: self.b * rhs.e + self.d * rhs.f + self.f,
        }
    }

    fn apply(self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }

    fn scale_factor(self) -> f64 {
        let sx = self.a.hypot(self.b);
        let sy = self.c.hypot(self.d);
        ((sx + sy) * 0.5).max(1e-6)
    }

    fn translate(tx: f64, ty: f64) -> Matrix {
        Matrix {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: tx,
            f: ty,
        }
    }

    fn scale(sx: f64, sy: f64) -> Matrix {
        Matrix {
            a: sx,
            b: 0.0,
            c: 0.0,
            d: sy,
            e: 0.0,
            f: 0.0,
        }
    }

    fn rotate(deg: f64, cx: f64, cy: f64) -> Matrix {
        let rad = deg * PI / 180.0;
        let cos = rad.cos();
        let sin = rad.sin();
        let r = Matrix {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            e: 0.0,
            f: 0.0,
        };
        if cx == 0.0 && cy == 0.0 {
            r
        } else {
            Matrix::translate(cx, cy)
                .mul(r)
                .mul(Matrix::translate(-cx, -cy))
        }
    }
}

#[derive(Debug, Clone)]
enum SvgPaint {
    Color(Color),
    Gradient(String),
}

#[derive(Debug, Clone)]
struct SvgLinearGradient {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    user_space: bool,
    href: Option<String>,
    stops: Vec<(f64, Color, f64)>,
}

#[derive(Debug, Clone)]
struct SvgState {
    transform: Matrix,
    fill: Option<SvgPaint>,
    stroke: Option<Color>,
    stroke_width: f64,
    stroke_dash: Option<Vec<f64>>,
    stroke_dashoffset: f64,
    stroke_linecap: u8,
    stroke_linejoin: u8,
    opacity: f64,
    fill_opacity: f64,
    stroke_opacity: f64,
    fill_even_odd: bool,
    font_family: Family,
    font_size: f64,
    bold: bool,
    italic: bool,
    text_anchor: TextAnchor,
    color: Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextAnchor {
    Start,
    Middle,
    End,
}

impl Default for SvgState {
    fn default() -> Self {
        Self {
            transform: Matrix::IDENTITY,
            fill: Some(SvgPaint::Color(Color::BLACK)),
            stroke: None,
            stroke_width: 1.0,
            stroke_dash: None,
            stroke_dashoffset: 0.0,
            stroke_linecap: 0,
            stroke_linejoin: 0,
            opacity: 1.0,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            fill_even_odd: false,
            font_family: Family::Sans,
            font_size: 12.0,
            bold: false,
            italic: false,
            text_anchor: TextAnchor::Start,
            color: Color::BLACK,
        }
    }
}

fn blend_white(c: Color, alpha: f64) -> Color {
    let a = alpha.clamp(0.0, 1.0);
    Color {
        r: c.r * a + (1.0 - a),
        g: c.g * a + (1.0 - a),
        b: c.b * a + (1.0 - a),
    }
}

fn parse_grad_coord(raw: &str, user_space: bool) -> Option<f64> {
    let s = raw.trim();
    if let Some(pct) = s.strip_suffix('%') {
        let v: f64 = pct.trim().parse().ok()?;
        return v.is_finite().then_some(v / 100.0);
    }
    if user_space {
        parse_svg_unit_num(s)
    } else {
        let v: f64 = s.parse().ok()?;
        v.is_finite().then_some(v)
    }
}

fn parse_stop_offset(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if let Some(pct) = s.strip_suffix('%') {
        let v: f64 = pct.trim().parse().ok()?;
        return v.is_finite().then_some((v / 100.0).clamp(0.0, 1.0));
    }
    let v: f64 = s.parse().ok()?;
    v.is_finite().then_some(v.clamp(0.0, 1.0))
}

fn collect_gradients(
    doc: &Document,
    node: NodeId,
    out: &mut BTreeMap<String, SvgLinearGradient>,
    depth: usize,
) {
    if depth > MAX_SVG_DEPTH {
        return;
    }
    if let Some(name) = doc.element_name(node) {
        if name == "lineargradient" {
            if let Some(id) = doc
                .attr(node, "id")
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let user_space = doc
                    .attr(node, "gradientunits")
                    .is_some_and(|u| u.trim().eq_ignore_ascii_case("userspaceonuse"));
                let x1 = doc
                    .attr(node, "x1")
                    .and_then(|v| parse_grad_coord(v, user_space))
                    .unwrap_or(0.0);
                let y1 = doc
                    .attr(node, "y1")
                    .and_then(|v| parse_grad_coord(v, user_space))
                    .unwrap_or(0.0);
                let x2 = doc
                    .attr(node, "x2")
                    .and_then(|v| parse_grad_coord(v, user_space))
                    .unwrap_or(if user_space { 0.0 } else { 1.0 });
                let y2 = doc
                    .attr(node, "y2")
                    .and_then(|v| parse_grad_coord(v, user_space))
                    .unwrap_or(0.0);
                let href = doc
                    .attr(node, "href")
                    .or_else(|| doc.attr(node, "xlink:href"))
                    .map(|h| h.trim().trim_start_matches('#').to_string())
                    .filter(|h| !h.is_empty());
                let mut stops = Vec::new();
                for &ch in doc.children(node) {
                    if doc.element_name(ch) == Some("stop") {
                        let pos = doc
                            .attr(ch, "offset")
                            .and_then(parse_stop_offset)
                            .unwrap_or(0.0);
                        let mut stop_color = Color::BLACK;
                        let mut stop_opacity = 1.0f64;
                        if let Some(sc) = doc.attr(ch, "stop-color") {
                            if let Some(Some(c)) = parse_color(sc, Color::BLACK) {
                                stop_color = c;
                            }
                        }
                        if let Some(so) = doc.attr(ch, "stop-opacity") {
                            if let Ok(a) = so.trim().parse::<f64>() {
                                if a.is_finite() {
                                    stop_opacity = a.clamp(0.0, 1.0);
                                }
                            }
                        }
                        if let Some(style_str) = doc.attr(ch, "style") {
                            for decl in css::parse_declarations(style_str) {
                                match decl.name.as_str() {
                                    "stop-color" => {
                                        if let Some(Some(c)) =
                                            parse_color(&decl.value, Color::BLACK)
                                        {
                                            stop_color = c;
                                        }
                                    }
                                    "stop-opacity" => {
                                        if let Ok(a) = decl.value.trim().parse::<f64>() {
                                            if a.is_finite() {
                                                stop_opacity = a.clamp(0.0, 1.0);
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        stops.push((pos, stop_color, stop_opacity));
                    }
                }
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                out.insert(
                    id.to_string(),
                    SvgLinearGradient {
                        x1,
                        y1,
                        x2,
                        y2,
                        user_space,
                        href,
                        stops,
                    },
                );
            }
            return;
        }
    }
    for &ch in doc.children(node) {
        collect_gradients(doc, ch, out, depth + 1);
    }
}

fn resolve_gradient_stops<'a>(
    gradients: &'a BTreeMap<String, SvgLinearGradient>,
    id: &str,
    depth: usize,
) -> Option<&'a [(f64, Color, f64)]> {
    if depth > 8 {
        return None;
    }
    let g = gradients.get(id)?;
    if !g.stops.is_empty() {
        return Some(&g.stops);
    }
    let href = g.href.as_deref()?;
    resolve_gradient_stops(gradients, href, depth + 1)
}

/// Intrinsic `(width_pt, height_pt)` of an `<svg>` element from its `width`,
/// `height`, and `viewBox` attributes (falling back to Chromium's 300x150 px).
pub fn svg_intrinsic_size(doc: &Document, node: NodeId) -> (f64, f64) {
    let vb = doc.attr(node, "viewbox").and_then(parse_viewbox);
    let attr_w = doc.attr(node, "width").and_then(parse_svg_length_pt);
    let attr_h = doc.attr(node, "height").and_then(parse_svg_length_pt);

    match (attr_w, attr_h, vb) {
        (Some(w), Some(h), _) => (w.max(0.0), h.max(0.0)),
        (Some(w), None, Some((_, _, vbw, vbh))) if vbw > 0.0 && vbh > 0.0 => {
            (w.max(0.0), (w * vbh / vbw).max(0.0))
        }
        (None, Some(h), Some((_, _, vbw, vbh))) if vbw > 0.0 && vbh > 0.0 => {
            ((h * vbw / vbh).max(0.0), h.max(0.0))
        }
        (None, None, Some((_, _, vbw, vbh))) if vbw > 0.0 && vbh > 0.0 => (vbw * PX, vbh * PX),
        (Some(w), None, None) => (w.max(0.0), 150.0 * PX),
        (None, Some(h), None) => (300.0 * PX, h.max(0.0)),
        _ => (300.0 * PX, 150.0 * PX),
    }
}

struct SvgIndex {
    gradients: BTreeMap<String, SvgLinearGradient>,
    nodes_by_id: BTreeMap<String, NodeId>,
    clip_paths: BTreeMap<String, NodeId>,
}

fn collect_svg_ids(doc: &Document, node: NodeId, idx: &mut SvgIndex, depth: usize) {
    if depth > MAX_SVG_DEPTH {
        return;
    }
    if let Some(name) = doc.element_name(node) {
        if let Some(id) = doc
            .attr(node, "id")
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            idx.nodes_by_id.insert(id.to_string(), node);
            if name == "clippath" {
                idx.clip_paths.insert(id.to_string(), node);
            }
        }
    }
    for &ch in doc.children(node) {
        collect_svg_ids(doc, ch, idx, depth + 1);
    }
}

fn collect_doc_svgs(doc: &Document, node: NodeId, idx: &mut SvgIndex, depth: usize) {
    if depth > MAX_SVG_DEPTH {
        return;
    }
    if doc.element_name(node) == Some("svg") {
        collect_gradients(doc, node, &mut idx.gradients, 0);
        collect_svg_ids(doc, node, idx, 0);
        return;
    }
    for &ch in doc.children(node) {
        collect_doc_svgs(doc, ch, idx, depth + 1);
    }
}

fn build_svg_index(doc: &Document, svg_node: NodeId) -> SvgIndex {
    let mut idx = SvgIndex {
        gradients: BTreeMap::new(),
        nodes_by_id: BTreeMap::new(),
        clip_paths: BTreeMap::new(),
    };
    let mut root = svg_node;
    for _ in 0..128 {
        match doc.parent(root) {
            Some(p) => root = p,
            None => break,
        }
    }
    collect_doc_svgs(doc, root, &mut idx, 0);
    // Local `<svg>` definitions take precedence over earlier sprite sheets on duplicate IDs.
    collect_gradients(doc, svg_node, &mut idx.gradients, 0);
    collect_svg_ids(doc, svg_node, &mut idx, 0);
    idx
}

/// Compute the viewBox -> viewport transform matrix honoring SVG `preserveAspectRatio`.
fn compute_viewbox_matrix(
    vb: (f64, f64, f64, f64),
    box_x: f64,
    box_y: f64,
    box_w: f64,
    box_h: f64,
    par_attr: Option<&str>,
) -> Matrix {
    let (vx, vy, vw, vh) = vb;
    if vw <= 0.0 || vh <= 0.0 || box_w <= 0.0 || box_h <= 0.0 {
        return Matrix::translate(box_x, box_y);
    }
    let tokens: Vec<String> = par_attr
        .unwrap_or("")
        .split_ascii_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .filter(|t| t != "defer")
        .collect();
    let align_tok = tokens.first().map(String::as_str).unwrap_or("xmidymid");
    if align_tok == "none" {
        let sx = box_w / vw;
        let sy = box_h / vh;
        return Matrix {
            a: sx,
            b: 0.0,
            c: 0.0,
            d: sy,
            e: box_x - vx * sx,
            f: box_y - vy * sy,
        };
    }
    let slice = tokens.get(1).is_some_and(|t| t == "slice");
    let scale = if slice {
        (box_w / vw).max(box_h / vh)
    } else {
        (box_w / vw).min(box_h / vh)
    };
    let ax = if align_tok.starts_with("xmin") {
        0.0
    } else if align_tok.starts_with("xmax") {
        1.0
    } else {
        0.5
    };
    let ay = if align_tok.ends_with("ymin") {
        0.0
    } else if align_tok.ends_with("ymax") {
        1.0
    } else {
        0.5
    };
    let tx = box_x + (box_w - vw * scale) * ax - vx * scale;
    let ty = box_y + (box_h - vh * scale) * ay - vy * scale;
    Matrix {
        a: scale,
        b: 0.0,
        c: 0.0,
        d: scale,
        e: tx,
        f: ty,
    }
}

fn transform_path_ops(ops: &[PathOp], m: Matrix) -> Vec<PathOp> {
    ops.iter()
        .map(|op| match *op {
            PathOp::MoveTo(x, y) => {
                let (nx, ny) = m.apply(x, y);
                PathOp::MoveTo(nx, ny)
            }
            PathOp::LineTo(x, y) => {
                let (nx, ny) = m.apply(x, y);
                PathOp::LineTo(nx, ny)
            }
            PathOp::CurveTo(x1, y1, x2, y2, x3, y3) => {
                let (nx1, ny1) = m.apply(x1, y1);
                let (nx2, ny2) = m.apply(x2, y2);
                let (nx3, ny3) = m.apply(x3, y3);
                PathOp::CurveTo(nx1, ny1, nx2, ny2, nx3, ny3)
            }
            PathOp::Close => PathOp::Close,
        })
        .collect()
}

fn extract_node_shape_ops(doc: &Document, node: NodeId) -> Option<Vec<PathOp>> {
    let name = doc.element_name(node)?;
    match name {
        "rect" => {
            let x = attr_num(doc, node, "x").unwrap_or(0.0);
            let y = attr_num(doc, node, "y").unwrap_or(0.0);
            let w = attr_num(doc, node, "width").unwrap_or(0.0);
            let h = attr_num(doc, node, "height").unwrap_or(0.0);
            if w > 0.0 && h > 0.0 {
                let rx_opt = attr_num(doc, node, "rx");
                let ry_opt = attr_num(doc, node, "ry");
                let rx = rx_opt.or(ry_opt).unwrap_or(0.0).clamp(0.0, w * 0.5);
                let ry = ry_opt.or(rx_opt).unwrap_or(0.0).clamp(0.0, h * 0.5);
                Some(build_rect_ops(x, y, w, h, rx, ry))
            } else {
                None
            }
        }
        "circle" => {
            let cx = attr_num(doc, node, "cx").unwrap_or(0.0);
            let cy = attr_num(doc, node, "cy").unwrap_or(0.0);
            let r = attr_num(doc, node, "r").unwrap_or(0.0);
            (r > 0.0).then(|| build_ellipse_ops(cx, cy, r, r))
        }
        "ellipse" => {
            let cx = attr_num(doc, node, "cx").unwrap_or(0.0);
            let cy = attr_num(doc, node, "cy").unwrap_or(0.0);
            let rx = attr_num(doc, node, "rx").unwrap_or(0.0);
            let ry = attr_num(doc, node, "ry").unwrap_or(0.0);
            (rx > 0.0 && ry > 0.0).then(|| build_ellipse_ops(cx, cy, rx, ry))
        }
        "polygon" | "polyline" => {
            let pts_str = doc.attr(node, "points")?;
            let nums = parse_number_list(pts_str);
            if nums.len() >= 4 {
                let mut ops = Vec::with_capacity(nums.len() / 2 + 1);
                for (idx, &[px, py]) in nums.as_chunks::<2>().0.iter().enumerate() {
                    if idx == 0 {
                        ops.push(PathOp::MoveTo(px, py));
                    } else {
                        ops.push(PathOp::LineTo(px, py));
                    }
                }
                if name == "polygon" {
                    ops.push(PathOp::Close);
                }
                Some(ops)
            } else {
                None
            }
        }
        "path" => {
            let d = doc.attr(node, "d")?;
            let ops = parse_path_d(d);
            (!ops.is_empty()).then_some(ops)
        }
        _ => None,
    }
}

fn node_clip_path_id(doc: &Document, node: NodeId) -> Option<String> {
    if let Some(style_str) = doc.attr(node, "style") {
        let mut found: Option<Option<String>> = None;
        for decl in css::parse_declarations(style_str) {
            if decl.name == "clip-path" {
                let v = decl.value.trim();
                if v.eq_ignore_ascii_case("none") {
                    found = Some(None);
                } else if let Some(id) = parse_url_fragment_id(v) {
                    found = Some(Some(id));
                }
            }
        }
        if let Some(res) = found {
            return res;
        }
    }
    doc.attr(node, "clip-path").and_then(parse_url_fragment_id)
}

fn collect_clip_path_ops(
    doc: &Document,
    clip_node: NodeId,
    base_m: Matrix,
    index: &SvgIndex,
    out_ops: &mut Vec<PathOp>,
    even_odd: &mut bool,
    depth: usize,
) {
    if depth > 8 {
        return;
    }
    let clip_m = match doc.attr(clip_node, "transform") {
        Some(tf) => base_m.mul(parse_transform(tf)),
        None => base_m,
    };
    for &ch in doc.children(clip_node) {
        let Some(cname) = doc.element_name(ch) else {
            continue;
        };
        if doc
            .attr(ch, "clip-rule")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("evenodd"))
        {
            *even_odd = true;
        }
        let ch_m = match doc.attr(ch, "transform") {
            Some(tf) => clip_m.mul(parse_transform(tf)),
            None => clip_m,
        };
        if cname == "use" {
            let href = doc
                .attr(ch, "href")
                .or_else(|| doc.attr(ch, "xlink:href"))
                .and_then(|h| h.trim().strip_prefix('#'))
                .filter(|s| !s.is_empty());
            if let Some(tid) = href {
                if let Some(&target) = index.nodes_by_id.get(tid) {
                    let ux = attr_num(doc, ch, "x").unwrap_or(0.0);
                    let uy = attr_num(doc, ch, "y").unwrap_or(0.0);
                    let um = ch_m.mul(Matrix::translate(ux, uy));
                    if let Some(ops) = extract_node_shape_ops(doc, target) {
                        out_ops.extend(transform_path_ops(&ops, um));
                    }
                }
            }
        } else if let Some(ops) = extract_node_shape_ops(doc, ch) {
            out_ops.extend(transform_path_ops(&ops, ch_m));
        }
    }
}

/// Render an `<svg>` element into native PDF `Item`s positioned inside
/// `(box_x, box_y, box_w, box_h)` (in pt, y downwards).
#[allow(clippy::too_many_arguments)]
pub fn render_svg(
    doc: &Document,
    svg_node: NodeId,
    box_x: f64,
    box_y: f64,
    box_w: f64,
    box_h: f64,
    fonts: &FontRegistry,
    inherited_color: Color,
    inherited_family: Family,
) -> Vec<Item> {
    if box_w <= 0.0 || box_h <= 0.0 {
        return Vec::new();
    }

    let vb = doc.attr(svg_node, "viewbox").and_then(parse_viewbox);
    let par = doc.attr(svg_node, "preserveaspectratio");
    let root_m = match vb {
        Some(v) if v.2 > 0.0 && v.3 > 0.0 => {
            compute_viewbox_matrix(v, box_x, box_y, box_w, box_h, par)
        }
        _ => Matrix {
            a: PX,
            b: 0.0,
            c: 0.0,
            d: PX,
            e: box_x,
            f: box_y,
        },
    };

    let mut state = SvgState {
        transform: root_m,
        color: inherited_color,
        font_family: inherited_family,
        ..SvgState::default()
    };
    apply_presentation_attrs(doc, svg_node, &mut state);

    let index = build_svg_index(doc, svg_node);
    let clip = Some([box_x, box_y, box_w, box_h]);
    let mut items = Vec::new();
    let mut active_use_ids: BTreeSet<String> = BTreeSet::new();
    let mut use_budget = MAX_SVG_USE_EXPANSIONS;
    for &child in doc.children(svg_node) {
        render_node(
            doc,
            child,
            &state,
            clip,
            &index,
            fonts,
            &mut items,
            &mut active_use_ids,
            &mut use_budget,
            0,
        );
    }
    items
}

#[allow(clippy::too_many_arguments)]
fn render_node(
    doc: &Document,
    node: NodeId,
    parent_state: &SvgState,
    clip: Option<[f64; 4]>,
    index: &SvgIndex,
    fonts: &FontRegistry,
    out: &mut Vec<Item>,
    active_use_ids: &mut BTreeSet<String>,
    use_budget: &mut usize,
    depth: usize,
) {
    if depth > MAX_SVG_DEPTH {
        return;
    }
    let Some(name) = doc.element_name(node) else {
        return;
    };
    if matches!(
        name,
        "defs"
            | "symbol"
            | "style"
            | "title"
            | "desc"
            | "metadata"
            | "clippath"
            | "mask"
            | "lineargradient"
            | "radialgradient"
    ) {
        return;
    }
    if doc
        .attr(node, "display")
        .is_some_and(|d| d.trim().eq_ignore_ascii_case("none"))
    {
        return;
    }

    let mut state = parent_state.clone();
    apply_presentation_attrs(doc, node, &mut state);
    if let Some(tf) = doc.attr(node, "transform") {
        let local = parse_transform(tf);
        state.transform = state.transform.mul(local);
    }

    // Apply SVG `clip-path="url(#id)"` if present on this node.
    let mut pushed_clip = false;
    if let Some(clip_id) = node_clip_path_id(doc, node) {
        if let Some(&clip_node) = index.clip_paths.get(&clip_id) {
            let obj_bbox = doc
                .attr(clip_node, "clippathunits")
                .is_some_and(|u| u.trim().eq_ignore_ascii_case("objectboundingbox"));
            let clip_base_m = if obj_bbox {
                if let Some(shape_ops) = extract_node_shape_ops(doc, node) {
                    let (x0, y0, x1, y1) = path_local_bbox(&shape_ops);
                    let bw = (x1 - x0).max(1e-6);
                    let bh = (y1 - y0).max(1e-6);
                    state
                        .transform
                        .mul(Matrix::translate(x0, y0))
                        .mul(Matrix::scale(bw, bh))
                } else {
                    state.transform
                }
            } else {
                state.transform
            };
            let mut clip_ops = Vec::new();
            let mut even_odd = false;
            collect_clip_path_ops(
                doc,
                clip_node,
                clip_base_m,
                index,
                &mut clip_ops,
                &mut even_odd,
                0,
            );
            if !clip_ops.is_empty() {
                out.push(Item::PushPathClip {
                    ops: clip_ops,
                    even_odd,
                });
                pushed_clip = true;
            }
        }
    }

    match name {
        "g" | "a" => {
            for &child in doc.children(node) {
                render_node(
                    doc,
                    child,
                    &state,
                    clip,
                    index,
                    fonts,
                    out,
                    active_use_ids,
                    use_budget,
                    depth + 1,
                );
            }
        }
        "svg" => {
            let nx = attr_num(doc, node, "x").unwrap_or(0.0);
            let ny = attr_num(doc, node, "y").unwrap_or(0.0);
            let nw = attr_num(doc, node, "width");
            let nh = attr_num(doc, node, "height");
            let mut nested_state = state.clone();
            if let (Some(vb), Some(w), Some(h)) =
                (doc.attr(node, "viewbox").and_then(parse_viewbox), nw, nh)
            {
                let par = doc.attr(node, "preserveaspectratio");
                let local_m = compute_viewbox_matrix(vb, nx, ny, w, h, par);
                nested_state.transform = state.transform.mul(local_m);
            } else if nx != 0.0 || ny != 0.0 {
                nested_state.transform = state.transform.mul(Matrix::translate(nx, ny));
            }
            for &child in doc.children(node) {
                render_node(
                    doc,
                    child,
                    &nested_state,
                    clip,
                    index,
                    fonts,
                    out,
                    active_use_ids,
                    use_budget,
                    depth + 1,
                );
            }
        }
        "use" => {
            if *use_budget > 0 {
                let href = doc
                    .attr(node, "href")
                    .or_else(|| doc.attr(node, "xlink:href"))
                    .and_then(|h| h.trim().strip_prefix('#'))
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if let Some(target_id) = href {
                    // Cycle guard: never follow self-references or mutual `<use>` cycles.
                    if !active_use_ids.contains(target_id) {
                        if let Some(&target_node) = index.nodes_by_id.get(target_id) {
                            *use_budget -= 1;
                            active_use_ids.insert(target_id.to_string());
                            let ux = attr_num(doc, node, "x").unwrap_or(0.0);
                            let uy = attr_num(doc, node, "y").unwrap_or(0.0);
                            let uw = attr_num(doc, node, "width");
                            let uh = attr_num(doc, node, "height");
                            let target_name = doc.element_name(target_node).unwrap_or("");
                            if target_name == "symbol" || target_name == "svg" {
                                let mut sym_state = state.clone();
                                apply_presentation_attrs(doc, target_node, &mut sym_state);
                                if let Some(tf) = doc.attr(target_node, "transform") {
                                    sym_state.transform =
                                        sym_state.transform.mul(parse_transform(tf));
                                }
                                let vb = doc.attr(target_node, "viewbox").and_then(parse_viewbox);
                                let sym_w = uw
                                    .or_else(|| attr_num(doc, target_node, "width"))
                                    .or_else(|| vb.map(|v| v.2));
                                let sym_h = uh
                                    .or_else(|| attr_num(doc, target_node, "height"))
                                    .or_else(|| vb.map(|v| v.3));
                                if let (Some(vb_val), Some(vw), Some(vh)) = (vb, sym_w, sym_h) {
                                    let par = doc.attr(target_node, "preserveaspectratio");
                                    let local_m =
                                        compute_viewbox_matrix(vb_val, ux, uy, vw, vh, par);
                                    sym_state.transform = sym_state.transform.mul(local_m);
                                } else if ux != 0.0 || uy != 0.0 {
                                    sym_state.transform =
                                        sym_state.transform.mul(Matrix::translate(ux, uy));
                                }
                                for &ch in doc.children(target_node) {
                                    render_node(
                                        doc,
                                        ch,
                                        &sym_state,
                                        clip,
                                        index,
                                        fonts,
                                        out,
                                        active_use_ids,
                                        use_budget,
                                        depth + 1,
                                    );
                                }
                            } else {
                                let mut use_state = state.clone();
                                if ux != 0.0 || uy != 0.0 {
                                    use_state.transform =
                                        use_state.transform.mul(Matrix::translate(ux, uy));
                                }
                                render_node(
                                    doc,
                                    target_node,
                                    &use_state,
                                    clip,
                                    index,
                                    fonts,
                                    out,
                                    active_use_ids,
                                    use_budget,
                                    depth + 1,
                                );
                            }
                            active_use_ids.remove(target_id);
                        }
                    }
                }
            }
        }
        "rect" => {
            let x = attr_num(doc, node, "x").unwrap_or(0.0);
            let y = attr_num(doc, node, "y").unwrap_or(0.0);
            let w = attr_num(doc, node, "width").unwrap_or(0.0);
            let h = attr_num(doc, node, "height").unwrap_or(0.0);
            if w > 0.0 && h > 0.0 {
                let rx_opt = attr_num(doc, node, "rx");
                let ry_opt = attr_num(doc, node, "ry");
                let rx = rx_opt.or(ry_opt).unwrap_or(0.0).clamp(0.0, w * 0.5);
                let ry = ry_opt.or(rx_opt).unwrap_or(0.0).clamp(0.0, h * 0.5);
                let ops = build_rect_ops(x, y, w, h, rx, ry);
                emit_path(ops, &state, clip, &index.gradients, out);
            }
        }
        "circle" => {
            let cx = attr_num(doc, node, "cx").unwrap_or(0.0);
            let cy = attr_num(doc, node, "cy").unwrap_or(0.0);
            let r = attr_num(doc, node, "r").unwrap_or(0.0);
            if r > 0.0 {
                let ops = build_ellipse_ops(cx, cy, r, r);
                emit_path(ops, &state, clip, &index.gradients, out);
            }
        }
        "ellipse" => {
            let cx = attr_num(doc, node, "cx").unwrap_or(0.0);
            let cy = attr_num(doc, node, "cy").unwrap_or(0.0);
            let rx = attr_num(doc, node, "rx").unwrap_or(0.0);
            let ry = attr_num(doc, node, "ry").unwrap_or(0.0);
            if rx > 0.0 && ry > 0.0 {
                let ops = build_ellipse_ops(cx, cy, rx, ry);
                emit_path(ops, &state, clip, &index.gradients, out);
            }
        }
        "line" => {
            let x1 = attr_num(doc, node, "x1").unwrap_or(0.0);
            let y1 = attr_num(doc, node, "y1").unwrap_or(0.0);
            let x2 = attr_num(doc, node, "x2").unwrap_or(0.0);
            let y2 = attr_num(doc, node, "y2").unwrap_or(0.0);
            let ops = vec![PathOp::MoveTo(x1, y1), PathOp::LineTo(x2, y2)];
            let mut line_state = state.clone();
            line_state.fill = None;
            emit_path(ops, &line_state, clip, &index.gradients, out);
        }
        "polyline" | "polygon" => {
            if let Some(pts_str) = doc.attr(node, "points") {
                let nums = parse_number_list(pts_str);
                if nums.len() >= 4 {
                    let mut ops = Vec::with_capacity(nums.len() / 2 + 1);
                    for (idx, &[px, py]) in nums.as_chunks::<2>().0.iter().enumerate() {
                        if idx == 0 {
                            ops.push(PathOp::MoveTo(px, py));
                        } else {
                            ops.push(PathOp::LineTo(px, py));
                        }
                    }
                    if name == "polygon" {
                        ops.push(PathOp::Close);
                    }
                    emit_path(ops, &state, clip, &index.gradients, out);
                }
            }
        }
        "path" => {
            if let Some(d) = doc.attr(node, "d") {
                let ops = parse_path_d(d);
                if !ops.is_empty() {
                    emit_path(ops, &state, clip, &index.gradients, out);
                }
            }
        }
        "text" => {
            render_svg_text(doc, node, &state, &index.gradients, fonts, out);
        }
        _ => {}
    }

    if pushed_clip {
        out.push(Item::PopState);
    }
}

fn svg_fill_solid_color(
    state: &SvgState,
    gradients: &BTreeMap<String, SvgLinearGradient>,
) -> Option<Color> {
    match state.fill.as_ref()? {
        SvgPaint::Color(c) => Some(*c),
        SvgPaint::Gradient(id) => resolve_gradient_stops(gradients, id, 0)
            .and_then(|s| s.first())
            .map(|&(_, c, _)| c),
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_text_span(
    text: String,
    local_x: f64,
    local_y: f64,
    anchor_shift_pt: f64,
    baseline_shift_pt: f64,
    state: &SvgState,
    gradients: &BTreeMap<String, SvgLinearGradient>,
    out: &mut Vec<Item>,
) {
    if text.is_empty() {
        return;
    }
    let Some(color) = svg_fill_solid_color(state, gradients) else {
        return;
    };
    let alpha = (state.opacity * state.fill_opacity).clamp(0.0, 1.0);
    if alpha <= 0.001 {
        return;
    }
    let scale = state.transform.scale_factor();
    let font_size = (state.font_size * scale).max(1.0);
    let font = FontKey {
        family: state.font_family,
        bold: state.bold,
        italic: state.italic,
    };
    let (tx, ty) = state.transform.apply(local_x, local_y);
    let rot = state.transform.b.atan2(state.transform.a);
    let has_rot = rot.abs() > 1e-4;
    let has_alpha = alpha < 0.999;

    if has_rot {
        let (sin_r, cos_r) = rot.sin_cos();
        let e = tx - cos_r * tx + sin_r * ty;
        let f = ty - sin_r * tx - cos_r * ty;
        out.push(Item::PushState {
            opacity: alpha,
            transform: Some([cos_r, sin_r, -sin_r, cos_r, e, f]),
        });
        out.push(Item::Text {
            x: tx + anchor_shift_pt,
            y: ty + baseline_shift_pt,
            font,
            fallbacks: [None; 3],
            size: font_size,
            color,
            text,
            letter_spacing: 0.0,
        });
        out.push(Item::PopState);
    } else if has_alpha {
        out.push(Item::PushState {
            opacity: alpha,
            transform: None,
        });
        out.push(Item::Text {
            x: tx + anchor_shift_pt,
            y: ty + baseline_shift_pt,
            font,
            fallbacks: [None; 3],
            size: font_size,
            color,
            text,
            letter_spacing: 0.0,
        });
        out.push(Item::PopState);
    } else {
        out.push(Item::Text {
            x: tx + anchor_shift_pt,
            y: ty + baseline_shift_pt,
            font,
            fallbacks: [None; 3],
            size: font_size,
            color,
            text,
            letter_spacing: 0.0,
        });
    }
}

fn dominant_baseline_shift(doc: &Document, node: NodeId, font_size: f64) -> f64 {
    if let Some(db) = doc.attr(node, "dominant-baseline") {
        let db_low = db.trim().to_ascii_lowercase();
        if db_low == "middle" || db_low == "central" {
            return font_size * 0.35;
        } else if db_low == "hanging" || db_low == "text-before-edge" {
            return font_size * 0.78;
        }
    }
    0.0
}

fn render_svg_text(
    doc: &Document,
    node: NodeId,
    state: &SvgState,
    gradients: &BTreeMap<String, SvgLinearGradient>,
    fonts: &FontRegistry,
    out: &mut Vec<Item>,
) {
    let base_x = attr_num(doc, node, "x").unwrap_or(0.0);
    let base_y = attr_num(doc, node, "y").unwrap_or(0.0);
    let base_dx = attr_num(doc, node, "dx").unwrap_or(0.0);
    let base_dy = attr_num(doc, node, "dy").unwrap_or(0.0);

    let has_tspan = doc
        .children(node)
        .iter()
        .any(|&c| doc.element_name(c) == Some("tspan"));

    let scale = state.transform.scale_factor();

    if !has_tspan {
        let raw_text = collect_svg_text(doc, node);
        let text = raw_text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return;
        }
        let font_size = (state.font_size * scale).max(1.0);
        let font = FontKey {
            family: state.font_family,
            bold: state.bold,
            italic: state.italic,
        };
        let tw = fonts.text_width(font, &text, font_size);
        let anchor_shift = match state.text_anchor {
            TextAnchor::Start => 0.0,
            TextAnchor::Middle => -tw * 0.5,
            TextAnchor::End => -tw,
        };
        let bl_shift = dominant_baseline_shift(doc, node, font_size);
        emit_text_span(
            text,
            base_x + base_dx,
            base_y + base_dy,
            anchor_shift,
            bl_shift,
            state,
            gradients,
            out,
        );
        return;
    }

    // Structured `<tspan>` layout: group runs into visual chunks broken whenever a `<tspan>`
    // specifies an explicit `x`, `y`, or non-zero `dy`.
    struct TspanRun {
        text: String,
        state: SvgState,
        width_pt: f64,
        dx_pt: f64,
        bl_shift: f64,
    }
    struct TspanChunk {
        local_x: f64,
        local_y: f64,
        anchor: TextAnchor,
        runs: Vec<TspanRun>,
    }

    let mut cur_x = base_x + base_dx;
    let mut cur_y = base_y + base_dy;
    let mut chunks: Vec<TspanChunk> = Vec::new();
    let parent_bl = doc.attr(node, "dominant-baseline");

    for &child in doc.children(node) {
        match doc.node(child).map(|n| &n.data) {
            Some(NodeData::Text(t)) => {
                let text = t.split_whitespace().collect::<Vec<_>>().join(" ");
                if text.is_empty() {
                    continue;
                }
                let fs = (state.font_size * scale).max(1.0);
                let fk = FontKey {
                    family: state.font_family,
                    bold: state.bold,
                    italic: state.italic,
                };
                let w = fonts.text_width(fk, &text, fs);
                let bl = dominant_baseline_shift(doc, node, fs);
                if chunks.is_empty() {
                    chunks.push(TspanChunk {
                        local_x: cur_x,
                        local_y: cur_y,
                        anchor: state.text_anchor,
                        runs: Vec::new(),
                    });
                }
                if let Some(ch) = chunks.last_mut() {
                    ch.runs.push(TspanRun {
                        text,
                        state: state.clone(),
                        width_pt: w,
                        dx_pt: 0.0,
                        bl_shift: bl,
                    });
                }
            }
            Some(NodeData::Element { name, .. }) if name == "tspan" => {
                let mut tstate = state.clone();
                apply_presentation_attrs(doc, child, &mut tstate);
                let raw = collect_svg_text(doc, child);
                let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
                let opt_x = attr_num(doc, child, "x");
                let opt_y = attr_num(doc, child, "y");
                let dx_u = attr_num(doc, child, "dx").unwrap_or(0.0);
                let dy_u = attr_num(doc, child, "dy").unwrap_or(0.0);
                let new_chunk =
                    chunks.is_empty() || opt_x.is_some() || opt_y.is_some() || dy_u.abs() > 1e-6;
                if let Some(nx) = opt_x {
                    cur_x = nx;
                }
                if let Some(ny) = opt_y {
                    cur_y = ny;
                }
                cur_y += dy_u;
                if new_chunk {
                    chunks.push(TspanChunk {
                        local_x: cur_x + dx_u,
                        local_y: cur_y,
                        anchor: tstate.text_anchor,
                        runs: Vec::new(),
                    });
                }
                if text.is_empty() {
                    continue;
                }
                let fs = (tstate.font_size * scale).max(1.0);
                let fk = FontKey {
                    family: tstate.font_family,
                    bold: tstate.bold,
                    italic: tstate.italic,
                };
                let w = fonts.text_width(fk, &text, fs);
                let bl = if doc.attr(child, "dominant-baseline").is_some() {
                    dominant_baseline_shift(doc, child, fs)
                } else if parent_bl.is_some() {
                    dominant_baseline_shift(doc, node, fs)
                } else {
                    0.0
                };
                let run_dx = if new_chunk { 0.0 } else { dx_u * scale };
                if let Some(ch) = chunks.last_mut() {
                    ch.runs.push(TspanRun {
                        text,
                        state: tstate,
                        width_pt: w,
                        dx_pt: run_dx,
                        bl_shift: bl,
                    });
                }
            }
            _ => {}
        }
    }

    for chunk in chunks {
        if chunk.runs.is_empty() {
            continue;
        }
        let space_w = if chunk.runs.len() > 1 {
            let fs = (state.font_size * scale).max(1.0);
            fonts.char_width(
                FontKey {
                    family: state.font_family,
                    bold: state.bold,
                    italic: state.italic,
                },
                ' ',
                fs,
            )
        } else {
            0.0
        };
        let total_w: f64 = chunk
            .runs
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let gap = if i > 0 && r.dx_pt.abs() < 1e-6 {
                    space_w
                } else {
                    r.dx_pt
                };
                gap + r.width_pt
            })
            .sum();
        let mut cursor_pt = match chunk.anchor {
            TextAnchor::Start => 0.0,
            TextAnchor::Middle => -total_w * 0.5,
            TextAnchor::End => -total_w,
        };
        for (i, r) in chunk.runs.into_iter().enumerate() {
            if i > 0 {
                cursor_pt += if r.dx_pt.abs() < 1e-6 {
                    space_w
                } else {
                    r.dx_pt
                };
            }
            emit_text_span(
                r.text,
                chunk.local_x,
                chunk.local_y,
                cursor_pt,
                r.bl_shift,
                &r.state,
                gradients,
                out,
            );
            cursor_pt += r.width_pt;
        }
    }
}

fn collect_svg_text(doc: &Document, node: NodeId) -> String {
    let mut out = String::new();
    for &c in doc.children(node) {
        match doc.node(c).map(|n| &n.data) {
            Some(NodeData::Text(t)) => out.push_str(t),
            Some(NodeData::Element { name, .. }) if name == "tspan" => {
                out.push_str(&collect_svg_text(doc, c));
            }
            _ => {}
        }
    }
    out
}

fn path_local_bbox(ops: &[PathOp]) -> (f64, f64, f64, f64) {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut push = |x: f64, y: f64| {
        if x < min_x {
            min_x = x;
        }
        if x > max_x {
            max_x = x;
        }
        if y < min_y {
            min_y = y;
        }
        if y > max_y {
            max_y = y;
        }
    };
    for op in ops {
        match *op {
            PathOp::MoveTo(x, y) | PathOp::LineTo(x, y) => push(x, y),
            PathOp::CurveTo(x1, y1, x2, y2, x3, y3) => {
                push(x1, y1);
                push(x2, y2);
                push(x3, y3);
            }
            PathOp::Close => {}
        }
    }
    if !min_x.is_finite() {
        (0.0, 0.0, 1.0, 1.0)
    } else {
        (min_x, min_y, max_x, max_y)
    }
}

fn emit_path(
    ops: Vec<PathOp>,
    state: &SvgState,
    clip: Option<[f64; 4]>,
    gradients: &BTreeMap<String, SvgLinearGradient>,
    out: &mut Vec<Item>,
) {
    if ops.is_empty() || state.opacity <= 0.001 {
        return;
    }
    let m = state.transform;
    let local_bbox = if matches!(state.fill, Some(SvgPaint::Gradient(_))) {
        Some(path_local_bbox(&ops))
    } else {
        None
    };

    let transformed: Vec<PathOp> = ops
        .into_iter()
        .map(|op| match op {
            PathOp::MoveTo(x, y) => {
                let (nx, ny) = m.apply(x, y);
                PathOp::MoveTo(nx, ny)
            }
            PathOp::LineTo(x, y) => {
                let (nx, ny) = m.apply(x, y);
                PathOp::LineTo(nx, ny)
            }
            PathOp::CurveTo(x1, y1, x2, y2, x3, y3) => {
                let (nx1, ny1) = m.apply(x1, y1);
                let (nx2, ny2) = m.apply(x2, y2);
                let (nx3, ny3) = m.apply(x3, y3);
                PathOp::CurveTo(nx1, ny1, nx2, ny2, nx3, ny3)
            }
            PathOp::Close => PathOp::Close,
        })
        .collect();

    let mut fill_opacity = (state.opacity * state.fill_opacity).clamp(0.0, 1.0);
    let mut fill: Option<Color> = None;
    let mut fill_gradient: Option<PathGradient> = None;

    if fill_opacity > 0.001 {
        match state.fill.as_ref() {
            Some(SvgPaint::Color(c)) => {
                fill = Some(*c);
            }
            Some(SvgPaint::Gradient(id)) => {
                if let (Some(g), Some(raw_stops)) =
                    (gradients.get(id), resolve_gradient_stops(gradients, id, 0))
                {
                    let (gx0, gy0, gx1, gy1) = if g.user_space {
                        (g.x1, g.y1, g.x2, g.y2)
                    } else {
                        let (bx0, by0, bx1, by1) = local_bbox.unwrap_or((0.0, 0.0, 1.0, 1.0));
                        let bw = (bx1 - bx0).max(1e-6);
                        let bh = (by1 - by0).max(1e-6);
                        (
                            bx0 + g.x1 * bw,
                            by0 + g.y1 * bh,
                            bx0 + g.x2 * bw,
                            by0 + g.y2 * bh,
                        )
                    };
                    let (px0, py0) = m.apply(gx0, gy0);
                    let (px1, py1) = m.apply(gx1, gy1);
                    let uniform_stop_alpha = raw_stops.first().map_or(1.0, |s| s.2);
                    let all_same_alpha = raw_stops
                        .iter()
                        .all(|s| (s.2 - uniform_stop_alpha).abs() < 1e-3);
                    let stops: Vec<GradientStop> = raw_stops
                        .iter()
                        .map(|&(pos, col, sa)| GradientStop {
                            color: if all_same_alpha || sa >= 0.999 {
                                col
                            } else {
                                blend_white(col, sa)
                            },
                            pos,
                        })
                        .collect();
                    if all_same_alpha && uniform_stop_alpha < 0.999 {
                        fill_opacity = (fill_opacity * uniform_stop_alpha).clamp(0.0, 1.0);
                    }
                    if stops.len() >= 2 {
                        fill_gradient = Some(PathGradient {
                            x0: px0,
                            y0: py0,
                            x1: px1,
                            y1: py1,
                            stops,
                        });
                    } else if let Some(first) = stops.first() {
                        fill = Some(first.color);
                    }
                }
            }
            None => {}
        }
    }

    let scale = m.scale_factor();
    let stroke = state.stroke.and_then(|c| {
        let sa = (state.opacity * state.stroke_opacity).clamp(0.0, 1.0);
        let sw = state.stroke_width * scale;
        if sa <= 0.001 || sw <= 0.0 {
            None
        } else {
            let dash = state
                .stroke_dash
                .as_ref()
                .map(|d| d.iter().map(|v| (v * scale).max(0.1)).collect());
            Some(PathStroke {
                color: c,
                width: sw,
                dash,
                dash_offset: state.stroke_dashoffset * scale,
                linecap: state.stroke_linecap,
                linejoin: state.stroke_linejoin,
                opacity: sa,
            })
        }
    });

    if fill.is_none() && fill_gradient.is_none() && stroke.is_none() {
        return;
    }

    out.push(Item::Path {
        ops: transformed,
        fill,
        fill_opacity,
        fill_gradient,
        fill_even_odd: state.fill_even_odd,
        stroke,
        clip,
    });
}

fn apply_presentation_attrs(doc: &Document, node: NodeId, state: &mut SvgState) {
    // Presentation attributes first, then inline `style="..."` overrides.
    let attr_keys = [
        "color",
        "fill",
        "stroke",
        "stroke-width",
        "stroke-dasharray",
        "stroke-dashoffset",
        "stroke-linecap",
        "stroke-linejoin",
        "opacity",
        "fill-opacity",
        "stroke-opacity",
        "fill-rule",
        "font-family",
        "font-size",
        "font-weight",
        "font-style",
        "text-anchor",
    ];
    for key in attr_keys {
        if let Some(val) = doc.attr(node, key) {
            apply_prop(key, val, state);
        }
    }
    if let Some(style_str) = doc.attr(node, "style") {
        for decl in css::parse_declarations(style_str) {
            apply_prop(&decl.name, &decl.value, state);
        }
    }
}

fn parse_url_fragment_id(v: &str) -> Option<String> {
    let trimmed = v.trim();
    if trimmed.len() >= 5 && trimmed[..4].eq_ignore_ascii_case("url(") {
        let close = trimmed.find(')')?;
        let inner = trimmed
            .get(4..close)?
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .trim();
        let id = inner.strip_prefix('#')?;
        if !id.is_empty() {
            return Some(id.to_string());
        }
    }
    None
}

fn apply_prop(name: &str, val: &str, state: &mut SvgState) {
    let v = val.trim();
    if v.is_empty() || v.eq_ignore_ascii_case("inherit") {
        return;
    }
    match name {
        "color" => {
            if let Some(Some(c)) = parse_color(v, state.color) {
                state.color = c;
            }
        }
        "fill" => {
            if v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("transparent") {
                state.fill = None;
            } else if let Some(id) = parse_url_fragment_id(v) {
                state.fill = Some(SvgPaint::Gradient(id));
            } else if let Some(c) = parse_color(v, state.color) {
                state.fill = c.map(SvgPaint::Color);
            }
        }
        "stroke" => {
            if v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("transparent") {
                state.stroke = None;
            } else if let Some(c) = parse_color(v, state.color) {
                state.stroke = c;
            }
        }
        "stroke-width" => {
            if let Some(n) = parse_svg_unit_num(v) {
                if n >= 0.0 {
                    state.stroke_width = n;
                }
            }
        }
        "stroke-dasharray" => {
            if v.eq_ignore_ascii_case("none") {
                state.stroke_dash = None;
            } else {
                let nums = parse_number_list(v);
                if !nums.is_empty() && nums.iter().all(|x| *x >= 0.0) {
                    state.stroke_dash = Some(nums);
                }
            }
        }
        "stroke-dashoffset" => {
            if let Some(n) = parse_svg_unit_num(v) {
                if n.is_finite() {
                    state.stroke_dashoffset = n;
                }
            }
        }
        "stroke-linecap" => {
            state.stroke_linecap = match v.to_ascii_lowercase().as_str() {
                "round" => 1,
                "square" => 2,
                _ => 0,
            };
        }
        "stroke-linejoin" => {
            state.stroke_linejoin = match v.to_ascii_lowercase().as_str() {
                "round" => 1,
                "bevel" => 2,
                _ => 0,
            };
        }
        "opacity" => {
            if let Ok(a) = v.parse::<f64>() {
                if a.is_finite() {
                    state.opacity = (state.opacity * a.clamp(0.0, 1.0)).clamp(0.0, 1.0);
                }
            }
        }
        "fill-opacity" => {
            if let Ok(a) = v.parse::<f64>() {
                if a.is_finite() {
                    state.fill_opacity = a.clamp(0.0, 1.0);
                }
            }
        }
        "stroke-opacity" => {
            if let Ok(a) = v.parse::<f64>() {
                if a.is_finite() {
                    state.stroke_opacity = a.clamp(0.0, 1.0);
                }
            }
        }
        "fill-rule" => {
            state.fill_even_odd = v.eq_ignore_ascii_case("evenodd");
        }
        "font-family" => {
            state.font_family = fonts::resolve_family(v);
        }
        "font-size" => {
            if let Some(n) = parse_svg_unit_num(v) {
                if n > 0.0 {
                    state.font_size = n;
                }
            }
        }
        "font-weight" => {
            let l = v.to_ascii_lowercase();
            state.bold = l == "bold" || l == "bolder" || l.parse::<f64>().is_ok_and(|w| w >= 600.0);
        }
        "font-style" => {
            let l = v.to_ascii_lowercase();
            state.italic = l == "italic" || l == "oblique";
        }
        "text-anchor" => {
            state.text_anchor = match v.to_ascii_lowercase().as_str() {
                "middle" => TextAnchor::Middle,
                "end" => TextAnchor::End,
                _ => TextAnchor::Start,
            };
        }
        _ => {}
    }
}

fn attr_num(doc: &Document, node: NodeId, attr: &str) -> Option<f64> {
    doc.attr(node, attr).and_then(parse_svg_unit_num)
}

fn parse_svg_unit_num(s: &str) -> Option<f64> {
    let s = s.trim();
    if let Ok(v) = s.parse::<f64>() {
        return v.is_finite().then_some(v);
    }
    if let Some(num) = s.strip_suffix("px") {
        let v: f64 = num.trim().parse().ok()?;
        return v.is_finite().then_some(v);
    }
    if let Some(Len::Pt(pt)) = parse_length(s, 12.0, 12.0) {
        return Some(pt / PX);
    }
    None
}

fn parse_svg_length_pt(s: &str) -> Option<f64> {
    let s = s.trim();
    if let Ok(v) = s.parse::<f64>() {
        return (v.is_finite() && v >= 0.0).then_some(v * PX);
    }
    match parse_length(s, 12.0, 12.0) {
        Some(Len::Pt(pt)) if pt >= 0.0 => Some(pt),
        _ => None,
    }
}

fn parse_viewbox(s: &str) -> Option<(f64, f64, f64, f64)> {
    let nums = parse_number_list(s);
    if nums.len() >= 4 {
        let x = nums.first().copied()?;
        let y = nums.get(1).copied()?;
        let w = nums.get(2).copied()?;
        let h = nums.get(3).copied()?;
        if w > 0.0 && h > 0.0 {
            return Some((x, y, w, h));
        }
    }
    None
}

fn parse_number_list(s: &str) -> Vec<f64> {
    let mut out = Vec::new();
    for tok in s.split(|c: char| c == ',' || c.is_whitespace()) {
        let t = tok.trim();
        if t.is_empty() {
            continue;
        }
        if let Ok(v) = t.parse::<f64>() {
            if v.is_finite() {
                out.push(v);
            }
        }
    }
    out
}

fn parse_transform(s: &str) -> Matrix {
    let mut result = Matrix::IDENTITY;
    let mut rest = s;
    while let Some(open) = rest.find('(') {
        let fname = rest
            .get(..open)
            .unwrap_or("")
            .trim()
            .trim_start_matches(',')
            .trim()
            .to_ascii_lowercase();
        let after = rest.get(open + 1..).unwrap_or("");
        let Some(close) = after.find(')') else {
            break;
        };
        let args = parse_number_list(after.get(..close).unwrap_or(""));
        let step = match fname.as_str() {
            "translate" => {
                let tx = args.first().copied().unwrap_or(0.0);
                let ty = args.get(1).copied().unwrap_or(0.0);
                Matrix::translate(tx, ty)
            }
            "scale" => {
                let sx = args.first().copied().unwrap_or(1.0);
                let sy = args.get(1).copied().unwrap_or(sx);
                Matrix::scale(sx, sy)
            }
            "rotate" => {
                let deg = args.first().copied().unwrap_or(0.0);
                let cx = args.get(1).copied().unwrap_or(0.0);
                let cy = args.get(2).copied().unwrap_or(0.0);
                Matrix::rotate(deg, cx, cy)
            }
            "skewx" => {
                let deg = args.first().copied().unwrap_or(0.0);
                Matrix {
                    a: 1.0,
                    b: 0.0,
                    c: (deg * PI / 180.0).tan(),
                    d: 1.0,
                    e: 0.0,
                    f: 0.0,
                }
            }
            "skewy" => {
                let deg = args.first().copied().unwrap_or(0.0);
                Matrix {
                    a: 1.0,
                    b: (deg * PI / 180.0).tan(),
                    c: 0.0,
                    d: 1.0,
                    e: 0.0,
                    f: 0.0,
                }
            }
            "matrix" if args.len() >= 6 => Matrix {
                a: args.first().copied().unwrap_or(1.0),
                b: args.get(1).copied().unwrap_or(0.0),
                c: args.get(2).copied().unwrap_or(0.0),
                d: args.get(3).copied().unwrap_or(1.0),
                e: args.get(4).copied().unwrap_or(0.0),
                f: args.get(5).copied().unwrap_or(0.0),
            },
            _ => Matrix::IDENTITY,
        };
        result = result.mul(step);
        rest = after.get(close + 1..).unwrap_or("");
    }
    result
}

fn build_rect_ops(x: f64, y: f64, w: f64, h: f64, rx: f64, ry: f64) -> Vec<PathOp> {
    if rx <= 1e-4 && ry <= 1e-4 {
        return vec![
            PathOp::MoveTo(x, y),
            PathOp::LineTo(x + w, y),
            PathOp::LineTo(x + w, y + h),
            PathOp::LineTo(x, y + h),
            PathOp::Close,
        ];
    }
    let kx = rx * KAPPA;
    let ky = ry * KAPPA;
    let x0 = x;
    let x1 = x + w;
    let y0 = y;
    let y1 = y + h;
    vec![
        PathOp::MoveTo(x0 + rx, y0),
        PathOp::LineTo(x1 - rx, y0),
        PathOp::CurveTo(x1 - rx + kx, y0, x1, y0 + ry - ky, x1, y0 + ry),
        PathOp::LineTo(x1, y1 - ry),
        PathOp::CurveTo(x1, y1 - ry + ky, x1 - rx + kx, y1, x1 - rx, y1),
        PathOp::LineTo(x0 + rx, y1),
        PathOp::CurveTo(x0 + rx - kx, y1, x0, y1 - ry + ky, x0, y1 - ry),
        PathOp::LineTo(x0, y0 + ry),
        PathOp::CurveTo(x0, y0 + ry - ky, x0 + rx - kx, y0, x0 + rx, y0),
        PathOp::Close,
    ]
}

fn build_ellipse_ops(cx: f64, cy: f64, rx: f64, ry: f64) -> Vec<PathOp> {
    let kx = rx * KAPPA;
    let ky = ry * KAPPA;
    vec![
        PathOp::MoveTo(cx + rx, cy),
        PathOp::CurveTo(cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry),
        PathOp::CurveTo(cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy),
        PathOp::CurveTo(cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry),
        PathOp::CurveTo(cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy),
        PathOp::Close,
    ]
}

/// Tokenizer and parser for SVG `<path d="...">` strings.
pub fn parse_path_d(d: &str) -> Vec<PathOp> {
    let mut ops = Vec::new();
    let bytes = d.as_bytes();
    let mut i = 0usize;

    let mut cx = 0.0f64;
    let mut cy = 0.0f64;
    let mut sx = 0.0f64;
    let mut sy = 0.0f64;
    let mut last_ctrl: Option<(f64, f64)> = None;
    let mut last_cmd = b' ';
    let mut cmd = b' ';

    let skip_sep = |bytes: &[u8], idx: &mut usize| {
        while let Some(&b) = bytes.get(*idx) {
            if b.is_ascii_whitespace() || b == b',' {
                *idx += 1;
            } else {
                break;
            }
        }
    };

    let parse_num = |bytes: &[u8], idx: &mut usize| -> Option<f64> {
        skip_sep(bytes, idx);
        let start = *idx;
        if let Some(&b) = bytes.get(*idx) {
            if b == b'+' || b == b'-' {
                *idx += 1;
            }
        }
        let mut has_digits = false;
        while let Some(&b) = bytes.get(*idx) {
            if b.is_ascii_digit() {
                has_digits = true;
                *idx += 1;
            } else {
                break;
            }
        }
        if bytes.get(*idx) == Some(&b'.') {
            *idx += 1;
            while let Some(&b) = bytes.get(*idx) {
                if b.is_ascii_digit() {
                    has_digits = true;
                    *idx += 1;
                } else {
                    break;
                }
            }
        }
        if !has_digits {
            *idx = start;
            return None;
        }
        if matches!(bytes.get(*idx), Some(b'e' | b'E')) {
            let exp_save = *idx;
            *idx += 1;
            if matches!(bytes.get(*idx), Some(b'+' | b'-')) {
                *idx += 1;
            }
            let mut exp_digits = false;
            while let Some(&b) = bytes.get(*idx) {
                if b.is_ascii_digit() {
                    exp_digits = true;
                    *idx += 1;
                } else {
                    break;
                }
            }
            if !exp_digits {
                *idx = exp_save;
            }
        }
        let s = std::str::from_utf8(bytes.get(start..*idx)?).ok()?;
        let v: f64 = s.parse().ok()?;
        v.is_finite().then_some(v)
    };

    let parse_flag = |bytes: &[u8], idx: &mut usize| -> Option<bool> {
        skip_sep(bytes, idx);
        match bytes.get(*idx) {
            Some(b'0') => {
                *idx += 1;
                Some(false)
            }
            Some(b'1') => {
                *idx += 1;
                Some(true)
            }
            _ => None,
        }
    };

    let mut steps = 0usize;
    while i < bytes.len() && steps < 50_000 {
        steps += 1;
        skip_sep(bytes, &mut i);
        let Some(&b) = bytes.get(i) else { break };
        if b.is_ascii_alphabetic() {
            cmd = b;
            i += 1;
        } else if cmd == b' ' {
            break;
        }

        match cmd {
            b'M' | b'm' => {
                let (Some(x), Some(y)) = (parse_num(bytes, &mut i), parse_num(bytes, &mut i))
                else {
                    break;
                };
                if cmd == b'm' {
                    cx += x;
                    cy += y;
                } else {
                    cx = x;
                    cy = y;
                }
                sx = cx;
                sy = cy;
                ops.push(PathOp::MoveTo(cx, cy));
                last_ctrl = None;
                last_cmd = cmd;
                // Subsequent coordinate pairs are implicit L / l.
                cmd = if cmd == b'm' { b'l' } else { b'L' };
            }
            b'L' | b'l' => {
                let (Some(x), Some(y)) = (parse_num(bytes, &mut i), parse_num(bytes, &mut i))
                else {
                    break;
                };
                if cmd == b'l' {
                    cx += x;
                    cy += y;
                } else {
                    cx = x;
                    cy = y;
                }
                ops.push(PathOp::LineTo(cx, cy));
                last_ctrl = None;
                last_cmd = cmd;
            }
            b'H' | b'h' => {
                let Some(x) = parse_num(bytes, &mut i) else {
                    break;
                };
                if cmd == b'h' {
                    cx += x;
                } else {
                    cx = x;
                }
                ops.push(PathOp::LineTo(cx, cy));
                last_ctrl = None;
                last_cmd = cmd;
            }
            b'V' | b'v' => {
                let Some(y) = parse_num(bytes, &mut i) else {
                    break;
                };
                if cmd == b'v' {
                    cy += y;
                } else {
                    cy = y;
                }
                ops.push(PathOp::LineTo(cx, cy));
                last_ctrl = None;
                last_cmd = cmd;
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    parse_num(bytes, &mut i),
                    parse_num(bytes, &mut i),
                    parse_num(bytes, &mut i),
                    parse_num(bytes, &mut i),
                    parse_num(bytes, &mut i),
                    parse_num(bytes, &mut i),
                ) else {
                    break;
                };
                let (ax1, ay1, ax2, ay2, ax, ay) = if cmd == b'c' {
                    (cx + x1, cy + y1, cx + x2, cy + y2, cx + x, cy + y)
                } else {
                    (x1, y1, x2, y2, x, y)
                };
                ops.push(PathOp::CurveTo(ax1, ay1, ax2, ay2, ax, ay));
                last_ctrl = Some((ax2, ay2));
                cx = ax;
                cy = ay;
                last_cmd = cmd;
            }
            b'S' | b's' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    parse_num(bytes, &mut i),
                    parse_num(bytes, &mut i),
                    parse_num(bytes, &mut i),
                    parse_num(bytes, &mut i),
                ) else {
                    break;
                };
                let (ax1, ay1) = if matches!(last_cmd, b'C' | b'c' | b'S' | b's') {
                    if let Some((px, py)) = last_ctrl {
                        (2.0 * cx - px, 2.0 * cy - py)
                    } else {
                        (cx, cy)
                    }
                } else {
                    (cx, cy)
                };
                let (ax2, ay2, ax, ay) = if cmd == b's' {
                    (cx + x2, cy + y2, cx + x, cy + y)
                } else {
                    (x2, y2, x, y)
                };
                ops.push(PathOp::CurveTo(ax1, ay1, ax2, ay2, ax, ay));
                last_ctrl = Some((ax2, ay2));
                cx = ax;
                cy = ay;
                last_cmd = cmd;
            }
            b'Q' | b'q' => {
                let (Some(qx), Some(qy), Some(x), Some(y)) = (
                    parse_num(bytes, &mut i),
                    parse_num(bytes, &mut i),
                    parse_num(bytes, &mut i),
                    parse_num(bytes, &mut i),
                ) else {
                    break;
                };
                let (aqx, aqy, ax, ay) = if cmd == b'q' {
                    (cx + qx, cy + qy, cx + x, cy + y)
                } else {
                    (qx, qy, x, y)
                };
                // Degree-elevate quadratic Bezier to exact cubic Bezier.
                let c1x = cx + (2.0 / 3.0) * (aqx - cx);
                let c1y = cy + (2.0 / 3.0) * (aqy - cy);
                let c2x = ax + (2.0 / 3.0) * (aqx - ax);
                let c2y = ay + (2.0 / 3.0) * (aqy - ay);
                ops.push(PathOp::CurveTo(c1x, c1y, c2x, c2y, ax, ay));
                last_ctrl = Some((aqx, aqy));
                cx = ax;
                cy = ay;
                last_cmd = cmd;
            }
            b'T' | b't' => {
                let (Some(x), Some(y)) = (parse_num(bytes, &mut i), parse_num(bytes, &mut i))
                else {
                    break;
                };
                let (aqx, aqy) = if matches!(last_cmd, b'Q' | b'q' | b'T' | b't') {
                    if let Some((px, py)) = last_ctrl {
                        (2.0 * cx - px, 2.0 * cy - py)
                    } else {
                        (cx, cy)
                    }
                } else {
                    (cx, cy)
                };
                let (ax, ay) = if cmd == b't' {
                    (cx + x, cy + y)
                } else {
                    (x, y)
                };
                let c1x = cx + (2.0 / 3.0) * (aqx - cx);
                let c1y = cy + (2.0 / 3.0) * (aqy - cy);
                let c2x = ax + (2.0 / 3.0) * (aqx - ax);
                let c2y = ay + (2.0 / 3.0) * (aqy - ay);
                ops.push(PathOp::CurveTo(c1x, c1y, c2x, c2y, ax, ay));
                last_ctrl = Some((aqx, aqy));
                cx = ax;
                cy = ay;
                last_cmd = cmd;
            }
            b'A' | b'a' => {
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(x), Some(y)) = (
                    parse_num(bytes, &mut i),
                    parse_num(bytes, &mut i),
                    parse_num(bytes, &mut i),
                    parse_flag(bytes, &mut i),
                    parse_flag(bytes, &mut i),
                    parse_num(bytes, &mut i),
                    parse_num(bytes, &mut i),
                ) else {
                    break;
                };
                let (ax, ay) = if cmd == b'a' {
                    (cx + x, cy + y)
                } else {
                    (x, y)
                };
                arc_to_cubics(cx, cy, rx, ry, rot, large, sweep, ax, ay, &mut ops);
                cx = ax;
                cy = ay;
                last_ctrl = None;
                last_cmd = cmd;
            }
            b'Z' | b'z' => {
                ops.push(PathOp::Close);
                cx = sx;
                cy = sy;
                last_ctrl = None;
                last_cmd = cmd;
                cmd = b' ';
            }
            _ => {
                break;
            }
        }
    }

    ops
}

/// Convert an SVG elliptical arc into one or more cubic Bezier segments (SVG
/// 1.1 Implementation Notes F.6.5/F.6.6).
#[allow(clippy::too_many_arguments)]
fn arc_to_cubics(
    x1: f64,
    y1: f64,
    rx_in: f64,
    ry_in: f64,
    phi_deg: f64,
    large_arc: bool,
    sweep: bool,
    x2: f64,
    y2: f64,
    out: &mut Vec<PathOp>,
) {
    if (x1 - x2).abs() < 1e-9 && (y1 - y2).abs() < 1e-9 {
        return;
    }
    let mut rx = rx_in.abs();
    let mut ry = ry_in.abs();
    if rx < 1e-6 || ry < 1e-6 {
        out.push(PathOp::LineTo(x2, y2));
        return;
    }

    let phi = phi_deg * PI / 180.0;
    let cos_p = phi.cos();
    let sin_p = phi.sin();
    let dx2 = (x1 - x2) * 0.5;
    let dy2 = (y1 - y2) * 0.5;
    let x1p = cos_p * dx2 + sin_p * dy2;
    let y1p = -sin_p * dx2 + cos_p * dy2;

    let rx_sq = rx * rx;
    let ry_sq = ry * ry;
    let x1p_sq = x1p * x1p;
    let y1p_sq = y1p * y1p;
    let lambda = x1p_sq / rx_sq + y1p_sq / ry_sq;
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    let rx_sq = rx * rx;
    let ry_sq = ry * ry;

    let num = (rx_sq * ry_sq - rx_sq * y1p_sq - ry_sq * x1p_sq).max(0.0);
    let den = (rx_sq * y1p_sq + ry_sq * x1p_sq).max(1e-12);
    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let coef = sign * (num / den).sqrt();
    let cxp = coef * (rx * y1p / ry);
    let cyp = coef * (-ry * x1p / rx);

    let cx = cos_p * cxp - sin_p * cyp + (x1 + x2) * 0.5;
    let cy = sin_p * cxp + cos_p * cyp + (y1 + y2) * 0.5;

    let vec_angle = |ux: f64, uy: f64, vx: f64, vy: f64| -> f64 {
        let dot = ux * vx + uy * vy;
        let len = (ux * ux + uy * uy).sqrt() * (vx * vx + vy * vy).sqrt();
        let ang = (dot / len.max(1e-12)).clamp(-1.0, 1.0).acos();
        if ux * vy - uy * vx < 0.0 {
            -ang
        } else {
            ang
        }
    };

    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;

    let theta1 = vec_angle(1.0, 0.0, ux, uy);
    let mut dtheta = vec_angle(ux, uy, vx, vy);
    if !sweep && dtheta > 0.0 {
        dtheta -= 2.0 * PI;
    } else if sweep && dtheta < 0.0 {
        dtheta += 2.0 * PI;
    }

    let segs = (dtheta.abs() / (PI * 0.5)).ceil().clamp(1.0, 16.0) as usize;
    let delta = dtheta / segs as f64;
    let alpha = (4.0 / 3.0) * (delta * 0.25).tan();

    for k in 0..segs {
        let t0 = theta1 + delta * k as f64;
        let t1 = t0 + delta;
        let (s0, c0) = t0.sin_cos();
        let (s1, c1) = t1.sin_cos();

        let p1x = c0 - alpha * s0;
        let p1y = s0 + alpha * c0;
        let p2x = c1 + alpha * s1;
        let p2y = s1 - alpha * c1;

        let map = |px: f64, py: f64| -> (f64, f64) {
            let ex = rx * px;
            let ey = ry * py;
            (cos_p * ex - sin_p * ey + cx, sin_p * ex + cos_p * ey + cy)
        };
        let (ax1, ay1) = map(p1x, p1y);
        let (ax2, ay2) = map(p2x, p2y);
        let (ax3, ay3) = if k + 1 == segs { (x2, y2) } else { map(c1, s1) };
        out.push(PathOp::CurveTo(ax1, ay1, ax2, ay2, ax3, ay3));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom;

    #[test]
    fn parses_all_svg_path_commands() {
        let ops = parse_path_d(
            "M 10 10 L 50 10 H 80 V 40 C 80 60 60 80 40 80 Q 10 80 10 40 A 10 10 0 0 1 10 10 Z",
        );
        assert!(ops.len() >= 7);
        assert!(matches!(ops.first(), Some(PathOp::MoveTo(10.0, 10.0))));
        assert!(matches!(ops.last(), Some(PathOp::Close)));
    }

    #[test]
    fn renders_inline_svg_shapes_and_text() {
        let html = r##"<svg width="200" height="100" viewBox="0 0 200 100">
            <rect x="0" y="0" width="200" height="100" rx="6" fill="#f1f5f9" stroke="#334155" stroke-width="2"/>
            <g transform="translate(10, 10)">
                <circle cx="20" cy="20" r="15" fill="#2563eb"/>
                <line x1="0" y1="60" x2="180" y2="60" stroke="#94a3b8" stroke-width="1"/>
                <polygon points="100,10 120,40 80,40" fill="#16a34a"/>
                <text x="100" y="80" text-anchor="middle" font-size="12" fill="#0f172a">Q3 Growth</text>
            </g>
        </svg>"##;
        let doc = dom::parse(html);
        let svg_id = doc.element_children(doc.body).next().unwrap_or(0);
        let (w, h) = svg_intrinsic_size(&doc, svg_id);
        assert!((w - 150.0).abs() < 0.01);
        assert!((h - 75.0).abs() < 0.01);
        let items = render_svg(
            &doc,
            svg_id,
            0.0,
            0.0,
            w,
            h,
            &FontRegistry::empty(),
            Color::BLACK,
            Family::Sans,
        );
        let paths = items
            .iter()
            .filter(|i| matches!(i, Item::Path { .. }))
            .count();
        let texts = items
            .iter()
            .filter(|i| matches!(i, Item::Text { .. }))
            .count();
        assert_eq!(paths, 4);
        assert_eq!(texts, 1);
    }

    #[test]
    fn malformed_svg_paths_and_transforms_never_panic() {
        let _ = parse_path_d("M 10 foo L C Q A 0 0 0 9 9 nan inf ZZZ");
        let _ = parse_transform("rotate(bad) matrix(1,2) scale() translate(");
    }
}
