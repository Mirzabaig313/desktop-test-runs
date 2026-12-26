//! The Grid screen: 10,000 square tiles in three columns; and the fixed grid of six tiles on the
//! Lists page. Boxes are read from the tree of the same run.

use accesskit::{Role, TreeUpdate};
use framebind_core::BackEvent;

use super::super::accessibility::{one, tree};
use super::super::{FRAME_NS, Phone, W, node_box, phone};
use crate::Page;

/// The row of the Lists page, and the bar's title of the screen it opens.
const LABEL: &str = "Grid";
/// The space between two tiles, in dp.
const GAP_DP: f32 = 2.0;

/// A box in dp as the tree gives it: `[x, y, w, h]`.
type DpBox = [f32; 4];

fn boxed(r: accesskit::Rect) -> DpBox {
    [r.x0, r.y0, r.width(), r.height()].map(|v| v as f32)
}

/// Opens the screen from the Lists page, settled.
fn grid_phone() -> Phone {
    let mut p = phone();
    p.open(Page::Lists.index());
    let row = node_box(&mut p, Role::ListItem, LABEL);
    p.tap(row);
    p.settle();
    p
}

/// The cells in the tree, by position.
fn cells(u: &TreeUpdate) -> Vec<(usize, DpBox)> {
    u.nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::ListItem)
        .filter_map(|(_, n)| Some((n.position_in_set()?, boxed(n.bounds()?))))
        .collect()
}

/// The box of the text `words`.
fn text_box(u: &TreeUpdate, words: &str) -> Option<DpBox> {
    u.nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Label && n.value() == Some(words))
        .and_then(|(_, n)| n.bounds())
        .map(boxed)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.1
}

#[test]
fn grid_screen_shows_three_square_columns() {
    let mut p = grid_phone();
    assert_eq!(p.depth(), 3, "pushed over the Lists page");
    let u = tree(&mut p.app);
    one(&u, Role::Heading, LABEL);
    let grid = u
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::List && n.size_of_set() == Some(10_000));
    let top = boxed(grid.expect("the grid").1.bounds().expect("a box"))[1];
    let side = (W as f32 / p.scale - 2.0 * GAP_DP) / 3.0;
    let cells = cells(&u);
    assert!(cells.len() >= 12, "{} cells show", cells.len());
    for &(i, [x, y, w, h]) in cells.iter().take(6) {
        assert!(near(w, side) && near(h, side), "cell {i} is {w} by {h}");
        assert!(near(x, (i % 3) as f32 * (side + GAP_DP)), "cell {i} at {x}");
        let row = (i / 3) as f32;
        assert!(near(y, top + row * (side + GAP_DP)), "cell {i} at {y}");
    }
    // The label is in the middle of its tile.
    let [x, y, w, h] = cells[4].1;
    let label = text_box(&u, "Tile 5").expect("tile 5");
    assert!(near(label[0] + label[2] / 2.0, x + w / 2.0), "{label:?}");
    assert!(near(label[1] + label[3] / 2.0, y + h / 2.0), "{label:?}");
    // At rest, and Back pops it.
    p.now += FRAME_NS;
    assert!(p.app.frame(p.now).is_none(), "a frame at rest");
    assert_eq!(p.app.next_deadline_ns(), None);
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    assert_eq!(p.depth(), 2);
}

#[test]
fn lists_page_shows_six_fixed_tiles() {
    let mut p = phone();
    p.open(Page::Lists.index());
    let u = tree(&mut p.app);
    one(&u, Role::GenericContainer, "Fixed grid");
    let tiles: Vec<DpBox> = (1..=6)
        .map(|n| text_box(&u, &format!("Tile {n}")).expect("the tile shows"))
        .collect();
    let middle = |b: DpBox| (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0);
    let ((x1, y1), (x2, y2)) = (middle(tiles[0]), middle(tiles[1]));
    let (x4, y4) = middle(tiles[3]);
    assert!(near(y1, y2) && near(x1, x4), "{tiles:?}");
    assert!(near(x2 - x1, y4 - y1), "square tiles: {tiles:?}");
    assert!(text_box(&u, "Tile 7").is_none());
}
