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

//! Fills a path into a mask of 8-bit coverage, for grey glyphs, colour glyphs and icons.
//!
//! The coverage is exact area coverage in 24.8 fixed point with the non-zero winding rule, and
//! matches zeno byte for byte. Each edge adds to every pixel it crosses how far it runs down that
//! pixel (`cover`) and twice the area between it and the pixel's left side (`area`). A sweep along
//! each row sums the covers from the left and subtracts the pixel's own area. zeno keeps a row's
//! cells in a linked list and walks it on every addition, which makes a dense outline take seconds.
//! Here each pixel has its own cell.
//!
//! A small grey mask has all its cells row by row. In any other mask, tiles of 8 x 8 cells, in
//! blocks of 8 tiles side by side, are taken only when an edge reaches them, and a bit per cell
//! tells the sweep where to go. The sweep zeroes each cell it reads, so the grid keeps no trace of
//! a shape.
//!
//! The work is counted in units of [`super::work`]: each line and pixel step before it is walked,
//! and each tile.

mod edges;
mod kept;

use zeno::Vector;

pub(crate) use edges::Edges;
use kept::Kept;

use super::work::Work;

/// The largest side of a mask, in px. A larger coordinate does not fit the fixed point of
/// [`edges`].
pub(crate) const MAX_FILL_SIDE_PX: u32 = 32_767;

/// Tiles kept between glyphs (32 KB), enough for a mask of 63 x 64 px.
const MAX_KEPT_TILES: usize = 64;

/// Blocks and places kept between glyphs (3.5 KB).
const MAX_KEPT_BLOCKS: usize = 32;

/// The pixels along a tile's side, and the tiles in a block.
const TILE_PX: usize = 8;

/// The width of a block. A row of it has one bit per pixel in a `u64`.
const BLOCK_PX: usize = TILE_PX * TILE_PX;

/// A pixel's `cover`, then its `area`.
type Cell = [i32; 2];

const NO_CELL: Cell = [0; 2];

/// The cells of [`TILE_PX`] x [`TILE_PX`] pixels, row by row.
type Tile = [Cell; TILE_PX * TILE_PX];

const NO_TILE: Tile = [NO_CELL; TILE_PX * TILE_PX];

/// Says where the cells of [`BLOCK_PX`] x [`TILE_PX`] pixels are.
#[derive(Clone, Copy, PartialEq)]
struct Block {
    /// For each row, a bit for each cell that was added to, the leftmost lowest.
    added: [u64; TILE_PX],
    /// For each tile, its index plus one, or 0 for none.
    tiles: [u32; TILE_PX],
    column: u32,
}

const NO_BLOCK: Block = Block {
    added: [0; TILE_PX],
    tiles: [0; TILE_PX],
    column: 0,
};

/// Cost of a line, in units of [`crate::raster::work`].
const LINE_WORK: u64 = 11;

/// Cost of a curve besides its lines.
const CURVE_WORK: u64 = 18;

/// Cost of a line's step into the next pixel.
const STEP_WORK: u64 = 5;

/// Cost of a tile past the kept ones, whose memory is allocated for each glyph.
const TILE_WORK: u64 = 90;

/// Pixels inside the shape per unit of work. They are written in runs.
const PIXELS_A_UNIT: u64 = 16;

/// How a path is laid on its mask.
#[derive(Clone, Copy)]
pub(crate) struct Placed {
    /// The mask's size in px, each side at most [`MAX_FILL_SIDE_PX`].
    pub width: u32,
    pub height: u32,
    /// Added to every point of the path.
    pub shift: Vector,
    pub first_row: FirstRow,
    /// Whether a small mask ([`is_small`]) has a cell for each pixel, as grey glyphs and icons use.
    /// Its sweep reads every cell at no charge, so this is not for colour glyphs, which can have
    /// thousands of fills with few edges.
    pub is_dense: bool,
}

/// Which row of the path's space the mask starts with.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FirstRow {
    /// The row at y = 0, for a path whose y points down.
    Lowest,
    /// The row at the mask's height less one, for a path whose y points up.
    Highest,
}

/// The grid a path is filled in. It is all zeros between fills. No `Debug`, because during a fill
/// it holds a glyph's shape.
pub(crate) struct FillGrid {
    /// For each place of a block, row by row, the block's index plus one, or 0 for none.
    places: Kept<u32>,
    /// Only the first `used_blocks` and `used_tiles` are taken.
    blocks: Kept<Block>,
    tiles: Kept<Tile>,
    used_blocks: usize,
    used_tiles: usize,
    /// The cells in a row of a dense mask, which lie in `tiles` row by row. 0 for a mask in blocks.
    row_cells: usize,
    /// Places in a row, and in all.
    block_columns: usize,
    place_count: usize,
    /// Still set after a fill that unwound, which leaves cells that are not zero.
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

    /// Takes `units` from what is left. Once there is too little it returns false and nothing is
    /// left.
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
    /// Fills a part of a larger mask (see [`FillGrid::fill_part`]) for what is left of `work`.
    /// Returns false when that is too little. `mask` then holds a part of the shape, which the
    /// caller wipes.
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

    /// Fills the path that `draw` draws into `mask`, which must be all zero, with no limit on the
    /// work.
    #[cfg(test)]
    pub(crate) fn fill(&mut self, placed: Placed, mask: &mut [u8], draw: impl FnOnce(&mut Edges)) {
        self.fill_part(placed, (0, 0), mask, draw);
    }

    /// Fills a part of a larger mask whose first pixel is at column and row `origin`, each below
    /// [`MAX_FILL_SIDE_PX`]. The bytes equal those of the whole mask. `origin` is subtracted in
    /// fixed point, because a `shift` would round points left of it or above it the other way.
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

    /// Makes the grid ready for a mask, dense when `is_dense` and the mask is small.
    fn start(&mut self, width: usize, height: usize, is_dense: bool) {
        if self.filling {
            self.wipe();
        }
        self.filling = true;
        // The extra first column collects what lies left of the mask, whose cover reaches every
        // pixel of the row.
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

    fn end(&mut self) {
        // Keeps the compiler from removing the sweep's zeros as dead stores before a free.
        zeroize::optimization_barrier(&self.places[..]);
        zeroize::optimization_barrier(&self.blocks[..]);
        zeroize::optimization_barrier(&self.tiles[..]);
        self.used_blocks = 0;
        self.used_tiles = 0;
        self.filling = false;
    }

    /// Frees what is too large to keep between glyphs. Call it after the last path of a mask.
    pub(crate) fn free_large(&mut self) {
        self.places.free_large();
        self.blocks.free_large();
        self.tiles.free_large();
    }

    /// Adds to the cell at `column` (the pixel's x plus one) of `row`. The sums wrap, as in zeno.
    /// Only an outline that winds thousands of times around a pixel gets there.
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

    /// The cell of a mask in blocks. Takes its block and tile when they are new.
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
            // Every tile of every block.
            let most = self.place_count * TILE_PX;
            self.used_tiles += 1;
            // A tile that an earlier path of the same glyph took is there already.
            if self.used_tiles > self.tiles.len().max(MAX_KEPT_TILES) {
                self.allowance.pay(TILE_WORK);
            }
            self.tiles.grow(self.used_tiles, most);
            *tile = self.used_tiles as u32;
        }
        &mut self.tiles[*tile as usize - 1][row * TILE_PX + column % TILE_PX]
    }

    /// Takes the next block for `place` and returns its index.
    #[inline(never)]
    fn take_block(&mut self, place: usize) -> usize {
        let block = self.used_blocks;
        self.used_blocks += 1;
        self.blocks.grow(self.used_blocks, self.place_count);
        self.blocks[block].column = (place % self.block_columns) as u32;
        self.places[place] = self.used_blocks as u32;
        block
    }

    /// Writes the coverage to `rows`, the grid's first row first, and zeroes every place, block and
    /// cell that was set.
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

    pub(crate) fn wipe(&mut self) {
        self.places.wipe();
        self.blocks.wipe();
        self.tiles.wipe();
        self.used_blocks = 0;
        self.used_tiles = 0;
        self.filling = false;
        self.allowance = Allowance::ANY;
    }

    /// Whether a fill since the last wipe took a block.
    #[cfg(test)]
    pub(crate) fn has_blocks(&self) -> bool {
        !self.blocks.is_empty()
    }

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

/// Whether the mask fits in [`MAX_KEPT_TILES`] tiles.
fn is_small(width: usize, height: usize) -> bool {
    (width + 1).div_ceil(TILE_PX) * height.div_ceil(TILE_PX) <= MAX_KEPT_TILES
}

/// [`sweep_row`] for a dense row, whose first cell is left of the mask. Two passes, because the
/// second vectorises. A pixel whose edges cancel out counts as not crossed.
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

/// Moves the places that have a block to the front, in order, zeroes the others and returns those
/// with a block.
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

/// Writes one row's coverage to `row`, which is zero, from row `block_row` of `blocks`, and zeroes
/// those cells. Returns how many pixels it wrote that no edge crosses.
#[inline]
fn sweep_row<'a>(
    row: &mut [u8],
    block_row: usize,
    blocks: impl Iterator<Item = &'a Block>,
    tiles: &mut [Tile],
) -> usize {
    // `cover` is twice the area the edges so far cover of a whole pixel, and `next` the first pixel
    // not written.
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
            // Column 0 lies left of the mask and only adds to the cover.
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

/// Writes the coverage of pixels that no edge crosses and returns how many it wrote, 0 outside the
/// shape.
#[inline]
fn fill_run(run: &mut [u8], cover: i32) -> usize {
    if cover == 0 || run.is_empty() {
        return 0;
    }
    run.fill(coverage(cover));
    run.len()
}

/// Turns twice an area in 24.8 fixed point, signed by its winding, into a coverage byte.
#[inline]
fn coverage(area: i32) -> u8 {
    let covered = area >> (edges::PX_BITS * 2 + 1 - 8);
    let covered = if covered < 0 { !covered } else { covered };
    covered.min(255) as u8
}

#[cfg(test)]
thread_local! {
    static FILLS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn fills() -> u64 {
    FILLS.with(std::cell::Cell::get)
}

#[cfg(test)]
mod tests;
