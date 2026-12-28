//! The Widgets page, driven through the accessibility tree as a screen reader would.

use accesskit::{Action, Live, NodeId, Role, TreeUpdate};
use framebind_core::{BackEvent, Scene, testing};
use framebind_test::TestApp;

use super::super::motion_page::{button, lines, page};
use super::super::{FRAME_NS, MS, Phone, phone, visible_glyphs};
use super::{act, checked, click_in, is_chosen, labelled, one, scroll_through, summary, tree};
use crate::widgets;

pub(super) fn widgets_page() -> Phone {
    let mut p = phone();
    p.settle();
    let g = p.g;
    p.app.update(move || g.nav.push(move || widgets::screen(g)));
    p.settle();
    assert_eq!(p.depth(), 2);
    p
}

/// Draws frames for `ms`, without settling, since the page may be animating.
fn run(p: &mut Phone, ms: i64) {
    let end = p.now + ms * MS;
    while p.now < end {
        p.now += FRAME_NS;
        p.app.frame(p.now);
    }
}

pub(super) fn click(p: &mut Phone, name: &str) {
    let u = tree(&mut p.app);
    click_in(p, &u, Role::Button, name);
    run(p, 50);
}

/// Leaves out live regions, which are announcements.
pub(super) fn shows(u: &TreeUpdate, text: &str) -> bool {
    u.nodes
        .iter()
        .any(|(_, n)| n.live().is_none() && n.value() == Some(text))
}

fn progress(u: &TreeUpdate, name: &str) -> (NodeId, Option<String>) {
    let id = one(u, Role::ProgressIndicator, name);
    let node = &u.nodes.iter().find(|(n, _)| *n == id).expect("node").1;
    (id, node.value().map(str::to_owned))
}

#[test]
fn widgets_page_builds_labelled_and_idle() {
    let mut p = widgets_page();
    // The page is idle until a control starts a motion.
    let u = checked(&mut p, "Widgets");
    for name in [
        "Back",
        "Add",
        "Edit",
        "Delete",
        "Spinner",
        "Step",
        "Unknown",
        "Open dialog",
        "Open island dialog",
        "Show snackbar",
        "With action",
    ] {
        one(&u, Role::Button, name);
    }
    one(&u, Role::Image, "Star");
    assert_eq!(progress(&u, "Sample progress").1.as_deref(), Some("0%"));
    assert!(
        labelled(&u, Role::Dialog, "Delete note?").is_empty(),
        "closed"
    );
    let trees = scroll_through(&mut p, "Widgets", 12);
    // Later cards follow this one, so it is not in the last view.
    let shown = tree_showing(&trees, Role::Button, "Stronger");
    one(shown, Role::Button, "Stronger");
}

#[test]
fn the_widgets_bar_stays_while_its_body_scrolls() {
    let mut p = widgets_page();
    let trees = scroll_through(&mut p, "Widgets", 12);
    let (first, last) = (trees.first().expect("one"), trees.last().expect("one"));
    let top_of = |u: &TreeUpdate, name: &str| {
        let id = one(u, Role::Button, name);
        let node = &u.nodes.iter().find(|(n, _)| *n == id).expect("node").1;
        node.bounds().expect("bounds").y0
    };
    assert_eq!(
        top_of(first, "Back"),
        top_of(last, "Back"),
        "the bar did not move"
    );
    assert!(!labelled(first, Role::Button, "Add").is_empty(), "shown");
    assert!(
        labelled(last, Role::Button, "Add").is_empty(),
        "scrolled out"
    );
}

#[test]
fn the_segmented_card_chooses_and_says_so() {
    let mut p = widgets_page();
    scroll_to(&mut p, Role::RadioButton, "Settings");
    let shown = tree(&mut p.app);
    assert_eq!(is_chosen(&shown, "Week"), Some(true));
    assert_eq!(is_chosen(&shown, "Month"), Some(false));
    one(&shown, Role::RadioButton, "Settings");
    let month = one(&shown, Role::RadioButton, "Month");
    assert!(act(&mut p.app, month, Action::Click));
    let u = tree(&mut p.app);
    assert!(shows(&u, "chosen: Month"), "{:?}", summary(&u));
    assert_eq!(is_chosen(&u, "Month"), Some(true));
    assert_eq!(is_chosen(&u, "Week"), Some(false));
}

#[test]
fn the_buttons_card_names_the_sample_tapped() {
    let mut p = widgets_page();
    scroll_to_button(&mut p, "Filled");
    assert!(shows(&tree(&mut p.app), "tapped: none yet"));
    click(&mut p, "Tonal");
    let u = tree(&mut p.app);
    assert!(shows(&u, "tapped: Tonal"), "{:?}", summary(&u));
}

#[test]
fn the_type_card_shows_five_roles() {
    let mut p = widgets_page();
    scroll_card_into_view(&mut p, "Title 22", |u| shows(u, "Label 14"));
    let u = tree(&mut p.app);
    one(&u, Role::Heading, "Title 22");
    one(&u, Role::Heading, "Headline 18");
    assert!(shows(&u, "Label 14"), "{:?}", summary(&u));
}

#[test]
fn widgets_page_controls_do_what_they_say() {
    let mut p = widgets_page();

    click(&mut p, "Add");
    click(&mut p, "Delete");
    let u = tree(&mut p.app);
    assert!(
        u.nodes
            .iter()
            .any(|(_, n)| n.value() == Some("buttons tapped: 2")),
        "{:?}",
        summary(&u)
    );

    the_progress_bar_steps_and_sweeps(&mut p);
    the_spinner_shows_and_steps(&mut p);
    the_dialog_and_its_snackbars(&mut p);
    the_snackbars(&mut p);
}

fn the_progress_bar_steps_and_sweeps(p: &mut Phone) {
    click(p, "Step");
    let u = tree(&mut p.app);
    assert_eq!(progress(&u, "Sample progress").1.as_deref(), Some("25%"));
    click(p, "Unknown");
    let u = tree(&mut p.app);
    assert_eq!(progress(&u, "Sample progress").1, None);
    // The sweep steps 32 times a second.
    let wake = p.app.next_deadline_ns().expect("the sweep moves");
    assert!(
        wake > p.now && wake <= p.now + 34 * MS,
        "{wake} after {}",
        p.now
    );
    click(p, "Step");
    let u = tree(&mut p.app);
    assert_eq!(progress(&u, "Sample progress").1.as_deref(), Some("0%"));
    p.settle();
}

fn the_spinner_shows_and_steps(p: &mut Phone) {
    // Between two of its steps the app waits.
    click(p, "Spinner");
    let u = tree(&mut p.app);
    one(&u, Role::ProgressIndicator, "Loading…");
    let wake = p.app.next_deadline_ns().expect("it spins: the next step");
    assert!(
        wake > p.now && wake <= p.now + 125 * MS,
        "{wake} after {}",
        p.now
    );
    p.now = wake;
    assert!(p.app.frame(p.now).is_some(), "the step is drawn");
    assert!(p.app.next_deadline_ns().is_some(), "and the next one waits");
    click(p, "Spinner");
    let u = tree(&mut p.app);
    assert!(labelled(&u, Role::ProgressIndicator, "Loading…").is_empty());
    p.settle();
}

fn the_dialog_and_its_snackbars(p: &mut Phone) {
    click(p, "Open dialog");
    let u = tree(&mut p.app);
    one(&u, Role::Dialog, "Delete note?");
    assert!(
        labelled(&u, Role::Button, "Open dialog").is_empty(),
        "the page behind is out of reach"
    );
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    assert_eq!(p.depth(), 2, "Back closed the dialog, not the page");
    let u = tree(&mut p.app);
    assert!(labelled(&u, Role::Dialog, "Delete note?").is_empty());

    click(p, "Open dialog");
    click(p, "Delete");
    let u = tree(&mut p.app);
    assert!(shows(&u, "Note deleted"), "{:?}", summary(&u));
    click(p, "Undo");
    let u = tree(&mut p.app);
    assert!(shows(&u, "Note restored"));
    assert!(!shows(&u, "Note deleted"));
}

fn the_snackbars(p: &mut Phone) {
    click(p, "Show snackbar");
    let u = tree(&mut p.app);
    assert!(shows(&u, "Saved"));
    assert!(!shows(&u, "Note restored"), "replaced");
    run(p, 4_100);
    let u = tree(&mut p.app);
    assert!(!shows(&u, "Saved"), "gone after 4 s");

    click(p, "With action");
    let u = tree(&mut p.app);
    assert!(shows(&u, "Archived"));
    click(p, "Undo");
    let u = tree(&mut p.app);
    assert!(shows(&u, "Unarchived"));
    p.settle();
}

fn value_of(u: &TreeUpdate, role: Role, name: &str) -> Option<String> {
    let id = one(u, role, name);
    let node = &u.nodes.iter().find(|(n, _)| *n == id).expect("node").1;
    node.value().map(str::to_owned)
}

#[test]
fn widgets_page_shows_the_outside_crates_widgets() {
    let mut p = widgets_page();
    scroll_to_button(&mut p, "Stronger");
    let u = &tree(&mut p.app);
    let meter = |u: &TreeUpdate| value_of(u, Role::Image, "Password strength");
    assert_eq!(meter(u).as_deref(), Some("Fair, 2 of 4"));

    for want in ["Good, 3 of 4", "Strong, 4 of 4", "Too weak, 0 of 4"] {
        click(&mut p, "Stronger");
        let u = tree(&mut p.app);
        assert_eq!(meter(&u).as_deref(), Some(want));
    }
    p.settle();

    // They are below the button, out of the tree at first.
    scroll_to(&mut p, Role::Image, "Sample trend");
    let u = &tree(&mut p.app);
    assert_eq!(
        value_of(u, Role::Image, "Sample trend").as_deref(),
        Some("7 values, low 3, high 9, last 7")
    );
    // Without a native side the badge's call is answered `Missing`.
    assert_eq!(
        value_of(u, Role::Label, "Device").as_deref(),
        Some("Plugin missing")
    );
}

/// The first tree with such a node. A card that others follow is not in the last view.
fn tree_showing<'a>(trees: &'a [TreeUpdate], role: Role, label: &str) -> &'a TreeUpdate {
    let found = trees.iter().find(|u| !labelled(u, role, label).is_empty());
    found.unwrap_or_else(|| panic!("no view shows the {role:?} {label:?}"))
}

pub(super) fn scroll_to_button(p: &mut Phone, name: &str) {
    scroll_to(p, Role::Button, name);
}

/// Scrolls to the heading, then drags up slowly until `whole` holds of the tree.
fn scroll_card_into_view(p: &mut Phone, heading: &str, whole: impl Fn(&TreeUpdate) -> bool) {
    scroll_to(p, Role::Heading, heading);
    let x = super::super::W as f32 / 2.0;
    let y = super::super::H as f32 / 2.0;
    for _ in 0..20 {
        let u = tree(&mut p.app);
        if whole(&u) {
            assert!(
                !labelled(&u, Role::Heading, heading).is_empty(),
                "{heading} left"
            );
            return;
        }
        p.drag((x, y), (x, y - 80.0 * p.scale), 16, 32);
        p.settle();
    }
    panic!("the card under {heading:?} never shows whole");
}

fn scroll_to(p: &mut Phone, role: Role, name: &str) {
    for _ in 0..12 {
        let u = tree(&mut p.app);
        if !labelled(&u, role, name).is_empty() {
            return;
        }
        let scroller = u
            .nodes
            .iter()
            .find(|(_, n)| n.supports_action(Action::ScrollDown))
            .map(|(id, _)| *id)
            .expect("the page scrolls");
        assert!(act(&mut p.app, scroller, Action::ScrollDown));
        p.settle();
    }
    panic!("no {role:?} {name:?} in 12 pages");
}

/// The spinner and its words are one node.
#[test]
fn the_loading_row_is_read_once() {
    let mut p = widgets_page();
    click(&mut p, "Spinner");
    let u = tree(&mut p.app);
    one(&u, Role::ProgressIndicator, "Loading…");
    assert_eq!(super::reading(&u, "Loading…").len(), 1, "{:?}", summary(&u));
    assert!(labelled(&u, Role::ProgressIndicator, "Loading").is_empty());
    click(&mut p, "Spinner");
    p.settle();
}

/// The outside crate's badge is live too, so the status is looked for among all live lines.
#[test]
fn the_text_card_announces_what_it_says() {
    let mut p = widgets_page();
    let live = |u: &TreeUpdate| {
        u.nodes
            .iter()
            .filter(|(_, n)| n.live() == Some(Live::Polite) && n.role() == Role::Label)
            .filter_map(|(_, n)| n.value().map(str::to_owned))
            .collect::<Vec<_>>()
    };
    scroll_card_into_view(&mut p, "Text", |u| {
        !labelled(u, Role::Button, "Save").is_empty()
    });
    let u = tree(&mut p.app);
    assert!(
        live(&u).contains(&"Not saved yet".to_owned()),
        "{:?}",
        summary(&u)
    );
    assert!(shows(&u, "The status above is a live text."), "the caption");
    assert_eq!(
        super::reading(&u, "Last saved").len(),
        1,
        "the labelled caption"
    );
    click(&mut p, "Save");
    click(&mut p, "Save");
    let u = tree(&mut p.app);
    let lines = live(&u);
    assert!(lines.contains(&"Saved 2 times".to_owned()), "{lines:?}");
    assert!(!lines.contains(&"Not saved yet".to_owned()), "{lines:?}");
    assert_eq!(super::reading(&u, "Saved 2 times").len(), 1, "read once");
    p.settle();
}

#[test]
fn the_empty_card_shows_an_empty_state() {
    let mut p = widgets_page();
    scroll_to_button(&mut p, "Add note");
    let u = tree(&mut p.app);
    one(&u, Role::Heading, "No notes yet");
    assert!(
        shows(&u, "Notes you add show up here."),
        "{:?}",
        summary(&u)
    );
    click(&mut p, "Add note");
    let u = tree(&mut p.app);
    assert!(shows(&u, "button tapped: 1"), "{:?}", summary(&u));
    p.settle();
}

#[test]
fn the_tokens_card_shows_display_number_and_tiles() {
    let mut p = widgets_page();
    let mut found = None;
    for _ in 0..12 {
        let u = tree(&mut p.app);
        if !labelled(&u, Role::Heading, "Display, a page's title").is_empty() {
            found = Some(u);
            break;
        }
        let scroller = u
            .nodes
            .iter()
            .find(|(_, n)| n.supports_action(Action::ScrollDown))
            .map(|(id, _)| *id)
            .expect("the page scrolls");
        assert!(act(&mut p.app, scroller, Action::ScrollDown));
        p.settle();
    }
    let u = found.expect("the tokens card is on the page");
    assert!(shows(&u, "1,284"), "{:?}", summary(&u));
    assert!(
        labelled(&u, Role::Heading, "1,284").is_empty(),
        "Number is a plain figure"
    );
    for tile in [
        "Blue tile",
        "Orange tile",
        "Purple tile",
        "Indigo tile",
        "Green tile",
    ] {
        one(&u, Role::Image, tile);
    }
}

/// The island's pill: white fills without a border, wider than tall and narrower than half the
/// window. Nothing else on the page looks like that.
fn pills(scene: &Scene) -> Vec<f32> {
    let window = f32::from(u16::try_from(super::super::W).expect("a phone's width"));
    testing::instances(scene)
        .quads
        .iter()
        .filter(|q| {
            let a = q.fill[3];
            let white = a > 0.0 && q.fill[..3].iter().all(|c| (c - a).abs() < 1e-6);
            white
                && q.border_width == 0.0
                && q.bounds[2] > q.bounds[3]
                && q.bounds[2] < window / 2.0
        })
        .map(|q| q.bounds[2])
        .collect()
}

/// The glyphs of the page without a dialog.
fn page_glyphs(p: &mut Phone) -> usize {
    p.app.repaint_all();
    visible_glyphs(&p.frame().expect("a repainted page draws"))
}

fn open_and_draw(p: &mut Phone, name: &str, frames: usize) -> Vec<Scene> {
    let u = tree(&mut p.app);
    let id = one(&u, Role::Button, name);
    assert!(act(&mut p.app, id, Action::Click), "{name} clicks");
    (0..frames)
        .map(|_| p.frame().expect("the dialog's motion draws"))
        .collect()
}

#[test]
fn open_island_dialog_runs_the_island_motion() {
    let mut p = widgets_page();
    let page = page_glyphs(&mut p);
    let scenes = open_and_draw(&mut p, "Open island dialog", 6);
    // The frame that builds the dialog draws nothing of it. Then the pill grows, without the card's
    // content.
    assert!(
        pills(&scenes[0]).is_empty(),
        "the build frame draws no dialog"
    );
    let widths: Vec<f32> = scenes[1..]
        .iter()
        .map(|s| *pills(s).last().expect("the pill"))
        .collect();
    assert!(widths.windows(2).all(|w| w[1] > w[0]), "{widths:?}");
    for scene in &scenes {
        assert_eq!(visible_glyphs(scene), page, "the card shows no content");
    }
    assert!(visible_glyphs(&p.settle()) > page, "the card's text shows");
    let u = tree(&mut p.app);
    one(&u, Role::Dialog, "Delete note?");
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    assert_eq!(p.depth(), 2, "Back closed the dialog, not the page");
}

#[test]
fn open_dialog_keeps_the_platform_motion() {
    let mut p = widgets_page();
    let page = page_glyphs(&mut p);
    let scenes = open_and_draw(&mut p, "Open dialog", 3);
    // The platform motion moves the whole card, with its text from the first frames on.
    for scene in &scenes {
        assert!(pills(scene).is_empty(), "no pill");
    }
    assert!(visible_glyphs(&scenes[2]) > page, "the text fades in");
    p.settle();
    let u = tree(&mut p.app);
    one(&u, Role::Dialog, "Delete note?");
}

const TALL_PX: u32 = 40_000;

#[test]
fn one_panels_value_leaves_the_other() {
    let mut app = page(TALL_PX, widgets::screen);
    let place = |app: &mut TestApp, line: &str| {
        let found = lines(app, line);
        assert_eq!(found.len(), 1, "one {line:?}");
        found[0].bounds().expect("a text with bounds")
    };
    let first = place(&mut app, "Value 1");
    let second = place(&mut app, "Value 10");
    assert_eq!(first.y0, second.y0, "side by side");
    assert!(first.x1 < second.x0, "{first:?} {second:?}");

    for value in ["Value 2", "Value 3"] {
        app.accessibility_click(&button("Change first"));
        app.settle();
        assert_eq!(place(&mut app, value).x0, first.x0, "the first panel's");
        assert_eq!(place(&mut app, "Value 10"), second, "the second one stays");
    }
}

/// Leaves out Search, since two buttons have that name.
#[test]
fn widgets_page_at_rest_wants_no_frame() {
    let mut app = page(TALL_PX, widgets::screen);
    app.assert_steady();
    for name in [
        "Change first",
        "Add",
        "Edit",
        "Delete",
        "Refresh",
        "More",
        "Step",
        "Unknown",
        "Step",
        "Spinner",
        "Spinner",
        "Open dialog",
        "Cancel",
        "Open island dialog",
        "Cancel",
        "Show snackbar",
        "With action",
        "Save",
        "Add note",
        "Try again",
        "Stronger",
        "Filled",
        "Tonal",
        "Text",
    ] {
        app.accessibility_click(&button(name));
        app.settle();
    }
    // A snackbar with a button stays for 10 s.
    app.advance_ms(11_000);
    app.settle();
    app.assert_steady();
}
