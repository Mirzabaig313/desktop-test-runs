//! The gallery with a tab bar: tabs, Back, the soft keyboard and what outlives the shell.

use accesskit::{Action, Role, TreeUpdate};
use framebind_core::{BackEvent, Edges};
use framebind_widgets::DEFAULT_LOOK;

use super::accessibility::{act, has_node, tree};
use super::home_page::{filled_with, ops_until_rest};
use super::lab_page::{click, frame_label};
use super::support::refresh;
use super::{FRAME_NS, H, Phone, SAFE, SCALE, W, app_on, node_box, painter, phone, phone_with};
use crate::build_counts::{Tree, count};
use crate::scene_set::SceneId;
use crate::tab_form::Tab;
use crate::{LabStart, Layout, Page, gallery_with_looks, probe};

/// The page's index among the pages.
const LIST: usize = 0;

/// A phone keyboard's height in portrait, in dp.
const KEYBOARD: f32 = 300.0;

/// The bar's tabs and whether each is chosen, or `None` without a bar.
fn tabs(u: &TreeUpdate) -> Option<Vec<(String, bool)>> {
    let node = |id: &accesskit::NodeId| &u.nodes.iter().find(|(i, _)| i == id).expect("a node").1;
    let (_, bar) = u
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Tabs") && n.role() == Role::TabList)?;
    let mut found = Vec::new();
    let mut walk: Vec<_> = bar.children().iter().rev().collect();
    while let Some(id) = walk.pop() {
        let n = node(id);
        if n.role() == Role::Tab {
            let name = n.label().expect("a named tab").to_owned();
            found.push((name, n.is_selected() == Some(true)));
        }
        walk.extend(n.children().iter().rev());
    }
    Some(found)
}

fn bar(p: &mut Phone) -> Option<Vec<(String, bool)>> {
    tabs(&tree(&mut p.app))
}

/// Taps `tab`, settles, and follows the new navigator.
fn show(p: &mut Phone, tab: Tab) {
    p.settle();
    let button = node_box(p, Role::Tab, tab.label());
    p.tap(button);
    p.settle();
    refresh(p);
}

fn shown_tab(p: &mut Phone) -> Tab {
    let g = p.g;
    p.app.update(|| g.navigation.tab())
}

fn name_field(p: &mut Phone) -> ([f32; 4], accesskit::NodeId) {
    let u = tree(&mut p.app);
    let (id, n) = u
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Name") && n.role() == Role::TextInput)
        .expect("the Name field");
    let b = n.bounds().expect("bounds");
    let s = f64::from(SCALE);
    let at = [
        (b.x0 * s) as f32,
        (b.y0 * s) as f32,
        ((b.x1 - b.x0) * s) as f32,
        ((b.y1 - b.y0) * s) as f32,
    ];
    (at, *id)
}

/// The bottom of the page's scroll view, in dp.
fn page_bottom(u: &TreeUpdate) -> f64 {
    let (_, scroll) = u
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::ScrollView)
        .expect("the page scrolls");
    scroll.bounds().expect("bounds").y1
}

/// The top of the tab bar's box in dp, where the page ends.
fn bar_top() -> f64 {
    f64::from(H as f32 / SCALE - 80.0 - SAFE.bottom)
}

fn back(p: &mut Phone) -> bool {
    let handled = p.app.back(BackEvent::Invoked);
    p.settle();
    refresh(p);
    handled
}

#[test]
fn touch_gallery_shows_the_tab_bar() {
    let mut p = phone();
    p.settle();
    assert!(bar(&mut p).is_some(), "the bar is on the home screen");
    let bar_box = node_box(&mut p, Role::Tab, "Home");
    assert!(
        bar_box[1] + bar_box[3] <= H as f32 - SAFE.bottom * SCALE,
        "the tabs sit above the gesture inset: {bar_box:?}"
    );
}

#[test]
fn tabs_show_home_pages_fields_and_lab() {
    let mut p = phone();
    p.settle();
    let names: Vec<_> = ["Home", "Pages", "Fields", "Lab"]
        .into_iter()
        .map(|n| (n.to_owned(), n == "Home"))
        .collect();
    assert_eq!(bar(&mut p), Some(names), "four tabs, Home chosen");
    show(&mut p, Tab::Fields);
    let chosen: Vec<_> = bar(&mut p)
        .expect("the bar stays")
        .into_iter()
        .filter(|(_, on)| *on)
        .collect();
    assert_eq!(chosen, [("Fields".to_owned(), true)], "one chosen: Fields");
    assert_eq!(shown_tab(&mut p), Tab::Fields);
}

#[test]
fn pages_page_lists_every_page() {
    // 500 px taller than `phone()`, so that the last rows of the list are in the tree.
    let mut p = phone_with(painter(), W, H + 500, SAFE);
    show(&mut p, Tab::Pages);
    let u = tree(&mut p.app);
    let heading = |name: &str| {
        u.nodes
            .iter()
            .any(|(_, n)| n.role() == Role::Heading && n.label() == Some(name))
    };
    assert!(heading("Pages"), "the large title");
    let rows: Vec<_> = u
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::ListItem)
        .filter_map(|(_, n)| n.label())
        .collect();
    let want: Vec<_> = Page::ALL.iter().map(|p| p.title()).collect();
    assert_eq!(rows, want, "one row for each page, in the table's order");
    assert!(
        u.nodes
            .iter()
            .any(|(_, n)| n.label() == Some("Pages") && n.role() == Role::List)
    );
}

#[test]
fn pushed_page_keeps_the_tab_bar() {
    let mut p = phone();
    p.open(LIST);
    assert_eq!(p.depth(), 2, "the List page is pushed");
    let names = bar(&mut p).expect("the bar stays under the page");
    assert!(names[0].1, "and Home is still the chosen tab: {names:?}");
    show(&mut p, Tab::Pages);
    let row = node_box(&mut p, Role::ListItem, "Gestures");
    p.tap(row);
    p.settle();
    assert_eq!(p.depth(), 2, "pushed over the Pages page");
    assert!(bar(&mut p).is_some());
    assert_eq!(shown_tab(&mut p), Tab::Pages);
}

#[test]
fn back_at_a_tab_root_selects_home() {
    let mut p = phone();
    p.settle();
    assert!(
        !p.app.can_go_back(),
        "the home screen's root is the platform's"
    );
    assert!(!back(&mut p), "and Back there is not handled");
    for tab in [Tab::Pages, Tab::Fields, Tab::Lab] {
        show(&mut p, tab);
        assert!(p.app.can_go_back(), "{tab:?}: Back is on at the tab's root");
        assert!(back(&mut p), "{tab:?}: Back is handled");
        assert_eq!(shown_tab(&mut p), Tab::Home, "{tab:?}: Back shows Home");
        assert!(has_node(&mut p, Role::Heading, "Gallery"));
    }
    show(&mut p, Tab::Pages);
    let row = node_box(&mut p, Role::ListItem, "Gestures");
    p.tap(row);
    p.settle();
    refresh(&mut p);
    assert!(back(&mut p));
    assert_eq!(shown_tab(&mut p), Tab::Pages, "the page popped");
    assert_eq!(p.depth(), 1);
    assert!(back(&mut p));
    assert_eq!(shown_tab(&mut p), Tab::Home);
}

#[test]
fn a_tab_root_has_no_back_button() {
    // These are tab roots with nothing to go back to. `back_at_a_tab_root_selects_home` covers the
    // system's Back.
    for tab in [Tab::Fields, Tab::Lab] {
        let mut p = phone();
        show(&mut p, tab);
        assert!(
            has_node(&mut p, Role::Heading, tab.label()),
            "{tab:?}: the page's title"
        );
        assert!(
            !has_node(&mut p, Role::Button, "Back"),
            "{tab:?} has no Back"
        );
    }
}

#[test]
fn switching_tabs_drops_the_pushed_pages() {
    let mut p = phone();
    p.open(LIST);
    assert_eq!(p.depth(), 2);
    show(&mut p, Tab::Pages);
    show(&mut p, Tab::Home);
    assert_eq!(p.depth(), 1, "the home tab starts at its root");
    assert!(
        has_node(&mut p, Role::Heading, "Gallery"),
        "the home screen"
    );
}

/// Taps `tab` and settles, without following a new navigator: a chosen tab keeps its own.
fn retap(p: &mut Phone, tab: Tab) {
    p.settle();
    let button = node_box(p, Role::Tab, tab.label());
    p.tap(button);
    p.settle();
}

#[test]
fn retapping_the_tab_pops_to_its_root() {
    let mut p = phone();
    p.open(LIST);
    assert_eq!(p.depth(), 2, "the List page is pushed on the Home tab");
    retap(&mut p, Tab::Home);
    assert_eq!(p.depth(), 1, "a tap on the chosen tab pops to its root");
    assert!(
        has_node(&mut p, Role::Heading, "Gallery"),
        "the home screen"
    );
    assert_eq!(shown_tab(&mut p), Tab::Home);
    // The Pages tab pops to its own root, not to Home.
    show(&mut p, Tab::Pages);
    let row = node_box(&mut p, Role::ListItem, "Gestures");
    p.tap(row);
    p.settle();
    assert_eq!(p.depth(), 2, "Gestures is pushed over the Pages page");
    retap(&mut p, Tab::Pages);
    assert_eq!(p.depth(), 1);
    assert_eq!(shown_tab(&mut p), Tab::Pages, "the tab stays");
    assert!(has_node(&mut p, Role::Heading, "Pages"), "the Pages page");
}

#[test]
fn retapping_at_the_root_does_nothing() {
    let mut p = phone();
    p.settle();
    let builds = count(Tree::Home);
    retap(&mut p, Tab::Home);
    assert_eq!(p.depth(), 1);
    assert_eq!(shown_tab(&mut p), Tab::Home);
    assert_eq!(
        count(Tree::Home),
        builds,
        "the home screen is not built again"
    );
    assert!(p.app.frame(p.now + FRAME_NS).is_none(), "no frame is due");
    show(&mut p, Tab::Pages);
    assert_eq!(shown_tab(&mut p), Tab::Pages);
}

#[test]
fn landscape_phone_keeps_the_tab_bar() {
    // 848 by 393 dp.
    let (w, h) = ((848.0 * SCALE) as u32, (393.0 * SCALE) as u32);
    let mut p = phone_with(painter(), w, h, Edges::ZERO);
    p.settle();
    assert!(bar(&mut p).is_some(), "the bar shows in landscape");
    assert!(has_node(&mut p, Role::Heading, "Gallery"));
}

#[test]
fn tab_survives_a_rebuild_of_the_shell() {
    // The scene replaces the shell and Back builds it again. The tab and the layout belong to the
    // gallery.
    let mut p = phone();
    show(&mut p, Tab::Lab);
    click(&mut p, "Glass");
    click(&mut p, &frame_label(SceneId::CardFeed, 0));
    assert!(bar(&mut p).is_none(), "the frame fills the surface");
    assert!(back(&mut p));
    assert_eq!(shown_tab(&mut p), Tab::Lab, "the Lab tab is back");
    let g = p.g;
    assert_eq!(
        p.app.update(|| g.navigation.layout.get_untracked()),
        Layout::Glass
    );
    assert!(bar(&mut p).is_some());
    // In the Glass layout the title and the caption scroll away, so the test looks for the frame's
    // row.
    assert!(has_node(
        &mut p,
        Role::ListItem,
        &frame_label(SceneId::CardFeed, 0)
    ));
}

#[test]
fn lab_frame_hides_the_tab_bar() {
    let mut p = phone();
    show(&mut p, Tab::Lab);
    assert!(bar(&mut p).is_some());
    click(&mut p, &frame_label(SceneId::SmallChange, 0));
    assert_eq!(bar(&mut p), None, "no bar under a frame");
}

#[test]
fn lab_start_selects_the_lab_tab() {
    let mut app = app_on(|| LabStart::SmallChangeAtRest.root(), painter(), W, H, SAFE);
    let mut now = 0;
    super::settle_app(&mut app, &mut now);
    assert_eq!(tabs(&tree(&mut app)), None, "the frame fills the surface");
    assert!(app.back(BackEvent::Invoked));
    super::settle_app(&mut app, &mut now);
    let g = probe().expect("the shell is built");
    assert_eq!(app.update(|| g.navigation.tab()), Tab::Lab);
    let chosen = tabs(&tree(&mut app)).expect("the bar is back");
    assert_eq!(chosen[3], ("Lab".to_owned(), true), "{chosen:?}");
}

#[test]
fn layout_starts_from_the_start_look() {
    let layout = |layout| {
        let mut app = app_on(
            move || gallery_with_looks(DEFAULT_LOOK, DEFAULT_LOOK, layout),
            painter(),
            W,
            H,
            SAFE,
        );
        let g = probe().expect("the gallery is built");
        app.update(|| g.navigation.layout.get_untracked())
    };
    assert_eq!(layout(Layout::Soft), Layout::Soft);
    assert_eq!(layout(Layout::Glass), Layout::Glass);
    let mut plain = phone();
    let g = plain.g;
    assert_eq!(
        plain.app.update(|| g.navigation.layout.get_untracked()),
        Layout::Soft,
        "the plain gallery starts in the Soft layout"
    );
}

#[test]
fn lab_look_control_switches_the_layout() {
    let mut p = phone();
    show(&mut p, Tab::Lab);
    let layout = |p: &mut Phone| {
        let g = p.g;
        p.app.update(|| g.navigation.layout.get_untracked())
    };
    click(&mut p, "Glass");
    assert_eq!(layout(&mut p), Layout::Glass);
    click(&mut p, "Soft");
    assert_eq!(layout(&mut p), Layout::Soft);
}

fn pages_builds() -> u32 {
    count(Tree::Pages) + count(Tree::PagesGlass)
}

#[test]
fn layout_switch_keeps_tab_and_page() {
    let mut p = phone();
    show(&mut p, Tab::Pages);
    let row = node_box(&mut p, Role::ListItem, "Text");
    p.tap(row);
    p.settle();
    refresh(&mut p);
    let (g, before) = (p.g, pages_builds());
    p.app.update(|| g.navigation.layout.set(Layout::Glass));
    p.settle();
    assert_eq!(shown_tab(&mut p), Tab::Pages, "the tab stays");
    assert_eq!(p.depth(), 2, "the pushed page is still pushed");
    assert_eq!(pages_builds(), before + 1, "the Pages page builds once");
    p.app.update(|| g.navigation.layout.set(Layout::Soft));
    p.settle();
    assert_eq!(pages_builds(), before + 2, "and once more going back");
}

#[test]
fn tab_form_builds_once_across_a_look_change() {
    let mut p = phone();
    show(&mut p, Tab::Pages);
    let (builds, elements) = (
        pages_builds(),
        framebind_core::testing::AppCounts::of(&p.app).live_elements,
    );
    let fill = framebind_core::Rgba(200, 40, 40, 255);
    p.app
        .update(|| framebind_widgets::set_look(filled_with(fill)));
    p.settle();
    p.app.set_system_dark(true);
    p.settle();
    assert_eq!(pages_builds(), builds, "no page built again");
    assert_eq!(
        framebind_core::testing::AppCounts::of(&p.app).live_elements,
        elements,
        "no element made"
    );
}

#[test]
fn tab_form_at_rest_wants_no_frame() {
    let mut p = phone();
    p.settle();
    for _ in 0..3 {
        p.now += FRAME_NS;
        assert!(p.app.frame(p.now).is_none(), "no frame at rest");
    }
    for tab in [Tab::Pages, Tab::Fields, Tab::Lab, Tab::Home] {
        show(&mut p, tab);
        p.now += FRAME_NS;
        assert!(p.app.frame(p.now).is_none(), "{tab:?}: no frame at rest");
    }
}

/// The heap operations of a tap on a tab, from the touch down to the settled frame.
const TAB_SWITCH_OPS: u64 = 6307;

#[test]
fn tab_switch_costs_its_pinned_count() {
    let mut p = phone();
    p.settle();
    // A first round trip makes the pages' glyphs.
    for tab in [Tab::Pages, Tab::Home] {
        show(&mut p, tab);
    }
    let pages = node_box(&mut p, Role::Tab, "Pages");
    let ops = ops_until_rest(&mut p, |p| p.tap(pages));
    assert_eq!(ops, TAB_SWITCH_OPS, "a tap on the Pages tab");
}

/// The heap operations of a tap on the chosen tab with the List page pushed, from the touch down
/// until the page has slid out.
const RETAP_POP_OPS: u64 = 6158;

#[test]
fn retap_pop_costs_its_pinned_count() {
    let mut p = phone();
    // A first round makes the pages' glyphs and the slide's paths.
    p.open(LIST);
    retap(&mut p, Tab::Home);
    p.open(LIST);
    p.settle();
    let home = node_box(&mut p, Role::Tab, "Home");
    let ops = ops_until_rest(&mut p, |p| p.tap(home));
    assert_eq!(p.depth(), 1, "the page is popped");
    assert_eq!(ops, RETAP_POP_OPS, "a tap on the chosen Home tab");
}

#[test]
fn tab_bar_hides_while_the_keyboard_is_up() {
    let mut p = phone();
    show(&mut p, Tab::Fields);
    let u = tree(&mut p.app);
    assert!(tabs(&u).is_some(), "the bar shows while no keyboard is up");
    let with_bar = page_bottom(&u);
    assert!(
        (with_bar - bar_top()).abs() < 0.5,
        "the page ends where the bar starts: {with_bar} against {}",
        bar_top()
    );

    // The host sends the keyboard's height. The bar goes, and the page keeps clear of the keyboard.
    let (name, _) = name_field(&mut p);
    p.tap(name);
    p.keyboard(KEYBOARD);
    p.settle();
    let u = tree(&mut p.app);
    assert_eq!(tabs(&u), None, "no bar while the keyboard is up");
    let keyboard_top = f64::from(H as f32 / SCALE - KEYBOARD);
    assert!(
        page_bottom(&u) <= keyboard_top + 0.01,
        "the page keeps clear of the keyboard: {} against {keyboard_top}",
        page_bottom(&u)
    );

    // The keyboard goes, and the bar ends the page again.
    p.keyboard(0.0);
    let g = p.g;
    p.app.update(|| g.env.focus.set(None));
    p.settle();
    let u = tree(&mut p.app);
    assert!(tabs(&u).is_some(), "the bar is back");
    assert!(page_bottom(&u) <= bar_top() + 0.01);

    // The focus is on the bar and not on a field, so the bar stays.
    let u = tree(&mut p.app);
    let (fields_tab, _) = u
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Tab && n.label() == Some("Fields"))
        .expect("the Fields tab");
    assert!(
        act(&mut p.app, *fields_tab, Action::Focus),
        "the tab takes the focus"
    );
    p.settle();
    assert!(
        tabs(&tree(&mut p.app)).is_some(),
        "the bar stays while a tab has the focus"
    );
    // Hiding the bar would drop its focus and show it again.
    let g = p.g;
    assert!(
        p.app.update(|| g.env.focus.get_untracked()).is_some(),
        "the tab keeps the focus"
    );
}

#[test]
fn keyboard_closed_with_focus_shows_the_bar() {
    // Back closes the keyboard, and the field keeps the focus.
    let mut p = phone();
    show(&mut p, Tab::Fields);
    let (name, field) = name_field(&mut p);
    p.tap(name);
    p.keyboard(KEYBOARD);
    p.settle();
    assert_eq!(bar(&mut p), None, "hidden while the keyboard is up");
    p.keyboard(0.0);
    p.settle();
    let u = tree(&mut p.app);
    assert_eq!(u.focus, field, "the field keeps the focus");
    assert!(tabs(&u).is_some(), "the keyboard went: the bar is back");
    assert!(
        (page_bottom(&u) - bar_top()).abs() < 0.5,
        "and ends the page: {} against {}",
        page_bottom(&u),
        bar_top()
    );
}

#[test]
fn focused_field_without_a_keyboard_keeps_the_bar() {
    // With a hardware keyboard no soft keyboard shows.
    let mut p = phone();
    show(&mut p, Tab::Fields);
    let (name, field) = name_field(&mut p);
    p.tap(name);
    p.settle();
    let u = tree(&mut p.app);
    assert_eq!(u.focus, field, "the field has the focus");
    assert!(tabs(&u).is_some(), "no keyboard inset: the bar stays");
    // The inset alone hides the bar, with no field focused.
    let g = p.g;
    p.app.update(|| g.env.focus.set(None));
    p.keyboard(KEYBOARD);
    p.settle();
    assert_eq!(bar(&mut p), None, "the inset hides the bar");
}

/// The heap operations of the keyboard showing, from the host's two calls to the settled frame.
const KEYBOARD_SHOW_OPS: u64 = 514;
/// The heap operations of the keyboard going again with the field still focused, which builds the
/// bar again.
const KEYBOARD_HIDE_OPS: u64 = 768;

#[test]
fn keyboard_show_and_hide_cost_their_pinned_counts() {
    let mut p = phone();
    show(&mut p, Tab::Fields);
    let (name, _) = name_field(&mut p);
    p.tap(name);
    p.settle();
    // A first round makes the bar's glyphs and the page's new layout.
    p.keyboard(KEYBOARD);
    p.settle();
    p.keyboard(0.0);
    p.settle();
    let up = ops_until_rest(&mut p, |p| p.keyboard(KEYBOARD));
    assert_eq!(bar(&mut p), None, "the bar went");
    let down = ops_until_rest(&mut p, |p| p.keyboard(0.0));
    assert!(bar(&mut p).is_some(), "the bar is back");
    assert_eq!(
        (up, down),
        (KEYBOARD_SHOW_OPS, KEYBOARD_HIDE_OPS),
        "the keyboard up, then down"
    );
}

/// The heap operations of Next from the Name field to the Email field with the keyboard up. A bar
/// that showed and went again in between would add far more.
const NEXT_FIELD_OPS: u64 = 86;

#[test]
fn next_between_fields_keeps_the_bar_hidden() {
    let mut p = phone();
    show(&mut p, Tab::Fields);
    let (name, _) = name_field(&mut p);
    p.tap(name);
    p.keyboard(KEYBOARD);
    p.settle();
    assert_eq!(bar(&mut p), None, "hidden on Name");
    let next = framebind_core::ImeEdit::Action(framebind_core::EnterAction::Next);
    let ops = ops_until_rest(&mut p, |p| {
        assert!(p.app.ime_edit(next.clone()), "Next goes to Email");
    });
    assert_eq!(ops, NEXT_FIELD_OPS, "Next from Name to Email");
    assert_eq!(bar(&mut p), None, "hidden on Email");
    assert!(p.app.ime_edit(next), "Next goes to Password");
    p.settle();
    assert_eq!(bar(&mut p), None, "hidden on Password");
    // The keyboard stays up while the focus moves to the password's eye.
    let tab = framebind_core::KeyEvent::new(
        framebind_core::Key::Tab,
        framebind_core::Modifiers::default(),
    );
    assert!(p.app.key_event(tab), "Tab moves to the eye");
    p.settle();
    assert_eq!(bar(&mut p), None, "hidden on the eye");

    // Back at the tab's root shows Home, and the app hides the keyboard with the page.
    assert!(back(&mut p));
    assert_eq!(shown_tab(&mut p), Tab::Home);
    p.keyboard(0.0);
    p.settle();
    assert!(
        bar(&mut p).is_some(),
        "the bar is back with the keyboard gone"
    );
}
