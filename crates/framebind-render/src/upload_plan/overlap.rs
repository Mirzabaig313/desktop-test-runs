//! Cuts a list of regions so that no copy command writes a texel twice.

use super::CopyRegion;

/// Cells per side of the grid.
const GRID_CELLS: usize = 32;

/// Ends a cell's list.
const NO_ENTRY: u32 = u32::MAX;

/// The regions of one copy by grid cell, so that hundreds of glyphs are not compared in pairs.
struct CopyGrid {
    /// The side of a cell in texels.
    cell_px: u32,
    /// The newest entry of each cell, row by row.
    newest: [u32; GRID_CELLS * GRID_CELLS],
    /// The index of a region, and the previous entry of the cell.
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

    /// `region` must not be empty and must lie inside the texture.
    fn cells_of(&self, region: &CopyRegion<'_>) -> impl Iterator<Item = usize> + use<> {
        let cells = |from: u32, length: u32| {
            (from / self.cell_px) as usize..=((from + length - 1) / self.cell_px) as usize
        };
        let columns = cells(region.x, region.w);
        cells(region.y, region.h)
            .flat_map(move |row| columns.clone().map(move |column| row * GRID_CELLS + column))
    }

    /// Whether `region` shares a texel with one already added.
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

/// The indices where a new copy starts: each region that overlaps an earlier one of its copy.
/// `side` is the side of the texture that holds them all.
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
