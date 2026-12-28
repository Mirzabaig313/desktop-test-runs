//! Style types. All lengths are logical pixels (dp).

/// A length. A `Dp` is held to 0..=[`MAX_DP`](crate::MAX_DP) and a `Percent` to 0..=100. NaN and
/// infinite values become 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub enum Dimension {
    /// Sized by the content and the flex rules.
    #[default]
    Auto,
    /// A fixed length in dp.
    Dp(f32),
    /// A share, 0..=100, of the parent's content box on the same axis. Counts as `Auto` when the
    /// parent's size is not known.
    Percent(f32),
}

/// The main axis children are placed along.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Direction {
    /// Left to right.
    Row,
    /// Top to bottom.
    #[default]
    Column,
}

/// Cross-axis alignment (`align_items` / `align_self`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Align {
    /// At the cross-axis start (top of a row, left of a column).
    Start,
    /// Centred on the cross axis.
    Center,
    /// At the cross-axis end.
    End,
    /// Fills the cross axis, less the child's margins and within its min and max. A child with a
    /// cross size of its own is placed as with `Start`.
    #[default]
    Stretch,
}

/// Main-axis distribution of free space.
///
/// Children that overflow the line start at the line start with every variant, like CSS `safe`
/// alignment, so that scrolling can reach all of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Justify {
    /// Packed at the line start.
    #[default]
    Start,
    /// Packed in the middle of the line.
    Center,
    /// Packed at the line end.
    End,
    /// The free space goes between the children, none at the ends.
    SpaceBetween,
    /// An equal share around each child, so half a share at the ends.
    SpaceAround,
    /// Equal gaps between the children and at both ends of the line.
    SpaceEvenly,
}

/// Whether a row's children may wrap onto further lines (CSS `flex-wrap`).
///
/// Lines are filled in order. A child that does not fit the rest of the line starts a new one, and
/// a child wider than the line gets a line of its own. `gap` applies between children and between
/// lines. `grow`, `shrink`, `justify` and the alignment work within each line.
///
/// A line is as tall as its tallest child. In a row taller than its lines, the lines share the
/// spare height equally.
///
/// A wrapping row whose children fit on one line is laid out as without wrap. Columns never wrap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FlexWrap {
    /// One line. Children that do not fit shrink, or overflow from the line start.
    #[default]
    NoWrap,
    /// A row's children wrap onto further lines when they do not fit.
    Wrap,
}

/// How a node takes part in its parent's layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Position {
    /// Placed by the flex flow.
    #[default]
    Relative,
    /// Placed by `inset` within the parent's border box, outside the flex flow. Percentages are of
    /// that box.
    ///
    /// `start` wins over `end` and `top` over `bottom`. With neither set on an axis the child sits
    /// at the start. With both set and no size of its own on that axis, it is stretched between
    /// them.
    Absolute,
}

/// Lengths for the four sides of a box, in dp. Negative, NaN and infinite sides count as 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    /// The top side.
    pub top: f32,
    /// Right. The layout does not mirror for right-to-left text.
    pub end: f32,
    /// The bottom side.
    pub bottom: f32,
    /// Left. The layout does not mirror for right-to-left text.
    pub start: f32,
}

impl Edges {
    /// Zero on every side.
    pub const ZERO: Edges = Edges::all(0.0);

    /// `v` on every side.
    pub const fn all(v: f32) -> Self {
        Edges {
            top: v,
            end: v,
            bottom: v,
            start: v,
        }
    }
}

/// Offsets for absolute children, in dp. `None` is unset. Negative, NaN and infinite offsets count
/// as 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Offsets {
    /// Distance from the parent's top edge.
    pub top: Option<f32>,
    /// Distance from the parent's right edge. The layout does not mirror for right-to-left text.
    pub end: Option<f32>,
    /// Distance from the parent's bottom edge.
    pub bottom: Option<f32>,
    /// Distance from the parent's left edge. The layout does not mirror for right-to-left text.
    pub start: Option<f32>,
}

/// A node's layout style. Build one with `LayoutStyle { grow: 1.0, ..LayoutStyle::default() }`,
/// which keeps compiling when a property is added.
///
/// [`LayoutTree::new_node`](crate::LayoutTree::new_node) and
/// [`LayoutTree::set_style`](crate::LayoutTree::set_style) clean the style: negative, NaN and
/// infinite values become 0, lengths are capped at [`MAX_DP`](crate::MAX_DP) and percentages at
/// 100. Negative margins and insets are not supported.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutStyle {
    /// The main axis of the children (`flex-direction`).
    pub direction: Direction,
    /// Rows only; see [`FlexWrap`].
    pub wrap: FlexWrap,
    /// Space between adjacent children on the main axis, and between wrapped lines, in dp.
    pub gap: f32,
    /// Space inside the border box, around the children. The box is never smaller than its padding.
    pub padding: Edges,
    /// Space outside the border box. There are no `auto` margins and margins do not collapse.
    pub margin: Edges,
    /// Border-box width.
    pub width: Dimension,
    /// Border-box height.
    pub height: Dimension,
    /// Lower bound on the width. It wins over a smaller `max_width`.
    pub min_width: Dimension,
    /// Lower bound on the height. It wins over a smaller `max_height`.
    pub min_height: Dimension,
    /// Upper bound on the width. `Auto` is [`MAX_DP`](crate::MAX_DP).
    pub max_width: Dimension,
    /// Upper bound on the height. `Auto` is [`MAX_DP`](crate::MAX_DP).
    pub max_height: Dimension,
    /// Share of the line's free space this node takes (`flex-grow`).
    pub grow: f32,
    /// Share of the line's overflow this node gives up (`flex-shrink`), weighted by its basis.
    pub shrink: f32,
    /// Main-axis size before grow and shrink (`flex-basis`). `Auto` uses the width or height.
    pub basis: Dimension,
    /// Cross-axis alignment of the children.
    pub align_items: Align,
    /// This node's cross-axis alignment, overriding the parent's `align_items`.
    pub align_self: Option<Align>,
    /// Main-axis distribution of free space among the children.
    pub justify: Justify,
    /// In the flex flow, or placed by `inset`.
    pub position: Position,
    /// Offsets of an [`Absolute`](Position::Absolute) node.
    pub inset: Offsets,
    /// Width over height, `16.0 / 9.0` for a 16:9 box. Values that are not finite or not above 0
    /// become `None`.
    ///
    /// When one side is definite and the other is `Auto`, the other follows from the ratio, within
    /// its own min and max. It may overflow the parent. With both sides definite the ratio is
    /// ignored. With neither, the content gives the width and the height follows.
    ///
    /// Unlike in CSS, a stretched box keeps its ratio. With an `Auto` main size and basis it takes
    /// the cross space offered to it and gets its main size from that. After grow and shrink its
    /// cross size follows its main size.
    pub aspect_ratio: Option<f32>,
}

impl Default for LayoutStyle {
    fn default() -> Self {
        LayoutStyle {
            direction: Direction::Column,
            wrap: FlexWrap::NoWrap,
            gap: 0.0,
            padding: Edges::ZERO,
            margin: Edges::ZERO,
            width: Dimension::Auto,
            height: Dimension::Auto,
            min_width: Dimension::Auto,
            min_height: Dimension::Auto,
            max_width: Dimension::Auto,
            max_height: Dimension::Auto,
            grow: 0.0,
            shrink: 1.0,
            basis: Dimension::Auto,
            align_items: Align::Stretch,
            align_self: None,
            justify: Justify::Start,
            position: Position::Relative,
            inset: Offsets::default(),
            aspect_ratio: None,
        }
    }
}

/// A node's box relative to its parent's border box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayoutFrame {
    /// Left edge, in dp from the parent's left border edge.
    pub x: f32,
    /// Top edge, in dp from the parent's top border edge.
    pub y: f32,
    /// Border-box width in dp.
    pub w: f32,
    /// Border-box height in dp.
    pub h: f32,
}
