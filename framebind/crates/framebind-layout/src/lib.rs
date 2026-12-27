//! A flexbox subset: flex layout in logical pixels, following the CSS Flexible Box Layout
//! Level 1 length-resolution order (basis, hypothetical size, grow/shrink with min/max
//! clamping), without `auto` margins or margin collapsing.
//!
//! ```
//! use framebind_layout::{Dimension, Direction, LayoutStyle, LayoutTree, Measure, NodeId};
//!
//! /// Every leaf here has a size of its own, so none is measured.
//! struct NoText;
//!
//! impl Measure for NoText {
//!     fn measure(&mut self, _: NodeId, _: Option<f32>, _: Option<f32>) -> (f32, f32) {
//!         (0.0, 0.0)
//!     }
//! }
//!
//! let mut tree = LayoutTree::new();
//! let fixed = LayoutStyle {
//!     width: Dimension::Dp(80.0),
//!     ..LayoutStyle::default()
//! };
//! let rest = LayoutStyle {
//!     grow: 1.0,
//!     ..LayoutStyle::default()
//! };
//! let side = tree.new_node(fixed, false);
//! let page = tree.new_node(rest, false);
//! let row = tree.new_node(
//!     LayoutStyle {
//!         direction: Direction::Row,
//!         width: Dimension::Dp(300.0),
//!         height: Dimension::Dp(100.0),
//!         ..LayoutStyle::default()
//!     },
//!     false,
//! );
//! tree.set_children(row, &[side, page]);
//! tree.compute(row, (300.0, 100.0), &mut NoText);
//! assert_eq!(tree.frame(page).x, 80.0);
//! assert_eq!(tree.frame(page).w, 220.0);
//! ```
//!
//! Rows may wrap their children onto further lines ([`FlexWrap`]): lines are filled greedily,
//! the `gap` also separates lines, grow, shrink and justify apply per line, and each line is as
//! tall as its tallest child plus an equal share of any spare height. Columns never wrap, and
//! there is no `wrap-reverse` or `align-content` choice.
//!
//! A wrapping row whose children fit on one line is laid out exactly as the same row without
//! wrap. One deliberate difference from CSS: a wrapping row with no width of its own (sized to
//! its content) whose children fit at the width offered to it, but not at its content width,
//! stays on one line and fills the offered width; CSS would wrap it at its content width. The
//! rule keeps the measuring pass and the layout pass in agreement.
#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

mod flex;
mod style;
mod tree;

#[cfg(test)]
mod tests;

pub use flex::MAX_DP;
pub use style::{
    Align, Dimension, Direction, Edges, FlexWrap, Justify, LayoutFrame, LayoutStyle, Offsets,
    Position,
};
pub use tree::{LayoutTree, Measure, NodeId};
