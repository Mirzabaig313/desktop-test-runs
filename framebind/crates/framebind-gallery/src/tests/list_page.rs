//! The List page's Soft tree. The device scripts rely on the row names "Row N".

use accesskit::{Action, NodeId, Role, TreeUpdate};
use framebind_core::testing::{self, AppCounts};
use framebind_core::{BackEvent, Key, KeyEvent, Modifiers, PointerPhase};
use framebind_render::color::to_linear_premul;
use framebind_widgets::{default_theme, list_row_height};

use super::accessibility::{act, has_node, says, tree};
use super::home_page::ops_until_rest;
use super::support::{long_press_row, row_box, swipe_delete};
use super::{H, Phone, SCALE, W, node_box, phone, quads};
use crate::list;
use crate::list_data::Filter;

/// The page's index among the pages.
const LIST: usize = 0;

/// The heap operations of a tap on a chip, from the touch down to the settled frame.
const CHIP_OPS: u64 = 8_531;
/// The heap operations of the second key typed in the search field, to the settled frame. The rows
/// are kept in `std` hash maps with a random order, so the count moves a little from run to run.
/// `list_data.rs` has the exact cost of the filter.
const KEY_OPS: u64 = 8_410;
/// How far a run may be from [`KEY_OPS`]. A search that formatted each title would add at least
/// 10,000.
const KEY_OPS_SLACK: u64 = 6;

#[derive(Debug)]
struct Row {
    id: NodeId,
    role: Role,
    title: String,
    value: Option<String>,
    selected: Option<bool>,
}

fn list_phone() -> Phone {
    let mut p = phone();
    p.open(LIST);
    p.settle();
    p
}

/// The nodes named "Row N". A snackbar's "Row N deleted" is not a row.
fn rows_in(u: &TreeUpdate) -> Vec<Row> {
    u.nodes
        .iter()
        .filter(|(_, n)| {
            n.label()
                .is_some_and(|l| l.starts_with("Row ") && !l.ends_with(" deleted"))
        })
        .map(|(id, n)| Row {
            id: *id,
            role: n.role(),
            title: n.label().unwrap_or_default().to_owned(),
            value: n.value().map(str::to_owned),
            selected: n.is_selected(),
        })
        .collect()
}

fn rows(p: &mut Phone) -> Vec<Row> {
    rows_in(&tree(&mut p.app))
}

fn titles(p: &mut Phone) -> Vec<String> {
    rows(p).into_iter().map(|r| r.title).collect()
}

/// Exactly one node may carry the title, and it is a list item.
fn row(p: &mut Phone, title: &str) -> Row {
    let mut found: Vec<Row> = rows(p).into_iter().filter(|r| r.title == title).collect();
    assert_eq!(found.len(), 1, "one node named {title}");
    let row = found.remove(0);
    assert_eq!(row.role, Role::ListItem, "{title} is a list item");
    row
}

fn list_len(p: &mut Phone) -> usize {
    let u = tree(&mut p.app);
    let lists: Vec<_> = u
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::List)
        .collect();
    assert_eq!(lists.len(), 1, "one list on the page");
    lists[0].1.size_of_set().expect("the list says its size")
}

fn is_selected(p: &mut Phone, title: &str) -> Option<bool> {
    row(p, title).selected
}

fn focus_search(p: &mut Phone) {
    let field = node_box(p, Role::TextInput, "Search rows");
    p.tap(field);
    p.settle();
}

fn key(p: &mut Phone, c: char) {
    let key = KeyEvent::new(Key::Char(c), Modifiers::default());
    p.app.key_event(key.with_soft(true));
    p.frame();
}

fn search(p: &mut Phone, text: &str) {
    focus_search(p);
    text.chars().for_each(|c| key(p, c));
    p.settle();
}

fn choose(p: &mut Phone, chip: &str) {
    let b = node_box(p, Role::Button, chip);
    p.tap(b);
    p.settle();
}

fn tap_row(p: &mut Phone, title: &str) {
    let b = row_box(p, title);
    p.tap(b);
    p.settle();
}

/// The numbers whose title contains `needle`, found by formatting each title, which the page must
/// not do.
fn ids_with(needle: &str, keep: impl Fn(u32) -> bool) -> Vec<u32> {
    (1..=10_000_u32)
        .filter(|id| keep(*id) && format!("row {id}").contains(needle))
        .collect()
}

#[test]
fn list_page_reads_bar_search_chips_and_rows() {
    let mut p = list_phone();
    let u = tree(&mut p.app);
    let names: Vec<(Role, String)> = u
        .nodes
        .iter()
        .filter(|(_, n)| {
            matches!(n.role(), Role::Heading | Role::Button | Role::TextInput)
                || n.label() == Some("Filter")
        })
        .filter_map(|(_, n)| Some((n.role(), n.label()?.to_owned())))
        .take(8)
        .collect();
    let strip = names[3].0;
    let want = [
        (Role::Button, "Back"),
        (Role::Heading, "List"),
        (Role::TextInput, "Search rows"),
        (strip, "Filter"),
        (Role::Button, "All"),
        (Role::Button, "Today"),
        (Role::Button, "Starred"),
        (Role::Button, "Archived"),
    ];
    let want: Vec<_> = want.into_iter().map(|(r, n)| (r, n.to_owned())).collect();
    assert_eq!(names, want);
    let all = u
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("All"))
        .expect("the All chip");
    assert_eq!(all.1.is_selected(), Some(true), "All is chosen at start");
}

#[test]
fn rows_carry_avatar_title_subtitle_and_time() {
    let mut p = list_phone();
    let first = row(&mut p, "Row 1");
    assert_eq!(first.value.as_deref(), Some("Item 1 of 10,000, 09:41"));
    let second = row(&mut p, "Row 2");
    assert_eq!(second.value.as_deref(), Some("Item 2 of 10,000, 09:34"));
    // The avatar is not a node of its own.
    let u = tree(&mut p.app);
    assert!(
        u.nodes
            .iter()
            .all(|(_, n)| n.label() != Some("AL") && n.value() != Some("AL")),
        "the initials are not read out"
    );
}

#[test]
fn search_filters_rows_by_title() {
    let mut p = list_phone();
    search(&mut p, "12");
    let want = ids_with("12", |_| true);
    assert_eq!(list_len(&mut p), want.len());
    let shown = titles(&mut p);
    assert_eq!(&shown[..3], ["Row 12", "Row 112", "Row 120"]);
    assert!(shown.iter().all(|t| t.contains("12")), "{shown:?}");
    // Every title contains the word, in any case.
    for _ in 0..2 {
        p.app
            .key_event(KeyEvent::new(Key::Backspace, Modifiers::default()));
        p.frame();
    }
    p.settle();
    assert_eq!(list_len(&mut p), 10_000);
    for c in "ROW 99".chars() {
        key(&mut p, c);
    }
    p.settle();
    assert_eq!(list_len(&mut p), ids_with("row 99", |_| true).len());
}

#[test]
fn chips_filter_today_starred_and_archived() {
    let mut p = list_phone();
    choose(&mut p, "Starred");
    assert_eq!(list_len(&mut p), 3_333, "every third row is starred");
    assert_eq!(&titles(&mut p)[..3], ["Row 3", "Row 6", "Row 9"]);
    choose(&mut p, "Archived");
    assert_eq!(list_len(&mut p), 2_000, "every fifth row is archived");
    assert_eq!(&titles(&mut p)[..3], ["Row 5", "Row 10", "Row 15"]);
    choose(&mut p, "Today");
    assert_eq!(list_len(&mut p), 84, "the rows of the first day");
    assert_eq!(&titles(&mut p)[..2], ["Row 1", "Row 2"]);
    choose(&mut p, "All");
    assert_eq!(list_len(&mut p), 10_000);
    let u = tree(&mut p.app);
    let chosen: Vec<_> = u
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Button && n.is_selected() == Some(true))
        .filter_map(|(_, n)| n.label())
        .filter(|label| Filter::ALL.iter().any(|f| f.label() == *label))
        .collect();
    assert_eq!(chosen, ["All"], "one chip is chosen");
}

#[test]
fn search_and_chip_combine() {
    let mut p = list_phone();
    choose(&mut p, "Starred");
    search(&mut p, "1");
    let want = ids_with("1", |id| id % 3 == 0);
    assert_eq!(list_len(&mut p), want.len());
    assert_eq!(&titles(&mut p)[..3], ["Row 12", "Row 15", "Row 18"]);
}

#[test]
fn clearing_search_shows_every_row() {
    let mut p = list_phone();
    search(&mut p, "12");
    assert!(list_len(&mut p) < 10_000);
    let clear = node_box(&mut p, Role::Button, "Clear search");
    p.tap(clear);
    p.settle();
    assert_eq!(list_len(&mut p), 10_000);
    assert_eq!(&titles(&mut p)[..2], ["Row 1", "Row 2"]);
}

#[test]
fn swipe_delete_shows_the_undo_snackbar() {
    let mut p = list_phone();
    swipe_delete(&mut p, "Row 1");
    assert!(!has_node(&mut p, Role::ListItem, "Row 1"), "Row 1 went");
    assert_eq!(list_len(&mut p), 9_999);
    assert!(says(&mut p, "Row 1 deleted"), "the snackbar says so");
    assert!(has_node(&mut p, Role::Button, "Undo"), "and offers Undo");
    assert_eq!(&titles(&mut p)[..2], ["Row 2", "Row 3"]);
}

#[test]
fn undo_puts_the_row_back_in_place() {
    let mut p = list_phone();
    let before: Vec<_> = ["Row 1", "Row 2", "Row 3"]
        .into_iter()
        .map(|t| row_box(&mut p, t))
        .collect();
    swipe_delete(&mut p, "Row 2");
    assert_eq!(&titles(&mut p)[..2], ["Row 1", "Row 3"]);
    let undo = node_box(&mut p, Role::Button, "Undo");
    p.tap(undo);
    p.settle();
    assert_eq!(
        &titles(&mut p)[..3],
        ["Row 1", "Row 2", "Row 3"],
        "back between its neighbours"
    );
    for (title, was) in ["Row 1", "Row 2", "Row 3"].into_iter().zip(&before) {
        let now = row_box(&mut p, title);
        assert!(
            (now[1] - was[1]).abs() < 0.5 && now[3] == was[3],
            "{title} is where it was: {now:?} against {was:?}"
        );
    }
    assert!(
        !has_node(&mut p, Role::Button, "Undo"),
        "the snackbar closes with the tap"
    );
}

#[test]
fn undo_brings_back_only_its_own_row() {
    let mut p = list_phone();
    swipe_delete(&mut p, "Row 2");
    // A second delete replaces the snackbar, and its Undo brings back the second row.
    swipe_delete(&mut p, "Row 3");
    assert_eq!(&titles(&mut p)[..2], ["Row 1", "Row 4"]);
    let undo = node_box(&mut p, Role::Button, "Undo");
    p.tap(undo);
    p.settle();
    assert_eq!(
        &titles(&mut p)[..3],
        ["Row 1", "Row 3", "Row 4"],
        "only Row 3 came back"
    );
}

#[test]
fn delete_does_not_archive_the_row() {
    let mut p = list_phone();
    swipe_delete(&mut p, "Row 1");
    choose(&mut p, "Archived");
    assert_eq!(list_len(&mut p), 2_000, "Row 1 was not archived");
    // A row deleted under one filter is gone from all.
    swipe_delete(&mut p, "Row 5");
    assert_eq!(list_len(&mut p), 1_999);
    choose(&mut p, "All");
    assert_eq!(list_len(&mut p), 9_998);
    assert!(!titles(&mut p).contains(&"Row 5".to_owned()));
}

#[test]
fn long_press_selects_and_tap_toggles() {
    let mut p = list_phone();
    assert_eq!(
        is_selected(&mut p, "Row 2"),
        Some(false),
        "a row says it is not selected"
    );
    tap_row(&mut p, "Row 1");
    assert_eq!(is_selected(&mut p, "Row 1"), Some(false));
    long_press_row(&mut p, "Row 2");
    assert_eq!(is_selected(&mut p, "Row 2"), Some(true));
    tap_row(&mut p, "Row 3");
    assert_eq!(is_selected(&mut p, "Row 3"), Some(true));
    assert_eq!(is_selected(&mut p, "Row 2"), Some(true));
    tap_row(&mut p, "Row 2");
    assert_eq!(is_selected(&mut p, "Row 2"), Some(false));
    tap_row(&mut p, "Row 3");
    assert_eq!(is_selected(&mut p, "Row 3"), Some(false));
    // The last selected row was deselected, so a tap selects nothing again.
    tap_row(&mut p, "Row 1");
    assert_eq!(is_selected(&mut p, "Row 1"), Some(false));
}

#[test]
fn enter_and_an_accessibility_click_toggle_the_selection() {
    let mut p = list_phone();
    let r = row(&mut p, "Row 2");
    assert!(act(&mut p.app, r.id, Action::Focus));
    p.app
        .key_event(KeyEvent::new(Key::Enter, Modifiers::default()));
    p.settle();
    assert_eq!(is_selected(&mut p, "Row 2"), Some(true), "Enter selects");
    let r = row(&mut p, "Row 3");
    assert!(act(&mut p.app, r.id, Action::Click));
    p.settle();
    assert_eq!(
        is_selected(&mut p, "Row 3"),
        Some(true),
        "a click selects too"
    );
    p.app
        .key_event(KeyEvent::new(Key::Char(' '), Modifiers::default()));
    // Space toggles the row with the focus, Row 2 or Row 3, so one of the two is off now.
    p.settle();
    let on = [is_selected(&mut p, "Row 2"), is_selected(&mut p, "Row 3")];
    assert_eq!(on.iter().filter(|s| **s == Some(true)).count(), 1, "{on:?}");
}

#[test]
fn back_clears_the_selection_first() {
    let mut p = list_phone();
    long_press_row(&mut p, "Row 2");
    tap_row(&mut p, "Row 3");
    assert!(p.app.back(BackEvent::Invoked), "back is handled");
    p.settle();
    assert_eq!(p.depth(), 2, "the page stays");
    assert_eq!(is_selected(&mut p, "Row 2"), Some(false));
    assert_eq!(is_selected(&mut p, "Row 3"), Some(false));
    assert!(p.app.back(BackEvent::Invoked), "the next back pops");
    p.settle();
    assert_eq!(p.depth(), 1);
}

/// How far the time ends from the row's right edge, in dp. It is the right-most muted text.
fn time_gap_dp(p: &mut Phone, title: &str) -> f32 {
    let b = row_box(p, title);
    let scene = p.settle();
    let muted = to_linear_premul(default_theme(false).colors.on_surface_muted);
    let end = testing::instances(&scene)
        .glyphs
        .iter()
        .filter(|g| g.color == muted && g.bounds[1] >= b[1] && g.bounds[1] <= b[1] + b[3])
        .map(|g| g.bounds[0] + g.bounds[2])
        .fold(f32::MIN, f32::max);
    (b[0] + b[2] - end) / SCALE
}

#[test]
fn a_selected_row_keeps_no_room_for_an_end_check() {
    let mut p = list_phone();
    let at_rest = time_gap_dp(&mut p, "Row 3");
    long_press_row(&mut p, "Row 2");
    // The avatar shows the selection, so the time stays at the row's padding. The digits differ, so
    // the gaps agree only to within a side bearing.
    for title in ["Row 2", "Row 3"] {
        let gap = time_gap_dp(&mut p, title);
        assert!(
            (gap - at_rest).abs() < 1.0,
            "{title}: {gap} dp, not {at_rest}"
        );
    }
    assert!(at_rest < 24.0, "{at_rest} dp: no room is kept for a check");
}

#[test]
fn back_arrow_clears_the_selection_first() {
    let mut p = list_phone();
    long_press_row(&mut p, "Row 2");
    tap_row(&mut p, "Row 3");
    let back = node_box(&mut p, Role::Button, "Back");
    p.tap(back);
    p.settle();
    assert_eq!(p.depth(), 2, "the page stays");
    assert_eq!(is_selected(&mut p, "Row 2"), Some(false));
    assert_eq!(is_selected(&mut p, "Row 3"), Some(false));
    let back = node_box(&mut p, Role::Button, "Back");
    p.tap(back);
    p.settle();
    assert_eq!(p.depth(), 1, "the next press pops");
}

#[test]
fn a_deleted_row_leaves_the_selection() {
    let mut p = list_phone();
    long_press_row(&mut p, "Row 1");
    swipe_delete(&mut p, "Row 1");
    tap_row(&mut p, "Row 2");
    assert_eq!(is_selected(&mut p, "Row 2"), Some(false));
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    assert_eq!(p.depth(), 1, "no selection was left to clear");
}

#[test]
fn each_row_offers_delete_to_accessibility() {
    let mut p = list_phone();
    let u = tree(&mut p.app);
    let deletes: Vec<_> = u
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Button && n.label() == Some("Delete"))
        .map(|(id, _)| *id)
        .collect();
    let shown = rows_in(&u).len();
    assert!(shown > 3, "{shown} rows show");
    assert_eq!(deletes.len(), shown, "one Delete per row");
    assert!(act(&mut p.app, deletes[0], Action::Click));
    p.settle();
    assert_eq!(list_len(&mut p), 9_999);
    assert!(says(&mut p, "Row 1 deleted"));
}

#[test]
fn swipe_red_shows_only_where_uncovered() {
    let mut p = list_phone();
    let danger = default_theme(false).colors.danger;
    let slot = row_box(&mut p, "Row 1");
    let y = slot[1] + slot[3] / 2.0;
    let rest = p.settle();
    assert!(quads(&rest, danger).is_empty(), "no red at rest");
    // Held part way to the delete edge, then to the other side, where the row only resists.
    for to in [200.0_f32, -100.0] {
        p.touch(PointerPhase::Down, 100.0 * SCALE, y, 1);
        p.touch(PointerPhase::Move, 110.0 * SCALE, y, 16);
        p.touch(PointerPhase::Move, (100.0 + to) * SCALE, y, 16);
        let held = p.frame().expect("the row moved");
        let red = quads(&held, danger);
        assert_eq!(red.len(), 1, "{to}: {red:?}");
        assert_eq!(
            (red[0][1], red[0][3]),
            (slot[1], slot[3]),
            "{to}: the row's height"
        );
        p.touch(PointerPhase::Cancel, (100.0 + to) * SCALE, y, 16);
        let rest = p.settle();
        assert!(quads(&rest, danger).is_empty(), "{to}: no red back at rest");
    }
    assert_eq!(list_len(&mut p), 10_000, "nothing was deleted");
}

#[test]
fn list_page_builds_bounded_rows() {
    let mut p = phone();
    p.settle();
    let home_elements = AppCounts::of(&p.app).live_elements;
    p.open(LIST);
    let state = list::probe().expect("the list page is built");
    assert_eq!(list_len(&mut p), 10_000);
    let rows = AppCounts::of(&p.app).live_elements - home_elements;
    assert!(
        rows < 700,
        "only the visible rows are built: {rows} elements"
    );
    // Fast flings down the list never build much more.
    let (x, h) = (W as f32 / 2.0, H as f32);
    for _ in 0..5 {
        p.drag((x, h * 0.8), (x, h * 0.3), 4, 8);
        for _ in 0..30 {
            p.frame();
            let live = AppCounts::of(&p.app).live_elements - home_elements;
            // A row is about 22 elements, and the list keeps 4 rows beyond each edge.
            assert!(
                live < rows + 120,
                "{live} elements while flinging, {rows} at the start"
            );
        }
    }
    let scrolled = p.app.update(|| state.offset.get_untracked());
    assert!(scrolled > 2_000.0, "the flings went far: {scrolled}");
    p.app
        .update(|| state.offset.set(5_000.0 * list::ROW_HEIGHT));
    p.settle();
    assert!(AppCounts::of(&p.app).live_elements - home_elements < rows + 120);
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    assert_eq!(AppCounts::of(&p.app).live_elements, home_elements);
}

#[test]
fn rows_start_at_the_same_edge() {
    let mut p = list_phone();
    let first = row_box(&mut p, "Row 1");
    let scene = p.settle();
    let band = first[3];
    let mut lefts: Vec<f32> = Vec::new();
    for n in 0..4 {
        let (top, bottom) = (first[1] + band * n as f32, first[1] + band * (n + 1) as f32);
        let left = testing::instances(&scene)
            .glyphs
            .iter()
            .filter_map(|g| super::visible(g.bounds, g.clip))
            .filter(|b| b[1] >= top && b[1] + b[3] <= bottom)
            .map(|b| b[0])
            .fold(f32::MAX, f32::min);
        lefts.push(left);
    }
    let (lo, hi) = lefts
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), &x| (lo.min(x), hi.max(x)));
    // Side bearings differ by a pixel or two. A step of 4 dp would be 11 px.
    assert!(hi - lo < 4.0, "the rows' first glyphs start at {lefts:?}");
}

#[test]
fn row_height_follows_font_scale() {
    let mut p = list_phone();
    let pitch = |p: &mut Phone| {
        let (a, b) = (row_box(p, "Row 1"), row_box(p, "Row 2"));
        (b[1] - a[1]) / SCALE
    };
    let at = |scale: f32| list_row_height(&default_theme(false), scale, 2);
    assert!((pitch(&mut p) - at(1.0)).abs() < 0.01, "{}", pitch(&mut p));
    assert_eq!(at(1.0), list::ROW_HEIGHT, "68 dp at Soft Touch");
    p.app.set_font_scale(2.0);
    p.settle();
    assert!(at(2.0) > list::ROW_HEIGHT);
    assert!((pitch(&mut p) - at(2.0)).abs() < 0.01, "{}", pitch(&mut p));
    assert_eq!(&titles(&mut p)[..1], ["Row 1"], "the first row stays");
}

#[test]
fn list_page_at_rest_wants_no_frame() {
    let mut p = list_phone();
    assert!(p.frame().is_none(), "at rest");
    long_press_row(&mut p, "Row 2");
    assert!(p.frame().is_none(), "with a row selected");
    swipe_delete(&mut p, "Row 4");
    // The snackbar's timer runs for 10 s.
    p.settle();
    assert!(p.frame().is_none(), "after the snackbar went");
}

#[test]
fn the_bar_goes_while_search_has_focus() {
    let mut p = list_phone();
    assert!(has_node(&mut p, Role::Tab, "Home"), "the bar shows");
    focus_search(&mut p);
    assert!(
        has_node(&mut p, Role::Tab, "Home"),
        "the focus alone keeps the bar: no keyboard inset yet"
    );
    p.keyboard(300.0);
    p.settle();
    assert!(
        !has_node(&mut p, Role::Tab, "Home"),
        "the bar goes under the keyboard"
    );
}

#[test]
fn filter_change_costs_its_pinned_count() {
    let mut p = list_phone();
    let starred = node_box(&mut p, Role::Button, "Starred");
    let ops = ops_until_rest(&mut p, |p| p.tap(starred));
    assert_eq!(ops, CHIP_OPS, "a tap on the Starred chip");
    choose(&mut p, "All");
    focus_search(&mut p);
    // The host sends the keyboard's height, and the tab bar goes.
    p.keyboard(300.0);
    key(&mut p, '1');
    p.settle();
    let ops = ops_until_rest(&mut p, |p| {
        let key = KeyEvent::new(Key::Char('2'), Modifiers::default());
        p.app.key_event(key.with_soft(true));
    });
    assert!(
        ops.abs_diff(KEY_OPS) <= KEY_OPS_SLACK,
        "the second key in the search field made {ops} heap operations, not about {KEY_OPS}"
    );
}

#[test]
fn scripts_markers_are_row_titles() {
    let mut p = list_phone();
    // `compare.sh` and `battery-ab-device.sh` find these rows by their labels, so each must be on
    // screen once.
    for title in ["Row 1", "Row 3", "Row 4"] {
        let b = row_box(&mut p, title);
        assert!(
            b[1] >= 0.0 && b[1] + b[3] <= H as f32,
            "{title} shows whole: {b:?}"
        );
    }
    let script = include_str!("../../../../scripts/battery-ab-device.sh");
    let marker = script
        .lines()
        .find_map(|l| l.strip_prefix("LIST_MARKER='"))
        .and_then(|l| l.strip_suffix('\''))
        .expect("the script names its marker");
    assert_eq!(
        marker, "=\"Row 1[\",]",
        "the marker is Row 1's label, alone or followed by a comma"
    );
    let compare = include_str!("../../../../scripts/compare.sh");
    for title in ["Row 3", "Row 4"] {
        assert!(
            compare.contains(&format!("\"{title}\"")),
            "compare.sh reads {title}"
        );
    }
}
