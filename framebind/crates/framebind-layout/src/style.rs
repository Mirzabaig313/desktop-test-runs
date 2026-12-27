//! Style types for the flexbox subset. All lengths are logical pixels (dp).

/// A length. `Percent` is 0..=100 of the parent's content box; it is `Auto` when that size is
/// not known. A `Dp` is held to 0..=[`MAX_DP`](crate::MAX_DP) and a `Percent` to 0..=100 (NaN
/// and infinite values become 0).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub enum Dimension {
    /// Sized by the content and the flex rules.
    #[default]
    Auto,
    /// A fixed length in dp.
    Dp(f32),
    /// A share, 0..=100, of the parent's content box on the same axis.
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
    /// Filling the cross axis (less the child's cross margins, within its min and max), when
    /// the child has no size of its own there (`Auto`, or a percentage of an unknown size);
    /// a child with one is placed at the start, as with `Start`.
    #[default]
    Stretch,
}

/// Main-axis distribution of free space.
///
/// When the children overflow the line (negative free space), every variant
/// starts at the line start, like CSS `safe` alignment: content never moves
/// off the start edge where it could not be scrolled back. (Plain CSS centres
/// `Center`, `SpaceAround` and `SpaceEvenly` there.)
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
    /// The free space between the children; none before the first or after the last.
    SpaceBetween,
    /// An equal share around each child (half of it at the line's ends).
    SpaceAround,
    /// Equal gaps between the children and at both ends of the line.
    SpaceEvenly,
}

/// Whether a row's children may wrap onto further lines (CSS `flex-wrap`).
///
/// With [`FlexWrap::Wrap`] a row's children are placed in order on a line until the next one
/// would not fit the row's content width; it starts a new line below. A child wider than the
/// line has a line of its own, and shrinks or overflows there as it would without wrap. The
/// container's `gap` applies between the children on a line and between lines. Each line is
/// as tall as its tallest child, and `align_items` / `align_self` place the children within
/// their line; `grow`, `shrink` and `justify` apply to each line on its own. A row that wraps
/// is as tall as its lines and the gaps between them, so its height depends on its width, as
/// wrapped text's does. When the container is taller than its lines (a definite height), the
/// spare height is shared equally between the lines, as CSS's default `align-content` does.
///
/// A row whose children fit on one line is measured and laid out exactly as without wrap. With
/// no width of its own, that means: on one line at its content width (percentages count as
/// `Auto` there, as in CSS) and at the width offered to it. Otherwise it fills the width
/// offered, takes its children's percentages of it, and breaks its lines there.
///
/// Columns do not wrap: a column with `Wrap` is laid out as with `NoWrap`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FlexWrap {
    /// One line: children that do not fit shrink, or overflow from the line start.
    #[default]
    NoWrap,
    /// A row's children wrap onto further lines when they do not fit (see the type's docs).
    Wrap,
}

/// How a node takes part in its parent's layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Position {
    /// Placed by the flex flow.
    #[default]
    Relative,
    /// Placed by `inset` within the parent's padding box (here its border box: there are no
    /// borders); ignored by the flex flow. `start` wins over `end` and `top` over `bottom`;
    /// with neither set on an axis it sits at the start. With both set and no size of its own
    /// on that axis, it is stretched between them. Its percentages are of the parent's border
    /// box.
    Absolute,
}

/// Lengths for the four sides of a box (padding or margin), in dp. Negative, NaN and
/// infinite sides count as 0 in a layout.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    /// The top side.
    pub top: f32,
    /// The end side: the right side, as the layout does not mirror for right-to-left text (D-LAYOUT-05, R-CORE-18).
    pub end: f32,
    /// The bottom side.
    pub bottom: f32,
    /// The start side: the left side, as the layout does not mirror for right-to-left text (D-LAYOUT-05, R-CORE-18).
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

/// Offsets for absolute children, in dp; `None` means unset, as in CSS. A negative, NaN or
/// infinite offset counts as 0 (see [`Position::Absolute`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Offsets {
    /// Distance from the parent's top padding edge.
    pub top: Option<f32>,
    /// The end side: the right side, as the layout does not mirror for right-to-left text (D-LAYOUT-05, R-CORE-18).
    pub end: Option<f32>,
    /// Distance from the parent's bottom padding edge.
    pub bottom: Option<f32>,
    /// The start side: the left side, as the layout does not mirror for right-to-left text (D-LAYOUT-05, R-CORE-18).
    pub start: Option<f32>,
}

/// A node's layout style: the CSS flexbox properties this crate supports. Build one with
/// struct-update syntax from the default, `LayoutStyle { grow: 1.0, ..LayoutStyle::default() }`,
/// so a property added later takes its default and existing code keeps compiling.
///
/// A style is cleaned when it reaches the tree ([`LayoutTree::new_node`](crate::LayoutTree::new_node),
/// [`LayoutTree::set_style`](crate::LayoutTree::set_style)): every length, gap, padding,
/// margin, inset, `grow` and `shrink` that is negative, NaN or infinite becomes 0, and one over
/// [`MAX_DP`](crate::MAX_DP) becomes `MAX_DP`; a percentage is held to 0..=100. An
/// `aspect_ratio` that is not finite or not above 0 becomes `None`. There are no
/// negative margins or insets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutStyle {
    /// The main axis of the children (`flex-direction`).
    pub direction: Direction,
    /// Rows only; see [`FlexWrap`].
    pub wrap: FlexWrap,
    /// Space between adjacent children on the main axis, and between wrapped lines, in dp.
    pub gap: f32,
    /// Space inside the border box, around the children.
    pub padding: Edges,
    /// Space outside the border box. No `auto` margins and no margin collapsing.
    pub margin: Edges,
    /// Border-box width.
    pub width: Dimension,
    /// Border-box height.
    pub height: Dimension,
    /// Lower bound on the width. The padding is a lower bound too: a box is never narrower
    /// than its left and right padding. When it is larger than `max_width`, it wins.
    pub min_width: Dimension,
    /// Lower bound on the height, as `min_width` for the top and bottom padding.
    pub min_height: Dimension,
    /// Upper bound on the width (`Auto`: [`MAX_DP`](crate::MAX_DP)).
    pub max_width: Dimension,
    /// Upper bound on the height (`Auto`: [`MAX_DP`](crate::MAX_DP)).
    pub max_height: Dimension,
    /// Share of the line's free space this node takes (`flex-grow`).
    pub grow: f32,
    /// Share of the line's overflow this node gives up (`flex-shrink`), weighted by its basis.
    pub shrink: f32,
    /// Main-axis size before grow and shrink (`flex-basis`); `Auto` uses the width or height.
    pub basis: Dimension,
    /// Cross-axis alignment of the children.
    pub align_items: Align,
    /// This node's cross-axis alignment, overriding the parent's `align_items`.
    pub align_self: Option<Align>,
    /// Main-axis distribution of free space among the children.
    pub justify: Justify,
    /// In the flex flow, or placed by `inset`.
    pub position: Position,
    /// Absolute only.
    pub inset: Offsets,
    /// Width over height (`16.0 / 9.0` for a 16:9 box), or `None`. When one side is definite
    /// (set, a percentage of a definite size, or given by the flex flow) and the other is
    /// `Auto`, the other is that side over or times the ratio, then held to its own min and
    /// max. A box with a ratio and an `Auto` main size and basis, aligned `Stretch`, takes the
    /// cross space offered to it (less its margins, held to its cross limits) as its cross
    /// size, and its main size from that. After the flow its cross size follows its main size
    /// by the ratio: it is never stretched to its line. This differs from CSS flexbox, where a
    /// stretched item keeps its line's cross size and ignores its ratio. With both sides
    /// definite the ratio is ignored; with neither, the width is found as without a ratio and
    /// the height follows it. The side the ratio gives may be larger than the parent's, and
    /// the box then overflows its parent. A ratio that is not finite or not above 0 is cleaned
    /// to `None`.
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
