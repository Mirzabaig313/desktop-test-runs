// Ported from zeno 0.3.3, `src/raster.rs` (`coverage`, `Rasterizer::rasterize`). Copyright (c) 2020 Chad Brokaw.
// Used under the MIT licence (zeno is MIT OR Apache-2.0).
//
// Permission is hereby granted, free of charge, to any person obtaining a copy of this
// software and associated documentation files (the "Software"), to deal in the Software
// without restriction, including without limitation the rights to use, copy, modify, merge,
// publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons
// to whom the Software is furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all copies or
// substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED,
// INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR
// PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE
// FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
// DEALINGS IN THE SOFTWARE.

//! Fills a path into a mask of 8-bit coverage: grey glyphs, the paths of colour glyphs and icons.
//! The time is proportional to the pixels the path's edges cross and the pixels it covers.
//!
//! The coverage is exact area coverage in 24.8 fixed point, non-zero winding. Each edge adds, to
//! every pixel it crosses, how far it runs down that pixel (`cover`) and twice the area between
//! it and the pixel's left side (`area`); [`edges`] walks them. A sweep along each row then sums
//! the covers from the left, and a pixel's coverage is that sum less the pixel's own area.
//!
//! The pixels' sums lie in cells, one for each pixel, so adding to one costs the same however many
//! edges cross the row. The small mask of a grey glyph or an icon, which most of a screen is, has
//! all of its cells row by row, and its sweep reads and zeroes every one. In any other mask the
//! cells come in tiles of 8 x 8 pixels, and tiles in blocks of 8 side by side. A block or a tile
//! is taken only when an edge reaches it, so the empty and the solid parts of a mask, however
//! large, cost 4 bytes for each block. A block holds a bit for each of its cells that was added
//! to: the sweep goes from one to the next, fills the run between them, and zeroes each cell as it
//! reads it. Either way the grid holds no trace of a shape once its mask is made, and the next
//! fill starts on zeros without clearing anything.
//!
//! What a fill takes is counted as it goes, in the units of [`super::work`]: each line and each
//! pixel it steps into, before it is walked, and each tile. A glyph's fill ends when its budget
//! does ([`FillGrid::fill_within`]).
//!
//! The pixels are zeno's, byte for byte: the fixed-point conversion, the curve flattening, the
//! walk of an edge and the coverage rule are ported from it. zeno keeps the cells of a row in a
//! linked list and walks it on every addition, which makes a dense outline take seconds. zeno
//! itself still reads path data, applies a transform and turns a stroke into an outline
//! ([`zeno::apply`]).

mod edges;
mod kept;

use zeno::Vector;

pub(crate) use edges::Edges;
use kept::Kept;

use super::work::Work;

/// The largest side, in px, of a mask that can be filled. Past it, a coordinate no longer fits
/// the fixed point the edges are walked in (see [`edges`]).
pub(crate) const MAX_FILL_SIDE_PX: u32 = 32_767;

/// The tiles kept from one glyph to the next (see [`FillGrid::free_large`]), 32 KB: all those of
/// a mask of 63 x 64 px, so the text of a phone never allocates here.
const MAX_KEPT_TILES: usize = 64;

/// The blocks kept from one glyph to the next, and the places for them: 3.5 KB.
const MAX_KEPT_BLOCKS: usize = 32;

/// The pixels along a tile's side, and the tiles in a block.
const TILE_PX: usize = 8;

/// The pixels a block is wide: a row of it has one bit for each in a `u64`.
const BLOCK_PX: usize = TILE_PX * TILE_PX;

/// What edges added to one pixel: its `cover`, then its `area`.
type Cell = [i32; 2];

const NO_CELL: Cell = [0; 2];

/// The cells of [`TILE_PX`] x [`TILE_PX`] pixels, row by row.
type Tile = [Cell; TILE_PX * TILE_PX];

const NO_TILE: Tile = [NO_CELL; TILE_PX * TILE_PX];

/// [`BLOCK_PX`] x [`TILE_PX`] pixels: where their cells are.
#[derive(Clone, Copy, PartialEq)]
struct Block {
    /// For each row, a bit for each cell that was added to, the leftmost lowest.
    added: [u64; TILE_PX],
    /// For each tile, one more than its index, or 0 for none.
    tiles: [u32; TILE_PX],
    /// The block's column among the blocks.
    column: u32,
}

const NO_BLOCK: Block = Block {
    added: [0; TILE_PX],
    tiles: [0; TILE_PX],
    column: 0,
};

/// What one line costs, in the units of [`crate::raster::work`].
const LINE_WORK: u64 = 11;

/// What a curve costs besides the lines it is drawn as.
const CURVE_WORK: u64 = 18;

/// What one step of a line into the next pixel costs, whichever way it goes.
const STEP_WORK: u64 = 5;

/// What a tile past the kept ones costs the first time a glyph takes it: its memory is new for each
/// glyph.
const TILE_WORK: u64 = 90;

/// The pixels inside the shape that cost one unit: they are written in runs.
const PIXELS_A_UNIT: u64 = 16;

/// How a path is laid on its mask.
#[derive(Clone, Copy)]
pub(crate) struct Placed {
    /// The mask's size in px, each side at most [`MAX_FILL_SIDE_PX`].
    pub width: u32,
    pub height: u32,
    /// Added to every point of the path, which gives its place on the mask.
    pub shift: Vector,
    /// The row the mask starts with.
    pub first_row: FirstRow,
    /// Whether a small mask ([`is_small`]) has a cell for each pixel, for a grey glyph or an icon.
    /// Its sweep reads all of them whatever the edges, 2 microseconds at most, and is not charged.
    /// A colour glyph can have thousands of fills with few edges, for which its budget pays by the
    /// edge: not for those.
    pub is_dense: bool,
}

/// Which row of the path's space the mask's first row is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FirstRow {
    /// The row at y = 0: for a path whose y points down.
    Lowest,
    /// The row at the mask's height less one: for a path whose y points up.
    Highest,
}

/// The grid a path is filled in. It is all zeros between fills, whatever was drawn. No `Debug`:
/// during a fill it holds a glyph's shape.
pub(crate) struct FillGrid {
    /// For each place a block can take, row by row: one more than the index of its block, or 0
    /// for none.
    places: Kept<u32>,
    /// The blocks and the tiles, the first `used_blocks` and `used_tiles` of them taken.
    blocks: Kept<Block>,
    tiles: Kept<Tile>,
    used_blocks: usize,
    used_tiles: usize,
    /// The cells in a row of a mask that has one for each pixel, which then lie in `tiles` row by
    /// row; 0 for a mask whose cells lie in blocks.
    row_cells: usize,
    /// The places in a row, and in all.
    block_columns: usize,
    place_count: usize,
    /// Set while a path is filled: still set after one that unwound, which leaves cells that
    /// are not zero.
    filling: bool,
    allowance: Allowance,
}

/// The work a fill may still take, and whether something was left out for want of it.
struct Allowance {
    left: u64,
    over: bool,
}

impl Allowance {
    /// For a fill whose work is not bounded here.
    const ANY: Allowance = Allowance {
        left: u64::MAX,
        over: false,
    };

    /// Takes `units` from what is left. False when they are more, and from then on, as nothing is
    /// left then.
    #[inline]
    fn pay(&mut self, units: u64) -> bool {
        let Some(left) = self.left.checked_sub(units) else {
            (self.left, self.over) = (0, true);
            return false;
        };
        self.left = left;
        true
    }
}

impl Default for FillGrid {
    fn default() -> Self {
        FillGrid {
            places: Kept::new(MAX_KEPT_BLOCKS, 0),
            blocks: Kept::new(MAX_KEPT_BLOCKS, NO_BLOCK),
            tiles: Kept::new(MAX_KEPT_TILES, NO_TILE),
            used_blocks: 0,
            used_tiles: 0,
            row_cells: 0,
            block_columns: 0,
            place_count: 0,
            filling: false,
            allowance: Allowance::ANY,
        }
    }
}

impl FillGrid {
    /// [`FillGrid::fill_part`] for what is left of `work`, which pays for each line before it is
    /// walked. False when that is too little: the rest of the path is left out, and `mask` holds
    /// what was drawn until then, which is the caller's to wipe.
    pub(crate) fn fill_within(
        &mut self,
        work: &Work,
        placed: Placed,
        origin: (u32, u32),
        mask: &mut [u8],
        draw: impl FnOnce(&mut Edges),
    ) -> bool {
        if self.filling {
            self.wipe();
        }
        self.allowance.left = work.left();
        self.fill_part(placed, origin, mask, draw);
        let Allowance { left, over } = std::mem::replace(&mut self.allowance, Allowance::ANY);
        work.spend(work.left() - left);
        if over {
            work.refuse();
        }
        !work.is_over()
    }

    /// Fills the path `draw` gives to the edges into `mask`, `width` x `height` bytes that are
    /// all zero, whatever it costs.
    #[cfg(test)]
    pub(crate) fn fill(&mut self, placed: Placed, mask: &mut [u8], draw: impl FnOnce(&mut Edges)) {
        self.fill_part(placed, (0, 0), mask, draw);
    }

    /// Fills a part of a larger mask, whose first pixel is the one at column and row `origin` of
    /// the path's space, each below [`MAX_FILL_SIDE_PX`]: byte for byte what the whole mask holds
    /// there. An `origin` is taken from a point once it is in fixed point, where a `shift` would
    /// round points left of it or above it the other way.
    fn fill_part(
        &mut self,
        placed: Placed,
        origin: (u32, u32),
        mask: &mut [u8],
        draw: impl FnOnce(&mut Edges),
    ) {
        let Placed {
            width,
            height,
            shift,
            first_row,
            is_dense,
        } = placed;
        let (width_px, height_px) = (width as usize, height as usize);
        debug_assert!(width.max(height) <= MAX_FILL_SIDE_PX, "the mask is too big");
        debug_assert_eq!(mask.len(), width_px * height_px);
        if width == 0 || height == 0 {
            return;
        }
        #[cfg(test)]
        FILLS.with(|n| n.set(n.get() + 1));
        self.start(width_px, height_px, is_dense);
        let mut edges = Edges::new(self, (width, height), shift, origin);
        draw(&mut edges);
        edges.finish();
        let rows = mask.chunks_exact_mut(width_px);
        match (first_row, self.row_cells) {
            (FirstRow::Lowest, 0) => self.sweep(rows),
            (FirstRow::Highest, 0) => self.sweep(rows.rev()),
            (FirstRow::Lowest, _) => self.sweep_small(rows),
            (FirstRow::Highest, _) => self.sweep_small(rows.rev()),
        }
        self.end();
    }

    /// Makes the grid ready for a mask of `width` x `height`, dense where it is small or not.
    fn start(&mut self, width: usize, height: usize, is_dense: bool) {
        if self.filling {
            self.wipe();
        }
        self.filling = true;
        // One column more than the pixels: the first is for what lies left of the mask, whose
        // cover reaches every pixel of the row.
        self.row_cells = 0;
        if is_dense && is_small(width, height) {
            self.row_cells = width + 1;
            let tiles = (self.row_cells * height).div_ceil(TILE_PX * TILE_PX);
            self.tiles.grow(tiles, MAX_KEPT_TILES);
            return;
        }
        self.block_columns = (width + 1).div_ceil(BLOCK_PX);
        self.place_count = self.block_columns * height.div_ceil(TILE_PX);
        self.places.grow(self.place_count, self.place_count);
    }

    /// Ends a fill whose sweep zeroed every cell.
    fn end(&mut self) {
        // The zeros the sweep wrote are not removed as dead stores before a free.
        zeroize::optimization_barrier(&self.places[..]);
        zeroize::optimization_barrier(&self.blocks[..]);
        zeroize::optimization_barrier(&self.tiles[..]);
        self.used_blocks = 0;
        self.used_tiles = 0;
        self.filling = false;
    }

    /// Frees what is too large to keep from one glyph to the next. What draws many paths on one
    /// mask calls it after the last.
    pub(crate) fn free_large(&mut self) {
        self.places.free_large();
        self.blocks.free_large();
        self.tiles.free_large();
    }

    /// Adds to the cell at `column` (one more than the pixel's x) of `row`. The sums wrap, as
    /// zeno's do: only an outline that winds thousands of times around one pixel gets there.
    #[inline]
    fn add(&mut self, column: usize, row: usize, cover: i32, area: i32) {
        let cell = if self.row_cells > 0 {
            &mut self.tiles.as_flattened_mut()[row * self.row_cells + column]
        } else {
            self.tile_cell(column, row)
        };
        cell[0] = cell[0].wrapping_add(cover);
        cell[1] = cell[1].wrapping_add(area);
    }

    /// The cell at `column` of `row` of a mask in blocks, its block and its tile taken if they are
    /// not yet.
    #[inline]
    fn tile_cell(&mut self, column: usize, row: usize) -> &mut Cell {
        let place = row / TILE_PX * self.block_columns + column / BLOCK_PX;
        let block = match self.places[place] {
            0 => self.take_block(place),
            taken => taken as usize - 1,
        };
        let block = &mut self.blocks[block];
        let (row, column) = (row % TILE_PX, column % BLOCK_PX);
        block.added[row] |= 1 << column;
        let tile = &mut block.tiles[column / TILE_PX];
        if *tile == 0 {
            // At most every tile of every block taken.
            let most = self.place_count * TILE_PX;
            self.used_tiles += 1;
            // One that an earlier path of the same glyph took is there already.
            if self.used_tiles > self.tiles.len().max(MAX_KEPT_TILES) {
                self.allowance.pay(TILE_WORK);
            }
            self.tiles.grow(self.used_tiles, most);
            *tile = self.used_tiles as u32;
        }
        &mut self.tiles[*tile as usize - 1][row * TILE_PX + column % TILE_PX]
    }

    /// Takes the next block, which is all zeros, for `place`; returns its index.
    #[inline(never)]
    fn take_block(&mut self, place: usize) -> usize {
        let block = self.used_blocks;
        self.used_blocks += 1;
        self.blocks.grow(self.used_blocks, self.place_count);
        self.blocks[block].column = (place % self.block_columns) as u32;
        self.places[place] = self.used_blocks as u32;
        block
    }

    /// Writes the coverage of each row to `rows`, the grid's first row first, and zeroes the
    /// places, blocks and cells it reads, which are all that were set.
    fn sweep<'a>(&mut self, mut rows: impl Iterator<Item = &'a mut [u8]>) {
        let places = &mut self.places[..self.place_count];
        for places in places.chunks_exact_mut(self.block_columns) {
            let taken = gather(places);
            for (block_row, row) in rows.by_ref().take(TILE_PX).enumerate() {
                if !taken.is_empty() {
                    let blocks = taken.iter().map(|&place| &self.blocks[place as usize - 1]);
                    let inside = sweep_row(row, block_row, blocks, &mut self.tiles);
                    self.allowance.pay(inside as u64 / PIXELS_A_UNIT);
                }
            }
            for place in taken {
                self.blocks[std::mem::take(place) as usize - 1] = NO_BLOCK;
            }
        }
    }

    /// [`FillGrid::sweep`] for a mask with a cell for each pixel.
    fn sweep_small<'a>(&mut self, rows: impl Iterator<Item = &'a mut [u8]>) {
        let cells = self.tiles.as_flattened_mut();
        for (row, cells) in rows.zip(cells.chunks_exact_mut(self.row_cells)) {
            let inside = sweep_small_row(row, cells);
            self.allowance.pay(inside as u64 / PIXELS_A_UNIT);
        }
    }

    /// Zeroes the whole grid and frees it.
    pub(crate) fn wipe(&mut self) {
        self.places.wipe();
        self.blocks.wipe();
        self.tiles.wipe();
        self.used_blocks = 0;
        self.used_tiles = 0;
        self.filling = false;
        self.allowance = Allowance::ANY;
    }

    /// Whether a fill since the last wipe took a block: one of a mask in tiles.
    #[cfg(test)]
    pub(crate) fn has_blocks(&self) -> bool {
        !self.blocks.is_empty()
    }

    /// The bytes the grid holds.
    #[cfg(test)]
    pub(crate) fn held_bytes(&self) -> usize {
        self.places.held_bytes() + self.blocks.held_bytes() + self.tiles.held_bytes()
    }
}

/// A fill that unwound leaves the shape in the grid.
impl Drop for FillGrid {
    fn drop(&mut self) {
        if self.filling {
            self.wipe();
        }
    }
}

/// Whether a mask of `width` x `height` takes no more than [`MAX_KEPT_TILES`] tiles, so that each
/// of its pixels can have a cell in them. Its tiles cost nothing in either form.
fn is_small(width: usize, height: usize) -> bool {
    (width + 1).div_ceil(TILE_PX) * height.div_ceil(TILE_PX) <= MAX_KEPT_TILES
}

/// [`sweep_row`] for the cells of a whole row, the first of them left of the mask. The covers are
/// summed in one pass and turned to bytes in a second, which the compiler does for many pixels at
/// once. A pixel whose edges cancel out counts as one that no edge crosses.
#[inline]
fn sweep_small_row(row: &mut [u8], cells: &mut [Cell]) -> usize {
    let mut cover = 0i32;
    let mut inside = 0;
    for cell in &mut *cells {
        let [cell_cover, area] = *cell;
        inside += usize::from(cover != 0 && cell_cover == 0 && area == 0);
        cover = cover.wrapping_add(cell_cover.wrapping_mul(edges::ONE_PX * 2));
        cell[1] = cover.wrapping_sub(area);
    }
    for (px, cell) in row.iter_mut().zip(&cells[1..]) {
        *px = coverage(cell[1]);
    }
    cells.fill(NO_CELL);
    inside
}

/// Moves the places that have a block to the front of a row of `places`, in order, and leaves the
/// others zero; returns those with a block.
fn gather(places: &mut [u32]) -> &mut [u32] {
    let mut count = 0;
    for at in 0..places.len() {
        let place = std::mem::take(&mut places[at]);
        if place != 0 {
            places[count] = place;
            count += 1;
        }
    }
    &mut places[..count]
}

/// Writes one row's coverage to `row`, which is zero, from the cells of row `block_row` of
/// `blocks`, left to right; zeroes those cells. Returns how many pixels it wrote that no edge
/// crosses.
#[inline]
fn sweep_row<'a>(
    row: &mut [u8],
    block_row: usize,
    blocks: impl Iterator<Item = &'a Block>,
    tiles: &mut [Tile],
) -> usize {
    // Twice the area the edges so far cover of a whole pixel, and the first pixel not written.
    let mut cover = 0i32;
    let mut next = 0;
    let mut inside = 0;
    for block in blocks {
        let mut bits = block.added[block_row];
        while bits != 0 {
            let at = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            let tile = &mut tiles[block.tiles[at / TILE_PX] as usize - 1];
            let cell = &mut tile[block_row * TILE_PX + at % TILE_PX];
            let [cell_cover, area] = std::mem::replace(cell, NO_CELL);
            let column = block.column as usize * BLOCK_PX + at;
            // Column 0 is no pixel: it only adds to the cover.
            if column > 0 {
                inside += fill_run(&mut row[next..column - 1], cover);
            }
            cover = cover.wrapping_add(cell_cover.wrapping_mul(edges::ONE_PX * 2));
            if column > 0 {
                row[column - 1] = coverage(cover.wrapping_sub(area));
                next = column;
            }
        }
    }
    inside + fill_run(&mut row[next..], cover)
}

/// Writes the coverage of the pixels no edge crosses, which is one value, and returns how many it
/// wrote: none outside the shape.
#[inline]
fn fill_run(run: &mut [u8], cover: i32) -> usize {
    if cover == 0 || run.is_empty() {
        return 0;
    }
    run.fill(coverage(cover));
    run.len()
}

/// Twice an area in 24.8 fixed point, signed by its winding, as a coverage byte.
#[inline]
fn coverage(area: i32) -> u8 {
    let covered = area >> (edges::PX_BITS * 2 + 1 - 8);
    let covered = if covered < 0 { !covered } else { covered };
    covered.min(255) as u8
}

#[cfg(test)]
thread_local! {
    /// How many paths this thread filled.
    static FILLS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The paths this thread filled, for tests that a refused one is never walked.
#[cfg(test)]
pub(crate) fn fills() -> u64 {
    FILLS.with(std::cell::Cell::get)
}

#[cfg(test)]
mod tests;
