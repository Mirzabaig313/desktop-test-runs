//! Flex layout in logical pixels: a subset of CSS flexbox that resolves lengths in the order of the
//! CSS Flexible Box Layout Level 1 specification. There are no `auto` margins and no margin
//! collapsing.
//!
//! ```
//! use framebind_layout::{Dimension, Direction, LayoutStyle, LayoutTree, Measure, NodeId};
//!
//! /// No leaf in this tree needs measuring.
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
//! Rows can wrap, columns cannot: see [`FlexWrap`].
//!
//! A wrapping row without a width of its own differs from CSS in one case. If its children fit at
//! the width offered to it but not at its content width, it stays on one line and fills the offered
//! width, where CSS wraps it at its content width.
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
