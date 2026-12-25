//! The home screen, the Soft tree: its order, what its controls write, the pages its rows open,
//! the two points the device scripts rely on (the List row's Tab stop and its tap), and rule 11
//! at rest and on its events.

use accesskit::Role;
use framebind_core::{App, BackEvent, Edges, Key, KeyEvent, Modifiers, Rgba};
use framebind_test::heap;
use framebind_widgets::{ColorRole, Look, LookInput, Theme, default_theme};

use super::accessibility::{is_chosen, labelled_value, one, tree};
use super::{FRAME_NS, Phone, node_box, painter, phone, quads};
use crate::plugins::PLUGIN_COUNT;
use crate::{Gallery, Page, gallery, home_builds, probe};

/// The Poco's screen: 1268 by 2756 px at density 3.25, with the status bar and the gesture
/// handle as the recorded UI dump of `scripts/fixtures/compare/` has them.
const POCO_W: u32 = 1268;
const POCO_H: u32 = 2756;
const POCO_SCALE: f32 = 3.25;
const POCO_SAFE: Edges = Edges {
    top: 48.0,
    end: 0.0,
    bottom: 42.153847,
    start: 0.0,
};

/// The List row's centre on the Poco, in px: where `compare.sh` and `battery-ab.sh` find it
/// through a UI dump (they read the row's bounds, so no script holds these numbers; this test
/// pins what the dump will hold). Derived from the layout in this test, not measured on a phone.
const LIST_ROW_CENTRE_PX: (f32, f32) = (634.0, 1836.25);

/// How many Tab presses from launch reach the List row, as `scripts/measure.sh` sends them.
const LIST_TAB_STOPS: usize = 5;

/// The accessibility tree's `(role, name)` pairs: a node's label, or its value when it has no
/// label (a text), in tree order, for the nodes a reader meets.
fn reads(p: &mut Phone) -> Vec<(Role, String)> {
    let u = tree(&mut p.app);
    u.nodes
        .iter()
        .filter(|(_, n)| {
            matches!(
                n.role(),
                Role::Heading
                    | Role::Label
                    | Role::Button
                    | Role::RadioButton
                    | Role::Switch
                    | Role::List
                    | Role::ListItem
            )
        })
        .filter_map(|(_, n)| {
            let name = n.label().or(n.value())?;
            Some((n.role(), name.to_owned()))
        })
        .collect()
}

/// Whether `want` is a subsequence of `have`.
fn in_order(have: &[(Role, String)], want: &[(Role, &str)]) -> bool {
    let mut at = have.iter();
    want.iter()
        .all(|(role, name)| at.any(|(r, n)| r == role && n == name))
}

fn scroll_to_end(p: &mut Phone) {
    let offset = p.g.home_offset;
    p.app.update(|| offset.set(1e6));
    p.settle();
}

fn tap_node(p: &mut Phone, role: Role, name: &str) {
    let b = node_box(p, role, name);
    p.tap(b);
    p.settle();
}

fn count(p: &mut Phone) -> u32 {
    let (g, app) = (p.g, &mut p.app);
    app.update(|| g.count.get_untracked())
}

#[test]
fn home_reads_in_the_mock_ups_order() {
    let mut p = phone();
    p.settle();
    let top = reads(&mut p);
    assert!(
        in_order(
            &top,
            &[
                (Role::Heading, "Gallery"),
                (Role::Label, "11 pages and 2 plugins"),
                (Role::Heading, "Counter"),
                (Role::Label, "A signal, no rebuild"),
                (Role::Label, "0"),
                (Role::Button, "Add one"),
                (Role::Button, "Reset"),
                (Role::Label, "Theme"),
                (Role::RadioButton, "System"),
                (Role::RadioButton, "Light"),
                (Role::RadioButton, "Dark"),
                (Role::Switch, "Reduce motion"),
                (Role::List, "Pages"),
                (Role::ListItem, "List"),
            ]
        ),
        "{top:?}"
    );
    // The rows below the fold are in the tree once the page scrolls to them. The rows at the top
    // begin the page table and the rows at the end close it, in its order; between them every
    // page is read, and the list says it holds eleven.
    scroll_to_end(&mut p);
    let end = reads(&mut p);
    let rows = |read: &[(Role, String)]| -> Vec<String> {
        read.iter()
            .filter(|(role, _)| *role == Role::ListItem)
            .map(|(_, title)| title.clone())
            .collect()
    };
    let (first, last) = (rows(&top), rows(&end));
    let titles: Vec<String> = Page::ALL.iter().map(|p| p.title().to_owned()).collect();
    assert!(titles.starts_with(&first), "{first:?}");
    assert!(titles.ends_with(&last), "{last:?}");
    assert!(
        first.len() + last.len() >= titles.len(),
        "{first:?} {last:?}"
    );
    let u = tree(&mut p.app);
    let list = one(&u, Role::List, "Pages");
    let (_, node) = u
        .nodes
        .iter()
        .find(|(id, _)| *id == list)
        .expect("the list");
    assert_eq!(node.size_of_set(), Some(11), "a list of eleven");
}

#[test]
fn pages_rows_open_their_pages() {
    for (i, page) in Page::ALL.iter().enumerate() {
        let mut p = phone();
        p.open(i);
        assert_eq!(p.depth(), 2, "{} pushed", page.title());
        let u = tree(&mut p.app);
        let headings = u
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Heading && n.label() == Some(page.title()))
            .count();
        assert!(headings >= 1, "the {} page shows its title", page.title());
        assert!(p.app.back(BackEvent::Invoked));
        p.settle();
        assert_eq!(p.depth(), 1, "{} popped", page.title());
    }
}

#[test]
fn page_rows_read_the_page_table() {
    let mut p = phone();
    for page in Page::ALL {
        p.show_page_row(page.title());
        let u = tree(&mut p.app);
        let id = one(&u, Role::ListItem, page.title());
        let (_, node) = u.nodes.iter().find(|(i, _)| *i == id).expect("the row");
        let want = match page.count() {
            Some(count) => format!("{}, {count}", page.subtitle()),
            None => page.subtitle().to_owned(),
        };
        assert_eq!(node.value(), Some(want.as_str()), "{}", page.title());
    }
    assert_eq!(Page::List.count().as_deref(), Some("10,000"));
    assert_eq!(Page::Plugins.count(), Some(PLUGIN_COUNT.to_string()));
    assert_eq!(
        crate::list::ITEMS_LABEL.replace(',', ""),
        crate::list_data::ITEMS.to_string(),
        "the row's figure is the list's length"
    );
}

/// The mock-up's rows, as the table gives them: title, subtitle, symbol and figure for the six
/// pages the mock-up draws, and the same for the others (the subtitles of those are this
/// gallery's own words).
#[test]
fn the_page_table_matches_the_mock_up() {
    use framebind_widgets::icons;
    let table = [
        (Page::List, "10,000 rows", icons::LIST.name, Some("10,000")),
        (
            Page::Lists,
            "Mixed rows, grids, sections",
            icons::LAYOUT_GRID.name,
            None,
        ),
        (Page::Gestures, "Tap, drag, fling", icons::HAND.name, None),
        (
            Page::Motion,
            "Springs and tweens",
            icons::AUDIO_WAVEFORM.name,
            None,
        ),
        (Page::Text, "Shaping and wrapping", icons::TYPE.name, None),
        (
            Page::Fields,
            "Input and secrets",
            icons::TEXT_CURSOR_INPUT.name,
            None,
        ),
        (
            Page::Plugins,
            "Demo and live updates",
            icons::PLUG.name,
            Some("2"),
        ),
        (
            Page::Drawing,
            "Canvas, charts and icons",
            icons::PENCIL.name,
            None,
        ),
        (
            Page::Widgets,
            "Controls and dialogs",
            icons::LAYERS.name,
            None,
        ),
        (
            Page::Lab,
            "The renderer's scene set",
            icons::FLASK_CONICAL.name,
            None,
        ),
        (
            Page::Desktop,
            "Menus, tooltips, shortcuts",
            icons::MENU.name,
            None,
        ),
    ];
    assert_eq!(table.len(), Page::ALL.len());
    for ((page, subtitle, icon, figure), listed) in table.into_iter().zip(Page::ALL) {
        assert_eq!(page, listed, "the order of Page::ALL");
        assert_eq!(page.subtitle(), subtitle, "{}", page.title());
        assert_eq!(page.icon().name, icon, "{}", page.title());
        assert_eq!(page.count().as_deref(), figure, "{}", page.title());
    }
}

#[test]
fn counter_adds_one_and_resets() {
    let mut p = phone();
    p.settle();
    assert_eq!(count(&mut p), 0);
    tap_node(&mut p, Role::Button, "Add one");
    assert_eq!(count(&mut p), 1);
    tap_node(&mut p, Role::Button, "Add one");
    tap_node(&mut p, Role::Button, "Add one");
    assert_eq!(count(&mut p), 3);
    let u = tree(&mut p.app);
    assert_eq!(
        labelled_value(&u, "3").live(),
        Some(accesskit::Live::Polite),
        "announced"
    );
    tap_node(&mut p, Role::Button, "Reset");
    assert_eq!(count(&mut p), 0);
    // The count stops at the largest it can hold instead of wrapping to 0.
    let g = p.g;
    p.app.update(|| g.count.set(u32::MAX));
    tap_node(&mut p, Role::Button, "Add one");
    assert_eq!(count(&mut p), u32::MAX);
}

#[test]
fn subtitle_counts_the_real_pages_and_plugins() {
    assert_eq!(
        crate::home::subtitle_line(),
        format!("{} pages and {PLUGIN_COUNT} plugins", Page::ALL.len())
    );
    assert_eq!(Page::ALL.len(), 11);
    assert_eq!(PLUGIN_COUNT, 2);
    let mut p = phone();
    p.settle();
    let u = tree(&mut p.app);
    labelled_value(&u, "11 pages and 2 plugins");
}

#[test]
fn theme_control_writes_the_dark_override() {
    let mut p = phone();
    p.settle();
    let g = p.g;
    let chosen = |p: &mut Phone| p.app.update(|| g.env.dark_override.get_untracked());
    assert_eq!(chosen(&mut p), None, "follows the system at first");
    for (name, want) in [
        ("Dark", Some(true)),
        ("Light", Some(false)),
        ("System", None),
    ] {
        tap_node(&mut p, Role::RadioButton, name);
        assert_eq!(chosen(&mut p), want, "{name}");
        let u = tree(&mut p.app);
        for other in ["System", "Light", "Dark"] {
            assert_eq!(is_chosen(&u, other), Some(other == name), "{name}: {other}");
        }
    }
    // A choice past the end of the control changes nothing.
    p.app.update(|| g.choose_theme(7));
    assert_eq!(chosen(&mut p), None);
}

#[test]
fn reduce_motion_switch_writes_the_override() {
    let mut p = phone();
    p.settle();
    let g = p.g;
    let read = |p: &mut Phone| {
        p.app.update(|| {
            (
                g.env.reduce_motion_override.get_untracked(),
                g.env.reduce_motion.get_untracked(),
            )
        })
    };
    let toggled = |p: &mut Phone| {
        let u = tree(&mut p.app);
        let id = one(&u, Role::Switch, "Reduce motion");
        let (_, node) = u.nodes.iter().find(|(i, _)| *i == id).expect("switch");
        node.toggled()
    };
    assert_eq!(read(&mut p), (None, false));
    assert_eq!(toggled(&mut p), Some(accesskit::Toggled::False));
    tap_node(&mut p, Role::Switch, "Reduce motion");
    assert_eq!(read(&mut p), (Some(true), true), "on: the app's choice");
    assert_eq!(toggled(&mut p), Some(accesskit::Toggled::True));
    tap_node(&mut p, Role::Switch, "Reduce motion");
    assert_eq!(read(&mut p), (Some(false), false), "off: the app's choice");
    // The system's setting no longer decides once the app has chosen.
    p.app.set_reduce_motion(true);
    p.settle();
    assert_eq!(read(&mut p), (Some(false), false));
    assert_eq!(toggled(&mut p), Some(accesskit::Toggled::False));
}

#[test]
fn reduce_motion_switch_shows_the_system_setting() {
    let mut p = phone();
    p.app.set_reduce_motion(true);
    p.settle();
    let u = tree(&mut p.app);
    let id = one(&u, Role::Switch, "Reduce motion");
    let (_, node) = u.nodes.iter().find(|(i, _)| *i == id).expect("switch");
    assert_eq!(node.toggled(), Some(accesskit::Toggled::True));
}

/// A look whose Filled fill is `fill`, so that a look change shows in a quad.
pub(super) fn filled_with(fill: Rgba) -> Look {
    fn red(input: LookInput) -> Theme {
        recolour(input, Rgba(200, 40, 40, 255))
    }
    fn blue(input: LookInput) -> Theme {
        recolour(input, Rgba(30, 90, 220, 255))
    }
    fn recolour(input: LookInput, fill: Rgba) -> Theme {
        let mut themed = default_theme(input.dark);
        themed.colors = themed
            .colors
            .with_role(ColorRole::Primary, fill)
            .with_role(ColorRole::PrimaryFill, fill);
        themed
    }
    if fill == Rgba(200, 40, 40, 255) {
        Look::new(red)
    } else {
        Look::new(blue)
    }
}

#[test]
fn home_builds_once_across_a_look_change() {
    let mut p = phone();
    p.settle();
    assert_eq!(home_builds(), 1);
    let elements = framebind_core::testing::AppCounts::of(&p.app).live_elements;
    for fill in [Rgba(200, 40, 40, 255), Rgba(30, 90, 220, 255)] {
        p.app
            .update(|| framebind_widgets::set_look(filled_with(fill)));
        let scene = p.settle();
        assert!(
            !quads(&scene, fill).is_empty(),
            "Home paints the look's fill {fill:?}"
        );
    }
    p.app.set_system_dark(true);
    p.settle();
    assert_eq!(home_builds(), 1, "Home is built once");
    assert_eq!(
        framebind_core::testing::AppCounts::of(&p.app).live_elements,
        elements,
        "no element made"
    );
}

#[test]
fn home_follows_font_scale_without_rebuild() {
    let mut p = phone();
    let small = p.settle();
    let elements = framebind_core::testing::AppCounts::of(&p.app).live_elements;
    let area = |s: &framebind_core::Scene| -> f32 {
        framebind_core::testing::instances(s)
            .glyphs
            .iter()
            .map(|g| g.bounds[2] * g.bounds[3])
            .sum()
    };
    p.app.set_font_scale(1.5);
    let large = p.settle();
    assert!(area(&large) > area(&small), "the text grows");
    p.app.set_font_weight_adjustment(300);
    p.settle();
    assert_eq!(home_builds(), 1, "built once");
    assert_eq!(
        framebind_core::testing::AppCounts::of(&p.app).live_elements,
        elements,
        "nothing rebuilt"
    );
}

#[test]
fn home_at_rest_wants_no_frame() {
    let mut p = phone();
    p.settle();
    for _ in 0..3 {
        p.now += FRAME_NS;
        assert!(p.app.frame(p.now).is_none(), "no frame at rest");
    }
    // A control that was used rests again too.
    tap_node(&mut p, Role::Switch, "Reduce motion");
    tap_node(&mut p, Role::RadioButton, "Dark");
    tap_node(&mut p, Role::Button, "Add one");
    p.now += FRAME_NS;
    assert!(p.app.frame(p.now).is_none(), "no frame after the events");
}

/// The heap operations of an event and the frames it causes, until the app rests.
pub(super) fn ops_until_rest(p: &mut Phone, event: impl FnOnce(&mut Phone)) -> u64 {
    let ((), event_ops) = heap::count(|| event(p));
    let mut total = event_ops;
    for _ in 0..600 {
        p.now += FRAME_NS;
        let (frame, ops) = heap::count(|| p.app.frame(p.now));
        total += ops;
        if frame.is_none_or(|f| !f.wants_next) {
            return total;
        }
    }
    panic!("the app never rested");
}

/// A tap on Add one, from the touch down to the settled frame, in heap operations: the event, the
/// count shaped again and the frames that draw it. The tab form's shell, two boxes more above the
/// page than the old one, adds 30 (the same with the bar left out). 424 on rustybuzz 0.20.1:
/// the frames lay out text twice and shape one run, and harfrust saves 30 operations a layout
/// (the line metrics build no face) and 26 a run (2026-12-12). 338 before the home screen's root
/// became the layout's keyed child, one box and one keyed binding more (2026-12-14). 354 before
/// each font kept its shape plans (2026-12-15): the one run shaped finds its plan, 29 fewer.
/// 325 before a run's glyphs went straight into the paragraph's list, with no list of the
/// run's own (2026-12-15): 2 fewer. 323 before effect and memo reruns kept their lists' room
/// (2026-12-17).
const ADD_ONE_OPS: u64 = 287;
/// A tap on the Reduce motion row, to the end of the knob's slide. 316 before effect and memo
/// reruns kept their lists' room (2026-12-17), when each frame of the slide reran the knob's
/// binding with lists of its own.
const REDUCE_MOTION_OPS: u64 = 172;

#[test]
fn add_one_and_the_switch_cost_their_pinned_counts() {
    let mut p = phone();
    p.settle();
    let add = node_box(&mut p, Role::Button, "Add one");
    // One warm-up tap, which makes the count's glyphs.
    p.tap(add);
    p.settle();
    let ops = ops_until_rest(&mut p, |p| p.tap(add));
    assert_eq!(ops, ADD_ONE_OPS, "a tap on Add one");
    let row = node_box(&mut p, Role::Switch, "Reduce motion");
    let ops = ops_until_rest(&mut p, |p| p.tap(row));
    assert_eq!(ops, REDUCE_MOTION_OPS, "a tap on Reduce motion");
}

/// A phone with the Poco's size, for the two tests of the script points.
fn poco() -> Phone {
    let mut app = App::new(painter(), gallery);
    app.set_viewport(POCO_W, POCO_H, POCO_SCALE);
    app.set_safe_area(POCO_SAFE);
    let g: Gallery = probe().expect("App::new builds the gallery");
    Phone {
        app,
        g,
        now: 0,
        scale: POCO_SCALE,
    }
}

/// The two numbers a script and this test share: `scripts/measure.sh` sends this many Tab
/// presses before Enter, and the test reads the number from the script.
fn script_tab_stops() -> usize {
    let script = include_str!("../../../../scripts/measure.sh");
    let line = script
        .lines()
        .find(|l| l.starts_with("LIST_TAB_STOPS="))
        .expect("measure.sh names the Tab stops of the List row");
    line["LIST_TAB_STOPS=".len()..]
        .trim()
        .parse()
        .expect("a number")
}

#[test]
fn list_row_is_the_scripts_tab_stop() {
    assert_eq!(script_tab_stops(), LIST_TAB_STOPS, "measure.sh agrees");
    let mut p = phone();
    p.settle();
    let tab = KeyEvent::new(Key::Tab, Modifiers::default());
    let focused = |p: &mut Phone| {
        let u = tree(&mut p.app);
        let (_, node) = u.nodes.iter().find(|(id, _)| *id == u.focus)?;
        Some((node.role(), node.label()?.to_owned()))
    };
    assert_eq!(focused(&mut p), None, "nothing has the focus at launch");
    // Add one, Reset, the Theme control, the Reduce motion row, then the List row.
    let stops = [
        (Role::Button, "Add one"),
        (Role::Button, "Reset"),
        // The control is one stop, entered at the chosen segment.
        (Role::RadioButton, "System"),
        (Role::Switch, "Reduce motion"),
        (Role::ListItem, "List"),
    ];
    for (n, (role, name)) in stops.iter().enumerate() {
        assert!(p.app.key_event(tab), "Tab {}", n + 1);
        assert_eq!(
            focused(&mut p),
            Some((*role, (*name).to_owned())),
            "after {} Tab presses",
            n + 1
        );
    }
    assert_eq!(stops.len(), LIST_TAB_STOPS);
    assert!(
        p.app
            .key_event(KeyEvent::new(Key::Enter, Modifiers::default()))
    );
    p.settle();
    assert_eq!(p.depth(), 2, "Enter opens the List page");
    let u = tree(&mut p.app);
    one(&u, Role::Heading, "List");
}

#[test]
fn list_row_centre_is_the_scripts_tap() {
    let mut p = poco();
    p.settle();
    let row = node_box(&mut p, Role::ListItem, "List");
    let centre = (row[0] + row[2] / 2.0, row[1] + row[3] / 2.0);
    assert_eq!(centre, LIST_ROW_CENTRE_PX, "the List row's centre, px");
    assert!(
        row[1] + row[3] < POCO_H as f32 - POCO_SAFE.bottom * POCO_SCALE,
        "the row shows whole without scrolling"
    );
    // A tap there, as the scripts send it, opens the page.
    p.tap([centre.0, centre.1, 0.0, 0.0]);
    p.settle();
    assert_eq!(p.depth(), 2, "the tap opens the List page");
    // The List page's markers the scripts look for are in the tree.
    let u = tree(&mut p.app);
    one(&u, Role::ListItem, "Row 1");
}
