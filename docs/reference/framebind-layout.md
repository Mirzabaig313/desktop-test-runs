# framebind-layout reference

`framebind-layout` is the framework's layout engine: a subset of CSS flexbox that turns a tree of
styled nodes into boxes. It knows nothing about drawing, text or widgets. It has no `unsafe`
code and no dependencies.

Most app and widget code never imports this crate. `framebind-core` re-exports what a widget needs to
fill a style (`Align`, `Dimension`, `Direction`, `Edges`, `FlexWrap`, `Justify`,
`LayoutFrame`, `LayoutStyle`, `MAX_DP`, `Offsets`, `Position`), and
attaches styles to elements with `BuildCx::bind_layout`. `LayoutTree`, `Measure` and `NodeId`
are for hosts and tests that run layout directly; `framebind-core` owns the app's tree.

Terms used on this page:

| Term | Meaning |
| --- | --- |
| dp | Logical pixel. Every length in this crate is in dp. The host converts to physical pixels. |
| border box | A node's outer box, padding included. There are no borders, so it is also the padding box. `width` and `height` set the border box. |
| content box | The border box minus padding. Children are placed inside it. |
| main axis | The axis children are placed along: horizontal for `Direction::Row`, vertical for `Direction::Column`. The other axis is the cross axis. |
| in flow | A child with `Position::Relative`. The flex rules place it. An `Absolute` child is out of flow. |
| measured leaf | A node sized by a `Measure` callback (text) rather than by its children. |
| definite | A size known before the children are laid out: a `Dp`, a percentage of a definite size, or a size the parent forced (stretch, grow, the root). |

## Contents

- [Lengths: `Dimension`, `Edges`, `MAX_DP`, `Offsets`](#lengths)
- [`LayoutStyle`](#layoutstyle)
- [Enums: `Direction`, `FlexWrap`, `Align`, `Justify`, `Position`](#enums)
- [`LayoutFrame`](#layoutframe)
- [How sizes resolve](#how-sizes-resolve)
- [Aspect ratio](#aspect-ratio)
- [Wrapping rows](#wrapping-rows)
- [Absolute children](#absolute-children)
- [Bad input](#bad-input)
- [Differences from CSS flexbox](#differences-from-css-flexbox)
- [CSS flexbox property to `LayoutStyle`](#css-flexbox-property-to-layoutstyle)
- [Layout tree API: `LayoutTree`, `NodeId`, `Measure`](#layout-tree-api)

## Lengths

### `MAX_DP`

```rust
pub const MAX_DP: f32 = 8_388_608.0;
```

The largest size or offset in dp: 2^23. Above it, `f32` can no longer represent every whole
dp. Every length in a style, every measured size and every frame is clamped to
`0.0..=MAX_DP`. A scrolling list of 10 000 rows at 72 dp (720 000 dp) fits. Larger content
must be virtualised. Defined in `flex.rs` and re-exported at the crate root.

### `Dimension`

```rust
#[non_exhaustive]
pub enum Dimension { Auto, Dp(f32), Percent(f32) }
```

A length for `width`, `height`, their `min_`/`max_` bounds and `basis`. Default: `Auto`.
The enum is `#[non_exhaustive]`: a `match` on it needs a `_` arm.

| Variant | Meaning |
| --- | --- |
| `Dimension::Auto` | Sized by the content and the flex rules. As a `min_*` bound it means 0. As a `max_*` bound it means no limit (`MAX_DP`). |
| `Dimension::Dp(f32)` | A fixed length in dp. Clamped to `0.0..=MAX_DP`. |
| `Dimension::Percent(f32)` | A share, 0 to 100, of the parent's content box on the same axis (width percentages of the parent's width, height percentages of its height). Values over 100 are clamped to 100. When the parent's size on that axis is not definite, it counts as `Auto`. See [Percentages](#percentages). |

### `Edges`

```rust
pub struct Edges { pub top: f32, pub end: f32, pub bottom: f32, pub start: f32 }
impl Edges {
    pub const ZERO: Edges;
    pub const fn all(v: f32) -> Self;
}
```

Lengths in dp for the four sides of a box, used for `padding` and `margin`. Default: all zero.
Each side is clamped to `0.0..=MAX_DP`; negative values become 0.

| Field | Meaning |
| --- | --- |
| `top` | The top side. |
| `end` | The end side: the right side. The layout does not mirror for right-to-left text. |
| `bottom` | The bottom side. |
| `start` | The start side: the left side. The layout does not mirror for right-to-left text. |

| Item | Meaning |
| --- | --- |
| `Edges::ZERO` | Zero on every side. Same as `Edges::default()`. |
| `Edges::all(v)` | `v` on every side. A `const fn`, so it can build constants. |

```rust
// From crates/framebind-gallery/src/lab/mod.rs: a line with different horizontal and vertical padding.
LayoutStyle {
    padding: Edges { top: SPACE.xs, end: SPACE.l, bottom: SPACE.xs, start: SPACE.l },
    shrink: 0.0,
    ..LayoutStyle::default()
}
```

### `Offsets`

```rust
pub struct Offsets {
    pub top: Option<f32>, pub end: Option<f32>,
    pub bottom: Option<f32>, pub start: Option<f32>,
}
```

Offsets in dp for an `Absolute` child, measured from the parent's padding box edges (its
border box, as there are no borders). `None` means unset, as `auto` in CSS. Default: all `None`.
Set values are clamped to `0.0..=MAX_DP`, so negative offsets are not possible. Ignored for
`Relative` nodes. See [Absolute children](#absolute-children) for how they combine.

| Field | Meaning |
| --- | --- |
| `top` | Distance from the parent's top padding edge. |
| `end` | Distance from the parent's end padding edge: the right side. The layout does not mirror for right-to-left text. |
| `bottom` | Distance from the parent's bottom padding edge. |
| `start` | Distance from the parent's start padding edge: the left side. The layout does not mirror for right-to-left text. |

## `LayoutStyle`

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutStyle { /* fields below */ }
impl Default for LayoutStyle { /* defaults below */ }
```

A node's layout style: the flexbox properties this crate supports. It is `Copy`. Build one
with struct-update syntax from the default, so a field added later takes its default and your
code keeps compiling:

```rust
LayoutStyle { grow: 1.0, ..LayoutStyle::default() }
```

| Field | Type | Default | Meaning |
| --- | --- | --- | --- |
| `direction` | `Direction` | `Direction::Column` | The main axis of the children (`flex-direction`). Note the default is a column, not a row as in CSS. |
| `wrap` | `FlexWrap` | `FlexWrap::NoWrap` | Whether a row's children wrap onto further lines. Ignored on columns. See [Wrapping rows](#wrapping-rows). |
| `gap` | `f32` | `0.0` | Space in dp between adjacent in-flow children on the main axis, and between wrapped lines. One value for both. |
| `padding` | `Edges` | `Edges::ZERO` | Space inside the border box, around the children. |
| `margin` | `Edges` | `Edges::ZERO` | Space outside the border box. No `auto` margins, no negative margins, no margin collapsing. |
| `width` | `Dimension` | `Auto` | Border-box width. |
| `height` | `Dimension` | `Auto` | Border-box height. |
| `min_width` | `Dimension` | `Auto` | Lower bound on the width. `Auto` is 0. Never below the horizontal padding. |
| `min_height` | `Dimension` | `Auto` | Lower bound on the height. `Auto` is 0. Never below the vertical padding. |
| `max_width` | `Dimension` | `Auto` | Upper bound on the width. `Auto` is no bound. |
| `max_height` | `Dimension` | `Auto` | Upper bound on the height. `Auto` is no bound. |
| `grow` | `f32` | `0.0` | Share of the line's free space this node takes (`flex-grow`). |
| `shrink` | `f32` | `1.0` | Share of the line's overflow this node gives up (`flex-shrink`), weighted by its basis. `0.0` means it never shrinks. |
| `basis` | `Dimension` | `Auto` | Main-axis size before grow and shrink (`flex-basis`). `Auto` uses `width` (in a row) or `height` (in a column), and the content size if that is `Auto` too. |
| `align_items` | `Align` | `Align::Stretch` | Cross-axis alignment of this node's children. |
| `align_self` | `Option<Align>` | `None` | This node's cross-axis alignment, overriding the parent's `align_items`. `None` follows the parent. |
| `justify` | `Justify` | `Justify::Start` | Main-axis distribution of free space among this node's children (`justify-content`). |
| `position` | `Position` | `Position::Relative` | In the flex flow (`Relative`), or placed by `inset` (`Absolute`). |
| `inset` | `Offsets` | all `None` | Offsets for an `Absolute` node. Ignored otherwise. |
| `aspect_ratio` | `Option<f32>` | `None` | Width over height (`Some(16.0 / 9.0)` for a 16:9 box). One definite side gives the other. See [Aspect ratio](#aspect-ratio). |

When `min` and `max` conflict (`min_width` larger than `max_width`), min wins: the node
behaves as if `max = min`.

## Enums

All five enums are `Copy`, `Eq` and `#[non_exhaustive]`; a `match` on any of them needs a
`_` arm.

### `Direction`

| Variant | Meaning |
| --- | --- |
| `Direction::Row` | Children placed left to right. The main axis is horizontal. |
| `Direction::Column` | Children placed top to bottom. The main axis is vertical. Default. |

There is no `row-reverse` or `column-reverse`.

### `FlexWrap`

| Variant | Meaning |
| --- | --- |
| `FlexWrap::NoWrap` | One line. Children that do not fit shrink, or overflow from the line start. Default. |
| `FlexWrap::Wrap` | A row's children wrap onto further lines when they do not fit. A column with `Wrap` is laid out as with `NoWrap`. |

There is no `wrap-reverse`. The rule is in [Wrapping rows](#wrapping-rows).

### `Align`

Used by `align_items` and `align_self`.

| Variant | Meaning |
| --- | --- |
| `Align::Start` | At the cross-axis start: the top of a row, the left of a column. |
| `Align::Center` | Centred on the cross axis. |
| `Align::End` | At the cross-axis end. |
| `Align::Stretch` | Fills the cross axis (the line's cross size in a wrapping row), but only when the child has no definite size of its own on that axis. A child with a cross size is placed as `Start`. Default. |

There is no `baseline` alignment.

### `Justify`

| Variant | Meaning |
| --- | --- |
| `Justify::Start` | Packed at the line start. Default. |
| `Justify::Center` | Packed in the middle of the line. |
| `Justify::End` | Packed at the line end. |
| `Justify::SpaceBetween` | The free space between the children; none before the first or after the last. |
| `Justify::SpaceAround` | An equal share around each child, so half a share at each end of the line. |
| `Justify::SpaceEvenly` | Equal gaps between the children and at both ends of the line. |

When the children overflow the line (negative free space), every variant starts at the line
start, like CSS `safe` alignment. Content never moves off the start edge, where it could not be
scrolled back. Plain CSS would centre `Center`, `SpaceAround` and `SpaceEvenly` there.

### `Position`

| Variant | Meaning |
| --- | --- |
| `Position::Relative` | Placed by the flex flow. Default. `inset` has no effect; there are no relative offsets. |
| `Position::Absolute` | Placed by `inset` within the parent's padding box. Out of flow: it takes no space among its siblings and does not count towards the parent's content size. |

There is no `fixed` or `sticky`.

## `LayoutFrame`

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayoutFrame { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
```

A node's computed box, relative to its parent's border box (not to the screen). The root's
frame is relative to the area passed to `LayoutTree::compute`. `w` and `h` are always finite
and in `0.0..=MAX_DP`. `framebind-core` re-exports it.

| Field | Meaning |
| --- | --- |
| `LayoutFrame.x` | Left edge, in dp from the parent's left border edge. |
| `LayoutFrame.y` | Top edge, in dp from the parent's top border edge. |
| `LayoutFrame.w` | Border-box width in dp. |
| `LayoutFrame.h` | Border-box height in dp. |

## How sizes resolve

The engine follows the length-resolution order of CSS Flexible Box Layout Level 1, section 9:
basis, hypothetical size, then grow or shrink with min/max clamping.

1. **The root** fills the area passed to `compute`, minus its margins, on every axis where its
   `width` or `height` does not resolve. A `Dp` or `Percent` size (percentages of that area)
   is kept. Its frame starts at `(margin.start, margin.top)`.
2. **Basis.** For each in-flow child, `basis` (or `width`/`height` when `basis` is `Auto`)
   gives its base size. If that is `Auto` too, the child is measured: a container by its
   children, a measured leaf by `Measure`.
3. **Hypothetical size.** The base size clamped by the child's min and max.
4. **Container main size.** A container with a definite main size uses it. Otherwise it is
   fit-content: the sum of its children's hypothetical sizes, margins and gaps, but never more
   than the space offered to it.
5. **Grow or shrink.** If the line has free space, children with `grow > 0` share it in
   proportion to `grow`. If it overflows, children share the overflow in proportion to
   `shrink × base size`. A child that hits its min or max is frozen there and the rest is
   shared again. As in CSS, when the factors of the remaining children add up to less than 1,
   they take only that fraction of the space. The loop runs at most 32 passes; real rows settle
   in two or three.
6. **Cross size.** A child with a definite cross size keeps it. A child aligned `Stretch`
   without one fills the line's cross size minus its margins. A child with an `aspect_ratio`
   is not stretched: its cross size follows its main size by the ratio. Others take their content size,
   never more than the space offered (fit-content).

An `Auto` minimum is 0, not the content's minimum size as in CSS. A child with `shrink: 1.0`
can therefore shrink to zero. Set `shrink: 0.0` or a `min_width`/`min_height` for anything that
must keep its size, such as an icon in a row of text.

### Percentages

- A `Percent` length on a flow child resolves against the parent's **content box** on the
  same axis: width percentages against the content width, height percentages against the
  content height.
- On an `Absolute` child it resolves against the parent's **padding box** (its border box).
- On the root it resolves against the area passed to `compute`.
- If the base size is not definite (a parent sized by its content), the percentage is `Auto`
  while the parent is measured. Once the parent's size is fixed, the child is laid out again
  and the percentage resolves against it. So a 50 % child of a content-sized row is measured
  at its natural width, and the row takes that width; the child then gets half of it.
- Values are clamped to `0..=100`. Only `Dimension` fields take percentages; `gap`, `padding`,
  `margin` and `inset` are dp only.

```rust
// From crates/framebind-layout/src/tests.rs (percent_of_definite_parent).
let child = LayoutStyle {
    width: Dimension::Percent(50.0),
    height: Dimension::Percent(25.0),
    ..Default::default()
};
let root = LayoutStyle {
    padding: Edges::all(10.0),
    width: Dimension::Dp(220.0),
    height: Dimension::Dp(120.0),
    ..Default::default()
};
// After layout the child's frame is x 10, y 10, w 100, h 25:
// percentages of the content box (220 - 20) / 2 and (120 - 20) / 4.
```

## Aspect ratio

`aspect_ratio: Some(r)` sizes a box `r` dp wide for each dp of height.

- **One side definite.** A side is definite when it is set (`Dp`, or a `Percent` of a definite
  size), or given by the flex flow (a row's resolved width, a column's resolved height). When
  one side is definite and the other is `Auto`, the other is the definite side over `r` (the
  height) or times `r` (the width), then clamped by that side's own min and max.
- **Stretched.** A box with a ratio and an `Auto` main size (and `basis`), aligned `Stretch`,
  takes the cross space offered to it (less its margins, held to its cross limits) as its
  definite side, and its main size from that: a 16:9 box in a column is as wide as the column
  and as tall as the ratio gives. The space offered is not always the line's size: in a row
  sized by its content, aligned `Start` in a taller parent, the box takes the height the
  parent offers the row, and the row grows to hold it. A box laid along its parent's main
  axis with no cross size of its own, as tall as its content (a row with no height in a
  column), offers its ratio children no cross space, as when it was measured: a box with
  `grow: 1.0` and `r = 1` beside a line of text takes its width from the flex step and its
  height from that width, and the row is as tall as it.
- **Not stretched across.** After the flow, its cross size follows its main size by the ratio;
  it is not stretched to the line's cross size. In a row of a definite height, a box 100 dp
  wide with `r = 1` is 100 dp tall, not the row's height. CSS flexbox differs: a stretched
  item keeps its line's cross size and ignores its ratio.
- **Both sides definite:** the ratio is ignored.
- **Neither side definite** (for example aligned `Center` with no size): the width is found from
  the content as without a ratio, and the height follows it.
- **Overflow.** The side the ratio gives may be larger than the parent's, and the box then
  overflows its parent: with `grow: 1.0` and `r = 0.5` in a row 300 by 200 dp, the box is 300
  by 600 dp. In a wrapping row the cross space offered is the row's, not the line's: a box with
  no size takes the row's whole cross size, and the lines may run past the row.
- **A parent of a ratio box.** A box with no size of its own on its parent's cross axis, that
  its parent stretches across and that holds a box with a ratio, as a child or deeper inside
  boxes in the flow, is measured at the size it is stretched to, as it is laid out: a row
  stretched to 400 dp across a column, holding two boxes with `grow: 1.0` and `r = 1`, is
  200 dp tall, and what follows it in the column starts below it. The same holds a level
  deeper: a row stretched to 300 dp, holding three columns with `grow: 1.0`, each holding a
  ratio box with `r = 1`, lays each box out 100 by 100 dp and is 100 dp tall. A row that is
  not stretched (aligned `Start`, with no width) stays as wide as its content, and its ratio
  boxes have no width to grow into. Turned a quarter, a column with no width, stretched to
  300 dp tall, holding three rows with `grow: 1.0`, each holding a ratio box with `r = 1`,
  is 100 dp wide: the boxes are 100 by 100 dp and the column grows to hold them, where CSS
  leaves the column and its rows 0 wide and the boxes overflow them.

```rust
// From crates/framebind-layout/src/tests.rs (a_set_width_gives_the_height).
let kid = LayoutStyle {
    width: Dimension::Dp(160.0),
    aspect_ratio: Some(16.0 / 9.0),
    ..Default::default()
};
// In a column 400 dp wide its frame is x 0, y 0, w 160, h 90.
```

## Wrapping rows

With `direction: Direction::Row` and `wrap: FlexWrap::Wrap`:

- Children are placed in order on a line until the next one, at its outer hypothetical width
  (size plus margins), would not fit the row's content width. That child starts a new line
  below. A child wider than the line gets a line of its own and shrinks or overflows there as
  it would without wrap.
- `gap` separates the children on a line and also the lines.
- `grow`, `shrink` and `justify` apply to each line on its own.
- Each line is as tall as its tallest child. `align_items` and `align_self` place a child
  within its line; `Stretch` stretches it to the line's height.
- The row is as tall as its lines plus the gaps between them, so its height depends on its
  width, as wrapped text's does. If the row has a definite height taller than that, the spare
  height is shared equally between the lines (CSS's default `align-content: normal`).
- A line may run past the content width by 0.01 dp (or a millionth of the width, if larger) so
  that children that fit exactly are not wrapped by a rounding error. A child kept by that
  slack shrinks into the line.
- A row whose children fit on one line is measured and laid out exactly as the same row
  without wrap.

**The width rule for a content-sized wrapping row.** A wrapping row with no width of its own
(`width: Auto` and not stretched) is first measured as if it did not wrap, with percentages as
`Auto`. If its children then fit on one line both at that content width and at the width
offered to it, it is laid out on one line. Otherwise it fills the width offered, resolves its
children's percentages against that width, and breaks its lines there. CSS would wrap such a
row at its content width instead. The rule keeps the measuring pass and the layout pass in
agreement, so they never break different lines.

```rust
// Adapted from crates/framebind-layout/src/tests.rs (grow_and_justify_apply_per_line):
// five 30 x 10 children in a 100 dp wrapping row give lines of three and two.
let wrap_row = LayoutStyle {
    direction: Direction::Row,
    wrap: FlexWrap::Wrap,
    width: Dimension::Dp(100.0),
    justify: Justify::Center,
    ..Default::default()
};
// x positions: 5, 35, 65 on the first line; 20, 50 on the second.
```

## Absolute children

An `Absolute` child is laid out after the in-flow children, inside the parent's padding box
(the parent's border box, from `(0, 0)`). The parent's padding does not move it.

- **Horizontal position.** `inset.start` set: `x = start + margin.start` (start wins over end).
  Only `inset.end` set: the right edge sits `end + margin.end` from the parent's right
  edge. Neither: `x = margin.start`.
- **Vertical position.** The same with `top` (wins), `bottom`, and `margin.top`.
- **Size.** A `Dp` or `Percent` size is used. With `width: Auto` and both `start` and `end`
  set, the child stretches to the space between them (minus margins); `height` likewise with
  `top` and `bottom`. Otherwise it takes its content size, fit within that space.
- Absolute children do not count towards the parent's content size. A container with only
  absolute children is as small as its padding unless it has a size of its own.

```rust
// From crates/framebind-layout/src/tests.rs (absolute_child_is_placed_by_inset_outside_flow),
// in a 200 x 200 parent with 8 dp padding:
let abs_stretch = LayoutStyle {
    position: Position::Absolute,
    inset: Offsets { top: Some(5.0), start: Some(10.0), end: Some(10.0), bottom: None },
    height: Dimension::Dp(5.0),
    ..Default::default()
};
// Frame: x 10, y 5, w 180, h 5.
```

## Bad input

Layout never panics and never loops on bad values:

- Every style is sanitised when it enters the tree (`new_node`, `set_style`): NaN and infinite
  lengths become 0, negative lengths become 0, everything is clamped to `MAX_DP`, and
  percentages are clamped to 100. The same applies to `grow`, `shrink`, `gap` and `inset`.
- An `aspect_ratio` that is NaN, infinite, 0 or negative becomes `None`. A side the ratio
  gives that is past `f32`'s range is held to `MAX_DP` (and to the side's own max).
- The `compute` area and the sizes a `Measure` returns are sanitised the same way.
- Frames are always finite and non-negative in size.
- **Depth cap.** Layout lays out at most 256 levels below the root (the root is level 0). The
  children of a node at level 256 are left out: zero-sized frames, never measured. Real
  screens nest a few dozen levels; only a runaway build reaches this. `take_depth_cuts`
  reports it. The cap is not a public constant.

## Differences from CSS flexbox

Deliberate differences:

| CSS | Here |
| --- | --- |
| `flex-direction` defaults to `row`. | `direction` defaults to `Column`. |
| `min-width: auto` is the min-content size. | An `Auto` minimum is 0. |
| Overflowing `center`, `space-around` and `space-evenly` overflow both ends. | Every `Justify` starts at the line start on overflow (`safe` alignment). |
| A content-sized wrapping row wraps at its content width. | It fills the width offered instead (see [the width rule](#wrapping-rows)). |
| Negative margins and insets are allowed. | Clamped to 0. |
| `min` and `max` conflict: min wins. | The same: min wins. |
| Percentages over 100 % are allowed. | Clamped to 100. |
| A stretched flex item (`align-self: stretch` or `normal`) keeps its line's cross size and ignores its `aspect-ratio`. | A box with an `aspect_ratio` is never stretched across: its cross size follows its main size by the ratio, whatever its `Align`. |
| A content-sized flex container takes its width from its items' max-content sizes before they flex, so a ratio box whose height comes from a growing item adds no width: the container is 0 wide and the box overflows it. | A content-sized container that is stretched holds the ratio boxes below it at their laid-out size: a column stretched to a height, holding growing rows that hold ratio boxes, is as wide as the boxes (see [A parent of a ratio box](#aspect-ratio)). |

Not supported: `auto` margins, margin collapsing, borders, `row-reverse`, `column-reverse`,
`wrap-reverse`, wrapping columns, `align-content` (always the default), `baseline` alignment,
`order`, `display: none` or any display other than flex, relative offsets
(`top`/`left` on a `Relative` node), `fixed` and `sticky` positioning, separate `row-gap` and
`column-gap`, percentage padding, margins, gaps and insets, and `calc()`. To hide a node,
remove it from its parent's children.

## CSS flexbox property to `LayoutStyle`

| CSS | Write here |
| --- | --- |
| `display: flex` | Every node is a flex container. Nothing to write. |
| `flex-direction: row` | `direction: Direction::Row` |
| `flex-direction: column` | `direction: Direction::Column` (the default) |
| `flex-wrap: wrap` | `wrap: FlexWrap::Wrap` (rows only) |
| `flex-wrap: nowrap` | `wrap: FlexWrap::NoWrap` (the default) |
| `gap: 8px`, `row-gap`, `column-gap` | `gap: 8.0` (one value for both) |
| `padding: 8px` | `padding: Edges::all(8.0)` |
| `padding: 4px 16px` | `padding: Edges { top: 4.0, end: 16.0, bottom: 4.0, start: 16.0 }` |
| `margin: 8px` | `margin: Edges::all(8.0)` |
| `margin: auto` | Not supported. Use `justify`, `align_self` or a `grow: 1.0` spacer. |
| `width: 120px` | `width: Dimension::Dp(120.0)` |
| `width: 50%` | `width: Dimension::Percent(50.0)` |
| `width: auto` | `width: Dimension::Auto` (the default) |
| `height`, `min-width`, `min-height`, `max-width`, `max-height` | `height`, `min_width`, `min_height`, `max_width`, `max_height`, the same way |
| `flex-grow: 1` | `grow: 1.0` |
| `flex-shrink: 0` | `shrink: 0.0` |
| `flex-basis: 0` | `basis: Dimension::Dp(0.0)` |
| `flex: 1` | `grow: 1.0, basis: Dimension::Dp(0.0)` (`shrink` is already 1) |
| `align-items: flex-start` / `center` / `flex-end` / `stretch` | `align_items: Align::Start` / `Center` / `End` / `Stretch` |
| `align-self: center` | `align_self: Some(Align::Center)` |
| `align-self: auto` | `align_self: None` |
| `justify-content: flex-start` / `center` / `flex-end` | `justify: Justify::Start` / `Center` / `End` |
| `justify-content: space-between` / `space-around` / `space-evenly` | `justify: Justify::SpaceBetween` / `SpaceAround` / `SpaceEvenly` |
| `position: relative` | `position: Position::Relative` (the default) |
| `position: absolute; top: 4px; right: 4px` | `position: Position::Absolute, inset: Offsets { top: Some(4.0), end: Some(4.0), ..Offsets::default() }` |
| `inset: 0` (fill the parent) | `position: Position::Absolute, inset: Offsets { top: Some(0.0), end: Some(0.0), bottom: Some(0.0), start: Some(0.0) }` |
| `aspect-ratio: 16 / 9` | `aspect_ratio: Some(16.0 / 9.0)` |

## Layout tree API

A host or test that runs layout without `framebind-core` builds a `LayoutTree`, gives it styles and
children, calls `compute`, and reads `frame`s. `framebind-core` does this for an app; app code does
not call these directly.

### `NodeId`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId { /* private */ }
```

A node in a `LayoutTree`. Ids are generational: an id kept after its node was removed is
stale and matches nothing, even when the slot is reused by a new node. Every method accepts a
stale id and treats it as missing; none panics on one. An id from one tree means nothing in
another.

### `Measure`

```rust
pub trait Measure {
    fn measure(&mut self, node: NodeId, max_width: Option<f32>, max_height: Option<f32>)
        -> (f32, f32);
}
```

Sizes measured leaves, usually text. `Measure::measure` returns the leaf's **content-box**
`(width, height)` in dp; the tree adds padding. `max_width` and `max_height` are the space
available to the content, `None` meaning unbounded. Text should wrap to `max_width` when it is
`Some`. The result is sanitised (NaN or negative becomes 0, clamped to `MAX_DP`).

It is called only for nodes created with `measured_leaf: true`, and results are cached per
node and per set of bounds until the node or a descendant is marked dirty. So it must give the
same answer for the same node and bounds until you call `mark_dirty`. A measured leaf's
children, if any, are never laid out.

```rust
// From crates/framebind-layout/src/tests.rs: a text stand-in, 10 dp per character, 20 dp per line.
impl Measure for FakeText {
    fn measure(&mut self, node: NodeId, max_width: Option<f32>, _max_height: Option<f32>)
        -> (f32, f32)
    {
        let n = self.chars.get(&node).copied().unwrap_or(0) as f32;
        let natural = n * 10.0;
        match max_width {
            Some(mw) if natural > mw => {
                let per_line = (mw / 10.0).floor().max(1.0);
                ((per_line * 10.0).min(natural), (n / per_line).ceil() * 20.0)
            }
            _ => (natural, if n > 0.0 { 20.0 } else { 0.0 }),
        }
    }
}
```

### `LayoutTree`

```rust
#[derive(Default)]
pub struct LayoutTree { /* private */ }
```

An arena of nodes with their styles, children and the frames of the last `compute`. It keeps
per-node caches, so a second `compute` after a small change only lays out what is dirty.

| Method | Signature | What it does |
| --- | --- | --- |
| `LayoutTree::new` | `pub fn new() -> Self` | An empty tree. Same as `LayoutTree::default()`. |
| `LayoutTree::new_node` | `pub fn new_node(&mut self, style: LayoutStyle, measured_leaf: bool) -> NodeId` | Adds a node with no parent and returns its id. The style is sanitised (see [Bad input](#bad-input)). A `measured_leaf` is sized by the `Measure` passed to `compute`, not by its children. The new node is dirty. |
| `LayoutTree::node_count` | `pub fn node_count(&self) -> usize` | The number of live nodes, attached or not. Walks every slot, so it is O(slots ever used). |
| `LayoutTree::contains` | `pub fn contains(&self, n: NodeId) -> bool` | Whether `n` is a live node (not removed, not stale). |
| `LayoutTree::set_style` | `pub fn set_style(&mut self, n: NodeId, s: LayoutStyle)` | Replaces the node's style (sanitised) and marks it and its ancestors dirty. Does nothing for a stale id. It always marks dirty, even when the style is unchanged. |
| `LayoutTree::mark_dirty` | `pub fn mark_dirty(&mut self, n: NodeId)` | Marks `n` and its ancestors dirty and drops their cached sizes. Call it when a measured leaf's content changes (new text, new font scale). Does nothing for a stale id. |
| `LayoutTree::set_children` | `pub fn set_children(&mut self, n: NodeId, children: &[NodeId])` | Replaces the children of `n`, in order. Stale ids, duplicates, `n` itself and ancestors of `n` are ignored, so a cycle cannot be made. A child that had another parent is moved and the old parent is marked dirty. Dropped children stay alive, detached (no parent); remove them with `remove` if they are not reused. Does nothing if `n` is stale. Cost: O(children + depth of `n` + the sibling counts of moved children's old parents). |
| `LayoutTree::remove` | `pub fn remove(&mut self, n: NodeId)` | Removes `n` and its whole subtree, detaches it from its parent (which is marked dirty), and makes all their ids stale. Their slots are reused. Does nothing for a stale id. |
| `LayoutTree::compute` | `pub fn compute(&mut self, root: NodeId, available: (f32, f32), m: &mut dyn Measure)` | Lays out the subtree under `root` within `available` (width, height) in dp, measuring leaves with `m`. The root fills `available` unless its style sizes it (see [How sizes resolve](#how-sizes-resolve)). Clean subtrees laid out at the same size keep their frames without work. Does nothing for a stale root. Nodes not under `root` are not touched. |
| `LayoutTree::frame` | `pub fn frame(&self, n: NodeId) -> LayoutFrame` | The node's box from the last `compute`, relative to its parent's border box. A zero `LayoutFrame` for a stale id. A node never laid out (or detached since) keeps its last frame, or zero. |
| `LayoutTree::take_depth_cuts` | `pub fn take_depth_cuts(&mut self) -> u32` | How many times since the last call a `compute` found the tree deeper than the 256-level cap and left the deeper nodes out with zero size. It counts once per spell of being too deep, not once per pass. Taking it resets the count to 0. The crate has no logging; the caller reports it. |

Example, adapted from `crates/framebind-layout/src/tests.rs` (`row_with_fixed_children_and_gap`):

```rust
use framebind_layout::{Dimension, Direction, LayoutFrame, LayoutStyle, LayoutTree, Measure, NodeId};

struct NoText;
impl Measure for NoText {
    fn measure(&mut self, _: NodeId, _: Option<f32>, _: Option<f32>) -> (f32, f32) {
        (0.0, 0.0)
    }
}

let px = Dimension::Dp;
let mut t = LayoutTree::new();
let root = t.new_node(
    LayoutStyle {
        direction: Direction::Row,
        gap: 10.0,
        width: px(300.0),
        height: px(100.0),
        ..Default::default()
    },
    false,
);
let a = t.new_node(LayoutStyle { width: px(50.0), height: px(20.0), ..Default::default() }, false);
let b = t.new_node(LayoutStyle { width: px(60.0), height: px(30.0), ..Default::default() }, false);
t.set_children(root, &[a, b]);
t.compute(root, (500.0, 500.0), &mut NoText);
assert_eq!(t.frame(b), LayoutFrame { x: 60.0, y: 0.0, w: 60.0, h: 30.0 });
```

Usage rules:

- Call `set_style`, `set_children` or `mark_dirty` for every change, then `compute` once per
  frame. Reading a `frame` before `compute` gives the old frame.
- Frames are parent-relative. To get a screen position, add the parents' `x` and `y` down the
  path from the root.

92 of 92 items in `docs/public-api/framebind-layout.txt` covered
