//! Where a list of regions has to be cut so that no copy command writes a texel twice.

use super::CopyRegion;

/// The cells along each side of the grid that the regions of one copy are looked up in.
const GRID_CELLS: usize = 32;

/// Ends the list of a cell.
const NO_ENTRY: u32 = u32::MAX;

/// The regions of one copy by the cells of the texture they reach, so that a page of hundreds of
/// glyphs is not compared pair by pair.
struct CopyGrid {
    /// The texels along a cell's side.
    cell_px: u32,
    /// For each cell, row by row, its newest entry.
    newest: [u32; GRID_CELLS * GRID_CELLS],
    /// A region's index and the entry before it in the same cell.
    entries: Vec<(u32, u32)>,
}

impl CopyGrid {
    fn new(side: u32) -> Self {
        CopyGrid {
            cell_px: side.div_ceil(GRID_CELLS as u32).max(1),
            newest: [NO_ENTRY; GRID_CELLS * GRID_CELLS],
            entries: Vec::new(),
        }
    }

    fn empty(&mut self) {
        self.newest.fill(NO_ENTRY);
        self.entries.clear();
    }

    /// The cells `region` reaches. It has an area and lies inside the texture.
    fn cells_of(&self, region: &CopyRegion<'_>) -> impl Iterator<Item = usize> + use<> {
        let cells = |from: u32, length: u32| {
            (from / self.cell_px) as usize..=((from + length - 1) / self.cell_px) as usize
        };
        let columns = cells(region.x, region.w);
        cells(region.y, region.h)
            .flat_map(move |row| columns.clone().map(move |column| row * GRID_CELLS + column))
    }

    /// Whether `region` shares a texel with one that was added.
    fn is_hit_by(&self, region: &CopyRegion<'_>, regions: &[CopyRegion<'_>]) -> bool {
        self.cells_of(region).any(|cell| {
            let mut entry = self.newest[cell];
            while entry != NO_ENTRY {
                let (index, before) = self.entries[entry as usize];
                if region.overlaps(&regions[index as usize]) {
                    return true;
                }
                entry = before;
            }
            false
        })
    }

    fn add(&mut self, index: usize, region: &CopyRegion<'_>) {
        for cell in self.cells_of(region) {
            let entry = self.entries.len() as u32;
            self.entries.push((index as u32, self.newest[cell]));
            self.newest[cell] = entry;
        }
    }
}

/// The indices at which `regions`, all inside a texture of `side`, are cut into copies: each
/// region that overlaps an earlier one of its copy starts the next copy.
pub(super) fn copy_cuts(regions: &[CopyRegion<'_>], side: u32) -> Vec<usize> {
    let mut cuts = Vec::new();
    if regions.len() < 2 {
        return cuts;
    }
    let mut grid = CopyGrid::new(side);
    for (index, region) in regions.iter().enumerate() {
        if grid.is_hit_by(region, regions) {
            cuts.push(index);
            grid.empty();
        }
        grid.add(index, region);
    }
    cuts
}
