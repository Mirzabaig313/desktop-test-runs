//! A box of whole pixels on a glyph's canvas: what a clip lets through, what a layer holds, and
//! what has been painted on it. Every pass over pixels is held to one.

use std::ops::Range;

/// The pixels in columns `left..right` of rows `top..bottom`, counted from the canvas's top left
/// corner. Every box without a pixel is [`Area::EMPTY`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Area {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}

impl Area {
    pub(super) const EMPTY: Area = Area {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };

    pub(super) fn new(columns: Range<u32>, rows: Range<u32>) -> Self {
        if columns.is_empty() || rows.is_empty() {
            return Area::EMPTY;
        }
        Area {
            left: columns.start,
            top: rows.start,
            right: columns.end,
            bottom: rows.end,
        }
    }

    pub(super) fn is_empty(self) -> bool {
        self == Area::EMPTY
    }

    pub(super) fn left(self) -> u32 {
        self.left
    }

    pub(super) fn width(self) -> u32 {
        self.right - self.left
    }

    pub(super) fn height(self) -> u32 {
        self.bottom - self.top
    }

    pub(super) fn columns(self) -> Range<u32> {
        self.left..self.right
    }

    pub(super) fn rows(self) -> Range<u32> {
        self.top..self.bottom
    }

    pub(super) fn pixels(self) -> usize {
        self.width() as usize * self.height() as usize
    }

    /// The pixels in both.
    pub(super) fn within(self, other: Area) -> Area {
        Area::new(
            self.left.max(other.left)..self.right.min(other.right),
            self.top.max(other.top)..self.bottom.min(other.bottom),
        )
    }

    /// The smallest box around both.
    pub(super) fn around(self, other: Area) -> Area {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Area {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// Where the pixels of `part` in row `y` lie in a list that holds this box's pixels row by
    /// row. `part` lies within this box, and `y` is one of its rows.
    pub(super) fn span(self, y: u32, part: Area) -> Range<usize> {
        let row = (y - self.top) as usize * self.width() as usize;
        let start = row + (part.left - self.left) as usize;
        start..start + part.width() as usize
    }
}
