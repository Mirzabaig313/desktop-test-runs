//! The fixed grid: a few children in columns of equal width, inside a page.

use framebind_core::{BuildCx, Dimension, Direction, ElementId, LayoutStyle, View};

use super::MAX_GRID_COLUMNS;
use crate::containers::{Children, hidden};

type BuildChildren = Box<dyn FnOnce(&mut BuildCx) -> Vec<ElementId>>;

/// A grid that does not scroll: see [`grid`](fn@grid).
#[must_use]
pub struct Grid {
    columns: u16,
    gap: f32,
    children: BuildChildren,
}

/// `children` in rows of `columns` equal columns, for a few of them inside a page: tiles on a
/// settings page, the colours of a picker. It builds every child; for hundreds of cells use a
/// [`virtual_grid`](crate::virtual_grid).
///
/// - `columns` is 1 to [`MAX_GRID_COLUMNS`] (0 is 1, a larger count the most).
/// - It is as wide as its parent, and its columns share the width; [`Grid::gap`] is the space
///   between them. The last row keeps the columns' width when it is not full.
/// - Each row is as tall as its tallest child. A child is as wide as its column, and one that
///   grows ([`Flex::grow`](crate::Flex::grow)) fills the row's height. The rows follow the font
///   scale with no rebuild.
/// - To accessibility services it is a plain group: the children keep their own roles, in order.
///
/// ```
/// use framebind_widgets::{SPACE, card, grid, text};
///
/// let tiles = grid(2, (card((text("Notes"),)), card((text("Links"),)))).gap(SPACE.s);
/// ```
pub fn grid<C: Children + 'static>(columns: u16, children: C) -> Grid {
    Grid {
        columns: columns.clamp(1, MAX_GRID_COLUMNS),
        gap: 0.0,
        children: Box::new(move |cx| children.build_all(cx)),
    }
}

impl Grid {
    /// Space between the columns and between the rows, in dp; none around the grid.
    pub fn gap(mut self, dp: f32) -> Self {
        self.gap = dp;
        self
    }
}

impl View for Grid {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Grid {
            columns,
            gap,
            children,
        } = self;
        let columns = usize::from(columns);
        let children = children(cx);
        let rows: Vec<ElementId> = children
            .chunks(columns)
            .map(|row| {
                let mut cells: Vec<ElementId> = row.iter().map(|&e| cell(cx, Some(e))).collect();
                // Empty cells hold the last row's columns at their width.
                cells.extend((row.len()..columns).map(|_| cell(cx, None)));
                line(cx, &cells, Direction::Row, gap)
            })
            .collect();
        line(cx, &rows, Direction::Column, gap)
    }
}

/// A box over `children` along `direction`, as wide as its parent. The width is a percentage, so
/// a parent that does not stretch its children gives the columns a width too.
fn line(cx: &mut BuildCx, children: &[ElementId], direction: Direction, gap: f32) -> ElementId {
    let e = cx.element();
    cx.set_children(e, children);
    cx.bind_layout(e, move || LayoutStyle {
        direction,
        gap,
        width: Dimension::Percent(100.0),
        ..LayoutStyle::default()
    });
    e
}

/// One column of a row: an equal share of its width, whatever the child asks for. An empty one
/// is hidden from accessibility services.
fn cell(cx: &mut BuildCx, child: Option<ElementId>) -> ElementId {
    let e = cx.element();
    match child {
        Some(child) => cx.set_children(e, &[child]),
        None => cx.bind_semantics(e, hidden),
    }
    cx.bind_layout(e, || LayoutStyle {
        grow: 1.0,
        basis: Dimension::Dp(0.0),
        ..LayoutStyle::default()
    });
    e
}
