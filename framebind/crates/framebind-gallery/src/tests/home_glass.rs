//! The home screen, the Glass tree: its order, that it reads and writes the one state the Soft
//! tree does, that a layout switch builds it once, and rule 11 at rest and across a look or
//! font change.

use accesskit::Role;
use framebind_core::{BackEvent, Rgba};

use super::accessibility::{is_chosen, labelled_value, one, tree};
use super::glass_pages::{phone_in, set_layout};
use super::home_page::filled_with;
use super::{FRAME_NS, H, Phone, SCALE, node_box, phone, quads};
use crate::{Layout, Page, home_builds, home_glass};

/// A screen tall enough that the whole Glass home screen is in the accessibility tree.
const TALL_H: u32 = 9000;

/// The gallery in the Glass layout, with the default look's tokens, `h` px tall.
fn glass_phone(h: u32) -> Phone {
    phone_in(Layout::Glass, h)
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
fn in_order(have: &[(Role, String)], want: &[(Role, &str)]) -> bool {
    let mut at = have.iter();
    want.iter()
        .all(|(role, name)| at.any(|(r, n)| r == role && n == name))
}

pub(super) fn tap_node(p: &mut Phone, role: Role, name: &str) {
    let b = node_box(p, role, name);
    p.tap(b);
    p.settle();
}

fn set_size(p: &mut Phone, list: &str) -> Option<usize> {
    let u = tree(&mut p.app);
    let id = one(&u, Role::List, list);
    let (_, node) = u.nodes.iter().find(|(i, _)| *i == id).expect("the list");
    node.size_of_set()
}

#[test]
fn glass_home_reads_in_the_mock_ups_order() {
    let mut p = glass_phone(TALL_H);
    p.settle();
    let all = reads(&mut p);
    let mut want = vec![
        (Role::Heading, "Gallery"),
        (Role::Label, "Every widget, drawn by Framebind"),
        (Role::List, "Counter"),
        (Role::Label, "Count"),
        (Role::Label, "0"),
        (Role::Button, "Add one"),
        (Role::Button, "Reset"),
        (Role::List, "Appearance"),
        (Role::RadioButton, "System"),
        (Role::RadioButton, "Light"),
        (Role::RadioButton, "Dark"),
        (Role::Switch, "Reduce motion"),
        (Role::RadioButton, "Regular"),
        (Role::RadioButton, "Clear"),
        (Role::RadioButton, "Blur"),
        (Role::Label, "50 %"),
        (Role::Button, "Default"),
        (Role::Label, "A glass bar"),
        (Role::List, "Pages"),
    ];
    want.extend(Page::ALL.iter().map(|page| (Role::ListItem, page.title())));
    assert!(in_order(&all, &want), "{all:?}");
    assert_eq!(set_size(&mut p, "Counter"), Some(2));
    assert_eq!(set_size(&mut p, "Appearance"), Some(3));
    assert_eq!(set_size(&mut p, "Pages"), Some(11), "a list of eleven");
    // The Soft tree's subtitle with the counts is not the Glass tree's.
    assert!(
        !all.iter().any(|(_, n)| n == "11 pages and 2 plugins"),
        "{all:?}"
    );
}

#[test]
fn glass_home_title_scrolls_with_the_content() {
    let mut p = glass_phone(H);
    p.settle();
    // The bottom edge: the scroll view clips the title's top once it scrolls under it.
    let bottom = |b: [f32; 4]| b[1] + b[3];
    let at_rest = bottom(node_box(&mut p, Role::Heading, "Gallery"));
    let offset = p.g.home_offset;
    p.app.update(|| offset.set(20.0));
    p.settle();
    let moved = bottom(node_box(&mut p, Role::Heading, "Gallery"));
    assert!(
        (at_rest - moved - 20.0 * SCALE).abs() < 1.0,
        "the title moves with the content: {at_rest} to {moved}"
    );
}

#[test]
fn glass_pages_rows_open_their_pages() {
    for page in Page::ALL {
        let mut p = glass_phone(TALL_H);
        p.settle();
        tap_node(&mut p, Role::ListItem, page.title());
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
fn glass_home_has_no_hero_or_recent() {
    let mut p = glass_phone(TALL_H);
    p.settle();
    let all = reads(&mut p);
    // The hero photo and its "Open" button, and the Recent tiles: they need images.
    for left_out in [
        "Featured",
        "Widget gallery",
        "Open",
        "Recent",
        "Meadow",
        "Bloom",
        "Dusk",
    ] {
        assert!(
            !all.iter().any(|(_, n)| n == left_out),
            "{left_out} is not drawn: {all:?}"
        );
    }
    // The page's own content is there, so the check above read a built page.
    assert!(all.iter().any(|(r, n)| *r == Role::List && n == "Counter"));
}

#[test]
fn layout_switch_keeps_the_shared_state() {
    let mut p = phone();
    p.settle();
    tap_node(&mut p, Role::Button, "Add one");
    tap_node(&mut p, Role::Button, "Add one");
    set_layout(&mut p, Layout::Glass);
    let u = tree(&mut p.app);
    labelled_value(&u, "Every widget, drawn by Framebind");
    labelled_value(&u, "2");
    // Each control used in the Glass tree shows in the Soft tree.
    tap_node(&mut p, Role::Button, "Add one");
    tap_node(&mut p, Role::RadioButton, "Dark");
    tap_node(&mut p, Role::Switch, "Reduce motion");
    set_layout(&mut p, Layout::Soft);
    let u = tree(&mut p.app);
    labelled_value(&u, "11 pages and 2 plugins");
    assert_eq!(
        labelled_value(&u, "3").live(),
        Some(accesskit::Live::Polite)
    );
    assert_eq!(is_chosen(&u, "Dark"), Some(true));
    let g = p.g;
    let reduced = p
        .app
        .update(|| g.env.reduce_motion_override.get_untracked());
    assert_eq!(reduced, Some(true));
    let id = one(&u, Role::Switch, "Reduce motion");
    let (_, node) = u.nodes.iter().find(|(i, _)| *i == id).expect("switch");
    assert_eq!(node.toggled(), Some(accesskit::Toggled::True));
    // And back: a reset in the Soft tree shows in the Glass tree.
    tap_node(&mut p, Role::Button, "Reset");
    set_layout(&mut p, Layout::Glass);
    let u = tree(&mut p.app);
    labelled_value(&u, "0");
    assert_eq!(is_chosen(&u, "Dark"), Some(true));
}

#[test]
fn layout_switch_rebuilds_home_once() {
    let mut p = phone();
    p.settle();
    let elements = framebind_core::testing::AppCounts::of(&p.app).live_elements;
    assert_eq!((home_builds(), home_glass::builds()), (1, 0));
    set_layout(&mut p, Layout::Glass);
    assert_eq!(home_glass::builds(), 1, "the Glass tree is built once");
    set_layout(&mut p, Layout::Soft);
    assert_eq!(home_glass::builds(), 1, "and not again for Soft");
    assert_eq!(home_builds(), 1, "the root is kept: only its child changes");
    assert_eq!(
        framebind_core::testing::AppCounts::of(&p.app).live_elements,
        elements,
        "the Glass tree is gone and the Soft tree is back"
    );
    set_layout(&mut p, Layout::Glass);
    assert_eq!(home_glass::builds(), 2);
}

#[test]
fn glass_home_at_rest_wants_no_frame() {
    let mut p = glass_phone(H);
    p.settle();
    for _ in 0..3 {
        p.now += FRAME_NS;
        assert!(p.app.frame(p.now).is_none(), "no frame at rest");
    }
    // A ticker that sleeps between steps asks for its frames through a deadline.
    assert_eq!(p.app.next_deadline_ns(), None, "no wake at rest");
    // A control that was used rests again too.
    tap_node(&mut p, Role::Switch, "Reduce motion");
    tap_node(&mut p, Role::RadioButton, "Dark");
    tap_node(&mut p, Role::Button, "Add one");
    p.now += FRAME_NS;
    assert!(p.app.frame(p.now).is_none(), "no frame after the events");
    assert_eq!(p.app.next_deadline_ns(), None, "no wake after the events");
}

#[test]
fn glass_home_builds_once_across_a_look_change() {
    let mut p = glass_phone(H);
    p.settle();
    assert_eq!(home_glass::builds(), 1);
    let elements = framebind_core::testing::AppCounts::of(&p.app).live_elements;
    for fill in [Rgba(200, 40, 40, 255), Rgba(30, 90, 220, 255)] {
        p.app
            .update(|| framebind_widgets::set_look(filled_with(fill)));
        let scene = p.settle();
        assert!(
            !quads(&scene, fill).is_empty(),
            "the Glass home paints the look's fill {fill:?}"
        );
    }
    p.app.set_system_dark(true);
    p.settle();
    assert_eq!(home_glass::builds(), 1, "built once");
    assert_eq!(
        framebind_core::testing::AppCounts::of(&p.app).live_elements,
        elements,
        "no element made"
    );
}

#[test]
fn glass_home_follows_font_scale_without_rebuild() {
    let mut p = glass_phone(H);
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
    assert_eq!(home_glass::builds(), 1, "built once");
    assert_eq!(
        framebind_core::testing::AppCounts::of(&p.app).live_elements,
        elements,
        "nothing rebuilt"
    );
}
