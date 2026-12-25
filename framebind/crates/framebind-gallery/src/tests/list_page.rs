//! The List page, the Soft tree: a search field, four filter chips and 10,000 rows, each with an
//! avatar, a title, a subtitle and a time; a swipe deletes a row and the snackbar's Undo puts it
//! back; a long press selects, and while a row is selected a tap toggles. The two points the
//! device scripts rely on are here too: the rows are named "Row N", and `LIST_MARKER` finds
//! "Row 1".

use accesskit::{Action, NodeId, Role, TreeUpdate};
use framebind_core::testing::{self, AppCounts};
use framebind_core::{BackEvent, Key, KeyEvent, Modifiers, PointerPhase};
use framebind_render::color::to_linear_premul;
use framebind_widgets::{default_theme, list_row_height};

use super::accessibility::{act, tree};
use super::home_page::ops_until_rest;
use super::{H, MS, Phone, SCALE, W, node_box, phone, quads};
use crate::list;
use crate::list_data::Filter;

/// The List row on the home screen.
const LIST: usize = 0;

/// A tap on a chip, from the touch down to the settled frame, in heap operations: the event,
/// the matching ids found again, the list keyed again and the frames that draw it. 13,108 before
/// a selected row dropped its end check: the rows with no check slot build fewer elements.
/// 12,964 on rustybuzz 0.20.1: 81 layouts and 31 shaped runs, 30 and 26 fewer operations each
/// on harfrust (2026-12-12). 9,728 before the page's root became the layout's keyed child, one
/// box and one keyed binding more (2026-12-14). 9,744 before each font kept its shape plans
/// (2026-12-15): the 31 shaped runs find their plans, 29 fewer each. 8,845 before a run's glyphs
/// went straight into the paragraph's list (2026-12-15): 2 fewer for each of the 31 runs.
/// 8,783 before each row and chip held its hover strength and handler (2026-12-16). 8,847 before
/// effect and memo reruns kept their lists' room (2026-12-17). 8,530 before the home screen under
/// the page had an eleventh row, the Desktop row (2026-12-19); which operation that row adds to
/// the tap was not traced.
const CHIP_OPS: u64 = 8_531;
/// The second key typed in the search field, from the key to the settled frame: the matching ids
/// found again against the text and the frames that draw it. Core's keyed children and the
/// virtual list keep their rows in `std` hash maps, whose order changes from one process to the
/// next, so the count moves by a few operations between runs (17,749 to 17,753 seen in ten; 17,996
/// to 18,000 before the rows lost their check slot); a tap on a chip did not move. The exact pin
/// of what the filter itself costs is in `list_data.rs`. 12,437 in five runs since the test plays
/// the soft keyboard (300 dp over the page's lower rows); before, the focus alone hid the bar and
/// the page ran down to the gesture inset. 9,349 in three runs on harfrust 0.16.2 (2026-12-12),
/// against 12,437 on rustybuzz 0.20.1: 83 layouts and 23 shaped runs, 30 and 26 fewer
/// operations each on harfrust. 9,367 since the page's root is the layout's keyed child, one box
/// and one keyed binding more (2026-12-14). 8,698 in three runs since each font keeps its shape
/// plans (2026-12-15): the 23 shaped runs find their plans, 29 fewer each. 8,652 in three runs
/// since a run's glyphs go straight into the paragraph's list (2026-12-15): 2 fewer a run.
/// 8,715 since each row and chip holds its hover strength and handler (2026-12-16), as the chip's pin.
/// 8,438 in three runs since effect and memo reruns keep their lists' room (2026-12-17), and
/// 8,410 in three runs since a signal's set reuses its box (2026-12-18).
const KEY_OPS: u64 = 8_410;
/// How far a run's count may be from [`KEY_OPS`]. A search that formatted each title would add
/// at least 10,000.
const KEY_OPS_SLACK: u64 = 6;

/// What the tree says about a row.
#[derive(Debug)]
struct Row {
    id: NodeId,
    role: Role,
    title: String,
    value: Option<String>,
    selected: Option<bool>,
}

/// A phone on the List page, settled.
fn list_phone() -> Phone {
    let mut p = phone();
    p.open(LIST);
    p.settle();
    p
}

/// The nodes named "Row N", in tree order. A snackbar's "Row N deleted" is not a row.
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

/// The titles of the rows the tree shows, in order.
fn titles(p: &mut Phone) -> Vec<String> {
    rows(p).into_iter().map(|r| r.title).collect()
}

/// The row named `title`: exactly one node carries each title, and it is a list item.
fn row(p: &mut Phone, title: &str) -> Row {
    let mut found: Vec<Row> = rows(p).into_iter().filter(|r| r.title == title).collect();
    assert_eq!(found.len(), 1, "one node named {title}");
    let row = found.remove(0);
    assert_eq!(row.role, Role::ListItem, "{title} is a list item");
    row
}

fn row_box(p: &mut Phone, title: &str) -> [f32; 4] {
    node_box(p, Role::ListItem, title)
}

/// How many rows the list holds, as its accessibility node says.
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

/// Whether the tree reads `text` out as a label or a value: a snackbar's message is a text.
fn says(p: &mut Phone, text: &str) -> bool {
    tree(&mut p.app)
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some(text) || n.value() == Some(text))
}

fn has(p: &mut Phone, role: Role, label: &str) -> bool {
    tree(&mut p.app)
        .nodes
        .iter()
        .any(|(_, n)| n.role() == role && n.label() == Some(label))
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
    p.app
        .key_event(KeyEvent::new(Key::Char(c), Modifiers::default()));
    p.frame();
}

/// Taps the search field and types `text`.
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

/// A swipe to the right across the row named `title`, as the old List page's test made it.
fn swipe_delete(p: &mut Phone, title: &str) {
    let b = row_box(p, title);
    let y = b[1] + b[3] / 2.0;
    p.drag((40.0 * SCALE, y), (360.0 * SCALE, y), 10, 16);
    p.settle();
}

/// A press on the row named `title`, held until the long press fires, then lifted.
fn long_press(p: &mut Phone, title: &str) {
    let b = row_box(p, title);
    let (x, y) = (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0);
    p.touch(PointerPhase::Down, x, y, 400);
    p.now += 500 * MS;
    p.app.frame(p.now);
    p.touch(PointerPhase::Up, x, y, 16);
    p.settle();
}

fn tap_row(p: &mut Phone, title: &str) {
    let b = row_box(p, title);
    p.tap(b);
    p.settle();
}

/// The numbers of 1 to 10,000 whose title "Row N" holds `needle`, found by formatting each, which
/// is what the page must not do.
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
    // The initials are drawn, not read: the avatar is not a node of its own.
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
    // Case does not matter, and the title is "Row N", so the word finds every row.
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
    assert!(!has(&mut p, Role::ListItem, "Row 1"), "Row 1 went");
    assert_eq!(list_len(&mut p), 9_999);
    assert!(says(&mut p, "Row 1 deleted"), "the snackbar says so");
    assert!(has(&mut p, Role::Button, "Undo"), "and offers Undo");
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
        !has(&mut p, Role::Button, "Undo"),
        "the snackbar closes with the tap"
    );
}

#[test]
fn undo_brings_back_only_its_own_row() {
    let mut p = list_phone();
    swipe_delete(&mut p, "Row 2");
    // A second delete replaces the snackbar: its Undo is the only one, and brings back its row.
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
    // A row that is archived, deleted there, is gone from every filter.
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
    // With nothing selected a tap selects nothing.
    tap_row(&mut p, "Row 1");
    assert_eq!(is_selected(&mut p, "Row 1"), Some(false));
    long_press(&mut p, "Row 2");
    assert_eq!(is_selected(&mut p, "Row 2"), Some(true));
    // Now a tap toggles, and a swipe-free list keeps both.
    tap_row(&mut p, "Row 3");
    assert_eq!(is_selected(&mut p, "Row 3"), Some(true));
    assert_eq!(is_selected(&mut p, "Row 2"), Some(true));
    tap_row(&mut p, "Row 2");
    assert_eq!(is_selected(&mut p, "Row 2"), Some(false));
    tap_row(&mut p, "Row 3");
    assert_eq!(is_selected(&mut p, "Row 3"), Some(false));
    // The last one went: a tap selects nothing again.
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
    // The focus is on Row 3 after the click's own focus move or stays on Row 2: Space toggles the
    // row that has it, so one of the two is off now.
    p.settle();
    let on = [is_selected(&mut p, "Row 2"), is_selected(&mut p, "Row 3")];
    assert_eq!(on.iter().filter(|s| **s == Some(true)).count(), 1, "{on:?}");
}

#[test]
fn back_clears_the_selection_first() {
    let mut p = list_phone();
    long_press(&mut p, "Row 2");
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

/// How far the time of the row named `title` ends from the row's right edge, in dp: the time is
/// the right-most muted text of the row (the subtitle is short).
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
    long_press(&mut p, "Row 2");
    // The row's end check and its room are gone: the avatar's check says it is selected, and
    // the time sits at the row's padding on every row, as it did before the row was selected.
    // The times differ in their digits, so the gaps agree to within a digit's side bearing.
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
    long_press(&mut p, "Row 2");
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
    long_press(&mut p, "Row 1");
    swipe_delete(&mut p, "Row 1");
    // Nothing is selected now: a tap selects nothing, and Back pops at once.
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
    // Held part way to the right (the delete edge), then to the left (it only resists there).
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
            // A row is about 22 elements and the list keeps 4 rows beyond each edge: the first fling
            // brings the rows above the top into range.
            assert!(
                live < rows + 120,
                "{live} elements while flinging, {rows} at the start"
            );
        }
    }
    let scrolled = p.app.update(|| state.offset.get_untracked());
    assert!(scrolled > 2_000.0, "the flings went far: {scrolled}");
    // A jump to the middle too.
    p.app
        .update(|| state.offset.set(5_000.0 * list::ROW_HEIGHT));
    p.settle();
    assert!(AppCounts::of(&p.app).live_elements - home_elements < rows + 120);
    // Popping frees the page: its rows, the list and the search.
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
    // Glyph side bearings differ by a pixel or two; a 4 dp step is 11 px.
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
    long_press(&mut p, "Row 2");
    assert!(p.frame().is_none(), "with a row selected");
    swipe_delete(&mut p, "Row 4");
    // The snackbar runs a timer of its own for 10 s and then rests.
    p.settle();
    assert!(p.frame().is_none(), "after the snackbar went");
}

#[test]
fn the_bar_goes_while_search_has_focus() {
    let mut p = list_phone();
    assert!(has(&mut p, Role::Tab, "Home"), "the bar shows");
    focus_search(&mut p);
    assert!(
        has(&mut p, Role::Tab, "Home"),
        "the focus alone keeps the bar: no keyboard inset yet"
    );
    p.keyboard(300.0);
    p.settle();
    assert!(
        !has(&mut p, Role::Tab, "Home"),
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
    // Typed on the soft keyboard: the host sends its height and the bar goes.
    p.keyboard(300.0);
    key(&mut p, '1');
    p.settle();
    let ops = ops_until_rest(&mut p, |p| {
        p.app
            .key_event(KeyEvent::new(Key::Char('2'), Modifiers::default()));
    });
    assert!(
        ops.abs_diff(KEY_OPS) <= KEY_OPS_SLACK,
        "the second key in the search field made {ops} heap operations, not about {KEY_OPS}"
    );
}

#[test]
fn scripts_markers_are_still_row_titles() {
    let mut p = list_phone();
    // `compare.sh` finds "Row 3" and "Row 4" by label, and `battery-ab-device.sh` looks for
    // Row 1's label in a UI dump, its title alone or its joined name ("Row 1, Item 1 of 10,000,
    // 09:41"): one node carries each title, and it is on screen.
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
