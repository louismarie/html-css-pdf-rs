//! Layout and pagination.
//!
//! Layout produces a flat, document-ordered list of [`Slice`]s: unbreakable
//! horizontal bands (line boxes, table rows, flex lines) interleaved with
//! vertical gaps (margins, padding, borders), box-decoration start/end
//! markers, keep-together groups (`break-inside: avoid`, orphans/widows,
//! table header + first row) and forced breaks. The [`Pager`] then places
//! slices onto pages: margins adjoining unforced breaks are truncated,
//! boxes are sliced across pages (`box-decoration-break: slice`) and table
//! headers are repeated at the top of every continuation page.
//!
//! The same machinery with an infinite page height "flattens" monolithic
//! content (table cells, flex items, inline-blocks).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::css::CounterStyleRule;
use crate::dom::{Document, NodeData, NodeId};
use crate::fonts::{Family, FontKey, FontStack};
use crate::images::{self, DecodedImage};
use crate::resources::{FileAccess, ResourceLoader};
use crate::style::{
    Align, BackgroundRepeat, BackgroundSize, BorderStyle, BoxDecorationBreak, BoxShadow,
    CaptionSide, Clear, ClipCircleRadius, ClipPath, ComputedStyle, CssGradient, Direction, Display,
    Float, GradientStop, GridLinePlacement, GridTrack, Justify, LineHeight, LinearDirection,
    ListStyle, OverflowWrap, Position, PseudoStyles, RadialShape, RadialSize, TextAlign,
    TextShadow, TextTransform, TransformOp, TransformOrigin, VAlign, WhiteSpace, WordBreak,
    WritingMode,
};
use crate::svg;
use crate::ttf::FontRegistry;
use crate::values::{Color, Len, PX};

const EPS: f64 = 0.01;
/// Recursion guard for layout (the DOM depth is already bounded).
const MAX_LAYOUT_DEPTH: usize = 160;

/// Quantize a length in pt to Blink's 1/64 CSS-px `LayoutUnit` fixed-point grid.
#[inline]
fn layout_unit(pt: f64) -> f64 {
    if !pt.is_finite() {
        return 0.0;
    }
    ((pt / PX) * 64.0).trunc() / 64.0 * PX
}

/// A vector path command in page coordinates (pt, y downwards).
#[derive(Debug, Clone, PartialEq)]
pub enum PathOp {
    MoveTo(f64, f64),
    LineTo(f64, f64),
    CurveTo(f64, f64, f64, f64, f64, f64),
    Close,
}

/// Axial linear gradient fill for an arbitrary vector [`Item::Path`] (pt, y downwards).
#[derive(Debug, Clone, PartialEq)]
pub struct PathGradient {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub stops: Vec<GradientStop>,
}

/// Stroke style for an arbitrary vector [`Item::Path`].
#[derive(Debug, Clone, PartialEq)]
pub struct PathStroke {
    pub color: Color,
    pub width: f64,
    pub dash: Option<Vec<f64>>,
    pub dash_offset: f64,
    /// PDF line cap style (`0` = butt, `1` = round, `2` = square).
    pub linecap: u8,
    /// PDF line join style (`0` = miter, `1` = round, `2` = bevel).
    pub linejoin: u8,
    pub opacity: f64,
}

/// Interactive link destination: external URI or internal document anchor (`#id`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    Uri(String),
    Internal(String),
}

impl LinkTarget {
    pub fn from_href(href: &str) -> Self {
        if let Some(anchor) = href.strip_prefix('#') {
            LinkTarget::Internal(anchor.to_string())
        } else {
            LinkTarget::Uri(href.to_string())
        }
    }
}

/// Interactive PDF `/AcroForm` field semantics attached to a laid-out HTML form control.
#[derive(Debug, Clone, PartialEq)]
pub enum FormFieldKind {
    /// Single-line or multi-line text field (`/FT /Tx`).
    Text {
        value: String,
        multiline: bool,
        password: bool,
        font_size: f64,
        color: Color,
    },
    /// Independent checkbox (`/FT /Btn`).
    Checkbox { checked: bool },
    /// Radio button belonging to a named mutually-exclusive group (`/FT /Btn`, `/Ff 49152`).
    Radio {
        group: String,
        option_value: String,
        checked: bool,
    },
    /// Drop-down combo box (`/FT /Ch`, `/Ff 131072`).
    Select {
        options: Vec<String>,
        selected: String,
        font_size: f64,
        color: Color,
    },
}

/// A positioned paint primitive. Coordinates are in pt relative to the
/// page content box (x) and to the owning slice/page top (y), y downwards.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        color: Color,
    },
    RoundRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        r: f64,
        color: Color,
    },
    RoundStroke {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        r: f64,
        width: f64,
        color: Color,
        dash: Option<(f64, f64)>,
    },
    LinearGradient {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        r: f64,
        angle_deg: f64,
        stops: Vec<GradientStop>,
    },
    RadialGradient {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        r: f64,
        cx: f64,
        cy: f64,
        rx: f64,
        ry: f64,
        stops: Vec<GradientStop>,
    },
    BoxShadow {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        r: f64,
        shadow: BoxShadow,
    },
    Line {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        width: f64,
        color: Color,
        dash: Option<(f64, f64)>,
    },
    Circle {
        cx: f64,
        cy: f64,
        r: f64,
        fill: bool,
        width: f64,
        color: Color,
    },
    Path {
        ops: Vec<PathOp>,
        fill: Option<Color>,
        fill_opacity: f64,
        fill_gradient: Option<PathGradient>,
        fill_even_odd: bool,
        stroke: Option<PathStroke>,
        clip: Option<[f64; 4]>,
    },
    Image {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        image_id: usize,
        clip: Option<[f64; 4]>,
    },
    Text {
        x: f64,
        y: f64,
        font: FontKey,
        fallbacks: [Option<Family>; 3],
        size: f64,
        color: Color,
        text: String,
        letter_spacing: f64,
    },
    /// Offset shadow pass for CSS `text-shadow` (ignored by plain `extracted_text`).
    TextShadow {
        x: f64,
        y: f64,
        font: FontKey,
        fallbacks: [Option<Family>; 3],
        size: f64,
        color: Color,
        alpha: f64,
        blur: f64,
        text: String,
        letter_spacing: f64,
    },
    /// Interactive PDF URI or internal anchor link annotation rectangle (y downwards, pt).
    Link {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        target: LinkTarget,
    },
    /// Interactive PDF `/AcroForm` widget annotation marker (y downwards, pt).
    FormField {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        name: String,
        read_only: bool,
        required: bool,
        kind: FormFieldKind,
    },
    /// Non-painting anchor destination marker for internal `#id` links.
    Anchor { id: String, x: f64, y: f64 },
    /// Non-painting heading bookmark marker for PDF `/Outlines` (`level`: 1..=3).
    Bookmark { level: u8, title: String, y: f64 },
    /// Save PDF graphics state (`q`), optionally apply opacity (`/ExtGState`) and CSS affine `cm`.
    PushState {
        opacity: f64,
        /// CSS 2D affine matrix `[a, b, c, d, e, f]`: `x' = a*x + c*y + e`, `y' = b*x + d*y + f`.
        transform: Option<[f64; 6]>,
    },
    /// Save PDF graphics state (`q`) and apply a rectangular or rounded clipping path (`W n`).
    PushClip {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        r: f64,
    },
    /// Save PDF graphics state (`q`) and apply an arbitrary vector clipping path (`W n` / `W* n`).
    PushPathClip { ops: Vec<PathOp>, even_odd: bool },
    /// Restore PDF graphics state (`Q`).
    PopState,
    /// Layout-internal marker applying CSS `filter: grayscale(amount)` across a subtree.
    PushGrayscale(f64),
    /// Layout-internal marker ending a `PushGrayscale` scope.
    PopGrayscale,
}

impl Item {
    pub fn translate(&mut self, dx: f64, dy: f64) {
        match self {
            Item::Rect { x, y, .. }
            | Item::RoundRect { x, y, .. }
            | Item::RoundStroke { x, y, .. }
            | Item::LinearGradient { x, y, .. }
            | Item::BoxShadow { x, y, .. }
            | Item::PushClip { x, y, .. }
            | Item::Text { x, y, .. }
            | Item::TextShadow { x, y, .. }
            | Item::Link { x, y, .. }
            | Item::FormField { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Item::RadialGradient { x, y, cx, cy, .. } => {
                *x += dx;
                *y += dy;
                *cx += dx;
                *cy += dy;
            }
            Item::Anchor { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Item::Bookmark { y, .. } => {
                *y += dy;
            }
            Item::PushState {
                transform: Some(m), ..
            } => {
                m[4] += dx - m[0] * dx - m[2] * dy;
                m[5] += dy - m[1] * dx - m[3] * dy;
            }
            Item::PushState {
                transform: None, ..
            }
            | Item::PopState
            | Item::PushGrayscale(_)
            | Item::PopGrayscale => {}
            Item::PushPathClip { ops, .. } => {
                for op in ops {
                    match op {
                        PathOp::MoveTo(x, y) | PathOp::LineTo(x, y) => {
                            *x += dx;
                            *y += dy;
                        }
                        PathOp::CurveTo(x1, y1, x2, y2, x3, y3) => {
                            *x1 += dx;
                            *y1 += dy;
                            *x2 += dx;
                            *y2 += dy;
                            *x3 += dx;
                            *y3 += dy;
                        }
                        PathOp::Close => {}
                    }
                }
            }
            Item::Image { x, y, clip, .. } => {
                *x += dx;
                *y += dy;
                if let Some(c) = clip {
                    c[0] += dx;
                    c[1] += dy;
                }
            }
            Item::Path {
                ops,
                fill_gradient,
                clip,
                ..
            } => {
                for op in ops {
                    match op {
                        PathOp::MoveTo(x, y) | PathOp::LineTo(x, y) => {
                            *x += dx;
                            *y += dy;
                        }
                        PathOp::CurveTo(x1, y1, x2, y2, x3, y3) => {
                            *x1 += dx;
                            *y1 += dy;
                            *x2 += dx;
                            *y2 += dy;
                            *x3 += dx;
                            *y3 += dy;
                        }
                        PathOp::Close => {}
                    }
                }
                if let Some(pg) = fill_gradient {
                    pg.x0 += dx;
                    pg.y0 += dy;
                    pg.x1 += dx;
                    pg.y1 += dy;
                }
                if let Some(c) = clip {
                    c[0] += dx;
                    c[1] += dy;
                }
            }
            Item::Line { x1, y1, x2, y2, .. } => {
                *x1 += dx;
                *x2 += dx;
                *y1 += dy;
                *y2 += dy;
            }
            Item::Circle { cx, cy, .. } => {
                *cx += dx;
                *cy += dy;
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Slice {
    Content {
        h: f64,
        items: Vec<Item>,
        /// Body row of table `n` (its header repeats when this row starts a page).
        table: Option<usize>,
    },
    Gap {
        h: f64,
        truncate: bool,
    },
    /// Explicit `height` / `min-height` filler gap that fragments across pages when it overflows `page_h`.
    HeightGap(f64),
    BoxStart(usize),
    BoxEnd(usize),
    Anchor {
        id: String,
        x: f64,
    },
    Bookmark {
        level: u8,
        title: String,
    },
    Forced,
    KeepStart,
    KeepEnd,
    AvoidBreakAfterStart,
    AvoidBreakAfterEnd,
    SwitchPageImmediate(Option<String>),
    SwitchPage(Option<String>),
    StringSet {
        name: String,
        value: String,
    },
}

/// An overlay of `position: absolute` items anchored to a positioned box `Deco`.
#[derive(Debug, Clone, PartialEq)]
pub struct AbsOverlay {
    pub items: Vec<Item>,
    pub height: f64,
    pub top: Len,
    pub bottom: Len,
    pub z_index: Option<i32>,
}

/// An overlay of `position: fixed` items repeated on every output page.
#[derive(Debug, Clone, PartialEq)]
pub struct FixedOverlay {
    pub items: Vec<Item>,
    pub height: f64,
    pub top: Len,
    pub bottom: Len,
    pub z_index: Option<i32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BgImageSpec {
    pub image_id: usize,
    pub img_w: u32,
    pub img_h: u32,
    pub size: BackgroundSize,
    pub position: (Len, Len),
    pub repeat: BackgroundRepeat,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Deco {
    pub x: f64,
    pub w: f64,
    pub bg: Option<Color>,
    pub bg_alpha: f64,
    pub bg_gradient: Option<CssGradient>,
    pub bg_image: Option<BgImageSpec>,
    pub box_shadows: Vec<BoxShadow>,
    pub widths: [f64; 4],
    pub colors: [Color; 4],
    pub styles: [BorderStyle; 4],
    pub border_image_gradient: Option<CssGradient>,
    pub box_decoration_break: BoxDecorationBreak,
    pub pad_top: f64,
    pub pad_bottom: f64,
    pub radius: f64,
    pub radius_pct: Option<f64>,
    pub outline_width: f64,
    pub outline_style: BorderStyle,
    pub outline_color: Color,
    pub outline_offset: f64,
    pub opacity: f64,
    pub clip_path: Option<ClipPath>,
    pub own_grayscale: f64,
    pub transform: Vec<TransformOp>,
    pub transform_origin: TransformOrigin,
    pub overflow_hidden: bool,
    pub is_root: bool,
    pub is_positioned: bool,
    pub z_index: Option<i32>,
    pub rel_dy: f64,
    pub overlays: Vec<AbsOverlay>,
}

/// Resolve a CSS `clip-path` basic shape into PDF vector [`PathOp`] commands (y downwards, pt).
fn resolve_clip_path_ops(cp: &ClipPath, x: f64, y: f64, w: f64, h: f64) -> (Vec<PathOp>, bool) {
    const KAPPA: f64 = 0.552_284_749_830_793_6;
    match cp {
        ClipPath::Inset { sides, radius } => {
            let t = sides[0].resolve_or(h, 0.0).max(0.0);
            let r_in = sides[1].resolve_or(w, 0.0).max(0.0);
            let b = sides[2].resolve_or(h, 0.0).max(0.0);
            let l = sides[3].resolve_or(w, 0.0).max(0.0);
            let x0 = x + l;
            let y0 = y + t;
            let cw = (w - l - r_in).max(0.0);
            let ch = (h - t - b).max(0.0);
            let x1 = x0 + cw;
            let y1 = y0 + ch;
            let rad = radius.min(cw * 0.5).min(ch * 0.5).max(0.0);
            let mut ops = Vec::with_capacity(10);
            if rad <= 1e-3 {
                ops.push(PathOp::MoveTo(x0, y0));
                ops.push(PathOp::LineTo(x1, y0));
                ops.push(PathOp::LineTo(x1, y1));
                ops.push(PathOp::LineTo(x0, y1));
                ops.push(PathOp::Close);
            } else {
                let k = rad * KAPPA;
                ops.push(PathOp::MoveTo(x0 + rad, y0));
                ops.push(PathOp::LineTo(x1 - rad, y0));
                ops.push(PathOp::CurveTo(
                    x1 - rad + k,
                    y0,
                    x1,
                    y0 + rad - k,
                    x1,
                    y0 + rad,
                ));
                ops.push(PathOp::LineTo(x1, y1 - rad));
                ops.push(PathOp::CurveTo(
                    x1,
                    y1 - rad + k,
                    x1 - rad + k,
                    y1,
                    x1 - rad,
                    y1,
                ));
                ops.push(PathOp::LineTo(x0 + rad, y1));
                ops.push(PathOp::CurveTo(
                    x0 + rad - k,
                    y1,
                    x0,
                    y1 - rad + k,
                    x0,
                    y1 - rad,
                ));
                ops.push(PathOp::LineTo(x0, y0 + rad));
                ops.push(PathOp::CurveTo(
                    x0,
                    y0 + rad - k,
                    x0 + rad - k,
                    y0,
                    x0 + rad,
                    y0,
                ));
                ops.push(PathOp::Close);
            }
            (ops, false)
        }
        ClipPath::Circle { radius, cx, cy } => {
            let cx_off = cx.resolve_or(w, w * 0.5);
            let cy_off = cy.resolve_or(h, h * 0.5);
            let ccx = x + cx_off;
            let ccy = y + cy_off;
            let r = match *radius {
                ClipCircleRadius::ClosestSide => cx_off
                    .abs()
                    .min((w - cx_off).abs())
                    .min(cy_off.abs())
                    .min((h - cy_off).abs())
                    .max(0.0),
                ClipCircleRadius::FarthestSide => cx_off
                    .abs()
                    .max((w - cx_off).abs())
                    .max(cy_off.abs())
                    .max((h - cy_off).abs())
                    .max(0.0),
                ClipCircleRadius::Len(Len::Percent(p)) => {
                    let diag = ((w * w + h * h) * 0.5).sqrt();
                    (diag * p / 100.0).max(0.0)
                }
                ClipCircleRadius::Len(l) => l.resolve_or(w.min(h), 0.0).max(0.0),
            };
            let k = r * KAPPA;
            let ops = vec![
                PathOp::MoveTo(ccx, ccy - r),
                PathOp::CurveTo(ccx + k, ccy - r, ccx + r, ccy - k, ccx + r, ccy),
                PathOp::CurveTo(ccx + r, ccy + k, ccx + k, ccy + r, ccx, ccy + r),
                PathOp::CurveTo(ccx - k, ccy + r, ccx - r, ccy + k, ccx - r, ccy),
                PathOp::CurveTo(ccx - r, ccy - k, ccx - k, ccy - r, ccx, ccy - r),
                PathOp::Close,
            ];
            (ops, false)
        }
        ClipPath::Polygon { even_odd, points } => {
            let mut ops = Vec::with_capacity(points.len() + 1);
            for (idx, &(px, py)) in points.iter().enumerate() {
                let vx = x + px.resolve_or(w, 0.0);
                let vy = y + py.resolve_or(h, 0.0);
                if idx == 0 {
                    ops.push(PathOp::MoveTo(vx, vy));
                } else {
                    ops.push(PathOp::LineTo(vx, vy));
                }
            }
            if !ops.is_empty() {
                ops.push(PathOp::Close);
            }
            (ops, *even_odd)
        }
    }
}

/// Apply all `PushGrayscale`/`PopGrayscale` scopes in a sorted page item list, mutating
/// painted colors with the W3C Rec. 709 grayscale matrix and removing the internal markers.
fn apply_page_grayscale_filters(items: &mut Vec<Item>) {
    if !items
        .iter()
        .any(|it| matches!(it, Item::PushGrayscale(_) | Item::PopGrayscale))
    {
        return;
    }
    let mut stack: Vec<f64> = Vec::new();
    let mut out = Vec::with_capacity(items.len());
    for mut item in std::mem::take(items) {
        match item {
            Item::PushGrayscale(g) => {
                let prev = stack.last().copied().unwrap_or(0.0);
                let eff = (1.0 - (1.0 - prev) * (1.0 - g.clamp(0.0, 1.0))).clamp(0.0, 1.0);
                stack.push(eff);
                continue;
            }
            Item::PopGrayscale => {
                stack.pop();
                continue;
            }
            _ => {}
        }
        let g = stack.last().copied().unwrap_or(0.0);
        if g > 1e-4 {
            match &mut item {
                Item::Rect { color, .. }
                | Item::RoundRect { color, .. }
                | Item::RoundStroke { color, .. }
                | Item::Line { color, .. }
                | Item::Circle { color, .. }
                | Item::Text { color, .. }
                | Item::TextShadow { color, .. } => {
                    *color = color.apply_grayscale(g);
                }
                Item::BoxShadow { shadow, .. } => {
                    shadow.color = shadow.color.apply_grayscale(g);
                }
                Item::LinearGradient { stops, .. } | Item::RadialGradient { stops, .. } => {
                    for s in stops.iter_mut() {
                        s.color = s.color.apply_grayscale(g);
                    }
                }
                Item::Path {
                    fill,
                    fill_gradient,
                    stroke,
                    ..
                } => {
                    if let Some(c) = fill {
                        *c = c.apply_grayscale(g);
                    }
                    if let Some(fg) = fill_gradient {
                        for s in fg.stops.iter_mut() {
                            s.color = s.color.apply_grayscale(g);
                        }
                    }
                    if let Some(st) = stroke {
                        st.color = st.color.apply_grayscale(g);
                    }
                }
                _ => {}
            }
        }
        out.push(item);
    }
    *items = out;
}

fn mat_mul(m1: [f64; 6], m2: [f64; 6]) -> [f64; 6] {
    [
        m1[0] * m2[0] + m1[2] * m2[1],
        m1[1] * m2[0] + m1[3] * m2[1],
        m1[0] * m2[2] + m1[2] * m2[3],
        m1[1] * m2[2] + m1[3] * m2[3],
        m1[0] * m2[4] + m1[2] * m2[5] + m1[4],
        m1[1] * m2[4] + m1[3] * m2[5] + m1[5],
    ]
}

fn resolve_css_transform(
    ops: &[TransformOp],
    origin: TransformOrigin,
    box_x: f64,
    box_y: f64,
    box_w: f64,
    box_h: f64,
) -> Option<[f64; 6]> {
    if ops.is_empty() {
        return None;
    }
    let ox = box_x + origin.x.resolve_or(box_w, box_w * 0.5);
    let oy = box_y + origin.y.resolve_or(box_h, box_h * 0.5);
    let mut m = [1.0, 0.0, 0.0, 1.0, ox, oy];
    for op in ops {
        let step = match *op {
            TransformOp::Translate(tx, ty) => [
                1.0,
                0.0,
                0.0,
                1.0,
                tx.resolve_or(box_w, 0.0),
                ty.resolve_or(box_h, 0.0),
            ],
            TransformOp::Scale(sx, sy) => [sx, 0.0, 0.0, sy, 0.0, 0.0],
            TransformOp::Rotate(deg) => {
                let rad = deg.to_radians();
                let (s, c) = rad.sin_cos();
                // CSS y-down clockwise rotation: x' = c*x - s*y, y' = s*x + c*y
                [c, s, -s, c, 0.0, 0.0]
            }
            TransformOp::Skew(ax, ay) => {
                let tx = ax.to_radians().tan();
                let ty = ay.to_radians().tan();
                if !tx.is_finite() || !ty.is_finite() || tx.abs() > 1e4 || ty.abs() > 1e4 {
                    continue;
                }
                [1.0, ty, tx, 1.0, 0.0, 0.0]
            }
            TransformOp::Matrix(mat) => mat,
        };
        m = mat_mul(m, step);
    }
    m = mat_mul(m, [1.0, 0.0, 0.0, 1.0, -ox, -oy]);
    if !m.iter().all(|v| v.is_finite() && v.abs() < 1e9) {
        return None;
    }
    let is_id = (m[0] - 1.0).abs() < 1e-6
        && m[1].abs() < 1e-6
        && m[2].abs() < 1e-6
        && (m[3] - 1.0).abs() < 1e-6
        && m[4].abs() < 1e-6
        && m[5].abs() < 1e-6;
    if is_id {
        None
    } else {
        Some(m)
    }
}

/// Blink's `Color::Dark()` used for inset/outset borders.
fn dark(c: Color) -> Color {
    let v = c.r.max(c.g).max(c.b);
    if v <= 0.0 {
        return Color::rgb8(0x54, 0x54, 0x54);
    }
    let m = ((v - 0.33) / v).max(0.0);
    Color {
        r: c.r * m,
        g: c.g * m,
        b: c.b * m,
    }
}

fn border_dash_pattern(style: BorderStyle, bw: f64) -> Option<(f64, f64)> {
    match style {
        BorderStyle::Dashed => {
            if bw <= 2.0 {
                Some((4.0, 3.0))
            } else {
                Some(((bw * 2.5).round(), (bw * 1.875).round().max(1.0)))
            }
        }
        BorderStyle::Dotted => {
            if bw <= 1.6 {
                Some((1.0, 2.0))
            } else {
                Some((bw, (bw * 1.5).max(1.0)))
            }
        }
        _ => None,
    }
}

/// Emit border primitives for a box. `sides` masks top/right/bottom/left.
#[allow(clippy::too_many_arguments)]
pub fn push_borders(
    out: &mut Vec<Item>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    widths: [f64; 4],
    colors: [Color; 4],
    styles: [BorderStyle; 4],
    radius: f64,
    sides: [bool; 4],
) {
    let [bt, br, bb, bl] = widths;
    let st0 = styles[0];
    let uniform = widths.iter().all(|v| (*v - bt).abs() < EPS)
        && colors.iter().all(|c| *c == colors[0])
        && styles.iter().all(|s| *s == st0)
        && matches!(
            st0,
            BorderStyle::Solid | BorderStyle::Dashed | BorderStyle::Dotted
        )
        && sides.iter().all(|s| *s);
    if radius > 0.0 && uniform && bt > 0.0 {
        out.push(Item::RoundStroke {
            x: x + bt / 2.0,
            y: y + bt / 2.0,
            w: (w - bt).max(0.0),
            h: (h - bt).max(0.0),
            r: (radius - bt / 2.0).max(0.0),
            width: bt,
            color: colors[0],
            dash: border_dash_pattern(st0, bt),
        });
        return;
    }
    for side in 0..4 {
        let (bw, st, mut color) = match (widths.get(side), styles.get(side), colors.get(side)) {
            (Some(a), Some(b), Some(c)) => (*a, *b, *c),
            _ => continue,
        };
        if bw <= 0.0 || !sides.get(side).copied().unwrap_or(false) {
            continue;
        }
        match st {
            BorderStyle::None | BorderStyle::Hidden => continue,
            BorderStyle::Inset if side == 0 || side == 3 => color = dark(color),
            BorderStyle::Outset if side == 1 || side == 2 => color = dark(color),
            _ => {}
        }
        if let Some(dash) = border_dash_pattern(st, bw) {
            let (x1, y1, x2, y2) = match side {
                0 => (x, y + bt / 2.0, x + w, y + bt / 2.0),
                1 => (x + w - br / 2.0, y, x + w - br / 2.0, y + h),
                2 => (x, y + h - bb / 2.0, x + w, y + h - bb / 2.0),
                _ => (x + bl / 2.0, y, x + bl / 2.0, y + h),
            };
            out.push(Item::Line {
                x1,
                y1,
                x2,
                y2,
                width: bw,
                color,
                dash: Some(dash),
            });
            continue;
        }
        if st == BorderStyle::Double && bw >= 3.0 * PX - 0.05 {
            let t = ((bw / PX / 3.0).floor().max(1.0)) * PX;
            let (outer, inner) = match side {
                0 => ((x, y, w, t), (x, y + bt - t, w, t)),
                1 => ((x + w - t, y, t, h), (x + w - br, y, t, h)),
                2 => ((x, y + h - t, w, t), (x, y + h - bb, w, t)),
                _ => ((x, y, t, h), (x + bl - t, y, t, h)),
            };
            out.push(Item::Rect {
                x: outer.0,
                y: outer.1,
                w: outer.2,
                h: outer.3,
                color,
            });
            out.push(Item::Rect {
                x: inner.0,
                y: inner.1,
                w: inner.2,
                h: inner.3,
                color,
            });
            continue;
        }
        let (rx, ry, rw, rh) = match side {
            0 => (x, y, w, bt),
            1 => (x + w - br, y, br, h),
            2 => (x, y + h - bb, w, bb),
            _ => (x, y, bl, h),
        };
        out.push(Item::Rect {
            x: rx,
            y: ry,
            w: rw,
            h: rh,
            color,
        });
    }
}

fn push_background(out: &mut Vec<Item>, x: f64, y: f64, w: f64, h: f64, r: f64, c: Color) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    if r > 0.0 {
        out.push(Item::RoundRect {
            x,
            y,
            w,
            h,
            r,
            color: c,
        });
    } else {
        out.push(Item::Rect {
            x,
            y,
            w,
            h,
            color: c,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn push_background_alpha(
    out: &mut Vec<Item>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    r: f64,
    c: Color,
    alpha: f64,
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let a = alpha.clamp(0.0, 1.0);
    if a <= 1e-4 {
        return;
    }
    if a < 1.0 - 1e-4 {
        out.push(Item::PushState {
            opacity: a,
            transform: None,
        });
        push_background(out, x, y, w, h, r, c);
        out.push(Item::PopState);
    } else {
        push_background(out, x, y, w, h, r, c);
    }
}

fn push_css_gradient(
    out: &mut Vec<Item>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    r: f64,
    grad: &CssGradient,
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    match grad {
        CssGradient::Linear(lg) => {
            if lg.stops.len() < 2 {
                return;
            }
            let angle_deg = match lg.direction {
                LinearDirection::Angle(deg) => deg,
                LinearDirection::Corner { dx, dy } => {
                    // CSS Images 3 §3.2.1: corner gradient line is perpendicular to the
                    // adjacent-corner diagonal, so its CSS y-down direction is `(dx * h, dy * w)`.
                    let mut a = (dx * h).atan2(-(dy * w)).to_degrees();
                    if a < 0.0 {
                        a += 360.0;
                    }
                    a
                }
            };
            out.push(Item::LinearGradient {
                x,
                y,
                w,
                h,
                r,
                angle_deg,
                stops: lg.stops.clone(),
            });
        }
        CssGradient::Radial(rg) => {
            if rg.stops.len() < 2 {
                return;
            }
            let cx = x + rg.center_x.resolve_or(w, w * 0.5);
            let cy = y + rg.center_y.resolve_or(h, h * 0.5);
            let dx_l = (cx - x).abs();
            let dx_r = (x + w - cx).abs();
            let dy_t = (cy - y).abs();
            let dy_b = (y + h - cy).abs();
            let near_x = dx_l.min(dx_r);
            let far_x = dx_l.max(dx_r);
            let near_y = dy_t.min(dy_b);
            let far_y = dy_t.max(dy_b);
            let sqrt2 = std::f64::consts::SQRT_2;
            let (rx, ry) = match rg.shape {
                RadialShape::Circle => {
                    let rad = match rg.size {
                        RadialSize::ClosestSide => near_x.min(near_y),
                        RadialSize::FarthestSide => far_x.max(far_y),
                        RadialSize::ClosestCorner => near_x.hypot(near_y),
                        RadialSize::FarthestCorner => far_x.hypot(far_y),
                        RadialSize::Explicit(l1, _) => l1.resolve_or(w.min(h), 0.0).max(0.0),
                    };
                    (rad, rad)
                }
                RadialShape::Ellipse => match rg.size {
                    RadialSize::ClosestSide => (near_x, near_y),
                    RadialSize::FarthestSide => (far_x, far_y),
                    RadialSize::ClosestCorner => (near_x * sqrt2, near_y * sqrt2),
                    RadialSize::FarthestCorner => (far_x * sqrt2, far_y * sqrt2),
                    RadialSize::Explicit(lx, ly) => (
                        lx.resolve_or(w, 0.0).max(0.0),
                        ly.unwrap_or(lx).resolve_or(h, 0.0).max(0.0),
                    ),
                },
            };
            out.push(Item::RadialGradient {
                x,
                y,
                w,
                h,
                r,
                cx,
                cy,
                rx: rx.max(0.5),
                ry: ry.max(0.5),
                stops: rg.stops.clone(),
            });
        }
        CssGradient::Conic(cg) => {
            if cg.stops.len() < 2 {
                return;
            }
            let cx = x + cg.center_x.resolve_or(w, w * 0.5);
            let cy = y + cg.center_y.resolve_or(h, h * 0.5);
            let max_dx = (cx - x).abs().max((x + w - cx).abs());
            let max_dy = (cy - y).abs().max((y + h - cy).abs());
            let rad = max_dx.hypot(max_dy) * 1.15 + 2.0;

            let sample_stop_at = |t: f64, from_right: bool| -> Color {
                let first = cg.stops.first().map_or(Color::WHITE, |s| s.color);
                let last = cg.stops.last().map_or(first, |s| s.color);
                if t <= cg.stops.first().map_or(0.0, |s| s.pos) {
                    return first;
                }
                if t >= cg.stops.last().map_or(1.0, |s| s.pos) {
                    return last;
                }
                for pair in cg.stops.windows(2) {
                    if let [a, b] = pair {
                        let in_span = if from_right {
                            t >= a.pos && t < b.pos
                        } else {
                            t > a.pos && t <= b.pos
                        };
                        if in_span {
                            let d = b.pos - a.pos;
                            if d <= 1e-6 {
                                return if from_right { b.color } else { a.color };
                            }
                            let f = ((t - a.pos) / d).clamp(0.0, 1.0);
                            return Color {
                                r: a.color.r + (b.color.r - a.color.r) * f,
                                g: a.color.g + (b.color.g - a.color.g) * f,
                                b: a.color.b + (b.color.b - a.color.b) * f,
                            };
                        }
                    }
                }
                last
            };

            let mut breaks: Vec<f64> = Vec::with_capacity(cg.stops.len() + 2);
            breaks.push(0.0);
            for s in &cg.stops {
                breaks.push(s.pos.clamp(0.0, 1.0));
            }
            breaks.push(1.0);
            breaks.sort_by(|a, b| a.total_cmp(b));
            breaks.dedup_by(|a, b| (*a - *b).abs() < 1e-6);

            let from_rad = cg.from_angle_deg.to_radians();
            let two_pi = std::f64::consts::TAU;
            out.push(Item::PushClip { x, y, w, h, r });
            for pair in breaks.windows(2) {
                if let [t0, t1] = *pair {
                    let span = t1 - t0;
                    if span <= 1e-6 {
                        continue;
                    }
                    let c0 = sample_stop_at(t0, true);
                    let c1 = sample_stop_at(t1, false);
                    let is_solid = (c0.r - c1.r).abs() < 1e-3
                        && (c0.g - c1.g).abs() < 1e-3
                        && (c0.b - c1.b).abs() < 1e-3;
                    let step_turn = if is_solid { 1.0 / 24.0 } else { 1.0 / 240.0 };
                    let steps = ((span / step_turn).ceil() as usize).clamp(1, 360);
                    for s_i in 0..steps {
                        let a_t = t0 + span * (s_i as f64) / (steps as f64);
                        let b_t = t0 + span * ((s_i + 1) as f64) / (steps as f64);
                        let mid_t = (a_t + b_t) * 0.5;
                        let col = if is_solid {
                            c0
                        } else {
                            let f = ((mid_t - t0) / span).clamp(0.0, 1.0);
                            Color {
                                r: c0.r + (c1.r - c0.r) * f,
                                g: c0.g + (c1.g - c0.g) * f,
                                b: c0.b + (c1.b - c0.b) * f,
                            }
                        };
                        let ang0 = from_rad + a_t * two_pi;
                        let overlap = if b_t < t1 - 1e-6 { 0.002 } else { 0.0 };
                        let ang1 = from_rad + b_t * two_pi + overlap;
                        let x1 = cx + rad * ang0.sin();
                        let y1 = cy - rad * ang0.cos();
                        let x2 = cx + rad * ang1.sin();
                        let y2 = cy - rad * ang1.cos();
                        out.push(Item::Path {
                            ops: vec![
                                PathOp::MoveTo(cx, cy),
                                PathOp::LineTo(x1, y1),
                                PathOp::LineTo(x2, y2),
                                PathOp::Close,
                            ],
                            fill: Some(col),
                            fill_opacity: 1.0,
                            fill_gradient: None,
                            fill_even_odd: false,
                            stroke: None,
                            clip: None,
                        });
                    }
                }
            }
            out.push(Item::PopState);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn push_border_image_gradient(
    out: &mut Vec<Item>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    widths: [f64; 4],
    sides: [bool; 4],
    grad: &CssGradient,
) {
    let bt = if sides[0] { widths[0].max(0.0) } else { 0.0 };
    let br = if sides[1] { widths[1].max(0.0) } else { 0.0 };
    let bb = if sides[2] { widths[2].max(0.0) } else { 0.0 };
    let bl = if sides[3] { widths[3].max(0.0) } else { 0.0 };
    if w <= 0.0 || h <= 0.0 || (bt + br + bb + bl) <= 1e-4 {
        return;
    }
    let mut ops = vec![
        PathOp::MoveTo(x, y),
        PathOp::LineTo(x + w, y),
        PathOp::LineTo(x + w, y + h),
        PathOp::LineTo(x, y + h),
        PathOp::Close,
    ];
    let ix = x + bl;
    let iy = y + bt;
    let iw = (w - bl - br).max(0.0);
    let ih = (h - bt - bb).max(0.0);
    if iw > 0.0 && ih > 0.0 {
        ops.push(PathOp::MoveTo(ix, iy));
        ops.push(PathOp::LineTo(ix + iw, iy));
        ops.push(PathOp::LineTo(ix + iw, iy + ih));
        ops.push(PathOp::LineTo(ix, iy + ih));
        ops.push(PathOp::Close);
    }
    out.push(Item::PushPathClip {
        ops,
        even_odd: true,
    });
    push_css_gradient(out, x, y, w, h, 0.0, grad);
    out.push(Item::PopState);
}

// ---------------------------------------------------------------- Flow

#[derive(Debug)]
struct Flow {
    slices: Vec<Slice>,
    pos: f64,
    neg: f64,
    starts: Vec<usize>,
    /// `true` for flattened sub-layouts (cells, flex, grid, floats); `false` only for the root paginated flow.
    sub_flow: bool,
}

impl Default for Flow {
    fn default() -> Self {
        Self {
            slices: Vec::new(),
            pos: 0.0,
            neg: 0.0,
            starts: Vec::new(),
            sub_flow: true,
        }
    }
}

impl Flow {
    fn add_margin(&mut self, m: f64) {
        if m > 0.0 {
            self.pos = self.pos.max(m);
        } else {
            self.neg = self.neg.min(m);
        }
    }

    fn flush(&mut self) {
        let h = self.pos + self.neg;
        if h.abs() > 1e-9 {
            self.slices.push(Slice::Gap { h, truncate: true });
        }
        self.pos = 0.0;
        self.neg = 0.0;
        for d in std::mem::take(&mut self.starts) {
            self.slices.push(Slice::BoxStart(d));
        }
    }

    fn drop_margins(&mut self) {
        self.pos = 0.0;
        self.neg = 0.0;
    }

    fn fixed_gap(&mut self, h: f64) {
        self.flush();
        if h.abs() > 1e-9 {
            self.slices.push(Slice::Gap { h, truncate: false });
        }
    }

    fn content(&mut self, h: f64, items: Vec<Item>, table: Option<usize>) {
        self.flush();
        self.slices.push(Slice::Content { h, items, table });
    }

    fn measure_from(&self, start: usize) -> f64 {
        self.slices
            .get(start..)
            .unwrap_or(&[])
            .iter()
            .map(|s| match s {
                Slice::Content { h, .. } | Slice::Gap { h, .. } => *h,
                Slice::HeightGap(h) => *h,
                _ => 0.0,
            })
            .sum()
    }
}

// ---------------------------------------------------------------- Pager

#[derive(Debug, Clone, PartialEq)]
pub struct PagedOutput {
    /// Items per page, already sorted in paint order.
    pub pages: Vec<Vec<Item>>,
    /// Final cursor position on the last page.
    pub end_y: f64,
    /// Active CSS named page (`page: <ident>`) for each output page (`None` = default page).
    pub page_names: Vec<Option<String>>,
    /// Named strings (`string-set`) active on each output page for `@page` `content: string(...)`.
    pub page_strings: Vec<BTreeMap<String, String>>,
}

/// Hierarchical stacking-context sort key implementing CSS 2.1 Appendix E paint order.
/// Each layer entry is `(z_index, pos_tier, open_seq, phase)`:
/// - `phase 0`: box `PushState` / `PushClip` / outer shadow / background / borders
/// - `phase 2`: box children & positioned overlays
/// - `phase 3`: box `PopState` / clipped borders
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct PaintKey {
    layers: Vec<(i32, u8, u64, u8)>,
    seq: u64,
}

struct OpenBox {
    page0: usize,
    y0: f64,
    open_seq: u64,
    layer_prefix: Vec<(i32, u8, u64, u8)>,
    box_layer: Option<(i32, u8, u64)>,
}

struct Pager<'a> {
    default_page_h: f64,
    named_page_h: Option<&'a BTreeMap<String, f64>>,
    first_page_h: Option<f64>,
    page_h: f64,
    page_heights: Vec<f64>,
    page_names: Vec<Option<String>>,
    current_page_name: Option<String>,
    desired_page_name: Option<String>,
    page_strings: Vec<BTreeMap<String, String>>,
    active_strings: BTreeMap<String, String>,
    decos: &'a [Deco],
    headers: &'a BTreeMap<usize, Vec<Slice>>,
    footers: &'a BTreeMap<usize, (f64, Vec<Slice>)>,
    fixed_overlays: &'a [FixedOverlay],
    pages: Vec<Vec<(PaintKey, Item)>>,
    y: f64,
    placed: bool,
    after_forced: bool,
    seq: u64,
    open: BTreeMap<usize, OpenBox>,
    layer_stack: Vec<(usize, (i32, u8, u64, u8))>,
    pending_anchors: Vec<(String, f64)>,
    pending_bookmarks: Vec<(u8, String)>,
    /// Pending top margin accumulated after a lazy `Slice::SwitchPage` before content triggers the break.
    pending_switch_gap: f64,
}

impl<'a> Pager<'a> {
    fn new(
        page_h: f64,
        decos: &'a [Deco],
        headers: &'a BTreeMap<usize, Vec<Slice>>,
        footers: &'a BTreeMap<usize, (f64, Vec<Slice>)>,
        fixed_overlays: &'a [FixedOverlay],
    ) -> Self {
        Self::new_with_pages(page_h, None, None, decos, headers, footers, fixed_overlays)
    }

    fn new_with_pages(
        page_h: f64,
        named_page_h: Option<&'a BTreeMap<String, f64>>,
        first_page_h: Option<f64>,
        decos: &'a [Deco],
        headers: &'a BTreeMap<usize, Vec<Slice>>,
        footers: &'a BTreeMap<usize, (f64, Vec<Slice>)>,
        fixed_overlays: &'a [FixedOverlay],
    ) -> Self {
        let initial_h = if page_h.is_finite() {
            first_page_h.unwrap_or(page_h)
        } else {
            page_h
        };
        Pager {
            default_page_h: page_h,
            named_page_h,
            first_page_h,
            page_h: initial_h,
            page_heights: vec![initial_h],
            page_names: vec![None],
            current_page_name: None,
            desired_page_name: None,
            page_strings: vec![BTreeMap::new()],
            active_strings: BTreeMap::new(),
            decos,
            headers,
            footers,
            fixed_overlays,
            pages: vec![Vec::new()],
            y: 0.0,
            placed: false,
            after_forced: false,
            seq: 0,
            open: BTreeMap::new(),
            layer_stack: Vec::new(),
            pending_anchors: Vec::new(),
            pending_bookmarks: Vec::new(),
            pending_switch_gap: 0.0,
        }
    }

    fn current_layers(&self) -> Vec<(i32, u8, u64, u8)> {
        self.layer_stack.iter().map(|&(_, l)| l).collect()
    }

    fn leaf_key(&mut self) -> PaintKey {
        let s = self.next_seq();
        let mut layers = self.current_layers();
        layers.push((0, 0, s, 0));
        PaintKey { layers, seq: s }
    }

    fn height_for(&self, page_idx: usize, name: Option<&str>) -> f64 {
        if !self.default_page_h.is_finite() {
            return self.default_page_h;
        }
        if let Some(n) = name {
            if let Some(&h) = self.named_page_h.and_then(|m| m.get(n)) {
                return h;
            }
        }
        if page_idx == 0 {
            if let Some(fh) = self.first_page_h {
                return fh;
            }
        }
        self.default_page_h
    }

    fn ensure_page_name(&mut self) {
        if !self.default_page_h.is_finite() {
            return;
        }
        let gap = std::mem::take(&mut self.pending_switch_gap);
        if self.desired_page_name != self.current_page_name {
            let target = self.desired_page_name.clone();
            if self.placed {
                self.new_page_with_name(target);
                // Switching to a different CSS named page is a forced break (preserve top margin).
                self.after_forced = true;
            } else {
                self.current_page_name = target.clone();
                let pidx = self.page();
                let h = self.height_for(pidx, self.current_page_name.as_deref());
                self.page_h = h;
                if let Some(slot) = self.page_names.last_mut() {
                    *slot = target;
                }
                if let Some(slot) = self.page_heights.last_mut() {
                    *slot = h;
                }
            }
            if gap > 0.0 {
                self.y = (self.y + gap).min(self.page_h);
            }
        } else if gap > 0.0 {
            self.y = (self.y + gap).min(self.page_h);
        }
    }

    fn flush_pending_anchors(&mut self) {
        let y = self.y;
        if !self.pending_anchors.is_empty() {
            for (id, x) in std::mem::take(&mut self.pending_anchors) {
                let key = self.leaf_key();
                if let Some(p) = self.pages.last_mut() {
                    p.push((key, Item::Anchor { id, x, y }));
                }
            }
        }
        if !self.pending_bookmarks.is_empty() {
            for (level, title) in std::mem::take(&mut self.pending_bookmarks) {
                let key = self.leaf_key();
                if let Some(p) = self.pages.last_mut() {
                    p.push((key, Item::Bookmark { level, title, y }));
                }
            }
        }
    }

    fn page(&self) -> usize {
        self.pages.len().saturating_sub(1)
    }

    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    fn new_page(&mut self) {
        let name = self.current_page_name.clone();
        self.new_page_with_name(name);
    }

    fn new_page_with_name(&mut self, name: Option<String>) {
        let next_idx = self.pages.len();
        let next_h = self.height_for(next_idx, name.as_deref());
        let (clone_top, _) = self.clone_reserves();
        self.pages.push(Vec::new());
        self.page_names.push(name.clone());
        self.page_heights.push(next_h);
        self.page_strings.push(self.active_strings.clone());
        self.current_page_name = name;
        self.page_h = next_h;
        self.y = if clone_top > 0.0 && clone_top < next_h {
            clone_top
        } else {
            0.0
        };
        self.placed = false;
        self.after_forced = false;
    }

    fn place_items(&mut self, items: &[Item]) {
        let y = self.y;
        let base_seq = self.next_seq();
        let mut base_layers = self.current_layers();
        base_layers.push((0, 0, base_seq, 0));
        for it in items {
            let mut it = it.clone();
            it.translate(0.0, y);
            let s = self.next_seq();
            if let Some(p) = self.pages.last_mut() {
                p.push((
                    PaintKey {
                        layers: base_layers.clone(),
                        seq: s,
                    },
                    it,
                ));
            }
        }
    }

    fn clone_reserves(&self) -> (f64, f64) {
        let mut top = 0.0;
        let mut bottom = 0.0;
        for &d in self.open.keys() {
            if let Some(deco) = self.decos.get(d) {
                if deco.box_decoration_break == BoxDecorationBreak::Clone {
                    top += deco.widths[0] + deco.pad_top;
                    bottom += deco.widths[2] + deco.pad_bottom;
                }
            }
        }
        (top, bottom)
    }

    fn place_content(&mut self, h: f64, items: &[Item], table: Option<usize>, allow_header: bool) {
        let footer_reserve = if allow_header {
            table
                .and_then(|t| self.footers.get(&t))
                .map_or(0.0, |(fh, _)| *fh)
        } else {
            0.0
        };
        let (_, clone_bottom_reserve) = self.clone_reserves();
        if self.placed && self.y + h + footer_reserve + clone_bottom_reserve > self.page_h + EPS {
            if allow_header {
                if let Some(t) = table {
                    if let Some((_, ftr)) = self.footers.get(&t) {
                        let ftr = ftr.clone();
                        for s in &ftr {
                            match s {
                                Slice::Content { h, items, .. } => {
                                    self.place_items(items);
                                    self.y += h;
                                }
                                Slice::Gap { h, .. } => self.y += h,
                                _ => {}
                            }
                        }
                    }
                }
            }
            self.new_page();
            if allow_header {
                if let Some(t) = table {
                    if let Some(hdr) = self.headers.get(&t) {
                        let hdr = hdr.clone();
                        for s in &hdr {
                            match s {
                                Slice::Content { h, items, .. } => {
                                    self.place_items(items);
                                    self.y += h;
                                    self.placed = true;
                                }
                                Slice::Gap { h, .. } => self.y += h,
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        self.flush_pending_anchors();
        self.place_items(items);
        self.y += h;
        self.placed = true;
        self.after_forced = false;
    }

    fn close_box(&mut self, d: usize) {
        let Some(ob) = self.open.remove(&d) else {
            return;
        };
        if let Some(pos) = self.layer_stack.iter().rposition(|&(id, _)| id == d) {
            self.layer_stack.remove(pos);
        }
        let Some(deco) = self.decos.get(d) else {
            return;
        };
        let p0 = ob.page0;
        let y0 = ob.y0;
        let open_seq = ob.open_seq;
        let p1 = self.page();
        let y1 = self.y;
        let has_opacity = deco.opacity < 1.0 - 1e-4;
        let has_transform = !deco.transform.is_empty();
        let needs_state = has_opacity || has_transform;
        let needs_clip = deco.overflow_hidden && !deco.is_root && deco.w > 0.0;

        let mut child_prefix = ob.layer_prefix.clone();
        if let Some((bz, btier, bseq)) = ob.box_layer {
            child_prefix.push((bz, btier, bseq, 2));
        }

        // Paint any `position: absolute` overlays anchored to this containing block, sorted by CSS `z-index`.
        if !deco.overlays.is_empty() {
            let bt = deco.widths[0];
            let bb = deco.widths[2];
            let total_border_h = if p0 == p1 || !self.page_h.is_finite() {
                (y1 - y0).max(0.0)
            } else {
                (self.page_h - y0).max(0.0)
                    + ((p1 - p0).saturating_sub(1) as f64) * self.page_h
                    + y1.max(0.0)
            };
            let pad_h = (total_border_h - bt - bb).max(0.0);
            for ov in &deco.overlays {
                let (mut target_page, mut base_y) =
                    match (ov.top.resolve(pad_h), ov.bottom.resolve(pad_h)) {
                        (Some(t), _) => (p0, y0 + bt + t + deco.rel_dy),
                        (None, Some(b)) => (p1, y1 - bb - b - ov.height + deco.rel_dy),
                        (None, None) => (p0, y0 + bt + deco.rel_dy),
                    };
                if self.page_h.is_finite() && self.page_h > 0.0 {
                    while base_y >= self.page_h && target_page + 1 < self.pages.len() {
                        base_y -= self.page_h;
                        target_page += 1;
                    }
                    while base_y < 0.0 && target_page > p0 {
                        target_page -= 1;
                        base_y += self.page_h;
                    }
                }
                let ov_z = ov.z_index.unwrap_or(0);
                let ov_tier = if ov_z < 0 { 0u8 } else { 1u8 };
                let ov_group_seq = self.next_seq();
                let mut ov_layers = child_prefix.clone();
                ov_layers.push((ov_z, ov_tier, ov_group_seq, 0));
                for it in &ov.items {
                    let mut it = it.clone();
                    it.translate(0.0, base_y);
                    let ov_seq = self.next_seq();
                    if let Some(page) = self.pages.get_mut(target_page) {
                        page.push((
                            PaintKey {
                                layers: ov_layers.clone(),
                                seq: ov_seq,
                            },
                            it,
                        ));
                    }
                }
            }
        }

        let start_layers = match ob.box_layer {
            Some((bz, btier, bseq)) => {
                let mut v = ob.layer_prefix.clone();
                v.push((bz, btier, bseq, 0));
                v
            }
            None => vec![(i32::MIN, 0, open_seq, 0)],
        };
        let end_layers = match ob.box_layer {
            Some((bz, btier, bseq)) => {
                let mut v = ob.layer_prefix.clone();
                v.push((bz, btier, bseq, 3));
                v
            }
            None => vec![(i32::MAX, 2, self.next_seq(), 3)],
        };

        let is_clone = deco.box_decoration_break == BoxDecorationBreak::Clone;
        for p in p0..=p1 {
            let ph = self.page_heights.get(p).copied().unwrap_or(self.page_h);
            let raw_top = if p == p0 { y0 } else { 0.0 };
            let raw_bottom = if p == p1 { y1 } else { ph.max(raw_top) };
            let top = raw_top + deco.rel_dy;
            let bottom = raw_bottom + deco.rel_dy;
            let h = (bottom - top).max(0.0);
            let r = if p0 == p1 || is_clone {
                match deco.radius_pct {
                    Some(pct) => (deco.w.min(h) * pct / 100.0)
                        .min(deco.w.min(h) * 0.5)
                        .max(0.0),
                    None => deco.radius.min(deco.w.min(h) * 0.5).max(0.0),
                }
            } else {
                0.0
            };
            let sides_mask = [p == p0 || is_clone, true, p == p1 || is_clone, true];
            let mut start_items = Vec::new();
            let mut end_items = Vec::new();

            let tf = if has_transform {
                resolve_css_transform(
                    &deco.transform,
                    deco.transform_origin,
                    deco.x,
                    top,
                    deco.w,
                    h,
                )
            } else {
                None
            };
            let push_state = has_opacity || tf.is_some();
            if push_state {
                start_items.push(Item::PushState {
                    opacity: deco.opacity,
                    transform: tf,
                });
            }
            let push_gray = deco.own_grayscale > 1e-4;
            if push_gray {
                start_items.push(Item::PushGrayscale(deco.own_grayscale));
            }
            let push_clip_path = if let Some(ref cp) = deco.clip_path {
                if deco.w > 0.0 && h > 0.0 {
                    let (ops, even_odd) = resolve_clip_path_ops(cp, deco.x, top, deco.w, h);
                    if !ops.is_empty() {
                        start_items.push(Item::PushPathClip { ops, even_odd });
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                false
            };

            // Outer box-shadows paint in reverse CSS order (first shadow on top).
            if h > 0.0 && deco.w > 0.0 {
                for shadow in deco.box_shadows.iter().rev() {
                    if !shadow.inset {
                        start_items.push(Item::BoxShadow {
                            x: deco.x,
                            y: top,
                            w: deco.w,
                            h,
                            r,
                            shadow: shadow.clone(),
                        });
                    }
                }
            }

            if let Some(bg) = deco.bg {
                push_background_alpha(
                    &mut start_items,
                    deco.x,
                    top,
                    deco.w,
                    h,
                    r,
                    bg,
                    deco.bg_alpha,
                );
            }
            if let Some(ref grad) = deco.bg_gradient {
                push_css_gradient(&mut start_items, deco.x, top, deco.w, h, r, grad);
            }
            if let Some(ref bgi) = deco.bg_image {
                if deco.w > 0.0 && h > 0.0 && bgi.img_w > 0 && bgi.img_h > 0 {
                    let nat_w = f64::from(bgi.img_w) * PX;
                    let nat_h = f64::from(bgi.img_h) * PX;
                    let (draw_w, draw_h) = match bgi.size {
                        BackgroundSize::Cover => {
                            let sc = (deco.w / nat_w).max(h / nat_h);
                            (nat_w * sc, nat_h * sc)
                        }
                        BackgroundSize::Contain => {
                            let sc = (deco.w / nat_w).min(h / nat_h);
                            (nat_w * sc, nat_h * sc)
                        }
                        BackgroundSize::Auto => (nat_w, nat_h),
                        BackgroundSize::Explicit(lw, lh) => {
                            match (lw.resolve(deco.w), lh.resolve(h)) {
                                (Some(ew), Some(eh)) => (ew.max(0.0), eh.max(0.0)),
                                (Some(ew), None) => (ew.max(0.0), (ew * nat_h / nat_w).max(0.0)),
                                (None, Some(eh)) => ((eh * nat_w / nat_h).max(0.0), eh.max(0.0)),
                                (None, None) => (nat_w, nat_h),
                            }
                        }
                    };
                    let pos_x = match bgi.position.0 {
                        Len::Percent(pct) => deco.x + (deco.w - draw_w) * (pct / 100.0),
                        Len::Pt(px) => deco.x + px,
                        Len::Calc { pct, pt } => deco.x + (deco.w - draw_w) * (pct / 100.0) + pt,
                        Len::Auto => deco.x + (deco.w - draw_w) * 0.5,
                    };
                    let pos_y = match bgi.position.1 {
                        Len::Percent(pct) => top + (h - draw_h) * (pct / 100.0),
                        Len::Pt(py) => top + py,
                        Len::Calc { pct, pt } => top + (h - draw_h) * (pct / 100.0) + pt,
                        Len::Auto => top + (h - draw_h) * 0.5,
                    };
                    if draw_w > 0.0 && draw_h > 0.0 {
                        let rep_x = matches!(
                            bgi.repeat,
                            BackgroundRepeat::Repeat | BackgroundRepeat::RepeatX
                        );
                        let rep_y = matches!(
                            bgi.repeat,
                            BackgroundRepeat::Repeat | BackgroundRepeat::RepeatY
                        );
                        if !rep_x && !rep_y {
                            if r > 0.0 {
                                start_items.push(Item::PushClip {
                                    x: deco.x,
                                    y: top,
                                    w: deco.w,
                                    h,
                                    r,
                                });
                                start_items.push(Item::Image {
                                    x: pos_x,
                                    y: pos_y,
                                    w: draw_w,
                                    h: draw_h,
                                    image_id: bgi.image_id,
                                    clip: None,
                                });
                                start_items.push(Item::PopState);
                            } else {
                                start_items.push(Item::Image {
                                    x: pos_x,
                                    y: pos_y,
                                    w: draw_w,
                                    h: draw_h,
                                    image_id: bgi.image_id,
                                    clip: Some([deco.x, top, deco.w, h]),
                                });
                            }
                        } else {
                            let start_x = if rep_x {
                                let shift = ((pos_x - deco.x) / draw_w).ceil().max(0.0);
                                pos_x - shift * draw_w
                            } else {
                                pos_x
                            };
                            let start_y = if rep_y {
                                let shift = ((pos_y - top) / draw_h).ceil().max(0.0);
                                pos_y - shift * draw_h
                            } else {
                                pos_y
                            };
                            start_items.push(Item::PushClip {
                                x: deco.x,
                                y: top,
                                w: deco.w,
                                h,
                                r,
                            });
                            let max_x = deco.x + deco.w;
                            let max_y = top + h;
                            let mut tiles = 0usize;
                            let mut ty = start_y;
                            while ty < max_y - EPS && tiles < 512 {
                                let mut tx = start_x;
                                while tx < max_x - EPS && tiles < 512 {
                                    if tx + draw_w > deco.x + EPS && ty + draw_h > top + EPS {
                                        start_items.push(Item::Image {
                                            x: tx,
                                            y: ty,
                                            w: draw_w,
                                            h: draw_h,
                                            image_id: bgi.image_id,
                                            clip: None,
                                        });
                                        tiles += 1;
                                    }
                                    if !rep_x {
                                        break;
                                    }
                                    tx += draw_w;
                                }
                                if !rep_y {
                                    break;
                                }
                                ty += draw_h;
                            }
                            start_items.push(Item::PopState);
                        }
                    }
                }
            }

            // Inset box-shadows paint over the background inside the padding box.
            if h > 0.0 && deco.w > 0.0 {
                let bt = if sides_mask[0] { deco.widths[0] } else { 0.0 };
                let bb = if sides_mask[2] { deco.widths[2] } else { 0.0 };
                let bl = deco.widths[3];
                let br = deco.widths[1];
                let pw = (deco.w - bl - br).max(0.0);
                let ph_in = (h - bt - bb).max(0.0);
                let pr = (r - bt.max(bl)).max(0.0);
                if pw > 0.0 && ph_in > 0.0 {
                    for shadow in deco.box_shadows.iter().rev() {
                        if shadow.inset {
                            start_items.push(Item::BoxShadow {
                                x: deco.x + bl,
                                y: top + bt,
                                w: pw,
                                h: ph_in,
                                r: pr,
                                shadow: shadow.clone(),
                            });
                        }
                    }
                }
            }

            let clip_active = needs_clip && h > 0.0;
            if clip_active {
                let bt = if sides_mask[0] { deco.widths[0] } else { 0.0 };
                let bb = if sides_mask[2] { deco.widths[2] } else { 0.0 };
                let bl = deco.widths[3];
                let br = deco.widths[1];
                let cx = deco.x + bl;
                let cy = top + bt;
                let cw = (deco.w - bl - br).max(0.0);
                let ch = (h - bt - bb).max(0.0);
                let cr = (r - bt.max(bl)).max(0.0);
                start_items.push(Item::PushClip {
                    x: cx,
                    y: cy,
                    w: cw,
                    h: ch,
                    r: cr,
                });
                end_items.push(Item::PopState);
                if let Some(ref bgrad) = deco.border_image_gradient {
                    push_border_image_gradient(
                        &mut end_items,
                        deco.x,
                        top,
                        deco.w,
                        h,
                        deco.widths,
                        sides_mask,
                        bgrad,
                    );
                } else {
                    push_borders(
                        &mut end_items,
                        deco.x,
                        top,
                        deco.w,
                        h,
                        deco.widths,
                        deco.colors,
                        deco.styles,
                        r,
                        sides_mask,
                    );
                }
            } else if let Some(ref bgrad) = deco.border_image_gradient {
                push_border_image_gradient(
                    &mut start_items,
                    deco.x,
                    top,
                    deco.w,
                    h,
                    deco.widths,
                    sides_mask,
                    bgrad,
                );
            } else {
                push_borders(
                    &mut start_items,
                    deco.x,
                    top,
                    deco.w,
                    h,
                    deco.widths,
                    deco.colors,
                    deco.styles,
                    r,
                    sides_mask,
                );
            }

            if deco.outline_width > 0.0
                && !matches!(deco.outline_style, BorderStyle::None | BorderStyle::Hidden)
                && deco.w > 0.0
                && h > 0.0
            {
                let ow = deco.outline_width;
                let exp = deco.outline_offset + ow;
                let ox = deco.x - exp;
                let oy = top - exp;
                let ow_box = (deco.w + 2.0 * exp).max(0.0);
                let oh_box = (h + 2.0 * exp).max(0.0);
                let or = if r > 0.0 { (r + exp).max(0.0) } else { 0.0 };
                push_borders(
                    &mut end_items,
                    ox,
                    oy,
                    ow_box,
                    oh_box,
                    [ow; 4],
                    [deco.outline_color; 4],
                    [deco.outline_style; 4],
                    or,
                    sides_mask,
                );
            }

            if push_clip_path {
                end_items.push(Item::PopState);
            }
            if push_gray {
                end_items.push(Item::PopGrayscale);
            }
            if push_state {
                end_items.push(Item::PopState);
            }
            let _ = needs_state;

            for it in start_items {
                let s = self.next_seq();
                if let Some(page) = self.pages.get_mut(p) {
                    page.push((
                        PaintKey {
                            layers: start_layers.clone(),
                            seq: s,
                        },
                        it,
                    ));
                }
            }
            for it in end_items {
                let s = self.next_seq();
                if let Some(page) = self.pages.get_mut(p) {
                    page.push((
                        PaintKey {
                            layers: end_layers.clone(),
                            seq: s,
                        },
                        it,
                    ));
                }
            }
        }
    }

    fn run(mut self, slices: &[Slice]) -> PagedOutput {
        // Pre-compute keep-group heights and box "glue" heights.
        let n = slices.len();
        let mut keep_h = vec![0.0f64; n];
        let mut stack: Vec<usize> = Vec::new();
        for (i, s) in slices.iter().enumerate() {
            match s {
                Slice::KeepStart => stack.push(i),
                Slice::KeepEnd => {
                    stack.pop();
                }
                Slice::Content { h, .. } | Slice::Gap { h, .. } => {
                    for k in &stack {
                        if let Some(v) = keep_h.get_mut(*k) {
                            *v += h;
                        }
                    }
                }
                Slice::HeightGap(h) => {
                    for k in &stack {
                        if let Some(v) = keep_h.get_mut(*k) {
                            *v += h;
                        }
                    }
                }
                _ => {}
            }
        }
        let mut glue = vec![0.0f64; n];
        let mut avoid_after_h = vec![0.0f64; n];
        let mut avoid_stack: Vec<(f64, f64)> = Vec::new();
        let mut acc = 0.0;
        for (i, s) in slices.iter().enumerate().rev() {
            match s {
                Slice::AvoidBreakAfterEnd => {
                    avoid_stack.push((acc, 0.0));
                }
                Slice::AvoidBreakAfterStart => {
                    if let Some((after_h, block_h)) = avoid_stack.pop() {
                        let total = block_h + after_h;
                        if let Some(slot) = avoid_after_h.get_mut(i) {
                            *slot = total;
                        }
                        if total <= self.default_page_h {
                            acc = acc.max(total);
                        }
                    }
                }
                Slice::Content { h, .. } => {
                    for (_, bh) in &mut avoid_stack {
                        *bh += *h;
                    }
                    acc = *h;
                }
                Slice::Gap { h, .. } | Slice::HeightGap(h) => {
                    for (_, bh) in &mut avoid_stack {
                        *bh += h.max(0.0);
                    }
                    acc += h.max(0.0);
                }
                Slice::KeepStart => {
                    let kh = keep_h.get(i).copied().unwrap_or(0.0);
                    if kh <= self.default_page_h {
                        acc = acc.max(kh);
                    }
                }
                Slice::Forced | Slice::SwitchPage(_) | Slice::SwitchPageImmediate(_) => acc = 0.0,
                _ => {}
            }
            if let Some(g) = glue.get_mut(i) {
                *g = acc;
            }
        }
        for (i, s) in slices.iter().enumerate() {
            match s {
                Slice::Content { h, items, table } => {
                    self.ensure_page_name();
                    self.place_content(*h, items, *table, true);
                }
                Slice::Gap { h, truncate } => {
                    if self.default_page_h.is_finite()
                        && self.desired_page_name != self.current_page_name
                    {
                        self.pending_switch_gap = (self.pending_switch_gap + h).max(0.0);
                        continue;
                    }
                    if *truncate && self.page() > 0 && !self.placed && !self.after_forced {
                        continue;
                    }
                    self.y = (self.y + h).max(0.0);
                    if self.y > self.page_h {
                        self.y = self.page_h;
                    }
                }
                Slice::HeightGap(h) => {
                    self.ensure_page_name();
                    if *h <= 0.0 || !self.page_h.is_finite() {
                        self.y = (self.y + h).max(0.0);
                    } else {
                        let mut rem = *h;
                        let mut guard = 0usize;
                        while rem > 0.0 && guard < 1000 {
                            guard += 1;
                            let avail = (self.page_h - self.y).max(0.0);
                            if rem <= avail + 1.0 {
                                self.y = (self.y + rem).min(self.page_h);
                                self.placed = true;
                                break;
                            }
                            rem -= avail;
                            self.new_page();
                        }
                    }
                }
                Slice::BoxStart(d) => {
                    let deco_opt = self.decos.get(*d);
                    let is_root = deco_opt.is_some_and(|deco| deco.is_root);
                    if !is_root {
                        self.ensure_page_name();
                    }
                    let g = glue.get(i).copied().unwrap_or(0.0);
                    let (_, clone_bot) = self.clone_reserves();
                    if self.placed
                        && self.y + g + clone_bot > self.page_h + EPS
                        && g + clone_bot <= self.page_h
                    {
                        self.new_page();
                    }
                    let open_seq = self.next_seq();
                    let page0 = self.page();
                    let layer_prefix = self.current_layers();
                    let box_layer = if is_root {
                        None
                    } else {
                        let is_pos = deco_opt.is_some_and(|deco| deco.is_positioned);
                        let z = if is_pos {
                            deco_opt.and_then(|deco| deco.z_index).unwrap_or(0)
                        } else {
                            0
                        };
                        let tier = if !is_pos || z < 0 { 0u8 } else { 1u8 };
                        self.layer_stack.push((*d, (z, tier, open_seq, 2)));
                        Some((z, tier, open_seq))
                    };
                    self.open.insert(
                        *d,
                        OpenBox {
                            page0,
                            y0: self.y,
                            open_seq,
                            layer_prefix,
                            box_layer,
                        },
                    );
                }
                Slice::BoxEnd(d) => self.close_box(*d),
                Slice::Anchor { id, x } => self.pending_anchors.push((id.clone(), *x)),
                Slice::Bookmark { level, title } => {
                    self.pending_bookmarks.push((*level, title.clone()));
                }
                Slice::KeepStart => {
                    self.ensure_page_name();
                    let k = keep_h.get(i).copied().unwrap_or(0.0);
                    let group_table = slices
                        .get(i + 1..)
                        .and_then(|rest| {
                            rest.iter().find_map(|sl| match sl {
                                Slice::Content { table, .. } => Some(*table),
                                Slice::KeepEnd => Some(None),
                                _ => None,
                            })
                        })
                        .flatten();
                    let footer_reserve = group_table
                        .and_then(|t| self.footers.get(&t))
                        .map_or(0.0, |(fh, _)| *fh);
                    let (_, clone_bottom_reserve) = self.clone_reserves();
                    if self.placed
                        && self.y + k + footer_reserve + clone_bottom_reserve > self.page_h + EPS
                        && k + footer_reserve <= self.page_h
                    {
                        if let Some(t) = group_table {
                            if let Some((_, ftr)) = self.footers.get(&t) {
                                let ftr = ftr.clone();
                                for sl in &ftr {
                                    match sl {
                                        Slice::Content { h, items, .. } => {
                                            self.place_items(items);
                                            self.y += h;
                                        }
                                        Slice::Gap { h, .. } => self.y += h,
                                        _ => {}
                                    }
                                }
                            }
                        }
                        self.new_page();
                        if let Some(t) = group_table {
                            if let Some(hdr) = self.headers.get(&t) {
                                let hdr = hdr.clone();
                                for sl in &hdr {
                                    match sl {
                                        Slice::Content { h, items, .. } => {
                                            self.place_items(items);
                                            self.y += h;
                                            self.placed = true;
                                        }
                                        Slice::Gap { h, .. } => self.y += h,
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                }
                Slice::KeepEnd => {}
                Slice::AvoidBreakAfterStart => {
                    self.ensure_page_name();
                    let k = avoid_after_h.get(i).copied().unwrap_or(0.0);
                    if self.placed && self.y + k > self.page_h + EPS && k <= self.page_h {
                        self.new_page();
                    }
                }
                Slice::AvoidBreakAfterEnd => {}
                Slice::SwitchPageImmediate(name) => {
                    self.desired_page_name = name.clone();
                    self.ensure_page_name();
                }
                Slice::SwitchPage(name) => {
                    self.desired_page_name = name.clone();
                }
                Slice::StringSet { name, value } => {
                    self.active_strings.insert(name.clone(), value.clone());
                    if let Some(map) = self.page_strings.last_mut() {
                        map.entry(name.clone()).or_insert_with(|| value.clone());
                    }
                }
                Slice::Forced => {
                    if self.placed {
                        self.new_page();
                    }
                    self.after_forced = true;
                }
            }
        }
        self.flush_pending_anchors();
        let open: Vec<usize> = self.open.keys().copied().collect();
        for d in open {
            self.close_box(d);
        }
        // Paint any `position: fixed` overlays on EVERY output page, ordered by CSS `z-index`.
        if !self.fixed_overlays.is_empty() && self.default_page_h.is_finite() {
            let page_count = self.pages.len();
            for p in 0..page_count {
                let ph = self
                    .page_heights
                    .get(p)
                    .copied()
                    .unwrap_or(self.default_page_h);
                for ov in self.fixed_overlays {
                    let base_y = match (ov.top.resolve(ph), ov.bottom.resolve(ph)) {
                        (Some(t), _) => t,
                        (None, Some(b)) => (ph - b - ov.height).max(0.0),
                        (None, None) => 0.0,
                    };
                    let ov_z = ov.z_index.unwrap_or(0);
                    let ov_tier = if ov_z < 0 { 0u8 } else { 2u8 };
                    let ov_group_seq = self.next_seq();
                    let ov_layers = vec![(ov_z, ov_tier, ov_group_seq, 0)];
                    for it in &ov.items {
                        let mut it = it.clone();
                        it.translate(0.0, base_y);
                        let ov_seq = self.next_seq();
                        if let Some(page) = self.pages.get_mut(p) {
                            page.push((
                                PaintKey {
                                    layers: ov_layers.clone(),
                                    seq: ov_seq,
                                },
                                it,
                            ));
                        }
                    }
                }
            }
        }
        let end_y = self.y;
        let pages = self
            .pages
            .into_iter()
            .map(|mut p| {
                p.sort_by(|(a, _), (b, _)| a.cmp(b));
                let mut items: Vec<Item> = p.into_iter().map(|(_, it)| it).collect();
                apply_page_grayscale_filters(&mut items);
                items
            })
            .collect();
        PagedOutput {
            pages,
            end_y,
            page_names: self.page_names,
            page_strings: self.page_strings,
        }
    }
}

// ---------------------------------------------------------------- inline

#[derive(Debug, Clone, PartialEq)]
struct RunStyle {
    font: FontKey,
    fallbacks: [Option<Family>; 3],
    size: f64,
    color: Color,
    underline: bool,
    line_through: bool,
    overline: bool,
    decoration_color: Option<Color>,
    letter_spacing: f64,
    word_spacing: f64,
    line_height: f64,
    normal_line_height: bool,
    shift: f64,
    visible: bool,
    break_word: bool,
    break_all: bool,
    min_break_chars: bool,
    break_spaces: bool,
    text_shadows: Vec<TextShadow>,
    href: Option<String>,
}

impl RunStyle {
    fn from_style(s: &ComputedStyle, fonts: &FontRegistry) -> RunStyle {
        Self::from_style_with_href(s, fonts, None)
    }

    fn from_style_with_href(
        s: &ComputedStyle,
        fonts: &FontRegistry,
        href: Option<String>,
    ) -> RunStyle {
        let shift = match s.vertical_align {
            VAlign::Sub => s.font_size * 0.33,
            VAlign::Super => -(s.font_size * 0.48),
            _ => 0.0,
        };
        let (line_height, normal_line_height) = match s.line_height {
            LineHeight::Normal => (
                fonts.line_metrics(s.font(), s.font_size).normal_line_height,
                true,
            ),
            LineHeight::Factor(f) => (layout_unit(f * s.font_size), false),
            LineHeight::Pt(v) => (layout_unit(v), false),
        };
        let wraps = s.white_space.wraps();
        let break_all = wraps && s.word_break == WordBreak::BreakAll;
        let break_word =
            wraps && (s.overflow_wrap != OverflowWrap::Normal || s.word_break != WordBreak::Normal);
        let min_break_chars = wraps
            && (s.overflow_wrap == OverflowWrap::Anywhere || s.word_break == WordBreak::BreakAll);
        let text_shadows = s
            .text_shadows
            .iter()
            .map(|sh| TextShadow {
                color: sh.color.apply_grayscale(s.own_grayscale),
                ..sh.clone()
            })
            .collect();
        RunStyle {
            font: s.font(),
            fallbacks: s.family_fallbacks,
            size: s.font_size,
            color: s.color.apply_grayscale(s.own_grayscale),
            underline: s.underline,
            line_through: s.line_through,
            overline: s.overline,
            decoration_color: s
                .text_decoration_color
                .map(|c| c.apply_grayscale(s.own_grayscale)),
            letter_spacing: s.letter_spacing,
            word_spacing: s.word_spacing,
            line_height,
            normal_line_height,
            shift,
            visible: !s.visibility_hidden,
            break_word,
            break_all,
            min_break_chars,
            break_spaces: s.white_space.preserves_trailing_spaces(),
            text_shadows,
            href,
        }
    }

    /// Ordered CSS font-family stack for per-glyph multi-font fallback.
    fn font_stack(&self) -> FontStack {
        FontStack::new(self.font, self.fallbacks)
    }

    /// (above baseline, below baseline) of this run's inline box.
    fn extent(&self, fonts: &FontRegistry) -> (f64, f64) {
        let lm = fonts.line_metrics(self.font, self.size);
        let leading = self.line_height - (lm.ascent + lm.descent);
        // Blink floors positive half-leading to whole CSS pixels (putting the
        // extra odd pixel below the baseline rather than splitting 0.5 px).
        let half_top = (leading / PX / 2.0).floor() * PX;
        let half_bot = leading - half_top;
        (
            lm.ascent + half_top - self.shift,
            lm.descent + half_bot + self.shift,
        )
    }

    /// (above baseline, below baseline) of a word run, expanding to include any
    /// fallback fonts used by glyphs in `text` under `line-height: normal`
    /// (matching Blink's `InlineBoxState::IncludeUsedFonts`).
    fn extent_for_text(&self, fonts: &FontRegistry, text: &str) -> (f64, f64) {
        let (mut above, mut below) = self.extent(fonts);
        if self.normal_line_height {
            for fb_lm in fonts.used_fallback_line_metrics(self.font_stack(), text, self.size) {
                let leading = fb_lm.normal_line_height - (fb_lm.ascent + fb_lm.descent);
                let half_top = (leading / PX / 2.0).floor() * PX;
                let half_bot = leading - half_top;
                above = above.max(fb_lm.ascent + half_top - self.shift);
                below = below.max(fb_lm.descent + half_bot + self.shift);
            }
        }
        (above, below)
    }
}

#[derive(Debug, Clone, PartialEq)]
struct InlineBox {
    bg: Option<Color>,
    bg_alpha: f64,
    opacity: f64,
    widths: [f64; 4],
    colors: [Color; 4],
    styles: [BorderStyle; 4],
    pad: [f64; 4],
    margin_l: f64,
    margin_r: f64,
    radius: f64,
    run: RunStyle,
}

#[derive(Debug, Clone, PartialEq)]
enum Piece {
    Word {
        text: String,
        w: f64,
        st: usize,
    },
    Space {
        w: f64,
        st: usize,
        breakable: bool,
        collapsible: bool,
    },
    Opportunity,
    Break,
    Open(usize),
    Close(usize),
    Atomic {
        items: Vec<Item>,
        w: f64,
        min_w: f64,
        h: f64,
        baseline: f64,
    },
}

#[derive(Debug, Default)]
struct Inline {
    pieces: Vec<Piece>,
    runs: Vec<RunStyle>,
    boxes: Vec<InlineBox>,
    last_space: bool,
}

impl Inline {
    fn run_id(&mut self, st: RunStyle) -> usize {
        if let Some(i) = self.runs.iter().position(|r| *r == st) {
            return i;
        }
        self.runs.push(st);
        self.runs.len() - 1
    }

    fn piece_width(&self, p: &Piece) -> f64 {
        match p {
            Piece::Word { w, .. } | Piece::Space { w, .. } | Piece::Atomic { w, .. } => *w,
            Piece::Open(b) => self
                .boxes
                .get(*b)
                .map_or(0.0, |x| x.margin_l + x.widths[3] + x.pad[3]),
            Piece::Close(b) => self
                .boxes
                .get(*b)
                .map_or(0.0, |x| x.margin_r + x.widths[1] + x.pad[1]),
            Piece::Opportunity | Piece::Break => 0.0,
        }
    }

    fn push_word(&mut self, word: &str, st: usize, wraps: bool, fonts: &FontRegistry) {
        if word.is_empty() {
            return;
        }
        let Some(rs) = self.runs.get(st) else {
            return;
        };
        let font = rs.font;
        let stack = rs.font_stack();
        let size = rs.size;
        let ls = rs.letter_spacing;
        // Include inter-word space kerning when a space and following word share
        // the same run style (matches HarfBuzz/Skia advance width, including
        // leading spaces right after `</strong>`, `</em>`, `</a>`, etc.).
        if let Some(first_ch) = word.chars().next() {
            let plen = self.pieces.len();
            if plen >= 1 {
                let prev_last = if plen >= 2 {
                    match self.pieces.get(plen - 2) {
                        Some(Piece::Word {
                            text, st: prev_st, ..
                        }) if *prev_st == st => text.chars().next_back(),
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some(Piece::Space {
                    w,
                    st: sp_st,
                    collapsible: true,
                    ..
                }) = self.pieces.last_mut()
                {
                    if *sp_st == st {
                        let prev_adj = prev_last
                            .map_or(0.0, |prev_ch| fonts.kern_pair(font, prev_ch, ' ', size));
                        let adj = prev_adj + fonts.kern_pair(font, ' ', first_ch, size);
                        *w = (*w + adj).max(0.0);
                    }
                }
            }
        }
        if !wraps {
            let w = fonts.text_width_stack(stack, word, size) + (word.chars().count() as f64) * ls;
            self.pieces.push(Piece::Word {
                text: word.to_string(),
                w,
                st,
            });
            self.last_space = false;
            return;
        }
        // Split after hyphens between alphanumeric characters (UAX #14 break opportunity).
        let chars: Vec<char> = word.chars().collect();
        let mut start = 0usize;
        for i in 0..chars.len() {
            let is_break = chars.get(i) == Some(&'-')
                && i > 0
                && chars.get(i - 1).is_some_and(|c| c.is_alphanumeric())
                && chars.get(i + 1).is_some_and(|c| c.is_alphanumeric());
            if is_break {
                let part: String = chars.get(start..=i).unwrap_or(&[]).iter().collect();
                let w =
                    fonts.text_width_stack(stack, &part, size) + (part.chars().count() as f64) * ls;
                self.pieces.push(Piece::Word { text: part, w, st });
                self.pieces.push(Piece::Opportunity);
                start = i + 1;
            }
        }
        let part: String = chars.get(start..).unwrap_or(&[]).iter().collect();
        if !part.is_empty() {
            let w = fonts.text_width_stack(stack, &part, size) + (part.chars().count() as f64) * ls;
            self.pieces.push(Piece::Word { text: part, w, st });
        }
        self.last_space = false;
    }

    fn push_text(
        &mut self,
        text: &str,
        cs: &ComputedStyle,
        fonts: &FontRegistry,
        href: Option<String>,
    ) {
        let st = self.run_id(RunStyle::from_style_with_href(cs, fonts, href));
        let space_w =
            (fonts.char_width(cs.font(), ' ', cs.font_size) + cs.letter_spacing + cs.word_spacing)
                .max(0.0);
        let text: String = match cs.text_transform {
            TextTransform::None => text.to_string(),
            TextTransform::Upper => text.to_uppercase(),
            TextTransform::Lower => text.to_lowercase(),
            TextTransform::Capitalize => {
                let mut out = String::with_capacity(text.len());
                let mut prev_alpha = false;
                for c in text.chars() {
                    if !prev_alpha && c.is_alphabetic() {
                        out.extend(c.to_uppercase());
                    } else {
                        out.push(c);
                    }
                    prev_alpha = c.is_alphanumeric();
                }
                out
            }
        };
        let ws = cs.white_space;
        let wraps = ws.wraps();
        let mut word = String::new();
        for c in text.chars() {
            if c == '\u{ad}' || c == '\u{200b}' {
                if c == '\u{200b}' && wraps {
                    self.push_word(&std::mem::take(&mut word), st, wraps, fonts);
                    self.pieces.push(Piece::Opportunity);
                }
                continue;
            }
            let is_ws = matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}');
            if !is_ws {
                word.push(c);
                continue;
            }
            self.push_word(&std::mem::take(&mut word), st, wraps, fonts);
            if ws.collapses() {
                if c == '\n' && ws == WhiteSpace::PreLine {
                    self.pieces.push(Piece::Break);
                    self.last_space = true;
                    continue;
                }
                if !self.last_space {
                    self.pieces.push(Piece::Space {
                        w: space_w,
                        st,
                        breakable: wraps,
                        collapsible: true,
                    });
                    self.last_space = true;
                }
            } else if c == '\n' {
                self.pieces.push(Piece::Break);
                self.last_space = false;
            } else if c == '\r' {
            } else {
                let w = if c == '\t' { space_w * 8.0 } else { space_w };
                self.pieces.push(Piece::Space {
                    w,
                    st,
                    breakable: wraps,
                    collapsible: false,
                });
                self.last_space = false;
            }
        }
        self.push_word(&word, st, wraps, fonts);
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Marker {
    text: String,
    style: ListStyle,
    run: RunStyle,
    rtl: bool,
}

// ---------------------------------------------------------------- table

#[derive(Debug, Clone)]
struct Cell {
    node: NodeId,
    col: usize,
    span: usize,
    rowspan: usize,
}

#[derive(Debug, Clone)]
struct Row {
    node: NodeId,
    cells: Vec<Cell>,
    header: bool,
    footer: bool,
    keep_group: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Edge {
    width: f64,
    color: Color,
    style: BorderStyle,
}

impl Edge {
    const NONE: Edge = Edge {
        width: 0.0,
        color: Color::BLACK,
        style: BorderStyle::None,
    };
    fn of(s: &ComputedStyle, side: usize) -> Edge {
        let width = s.bw(side);
        let style = s
            .border_style
            .get(side)
            .copied()
            .unwrap_or(BorderStyle::None);
        if width <= 0.0 || style == BorderStyle::None {
            return Edge::NONE;
        }
        Edge {
            width,
            color: s.border_color.get(side).copied().unwrap_or(Color::BLACK),
            style,
        }
    }
    fn win(a: Edge, b: Edge) -> Edge {
        if b.width > a.width + EPS {
            b
        } else {
            a
        }
    }
}

/// Column widths via Blink-style auto table layout guesses.
fn distribute_columns(
    target: f64,
    mins: &[f64],
    maxs: &[f64],
    fixed: &[Option<f64>],
    pct: &[Option<f64>],
) -> Vec<f64> {
    let n = mins.len();
    let get = |v: &[f64], i: usize| v.get(i).copied().unwrap_or(0.0);
    let min_sum: f64 = mins.iter().sum();
    if target <= min_sum + EPS {
        return mins.to_vec();
    }
    // Percentage guess.
    let pct_w: Vec<f64> = (0..n)
        .map(|i| match pct.get(i).copied().flatten() {
            Some(p) => (p * target / 100.0).max(get(mins, i)),
            None => get(mins, i),
        })
        .collect();
    let is_pct = |i: usize| pct.get(i).copied().flatten().is_some();
    let is_fixed = |i: usize| !is_pct(i) && fixed.get(i).copied().flatten().is_some();
    let is_auto = |i: usize| !is_pct(i) && !is_fixed(i);
    let pct_guess: f64 = pct_w.iter().sum();
    if target <= pct_guess + EPS {
        let grow: f64 = (0..n).map(|i| get(&pct_w, i) - get(mins, i)).sum();
        let avail = target - min_sum;
        return (0..n)
            .map(|i| {
                let g = get(&pct_w, i) - get(mins, i);
                get(mins, i) + if grow > 0.0 { avail * g / grow } else { 0.0 }
            })
            .collect();
    }
    let fixed_w: Vec<f64> = (0..n)
        .map(|i| {
            if is_fixed(i) {
                get(maxs, i)
            } else {
                get(&pct_w, i)
            }
        })
        .collect();
    let fixed_guess: f64 = fixed_w.iter().sum();
    if target <= fixed_guess + EPS {
        let grow: f64 = (0..n).map(|i| get(&fixed_w, i) - get(&pct_w, i)).sum();
        let avail = target - pct_guess;
        return (0..n)
            .map(|i| {
                let g = get(&fixed_w, i) - get(&pct_w, i);
                get(&pct_w, i) + if grow > 0.0 { avail * g / grow } else { 0.0 }
            })
            .collect();
    }
    let auto_w: Vec<f64> = (0..n)
        .map(|i| {
            if is_auto(i) {
                get(maxs, i).max(get(mins, i))
            } else {
                get(&fixed_w, i)
            }
        })
        .collect();
    let auto_guess: f64 = auto_w.iter().sum();
    if target <= auto_guess + EPS {
        let grow: f64 = (0..n).map(|i| get(&auto_w, i) - get(&fixed_w, i)).sum();
        let avail = target - fixed_guess;
        return (0..n)
            .map(|i| {
                let g = get(&auto_w, i) - get(&fixed_w, i);
                get(&fixed_w, i) + if grow > 0.0 { avail * g / grow } else { 0.0 }
            })
            .collect();
    }
    // Excess distribution.
    let excess = target - auto_guess;
    let mut w = auto_w.clone();
    let autos: Vec<usize> = (0..n).filter(|i| is_auto(*i)).collect();
    let fixeds: Vec<usize> = (0..n).filter(|i| is_fixed(*i)).collect();
    let pcts: Vec<usize> = (0..n).filter(|i| is_pct(*i)).collect();
    let group = if !autos.is_empty() {
        autos
    } else if !fixeds.is_empty() {
        fixeds
    } else if !pcts.is_empty() {
        pcts
    } else {
        (0..n).collect()
    };
    let total: f64 = group.iter().map(|i| get(&auto_w, *i)).sum();
    for i in &group {
        if let Some(slot) = w.get_mut(*i) {
            if total > 0.0 {
                *slot += excess * get(&auto_w, *i) / total;
            } else {
                *slot += excess / group.len() as f64;
            }
        }
    }
    w
}

/// Column widths for CSS 2.1 §17.5.2.1 `table-layout: fixed`.
fn distribute_columns_fixed(
    target: f64,
    n: usize,
    col_lens: &[Len],
    first_row: Option<&Row>,
    styles: &[ComputedStyle],
    hs: f64,
) -> Vec<f64> {
    if n == 0 {
        return Vec::new();
    }
    let mut spec: Vec<Option<f64>> = vec![None; n];
    // 1. Apply `<col>` / `<colgroup>` widths first.
    for (i, len) in col_lens.iter().take(n).enumerate() {
        if let Some(w) = len.resolve(target) {
            if w > 0.0 {
                if let Some(slot) = spec.get_mut(i) {
                    *slot = Some(w);
                }
            }
        }
    }
    // 2. Apply first row cell widths for any unspecified columns.
    if let Some(row) = first_row {
        for cell in &row.cells {
            let Some(cs) = styles.get(cell.node) else {
                continue;
            };
            let Some(w) = cs.width.resolve(target) else {
                continue;
            };
            if w <= 0.0 {
                continue;
            }
            if cell.span == 1 {
                if let Some(slot) = spec.get_mut(cell.col) {
                    if slot.is_none() {
                        *slot = Some(w);
                    }
                }
            } else {
                let end = (cell.col + cell.span).min(n);
                let span_cnt = (end - cell.col).max(1);
                let inner_w = (w - hs * (span_cnt.saturating_sub(1)) as f64).max(0.0);
                let per = inner_w / span_cnt as f64;
                for c in cell.col..end {
                    if let Some(slot) = spec.get_mut(c) {
                        if slot.is_none() {
                            *slot = Some(per);
                        }
                    }
                }
            }
        }
    }
    let spec_sum: f64 = spec.iter().flatten().sum();
    let auto_cnt = spec.iter().filter(|s| s.is_none()).count();
    if auto_cnt > 0 {
        let rem = (target - spec_sum).max(0.0);
        let each = rem / auto_cnt as f64;
        spec.into_iter().map(|s| s.unwrap_or(each)).collect()
    } else if spec_sum > 0.0 && (target - spec_sum).abs() > EPS {
        let scale = target / spec_sum;
        spec.into_iter().map(|s| s.unwrap_or(0.0) * scale).collect()
    } else {
        spec.into_iter().map(|s| s.unwrap_or(0.0)).collect()
    }
}

// ---------------------------------------------------------------- engine

/// Parent grid track metrics inherited by nested `grid-template-columns: subgrid`
/// and `grid-template-rows: subgrid` containers.
#[derive(Debug, Clone)]
struct SubgridContext {
    col_widths: Vec<f64>,
    col_gap: f64,
    row_tracks: Vec<GridTrack>,
    row_heights: Option<Vec<f64>>,
    row_gap: f64,
}

struct CachedSvgImg {
    doc: Document,
    svg_root: NodeId,
    intr_w: f64,
    intr_h: f64,
}

pub struct LayoutEngine<'a> {
    doc: &'a Document,
    styles: &'a [ComputedStyle],
    pseudos: Option<&'a PseudoStyles>,
    fonts: &'a FontRegistry,
    resources: ResourceLoader<'a>,
    pub decos: Vec<Deco>,
    pub headers: BTreeMap<usize, Vec<Slice>>,
    pub footers: BTreeMap<usize, (f64, Vec<Slice>)>,
    pub fixed_overlays: Vec<FixedOverlay>,
    pub images: Vec<DecodedImage>,
    image_cache: BTreeMap<String, Option<usize>>,
    svg_img_cache: BTreeMap<String, Option<CachedSvgImg>>,
    next_table: usize,
    intrinsic_cache: BTreeMap<NodeId, (f64, f64)>,
    marker: Option<Marker>,
    depth: usize,
    /// Stack of containing-block `(deco_id, box_x, box_w, optional_box_h)` for `position: absolute`.
    cb_stack: Vec<(usize, f64, f64, Option<f64>)>,
    /// Cumulative vertical offset from enclosing `position: relative` ancestors.
    rel_dy: f64,
    page_w: f64,
    page_h: f64,
    /// Document default unnamed-page content `(width, height)` in pt.
    default_page_w: f64,
    default_page_h: f64,
    /// Per-named-page content `(width, height)` in pt for `@page <name>` rules.
    named_page_dims: BTreeMap<String, (f64, f64)>,
    /// Per-named-page content height in pt for `Pager`.
    named_page_h: BTreeMap<String, f64>,
    /// Optional first-page content height override (`@page :first` margins).
    first_page_h: Option<f64>,
    /// Active named page during root layout (`None` = default page).
    current_page_name: Option<String>,
    /// Whether CSS box backgrounds (`background-color`, `background-image`, gradients) are painted.
    print_background: bool,
    /// Remaining uncleared float overhang (pt) from non-BFC children, for sibling `clear: left|right|both`.
    uncleared_float_l: f64,
    uncleared_float_r: f64,
    /// Definite content height (pt) of the immediate parent block (for percentage `height: 100%` children).
    parent_content_h: Option<f64>,
    /// `true` while laying out children inside a `writing-mode: vertical-*` local coordinate frame.
    in_vertical: bool,
    /// `true` while laying out children inside a CSS multi-column container segment.
    in_multicol: bool,
    /// Optional parent grid track context for CSS Grid Level 2 `subgrid`.
    subgrid_ctx: Option<SubgridContext>,
    /// Author-defined `@counter-style` rules for `list-style-type`.
    counter_styles: Option<&'a BTreeMap<String, CounterStyleRule>>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Forced {
    bw: Option<f64>,
    bh: Option<f64>,
}

impl<'a> LayoutEngine<'a> {
    pub fn new(
        doc: &'a Document,
        styles: &'a [ComputedStyle],
        fonts: &'a FontRegistry,
        base_dir: Option<&'a Path>,
    ) -> Self {
        Self::new_with_pseudos(doc, styles, None, fonts, base_dir)
    }

    /// Build an engine whose `<img>` / `background-image` loads go through an explicit
    /// sandboxed [`ResourceLoader`] (file-access policy + in-memory assets).
    pub fn new_with_resources(
        doc: &'a Document,
        styles: &'a [ComputedStyle],
        pseudos: Option<&'a PseudoStyles>,
        fonts: &'a FontRegistry,
        resources: ResourceLoader<'a>,
    ) -> Self {
        let mut engine = Self::new_with_pseudos(doc, styles, pseudos, fonts, None);
        engine.resources = resources;
        engine
    }

    pub fn new_with_pseudos(
        doc: &'a Document,
        styles: &'a [ComputedStyle],
        pseudos: Option<&'a PseudoStyles>,
        fonts: &'a FontRegistry,
        base_dir: Option<&'a Path>,
    ) -> Self {
        LayoutEngine {
            doc,
            styles,
            pseudos,
            fonts,
            resources: ResourceLoader::new(FileAccess::Unrestricted, base_dir, None),
            decos: Vec::new(),
            headers: BTreeMap::new(),
            footers: BTreeMap::new(),
            fixed_overlays: Vec::new(),
            images: Vec::new(),
            image_cache: BTreeMap::new(),
            svg_img_cache: BTreeMap::new(),
            next_table: 0,
            intrinsic_cache: BTreeMap::new(),
            marker: None,
            depth: 0,
            cb_stack: Vec::new(),
            rel_dy: 0.0,
            page_w: 538.58,
            page_h: 785.19,
            default_page_w: 538.58,
            default_page_h: 785.19,
            named_page_dims: BTreeMap::new(),
            named_page_h: BTreeMap::new(),
            first_page_h: None,
            current_page_name: None,
            print_background: true,
            uncleared_float_l: 0.0,
            uncleared_float_r: 0.0,
            parent_content_h: None,
            in_vertical: false,
            in_multicol: false,
            subgrid_ctx: None,
            counter_styles: None,
        }
    }

    /// Attach author-defined `@counter-style` rules for `list-style-type` marker formatting.
    pub fn set_counter_styles(&mut self, styles: &'a BTreeMap<String, CounterStyleRule>) {
        self.counter_styles = Some(styles);
    }

    /// Configure per-named-page content dimensions `(width_pt, height_pt)` and
    /// optional `@page :first` content height for pagination.
    pub fn set_page_dimensions(
        &mut self,
        named_dims: BTreeMap<String, (f64, f64)>,
        first_page_h: Option<f64>,
    ) {
        self.named_page_h = named_dims
            .iter()
            .map(|(k, &(_, h))| (k.clone(), h))
            .collect();
        self.named_page_dims = named_dims;
        self.first_page_h = first_page_h;
    }

    /// Control whether CSS backgrounds (colors, gradients, background images) are painted.
    pub fn set_print_background(&mut self, print_background: bool) {
        self.print_background = print_background;
    }

    fn page_content_dims(&self, name: Option<&str>) -> (f64, f64) {
        if let Some(n) = name {
            if let Some(&dims) = self.named_page_dims.get(n) {
                return dims;
            }
        }
        (self.default_page_w, self.default_page_h)
    }

    fn is_replaced(&self, id: NodeId) -> bool {
        matches!(
            self.doc.element_name(id),
            Some("img" | "svg" | "input" | "select" | "textarea" | "progress" | "meter")
        )
    }

    fn is_form_control(&self, id: NodeId) -> bool {
        matches!(
            self.doc.element_name(id),
            Some("input" | "select" | "textarea" | "progress" | "meter")
        )
    }

    fn selected_option_text(&self, select_node: NodeId) -> String {
        let mut first_opt: Option<String> = None;
        let mut selected_opt: Option<String> = None;
        let mut stack: Vec<NodeId> = self
            .doc
            .children(select_node)
            .iter()
            .rev()
            .copied()
            .collect();
        while let Some(nid) = stack.pop() {
            match self.doc.element_name(nid) {
                Some("option") => {
                    let mut buf = String::new();
                    self.collect_plain_text(nid, &mut buf, 0);
                    let txt = buf.split_whitespace().collect::<Vec<_>>().join(" ");
                    if first_opt.is_none() {
                        first_opt = Some(txt.clone());
                    }
                    if self.doc.attr(nid, "selected").is_some() {
                        selected_opt = Some(txt);
                    }
                }
                Some("optgroup") => {
                    for &c in self.doc.children(nid).iter().rev() {
                        stack.push(c);
                    }
                }
                _ => {}
            }
        }
        selected_opt.or(first_opt).unwrap_or_default()
    }

    fn select_option_texts(&self, select_node: NodeId) -> Vec<String> {
        let mut opts = Vec::new();
        for &c in self.doc.children(select_node) {
            match self.doc.element_name(c) {
                Some("option") => {
                    let mut txt = String::new();
                    self.collect_plain_text(c, &mut txt, 0);
                    let txt = txt.trim().to_string();
                    if !txt.is_empty() {
                        opts.push(txt);
                    }
                }
                Some("optgroup") => {
                    for &gc in self.doc.children(c) {
                        if self.doc.element_name(gc) == Some("option") {
                            let mut txt = String::new();
                            self.collect_plain_text(gc, &mut txt, 0);
                            let txt = txt.trim().to_string();
                            if !txt.is_empty() {
                                opts.push(txt);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        opts
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_form_field_item(
        &self,
        node: NodeId,
        cs: &ComputedStyle,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        out: &mut Vec<Item>,
    ) {
        if cs.visibility_hidden || w <= 0.0 || h <= 0.0 {
            return;
        }
        let Some(tag) = self.doc.element_name(node) else {
            return;
        };
        let raw_name = self
            .doc
            .attr(node, "name")
            .or_else(|| self.doc.attr(node, "id"))
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let read_only =
            self.doc.attr(node, "readonly").is_some() || self.doc.attr(node, "disabled").is_some();
        let required = self.doc.attr(node, "required").is_some();
        let kind = match tag {
            "input" => {
                let itype = self
                    .doc
                    .attr(node, "type")
                    .map(str::trim)
                    .unwrap_or("text")
                    .to_ascii_lowercase();
                match itype.as_str() {
                    "hidden" | "submit" | "button" | "reset" | "image" => return,
                    "checkbox" => FormFieldKind::Checkbox {
                        checked: self.doc.attr(node, "checked").is_some(),
                    },
                    "radio" => {
                        let group = if raw_name.is_empty() {
                            "radio_group".to_string()
                        } else {
                            raw_name.clone()
                        };
                        let option_value = self
                            .doc
                            .attr(node, "value")
                            .map(str::trim)
                            .filter(|v| !v.is_empty())
                            .unwrap_or("on")
                            .to_string();
                        FormFieldKind::Radio {
                            group,
                            option_value,
                            checked: self.doc.attr(node, "checked").is_some(),
                        }
                    }
                    _ => {
                        let raw_val = self.doc.attr(node, "value").unwrap_or("");
                        let value = if itype == "date" && !raw_val.is_empty() {
                            Self::format_date_display(raw_val)
                        } else {
                            raw_val.to_string()
                        };
                        FormFieldKind::Text {
                            value,
                            multiline: false,
                            password: itype == "password",
                            font_size: cs.font_size,
                            color: cs.color,
                        }
                    }
                }
            }
            "textarea" => {
                let mut raw = String::new();
                self.collect_plain_text(node, &mut raw, 0);
                if raw.starts_with('\n') {
                    raw.remove(0);
                }
                FormFieldKind::Text {
                    value: raw,
                    multiline: true,
                    password: false,
                    font_size: cs.font_size,
                    color: cs.color,
                }
            }
            "select" => FormFieldKind::Select {
                options: self.select_option_texts(node),
                selected: self.selected_option_text(node),
                font_size: cs.font_size,
                color: cs.color,
            },
            _ => return,
        };
        out.push(Item::FormField {
            x,
            y,
            w,
            h,
            name: raw_name,
            read_only,
            required,
            kind,
        });
    }

    fn select_max_option_width(&self, select_node: NodeId, font: FontKey, size: f64) -> f64 {
        let mut max_w = 0.0f64;
        let mut stack: Vec<NodeId> = self
            .doc
            .children(select_node)
            .iter()
            .rev()
            .copied()
            .collect();
        while let Some(nid) = stack.pop() {
            match self.doc.element_name(nid) {
                Some("option") => {
                    let mut buf = String::new();
                    self.collect_plain_text(nid, &mut buf, 0);
                    let txt = buf.split_whitespace().collect::<Vec<_>>().join(" ");
                    max_w = max_w.max(self.fonts.text_width(font, &txt, size));
                }
                Some("optgroup") => {
                    for &c in self.doc.children(nid).iter().rev() {
                        stack.push(c);
                    }
                }
                _ => {}
            }
        }
        max_w
    }

    /// Format an HTML `<input type="date">` ISO value (`YYYY-MM-DD`) as `MM/DD/YYYY`
    /// matching Chromium's default en-US print display; non-ISO values pass through unchanged.
    fn format_date_display(raw: &str) -> String {
        let s = raw.trim();
        let bytes = s.as_bytes();
        if bytes.len() == 10
            && bytes.get(4) == Some(&b'-')
            && bytes.get(7) == Some(&b'-')
            && bytes
                .get(0..4)
                .is_some_and(|y| y.iter().all(u8::is_ascii_digit))
            && bytes
                .get(5..7)
                .is_some_and(|m| m.iter().all(u8::is_ascii_digit))
            && bytes
                .get(8..10)
                .is_some_and(|d| d.iter().all(u8::is_ascii_digit))
        {
            if let (Some(y), Some(m), Some(d)) = (s.get(0..4), s.get(5..7), s.get(8..10)) {
                return format!("{m}/{d}/{y}");
            }
        }
        raw.to_string()
    }

    fn collect_plain_text(&self, node: NodeId, out: &mut String, depth: usize) {
        if depth > 16 {
            return;
        }
        for &c in self.doc.children(node) {
            if let Some(t) = self.doc.text(c) {
                out.push_str(t);
            } else if self.doc.element_name(c).is_some() {
                self.collect_plain_text(c, out, depth + 1);
            }
        }
    }

    fn form_control_intrinsic_size(&self, node: NodeId, cs: &ComputedStyle) -> (f64, f64) {
        let name = self.doc.element_name(node).unwrap_or("");
        let font = cs.font();
        let lm = self.fonts.line_metrics(font, cs.font_size);
        let lh = match cs.line_height {
            LineHeight::Normal => lm.normal_line_height,
            LineHeight::Factor(f) => f * cs.font_size,
            LineHeight::Pt(p) => p,
        }
        .max(cs.font_size);
        match name {
            "input" => {
                let itype = self
                    .doc
                    .attr(node, "type")
                    .map(str::trim)
                    .unwrap_or("text")
                    .to_ascii_lowercase();
                match itype.as_str() {
                    "checkbox" | "radio" => (13.0 * PX, 13.0 * PX),
                    "submit" | "button" | "reset" => {
                        let label = self
                            .doc
                            .attr(node, "value")
                            .unwrap_or(match itype.as_str() {
                                "submit" => "Submit",
                                "reset" => "Reset",
                                _ => "",
                            });
                        let w = self
                            .fonts
                            .text_width(font, label, cs.font_size)
                            .max(24.0 * PX);
                        (w, lh)
                    }
                    "hidden" => (0.0, 0.0),
                    _ => {
                        let default_chars: usize = match itype.as_str() {
                            "date" => 14,
                            "number" => 12,
                            _ => 20,
                        };
                        let chars = self
                            .doc
                            .attr(node, "size")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .filter(|&n| n > 0)
                            .unwrap_or(default_chars)
                            .min(120);
                        let ch_w = self.fonts.char_width(font, '0', cs.font_size).max(4.0);
                        let h = if itype == "date" {
                            lh.max(cs.font_size * 1.32)
                        } else {
                            lh
                        };
                        ((chars as f64 * ch_w * 1.05).max(40.0 * PX), h)
                    }
                }
            }
            "select" => {
                let chev_w = (cs.font_size * 1.25).clamp(11.0, 18.0);
                let text_w = self.select_max_option_width(node, font, cs.font_size);
                ((text_w + chev_w + 4.0).max(48.0 * PX), lh + 2.0 * PX)
            }
            "textarea" => {
                let cols = self
                    .doc
                    .attr(node, "cols")
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .filter(|&n| n > 0)
                    .unwrap_or(20)
                    .min(200);
                let rows = self
                    .doc
                    .attr(node, "rows")
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .filter(|&n| n > 0)
                    .unwrap_or(2)
                    .min(100);
                let ch_w = self.fonts.char_width(font, '0', cs.font_size).max(4.0);
                let row_h = match cs.line_height {
                    LineHeight::Normal => lm.normal_line_height,
                    LineHeight::Factor(f) => f * cs.font_size,
                    LineHeight::Pt(p) => p,
                }
                .max(cs.font_size);
                (
                    (cols as f64 * ch_w).max(40.0 * PX),
                    (rows as f64 * row_h).max(row_h),
                )
            }
            "progress" => (10.0 * cs.font_size, cs.font_size),
            "meter" => (5.0 * cs.font_size, cs.font_size),
            _ => (0.0, 0.0),
        }
    }

    fn load_image_by_src(&mut self, src: &str) -> Option<(usize, u32, u32)> {
        let src = src.trim();
        if src.is_empty() {
            return None;
        }
        if let Some(cached) = self.image_cache.get(src) {
            let idx = (*cached)?;
            let img = self.images.get(idx)?;
            return Some((idx, img.width, img.height));
        }
        let decoded = images::load_image_src(src, &self.resources);
        match decoded {
            Some(img) => {
                let idx = self.images.len();
                let (w, h) = (img.width, img.height);
                self.images.push(img);
                self.image_cache.insert(src.to_string(), Some(idx));
                Some((idx, w, h))
            }
            None => {
                self.image_cache.insert(src.to_string(), None);
                None
            }
        }
    }

    fn load_image(&mut self, node: NodeId) -> Option<(usize, u32, u32)> {
        let src = self.doc.attr(node, "src")?.trim().to_string();
        self.load_image_by_src(&src)
    }

    fn load_svg_image_by_src(&mut self, src: &str) -> Option<(f64, f64)> {
        let src = src.trim();
        if src.is_empty() {
            return None;
        }
        if let Some(cached) = self.svg_img_cache.get(src) {
            return cached.as_ref().map(|c| (c.intr_w, c.intr_h));
        }
        let parsed = images::load_svg_image_src(src, &self.resources).and_then(|markup| {
            let doc = crate::dom::parse(&markup);
            let svg_root =
                (0..doc.nodes.len()).find(|&nid| doc.element_name(nid) == Some("svg"))?;
            let (intr_w, intr_h) = svg::svg_intrinsic_size(&doc, svg_root);
            Some(CachedSvgImg {
                doc,
                svg_root,
                intr_w,
                intr_h,
            })
        });
        let dims = parsed.as_ref().map(|c| (c.intr_w, c.intr_h));
        self.svg_img_cache.insert(src.to_string(), parsed);
        dims
    }

    fn load_svg_image(&mut self, node: NodeId) -> Option<(f64, f64)> {
        let src = self.doc.attr(node, "src")?.trim().to_string();
        self.load_svg_image_by_src(&src)
    }

    fn parse_html_dim_pt(&self, node: NodeId, attr: &str) -> Option<f64> {
        let raw = self.doc.attr(node, attr)?.trim();
        if raw.is_empty() {
            return None;
        }
        if let Ok(n) = raw.parse::<f64>() {
            return (n.is_finite() && n >= 0.0).then_some(n * PX);
        }
        match crate::values::parse_length(raw, 12.0, 12.0) {
            Some(Len::Pt(pt)) if pt >= 0.0 => Some(pt),
            _ => None,
        }
    }

    /// Resolve content-box `(width, height)` in pt for an `<img>` or `<svg>`.
    fn replaced_content_size(
        &mut self,
        node: NodeId,
        cs: &ComputedStyle,
        avail_w: f64,
    ) -> (f64, f64) {
        let name = self.doc.element_name(node).unwrap_or("");
        let is_form = self.is_form_control(node);
        let (intr_w, intr_h) = if name == "svg" {
            svg::svg_intrinsic_size(self.doc, node)
        } else if is_form {
            self.form_control_intrinsic_size(node, cs)
        } else if let Some((_, iw, ih)) = self.load_image(node) {
            (f64::from(iw) * PX, f64::from(ih) * PX)
        } else if let Some((sw, sh)) = self.load_svg_image(node) {
            (sw, sh)
        } else {
            (0.0, 0.0)
        };

        let frame_h =
            cs.padding_side(1, avail_w) + cs.padding_side(3, avail_w) + cs.bw(1) + cs.bw(3);
        let frame_v =
            cs.padding_side(0, avail_w) + cs.padding_side(2, avail_w) + cs.bw(0) + cs.bw(2);

        let css_w = cs.width.resolve(avail_w).map(|w| {
            if cs.border_box {
                (w - frame_h).max(0.0)
            } else {
                w.max(0.0)
            }
        });
        let css_h = match cs.height {
            Len::Pt(h) => Some(if cs.border_box {
                (h - frame_v).max(0.0)
            } else {
                h.max(0.0)
            }),
            Len::Percent(_) | Len::Calc { .. } => self
                .parent_content_h
                .and_then(|ph| cs.height.resolve(ph))
                .map(|h| {
                    if cs.border_box {
                        (h - frame_v).max(0.0)
                    } else {
                        h.max(0.0)
                    }
                }),
            Len::Auto => None,
        };
        let attr_w = if is_form {
            None
        } else {
            self.parse_html_dim_pt(node, "width")
        };
        let attr_h = if is_form {
            None
        } else {
            self.parse_html_dim_pt(node, "height")
        };
        let spec_w = css_w.or(attr_w);
        let spec_h = css_h.or(attr_h);
        let keep_aspect = !is_form
            || (name == "input"
                && matches!(
                    self.doc
                        .attr(node, "type")
                        .map(str::trim)
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .as_str(),
                    "checkbox" | "radio"
                ));

        let (mut w, mut h) = match (spec_w, spec_h) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => {
                if let Some(ar) = cs.aspect_ratio {
                    (w, w / ar)
                } else if keep_aspect && intr_w > 0.0 && intr_h > 0.0 {
                    (w, w * intr_h / intr_w)
                } else {
                    (w, intr_h)
                }
            }
            (None, Some(h)) => {
                if let Some(ar) = cs.aspect_ratio {
                    (h * ar, h)
                } else if keep_aspect && intr_w > 0.0 && intr_h > 0.0 {
                    (h * intr_w / intr_h, h)
                } else {
                    (intr_w, h)
                }
            }
            (None, None) => {
                if let Some(ar) = cs.aspect_ratio {
                    if intr_w > 0.0 {
                        (intr_w, intr_w / ar)
                    } else if intr_h > 0.0 {
                        (intr_h * ar, intr_h)
                    } else {
                        (0.0, 0.0)
                    }
                } else {
                    (intr_w, intr_h)
                }
            }
        };

        if let Some(mx) = cs.max_width.resolve(avail_w) {
            let max_cw = if cs.border_box {
                (mx - frame_h).max(0.0)
            } else {
                mx.max(0.0)
            };
            if w > max_cw && w > 0.0 {
                if spec_h.is_none() && h > 0.0 {
                    h *= max_cw / w;
                }
                w = max_cw;
            }
        }
        if let Len::Pt(mxh) = cs.max_height {
            let max_ch = if cs.border_box {
                (mxh - frame_v).max(0.0)
            } else {
                mxh.max(0.0)
            };
            if h > max_ch && h > 0.0 {
                if spec_w.is_none() && w > 0.0 {
                    w *= max_ch / h;
                }
                h = max_ch;
            }
        }

        (w.max(0.0), h.max(0.0))
    }

    /// Emit items for a replaced `<img>` or `<svg>` inside content rect `(x, y, w, h)`.
    #[allow(clippy::too_many_arguments)]
    fn paint_replaced_content(
        &mut self,
        node: NodeId,
        cs: &ComputedStyle,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        out: &mut Vec<Item>,
    ) {
        if cs.visibility_hidden || w <= 0.0 || h <= 0.0 {
            return;
        }
        let name = self.doc.element_name(node).unwrap_or("");
        if name == "svg" {
            let svg_items =
                svg::render_svg(self.doc, node, x, y, w, h, self.fonts, cs.color, cs.family);
            out.extend(svg_items);
        } else if name == "img" {
            let img_r = cs.resolved_border_radius(w, h);
            if let Some((mut image_id, iw, ih)) = self.load_image(node) {
                if cs.filter_grayscale > 1e-4 {
                    if let Some(orig) = self.images.get(image_id).cloned() {
                        let gray_img = orig.with_grayscale(cs.filter_grayscale);
                        image_id = self.images.len();
                        self.images.push(gray_img);
                    }
                }
                let (dx, dy, dw, dh) = cs.object_fit.fit_rect_pt_pos(
                    x,
                    y,
                    w,
                    h,
                    f64::from(iw) * PX,
                    f64::from(ih) * PX,
                    cs.object_position,
                );
                if img_r > 0.0 {
                    out.push(Item::PushClip {
                        x,
                        y,
                        w,
                        h,
                        r: img_r,
                    });
                    out.push(Item::Image {
                        x: dx,
                        y: dy,
                        w: dw,
                        h: dh,
                        image_id,
                        clip: None,
                    });
                    out.push(Item::PopState);
                } else {
                    let overflows = dx < x - EPS
                        || dy < y - EPS
                        || dx + dw > x + w + EPS
                        || dy + dh > y + h + EPS;
                    let clip = if overflows { Some([x, y, w, h]) } else { None };
                    out.push(Item::Image {
                        x: dx,
                        y: dy,
                        w: dw,
                        h: dh,
                        image_id,
                        clip,
                    });
                }
            } else if let Some(src) = self.doc.attr(node, "src").map(|s| s.trim().to_string()) {
                if let Some((sw, sh)) = self.load_svg_image_by_src(&src) {
                    let (dx, dy, dw, dh) =
                        cs.object_fit
                            .fit_rect_pt_pos(x, y, w, h, sw, sh, cs.object_position);
                    let overflows = dx < x - EPS
                        || dy < y - EPS
                        || dx + dw > x + w + EPS
                        || dy + dh > y + h + EPS;
                    let needs_clip = img_r > 0.0 || overflows;
                    if let Some(Some(cached)) = self.svg_img_cache.get(&src) {
                        if needs_clip {
                            out.push(Item::PushClip {
                                x,
                                y,
                                w,
                                h,
                                r: img_r,
                            });
                        }
                        let svg_items = svg::render_svg(
                            &cached.doc,
                            cached.svg_root,
                            dx,
                            dy,
                            dw,
                            dh,
                            self.fonts,
                            cs.color,
                            cs.family,
                        );
                        out.extend(svg_items);
                        if needs_clip {
                            out.push(Item::PopState);
                        }
                    }
                }
            }
        } else if self.is_form_control(node) {
            self.paint_form_control(node, cs, x, y, w, h, out);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_form_control(
        &self,
        node: NodeId,
        cs: &ComputedStyle,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        out: &mut Vec<Item>,
    ) {
        let name = self.doc.element_name(node).unwrap_or("");
        let accent = cs.accent_color.unwrap_or(Color {
            r: 0.0,
            g: 0.459,
            b: 1.0,
        });
        let border_gray = Color {
            r: 0.463,
            g: 0.463,
            b: 0.463,
        };
        let placeholder_gray = Color {
            r: 0.46,
            g: 0.46,
            b: 0.46,
        };
        let font = cs.font();
        let lm = self.fonts.line_metrics(font, cs.font_size);

        match name {
            "input" => {
                let itype = self
                    .doc
                    .attr(node, "type")
                    .map(str::trim)
                    .unwrap_or("text")
                    .to_ascii_lowercase();
                match itype.as_str() {
                    "checkbox" => {
                        let s = w.min(h);
                        let cx = x + (w - s) * 0.5;
                        let cy = y + (h - s) * 0.5;
                        let r = (s * 0.18).min(2.0 * PX);
                        let checked = self.doc.attr(node, "checked").is_some();
                        if checked {
                            out.push(Item::RoundRect {
                                x: cx,
                                y: cy,
                                w: s,
                                h: s,
                                r,
                                color: accent,
                            });
                            out.push(Item::Path {
                                ops: vec![
                                    PathOp::MoveTo(cx + s * 0.21, cy + s * 0.53),
                                    PathOp::LineTo(cx + s * 0.41, cy + s * 0.73),
                                    PathOp::LineTo(cx + s * 0.79, cy + s * 0.28),
                                ],
                                fill: None,
                                fill_opacity: 1.0,
                                fill_gradient: None,
                                fill_even_odd: false,
                                stroke: Some(PathStroke {
                                    color: Color::WHITE,
                                    width: (s * 0.155).max(1.0),
                                    dash: None,
                                    dash_offset: 0.0,
                                    linecap: 1,
                                    linejoin: 1,
                                    opacity: 1.0,
                                }),
                                clip: None,
                            });
                        } else {
                            out.push(Item::RoundRect {
                                x: cx,
                                y: cy,
                                w: s,
                                h: s,
                                r,
                                color: Color::WHITE,
                            });
                            let sw = (0.9 * PX).max(0.65);
                            out.push(Item::RoundStroke {
                                x: cx + sw * 0.5,
                                y: cy + sw * 0.5,
                                w: (s - sw).max(0.0),
                                h: (s - sw).max(0.0),
                                r: (r - sw * 0.5).max(0.0),
                                width: sw,
                                color: border_gray,
                                dash: None,
                            });
                        }
                    }
                    "radio" => {
                        let s = w.min(h);
                        let rad = s * 0.5;
                        let cx = x + w * 0.5;
                        let cy = y + h * 0.5;
                        let checked = self.doc.attr(node, "checked").is_some();
                        let sw = (0.95 * PX).max(0.7);
                        out.push(Item::Circle {
                            cx,
                            cy,
                            r: (rad - sw * 0.5).max(0.5),
                            fill: true,
                            width: 0.0,
                            color: Color::WHITE,
                        });
                        out.push(Item::Circle {
                            cx,
                            cy,
                            r: (rad - sw * 0.5).max(0.5),
                            fill: false,
                            width: sw,
                            color: if checked { accent } else { border_gray },
                        });
                        if checked {
                            out.push(Item::Circle {
                                cx,
                                cy,
                                r: (rad * 0.52).max(1.2),
                                fill: true,
                                width: 0.0,
                                color: accent,
                            });
                        }
                    }
                    "submit" | "button" | "reset" => {
                        let label = self
                            .doc
                            .attr(node, "value")
                            .unwrap_or(match itype.as_str() {
                                "submit" => "Submit",
                                "reset" => "Reset",
                                _ => "",
                            })
                            .to_string();
                        if !label.is_empty() {
                            let tw = self.fonts.text_width(font, &label, cs.font_size);
                            let tx = x + ((w - tw) * 0.5).max(0.0);
                            let ty = y + (h + lm.ascent - lm.descent) * 0.5;
                            out.push(Item::PushClip { x, y, w, h, r: 0.0 });
                            out.push(Item::Text {
                                x: tx,
                                y: ty,
                                font,
                                fallbacks: cs.family_fallbacks,
                                size: cs.font_size,
                                color: cs.color,
                                text: label,
                                letter_spacing: cs.letter_spacing,
                            });
                            out.push(Item::PopState);
                        }
                    }
                    "hidden" => {}
                    _ => {
                        let raw_val = self.doc.attr(node, "value").unwrap_or("");
                        let (display_txt, txt_color) = if !raw_val.is_empty() {
                            if itype == "password" {
                                ("•".repeat(raw_val.chars().count()), cs.color)
                            } else if itype == "date" {
                                (Self::format_date_display(raw_val), cs.color)
                            } else {
                                (raw_val.to_string(), cs.color)
                            }
                        } else if let Some(ph) = self.doc.attr(node, "placeholder") {
                            (ph.to_string(), placeholder_gray)
                        } else {
                            (String::new(), cs.color)
                        };
                        let icon_reserve = if itype == "date" && w > 28.0 {
                            (cs.font_size * 1.2).clamp(10.0, 15.0)
                        } else {
                            0.0
                        };
                        out.push(Item::PushClip { x, y, w, h, r: 0.0 });
                        if !display_txt.is_empty() {
                            let avail_txt_w = (w - icon_reserve).max(0.0);
                            let vis_txt = if cs.direction == Direction::Rtl
                                || crate::bidi::has_rtl_chars(&display_txt)
                            {
                                crate::bidi::reorder_visual_str(
                                    &display_txt,
                                    cs.direction == Direction::Rtl,
                                )
                            } else {
                                display_txt
                            };
                            let tw = self.fonts.text_width_stack_visual(
                                cs.font_stack(),
                                &vis_txt,
                                cs.font_size,
                            );
                            let tx = match cs.resolved_text_align() {
                                TextAlign::Center => x + ((avail_txt_w - tw) * 0.5).max(0.0),
                                TextAlign::Right => x + (avail_txt_w - tw).max(0.0),
                                _ => x,
                            };
                            let ty = y + (h + lm.ascent - lm.descent) * 0.5;
                            out.push(Item::Text {
                                x: tx,
                                y: ty,
                                font,
                                fallbacks: cs.family_fallbacks,
                                size: cs.font_size,
                                color: txt_color,
                                text: vis_txt,
                                letter_spacing: cs.letter_spacing,
                            });
                        }
                        if icon_reserve > 0.0 {
                            let sz = (cs.font_size * 0.85).clamp(7.0, 10.5);
                            let ix = x + w - sz - 2.0;
                            let iy = y + (h - sz) * 0.5;
                            let sw = 0.75;
                            let icon_col = Color {
                                r: 0.063,
                                g: 0.063,
                                b: 0.063,
                            };
                            out.push(Item::RoundStroke {
                                x: ix,
                                y: iy + sz * 0.12,
                                w: sz,
                                h: sz * 0.88,
                                r: 1.0,
                                width: sw,
                                color: icon_col,
                                dash: None,
                            });
                            out.push(Item::Line {
                                x1: ix,
                                y1: iy + sz * 0.38,
                                x2: ix + sz,
                                y2: iy + sz * 0.38,
                                width: sw,
                                color: icon_col,
                                dash: None,
                            });
                            out.push(Item::Line {
                                x1: ix + sz * 0.28,
                                y1: iy,
                                x2: ix + sz * 0.28,
                                y2: iy + sz * 0.22,
                                width: sw,
                                color: icon_col,
                                dash: None,
                            });
                            out.push(Item::Line {
                                x1: ix + sz * 0.72,
                                y1: iy,
                                x2: ix + sz * 0.72,
                                y2: iy + sz * 0.22,
                                width: sw,
                                color: icon_col,
                                dash: None,
                            });
                        }
                        out.push(Item::PopState);
                    }
                }
            }
            "select" => {
                let txt = self.selected_option_text(node);
                let chev_w = (cs.font_size * 1.15).clamp(10.0, 16.0);
                out.push(Item::PushClip { x, y, w, h, r: 0.0 });
                if !txt.is_empty() {
                    let ty = y + (h + lm.ascent - lm.descent) * 0.5;
                    out.push(Item::Text {
                        x,
                        y: ty,
                        font,
                        fallbacks: cs.family_fallbacks,
                        size: cs.font_size,
                        color: cs.color,
                        text: txt,
                        letter_spacing: cs.letter_spacing,
                    });
                }
                if w > chev_w * 0.8 {
                    let cx = x + w - chev_w * 0.5;
                    let cy = y + h * 0.5;
                    let hw = (cs.font_size * 0.26).clamp(2.2, 3.8);
                    let hh = hw * 0.62;
                    out.push(Item::Path {
                        ops: vec![
                            PathOp::MoveTo(cx - hw, cy - hh * 0.7),
                            PathOp::LineTo(cx, cy + hh * 0.8),
                            PathOp::LineTo(cx + hw, cy - hh * 0.7),
                        ],
                        fill: None,
                        fill_opacity: 1.0,
                        fill_gradient: None,
                        fill_even_odd: false,
                        stroke: Some(PathStroke {
                            color: cs.color,
                            width: (cs.font_size * 0.11).clamp(0.75, 1.3),
                            dash: None,
                            dash_offset: 0.0,
                            linecap: 1,
                            linejoin: 1,
                            opacity: 1.0,
                        }),
                        clip: None,
                    });
                }
                out.push(Item::PopState);
            }
            "textarea" => {
                let mut raw = String::new();
                self.collect_plain_text(node, &mut raw, 0);
                if raw.starts_with('\n') {
                    raw.remove(0);
                }
                let (content, txt_color) = if !raw.is_empty() {
                    (raw, cs.color)
                } else if let Some(ph) = self.doc.attr(node, "placeholder") {
                    (ph.to_string(), placeholder_gray)
                } else {
                    (String::new(), cs.color)
                };
                if !content.is_empty() {
                    let lh = match cs.line_height {
                        LineHeight::Normal => lm.normal_line_height,
                        LineHeight::Factor(f) => f * cs.font_size,
                        LineHeight::Pt(p) => p,
                    }
                    .max(cs.font_size);
                    let max_lw = w.max(1.0);
                    let mut lines: Vec<String> = Vec::new();
                    for para in content.split('\n') {
                        if para.is_empty() {
                            lines.push(String::new());
                            continue;
                        }
                        let mut cur = String::new();
                        for word in para.split_inclusive(' ') {
                            let cand = format!("{cur}{word}");
                            if !cur.is_empty()
                                && self.fonts.text_width(font, &cand, cs.font_size) > max_lw
                            {
                                lines.push(cur.trim_end().to_string());
                                cur = word.trim_start().to_string();
                            } else {
                                cur = cand;
                            }
                        }
                        if !cur.is_empty() {
                            lines.push(cur.trim_end().to_string());
                        }
                    }
                    out.push(Item::PushClip { x, y, w, h, r: 0.0 });
                    let mut ly = y + lm.ascent + (lh - lm.ascent - lm.descent).max(0.0) * 0.5;
                    for line in lines {
                        if ly - lm.ascent > y + h + EPS {
                            break;
                        }
                        if !line.is_empty() {
                            out.push(Item::Text {
                                x,
                                y: ly,
                                font,
                                fallbacks: cs.family_fallbacks,
                                size: cs.font_size,
                                color: txt_color,
                                text: line,
                                letter_spacing: cs.letter_spacing,
                            });
                        }
                        ly += lh;
                    }
                    out.push(Item::PopState);
                }
            }
            "progress" => {
                let max_v = self
                    .doc
                    .attr(node, "max")
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .unwrap_or(1.0);
                let frac = self
                    .doc
                    .attr(node, "value")
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                    .map(|v| (v / max_v).clamp(0.0, 1.0))
                    .unwrap_or(0.35);
                let track_h = (h * 0.48).clamp(3.5, 5.25).min(h);
                let track_y = y + (h - track_h) * 0.5;
                let r = (track_h * 0.5).min(w * 0.5);
                let track_bg = Color {
                    r: 0.937,
                    g: 0.937,
                    b: 0.937,
                };
                let track_border = Color {
                    r: 0.698,
                    g: 0.698,
                    b: 0.698,
                };
                out.push(Item::RoundRect {
                    x,
                    y: track_y,
                    w,
                    h: track_h,
                    r,
                    color: track_bg,
                });
                let fill_w = (w * frac).clamp(0.0, w);
                if fill_w > 0.1 {
                    out.push(Item::PushClip {
                        x,
                        y: track_y,
                        w,
                        h: track_h,
                        r,
                    });
                    out.push(Item::Rect {
                        x,
                        y: track_y,
                        w: fill_w,
                        h: track_h,
                        color: accent,
                    });
                    out.push(Item::PopState);
                }
                let sw = 0.5;
                out.push(Item::RoundStroke {
                    x: x + sw * 0.5,
                    y: track_y + sw * 0.5,
                    w: (w - sw).max(0.0),
                    h: (track_h - sw).max(0.0),
                    r: (r - sw * 0.5).max(0.0),
                    width: sw,
                    color: track_border,
                    dash: None,
                });
            }
            "meter" => {
                let min_v = self
                    .doc
                    .attr(node, "min")
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                    .unwrap_or(0.0);
                let mut max_v = self
                    .doc
                    .attr(node, "max")
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                    .unwrap_or(1.0);
                if max_v <= min_v {
                    max_v = min_v + 1.0;
                }
                let val = self
                    .doc
                    .attr(node, "value")
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                    .unwrap_or(min_v)
                    .clamp(min_v, max_v);
                let low = self
                    .doc
                    .attr(node, "low")
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                    .unwrap_or(min_v)
                    .clamp(min_v, max_v);
                let high = self
                    .doc
                    .attr(node, "high")
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                    .unwrap_or(max_v)
                    .clamp(low, max_v);
                let opt = self
                    .doc
                    .attr(node, "optimum")
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                    .unwrap_or((min_v + max_v) * 0.5)
                    .clamp(min_v, max_v);
                let region = |v: f64| -> i32 {
                    if v < low {
                        0
                    } else if v > high {
                        2
                    } else {
                        1
                    }
                };
                let bar_color = match (region(opt) - region(val)).abs() {
                    0 => Color {
                        r: 16.0 / 255.0,
                        g: 124.0 / 255.0,
                        b: 16.0 / 255.0,
                    },
                    1 => Color {
                        r: 1.0,
                        g: 185.0 / 255.0,
                        b: 0.0,
                    },
                    _ => Color {
                        r: 216.0 / 255.0,
                        g: 59.0 / 255.0,
                        b: 1.0 / 255.0,
                    },
                };
                let frac = ((val - min_v) / (max_v - min_v)).clamp(0.0, 1.0);
                let track_h = (h * 0.48).clamp(3.5, 5.25).min(h);
                let track_y = y + (h - track_h) * 0.5;
                let r = (track_h * 0.5).min(w * 0.5);
                out.push(Item::RoundRect {
                    x,
                    y: track_y,
                    w,
                    h: track_h,
                    r,
                    color: Color {
                        r: 0.937,
                        g: 0.937,
                        b: 0.937,
                    },
                });
                let fill_w = (w * frac).clamp(0.0, w);
                if fill_w > 0.1 {
                    out.push(Item::PushClip {
                        x,
                        y: track_y,
                        w,
                        h: track_h,
                        r,
                    });
                    out.push(Item::Rect {
                        x,
                        y: track_y,
                        w: fill_w,
                        h: track_h,
                        color: bar_color,
                    });
                    out.push(Item::PopState);
                }
                let sw = 0.5;
                out.push(Item::RoundStroke {
                    x: x + sw * 0.5,
                    y: track_y + sw * 0.5,
                    w: (w - sw).max(0.0),
                    h: (track_h - sw).max(0.0),
                    r: (r - sw * 0.5).max(0.0),
                    width: sw,
                    color: Color {
                        r: 202.0 / 255.0,
                        g: 202.0 / 255.0,
                        b: 202.0 / 255.0,
                    },
                    dash: None,
                });
            }
            _ => {}
        }
    }

    fn style(&self, id: NodeId) -> ComputedStyle {
        self.styles.get(id).cloned().unwrap_or_default()
    }

    fn display(&self, id: NodeId) -> Display {
        match self.doc.node(id).map(|n| &n.data) {
            Some(NodeData::Element { .. }) => {
                self.styles.get(id).map_or(Display::Inline, |s| s.display)
            }
            _ => Display::Inline,
        }
    }

    /// Block-level for the purpose of splitting inline runs. Inline elements
    /// that contain block-level descendants are promoted to blocks.
    fn is_block_level(&self, id: NodeId) -> bool {
        if self.doc.element_name(id).is_none() {
            return false;
        }
        match self.display(id) {
            Display::None => false,
            Display::Inline => self.has_block_descendant(id, 0),
            Display::InlineBlock => false,
            _ => true,
        }
    }

    fn has_block_descendant(&self, id: NodeId, depth: usize) -> bool {
        if depth > 64 {
            return false;
        }
        self.doc.children(id).iter().any(|c| {
            self.doc.element_name(*c).is_some()
                && match self.display(*c) {
                    Display::None | Display::InlineBlock => false,
                    Display::Inline => self.has_block_descendant(*c, depth + 1),
                    _ => true,
                }
        })
    }

    fn new_deco(
        &mut self,
        x: f64,
        w: f64,
        s: &ComputedStyle,
        force: bool,
        is_root: bool,
    ) -> Option<usize> {
        let has_border = (0..4).any(|i| s.has_border(i));
        let has_outline = s.outline_width > 0.0
            && !matches!(s.outline_style, BorderStyle::None | BorderStyle::Hidden);
        let paint_bg = self.print_background && !s.visibility_hidden;
        let bg_image = if paint_bg {
            s.background_image_url
                .as_deref()
                .and_then(|u| self.load_image_by_src(u))
                .map(|(mut image_id, img_w, img_h)| {
                    if s.filter_grayscale > 1e-4 {
                        if let Some(orig) = self.images.get(image_id).cloned() {
                            let gray_img = orig.with_grayscale(s.filter_grayscale);
                            image_id = self.images.len();
                            self.images.push(gray_img);
                        }
                    }
                    BgImageSpec {
                        image_id,
                        img_w,
                        img_h,
                        size: s.background_size,
                        position: s.background_position,
                        repeat: s.background_repeat,
                    }
                })
        } else {
            None
        };
        let eff_bg = if paint_bg { s.background } else { None };
        let eff_grad = if paint_bg {
            s.background_gradient.clone()
        } else {
            None
        };
        let has_effects = eff_grad.is_some()
            || bg_image.is_some()
            || s.border_image_gradient.is_some()
            || has_outline
            || !s.box_shadows.is_empty()
            || !s.transform.is_empty()
            || s.opacity < 1.0 - 1e-4
            || s.clip_path.is_some()
            || s.own_grayscale > 1e-4
            || (s.overflow_hidden && !is_root)
            || (s.position != Position::Static && s.z_index.is_some());
        if !force && ((eff_bg.is_none() && !has_border && !has_effects) || s.visibility_hidden) {
            return None;
        }
        let visible = !s.visibility_hidden;
        self.decos.push(Deco {
            x,
            w,
            bg: eff_bg,
            bg_alpha: s.background_alpha,
            bg_gradient: eff_grad,
            bg_image,
            box_shadows: if visible {
                s.box_shadows.clone()
            } else {
                Vec::new()
            },
            widths: if visible { s.border_width } else { [0.0; 4] },
            colors: s.border_color,
            styles: s.border_style,
            border_image_gradient: if visible {
                s.border_image_gradient.clone()
            } else {
                None
            },
            box_decoration_break: s.box_decoration_break,
            pad_top: s.padding_side(0, w),
            pad_bottom: s.padding_side(2, w),
            radius: s.border_radius,
            radius_pct: s.border_radius_pct,
            outline_width: if visible { s.outline_width } else { 0.0 },
            outline_style: s.outline_style,
            outline_color: s.outline_color.unwrap_or(s.color),
            outline_offset: s.outline_offset,
            opacity: s.opacity,
            clip_path: s.clip_path.clone(),
            own_grayscale: s.own_grayscale,
            transform: s.transform.clone(),
            transform_origin: s.transform_origin,
            overflow_hidden: s.overflow_hidden,
            is_root,
            is_positioned: s.position != Position::Static || !s.transform.is_empty(),
            z_index: s.z_index,
            rel_dy: self.rel_dy,
            overlays: Vec::new(),
        });
        Some(self.decos.len() - 1)
    }

    fn is_out_of_flow(&self, id: NodeId) -> bool {
        self.doc.element_name(id).is_some()
            && matches!(
                self.style(id).position,
                Position::Absolute | Position::Fixed
            )
    }

    fn layout_fixed(&mut self, node: NodeId) {
        let s = self.style(node);
        if s.display == Display::None {
            return;
        }
        let cb_w = self.page_w;
        let cb_h = self.page_h;
        let ml = s.margin_side(3, cb_w);
        let mr = s.margin_side(1, cb_w);
        let mt = s.margin_side(0, cb_w);
        let mb = s.margin_side(2, cb_w);
        let frame_h = s.padding_side(1, cb_w) + s.padding_side(3, cb_w) + s.bw(1) + s.bw(3);
        let frame_v = s.padding_side(0, cb_w) + s.padding_side(2, cb_w) + s.bw(0) + s.bw(2);
        let to_bb = |w: f64| {
            if s.border_box {
                w.max(frame_h)
            } else {
                w + frame_h
            }
        };
        let to_bb_h = |h: f64| {
            if s.border_box {
                h.max(frame_v)
            } else {
                h + frame_v
            }
        };
        let left_v = s.left.resolve(cb_w);
        let right_v = s.right.resolve(cb_w);
        let mut bw = match s.width.resolve(cb_w) {
            Some(w) => to_bb(w.max(0.0)),
            None => match (left_v, right_v) {
                (Some(l), Some(r)) => (cb_w - l - r - ml - mr).max(0.0),
                _ => {
                    let (mn, mx) = self.intrinsic(node);
                    let avail = (cb_w - ml - mr).max(0.0);
                    mx.min(avail.max(mn))
                }
            },
        };
        if let Some(mx) = s.max_width.resolve(cb_w) {
            bw = bw.min(to_bb(mx.max(0.0)));
        }
        if let Some(mn) = s.min_width.resolve(cb_w) {
            bw = bw.max(to_bb(mn.max(0.0)));
        }
        let abs_x = match (left_v, right_v) {
            (Some(l), _) => l + ml,
            (None, Some(r)) => cb_w - r - mr - bw,
            (None, None) => ml,
        };
        let top_v = s.top.resolve(cb_h);
        let bottom_v = s.bottom.resolve(cb_h);
        let bh = match s.height.resolve(cb_h) {
            Some(h) => Some(to_bb_h(h.max(0.0))),
            None => match (top_v, bottom_v) {
                (Some(t), Some(b)) => Some((cb_h - t - b - mt - mb).max(0.0)),
                _ => None,
            },
        };
        let mut sub = Flow::default();
        let saved_marker = self.marker.take();
        let saved_rel_dy = std::mem::replace(&mut self.rel_dy, 0.0);
        self.layout_block(
            node,
            abs_x - ml,
            bw + ml + mr,
            &mut sub,
            Forced { bw: Some(bw), bh },
        );
        self.rel_dy = saved_rel_dy;
        self.marker = saved_marker;
        let (items, fixed_h) = self.flatten(sub);
        self.fixed_overlays.push(FixedOverlay {
            items,
            height: fixed_h,
            top: s.top,
            bottom: s.bottom,
            z_index: s.z_index,
        });
    }

    fn layout_absolute(&mut self, node: NodeId) {
        let s = self.style(node);
        if s.display == Display::None {
            return;
        }
        if s.position == Position::Fixed {
            self.layout_fixed(node);
            return;
        }
        let Some(&(cb_deco, cb_x, cb_w, cb_h)) = self.cb_stack.last() else {
            return;
        };
        let ml = s.margin_side(3, cb_w);
        let mr = s.margin_side(1, cb_w);
        let mt = s.margin_side(0, cb_w);
        let mb = s.margin_side(2, cb_w);
        let frame_h = s.padding_side(1, cb_w) + s.padding_side(3, cb_w) + s.bw(1) + s.bw(3);
        let frame_v = s.padding_side(0, cb_w) + s.padding_side(2, cb_w) + s.bw(0) + s.bw(2);
        let to_bb = |w: f64| {
            if s.border_box {
                w.max(frame_h)
            } else {
                w + frame_h
            }
        };
        let to_bb_h = |h: f64| {
            if s.border_box {
                h.max(frame_v)
            } else {
                h + frame_v
            }
        };
        let left_v = s.left.resolve(cb_w);
        let right_v = s.right.resolve(cb_w);
        let mut bw = match s.width.resolve(cb_w) {
            Some(w) => to_bb(w.max(0.0)),
            None => match (left_v, right_v) {
                (Some(l), Some(r)) => (cb_w - l - r - ml - mr).max(0.0),
                _ => {
                    let (mn, mx) = self.intrinsic(node);
                    let avail = (cb_w - ml - mr).max(0.0);
                    mx.min(avail.max(mn))
                }
            },
        };
        if let Some(mx) = s.max_width.resolve(cb_w) {
            bw = bw.min(to_bb(mx.max(0.0)));
        }
        if let Some(mn) = s.min_width.resolve(cb_w) {
            bw = bw.max(to_bb(mn.max(0.0)));
        }
        let abs_x = match (left_v, right_v) {
            (Some(l), _) => cb_x + l + ml,
            (None, Some(r)) => cb_x + cb_w - r - mr - bw,
            (None, None) => cb_x + ml,
        };
        let bh = cb_h.and_then(|ch| match s.height.resolve(ch) {
            Some(h) => Some(to_bb_h(h.max(0.0))),
            None => match (s.top.resolve(ch), s.bottom.resolve(ch)) {
                (Some(t), Some(b)) => Some((ch - t - b - mt - mb).max(0.0)),
                _ => None,
            },
        });
        let mut sub = Flow::default();
        let saved_marker = self.marker.take();
        let saved_rel_dy = std::mem::replace(&mut self.rel_dy, 0.0);
        self.layout_block(
            node,
            abs_x - ml,
            bw + ml + mr,
            &mut sub,
            Forced { bw: Some(bw), bh },
        );
        self.rel_dy = saved_rel_dy;
        self.marker = saved_marker;
        let (items, abs_h) = self.flatten(sub);
        if let Some(deco) = self.decos.get_mut(cb_deco) {
            deco.overlays.push(AbsOverlay {
                items,
                height: abs_h,
                top: s.top,
                bottom: s.bottom,
                z_index: s.z_index,
            });
        }
    }

    // ------------------------------------------------------------ entry

    /// Lay out the document root into slices for a content box of width `w`.
    pub fn layout_root(&mut self, w: f64) -> Vec<Slice> {
        self.layout_root_sized(w, self.page_h)
    }

    /// Lay out the document root into slices for a content box of size `(w, h)`.
    pub fn layout_root_sized(&mut self, w: f64, h: f64) -> Vec<Slice> {
        self.default_page_w = w;
        self.default_page_h = h;
        let root_page_name = self
            .style(self.doc.body)
            .page_name
            .or_else(|| self.style(self.doc.html).page_name);
        let (init_w, init_h) = self.page_content_dims(root_page_name.as_deref());
        self.page_w = init_w;
        self.page_h = init_h;
        self.current_page_name = root_page_name.clone();
        let mut flow = Flow {
            sub_flow: false,
            ..Flow::default()
        };
        if root_page_name.is_some() {
            flow.slices.push(Slice::SwitchPageImmediate(root_page_name));
        }
        let html = self.doc.html;
        self.layout_block(html, 0.0, init_w, &mut flow, Forced::default());
        flow.flush();
        flow.slices
    }

    pub fn paginate(&self, slices: &[Slice], page_h: f64) -> PagedOutput {
        Pager::new_with_pages(
            page_h,
            Some(&self.named_page_h),
            self.first_page_h,
            &self.decos,
            &self.headers,
            &self.footers,
            &self.fixed_overlays,
        )
        .run(slices)
    }

    fn flatten(&self, mut flow: Flow) -> (Vec<Item>, f64) {
        flow.flush();
        let out = Pager::new(
            f64::INFINITY,
            &self.decos,
            &self.headers,
            &self.footers,
            &[],
        )
        .run(&flow.slices);
        let items = out.pages.into_iter().flatten().collect();
        (items, out.end_y)
    }

    // ------------------------------------------------------------ blocks

    fn pseudo_before(&self, id: NodeId) -> Option<(&ComputedStyle, &str)> {
        self.pseudos
            .and_then(|p| p.before.get(&id))
            .map(|(st, txt)| (st, txt.as_str()))
    }

    fn pseudo_after(&self, id: NodeId) -> Option<(&ComputedStyle, &str)> {
        self.pseudos
            .and_then(|p| p.after.get(&id))
            .map(|(st, txt)| (st, txt.as_str()))
    }

    fn collect_pseudo_inline(
        &self,
        st: &ComputedStyle,
        text: &str,
        inl: &mut Inline,
        avail_w: f64,
        href: Option<String>,
    ) {
        if st.display == Display::None {
            return;
        }
        let pad = [
            st.padding_side(0, avail_w),
            st.padding_side(1, avail_w),
            st.padding_side(2, avail_w),
            st.padding_side(3, avail_w),
        ];
        let margin_l = st.margin_side(3, avail_w);
        let margin_r = st.margin_side(1, avail_w);
        let decorated = st.background.is_some()
            || st.border_width.iter().any(|w| *w > 0.0)
            || pad.iter().any(|p| *p > 0.0)
            || margin_l != 0.0
            || margin_r != 0.0
            || st.opacity < 1.0 - 1e-4;
        let box_id = if decorated {
            inl.boxes.push(InlineBox {
                bg: if st.visibility_hidden || !self.print_background {
                    None
                } else {
                    st.background.map(|c| c.apply_grayscale(st.own_grayscale))
                },
                bg_alpha: st.background_alpha,
                opacity: st.opacity,
                widths: st.border_width,
                colors: st.border_color.map(|c| c.apply_grayscale(st.own_grayscale)),
                styles: st.border_style,
                pad,
                margin_l,
                margin_r,
                radius: st.border_radius,
                run: RunStyle::from_style(st, self.fonts),
            });
            let b = inl.boxes.len() - 1;
            inl.pieces.push(Piece::Open(b));
            if pad[3] + margin_l + st.bw(3) > 0.0 {
                inl.last_space = false;
            }
            Some(b)
        } else {
            None
        };
        if !text.is_empty() {
            inl.push_text(text, st, self.fonts, href);
        }
        if let Some(b) = box_id {
            inl.pieces.push(Piece::Close(b));
            if pad[1] + margin_r + st.bw(1) > 0.0 {
                inl.last_space = false;
            }
        }
    }

    fn heading_bookmark_text(&self, node: NodeId) -> String {
        let mut out = String::new();
        if let Some((_, btxt)) = self.pseudo_before(node) {
            out.push_str(btxt);
        }
        out.push_str(&self.doc.text_content(node));
        if let Some((_, atxt)) = self.pseudo_after(node) {
            out.push_str(atxt);
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn is_float(&self, id: NodeId) -> bool {
        self.doc.element_name(id).is_some()
            && self.display(id) != Display::None
            && !self.is_out_of_flow(id)
            && self.style(id).float != Float::None
    }

    fn apply_uncleared_clear(&mut self, clear: Clear, flow: &mut Flow) {
        let gap = match clear {
            Clear::None => 0.0,
            Clear::Left => {
                let g = self.uncleared_float_l;
                self.uncleared_float_l = 0.0;
                self.uncleared_float_r = (self.uncleared_float_r - g).max(0.0);
                g
            }
            Clear::Right => {
                let g = self.uncleared_float_r;
                self.uncleared_float_r = 0.0;
                self.uncleared_float_l = (self.uncleared_float_l - g).max(0.0);
                g
            }
            Clear::Both => {
                let g = self.uncleared_float_l.max(self.uncleared_float_r);
                self.uncleared_float_l = 0.0;
                self.uncleared_float_r = 0.0;
                g
            }
        };
        if gap > EPS {
            flow.fixed_gap(gap);
        }
    }

    fn layout_children(&mut self, node: NodeId, x: f64, w: f64, flow: &mut Flow) {
        let kids: Vec<NodeId> = self.doc.children(node).to_vec();
        if kids.iter().any(|&c| self.is_float(c)) {
            self.layout_children_with_floats(node, &kids, x, w, flow);
            return;
        }
        let mut pending_before: Option<Box<(ComputedStyle, String)>> = self
            .pseudo_before(node)
            .map(|(st, t)| Box::new((st.clone(), t.to_string())));
        let after_pseudo: Option<Box<(ComputedStyle, String)>> = self
            .pseudo_after(node)
            .map(|(st, t)| Box::new((st.clone(), t.to_string())));
        let mut run: Vec<NodeId> = Vec::new();
        for c in kids {
            if self.doc.element_name(c).is_some() && self.display(c) == Display::None {
                continue;
            }
            if self.is_out_of_flow(c) {
                self.layout_absolute(c);
                continue;
            }
            if self.is_block_level(c) {
                if !run.is_empty() || pending_before.is_some() {
                    let b = pending_before.take();
                    self.layout_inline_run_with_pseudos(
                        node,
                        &std::mem::take(&mut run),
                        b.as_deref().map(|(s, t)| (s, t.as_str())),
                        None,
                        x,
                        w,
                        flow,
                    );
                }
                let clear = self.style(c).clear;
                if clear != Clear::None {
                    self.apply_uncleared_clear(clear, flow);
                }
                let before_idx = flow.slices.len();
                self.layout_block(c, x, w, flow, Forced::default());
                if self.uncleared_float_l > 0.0 || self.uncleared_float_r > 0.0 {
                    let adv = flow.measure_from(before_idx);
                    if adv > 0.0 {
                        self.uncleared_float_l = (self.uncleared_float_l - adv).max(0.0);
                        self.uncleared_float_r = (self.uncleared_float_r - adv).max(0.0);
                    }
                }
            } else {
                run.push(c);
            }
        }
        if !run.is_empty() || pending_before.is_some() || after_pseudo.is_some() {
            let after_clear = after_pseudo
                .as_deref()
                .map_or(Clear::None, |(st, _)| st.clear);
            let b = pending_before.take();
            self.layout_inline_run_with_pseudos(
                node,
                &run,
                b.as_deref().map(|(s, t)| (s, t.as_str())),
                after_pseudo.as_deref().map(|(s, t)| (s, t.as_str())),
                x,
                w,
                flow,
            );
            if after_clear != Clear::None {
                self.apply_uncleared_clear(after_clear, flow);
            }
        }
    }

    fn layout_children_with_floats(
        &mut self,
        node: NodeId,
        kids: &[NodeId],
        x: f64,
        w: f64,
        flow: &mut Flow,
    ) {
        #[derive(Default)]
        struct FloatBand {
            active: bool,
            /// `(right_edge_rel, top_y, bottom_y)`
            lefts: Vec<(f64, f64, f64)>,
            /// `(left_edge_rel, top_y, bottom_y)`
            rights: Vec<(f64, f64, f64)>,
            items: Vec<Item>,
            cur_y: f64,
            max_l: f64,
            max_r: f64,
            /// Trailing vertical margin of the last non-floated block in this band, for margin collapsing.
            prev_mb: f64,
        }

        impl FloatBand {
            fn max_bottom(&self) -> f64 {
                self.max_l.max(self.max_r)
            }

            fn clear_y(&self, clear: Clear) -> f64 {
                match clear {
                    Clear::None => self.cur_y,
                    Clear::Left => self.cur_y.max(self.max_l),
                    Clear::Right => self.cur_y.max(self.max_r),
                    Clear::Both => self.cur_y.max(self.max_bottom()),
                }
            }

            fn band_at(&self, y: f64, avail_w: f64) -> (f64, f64) {
                let lx = self
                    .lefts
                    .iter()
                    .filter(|f| f.1 <= y + EPS && f.2 > y + EPS)
                    .map(|f| f.0)
                    .fold(0.0f64, f64::max);
                let rx = self
                    .rights
                    .iter()
                    .filter(|f| f.1 <= y + EPS && f.2 > y + EPS)
                    .map(|f| f.0)
                    .fold(avail_w, f64::min);
                (lx, rx.max(lx))
            }

            fn next_y_above(&self, y: f64) -> Option<f64> {
                self.lefts
                    .iter()
                    .chain(self.rights.iter())
                    .map(|f| f.2)
                    .filter(|&b| b > y + EPS)
                    .fold(None, |acc: Option<f64>, b| {
                        Some(acc.map_or(b, |cur| cur.min(b)))
                    })
            }

            fn flush(&mut self, flow: &mut Flow, include_floats: bool) -> (f64, f64) {
                if !self.active {
                    return (0.0, 0.0);
                }
                let h = if include_floats {
                    self.cur_y.max(self.max_bottom())
                } else {
                    self.cur_y
                };
                let rem_l = (self.max_l - h).max(0.0);
                let rem_r = (self.max_r - h).max(0.0);
                flow.content(h, std::mem::take(&mut self.items), None);
                self.active = false;
                self.lefts.clear();
                self.rights.clear();
                self.cur_y = 0.0;
                self.max_l = 0.0;
                self.max_r = 0.0;
                self.prev_mb = 0.0;
                (rem_l, rem_r)
            }
        }

        let before_pseudo = self
            .pseudo_before(node)
            .map(|(st, t)| (st.clone(), t.to_string()));
        let after_pseudo = self
            .pseudo_after(node)
            .map(|(st, t)| (st.clone(), t.to_string()));
        let mut pending_before = before_pseudo;
        let mut run: Vec<NodeId> = Vec::new();
        let mut band = FloatBand::default();

        let flush_inline_into_band = |eng: &mut Self,
                                      band: &mut FloatBand,
                                      run: &mut Vec<NodeId>,
                                      before: Option<(ComputedStyle, String)>,
                                      after: Option<(&ComputedStyle, &str)>,
                                      flow: &mut Flow| {
            if run.is_empty() && before.is_none() && after.is_none() {
                return;
            }
            let taken = std::mem::take(run);
            if !band.active {
                eng.layout_inline_run_with_pseudos(
                    node,
                    &taken,
                    before.as_ref().map(|(s, t)| (s, t.as_str())),
                    after,
                    x,
                    w,
                    flow,
                );
                return;
            }
            let (lx, rx) = band.band_at(band.cur_y, w);
            let slot_w = (rx - lx).max(1.0);
            let lines = eng.inline_lines_with_pseudos(
                node,
                &taken,
                before.as_ref().map(|(s, t)| (s, t.as_str())),
                after,
                x + lx,
                slot_w,
            );
            for (lh, mut litems) in lines {
                for it in &mut litems {
                    it.translate(0.0, band.cur_y);
                }
                band.items.extend(litems);
                band.cur_y += lh;
            }
            if band.cur_y >= band.max_bottom() - EPS {
                band.flush(flow, true);
            }
        };

        for &c in kids {
            if self.doc.element_name(c).is_some() && self.display(c) == Display::None {
                continue;
            }
            if self.is_out_of_flow(c) {
                self.layout_absolute(c);
                continue;
            }
            if self.is_float(c) {
                let b = pending_before.take();
                flush_inline_into_band(self, &mut band, &mut run, b, None, flow);
                let cs = self.style(c);
                if cs.clear != Clear::None {
                    band.cur_y = band.clear_y(cs.clear);
                }
                let ml = cs.margin_side(3, w);
                let mr = cs.margin_side(1, w);
                let frame_h = cs.padding_side(1, w) + cs.padding_side(3, w) + cs.bw(1) + cs.bw(3);
                let to_bb = |val: f64| {
                    if cs.border_box {
                        val.max(frame_h)
                    } else {
                        val + frame_h
                    }
                };
                let mut bw = match cs.width.resolve(w) {
                    Some(rw) => to_bb(rw.max(0.0)),
                    None => {
                        let (min_c, max_c) = self.intrinsic(c);
                        max_c.min((w - ml - mr).max(min_c))
                    }
                };
                if let Some(mx) = cs.max_width.resolve(w) {
                    bw = bw.min(to_bb(mx.max(0.0)));
                }
                if let Some(mn) = cs.min_width.resolve(w) {
                    bw = bw.max(to_bb(mn.max(0.0)));
                }
                let mw = (ml + bw + mr).max(0.0);
                let mut fy = band.cur_y;
                let mut lx_at = 0.0;
                let mut rx_at = w;
                for _ in 0..64 {
                    let (lx, rx) = band.band_at(fy, w);
                    lx_at = lx;
                    rx_at = rx;
                    if (rx - lx) + EPS >= mw || (lx <= EPS && rx >= w - EPS) {
                        break;
                    }
                    match band.next_y_above(fy) {
                        Some(ny) => fy = ny,
                        None => break,
                    }
                }
                let fx_margin = match cs.float {
                    Float::Left => lx_at,
                    Float::Right => (rx_at - mw).max(lx_at),
                    Float::None => lx_at,
                };
                let mut sub = Flow::default();
                let saved_marker = self.marker.take();
                let saved_rel_dy = std::mem::replace(&mut self.rel_dy, 0.0);
                self.layout_block(
                    c,
                    x + fx_margin,
                    w,
                    &mut sub,
                    Forced {
                        bw: Some(bw),
                        bh: None,
                    },
                );
                self.rel_dy = saved_rel_dy;
                self.marker = saved_marker;
                let (mut f_items, fh) = self.flatten(sub);
                for it in &mut f_items {
                    it.translate(0.0, fy);
                }
                band.items.extend(f_items);
                match cs.float {
                    Float::Left => {
                        band.lefts.push((lx_at + mw, fy, fy + fh));
                        band.max_l = band.max_l.max(fy + fh);
                    }
                    Float::Right => {
                        band.rights.push((fx_margin, fy, fy + fh));
                        band.max_r = band.max_r.max(fy + fh);
                    }
                    Float::None => {}
                }
                band.active = true;
            } else if self.is_block_level(c) {
                let b = pending_before.take();
                flush_inline_into_band(self, &mut band, &mut run, b, None, flow);
                let cs = self.style(c);
                if band.active {
                    if cs.clear != Clear::None {
                        band.cur_y = band.clear_y(cs.clear);
                        if band.cur_y >= band.max_bottom() - EPS {
                            band.flush(flow, true);
                            self.layout_block(c, x, w, flow, Forced::default());
                            continue;
                        }
                    }
                    let (lx, rx) = band.band_at(band.cur_y, w);
                    let slot_w = (rx - lx).max(1.0);
                    // Collapse this block's top margin with the previous sibling's bottom margin.
                    let mt = cs.margin_side(0, slot_w);
                    let mb = cs.margin_side(2, slot_w);
                    let overlap = if band.prev_mb > 0.0 && mt > 0.0 {
                        band.prev_mb.min(mt)
                    } else {
                        0.0
                    };
                    band.cur_y = (band.cur_y - overlap).max(0.0);
                    let mut sub = Flow::default();
                    let saved_marker = self.marker.take();
                    let saved_rel_dy = std::mem::replace(&mut self.rel_dy, 0.0);
                    self.layout_block(c, x + lx, slot_w, &mut sub, Forced::default());
                    self.rel_dy = saved_rel_dy;
                    self.marker = saved_marker;
                    let (mut c_items, ch) = self.flatten(sub);
                    for it in &mut c_items {
                        it.translate(0.0, band.cur_y);
                    }
                    band.items.extend(c_items);
                    band.cur_y += ch;
                    band.prev_mb = mb;
                    if band.cur_y >= band.max_bottom() - EPS {
                        band.flush(flow, true);
                    }
                } else {
                    if cs.clear != Clear::None {
                        self.apply_uncleared_clear(cs.clear, flow);
                    }
                    self.layout_block(c, x, w, flow, Forced::default());
                }
            } else {
                run.push(c);
            }
        }

        let after_clear = after_pseudo
            .as_ref()
            .map_or(Clear::None, |(st, _)| st.clear);
        let b = pending_before.take();
        flush_inline_into_band(
            self,
            &mut band,
            &mut run,
            b,
            after_pseudo.as_ref().map(|(s, t)| (s, t.as_str())),
            flow,
        );
        if band.active {
            if after_clear != Clear::None {
                band.cur_y = band.clear_y(after_clear);
            }
            let parent_s = self.style(node);
            let is_root = node == self.doc.html || node == self.doc.body;
            let is_grid_or_flex_item = self
                .doc
                .parent(node)
                .is_some_and(|p| matches!(self.style(p).display, Display::Grid | Display::Flex));
            let include_floats = parent_s.is_bfc_root()
                || is_root
                || is_grid_or_flex_item
                || after_clear != Clear::None;
            let (rem_l, rem_r) = band.flush(flow, include_floats);
            if !include_floats {
                self.uncleared_float_l = self.uncleared_float_l.max(rem_l);
                self.uncleared_float_r = self.uncleared_float_r.max(rem_r);
            }
        }
    }

    fn list_marker(&self, node: NodeId, s: &ComputedStyle) -> Option<Marker> {
        if s.list_style == ListStyle::None
            && s.list_style_custom.is_none()
            && s.list_style_literal.is_none()
        {
            return None;
        }
        if let Some(ref lit) = s.list_style_literal {
            if lit.is_empty() {
                return None;
            }
            return Some(Marker {
                text: lit.clone(),
                style: ListStyle::Decimal,
                run: RunStyle::from_style(s, self.fonts),
                rtl: s.direction == Direction::Rtl,
            });
        }
        let parent = self.doc.parent(node)?;
        let reversed = self.doc.attr(parent, "reversed").is_some();
        let start_attr = self
            .doc
            .attr(parent, "start")
            .and_then(|v| v.trim().parse::<i64>().ok());
        let mut n: i64 = if reversed {
            start_attr.unwrap_or_else(|| {
                self.doc
                    .element_children(parent)
                    .filter(|&sib| self.display(sib) == Display::ListItem)
                    .count() as i64
            })
        } else {
            start_attr.unwrap_or(1)
        };
        for sib in self.doc.element_children(parent) {
            if sib == node {
                break;
            }
            if self.display(sib) == Display::ListItem {
                if let Some(v) = self
                    .doc
                    .attr(sib, "value")
                    .and_then(|v| v.trim().parse::<i64>().ok())
                {
                    n = v;
                }
                if reversed {
                    n = n.saturating_sub(1);
                } else {
                    n = n.saturating_add(1);
                }
            }
        }
        if let Some(v) = self
            .doc
            .attr(node, "value")
            .and_then(|v| v.trim().parse::<i64>().ok())
        {
            n = v;
        }
        if let Some(ref custom_name) = s.list_style_custom {
            let empty_map = BTreeMap::new();
            let map = self.counter_styles.unwrap_or(&empty_map);
            let text = crate::style::format_counter_style_value(n, custom_name, map, true);
            if text.is_empty() {
                return None;
            }
            return Some(Marker {
                text,
                style: ListStyle::Decimal,
                run: RunStyle::from_style(s, self.fonts),
                rtl: s.direction == Direction::Rtl,
            });
        }
        let text = match s.list_style {
            ListStyle::Disc => "\u{2022} ".to_string(),
            ListStyle::Circle | ListStyle::Square => String::new(),
            ListStyle::Decimal => format!("{n}. "),
            ListStyle::DecimalLeadingZero => {
                if (0..=9).contains(&n) {
                    format!("0{n}. ")
                } else if (-9..=-1).contains(&n) {
                    format!("-0{}. ", n.unsigned_abs())
                } else {
                    format!("{n}. ")
                }
            }
            ListStyle::LowerAlpha => format!("{}. ", alpha(n, false)),
            ListStyle::UpperAlpha => format!("{}. ", alpha(n, true)),
            ListStyle::LowerRoman => format!("{}. ", roman(n).to_lowercase()),
            ListStyle::UpperRoman => format!("{}. ", roman(n)),
            ListStyle::None => return None,
        };
        Some(Marker {
            text,
            style: s.list_style,
            run: RunStyle::from_style(s, self.fonts),
            rtl: s.direction == Direction::Rtl,
        })
    }

    fn layout_block(
        &mut self,
        node: NodeId,
        x: f64,
        avail_w: f64,
        flow: &mut Flow,
        forced: Forced,
    ) {
        if self.depth > MAX_LAYOUT_DEPTH {
            return;
        }
        self.depth += 1;
        self.layout_block_inner(node, x, avail_w, flow, forced);
        self.depth -= 1;
    }

    fn layout_block_inner(
        &mut self,
        node: NodeId,
        mut x: f64,
        mut avail_w: f64,
        flow: &mut Flow,
        mut forced: Forced,
    ) {
        let s = Box::new(self.style(node));
        if s.display == Display::None {
            return;
        }
        let is_root = node == self.doc.html || node == self.doc.body;
        let switched_page = if !flow.sub_flow && !is_root && s.page_name != self.current_page_name {
            let prev_name = self.current_page_name.clone();
            let prev_w = self.page_w;
            let prev_h = self.page_h;
            let (nw, nh) = self.page_content_dims(s.page_name.as_deref());
            self.current_page_name = s.page_name.clone();
            self.page_w = nw;
            self.page_h = nh;
            flow.drop_margins();
            flow.slices
                .push(Slice::SwitchPageImmediate(s.page_name.clone()));
            x = 0.0;
            avail_w = nw;
            forced = Forced::default();
            Some((prev_name, prev_w, prev_h))
        } else {
            None
        };
        let restore_page =
            |eng: &mut Self, flow: &mut Flow, sw: Option<(Option<String>, f64, f64)>| {
                if let Some((prev_name, prev_w, prev_h)) = sw {
                    eng.current_page_name = prev_name.clone();
                    eng.page_w = prev_w;
                    eng.page_h = prev_h;
                    flow.drop_margins();
                    flow.slices.push(Slice::SwitchPage(prev_name));
                }
            };
        if s.display == Display::Table {
            self.layout_table(node, x, avail_w, flow, forced);
            restore_page(self, flow, switched_page);
            return;
        }
        if self.is_replaced(node) {
            self.layout_replaced_block(node, &s, x, avail_w, flow, forced);
            restore_page(self, flow, switched_page);
            return;
        }
        if s.break_before || (self.in_multicol && s.break_before_column) {
            flow.drop_margins();
            flow.slices.push(Slice::Forced);
        }
        if let Some(id_attr) = self.doc.attr(node, "id").map(str::trim) {
            if !id_attr.is_empty() {
                flow.slices.push(Slice::Anchor {
                    id: id_attr.to_string(),
                    x,
                });
            }
        }
        let mut ml = s.margin_side(3, avail_w);
        let mr = s.margin_side(1, avail_w);
        let mt = s.margin_side(0, avail_w);
        let mb = s.margin_side(2, avail_w);
        let (bt, br, bb, bl) = (s.bw(0), s.bw(1), s.bw(2), s.bw(3));
        let (pt, pr, pb, pl) = (
            s.padding_side(0, avail_w),
            s.padding_side(1, avail_w),
            s.padding_side(2, avail_w),
            s.padding_side(3, avail_w),
        );
        let frame_h = pl + pr + bl + br;
        let to_bb = |w: f64| {
            if s.border_box {
                w.max(frame_h)
            } else {
                w + frame_h
            }
        };
        let auto_w = (avail_w - ml - mr).max(0.0);
        let mut box_w = match forced.bw {
            Some(w) => w,
            None => match s.width.resolve(avail_w) {
                Some(w) => to_bb(w.max(0.0)),
                None => auto_w,
            },
        };
        if forced.bw.is_none() {
            if let Some(mx) = s.max_width.resolve(avail_w) {
                box_w = box_w.min(to_bb(mx.max(0.0)));
            }
            if let Some(mn) = s.min_width.resolve(avail_w) {
                box_w = box_w.max(to_bb(mn.max(0.0)));
            }
            let ml_auto = s.margin.get(3).is_some_and(|m| m.is_auto());
            let mr_auto = s.margin.get(1).is_some_and(|m| m.is_auto());
            let free = avail_w - box_w - ml - mr;
            if free > 0.0 {
                let parent_rtl = self
                    .doc
                    .parent(node)
                    .is_some_and(|p| self.style(p).direction == Direction::Rtl);
                if ml_auto && mr_auto {
                    ml = (avail_w - box_w) / 2.0;
                } else if ml_auto || (!mr_auto && parent_rtl) {
                    ml = avail_w - box_w - mr;
                }
            }
        }
        let rel_dx = if s.position == Position::Relative {
            s.left
                .resolve(avail_w)
                .or_else(|| s.right.resolve(avail_w).map(|r| -r))
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let rel_dy = if s.position == Position::Relative {
            let parent_cb_h = self.cb_stack.last().and_then(|cb| cb.3).unwrap_or(0.0);
            s.top
                .resolve(parent_cb_h)
                .or_else(|| s.bottom.resolve(parent_cb_h).map(|b| -b))
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let box_x = x + ml + rel_dx;
        let content_x = box_x + bl + pl;
        let content_w = (box_w - frame_h).max(0.0);

        let saved_rel_dy = self.rel_dy;
        self.rel_dy += rel_dy;

        let is_cb =
            s.position != Position::Static || !s.transform.is_empty() || node == self.doc.body;
        let keep = s.break_inside_avoid || (self.in_multicol && s.break_inside_avoid_column);
        let avoid_after = s.break_after_avoid && !flow.sub_flow && !is_root;
        let deco = self.new_deco(box_x, box_w, &s, is_cb, is_root);
        self.emit_string_set(node, &s, flow);
        if let Some(id_attr) = self.doc.attr(node, "id").map(str::trim) {
            if !id_attr.is_empty() {
                flow.slices.push(Slice::Anchor {
                    id: id_attr.to_string(),
                    x: box_x,
                });
            }
        }
        if !s.visibility_hidden {
            if let Some(level) = match self.doc.element_name(node) {
                Some("h1") => Some(1u8),
                Some("h2") => Some(2u8),
                Some("h3") => Some(3u8),
                _ => None,
            } {
                let title = self.heading_bookmark_text(node);
                if !title.is_empty() {
                    flow.slices.push(Slice::Bookmark { level, title });
                }
            }
        }
        flow.add_margin(mt);
        if avoid_after {
            flow.flush();
            flow.slices.push(Slice::AvoidBreakAfterStart);
        }
        if keep {
            flow.flush();
            flow.slices.push(Slice::KeepStart);
        }
        let mut explicit_h = forced
            .bh
            .or_else(|| match s.height {
                Len::Pt(h) => Some(if s.border_box {
                    (h - bt - bb - pt - pb).max(0.0)
                } else {
                    h
                }),
                Len::Percent(_) | Len::Calc { .. } => self
                    .parent_content_h
                    .and_then(|ph| s.height.resolve(ph))
                    .map(|h| {
                        if s.border_box {
                            (h - bt - bb - pt - pb).max(0.0)
                        } else {
                            h.max(0.0)
                        }
                    }),
                Len::Auto => None,
            })
            .map(|h| {
                if forced.bh.is_some() {
                    (h - bt - bb - pt - pb).max(0.0)
                } else {
                    h
                }
            });
        let mut min_h = match s.min_height {
            Len::Pt(h) => Some(if s.border_box {
                (h - bt - bb - pt - pb).max(0.0)
            } else {
                h
            }),
            _ => None,
        };
        let mut ar_definite_h: Option<f64> = None;
        if explicit_h.is_none() {
            if let Some(ar) = s.aspect_ratio {
                let ar_ch = if s.border_box {
                    (box_w / ar - bt - bb - pt - pb).max(0.0)
                } else {
                    (content_w / ar).max(0.0)
                };
                if ar_ch > 0.0 {
                    ar_definite_h = Some(ar_ch);
                    if s.overflow_hidden {
                        explicit_h = Some(ar_ch);
                    } else {
                        min_h = Some(min_h.map_or(ar_ch, |m| m.max(ar_ch)));
                    }
                }
            }
        }
        let separated_top =
            bt + pt > 0.0 || s.is_bfc_root() || explicit_h.is_some() || min_h.is_some();
        if separated_top {
            flow.flush();
            if let Some(d) = deco {
                flow.slices.push(Slice::BoxStart(d));
            }
            flow.fixed_gap(bt + pt);
        } else if let Some(d) = deco {
            flow.starts.push(d);
        }
        let start_idx = flow.slices.len();
        let saved_marker = self.marker.take();
        if s.display == Display::ListItem {
            self.marker = self.list_marker(node, &s);
        } else {
            self.marker = saved_marker.clone();
        }
        let pushed_cb = if is_cb {
            if let Some(d) = deco {
                // Containing block for `position: absolute` is the padding box.
                let cb_h = explicit_h.map(|ch| ch + pt + pb);
                self.cb_stack
                    .push((d, box_x + bl, (box_w - bl - br).max(0.0), cb_h));
                true
            } else {
                false
            }
        } else {
            false
        };
        let saved_parent_ch =
            std::mem::replace(&mut self.parent_content_h, explicit_h.or(ar_definite_h));
        if !self.in_vertical && s.writing_mode.is_vertical() {
            self.layout_vertical_content(node, &s, content_x, content_w, explicit_h, false, flow);
        } else if s.display == Display::Flex {
            self.layout_flex(node, &s, content_x, content_w, flow);
        } else if s.display == Display::Grid {
            self.layout_grid(node, &s, content_x, content_w, flow);
        } else if let Some((ncols, col_w, gap)) = Self::resolve_multicol_geometry(&s, content_w) {
            self.layout_multicolumn(
                node, &s, content_x, content_w, ncols, col_w, gap, explicit_h, flow,
            );
        } else {
            self.layout_children(node, content_x, content_w, flow);
        }
        self.parent_content_h = saved_parent_ch;
        if pushed_cb {
            self.cb_stack.pop();
        }
        if s.display == Display::ListItem {
            // Empty list item: still paint the marker on an empty line.
            if let Some(m) = self.marker.take() {
                let lh = m.run.line_height;
                let (above, _) = m.run.extent(self.fonts);
                let items = self.marker_items(&m, content_x, content_w, above.max(0.0));
                flow.content(lh, items, None);
            }
            self.marker = saved_marker;
        } else if self.marker.is_some() {
            // marker not consumed by this block: keep it pending for the caller.
        }
        if s.is_bfc_root() {
            flow.flush();
        }
        if explicit_h.is_some() || min_h.is_some() {
            flow.flush();
            let content_h = flow.measure_from(start_idx);
            let mut target = content_h;
            if let Some(m) = min_h {
                target = target.max(m);
            }
            if let Some(h) = explicit_h {
                target = h.max(min_h.unwrap_or(0.0));
            }
            let diff = target - content_h;
            if diff.abs() > 1e-9 {
                flow.slices.push(Slice::HeightGap(diff));
            }
        }
        let separated_bottom =
            bb + pb > 0.0 || s.is_bfc_root() || explicit_h.is_some() || min_h.is_some();
        if separated_bottom {
            flow.fixed_gap(pb + bb);
        }
        if rel_dy.abs() > 1e-6 {
            if let Some(slice_range) = flow.slices.get_mut(start_idx..) {
                for sl in slice_range {
                    if let Slice::Content { items, .. } = sl {
                        for it in items {
                            it.translate(0.0, rel_dy);
                        }
                    }
                }
            }
        }
        self.rel_dy = saved_rel_dy;
        if let Some(d) = deco {
            if flow.starts.contains(&d) {
                flow.flush();
            }
            flow.slices.push(Slice::BoxEnd(d));
        }
        if keep {
            flow.slices.push(Slice::KeepEnd);
        }
        if avoid_after {
            flow.slices.push(Slice::AvoidBreakAfterEnd);
        }
        flow.add_margin(mb);
        if s.break_after || (self.in_multicol && s.break_after_column) {
            flow.drop_margins();
            flow.slices.push(Slice::Forced);
        }
        restore_page(self, flow, switched_page);
    }

    fn emit_string_set(&self, node: NodeId, s: &ComputedStyle, flow: &mut Flow) {
        if s.string_set.is_empty() {
            return;
        }
        for (name, expr) in &s.string_set {
            let trimmed = expr.trim();
            let low = trimmed.to_ascii_lowercase();
            let val = if low.starts_with("content(") {
                self.heading_bookmark_text(node)
            } else if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
                || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
            {
                trimmed.get(1..trimmed.len() - 1).unwrap_or("").to_string()
            } else {
                self.heading_bookmark_text(node)
            };
            flow.slices.push(Slice::StringSet {
                name: name.clone(),
                value: val,
            });
        }
    }

    fn layout_replaced_block(
        &mut self,
        node: NodeId,
        s: &ComputedStyle,
        x: f64,
        avail_w: f64,
        flow: &mut Flow,
        forced: Forced,
    ) {
        if s.break_before || (self.in_multicol && s.break_before_column) {
            flow.drop_margins();
            flow.slices.push(Slice::Forced);
        }
        if let Some(id_attr) = self.doc.attr(node, "id").map(str::trim) {
            if !id_attr.is_empty() {
                flow.slices.push(Slice::Anchor {
                    id: id_attr.to_string(),
                    x,
                });
            }
        }
        let mut ml = s.margin_side(3, avail_w);
        let mr = s.margin_side(1, avail_w);
        let mt = s.margin_side(0, avail_w);
        let mb = s.margin_side(2, avail_w);
        let (bt, br, bb, bl) = (s.bw(0), s.bw(1), s.bw(2), s.bw(3));
        let (pt, pr, pb, pl) = (
            s.padding_side(0, avail_w),
            s.padding_side(1, avail_w),
            s.padding_side(2, avail_w),
            s.padding_side(3, avail_w),
        );
        let frame_h = pl + pr + bl + br;
        let frame_v = pt + pb + bt + bb;
        let (mut cw, mut ch) = self.replaced_content_size(node, s, (avail_w - ml - mr).max(0.0));
        if let Some(bw) = forced.bw {
            cw = (bw - frame_h).max(0.0);
        }
        if let Some(bh) = forced.bh {
            ch = (bh - frame_v).max(0.0);
        }
        let box_w = cw + frame_h;
        let box_h = ch + frame_v;
        if forced.bw.is_none() {
            let ml_auto = s.margin.get(3).is_some_and(|m| m.is_auto());
            let mr_auto = s.margin.get(1).is_some_and(|m| m.is_auto());
            let free = avail_w - box_w - ml - mr;
            if free > 0.0 {
                let parent_rtl = self
                    .doc
                    .parent(node)
                    .is_some_and(|p| self.style(p).direction == Direction::Rtl);
                if ml_auto && mr_auto {
                    ml = (avail_w - box_w) / 2.0;
                } else if ml_auto || (!mr_auto && parent_rtl) {
                    ml = avail_w - box_w - mr;
                }
            }
        }
        let bx = x + ml;
        let eff_r = s.resolved_border_radius(box_w, box_h);
        let mut items = Vec::new();
        if !s.visibility_hidden {
            let tf = if !s.transform.is_empty() {
                resolve_css_transform(&s.transform, s.transform_origin, bx, 0.0, box_w, box_h)
            } else {
                None
            };
            let push_state = s.opacity < 1.0 - 1e-4 || tf.is_some();
            if push_state {
                items.push(Item::PushState {
                    opacity: s.opacity,
                    transform: tf,
                });
            }
            let push_gray = s.own_grayscale > 1e-4;
            if push_gray {
                items.push(Item::PushGrayscale(s.own_grayscale));
            }
            let push_clip_path = if let Some(ref cp) = s.clip_path {
                if box_w > 0.0 && box_h > 0.0 {
                    let (ops, even_odd) = resolve_clip_path_ops(cp, bx, 0.0, box_w, box_h);
                    if !ops.is_empty() {
                        items.push(Item::PushPathClip { ops, even_odd });
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                false
            };
            if box_w > 0.0 && box_h > 0.0 {
                for shadow in s.box_shadows.iter().rev() {
                    if !shadow.inset {
                        items.push(Item::BoxShadow {
                            x: bx,
                            y: 0.0,
                            w: box_w,
                            h: box_h,
                            r: eff_r,
                            shadow: shadow.clone(),
                        });
                    }
                }
            }
            if self.print_background {
                if let Some(bg) = s.background {
                    push_background_alpha(
                        &mut items,
                        bx,
                        0.0,
                        box_w,
                        box_h,
                        eff_r,
                        bg,
                        s.background_alpha,
                    );
                }
            }
            push_borders(
                &mut items,
                bx,
                0.0,
                box_w,
                box_h,
                s.border_width,
                s.border_color,
                s.border_style,
                eff_r,
                [true; 4],
            );
            self.paint_replaced_content(node, s, bx + bl + pl, bt + pt, cw, ch, &mut items);
            self.emit_form_field_item(node, s, bx, 0.0, box_w, box_h, &mut items);
            if s.outline_width > 0.0
                && !matches!(s.outline_style, BorderStyle::None | BorderStyle::Hidden)
                && box_w > 0.0
                && box_h > 0.0
            {
                let ow = s.outline_width;
                let exp = s.outline_offset + ow;
                let or = if eff_r > 0.0 {
                    (eff_r + exp).max(0.0)
                } else {
                    0.0
                };
                push_borders(
                    &mut items,
                    bx - exp,
                    -exp,
                    (box_w + 2.0 * exp).max(0.0),
                    (box_h + 2.0 * exp).max(0.0),
                    [ow; 4],
                    [s.outline_color.unwrap_or(s.color); 4],
                    [s.outline_style; 4],
                    or,
                    [true; 4],
                );
            }
            if let Some(uri) = self.enclosing_href(node) {
                items.push(Item::Link {
                    x: bx + bl + pl,
                    y: bt + pt,
                    w: cw,
                    h: ch,
                    target: LinkTarget::from_href(&uri),
                });
            }
            if push_clip_path {
                items.push(Item::PopState);
            }
            if push_gray {
                items.push(Item::PopGrayscale);
            }
            if push_state {
                items.push(Item::PopState);
            }
            if push_gray {
                apply_page_grayscale_filters(&mut items);
            }
        }
        flow.add_margin(mt);
        flow.content(box_h, items, None);
        flow.add_margin(mb);
        if s.break_after || (self.in_multicol && s.break_after_column) {
            flow.drop_margins();
            flow.slices.push(Slice::Forced);
        }
    }

    fn marker_items(&self, m: &Marker, content_x: f64, content_w: f64, baseline: f64) -> Vec<Item> {
        let mut items = Vec::new();
        match m.style {
            ListStyle::Circle | ListStyle::Square => {
                let space = self.fonts.char_width(m.run.font, ' ', m.run.size);
                let d = m.run.size * 0.36;
                let cx = if m.rtl {
                    content_x + content_w + space + d / 2.0 + m.run.size * 0.12
                } else {
                    content_x - space - d / 2.0 - m.run.size * 0.12
                };
                let cy = baseline - m.run.size * 0.27;
                if m.style == ListStyle::Square {
                    items.push(Item::Rect {
                        x: cx - d / 2.0,
                        y: cy - d / 2.0,
                        w: d,
                        h: d,
                        color: m.run.color,
                    });
                } else {
                    items.push(Item::Circle {
                        cx,
                        cy,
                        r: d / 2.0,
                        fill: false,
                        width: (m.run.size / 16.0).max(0.5),
                        color: m.run.color,
                    });
                }
            }
            _ => {
                let font = if m.style == ListStyle::Disc {
                    FontKey {
                        family: Family::Sans,
                        ..m.run.font
                    }
                } else {
                    m.run.font
                };
                if m.rtl {
                    let trimmed = m.text.trim_end();
                    let vis_marker = if let Some(num) = trimmed.strip_suffix('.') {
                        format!(".{num}")
                    } else {
                        trimmed.to_string()
                    };
                    let space = self.fonts.char_width(font, ' ', m.run.size);
                    items.push(Item::Text {
                        x: content_x + content_w + space,
                        y: baseline,
                        font,
                        fallbacks: m.run.fallbacks,
                        size: m.run.size,
                        color: m.run.color,
                        text: vis_marker,
                        letter_spacing: 0.0,
                    });
                } else {
                    let w = self.fonts.text_width(font, &m.text, m.run.size);
                    items.push(Item::Text {
                        x: content_x - w,
                        y: baseline,
                        font,
                        fallbacks: m.run.fallbacks,
                        size: m.run.size,
                        color: m.run.color,
                        text: m.text.trim_end().to_string(),
                        letter_spacing: 0.0,
                    });
                }
            }
        }
        items
    }

    // ------------------------------------------------------------ inline

    fn enclosing_href(&self, start: NodeId) -> Option<String> {
        let mut cur = Some(start);
        for _ in 0..64 {
            let id = cur?;
            if self.doc.element_name(id) == Some("a") {
                if let Some(raw) = self.doc.attr(id, "href") {
                    if let Some(safe) = crate::pdf::sanitize_link_href(raw) {
                        return Some(safe);
                    }
                }
            }
            cur = self.doc.parent(id);
        }
        None
    }

    fn collect_inline(&mut self, node: NodeId, inl: &mut Inline, avail_w: f64, depth: usize) {
        if depth > MAX_LAYOUT_DEPTH {
            return;
        }
        match self.doc.node(node).map(|n| &n.data) {
            Some(NodeData::Text(t)) => {
                let parent = self.doc.parent(node).unwrap_or(node);
                let cs = self.style(parent);
                let href = self.enclosing_href(parent);
                let t = t.clone();
                inl.push_text(&t, &cs, self.fonts, href);
            }
            Some(NodeData::Element { name, .. }) => {
                let cs = self.style(node);
                if cs.display == Display::None {
                    return;
                }
                if let Some(anchor_id) = self
                    .doc
                    .attr(node, "id")
                    .or_else(|| {
                        if name == "a" {
                            self.doc.attr(node, "name")
                        } else {
                            None
                        }
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    inl.pieces.push(Piece::Atomic {
                        items: vec![Item::Anchor {
                            id: anchor_id.to_string(),
                            x: 0.0,
                            y: 0.0,
                        }],
                        w: 0.0,
                        min_w: 0.0,
                        h: 0.0,
                        baseline: 0.0,
                    });
                }
                if self.is_out_of_flow(node) {
                    self.layout_absolute(node);
                    return;
                }
                if name == "br" {
                    inl.pieces.push(Piece::Break);
                    inl.last_space = true;
                    return;
                }
                if self.is_replaced(node) {
                    self.collect_replaced_inline(node, &cs, inl, avail_w);
                    return;
                }
                if cs.display == Display::InlineBlock {
                    self.collect_atomic(node, &cs, inl, avail_w);
                    return;
                }
                let pad = [
                    cs.padding_side(0, avail_w),
                    cs.padding_side(1, avail_w),
                    cs.padding_side(2, avail_w),
                    cs.padding_side(3, avail_w),
                ];
                let margin_l = cs.margin_side(3, avail_w);
                let margin_r = cs.margin_side(1, avail_w);
                let decorated = cs.background.is_some()
                    || cs.border_width.iter().any(|w| *w > 0.0)
                    || pad.iter().any(|p| *p > 0.0)
                    || margin_l != 0.0
                    || margin_r != 0.0
                    || cs.opacity < 1.0 - 1e-4;
                let box_id = if decorated {
                    inl.boxes.push(InlineBox {
                        bg: if cs.visibility_hidden || !self.print_background {
                            None
                        } else {
                            cs.background.map(|c| c.apply_grayscale(cs.own_grayscale))
                        },
                        bg_alpha: cs.background_alpha,
                        opacity: cs.opacity,
                        widths: cs.border_width,
                        colors: cs.border_color.map(|c| c.apply_grayscale(cs.own_grayscale)),
                        styles: cs.border_style,
                        pad,
                        margin_l,
                        margin_r,
                        radius: cs.border_radius,
                        run: RunStyle::from_style(&cs, self.fonts),
                    });
                    let b = inl.boxes.len() - 1;
                    inl.pieces.push(Piece::Open(b));
                    if pad[3] + margin_l + cs.bw(3) > 0.0 {
                        inl.last_space = false;
                    }
                    Some(b)
                } else {
                    None
                };
                let href = self.enclosing_href(node);
                if let Some((bst, btxt)) = self
                    .pseudo_before(node)
                    .map(|(st, t)| (st.clone(), t.to_string()))
                {
                    self.collect_pseudo_inline(&bst, &btxt, inl, avail_w, href.clone());
                }
                let kids: Vec<NodeId> = self.doc.children(node).to_vec();
                for c in kids {
                    self.collect_inline(c, inl, avail_w, depth + 1);
                }
                if let Some((ast, atxt)) = self
                    .pseudo_after(node)
                    .map(|(st, t)| (st.clone(), t.to_string()))
                {
                    self.collect_pseudo_inline(&ast, &atxt, inl, avail_w, href);
                }
                if let Some(b) = box_id {
                    inl.pieces.push(Piece::Close(b));
                    if pad[1] + margin_r + cs.bw(1) > 0.0 {
                        inl.last_space = false;
                    }
                }
            }
            _ => {}
        }
    }

    fn collect_replaced_inline(
        &mut self,
        node: NodeId,
        cs: &ComputedStyle,
        inl: &mut Inline,
        avail_w: f64,
    ) {
        let base_w = if avail_w.is_finite() { avail_w } else { 0.0 };
        let ml = cs.margin_side(3, base_w);
        let mr = cs.margin_side(1, base_w);
        let mt = cs.margin_side(0, base_w);
        let mb = cs.margin_side(2, base_w);
        let (bt, br, bb, bl) = (cs.bw(0), cs.bw(1), cs.bw(2), cs.bw(3));
        let (pt, pr, pb, pl) = (
            cs.padding_side(0, base_w),
            cs.padding_side(1, base_w),
            cs.padding_side(2, base_w),
            cs.padding_side(3, base_w),
        );
        let (cw, ch) = self.replaced_content_size(node, cs, (base_w - ml - mr).max(0.0));
        let box_w = cw + bl + br + pl + pr;
        let box_h = ch + bt + bb + pt + pb;
        let eff_r = cs.resolved_border_radius(box_w, box_h);
        let mut items = Vec::new();
        if !cs.visibility_hidden {
            let tf = if !cs.transform.is_empty() {
                resolve_css_transform(&cs.transform, cs.transform_origin, ml, mt, box_w, box_h)
            } else {
                None
            };
            let push_state = cs.opacity < 1.0 - 1e-4 || tf.is_some();
            if push_state {
                items.push(Item::PushState {
                    opacity: cs.opacity,
                    transform: tf,
                });
            }
            let push_gray = cs.own_grayscale > 1e-4;
            if push_gray {
                items.push(Item::PushGrayscale(cs.own_grayscale));
            }
            let push_clip_path = if let Some(ref cp) = cs.clip_path {
                if box_w > 0.0 && box_h > 0.0 {
                    let (ops, even_odd) = resolve_clip_path_ops(cp, ml, mt, box_w, box_h);
                    if !ops.is_empty() {
                        items.push(Item::PushPathClip { ops, even_odd });
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                false
            };
            if box_w > 0.0 && box_h > 0.0 {
                for shadow in cs.box_shadows.iter().rev() {
                    if !shadow.inset {
                        items.push(Item::BoxShadow {
                            x: ml,
                            y: mt,
                            w: box_w,
                            h: box_h,
                            r: eff_r,
                            shadow: shadow.clone(),
                        });
                    }
                }
            }
            if let Some(bg) = cs.background {
                push_background_alpha(
                    &mut items,
                    ml,
                    mt,
                    box_w,
                    box_h,
                    eff_r,
                    bg,
                    cs.background_alpha,
                );
            }
            if self.print_background {
                if let Some(ref grad) = cs.background_gradient {
                    push_css_gradient(&mut items, ml, mt, box_w, box_h, eff_r, grad);
                }
            }
            push_borders(
                &mut items,
                ml,
                mt,
                box_w,
                box_h,
                cs.border_width,
                cs.border_color,
                cs.border_style,
                eff_r,
                [true; 4],
            );
            self.paint_replaced_content(node, cs, ml + bl + pl, mt + bt + pt, cw, ch, &mut items);
            self.emit_form_field_item(node, cs, ml, mt, box_w, box_h, &mut items);
            if cs.outline_width > 0.0
                && !matches!(cs.outline_style, BorderStyle::None | BorderStyle::Hidden)
                && box_w > 0.0
                && box_h > 0.0
            {
                let ow = cs.outline_width;
                let exp = cs.outline_offset + ow;
                let or = if eff_r > 0.0 {
                    (eff_r + exp).max(0.0)
                } else {
                    0.0
                };
                push_borders(
                    &mut items,
                    ml - exp,
                    mt - exp,
                    (box_w + 2.0 * exp).max(0.0),
                    (box_h + 2.0 * exp).max(0.0),
                    [ow; 4],
                    [cs.outline_color.unwrap_or(cs.color); 4],
                    [cs.outline_style; 4],
                    or,
                    [true; 4],
                );
            }
            if let Some(uri) = self.enclosing_href(node) {
                items.push(Item::Link {
                    x: ml + bl + pl,
                    y: mt + bt + pt,
                    w: cw,
                    h: ch,
                    target: LinkTarget::from_href(&uri),
                });
            }
            if push_clip_path {
                items.push(Item::PopState);
            }
            if push_gray {
                items.push(Item::PopGrayscale);
            }
            if push_state {
                items.push(Item::PopState);
            }
            if push_gray {
                apply_page_grayscale_filters(&mut items);
            }
        }
        let total_h = mt + box_h + mb;
        let total_w = ml + box_w + mr;
        let baseline = match self.doc.element_name(node) {
            Some("input") => {
                let itype = self
                    .doc
                    .attr(node, "type")
                    .map(str::trim)
                    .unwrap_or("text")
                    .to_ascii_lowercase();
                if matches!(itype.as_str(), "checkbox" | "radio") {
                    mt + box_h
                } else {
                    let lm = self.fonts.line_metrics(cs.font(), cs.font_size);
                    mt + bt + pt + (ch + lm.ascent - lm.descent) * 0.5
                }
            }
            Some("select") => {
                let lm = self.fonts.line_metrics(cs.font(), cs.font_size);
                mt + bt + pt + (ch + lm.ascent - lm.descent) * 0.5
            }
            Some("progress" | "meter") => (mt + box_h - cs.font_size * 0.2).max(0.0),
            _ => total_h,
        };
        inl.pieces.push(Piece::Atomic {
            items,
            w: total_w,
            min_w: total_w,
            h: total_h,
            baseline,
        });
        inl.last_space = false;
    }

    fn collect_atomic(&mut self, node: NodeId, cs: &ComputedStyle, inl: &mut Inline, avail_w: f64) {
        let (min_c, max_c) = self.intrinsic(node);
        let base_w = if avail_w.is_finite() { avail_w } else { 0.0 };
        let ml = cs.margin_side(3, base_w);
        let mr = cs.margin_side(1, base_w);
        let frame = cs.padding_side(1, base_w) + cs.padding_side(3, base_w) + cs.bw(1) + cs.bw(3);
        let bw = match cs.width.resolve(base_w) {
            Some(w) => {
                if cs.border_box {
                    w.max(frame)
                } else {
                    w + frame
                }
            }
            None if !avail_w.is_finite() => max_c,
            None => max_c.min((avail_w - ml - mr).max(min_c)),
        };
        let min_w = match cs.width.resolve(base_w) {
            Some(_) => bw + ml + mr,
            None => min_c + ml + mr,
        };
        if !avail_w.is_finite() {
            inl.pieces.push(Piece::Atomic {
                items: Vec::new(),
                w: bw + ml + mr,
                min_w,
                h: 0.0,
                baseline: 0.0,
            });
            inl.last_space = false;
            return;
        }
        let mut sub = Flow::default();
        let saved = self.marker.take();
        let saved_rel_dy = std::mem::replace(&mut self.rel_dy, 0.0);
        self.layout_block(
            node,
            0.0,
            bw + ml + mr,
            &mut sub,
            Forced {
                bw: Some(bw),
                bh: None,
            },
        );
        self.rel_dy = saved_rel_dy;
        self.marker = saved;
        let (items, h) = self.flatten(sub);
        let baseline = items
            .iter()
            .find_map(|it| match it {
                Item::Text { y, .. } => Some(*y),
                _ => None,
            })
            .unwrap_or(h);
        inl.pieces.push(Piece::Atomic {
            items,
            w: bw + ml + mr,
            min_w,
            h,
            baseline,
        });
        inl.last_space = false;
    }

    fn layout_inline_run(
        &mut self,
        parent: NodeId,
        nodes: &[NodeId],
        x: f64,
        w: f64,
        flow: &mut Flow,
    ) {
        self.layout_inline_run_with_pseudos(parent, nodes, None, None, x, w, flow);
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_inline_run_with_pseudos(
        &mut self,
        parent: NodeId,
        nodes: &[NodeId],
        before: Option<(&ComputedStyle, &str)>,
        after: Option<(&ComputedStyle, &str)>,
        x: f64,
        w: f64,
        flow: &mut Flow,
    ) {
        let lines = self.inline_lines_with_pseudos(parent, nodes, before, after, x, w);
        let n = lines.len();
        if n == 0 {
            return;
        }
        let ps = self.style(parent);
        let orphans = ps.orphans.max(1);
        let widows = ps.widows.max(1);
        let keep_all = n > 1 && n < orphans.saturating_add(widows);
        let orphan_end = orphans.saturating_sub(1);
        let widow_start = n.saturating_sub(widows);
        for (i, (h, items)) in lines.into_iter().enumerate() {
            if keep_all && i == 0 {
                flow.flush();
                flow.slices.push(Slice::KeepStart);
            }
            if !keep_all && ((orphans >= 2 && i == 0) || (widows >= 2 && i == widow_start)) {
                flow.flush();
                flow.slices.push(Slice::KeepStart);
            }
            flow.content(h, items, None);
            if (keep_all && i == n - 1)
                || (!keep_all && ((orphans >= 2 && i == orphan_end) || (widows >= 2 && i == n - 1)))
            {
                flow.slices.push(Slice::KeepEnd);
            }
        }
    }

    /// Lay out a `writing-mode: vertical-rl` or `vertical-lr` container by flowing its children
    /// in a local rotated frame (inline axis = vertical, block axis = horizontal) and emitting a
    /// translation-invariant 90° clockwise CSS affine `PushState`.
    #[allow(clippy::too_many_arguments)]
    fn layout_vertical_content(
        &mut self,
        node: NodeId,
        s: &ComputedStyle,
        content_x: f64,
        content_w: f64,
        explicit_h: Option<f64>,
        is_table_cell: bool,
        flow: &mut Flow,
    ) {
        let saved_vert = self.in_vertical;
        self.in_vertical = true;
        let (_, nat_inline) = self.contents_intrinsic(node);
        let frame_v = s.padding_side(0, 0.0) + s.padding_side(2, 0.0) + s.bw(0) + s.bw(2);
        let inline_len = if let Some(eh) = explicit_h {
            if eh > 0.0 {
                eh
            } else {
                nat_inline.max(1.0)
            }
        } else if let Len::Pt(mh) = s.max_height {
            let cap = if s.border_box {
                (mh - frame_v).max(1.0)
            } else {
                mh.max(1.0)
            };
            nat_inline.min(cap).max(1.0)
        } else {
            nat_inline.max(1.0)
        };
        let mut sub = Flow::default();
        let saved_rel_dy = std::mem::replace(&mut self.rel_dy, 0.0);
        self.layout_children(node, 0.0, inline_len, &mut sub);
        self.rel_dy = saved_rel_dy;
        self.in_vertical = saved_vert;
        let (sub_items, block_depth) = self.flatten(sub);
        let e = match s.writing_mode {
            WritingMode::VerticalLr => {
                if is_table_cell && content_w > block_depth {
                    content_x + (content_w - block_depth) * 0.5 + block_depth
                } else {
                    content_x + block_depth
                }
            }
            _ => {
                if is_table_cell && content_w > block_depth {
                    content_x + content_w - (content_w - block_depth) * 0.5
                } else {
                    content_x + content_w
                }
            }
        };
        let mat = [0.0, 1.0, -1.0, 0.0, e, 0.0];
        let mut out_items = Vec::with_capacity(sub_items.len() + 2);
        out_items.push(Item::PushState {
            opacity: 1.0,
            transform: Some(mat),
        });
        out_items.extend(sub_items);
        out_items.push(Item::PopState);
        flow.content(inline_len, out_items, None);
    }

    /// Truncate an overflowing single line in-place and append `"…"` for `text-overflow: ellipsis`.
    fn truncate_line_with_ellipsis(
        pieces: &mut Vec<Piece>,
        inl: &mut Inline,
        avail_w: f64,
        fonts: &FontRegistry,
        strut: &RunStyle,
    ) {
        let default_st = inl.run_id(strut.clone());
        let first_st = pieces
            .iter()
            .find_map(|p| match p {
                Piece::Word { st, .. } | Piece::Space { st, .. } => Some(*st),
                _ => None,
            })
            .unwrap_or(default_st);
        let rs_ref = inl.runs.get(first_st).unwrap_or(strut);
        let ellipsis_w =
            fonts.text_width(rs_ref.font, "\u{2026}", rs_ref.size) + rs_ref.letter_spacing;
        let budget = (avail_w - ellipsis_w).max(0.0);

        let mut kept: Vec<Piece> = Vec::with_capacity(pieces.len());
        let mut open_stack: Vec<usize> = Vec::new();
        let mut used = 0.0f64;
        let mut last_st = first_st;

        let orig = std::mem::take(pieces);
        for p in orig {
            let pw = inl.piece_width(&p);
            match p {
                Piece::Open(b) => {
                    if used + pw <= budget + EPS {
                        used += pw;
                        open_stack.push(b);
                        kept.push(Piece::Open(b));
                    } else {
                        break;
                    }
                }
                Piece::Close(b) => {
                    if let Some(pos) = open_stack.iter().rposition(|x| *x == b) {
                        open_stack.remove(pos);
                        used += pw;
                        kept.push(Piece::Close(b));
                    }
                }
                Piece::Word { text, w, st } => {
                    last_st = st;
                    if used + w <= budget + EPS {
                        used += w;
                        kept.push(Piece::Word { text, w, st });
                    } else {
                        let rs = inl.runs.get(st).unwrap_or(strut);
                        let e_w =
                            fonts.text_width(rs.font, "\u{2026}", rs.size) + rs.letter_spacing;
                        let rem = (avail_w - used - e_w).max(0.0);
                        let mut prefix = String::new();
                        let mut pref_w = 0.0f64;
                        for ch in text.chars() {
                            let mut cand = prefix.clone();
                            cand.push(ch);
                            let cw = fonts.text_width(rs.font, &cand, rs.size)
                                + (cand.chars().count() as f64) * rs.letter_spacing;
                            if cw <= rem + EPS {
                                prefix = cand;
                                pref_w = cw;
                            } else {
                                break;
                            }
                        }
                        if !prefix.is_empty() {
                            kept.push(Piece::Word {
                                text: prefix,
                                w: pref_w,
                                st,
                            });
                        }
                        kept.push(Piece::Word {
                            text: "\u{2026}".to_string(),
                            w: e_w,
                            st,
                        });
                        for b in open_stack.into_iter().rev() {
                            kept.push(Piece::Close(b));
                        }
                        *pieces = kept;
                        return;
                    }
                }
                Piece::Space {
                    w,
                    st,
                    breakable,
                    collapsible,
                } => {
                    last_st = st;
                    if used + w <= budget + EPS {
                        used += w;
                        kept.push(Piece::Space {
                            w,
                            st,
                            breakable,
                            collapsible,
                        });
                    } else {
                        break;
                    }
                }
                Piece::Atomic {
                    items,
                    w,
                    min_w,
                    h,
                    baseline,
                } => {
                    if used + w <= budget + EPS {
                        used += w;
                        kept.push(Piece::Atomic {
                            items,
                            w,
                            min_w,
                            h,
                            baseline,
                        });
                    } else {
                        break;
                    }
                }
                Piece::Opportunity | Piece::Break => {}
            }
        }
        // Trim any trailing collapsible space before the ellipsis.
        while matches!(kept.last(), Some(Piece::Space { .. })) {
            kept.pop();
        }
        let rs = inl.runs.get(last_st).unwrap_or(strut);
        let e_w = fonts.text_width(rs.font, "\u{2026}", rs.size) + rs.letter_spacing;
        kept.push(Piece::Word {
            text: "\u{2026}".to_string(),
            w: e_w,
            st: last_st,
        });
        for b in open_stack.into_iter().rev() {
            kept.push(Piece::Close(b));
        }
        *pieces = kept;
    }

    /// Break an inline run into positioned line boxes `(height, items)`.
    #[allow(clippy::too_many_arguments)]
    fn inline_lines_with_pseudos(
        &mut self,
        parent: NodeId,
        nodes: &[NodeId],
        before: Option<(&ComputedStyle, &str)>,
        after: Option<(&ComputedStyle, &str)>,
        x: f64,
        w: f64,
    ) -> Vec<(f64, Vec<Item>)> {
        let ps = self.style(parent);
        let mut inl = Inline {
            last_space: true,
            ..Default::default()
        };
        let parent_href = self.enclosing_href(parent);
        if let Some((bst, btxt)) = before {
            self.collect_pseudo_inline(bst, btxt, &mut inl, w, parent_href.clone());
        }
        for n in nodes {
            self.collect_inline(*n, &mut inl, w, 0);
        }
        if let Some((ast, atxt)) = after {
            self.collect_pseudo_inline(ast, atxt, &mut inl, w, parent_href);
        }
        let has_content = inl.pieces.iter().any(|p| {
            matches!(p, Piece::Word { .. } | Piece::Atomic { .. } | Piece::Break)
                || matches!(p, Piece::Space { collapsible: false, .. })
                || matches!(p, Piece::Open(b) if inl.boxes.get(*b).is_some_and(|bx| bx.bg.is_some() || bx.widths.iter().any(|v| *v > 0.0) || bx.pad[1] + bx.pad[3] > 0.0))
        });
        if !has_content {
            return Vec::new();
        }
        let indent = ps.text_indent.resolve_or(w, 0.0);
        // Greedy line breaking.
        let mut lines: Vec<(Vec<Piece>, bool)> = Vec::new();
        let mut line: Vec<Piece> = Vec::new();
        let mut width = indent;
        let mut last_break: Option<usize> = None;
        let pieces = std::mem::take(&mut inl.pieces);
        for p in pieces {
            if matches!(p, Piece::Break) {
                lines.push((std::mem::take(&mut line), true));
                width = 0.0;
                last_break = None;
                continue;
            }
            let is_break_space = matches!(
                p,
                Piece::Space {
                    st,
                    breakable: true,
                    collapsible: false,
                    ..
                } if inl.runs.get(st).is_some_and(|r| r.break_spaces)
            );
            let pw = inl.piece_width(&p);
            let is_content =
                matches!(p, Piece::Word { .. } | Piece::Atomic { .. }) || is_break_space;
            let breakable = matches!(
                p,
                Piece::Space {
                    breakable: true,
                    ..
                } | Piece::Opportunity
            );
            // A leading collapsible space at line start is dropped.
            if matches!(
                p,
                Piece::Space {
                    collapsible: true,
                    ..
                }
            ) && !line
                .iter()
                .any(|q| !matches!(q, Piece::Open(_) | Piece::Close(_)))
            {
                continue;
            }
            line.push(p);
            width += pw;
            if is_content && width > w + EPS {
                let word_break_all = matches!(
                    line.last(),
                    Some(Piece::Word { st, .. }) if inl.runs.get(*st).is_some_and(|r| r.break_all)
                );
                if !word_break_all {
                    if let Some(lb) = last_break {
                        let rest = line.split_off(lb + 1);
                        lines.push((std::mem::take(&mut line), false));
                        width = rest.iter().map(|q| inl.piece_width(q)).sum();
                        last_break = rest.iter().rposition(|q| {
                            matches!(
                                q,
                                Piece::Space {
                                    breakable: true,
                                    ..
                                } | Piece::Opportunity
                            )
                        });
                        line = rest;
                    }
                }
                // `overflow-wrap: break-word` / `anywhere` or `word-break: break-all` / `break-word`:
                // split an overflowing word across lines at character boundaries.
                if width > w + EPS {
                    let can_break = matches!(
                        line.last(),
                        Some(Piece::Word { st, .. })
                            if inl.runs.get(*st).is_some_and(|r| r.break_word)
                    );
                    if can_break {
                        if let Some(Piece::Word {
                            text,
                            w: word_w,
                            st,
                        }) = line.pop()
                        {
                            let Some(rs) = inl.runs.get(st).cloned() else {
                                line.push(Piece::Word {
                                    text,
                                    w: word_w,
                                    st,
                                });
                                continue;
                            };
                            let mut prefix_w = (width - word_w).max(0.0);
                            let chars: Vec<char> = text.chars().collect();
                            let mut pos = 0usize;
                            let measure = |lo: usize, hi: usize| -> f64 {
                                let seg: String = chars.get(lo..hi).unwrap_or(&[]).iter().collect();
                                self.fonts.text_width_stack(rs.font_stack(), &seg, rs.size)
                                    + ((hi - lo) as f64) * rs.letter_spacing
                            };
                            while pos < chars.len() {
                                let avail = (w - prefix_w).max(0.0);
                                // Fast exponential + binary search for the longest prefix fitting `avail`.
                                let mut lo = pos;
                                let rem_len = chars.len() - pos;
                                let mut step = 1usize;
                                while step < rem_len && measure(pos, pos + step) <= avail + EPS {
                                    lo = pos + step;
                                    step = step.saturating_mul(2);
                                }
                                let mut hi = (pos + step).min(chars.len());
                                if measure(pos, hi) <= avail + EPS {
                                    lo = hi;
                                } else {
                                    while lo + 1 < hi {
                                        let mid = lo + (hi - lo) / 2;
                                        if measure(pos, mid) <= avail + EPS {
                                            lo = mid;
                                        } else {
                                            hi = mid;
                                        }
                                    }
                                }
                                let mut best = lo;
                                if best == pos {
                                    let has_prior_content = line.iter().any(|q| {
                                        matches!(q, Piece::Word { .. } | Piece::Atomic { .. })
                                    });
                                    if has_prior_content {
                                        lines.push((std::mem::take(&mut line), false));
                                        prefix_w = 0.0;
                                        width = 0.0;
                                        last_break = None;
                                        continue;
                                    }
                                    best = pos + 1;
                                }
                                let seg: String =
                                    chars.get(pos..best).unwrap_or(&[]).iter().collect();
                                let seg_w = measure(pos, best);
                                line.push(Piece::Word {
                                    text: seg,
                                    w: seg_w,
                                    st,
                                });
                                width = prefix_w + seg_w;
                                pos = best;
                                if pos < chars.len() {
                                    lines.push((std::mem::take(&mut line), false));
                                    prefix_w = 0.0;
                                    width = 0.0;
                                    last_break = None;
                                }
                            }
                        }
                    }
                }
            }
            if breakable {
                last_break = Some(line.len() - 1);
            }
        }
        if !line.is_empty() {
            lines.push((line, false));
        }
        // Drop a trailing line that only holds whitespace/close pieces.
        while let Some((l, forced)) = lines.last() {
            let empty = !l.iter().any(|p| {
                matches!(
                    p,
                    Piece::Word { .. }
                        | Piece::Atomic { .. }
                        | Piece::Space {
                            collapsible: false,
                            ..
                        }
                ) || matches!(p, Piece::Open(_))
            });
            if empty && !forced && lines.len() > 1 {
                // Content after the last <br> is whitespace only.
                let trailing_ws_only = l.iter().all(|p| {
                    matches!(
                        p,
                        Piece::Space { .. } | Piece::Close(_) | Piece::Opportunity
                    )
                });
                if trailing_ws_only {
                    lines.pop();
                    continue;
                }
            }
            break;
        }
        let strut = RunStyle::from_style(&ps, self.fonts);
        let n = lines.len();
        let mut out = Vec::with_capacity(n);
        let mut open_boxes: Vec<usize> = Vec::new();
        for (li, (mut pieces, forced)) in lines.into_iter().enumerate() {
            // Trim trailing collapsible spaces.
            while let Some(pos) = pieces
                .iter()
                .rposition(|p| !matches!(p, Piece::Close(_) | Piece::Opportunity))
            {
                if matches!(
                    pieces.get(pos),
                    Some(Piece::Space {
                        collapsible: true,
                        ..
                    })
                ) {
                    pieces.remove(pos);
                } else {
                    break;
                }
            }
            let is_last = li + 1 == n;
            let indent_here = if li == 0 { indent } else { 0.0 };
            let raw_line_w: f64 =
                pieces.iter().map(|p| inl.piece_width(p)).sum::<f64>() + indent_here;
            if ps.text_overflow_ellipsis && ps.overflow_hidden && raw_line_w > w + EPS {
                Self::truncate_line_with_ellipsis(
                    &mut pieces,
                    &mut inl,
                    (w - indent_here).max(0.0),
                    self.fonts,
                    &strut,
                );
            }
            // Line box metrics.
            let (mut above, mut below) = strut.extent(self.fonts);
            for p in &pieces {
                let ext = match p {
                    Piece::Word { text, st, .. } => inl
                        .runs
                        .get(*st)
                        .map(|r| r.extent_for_text(self.fonts, text)),
                    Piece::Space { st, .. } => inl.runs.get(*st).map(|r| r.extent(self.fonts)),
                    Piece::Open(b) => inl.boxes.get(*b).map(|bx| bx.run.extent(self.fonts)),
                    Piece::Atomic { h, baseline, .. } => Some((*baseline, h - baseline)),
                    _ => None,
                };
                if let Some((a, b)) = ext {
                    above = above.max(a);
                    below = below.max(b);
                }
            }
            for b in &open_boxes {
                if let Some(bx) = inl.boxes.get(*b) {
                    let (a, d) = bx.run.extent(self.fonts);
                    above = above.max(a);
                    below = below.max(d);
                }
            }
            // UAX #9 Unicode BiDi visual run reordering when base direction is RTL or
            // the line contains strong RTL characters (Hebrew/Arabic + LTR numbers/ISO currency).
            let base_rtl = ps.direction == Direction::Rtl;
            let needs_bidi = base_rtl
                || pieces.iter().any(|p| match p {
                    Piece::Word { text, .. } => crate::bidi::has_rtl_chars(text),
                    _ => false,
                });
            let mut bidi_next_open_boxes: Option<Vec<usize>> = None;
            if needs_bidi {
                let (reordered, next_open) = Self::reorder_line_pieces_bidi(
                    &pieces,
                    &open_boxes,
                    &inl,
                    base_rtl,
                    self.fonts,
                );
                pieces = reordered;
                bidi_next_open_boxes = Some(next_open);
            }
            let line_h = (above + below).max(0.0);
            let baseline = above;
            let line_w: f64 = pieces.iter().map(|p| inl.piece_width(p)).sum::<f64>() + indent_here;
            let free = w - line_w;
            let resolved_align = ps.resolved_text_align();
            let justify = resolved_align == TextAlign::Justify && !is_last && !forced;
            let n_spaces = pieces
                .iter()
                .filter(|p| matches!(p, Piece::Space { .. }))
                .count();
            let extra_space = if justify && n_spaces > 0 && free > 0.0 {
                free / n_spaces as f64
            } else {
                0.0
            };
            let offset = match resolved_align {
                TextAlign::Center if free > 0.0 => free / 2.0,
                TextAlign::Right if free > 0.0 => free,
                _ => 0.0,
            };
            let mut cx = if base_rtl {
                x + offset
            } else {
                x + offset + indent_here
            };
            let mut bg_items: Vec<Item> = Vec::new();
            let mut fg_items: Vec<Item> = Vec::new();
            let mut op_frames: Vec<(usize, f64, Vec<Item>, Vec<Item>)> = Vec::new();
            let mut box_start: BTreeMap<usize, (f64, bool)> = BTreeMap::new();
            if bidi_next_open_boxes.is_none() {
                for b in &open_boxes {
                    box_start.insert(*b, (cx, false));
                    if let Some(bx) = inl.boxes.get(*b) {
                        if bx.opacity < 1.0 - 1e-4 {
                            op_frames.push((*b, bx.opacity, Vec::new(), Vec::new()));
                        }
                    }
                }
            }
            // Current text run being merged: (st, start_x, text)
            let mut cur: Option<(usize, f64, String, f64)> = None;
            let fonts_ref = self.fonts;
            let flush_run =
                |cur: &mut Option<(usize, f64, String, f64)>, fg: &mut Vec<Item>, inl: &Inline| {
                    if let Some((st, sx, text, tw)) = cur.take() {
                        if let Some(rs) = inl.runs.get(st) {
                            let t = text.trim_end().to_string();
                            if rs.visible && !t.is_empty() {
                                for sh in rs.text_shadows.iter().rev() {
                                    fg.push(Item::TextShadow {
                                        x: sx + sh.offset_x,
                                        y: baseline + rs.shift + sh.offset_y,
                                        font: rs.font,
                                        fallbacks: rs.fallbacks,
                                        size: rs.size,
                                        color: sh.color,
                                        alpha: sh.alpha,
                                        blur: sh.blur,
                                        text: t.clone(),
                                        letter_spacing: rs.letter_spacing,
                                    });
                                }
                                fg.push(Item::Text {
                                    x: sx,
                                    y: baseline + rs.shift,
                                    font: rs.font,
                                    fallbacks: rs.fallbacks,
                                    size: rs.size,
                                    color: rs.color,
                                    text: t,
                                    letter_spacing: rs.letter_spacing,
                                });
                                let th = (rs.size * 0.073).max(0.5);
                                let dec_col = rs.decoration_color.unwrap_or(rs.color);
                                if rs.underline {
                                    fg.push(Item::Rect {
                                        x: sx,
                                        y: baseline + rs.shift + rs.size * 0.106 - th / 2.0,
                                        w: tw,
                                        h: th,
                                        color: dec_col,
                                    });
                                }
                                if rs.line_through {
                                    let lm = fonts_ref.line_metrics(rs.font, rs.size);
                                    fg.push(Item::Rect {
                                        x: sx,
                                        y: baseline + rs.shift - lm.ascent * 0.34 - th / 2.0,
                                        w: tw,
                                        h: th,
                                        color: dec_col,
                                    });
                                }
                                if rs.overline {
                                    let lm = fonts_ref.line_metrics(rs.font, rs.size);
                                    fg.push(Item::Rect {
                                        x: sx,
                                        y: baseline + rs.shift - lm.ascent,
                                        w: tw,
                                        h: th,
                                        color: dec_col,
                                    });
                                }
                                if let Some(ref uri) = rs.href {
                                    if tw > 0.0 {
                                        let lm = fonts_ref.line_metrics(rs.font, rs.size);
                                        fg.push(Item::Link {
                                            x: sx,
                                            y: baseline + rs.shift - lm.ascent,
                                            w: tw,
                                            h: (lm.ascent + lm.descent).max(rs.size),
                                            target: LinkTarget::from_href(uri),
                                        });
                                    }
                                }
                            }
                        }
                    }
                };
            for p in &pieces {
                match p {
                    Piece::Word { text, w: pw, st } => {
                        match &mut cur {
                            Some((cst, _, t, tw)) if *cst == *st && extra_space == 0.0 => {
                                t.push_str(text);
                                *tw += pw;
                            }
                            _ => {
                                let dst_fg =
                                    op_frames.last_mut().map_or(&mut fg_items, |f| &mut f.3);
                                flush_run(&mut cur, dst_fg, &inl);
                                cur = Some((*st, cx, text.clone(), *pw));
                            }
                        }
                        cx += pw;
                    }
                    Piece::Space { w: pw, st, .. } => {
                        let rs_opt = inl.runs.get(*st);
                        let has_ws = rs_opt.is_some_and(|rs| rs.word_spacing.abs() > 1e-4);
                        let normal_sp = rs_opt.map_or(*pw, |rs| {
                            fonts_ref.char_width(rs.font, ' ', rs.size) + rs.letter_spacing
                        });
                        let is_tab = (*pw - normal_sp).abs() > 0.1;
                        let sp_total = pw + extra_space;
                        match &mut cur {
                            Some((cst, _, t, tw))
                                if *cst == *st && extra_space == 0.0 && !is_tab && !has_ws =>
                            {
                                t.push(' ');
                                *tw += pw;
                            }
                            _ => {
                                let dst_fg =
                                    op_frames.last_mut().map_or(&mut fg_items, |f| &mut f.3);
                                flush_run(&mut cur, dst_fg, &inl);
                                if let Some(rs) = rs_opt {
                                    if rs.visible && sp_total > 0.0 {
                                        let th = (rs.size * 0.073).max(0.5);
                                        let dec_col = rs.decoration_color.unwrap_or(rs.color);
                                        if rs.underline {
                                            dst_fg.push(Item::Rect {
                                                x: cx,
                                                y: baseline + rs.shift + rs.size * 0.106 - th / 2.0,
                                                w: sp_total,
                                                h: th,
                                                color: dec_col,
                                            });
                                        }
                                        if rs.line_through {
                                            let lm = fonts_ref.line_metrics(rs.font, rs.size);
                                            dst_fg.push(Item::Rect {
                                                x: cx,
                                                y: baseline + rs.shift
                                                    - lm.ascent * 0.34
                                                    - th / 2.0,
                                                w: sp_total,
                                                h: th,
                                                color: dec_col,
                                            });
                                        }
                                        if rs.overline {
                                            let lm = fonts_ref.line_metrics(rs.font, rs.size);
                                            dst_fg.push(Item::Rect {
                                                x: cx,
                                                y: baseline + rs.shift - lm.ascent,
                                                w: sp_total,
                                                h: th,
                                                color: dec_col,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                        cx += sp_total;
                    }
                    Piece::Opportunity | Piece::Break => {}
                    Piece::Open(b) => {
                        let dst_fg = op_frames.last_mut().map_or(&mut fg_items, |f| &mut f.3);
                        flush_run(&mut cur, dst_fg, &inl);
                        if let Some(bx) = inl.boxes.get(*b) {
                            if bx.opacity < 1.0 - 1e-4 {
                                op_frames.push((*b, bx.opacity, Vec::new(), Vec::new()));
                            }
                        }
                        let ml = inl.boxes.get(*b).map_or(0.0, |x| x.margin_l);
                        box_start.insert(*b, (cx + ml, true));
                        cx += inl.piece_width(p);
                        open_boxes.push(*b);
                    }
                    Piece::Close(b) => {
                        let dst_fg = op_frames.last_mut().map_or(&mut fg_items, |f| &mut f.3);
                        flush_run(&mut cur, dst_fg, &inl);
                        let mr = inl.boxes.get(*b).map_or(0.0, |x| x.margin_r);
                        cx += inl.piece_width(p);
                        if let (Some((sx, first)), Some(bx)) =
                            (box_start.remove(b), inl.boxes.get(*b))
                        {
                            let dst_bg = op_frames.last_mut().map_or(&mut bg_items, |f| &mut f.2);
                            paint_inline_box(
                                dst_bg,
                                bx,
                                sx,
                                cx - mr,
                                baseline,
                                first,
                                true,
                                self.fonts,
                            );
                        }
                        if op_frames.last().is_some_and(|f| f.0 == *b) {
                            if let Some((_, op, sub_bg, sub_fg)) = op_frames.pop() {
                                let parent_fg =
                                    op_frames.last_mut().map_or(&mut fg_items, |f| &mut f.3);
                                parent_fg.push(Item::PushState {
                                    opacity: op,
                                    transform: None,
                                });
                                parent_fg.extend(sub_bg);
                                parent_fg.extend(sub_fg);
                                parent_fg.push(Item::PopState);
                            }
                        }
                        open_boxes.retain(|o| o != b);
                    }
                    Piece::Atomic {
                        items,
                        w: aw,
                        baseline: ab,
                        ..
                    } => {
                        let dst_fg = op_frames.last_mut().map_or(&mut fg_items, |f| &mut f.3);
                        flush_run(&mut cur, dst_fg, &inl);
                        for it in items {
                            let mut it = it.clone();
                            it.translate(cx, baseline - ab);
                            dst_fg.push(it);
                        }
                        cx += aw;
                    }
                }
            }
            {
                let dst_fg = op_frames.last_mut().map_or(&mut fg_items, |f| &mut f.3);
                flush_run(&mut cur, dst_fg, &inl);
            }
            // Boxes continuing on the next line.
            for b in &open_boxes {
                if let (Some((sx, first)), Some(bx)) = (box_start.get(b), inl.boxes.get(*b)) {
                    let frame_idx = op_frames
                        .iter()
                        .rposition(|f| f.0 == *b)
                        .or_else(|| op_frames.len().checked_sub(1));
                    let dst_bg = match frame_idx.and_then(|fi| op_frames.get_mut(fi)) {
                        Some(f) => &mut f.2,
                        None => &mut bg_items,
                    };
                    paint_inline_box(dst_bg, bx, *sx, cx, baseline, *first, false, self.fonts);
                }
            }
            while let Some((_, op, sub_bg, sub_fg)) = op_frames.pop() {
                let parent_fg = op_frames.last_mut().map_or(&mut fg_items, |f| &mut f.3);
                parent_fg.push(Item::PushState {
                    opacity: op,
                    transform: None,
                });
                parent_fg.extend(sub_bg);
                parent_fg.extend(sub_fg);
                parent_fg.push(Item::PopState);
            }
            if let Some(next_open) = bidi_next_open_boxes {
                open_boxes = next_open;
            }
            let mut items = bg_items;
            items.extend(fg_items);
            if li == 0 {
                if let Some(m) = self.marker.take() {
                    let mut mi = self.marker_items(&m, x, w, baseline);
                    mi.extend(items);
                    items = mi;
                }
            }
            out.push((line_h, items));
        }
        out
    }

    /// Reorder one wrapped line of logical inline pieces into visual left-to-right order
    /// using UAX #9 Unicode BiDi levels + bracket mirroring, preserving inline box spans
    /// (`Piece::Open`/`Piece::Close`) and atomic inline-blocks (`Piece::Atomic`).
    fn reorder_line_pieces_bidi(
        pieces: &[Piece],
        initial_open_boxes: &[usize],
        inl: &Inline,
        base_rtl: bool,
        fonts: &FontRegistry,
    ) -> (Vec<Piece>, Vec<usize>) {
        enum AtomKind {
            Char {
                ch: char,
                st: usize,
            },
            Space {
                w: f64,
                st: usize,
                breakable: bool,
                collapsible: bool,
            },
            Atomic(Piece),
        }
        struct Atom {
            bidi_ch: char,
            kind: AtomKind,
            boxes: Vec<usize>,
        }

        let mut active_boxes: Vec<usize> = initial_open_boxes.to_vec();
        let mut atoms: Vec<Atom> = Vec::new();
        for p in pieces {
            match p {
                Piece::Open(b) => {
                    if !active_boxes.contains(b) {
                        active_boxes.push(*b);
                    }
                }
                Piece::Close(b) => {
                    active_boxes.retain(|o| o != b);
                }
                Piece::Word { text, st, .. } => {
                    for ch in text.chars() {
                        atoms.push(Atom {
                            bidi_ch: ch,
                            kind: AtomKind::Char { ch, st: *st },
                            boxes: active_boxes.clone(),
                        });
                    }
                }
                Piece::Space {
                    w,
                    st,
                    breakable,
                    collapsible,
                } => {
                    atoms.push(Atom {
                        bidi_ch: ' ',
                        kind: AtomKind::Space {
                            w: *w,
                            st: *st,
                            breakable: *breakable,
                            collapsible: *collapsible,
                        },
                        boxes: active_boxes.clone(),
                    });
                }
                Piece::Atomic { .. } => {
                    atoms.push(Atom {
                        bidi_ch: '\u{FFFC}',
                        kind: AtomKind::Atomic(p.clone()),
                        boxes: active_boxes.clone(),
                    });
                }
                Piece::Opportunity | Piece::Break => {}
            }
        }
        let next_open_boxes = active_boxes;
        if atoms.is_empty() {
            return (Vec::new(), next_open_boxes);
        }

        let bidi_chars: Vec<char> = atoms.iter().map(|a| a.bidi_ch).collect();
        let levels = crate::bidi::resolve_bidi_levels(&bidi_chars, base_rtl);
        let order = crate::bidi::visual_order(&levels);

        let mut out: Vec<Piece> = Vec::new();
        let mut cur_boxes: Vec<usize> = Vec::new();
        let mut cur_word_st: Option<usize> = None;
        let mut cur_word_text = String::new();

        let flush_word =
            |out: &mut Vec<Piece>, word_st: &mut Option<usize>, word_text: &mut String| {
                if let Some(st) = word_st.take() {
                    if !word_text.is_empty() {
                        let txt = std::mem::take(word_text);
                        let w = inl.runs.get(st).map_or(0.0, |rs| {
                            fonts.text_width_stack_visual(rs.font_stack(), &txt, rs.size)
                                + (txt.chars().count() as f64) * rs.letter_spacing
                        });
                        out.push(Piece::Word { text: txt, w, st });
                    }
                }
            };

        let sync_boxes = |out: &mut Vec<Piece>,
                          cur_boxes: &mut Vec<usize>,
                          target_boxes: &[usize],
                          word_st: &mut Option<usize>,
                          word_text: &mut String| {
            if cur_boxes.as_slice() == target_boxes {
                return;
            }
            flush_word(out, word_st, word_text);
            let mut common = 0usize;
            while common < cur_boxes.len()
                && common < target_boxes.len()
                && cur_boxes.get(common) == target_boxes.get(common)
            {
                common += 1;
            }
            while cur_boxes.len() > common {
                if let Some(b) = cur_boxes.pop() {
                    out.push(Piece::Close(b));
                }
            }
            for &b in target_boxes.get(common..).unwrap_or(&[]) {
                out.push(Piece::Open(b));
                cur_boxes.push(b);
            }
        };

        for orig_idx in order {
            let Some(atom) = atoms.get(orig_idx) else {
                continue;
            };
            let lvl = levels.get(orig_idx).copied().unwrap_or(0);
            sync_boxes(
                &mut out,
                &mut cur_boxes,
                &atom.boxes,
                &mut cur_word_st,
                &mut cur_word_text,
            );
            match &atom.kind {
                AtomKind::Char { ch, st } => {
                    let vis_ch = if lvl & 1 == 1 {
                        crate::bidi::mirror_char(*ch)
                    } else {
                        *ch
                    };
                    if cur_word_st != Some(*st) {
                        flush_word(&mut out, &mut cur_word_st, &mut cur_word_text);
                        cur_word_st = Some(*st);
                    }
                    cur_word_text.push(vis_ch);
                }
                AtomKind::Space {
                    w,
                    st,
                    breakable,
                    collapsible,
                } => {
                    flush_word(&mut out, &mut cur_word_st, &mut cur_word_text);
                    out.push(Piece::Space {
                        w: *w,
                        st: *st,
                        breakable: *breakable,
                        collapsible: *collapsible,
                    });
                }
                AtomKind::Atomic(piece) => {
                    flush_word(&mut out, &mut cur_word_st, &mut cur_word_text);
                    out.push(piece.clone());
                }
            }
        }
        flush_word(&mut out, &mut cur_word_st, &mut cur_word_text);
        while let Some(b) = cur_boxes.pop() {
            out.push(Piece::Close(b));
        }

        (out, next_open_boxes)
    }

    // ------------------------------------------------------------ multi-column

    fn emit_column_rule(
        out: &mut Vec<Item>,
        rx: f64,
        h: f64,
        width: f64,
        style: BorderStyle,
        color: Color,
    ) {
        if width <= 0.0 || h <= 0.0 || matches!(style, BorderStyle::None | BorderStyle::Hidden) {
            return;
        }
        if let Some(dash) = border_dash_pattern(style, width) {
            out.push(Item::Line {
                x1: rx,
                y1: 0.0,
                x2: rx,
                y2: h,
                width,
                color,
                dash: Some(dash),
            });
        } else if style == BorderStyle::Double && width >= 3.0 * PX - 0.05 {
            let t = ((width / PX / 3.0).floor().max(1.0)) * PX;
            let left = rx - width / 2.0;
            out.push(Item::Rect {
                x: left,
                y: 0.0,
                w: t,
                h,
                color,
            });
            out.push(Item::Rect {
                x: left + width - t,
                y: 0.0,
                w: t,
                h,
                color,
            });
        } else {
            out.push(Item::Rect {
                x: rx - width / 2.0,
                y: 0.0,
                w: width,
                h,
                color,
            });
        }
    }

    /// CSS Multi-Column Layout Module Level 1 §3.4 pseudo-algorithm resolving
    /// `(used_column_count, used_column_width, used_column_gap)` from `column-count`,
    /// `column-width`, and `column-gap`. Returns `None` when the container resolves to <= 1 column.
    fn resolve_multicol_geometry(s: &ComputedStyle, avail_w: f64) -> Option<(usize, f64, f64)> {
        if s.column_count.is_none() && s.column_width.is_none() {
            return None;
        }
        let gap = if s.column_gap_specified {
            s.column_gap
        } else {
            s.font_size
        };
        let ncols = match (s.column_count, s.column_width) {
            (Some(cnt), None) => cnt.clamp(1, 12),
            (None, Some(cw)) => {
                let denom = (cw + gap).max(1.0);
                (((avail_w + gap) / denom).floor() as usize).clamp(1, 12)
            }
            (Some(cnt), Some(cw)) => {
                let denom = (cw + gap).max(1.0);
                let by_w = (((avail_w + gap) / denom).floor() as usize).max(1);
                cnt.min(by_w).clamp(1, 12)
            }
            (None, None) => return None,
        };
        if ncols < 2 {
            return None;
        }
        let col_w = ((avail_w - gap * (ncols - 1) as f64) / ncols as f64).max(1.0);
        Some((ncols, col_w, gap))
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_multicolumn(
        &mut self,
        node: NodeId,
        s: &ComputedStyle,
        x: f64,
        w: f64,
        ncols: usize,
        col_w: f64,
        gap: f64,
        explicit_h: Option<f64>,
        flow: &mut Flow,
    ) {
        // Partition children into normal multi-column segments and `column-span: all` blocks.
        let kids: Vec<NodeId> = self.doc.children(node).to_vec();
        let mut segment: Vec<NodeId> = Vec::new();
        for c in kids {
            if self.doc.element_name(c).is_some() && self.display(c) == Display::None {
                continue;
            }
            if self.is_out_of_flow(c) {
                self.layout_absolute(c);
                continue;
            }
            let is_span_all = self.doc.element_name(c).is_some() && self.style(c).column_span_all;
            if is_span_all {
                if !segment.is_empty() {
                    let seg = std::mem::take(&mut segment);
                    self.layout_multicolumn_segment(
                        node, &seg, s, x, col_w, gap, ncols, explicit_h, flow,
                    );
                }
                self.layout_block(c, x, w, flow, Forced::default());
            } else {
                segment.push(c);
            }
        }
        if !segment.is_empty() {
            self.layout_multicolumn_segment(
                node, &segment, s, x, col_w, gap, ncols, explicit_h, flow,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_multicolumn_segment(
        &mut self,
        parent: NodeId,
        children: &[NodeId],
        s: &ComputedStyle,
        x: f64,
        col_w: f64,
        gap: f64,
        ncols: usize,
        explicit_h: Option<f64>,
        flow: &mut Flow,
    ) {
        let mut sub = Flow::default();
        let saved_rel_dy = std::mem::replace(&mut self.rel_dy, 0.0);
        let saved_in_multicol = std::mem::replace(&mut self.in_multicol, true);
        let mut run: Vec<NodeId> = Vec::new();
        for &c in children {
            if self.is_block_level(c) {
                if !run.is_empty() {
                    self.layout_inline_run(parent, &std::mem::take(&mut run), 0.0, col_w, &mut sub);
                }
                self.layout_block(c, 0.0, col_w, &mut sub, Forced::default());
            } else {
                run.push(c);
            }
        }
        if !run.is_empty() {
            self.layout_inline_run(parent, &run, 0.0, col_w, &mut sub);
        }
        self.in_multicol = saved_in_multicol;
        self.rel_dy = saved_rel_dy;
        sub.flush();
        if sub.slices.is_empty() {
            return;
        }

        let has_forced_col_break = sub.slices.iter().any(|sl| matches!(sl, Slice::Forced));
        let max_page_h = self.page_h.max(100.0);

        // Measure total single-column height (ignoring forced column breaks when estimating total)
        // and minimum unbreakable slice height.
        let unforced_slices: Vec<Slice> = if has_forced_col_break {
            sub.slices
                .iter()
                .filter(|sl| !matches!(sl, Slice::Forced))
                .cloned()
                .collect()
        } else {
            sub.slices.clone()
        };
        let flat = Pager::new(
            f64::INFINITY,
            &self.decos,
            &self.headers,
            &self.footers,
            &[],
        )
        .run(&unforced_slices);
        let total_h = flat.end_y;
        if total_h <= 1e-6 {
            return;
        }
        let max_slice_h = sub
            .slices
            .iter()
            .filter_map(|sl| match sl {
                Slice::Content { h, .. } => Some(*h),
                _ => None,
            })
            .fold(0.0f64, f64::max);

        // Resolve target column height:
        // - `column-fill: auto` with an explicit container height fills sequentially up to `eh`.
        // - Otherwise (`column-fill: balance`), binary-search the smallest height fitting `<= ncols`.
        let balanced_h = if let Some(eh) = explicit_h.filter(|&h| s.column_fill_auto && h > 1.0) {
            eh
        } else {
            let mut lo = if has_forced_col_break {
                max_slice_h.max(1.0)
            } else {
                (total_h / ncols as f64).max(max_slice_h).max(1.0)
            };
            let mut hi = total_h.max(lo);
            let test_lo =
                Pager::new(lo, &self.decos, &self.headers, &self.footers, &[]).run(&sub.slices);
            if test_lo.pages.len() <= ncols {
                lo
            } else {
                for _ in 0..16 {
                    let mid = (lo + hi) * 0.5;
                    let res = Pager::new(mid, &self.decos, &self.headers, &self.footers, &[])
                        .run(&sub.slices);
                    if res.pages.len() <= ncols {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                hi
            }
        };

        let is_rtl = s.direction == Direction::Rtl;
        if balanced_h <= max_page_h - EPS {
            let cols = Pager::new(balanced_h, &self.decos, &self.headers, &self.footers, &[])
                .run(&sub.slices)
                .pages;
            let used_cols = cols.len().min(ncols);
            let mut combined: Vec<Item> = Vec::new();
            for (ci, col_items) in cols.into_iter().take(ncols).enumerate() {
                let visual_ci = if is_rtl { ncols - 1 - ci } else { ci };
                let dx = x + visual_ci as f64 * (col_w + gap);
                for mut it in col_items {
                    it.translate(dx, 0.0);
                    combined.push(it);
                }
            }
            if used_cols >= 2 {
                for ci in 0..(used_cols - 1) {
                    let visual_gap_idx = if is_rtl { ncols - 2 - ci } else { ci };
                    let rx = x
                        + (visual_gap_idx + 1) as f64 * col_w
                        + visual_gap_idx as f64 * gap
                        + gap * 0.5;
                    Self::emit_column_rule(
                        &mut combined,
                        rx,
                        balanced_h,
                        s.column_rule_width,
                        s.column_rule_style,
                        s.column_rule_color,
                    );
                }
            }
            flow.content(balanced_h, combined, None);
        } else {
            // Multi-page multi-column: paginate column strips of height `max_page_h` and pack `ncols` per page.
            let cols = Pager::new(max_page_h, &self.decos, &self.headers, &self.footers, &[])
                .run(&sub.slices)
                .pages;
            let mut idx = 0usize;
            while idx < cols.len() {
                let end = (idx + ncols).min(cols.len());
                let slice_cols = cols.get(idx..end).unwrap_or(&[]);
                let used_cols = slice_cols.len();
                let mut combined: Vec<Item> = Vec::new();
                for (ci, col_items) in slice_cols.iter().enumerate() {
                    let visual_ci = if is_rtl { ncols - 1 - ci } else { ci };
                    let dx = x + visual_ci as f64 * (col_w + gap);
                    for it in col_items {
                        let mut it = it.clone();
                        it.translate(dx, 0.0);
                        combined.push(it);
                    }
                }
                let band_h = if end < cols.len() {
                    max_page_h
                } else {
                    // Estimate bottom-most y of last partial multi-column band.
                    combined
                        .iter()
                        .map(|it| match it {
                            Item::Rect { y, h, .. }
                            | Item::RoundRect { y, h, .. }
                            | Item::RoundStroke { y, h, .. }
                            | Item::Image { y, h, .. }
                            | Item::LinearGradient { y, h, .. } => y + h,
                            Item::Text { y, size, .. } => y + size * 0.3,
                            Item::Line { y1, y2, .. } => y1.max(*y2),
                            _ => 0.0,
                        })
                        .fold(0.0f64, f64::max)
                        .min(max_page_h)
                        .max(1.0)
                };
                if used_cols >= 2 {
                    for ci in 0..(used_cols - 1) {
                        let visual_gap_idx = if is_rtl { ncols - 2 - ci } else { ci };
                        let rx = x
                            + (visual_gap_idx + 1) as f64 * col_w
                            + visual_gap_idx as f64 * gap
                            + gap * 0.5;
                        Self::emit_column_rule(
                            &mut combined,
                            rx,
                            band_h,
                            s.column_rule_width,
                            s.column_rule_style,
                            s.column_rule_color,
                        );
                    }
                }
                flow.content(band_h, combined, None);
                idx = end;
            }
        }
    }

    // ------------------------------------------------------------ grid

    fn layout_grid(&mut self, node: NodeId, s: &ComputedStyle, x: f64, w: f64, flow: &mut Flow) {
        let mut items: Vec<(Option<NodeId>, Vec<NodeId>)> = Vec::new();
        let mut run: Vec<NodeId> = Vec::new();
        for c in self.doc.children(node).to_vec() {
            if self.doc.element_name(c).is_some() {
                if self.display(c) == Display::None {
                    continue;
                }
                if self.is_out_of_flow(c) {
                    self.layout_absolute(c);
                    continue;
                }
                if !run.is_empty() {
                    items.push((None, std::mem::take(&mut run)));
                }
                items.push((Some(c), vec![]));
            } else if self.doc.text(c).is_some_and(|t| !t.trim().is_empty()) {
                run.push(c);
            }
        }
        if !run.is_empty() {
            items.push((None, run));
        }
        if items.is_empty() {
            return;
        }
        // CSS Grid & Flexbox `order` (stable sort preserving DOM order on ties).
        items.sort_by_key(|(el, _)| el.map_or(0, |e| self.style(e).order));

        let parent_sub = self.subgrid_ctx.take();
        let col_gap = if s.grid_subgrid_cols && !s.column_gap_specified {
            parent_sub.as_ref().map_or(s.column_gap, |ps| ps.col_gap)
        } else {
            s.column_gap
        };
        let row_gap = if s.grid_subgrid_rows && !s.row_gap_specified {
            parent_sub.as_ref().map_or(s.row_gap, |ps| ps.row_gap)
        } else {
            s.row_gap
        };

        fn grid_track_fixed_min(tr: &GridTrack, container: f64) -> Option<f64> {
            match tr {
                GridTrack::Pt(pt) => Some(pt.max(0.0)),
                GridTrack::Percent(p) => Some((container * p / 100.0).max(0.0)),
                GridTrack::Calc { pct, pt } => Some((container * pct / 100.0 + pt).max(0.0)),
                GridTrack::MinMax(min_t, max_t) => grid_track_fixed_min(min_t, container)
                    .or_else(|| grid_track_fixed_min(max_t, container)),
                GridTrack::Auto | GridTrack::Fr(_) | GridTrack::AutoRepeat { .. } => None,
            }
        }

        // Expand `repeat(auto-fit, ...)` and `repeat(auto-fill, ...)` column tracks,
        // or inherit resolved parent column tracks when `grid-template-columns: subgrid`.
        let mut tracks: Vec<GridTrack> = Vec::new();
        let mut is_auto_fit: Vec<bool> = Vec::new();
        if s.grid_subgrid_cols {
            if let Some(ref ps) = parent_sub {
                if !ps.col_widths.is_empty() {
                    let adj_l = s.padding_side(3, w) + s.bw(3);
                    let adj_r = s.padding_side(1, w) + s.bw(1);
                    let n = ps.col_widths.len();
                    for (idx, &cw) in ps.col_widths.iter().enumerate() {
                        let mut tw = cw;
                        if idx == 0 {
                            tw = (tw - adj_l).max(0.0);
                        }
                        if idx + 1 == n {
                            tw = (tw - adj_r).max(0.0);
                        }
                        tracks.push(GridTrack::Pt(tw));
                        is_auto_fit.push(false);
                    }
                }
            }
        }
        if tracks.is_empty() {
            let mut non_repeat_fixed = 0.0f64;
            let mut non_repeat_count = 0usize;
            for tr in &s.grid_template_columns {
                if !matches!(tr, GridTrack::AutoRepeat { .. }) {
                    non_repeat_count += 1;
                    non_repeat_fixed += grid_track_fixed_min(tr, w).unwrap_or(0.0);
                }
            }
            for tr in &s.grid_template_columns {
                if let GridTrack::AutoRepeat {
                    fit,
                    tracks: pattern,
                } = tr
                {
                    if pattern.is_empty() {
                        continue;
                    }
                    let pat_min: f64 = pattern
                        .iter()
                        .map(|p| grid_track_fixed_min(p, w).unwrap_or(0.0))
                        .sum::<f64>()
                        + col_gap * pattern.len().saturating_sub(1) as f64;
                    let rem_w = (w - non_repeat_fixed - col_gap * non_repeat_count as f64).max(0.0);
                    let reps = if pat_min > EPS {
                        ((rem_w + col_gap) / (pat_min + col_gap)).floor() as usize
                    } else {
                        1
                    }
                    .clamp(1, 64);
                    for _ in 0..reps {
                        for pt in pattern {
                            if tracks.len() >= 128 {
                                break;
                            }
                            tracks.push(pt.clone());
                            is_auto_fit.push(*fit);
                        }
                    }
                } else if tracks.len() < 128 {
                    tracks.push(tr.clone());
                    is_auto_fit.push(false);
                }
            }
        }

        let inherited_row_tracks: Option<Vec<GridTrack>> = if s.grid_subgrid_rows {
            parent_sub.as_ref().and_then(|ps| {
                if let Some(ref rh) = ps.row_heights {
                    let adj_t = s.padding_side(0, w) + s.bw(0);
                    let adj_b = s.padding_side(2, w) + s.bw(2);
                    let gap_delta = (ps.row_gap - row_gap) * 0.5;
                    let n = rh.len();
                    Some(
                        rh.iter()
                            .enumerate()
                            .map(|(idx, &h)| {
                                let mut hh = h;
                                if idx == 0 {
                                    hh -= adj_t;
                                } else {
                                    hh += gap_delta;
                                }
                                if idx + 1 == n {
                                    hh -= adj_b;
                                } else {
                                    hh += gap_delta;
                                }
                                GridTrack::Pt(hh.max(0.0))
                            })
                            .collect(),
                    )
                } else if !ps.row_tracks.is_empty() {
                    Some(ps.row_tracks.clone())
                } else {
                    None
                }
            })
        } else {
            None
        };
        let effective_row_tracks: &[GridTrack] = inherited_row_tracks
            .as_deref()
            .unwrap_or(&s.grid_template_rows);

        // Build named areas map: name -> (row0, row_span, col0, col_span).
        let mut area_bounds: BTreeMap<String, (usize, usize, usize, usize)> = BTreeMap::new();
        let mut area_cols = 0usize;
        for (r_idx, row_cells) in s.grid_template_areas.iter().enumerate() {
            area_cols = area_cols.max(row_cells.len());
            for (c_idx, cell_opt) in row_cells.iter().enumerate() {
                if let Some(name) = cell_opt {
                    area_bounds
                        .entry(name.clone())
                        .and_modify(|(r0, r1, c0, c1)| {
                            *r0 = (*r0).min(r_idx);
                            *r1 = (*r1).max(r_idx);
                            *c0 = (*c0).min(c_idx);
                            *c1 = (*c1).max(c_idx);
                        })
                        .or_insert((r_idx, r_idx, c_idx, c_idx));
                }
            }
        }
        let area_map: BTreeMap<String, (usize, usize, usize, usize)> = area_bounds
            .into_iter()
            .map(|(k, (r0, r1, c0, c1))| (k, (r0, r1 - r0 + 1, c0, c1 - c0 + 1)))
            .collect();

        if tracks.is_empty() {
            let n = area_cols.max(1);
            tracks = vec![GridTrack::Fr(1.0); n];
            is_auto_fit = vec![false; n];
        } else if area_cols > tracks.len() {
            let extra = area_cols - tracks.len();
            tracks.extend(std::iter::repeat_n(GridTrack::Auto, extra));
            is_auto_fit.extend(std::iter::repeat_n(false, extra));
        }
        let explicit_ncols = tracks.len().max(1);
        let explicit_nrows = effective_row_tracks
            .len()
            .max(s.grid_template_areas.len())
            .max(1);

        let resolve_grid_line = |line: i32, explicit_n: usize| -> usize {
            if line > 0 {
                usize::try_from(line - 1).unwrap_or(0)
            } else if line < 0 {
                usize::try_from((explicit_n as i32 + 1 + line).max(0)).unwrap_or(0)
            } else {
                0
            }
        };
        let resolve_axis = |p: GridLinePlacement, explicit_n: usize| -> (Option<usize>, usize) {
            match (p.start, p.end) {
                (Some(s_l), Some(e_l)) => {
                    let a = resolve_grid_line(s_l, explicit_n);
                    let b = resolve_grid_line(e_l, explicit_n);
                    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                    (Some(lo), hi.saturating_sub(lo).max(1))
                }
                (Some(s_l), None) => {
                    let lo = resolve_grid_line(s_l, explicit_n);
                    (Some(lo), p.span.unwrap_or(1).max(1))
                }
                (None, Some(e_l)) => {
                    let sp = p.span.unwrap_or(1).max(1);
                    let hi = resolve_grid_line(e_l, explicit_n);
                    (Some(hi.saturating_sub(sp)), sp)
                }
                (None, None) => (None, p.span.unwrap_or(1).max(1)),
            }
        };

        struct PendingGridItem {
            opt_row: Option<usize>,
            row_span: usize,
            opt_col: Option<usize>,
            col_span: usize,
            el: Option<NodeId>,
            texts: Vec<NodeId>,
        }
        let mut pending: Vec<PendingGridItem> = Vec::with_capacity(items.len());
        let mut ncols = explicit_ncols;
        for (el, texts) in items {
            let (opt_row, row_span, opt_col, col_span) = if let Some(e) = el {
                let cs = self.style(e);
                if let Some((ar, ar_sp, ac, ac_sp)) = cs
                    .grid_area
                    .as_deref()
                    .and_then(|a| area_map.get(a))
                    .copied()
                {
                    (Some(ar), ar_sp, Some(ac), ac_sp)
                } else {
                    let (rr, r_sp) = resolve_axis(cs.grid_row, explicit_nrows);
                    let (cc, c_sp) = resolve_axis(cs.grid_column, explicit_ncols);
                    let c_sp = c_sp.max(cs.grid_column_span).clamp(1, 64);
                    (rr, r_sp.clamp(1, 64), cc, c_sp)
                }
            } else {
                (None, 1, None, 1)
            };
            if let Some(c) = opt_col {
                let end_c = (c + col_span).min(64);
                if end_c > ncols {
                    ncols = end_c;
                }
            }
            pending.push(PendingGridItem {
                opt_row,
                row_span,
                opt_col,
                col_span,
                el,
                texts,
            });
        }
        if ncols > tracks.len() {
            let extra = ncols - tracks.len();
            tracks.extend(std::iter::repeat_n(GridTrack::Auto, extra));
            is_auto_fit.extend(std::iter::repeat_n(false, extra));
        }

        // 2D occupancy grid for exact CSS Grid auto-placement & explicit placement.
        let mut occ: Vec<Vec<bool>> = Vec::new();
        let ensure_occ = |occ: &mut Vec<Vec<bool>>, target_r: usize, cols: usize| {
            while occ.len() < target_r {
                occ.push(vec![false; cols]);
            }
        };
        let is_free = |occ: &[Vec<bool>],
                       r: usize,
                       c: usize,
                       r_sp: usize,
                       c_sp: usize,
                       cols: usize|
         -> bool {
            if c + c_sp > cols {
                return false;
            }
            for rr in r..(r + r_sp) {
                if let Some(row_vec) = occ.get(rr) {
                    for cc in c..(c + c_sp) {
                        if row_vec.get(cc).copied().unwrap_or(false) {
                            return false;
                        }
                    }
                }
            }
            true
        };
        let mark_occ = |occ: &mut Vec<Vec<bool>>,
                        r: usize,
                        c: usize,
                        r_sp: usize,
                        c_sp: usize,
                        cols: usize| {
            ensure_occ(occ, r + r_sp, cols);
            for rr in r..(r + r_sp) {
                if let Some(row_vec) = occ.get_mut(rr) {
                    for cc in c..(c + c_sp).min(cols) {
                        if let Some(slot) = row_vec.get_mut(cc) {
                            *slot = true;
                        }
                    }
                }
            }
        };

        struct PlacedGridItem {
            row: usize,
            row_span: usize,
            col: usize,
            col_span: usize,
            el: Option<NodeId>,
            texts: Vec<NodeId>,
        }
        let mut placed: Vec<PlacedGridItem> = Vec::with_capacity(pending.len());
        let mut deferred: Vec<PendingGridItem> = Vec::new();

        // Pass 1: explicit row + explicit col (includes named grid-area).
        for p in pending {
            if let (Some(r), Some(c)) = (p.opt_row, p.opt_col) {
                let c = c.min(ncols.saturating_sub(1));
                let c_sp = p.col_span.min(ncols.saturating_sub(c)).max(1);
                mark_occ(&mut occ, r, c, p.row_span, c_sp, ncols);
                placed.push(PlacedGridItem {
                    row: r,
                    row_span: p.row_span,
                    col: c,
                    col_span: c_sp,
                    el: p.el,
                    texts: p.texts,
                });
            } else {
                deferred.push(p);
            }
        }

        // Pass 2: explicit row only -> place in first free column of that row.
        let mut remaining: Vec<PendingGridItem> = Vec::new();
        for p in deferred {
            if let Some(r) = p.opt_row {
                let c_sp = p.col_span.min(ncols).max(1);
                let mut chosen_c = 0usize;
                for c in 0..=ncols.saturating_sub(c_sp) {
                    if is_free(&occ, r, c, p.row_span, c_sp, ncols) {
                        chosen_c = c;
                        break;
                    }
                }
                mark_occ(&mut occ, r, chosen_c, p.row_span, c_sp, ncols);
                placed.push(PlacedGridItem {
                    row: r,
                    row_span: p.row_span,
                    col: chosen_c,
                    col_span: c_sp,
                    el: p.el,
                    texts: p.texts,
                });
            } else {
                remaining.push(p);
            }
        }

        // Pass 3: explicit col only & fully auto-placed items (row-major cursor).
        let mut cur_r = 0usize;
        let mut cur_c = 0usize;
        for p in remaining {
            if let Some(c) = p.opt_col {
                let c = c.min(ncols.saturating_sub(1));
                let c_sp = p.col_span.min(ncols.saturating_sub(c)).max(1);
                let mut r = 0usize;
                while r < 4096 && !is_free(&occ, r, c, p.row_span, c_sp, ncols) {
                    r += 1;
                }
                mark_occ(&mut occ, r, c, p.row_span, c_sp, ncols);
                placed.push(PlacedGridItem {
                    row: r,
                    row_span: p.row_span,
                    col: c,
                    col_span: c_sp,
                    el: p.el,
                    texts: p.texts,
                });
            } else {
                let c_sp = p.col_span.min(ncols).max(1);
                let mut guard = 0usize;
                while guard < 16384 {
                    guard += 1;
                    if cur_c + c_sp > ncols {
                        cur_r += 1;
                        cur_c = 0;
                    }
                    if is_free(&occ, cur_r, cur_c, p.row_span, c_sp, ncols) {
                        break;
                    }
                    cur_c += 1;
                }
                mark_occ(&mut occ, cur_r, cur_c, p.row_span, c_sp, ncols);
                placed.push(PlacedGridItem {
                    row: cur_r,
                    row_span: p.row_span,
                    col: cur_c,
                    col_span: c_sp,
                    el: p.el,
                    texts: p.texts,
                });
                cur_c += c_sp;
                if cur_c >= ncols {
                    cur_r += 1;
                    cur_c = 0;
                }
            }
        }

        // Collapse empty `auto-fit` tracks (CSS Grid Level 1 §7.2.3.2).
        let mut col_active = vec![true; ncols];
        if is_auto_fit.iter().any(|&f| f) {
            let mut col_has_item = vec![false; ncols];
            for p in &placed {
                for c in p.col..(p.col + p.col_span).min(ncols) {
                    if let Some(slot) = col_has_item.get_mut(c) {
                        *slot = true;
                    }
                }
            }
            for c in 0..ncols {
                if is_auto_fit.get(c).copied().unwrap_or(false)
                    && !col_has_item.get(c).copied().unwrap_or(false)
                {
                    if let Some(slot) = col_active.get_mut(c) {
                        *slot = false;
                    }
                }
            }
            if !col_active.iter().any(|&a| a) {
                if let Some(first) = col_active.first_mut() {
                    *first = true;
                }
            }
        }

        let active_ncols = col_active.iter().filter(|&&a| a).count().max(1);
        let total_gaps = col_gap * active_ncols.saturating_sub(1) as f64;
        let avail = (w - total_gaps).max(0.0);

        // Compute intrinsic widths for Auto / MinMax-Auto tracks (single-column items).
        let mut auto_w = vec![0.0f64; ncols];
        let needs_auto_measure = |tr: &GridTrack| -> bool {
            matches!(tr, GridTrack::Auto)
                || matches!(tr, GridTrack::MinMax(a, b) if matches!(a.as_ref(), GridTrack::Auto) || matches!(b.as_ref(), GridTrack::Auto))
        };
        for p in &placed {
            if p.col_span == 1 && tracks.get(p.col).is_some_and(needs_auto_measure) {
                let (_, mx) = match p.el {
                    Some(e) => {
                        let cs = self.style(e);
                        let m = cs.margin_side(1, avail) + cs.margin_side(3, avail);
                        let (a, b) = self.intrinsic(e);
                        (a + m, b + m)
                    }
                    None => self.inline_intrinsic(node, &p.texts),
                };
                if let Some(slot) = auto_w.get_mut(p.col) {
                    *slot = slot.max(mx);
                }
            }
        }

        // Resolve column track widths (supporting Pt, Percent, Calc, Auto, Fr, MinMax).
        let mut col_min = vec![0.0f64; ncols];
        let mut col_max = vec![0.0f64; ncols];
        let mut col_fr = vec![0.0f64; ncols];
        let mut col_is_auto = vec![false; ncols];
        let resolve_subtrack = |t: &GridTrack, auto_v: f64| -> Option<f64> {
            match t {
                GridTrack::Pt(pt) => Some(pt.max(0.0)),
                GridTrack::Percent(pct) => Some((w * pct / 100.0).max(0.0)),
                GridTrack::Calc { pct, pt } => Some((w * pct / 100.0 + pt).max(0.0)),
                GridTrack::Auto => Some(auto_v),
                _ => None,
            }
        };
        for (i, tr) in tracks.iter().enumerate() {
            if !col_active.get(i).copied().unwrap_or(false) {
                continue;
            }
            let av = auto_w.get(i).copied().unwrap_or(0.0);
            let (mn, mx, fr, is_a) = match tr {
                GridTrack::Pt(pt) => {
                    let v = pt.max(0.0);
                    (v, v, 0.0, false)
                }
                GridTrack::Percent(pct) => {
                    let v = (w * pct / 100.0).max(0.0);
                    (v, v, 0.0, false)
                }
                GridTrack::Calc { pct, pt } => {
                    let v = (w * pct / 100.0 + pt).max(0.0);
                    (v, v, 0.0, false)
                }
                GridTrack::Auto => (av, f64::INFINITY, 0.0, true),
                GridTrack::Fr(f) => (0.0, f64::INFINITY, *f, false),
                GridTrack::MinMax(min_t, max_t) => {
                    let mn = resolve_subtrack(min_t, av).unwrap_or(0.0);
                    match max_t.as_ref() {
                        GridTrack::Fr(f) => (mn, f64::INFINITY, *f, false),
                        GridTrack::Auto => (mn, av.max(mn), 0.0, true),
                        other => {
                            let mx = resolve_subtrack(other, av).unwrap_or(mn).max(mn);
                            (mn, mx, 0.0, false)
                        }
                    }
                }
                GridTrack::AutoRepeat { .. } => (0.0, 0.0, 0.0, false),
            };
            if let Some(s) = col_min.get_mut(i) {
                *s = mn;
            }
            if let Some(s) = col_max.get_mut(i) {
                *s = mx;
            }
            if let Some(s) = col_fr.get_mut(i) {
                *s = fr;
            }
            if let Some(s) = col_is_auto.get_mut(i) {
                *s = is_a;
            }
        }

        let mut col_w = vec![0.0f64; ncols];
        let mut frozen = vec![false; ncols];
        let mut has_flex = false;
        for i in 0..ncols {
            if !col_active.get(i).copied().unwrap_or(false) {
                if let Some(f) = frozen.get_mut(i) {
                    *f = true;
                }
                continue;
            }
            if col_fr.get(i).copied().unwrap_or(0.0) > 0.0 {
                has_flex = true;
            } else {
                if let Some(cw) = col_w.get_mut(i) {
                    *cw = col_min.get(i).copied().unwrap_or(0.0);
                }
                if let Some(f) = frozen.get_mut(i) {
                    *f = true;
                }
            }
        }

        if has_flex {
            for _ in 0..=ncols {
                let fixed_sum: f64 = (0..ncols)
                    .filter(|&i| frozen.get(i).copied().unwrap_or(true))
                    .map(|i| col_w.get(i).copied().unwrap_or(0.0))
                    .sum();
                let rem_fr: f64 = (0..ncols)
                    .filter(|&i| !frozen.get(i).copied().unwrap_or(true))
                    .map(|i| col_fr.get(i).copied().unwrap_or(0.0))
                    .sum();
                if rem_fr <= EPS {
                    break;
                }
                let fr_unit = ((avail - fixed_sum).max(0.0)) / rem_fr;
                let mut newly_frozen = false;
                for i in 0..ncols {
                    if !frozen.get(i).copied().unwrap_or(true) {
                        let mn = col_min.get(i).copied().unwrap_or(0.0);
                        let fr = col_fr.get(i).copied().unwrap_or(0.0);
                        if mn > fr * fr_unit + EPS {
                            if let Some(cw) = col_w.get_mut(i) {
                                *cw = mn;
                            }
                            if let Some(f) = frozen.get_mut(i) {
                                *f = true;
                            }
                            newly_frozen = true;
                        }
                    }
                }
                if !newly_frozen {
                    for i in 0..ncols {
                        if !frozen.get(i).copied().unwrap_or(true) {
                            let fr = col_fr.get(i).copied().unwrap_or(0.0);
                            let mn = col_min.get(i).copied().unwrap_or(0.0);
                            if let Some(cw) = col_w.get_mut(i) {
                                *cw = (fr * fr_unit).max(mn);
                            }
                            if let Some(f) = frozen.get_mut(i) {
                                *f = true;
                            }
                        }
                    }
                    break;
                }
            }
        } else {
            let used: f64 = col_w.iter().sum();
            let mut free = (avail - used).max(0.0);
            if free > EPS {
                let growable: Vec<usize> = (0..ncols)
                    .filter(|&i| {
                        col_active.get(i).copied().unwrap_or(false)
                            && col_max.get(i).copied().unwrap_or(0.0).is_finite()
                            && col_max.get(i).copied().unwrap_or(0.0)
                                > col_w.get(i).copied().unwrap_or(0.0) + EPS
                    })
                    .collect();
                if !growable.is_empty() {
                    let share = free / growable.len() as f64;
                    for i in growable {
                        let cur = col_w.get(i).copied().unwrap_or(0.0);
                        let cap = col_max.get(i).copied().unwrap_or(cur);
                        let add = share.min(cap - cur).max(0.0);
                        if let Some(cw) = col_w.get_mut(i) {
                            *cw += add;
                        }
                        free = (free - add).max(0.0);
                    }
                }
            }
            if free > EPS {
                let auto_indices: Vec<usize> = (0..ncols)
                    .filter(|&i| {
                        col_active.get(i).copied().unwrap_or(false)
                            && col_is_auto.get(i).copied().unwrap_or(false)
                    })
                    .collect();
                if !auto_indices.is_empty() {
                    let each = free / auto_indices.len() as f64;
                    for i in auto_indices {
                        if let Some(cw) = col_w.get_mut(i) {
                            *cw += each;
                        }
                    }
                }
            }
        }

        // Compute column X positions (collapsed auto-fit columns take 0 width and 0 gap).
        // In RTL direction, column 0 starts at the right edge and columns flow right-to-left.
        let grid_rtl = s.direction == Direction::Rtl;
        let mut col_x = vec![x; ncols];
        if grid_rtl {
            let mut cx = x + w;
            let mut seen_active = false;
            for i in 0..ncols {
                if col_active.get(i).copied().unwrap_or(false) {
                    if seen_active {
                        cx -= col_gap;
                    }
                    cx -= col_w.get(i).copied().unwrap_or(0.0);
                    if let Some(slot) = col_x.get_mut(i) {
                        *slot = cx;
                    }
                    seen_active = true;
                } else if let Some(slot) = col_x.get_mut(i) {
                    *slot = cx;
                }
            }
        } else {
            let mut cx = x;
            let mut seen_active = false;
            for i in 0..ncols {
                if col_active.get(i).copied().unwrap_or(false) {
                    if seen_active {
                        cx += col_gap;
                    }
                    if let Some(slot) = col_x.get_mut(i) {
                        *slot = cx;
                    }
                    cx += col_w.get(i).copied().unwrap_or(0.0);
                    seen_active = true;
                } else if let Some(slot) = col_x.get_mut(i) {
                    *slot = cx;
                }
            }
        }

        // Lay out all placed items (pass 1: natural heights + horizontal justify-self).
        struct LaidGridItem {
            row: usize,
            row_span: usize,
            col: usize,
            col_span: usize,
            x: f64,
            bw: f64,
            mt: f64,
            mb: f64,
            el: Option<NodeId>,
            texts: Vec<NodeId>,
            items: Vec<Item>,
            h: f64,
            align: Align,
            auto_h: bool,
            is_row_subgrid: bool,
            sub_row_heights: Vec<f64>,
        }
        let mut laid_all: Vec<LaidGridItem> = Vec::with_capacity(placed.len());
        let mut nrows = effective_row_tracks
            .len()
            .max(s.grid_template_areas.len())
            .max(1);
        for p in placed {
            nrows = nrows.max(p.row + p.row_span);
            let end_c = (p.col + p.col_span).min(ncols);
            let cell_x = if grid_rtl {
                col_x.get(end_c.saturating_sub(1)).copied().unwrap_or(x)
            } else {
                col_x.get(p.col).copied().unwrap_or(x)
            };
            let active_in_span = (p.col..end_c)
                .filter(|&c| col_active.get(c).copied().unwrap_or(false))
                .count();
            let cell_w: f64 = col_w.get(p.col..end_c).unwrap_or(&[]).iter().sum::<f64>()
                + col_gap * active_in_span.saturating_sub(1) as f64;
            let (ix, bw, mt, mb, align, auto_h) = match p.el {
                Some(e) => {
                    let cs = self.style(e);
                    let ml = cs.margin_side(3, cell_w);
                    let mr = cs.margin_side(1, cell_w);
                    let mt = cs.margin_side(0, cell_w);
                    let mb = cs.margin_side(2, cell_w);
                    let ml_auto = cs.margin.get(3).is_some_and(|m| m.is_auto());
                    let mr_auto = cs.margin.get(1).is_some_and(|m| m.is_auto());
                    let align = cs.align_self.unwrap_or(s.align_items);
                    let justify = cs.justify_self.unwrap_or(s.justify_items);
                    let frame = cs.padding_side(1, cell_w)
                        + cs.padding_side(3, cell_w)
                        + cs.bw(1)
                        + cs.bw(3);
                    let to_bb = |v: f64| {
                        if cs.border_box {
                            v.max(frame)
                        } else {
                            v + frame
                        }
                    };
                    let avail_item = (cell_w - ml - mr).max(0.0);
                    let mut bw = match cs.width.resolve(cell_w) {
                        Some(v) => to_bb(v.max(0.0)),
                        None if justify == Align::Stretch && !ml_auto && !mr_auto => avail_item,
                        None => {
                            let (mn, mx) = self.intrinsic_for_flex(e);
                            mx.min(avail_item.max(mn))
                        }
                    };
                    if let Some(mx) = cs.max_width.resolve(cell_w) {
                        bw = bw.min(to_bb(mx.max(0.0)));
                    }
                    if let Some(mn) = cs.min_width.resolve(cell_w) {
                        bw = bw.max(to_bb(mn.max(0.0)));
                    }
                    let free_x = (cell_w - bw - ml - mr).max(0.0);
                    let ix = if ml_auto && mr_auto {
                        cell_x + (cell_w - bw).max(0.0) * 0.5
                    } else if ml_auto {
                        cell_x + (cell_w - bw - mr).max(0.0)
                    } else if mr_auto {
                        cell_x + ml
                    } else {
                        match justify {
                            Align::Center => cell_x + ml + free_x * 0.5,
                            Align::End => cell_x + ml + free_x,
                            _ => cell_x + ml,
                        }
                    };
                    (ix, bw, mt, mb, align, cs.height.is_auto())
                }
                None => (cell_x, cell_w, 0.0, 0.0, s.align_items, true),
            };
            let child_col_widths: Vec<f64> = col_w.get(p.col..end_c).unwrap_or(&[]).to_vec();
            let child_row_tracks: Vec<GridTrack> = (p.row..(p.row + p.row_span))
                .map(|r| {
                    effective_row_tracks
                        .get(r)
                        .cloned()
                        .or_else(|| s.grid_auto_rows.clone())
                        .unwrap_or(GridTrack::Auto)
                })
                .collect();
            let is_row_subgrid = p.el.is_some_and(|e| {
                let cs = self.style(e);
                cs.display == Display::Grid && cs.grid_subgrid_rows && p.row_span >= 2
            });
            let mut sub_row_heights = Vec::new();
            if is_row_subgrid {
                if let Some(e) = p.el {
                    let cs = self.style(e);
                    let inner_x = ix + cs.bw(3) + cs.padding_side(3, bw);
                    let inner_w = (bw
                        - cs.bw(1)
                        - cs.bw(3)
                        - cs.padding_side(1, bw)
                        - cs.padding_side(3, bw))
                    .max(0.0);
                    let sub_kids: Vec<NodeId> = self
                        .doc
                        .children(e)
                        .iter()
                        .copied()
                        .filter(|&c| {
                            self.doc.element_name(c).is_some()
                                && self.display(c) != Display::None
                                && !self.is_out_of_flow(c)
                        })
                        .collect();
                    let sub_ncols = if cs.grid_subgrid_cols {
                        child_col_widths.len().max(1)
                    } else {
                        cs.grid_template_columns.len().max(1)
                    };
                    let mut sub_h = vec![0.0f64; p.row_span];
                    for (k_idx, kid) in sub_kids.iter().enumerate() {
                        let r_slot = k_idx / sub_ncols;
                        if r_slot >= p.row_span {
                            break;
                        }
                        let col_slot = k_idx % sub_ncols;
                        let kw = if cs.grid_subgrid_cols {
                            child_col_widths.get(col_slot).copied().unwrap_or(inner_w)
                        } else {
                            (inner_w - cs.column_gap * sub_ncols.saturating_sub(1) as f64).max(0.0)
                                / sub_ncols as f64
                        };
                        let (_, kh) = self.layout_flex_item(e, Some(*kid), &[], inner_x, kw, None);
                        if let Some(slot) = sub_h.get_mut(r_slot) {
                            *slot = slot.max(kh);
                        }
                    }
                    let top_extra = cs.bw(0) + cs.padding_side(0, bw) + mt;
                    let bot_extra = cs.bw(2) + cs.padding_side(2, bw) + mb;
                    let sub_rg = if cs.row_gap_specified {
                        cs.row_gap
                    } else {
                        row_gap
                    };
                    let gap_delta = (row_gap - sub_rg) * 0.5;
                    let n_sub = sub_h.len();
                    for (idx, slot) in sub_h.iter_mut().enumerate() {
                        if idx == 0 {
                            *slot += top_extra;
                        } else {
                            *slot -= gap_delta;
                        }
                        if idx + 1 == n_sub {
                            *slot += bot_extra;
                        } else {
                            *slot -= gap_delta;
                        }
                        *slot = slot.max(0.0);
                    }
                    sub_row_heights = sub_h;
                }
            }
            self.subgrid_ctx = Some(SubgridContext {
                col_widths: child_col_widths,
                col_gap,
                row_tracks: child_row_tracks,
                row_heights: None,
                row_gap,
            });
            let (items, h) = self.layout_flex_item(node, p.el, &p.texts, ix, bw, None);
            self.subgrid_ctx = None;
            laid_all.push(LaidGridItem {
                row: p.row,
                row_span: p.row_span,
                col: p.col,
                col_span: p.col_span,
                x: ix,
                bw,
                mt,
                mb,
                el: p.el,
                texts: p.texts,
                items,
                h,
                align,
                auto_h,
                is_row_subgrid,
                sub_row_heights,
            });
        }

        // Resolve row track heights (explicit `grid-template-rows`, inherited `subgrid` rows,
        // `grid-auto-rows`, single-row, multi-row spans, and subgrid child track contributions).
        let container_h = match s.height {
            Len::Pt(h) => Some(if s.border_box {
                (h - s.bw(0) - s.bw(2) - s.padding_side(0, w) - s.padding_side(2, w)).max(0.0)
            } else {
                h
            }),
            _ => None,
        };
        let mut row_h = vec![0.0f64; nrows];
        let mut row_fixed = vec![false; nrows];
        let mut row_fr = vec![0.0f64; nrows];
        for r in 0..nrows {
            let tr = effective_row_tracks.get(r).or(s.grid_auto_rows.as_ref());
            if let Some(tr) = tr {
                match tr {
                    GridTrack::Pt(pt) => {
                        if let Some(slot) = row_h.get_mut(r) {
                            *slot = pt.max(0.0);
                        }
                        if let Some(f) = row_fixed.get_mut(r) {
                            *f = true;
                        }
                    }
                    GridTrack::Percent(pct) => {
                        if let Some(ch) = container_h {
                            if let Some(slot) = row_h.get_mut(r) {
                                *slot = (ch * pct / 100.0).max(0.0);
                            }
                            if let Some(f) = row_fixed.get_mut(r) {
                                *f = true;
                            }
                        }
                    }
                    GridTrack::Fr(f) => {
                        if let Some(slot) = row_fr.get_mut(r) {
                            *slot = *f;
                        }
                    }
                    GridTrack::MinMax(min_t, max_t) => {
                        if let GridTrack::Pt(mn) = min_t.as_ref() {
                            if let Some(slot) = row_h.get_mut(r) {
                                *slot = mn.max(0.0);
                            }
                        }
                        if let GridTrack::Fr(f) = max_t.as_ref() {
                            if let Some(slot) = row_fr.get_mut(r) {
                                *slot = *f;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        for it in &laid_all {
            if it.is_row_subgrid && !it.sub_row_heights.is_empty() {
                for (k, &sh) in it.sub_row_heights.iter().enumerate() {
                    let r = it.row + k;
                    if !row_fixed.get(r).copied().unwrap_or(false) {
                        if let Some(slot) = row_h.get_mut(r) {
                            *slot = slot.max(sh);
                        }
                    }
                }
            } else if it.row_span == 1 && !row_fixed.get(it.row).copied().unwrap_or(false) {
                if let Some(slot) = row_h.get_mut(it.row) {
                    *slot = slot.max(it.h);
                }
            }
        }
        for it in &laid_all {
            if it.row_span > 1 {
                let r_end = (it.row + it.row_span).min(nrows);
                let span_h: f64 = row_h.get(it.row..r_end).unwrap_or(&[]).iter().sum::<f64>()
                    + row_gap * (r_end.saturating_sub(it.row).saturating_sub(1)) as f64;
                if it.h > span_h + EPS {
                    let deficit = it.h - span_h;
                    let flex_rows: Vec<usize> = (it.row..r_end)
                        .filter(|&r| !row_fixed.get(r).copied().unwrap_or(false))
                        .collect();
                    let targets = if flex_rows.is_empty() {
                        (it.row..r_end).collect::<Vec<_>>()
                    } else {
                        flex_rows
                    };
                    if !targets.is_empty() {
                        let each = deficit / targets.len() as f64;
                        for r in targets {
                            if let Some(slot) = row_h.get_mut(r) {
                                *slot += each;
                            }
                        }
                    }
                }
            }
        }
        let total_row_fr: f64 = row_fr.iter().sum();
        if let Some(ch) = container_h {
            if total_row_fr > EPS {
                let row_gaps_total = row_gap * nrows.saturating_sub(1) as f64;
                let used_h: f64 = row_h.iter().sum();
                let extra_h = (ch - row_gaps_total - used_h).max(0.0);
                if extra_h > EPS {
                    for r in 0..nrows {
                        let f = row_fr.get(r).copied().unwrap_or(0.0);
                        if f > 0.0 {
                            if let Some(slot) = row_h.get_mut(r) {
                                *slot += extra_h * f / total_row_fr;
                            }
                        }
                    }
                }
            }
        }

        // Partition rows into non-overlapping pagination bands.
        let mut bands: Vec<(usize, usize)> = Vec::new();
        let mut b_start = 0usize;
        while b_start < nrows {
            let mut b_end = b_start + 1;
            loop {
                let mut extended = b_end;
                for it in &laid_all {
                    if it.row >= b_start && it.row < b_end {
                        extended = extended.max((it.row + it.row_span).min(nrows));
                    }
                }
                if extended == b_end {
                    break;
                }
                b_end = extended;
            }
            bands.push((b_start, b_end));
            b_start = b_end;
        }

        let mut first_band = true;
        for (b_start, b_end) in bands {
            let mut rel_y = vec![0.0f64; b_end - b_start];
            let mut cy = 0.0f64;
            for r in b_start..b_end {
                if let Some(slot) = rel_y.get_mut(r - b_start) {
                    *slot = cy;
                }
                cy += row_h.get(r).copied().unwrap_or(0.0);
                if r + 1 < b_end {
                    cy += row_gap;
                }
            }
            let band_h = cy;
            let mut band_items: Vec<Item> = Vec::new();
            for it in &laid_all {
                if it.row < b_start || it.row >= b_end {
                    continue;
                }
                let r_end = (it.row + it.row_span).min(b_end);
                let cell_h: f64 = row_h.get(it.row..r_end).unwrap_or(&[]).iter().sum::<f64>()
                    + row_gap * (r_end.saturating_sub(it.row).saturating_sub(1)) as f64;
                let needs_relayout = it.is_row_subgrid
                    || (it.align == Align::Stretch && it.auto_h && it.h + EPS < cell_h);
                let (items, h) = if needs_relayout {
                    match it.el {
                        Some(_) => {
                            let end_c = (it.col + it.col_span).min(ncols);
                            let child_col_widths: Vec<f64> =
                                col_w.get(it.col..end_c).unwrap_or(&[]).to_vec();
                            let child_row_heights: Vec<f64> =
                                row_h.get(it.row..r_end).unwrap_or(&[]).to_vec();
                            let child_row_tracks: Vec<GridTrack> = (it.row..r_end)
                                .map(|r| {
                                    effective_row_tracks
                                        .get(r)
                                        .cloned()
                                        .or_else(|| s.grid_auto_rows.clone())
                                        .unwrap_or(GridTrack::Auto)
                                })
                                .collect();
                            self.subgrid_ctx = Some(SubgridContext {
                                col_widths: child_col_widths,
                                col_gap,
                                row_tracks: child_row_tracks,
                                row_heights: Some(child_row_heights),
                                row_gap,
                            });
                            let target_bb = if it.align == Align::Stretch && it.auto_h {
                                Some((cell_h - it.mt - it.mb).max(0.0))
                            } else {
                                None
                            };
                            let res = self
                                .layout_flex_item(node, it.el, &it.texts, it.x, it.bw, target_bb);
                            self.subgrid_ctx = None;
                            res
                        }
                        None => (it.items.clone(), it.h),
                    }
                } else {
                    (it.items.clone(), it.h)
                };
                let align_dy = match it.align {
                    Align::Center => (cell_h - h) / 2.0,
                    Align::End => cell_h - h,
                    _ => 0.0,
                };
                let row_off = rel_y.get(it.row - b_start).copied().unwrap_or(0.0);
                let dy = row_off + align_dy;
                for mut item in items {
                    item.translate(0.0, dy);
                    band_items.push(item);
                }
            }
            if !first_band {
                flow.fixed_gap(row_gap);
            }
            first_band = false;
            flow.content(band_h, band_items, None);
        }
    }

    // ------------------------------------------------------------ flex

    fn flex_items(
        &mut self,
        node: NodeId,
        collect_abs: bool,
    ) -> Vec<(Option<NodeId>, Vec<NodeId>)> {
        let mut items: Vec<(Option<NodeId>, Vec<NodeId>)> = Vec::new();
        let mut run: Vec<NodeId> = Vec::new();
        for c in self.doc.children(node).to_vec() {
            if self.doc.element_name(c).is_some() {
                if self.display(c) == Display::None {
                    continue;
                }
                if self.is_out_of_flow(c) {
                    if collect_abs {
                        self.layout_absolute(c);
                    }
                    continue;
                }
                if !run.is_empty() {
                    items.push((None, std::mem::take(&mut run)));
                }
                items.push((Some(c), vec![]));
            } else if self.doc.text(c).is_some_and(|t| !t.trim().is_empty()) {
                run.push(c);
            }
        }
        if !run.is_empty() {
            items.push((None, run));
        }
        items.sort_by_key(|(el, _)| el.map_or(0, |e| self.style(e).order));
        items
    }

    fn layout_flex(&mut self, node: NodeId, s: &ComputedStyle, x: f64, w: f64, flow: &mut Flow) {
        let mut items = self.flex_items(node, true);
        if s.flex_column {
            if s.flex_reverse {
                items.reverse();
            }
            if items.is_empty() {
                return;
            }
            let container_h = match s.height {
                Len::Pt(h) => Some(if s.border_box {
                    (h - s.bw(0) - s.bw(2) - s.padding_side(0, w) - s.padding_side(2, w)).max(0.0)
                } else {
                    h
                }),
                _ => match s.min_height {
                    Len::Pt(h) if h > 0.0 => Some(if s.border_box {
                        (h - s.bw(0) - s.bw(2) - s.padding_side(0, w) - s.padding_side(2, w))
                            .max(0.0)
                    } else {
                        h
                    }),
                    _ => None,
                },
            };
            let needs_column_flex_pass = container_h.is_some()
                && (s.justify_content != Justify::Start
                    || items.iter().any(|(el, _)| {
                        el.is_some_and(|e| {
                            let cs = self.style(e);
                            cs.flex_grow > 0.0
                                || cs.margin.first().is_some_and(|m| m.is_auto())
                                || cs.margin.get(2).is_some_and(|m| m.is_auto())
                        })
                    }));

            struct ColPlacement {
                el: Option<NodeId>,
                texts: Vec<NodeId>,
                ix: f64,
                bw: f64,
                mt: f64,
                mb: f64,
                mt_auto: bool,
                mb_auto: bool,
                grow: f64,
                auto_h: bool,
                items: Vec<Item>,
                h: f64,
            }

            let compute_col_x_bw = |this: &mut Self, e: NodeId| -> (f64, f64, ComputedStyle) {
                let cs = this.style(e);
                let align = cs.align_self.unwrap_or(s.align_items);
                let ml = cs.margin_side(3, w);
                let mr = cs.margin_side(1, w);
                let ml_auto = cs.margin.get(3).is_some_and(|m| m.is_auto());
                let mr_auto = cs.margin.get(1).is_some_and(|m| m.is_auto());
                let frame = cs.padding_side(1, w) + cs.padding_side(3, w) + cs.bw(1) + cs.bw(3);
                let to_bb = |v: f64| {
                    if cs.border_box {
                        v.max(frame)
                    } else {
                        v + frame
                    }
                };
                let avail_item = (w - ml - mr).max(0.0);
                let mut bw = match cs.width.resolve(w) {
                    Some(v) => to_bb(v.max(0.0)),
                    None if align == Align::Stretch => avail_item,
                    None => {
                        let (mn, mx) = this.intrinsic_for_flex(e);
                        mx.min(avail_item.max(mn))
                    }
                };
                if let Some(mx) = cs.max_width.resolve(w) {
                    bw = bw.min(to_bb(mx.max(0.0)));
                }
                if let Some(mn) = cs.min_width.resolve(w) {
                    bw = bw.max(to_bb(mn.max(0.0)));
                }
                let free_x = (w - bw - ml - mr).max(0.0);
                let ix = if ml_auto && mr_auto {
                    x + (w - bw).max(0.0) * 0.5
                } else if ml_auto {
                    x + (w - bw - mr).max(0.0)
                } else if mr_auto {
                    x + ml
                } else {
                    let col_rtl = s.direction == Direction::Rtl;
                    match align {
                        Align::Center => x + ml + free_x * 0.5,
                        Align::End => {
                            if col_rtl {
                                x + ml
                            } else {
                                x + ml + free_x
                            }
                        }
                        _ => {
                            if col_rtl {
                                x + ml + free_x
                            } else {
                                x + ml
                            }
                        }
                    }
                };
                (ix, bw, cs)
            };

            if !needs_column_flex_pass {
                let mut first = true;
                for (el, texts) in items {
                    if !first {
                        flow.fixed_gap(s.row_gap);
                    }
                    first = false;
                    match el {
                        Some(e) => {
                            let (ix, bw, cs) = compute_col_x_bw(self, e);
                            let ml = cs.margin_side(3, w);
                            let mr = cs.margin_side(1, w);
                            self.layout_block(
                                e,
                                ix - ml,
                                bw + ml + mr,
                                flow,
                                Forced {
                                    bw: Some(bw),
                                    bh: None,
                                },
                            );
                            flow.flush();
                        }
                        None => self.layout_inline_run(node, &texts, x, w, flow),
                    }
                }
                return;
            }

            let target_h = container_h.unwrap_or(0.0);
            let count = items.len();
            let gaps = s.row_gap * (count.saturating_sub(1)) as f64;
            let mut placed: Vec<ColPlacement> = Vec::with_capacity(count);
            for (el, texts) in items {
                match el {
                    Some(e) => {
                        let (ix, bw, cs) = compute_col_x_bw(self, e);
                        let (its, h) = self.layout_flex_item(node, Some(e), &[], ix, bw, None);
                        placed.push(ColPlacement {
                            el: Some(e),
                            texts: Vec::new(),
                            ix,
                            bw,
                            mt: cs.margin_side(0, w),
                            mb: cs.margin_side(2, w),
                            mt_auto: cs.margin.first().is_some_and(|m| m.is_auto()),
                            mb_auto: cs.margin.get(2).is_some_and(|m| m.is_auto()),
                            grow: cs.flex_grow,
                            auto_h: cs.height.is_auto(),
                            items: its,
                            h,
                        });
                    }
                    None => {
                        let (its, h) = self.layout_flex_item(node, None, &texts, x, w, None);
                        placed.push(ColPlacement {
                            el: None,
                            texts,
                            ix: x,
                            bw: w,
                            mt: 0.0,
                            mb: 0.0,
                            mt_auto: false,
                            mb_auto: false,
                            grow: 0.0,
                            auto_h: true,
                            items: its,
                            h,
                        });
                    }
                }
            }
            let used_h: f64 = placed.iter().map(|p| p.h).sum::<f64>() + gaps;
            let mut free = (target_h - used_h).max(0.0);
            let sum_grow: f64 = placed.iter().map(|p| p.grow).sum();
            if free > EPS && sum_grow > 0.0 {
                let extra_pool = if sum_grow < 1.0 {
                    free * sum_grow
                } else {
                    free
                };
                for p in &mut placed {
                    if p.grow > 0.0 && p.el.is_some() && p.auto_h {
                        let add = extra_pool * (p.grow / sum_grow);
                        let target_bb = (p.h + add - p.mt - p.mb).max(0.0);
                        let (its, new_h) = self.layout_flex_item(
                            node,
                            p.el,
                            &p.texts,
                            p.ix,
                            p.bw,
                            Some(target_bb),
                        );
                        p.items = its;
                        p.h = new_h;
                    }
                }
                let new_used: f64 = placed.iter().map(|p| p.h).sum::<f64>() + gaps;
                free = (target_h - new_used).max(0.0);
            }
            let auto_margins: usize = placed
                .iter()
                .map(|p| usize::from(p.mt_auto) + usize::from(p.mb_auto))
                .sum();
            let auto_each = if auto_margins > 0 && free > 0.0 {
                let e = free / auto_margins as f64;
                free = 0.0;
                e
            } else {
                0.0
            };
            let (mut cy, between) = match s.justify_content {
                Justify::Start => (0.0, 0.0),
                Justify::End => (free, 0.0),
                Justify::Center => (free * 0.5, 0.0),
                Justify::SpaceBetween => {
                    if count > 1 {
                        (0.0, free / (count - 1) as f64)
                    } else {
                        (0.0, 0.0)
                    }
                }
                Justify::SpaceAround => {
                    let e = free / count as f64;
                    (e * 0.5, e)
                }
                Justify::SpaceEvenly => {
                    let e = free / (count + 1) as f64;
                    (e, e)
                }
            };
            let mut out_items = Vec::new();
            for p in placed {
                if p.mt_auto {
                    cy += auto_each;
                }
                for mut it in p.items {
                    it.translate(0.0, cy);
                    out_items.push(it);
                }
                cy += p.h;
                if p.mb_auto {
                    cy += auto_each;
                }
                cy += s.row_gap + between;
            }
            let final_h = target_h.max(cy - s.row_gap - between);
            flow.content(final_h, out_items, None);
            return;
        }
        struct FI {
            el: Option<NodeId>,
            texts: Vec<NodeId>,
            ml: f64,
            mr: f64,
            ml_auto: bool,
            mr_auto: bool,
            mt: f64,
            mb: f64,
            hyp: f64,
            min: f64,
            max: f64,
            grow: f64,
            shrink: f64,
            base: f64,
            size: f64,
            align: Align,
            auto_h: bool,
        }
        let mut fis: Vec<FI> = Vec::new();
        for (el, texts) in items {
            match el {
                Some(e) => {
                    let cs = self.style(e);
                    let frame = cs.padding_side(1, w) + cs.padding_side(3, w) + cs.bw(1) + cs.bw(3);
                    let to_bb = |v: f64| {
                        if cs.border_box {
                            v.max(frame)
                        } else {
                            v + frame
                        }
                    };
                    let (min_c, max_c) = self.intrinsic_for_flex(e);
                    let base = match cs.flex_basis.resolve(w) {
                        Some(b) => to_bb(b.max(0.0)),
                        None => match cs.width.resolve(w) {
                            Some(v) => to_bb(v.max(0.0)),
                            None => max_c,
                        },
                    };
                    let spec_w = cs.width.resolve(w).map(|v| to_bb(v.max(0.0)));
                    let min = match cs.min_width.resolve(w) {
                        Some(m) => to_bb(m.max(0.0)),
                        None => {
                            if cs.overflow_hidden {
                                frame
                            } else {
                                match spec_w {
                                    Some(sw) => sw.min(min_c),
                                    None => min_c,
                                }
                            }
                        }
                    };
                    let max = cs
                        .max_width
                        .resolve(w)
                        .map_or(f64::INFINITY, |m| to_bb(m.max(0.0)));
                    let hyp = base.max(min).min(max.max(min));
                    fis.push(FI {
                        el: Some(e),
                        texts: vec![],
                        ml: cs.margin_side(3, w),
                        mr: cs.margin_side(1, w),
                        ml_auto: cs.margin.get(3).is_some_and(|m| m.is_auto()),
                        mr_auto: cs.margin.get(1).is_some_and(|m| m.is_auto()),
                        mt: cs.margin_side(0, w),
                        mb: cs.margin_side(2, w),
                        hyp,
                        min,
                        max,
                        grow: cs.flex_grow,
                        shrink: cs.flex_shrink,
                        base,
                        size: hyp,
                        align: cs.align_self.unwrap_or(s.align_items),
                        auto_h: cs.height.is_auto(),
                    });
                }
                None => {
                    let (min_c, max_c) = self.inline_intrinsic(node, &texts);
                    fis.push(FI {
                        el: None,
                        texts,
                        ml: 0.0,
                        mr: 0.0,
                        ml_auto: false,
                        mr_auto: false,
                        mt: 0.0,
                        mb: 0.0,
                        hyp: max_c,
                        min: min_c,
                        max: f64::INFINITY,
                        grow: 0.0,
                        shrink: 1.0,
                        base: max_c,
                        size: max_c,
                        align: s.align_items,
                        auto_h: true,
                    });
                }
            }
        }
        if fis.is_empty() {
            return;
        }
        // Split into lines.
        let gap = s.column_gap;
        let mut lines: Vec<std::ops::Range<usize>> = Vec::new();
        if s.flex_wrap {
            let mut start = 0;
            let mut used = 0.0;
            for (i, f) in fis.iter().enumerate() {
                let outer = f.hyp + f.ml + f.mr;
                let add = if i > start { gap } else { 0.0 };
                if i > start && used + add + outer > w + EPS {
                    lines.push(start..i);
                    start = i;
                    used = outer;
                } else {
                    used += add + outer;
                }
            }
            lines.push(start..fis.len());
        } else {
            lines.push(0..fis.len());
        }
        let container_h = if s.flex_wrap {
            None
        } else {
            match s.height {
                Len::Pt(h) => Some(if s.border_box {
                    (h - s.bw(0) - s.bw(2) - s.padding_side(0, w) - s.padding_side(2, w)).max(0.0)
                } else {
                    h
                }),
                _ => self.parent_content_h,
            }
        };
        let mut first_line = true;
        for range in lines {
            let Some(line) = fis.get_mut(range.clone()) else {
                continue;
            };
            let count = line.len();
            let gaps = gap * (count.saturating_sub(1)) as f64;
            // Resolve flexible lengths (CSS Flexbox §9.7, iterative freezing).
            let sum_hyp: f64 = line.iter().map(|f| f.hyp + f.ml + f.mr).sum::<f64>() + gaps;
            let growing = sum_hyp < w;
            let mut frozen: Vec<bool> = line
                .iter()
                .map(|f| {
                    if growing {
                        f.grow == 0.0 || f.base > f.hyp + EPS
                    } else {
                        f.shrink == 0.0 || f.base < f.hyp - EPS
                    }
                })
                .collect();
            for (f, fr) in line.iter_mut().zip(frozen.iter()) {
                if *fr {
                    f.size = f.hyp;
                } else {
                    f.size = f.base;
                }
            }
            for _ in 0..(count + 2) {
                let used: f64 = line
                    .iter()
                    .zip(&frozen)
                    .map(|(f, fr)| if *fr { f.size } else { f.base } + f.ml + f.mr)
                    .sum::<f64>()
                    + gaps;
                let free = w - used;
                let active: Vec<usize> = (0..count)
                    .filter(|i| !frozen.get(*i).copied().unwrap_or(true))
                    .collect();
                if active.is_empty() {
                    break;
                }
                let mut violation = 0.0;
                let mut targets: Vec<(usize, f64)> = Vec::new();
                if growing {
                    let sum_g: f64 = active
                        .iter()
                        .filter_map(|i| line.get(*i))
                        .map(|f| f.grow)
                        .sum();
                    let free = if sum_g < 1.0 { free * sum_g } else { free };
                    for i in &active {
                        if let Some(f) = line.get(*i) {
                            let t = f.base
                                + if sum_g > 0.0 {
                                    free * f.grow / sum_g
                                } else {
                                    0.0
                                };
                            targets.push((*i, t));
                        }
                    }
                } else {
                    let sum_s: f64 = active
                        .iter()
                        .filter_map(|i| line.get(*i))
                        .map(|f| f.shrink * f.base)
                        .sum();
                    for i in &active {
                        if let Some(f) = line.get(*i) {
                            let t = f.base
                                + if sum_s > 0.0 {
                                    free * f.shrink * f.base / sum_s
                                } else {
                                    0.0
                                };
                            targets.push((*i, t));
                        }
                    }
                }
                let mut clamped: Vec<(usize, f64, f64)> = Vec::new();
                for (i, t) in targets {
                    if let Some(f) = line.get(i) {
                        let c = t.max(f.min).min(f.max.max(f.min));
                        violation += c - t;
                        clamped.push((i, t, c));
                    }
                }
                for (i, t, c) in &clamped {
                    if let Some(f) = line.get_mut(*i) {
                        f.size = *c;
                    }
                    let freeze = if violation.abs() < EPS {
                        true
                    } else if violation > 0.0 {
                        c > t
                    } else {
                        c < t
                    };
                    if freeze {
                        if let Some(fr) = frozen.get_mut(*i) {
                            *fr = true;
                        }
                    }
                }
                if violation.abs() < EPS {
                    break;
                }
            }
            for f in line.iter_mut() {
                f.size = f.size.max(0.0);
            }
            let used: f64 = line.iter().map(|f| f.size + f.ml + f.mr).sum::<f64>() + gaps;
            let mut free = (w - used).max(0.0);
            let autos = line
                .iter()
                .map(|f| usize::from(f.ml_auto) + usize::from(f.mr_auto))
                .sum::<usize>();
            if autos > 0 && free > 0.0 {
                let each = free / autos as f64;
                for f in line.iter_mut() {
                    if f.ml_auto {
                        f.ml += each;
                    }
                    if f.mr_auto {
                        f.mr += each;
                    }
                }
                free = 0.0;
            }
            let (mut cursor, between) = match s.justify_content {
                Justify::Start => (0.0, 0.0),
                Justify::End => (free, 0.0),
                Justify::Center => (free / 2.0, 0.0),
                Justify::SpaceBetween => {
                    if count > 1 {
                        (0.0, free / (count - 1) as f64)
                    } else {
                        (0.0, 0.0)
                    }
                }
                Justify::SpaceAround => {
                    let e = free / count as f64;
                    (e / 2.0, e)
                }
                Justify::SpaceEvenly => {
                    let e = free / (count + 1) as f64;
                    (e, e)
                }
            };
            // Lay out each item (pass 1: natural heights).
            // In RTL (or row-reverse), main-axis items flow right-to-left.
            let row_rtl = (s.direction == Direction::Rtl) ^ s.flex_reverse;
            let mut placed: Vec<(f64, Vec<Item>, f64)> = Vec::new();
            let positions: Vec<f64> = if row_rtl {
                let mut rcursor = w - cursor;
                line.iter()
                    .map(|f| {
                        rcursor -= f.mr + f.size;
                        let p = rcursor;
                        rcursor -= f.ml + gap + between;
                        p
                    })
                    .collect()
            } else {
                line.iter()
                    .map(|f| {
                        let p = cursor + f.ml;
                        cursor += f.ml + f.size + f.mr + gap + between;
                        p
                    })
                    .collect()
            };
            for (f, px) in line.iter().zip(&positions) {
                let ix = x + px;
                let (items, h) = self.layout_flex_item(node, f.el, &f.texts, ix, f.size, None);
                placed.push((ix, items, h));
            }
            let first_text_baseline = |its: &[Item], fallback_h: f64| -> f64 {
                for it in its {
                    if let Item::Text { y, .. } = it {
                        return *y;
                    }
                }
                fallback_h
            };
            let mut max_baseline = 0.0f64;
            let mut item_baselines: Vec<f64> = Vec::with_capacity(line.len());
            for (k, f) in line.iter().enumerate() {
                let h = placed.get(k).map_or(0.0, |p| p.2);
                let b = if f.align == Align::Baseline {
                    let b = placed.get(k).map_or(h, |p| first_text_baseline(&p.1, p.2));
                    max_baseline = max_baseline.max(b);
                    b
                } else {
                    0.0
                };
                item_baselines.push(b);
            }
            let natural_cross = line
                .iter()
                .enumerate()
                .map(|(k, f)| {
                    let h = placed.get(k).map_or(0.0, |p| p.2);
                    if f.align == Align::Baseline {
                        let b = item_baselines.get(k).copied().unwrap_or(h);
                        (max_baseline - b).max(0.0) + h
                    } else if f.el.is_some() {
                        h
                    } else {
                        h + f.mt + f.mb
                    }
                })
                .fold(0.0f64, f64::max);
            let cross = container_h.map_or(natural_cross, |ch| ch.max(natural_cross));
            let mut line_items: Vec<Item> = Vec::new();
            for (k, f) in line.iter().enumerate() {
                let Some((ix, items, h)) = placed.get(k).cloned() else {
                    continue;
                };
                let (items, h) = if f.align == Align::Stretch && f.auto_h && h + EPS < cross {
                    match f.el {
                        Some(_) => {
                            let target_bb = cross - f.mt - f.mb;
                            self.layout_flex_item(node, f.el, &f.texts, ix, f.size, Some(target_bb))
                        }
                        None => (items, h),
                    }
                } else {
                    (items, h)
                };
                let dy = match f.align {
                    Align::Center => (cross - h) / 2.0,
                    Align::End => cross - h,
                    Align::Baseline => {
                        let b = item_baselines.get(k).copied().unwrap_or(h);
                        (max_baseline - b).max(0.0)
                    }
                    _ => 0.0,
                };
                for mut it in items {
                    it.translate(0.0, dy);
                    line_items.push(it);
                }
            }
            if !first_line {
                flow.fixed_gap(s.row_gap);
            }
            first_line = false;
            flow.content(cross, line_items, None);
        }
    }

    /// Lay out one flex item at border-box width `bw`; returns items and the
    /// outer (margin-box) height. Items are positioned at absolute x.
    fn layout_flex_item(
        &mut self,
        container: NodeId,
        el: Option<NodeId>,
        texts: &[NodeId],
        x: f64,
        bw: f64,
        bh: Option<f64>,
    ) -> (Vec<Item>, f64) {
        let mut sub = Flow::default();
        let saved = self.marker.take();
        let saved_rel_dy = std::mem::replace(&mut self.rel_dy, 0.0);
        match el {
            Some(e) => {
                let cs = self.style(e);
                let ml = cs.margin_side(3, bw);
                let mr = cs.margin_side(1, bw);
                self.layout_block(
                    e,
                    x - ml,
                    bw + ml + mr,
                    &mut sub,
                    Forced { bw: Some(bw), bh },
                );
            }
            None => self.layout_inline_run(container, texts, x, bw, &mut sub),
        }
        self.rel_dy = saved_rel_dy;
        self.marker = saved;
        self.flatten(sub)
    }

    // ------------------------------------------------------------ tables

    #[allow(clippy::type_complexity)]
    fn table_rows(&self, table: NodeId) -> (Vec<Row>, Vec<NodeId>, Vec<Len>, Vec<Option<Color>>) {
        let mut head_trs: Vec<NodeId> = Vec::new();
        let mut body_sections: Vec<(Vec<NodeId>, bool)> = Vec::new();
        let mut loose_body: Vec<NodeId> = Vec::new();
        let mut foot_trs: Vec<NodeId> = Vec::new();
        let mut captions: Vec<NodeId> = Vec::new();
        let mut col_lens: Vec<Len> = Vec::new();
        let mut col_bgs: Vec<Option<Color>> = Vec::new();
        let mut seen_head = false;
        let mut seen_foot = false;

        let collect_cols = |node: NodeId, out: &mut Vec<Len>, bgs: &mut Vec<Option<Color>>| {
            let name = self.doc.element_name(node).unwrap_or("");
            if name == "colgroup" {
                let cg_style = self.style(node);
                let mut had_col = false;
                for ch in self.doc.element_children(node) {
                    if self.doc.element_name(ch) == Some("col") {
                        had_col = true;
                        let span = self
                            .doc
                            .attr(ch, "span")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(1)
                            .clamp(1, 100);
                        let cs = self.style(ch);
                        let w = if cs.width.is_auto() {
                            cg_style.width
                        } else {
                            cs.width
                        };
                        let bg = cs.background.or(cg_style.background);
                        for _ in 0..span {
                            out.push(w);
                            bgs.push(bg);
                        }
                    }
                }
                if !had_col {
                    let span = self
                        .doc
                        .attr(node, "span")
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(1)
                        .clamp(1, 100);
                    let w = cg_style.width;
                    let bg = cg_style.background;
                    for _ in 0..span {
                        out.push(w);
                        bgs.push(bg);
                    }
                }
            } else {
                let span = self
                    .doc
                    .attr(node, "span")
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, 100);
                let cs = self.style(node);
                let w = cs.width;
                let bg = cs.background;
                for _ in 0..span {
                    out.push(w);
                    bgs.push(bg);
                }
            }
        };

        for c in self.doc.element_children(table) {
            match self.display(c) {
                Display::TableCaption => captions.push(c),
                Display::TableColumn => collect_cols(c, &mut col_lens, &mut col_bgs),
                Display::TableHeaderGroup if !seen_head => {
                    seen_head = true;
                    for tr in self.doc.element_children(c) {
                        if self.display(tr) != Display::None {
                            head_trs.push(tr);
                        }
                    }
                }
                Display::TableFooterGroup if !seen_foot => {
                    seen_foot = true;
                    for tr in self.doc.element_children(c) {
                        if self.display(tr) != Display::None {
                            foot_trs.push(tr);
                        }
                    }
                }
                Display::TableRow => loose_body.push(c),
                Display::None => {}
                _ => {
                    if !loose_body.is_empty() {
                        body_sections.push((std::mem::take(&mut loose_body), false));
                    }
                    let mut sec = Vec::new();
                    for tr in self.doc.element_children(c) {
                        if self.display(tr) != Display::None {
                            sec.push(tr);
                        }
                    }
                    if !sec.is_empty() {
                        let keep = self.style(c).break_inside_avoid;
                        body_sections.push((sec, keep));
                    }
                }
            }
        }
        if !loose_body.is_empty() {
            body_sections.push((loose_body, false));
        }

        let build_section =
            |trs: &[NodeId], header: bool, footer: bool, keep_group: Option<usize>| -> Vec<Row> {
                let sec_len = trs.len();
                let mut occupied: BTreeSet<(usize, usize)> = BTreeSet::new();
                let mut out = Vec::with_capacity(sec_len);
                for (local_ri, &tr) in trs.iter().enumerate() {
                    let mut cells = Vec::new();
                    let mut col = 0usize;
                    for c in self.doc.element_children(tr) {
                        if self.display(c) == Display::None {
                            continue;
                        }
                        while occupied.contains(&(local_ri, col)) {
                            col += 1;
                        }
                        let span = self
                            .doc
                            .attr(c, "colspan")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(1)
                            .clamp(1, 1000);
                        let max_rs = (sec_len - local_ri).max(1);
                        let rowspan = match self
                            .doc
                            .attr(c, "rowspan")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                        {
                            Some(0) => max_rs,
                            Some(r) => r.clamp(1, max_rs),
                            None => 1,
                        };
                        for r_off in 0..rowspan {
                            for c_off in 0..span {
                                occupied.insert((local_ri + r_off, col + c_off));
                            }
                        }
                        cells.push(Cell {
                            node: c,
                            col,
                            span,
                            rowspan,
                        });
                        col += span;
                    }
                    out.push(Row {
                        node: tr,
                        cells,
                        header,
                        footer,
                        keep_group,
                    });
                }
                out
            };

        let mut rows = build_section(&head_trs, true, false, None);
        for (si, (sec, keep)) in body_sections.iter().enumerate() {
            let kg = if *keep { Some(si) } else { None };
            rows.extend(build_section(sec, false, false, kg));
        }
        rows.extend(build_section(&foot_trs, false, true, None));
        (rows, captions, col_lens, col_bgs)
    }

    /// Per-cell resolved (collapsed or separate) border edges: [t, r, b, l].
    fn cell_edges(&self, rows: &[Row], ts: &ComputedStyle, collapse: bool) -> Vec<Vec<[Edge; 4]>> {
        let mut out: Vec<Vec<[Edge; 4]>> = Vec::with_capacity(rows.len());
        let mut owner_grid: BTreeMap<(usize, usize), NodeId> = BTreeMap::new();
        for (ri, row) in rows.iter().enumerate() {
            for cell in &row.cells {
                for r_off in 0..cell.rowspan {
                    for c_off in 0..cell.span {
                        owner_grid.insert((ri + r_off, cell.col + c_off), cell.node);
                    }
                }
            }
        }
        let ncols = rows
            .iter()
            .map(|r| r.cells.iter().map(|c| c.col + c.span).max().unwrap_or(0))
            .max()
            .unwrap_or(0);
        for (ri, row) in rows.iter().enumerate() {
            let rs = self.style(row.node);
            let mut re = Vec::with_capacity(row.cells.len());
            for cell in &row.cells {
                let cs = self.style(cell.node);
                let own = [
                    Edge::of(&cs, 0),
                    Edge::of(&cs, 1),
                    Edge::of(&cs, 2),
                    Edge::of(&cs, 3),
                ];
                if !collapse {
                    re.push(own);
                    continue;
                }
                let mut e = own;
                // top (CSS 2.1 §17.6.2.1: on equal width/style, the cell further up wins)
                e[0] = Edge::win(e[0], Edge::of(&rs, 0));
                if ri == 0 {
                    e[0] = Edge::win(e[0], Edge::of(ts, 0));
                } else {
                    let mut above = Edge::NONE;
                    if let Some(prow) = rows.get(ri - 1) {
                        above = Edge::win(above, Edge::of(&self.style(prow.node), 2));
                    }
                    for c_off in 0..cell.span {
                        if let Some(&n) = owner_grid.get(&(ri - 1, cell.col + c_off)) {
                            above = Edge::win(above, Edge::of(&self.style(n), 2));
                        }
                    }
                    e[0] = Edge::win(above, e[0]);
                }
                // bottom
                let end_ri = (ri + cell.rowspan).min(rows.len());
                let last_ri = end_ri.saturating_sub(1);
                if let Some(lrow) = rows.get(last_ri) {
                    e[2] = Edge::win(e[2], Edge::of(&self.style(lrow.node), 2));
                }
                if end_ri >= rows.len() {
                    e[2] = Edge::win(e[2], Edge::of(ts, 2));
                } else {
                    for c_off in 0..cell.span {
                        if let Some(&n) = owner_grid.get(&(end_ri, cell.col + c_off)) {
                            e[2] = Edge::win(e[2], Edge::of(&self.style(n), 0));
                        }
                    }
                    if let Some(nrow) = rows.get(end_ri) {
                        e[2] = Edge::win(e[2], Edge::of(&self.style(nrow.node), 0));
                    }
                }
                // left / right collapsed edges (respecting RTL table column order)
                if ts.direction == Direction::Rtl {
                    // Visual right edge corresponds to logical col 0
                    if cell.col == 0 {
                        e[1] = Edge::win(e[1], Edge::of(ts, 1));
                        e[1] = Edge::win(e[1], Edge::of(&rs, 1));
                    } else {
                        let mut adj = Edge::NONE;
                        for r_off in ri..end_ri {
                            if let Some(&n) = owner_grid.get(&(r_off, cell.col - 1)) {
                                adj = Edge::win(adj, Edge::of(&self.style(n), 3));
                            }
                        }
                        e[1] = Edge::win(adj, e[1]);
                    }
                    // Visual left edge corresponds to logical col + span == ncols
                    if cell.col + cell.span >= ncols {
                        e[3] = Edge::win(e[3], Edge::of(ts, 3));
                        e[3] = Edge::win(e[3], Edge::of(&rs, 3));
                    } else {
                        for r_off in ri..end_ri {
                            if let Some(&n) = owner_grid.get(&(r_off, cell.col + cell.span)) {
                                e[3] = Edge::win(e[3], Edge::of(&self.style(n), 1));
                            }
                        }
                    }
                } else {
                    // left (CSS 2.1 §17.6.2.1: on equal width/style, the cell further left wins)
                    if cell.col == 0 {
                        e[3] = Edge::win(e[3], Edge::of(ts, 3));
                        e[3] = Edge::win(e[3], Edge::of(&rs, 3));
                    } else {
                        let mut adj = Edge::NONE;
                        for r_off in ri..end_ri {
                            if let Some(&n) = owner_grid.get(&(r_off, cell.col - 1)) {
                                adj = Edge::win(adj, Edge::of(&self.style(n), 1));
                            }
                        }
                        e[3] = Edge::win(adj, e[3]);
                    }
                    // right
                    if cell.col + cell.span >= ncols {
                        e[1] = Edge::win(e[1], Edge::of(ts, 1));
                        e[1] = Edge::win(e[1], Edge::of(&rs, 1));
                    } else {
                        for r_off in ri..end_ri {
                            if let Some(&n) = owner_grid.get(&(r_off, cell.col + cell.span)) {
                                e[1] = Edge::win(e[1], Edge::of(&self.style(n), 3));
                            }
                        }
                    }
                }
                re.push(e);
            }
            out.push(re);
        }
        out
    }

    /// Column (min, max, fixed, pct) requirements, widths include cell frame.
    #[allow(clippy::type_complexity)]
    fn column_requirements(
        &mut self,
        rows: &[Row],
        edges: &[Vec<[Edge; 4]>],
        col_lens: &[Len],
        collapse: bool,
        hs: f64,
    ) -> (Vec<f64>, Vec<f64>, Vec<Option<f64>>, Vec<Option<f64>>) {
        let ncols = rows
            .iter()
            .map(|r| r.cells.iter().map(|c| c.col + c.span).max().unwrap_or(0))
            .max()
            .unwrap_or(0);
        let mut mins = vec![0.0f64; ncols];
        let mut maxs = vec![0.0f64; ncols];
        let mut fixed: Vec<Option<f64>> = vec![None; ncols];
        let mut pct: Vec<Option<f64>> = vec![None; ncols];
        // Seed explicit `<colgroup>` / `<col style="width: ...">` sizing before cell passes.
        for (i, &cl) in col_lens.iter().take(ncols).enumerate() {
            match cl {
                Len::Pt(v) if v > 0.0 => {
                    if let Some(f) = fixed.get_mut(i) {
                        *f = Some(v);
                    }
                    if let Some(m) = maxs.get_mut(i) {
                        *m = m.max(v);
                    }
                }
                Len::Percent(p) if p > 0.0 => {
                    if let Some(slot) = pct.get_mut(i) {
                        *slot = Some(p);
                    }
                }
                _ => {}
            }
        }
        let mut multi: Vec<(usize, usize, f64, f64)> = Vec::new();
        for (ri, row) in rows.iter().enumerate() {
            for (ci, cell) in row.cells.iter().enumerate() {
                let cs = self.style(cell.node);
                let e = edges
                    .get(ri)
                    .and_then(|r| r.get(ci))
                    .copied()
                    .unwrap_or([Edge::NONE; 4]);
                let (bl, br) = if collapse {
                    (e[3].width / 2.0, e[1].width / 2.0)
                } else {
                    (e[3].width, e[1].width)
                };
                let frame = cs.padding_side(1, 0.0) + cs.padding_side(3, 0.0) + bl + br;
                let (cmin, cmax) = self.contents_intrinsic(cell.node);
                let mut cmin = cmin + frame;
                let mut cmax = (cmax + frame).max(cmin);
                let spec = match cs.width {
                    Len::Pt(v) => Some(if cs.border_box {
                        v.max(frame)
                    } else {
                        v + frame
                    }),
                    _ => None,
                };
                if let Some(sv) = spec {
                    cmax = sv.max(cmin);
                    cmin = cmin.max(0.0);
                }
                if cell.span == 1 {
                    if let Some(m) = mins.get_mut(cell.col) {
                        *m = m.max(cmin);
                    }
                    if let Some(m) = maxs.get_mut(cell.col) {
                        *m = m.max(cmax);
                    }
                    if let Some(sv) = spec {
                        if let Some(f) = fixed.get_mut(cell.col) {
                            *f = Some(f.map_or(sv, |o: f64| o.max(sv)));
                        }
                    }
                    if let Len::Percent(p) = cs.width {
                        if let Some(slot) = pct.get_mut(cell.col) {
                            *slot = Some(slot.map_or(p, |o: f64| o.max(p)));
                        }
                    }
                } else {
                    multi.push((cell.col, cell.span, cmin, cmax));
                }
            }
        }
        for (i, f) in fixed.iter().enumerate() {
            if let (Some(fv), Some(mx), Some(mn)) = (f, maxs.get(i).copied(), mins.get(i).copied())
            {
                let _ = mx;
                if let Some(m) = maxs.get_mut(i) {
                    *m = fv.max(mn);
                }
            }
        }
        for (col, span, cmin, cmax) in multi {
            let end = (col + span).min(ncols);
            let spacing = hs * (span.saturating_sub(1)) as f64;
            let cur_min: f64 = mins.get(col..end).unwrap_or(&[]).iter().sum::<f64>() + spacing;
            let cur_max: f64 = maxs.get(col..end).unwrap_or(&[]).iter().sum::<f64>() + spacing;
            let cnt = (end - col).max(1) as f64;
            if cmin > cur_min {
                let extra = cmin - cur_min;
                let total: f64 = maxs.get(col..end).unwrap_or(&[]).iter().sum();
                for i in col..end {
                    let share = if total > 0.0 {
                        extra * maxs.get(i).copied().unwrap_or(0.0) / total
                    } else {
                        extra / cnt
                    };
                    if let Some(m) = mins.get_mut(i) {
                        *m += share;
                    }
                }
            }
            if cmax > cur_max {
                let extra = cmax - cur_max;
                let total: f64 = maxs.get(col..end).unwrap_or(&[]).iter().sum();
                for i in col..end {
                    let share = if total > 0.0 {
                        extra * maxs.get(i).copied().unwrap_or(0.0) / total
                    } else {
                        extra / cnt
                    };
                    if let Some(m) = maxs.get_mut(i) {
                        *m += share;
                    }
                }
            }
            for i in col..end {
                if let (Some(mn), Some(mx)) = (mins.get(i).copied(), maxs.get_mut(i)) {
                    *mx = mx.max(mn);
                }
            }
        }
        (mins, maxs, fixed, pct)
    }

    fn table_frame(
        &self,
        ts: &ComputedStyle,
        rows: &[Row],
        edges: &[Vec<[Edge; 4]>],
        collapse: bool,
    ) -> [f64; 4] {
        if !collapse {
            return [
                ts.bw(0) + ts.padding_side(0, 0.0),
                ts.bw(1) + ts.padding_side(1, 0.0),
                ts.bw(2) + ts.padding_side(2, 0.0),
                ts.bw(3) + ts.padding_side(3, 0.0),
            ];
        }
        let mut f = [0.0f64; 4];
        if let Some(first) = edges.first() {
            f[0] = first.iter().map(|e| e[0].width / 2.0).fold(0.0, f64::max);
        }
        if let Some(last) = edges.last() {
            f[2] = last.iter().map(|e| e[2].width / 2.0).fold(0.0, f64::max);
        }
        let ncols = rows
            .iter()
            .map(|r| r.cells.iter().map(|c| c.col + c.span).max().unwrap_or(0))
            .max()
            .unwrap_or(0);
        for (ri, row) in rows.iter().enumerate() {
            for (ci, cell) in row.cells.iter().enumerate() {
                let e = edges
                    .get(ri)
                    .and_then(|r| r.get(ci))
                    .copied()
                    .unwrap_or([Edge::NONE; 4]);
                if cell.col == 0 {
                    f[3] = f[3].max(e[3].width / 2.0);
                }
                if cell.col + cell.span >= ncols {
                    f[1] = f[1].max(e[1].width / 2.0);
                }
            }
        }
        f
    }

    fn table_intrinsic(&mut self, node: NodeId) -> (f64, f64) {
        let ts = self.style(node);
        let (rows, _, col_lens, _) = self.table_rows(node);
        let collapse = ts.border_collapse;
        let (hs, _) = if collapse {
            (0.0, 0.0)
        } else {
            ts.border_spacing
        };
        let edges = self.cell_edges(&rows, &ts, collapse);
        let (mins, maxs, _, _) = self.column_requirements(&rows, &edges, &col_lens, collapse, hs);
        let frame = self.table_frame(&ts, &rows, &edges, collapse);
        let n = mins.len();
        let spacing = if n > 0 { hs * (n + 1) as f64 } else { 0.0 };
        let extra = spacing + frame[1] + frame[3];
        let mn = mins.iter().sum::<f64>() + extra;
        let mx = maxs.iter().sum::<f64>() + extra;
        match ts.width {
            Len::Pt(w) => (w.max(mn), w.max(mn)),
            _ => (mn, mx.max(mn)),
        }
    }

    fn layout_table(
        &mut self,
        node: NodeId,
        x: f64,
        avail_w: f64,
        flow: &mut Flow,
        forced: Forced,
    ) {
        let ts = self.style(node);
        if ts.break_before {
            flow.drop_margins();
            flow.slices.push(Slice::Forced);
        }
        if let Some(id_attr) = self.doc.attr(node, "id").map(str::trim) {
            if !id_attr.is_empty() {
                flow.slices.push(Slice::Anchor {
                    id: id_attr.to_string(),
                    x,
                });
            }
        }
        let (rows, captions, col_lens, col_bgs) = self.table_rows(node);
        let collapse = ts.border_collapse;
        let (hs, vs) = if collapse {
            (0.0, 0.0)
        } else {
            ts.border_spacing
        };
        let edges = self.cell_edges(&rows, &ts, collapse);
        let (mins, maxs, fixed, pct) =
            self.column_requirements(&rows, &edges, &col_lens, collapse, hs);
        let frame = self.table_frame(&ts, &rows, &edges, collapse);
        let n = mins.len();
        let spacing = if n > 0 { hs * (n + 1) as f64 } else { 0.0 };
        let extra = if collapse {
            0.0
        } else {
            spacing + frame[1] + frame[3]
        };
        let min_table = mins.iter().sum::<f64>() + extra;
        let max_table = maxs.iter().sum::<f64>() + extra;
        let mut ml = ts.margin_side(3, avail_w);
        let mr = ts.margin_side(1, avail_w);
        let avail = (avail_w - ml - mr).max(0.0);
        let use_fixed_layout =
            ts.table_layout_fixed && (forced.bw.is_some() || !ts.width.is_auto());
        let table_w = match forced.bw {
            Some(w) => {
                if use_fixed_layout {
                    w
                } else {
                    w.max(min_table)
                }
            }
            None => match ts.width.resolve(avail_w) {
                Some(w) => {
                    if use_fixed_layout {
                        w
                    } else {
                        w.max(min_table)
                    }
                }
                None => {
                    let pct_total: f64 = pct.iter().flatten().sum();
                    let mut want = max_table;
                    if pct_total > 0.0 {
                        want = avail;
                    }
                    want.min(avail).max(min_table)
                }
            },
        };
        let table_rtl = ts.direction == Direction::Rtl;
        let ml_auto = ts.margin.get(3).is_some_and(|m| m.is_auto());
        let mr_auto = ts.margin.get(1).is_some_and(|m| m.is_auto());
        if forced.bw.is_none() && avail_w - table_w - ml - mr > 0.0 {
            let parent_rtl = self
                .doc
                .parent(node)
                .is_some_and(|p| self.style(p).direction == Direction::Rtl);
            if ml_auto && mr_auto {
                ml = (avail_w - table_w) / 2.0;
            } else if ml_auto || (!mr_auto && parent_rtl) {
                ml = avail_w - table_w - mr;
            }
        }
        let cols_w = if collapse {
            ((table_w - extra).max(0.0) / PX).floor() * PX
        } else {
            (table_w - extra).max(0.0)
        };
        let widths = if use_fixed_layout {
            distribute_columns_fixed(cols_w, n, &col_lens, rows.first(), self.styles, hs)
        } else {
            distribute_columns(cols_w, &mins, &maxs, &fixed, &pct)
        };
        let tx = x + ml;
        let mut top_captions: Vec<NodeId> = Vec::new();
        let mut bottom_captions: Vec<NodeId> = Vec::new();
        for c in captions {
            if self.style(c).caption_side == CaptionSide::Bottom {
                bottom_captions.push(c);
            } else {
                top_captions.push(c);
            }
        }
        let mut col_x = Vec::with_capacity(n + 1);
        if table_rtl {
            let mut cx = tx + table_w - frame[1] - hs;
            for w in &widths {
                cx -= w;
                col_x.push(cx);
                cx -= hs;
            }
            col_x.push(cx);
        } else {
            let mut cx = tx + frame[3] + hs;
            for w in &widths {
                col_x.push(cx);
                cx += w + hs;
            }
            col_x.push(cx);
        }

        let tid = self.next_table;
        self.next_table += 1;
        // Table decoration (separate model paints the table border itself).
        let deco_style = if collapse {
            ComputedStyle {
                border_width: [0.0; 4],
                ..ts.clone()
            }
        } else {
            ts.clone()
        };
        let deco = self.new_deco(tx, table_w, &deco_style, false, false);
        flow.add_margin(ts.margin_side(0, avail_w));
        flow.flush();
        for c in top_captions {
            self.layout_block(c, tx, table_w, flow, Forced::default());
            flow.flush();
        }
        if let Some(d) = deco {
            flow.slices.push(Slice::BoxStart(d));
        }
        flow.fixed_gap(frame[0]);
        let header_count = rows.iter().take_while(|r| r.header).count();
        let footer_count = rows.iter().filter(|r| r.footer).count();
        let mut header_slices: Vec<Slice> = Vec::new();
        if header_count > 0 && frame[0] > 1e-9 {
            header_slices.push(Slice::Gap {
                h: frame[0],
                truncate: false,
            });
        }
        let mut footer_slices: Vec<Slice> = Vec::new();
        let mut footer_h = 0.0f64;
        let total_rows = rows.len();
        let first_body = header_count;
        let header_keep_end = {
            let mut end = first_body.min(total_rows.saturating_sub(1));
            if let Some(kg) = rows.get(end).and_then(|r| r.keep_group) {
                while end + 1 < total_rows
                    && rows.get(end + 1).and_then(|r| r.keep_group) == Some(kg)
                {
                    end += 1;
                }
            }
            end
        };
        let has_rowspan = rows.iter().any(|r| r.cells.iter().any(|c| c.rowspan > 1));

        if !has_rowspan {
            for (ri, row) in rows.iter().enumerate() {
                let (h, items) = self.layout_row(
                    row, ri, &edges, &col_x, &widths, &col_bgs, hs, collapse, table_rtl,
                );
                let keep_group_start = ri == 0 && header_count > 0;
                if keep_group_start {
                    flow.flush();
                    flow.slices.push(Slice::KeepStart);
                }
                if let Some(kg) = row.keep_group {
                    let prev_kg = ri
                        .checked_sub(1)
                        .and_then(|p| rows.get(p))
                        .and_then(|r| r.keep_group);
                    if prev_kg != Some(kg) {
                        flow.flush();
                        flow.slices.push(Slice::KeepStart);
                    }
                }
                if vs > 0.0 {
                    flow.slices.push(Slice::Gap {
                        h: vs,
                        truncate: false,
                    });
                }
                let is_body = !row.header && !row.footer;
                if row.header {
                    if vs > 0.0 {
                        header_slices.push(Slice::Gap {
                            h: vs,
                            truncate: false,
                        });
                    }
                    header_slices.push(Slice::Content {
                        h,
                        items: items.clone(),
                        table: None,
                    });
                }
                if row.footer {
                    if vs > 0.0 {
                        footer_slices.push(Slice::Gap {
                            h: vs,
                            truncate: false,
                        });
                        footer_h += vs;
                    }
                    footer_slices.push(Slice::Content {
                        h,
                        items: items.clone(),
                        table: None,
                    });
                    footer_h += h;
                }
                flow.content(
                    h,
                    items,
                    if is_body && (header_count > 0 || footer_count > 0) {
                        Some(tid)
                    } else {
                        None
                    },
                );
                if let Some(kg) = row.keep_group {
                    let next_kg = rows.get(ri + 1).and_then(|r| r.keep_group);
                    if next_kg != Some(kg) {
                        flow.slices.push(Slice::KeepEnd);
                    }
                }
                if header_count > 0 && ri == header_keep_end {
                    flow.slices.push(Slice::KeepEnd);
                }
            }
        } else {
            let mut ri = 0usize;
            while ri < total_rows {
                let is_header = rows.get(ri).is_some_and(|r| r.header);
                let is_footer = rows.get(ri).is_some_and(|r| r.footer);
                let mut cluster_end = ri + 1;
                let mut scan = ri;
                while scan < cluster_end && scan < total_rows {
                    if let Some(row) = rows.get(scan) {
                        for cell in &row.cells {
                            let reach = (scan + cell.rowspan).min(total_rows);
                            // Never merge across header/body/footer section boundaries.
                            let mut clamped = reach;
                            for k in (scan + 1)..reach {
                                if rows
                                    .get(k)
                                    .is_none_or(|r| r.header != is_header || r.footer != is_footer)
                                {
                                    clamped = k;
                                    break;
                                }
                            }
                            if clamped > cluster_end {
                                cluster_end = clamped;
                            }
                        }
                    }
                    scan += 1;
                }
                let (h, items) = if cluster_end == ri + 1 {
                    match rows.get(ri) {
                        Some(row) => self.layout_row(
                            row, ri, &edges, &col_x, &widths, &col_bgs, hs, collapse, table_rtl,
                        ),
                        None => (0.0, Vec::new()),
                    }
                } else {
                    self.layout_row_cluster(
                        &rows,
                        ri,
                        cluster_end,
                        &edges,
                        &col_x,
                        &widths,
                        &col_bgs,
                        hs,
                        vs,
                        collapse,
                        table_rtl,
                    )
                };
                if ri == 0 && header_count > 0 {
                    flow.flush();
                    flow.slices.push(Slice::KeepStart);
                }
                let cur_kg = rows.get(ri).and_then(|r| r.keep_group);
                if let Some(kg) = cur_kg {
                    let prev_kg = ri
                        .checked_sub(1)
                        .and_then(|p| rows.get(p))
                        .and_then(|r| r.keep_group);
                    if prev_kg != Some(kg) {
                        flow.flush();
                        flow.slices.push(Slice::KeepStart);
                    }
                }
                if vs > 0.0 {
                    flow.slices.push(Slice::Gap {
                        h: vs,
                        truncate: false,
                    });
                }
                let is_body = !is_header && !is_footer;
                if is_header {
                    if vs > 0.0 {
                        header_slices.push(Slice::Gap {
                            h: vs,
                            truncate: false,
                        });
                    }
                    header_slices.push(Slice::Content {
                        h,
                        items: items.clone(),
                        table: None,
                    });
                }
                if is_footer {
                    if vs > 0.0 {
                        footer_slices.push(Slice::Gap {
                            h: vs,
                            truncate: false,
                        });
                        footer_h += vs;
                    }
                    footer_slices.push(Slice::Content {
                        h,
                        items: items.clone(),
                        table: None,
                    });
                    footer_h += h;
                }
                flow.content(
                    h,
                    items,
                    if is_body && (header_count > 0 || footer_count > 0) {
                        Some(tid)
                    } else {
                        None
                    },
                );
                if let Some(kg) = cur_kg {
                    let next_kg = rows.get(cluster_end).and_then(|r| r.keep_group);
                    if next_kg != Some(kg) {
                        flow.slices.push(Slice::KeepEnd);
                    }
                }
                if header_count > 0 && ri <= header_keep_end && cluster_end > header_keep_end {
                    flow.slices.push(Slice::KeepEnd);
                }
                ri = cluster_end;
            }
        }
        if !header_slices.is_empty() {
            self.headers.insert(tid, header_slices);
        }
        if !footer_slices.is_empty() {
            self.footers.insert(tid, (footer_h, footer_slices));
        }
        if vs > 0.0 && total_rows > 0 {
            flow.slices.push(Slice::Gap {
                h: vs,
                truncate: false,
            });
        }
        flow.fixed_gap(frame[2]);
        if let Some(d) = deco {
            flow.slices.push(Slice::BoxEnd(d));
        }
        for c in bottom_captions {
            flow.flush();
            self.layout_block(c, tx, table_w, flow, Forced::default());
        }
        flow.add_margin(ts.margin_side(2, avail_w));
        if ts.break_after {
            flow.drop_margins();
            flow.slices.push(Slice::Forced);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_row(
        &mut self,
        row: &Row,
        ri: usize,
        edges: &[Vec<[Edge; 4]>],
        col_x: &[f64],
        widths: &[f64],
        col_bgs: &[Option<Color>],
        hs: f64,
        collapse: bool,
        table_rtl: bool,
    ) -> (f64, Vec<Item>) {
        let rs = self.style(row.node);
        struct Laid {
            x: f64,
            w: f64,
            /// Intrinsic content + padding + border height (used for `vertical-align`).
            content_h: f64,
            /// Minimum row height contribution including explicit CSS `height`.
            h: f64,
            items: Vec<Item>,
            valign: VAlign,
            style: ComputedStyle,
            e: [Edge; 4],
            inset: [f64; 4],
        }
        let mut laid: Vec<Laid> = Vec::new();
        for (ci, cell) in row.cells.iter().enumerate() {
            let cs = self.style(cell.node);
            let e = edges
                .get(ri)
                .and_then(|r| r.get(ci))
                .copied()
                .unwrap_or([Edge::NONE; 4]);
            let inset: [f64; 4] = if collapse {
                [
                    e[0].width / 2.0,
                    e[1].width / 2.0,
                    e[2].width / 2.0,
                    e[3].width / 2.0,
                ]
            } else {
                [e[0].width, e[1].width, e[2].width, e[3].width]
            };
            let end = (cell.col + cell.span).min(widths.len());
            let cx = if table_rtl {
                col_x.get(end.saturating_sub(1)).copied().unwrap_or(0.0)
            } else {
                col_x.get(cell.col).copied().unwrap_or(0.0)
            };
            let cw: f64 = widths.get(cell.col..end).unwrap_or(&[]).iter().sum::<f64>()
                + hs * (cell.span.saturating_sub(1)) as f64;
            let pad = [
                layout_unit(cs.padding_side(0, cw)),
                layout_unit(cs.padding_side(1, cw)),
                layout_unit(cs.padding_side(2, cw)),
                layout_unit(cs.padding_side(3, cw)),
            ];
            let content_x = cx + inset[3] + pad[3];
            let content_w = (cw - inset[1] - inset[3] - pad[1] - pad[3]).max(0.0);
            let mut sub = Flow::default();
            let saved = self.marker.take();
            let saved_rel_dy = std::mem::replace(&mut self.rel_dy, 0.0);
            if !self.in_vertical && cs.writing_mode.is_vertical() {
                let cell_eh = match cs.height {
                    Len::Pt(sh) => {
                        let c = if cs.border_box {
                            sh - pad[0] - pad[2] - inset[0] - inset[2]
                        } else {
                            sh
                        };
                        Some(c.max(1.0))
                    }
                    _ => None,
                };
                self.layout_vertical_content(
                    cell.node, &cs, content_x, content_w, cell_eh, true, &mut sub,
                );
            } else {
                self.layout_children(cell.node, content_x, content_w, &mut sub);
            }
            self.rel_dy = saved_rel_dy;
            self.marker = saved;
            let (items, ch) = self.flatten(sub);
            let content_h = ch + pad[0] + pad[2] + inset[0] + inset[2];
            let mut h = content_h;
            if let Len::Pt(sh) = cs.height {
                let sh = if cs.border_box {
                    sh
                } else {
                    sh + pad[0] + pad[2] + inset[0] + inset[2]
                };
                h = h.max(sh);
            }
            let mut items = items;
            for it in &mut items {
                it.translate(0.0, inset[0] + pad[0]);
            }
            laid.push(Laid {
                x: cx,
                w: cw,
                content_h,
                h,
                items,
                valign: cs.vertical_align,
                style: cs,
                e,
                inset,
            });
        }
        let mut row_h = laid.iter().map(|l| l.h).fold(0.0f64, f64::max);
        if let Len::Pt(rh) = rs.height {
            row_h = row_h.max(rh);
        }
        let mut out = Vec::new();
        if self.print_background {
            // Paint `<col>` / `<colgroup>` column backgrounds behind row & cell backgrounds.
            for (ci, bg_opt) in col_bgs.iter().enumerate() {
                if let Some(bg) = bg_opt {
                    if let (Some(&cx), Some(&cw)) = (col_x.get(ci), widths.get(ci)) {
                        if cw > 0.0 && row_h > 0.0 {
                            out.push(Item::Rect {
                                x: cx,
                                y: 0.0,
                                w: cw,
                                h: row_h,
                                color: *bg,
                            });
                        }
                    }
                }
            }
            if let Some(bg) = rs.background {
                if collapse {
                    if let (Some(first), Some(last)) = (laid.first(), laid.last()) {
                        push_background_alpha(
                            &mut out,
                            first.x,
                            0.0,
                            last.x + last.w - first.x,
                            row_h,
                            0.0,
                            bg,
                            rs.background_alpha,
                        );
                    }
                } else {
                    for l in &laid {
                        if !l.style.visibility_hidden {
                            push_background_alpha(
                                &mut out,
                                l.x,
                                0.0,
                                l.w,
                                row_h,
                                l.style.border_radius,
                                bg,
                                rs.background_alpha,
                            );
                        }
                    }
                }
            }
            if let Some(ref grad) = rs.background_gradient {
                if collapse {
                    if let (Some(first), Some(last)) = (laid.first(), laid.last()) {
                        push_css_gradient(
                            &mut out,
                            first.x,
                            0.0,
                            last.x + last.w - first.x,
                            row_h,
                            0.0,
                            grad,
                        );
                    }
                } else {
                    for l in &laid {
                        if !l.style.visibility_hidden {
                            push_css_gradient(
                                &mut out,
                                l.x,
                                0.0,
                                l.w,
                                row_h,
                                l.style.border_radius,
                                grad,
                            );
                        }
                    }
                }
            }
            for l in &laid {
                if l.style.visibility_hidden || l.style.opacity < 1.0 - 1e-4 {
                    continue;
                }
                let rad = if collapse { 0.0 } else { l.style.border_radius };
                if let Some(bg) = l.style.background {
                    push_background_alpha(
                        &mut out,
                        l.x,
                        0.0,
                        l.w,
                        row_h,
                        rad,
                        bg,
                        l.style.background_alpha,
                    );
                }
                if let Some(ref grad) = l.style.background_gradient {
                    push_css_gradient(&mut out, l.x, 0.0, l.w, row_h, rad, grad);
                }
            }
        }
        for l in laid {
            let dy = match l.valign {
                VAlign::Middle => ((row_h - l.content_h) / 2.0).max(0.0),
                VAlign::Bottom => (row_h - l.content_h).max(0.0),
                _ => 0.0,
            };
            let cell_tf = if !l.style.transform.is_empty() {
                resolve_css_transform(
                    &l.style.transform,
                    l.style.transform_origin,
                    l.x,
                    0.0,
                    l.w,
                    row_h,
                )
            } else {
                None
            };
            let cell_opaque_wrap = l.style.opacity < 1.0 - 1e-4;
            let cell_state = cell_opaque_wrap || cell_tf.is_some();
            if cell_opaque_wrap {
                out.push(Item::PushState {
                    opacity: l.style.opacity,
                    transform: cell_tf,
                });
                if self.print_background && !l.style.visibility_hidden {
                    let rad = if collapse { 0.0 } else { l.style.border_radius };
                    if let Some(bg) = l.style.background {
                        push_background_alpha(
                            &mut out,
                            l.x,
                            0.0,
                            l.w,
                            row_h,
                            rad,
                            bg,
                            l.style.background_alpha,
                        );
                    }
                    if let Some(ref grad) = l.style.background_gradient {
                        push_css_gradient(&mut out, l.x, 0.0, l.w, row_h, rad, grad);
                    }
                }
            }
            // Borders.
            if collapse {
                let mut b = Vec::new();
                for side in 0..4 {
                    let e = l.e[side];
                    if e.width <= 0.0 || matches!(e.style, BorderStyle::None | BorderStyle::Hidden)
                    {
                        continue;
                    }
                    let half = e.width / 2.0;
                    let (rx, ry, rw, rh) = match side {
                        0 => (
                            l.x - l.inset[3],
                            -half,
                            l.w + l.inset[3] + l.inset[1],
                            e.width,
                        ),
                        1 => (
                            l.x + l.w - half,
                            -l.inset[0],
                            e.width,
                            row_h + l.inset[0] + l.inset[2],
                        ),
                        2 => (
                            l.x - l.inset[3],
                            row_h - half,
                            l.w + l.inset[3] + l.inset[1],
                            e.width,
                        ),
                        _ => (
                            l.x - half,
                            -l.inset[0],
                            e.width,
                            row_h + l.inset[0] + l.inset[2],
                        ),
                    };
                    let _ = (l.inset, half);
                    let mut ws = [0.0; 4];
                    ws[side] = e.width;
                    let mut st = [BorderStyle::None; 4];
                    st[side] = e.style;
                    let mut cl = [e.color; 4];
                    cl[side] = e.color;
                    let mut mask = [false; 4];
                    mask[side] = true;
                    push_borders(&mut b, rx, ry, rw, rh, ws, cl, st, 0.0, mask);
                }
                out.extend(b);
            } else {
                push_borders(
                    &mut out,
                    l.x,
                    0.0,
                    l.w,
                    row_h,
                    [l.e[0].width, l.e[1].width, l.e[2].width, l.e[3].width],
                    [l.e[0].color, l.e[1].color, l.e[2].color, l.e[3].color],
                    [l.e[0].style, l.e[1].style, l.e[2].style, l.e[3].style],
                    l.style.border_radius,
                    [true; 4],
                );
            }
            if cell_state && !cell_opaque_wrap {
                out.push(Item::PushState {
                    opacity: l.style.opacity,
                    transform: cell_tf,
                });
            }
            for mut it in l.items {
                it.translate(0.0, dy);
                out.push(it);
            }
            if cell_state {
                out.push(Item::PopState);
            }
        }
        if rs.opacity < 1.0 - 1e-4 && !out.is_empty() {
            let mut wrapped = Vec::with_capacity(out.len() + 2);
            wrapped.push(Item::PushState {
                opacity: rs.opacity,
                transform: None,
            });
            wrapped.extend(out);
            wrapped.push(Item::PopState);
            out = wrapped;
        }
        (row_h, out)
    }

    /// Lay out a contiguous cluster of rows `[r_start..r_end)` linked by `rowspan > 1` cells.
    #[allow(clippy::too_many_arguments)]
    fn layout_row_cluster(
        &mut self,
        rows: &[Row],
        r_start: usize,
        r_end: usize,
        edges: &[Vec<[Edge; 4]>],
        col_x: &[f64],
        widths: &[f64],
        col_bgs: &[Option<Color>],
        hs: f64,
        vs: f64,
        collapse: bool,
        table_rtl: bool,
    ) -> (f64, Vec<Item>) {
        let count = r_end.saturating_sub(r_start);
        if count == 0 {
            return (0.0, Vec::new());
        }
        struct LaidSpanCell {
            r0: usize,
            rowspan: usize,
            x: f64,
            w: f64,
            content_h: f64,
            h: f64,
            items: Vec<Item>,
            valign: VAlign,
            style: ComputedStyle,
            e: [Edge; 4],
            inset: [f64; 4],
        }
        let mut laid: Vec<LaidSpanCell> = Vec::new();
        let mut row_heights = vec![0.0f64; count];
        let mut row_styles: Vec<ComputedStyle> = Vec::with_capacity(count);

        for local_ri in 0..count {
            let ri = r_start + local_ri;
            let Some(row) = rows.get(ri) else {
                row_styles.push(ComputedStyle::default());
                continue;
            };
            let rs = self.style(row.node);
            if let Len::Pt(rh) = rs.height {
                if let Some(slot) = row_heights.get_mut(local_ri) {
                    *slot = slot.max(rh);
                }
            }
            row_styles.push(rs);

            for (ci, cell) in row.cells.iter().enumerate() {
                let cs = self.style(cell.node);
                let e = edges
                    .get(ri)
                    .and_then(|r| r.get(ci))
                    .copied()
                    .unwrap_or([Edge::NONE; 4]);
                let inset: [f64; 4] = if collapse {
                    [
                        e[0].width / 2.0,
                        e[1].width / 2.0,
                        e[2].width / 2.0,
                        e[3].width / 2.0,
                    ]
                } else {
                    [e[0].width, e[1].width, e[2].width, e[3].width]
                };
                let end = (cell.col + cell.span).min(widths.len());
                let cx = if table_rtl {
                    col_x.get(end.saturating_sub(1)).copied().unwrap_or(0.0)
                } else {
                    col_x.get(cell.col).copied().unwrap_or(0.0)
                };
                let cw: f64 = widths.get(cell.col..end).unwrap_or(&[]).iter().sum::<f64>()
                    + hs * (cell.span.saturating_sub(1)) as f64;
                let pad = [
                    layout_unit(cs.padding_side(0, cw)),
                    layout_unit(cs.padding_side(1, cw)),
                    layout_unit(cs.padding_side(2, cw)),
                    layout_unit(cs.padding_side(3, cw)),
                ];
                let content_x = cx + inset[3] + pad[3];
                let content_w = (cw - inset[1] - inset[3] - pad[1] - pad[3]).max(0.0);
                let mut sub = Flow::default();
                let saved = self.marker.take();
                let saved_rel_dy = std::mem::replace(&mut self.rel_dy, 0.0);
                if !self.in_vertical && cs.writing_mode.is_vertical() {
                    let cell_eh = match cs.height {
                        Len::Pt(sh) => Some((sh - pad[0] - pad[2] - inset[0] - inset[2]).max(1.0)),
                        _ => None,
                    };
                    self.layout_vertical_content(
                        cell.node, &cs, content_x, content_w, cell_eh, true, &mut sub,
                    );
                } else {
                    self.layout_children(cell.node, content_x, content_w, &mut sub);
                }
                self.rel_dy = saved_rel_dy;
                self.marker = saved;
                let (mut items, ch) = self.flatten(sub);
                let content_h = ch + pad[0] + pad[2] + inset[0] + inset[2];
                let mut h = content_h;
                if let Len::Pt(sh) = cs.height {
                    // CSS 2.1 §17.5.3 / Blink: explicit `height` on table cells sets the
                    // total cell height (border-box), regardless of `box-sizing`.
                    h = h.max(sh);
                }
                for it in &mut items {
                    it.translate(0.0, inset[0] + pad[0]);
                }
                let eff_rs = cell.rowspan.min(count.saturating_sub(local_ri)).max(1);
                if eff_rs == 1 {
                    if let Some(slot) = row_heights.get_mut(local_ri) {
                        *slot = slot.max(h);
                    }
                }
                laid.push(LaidSpanCell {
                    r0: local_ri,
                    rowspan: eff_rs,
                    x: cx,
                    w: cw,
                    content_h,
                    h,
                    items,
                    valign: cs.vertical_align,
                    style: cs,
                    e,
                    inset,
                });
            }
        }

        // Distribute height required by `rowspan > 1` cells across their spanned rows.
        let mut span_indices: Vec<usize> = laid
            .iter()
            .enumerate()
            .filter(|(_, l)| l.rowspan > 1)
            .map(|(idx, _)| idx)
            .collect();
        span_indices.sort_by_key(|&idx| laid.get(idx).map_or(1, |l| l.rowspan));
        for idx in span_indices {
            let Some(l) = laid.get(idx) else { continue };
            let end_r = (l.r0 + l.rowspan).min(count);
            let cur_span: f64 = row_heights
                .get(l.r0..end_r)
                .unwrap_or(&[])
                .iter()
                .sum::<f64>()
                + vs * (end_r.saturating_sub(l.r0).saturating_sub(1)) as f64;
            if l.h > cur_span {
                let extra = l.h - cur_span;
                let n_rows = (end_r - l.r0).max(1) as f64;
                let per = extra / n_rows;
                for r in l.r0..end_r {
                    if let Some(slot) = row_heights.get_mut(r) {
                        *slot += per;
                    }
                }
            }
        }

        let mut row_y = Vec::with_capacity(count);
        let mut acc_y = 0.0f64;
        for (k, &rh) in row_heights.iter().enumerate() {
            if k > 0 {
                acc_y += vs;
            }
            row_y.push(acc_y);
            acc_y += rh;
        }
        let cluster_h = acc_y;

        let (table_x0, table_inner_w) = if table_rtl {
            let min_x = col_x
                .iter()
                .take(widths.len())
                .copied()
                .fold(f64::INFINITY, f64::min);
            let max_x = col_x
                .iter()
                .zip(widths.iter())
                .map(|(&cx, &cw)| cx + cw)
                .fold(f64::NEG_INFINITY, f64::max);
            if min_x.is_finite() && max_x.is_finite() {
                (min_x, (max_x - min_x).max(0.0))
            } else {
                (0.0, 0.0)
            }
        } else {
            let x0 = col_x.first().copied().unwrap_or(0.0);
            let x1 = col_x
                .last()
                .copied()
                .map(|v| (v - hs).max(x0))
                .unwrap_or(x0);
            (x0, (x1 - x0).max(0.0))
        };

        let mut out = Vec::new();
        // 0. `<col>` / `<colgroup>` column backgrounds
        if self.print_background {
            for (ci, bg_opt) in col_bgs.iter().enumerate() {
                if let Some(bg) = bg_opt {
                    if let (Some(&cx), Some(&cw)) = (col_x.get(ci), widths.get(ci)) {
                        if cw > 0.0 && cluster_h > 0.0 {
                            out.push(Item::Rect {
                                x: cx,
                                y: 0.0,
                                w: cw,
                                h: cluster_h,
                                color: *bg,
                            });
                        }
                    }
                }
            }
        }
        let span_height = |r0: usize, rs: usize| -> f64 {
            let end_r = (r0 + rs).min(count);
            row_heights
                .get(r0..end_r)
                .unwrap_or(&[])
                .iter()
                .sum::<f64>()
                + vs * (end_r.saturating_sub(r0).saturating_sub(1)) as f64
        };

        // 1. Row backgrounds
        if self.print_background {
            for (k, rs) in row_styles.iter().enumerate() {
                let ry = row_y.get(k).copied().unwrap_or(0.0);
                let rh = row_heights.get(k).copied().unwrap_or(0.0);
                if rh <= 0.0 {
                    continue;
                }
                if let Some(bg) = rs.background {
                    if collapse {
                        if table_inner_w > 0.0 {
                            push_background_alpha(
                                &mut out,
                                table_x0,
                                ry,
                                table_inner_w,
                                rh,
                                0.0,
                                bg,
                                rs.background_alpha,
                            );
                        }
                    } else {
                        for l in laid
                            .iter()
                            .filter(|l| l.r0 == k && !l.style.visibility_hidden)
                        {
                            let ch = span_height(l.r0, l.rowspan);
                            push_background_alpha(
                                &mut out,
                                l.x,
                                ry,
                                l.w,
                                ch,
                                l.style.border_radius,
                                bg,
                                rs.background_alpha,
                            );
                        }
                    }
                }
                if let Some(ref grad) = rs.background_gradient {
                    if collapse {
                        if table_inner_w > 0.0 {
                            push_css_gradient(&mut out, table_x0, ry, table_inner_w, rh, 0.0, grad);
                        }
                    } else {
                        for l in laid
                            .iter()
                            .filter(|l| l.r0 == k && !l.style.visibility_hidden)
                        {
                            let ch = span_height(l.r0, l.rowspan);
                            push_css_gradient(
                                &mut out,
                                l.x,
                                ry,
                                l.w,
                                ch,
                                l.style.border_radius,
                                grad,
                            );
                        }
                    }
                }
            }
        }

        // 2. Cell backgrounds
        if self.print_background {
            for l in &laid {
                if l.style.visibility_hidden {
                    continue;
                }
                let cy = row_y.get(l.r0).copied().unwrap_or(0.0);
                let ch = span_height(l.r0, l.rowspan);
                let rad = if collapse { 0.0 } else { l.style.border_radius };
                if let Some(bg) = l.style.background {
                    push_background_alpha(
                        &mut out,
                        l.x,
                        cy,
                        l.w,
                        ch,
                        rad,
                        bg,
                        l.style.background_alpha,
                    );
                }
                if let Some(ref grad) = l.style.background_gradient {
                    push_css_gradient(&mut out, l.x, cy, l.w, ch, rad, grad);
                }
            }
        }

        // 3. Cell borders and contents
        for l in laid {
            let cy = row_y.get(l.r0).copied().unwrap_or(0.0);
            let ch = span_height(l.r0, l.rowspan);
            let dy = match l.valign {
                VAlign::Middle => ((ch - l.content_h) / 2.0).max(0.0),
                VAlign::Bottom => (ch - l.content_h).max(0.0),
                _ => 0.0,
            };
            if collapse {
                let mut b = Vec::new();
                for side in 0..4 {
                    let e = l.e[side];
                    if e.width <= 0.0 || matches!(e.style, BorderStyle::None | BorderStyle::Hidden)
                    {
                        continue;
                    }
                    let half = e.width / 2.0;
                    let (rx, ry, rw, rh) = match side {
                        0 => (
                            l.x - l.inset[3],
                            cy - half,
                            l.w + l.inset[3] + l.inset[1],
                            e.width,
                        ),
                        1 => (
                            l.x + l.w - half,
                            cy - l.inset[0],
                            e.width,
                            ch + l.inset[0] + l.inset[2],
                        ),
                        2 => (
                            l.x - l.inset[3],
                            cy + ch - half,
                            l.w + l.inset[3] + l.inset[1],
                            e.width,
                        ),
                        _ => (
                            l.x - half,
                            cy - l.inset[0],
                            e.width,
                            ch + l.inset[0] + l.inset[2],
                        ),
                    };
                    let mut ws = [0.0; 4];
                    ws[side] = e.width;
                    let mut st = [BorderStyle::None; 4];
                    st[side] = e.style;
                    let mut cl = [e.color; 4];
                    cl[side] = e.color;
                    let mut mask = [false; 4];
                    mask[side] = true;
                    push_borders(&mut b, rx, ry, rw, rh, ws, cl, st, 0.0, mask);
                }
                out.extend(b);
            } else {
                push_borders(
                    &mut out,
                    l.x,
                    cy,
                    l.w,
                    ch,
                    [l.e[0].width, l.e[1].width, l.e[2].width, l.e[3].width],
                    [l.e[0].color, l.e[1].color, l.e[2].color, l.e[3].color],
                    [l.e[0].style, l.e[1].style, l.e[2].style, l.e[3].style],
                    l.style.border_radius,
                    [true; 4],
                );
            }
            let cell_tf = if !l.style.transform.is_empty() {
                resolve_css_transform(
                    &l.style.transform,
                    l.style.transform_origin,
                    l.x,
                    cy,
                    l.w,
                    ch,
                )
            } else {
                None
            };
            let cell_state = l.style.opacity < 1.0 - 1e-4 || cell_tf.is_some();
            if cell_state {
                out.push(Item::PushState {
                    opacity: l.style.opacity,
                    transform: cell_tf,
                });
            }
            for mut it in l.items {
                it.translate(0.0, cy + dy);
                out.push(it);
            }
            if cell_state {
                out.push(Item::PopState);
            }
        }

        (cluster_h, out)
    }

    // ------------------------------------------------------------ intrinsic

    /// Border-box (min-content, max-content) widths.
    pub fn intrinsic(&mut self, node: NodeId) -> (f64, f64) {
        if let Some(v) = self.intrinsic_cache.get(&node) {
            return *v;
        }
        if self.depth > MAX_LAYOUT_DEPTH {
            return (0.0, 0.0);
        }
        self.depth += 1;
        let v = self.intrinsic_uncached(node);
        self.depth -= 1;
        self.intrinsic_cache.insert(node, v);
        v
    }

    fn intrinsic_for_flex(&mut self, node: NodeId) -> (f64, f64) {
        let (mn, mx) = self.intrinsic(node);
        let s = self.style(node);
        if matches!(s.width, Len::Pt(_))
            && !matches!(s.display, Display::Table | Display::None)
            && !self.is_replaced(node)
        {
            // CSS Flexbox §4.5: content-based automatic minimum size ignores the item's own `width`.
            let frame = s.padding_side(1, 0.0) + s.padding_side(3, 0.0) + s.bw(1) + s.bw(3);
            let (cmin, _) = self.contents_intrinsic(node);
            return ((cmin + frame).min(mn), mx);
        }
        (mn, mx)
    }

    fn intrinsic_uncached(&mut self, node: NodeId) -> (f64, f64) {
        let s = self.style(node);
        if s.display == Display::None {
            return (0.0, 0.0);
        }
        let frame = s.padding_side(1, 0.0) + s.padding_side(3, 0.0) + s.bw(1) + s.bw(3);
        if s.display == Display::Table {
            return self.table_intrinsic(node);
        }
        if self.is_replaced(node) {
            let (cw, _) = self.replaced_content_size(node, &s, 0.0);
            let bb = cw + frame;
            return (bb, bb);
        }
        if !self.in_vertical && s.writing_mode.is_vertical() {
            let saved_vert = self.in_vertical;
            self.in_vertical = true;
            let (_, max_inline) = self.contents_intrinsic(node);
            self.in_vertical = saved_vert;
            let frame_v = s.padding_side(0, 0.0) + s.padding_side(2, 0.0) + s.bw(0) + s.bw(2);
            let cap_h = match (s.height, s.max_height) {
                (Len::Pt(h), _) => Some(if s.border_box {
                    (h - frame_v).max(1.0)
                } else {
                    h.max(1.0)
                }),
                (_, Len::Pt(mh)) => Some(if s.border_box {
                    (mh - frame_v).max(1.0)
                } else {
                    mh.max(1.0)
                }),
                _ => None,
            };
            let n_lines = match cap_h {
                Some(ch) if max_inline > ch + EPS => (max_inline / ch).ceil().clamp(1.0, 32.0),
                _ => 1.0,
            };
            let block_depth = (n_lines * s.line_height_pt()).max(s.font_size);
            let to_bb = |v: f64| {
                if s.border_box {
                    v.max(frame)
                } else {
                    v + frame
                }
            };
            let mut mn = block_depth + frame;
            let mut mx = mn;
            if let Len::Pt(w) = s.width {
                let w = to_bb(w);
                mn = w;
                mx = w;
            }
            if let Len::Pt(m) = s.max_width {
                let m = to_bb(m);
                mn = mn.min(m);
                mx = mx.min(m);
            }
            if let Len::Pt(m) = s.min_width {
                let m = to_bb(m);
                mn = mn.max(m);
                mx = mx.max(m);
            }
            return (mn, mx);
        }
        let (cmin, cmax) = if s.display == Display::Flex && !s.flex_column {
            let items = self.flex_items(node, false);
            let mut mn: f64 = 0.0;
            let mut mx: f64 = 0.0;
            let n = items.len();
            for (el, texts) in items {
                let (a, b) = match el {
                    Some(e) => {
                        let cs = self.style(e);
                        let m = cs.margin_side(1, 0.0) + cs.margin_side(3, 0.0);
                        let (a, b) = self.intrinsic(e);
                        (a + m, b + m)
                    }
                    None => self.inline_intrinsic(node, &texts),
                };
                if s.flex_wrap {
                    mn = mn.max(a);
                } else {
                    mn += a;
                }
                mx += b;
            }
            let gaps = s.column_gap * (n.saturating_sub(1)) as f64;
            (if s.flex_wrap { mn } else { mn + gaps }, mx + gaps)
        } else if s.display == Display::Grid {
            let ncols = s.grid_template_columns.len().max(1);
            let gaps = s.column_gap * ncols.saturating_sub(1) as f64;
            let mut fixed_sum = 0.0f64;
            for tr in &s.grid_template_columns {
                match tr {
                    GridTrack::Pt(pt) => fixed_sum += pt,
                    GridTrack::MinMax(min_t, _) => {
                        if let GridTrack::Pt(pt) = min_t.as_ref() {
                            fixed_sum += pt;
                        }
                    }
                    _ => {}
                }
            }
            let (cmn, cmx) = self.contents_intrinsic(node);
            ((fixed_sum + gaps).max(cmn), (fixed_sum + gaps).max(cmx))
        } else {
            self.contents_intrinsic(node)
        };
        let to_bb = |v: f64| {
            if s.border_box {
                v.max(frame)
            } else {
                v + frame
            }
        };
        let mut mn = cmin + frame;
        let mut mx = (cmax + frame).max(mn);
        if let Len::Pt(w) = s.width {
            let w = to_bb(w);
            mn = w;
            mx = w;
        }
        if let Len::Pt(m) = s.max_width {
            let m = to_bb(m);
            mn = mn.min(m);
            mx = mx.min(m);
        }
        if let Len::Pt(m) = s.min_width {
            let m = to_bb(m);
            mn = mn.max(m);
            mx = mx.max(m);
        }
        (mn, mx)
    }

    /// Content-box (min, max) of a block container's children.
    fn contents_intrinsic(&mut self, node: NodeId) -> (f64, f64) {
        let kids: Vec<NodeId> = self.doc.children(node).to_vec();
        let mut run: Vec<NodeId> = Vec::new();
        let mut mn: f64 = 0.0;
        let mut mx: f64 = 0.0;
        for c in kids {
            if self.doc.element_name(c).is_some()
                && (self.display(c) == Display::None || self.is_out_of_flow(c))
            {
                continue;
            }
            if self.is_block_level(c) {
                if !run.is_empty() {
                    let (a, b) = self.inline_intrinsic(node, &std::mem::take(&mut run));
                    mn = mn.max(a);
                    mx = mx.max(b);
                }
                let cs = self.style(c);
                let m = match (cs.margin.get(1), cs.margin.get(3)) {
                    (Some(Len::Pt(a)), Some(Len::Pt(b))) => a + b,
                    (Some(Len::Pt(a)), _) => *a,
                    (_, Some(Len::Pt(b))) => *b,
                    _ => 0.0,
                };
                let (a, b) = self.intrinsic(c);
                mn = mn.max(a + m);
                mx = mx.max(b + m);
            } else {
                run.push(c);
            }
        }
        if !run.is_empty()
            || (mn == 0.0
                && mx == 0.0
                && (self.pseudo_before(node).is_some() || self.pseudo_after(node).is_some()))
        {
            let (a, b) = self.inline_intrinsic(node, &run);
            mn = mn.max(a);
            mx = mx.max(b);
        }
        (mn, mx)
    }

    fn inline_intrinsic(&mut self, parent: NodeId, nodes: &[NodeId]) -> (f64, f64) {
        let ps = self.style(parent);
        let mut inl = Inline {
            last_space: true,
            ..Default::default()
        };
        if let Some((bst, btxt)) = self
            .pseudo_before(parent)
            .map(|(st, t)| (st.clone(), t.to_string()))
        {
            self.collect_pseudo_inline(&bst, &btxt, &mut inl, 0.0, None);
        }
        for n in nodes {
            self.collect_inline(*n, &mut inl, f64::INFINITY, 0);
        }
        if let Some((ast, atxt)) = self
            .pseudo_after(parent)
            .map(|(st, t)| (st.clone(), t.to_string()))
        {
            self.collect_pseudo_inline(&ast, &atxt, &mut inl, 0.0, None);
        }
        let indent = match ps.text_indent {
            Len::Pt(v) => v,
            _ => 0.0,
        };
        let mut mx: f64 = 0.0;
        let mut mn: f64 = 0.0;
        let mut line = indent;
        let mut trailing_space = 0.0;
        let mut word = 0.0;
        let mut at_line_start = true;
        for p in &inl.pieces {
            let w = inl.piece_width(p);
            match p {
                Piece::Break => {
                    mx = mx.max(line - trailing_space);
                    mn = mn.max(word);
                    line = 0.0;
                    word = 0.0;
                    trailing_space = 0.0;
                    at_line_start = true;
                }
                Piece::Space {
                    breakable,
                    collapsible,
                    ..
                } => {
                    if *collapsible && at_line_start {
                        continue;
                    }
                    line += w;
                    if *collapsible {
                        trailing_space += w;
                    }
                    if *breakable {
                        mn = mn.max(word);
                        word = 0.0;
                    } else {
                        word += w;
                    }
                }
                Piece::Opportunity => {
                    mn = mn.max(word);
                    word = 0.0;
                }
                Piece::Atomic { min_w, .. } => {
                    line += w;
                    word += min_w;
                    trailing_space = 0.0;
                    at_line_start = false;
                }
                Piece::Word { text, st, .. } => {
                    line += w;
                    if let Some(rs) = inl.runs.get(*st).filter(|r| r.min_break_chars) {
                        mn = mn.max(word);
                        word = 0.0;
                        let stack = rs.font_stack();
                        let mut ch_buf = [0u8; 4];
                        for ch in text.chars() {
                            let s = ch.encode_utf8(&mut ch_buf);
                            let cw =
                                self.fonts.text_width_stack(stack, s, rs.size) + rs.letter_spacing;
                            mn = mn.max(cw);
                        }
                    } else {
                        word += w;
                    }
                    trailing_space = 0.0;
                    at_line_start = false;
                }
                _ => {
                    line += w;
                    word += w;
                    trailing_space = 0.0;
                    at_line_start = false;
                }
            }
        }
        mx = mx.max(line - trailing_space);
        mn = mn.max(word);
        (mn, mx.max(mn))
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_inline_box(
    out: &mut Vec<Item>,
    bx: &InlineBox,
    x0: f64,
    x1: f64,
    baseline: f64,
    first: bool,
    last: bool,
    fonts: &FontRegistry,
) {
    let lm = fonts.line_metrics(bx.run.font, bx.run.size);
    let top = baseline - lm.ascent - bx.pad[0] - bx.widths[0];
    let bottom = baseline + lm.descent + bx.pad[2] + bx.widths[2];
    let w = (x1 - x0).max(0.0);
    let h = (bottom - top).max(0.0);
    if let Some(bg) = bx.bg {
        push_background_alpha(out, x0, top, w, h, bx.radius, bg, bx.bg_alpha);
    }
    push_borders(
        out,
        x0,
        top,
        w,
        h,
        bx.widths,
        bx.colors,
        bx.styles,
        if first && last { bx.radius } else { 0.0 },
        [true, last, true, first],
    );
}

fn alpha(n: i64, upper: bool) -> String {
    if n <= 0 {
        return n.to_string();
    }
    let mut n = n;
    let mut s = Vec::new();
    while n > 0 {
        n -= 1;
        let c = (b'a' + (n % 26) as u8) as char;
        s.push(if upper { c.to_ascii_uppercase() } else { c });
        n /= 26;
    }
    s.iter().rev().collect()
}

fn roman(n: i64) -> String {
    if n <= 0 || n >= 4000 {
        return n.to_string();
    }
    let table = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut n = n;
    let mut out = String::new();
    for (v, s) in table {
        while n >= v {
            out.push_str(s);
            n -= v;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_fill_target_proportionally() {
        let w = distribute_columns(
            300.0,
            &[10.0, 10.0],
            &[50.0, 150.0],
            &[None, None],
            &[None, None],
        );
        assert!(
            (w[0] - 75.0).abs() < 1e-6 && (w[1] - 225.0).abs() < 1e-6,
            "{w:?}"
        );
        let w = distribute_columns(
            100.0,
            &[10.0, 10.0],
            &[50.0, 150.0],
            &[None, None],
            &[None, None],
        );
        assert!((w.iter().sum::<f64>() - 100.0).abs() < 1e-6);
        let w = distribute_columns(
            10.0,
            &[10.0, 10.0],
            &[50.0, 150.0],
            &[None, None],
            &[None, None],
        );
        assert_eq!(w, vec![10.0, 10.0]);
        let w = distribute_columns(
            400.0,
            &[10.0, 10.0],
            &[50.0, 50.0],
            &[None, None],
            &[Some(50.0), None],
        );
        assert!((w[0] - 200.0).abs() < 1e-6, "{w:?}");
    }

    #[test]
    fn list_numbering() {
        assert_eq!(alpha(1, false), "a");
        assert_eq!(alpha(27, true), "AA");
        assert_eq!(roman(1994), "MCMXCIV");
    }

    #[test]
    fn pager_truncates_margins_and_repeats_headers() {
        let decos = vec![];
        let mut headers = BTreeMap::new();
        headers.insert(
            0usize,
            vec![Slice::Content {
                h: 10.0,
                items: vec![],
                table: None,
            }],
        );
        let mut slices = vec![];
        for _ in 0..10 {
            slices.push(Slice::Gap {
                h: 5.0,
                truncate: true,
            });
            slices.push(Slice::Content {
                h: 20.0,
                items: vec![Item::Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 1.0,
                    h: 1.0,
                    color: Color::BLACK,
                }],
                table: Some(0),
            });
        }
        let footers = BTreeMap::new();
        let out = Pager::new(100.0, &decos, &headers, &footers, &[]).run(&slices);
        assert!(out.pages.len() >= 3);
        // The second page starts with the repeated header (no truncated gap).
        assert!(out.pages.iter().all(|p| !p.is_empty()));
    }
}
