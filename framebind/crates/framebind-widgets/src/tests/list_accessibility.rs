//! What accessibility services see of a measured list of a million rows: the rows that show, the
//! list's whole size, and pages that bring in the next rows.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use accesskit::{Action, NodeId, Role, TreeUpdate};
use framebind_core::{App, BuildCx, Dimension, LayoutStyle, View, on_cleanup};

use super::accessibility::{act, all, only, tree};
use super::painter;
use crate::{ScrollHandle, virtual_list};

const MS: i64 = 1_000_000;
/// The rows of the list. Their estimate is at most 8 dp: the content is at most `MAX_DP`
/// (8,388,608 dp) tall, and a taller estimate would cut some.
const ROWS: usize = 1_000_000;
const ESTIMATE_DP: f32 = 8.0;

/// Row `i` is 4, 8 or 12 dp tall: the estimate on average.
fn height(i: usize) -> f32 {
    4.0 + (i % 3) as f32 * 4.0
}

/// Row `i`, counted in `built` while it lives.
fn row(i: usize, built: Rc<Cell<usize>>) -> impl View {
    move |cx: &mut BuildCx| {
        built.set(built.get() + 1);
        on_cleanup(move || built.set(built.get() - 1));
        let r = cx.element();
        cx.bind_layout(r, move || LayoutStyle {
            height: Dimension::Dp(height(i)),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        r
    }
}

/// A 400 x 800 dp screen filled by the list, its first frame drawn, the count of its rows
/// built now, and its handle.
fn huge_list() -> (App, Rc<Cell<usize>>, ScrollHandle) {
    let built: Rc<Cell<usize>> = Rc::default();
    let handle: Rc<Cell<Option<ScrollHandle>>> = Rc::default();
    let (count, keep) = (built.clone(), handle.clone());
    let mut app = App::new(painter(), move || {
        let handle = ScrollHandle::new();
        keep.set(Some(handle));
        virtual_list(|| ROWS, ESTIMATE_DP, move |i| row(i, count.clone()))
            .measured()
            .handle(handle)
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("the first frame");
    (app, built, handle.get().expect("built"))
}

/// Each list item in the tree, by its node and its position.
fn items(u: &TreeUpdate) -> Vec<(NodeId, usize)> {
    all(u, Role::ListItem)
        .into_iter()
        .map(|(id, n)| (id, n.position_in_set().expect("a position")))
        .collect()
}

/// The list's node, its scroll position and the end of its range.
fn scrolled(u: &TreeUpdate) -> (NodeId, f64, f64) {
    let (id, list) = only(u, Role::List);
    let at = list.scroll_y().expect("a position");
    (id, at, list.scroll_y_max().expect("a range"))
}

#[test]
fn huge_list_tree_holds_only_built_rows() {
    let (mut app, built, _) = huge_list();
    let u = tree(&mut app);
    // Rows of 4, 8 and 12 dp: 100 of them in 800 dp, and 4 built below, which are culled.
    let shown = items(&u);
    assert!((100..=101).contains(&shown.len()), "{} items", shown.len());
    assert_eq!(built.get(), shown.len() + 4, "no other row is built");
    assert!(u.nodes.len() < 2 * shown.len() + 10, "{}", u.nodes.len());
}

#[test]
fn huge_list_tells_size_and_positions() {
    let (mut app, ..) = huge_list();
    let u = tree(&mut app);
    assert_eq!(only(&u, Role::List).1.size_of_set(), Some(ROWS));
    let positions: Vec<usize> = items(&u).into_iter().map(|(_, i)| i).collect();
    let in_order: Vec<usize> = (0..positions.len()).collect();
    assert_eq!(positions, in_order);
    // The end of the range is the index's total less the viewport: each row measured at its
    // height, the rest at the estimate.
    let (_, at, end) = scrolled(&u);
    assert_eq!(at, 0.0);
    let content = ROWS as f64 * f64::from(ESTIMATE_DP);
    assert!((end - (content - 800.0)).abs() < 64.0, "{end}");
}

/// Pages forward and back, the last one back into rows never built: each builds the rows it brings in, keeps 48 dp of what showed, and is
/// told as the new position.
#[test]
fn huge_list_pages_build_the_next_rows() {
    let (mut app, _, handle) = huge_list();
    let mut ms = 2_000;
    let mut page = |app: &mut App, action| {
        let before = tree(app);
        let (list, at, _) = scrolled(&before);
        assert!(act(app, list, action), "{action:?}");
        ms += 16;
        while app.frame(ms * MS).is_some_and(|f| f.wants_next) {
            ms += 16;
        }
        let after = tree(app);
        let (_, now, _) = scrolled(&after);
        let (old, new) = (items(&before), items(&after));
        let shown: HashSet<usize> = old.iter().map(|&(_, i)| i).collect();
        let kept = new.iter().filter(|(_, i)| shown.contains(i)).count();
        assert!((5..=8).contains(&kept), "{action:?}: {kept} rows kept");
        assert!(new.len() >= 100, "{action:?}: the screen is full");
        (at, now, new[0].1, only(&after, Role::List).1.size_of_set())
    };
    let mut first = 0;
    for _ in 0..5 {
        let (at, now, row, size) = page(&mut app, Action::ScrollDown);
        assert_eq!(now - at, 752.0, "a viewport less 48 dp");
        assert!(row > first + 80, "row {row} after {first}");
        assert_eq!(size, Some(ROWS));
        first = row;
    }
    for _ in 0..5 {
        let (at, now, row, _) = page(&mut app, Action::ScrollUp);
        assert_eq!(at - now, 752.0);
        assert!(row < first);
        first = row;
    }
    assert_eq!(first, 0, "back at the top");
    // Half-way down, over rows no scroll built.
    app.update(|| handle.jump_to_row(500_000));
    app.frame(1_000 * MS);
    let (_, _, row, _) = page(&mut app, Action::ScrollUp);
    assert!((499_880..499_920).contains(&row), "row {row}");
    let rows = items(&tree(&mut app));
    assert!(rows.iter().any(|&(_, i)| i == 500_000), "the row it left");
}
