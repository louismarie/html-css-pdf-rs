//! Style resolution: user-agent stylesheet, cascade (origin, `!important`,
//! specificity, order), inheritance, custom properties with `var()`
//! substitution, shorthand expansion and computed values.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::OnceLock;

use crate::css::{
    self, CounterStyleRule, CounterSystem, Declaration, PseudoElement, Specificity, Stylesheet,
};
use crate::dom::{Document, NodeId};
use crate::fonts::{self, Family, FontKey, FontStack};
use crate::images::{ObjectFit, ObjectPosition};
use crate::values::{
    parse_angle_deg, parse_color, parse_color_alpha, parse_length, split_commas, split_components,
    Color, Len, PX,
};

#[derive(Debug, Clone, PartialEq)]
pub struct GradientStop {
    pub color: Color,
    /// Normalized stop position in `0.0..=1.0`.
    pub pos: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LinearDirection {
    /// Explicit CSS angle in degrees (`0` = to top, `90` = to right, `180` = to bottom).
    Angle(f64),
    /// Corner keyword (`to bottom right`, `to top left`, etc.) whose angle depends on box aspect ratio.
    Corner { dx: f64, dy: f64 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct LinearGradient {
    pub direction: LinearDirection,
    pub stops: Vec<GradientStop>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadialShape {
    Circle,
    Ellipse,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RadialSize {
    ClosestSide,
    FarthestSide,
    ClosestCorner,
    FarthestCorner,
    Explicit(Len, Option<Len>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RadialGradient {
    pub shape: RadialShape,
    pub size: RadialSize,
    pub center_x: Len,
    pub center_y: Len,
    pub stops: Vec<GradientStop>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConicGradient {
    pub from_angle_deg: f64,
    pub center_x: Len,
    pub center_y: Len,
    pub stops: Vec<GradientStop>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CssGradient {
    Linear(LinearGradient),
    Radial(RadialGradient),
    Conic(ConicGradient),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextShadow {
    pub offset_x: f64,
    pub offset_y: f64,
    pub blur: f64,
    pub color: Color,
    pub alpha: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BoxDecorationBreak {
    #[default]
    Slice,
    Clone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoxShadow {
    pub offset_x: f64,
    pub offset_y: f64,
    pub blur: f64,
    pub spread: f64,
    pub color: Color,
    pub alpha: f64,
    pub inset: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransformOp {
    Translate(Len, Len),
    Scale(f64, f64),
    Rotate(f64),
    Skew(f64, f64),
    Matrix([f64; 6]),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransformOrigin {
    pub x: Len,
    pub y: Len,
}

impl Default for TransformOrigin {
    fn default() -> Self {
        Self {
            x: Len::Percent(50.0),
            y: Len::Percent(50.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Static,
    Relative,
    Absolute,
    Fixed,
    Sticky,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Float {
    #[default]
    None,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Clear {
    #[default]
    None,
    Left,
    Right,
    Both,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GridTrack {
    Pt(f64),
    Percent(f64),
    Calc { pct: f64, pt: f64 },
    Fr(f64),
    Auto,
    MinMax(Box<GridTrack>, Box<GridTrack>),
    AutoRepeat { fit: bool, tracks: Vec<GridTrack> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GridLinePlacement {
    /// Explicit 1-based start line (positive, or negative from grid end).
    pub start: Option<i32>,
    /// Explicit 1-based end line (positive, or negative from grid end).
    pub end: Option<i32>,
    /// Explicit span count (`span N`).
    pub span: Option<usize>,
}

impl GridLinePlacement {
    pub fn is_auto(self) -> bool {
        self.start.is_none() && self.end.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WritingMode {
    #[default]
    HorizontalTb,
    VerticalRl,
    VerticalLr,
}

impl WritingMode {
    pub fn is_vertical(self) -> bool {
        !matches!(self, WritingMode::HorizontalTb)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackgroundRepeat {
    #[default]
    Repeat,
    RepeatX,
    RepeatY,
    NoRepeat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Display {
    None,
    Block,
    Inline,
    InlineBlock,
    ListItem,
    Flex,
    Grid,
    Table,
    TableRowGroup,
    TableHeaderGroup,
    TableFooterGroup,
    TableRow,
    TableCell,
    TableCaption,
    TableColumn,
}

impl Display {
    pub fn is_block_level(self) -> bool {
        !matches!(self, Display::Inline | Display::InlineBlock | Display::None)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Direction {
    #[default]
    Ltr,
    Rtl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Start,
    End,
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextTransform {
    None,
    Upper,
    Lower,
    Capitalize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhiteSpace {
    Normal,
    NoWrap,
    Pre,
    PreWrap,
    PreLine,
    BreakSpaces,
}

impl WhiteSpace {
    pub fn collapses(self) -> bool {
        matches!(
            self,
            WhiteSpace::Normal | WhiteSpace::NoWrap | WhiteSpace::PreLine
        )
    }
    pub fn wraps(self) -> bool {
        !matches!(self, WhiteSpace::NoWrap | WhiteSpace::Pre)
    }
    pub fn preserves_trailing_spaces(self) -> bool {
        matches!(self, WhiteSpace::BreakSpaces)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverflowWrap {
    Normal,
    BreakWord,
    Anywhere,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordBreak {
    Normal,
    BreakAll,
    BreakWord,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineHeight {
    Normal,
    Factor(f64),
    Pt(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderStyle {
    None,
    /// Occupies its width but is not painted (e.g. a transparent border).
    Hidden,
    Solid,
    Dashed,
    Dotted,
    Double,
    Inset,
    Outset,
    Groove,
    Ridge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Justify {
    Start,
    End,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Stretch,
    Start,
    End,
    Center,
    Baseline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VAlign {
    Baseline,
    Top,
    Middle,
    Bottom,
    Sub,
    Super,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaptionSide {
    #[default]
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListStyle {
    None,
    Disc,
    Circle,
    Square,
    Decimal,
    DecimalLeadingZero,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum BackgroundSize {
    #[default]
    Auto,
    Cover,
    Contain,
    Explicit(Len, Len),
}

/// Resolved `::before` and `::after` pseudo-element styles and generated text
/// (including CSS counter evaluation).
#[derive(Debug, Clone, Default)]
pub struct PseudoStyles {
    pub before: BTreeMap<NodeId, (ComputedStyle, String)>,
    pub after: BTreeMap<NodeId, (ComputedStyle, String)>,
}

/// Fully computed style of one element. Lengths are in pt (or percentages
/// that are resolved during layout).
/// Radius specifier for CSS `clip-path: circle(...)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClipCircleRadius {
    Len(Len),
    ClosestSide,
    FarthestSide,
}

/// Parsed CSS `clip-path` basic shape.
#[derive(Debug, Clone, PartialEq)]
pub enum ClipPath {
    /// `inset(top right bottom left [round radius])`
    Inset { sides: [Len; 4], radius: f64 },
    /// `circle([radius] [at cx cy])`
    Circle {
        radius: ClipCircleRadius,
        cx: Len,
        cy: Len,
    },
    /// `polygon([nonzero|evenodd,] x1 y1, x2 y2, ...)`
    Polygon {
        even_odd: bool,
        points: Vec<(Len, Len)>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ComputedStyle {
    pub display: Display,
    pub color: Color,
    pub background: Option<Color>,
    pub background_alpha: f64,
    pub background_gradient: Option<CssGradient>,
    pub background_image_url: Option<String>,
    pub background_size: BackgroundSize,
    pub background_position: (Len, Len),
    pub background_repeat: BackgroundRepeat,
    pub box_shadows: Vec<BoxShadow>,
    pub text_shadows: Vec<TextShadow>,
    pub box_decoration_break: BoxDecorationBreak,
    pub border_image_gradient: Option<CssGradient>,
    pub outline_width: f64,
    pub outline_style: BorderStyle,
    pub outline_color: Option<Color>,
    pub outline_offset: f64,
    pub accent_color: Option<Color>,
    pub transform: Vec<TransformOp>,
    pub transform_origin: TransformOrigin,
    pub opacity: f64,
    /// CSS `clip-path` basic shape (`inset()`, `circle()`, `polygon()`).
    pub clip_path: Option<ClipPath>,
    /// Own `filter: grayscale(...)` amount (`0.0..=1.0`) specified directly on this element.
    pub own_grayscale: f64,
    /// Effective accumulated grayscale amount (`0.0..=1.0`) including ancestors.
    pub filter_grayscale: f64,
    pub table_layout_fixed: bool,
    pub family: Family,
    pub family_fallbacks: [Option<Family>; 3],
    pub font_size: f64,
    pub font_size_explicit: bool,
    pub bold: bool,
    pub italic: bool,
    pub line_height: LineHeight,
    pub text_align: TextAlign,
    pub text_transform: TextTransform,
    pub text_indent: Len,
    pub white_space: WhiteSpace,
    pub overflow_wrap: OverflowWrap,
    pub word_break: WordBreak,
    pub underline: bool,
    pub line_through: bool,
    pub overline: bool,
    pub text_decoration_color: Option<Color>,
    pub letter_spacing: f64,
    pub word_spacing: f64,
    pub caption_side: CaptionSide,
    pub text_overflow_ellipsis: bool,
    pub margin: [Len; 4],
    pub padding: [Len; 4],
    pub border_width: [f64; 4],
    pub border_style: [BorderStyle; 4],
    pub border_color: [Color; 4],
    pub border_radius: f64,
    pub border_radius_pct: Option<f64>,
    pub width: Len,
    pub min_width: Len,
    pub max_width: Len,
    pub height: Len,
    pub min_height: Len,
    pub max_height: Len,
    pub aspect_ratio: Option<f64>,
    pub border_box: bool,
    pub flex_column: bool,
    pub flex_reverse: bool,
    pub flex_wrap: bool,
    pub justify_content: Justify,
    pub justify_items: Align,
    pub justify_self: Option<Align>,
    pub align_items: Align,
    pub align_self: Option<Align>,
    pub order: i32,
    pub flex_grow: f64,
    pub flex_shrink: f64,
    pub flex_basis: Len,
    pub row_gap: f64,
    pub row_gap_specified: bool,
    pub column_gap: f64,
    pub column_gap_specified: bool,
    pub column_count: Option<usize>,
    pub column_width: Option<f64>,
    pub column_fill_auto: bool,
    pub column_rule_width: f64,
    pub column_rule_style: BorderStyle,
    pub column_rule_color: Color,
    pub column_span_all: bool,
    pub grid_template_columns: Vec<GridTrack>,
    pub grid_template_rows: Vec<GridTrack>,
    pub grid_subgrid_cols: bool,
    pub grid_subgrid_rows: bool,
    pub grid_auto_rows: Option<GridTrack>,
    pub grid_template_areas: Vec<Vec<Option<String>>>,
    pub grid_column: GridLinePlacement,
    pub grid_row: GridLinePlacement,
    pub grid_area: Option<String>,
    pub grid_column_span: usize,
    pub position: Position,
    pub z_index: Option<i32>,
    pub top: Len,
    pub right: Len,
    pub bottom: Len,
    pub left: Len,
    pub object_fit: ObjectFit,
    pub object_position: ObjectPosition,
    pub break_before: bool,
    pub break_before_column: bool,
    pub break_before_avoid: bool,
    pub break_after: bool,
    pub break_after_column: bool,
    pub break_after_avoid: bool,
    pub break_inside_avoid: bool,
    pub break_inside_avoid_column: bool,
    pub orphans: usize,
    pub widows: usize,
    pub writing_mode: WritingMode,
    pub direction: Direction,
    pub page_name: Option<String>,
    pub string_set: Vec<(String, String)>,
    pub float: Float,
    pub clear: Clear,
    pub vertical_align: VAlign,
    pub border_collapse: bool,
    pub border_spacing: (f64, f64),
    pub list_style: ListStyle,
    /// Optional custom `@counter-style` name referenced by `list-style-type`.
    pub list_style_custom: Option<String>,
    /// Optional literal marker string from `list-style-type: "▸ "`.
    pub list_style_literal: Option<String>,
    pub visibility_hidden: bool,
    pub overflow_hidden: bool,
    pub flow_root: bool,
    pub counter_reset: Vec<(String, i32)>,
    pub counter_increment: Vec<(String, i32)>,
    pub counter_set: Vec<(String, i32)>,
    pub content: Option<String>,
    pub vars: Rc<BTreeMap<String, String>>,
}

impl Default for ComputedStyle {
    fn default() -> Self {
        ComputedStyle {
            display: Display::Inline,
            color: Color::BLACK,
            background: None,
            background_alpha: 1.0,
            background_gradient: None,
            background_image_url: None,
            background_size: BackgroundSize::Auto,
            background_position: (Len::Percent(0.0), Len::Percent(0.0)),
            background_repeat: BackgroundRepeat::Repeat,
            box_shadows: Vec::new(),
            text_shadows: Vec::new(),
            box_decoration_break: BoxDecorationBreak::Slice,
            border_image_gradient: None,
            outline_width: 0.0,
            outline_style: BorderStyle::None,
            outline_color: None,
            outline_offset: 0.0,
            accent_color: None,
            transform: Vec::new(),
            transform_origin: TransformOrigin::default(),
            opacity: 1.0,
            clip_path: None,
            own_grayscale: 0.0,
            filter_grayscale: 0.0,
            table_layout_fixed: false,
            family: Family::Serif,
            family_fallbacks: [None, None, None],
            font_size: 12.0,
            font_size_explicit: false,
            bold: false,
            italic: false,
            line_height: LineHeight::Normal,
            text_align: TextAlign::Start,
            text_transform: TextTransform::None,
            text_indent: Len::Pt(0.0),
            white_space: WhiteSpace::Normal,
            overflow_wrap: OverflowWrap::Normal,
            word_break: WordBreak::Normal,
            underline: false,
            line_through: false,
            overline: false,
            text_decoration_color: None,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            caption_side: CaptionSide::Top,
            text_overflow_ellipsis: false,
            margin: [Len::Pt(0.0); 4],
            padding: [Len::Pt(0.0); 4],
            border_width: [0.0; 4],
            border_style: [BorderStyle::None; 4],
            border_color: [Color::BLACK; 4],
            border_radius: 0.0,
            border_radius_pct: None,
            width: Len::Auto,
            min_width: Len::Auto,
            max_width: Len::Auto,
            height: Len::Auto,
            min_height: Len::Auto,
            max_height: Len::Auto,
            aspect_ratio: None,
            border_box: false,
            flex_column: false,
            flex_reverse: false,
            flex_wrap: false,
            justify_content: Justify::Start,
            justify_items: Align::Stretch,
            justify_self: None,
            align_items: Align::Stretch,
            align_self: None,
            order: 0,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Len::Auto,
            row_gap: 0.0,
            row_gap_specified: false,
            column_gap: 0.0,
            column_gap_specified: false,
            column_count: None,
            column_width: None,
            column_fill_auto: false,
            column_rule_width: 0.0,
            column_rule_style: BorderStyle::None,
            column_rule_color: Color::BLACK,
            column_span_all: false,
            grid_template_columns: Vec::new(),
            grid_template_rows: Vec::new(),
            grid_subgrid_cols: false,
            grid_subgrid_rows: false,
            grid_auto_rows: None,
            grid_template_areas: Vec::new(),
            grid_column: GridLinePlacement::default(),
            grid_row: GridLinePlacement::default(),
            grid_area: None,
            grid_column_span: 1,
            position: Position::Static,
            z_index: None,
            top: Len::Auto,
            right: Len::Auto,
            bottom: Len::Auto,
            left: Len::Auto,
            object_fit: ObjectFit::Fill,
            object_position: ObjectPosition::default(),
            break_before: false,
            break_before_column: false,
            break_before_avoid: false,
            break_after: false,
            break_after_column: false,
            break_after_avoid: false,
            break_inside_avoid: false,
            break_inside_avoid_column: false,
            orphans: 2,
            widows: 2,
            writing_mode: WritingMode::HorizontalTb,
            direction: Direction::Ltr,
            page_name: None,
            string_set: Vec::new(),
            float: Float::None,
            clear: Clear::None,
            vertical_align: VAlign::Baseline,
            border_collapse: false,
            border_spacing: (0.0, 0.0),
            list_style: ListStyle::Disc,
            list_style_custom: None,
            list_style_literal: None,
            visibility_hidden: false,
            overflow_hidden: false,
            flow_root: false,
            counter_reset: Vec::new(),
            counter_increment: Vec::new(),
            counter_set: Vec::new(),
            content: None,
            vars: Rc::new(BTreeMap::new()),
        }
    }
}

impl ComputedStyle {
    /// Effective border-radius in pt for a box of size `(w, h)`, resolving percentage radii (e.g. `50%`).
    pub fn resolved_border_radius(&self, w: f64, h: f64) -> f64 {
        let r = match self.border_radius_pct {
            Some(pct) => (w.min(h) * pct / 100.0).max(0.0),
            None => self.border_radius.max(0.0),
        };
        r.min(w.min(h) * 0.5).max(0.0)
    }

    pub fn font(&self) -> FontKey {
        FontKey {
            family: self.family,
            bold: self.bold,
            italic: self.italic,
        }
    }

    /// Full ordered CSS `font-family` stack for per-glyph multi-font fallback.
    pub fn font_stack(&self) -> FontStack {
        FontStack::new(self.font(), self.family_fallbacks)
    }

    /// Resolve logical `text-align: start | end` into physical `Left | Right`
    /// based on this element's computed `direction`.
    pub fn resolved_text_align(&self) -> TextAlign {
        match self.text_align {
            TextAlign::Start => match self.direction {
                Direction::Ltr => TextAlign::Left,
                Direction::Rtl => TextAlign::Right,
            },
            TextAlign::End => match self.direction {
                Direction::Ltr => TextAlign::Right,
                Direction::Rtl => TextAlign::Left,
            },
            other => other,
        }
    }

    /// Used line height in pt.
    pub fn line_height_pt(&self) -> f64 {
        match self.line_height {
            LineHeight::Normal => self.font().line_metrics(self.font_size).normal_line_height,
            LineHeight::Factor(f) => f * self.font_size,
            LineHeight::Pt(v) => v,
        }
    }

    pub fn has_border(&self, side: usize) -> bool {
        self.border_width.get(side).copied().unwrap_or(0.0) > 0.0
    }

    pub fn bw(&self, side: usize) -> f64 {
        self.border_width.get(side).copied().unwrap_or(0.0)
    }

    pub fn margin_side(&self, side: usize, base: f64) -> f64 {
        self.margin
            .get(side)
            .copied()
            .unwrap_or(Len::Pt(0.0))
            .resolve_or(base, 0.0)
    }

    pub fn padding_side(&self, side: usize, base: f64) -> f64 {
        self.padding
            .get(side)
            .copied()
            .unwrap_or(Len::Pt(0.0))
            .resolve_or(base, 0.0)
            .max(0.0)
    }

    /// Establishes a new block formatting context (margins do not collapse
    /// with its children).
    pub fn is_bfc_root(&self) -> bool {
        self.overflow_hidden
            || self.flow_root
            || self.float != Float::None
            || matches!(
                self.display,
                Display::Flex
                    | Display::Grid
                    | Display::InlineBlock
                    | Display::TableCell
                    | Display::Table
            )
    }
}

const UA_CSS: &str = r#"
html, address, blockquote, body, dd, div, dl, dt, fieldset, form, h1, h2, h3, h4, h5, h6,
ol, p, ul, center, hr, menu, pre, header, footer, main, section, article, aside, nav,
figure, figcaption, details, summary, legend { display: block }
head, style, script, title, meta, link, base, template, noscript, datalist, param { display: none }
[hidden] { display: none }
body { margin: 8px }
p { margin-top: 1em; margin-bottom: 1em }
blockquote, figure { margin: 1em 40px }
address { font-style: italic }
h1 { font-size: 2em; margin-top: 0.67em; margin-bottom: 0.67em; font-weight: bold }
h2 { font-size: 1.5em; margin-top: 0.83em; margin-bottom: 0.83em; font-weight: bold }
h3 { font-size: 1.17em; margin-top: 1em; margin-bottom: 1em; font-weight: bold }
h4 { margin-top: 1.33em; margin-bottom: 1.33em; font-weight: bold }
h5 { font-size: 0.83em; margin-top: 1.67em; margin-bottom: 1.67em; font-weight: bold }
h6 { font-size: 0.67em; margin-top: 2.33em; margin-bottom: 2.33em; font-weight: bold }
ul, menu { list-style-type: disc; margin-top: 1em; margin-bottom: 1em; padding-inline-start: 40px }
ol { list-style-type: decimal; margin-top: 1em; margin-bottom: 1em; padding-inline-start: 40px }
ul ul, ol ul, menu ul { list-style-type: circle }
ul ul ul, ol ul ul, ul ol ul, ol ol ul { list-style-type: square }
ul ul, ol ol, ul ol, ol ul { margin-top: 0; margin-bottom: 0 }
li { display: list-item }
dl { margin-top: 1em; margin-bottom: 1em }
dd { margin-inline-start: 40px }
table { display: table; border-collapse: separate; border-spacing: 2px; text-indent: 0 }
caption { display: table-caption; text-align: center }
colgroup, col { display: table-column }
thead { display: table-header-group; vertical-align: middle }
tbody { display: table-row-group; vertical-align: middle }
tfoot { display: table-footer-group; vertical-align: middle }
tr { display: table-row; vertical-align: inherit }
td, th { display: table-cell; vertical-align: inherit; padding: 1px }
th { font-weight: bold; text-align: center }
hr { display: block; margin-top: 0.5em; margin-bottom: 0.5em; margin-left: auto; margin-right: auto; border-style: inset; border-width: 1px; color: gray; overflow: hidden }
b, strong { font-weight: bolder }
i, em, cite, var, dfn { font-style: italic }
code, kbd, samp, pre, tt { font-family: monospace }
pre, xmp, listing, plaintext { white-space: pre; margin-top: 1em; margin-bottom: 1em }
small { font-size: smaller }
big { font-size: larger }
sub { vertical-align: sub; font-size: smaller }
sup { vertical-align: super; font-size: smaller }
a[href] { color: #0000ee; text-decoration: underline }
u, ins { text-decoration: underline }
s, strike, del { text-decoration: line-through }
center { text-align: center }
mark { background-color: yellow; color: black }
input[type="hidden"] { display: none }
input, select, textarea, progress, meter { display: inline-block }
select, progress, meter, input[type="checkbox"], input[type="radio"], input[type="submit"], input[type="button"], input[type="reset"] { box-sizing: border-box }
input, select, textarea { font-family: sans-serif; font-size: 13.333px; line-height: normal; color: #000000; background-color: #ffffff; border: 1px solid #767676; border-radius: 2px; padding: 1px 2px }
select { background-color: #efefef; padding: 1px 4px }
textarea { font-family: monospace; padding: 2px }
input[type="checkbox"], input[type="radio"] { border: none; background-color: transparent; padding: 0; margin: 3px 3px 3px 4px; border-radius: 0 }
input[type="radio"] { margin: 3px 3px 0px 5px }
input[type="submit"], input[type="button"], input[type="reset"] { background-color: #efefef; padding: 1px 6px; text-align: center }
"#;

const QUIRKS_UA_CSS: &str = r#"
table { font-weight: normal; font-style: normal; font-size: medium; line-height: normal }
body > h1:first-child, body > h2:first-child, body > h3:first-child, body > h4:first-child,
body > h5:first-child, body > h6:first-child, body > p:first-child,
body > div:first-child > h1:first-child, body > div:first-child > h2:first-child,
body > div:first-child > h3:first-child, body > div:first-child > p:first-child { margin-top: 0 }
"#;

fn ua_sheet() -> &'static Stylesheet {
    static UA: OnceLock<Stylesheet> = OnceLock::new();
    UA.get_or_init(|| css::parse_stylesheet(UA_CSS))
}

fn quirks_ua_sheet() -> &'static Stylesheet {
    static QUIRKS: OnceLock<Stylesheet> = OnceLock::new();
    QUIRKS.get_or_init(|| css::parse_stylesheet(QUIRKS_UA_CSS))
}

const INHERITED: &[&str] = &[
    "color",
    "font-family",
    "font-size",
    "font-weight",
    "font-style",
    "line-height",
    "text-align",
    "text-transform",
    "text-indent",
    "white-space",
    "overflow-wrap",
    "word-wrap",
    "word-break",
    "visibility",
    "list-style-type",
    "border-collapse",
    "border-spacing",
    "text-decoration-line",
    "text-decoration-color",
    "letter-spacing",
    "word-spacing",
    "caption-side",
    "page",
    "accent-color",
    "orphans",
    "widows",
    "writing-mode",
    "direction",
    "text-shadow",
];

/// Expand a shorthand or logical declaration into physical longhands (unknown
/// properties pass through unchanged), resolving CSS logical properties against `dir`.
fn expand_for_dir(name: &str, value: &str, dir: Direction) -> Vec<(String, String)> {
    let inline_start = match dir {
        Direction::Ltr => "left",
        Direction::Rtl => "right",
    };
    let inline_end = match dir {
        Direction::Ltr => "right",
        Direction::Rtl => "left",
    };
    let block_start = "top";
    let block_end = "bottom";
    let sides = ["top", "right", "bottom", "left"];
    let four = |prefix: &str, suffix: &str, v: &str| -> Vec<(String, String)> {
        let parts = split_components(v);
        let pick: [usize; 4] = match parts.len() {
            1 => [0, 0, 0, 0],
            2 => [0, 1, 0, 1],
            3 => [0, 1, 2, 1],
            _ => [0, 1, 2, 3],
        };
        sides
            .iter()
            .zip(pick)
            .map(|(s, i)| {
                (
                    format!("{prefix}-{s}{suffix}"),
                    parts.get(i).cloned().unwrap_or_default(),
                )
            })
            .collect()
    };
    let lower = value.trim().to_ascii_lowercase();
    match name {
        "margin" | "padding" => {
            if split_components(value).is_empty() {
                return vec![];
            }
            four(name, "", value)
        }
        "inset" => {
            let parts = split_components(value);
            if parts.is_empty() {
                return vec![];
            }
            let pick: [usize; 4] = match parts.len() {
                1 => [0, 0, 0, 0],
                2 => [0, 1, 0, 1],
                3 => [0, 1, 2, 1],
                _ => [0, 1, 2, 3],
            };
            sides
                .iter()
                .zip(pick)
                .map(|(s, i)| (s.to_string(), parts.get(i).cloned().unwrap_or_default()))
                .collect()
        }
        "border-width" => four("border", "-width", value),
        "border-style" => four("border", "-style", value),
        "border-color" => four("border", "-color", value),
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
            let (mut w, mut s, mut c) = (
                "medium".to_string(),
                "none".to_string(),
                "currentcolor".to_string(),
            );
            for comp in split_components(value) {
                let l = comp.to_ascii_lowercase();
                if is_border_style(&l) {
                    s = l;
                } else if matches!(l.as_str(), "thin" | "medium" | "thick")
                    || parse_length(&l, 12.0, 12.0).is_some()
                {
                    w = l;
                } else {
                    c = comp;
                }
            }
            let targets: Vec<&str> = if name == "border" {
                sides.to_vec()
            } else {
                vec![name.trim_start_matches("border-")]
            };
            let mut out = Vec::new();
            for t in targets {
                out.push((format!("border-{t}-width"), w.clone()));
                out.push((format!("border-{t}-style"), s.clone()));
                out.push((format!("border-{t}-color"), c.clone()));
            }
            out
        }
        "border-radius" => vec![(
            "border-radius".into(),
            split_components(value)
                .first()
                .map(|s| s.split('/').next().unwrap_or("").to_string())
                .unwrap_or_default(),
        )],
        "background" => {
            if lower == "none" {
                return vec![
                    ("background-color".into(), "transparent".into()),
                    ("background-image".into(), "none".into()),
                ];
            }
            let mut color = "transparent".to_string();
            let mut image = "none".to_string();
            let mut pos_parts: Vec<String> = Vec::new();
            let mut size_parts: Vec<String> = Vec::new();
            let mut repeat: Option<String> = None;
            let mut after_slash = false;
            for comp in split_components(value) {
                let trimmed = comp.trim();
                let cl = trimmed.to_ascii_lowercase();
                if cl == "/" {
                    after_slash = true;
                    continue;
                }
                if (cl.starts_with("linear-gradient(")
                    || cl.starts_with("radial-gradient(")
                    || cl.starts_with("conic-gradient(")
                    || cl.starts_with("repeating-conic-gradient(")
                    || cl.starts_with("url("))
                    && cl.ends_with(')')
                {
                    image = trimmed.to_string();
                    after_slash = false;
                    continue;
                }
                if matches!(
                    cl.as_str(),
                    "no-repeat" | "repeat" | "repeat-x" | "repeat-y"
                ) {
                    repeat = Some(cl);
                    after_slash = false;
                    continue;
                }
                if trimmed.contains('/') && !cl.starts_with("rgb") && !cl.starts_with("hsl") {
                    if let Some((before, after)) = trimmed.split_once('/') {
                        let b = before.trim();
                        let a = after.trim();
                        if !b.is_empty() {
                            pos_parts.push(b.to_string());
                        }
                        if !a.is_empty() {
                            size_parts.push(a.to_string());
                        }
                        after_slash = true;
                        continue;
                    }
                }
                if after_slash {
                    if matches!(cl.as_str(), "cover" | "contain" | "auto")
                        || parse_length(&cl, 12.0, 12.0).is_some()
                    {
                        size_parts.push(cl);
                        continue;
                    }
                    after_slash = false;
                }
                if matches!(cl.as_str(), "center" | "left" | "right" | "top" | "bottom") {
                    pos_parts.push(cl);
                } else if matches!(cl.as_str(), "cover" | "contain") {
                    size_parts.push(cl);
                } else if parse_color(trimmed, Color::BLACK).is_some() {
                    color = trimmed.to_string();
                } else if parse_length(&cl, 12.0, 12.0).is_some() {
                    pos_parts.push(cl);
                }
            }
            let mut out = vec![
                ("background-color".into(), color),
                ("background-image".into(), image),
            ];
            if !pos_parts.is_empty() {
                out.push(("background-position".into(), pos_parts.join(" ")));
            }
            if !size_parts.is_empty() {
                out.push(("background-size".into(), size_parts.join(" ")));
            }
            if let Some(rep) = repeat {
                out.push(("background-repeat".into(), rep));
            }
            out
        }
        "column-rule" => {
            let (mut w, mut s, mut c) = (
                "medium".to_string(),
                "none".to_string(),
                "currentcolor".to_string(),
            );
            for comp in split_components(value) {
                let l = comp.to_ascii_lowercase();
                if is_border_style(&l) {
                    s = l;
                } else if matches!(l.as_str(), "thin" | "medium" | "thick")
                    || parse_length(&l, 12.0, 12.0).is_some()
                {
                    w = l;
                } else {
                    c = comp;
                }
            }
            vec![
                ("column-rule-width".into(), w),
                ("column-rule-style".into(), s),
                ("column-rule-color".into(), c),
            ]
        }
        "columns" => {
            let mut count = "auto".to_string();
            let mut width = "auto".to_string();
            for comp in split_components(&lower) {
                if comp == "auto" {
                    continue;
                }
                if comp.parse::<usize>().is_ok() {
                    count = comp;
                } else if parse_length(&comp, 12.0, 12.0).is_some() {
                    width = comp;
                }
            }
            vec![
                ("column-count".into(), count),
                ("column-width".into(), width),
            ]
        }
        "flex" => {
            let parts = split_components(&lower);
            let (g, s, b) = match parts.as_slice() {
                [one] if one == "none" => ("0", "0", "auto"),
                [one] if one == "auto" => ("1", "1", "auto"),
                [one] if one == "initial" => ("0", "1", "auto"),
                [one] if one.parse::<f64>().is_ok() => (one.as_str(), "1", "0%"),
                [one] => ("1", "1", one.as_str()),
                [a, b] if b.parse::<f64>().is_ok() => (a.as_str(), b.as_str(), "0%"),
                [a, b] => (a.as_str(), "1", b.as_str()),
                [a, b, c, ..] => (a.as_str(), b.as_str(), c.as_str()),
                [] => return vec![],
            };
            vec![
                ("flex-grow".into(), g.into()),
                ("flex-shrink".into(), s.into()),
                ("flex-basis".into(), b.into()),
            ]
        }
        "flex-flow" => {
            let mut out = Vec::new();
            for p in split_components(&lower) {
                if p.contains("wrap") {
                    out.push(("flex-wrap".into(), p));
                } else {
                    out.push(("flex-direction".into(), p));
                }
            }
            out
        }
        "gap" | "grid-gap" => {
            let parts = split_components(value);
            let r = parts.first().cloned().unwrap_or_default();
            let c = parts.get(1).cloned().unwrap_or_else(|| r.clone());
            vec![("row-gap".into(), r), ("column-gap".into(), c)]
        }
        "grid-column-gap" => vec![("column-gap".into(), value.into())],
        "grid-row-gap" => vec![("row-gap".into(), value.into())],
        "place-items" => {
            let parts = split_components(value);
            let a = parts.first().cloned().unwrap_or_default();
            let j = parts.get(1).cloned().unwrap_or_else(|| a.clone());
            vec![("align-items".into(), a), ("justify-items".into(), j)]
        }
        "place-self" => {
            let parts = split_components(value);
            let a = parts.first().cloned().unwrap_or_default();
            let j = parts.get(1).cloned().unwrap_or_else(|| a.clone());
            vec![("align-self".into(), a), ("justify-self".into(), j)]
        }
        "outline" => {
            if matches!(lower.as_str(), "none" | "0") {
                return vec![
                    ("outline-width".into(), "0".into()),
                    ("outline-style".into(), "none".into()),
                ];
            }
            let (mut w, mut s, mut c) = (
                "medium".to_string(),
                "none".to_string(),
                "currentcolor".to_string(),
            );
            for comp in split_components(value) {
                let l = comp.to_ascii_lowercase();
                if is_border_style(&l) {
                    s = l;
                } else if matches!(l.as_str(), "thin" | "medium" | "thick")
                    || parse_length(&l, 12.0, 12.0).is_some()
                {
                    w = l;
                } else {
                    c = comp;
                }
            }
            vec![
                ("outline-width".into(), w),
                ("outline-style".into(), s),
                ("outline-color".into(), c),
            ]
        }
        "list-style" => {
            let mut out = Vec::new();
            for p in split_components(value) {
                let low = p.trim().to_ascii_lowercase();
                if matches!(low.as_str(), "inside" | "outside") || low.starts_with("url(") {
                    continue;
                }
                if !p.trim().is_empty() {
                    out.push(("list-style-type".into(), p.trim().to_string()));
                }
            }
            out
        }
        "text-decoration" => {
            if matches!(lower.as_str(), "inherit" | "initial" | "unset") {
                return vec![
                    ("text-decoration-line".into(), lower.clone()),
                    ("text-decoration-color".into(), lower),
                ];
            }
            let mut lines: Vec<String> = Vec::new();
            let mut dec_color: Option<String> = None;
            for comp in split_components(value) {
                let cl = comp.trim().to_ascii_lowercase();
                match cl.as_str() {
                    "none" | "underline" | "line-through" | "overline" => lines.push(cl),
                    "solid" | "double" | "dotted" | "dashed" | "wavy" | "auto" | "from-font" => {}
                    _ => {
                        if parse_color(comp.trim(), Color::BLACK).is_some() || cl == "currentcolor"
                        {
                            dec_color = Some(comp.trim().to_string());
                        }
                    }
                }
            }
            let mut out = Vec::new();
            if !lines.is_empty() {
                out.push(("text-decoration-line".into(), lines.join(" ")));
            } else if dec_color.is_none() {
                out.push(("text-decoration-line".into(), lower));
            }
            if let Some(c) = dec_color {
                out.push(("text-decoration-color".into(), c));
            }
            out
        }
        "font" => expand_font(value),
        "page-break-before" => vec![("break-before".into(), lower)],
        "page-break-after" => vec![("break-after".into(), lower)],
        "page-break-inside" => vec![("break-inside".into(), lower)],
        "word-wrap" => vec![("overflow-wrap".into(), lower)],
        "overflow" => vec![
            ("overflow-x".into(), lower.clone()),
            ("overflow-y".into(), lower),
        ],
        "margin-block" | "padding-block" => {
            let p = name.trim_end_matches("-block");
            let parts = split_components(value);
            let a = parts.first().cloned().unwrap_or_default();
            let b = parts.get(1).cloned().unwrap_or_else(|| a.clone());
            vec![
                (format!("{p}-{block_start}"), a),
                (format!("{p}-{block_end}"), b),
            ]
        }
        "margin-inline" | "padding-inline" => {
            let p = name.trim_end_matches("-inline");
            let parts = split_components(value);
            let a = parts.first().cloned().unwrap_or_default();
            let b = parts.get(1).cloned().unwrap_or_else(|| a.clone());
            vec![
                (format!("{p}-{inline_start}"), a),
                (format!("{p}-{inline_end}"), b),
            ]
        }
        "margin-block-start" => vec![(format!("margin-{block_start}"), value.into())],
        "margin-block-end" => vec![(format!("margin-{block_end}"), value.into())],
        "margin-inline-start" => vec![(format!("margin-{inline_start}"), value.into())],
        "margin-inline-end" => vec![(format!("margin-{inline_end}"), value.into())],
        "padding-inline-start" => vec![(format!("padding-{inline_start}"), value.into())],
        "padding-inline-end" => vec![(format!("padding-{inline_end}"), value.into())],
        "padding-block-start" => vec![(format!("padding-{block_start}"), value.into())],
        "padding-block-end" => vec![(format!("padding-{block_end}"), value.into())],
        "border-inline" => {
            let mut out = expand_for_dir(&format!("border-{inline_start}"), value, dir);
            out.extend(expand_for_dir(&format!("border-{inline_end}"), value, dir));
            out
        }
        "border-inline-start" => expand_for_dir(&format!("border-{inline_start}"), value, dir),
        "border-inline-end" => expand_for_dir(&format!("border-{inline_end}"), value, dir),
        "border-block" => {
            let mut out = expand_for_dir(&format!("border-{block_start}"), value, dir);
            out.extend(expand_for_dir(&format!("border-{block_end}"), value, dir));
            out
        }
        "border-block-start" => expand_for_dir(&format!("border-{block_start}"), value, dir),
        "border-block-end" => expand_for_dir(&format!("border-{block_end}"), value, dir),
        "border-inline-width" | "border-inline-style" | "border-inline-color" => {
            let prop = name.trim_start_matches("border-inline-");
            let parts = split_components(value);
            let a = parts.first().cloned().unwrap_or_default();
            let b = parts.get(1).cloned().unwrap_or_else(|| a.clone());
            vec![
                (format!("border-{inline_start}-{prop}"), a),
                (format!("border-{inline_end}-{prop}"), b),
            ]
        }
        "border-block-width" | "border-block-style" | "border-block-color" => {
            let prop = name.trim_start_matches("border-block-");
            let parts = split_components(value);
            let a = parts.first().cloned().unwrap_or_default();
            let b = parts.get(1).cloned().unwrap_or_else(|| a.clone());
            vec![
                (format!("border-{block_start}-{prop}"), a),
                (format!("border-{block_end}-{prop}"), b),
            ]
        }
        "border-inline-start-width" => vec![(format!("border-{inline_start}-width"), value.into())],
        "border-inline-start-style" => vec![(format!("border-{inline_start}-style"), value.into())],
        "border-inline-start-color" => vec![(format!("border-{inline_start}-color"), value.into())],
        "border-inline-end-width" => vec![(format!("border-{inline_end}-width"), value.into())],
        "border-inline-end-style" => vec![(format!("border-{inline_end}-style"), value.into())],
        "border-inline-end-color" => vec![(format!("border-{inline_end}-color"), value.into())],
        "border-block-start-width" => vec![(format!("border-{block_start}-width"), value.into())],
        "border-block-start-style" => vec![(format!("border-{block_start}-style"), value.into())],
        "border-block-start-color" => vec![(format!("border-{block_start}-color"), value.into())],
        "border-block-end-width" => vec![(format!("border-{block_end}-width"), value.into())],
        "border-block-end-style" => vec![(format!("border-{block_end}-style"), value.into())],
        "border-block-end-color" => vec![(format!("border-{block_end}-color"), value.into())],
        "inset-inline" => {
            let parts = split_components(value);
            let a = parts.first().cloned().unwrap_or_default();
            let b = parts.get(1).cloned().unwrap_or_else(|| a.clone());
            vec![(inline_start.into(), a), (inline_end.into(), b)]
        }
        "inset-inline-start" => vec![(inline_start.into(), value.into())],
        "inset-inline-end" => vec![(inline_end.into(), value.into())],
        "inset-block" => {
            let parts = split_components(value);
            let a = parts.first().cloned().unwrap_or_default();
            let b = parts.get(1).cloned().unwrap_or_else(|| a.clone());
            vec![(block_start.into(), a), (block_end.into(), b)]
        }
        "inset-block-start" => vec![(block_start.into(), value.into())],
        "inset-block-end" => vec![(block_end.into(), value.into())],
        "inline-size" => vec![("width".into(), value.into())],
        "block-size" => vec![("height".into(), value.into())],
        "min-inline-size" => vec![("min-width".into(), value.into())],
        "max-inline-size" => vec![("max-width".into(), value.into())],
        "min-block-size" => vec![("min-height".into(), value.into())],
        "max-block-size" => vec![("max-height".into(), value.into())],
        _ => vec![(name.to_string(), value.to_string())],
    }
}

fn expand_font(value: &str) -> Vec<(String, String)> {
    // font: [style] [weight] size[/line-height] family
    let parts = split_components(value);
    let mut out = Vec::new();
    let mut idx = 0;
    while let Some(p) = parts.get(idx) {
        let l = p.to_ascii_lowercase();
        if matches!(l.as_str(), "italic" | "oblique") {
            out.push(("font-style".into(), l));
        } else if matches!(l.as_str(), "bold" | "bolder" | "lighter")
            || (l.len() == 3 && l.parse::<u32>().is_ok())
        {
            out.push(("font-weight".into(), l));
        } else if l == "normal" || l == "small-caps" {
        } else {
            break;
        }
        idx += 1;
    }
    let Some(size) = parts.get(idx) else {
        return vec![];
    };
    let (s, lh) = match size.split_once('/') {
        Some((a, b)) => (a.to_string(), Some(b.to_string())),
        None => (size.clone(), None),
    };
    out.push(("font-size".into(), s));
    out.push(("line-height".into(), lh.unwrap_or_else(|| "normal".into())));
    let family = parts
        .get(idx + 1..)
        .map(|r| r.join(" "))
        .unwrap_or_default();
    if !family.is_empty() {
        out.push(("font-family".into(), family));
    }
    out
}

fn is_border_style(s: &str) -> bool {
    matches!(
        s,
        "none"
            | "hidden"
            | "solid"
            | "dashed"
            | "dotted"
            | "double"
            | "inset"
            | "outset"
            | "groove"
            | "ridge"
    )
}

fn parse_border_style(s: &str) -> Option<BorderStyle> {
    Some(match s.trim().to_ascii_lowercase().as_str() {
        "none" | "hidden" => BorderStyle::None,
        "solid" => BorderStyle::Solid,
        "dashed" => BorderStyle::Dashed,
        "dotted" => BorderStyle::Dotted,
        "double" => BorderStyle::Double,
        "inset" => BorderStyle::Inset,
        "outset" => BorderStyle::Outset,
        "groove" => BorderStyle::Groove,
        "ridge" => BorderStyle::Ridge,
        _ => return None,
    })
}

fn parse_list_style(s: &str) -> Option<ListStyle> {
    Some(match s {
        "none" => ListStyle::None,
        "disc" => ListStyle::Disc,
        "circle" => ListStyle::Circle,
        "square" => ListStyle::Square,
        "decimal" => ListStyle::Decimal,
        "decimal-leading-zero" => ListStyle::DecimalLeadingZero,
        "lower-alpha" | "lower-latin" => ListStyle::LowerAlpha,
        "upper-alpha" | "upper-latin" => ListStyle::UpperAlpha,
        "lower-roman" => ListStyle::LowerRoman,
        "upper-roman" => ListStyle::UpperRoman,
        _ => return None,
    })
}

/// Hard cap on the expanded byte length of a single `var()` substitution (guards
/// against exponential "billion laughs" custom property expansion).
const MAX_VAR_EXPANSION_BYTES: usize = 16 * 1024;
/// Hard cap on custom property / fallback nesting depth.
const MAX_VAR_DEPTH: usize = 64;

/// Locate the next ASCII case-insensitive `var(` token that is not part of a
/// longer CSS identifier (e.g. ignores `my-var(`).
fn find_var_fn(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.len() < 4 {
        return None;
    }
    let mut i = 0usize;
    let mut quote: Option<u8> = None;
    while i + 4 <= bytes.len() {
        let b = bytes.get(i).copied().unwrap_or(0);
        if let Some(q) = quote {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = Some(b);
            i += 1;
            continue;
        }
        if bytes
            .get(i..i + 4)
            .is_some_and(|w| w.eq_ignore_ascii_case(b"var("))
        {
            let prev_is_ident = i > 0
                && bytes.get(i - 1).copied().is_some_and(|p| {
                    p.is_ascii_alphanumeric() || p == b'-' || p == b'_' || p >= 0x80
                });
            if !prev_is_ident {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// Fast check whether a CSS value contains any `var(` function call (case-insensitive).
pub fn contains_var_fn(s: &str) -> bool {
    find_var_fn(s).is_some()
}

/// Find the byte offset of the matching `)` for an already-opened `(`, respecting
/// nested parentheses and quoted strings.
fn find_matching_paren(s: &str) -> Option<usize> {
    let mut depth = 1i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, ch) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if let Some(q) = quote {
            if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn is_valid_custom_prop_name(name: &str) -> bool {
    name.starts_with("--")
        && name.len() > 2
        && !name
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '(' | ')' | ',' | ';' | ':' | '{' | '}'))
}

#[derive(Debug, Clone)]
enum VarResult {
    Value(String),
    Invalid,
    Cycle,
}

#[allow(clippy::too_many_arguments)]
fn resolve_custom_prop(
    name: &str,
    inherited: &BTreeMap<String, String>,
    local_raw: &BTreeMap<String, String>,
    removed: &BTreeSet<String>,
    visiting: &mut Vec<String>,
    in_cycle: &mut BTreeSet<String>,
    memo: &mut BTreeMap<String, Option<String>>,
    depth: usize,
) -> VarResult {
    if depth > MAX_VAR_DEPTH {
        return VarResult::Invalid;
    }
    if let Some(pos) = visiting.iter().position(|v| v == name) {
        for cyclic in visiting.get(pos..).unwrap_or(&[]) {
            in_cycle.insert(cyclic.clone());
        }
        return VarResult::Cycle;
    }
    if let Some(cached) = memo.get(name) {
        return match cached {
            Some(s) => VarResult::Value(s.clone()),
            None => VarResult::Invalid,
        };
    }
    if let Some(raw) = local_raw.get(name) {
        if raw.trim().is_empty() {
            memo.insert(name.to_string(), None);
            return VarResult::Invalid;
        }
        visiting.push(name.to_string());
        let res = substitute_with_resolver(
            raw,
            inherited,
            local_raw,
            removed,
            visiting,
            in_cycle,
            memo,
            depth + 1,
        );
        visiting.pop();
        let is_cyclic = in_cycle.contains(name);
        if is_cyclic {
            memo.insert(name.to_string(), None);
            return VarResult::Cycle;
        }
        match res {
            VarResult::Value(val) => {
                memo.insert(name.to_string(), Some(val.clone()));
                VarResult::Value(val)
            }
            VarResult::Cycle | VarResult::Invalid => {
                memo.insert(name.to_string(), None);
                VarResult::Invalid
            }
        }
    } else if !removed.contains(name) {
        if let Some(val) = inherited.get(name) {
            if val.trim().is_empty() {
                VarResult::Invalid
            } else if contains_var_fn(val) {
                // Defensive fallback when called via standalone `substitute_vars` with unexpanded maps.
                visiting.push(name.to_string());
                let res = substitute_with_resolver(
                    val,
                    inherited,
                    local_raw,
                    removed,
                    visiting,
                    in_cycle,
                    memo,
                    depth + 1,
                );
                visiting.pop();
                let is_cyclic = in_cycle.contains(name);
                match res {
                    VarResult::Value(v) if !is_cyclic => {
                        memo.insert(name.to_string(), Some(v.clone()));
                        VarResult::Value(v)
                    }
                    _ if is_cyclic => {
                        memo.insert(name.to_string(), None);
                        VarResult::Cycle
                    }
                    _ => {
                        memo.insert(name.to_string(), None);
                        VarResult::Invalid
                    }
                }
            } else {
                VarResult::Value(val.clone())
            }
        } else {
            VarResult::Invalid
        }
    } else {
        VarResult::Invalid
    }
}

#[allow(clippy::too_many_arguments)]
fn substitute_with_resolver(
    value: &str,
    inherited: &BTreeMap<String, String>,
    local_raw: &BTreeMap<String, String>,
    removed: &BTreeSet<String>,
    visiting: &mut Vec<String>,
    in_cycle: &mut BTreeSet<String>,
    memo: &mut BTreeMap<String, Option<String>>,
    depth: usize,
) -> VarResult {
    if depth > MAX_VAR_DEPTH {
        return VarResult::Invalid;
    }
    if !contains_var_fn(value) {
        return if value.len() <= MAX_VAR_EXPANSION_BYTES {
            VarResult::Value(value.to_string())
        } else {
            VarResult::Invalid
        };
    }
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(pos) = find_var_fn(rest) {
        out.push_str(rest.get(..pos).unwrap_or(""));
        if out.len() > MAX_VAR_EXPANSION_BYTES {
            return VarResult::Invalid;
        }
        let after = rest.get(pos + 4..).unwrap_or("");
        let Some(close) = find_matching_paren(after) else {
            return VarResult::Invalid;
        };
        let inner = after.get(..close).unwrap_or("");
        let (name, fallback) = match inner.split_once(',') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (inner.trim(), None),
        };
        if !is_valid_custom_prop_name(name) {
            return VarResult::Invalid;
        }
        let resolved = match resolve_custom_prop(
            name,
            inherited,
            local_raw,
            removed,
            visiting,
            in_cycle,
            memo,
            depth + 1,
        ) {
            VarResult::Value(r) => r,
            VarResult::Cycle => {
                // If the custom property currently being computed is itself part of the cycle,
                // CSS Variables Level 1 forbids breaking the cycle via its own fallback.
                if visiting.last().is_some_and(|cur| in_cycle.contains(cur)) {
                    return VarResult::Cycle;
                }
                let Some(f) = fallback else {
                    return VarResult::Invalid;
                };
                match substitute_with_resolver(
                    f,
                    inherited,
                    local_raw,
                    removed,
                    visiting,
                    in_cycle,
                    memo,
                    depth + 1,
                ) {
                    VarResult::Value(r) => r,
                    VarResult::Cycle => return VarResult::Cycle,
                    VarResult::Invalid => return VarResult::Invalid,
                }
            }
            VarResult::Invalid => {
                let Some(f) = fallback else {
                    return VarResult::Invalid;
                };
                match substitute_with_resolver(
                    f,
                    inherited,
                    local_raw,
                    removed,
                    visiting,
                    in_cycle,
                    memo,
                    depth + 1,
                ) {
                    VarResult::Value(r) => r,
                    VarResult::Cycle => return VarResult::Cycle,
                    VarResult::Invalid => return VarResult::Invalid,
                }
            }
        };
        if out.len().saturating_add(resolved.len()) > MAX_VAR_EXPANSION_BYTES {
            return VarResult::Invalid;
        }
        out.push_str(&resolved);
        rest = after.get(close + 1..).unwrap_or("");
    }
    if out.len().saturating_add(rest.len()) > MAX_VAR_EXPANSION_BYTES {
        return VarResult::Invalid;
    }
    out.push_str(rest);
    VarResult::Value(out)
}

/// Resolve all custom properties declared on an element at computed-value time,
/// inheriting already-computed parent values, honoring `initial`/`inherit`/`unset`,
/// and breaking dependency cycles cleanly to guaranteed-invalid.
fn resolve_element_vars(
    parent_vars: &Rc<BTreeMap<String, String>>,
    entries: &[Entry<'_>],
) -> Rc<BTreeMap<String, String>> {
    let mut has_custom = false;
    for e in entries {
        if e.decl.name.starts_with("--") {
            has_custom = true;
            break;
        }
    }
    if !has_custom {
        return parent_vars.clone();
    }

    let mut local_raw: BTreeMap<String, String> = BTreeMap::new();
    let mut removed: BTreeSet<String> = BTreeSet::new();
    for e in entries {
        if !e.decl.name.starts_with("--") {
            continue;
        }
        let trimmed = e.decl.value.trim();
        if trimmed.eq_ignore_ascii_case("initial") {
            local_raw.remove(&e.decl.name);
            removed.insert(e.decl.name.clone());
        } else if trimmed.eq_ignore_ascii_case("inherit") || trimmed.eq_ignore_ascii_case("unset") {
            local_raw.remove(&e.decl.name);
            removed.remove(&e.decl.name);
        } else {
            removed.remove(&e.decl.name);
            local_raw.insert(e.decl.name.clone(), e.decl.value.clone());
        }
    }

    let mut out = parent_vars.as_ref().clone();
    for name in &removed {
        out.remove(name);
    }

    let mut memo: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut visiting: Vec<String> = Vec::new();
    let mut in_cycle: BTreeSet<String> = BTreeSet::new();
    let keys: Vec<String> = local_raw.keys().cloned().collect();
    for name in keys {
        match resolve_custom_prop(
            &name,
            parent_vars,
            &local_raw,
            &removed,
            &mut visiting,
            &mut in_cycle,
            &mut memo,
            0,
        ) {
            VarResult::Value(val) => {
                out.insert(name, val);
            }
            VarResult::Invalid | VarResult::Cycle => {
                // Guaranteed-invalid custom property: remove so `var(--name, fallback)` uses fallback.
                out.remove(&name);
            }
        }
    }
    Rc::new(out)
}

/// Replace `var(--x[, fallback])` references. Returns `None` when a
/// reference cannot be resolved (invalid at computed-value time).
pub fn substitute_vars(
    value: &str,
    vars: &BTreeMap<String, String>,
    depth: usize,
) -> Option<String> {
    if depth > MAX_VAR_DEPTH {
        return None;
    }
    if !contains_var_fn(value) {
        return (value.len() <= MAX_VAR_EXPANSION_BYTES).then(|| value.to_string());
    }
    let empty_local = BTreeMap::new();
    let empty_removed = BTreeSet::new();
    let mut visiting = Vec::new();
    let mut in_cycle = BTreeSet::new();
    let mut memo = BTreeMap::new();
    match substitute_with_resolver(
        value,
        vars,
        &empty_local,
        &empty_removed,
        &mut visiting,
        &mut in_cycle,
        &mut memo,
        depth,
    ) {
        VarResult::Value(v) => Some(v),
        VarResult::Invalid | VarResult::Cycle => None,
    }
}

#[derive(Debug, Clone)]
struct Entry<'a> {
    important: bool,
    origin: u8,
    spec: Specificity,
    order: usize,
    decl: &'a Declaration,
}

/// Compute styles for every node of the document (text nodes get their
/// parent's style).
pub fn compute_all(doc: &Document, author: &Stylesheet) -> Vec<ComputedStyle> {
    compute_all_with_fonts(doc, author, &BTreeMap::new())
}

/// Tag-bucketed rule index for fast selector lookup (preserves exact source rule order).
struct RuleIndex {
    by_tag: BTreeMap<String, Vec<usize>>,
    universal: Vec<usize>,
    is_empty: bool,
}

impl RuleIndex {
    fn build(sheet: &Stylesheet, pseudo: Option<PseudoElement>) -> Self {
        let mut by_tag: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        let mut universal: Vec<usize> = Vec::new();
        let mut count = 0usize;
        for (ri, rule) in sheet.rules.iter().enumerate() {
            let mut has_match = false;
            let mut is_univ = false;
            for sel in &rule.selectors {
                if sel.pseudo_element != pseudo {
                    continue;
                }
                has_match = true;
                if sel
                    .parts
                    .first()
                    .and_then(|(c, _)| c.tag.as_ref())
                    .is_none()
                {
                    is_univ = true;
                    break;
                }
            }
            if !has_match {
                continue;
            }
            count += 1;
            if is_univ {
                universal.push(ri);
            } else {
                for sel in &rule.selectors {
                    if sel.pseudo_element != pseudo {
                        continue;
                    }
                    if let Some(tag) = sel.parts.first().and_then(|(c, _)| c.tag.as_ref()) {
                        let list = by_tag.entry(tag.clone()).or_default();
                        if list.last() != Some(&ri) {
                            list.push(ri);
                        }
                    }
                }
            }
        }
        Self {
            by_tag,
            universal,
            is_empty: count == 0,
        }
    }

    /// Invoke `f(rule_idx)` in ascending source order for every rule that could match `tag`.
    fn for_each_candidate(&self, tag: &str, mut f: impl FnMut(usize)) {
        let a = self.by_tag.get(tag).map(Vec::as_slice).unwrap_or(&[]);
        let b = self.universal.as_slice();
        let (mut i, mut j) = (0usize, 0usize);
        while i < a.len() && j < b.len() {
            let ra = a.get(i).copied().unwrap_or(usize::MAX);
            let rb = b.get(j).copied().unwrap_or(usize::MAX);
            if ra < rb {
                f(ra);
                i += 1;
            } else if rb < ra {
                f(rb);
                j += 1;
            } else {
                f(ra);
                i += 1;
                j += 1;
            }
        }
        for &ra in a.get(i..).unwrap_or(&[]) {
            f(ra);
        }
        for &rb in b.get(j..).unwrap_or(&[]) {
            f(rb);
        }
    }
}

/// Compute styles for every node, resolving `@font-face` custom families via `custom_families`.
pub fn compute_all_with_fonts(
    doc: &Document,
    author: &Stylesheet,
    custom_families: &BTreeMap<String, u16>,
) -> Vec<ComputedStyle> {
    let n = doc.nodes.len();
    let mut styles: Vec<ComputedStyle> = Vec::with_capacity(n);
    let ua = ua_sheet();
    let ua_idx = RuleIndex::build(ua, None);
    let quirks = if doc.quirks_mode {
        Some(quirks_ua_sheet())
    } else {
        None
    };
    let quirks_idx = quirks.map(|q| RuleIndex::build(q, None));
    let author_idx = RuleIndex::build(author, None);
    let root_default = ComputedStyle::default();
    // Inline style attributes parsed per element.
    let mut inline_decls: BTreeMap<NodeId, Vec<Declaration>> = BTreeMap::new();
    for id in 0..n {
        if let Some(s) = doc.attr(id, "style") {
            inline_decls.insert(id, css::parse_declarations(s));
        }
    }
    let mut root_font = 12.0;
    let mut match_cache = css::MatchCache::new();
    let mut entries: Vec<Entry> = Vec::new();
    let mut specified: BTreeMap<String, String> = BTreeMap::new();
    for id in 0..n {
        let parent_style = doc
            .parent(id)
            .and_then(|p| styles.get(p))
            .cloned()
            .unwrap_or_else(|| root_default.clone());
        let Some(tag) = doc.element_name(id) else {
            styles.push(parent_style);
            continue;
        };
        entries.clear();
        let mut order = 0usize;
        let sheets: [(u8, Option<(&Stylesheet, &RuleIndex)>); 3] = [
            (0u8, Some((ua, &ua_idx))),
            (0u8, quirks.zip(quirks_idx.as_ref())),
            (1u8, Some((author, &author_idx))),
        ];
        for (origin, sheet_opt) in sheets {
            let Some((sheet, idx)) = sheet_opt else {
                continue;
            };
            if idx.is_empty {
                continue;
            }
            idx.for_each_candidate(tag, |ri| {
                let Some(rule) = sheet.rules.get(ri) else {
                    return;
                };
                let best = rule
                    .selectors
                    .iter()
                    .filter(|s| {
                        s.pseudo_element.is_none()
                            && css::selector_matches_cached(doc, id, s, &mut match_cache)
                    })
                    .map(|s| s.specificity.clone())
                    .max();
                if let Some(spec) = best {
                    for d in &rule.declarations {
                        entries.push(Entry {
                            important: d.important,
                            origin,
                            spec: spec.clone(),
                            order,
                            decl: d,
                        });
                        order += 1;
                    }
                }
            });
        }
        if let Some(decls) = inline_decls.get(&id) {
            for d in decls {
                entries.push(Entry {
                    important: d.important,
                    origin: 2,
                    spec: Specificity(0, 0, 0),
                    order,
                    decl: d,
                });
                order += 1;
            }
        }
        entries.sort_by(|a, b| {
            (a.important, a.origin, &a.spec, a.order).cmp(&(
                b.important,
                b.origin,
                &b.spec,
                b.order,
            ))
        });
        // Custom properties first (resolved at computed-value time with cycle detection).
        let vars = resolve_element_vars(&parent_style.vars, &entries);
        // Pre-resolve CSS `direction` (from parent, HTML `dir` attribute, and cascaded
        // `direction` declarations) so logical properties map to the right physical sides.
        let mut resolved_dir = parent_style.direction;
        let html_dir_hint: Option<&'static str> =
            doc.attr(id, "dir").map(str::trim).and_then(|d| {
                match d.to_ascii_lowercase().as_str() {
                    "rtl" => Some("rtl"),
                    "ltr" => Some("ltr"),
                    "auto" => match crate::bidi::first_strong_is_rtl(&doc.text_content(id)) {
                        Some(true) => Some("rtl"),
                        _ => Some("ltr"),
                    },
                    _ => None,
                }
            });
        let mut dir_hint_applied = false;
        for e in &entries {
            if !dir_hint_applied && e.origin > 0 {
                if let Some(d) = html_dir_hint {
                    resolved_dir = if d == "rtl" {
                        Direction::Rtl
                    } else {
                        Direction::Ltr
                    };
                }
                dir_hint_applied = true;
            }
            if e.decl.name == "direction" {
                let raw_val = if contains_var_fn(&e.decl.value) {
                    substitute_vars(&e.decl.value, &vars, 0).unwrap_or_else(|| "unset".into())
                } else {
                    e.decl.value.clone()
                };
                match raw_val.trim().to_ascii_lowercase().as_str() {
                    "rtl" => resolved_dir = Direction::Rtl,
                    "ltr" | "initial" => resolved_dir = Direction::Ltr,
                    "inherit" | "unset" => resolved_dir = parent_style.direction,
                    _ => {}
                }
            }
        }
        if !dir_hint_applied {
            if let Some(d) = html_dir_hint {
                resolved_dir = if d == "rtl" {
                    Direction::Rtl
                } else {
                    Direction::Ltr
                };
            }
        }

        // Expand shorthands & logical properties with var() substitution, last wins.
        // Apply HTML presentational hints (`dir`, `col width`, `ol/ul type`) right after UA rules
        // so author stylesheets and inline styles always take precedence.
        specified.clear();
        let mut hints_applied = false;
        let apply_html_hints = |sp: &mut BTreeMap<String, String>| {
            if let Some(d) = html_dir_hint {
                sp.insert("direction".into(), d.into());
            }
            if matches!(tag, "col" | "colgroup") {
                if let Some(w) = doc
                    .attr(id, "width")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let css_w = if w.chars().all(|c| c.is_ascii_digit() || c == '.') {
                        format!("{w}px")
                    } else {
                        w.to_string()
                    };
                    sp.insert("width".into(), css_w);
                }
            } else if tag == "ol" {
                if let Some(t) = doc.attr(id, "type").map(str::trim) {
                    let ls = match t {
                        "1" => Some("decimal"),
                        "a" => Some("lower-alpha"),
                        "A" => Some("upper-alpha"),
                        "i" => Some("lower-roman"),
                        "I" => Some("upper-roman"),
                        _ => None,
                    };
                    if let Some(ls) = ls {
                        sp.insert("list-style-type".into(), ls.into());
                    }
                }
            } else if tag == "ul" {
                if let Some(t) = doc.attr(id, "type").map(str::trim) {
                    let tl = t.to_ascii_lowercase();
                    if matches!(tl.as_str(), "disc" | "circle" | "square") {
                        sp.insert("list-style-type".into(), tl);
                    }
                }
            }
        };
        for e in &entries {
            if !hints_applied && e.origin > 0 {
                apply_html_hints(&mut specified);
                hints_applied = true;
            }
            if e.decl.name.starts_with("--") {
                continue;
            }
            if !contains_var_fn(&e.decl.value) {
                for (k, val) in expand_for_dir(&e.decl.name, &e.decl.value, resolved_dir) {
                    specified.insert(k, val);
                }
                continue;
            }
            match substitute_vars(&e.decl.value, &vars, 0) {
                Some(v) => {
                    for (k, val) in expand_for_dir(&e.decl.name, &v, resolved_dir) {
                        specified.insert(k, val);
                    }
                }
                None => {
                    // Invalid at computed-value time: behaves as `unset`.
                    for (k, _) in expand_for_dir(&e.decl.name, "initial", resolved_dir) {
                        specified.insert(k, "unset".into());
                    }
                }
            }
        }
        if !hints_applied {
            apply_html_hints(&mut specified);
        }
        let is_root = id == doc.html;
        let mut cs = compute(
            &specified,
            &parent_style,
            root_font,
            is_root,
            custom_families,
        );
        cs.vars = vars;
        if is_root {
            root_font = cs.font_size;
        }
        styles.push(cs);
    }
    styles
}

fn font_size_keyword(k: &str) -> Option<f64> {
    let px = match k {
        "xx-small" => 9.0,
        "x-small" => 10.0,
        "small" => 13.0,
        "medium" => 16.0,
        "large" => 18.0,
        "x-large" => 24.0,
        "xx-large" => 32.0,
        "xxx-large" => 48.0,
        _ => return None,
    };
    Some(px * PX)
}

fn snap_border(w: f64) -> f64 {
    let px = w / PX;
    if px <= 0.0 {
        0.0
    } else if px < 1.0 {
        PX
    } else {
        px.floor() * PX
    }
}

fn border_width_value(v: &str, em: f64, rem: f64) -> Option<f64> {
    match v.trim().to_ascii_lowercase().as_str() {
        "thin" => Some(PX),
        "medium" => Some(3.0 * PX),
        "thick" => Some(5.0 * PX),
        other => match parse_length(other, em, rem)? {
            Len::Pt(p) if p >= 0.0 => Some(p),
            _ => None,
        },
    }
}

fn parse_justify(v: &str) -> Option<Justify> {
    Some(match v {
        "flex-start" | "start" | "left" | "normal" => Justify::Start,
        "flex-end" | "end" | "right" => Justify::End,
        "center" => Justify::Center,
        "space-between" => Justify::SpaceBetween,
        "space-around" => Justify::SpaceAround,
        "space-evenly" => Justify::SpaceEvenly,
        _ => return None,
    })
}

fn parse_align(v: &str) -> Option<Align> {
    Some(match v {
        "stretch" | "normal" => Align::Stretch,
        "flex-start" | "start" | "self-start" => Align::Start,
        "flex-end" | "end" | "self-end" => Align::End,
        "center" => Align::Center,
        "baseline" | "first baseline" | "last baseline" => Align::Baseline,
        _ => return None,
    })
}

fn parse_single_grid_track(tok: &str, em: f64, rem: f64) -> Option<GridTrack> {
    let t = tok.trim().to_ascii_lowercase();
    if t.is_empty() {
        return None;
    }
    if t == "auto" || t == "min-content" || t == "max-content" {
        return Some(GridTrack::Auto);
    }
    if let Some(fr_str) = t.strip_suffix("fr") {
        let f: f64 = fr_str.trim().parse().ok()?;
        if f.is_finite() && f >= 0.0 {
            return Some(GridTrack::Fr(f));
        }
        return None;
    }
    if let Some(inner) = t.strip_prefix("minmax(").and_then(|s| s.strip_suffix(')')) {
        let parts = split_commas(inner);
        if parts.len() >= 2 {
            let min_t = parse_single_grid_track(parts.first()?, em, rem).unwrap_or(GridTrack::Auto);
            let max_t = parse_single_grid_track(parts.get(1)?, em, rem).unwrap_or(GridTrack::Auto);
            return Some(GridTrack::MinMax(Box::new(min_t), Box::new(max_t)));
        }
        return Some(GridTrack::Auto);
    }
    match parse_length(&t, em, rem) {
        Some(Len::Pt(pt)) if pt >= 0.0 => Some(GridTrack::Pt(pt)),
        Some(Len::Percent(p)) if p >= 0.0 => Some(GridTrack::Percent(p)),
        Some(Len::Calc { pct, pt }) => Some(GridTrack::Calc { pct, pt }),
        Some(Len::Auto) => Some(GridTrack::Auto),
        _ => None,
    }
}

fn parse_grid_tracks(v: &str, em: f64, rem: f64) -> Vec<GridTrack> {
    let mut out = Vec::new();
    for tok in split_components(v) {
        let low = tok.trim().to_ascii_lowercase();
        if low.starts_with('[') && low.ends_with(']') {
            // Optional grid line names like `[main-start]` — skip cleanly.
            continue;
        }
        if let Some(inner) = low
            .strip_prefix("repeat(")
            .and_then(|s| s.strip_suffix(')'))
        {
            if let Some((count_str, pattern_str)) = inner.split_once(',') {
                let c_trim = count_str.trim();
                let pattern: Vec<GridTrack> = split_components(pattern_str)
                    .into_iter()
                    .filter(|p| !(p.starts_with('[') && p.ends_with(']')))
                    .filter_map(|p| parse_single_grid_track(&p, em, rem))
                    .collect();
                if pattern.is_empty() {
                    continue;
                }
                if c_trim == "auto-fit" || c_trim == "auto-fill" {
                    if out.len() < 128 {
                        out.push(GridTrack::AutoRepeat {
                            fit: c_trim == "auto-fit",
                            tracks: pattern,
                        });
                    }
                } else {
                    let count: usize = c_trim.parse().unwrap_or(0).min(64);
                    if count > 0 {
                        for _ in 0..count {
                            if out.len() >= 128 {
                                break;
                            }
                            out.extend(pattern.iter().cloned());
                        }
                    }
                }
            }
        } else if let Some(track) = parse_single_grid_track(&tok, em, rem) {
            if out.len() < 128 {
                out.push(track);
            }
        }
    }
    out
}

fn parse_grid_template_areas(v: &str) -> Vec<Vec<Option<String>>> {
    let trim = v.trim();
    if trim.eq_ignore_ascii_case("none") || trim.is_empty() {
        return Vec::new();
    }
    let mut rows: Vec<Vec<Option<String>>> = Vec::new();
    let bytes = trim.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            let quote = b;
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let row_str = &trim[start..i];
            if i < bytes.len() {
                i += 1;
            }
            let cells: Vec<Option<String>> = row_str
                .split_ascii_whitespace()
                .map(|tok| {
                    if tok.bytes().all(|c| c == b'.') {
                        None
                    } else {
                        Some(tok.to_string())
                    }
                })
                .collect();
            if !cells.is_empty() && rows.len() < 64 {
                rows.push(cells);
            }
        } else {
            i += 1;
        }
    }
    rows
}

fn parse_grid_line_part(part: &str) -> (Option<i32>, Option<usize>) {
    let low = part.trim().to_ascii_lowercase();
    if low.is_empty() || low == "auto" {
        return (None, None);
    }
    if let Some(rest) = low.strip_prefix("span") {
        let n = rest
            .trim()
            .split_ascii_whitespace()
            .find_map(|tok| tok.parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, 64);
        return (None, Some(n));
    }
    if let Ok(line) = low.parse::<i32>() {
        if line != 0 {
            return (Some(line.clamp(-64, 64)), None);
        }
    }
    (None, None)
}

fn parse_grid_line_placement(v: &str) -> GridLinePlacement {
    if let Some((a, b)) = v.split_once('/') {
        let (s_line, s_span) = parse_grid_line_part(a);
        let (e_line, e_span) = parse_grid_line_part(b);
        GridLinePlacement {
            start: s_line,
            end: e_line,
            span: e_span.or(s_span),
        }
    } else {
        let (s_line, s_span) = parse_grid_line_part(v);
        GridLinePlacement {
            start: s_line,
            end: None,
            span: s_span,
        }
    }
}

fn parse_grid_span(v: &str) -> usize {
    let p = parse_grid_line_placement(v);
    if let Some(sp) = p.span {
        return sp;
    }
    if let (Some(s), Some(e)) = (p.start, p.end) {
        if s > 0 && e > s {
            return usize::try_from(e - s).unwrap_or(1).clamp(1, 64);
        }
    }
    1
}

fn parse_background_repeat(v: &str) -> BackgroundRepeat {
    let low = v.trim().to_ascii_lowercase();
    let parts: Vec<&str> = low.split_ascii_whitespace().collect();
    match parts.as_slice() {
        ["no-repeat"] | ["no-repeat", "no-repeat"] => BackgroundRepeat::NoRepeat,
        ["repeat-x"] | ["repeat", "no-repeat"] => BackgroundRepeat::RepeatX,
        ["repeat-y"] | ["no-repeat", "repeat"] => BackgroundRepeat::RepeatY,
        ["repeat"] | ["repeat", "repeat"] => BackgroundRepeat::Repeat,
        _ => {
            if low.contains("no-repeat") {
                BackgroundRepeat::NoRepeat
            } else if low.contains("repeat-x") {
                BackgroundRepeat::RepeatX
            } else if low.contains("repeat-y") {
                BackgroundRepeat::RepeatY
            } else {
                BackgroundRepeat::Repeat
            }
        }
    }
}

fn parse_gradient_stops(raw_stops: &[String], current: Color) -> Option<Vec<GradientStop>> {
    let mut parsed: Vec<(Color, Option<f64>)> = Vec::new();
    for raw_stop in raw_stops {
        let comps = split_components(raw_stop.trim());
        if comps.is_empty() {
            continue;
        }
        let color = match parse_color(comps.first()?, current) {
            Some(Some(c)) => c,
            Some(None) => Color::WHITE,
            None => return None,
        };
        let parse_pos = |p: &str| -> Option<f64> {
            p.trim()
                .strip_suffix('%')
                .and_then(|n| n.trim().parse::<f64>().ok())
                .filter(|x| x.is_finite())
                .map(|x| (x / 100.0).clamp(0.0, 1.0))
        };
        let pos1 = comps.get(1).and_then(|p| parse_pos(p));
        let pos2 = comps.get(2).and_then(|p| parse_pos(p));
        parsed.push((color, pos1));
        if let Some(p2) = pos2 {
            parsed.push((color, Some(p2)));
        }
    }

    if parsed.len() < 2 {
        return None;
    }

    // Normalize unspecified stop positions per CSS Images 3.
    let last_idx = parsed.len() - 1;
    if let Some(first_slot) = parsed.first_mut() {
        if first_slot.1.is_none() {
            first_slot.1 = Some(0.0);
        }
    }
    if let Some(last_slot) = parsed.get_mut(last_idx) {
        if last_slot.1.is_none() {
            last_slot.1 = Some(1.0);
        }
    }
    // Enforce non-decreasing explicit positions.
    let mut prev_pos = 0.0f64;
    for (_, pos) in &mut parsed {
        if let Some(p) = pos {
            if *p < prev_pos {
                *p = prev_pos;
            }
            prev_pos = *p;
        }
    }
    // Fill interior gaps linearly.
    let mut i = 0usize;
    while i < parsed.len() {
        if parsed.get(i).is_some_and(|(_, p)| p.is_some()) {
            i += 1;
            continue;
        }
        let start = i.saturating_sub(1);
        let mut end = i;
        while end < parsed.len() && parsed.get(end).is_some_and(|(_, p)| p.is_none()) {
            end += 1;
        }
        let p0 = parsed.get(start).and_then(|(_, p)| *p).unwrap_or(0.0);
        let p1 = parsed.get(end).and_then(|(_, p)| *p).unwrap_or(1.0);
        let span = (end - start).max(1) as f64;
        for k in (start + 1)..end {
            let t = (k - start) as f64 / span;
            if let Some(slot) = parsed.get_mut(k) {
                slot.1 = Some(p0 + (p1 - p0) * t);
            }
        }
        i = end;
    }

    Some(
        parsed
            .into_iter()
            .map(|(color, pos)| GradientStop {
                color,
                pos: pos.unwrap_or(0.0).clamp(0.0, 1.0),
            })
            .collect(),
    )
}

/// Parse `linear-gradient([angle | to <side-or-corner>,] <color-stop>, ...)`.
fn parse_linear_gradient(v: &str, current: Color) -> Option<LinearGradient> {
    let trimmed = v.trim();
    let low = trimmed.to_ascii_lowercase();
    if !low.starts_with("linear-gradient(") || !trimmed.ends_with(')') {
        return None;
    }
    let inner = trimmed.get(16..trimmed.len().saturating_sub(1))?;
    let raw_parts = split_commas(inner);
    if raw_parts.len() < 2 {
        return None;
    }

    let mut direction = LinearDirection::Angle(180.0);
    let mut stop_start = 0usize;
    let first = raw_parts.first()?.trim();
    let first_low = first.to_ascii_lowercase();
    if let Some(ang) = parse_angle_deg(&first_low) {
        direction = LinearDirection::Angle(ang);
        stop_start = 1;
    } else if let Some(dir) = first_low.strip_prefix("to ") {
        let words: Vec<&str> = dir.split_whitespace().collect();
        let mut dx = 0.0f64;
        let mut dy = 0.0f64;
        let mut ok = !words.is_empty();
        for w in words {
            match w {
                "top" => dy -= 1.0,
                "bottom" => dy += 1.0,
                "left" => dx -= 1.0,
                "right" => dx += 1.0,
                _ => ok = false,
            }
        }
        if ok && (dx != 0.0 || dy != 0.0) {
            if dx != 0.0 && dy != 0.0 {
                direction = LinearDirection::Corner { dx, dy };
            } else {
                let mut angle_deg = dx.atan2(-dy).to_degrees();
                if angle_deg < 0.0 {
                    angle_deg += 360.0;
                }
                direction = LinearDirection::Angle(angle_deg);
            }
            stop_start = 1;
        }
    }

    let stops = parse_gradient_stops(raw_parts.get(stop_start..).unwrap_or(&[]), current)?;
    Some(LinearGradient { direction, stops })
}

/// Parse `radial-gradient([ [ <shape> || <size> ] [ at <position> ]? , ]? <color-stop>, ...)`.
fn parse_radial_gradient(v: &str, current: Color, em: f64, rem: f64) -> Option<RadialGradient> {
    let trimmed = v.trim();
    let low = trimmed.to_ascii_lowercase();
    if !low.starts_with("radial-gradient(") || !trimmed.ends_with(')') {
        return None;
    }
    let inner = trimmed.get(16..trimmed.len().saturating_sub(1))?;
    let raw_parts = split_commas(inner);
    if raw_parts.len() < 2 {
        return None;
    }

    let mut shape: Option<RadialShape> = None;
    let mut size: Option<RadialSize> = None;
    let mut center_x = Len::Percent(50.0);
    let mut center_y = Len::Percent(50.0);
    let mut stop_start = 0usize;

    let first = raw_parts.first()?.trim();
    let first_comps = split_components(first);
    let first_is_color = first_comps
        .first()
        .is_some_and(|tok| parse_color(tok, current).is_some());

    if !first_is_color && !first_comps.is_empty() {
        // Split optional `at <position>` suffix.
        let at_idx = first_comps
            .iter()
            .position(|c| c.eq_ignore_ascii_case("at"));
        let head = match at_idx {
            Some(i) => first_comps.get(..i).unwrap_or(&[]),
            None => first_comps.as_slice(),
        };
        let pos_slice = match at_idx {
            Some(i) => first_comps.get(i + 1..).unwrap_or(&[]),
            None => &[],
        };
        if !pos_slice.is_empty() {
            let pos_str = pos_slice.join(" ");
            if let Some(o) = parse_transform_origin(&pos_str, em, rem) {
                center_x = o.x;
                center_y = o.y;
            }
        }
        let mut explicit_lens: Vec<Len> = Vec::new();
        let mut valid_prelude = at_idx.is_some() || !head.is_empty();
        for tok in head {
            match tok.to_ascii_lowercase().as_str() {
                "circle" => shape = Some(RadialShape::Circle),
                "ellipse" => shape = Some(RadialShape::Ellipse),
                "closest-side" => size = Some(RadialSize::ClosestSide),
                "farthest-side" => size = Some(RadialSize::FarthestSide),
                "closest-corner" => size = Some(RadialSize::ClosestCorner),
                "farthest-corner" => size = Some(RadialSize::FarthestCorner),
                other => {
                    if let Some(l) = parse_length(other, em, rem) {
                        explicit_lens.push(l);
                    } else {
                        valid_prelude = false;
                    }
                }
            }
        }
        if !explicit_lens.is_empty() {
            let l1 = explicit_lens.first().copied().unwrap_or(Len::Auto);
            let l2 = explicit_lens.get(1).copied();
            size = Some(RadialSize::Explicit(l1, l2));
            if shape.is_none() {
                shape = Some(if l2.is_some() {
                    RadialShape::Ellipse
                } else {
                    RadialShape::Circle
                });
            }
        }
        if valid_prelude {
            stop_start = 1;
        }
    }

    let stops = parse_gradient_stops(raw_parts.get(stop_start..).unwrap_or(&[]), current)?;
    Some(RadialGradient {
        shape: shape.unwrap_or(RadialShape::Ellipse),
        size: size.unwrap_or(RadialSize::FarthestCorner),
        center_x,
        center_y,
        stops,
    })
}

fn parse_conic_angle_deg(tok: &str) -> Option<f64> {
    let l = tok.trim().to_ascii_lowercase();
    if let Some(d) = l.strip_suffix("deg") {
        d.trim().parse::<f64>().ok().filter(|v| v.is_finite())
    } else if let Some(t) = l.strip_suffix("turn") {
        t.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| v * 360.0)
    } else if let Some(r) = l.strip_suffix("rad") {
        r.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(f64::to_degrees)
    } else if let Some(g) = l.strip_suffix("grad") {
        g.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| v * 0.9)
    } else if l == "0" {
        Some(0.0)
    } else {
        None
    }
}

fn parse_conic_stop_pos(tok: &str) -> Option<f64> {
    let l = tok.trim().to_ascii_lowercase();
    if let Some(pct) = l.strip_suffix('%') {
        pct.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| v / 100.0)
    } else {
        parse_conic_angle_deg(&l).map(|deg| deg / 360.0)
    }
}

fn parse_conic_gradient(v: &str, current: Color, em: f64, rem: f64) -> Option<ConicGradient> {
    let low = v.to_ascii_lowercase();
    let (prefix_len, repeating) = if let Some(pos) = low.find("repeating-conic-gradient(") {
        (pos + "repeating-conic-gradient(".len(), true)
    } else {
        let pos = low.find("conic-gradient(")?;
        (pos + "conic-gradient(".len(), false)
    };
    let rest = v.get(prefix_len..)?;
    let mut depth = 1i32;
    let mut end = None;
    for (i, ch) in rest.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let inner = rest.get(..end?)?;
    let raw_parts: Vec<String> = split_commas(inner)
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if raw_parts.len() < 2 {
        return None;
    }

    let mut from_angle_deg = 0.0f64;
    let mut center_x = Len::Percent(50.0);
    let mut center_y = Len::Percent(50.0);
    let mut stop_start = 0usize;

    if let Some(first) = raw_parts.first() {
        let comps = split_components(first);
        let first_low = comps.first().map(|s| s.to_ascii_lowercase());
        if matches!(first_low.as_deref(), Some("from" | "at")) {
            let mut idx = 0usize;
            while let Some(tok) = comps.get(idx) {
                let tl = tok.to_ascii_lowercase();
                if tl == "from" {
                    if let Some(ang) = comps.get(idx + 1).and_then(|a| parse_conic_angle_deg(a)) {
                        from_angle_deg = ang;
                        idx += 2;
                        continue;
                    }
                } else if tl == "at" {
                    let pos_slice = comps.get(idx + 1..).unwrap_or(&[]);
                    if !pos_slice.is_empty() {
                        let pos_str = pos_slice.join(" ");
                        if let Some(o) = parse_transform_origin(&pos_str, em, rem) {
                            center_x = o.x;
                            center_y = o.y;
                        }
                    }
                    break;
                }
                idx += 1;
            }
            stop_start = 1;
        }
    }

    let mut raw_stops: Vec<(Color, Option<f64>)> = Vec::new();
    for part in raw_parts.get(stop_start..).unwrap_or(&[]) {
        let comps = split_components(part);
        if comps.is_empty() {
            continue;
        }
        let mut color_opt: Option<Color> = None;
        let mut positions: Vec<f64> = Vec::new();
        for c in &comps {
            if color_opt.is_none() {
                if let Some(col) = parse_color(c, current) {
                    color_opt = Some(col.unwrap_or(Color::WHITE));
                    continue;
                }
            }
            if let Some(p) = parse_conic_stop_pos(c) {
                positions.push(p);
            }
        }
        if let Some(col) = color_opt {
            if positions.is_empty() {
                raw_stops.push((col, None));
            } else {
                for p in positions {
                    raw_stops.push((col, Some(p)));
                }
            }
        }
    }
    if raw_stops.len() < 2 {
        return None;
    }
    let last_idx = raw_stops.len() - 1;
    if let Some(first) = raw_stops.first_mut() {
        if first.1.is_none() {
            first.1 = Some(0.0);
        }
    }
    if let Some(last) = raw_stops.last_mut() {
        if last.1.is_none() {
            last.1 = Some(1.0);
        }
    }
    // Fill missing intermediate positions linearly.
    let mut i = 0usize;
    while i < raw_stops.len() {
        if raw_stops.get(i).is_some_and(|s| s.1.is_none()) {
            let start_i = i.saturating_sub(1);
            let mut end_i = i + 1;
            while end_i < raw_stops.len() && raw_stops.get(end_i).is_some_and(|s| s.1.is_none()) {
                end_i += 1;
            }
            let p0 = raw_stops.get(start_i).and_then(|s| s.1).unwrap_or(0.0);
            let p1 = raw_stops.get(end_i).and_then(|s| s.1).unwrap_or(1.0);
            let span = (end_i.saturating_sub(start_i)).max(1) as f64;
            for k in (start_i + 1)..end_i {
                if let Some(slot) = raw_stops.get_mut(k) {
                    slot.1 = Some(p0 + (p1 - p0) * ((k - start_i) as f64) / span);
                }
            }
            i = end_i;
        } else {
            i += 1;
        }
    }

    let mut stops: Vec<GradientStop> = Vec::with_capacity(raw_stops.len());
    let mut prev_pos = 0.0f64;
    for (idx, (color, pos)) in raw_stops.into_iter().enumerate() {
        let p = pos
            .unwrap_or(if idx == last_idx { 1.0 } else { 0.0 })
            .clamp(0.0, 1.0)
            .max(prev_pos);
        prev_pos = p;
        stops.push(GradientStop { pos: p, color });
    }
    if repeating {
        let period = stops.last().map_or(1.0, |s| s.pos);
        if period > 0.01 && period < 0.99 {
            let base = stops.clone();
            let mut tiled = Vec::new();
            let mut offset = 0.0f64;
            let mut guard = 0usize;
            while offset < 1.0 - 1e-4 && guard < 36 {
                guard += 1;
                for st in &base {
                    let np = (offset + st.pos).clamp(0.0, 1.0);
                    tiled.push(GradientStop {
                        pos: np,
                        color: st.color,
                    });
                    if np >= 1.0 - 1e-4 {
                        break;
                    }
                }
                offset += period;
            }
            if tiled.len() >= 2 {
                stops = tiled;
            }
        }
    }
    Some(ConicGradient {
        from_angle_deg,
        center_x,
        center_y,
        stops,
    })
}

fn parse_css_gradient(v: &str, current: Color, em: f64, rem: f64) -> Option<CssGradient> {
    if let Some(lg) = parse_linear_gradient(v, current) {
        return Some(CssGradient::Linear(lg));
    }
    if let Some(rg) = parse_radial_gradient(v, current, em, rem) {
        return Some(CssGradient::Radial(rg));
    }
    if let Some(cg) = parse_conic_gradient(v, current, em, rem) {
        return Some(CssGradient::Conic(cg));
    }
    None
}

fn parse_text_shadows(v: &str, em: f64, rem: f64, current: Color) -> Vec<TextShadow> {
    let trimmed = v.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Vec::new();
    }
    let mut out = Vec::new();
    for raw in split_commas(trimmed) {
        let mut lengths: Vec<f64> = Vec::new();
        let mut color_alpha: Option<(Color, f64)> = None;
        let mut valid = true;
        for comp in split_components(raw.trim()) {
            let low = comp.to_ascii_lowercase();
            if let Some(Len::Pt(pt)) = parse_length(&low, em, rem) {
                lengths.push(pt);
            } else if let Some(ca) = parse_color_alpha(&comp, current) {
                color_alpha = ca;
            } else {
                valid = false;
                break;
            }
        }
        if !valid || lengths.len() < 2 || lengths.len() > 3 {
            continue;
        }
        let blur = lengths.get(2).copied().unwrap_or(0.0);
        if blur < 0.0 {
            continue;
        }
        let Some((color, alpha)) = color_alpha.or(Some((current, 1.0))) else {
            continue;
        };
        if alpha <= 0.0 {
            continue;
        }
        out.push(TextShadow {
            offset_x: lengths.first().copied().unwrap_or(0.0),
            offset_y: lengths.get(1).copied().unwrap_or(0.0),
            blur,
            color,
            alpha: alpha.clamp(0.0, 1.0),
        });
    }
    out
}

fn parse_box_shadows(v: &str, em: f64, rem: f64, current: Color) -> Vec<BoxShadow> {
    let trimmed = v.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Vec::new();
    }
    let mut out = Vec::new();
    for raw in split_commas(trimmed) {
        let mut inset = false;
        let mut lengths: Vec<f64> = Vec::new();
        let mut color_alpha: Option<(Color, f64)> = None;
        let mut valid = true;
        for comp in split_components(raw.trim()) {
            let low = comp.to_ascii_lowercase();
            if low == "inset" {
                inset = true;
            } else if let Some(Len::Pt(pt)) = parse_length(&low, em, rem) {
                lengths.push(pt);
            } else if let Some(ca) = parse_color_alpha(&comp, current) {
                color_alpha = ca;
            } else {
                valid = false;
                break;
            }
        }
        if !valid || lengths.len() < 2 {
            continue;
        }
        let Some((color, alpha)) = color_alpha.or(Some((current, 1.0))) else {
            continue;
        };
        if alpha <= 0.0 {
            continue;
        }
        out.push(BoxShadow {
            offset_x: lengths.first().copied().unwrap_or(0.0),
            offset_y: lengths.get(1).copied().unwrap_or(0.0),
            blur: lengths.get(2).copied().unwrap_or(0.0).max(0.0),
            spread: lengths.get(3).copied().unwrap_or(0.0),
            color,
            alpha: alpha.clamp(0.0, 1.0),
            inset,
        });
    }
    out
}

fn parse_scale_factor(s: &str) -> Option<f64> {
    let t = s.trim();
    if let Some(pct) = t.strip_suffix('%') {
        let v: f64 = pct.trim().parse().ok()?;
        return v.is_finite().then_some(v / 100.0);
    }
    let v: f64 = t.parse().ok()?;
    v.is_finite().then_some(v)
}

fn parse_transform(v: &str, em: f64, rem: f64) -> Vec<TransformOp> {
    let trimmed = v.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Vec::new();
    }
    let mut ops = Vec::new();
    for comp in split_components(trimmed) {
        let Some(open) = comp.find('(') else {
            continue;
        };
        let Some(inner) = comp.get(open + 1..).and_then(|s| s.strip_suffix(')')) else {
            continue;
        };
        let func = comp.get(..open).unwrap_or("").trim().to_ascii_lowercase();
        let args: Vec<&str> = inner.split(',').map(str::trim).collect();
        match func.as_str() {
            "rotate" => {
                if let Some(a) = args.first().and_then(|s| parse_angle_deg(s)) {
                    ops.push(TransformOp::Rotate(a));
                }
            }
            "scale" => {
                if let Some(sx) = args.first().and_then(|s| parse_scale_factor(s)) {
                    let sy = args
                        .get(1)
                        .and_then(|s| parse_scale_factor(s))
                        .unwrap_or(sx);
                    ops.push(TransformOp::Scale(sx, sy));
                }
            }
            "scalex" => {
                if let Some(sx) = args.first().and_then(|s| parse_scale_factor(s)) {
                    ops.push(TransformOp::Scale(sx, 1.0));
                }
            }
            "scaley" => {
                if let Some(sy) = args.first().and_then(|s| parse_scale_factor(s)) {
                    ops.push(TransformOp::Scale(1.0, sy));
                }
            }
            "translate" => {
                if let Some(tx) = args.first().and_then(|s| parse_length(s, em, rem)) {
                    let ty = args
                        .get(1)
                        .and_then(|s| parse_length(s, em, rem))
                        .unwrap_or(Len::Pt(0.0));
                    ops.push(TransformOp::Translate(tx, ty));
                }
            }
            "translatex" => {
                if let Some(tx) = args.first().and_then(|s| parse_length(s, em, rem)) {
                    ops.push(TransformOp::Translate(tx, Len::Pt(0.0)));
                }
            }
            "translatey" => {
                if let Some(ty) = args.first().and_then(|s| parse_length(s, em, rem)) {
                    ops.push(TransformOp::Translate(Len::Pt(0.0), ty));
                }
            }
            "skew" => {
                if let Some(ax) = args.first().and_then(|s| parse_angle_deg(s)) {
                    let ay = args.get(1).and_then(|s| parse_angle_deg(s)).unwrap_or(0.0);
                    ops.push(TransformOp::Skew(ax, ay));
                }
            }
            "skewx" => {
                if let Some(ax) = args.first().and_then(|s| parse_angle_deg(s)) {
                    ops.push(TransformOp::Skew(ax, 0.0));
                }
            }
            "skewy" => {
                if let Some(ay) = args.first().and_then(|s| parse_angle_deg(s)) {
                    ops.push(TransformOp::Skew(0.0, ay));
                }
            }
            "matrix" if args.len() == 6 => {
                let nums: Vec<f64> = args
                    .iter()
                    .filter_map(|s| s.parse::<f64>().ok().filter(|n| n.is_finite()))
                    .collect();
                if let [a, b, c, d, e, f] = nums.as_slice() {
                    ops.push(TransformOp::Matrix([*a, *b, *c, *d, *e * PX, *f * PX]));
                }
            }
            _ => {}
        }
    }
    ops
}

fn parse_transform_origin(v: &str, em: f64, rem: f64) -> Option<TransformOrigin> {
    let parts = split_components(v);
    if parts.is_empty() {
        return None;
    }
    let parse_axis = |tok: &str, is_x: bool| -> Option<Len> {
        match tok.trim().to_ascii_lowercase().as_str() {
            "left" if is_x => Some(Len::Percent(0.0)),
            "right" if is_x => Some(Len::Percent(100.0)),
            "top" if !is_x => Some(Len::Percent(0.0)),
            "bottom" if !is_x => Some(Len::Percent(100.0)),
            "center" => Some(Len::Percent(50.0)),
            other => parse_length(other, em, rem),
        }
    };
    let first = parts.first()?;
    if parts.len() == 1 {
        let low = first.to_ascii_lowercase();
        return match low.as_str() {
            "top" => Some(TransformOrigin {
                x: Len::Percent(50.0),
                y: Len::Percent(0.0),
            }),
            "bottom" => Some(TransformOrigin {
                x: Len::Percent(50.0),
                y: Len::Percent(100.0),
            }),
            _ => parse_axis(first, true).map(|x| TransformOrigin {
                x,
                y: Len::Percent(50.0),
            }),
        };
    }
    let second = parts.get(1)?;
    let f_low = first.trim().to_ascii_lowercase();
    let s_low = second.trim().to_ascii_lowercase();
    let reversed_kw = matches!(f_low.as_str(), "top" | "bottom")
        && matches!(s_low.as_str(), "left" | "right" | "center")
        || (f_low == "center" && matches!(s_low.as_str(), "left" | "right"));
    let (x_tok, y_tok) = if reversed_kw {
        (second, first)
    } else {
        (first, second)
    };
    let x = parse_axis(x_tok, true)?;
    let y = parse_axis(y_tok, false)?;
    Some(TransformOrigin { x, y })
}

/// Compute a style from specified longhands and the parent style.
fn compute(
    sp: &BTreeMap<String, String>,
    parent: &ComputedStyle,
    root_font: f64,
    is_root: bool,
    custom_families: &BTreeMap<String, u16>,
) -> ComputedStyle {
    let initial = ComputedStyle::default();
    // Start with inherited values, non-inherited reset to initial.
    let mut cs = ComputedStyle {
        color: parent.color,
        family: parent.family,
        family_fallbacks: parent.family_fallbacks,
        font_size: parent.font_size,
        font_size_explicit: parent.font_size_explicit,
        bold: parent.bold,
        italic: parent.italic,
        line_height: parent.line_height,
        text_align: parent.text_align,
        text_transform: parent.text_transform,
        text_indent: parent.text_indent,
        white_space: parent.white_space,
        overflow_wrap: parent.overflow_wrap,
        word_break: parent.word_break,
        underline: parent.underline,
        line_through: parent.line_through,
        overline: parent.overline,
        text_decoration_color: parent.text_decoration_color,
        letter_spacing: parent.letter_spacing,
        word_spacing: parent.word_spacing,
        caption_side: parent.caption_side,
        border_collapse: parent.border_collapse,
        border_spacing: parent.border_spacing,
        list_style: parent.list_style,
        list_style_custom: parent.list_style_custom.clone(),
        list_style_literal: parent.list_style_literal.clone(),
        visibility_hidden: parent.visibility_hidden,
        page_name: parent.page_name.clone(),
        accent_color: parent.accent_color,
        orphans: parent.orphans,
        widows: parent.widows,
        writing_mode: parent.writing_mode,
        direction: parent.direction,
        filter_grayscale: parent.filter_grayscale,
        text_shadows: parent.text_shadows.clone(),
        ..initial.clone()
    };
    if sp.is_empty() {
        cs.border_color = [cs.color; 4];
        cs.column_rule_color = cs.color;
        return cs;
    }
    let get = |k: &str| -> Option<String> {
        let v = sp.get(k)?.trim().to_string();
        let l = v.to_ascii_lowercase();
        match l.as_str() {
            "inherit" => Some("inherit".into()),
            "initial" => Some("initial".into()),
            "unset" => {
                if INHERITED.contains(&k) {
                    Some("inherit".into())
                } else {
                    Some("initial".into())
                }
            }
            "revert" | "revert-layer" => None,
            _ => Some(v),
        }
    };

    // --- font-size (needed for em units) ---
    if let Some(v) = get("font-size") {
        let l = v.to_ascii_lowercase();
        let (size, explicit) = match l.as_str() {
            "inherit" => (Some(parent.font_size), parent.font_size_explicit),
            "initial" => (Some(12.0), false),
            "smaller" => (Some(parent.font_size / 1.2), parent.font_size_explicit),
            "larger" => (Some(parent.font_size * 1.2), parent.font_size_explicit),
            k => {
                if let Some(kw) = font_size_keyword(k) {
                    (Some(kw), false)
                } else {
                    match parse_length(k, parent.font_size, root_font) {
                        Some(Len::Pt(p)) if p >= 0.0 => (Some(p), true),
                        Some(Len::Percent(p)) if p >= 0.0 => {
                            (Some(parent.font_size * p / 100.0), true)
                        }
                        Some(Len::Calc { pct, pt }) => {
                            let val = parent.font_size * pct / 100.0 + pt;
                            if val >= 0.0 {
                                (Some(val), true)
                            } else {
                                (Some(0.0), true)
                            }
                        }
                        _ => (None, parent.font_size_explicit),
                    }
                }
            }
        };
        if let Some(s) = size {
            cs.font_size = s;
            cs.font_size_explicit = explicit;
        }
    }
    // font-family (with Blink's monospace default-size quirk for UA medium size).
    let mut family_monospace_only = false;
    if let Some(v) = get("font-family") {
        match v.as_str() {
            "inherit" => {}
            "initial" => {
                cs.family = Family::Serif;
                cs.family_fallbacks = [None, None, None];
            }
            _ => {
                let (primary, fallbacks) =
                    fonts::resolve_family_chain_with_custom(&v, custom_families);
                cs.family = primary;
                cs.family_fallbacks = fallbacks;
                let t = v
                    .trim()
                    .trim_matches(|c| c == '"' || c == '\'')
                    .to_ascii_lowercase();
                family_monospace_only = t == "monospace";
            }
        }
    }
    if family_monospace_only && !sp.contains_key("font-size") && !parent.font_size_explicit {
        cs.font_size = parent.font_size * 13.0 / 16.0;
    }
    let em = cs.font_size;
    let rem = if is_root { em } else { root_font };
    let len = |v: &str| parse_length(v, em, rem);

    if let Some(v) = get("font-weight") {
        cs.bold = match v.to_ascii_lowercase().as_str() {
            "inherit" => parent.bold,
            "initial" | "normal" | "lighter" => false,
            "bold" | "bolder" => true,
            n => n.parse::<f64>().map(|w| w >= 600.0).unwrap_or(parent.bold),
        };
    }
    if let Some(v) = get("font-style") {
        cs.italic = match v.to_ascii_lowercase().as_str() {
            "inherit" => parent.italic,
            "italic" | "oblique" => true,
            _ => false,
        };
    }
    if let Some(v) = get("color") {
        match v.as_str() {
            "inherit" => {}
            "initial" => cs.color = Color::BLACK,
            _ => {
                if let Some(Some(c)) = parse_color(&v, parent.color) {
                    cs.color = c;
                }
            }
        }
    }
    if let Some(v) = get("line-height") {
        let l = v.to_ascii_lowercase();
        match l.as_str() {
            "inherit" => {}
            "initial" | "normal" => cs.line_height = LineHeight::Normal,
            _ => {
                if let Ok(f) = l.parse::<f64>() {
                    if f.is_finite() && f >= 0.0 {
                        cs.line_height = LineHeight::Factor(f);
                    }
                } else {
                    match len(&l) {
                        Some(Len::Pt(p)) if p >= 0.0 => cs.line_height = LineHeight::Pt(p),
                        Some(Len::Percent(p)) if p >= 0.0 => {
                            cs.line_height = LineHeight::Pt(em * p / 100.0)
                        }
                        Some(Len::Calc { pct, pt }) => {
                            let val = em * pct / 100.0 + pt;
                            if val >= 0.0 {
                                cs.line_height = LineHeight::Pt(val);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    if let Some(v) = get("direction") {
        cs.direction = match v.to_ascii_lowercase().as_str() {
            "inherit" => parent.direction,
            "initial" | "ltr" => Direction::Ltr,
            "rtl" => Direction::Rtl,
            _ => cs.direction,
        };
    }
    if let Some(v) = get("text-align") {
        cs.text_align = match v.to_ascii_lowercase().as_str() {
            "inherit" => parent.text_align,
            "initial" | "start" => TextAlign::Start,
            "end" => TextAlign::End,
            "center" | "-webkit-center" => TextAlign::Center,
            "right" | "-webkit-right" => TextAlign::Right,
            "left" | "-webkit-left" => TextAlign::Left,
            "justify" => TextAlign::Justify,
            _ => cs.text_align,
        };
    }
    if let Some(v) = get("text-transform") {
        cs.text_transform = match v.to_ascii_lowercase().as_str() {
            "inherit" => parent.text_transform,
            "uppercase" => TextTransform::Upper,
            "lowercase" => TextTransform::Lower,
            "capitalize" => TextTransform::Capitalize,
            _ => TextTransform::None,
        };
    }
    if let Some(v) = get("text-indent") {
        let l = v.to_ascii_lowercase();
        if l == "inherit" {
            cs.text_indent = parent.text_indent;
        } else if l == "initial" {
            cs.text_indent = Len::Pt(0.0);
        } else if let Some(parsed) = len(&v) {
            cs.text_indent = parsed;
        }
    }
    if let Some(v) = get("white-space") {
        cs.white_space = match v.to_ascii_lowercase().as_str() {
            "inherit" => parent.white_space,
            "nowrap" => WhiteSpace::NoWrap,
            "pre" => WhiteSpace::Pre,
            "pre-wrap" => WhiteSpace::PreWrap,
            "break-spaces" => WhiteSpace::BreakSpaces,
            "pre-line" => WhiteSpace::PreLine,
            _ => WhiteSpace::Normal,
        };
    }
    if let Some(v) = get("overflow-wrap") {
        cs.overflow_wrap = match v.to_ascii_lowercase().as_str() {
            "inherit" => parent.overflow_wrap,
            "break-word" => OverflowWrap::BreakWord,
            "anywhere" => OverflowWrap::Anywhere,
            _ => OverflowWrap::Normal,
        };
    }
    if let Some(v) = get("word-break") {
        cs.word_break = match v.to_ascii_lowercase().as_str() {
            "inherit" => parent.word_break,
            "break-all" => WordBreak::BreakAll,
            "break-word" => WordBreak::BreakWord,
            _ => WordBreak::Normal,
        };
    }
    if let Some(v) = get("text-decoration-line") {
        let l = v.to_ascii_lowercase();
        if l != "inherit" {
            if l == "none" || l == "initial" {
                cs.underline = false;
                cs.line_through = false;
                cs.overline = false;
            } else {
                cs.underline = l.contains("underline");
                cs.line_through = l.contains("line-through");
                cs.overline = l.contains("overline");
            }
        }
    }
    if let Some(v) = get("text-decoration-color") {
        let l = v.to_ascii_lowercase();
        match l.as_str() {
            "inherit" => cs.text_decoration_color = parent.text_decoration_color,
            "initial" | "currentcolor" => cs.text_decoration_color = None,
            _ => {
                if let Some(c_opt) = parse_color(&v, cs.color) {
                    cs.text_decoration_color = c_opt;
                }
            }
        }
    }
    if let Some(v) = get("letter-spacing") {
        let l = v.to_ascii_lowercase();
        match l.as_str() {
            "inherit" => cs.letter_spacing = parent.letter_spacing,
            "normal" | "initial" => cs.letter_spacing = 0.0,
            _ => {
                if let Some(Len::Pt(p)) = len(&l) {
                    cs.letter_spacing = p;
                }
            }
        }
    }
    if let Some(v) = get("word-spacing") {
        let l = v.to_ascii_lowercase();
        match l.as_str() {
            "inherit" => cs.word_spacing = parent.word_spacing,
            "normal" | "initial" => cs.word_spacing = 0.0,
            _ => {
                if let Some(Len::Pt(p)) = len(&l) {
                    cs.word_spacing = p;
                }
            }
        }
    }
    if let Some(v) = get("caption-side") {
        cs.caption_side = match v.to_ascii_lowercase().as_str() {
            "inherit" => parent.caption_side,
            "bottom" => CaptionSide::Bottom,
            _ => CaptionSide::Top,
        };
    }
    if let Some(v) = get("text-overflow") {
        let l = v.to_ascii_lowercase();
        cs.text_overflow_ellipsis = l == "ellipsis";
    }
    if let Some(v) = get("visibility") {
        cs.visibility_hidden = matches!(v.to_ascii_lowercase().as_str(), "hidden" | "collapse");
    }
    if let Some(v) = get("list-style-type") {
        let trimmed = v.trim();
        let low = trimmed.to_ascii_lowercase();
        if low == "inherit" {
            cs.list_style = parent.list_style;
            cs.list_style_custom = parent.list_style_custom.clone();
            cs.list_style_literal = parent.list_style_literal.clone();
        } else if low == "initial" || low == "unset" {
            cs.list_style = ListStyle::Disc;
            cs.list_style_custom = None;
            cs.list_style_literal = None;
        } else if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
        {
            let inner = trimmed.get(1..trimmed.len() - 1).unwrap_or("");
            cs.list_style = ListStyle::Decimal;
            cs.list_style_custom = None;
            cs.list_style_literal = Some(unescape_css_string(inner));
        } else if let Some(ls) = parse_list_style(&low) {
            cs.list_style = ls;
            cs.list_style_custom = None;
            cs.list_style_literal = None;
        } else if !low.is_empty() && !low.contains(char::is_whitespace) {
            // Custom `@counter-style` identifier
            cs.list_style = ListStyle::Decimal;
            cs.list_style_custom = Some(low);
            cs.list_style_literal = None;
        }
    }
    if let Some(v) = get("border-collapse") {
        cs.border_collapse = v.eq_ignore_ascii_case("collapse");
    }
    if let Some(v) = get("border-spacing") {
        let parts: Vec<f64> = split_components(&v)
            .iter()
            .filter_map(|p| match len(p) {
                Some(Len::Pt(x)) if x >= 0.0 => Some(x),
                _ => None,
            })
            .collect();
        if let Some(h) = parts.first() {
            cs.border_spacing = (*h, parts.get(1).copied().unwrap_or(*h));
        }
    }

    // --- non-inherited ---
    if let Some(v) = get("display") {
        cs.display = match v.to_ascii_lowercase().as_str() {
            "none" => Display::None,
            "block" | "flow-root" | "contents" | "run-in" => Display::Block,
            "grid" => Display::Grid,
            "inline" => Display::Inline,
            "inline-block" | "inline-flex" | "inline-grid" | "inline-table" => Display::InlineBlock,
            "list-item" => Display::ListItem,
            "flex" | "-webkit-box" | "-webkit-flex" => Display::Flex,
            "table" => Display::Table,
            "table-row-group" => Display::TableRowGroup,
            "table-header-group" => Display::TableHeaderGroup,
            "table-footer-group" => Display::TableFooterGroup,
            "table-row" => Display::TableRow,
            "table-cell" => Display::TableCell,
            "table-caption" => Display::TableCaption,
            "table-column" | "table-column-group" => Display::TableColumn,
            "inherit" => parent.display,
            _ => cs.display,
        };
        cs.flow_root = v.eq_ignore_ascii_case("flow-root");
    }
    if let Some(v) = get("background-color") {
        match v.as_str() {
            "inherit" => {
                cs.background = parent.background;
                cs.background_alpha = parent.background_alpha;
            }
            "initial" => {
                cs.background = None;
                cs.background_alpha = 1.0;
            }
            _ => match parse_color_alpha(&v, cs.color) {
                Some(Some((c, a))) => {
                    cs.background = Some(c);
                    cs.background_alpha = a.clamp(0.0, 1.0);
                }
                Some(None) => {
                    cs.background = None;
                    cs.background_alpha = 1.0;
                }
                None => {}
            },
        }
    }
    const SIDE_KEYS: [(&str, &str, &str, &str, &str); 4] = [
        (
            "margin-top",
            "padding-top",
            "border-top-style",
            "border-top-width",
            "border-top-color",
        ),
        (
            "margin-right",
            "padding-right",
            "border-right-style",
            "border-right-width",
            "border-right-color",
        ),
        (
            "margin-bottom",
            "padding-bottom",
            "border-bottom-style",
            "border-bottom-width",
            "border-bottom-color",
        ),
        (
            "margin-left",
            "padding-left",
            "border-left-style",
            "border-left-width",
            "border-left-color",
        ),
    ];
    for (i, &(mk, pk, bsk, bwk, bck)) in SIDE_KEYS.iter().enumerate() {
        if let Some(v) = get(mk) {
            if let Some(l) = len(&v) {
                if let Some(m) = cs.margin.get_mut(i) {
                    *m = l;
                }
            }
        }
        if let Some(v) = get(pk) {
            match len(&v) {
                Some(Len::Auto) | None => {}
                Some(l) => {
                    if let Some(p) = cs.padding.get_mut(i) {
                        *p = l;
                    }
                }
            }
        }
        if let Some(v) = get(bsk) {
            if let Some(bs) = parse_border_style(&v) {
                if let Some(b) = cs.border_style.get_mut(i) {
                    *b = bs;
                }
            }
        }
        let mut width = 3.0 * PX;
        if let Some(v) = get(bwk) {
            if let Some(w) = border_width_value(&v, em, rem) {
                width = w;
            }
        }
        let style = cs.border_style.get(i).copied().unwrap_or(BorderStyle::None);
        if let Some(w) = cs.border_width.get_mut(i) {
            *w = if style == BorderStyle::None {
                0.0
            } else {
                snap_border(width)
            };
        }
        let mut color = cs.color;
        if let Some(v) = get(bck) {
            if let Some(c) = parse_color(&v, cs.color) {
                match c {
                    Some(c) => color = c,
                    None => {
                        // transparent border keeps its width but paints nothing.
                        color = Color::WHITE;
                        if let Some(st) = cs.border_style.get_mut(i) {
                            if *st != BorderStyle::None {
                                *st = BorderStyle::Hidden;
                            }
                        }
                    }
                }
            }
        }
        if let Some(c) = cs.border_color.get_mut(i) {
            *c = color;
        }
    }
    if let Some(v) = get("border-radius") {
        match len(&v) {
            Some(Len::Pt(r)) => {
                cs.border_radius = r.max(0.0);
                cs.border_radius_pct = None;
            }
            Some(Len::Percent(p)) => {
                cs.border_radius = 0.0;
                cs.border_radius_pct = Some(p.clamp(0.0, 50.0));
            }
            _ => {}
        }
    }
    if let Some(v) = get("aspect-ratio") {
        let low = v.trim().to_ascii_lowercase();
        match low.as_str() {
            "inherit" => cs.aspect_ratio = parent.aspect_ratio,
            "auto" | "initial" => cs.aspect_ratio = None,
            _ => {
                // Support `<num>`, `<w> / <h>`, and `auto <w> / <h>` / `<w> / <h> auto`.
                let cleaned = low
                    .split_whitespace()
                    .filter(|t| *t != "auto")
                    .collect::<Vec<_>>()
                    .join(" ");
                if let Some((a, b)) = cleaned.split_once('/') {
                    if let (Ok(w), Ok(h)) = (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
                        if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 {
                            let ratio = w / h;
                            if ratio.is_finite() && ratio > 0.0 {
                                cs.aspect_ratio = Some(ratio);
                            }
                        }
                    }
                } else if let Ok(r) = cleaned.trim().parse::<f64>() {
                    if r.is_finite() && r > 0.0 {
                        cs.aspect_ratio = Some(r);
                    }
                }
            }
        }
    }
    let size_props: [(&str, &mut Len); 6] = [
        ("width", &mut cs.width),
        ("min-width", &mut cs.min_width),
        ("max-width", &mut cs.max_width),
        ("height", &mut cs.height),
        ("min-height", &mut cs.min_height),
        ("max-height", &mut cs.max_height),
    ];
    for (name, slot) in size_props {
        if let Some(v) = get(name) {
            let l = v.to_ascii_lowercase();
            if l == "none" || l == "initial" || l == "max-content" || l == "fit-content" {
                *slot = Len::Auto;
            } else if let Some(x) = len(&l) {
                *slot = x;
            }
        }
    }
    if let Some(v) = get("box-sizing") {
        cs.border_box = v.eq_ignore_ascii_case("border-box");
    }
    if let Some(v) = get("flex-direction") {
        let low = v.to_ascii_lowercase();
        cs.flex_column = low.starts_with("column");
        cs.flex_reverse = low.ends_with("-reverse");
    }
    if let Some(v) = get("flex-wrap") {
        cs.flex_wrap = v.to_ascii_lowercase().starts_with("wrap");
    }
    if let Some(v) = get("justify-content") {
        if let Some(j) = parse_justify(&v.to_ascii_lowercase()) {
            cs.justify_content = j;
        }
    }
    if let Some(v) = get("justify-items") {
        if let Some(a) = parse_align(&v.to_ascii_lowercase()) {
            cs.justify_items = a;
        }
    }
    if let Some(v) = get("justify-self") {
        let l = v.to_ascii_lowercase();
        if l == "auto" || l == "initial" {
            cs.justify_self = None;
        } else {
            cs.justify_self = parse_align(&l);
        }
    }
    if let Some(v) = get("align-items") {
        if let Some(a) = parse_align(&v.to_ascii_lowercase()) {
            cs.align_items = a;
        }
    }
    if let Some(v) = get("align-self") {
        let l = v.to_ascii_lowercase();
        if l == "auto" || l == "initial" {
            cs.align_self = None;
        } else {
            cs.align_self = parse_align(&l);
        }
    }
    if let Some(v) = get("order") {
        if let Ok(ord) = v.trim().parse::<i32>() {
            cs.order = ord;
        }
    }
    if let Some(v) = get("flex-grow") {
        if let Ok(g) = v.parse::<f64>() {
            if g.is_finite() && g >= 0.0 {
                cs.flex_grow = g;
            }
        }
    }
    if let Some(v) = get("flex-shrink") {
        if let Ok(g) = v.parse::<f64>() {
            if g.is_finite() && g >= 0.0 {
                cs.flex_shrink = g;
            }
        }
    }
    if let Some(v) = get("flex-basis") {
        let l = v.to_ascii_lowercase();
        if l == "content" {
            cs.flex_basis = Len::Auto;
        } else if let Some(x) = len(&l) {
            cs.flex_basis = x;
        }
    }
    for (name, slot) in [
        ("row-gap", &mut cs.row_gap),
        ("column-gap", &mut cs.column_gap),
    ] {
        if let Some(v) = get(name) {
            if let Some(Len::Pt(p)) = len(&v) {
                *slot = p.max(0.0);
                if name == "column-gap" {
                    cs.column_gap_specified = true;
                } else if name == "row-gap" {
                    cs.row_gap_specified = true;
                }
            }
        }
    }
    if let Some(v) = get("column-count") {
        let l = v.to_ascii_lowercase();
        if l == "auto" || l == "initial" {
            cs.column_count = None;
        } else if let Ok(n) = l.parse::<usize>() {
            if n >= 1 {
                cs.column_count = Some(n.min(12));
            }
        }
    }
    if let Some(v) = get("column-width") {
        let l = v.to_ascii_lowercase();
        if l == "auto" || l == "initial" {
            cs.column_width = None;
        } else if let Some(Len::Pt(p)) = len(&v) {
            if p > 0.0 {
                cs.column_width = Some(p);
            }
        }
    }
    if let Some(v) = get("column-fill") {
        cs.column_fill_auto = v.eq_ignore_ascii_case("auto");
    }
    if let Some(v) = get("column-rule-style") {
        if let Some(bs) = parse_border_style(&v) {
            cs.column_rule_style = bs;
        }
    }
    {
        let mut crw = 3.0 * PX;
        if let Some(v) = get("column-rule-width") {
            if let Some(w) = border_width_value(&v, em, rem) {
                crw = w;
            }
        }
        cs.column_rule_width = if cs.column_rule_style == BorderStyle::None {
            0.0
        } else {
            snap_border(crw)
        };
    }
    cs.column_rule_color = cs.color;
    if let Some(v) = get("column-rule-color") {
        if let Some(c) = parse_color(&v, cs.color) {
            match c {
                Some(col) => cs.column_rule_color = col,
                None => cs.column_rule_style = BorderStyle::Hidden,
            }
        }
    }
    if let Some(v) = get("column-span") {
        cs.column_span_all = v.eq_ignore_ascii_case("all");
    }
    if let Some(v) = get("counter-reset") {
        cs.counter_reset = parse_counter_ops(&v, 0);
    }
    if let Some(v) = get("counter-increment") {
        cs.counter_increment = parse_counter_ops(&v, 1);
    }
    if let Some(v) = get("counter-set") {
        cs.counter_set = parse_counter_ops(&v, 0);
    }
    if let Some(v) = get("content") {
        let l = v.to_ascii_lowercase();
        if l == "none" || l == "normal" {
            cs.content = None;
        } else {
            cs.content = Some(v);
        }
    }
    if let Some(v) = get("grid-template-columns") {
        if v.trim().eq_ignore_ascii_case("subgrid") {
            cs.grid_subgrid_cols = true;
            cs.grid_template_columns.clear();
        } else {
            cs.grid_subgrid_cols = false;
            cs.grid_template_columns = parse_grid_tracks(&v, em, rem);
        }
    }
    if let Some(v) = get("grid-template-rows") {
        if v.trim().eq_ignore_ascii_case("subgrid") {
            cs.grid_subgrid_rows = true;
            cs.grid_template_rows.clear();
        } else {
            cs.grid_subgrid_rows = false;
            cs.grid_template_rows = parse_grid_tracks(&v, em, rem);
        }
    }
    if let Some(v) = get("grid-auto-rows") {
        cs.grid_auto_rows = parse_grid_tracks(&v, em, rem).into_iter().next();
    }
    if let Some(v) = get("grid-template-areas") {
        cs.grid_template_areas = parse_grid_template_areas(&v);
    }
    if let Some(v) = get("grid-area") {
        let trim = v.trim();
        let low = trim.to_ascii_lowercase();
        if low == "auto" || low == "initial" {
            cs.grid_area = None;
        } else if trim.contains('/') {
            let parts: Vec<&str> = trim.split('/').map(str::trim).collect();
            let (rs, r_sp) = parts
                .first()
                .map(|p| parse_grid_line_part(p))
                .unwrap_or((None, None));
            let (cs_l, c_sp) = parts
                .get(1)
                .map(|p| parse_grid_line_part(p))
                .unwrap_or((None, None));
            let (re, re_sp) = parts
                .get(2)
                .map(|p| parse_grid_line_part(p))
                .unwrap_or((None, None));
            let (ce, ce_sp) = parts
                .get(3)
                .map(|p| parse_grid_line_part(p))
                .unwrap_or((None, None));
            cs.grid_row = GridLinePlacement {
                start: rs,
                end: re,
                span: re_sp.or(r_sp),
            };
            cs.grid_column = GridLinePlacement {
                start: cs_l,
                end: ce,
                span: ce_sp.or(c_sp),
            };
            cs.grid_column_span = cs.grid_column.span.unwrap_or(1);
        } else if trim.parse::<i32>().is_err() {
            cs.grid_area = Some(trim.to_string());
        }
    }
    if let Some(v) = get("grid-column") {
        cs.grid_column = parse_grid_line_placement(&v);
        cs.grid_column_span = parse_grid_span(&v);
    }
    if let Some(v) = get("grid-column-start") {
        let (line, sp) = parse_grid_line_part(&v);
        cs.grid_column.start = line;
        if let Some(n) = sp {
            cs.grid_column.span = Some(n);
            cs.grid_column_span = n;
        }
    }
    if let Some(v) = get("grid-column-end") {
        let (line, sp) = parse_grid_line_part(&v);
        cs.grid_column.end = line;
        if let Some(n) = sp {
            cs.grid_column.span = Some(n);
            cs.grid_column_span = n;
        }
    }
    if let Some(v) = get("grid-row") {
        cs.grid_row = parse_grid_line_placement(&v);
    }
    if let Some(v) = get("grid-row-start") {
        let (line, sp) = parse_grid_line_part(&v);
        cs.grid_row.start = line;
        if let Some(n) = sp {
            cs.grid_row.span = Some(n);
        }
    }
    if let Some(v) = get("grid-row-end") {
        let (line, sp) = parse_grid_line_part(&v);
        cs.grid_row.end = line;
        if let Some(n) = sp {
            cs.grid_row.span = Some(n);
        }
    }
    if let Some(v) = get("position") {
        cs.position = match v.to_ascii_lowercase().as_str() {
            "relative" => Position::Relative,
            "absolute" => Position::Absolute,
            "fixed" => Position::Fixed,
            "sticky" | "-webkit-sticky" => Position::Sticky,
            _ => Position::Static,
        };
    }
    if let Some(v) = get("z-index") {
        let low = v.trim().to_ascii_lowercase();
        match low.as_str() {
            "inherit" => cs.z_index = parent.z_index,
            "auto" | "initial" => cs.z_index = None,
            _ => {
                if let Ok(z) = low.parse::<i32>() {
                    cs.z_index = Some(z);
                }
            }
        }
    }
    for (name, slot) in [
        ("top", &mut cs.top),
        ("right", &mut cs.right),
        ("bottom", &mut cs.bottom),
        ("left", &mut cs.left),
    ] {
        if let Some(v) = get(name) {
            if let Some(x) = len(&v) {
                *slot = x;
            }
        }
    }
    if let Some(v) = get("object-fit") {
        if let Some(fit) = ObjectFit::parse(&v) {
            cs.object_fit = fit;
        }
    }
    if let Some(v) = get("object-position") {
        if let Some(pos) = ObjectPosition::parse(&v) {
            cs.object_position = pos;
        }
    }
    let is_page_break = |v: &str| {
        matches!(
            v.to_ascii_lowercase().as_str(),
            "always" | "page" | "left" | "right" | "recto" | "verso"
        )
    };
    let is_break_avoid = |v: &str| v.to_ascii_lowercase().starts_with("avoid");
    if let Some(v) = get("break-before") {
        let low = v.to_ascii_lowercase();
        cs.break_before = is_page_break(&low);
        cs.break_before_column = low == "column";
        cs.break_before_avoid = is_break_avoid(&low);
    }
    if let Some(v) = get("break-after") {
        let low = v.to_ascii_lowercase();
        cs.break_after = is_page_break(&low);
        cs.break_after_column = low == "column";
        cs.break_after_avoid = is_break_avoid(&low);
    }
    if let Some(v) = get("break-inside") {
        let low = v.to_ascii_lowercase();
        cs.break_inside_avoid = matches!(low.as_str(), "avoid" | "avoid-page");
        cs.break_inside_avoid_column = matches!(low.as_str(), "avoid" | "avoid-column");
    }
    if let Some(v) = get("orphans") {
        let low = v.to_ascii_lowercase();
        if low == "inherit" {
            cs.orphans = parent.orphans;
        } else if low == "initial" {
            cs.orphans = 2;
        } else if let Ok(n) = low.parse::<usize>() {
            if n >= 1 {
                cs.orphans = n.min(64);
            }
        }
    }
    if let Some(v) = get("widows") {
        let low = v.to_ascii_lowercase();
        if low == "inherit" {
            cs.widows = parent.widows;
        } else if low == "initial" {
            cs.widows = 2;
        } else if let Ok(n) = low.parse::<usize>() {
            if n >= 1 {
                cs.widows = n.min(64);
            }
        }
    }
    if let Some(v) = get("writing-mode") {
        let low = v.to_ascii_lowercase();
        match low.as_str() {
            "inherit" => cs.writing_mode = parent.writing_mode,
            "initial" | "horizontal-tb" => cs.writing_mode = WritingMode::HorizontalTb,
            "vertical-rl" | "sideways-rl" => cs.writing_mode = WritingMode::VerticalRl,
            "vertical-lr" | "sideways-lr" => cs.writing_mode = WritingMode::VerticalLr,
            _ => {}
        }
    }
    if let Some(v) = get("page") {
        let low = v.to_ascii_lowercase();
        match low.as_str() {
            // CSS Paged Media Level 3 §6.1: `page: auto` resolves to the nearest ancestor's
            // non-auto named page (used-value inheritance), matching Chromium/Blink.
            "inherit" | "auto" | "initial" => cs.page_name = parent.page_name.clone(),
            _ => {
                let trimmed = v.trim();
                if !trimmed.is_empty() && !trimmed.contains(char::is_whitespace) {
                    cs.page_name = Some(trimmed.to_string());
                }
            }
        }
    }
    if let Some(v) = get("string-set") {
        let low = v.to_ascii_lowercase();
        if low == "none" || low == "initial" {
            cs.string_set.clear();
        } else {
            for part in split_commas(&v) {
                let p = part.trim();
                if let Some((name, val)) = p.split_once(char::is_whitespace) {
                    let n = name.trim();
                    let val = val.trim();
                    if !n.is_empty() && !val.is_empty() {
                        cs.string_set.push((n.to_string(), val.to_string()));
                    }
                }
            }
        }
    }
    if let Some(v) = get("float") {
        cs.float = match v.to_ascii_lowercase().as_str() {
            "left" | "inline-start" => Float::Left,
            "right" | "inline-end" => Float::Right,
            _ => Float::None,
        };
        if cs.float != Float::None
            && !matches!(cs.position, Position::Absolute | Position::Fixed)
            && matches!(cs.display, Display::Inline | Display::InlineBlock)
        {
            cs.display = Display::Block;
        }
    }
    if let Some(v) = get("clear") {
        cs.clear = match v.to_ascii_lowercase().as_str() {
            "left" | "inline-start" => Clear::Left,
            "right" | "inline-end" => Clear::Right,
            "both" => Clear::Both,
            _ => Clear::None,
        };
    }
    if let Some(v) = get("vertical-align") {
        cs.vertical_align = match v.to_ascii_lowercase().as_str() {
            "inherit" => parent.vertical_align,
            "top" | "text-top" => VAlign::Top,
            "middle" => VAlign::Middle,
            "bottom" | "text-bottom" => VAlign::Bottom,
            "sub" => VAlign::Sub,
            "super" => VAlign::Super,
            _ => VAlign::Baseline,
        };
    }
    if let Some(v) = get("overflow-y").or_else(|| get("overflow-x")) {
        cs.overflow_hidden = matches!(
            v.to_ascii_lowercase().as_str(),
            "hidden" | "auto" | "scroll" | "clip"
        );
    }
    if let Some(v) = get("background-image") {
        let low = v.to_ascii_lowercase();
        if low == "none" || low == "initial" {
            cs.background_gradient = None;
            cs.background_image_url = None;
        } else if low == "inherit" {
            cs.background_gradient = parent.background_gradient.clone();
            cs.background_image_url = parent.background_image_url.clone();
        } else if let Some(grad) = parse_css_gradient(&v, cs.color, em, rem) {
            cs.background_gradient = Some(grad);
            cs.background_image_url = None;
        } else if let Some(url) = css::extract_first_url(&v) {
            cs.background_image_url = Some(url);
            cs.background_gradient = None;
        }
    }
    if let Some(v) = get("background-size") {
        let low = v.to_ascii_lowercase();
        match low.as_str() {
            "cover" => cs.background_size = BackgroundSize::Cover,
            "contain" => cs.background_size = BackgroundSize::Contain,
            "auto" | "initial" => cs.background_size = BackgroundSize::Auto,
            "inherit" => cs.background_size = parent.background_size,
            _ => {
                let parts = split_components(&low);
                if let Some(first) = parts.first().and_then(|p| len(p)) {
                    let second = parts.get(1).and_then(|p| len(p)).unwrap_or(Len::Auto);
                    cs.background_size = BackgroundSize::Explicit(first, second);
                }
            }
        }
    }
    if let Some(v) = get("background-position") {
        let low = v.to_ascii_lowercase();
        if low == "inherit" {
            cs.background_position = parent.background_position;
        } else if let Some(pos) = parse_background_position(&low, em, rem) {
            cs.background_position = pos;
        }
    }
    if let Some(v) = get("background-repeat") {
        let low = v.to_ascii_lowercase();
        if low == "inherit" {
            cs.background_repeat = parent.background_repeat;
        } else {
            cs.background_repeat = parse_background_repeat(&low);
        }
    }
    if let Some(v) = get("outline-style") {
        if let Some(st) = parse_border_style(&v.to_ascii_lowercase()) {
            cs.outline_style = st;
        }
    }
    if !matches!(cs.outline_style, BorderStyle::None | BorderStyle::Hidden) {
        let ow = get("outline-width")
            .and_then(|v| border_width_value(&v, em, rem))
            .unwrap_or(3.0 * PX);
        cs.outline_width = if ow <= 0.0 { 0.0 } else { snap_border(ow) };
    }
    if let Some(v) = get("outline-color") {
        let low = v.to_ascii_lowercase();
        if low == "invert" || low == "currentcolor" {
            cs.outline_color = None;
        } else if let Some(c) = parse_color(&v, cs.color) {
            match c {
                Some(col) => cs.outline_color = Some(col),
                None => cs.outline_style = BorderStyle::Hidden,
            }
        }
    }
    if let Some(v) = get("outline-offset") {
        if let Some(Len::Pt(off)) = len(&v) {
            cs.outline_offset = off;
        }
    }
    if let Some(v) = get("accent-color") {
        let low = v.to_ascii_lowercase();
        if low == "auto" || low == "initial" {
            cs.accent_color = None;
        } else if low == "inherit" {
            cs.accent_color = parent.accent_color;
        } else if let Some(Some(col)) = parse_color(&v, cs.color) {
            cs.accent_color = Some(col);
        }
    }
    if let Some(v) = get("box-shadow") {
        let low = v.to_ascii_lowercase();
        if low == "none" || low == "initial" {
            cs.box_shadows.clear();
        } else if low == "inherit" {
            cs.box_shadows = parent.box_shadows.clone();
        } else {
            cs.box_shadows = parse_box_shadows(&v, em, rem, cs.color);
        }
    }
    if let Some(v) = get("text-shadow") {
        let low = v.to_ascii_lowercase();
        if low == "none" || low == "initial" {
            cs.text_shadows.clear();
        } else if low == "inherit" {
            cs.text_shadows = parent.text_shadows.clone();
        } else {
            cs.text_shadows = parse_text_shadows(&v, em, rem, cs.color);
        }
    }
    if let Some(v) = get("box-decoration-break").or_else(|| get("-webkit-box-decoration-break")) {
        cs.box_decoration_break = match v.trim().to_ascii_lowercase().as_str() {
            "clone" => BoxDecorationBreak::Clone,
            "inherit" => parent.box_decoration_break,
            _ => BoxDecorationBreak::Slice,
        };
    }
    if let Some(v) = get("border-image").or_else(|| get("border-image-source")) {
        let low = v.trim().to_ascii_lowercase();
        if low == "none" || low == "initial" {
            cs.border_image_gradient = None;
        } else if low == "inherit" {
            cs.border_image_gradient = parent.border_image_gradient.clone();
        } else {
            let grad_str = split_components(&v)
                .into_iter()
                .find(|c| {
                    let cl = c.to_ascii_lowercase();
                    cl.starts_with("linear-gradient(")
                        || cl.starts_with("radial-gradient(")
                        || cl.starts_with("conic-gradient(")
                        || cl.starts_with("repeating-conic-gradient(")
                })
                .unwrap_or(v);
            if let Some(grad) = parse_css_gradient(&grad_str, cs.color, em, rem) {
                cs.border_image_gradient = Some(grad);
            }
        }
    }
    if let Some(v) = get("transform") {
        let low = v.to_ascii_lowercase();
        if low == "none" || low == "initial" {
            cs.transform.clear();
        } else if low == "inherit" {
            cs.transform = parent.transform.clone();
        } else {
            cs.transform = parse_transform(&v, em, rem);
        }
    }
    if let Some(v) = get("transform-origin") {
        if v.eq_ignore_ascii_case("inherit") {
            cs.transform_origin = parent.transform_origin;
        } else if let Some(o) = parse_transform_origin(&v, em, rem) {
            cs.transform_origin = o;
        }
    }
    if let Some(v) = get("opacity") {
        let low = v.to_ascii_lowercase();
        if low == "inherit" {
            cs.opacity = parent.opacity;
        } else if low == "initial" {
            cs.opacity = 1.0;
        } else if let Some(pct) = low.strip_suffix('%') {
            if let Ok(p) = pct.trim().parse::<f64>() {
                if p.is_finite() {
                    cs.opacity = (p / 100.0).clamp(0.0, 1.0);
                }
            }
        } else if let Ok(op) = low.parse::<f64>() {
            if op.is_finite() {
                cs.opacity = op.clamp(0.0, 1.0);
            }
        }
    }
    if let Some(v) = get("clip-path").or_else(|| get("-webkit-clip-path")) {
        let low = v.to_ascii_lowercase();
        if low == "none" || low == "initial" {
            cs.clip_path = None;
        } else if low == "inherit" {
            cs.clip_path = parent.clip_path.clone();
        } else {
            cs.clip_path = parse_clip_path(&v, em, rem);
        }
    }
    if let Some(v) = get("filter") {
        let low = v.to_ascii_lowercase();
        if low == "none" || low == "initial" {
            cs.own_grayscale = 0.0;
        } else if low == "inherit" {
            cs.own_grayscale = parent.own_grayscale;
        } else {
            let (gray, f_op) = parse_css_filter(&v);
            cs.own_grayscale = gray;
            if f_op < 1.0 - 1e-4 {
                cs.opacity = (cs.opacity * f_op).clamp(0.0, 1.0);
            }
        }
        cs.filter_grayscale =
            (1.0 - (1.0 - parent.filter_grayscale) * (1.0 - cs.own_grayscale)).clamp(0.0, 1.0);
    }
    if let Some(v) = get("table-layout") {
        let low = v.to_ascii_lowercase();
        if low == "inherit" {
            cs.table_layout_fixed = parent.table_layout_fixed;
        } else {
            cs.table_layout_fixed = low == "fixed";
        }
    }
    cs
}

fn parse_clip_axis(tok: &str, is_x: bool, em: f64, rem: f64) -> Option<Len> {
    match tok.trim().to_ascii_lowercase().as_str() {
        "left" if is_x => Some(Len::Percent(0.0)),
        "right" if is_x => Some(Len::Percent(100.0)),
        "top" if !is_x => Some(Len::Percent(0.0)),
        "bottom" if !is_x => Some(Len::Percent(100.0)),
        "center" => Some(Len::Percent(50.0)),
        _ => parse_length(tok, em, rem),
    }
}

fn parse_clip_path(raw: &str, em: f64, rem: f64) -> Option<ClipPath> {
    let s = raw.trim();
    let open = s.find('(')?;
    let close = s.rfind(')')?;
    if close <= open {
        return None;
    }
    let fn_name = s.get(..open)?.trim().to_ascii_lowercase();
    let inner = s.get(open + 1..close)?.trim();
    match fn_name.as_str() {
        "inset" => {
            // `inset(t [r [b [l]]] [round radius])`
            let toks = split_components(inner);
            if toks.is_empty() {
                return None;
            }
            let round_pos = toks.iter().position(|t| t.eq_ignore_ascii_case("round"));
            let side_toks = match round_pos {
                Some(idx) => toks.get(..idx).unwrap_or(&[]),
                None => toks.as_slice(),
            };
            let mut lens = Vec::with_capacity(4);
            for t in side_toks {
                lens.push(parse_length(t, em, rem)?);
            }
            let sides = match lens.as_slice() {
                [a] => [*a, *a, *a, *a],
                [a, b] => [*a, *b, *a, *b],
                [a, b, c] => [*a, *b, *c, *b],
                [a, b, c, d] => [*a, *b, *c, *d],
                _ => return None,
            };
            let radius = round_pos
                .and_then(|idx| toks.get(idx + 1))
                .and_then(|t| parse_length(t, em, rem))
                .and_then(|l| l.resolve(0.0))
                .map_or(0.0, |v| v.max(0.0));
            Some(ClipPath::Inset { sides, radius })
        }
        "circle" => {
            let toks = split_components(inner);
            let at_pos = toks.iter().position(|t| t.eq_ignore_ascii_case("at"));
            let rad_toks = match at_pos {
                Some(idx) => toks.get(..idx).unwrap_or(&[]),
                None => toks.as_slice(),
            };
            let radius = match rad_toks.first().map(|s| s.trim().to_ascii_lowercase()) {
                None => ClipCircleRadius::ClosestSide,
                Some(ref k) if k == "closest-side" => ClipCircleRadius::ClosestSide,
                Some(ref k) if k == "farthest-side" => ClipCircleRadius::FarthestSide,
                Some(_) => {
                    let r_tok = rad_toks.first()?;
                    ClipCircleRadius::Len(parse_length(r_tok, em, rem)?)
                }
            };
            let (cx, cy) = match at_pos {
                None => (Len::Percent(50.0), Len::Percent(50.0)),
                Some(idx) => {
                    let pos_toks = toks.get(idx + 1..).unwrap_or(&[]);
                    match pos_toks {
                        [a] => {
                            let low = a.to_ascii_lowercase();
                            if low == "top" || low == "bottom" {
                                (Len::Percent(50.0), parse_clip_axis(a, false, em, rem)?)
                            } else {
                                (parse_clip_axis(a, true, em, rem)?, Len::Percent(50.0))
                            }
                        }
                        [a, b, ..] => (
                            parse_clip_axis(a, true, em, rem)?,
                            parse_clip_axis(b, false, em, rem)?,
                        ),
                        [] => return None,
                    }
                }
            };
            Some(ClipPath::Circle { radius, cx, cy })
        }
        "polygon" => {
            let mut even_odd = false;
            let mut points = Vec::new();
            for (idx, seg) in inner.split(',').enumerate() {
                let st = seg.trim();
                if st.is_empty() {
                    continue;
                }
                if idx == 0 {
                    if st.eq_ignore_ascii_case("evenodd") {
                        even_odd = true;
                        continue;
                    }
                    if st.eq_ignore_ascii_case("nonzero") {
                        continue;
                    }
                }
                let coords = split_components(st);
                if coords.len() < 2 {
                    return None;
                }
                let px = parse_length(coords.first()?, em, rem)?;
                let py = parse_length(coords.get(1)?, em, rem)?;
                points.push((px, py));
                if points.len() >= 256 {
                    break;
                }
            }
            if points.len() < 3 {
                return None;
            }
            Some(ClipPath::Polygon { even_odd, points })
        }
        _ => None,
    }
}

/// Parse CSS `filter: grayscale(...) opacity(...)` returning `(grayscale_0_to_1, opacity_0_to_1)`.
fn parse_css_filter(raw: &str) -> (f64, f64) {
    let mut grayscale = 0.0f64;
    let mut opacity = 1.0f64;
    let mut rest = raw.trim();
    let parse_unit_factor = |arg: &str, default_empty: f64| -> Option<f64> {
        let a = arg.trim();
        if a.is_empty() {
            return Some(default_empty);
        }
        if let Some(pct) = a.strip_suffix('%') {
            let v = pct.trim().parse::<f64>().ok()?;
            if v.is_finite() {
                return Some((v / 100.0).clamp(0.0, 1.0));
            }
            return None;
        }
        let v = a.parse::<f64>().ok()?;
        if v.is_finite() {
            Some(v.clamp(0.0, 1.0))
        } else {
            None
        }
    };
    while !rest.is_empty() {
        rest = rest.trim_start();
        let Some(open) = rest.find('(') else {
            break;
        };
        let fn_name = rest.get(..open).unwrap_or("").trim().to_ascii_lowercase();
        let after_open = rest.get(open + 1..).unwrap_or("");
        let Some(close) = after_open.find(')') else {
            break;
        };
        let arg = after_open.get(..close).unwrap_or("");
        match fn_name.as_str() {
            "grayscale" => {
                if let Some(g) = parse_unit_factor(arg, 1.0) {
                    grayscale = (1.0 - (1.0 - grayscale) * (1.0 - g)).clamp(0.0, 1.0);
                }
            }
            "opacity" => {
                if let Some(o) = parse_unit_factor(arg, 1.0) {
                    opacity = (opacity * o).clamp(0.0, 1.0);
                }
            }
            _ => {}
        }
        rest = after_open.get(close + 1..).unwrap_or("");
    }
    (grayscale, opacity)
}

fn parse_background_position(v: &str, em: f64, rem: f64) -> Option<(Len, Len)> {
    let parts = split_components(v);
    if parts.is_empty() {
        return None;
    }
    let parse_axis = |tok: &str, is_x: bool| -> Option<Len> {
        match tok.trim().to_ascii_lowercase().as_str() {
            "left" if is_x => Some(Len::Percent(0.0)),
            "right" if is_x => Some(Len::Percent(100.0)),
            "top" if !is_x => Some(Len::Percent(0.0)),
            "bottom" if !is_x => Some(Len::Percent(100.0)),
            "center" => Some(Len::Percent(50.0)),
            other => parse_length(other, em, rem),
        }
    };
    let first = parts.first()?;
    if parts.len() == 1 {
        return match first.to_ascii_lowercase().as_str() {
            "top" => Some((Len::Percent(50.0), Len::Percent(0.0))),
            "bottom" => Some((Len::Percent(50.0), Len::Percent(100.0))),
            _ => parse_axis(first, true).map(|x| (x, Len::Percent(50.0))),
        };
    }
    let second = parts.get(1)?;
    let x = parse_axis(first, true).unwrap_or(Len::Percent(0.0));
    let y = parse_axis(second, false).unwrap_or(Len::Percent(0.0));
    Some((x, y))
}

fn parse_counter_ops(v: &str, default_val: i32) -> Vec<(String, i32)> {
    let trimmed = v.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Vec::new();
    }
    let tokens = split_components(trimmed);
    let mut out = Vec::new();
    let mut i = 0usize;
    while let Some(tok) = tokens.get(i) {
        let name = tok.trim();
        if name.is_empty() || name.parse::<i32>().is_ok() {
            i += 1;
            continue;
        }
        let val = match tokens.get(i + 1).and_then(|t| t.trim().parse::<i32>().ok()) {
            Some(n) => {
                i += 2;
                n
            }
            None => {
                i += 1;
                default_val
            }
        };
        out.push((name.to_string(), val));
    }
    out
}

fn format_counter_alpha_i64(n: i64, upper: bool) -> Option<String> {
    if n <= 0 {
        return None;
    }
    let mut v = n as u64;
    let mut chars = Vec::new();
    while v > 0 {
        v -= 1;
        let rem = (v % 26) as u8;
        let base = if upper { b'A' } else { b'a' };
        chars.push(char::from(base + rem));
        v /= 26;
    }
    Some(chars.into_iter().rev().collect())
}

fn format_counter_roman_i64(n: i64, upper: bool) -> Option<String> {
    if n <= 0 || n >= 4000 {
        return None;
    }
    const TABLE: &[(i64, &str)] = &[
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut rem = n;
    let mut out = String::new();
    for &(val, sym) in TABLE {
        while rem >= val {
            out.push_str(sym);
            rem -= val;
        }
    }
    Some(if upper { out.to_uppercase() } else { out })
}

fn format_builtin_counter(val: i64, name: &str) -> (String, &'static str) {
    match name {
        "none" => (String::new(), ""),
        "disc" => ("\u{2022}".to_string(), " "),
        "circle" => ("\u{25E6}".to_string(), " "),
        "square" => ("\u{25AA}".to_string(), " "),
        "decimal-leading-zero" => {
            let rep = if (0..=9).contains(&val) {
                format!("0{val}")
            } else if (-9..=-1).contains(&val) {
                format!("-0{}", val.unsigned_abs())
            } else {
                val.to_string()
            };
            (rep, ". ")
        }
        "lower-alpha" | "lower-latin" => (
            format_counter_alpha_i64(val, false).unwrap_or_else(|| val.to_string()),
            ". ",
        ),
        "upper-alpha" | "upper-latin" => (
            format_counter_alpha_i64(val, true).unwrap_or_else(|| val.to_string()),
            ". ",
        ),
        "lower-roman" => (
            format_counter_roman_i64(val, false).unwrap_or_else(|| val.to_string()),
            ". ",
        ),
        "upper-roman" => (
            format_counter_roman_i64(val, true).unwrap_or_else(|| val.to_string()),
            ". ",
        ),
        _ => (val.to_string(), ". "),
    }
}

fn apply_counter_pad(rep: String, pad: Option<&(usize, String)>, is_neg: bool) -> String {
    let Some((min_len, pad_sym)) = pad else {
        return rep;
    };
    if *min_len == 0 || pad_sym.is_empty() {
        return rep;
    }
    let sym_len = pad_sym.chars().count().max(1);
    let rep_chars = rep.chars().count();
    let target = if is_neg {
        min_len.saturating_sub(1)
    } else {
        *min_len
    };
    if rep_chars >= target {
        return rep;
    }
    let needed = (target - rep_chars).div_ceil(sym_len).min(32);
    let mut out = String::with_capacity(rep.len() + needed * pad_sym.len());
    for _ in 0..needed {
        out.push_str(pad_sym);
    }
    out.push_str(&rep);
    out
}

fn format_custom_counter_inner(
    val: i64,
    style_name: &str,
    counter_styles: &BTreeMap<String, CounterStyleRule>,
    include_affixes: bool,
    depth: usize,
) -> String {
    let low = style_name.trim().to_ascii_lowercase();
    if depth > 16 {
        let (rep, suf) = format_builtin_counter(val, "decimal");
        return if include_affixes {
            format!("{rep}{suf}")
        } else {
            rep
        };
    }
    let Some(rule) = counter_styles.get(&low) else {
        let (rep, suf) = format_builtin_counter(val, &low);
        return if include_affixes {
            format!("{rep}{suf}")
        } else {
            rep
        };
    };

    // Range check (explicit `range:` descriptor)
    if let Some((lo, hi)) = rule.range {
        let in_lo = lo.is_none_or(|m| val >= m);
        let in_hi = hi.is_none_or(|m| val <= m);
        if !in_lo || !in_hi {
            let fb = rule.fallback.as_deref().unwrap_or("decimal");
            let rep = format_custom_counter_inner(val, fb, counter_styles, false, depth + 1);
            if !include_affixes {
                return rep;
            }
            let pre = rule.prefix.as_deref().unwrap_or("");
            let suf = rule.suffix.as_deref().unwrap_or(". ");
            return format!("{pre}{rep}{suf}");
        }
    }

    // Handle `system: extends <base>`
    if let CounterSystem::Extends(ref base_name) = rule.system {
        let mut cur_prefix = rule.prefix.clone();
        let mut cur_suffix = rule.suffix.clone();
        let mut cur_pad = rule.pad.clone();
        // Inherit prefix/suffix/pad from ancestor custom rules when not overridden.
        let mut ancestor = base_name.as_str();
        for _ in 0..16 {
            if let Some(arule) = counter_styles.get(ancestor) {
                if cur_prefix.is_none() {
                    cur_prefix = arule.prefix.clone();
                }
                if cur_suffix.is_none() {
                    cur_suffix = arule.suffix.clone();
                }
                if cur_pad.is_none() {
                    cur_pad = arule.pad.clone();
                }
                if let CounterSystem::Extends(ref next_b) = arule.system {
                    ancestor = next_b.as_str();
                    continue;
                }
            }
            break;
        }
        let base_rep =
            format_custom_counter_inner(val, base_name, counter_styles, false, depth + 1);
        let is_neg = val < 0;
        let rep = if rule.pad.is_some() {
            if let Some(stripped) = base_rep.strip_prefix('-') {
                let padded = apply_counter_pad(stripped.to_string(), cur_pad.as_ref(), true);
                if let Some((ref np, ref ns)) = rule.negative {
                    format!("{np}{padded}{ns}")
                } else {
                    format!("-{padded}")
                }
            } else {
                apply_counter_pad(base_rep, cur_pad.as_ref(), is_neg)
            }
        } else {
            base_rep
        };
        if !include_affixes {
            return rep;
        }
        let default_suf = match ancestor {
            "disc" | "circle" | "square" => " ",
            "none" => "",
            _ => ". ",
        };
        let pre = cur_prefix.as_deref().unwrap_or("");
        let suf = cur_suffix.as_deref().unwrap_or(default_suf);
        return format!("{pre}{rep}{suf}");
    }

    let neg_pair = rule
        .negative
        .as_ref()
        .map_or(("-", ""), |(p, s)| (p.as_str(), s.as_str()));
    let fallback_name = rule.fallback.as_deref().unwrap_or("decimal");
    let use_neg = matches!(
        rule.system,
        CounterSystem::Numeric
            | CounterSystem::Alphabetic
            | CounterSystem::Symbolic
            | CounterSystem::Additive
    );
    let abs_val = val.unsigned_abs();
    let is_neg = val < 0 && use_neg;

    let raw_rep: Option<String> = match &rule.system {
        CounterSystem::Cyclic => {
            if rule.symbols.is_empty() {
                None
            } else {
                let n = rule.symbols.len() as i64;
                let idx = (val - 1).rem_euclid(n) as usize;
                rule.symbols.get(idx).cloned()
            }
        }
        CounterSystem::Fixed(first) => {
            let offset = val.checked_sub(*first);
            match offset {
                Some(off) if off >= 0 && (off as usize) < rule.symbols.len() => {
                    rule.symbols.get(off as usize).cloned()
                }
                _ => None,
            }
        }
        CounterSystem::Symbolic => {
            if rule.symbols.is_empty() || val < 1 {
                None
            } else {
                let n = rule.symbols.len() as u64;
                let v = (val as u64) - 1;
                let idx = (v % n) as usize;
                let reps = ((v / n) + 1).min(32) as usize;
                rule.symbols.get(idx).map(|sym| sym.repeat(reps))
            }
        }
        CounterSystem::Alphabetic => {
            if rule.symbols.len() < 2 || val < 1 {
                None
            } else {
                let base = rule.symbols.len() as u64;
                let mut v = val as u64;
                let mut parts: Vec<&str> = Vec::new();
                while v > 0 && parts.len() < 32 {
                    v -= 1;
                    let idx = (v % base) as usize;
                    if let Some(s) = rule.symbols.get(idx) {
                        parts.push(s.as_str());
                    }
                    v /= base;
                }
                parts.reverse();
                Some(parts.concat())
            }
        }
        CounterSystem::Numeric => {
            if rule.symbols.len() < 2 {
                None
            } else if abs_val == 0 {
                rule.symbols.first().cloned()
            } else {
                let base = rule.symbols.len() as u64;
                let mut v = abs_val;
                let mut parts: Vec<&str> = Vec::new();
                while v > 0 && parts.len() < 64 {
                    let idx = (v % base) as usize;
                    if let Some(s) = rule.symbols.get(idx) {
                        parts.push(s.as_str());
                    }
                    v /= base;
                }
                parts.reverse();
                Some(parts.concat())
            }
        }
        CounterSystem::Additive => {
            if rule.additive_symbols.is_empty() || val < 0 {
                None
            } else if val == 0 {
                rule.additive_symbols
                    .iter()
                    .find(|(w, _)| *w == 0)
                    .map(|(_, s)| s.clone())
            } else {
                let mut rem = val;
                let mut out = String::new();
                let mut steps = 0usize;
                for (w, sym) in &rule.additive_symbols {
                    if *w <= 0 {
                        continue;
                    }
                    while rem >= *w && steps < 64 {
                        out.push_str(sym);
                        rem -= *w;
                        steps += 1;
                    }
                }
                if rem == 0 {
                    Some(out)
                } else {
                    None
                }
            }
        }
        CounterSystem::Extends(_) => None,
    };

    let Some(rep_unsigned) = raw_rep else {
        let rep = format_custom_counter_inner(val, fallback_name, counter_styles, false, depth + 1);
        if !include_affixes {
            return rep;
        }
        let pre = rule.prefix.as_deref().unwrap_or("");
        let suf = rule.suffix.as_deref().unwrap_or(". ");
        return format!("{pre}{rep}{suf}");
    };

    let padded = apply_counter_pad(rep_unsigned, rule.pad.as_ref(), is_neg);
    let rep = if is_neg {
        format!("{}{padded}{}", neg_pair.0, neg_pair.1)
    } else {
        padded
    };

    if !include_affixes {
        return rep;
    }
    let pre = rule.prefix.as_deref().unwrap_or("");
    let suf = rule.suffix.as_deref().unwrap_or(". ");
    format!("{pre}{rep}{suf}")
}

/// Format an integer counter value using either a built-in CSS counter style or an author-defined
/// `@counter-style` rule. When `include_affixes` is `true` (for `list-style-type` markers),
/// `prefix` and `suffix` are included; when `false` (for `counter()` / `counters()`), only the
/// padded representation is returned per W3C CSS Counter Styles Level 3 §4.
pub fn format_counter_style_value(
    val: i64,
    style_name: &str,
    counter_styles: &BTreeMap<String, CounterStyleRule>,
    include_affixes: bool,
) -> String {
    format_custom_counter_inner(val, style_name, counter_styles, include_affixes, 0)
}

fn format_counter_value(
    val: i32,
    style: Option<&str>,
    counter_styles: &BTreeMap<String, CounterStyleRule>,
) -> String {
    let sname = style.unwrap_or("decimal");
    format_counter_style_value(i64::from(val), sname, counter_styles, false)
}

fn unescape_css_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.peek().copied() {
            None => break,
            Some(h) if h.is_ascii_hexdigit() => {
                let mut hex = String::new();
                for _ in 0..6 {
                    if let Some(&d) = chars.peek() {
                        if d.is_ascii_hexdigit() {
                            hex.push(d);
                            chars.next();
                            continue;
                        }
                    }
                    break;
                }
                if chars.peek().is_some_and(|w| w.is_whitespace()) {
                    chars.next();
                }
                if let Ok(cp) = u32::from_str_radix(&hex, 16) {
                    if let Some(ch) = char::from_u32(cp) {
                        out.push(ch);
                    }
                }
            }
            Some(esc) => {
                chars.next();
                out.push(esc);
            }
        }
    }
    out
}

fn counter_lookup(scopes: &[Vec<(String, i32)>], name: &str) -> i32 {
    for frame in scopes.iter().rev() {
        for (k, v) in frame.iter().rev() {
            if k == name {
                return *v;
            }
        }
    }
    0
}

fn counters_lookup_all(scopes: &[Vec<(String, i32)>], name: &str) -> Vec<i32> {
    let mut vals = Vec::new();
    for frame in scopes {
        for (k, v) in frame {
            if k == name {
                vals.push(*v);
            }
        }
    }
    if vals.is_empty() {
        vals.push(0);
    }
    vals
}

fn apply_counter_ops(
    scopes: &mut [Vec<(String, i32)>],
    resets: &[(String, i32)],
    sets: &[(String, i32)],
    increments: &[(String, i32)],
) {
    for (name, init) in resets {
        if let Some(top) = scopes.last_mut() {
            if let Some(existing) = top.iter_mut().rev().find(|(k, _)| k == name) {
                existing.1 = *init;
            } else {
                top.push((name.clone(), *init));
            }
        }
    }
    for (name, val) in sets {
        let mut found = false;
        for frame in scopes.iter_mut().rev() {
            if let Some(existing) = frame.iter_mut().rev().find(|(k, _)| k == name) {
                existing.1 = *val;
                found = true;
                break;
            }
        }
        if !found {
            if let Some(top) = scopes.last_mut() {
                top.push((name.clone(), *val));
            }
        }
    }
    for (name, delta) in increments {
        let mut found = false;
        for frame in scopes.iter_mut().rev() {
            if let Some(existing) = frame.iter_mut().rev().find(|(k, _)| k == name) {
                existing.1 = existing.1.saturating_add(*delta);
                found = true;
                break;
            }
        }
        if !found {
            if let Some(top) = scopes.last_mut() {
                top.push((name.clone(), *delta));
            }
        }
    }
}

fn eval_content_expr(
    expr: &str,
    scopes: &[Vec<(String, i32)>],
    doc: &Document,
    node: NodeId,
    counter_styles: &BTreeMap<String, CounterStyleRule>,
) -> String {
    let mut out = String::new();
    for tok in split_components(expr) {
        let t = tok.trim();
        if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
            || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
        {
            out.push_str(&unescape_css_string(t.get(1..t.len() - 1).unwrap_or("")));
            continue;
        }
        let low = t.to_ascii_lowercase();
        if low.starts_with("counters(") && t.ends_with(')') {
            let inner = t.get(9..t.len().saturating_sub(1)).unwrap_or("");
            let args = split_commas(inner);
            let name = args.first().map(|s| s.trim()).unwrap_or("");
            let sep_raw = args.get(1).map(|s| s.trim()).unwrap_or("");
            let sep = if (sep_raw.starts_with('"') && sep_raw.ends_with('"') && sep_raw.len() >= 2)
                || (sep_raw.starts_with('\'') && sep_raw.ends_with('\'') && sep_raw.len() >= 2)
            {
                unescape_css_string(sep_raw.get(1..sep_raw.len() - 1).unwrap_or(""))
            } else {
                sep_raw.to_string()
            };
            let style = args.get(2).map(|s| s.trim());
            let vals = counters_lookup_all(scopes, name);
            for (idx, v) in vals.iter().enumerate() {
                if idx > 0 {
                    out.push_str(&sep);
                }
                out.push_str(&format_counter_value(*v, style, counter_styles));
            }
        } else if low.starts_with("counter(") && t.ends_with(')') {
            let inner = t.get(8..t.len().saturating_sub(1)).unwrap_or("");
            let args = split_commas(inner);
            let name = args.first().map(|s| s.trim()).unwrap_or("");
            let style = args.get(1).map(|s| s.trim());
            let v = counter_lookup(scopes, name);
            out.push_str(&format_counter_value(v, style, counter_styles));
        } else if low.starts_with("attr(") && t.ends_with(')') {
            let attr_name = t
                .get(5..t.len().saturating_sub(1))
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if let Some(val) = doc.attr(node, &attr_name) {
                out.push_str(val);
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn compute_pseudo_style_for(
    doc: &Document,
    author: &Stylesheet,
    idx: &RuleIndex,
    tag: &str,
    id: NodeId,
    pseudo: PseudoElement,
    parent_style: &ComputedStyle,
    root_font: f64,
    custom_families: &BTreeMap<String, u16>,
    match_cache: &mut css::MatchCache,
) -> Option<ComputedStyle> {
    if idx.is_empty {
        return None;
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut order = 0usize;
    idx.for_each_candidate(tag, |ri| {
        let Some(rule) = author.rules.get(ri) else {
            return;
        };
        let best = rule
            .selectors
            .iter()
            .filter(|s| {
                s.pseudo_element == Some(pseudo)
                    && css::selector_matches_cached(doc, id, s, match_cache)
            })
            .map(|s| s.specificity.clone())
            .max();
        if let Some(spec) = best {
            for d in &rule.declarations {
                entries.push(Entry {
                    important: d.important,
                    origin: 1,
                    spec: spec.clone(),
                    order,
                    decl: d,
                });
                order += 1;
            }
        }
    });
    if entries.is_empty() {
        return None;
    }
    entries.sort_by(|a, b| {
        (a.important, a.origin, &a.spec, a.order).cmp(&(b.important, b.origin, &b.spec, b.order))
    });
    let vars = resolve_element_vars(&parent_style.vars, &entries);
    let mut pseudo_dir = parent_style.direction;
    for e in &entries {
        if e.decl.name == "direction" {
            let raw_val = if contains_var_fn(&e.decl.value) {
                substitute_vars(&e.decl.value, &vars, 0).unwrap_or_else(|| "unset".into())
            } else {
                e.decl.value.clone()
            };
            match raw_val.trim().to_ascii_lowercase().as_str() {
                "rtl" => pseudo_dir = Direction::Rtl,
                "ltr" | "initial" => pseudo_dir = Direction::Ltr,
                "inherit" | "unset" => pseudo_dir = parent_style.direction,
                _ => {}
            }
        }
    }
    let mut specified: BTreeMap<String, String> = BTreeMap::new();
    for e in &entries {
        if e.decl.name.starts_with("--") {
            continue;
        }
        if !contains_var_fn(&e.decl.value) {
            for (k, val) in expand_for_dir(&e.decl.name, &e.decl.value, pseudo_dir) {
                specified.insert(k, val);
            }
            continue;
        }
        match substitute_vars(&e.decl.value, &vars, 0) {
            Some(v) => {
                for (k, val) in expand_for_dir(&e.decl.name, &v, pseudo_dir) {
                    specified.insert(k, val);
                }
            }
            None => {
                for (k, _) in expand_for_dir(&e.decl.name, "initial", pseudo_dir) {
                    specified.insert(k, "unset".into());
                }
            }
        }
    }
    let mut cs = compute(&specified, parent_style, root_font, false, custom_families);
    cs.vars = vars;
    if cs.content.is_some() && cs.display != Display::None {
        Some(cs)
    } else {
        None
    }
}

/// Compute `::before` and `::after` pseudo-element styles and evaluate CSS
/// counters (`counter-reset`, `counter-increment`, `counter-set`, `counter()`,
/// `counters()`) in document order.
pub fn compute_pseudo_and_counters(
    doc: &Document,
    author: &Stylesheet,
    styles: &[ComputedStyle],
    custom_families: &BTreeMap<String, u16>,
) -> PseudoStyles {
    let before_idx = RuleIndex::build(author, Some(PseudoElement::Before));
    let after_idx = RuleIndex::build(author, Some(PseudoElement::After));
    if before_idx.is_empty && after_idx.is_empty {
        return PseudoStyles::default();
    }
    let root_font = styles.get(doc.html).map_or(12.0, |s| s.font_size);
    let mut out = PseudoStyles::default();
    let mut scopes: Vec<Vec<(String, i32)>> = vec![Vec::new()];
    let mut match_cache = css::MatchCache::new();

    #[allow(clippy::too_many_arguments)]
    fn walk(
        doc: &Document,
        author: &Stylesheet,
        before_idx: &RuleIndex,
        after_idx: &RuleIndex,
        styles: &[ComputedStyle],
        custom_families: &BTreeMap<String, u16>,
        root_font: f64,
        id: NodeId,
        scopes: &mut Vec<Vec<(String, i32)>>,
        out: &mut PseudoStyles,
        match_cache: &mut css::MatchCache,
        depth: usize,
    ) {
        if depth > 192 {
            return;
        }
        let Some(st) = styles.get(id) else {
            return;
        };
        if let Some(tag) = doc.element_name(id) {
            if st.display == Display::None {
                return;
            }
            apply_counter_ops(
                scopes,
                &st.counter_reset,
                &st.counter_set,
                &st.counter_increment,
            );
            // Push a new scope frame for this element's descendants and pseudo-elements.
            scopes.push(Vec::new());
            if let Some(before_st) = compute_pseudo_style_for(
                doc,
                author,
                before_idx,
                tag,
                id,
                PseudoElement::Before,
                st,
                root_font,
                custom_families,
                match_cache,
            ) {
                apply_counter_ops(
                    scopes,
                    &before_st.counter_reset,
                    &before_st.counter_set,
                    &before_st.counter_increment,
                );
                let text = before_st
                    .content
                    .as_deref()
                    .map(|e| eval_content_expr(e, scopes, doc, id, &author.counter_styles))
                    .unwrap_or_default();
                out.before.insert(id, (before_st, text));
            }
            for &child in doc.children(id) {
                walk(
                    doc,
                    author,
                    before_idx,
                    after_idx,
                    styles,
                    custom_families,
                    root_font,
                    child,
                    scopes,
                    out,
                    match_cache,
                    depth + 1,
                );
            }
            if let Some(after_st) = compute_pseudo_style_for(
                doc,
                author,
                after_idx,
                tag,
                id,
                PseudoElement::After,
                st,
                root_font,
                custom_families,
                match_cache,
            ) {
                apply_counter_ops(
                    scopes,
                    &after_st.counter_reset,
                    &after_st.counter_set,
                    &after_st.counter_increment,
                );
                let text = after_st
                    .content
                    .as_deref()
                    .map(|e| eval_content_expr(e, scopes, doc, id, &author.counter_styles))
                    .unwrap_or_default();
                out.after.insert(id, (after_st, text));
            }
            scopes.pop();
        }
    }

    walk(
        doc,
        author,
        &before_idx,
        &after_idx,
        styles,
        custom_families,
        root_font,
        doc.html,
        &mut scopes,
        &mut out,
        &mut match_cache,
        0,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom;

    fn style_of(html: &str, pick: impl Fn(&Document) -> NodeId) -> ComputedStyle {
        let d = dom::parse(html);
        let sheet = css::parse_stylesheet(&d.styles.join("\n"));
        let all = compute_all(&d, &sheet);
        let id = pick(&d);
        all.get(id).cloned().unwrap_or_default()
    }

    fn first_child(d: &Document) -> NodeId {
        d.element_children(d.body).next().unwrap_or(0)
    }

    #[test]
    fn cascade_specificity_and_important() {
        let s = style_of(
            "<style>#a { color: red } .b { color: blue !important } div { color: green }</style><div id=a class=b>x</div>",
            first_child,
        );
        assert_eq!(s.color, Color::rgb8(0, 0, 255));
        let s = style_of(
            "<style>#a { color: red } div { color: green }</style><div id=a style='color: #00ff00'>x</div>",
            first_child,
        );
        assert_eq!(s.color, Color::rgb8(0, 255, 0));
    }

    #[test]
    fn custom_properties_and_fallbacks() {
        let s = style_of(
            "<style>:root { --brand: #1f4b99; --pad: 8pt } div { color: var(--brand); padding: var(--pad); background: var(--missing, red); border: 2px solid var(--brand) }</style><div>x</div>",
            first_child,
        );
        assert_eq!(s.color, Color::rgb8(0x1f, 0x4b, 0x99));
        assert_eq!(s.padding[0], Len::Pt(8.0));
        assert_eq!(s.background, Some(Color::rgb8(255, 0, 0)));
        assert_eq!(s.border_width[1], 1.5);
        assert_eq!(s.border_color[3], Color::rgb8(0x1f, 0x4b, 0x99));
    }

    #[test]
    fn inheritance_and_em_units() {
        let s = style_of(
            "<style>body { font-size: 10pt; font-family: Helvetica } h1 { margin: 1em 0 }</style><h1>x</h1>",
            first_child,
        );
        assert_eq!(s.family, Family::Sans);
        assert!(s.bold);
        assert!((s.font_size - 20.0).abs() < 1e-9);
        assert_eq!(s.margin[0], Len::Pt(20.0));
    }

    #[test]
    fn shorthands_expand() {
        let s = style_of(
            "<style>div { margin: 1px 2px 3px; padding: 4px 5px; flex: 1; gap: 6px; page-break-before: always; break-inside: avoid }</style><div>x</div>",
            first_child,
        );
        assert_eq!(
            s.margin,
            [Len::Pt(0.75), Len::Pt(1.5), Len::Pt(2.25), Len::Pt(1.5)]
        );
        assert_eq!(s.padding[1], Len::Pt(3.75));
        assert_eq!(s.flex_grow, 1.0);
        assert_eq!(s.flex_basis, Len::Percent(0.0));
        assert_eq!(s.column_gap, 4.5);
        assert!(s.break_before);
        assert!(s.break_inside_avoid);
    }

    #[test]
    fn var_cycle_is_invalid_not_infinite() {
        let mut vars = BTreeMap::new();
        vars.insert("--a".to_string(), "var(--b)".to_string());
        vars.insert("--b".to_string(), "var(--a)".to_string());
        assert_eq!(substitute_vars("var(--a)", &vars, 0), None);
        assert_eq!(
            substitute_vars("var(--a, 1px)", &vars, 0),
            Some("1px".to_string())
        );
    }

    #[test]
    fn var_cascade_computed_inheritance_calc_case_and_billion_laughs_guard() {
        // 1. Computed-value inheritance: --derived resolves on :root (10pt), NOT re-evaluated on .child (24pt).
        let s = style_of(
            r#"<style>
                :root { --a: 10pt; --derived: var(--a); --cyc1: var(--cyc2); --cyc2: var(--cyc1); --self: var(--self, #ff0000); }
                .child { --a: 24pt; padding-top: VAR(--derived); margin-top: calc(var(--a) / 2); color: var(--self, #008000); background: var(--cyc1, var(--missing, #123456)); }
            </style><div class="child" style="--inline-pad: 6pt; padding-left: var(--inline-pad);">x</div>"#,
            first_child,
        );
        assert_eq!(s.padding[0], Len::Pt(10.0));
        assert_eq!(s.padding[3], Len::Pt(6.0));
        assert_eq!(s.margin[0], Len::Pt(12.0));
        assert_eq!(s.color, Color::rgb8(0, 128, 0));
        assert_eq!(s.background, Some(Color::rgb8(0x12, 0x34, 0x56)));

        // 2. Exponential ("billion laughs") custom property chain must hit expansion cap cleanly without hanging.
        let mut bomb = String::from("<style>:root { --v0: 1234567890;");
        for i in 1..=20 {
            let prev = i - 1;
            bomb.push_str(&format!(
                " --v{i}: var(--v{prev}) var(--v{prev}) var(--v{prev});"
            ));
        }
        bomb.push_str(" } div { color: var(--v20, #2563eb); }</style><div>ok</div>");
        let s2 = style_of(&bomb, first_child);
        assert_eq!(s2.color, Color::rgb8(0x25, 0x63, 0xeb));

        // 3. `initial` resets custom property so fallback triggers; `z-index` and `aspect-ratio` parse cleanly.
        let s3 = style_of(
            r#"<style>
                :root { --c: #111111; }
                .reset { --c: initial; color: var(--c, #222222); position: relative; z-index: -5; aspect-ratio: 16 / 9; border-radius: 50%; }
            </style><div class="reset">z</div>"#,
            first_child,
        );
        assert_eq!(s3.color, Color::rgb8(0x22, 0x22, 0x22));
        assert_eq!(s3.z_index, Some(-5));
        assert!(s3
            .aspect_ratio
            .is_some_and(|r| (r - 16.0 / 9.0).abs() < 1e-6));
        assert_eq!(s3.border_radius_pct, Some(50.0));
    }
}
