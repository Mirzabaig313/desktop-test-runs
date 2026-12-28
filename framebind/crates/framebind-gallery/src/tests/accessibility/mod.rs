use accesskit::{Action, ActionRequest, Live, NodeId, Role, Toggled, TreeId, TreeUpdate};
use framebind_core::testing;
use framebind_core::{App, InputKind, Key, KeyEvent, Modifiers};
use framebind_widgets::default_theme;

use framebind_core::plugin::{Outgoing, PluginError, TestNative, Writer};
use framebind_test::{Finder, TestApp};

use super::{Phone, SCALE, field_boxes, page_quads, phone};
use crate::ThemeMode;

/// The app's tree, checked the way a platform adapter takes it: building a consumer tree
/// from it panics when it is malformed.
pub(super) fn tree(app: &mut App) -> TreeUpdate {
    let update = app.accessibility_tree();
    drop(accesskit_consumer::Tree::new(update.clone(), false));
    update
}

/// Runs `action` on `id`, as a service does.
pub(super) fn act(app: &mut App, id: NodeId, action: Action) -> bool {
    app.accessibility_action(ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: id,
        data: None,
    })
}

/// Each node's role, label and value, for failure messages.
fn summary(u: &TreeUpdate) -> Vec<(Role, Option<&str>, Option<&str>)> {
    u.nodes
        .iter()
        .map(|(_, n)| (n.role(), n.label(), n.value()))
        .collect()
}

/// Every node of `role` labelled `label`, in tree order.
fn labelled(u: &TreeUpdate, role: Role, label: &str) -> Vec<NodeId> {
    u.nodes
        .iter()
        .filter(|(_, n)| n.role() == role && n.label() == Some(label))
        .map(|(id, _)| *id)
        .collect()
}

/// The one node of `role` labelled `label`.
pub(super) fn one(u: &TreeUpdate, role: Role, label: &str) -> NodeId {
    let found = labelled(u, role, label);
    assert_eq!(found.len(), 1, "one {role:?} {label:?} in {:?}", summary(u));
    found[0]
}

/// Whether the radio labelled `name` is the chosen one of its set: `None` when it carries no
/// state.
pub(super) fn is_chosen(u: &TreeUpdate, name: &str) -> Option<bool> {
    let id = one(u, Role::RadioButton, name);
    let (_, node) = u.nodes.iter().find(|(i, _)| *i == id).expect("the node");
    node.toggled().map(|t| t == Toggled::True)
}

/// Every node with something a service may read out (its label, value, description or
/// placeholder) that holds `needle`.
pub(super) fn holding(u: &TreeUpdate, needle: &str) -> Vec<NodeId> {
    u.nodes
        .iter()
        .filter(|(_, n)| {
            [n.label(), n.value(), n.description(), n.placeholder()]
                .into_iter()
                .flatten()
                .any(|s| s.contains(needle))
        })
        .map(|(id, _)| *id)
        .collect()
}

/// Every node with something a service may read out that is exactly `line`.
fn reading(u: &TreeUpdate, line: &str) -> Vec<NodeId> {
    u.nodes
        .iter()
        .filter(|(_, n)| {
            [n.label(), n.value(), n.description(), n.placeholder()]
                .into_iter()
                .flatten()
                .any(|s| s == line)
        })
        .map(|(id, _)| *id)
        .collect()
}

/// Whether a node of `role` named `name` is in the tree.
pub(super) fn has_node(p: &mut Phone, role: Role, name: &str) -> bool {
    !labelled(&tree(&mut p.app), role, name).is_empty()
}

/// Whether the tree reads `text` out as a label or a value: a snackbar's message is a text.
pub(super) fn says(p: &mut Phone, text: &str) -> bool {
    tree(&mut p.app)
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some(text) || n.value() == Some(text))
}

/// Whether `u` has a button named "Back".
pub(super) fn has_back(u: &TreeUpdate) -> bool {
    !labelled(u, Role::Button, "Back").is_empty()
}

/// The text (value, else label) of the one node that holds `needle`.
pub(super) fn line_holding(u: &TreeUpdate, needle: &str) -> String {
    let found = holding(u, needle);
    assert_eq!(found.len(), 1, "one line holds {needle:?}");
    let (_, n) = u
        .nodes
        .iter()
        .find(|(id, _)| *id == found[0])
        .expect("node");
    n.value().or(n.label()).expect("text").to_owned()
}

/// The accessibility tree's `(role, name)` pairs a reader meets, in tree order: a node's
/// label, or its value when it has no label (a text).
pub(super) fn reads(p: &mut Phone) -> Vec<(Role, String)> {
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
pub(super) fn in_order(have: &[(Role, String)], want: &[(Role, &str)]) -> bool {
    let mut at = have.iter();
    want.iter()
        .all(|(role, name)| at.any(|(r, n)| r == role && n == name))
}

/// Clicks the one node of `role` named `name` in `u`, the tree the caller just read, as a service
/// does. It does not settle: each caller lets the app run its own way.
pub(super) fn click_in(p: &mut Phone, u: &TreeUpdate, role: Role, name: &str) {
    assert!(
        act(&mut p.app, one(u, role, name), Action::Click),
        "{name} clicks"
    );
}

/// The statistics line the accessibility tests send the host.
const STATS_LINE: &str = "ui 0.45 ms · render 0.35 ms · gpu 0.30 ms";

/// The settled tree, after checking that every button and text input in it has a name and
/// that the statistics line is not in it: no node of any page holds "gpu", except the lab
/// page, which is held to the line's whole text.
fn checked(p: &mut Phone, page: &str) -> TreeUpdate {
    p.settle();
    let u = tree(&mut p.app);
    let consumer = accesskit_consumer::Tree::new(u.clone(), false);
    let state = consumer.state();
    for (id, n) in &u.nodes {
        let input = state
            .node_by_tree_local_id(*id, TreeId::ROOT)
            .expect("in the tree")
            .is_text_input();
        let control = matches!(n.role(), Role::Button | Role::RadioButton | Role::Tab);
        if control || input {
            assert!(
                n.label().is_some_and(|l| !l.trim().is_empty()),
                "{page}: unnamed {:?} in {:?}",
                n.role(),
                summary(&u)
            );
        }
    }
    if page == "Lab" {
        // The lab page shows numbers of its own, which say "gpu" too: only the
        // statistics line's whole text, the one sent or the placeholder, must be absent.
        for stats in [STATS_LINE, crate::NO_STATS] {
            assert_eq!(
                reading(&u, stats),
                [],
                "{page}: the statistics line is never read: {:?}",
                summary(&u)
            );
        }
    } else {
        assert_eq!(
            holding(&u, "gpu"),
            [],
            "{page}: the statistics line is never read: {:?}",
            summary(&u)
        );
    }
    u
}

/// Scrolls the first scroller that offers it forward a page at a time, as a service does,
/// at most `pages` times; each tree on the way, checked. Stops at the end.
fn scroll_through(p: &mut Phone, page: &str, pages: usize) -> Vec<TreeUpdate> {
    let mut trees = vec![checked(p, page)];
    for _ in 0..pages {
        let u = trees.last().expect("one at least");
        let Some(scroller) = u
            .nodes
            .iter()
            .find(|(_, n)| n.supports_action(Action::ScrollDown))
            .map(|(id, _)| *id)
        else {
            break;
        };
        if !act(&mut p.app, scroller, Action::ScrollDown) {
            break;
        }
        trees.push(checked(p, page));
    }
    trees
}

#[test]
fn every_gallery_page_is_labelled() {
    let mut p = phone();
    let g = p.g;
    // A statistics line as the host sends it every frame.
    p.app.set_frame_stats(STATS_LINE.to_owned());
    checked(&mut p, "Home");
    assert!(
        p.app
            .update(|| g.env.frame_stats.with(|s| s.contains("gpu"))),
        "the app holds the line"
    );
    // Each page, and whether it fits on the phone: the list never ends, the Lists page has
    // no row yet, and the Motion, Text,
    // Fields, Plugins (since its Live update card came), Drawing (since its Icons card came),
    // Widgets (since its "From an outside crate" card came) and Desktop (since its Expanders
    // card came) pages are taller than the phone.
    let pages = [
        ("List", false),
        ("Lists", true),
        ("Gestures", true),
        ("Motion", false),
        ("Text", false),
        ("Fields", false),
        ("Plugins", false),
        ("Drawing", false),
        ("Widgets", false),
        ("Lab", false),
        ("Desktop", false),
    ];
    for (page, (title, fits)) in pages.into_iter().enumerate() {
        p.open(page);
        // The Plugins page is the tallest: its last card, App settings, is many pages down.
        let steps = if title == "Plugins" { 60 } else { 12 };
        let trees = scroll_through(&mut p, title, steps);
        if title == "Plugins" {
            let last = trees.last().expect("one tree at least");
            one(last, Role::RadioButton, "Dark");
        }
        if fits {
            assert_eq!(trees.len(), 1, "{title} fits: no page to scroll to");
        } else {
            assert!(trees.len() > 1, "{title} scrolls");
        }
        if title == "List" {
            assert_eq!(trees.len(), 13, "the list never ends");
        }
        let back = one(&trees[0], Role::Button, "Back");
        assert!(act(&mut p.app, back, Action::Click), "{title}: Back clicks");
        p.settle();
        assert_eq!(p.depth(), 1, "{title}: Back pops the page");
    }

    // The home screen, from its top, page by page to its end: the theme chooser is at the top and the
    // Pages rows below it, each in some view of the scroll, a row below the fold being
    // out of the tree.
    let offset = p.g.home_offset;
    p.app.update(|| offset.set(0.0));
    let trees = scroll_through(&mut p, "Home", 20);
    assert!(trees.len() > 1, "the home screen scrolls");
    for name in ["System", "Light", "Dark"] {
        one(&trees[0], Role::RadioButton, name);
    }
    for title in [
        "List", "Gestures", "Motion", "Text", "Fields", "Plugins", "Drawing", "Widgets", "Lab",
        "Desktop",
    ] {
        assert!(
            trees
                .iter()
                .any(|u| !labelled(u, Role::ListItem, title).is_empty()),
            "the Pages list opens {title}"
        );
    }
}

/// At font scale 2 the Pages rows grow with their text instead of cutting it, stay inside
/// their group, and every one is in the tree and works.
#[test]
fn pages_rows_grow_inside_their_group_at_font_scale_2() {
    let mut p = phone();
    p.app.set_font_scale(2.0);
    p.settle();
    let trees = scroll_through(&mut p, "Home", 40);
    let group = trees[0]
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::List && n.label() == Some("Pages"))
        .or_else(|| {
            trees[trees.len() - 1]
                .nodes
                .iter()
                .find(|(_, n)| n.role() == Role::List && n.label() == Some("Pages"))
        })
        .and_then(|(_, n)| n.bounds())
        .expect("the Pages list");
    for title in [
        "List", "Gestures", "Motion", "Text", "Fields", "Plugins", "Drawing", "Widgets", "Lab",
        "Desktop",
    ] {
        let found = trees.iter().find_map(|u| {
            let id = labelled(u, Role::ListItem, title).first().copied()?;
            u.nodes.iter().find(|(i, _)| *i == id)?.1.bounds()
        });
        let row = found.unwrap_or_else(|| panic!("{title} in the tree"));
        assert!(
            row.x0 >= group.x0 - 0.01 && row.x1 <= group.x1 + 0.01,
            "{title}: {row:?} in {group:?}"
        );
        // A row cut by the page's bottom edge, the tab bar's top, has its box cut there.
        assert!(
            row.height() > 68.0 || row.y1 > f64::from(super::H as f32 / super::SCALE - 105.0),
            "{title}: grown with the text: {row:?}"
        );
    }
    let last = trees.last().expect("one at least");
    assert!(act(
        &mut p.app,
        one(last, Role::ListItem, "Desktop"),
        Action::Click
    ));
    p.settle();
    assert_eq!(p.depth(), 2, "the last row, below the rest, opens its page");
}

/// Scrolled by set amounts, every Pages row that shows is in the tree where the scroll moved
/// it to, and the last one still works by touch. On a short phone, so the home screen
/// scrolls at the phone's width.
#[test]
fn page_rows_stay_in_the_tree_while_the_home_screen_scrolls() {
    let titles = [
        "List", "Lists", "Gestures", "Motion", "Text", "Fields", "Plugins", "Drawing", "Widgets",
        "Lab", "Desktop",
    ];
    // 1200 px for the page, and the tab bar under it.
    let height = 1200 + (super::BAR_DP * super::SCALE) as u32;
    let mut p = super::phone_with(
        super::painter(),
        super::W,
        height,
        framebind_core::Edges::ZERO,
    );
    p.settle();
    let offset = p.g.home_offset;
    // The List row's top without scroll, in dp, and the distance between two rows (a row
    // and its separator): 112 for the bar and the subtitle, the two cards and the header.
    let (first_top, pitch) = (483.0_f32, 69.0_f32);
    for dp in [200.0_f32, 260.0] {
        p.app.update(|| offset.set(dp));
        p.settle();
        assert_eq!(p.app.update(|| offset.get_untracked()), dp, "not clamped");
        let u = checked(&mut p, "Home");
        let mut shown = 0;
        for (i, title) in titles.iter().enumerate() {
            let Some(id) = labelled(&u, Role::ListItem, title).first().copied() else {
                continue;
            };
            let top = u
                .nodes
                .iter()
                .find(|(n, _)| *n == id)
                .and_then(|(_, n)| n.bounds());
            let top = top.expect("a row with bounds").y0 as f32;
            let moved = first_top + pitch * i as f32 - dp;
            // A row cut by the screen's top edge has its box cut there.
            assert!(
                (top - moved).abs() < 0.5 || (top == 0.0 && moved < 0.0),
                "{title} at {dp} dp: at {top}, expected {moved}"
            );
            shown += 1;
        }
        assert!(shown >= 3, "rows show at {dp} dp: {shown}");
    }
    p.app.update(|| offset.set(1e6));
    p.settle();
    let lab = super::node_box(&mut p, Role::ListItem, "Lab");
    p.tap(lab);
    p.settle();
    assert_eq!(p.depth(), 2, "a tap on Lab opens it");
}

#[test]
fn the_drawing_page_names_its_chart_and_shapes() {
    let mut p = phone();
    p.open(super::DRAWING);
    let u = checked(&mut p, "Drawing");
    let name = |seed| {
        let v = crate::drawing::series(seed);
        let high = v.iter().copied().fold(0.0_f32, f32::max);
        let low = v.iter().copied().fold(1.0_f32, f32::min);
        let n = crate::drawing::POINTS;
        format!("Line chart, {n} points from {low:.2} to {high:.2}")
    };
    one(&u, Role::Image, &name(1));
    for shape in ["Filled", "Stroked", "Shadowed", "Clipped"] {
        labelled_value(&u, shape);
    }
    // The shape drawings are hidden: the names under them say what they show. The only
    // other images are the icons, each named by its Lucide name.
    let icon_names: Vec<&str> = framebind_widgets::icons::ALL
        .iter()
        .map(|i| i.name)
        .collect();
    let images = u.nodes.iter().filter(|(_, n)| {
        n.role() == Role::Image && !n.label().is_some_and(|l| icon_names.contains(&l))
    });
    assert_eq!(images.count(), 1, "{:?}", summary(&u));
    // New data, clicked as a service does: the chart's name follows its data.
    let new_data = one(&u, Role::Button, "New data");
    assert!(act(&mut p.app, new_data, Action::Click));
    assert_ne!(name(1), name(2), "the two data sets differ");
    let u = checked(&mut p, "Drawing");
    one(&u, Role::Image, &name(2));
}

#[test]
fn drawing_page_names_every_icon_at_both_sizes() {
    let mut p = phone();
    p.open(super::DRAWING);
    let trees = scroll_through(&mut p, "Drawing", 12);
    let last = trees.last().expect("one at least");
    // Every icon is named once in each grid (told apart by their boxes' size, in dp), in
    // the trees met while scrolling: twice in all.
    let in_grid = |u: &TreeUpdate, name: &str, size: f32| {
        u.nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Image && n.label() == Some(name))
            .filter(|(_, n)| {
                n.bounds()
                    .is_some_and(|b| (b.width() - f64::from(size)).abs() < 0.01)
            })
            .count()
    };
    for icon in framebind_widgets::icons::ALL {
        let per_grid: Vec<usize> = crate::drawing::ICON_SIZES
            .iter()
            .map(|&(size, _)| {
                trees
                    .iter()
                    .map(|u| in_grid(u, icon.name, size))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        assert_eq!(per_grid, [1, 1], "{} once in each grid", icon.name);
    }
    // At the page's end both grids show whole.
    for icon in framebind_widgets::icons::ALL {
        assert_eq!(
            labelled(last, Role::Image, icon.name).len(),
            2,
            "{} at both sizes: {:?}",
            icon.name,
            summary(last)
        );
    }
    // Drawn as tinted masks, each size in its role's colour, with nothing refused.
    p.app.repaint_all();
    let scene = p.settle();
    let colors = default_theme(false).colors;
    for (size, role) in crate::drawing::ICON_SIZES {
        let px = (size * SCALE).round();
        let px = px + px % 2.0;
        let tint = framebind_render::color::to_linear_premul(colors.get(role));
        let drawn = testing::instances(&scene)
            .glyphs
            .iter()
            .filter(|g| g.bounds[2] == px && g.color == tint)
            .count();
        assert_eq!(
            drawn,
            framebind_widgets::icons::ALL.len(),
            "{size} dp icons in {role:?}"
        );
    }
    assert_eq!(p.app.take_warnings(), []);
}

#[test]
fn theme_chooser_marks_the_current_theme() {
    let mut p = phone();
    let u = checked(&mut p, "Home");
    let selected = |u: &TreeUpdate| -> Vec<Option<bool>> {
        ["System", "Light", "Dark"]
            .iter()
            .map(|name| is_chosen(u, name))
            .collect()
    };
    // The control is under the title, in the first view of the scroll.
    assert_eq!(selected(&u), [Some(true), Some(false), Some(false)]);

    let dark = one(&u, Role::RadioButton, "Dark");
    assert!(act(&mut p.app, dark, Action::Click));
    let u = checked(&mut p, "Home");
    assert_eq!(selected(&u), [Some(false), Some(false), Some(true)]);
    let g = p.g;
    assert!(p.app.update(|| {
        ThemeMode::from_override(g.env.dark_override.get_untracked()) == ThemeMode::Dark
    }));
}

/// The one label node whose value is `value`.
pub(super) fn labelled_value<'u>(u: &'u TreeUpdate, value: &str) -> &'u accesskit::Node {
    let found: Vec<_> = u
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Label && n.value() == Some(value))
        .collect();
    assert_eq!(found.len(), 1, "one label {value:?} in {:?}", summary(u));
    &found[0].1
}

#[test]
fn tap_counts_are_announced_not_headings() {
    let mut p = phone();
    let u = checked(&mut p, "Home");
    assert_eq!(labelled(&u, Role::Heading, "0"), [], "{:?}", summary(&u));
    assert_eq!(labelled_value(&u, "0").live(), Some(Live::Polite));
    let plus = one(&u, Role::Button, "Add one");
    assert!(act(&mut p.app, plus, Action::Click));
    let u = checked(&mut p, "Home");
    assert_eq!(labelled_value(&u, "1").live(), Some(Live::Polite));
    // Still one label after it changed, never a heading.
    assert_eq!(labelled(&u, Role::Heading, "1"), [], "{:?}", summary(&u));

    // The Gestures count is in Title type: its name keeps it a label, read "Taps, 0 taps".
    p.open(crate::Page::Gestures.index());
    let u = checked(&mut p, "Gestures");
    assert_eq!(labelled(&u, Role::Heading, "0 taps"), []);
    let count = labelled_value(&u, "0 taps");
    assert_eq!(count.label(), Some("Taps"));
    assert_eq!(count.live(), Some(Live::Polite));
    let tap = one(&u, Role::Button, "Tap");
    assert!(act(&mut p.app, tap, Action::Click));
    let u = checked(&mut p, "Gestures");
    let count = labelled_value(&u, "1 taps");
    assert_eq!(count.label(), Some("Taps"));
    assert_eq!(count.live(), Some(Live::Polite));
    assert_eq!(
        labelled(&u, Role::Heading, "1 taps"),
        [],
        "{:?}",
        summary(&u)
    );
}

#[test]
fn gestures_page_works_without_gestures() {
    let mut p = phone();
    let scene = p.open(crate::Page::Gestures.index());
    let u = checked(&mut p, "Gestures");

    // The long-press target takes a click instead of a hold.
    let target = one(&u, Role::Button, "press and hold here");
    let live = |u: &TreeUpdate, id| {
        let (_, n) = u.nodes.iter().find(|(i, _)| *i == id).expect("there");
        n.live()
    };
    assert_eq!(
        live(&u, target),
        Some(Live::Polite),
        "its change is announced"
    );
    assert_eq!(labelled(&u, Role::Heading, "Drag me anywhere"), []);
    assert!(act(&mut p.app, target, Action::Click));
    let u = tree(&mut p.app);
    let held = one(&u, Role::Button, "long-pressed");
    assert_eq!(live(&u, held), Some(Live::Polite));
    // Its Headline text changed and stays hidden: no second stop.
    assert_eq!(
        labelled(&u, Role::Heading, "long-pressed"),
        [],
        "{:?}",
        summary(&u)
    );

    // The drag card is one stop that moves to the centre and springs back, as if dragged
    // there and let go: from a service's click, and from Tab then Enter on a keyboard.
    let surface = default_theme(false).colors.surface;
    let card = *page_quads(&scene, surface).last().expect("the drag card");
    let centres = |p: &mut Phone| {
        let moved = *page_quads(&p.frame().expect("the card moves"), surface)
            .last()
            .expect("the drag card");
        assert!(moved[0] - card[0] > 20.0 * SCALE, "{moved:?} {card:?}");
        let rest = p.settle();
        let back = *page_quads(&rest, surface).last().expect("the drag card");
        assert!(
            (back[0] - card[0]).abs() < 0.5 && (back[1] - card[1]).abs() < 0.5,
            "springs back to its origin: {back:?} {card:?}"
        );
    };
    assert_eq!(
        labelled(&u, Role::Button, "Move to centre"),
        [],
        "one stop only"
    );
    let drag = one(&u, Role::Button, CARD);
    assert!(act(&mut p.app, drag, Action::Click));
    centres(&mut p);

    let tab = KeyEvent::new(Key::Tab, Modifiers::default());
    let mut steps = 0;
    while tree(&mut p.app).focus != drag {
        assert!(p.app.key_event(tab), "Tab moves the focus");
        p.settle();
        steps += 1;
        assert!(steps < 12, "Tab reaches the card");
    }
    assert!(
        p.app
            .key_event(KeyEvent::new(Key::Enter, Modifiers::default()))
    );
    centres(&mut p);
}

/// The drag card's name: what activating it does.
const CARD: &str = "Draggable card. Activate to move to centre";

#[test]
fn password_in_the_tree_only_while_revealed() {
    let mut p = phone();
    let (s, scene) = p.open_fields();
    let boxes = field_boxes(&scene);
    p.tap(boxes[0]);
    p.commit("Al");
    p.tap(boxes[2]);
    p.commit("hunter2");
    assert_eq!(
        p.app.update(|| s.password.with(|b| b.text().to_owned())),
        "hunter2"
    );

    // Masked: no node holds it, only bullets.
    let u = checked(&mut p, "Fields");
    assert_eq!(holding(&u, "hunter"), [], "{:?}", summary(&u));
    let field = one(&u, Role::PasswordInput, "Password");
    let (_, node) = u.nodes.iter().find(|(id, _)| *id == field).expect("there");
    assert_eq!(node.value(), Some("•••••••"));

    // Shown: the field's own node and its runs hold it; the echo line and every label
    // still don't.
    let eye = one(&u, Role::Button, "Show password");
    assert!(act(&mut p.app, eye, Action::Click));
    let u = checked(&mut p, "Fields");
    let (_, eye_node) = u
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Show password"))
        .expect("the eye");
    assert_eq!(eye_node.toggled(), Some(Toggled::True));
    let field = one(&u, Role::TextInput, "Password");
    let (_, node) = u.nodes.iter().find(|(id, _)| *id == field).expect("there");
    assert_eq!(node.value(), Some("hunter2"));
    let runs = node.children();
    for id in holding(&u, "hunter") {
        assert!(
            id == field || runs.contains(&id),
            "only the field and its runs: {:?}",
            summary(&u)
        );
    }
    assert!(
        u.nodes
            .iter()
            .all(|(_, n)| n.label().is_none_or(|l| !l.contains("hunter"))),
        "no label: {:?}",
        summary(&u)
    );
    // No keyboard is up, so the bar ends the page and the echo line lies under it: a drag
    // brings the line up.
    let x = super::W as f32 / 2.0;
    p.drag(
        (x, super::H as f32 * 0.8),
        (x, super::H as f32 * 0.2),
        20,
        30,
    );
    let u = checked(&mut p, "Fields");
    let echo = p.echo(s);
    let echo_line = labelled_value(&u, &echo);
    assert!(!echo_line.value().is_some_and(|v| v.contains("hunter")));

    masked_after_tab_and_below(&mut p);
}

/// Tab from the shown password to the note, then the page down to its end: no node holds
/// the password at any point.
fn masked_after_tab_and_below(p: &mut Phone) {
    // Tab moves on (to the eye, then to the note): the field masks again, and no node
    // holds the password.
    let tab = KeyEvent::new(Key::Tab, Modifiers::default());
    let mut steps = 0;
    while p.app.input_config().map(|c| c.kind) != Some(InputKind::Multiline) {
        assert!(p.app.key_event(tab), "Tab moves the focus");
        p.settle();
        steps += 1;
        assert!(steps < 6, "Tab reaches the note");
    }
    let mut u = checked(p, "Fields");
    assert_eq!(holding(&u, "hunter"), [], "{:?}", summary(&u));
    // The Tab to the note scrolled the page to it (the tab bar showed while the focus was on
    // the eye, so the page was shorter); the password is above, back up the page.
    while labelled(&u, Role::PasswordInput, "Password").is_empty() {
        let up = (u.nodes.iter())
            .find(|(_, n)| n.supports_action(Action::ScrollUp))
            .map(|(id, _)| *id)
            .expect("the password is on the page, above");
        assert!(act(&mut p.app, up, Action::ScrollUp));
        u = checked(p, "Fields");
    }
    one(&u, Role::PasswordInput, "Password");

    // Down to the Form states card below the opening screen: no node there holds it
    // either, and every button and field there has a name (`checked`).
    let trees = scroll_through(p, "Fields", 12);
    for u in &trees {
        assert_eq!(holding(u, "hunter"), [], "{:?}", summary(u));
    }
    let last = trees.last().expect("one at least");
    one(last, Role::TextInput, "Nickname");
}

/// The button `name` of an app's accessibility tree, for a `TestApp` test.
fn button_finder(name: &str) -> Finder {
    Finder::label(name).and_role(Role::Button)
}

/// Asserts, in both themes, that a card alone draws as many glyphs at font scale 2 as at 1: a text
/// that is cut draws fewer. It counts from the top of `first` down, so the status in the
/// card's header, which gives way to a large title, is left out.
fn assert_large_text_is_whole(app: &mut TestApp, first: &Finder) {
    let config = framebind_test::TestAppConfig::default();
    // Tall enough for the whole card: what is off the screen is not drawn.
    app.app_mut()
        .set_viewport(config.width_px, 4 * config.height_px, config.scale);
    for dark in [false, true] {
        app.app_mut().set_system_dark(dark);
        let [normal, large] = [1.0, 2.0].map(|scale| {
            app.app_mut().set_font_scale(scale);
            app.settle();
            app.assert_at_rest();
            let top = app.node(first).bounds_dp.y0 as f32 * config.scale;
            let glyphs = app.scene().glyph_instances();
            glyphs.filter(|g| g.bounds[1] >= top).count()
        });
        assert!(normal > 0);
        assert_eq!(large, normal, "dark {dark}: a text is cut");
    }
}

/// The result line `name` (a label with a value) of an app's accessibility tree.
fn line_finder(name: &str) -> Finder {
    Finder::label(name).and_role(Role::Label)
}

/// Clicks the button as a screen reader does, then lets the frames deliver what it started.
fn press_button(app: &mut TestApp, name: &str) {
    app.accessibility_click(&button_finder(name));
    app.settle();
}

/// What the result line `name` of a `TestApp` says.
fn line_text(app: &mut TestApp, name: &str) -> String {
    app.value_of(&line_finder(name))
        .expect("a result line has a value")
}

/// A plugin call that reached the fake native side.
#[derive(Debug, Clone)]
struct PluginCall {
    id: u64,
    channel: &'static str,
    method: u32,
    sensitive: bool,
    payload: Vec<u8>,
}

/// The calls the fake native side received since the last look; cancels and listens are
/// left out.
fn plugin_calls(native: &TestNative) -> Vec<PluginCall> {
    native
        .take()
        .into_iter()
        .filter_map(|message| match message {
            // `Outgoing` wipes its payload when it drops, so the test copies it out.
            Outgoing::Call {
                id,
                channel,
                method,
                sensitive,
                ref payload,
                ..
            } => Some(PluginCall {
                id,
                channel,
                method,
                sensitive,
                payload: payload.clone(),
            }),
            _ => None,
        })
        .collect()
}

/// The Plugins page's index among the home screen's page buttons.
const PLUGINS: usize = 6;

/// The connectivity plugin's channel, which the Plugins page's Connectivity card asks and
/// listens on whenever the page is shown.
const CONNECTIVITY: &str = "framebind.connectivity";

/// The notifications plugin's channel, which the gallery's root listens on, and whose abilities the
/// Notifications card asks for whenever the page is shown.
const NOTIFICATIONS: &str = "framebind.notifications";

/// What the native side received since the last look, without the messages of the Connectivity and
/// Notifications cards, for the tests of the page's other cards.
fn without_cards_that_ask(native: &TestNative) -> Vec<Outgoing> {
    native
        .take()
        .into_iter()
        .filter(|m| {
            !matches!(
                m,
                Outgoing::Listen {
                    channel: CONNECTIVITY | NOTIFICATIONS
                } | Outgoing::Unlisten {
                    channel: CONNECTIVITY | NOTIFICATIONS
                } | Outgoing::Call {
                    channel: CONNECTIVITY | NOTIFICATIONS,
                    ..
                } | Outgoing::Cancel {
                    channel: CONNECTIVITY | NOTIFICATIONS,
                    ..
                }
            )
        })
        .collect()
}

/// Clicks the one button named `name`, as a service does, and settles.
fn click(p: &mut Phone, name: &str) {
    let u = checked(p, "Plugins");
    click_in(p, &u, Role::Button, name);
    p.settle();
}

/// The value of the result line named `name`, read as a service does, and how it is
/// announced.
fn line_node(p: &mut Phone, name: &str) -> (String, Option<Live>) {
    let u = checked(p, "Plugins");
    let found: Vec<_> = u
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Label && n.label() == Some(name))
        .collect();
    assert_eq!(found.len(), 1, "one line {name:?} in {:?}", summary(&u));
    let n = &found[0].1;
    let value = n.value().expect("the line has a value").to_owned();
    (value, n.live())
}

/// The value of the result line named `name`.
fn line(p: &mut Phone, name: &str) -> String {
    line_node(p, name).0
}

fn device_strings() -> Vec<u8> {
    let mut w = Writer::new();
    w.str("Pixel").str("16").str("1.0");
    w.finish()
}

fn tick(seconds: u64) -> Vec<u8> {
    let mut w = Writer::new();
    w.u64(seconds);
    w.finish()
}

#[test]
fn the_plugins_page_shows_device_info_and_errors() {
    let mut p = phone();
    let native = TestNative::install(&mut p.app);
    native.answer("framebind.demo", |m, _| match m {
        1 => Ok(device_strings()),
        2 => Err(PluginError::Plugin {
            code: 7,
            message: "demo failure".into(),
        }),
        _ => Err(PluginError::UnknownMethod),
    });
    p.open(PLUGINS);
    assert_eq!(line(&mut p, "Device info"), "not asked yet");
    assert_eq!(line(&mut p, "Ticks"), "Ticks: 0");
    // Results are announced when they change; the ticks line, which changes every second,
    // is not.
    for name in ["Device info", "Fail", "Slow"] {
        assert_eq!(line_node(&mut p, name).1, Some(Live::Polite), "{name}");
    }
    let ticks_live = line_node(&mut p, "Ticks").1;
    assert!(
        ticks_live.is_none_or(|l| l == Live::Off),
        "Ticks is not a live region: {ticks_live:?}"
    );

    click(&mut p, "Device info");
    assert_eq!(line(&mut p, "Device info"), "Pixel · 16 · 1.0");
    click(&mut p, "Fail");
    assert_eq!(line(&mut p, "Fail"), "Plugin { code: 7, message_len: 12 }");

    // A reply that does not decode shows as the error.
    native.answer("framebind.demo", |_, _| Ok(vec![1, 2, 3]));
    click(&mut p, "Device info");
    assert_eq!(line(&mut p, "Device info"), "BadMessage");

    // Ticks from the native side.
    let bridge = p.app.plugin_bridge();
    assert!(bridge.event("framebind.demo", 1, tick(1)));
    assert!(bridge.event("framebind.demo", 1, tick(2)));
    p.settle();
    assert_eq!(line(&mut p, "Ticks"), "Ticks: 2");
}

#[test]
fn leaving_the_plugins_page_stops_listening() {
    let mut p = phone();
    let native = TestNative::install(&mut p.app);
    p.open(PLUGINS);
    assert_eq!(
        without_cards_that_ask(&native),
        [Outgoing::Listen {
            channel: "framebind.demo"
        }]
    );

    slow_then_cancel(&mut p, &native);
    a_second_tap_cancels_the_first(&mut p, &native);
    leaving_cancels_the_slow_call_and_unlistens(&mut p, &native);
    // Back on the page, it listens again and counts from 0.
    p.open(PLUGINS);
    assert_eq!(
        without_cards_that_ask(&native),
        [Outgoing::Listen {
            channel: "framebind.demo"
        }]
    );
    assert_eq!(line(&mut p, "Ticks"), "Ticks: 0");
}

/// The Plugins page: Slow, then Cancel; the native side gets the cancel, a late reply
/// changes nothing, and a second Cancel has nothing to cancel.
fn slow_then_cancel(p: &mut Phone, native: &TestNative) {
    // Slow, then Cancel: the native side gets the cancel.
    click(p, "Slow (5 s)");
    assert_eq!(line(p, "Slow"), "waiting…");
    let sent = without_cards_that_ask(native);
    let [
        Outgoing::Call {
            id,
            method: 3,
            payload,
            ..
        },
    ] = sent.as_slice()
    else {
        panic!("one Slow call: {sent:?}");
    };
    assert_eq!(payload.as_slice(), 5_000_u32.to_le_bytes());
    let id = *id;
    click(p, "Cancel");
    assert_eq!(line(p, "Slow"), "cancelled");
    assert_eq!(
        without_cards_that_ask(native),
        [Outgoing::Cancel {
            id,
            channel: "framebind.demo"
        }]
    );
    // A late reply to the cancelled call changes nothing.
    p.app.plugin_bridge().reply(id, Ok(Vec::new()));
    p.settle();
    assert_eq!(line(p, "Slow"), "cancelled");
    // A second Cancel has nothing left to cancel.
    click(p, "Cancel");
    assert_eq!(without_cards_that_ask(native), []);
}

/// The Plugins page: a second tap on a button cancels its first call.
fn a_second_tap_cancels_the_first(p: &mut Phone, native: &TestNative) {
    // A second tap on a button cancels its first call: they do not pile up.
    click(p, "Device info");
    click(p, "Device info");
    let sent = without_cards_that_ask(native);
    assert!(
        matches!(
            sent.as_slice(),
            [
                Outgoing::Call { id: a, method: 1, .. },
                Outgoing::Cancel { id: b, .. },
                Outgoing::Call { method: 1, .. },
            ] if a == b
        ),
        "{sent:?}"
    );
}

/// The Plugins page left with a Slow call pending: the call is cancelled, the listener
/// goes last, and nobody listens after.
fn leaving_cancels_the_slow_call_and_unlistens(p: &mut Phone, native: &TestNative) {
    // Leaving the page with a Slow call pending cancels it, and the listener goes last.
    click(p, "Slow (5 s)");
    let sent = without_cards_that_ask(native);
    let [
        Outgoing::Call {
            id: slow_id,
            method: 3,
            ..
        },
    ] = sent.as_slice()
    else {
        panic!("one Slow call: {sent:?}");
    };
    let slow_id = *slow_id;
    let bridge = p.app.plugin_bridge();
    assert!(bridge.event("framebind.demo", 1, tick(4)));
    p.settle();
    assert_eq!(line(p, "Ticks"), "Ticks: 4");
    let u = checked(p, "Plugins");
    assert!(act(
        &mut p.app,
        one(&u, Role::Button, "Back"),
        Action::Click
    ));
    p.settle();
    assert_eq!(p.depth(), 1);
    let sent = without_cards_that_ask(native);
    assert_eq!(
        sent.last(),
        Some(&Outgoing::Unlisten {
            channel: "framebind.demo"
        }),
        "{sent:?}"
    );
    assert!(
        sent.iter()
            .any(|m| matches!(m, Outgoing::Cancel { id, .. } if *id == slow_id)),
        "the pending Slow call is cancelled: {sent:?}"
    );
    assert!(
        !bridge.event("framebind.demo", 1, tick(5)),
        "nobody listens"
    );
}

#[test]
fn the_plugins_page_reports_a_missing_native_side() {
    let mut p = phone();
    p.open(PLUGINS);
    click(&mut p, "Device info");
    // The held call is answered `Missing` by the next delivery (a frame runs one).
    assert_eq!(line(&mut p, "Device info"), "Missing");
    click(&mut p, "Fail");
    assert_eq!(line(&mut p, "Fail"), "Missing");
}

mod https_card;
pub(super) use https_card::{wait_until_changed, wake_channel};
mod live_update_page;
mod notice_card;
mod notifications_card;
mod platform_cards;
mod secure_store_card;
mod widgets_page;
