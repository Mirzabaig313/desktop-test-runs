//! The List page, the Glass tree: the rows in inset groups under time headers, one header a row
//! tall, over the model the Soft tree reads too; the swipe, the long press and Back as on Soft;
//! no search or chips; and rule 11 at rest, on a scroll and across a look or font change.

use accesskit::{Role, TreeUpdate};
use framebind_core::testing;
use framebind_core::{BackEvent, PointerPhase, Rgba};
use framebind_render::color::to_linear_premul;
use framebind_test::heap;
use framebind_widgets::{default_theme, list_row_height};

use super::accessibility::{act, tree};
use super::glass_pages::{phone_in, set_layout};
use super::home_page::filled_with;
use super::{H, MS, Phone, SCALE, node_box, phone};
use crate::{Layout, Page, list, list_glass};

/// The List row on the home screen.
const LIST: usize = 0;

/// The gallery in the Glass layout with the default look's tokens, on the List page.
fn glass_list() -> Phone {
    let mut p = phone_in(Layout::Glass, H);
    // The Glass home's rows are shorter than `Phone::open` looks for, so the page is pushed as
    // the List row's tap pushes it.
    let g = p.g;
    p.app.update(|| Page::List.open(g));
    p.settle();
    p
}

/// The headings and the rows the tree reads, in order: `"# Today"` for a header, `"Row 1"` for a
/// row. A snackbar's "Row N deleted" is not a row.
fn entries_in(u: &TreeUpdate) -> Vec<String> {
    u.nodes
        .iter()
        .filter_map(|(_, n)| {
            let label = n.label()?;
            match n.role() {
                Role::Heading if label != "List" => Some(format!("# {label}")),
                Role::ListItem if label.starts_with("Row ") => Some(label.to_owned()),
                _ => None,
            }
        })
        .collect()
}

fn entries(p: &mut Phone) -> Vec<String> {
    entries_in(&tree(&mut p.app))
}

fn has(p: &mut Phone, role: Role, label: &str) -> bool {
    tree(&mut p.app)
        .nodes
        .iter()
        .any(|(_, n)| n.role() == role && n.label() == Some(label))
}

fn says(p: &mut Phone, text: &str) -> bool {
    tree(&mut p.app)
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some(text) || n.value() == Some(text))
}

fn is_selected(p: &mut Phone, title: &str) -> Option<bool> {
    let u = tree(&mut p.app);
    let found: Vec<_> = u
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::ListItem && n.label() == Some(title))
        .collect();
    assert_eq!(found.len(), 1, "one row named {title}");
    found[0].1.is_selected()
}

fn row_box(p: &mut Phone, title: &str) -> [f32; 4] {
    node_box(p, Role::ListItem, title)
}

fn swipe_delete(p: &mut Phone, title: &str) {
    let b = row_box(p, title);
    let y = b[1] + b[3] / 2.0;
    p.drag((40.0 * SCALE, y), (360.0 * SCALE, y), 10, 16);
    p.settle();
}

fn long_press(p: &mut Phone, title: &str) {
    let b = row_box(p, title);
    let (x, y) = (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0);
    p.touch(PointerPhase::Down, x, y, 400);
    p.now += 500 * MS;
    p.app.frame(p.now);
    p.touch(PointerPhase::Up, x, y, 16);
    p.settle();
}

fn click(p: &mut Phone, role: Role, label: &str) {
    let u = tree(&mut p.app);
    let id = super::accessibility::one(&u, role, label);
    assert!(act(&mut p.app, id, accesskit::Action::Click), "{label}");
    p.settle();
}

/// The Glass list's own scroll offset.
fn glass_offset() -> framebind_core::Signal<f32> {
    list_glass::probe().expect("the Glass List is built")
}

/// The row and header height at the default look's `Touch` and font scale `scale`.
fn height(scale: f32) -> f32 {
    list_row_height(&default_theme(false), scale, 2)
}

/// Scrolls the Glass list so entry `index` is at the top.
fn scroll_to_entry(p: &mut Phone, index: usize) {
    let at = glass_offset();
    p.app.update(|| at.set(index as f32 * height(1.0)));
    p.settle();
}

/// Asserts that `want` follow each other in what the tree reads.
fn reads_in_a_row(p: &mut Phone, want: &[&str]) {
    let shown = entries(p);
    let start = shown
        .iter()
        .position(|e| e == want[0])
        .unwrap_or_else(|| panic!("{} in {shown:?}", want[0]));
    assert_eq!(shown[start..start + want.len()], *want, "{shown:?}");
}

#[test]
fn glass_list_groups_rows_under_time_headers() {
    let mut p = glass_list();
    let mut want = vec!["# Today".to_owned()];
    want.extend((1..=9).map(|id| format!("Row {id}")));
    let want: Vec<&str> = want.iter().map(String::as_str).collect();
    assert_eq!(
        entries(&mut p)[0],
        "# Today",
        "the list starts with a header"
    );
    reads_in_a_row(&mut p, &want);
    // Entry 10 is Earlier today's header, 86 Yesterday's and 292 Older's.
    scroll_to_entry(&mut p, 8);
    reads_in_a_row(&mut p, &["Row 9", "# Earlier today", "Row 10"]);
    scroll_to_entry(&mut p, 84);
    reads_in_a_row(&mut p, &["Row 84", "# Yesterday", "Row 85"]);
    scroll_to_entry(&mut p, 290);
    reads_in_a_row(&mut p, &["Row 289", "# Older", "Row 290"]);
}

#[test]
fn glass_list_has_no_search_or_chips() {
    let mut p = glass_list();
    assert!(has(&mut p, Role::ListItem, "Row 1"), "the page is built");
    let u = tree(&mut p.app);
    assert!(
        !u.nodes.iter().any(|(_, n)| n.role() == Role::TextInput),
        "no search field"
    );
    for chip in ["All", "Today", "Starred", "Archived"] {
        assert!(!has(&mut p, Role::Button, chip), "no {chip} chip");
    }
}

#[test]
fn glass_back_pops_the_page() {
    let mut p = glass_list();
    assert_eq!(p.depth(), 2);
    long_press(&mut p, "Row 2");
    click(&mut p, Role::Button, "Back");
    assert_eq!(p.depth(), 2, "the first Back clears the selection");
    assert_eq!(is_selected(&mut p, "Row 2"), Some(false));
    long_press(&mut p, "Row 2");
    assert!(p.app.back(BackEvent::Invoked), "system Back clears it too");
    p.settle();
    assert_eq!(p.depth(), 2);
    click(&mut p, Role::Button, "Back");
    assert_eq!(p.depth(), 1, "then Back pops");
}

#[test]
fn layout_switch_keeps_the_shared_state() {
    let mut p = phone();
    p.open(LIST);
    p.settle();
    long_press(&mut p, "Row 2");
    swipe_delete(&mut p, "Row 4");
    set_layout(&mut p, Layout::Glass);
    assert!(!has(&mut p, Role::ListItem, "Row 4"), "deleted in Soft");
    assert_eq!(is_selected(&mut p, "Row 2"), Some(true), "selected in Soft");
    long_press(&mut p, "Row 5");
    swipe_delete(&mut p, "Row 6");
    set_layout(&mut p, Layout::Soft);
    assert_eq!(
        is_selected(&mut p, "Row 5"),
        Some(true),
        "selected in Glass"
    );
    assert!(!has(&mut p, Role::ListItem, "Row 6"), "deleted in Glass");
    assert_eq!(list::builds(), 1, "one model for both trees");
    // One scroll offset too: the Glass tree opens where the Soft tree stands.
    let soft = list::probe().expect("the List page").offset;
    p.app.update(|| soft.set(50.0 * height(1.0)));
    p.settle();
    set_layout(&mut p, Layout::Glass);
    let glass = glass_offset();
    assert_eq!(
        p.app.update(|| glass.get_untracked()),
        50.0 * height(1.0),
        "the offset is the page's"
    );
}

#[test]
fn emptied_section_drops_its_header_until_undo() {
    let mut p = glass_list();
    let model = list::probe().expect("the List page").model;
    p.app.update(|| (1..=8).for_each(|id| _ = model.delete(id)));
    p.settle();
    let shown = entries(&mut p);
    assert_eq!(shown[..2], ["# Today", "Row 9"], "{shown:?}");
    swipe_delete(&mut p, "Row 9");
    let shown = entries(&mut p);
    assert_eq!(shown[..2], ["# Earlier today", "Row 10"], "{shown:?}");
    click(&mut p, Role::Button, "Undo");
    let shown = entries(&mut p);
    assert_eq!(
        shown[..3],
        ["# Today", "Row 9", "# Earlier today"],
        "{shown:?}"
    );
}

#[test]
fn glass_swipe_delete_shows_the_undo_snackbar() {
    let mut p = glass_list();
    swipe_delete(&mut p, "Row 3");
    assert!(says(&mut p, "Row 3 deleted"), "the snackbar shows");
    assert!(!has(&mut p, Role::ListItem, "Row 3"));
    click(&mut p, Role::Button, "Undo");
    let shown = entries(&mut p);
    assert_eq!(
        shown[3..5],
        ["Row 3", "Row 4"],
        "back in its place: {shown:?}"
    );
}

/// The quads in the row named `title`'s box, with their fills.
fn fills_in(p: &mut Phone, title: &str) -> Vec<[f32; 4]> {
    let b = row_box(p, title);
    let scene = p.settle();
    testing::instances(&scene)
        .quads
        .iter()
        .filter(|q| {
            let [x, y, w, h] = q.bounds;
            x >= b[0] - 0.5
                && y >= b[1] - 0.5
                && x + w <= b[0] + b[2] + 0.5
                && y + h <= b[1] + b[3] + 0.5
        })
        .map(|q| q.fill)
        .collect()
}

#[test]
fn a_selected_row_keeps_a_plain_avatar() {
    let mut p = glass_list();
    long_press(&mut p, "Row 2");
    assert_eq!(is_selected(&mut p, "Row 2"), Some(true));
    // The end check says the row is selected: the avatar keeps its rest disc.
    let accent = to_linear_premul(default_theme(false).colors.primary_fill);
    assert!(
        !fills_in(&mut p, "Row 2").contains(&accent),
        "no accent avatar in a selected Glass row"
    );
}

/// The corner radii of the group piece behind the row named `title`: the card fill's quad that
/// holds the row's middle.
fn group_radii(p: &mut Phone, title: &str) -> [f32; 4] {
    let b = row_box(p, title);
    let (cx, cy) = (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0);
    // The card material is a solid `Surface` in both looks.
    let card = to_linear_premul(default_theme(false).colors.surface);
    let scene = p.settle();
    let pieces: Vec<[f32; 4]> = testing::instances(&scene)
        .quads
        .iter()
        .filter(|q| q.fill == card)
        .filter(|q| {
            let [x, y, w, h] = q.bounds;
            x <= cx && cx <= x + w && y <= cy && cy <= y + h
        })
        .map(|q| q.radii)
        .collect();
    assert_eq!(pieces.len(), 1, "one group piece behind {title}");
    pieces[0]
}

#[test]
fn only_group_ends_take_the_group_radius() {
    let mut p = glass_list();
    let r = default_theme(false).levels.card.radius * SCALE;
    assert_eq!(
        group_radii(&mut p, "Row 1"),
        [r, r, 0.0, 0.0],
        "Today's first"
    );
    assert_eq!(group_radii(&mut p, "Row 5"), [0.0; 4], "a row between");
    assert_eq!(
        group_radii(&mut p, "Row 9"),
        [0.0, 0.0, r, r],
        "Today's last"
    );
    swipe_delete(&mut p, "Row 1");
    assert_eq!(
        group_radii(&mut p, "Row 2"),
        [r, r, 0.0, 0.0],
        "the new first"
    );
    scroll_to_entry(&mut p, 8);
    assert_eq!(
        group_radii(&mut p, "Row 10"),
        [r, r, 0.0, 0.0],
        "the next group"
    );
}

#[test]
fn headers_follow_font_scale_with_one_rebuild() {
    let mut p = glass_list();
    let at = glass_offset();
    // Older's header (entry 292) at the top.
    let first = 292.0;
    p.app.update(|| at.set(first * height(1.0)));
    p.settle();
    let before = (list_glass::builds(), list_glass::list_builds());
    p.app.set_font_scale(1.5);
    p.settle();
    assert_eq!(
        list_glass::builds(),
        before.0,
        "the tree is not built again"
    );
    assert_eq!(
        list_glass::list_builds(),
        before.1 + 1,
        "the list is built once"
    );
    let now = p.app.update(|| at.get_untracked());
    assert!(
        (now - first * height(1.5)).abs() < 0.01,
        "the entry at the top stays: {now} against {}",
        first * height(1.5)
    );
    let header = node_box(&mut p, Role::Heading, "Older");
    assert!(
        (header[3] - height(1.5) * SCALE).abs() < 1.0,
        "a header is as tall as a row at the new scale: {} px",
        header[3]
    );
}

#[test]
fn glass_list_at_rest_wants_no_frame() {
    let mut p = glass_list();
    assert!(p.frame().is_none(), "at rest");
    long_press(&mut p, "Row 2");
    assert!(p.frame().is_none(), "with a row selected");
    swipe_delete(&mut p, "Row 4");
    // The snackbar sleeps until its 10 s are up, then goes and rests.
    p.now += 11_000 * MS;
    p.frame();
    p.settle();
    assert!(p.frame().is_none(), "after the snackbar went");
    assert_eq!(p.app.next_deadline_ns(), None, "no wake at rest");
}

/// A scroll step of a few dp that builds no row, in heap operations: the offset's change, which
/// runs every binding that follows the scroll (a binding of the tree that allocates adds to it).
/// 34 before effect reruns kept their lists' room (2026-12-17).
const SCROLL_EVENT_OPS: u64 = 2;
/// The frame that draws that step. The Soft List's same frame costs 14 (2026-12-14): the
/// scroll's own work in core and the virtual list, not the Glass tree's.
const SCROLL_FRAME_OPS: u64 = 15;

#[test]
fn glass_list_scroll_frame_costs_its_pinned_count() {
    let mut p = glass_list();
    let at = glass_offset();
    let base = 5_000.0 * height(1.0);
    p.app.update(|| at.set(base));
    p.settle();
    // Moves of a few dp keep every row built (four are kept past each edge) and call no row or
    // key function, so a frame of the scroll only places the rows again.
    for step in 1..=3 {
        p.app.update(|| at.set(base + step as f32));
        p.settle();
    }
    p.now += super::FRAME_NS;
    let now = p.now;
    let ((), event_ops) = heap::count(|| p.app.update(|| at.set(base + 4.0)));
    let (frame, frame_ops) = heap::count(|| p.app.frame(now));
    assert!(frame.is_some(), "the move draws a frame");
    assert_eq!(
        (event_ops, frame_ops),
        (SCROLL_EVENT_OPS, SCROLL_FRAME_OPS),
        "a scroll step that builds no row: the event, then the frame"
    );
    p.settle();
    assert!(p.frame().is_none(), "and then rests");
}

#[test]
fn glass_list_builds_once_across_a_look_change() {
    let mut p = glass_list();
    let before = (list_glass::builds(), list_glass::list_builds());
    assert_eq!(before.0, 1, "the tree is built once");
    p.app
        .update(|| framebind_widgets::set_look(filled_with(Rgba(200, 40, 40, 255))));
    p.settle();
    assert_eq!(
        (list_glass::builds(), list_glass::list_builds()),
        before,
        "a recolouring look"
    );
    p.app.set_system_dark(true);
    p.settle();
    assert_eq!(
        (list_glass::builds(), list_glass::list_builds()),
        before,
        "dark mode"
    );
}

#[test]
fn layout_switch_rebuilds_list_once() {
    let mut p = phone();
    p.open(LIST);
    p.settle();
    let glass = list_glass::builds();
    set_layout(&mut p, Layout::Glass);
    assert_eq!(
        list_glass::builds(),
        glass + 1,
        "the Glass tree is built once"
    );
    assert_eq!(list::builds(), 1, "the page and its model are not");
    p.app.set_system_dark(true);
    p.settle();
    assert_eq!(
        list_glass::builds(),
        glass + 1,
        "a look change builds nothing"
    );
}
