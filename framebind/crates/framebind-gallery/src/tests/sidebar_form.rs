//! The sidebar form: the sidebar in a `Compact` window in place of the tab bar, the page of each row,
//! Back, the button that hides the sidebar, and a window that gets too narrow for it and wide again
//! while a page or a lab frame is open.

use accesskit::{Action, Role, Toggled, TreeUpdate};
use framebind_core::testing::{self, AppCounts};
use framebind_core::{App, BackEvent, Density, Edges, ImeEdit, Key, KeyEvent, Modifiers};
use framebind_render::color::to_linear_premul;
use framebind_widgets::{
    ColorRole, DEFAULT_LOOK, Look, LookInput, MIN_WIDTH_WITH_SIDEBAR_DP, Theme,
};

use super::accessibility::{act, tree};
use super::lab_page::{click, frame_label};
use super::{
    FRAME_NS, H, Phone, SAFE, SCALE, W, app_on, node_box, painter, phone_with, quads, settle_app,
    settle_app_with_clear,
};
use crate::scene_set::SceneId;
use crate::tab_form::Tab;
use crate::{
    Gallery, Layout, Page, gallery, gallery_on_small_change_at_rest, gallery_with_looks,
    home_builds, probe,
};

const WIDE_DP: f32 = 960.0;
const NARROW_DP: f32 = 500.0;
/// Tall enough for the whole home screen, so its page rows are in the tree without a scroll.
const HEIGHT_DP: f32 = 1100.0;
/// Where the pane ends: every row of the sidebar starts left of it.
const PANE_DP: f32 = 236.0;

fn px(dp: f32) -> u32 {
    (dp * SCALE) as u32
}

/// The gallery in a window of `width_dp`, at rest.
fn window(density: Density, width_dp: f32) -> Phone {
    let mut p = phone_with(painter(), px(width_dp), px(HEIGHT_DP), Edges::ZERO);
    p.app.set_density(density);
    p.settle();
    refresh(&mut p);
    p
}

fn wide() -> Phone {
    window(Density::Compact, WIDE_DP)
}

/// The navigator shown is a new one: the phone's handle follows it.
fn refresh(p: &mut Phone) {
    p.g = probe().expect("the shell is built");
}

fn resize(p: &mut Phone, width_dp: f32) {
    p.app.set_viewport(px(width_dp), px(HEIGHT_DP), SCALE);
    p.settle();
    refresh(p);
}

/// The sidebar's rows, in tree order, and whether each is selected; `None` with no sidebar.
fn rows(u: &TreeUpdate) -> Option<Vec<(String, bool)>> {
    let node = |id| &u.nodes.iter().find(|(i, _)| *i == id).expect("a node").1;
    let list = u.nodes.iter().find(|(_, n)| {
        // Over the page the modal pane has the name, and the list in it none.
        (n.role() == Role::List || n.is_modal()) && n.label() == Some("Gallery")
    })?;
    let mut below: Vec<_> = list.1.children().iter().rev().copied().collect();
    let mut found = Vec::new();
    while let Some(id) = below.pop() {
        let n = node(id);
        if n.role() == Role::ListItem {
            let name = n.label().expect("a named row").to_owned();
            found.push((name, n.is_selected() == Some(true)));
        }
        below.extend(n.children().iter().rev());
    }
    Some(found)
}

fn selected_row(p: &mut Phone) -> Option<String> {
    rows(&tree(&mut p.app))?
        .into_iter()
        .find(|(_, on)| *on)
        .map(|(name, _)| name)
}

fn has_bar(p: &mut Phone) -> bool {
    shows(p, Role::TabList, "Tabs")
}

fn shows(p: &mut Phone, role: Role, name: &str) -> bool {
    tree(&mut p.app)
        .nodes
        .iter()
        .any(|(_, n)| n.role() == role && n.label() == Some(name))
}

/// Opens the sidebar's row `name`; the home screen lists the same names beside it.
fn open_row(p: &mut Phone, name: &str) {
    let row = side_row(p, name);
    p.tap(row);
    p.settle();
    refresh(p);
}

/// The sidebar's row `name`.
fn side_row(p: &mut Phone, name: &str) -> [f32; 4] {
    list_item(p, name, |x| x < f64::from(PANE_DP))
}

/// The home screen's row `name`, beside the sidebar where there is one.
fn home_row(p: &mut Phone, name: &str) -> [f32; 4] {
    let side = rows(&tree(&mut p.app)).map_or(0.0, |_| f64::from(PANE_DP));
    list_item(p, name, |x| x >= side)
}

/// The box in px of the first row `name` whose start, in dp, `at` takes.
fn list_item(p: &mut Phone, name: &str, at: impl Fn(f64) -> bool) -> [f32; 4] {
    let u = tree(&mut p.app);
    let (_, n) = u
        .nodes
        .iter()
        .find(|(_, n)| {
            n.role() == Role::ListItem
                && n.label() == Some(name)
                && n.bounds().is_some_and(|b| at(b.x0))
        })
        .unwrap_or_else(|| panic!("no row {name}"));
    let b = n.bounds().expect("bounds");
    [b.x0, b.y0, b.x1 - b.x0, b.y1 - b.y0].map(|v| v as f32 * SCALE)
}

fn toggle(p: &mut Phone) {
    let button = node_box(p, Role::Button, "Sidebar");
    p.tap(button);
    p.settle();
}

fn back(p: &mut Phone) -> bool {
    let handled = p.app.back(BackEvent::Invoked);
    p.settle();
    refresh(p);
    handled
}

fn navigation(p: &mut Phone, read: impl FnOnce(Gallery) -> usize) -> usize {
    let g = p.g;
    p.app.update(|| read(g))
}

// ---- the forms ----

#[test]
fn touch_gallery_builds_the_tab_form() {
    for (width, height) in [(W, H), (px(848.0), px(393.0)), (px(1280.0), px(800.0))] {
        let mut p = phone_with(painter(), width, height, SAFE);
        p.settle();
        assert!(has_bar(&mut p), "{width}: the tab bar");
        assert_eq!(rows(&tree(&mut p.app)), None, "{width}: no sidebar");
        assert!(!shows(&mut p, Role::Button, "Sidebar"), "nor its button");
    }
}

#[test]
fn compact_wide_window_shows_the_sidebar() {
    let mut p = wide();
    assert!(!has_bar(&mut p), "no tab bar");
    let want: Vec<_> = std::iter::once("Home")
        .chain(Page::ALL.iter().map(|page| page.title()))
        .map(|name| (name.to_owned(), name == "Home"))
        .collect();
    assert_eq!(rows(&tree(&mut p.app)), Some(want));
    let title = node_box(&mut p, Role::Heading, "Gallery");
    assert!(title[0] > PANE_DP * SCALE, "the home screen is beside it");
}

#[test]
fn first_painted_frame_shows_the_sidebar_form() {
    // As a host does: the root is built, then the density and the window come, then a frame.
    let mut app = App::new(painter(), gallery);
    app.set_density(Density::Compact);
    app.set_viewport(px(WIDE_DP), px(HEIGHT_DP), SCALE);
    let frame = app.frame(FRAME_NS).expect("a first frame");
    assert!(!frame.effects_capped, "settled inside the frame");
    assert!(rows(&tree(&mut app)).is_some());
}

#[test]
fn sidebar_form_at_rest_wants_no_frame() {
    let mut p = wide();
    for name in ["Home", "List", "Lab"] {
        open_row(&mut p, name);
        p.now += FRAME_NS;
        assert!(p.app.frame(p.now).is_none(), "{name}");
    }
}

#[test]
fn safe_area_is_kept_clear() {
    let mut p = wide();
    p.app.set_safe_area(Edges {
        top: 30.0,
        ..Edges::ZERO
    });
    p.settle();
    let home = side_row(&mut p, "Home");
    let button = node_box(&mut p, Role::Button, "Sidebar");
    assert!(home[1] >= 30.0 * SCALE && button[1] >= 30.0 * SCALE);
}

// ---- the sidebar's button ----

#[test]
fn every_wide_page_has_the_sidebar_button() {
    let mut p = wide();
    let place = node_box(&mut p, Role::Button, "Sidebar");
    for page in Page::ALL {
        open_row(&mut p, page.title());
        assert_eq!(
            node_box(&mut p, Role::Button, "Sidebar"),
            place,
            "{page:?}: it stays where it is"
        );
    }
}

#[test]
fn button_hides_the_sidebar_and_keeps_focus() {
    let mut p = wide();
    let key = |p: &mut Phone, key| {
        assert!(p.app.key_event(KeyEvent::new(key, Modifiers::default())));
        p.settle();
    };
    key(&mut p, Key::Tab);
    key(&mut p, Key::Tab);
    for (shown, pressed) in [(false, Toggled::False), (true, Toggled::True)] {
        key(&mut p, Key::Enter);
        let u = tree(&mut p.app);
        assert_eq!(rows(&u).is_some(), shown);
        let (id, n) = u
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Sidebar"))
            .expect("the button");
        assert_eq!((u.focus, n.toggled()), (*id, Some(pressed)));
    }
}

#[test]
fn hidden_sidebar_survives_a_selection_change() {
    let mut p = wide();
    toggle(&mut p);
    let row = node_box(&mut p, Role::ListItem, "List");
    p.tap(row);
    p.settle();
    assert!(shows(&mut p, Role::Heading, "List"));
    assert_eq!(rows(&tree(&mut p.app)), None);
    toggle(&mut p);
    assert_eq!(selected_row(&mut p).as_deref(), Some("List"));
}

// ---- selection and Back ----

#[test]
fn every_row_opens_its_page() {
    let mut p = wide();
    for page in Page::ALL {
        open_row(&mut p, page.title());
        assert_eq!(selected_row(&mut p).as_deref(), Some(page.title()));
        assert!(shows(&mut p, Role::Heading, page.title()), "{page:?}");
        assert_eq!(p.depth(), 1, "{page:?} is a root");
        assert!(!shows(&mut p, Role::Button, "Back"), "{page:?}: no Back");
        assert!(!p.app.can_go_back(), "{page:?}: Back is the platform's");
        assert!(!back(&mut p), "{page:?}");
    }
    open_row(&mut p, "Home");
    assert!(shows(&mut p, Role::Heading, "Gallery"));
}

#[test]
fn home_rows_select_a_sidebar_row() {
    let mut p = wide();
    let row = home_row(&mut p, "Gestures");
    p.tap(row);
    p.settle();
    refresh(&mut p);
    assert_eq!(selected_row(&mut p).as_deref(), Some("Gestures"));
    assert_eq!(p.depth(), 1, "nothing is pushed");
}

/// The Lab page with the List page of its S1 frame pushed over it.
fn list_over_lab() -> Phone {
    let mut p = wide();
    open_row(&mut p, "Lab");
    click(&mut p, &frame_label(SceneId::List, 0));
    assert_eq!(p.depth(), 2, "the List page is pushed");
    p
}

#[test]
fn pushed_page_pops_by_back_and_system_back() {
    let mut p = list_over_lab();
    assert_eq!(selected_row(&mut p).as_deref(), Some("Lab"), "stays on Lab");
    let button = node_box(&mut p, Role::Button, "Back");
    p.tap(button);
    p.settle();
    assert_eq!(p.depth(), 1, "its Back button");
    click(&mut p, &frame_label(SceneId::List, 0));
    assert!(p.app.can_go_back());
    assert!(back(&mut p));
    assert_eq!(p.depth(), 1, "system Back");
    assert!(!back(&mut p), "and no further");
    assert_eq!(selected_row(&mut p).as_deref(), Some("Lab"));
}

#[test]
fn tapping_the_selected_row_pops_to_its_root() {
    let mut p = list_over_lab();
    let lab = side_row(&mut p, "Lab");
    p.tap(lab);
    p.settle();
    assert_eq!(p.depth(), 1);
    assert_eq!(selected_row(&mut p).as_deref(), Some("Lab"));
}

// ---- the lab and resizing ----

#[test]
fn lab_frame_returns_to_the_lab_page() {
    let mut p = wide();
    open_row(&mut p, "Lab");
    click(&mut p, &frame_label(SceneId::SmallChange, 0));
    assert_eq!(rows(&tree(&mut p.app)), None, "the frame fills the window");
    assert!(back(&mut p));
    assert_eq!(selected_row(&mut p).as_deref(), Some("Lab"));
    assert!(!shows(&mut p, Role::Button, "Back"));
}

#[test]
fn lab_start_opens_lab_on_back() {
    let mut app = app_on(
        gallery_on_small_change_at_rest,
        painter(),
        px(WIDE_DP),
        px(HEIGHT_DP),
        Edges::ZERO,
    );
    app.set_density(Density::Compact);
    let mut now = 0;
    settle_app(&mut app, &mut now);
    assert!(app.back(BackEvent::Invoked));
    settle_app(&mut app, &mut now);
    let found = rows(&tree(&mut app)).expect("the sidebar");
    let selected: Vec<_> = found.iter().filter(|(_, on)| *on).collect();
    assert_eq!(selected, [&("Lab".to_owned(), true)]);
}

#[test]
fn resize_keeps_a_running_lab_frame() {
    let mut p = wide();
    open_row(&mut p, "Lab");
    click(&mut p, &frame_label(SceneId::CardFeed, 0));
    let before = AppCounts::of(&p.app).live_elements;
    p.app.set_viewport(px(NARROW_DP), px(HEIGHT_DP), SCALE);
    // A frame built again would start its run of 20 frames again.
    let mut drawn = 0;
    for _ in 0..10 {
        p.now += FRAME_NS;
        drawn += u32::from(p.app.frame(p.now).is_some());
    }
    assert!(drawn <= 2, "the resize and no run: {drawn}");
    assert_eq!(AppCounts::of(&p.app).live_elements, before);
    assert!(back(&mut p));
    assert!(shows(&mut p, Role::Heading, "Lab"));
    assert!(!has_bar(&mut p), "no tab bar in a narrow window");
    assert_eq!(
        navigation(&mut p, |g| g.navigation.tab().index()),
        Tab::Lab.index()
    );
}

#[test]
fn sidebar_form_follows_the_layout() {
    let glass = || gallery_with_looks(DEFAULT_LOOK, DEFAULT_LOOK, Layout::Glass);
    let mut app = app_on(glass, painter(), px(WIDE_DP), px(HEIGHT_DP), Edges::ZERO);
    app.set_density(Density::Compact);
    settle_app(&mut app, &mut 0);
    let u = tree(&mut app);
    assert!(rows(&u).is_some());
    let appearance = |(_, n): &(accesskit::NodeId, accesskit::Node)| {
        n.role() == Role::List && n.label() == Some("Appearance")
    };
    assert!(u.nodes.iter().any(appearance), "the Glass tree's group");
}

#[test]
fn every_wide_page_is_labelled() {
    let mut p = wide();
    for name in std::iter::once("Home").chain(Page::ALL.iter().map(|page| page.title())) {
        open_row(&mut p, name);
        let u = tree(&mut p.app);
        let unnamed: Vec<_> = u
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Button)
            .filter(|(_, n)| n.label().is_none_or(str::is_empty))
            .map(|(_, n)| n.role())
            .collect();
        assert!(unnamed.is_empty(), "{name}: {unnamed:?}");
    }
}

// ---- a window too narrow for the sidebar ----

/// A drag of the window's edge from wide to narrow and back, in dp: past the width, on both sides of
/// it and at it.
const DRAG: [f32; 8] = [
    800.0,
    MIN_WIDTH_WITH_SIDEBAR_DP,
    MIN_WIDTH_WITH_SIDEBAR_DP - 1.0,
    NARROW_DP,
    560.0,
    MIN_WIDTH_WITH_SIDEBAR_DP - 1.0,
    MIN_WIDTH_WITH_SIDEBAR_DP,
    WIDE_DP,
];

/// Drags the window through [`DRAG`] and fails when a step builds or frees anything, moves the focus,
/// or needs more than the frame that shows it. `kept` is asked at every width.
fn drag_window(p: &mut Phone, kept: impl FnMut(&mut Phone) -> bool) {
    drag_window_of(p, HEIGHT_DP, kept);
}

/// [`drag_window`] for a window `height_dp` tall.
fn drag_window_of(p: &mut Phone, height_dp: f32, mut kept: impl FnMut(&mut Phone) -> bool) {
    let counts = |p: &Phone| {
        let c = AppCounts::of(&p.app);
        (c.live_elements, c.live_reactive_nodes, home_builds())
    };
    let focus = |p: &mut Phone| tree(&mut p.app).focus;
    let (before, at) = (counts(p), focus(p));
    assert!(kept(p), "before the drag");
    for width in DRAG {
        p.app.set_viewport(px(width), px(height_dp), SCALE);
        p.now += FRAME_NS;
        let frame = p.app.frame(p.now).expect("the resize is drawn");
        assert!(!frame.wants_next, "{width}: one frame and nothing slides");
        assert_eq!(counts(p), before, "{width}: nothing is built or freed");
        assert_eq!(focus(p), at, "{width}: the focus stays");
        let fits = width >= MIN_WIDTH_WITH_SIDEBAR_DP;
        assert_eq!(rows(&tree(&mut p.app)).is_some(), fits, "{width}");
        assert!(!has_bar(p), "{width}: no tab bar");
        assert!(kept(p), "{width}");
    }
}

#[test]
fn resize_keeps_typed_text_and_focus() {
    let mut p = wide();
    open_row(&mut p, "Fields");
    let name = node_box(&mut p, Role::TextInput, "Name");
    p.tap(name);
    let text = "abc".to_owned();
    assert!(p.app.ime_edit(ImeEdit::Commit { text, cursor: 1 }));
    p.settle();
    // A field with the focus blinks its caret: its own timer, no motion of the resize.
    drag_window(&mut p, |p| {
        let u = tree(&mut p.app);
        let (id, n) = u
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::TextInput && n.label() == Some("Name"))
            .expect("the field");
        *id == u.focus && n.value() == Some("abc")
    });
}

#[test]
fn resize_keeps_the_home_scroll() {
    const SHORT_DP: f32 = 400.0;
    let mut p = phone_with(painter(), px(WIDE_DP), px(SHORT_DP), Edges::ZERO);
    p.app.set_density(Density::Compact);
    p.settle();
    refresh(&mut p);
    let offset = p.g.home_offset;
    p.app.update(|| offset.set(90.0));
    p.settle();
    let top = |p: &mut Phone| node_box(p, Role::Button, "Add one")[1];
    let at = top(&mut p);
    assert!(
        at > 0.0 && at < SHORT_DP * SCALE,
        "{at}: the Counter card shows"
    );
    drag_window_of(&mut p, SHORT_DP, |p| (top(p) - at).abs() < 1.0);
}

#[test]
fn resize_keeps_a_pushed_page() {
    let mut p = list_over_lab();
    drag_window(&mut p, |p| {
        p.depth() == 2 && shows(p, Role::Heading, "List") && shows(p, Role::Button, "Back")
    });
    assert!(back(&mut p));
    assert_eq!(selected_row(&mut p).as_deref(), Some("Lab"));
}

#[test]
fn resize_keeps_an_open_dialog() {
    let mut p = wide();
    open_row(&mut p, "Widgets");
    let u = tree(&mut p.app);
    let (id, _) = u
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Button && n.label() == Some("Open dialog"))
        .expect("the button");
    assert!(act(&mut p.app, *id, Action::Click));
    p.settle();
    let name = "Delete note?";
    assert!(shows(&mut p, Role::Dialog, name));
    let before = AppCounts::of(&p.app).live_elements;
    for width in DRAG {
        resize(&mut p, width);
        assert!(shows(&mut p, Role::Dialog, name), "{width}");
        assert_eq!(AppCounts::of(&p.app).live_elements, before, "{width}");
    }
}

#[test]
fn tap_beside_a_dialog_keeps_the_page() {
    let mut p = wide();
    open_row(&mut p, "Widgets");
    let list = side_row(&mut p, "List");
    let u = tree(&mut p.app);
    let (id, _) = u
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Button && n.label() == Some("Open dialog"))
        .expect("the button");
    assert!(act(&mut p.app, *id, Action::Click));
    p.settle();
    p.tap(list);
    p.settle();
    assert!(shows(&mut p, Role::Dialog, "Delete note?"), "it stays open");
    assert!(back(&mut p));
    assert!(
        shows(&mut p, Role::Heading, "Widgets"),
        "and so does the page"
    );
}

#[test]
fn narrow_window_opens_pages_from_the_pane() {
    let mut p = window(Density::Compact, NARROW_DP);
    assert_eq!(rows(&tree(&mut p.app)), None, "hidden at the start");
    let title = node_box(&mut p, Role::Heading, "Gallery");
    toggle(&mut p);
    assert_eq!(selected_row(&mut p).as_deref(), Some("Home"));
    assert!(
        !shows(&mut p, Role::Heading, "Gallery"),
        "the page is behind it"
    );
    open_row(&mut p, "Text");
    assert_eq!(rows(&tree(&mut p.app)), None, "opening a page closes it");
    let now = node_box(&mut p, Role::Heading, "Text");
    assert_eq!(now[0], title[0], "the page starts where the last one did");
    assert!(!back(&mut p), "at the root");
    resize(&mut p, WIDE_DP);
    assert_eq!(selected_row(&mut p).as_deref(), Some("Text"));
}

#[test]
fn hidden_sidebar_stays_hidden_after_a_resize() {
    let mut p = wide();
    toggle(&mut p);
    resize(&mut p, NARROW_DP);
    // Shown over the page for a moment: that is not a wish to have it beside the page.
    toggle(&mut p);
    assert!(rows(&tree(&mut p.app)).is_some());
    resize(&mut p, WIDE_DP);
    assert_eq!(rows(&tree(&mut p.app)), None, "still hidden");
}

#[test]
fn flat_content_paints_the_title_strip_too() {
    // The strip that a window's title bar keeps clear is the page's colour over a flat panel, and the
    // chrome over a raised one.
    fn flat(input: LookInput) -> Theme {
        let mut theme = DEFAULT_LOOK.theme(input);
        theme.controls.sidebar.content_inset = 0.0;
        theme
    }
    let safe = Edges {
        top: 30.0,
        ..Edges::ZERO
    };
    for (look, role) in [
        (DEFAULT_LOOK, ColorRole::Chrome),
        (Look::new(flat), ColorRole::Background),
    ] {
        let root = move || gallery_with_looks(look, look, Layout::Soft);
        let mut app = app_on(root, painter(), px(WIDE_DP), px(HEIGHT_DP), safe);
        app.set_density(Density::Compact);
        let (scene, clear) = settle_app_with_clear(&mut app, &mut 0);
        let input = LookInput::new(false, Density::Compact, false, false, false);
        let want = look.theme(input).colors.get(role);
        // The last box over the whole window, or the colour the window is cleared to: a box of that
        // colour is not drawn again.
        let window = [0.0, 0.0, WIDE_DP * SCALE, HEIGHT_DP * SCALE];
        let strip = testing::instances(&scene)
            .quads
            .iter()
            .rfind(|q| q.bounds == window)
            .map_or(to_linear_premul(clear), |q| q.fill);
        assert_eq!(strip, to_linear_premul(want), "{role:?}");
    }
}

#[test]
fn page_column_paints_the_page_colour() {
    // The bar with the sidebar's button and the page under it are one sheet, inside a raised panel
    // that has the card's colour.
    let mut p = wide();
    p.app.set_system_dark(true);
    let scene = p.settle();
    let input = LookInput::new(true, Density::Compact, false, false, false);
    let theme = DEFAULT_LOOK.theme(input);
    let button = node_box(&mut p, Role::Button, "Sidebar");
    let column = quads(&scene, theme.colors.background);
    assert!(
        column
            .iter()
            .any(|b| b[0] > PANE_DP * SCALE && b[1] < button[1] && b[3] > 1000.0 * SCALE),
        "{column:?}"
    );
}
