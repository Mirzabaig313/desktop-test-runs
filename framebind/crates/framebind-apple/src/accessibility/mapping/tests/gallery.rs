//! The mapping on the gallery's real trees, built by the core at scale 2: the pages the shell
//! reads. A page opens through the tree's own `Click`, as an assistive technology opens it.

use accesskit::{NodeId, Point, Role};
use accesskit_consumer::Tree;
use framebind_core::App;
use framebind_host::testing::heap;

use super::super::BULLET;
use super::super::{
    ElementRule, Frame, TraitSet, custom_actions, frame, hint, label, traits, value,
};
use super::{click, hit, with};
use crate::test_support::{FRAME_NS, gallery_app, labelled, reachable};

/// The gallery in an app at `scale`, 400 points wide and 800 high unless [`Shown::sized`] says
/// otherwise.
struct Shown {
    app: App,
    now_ns: i64,
}

impl Shown {
    fn at(scale: f32) -> Shown {
        Shown::sized(scale, 800.0)
    }

    /// [`Shown::at`] with a window `height` points high: a tall one shows a page's rows that a
    /// phone-sized one leaves below its edge, out of the tree.
    fn sized(scale: f32, height: f32) -> Shown {
        let (app, now_ns) = gallery_app(scale, height);
        Shown { app, now_ns }
    }

    /// Frames until a transition or a scroll has ended.
    fn settle(&mut self) {
        for _ in 0..90 {
            self.now_ns += FRAME_NS;
            self.app.frame(self.now_ns);
        }
    }

    fn tree(&mut self) -> Tree {
        Tree::new(self.app.accessibility_tree(), true)
    }

    /// Clicks the node of `role` labelled `text` in the app's current tree.
    fn press_role(&mut self, role: Role, text: &str) {
        let update = self.app.accessibility_tree();
        let target = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == role && n.label() == Some(text))
            .map(|(id, _)| *id)
            .unwrap_or_else(|| panic!("a {role:?} labelled {text:?}"));
        let ran = self.app.accessibility_action(click(target));
        assert!(ran, "the click on {text:?} ran");
        self.settle();
    }

    /// Opens the page that Home's list item `title` names, in a window tall enough to show all
    /// nine rows. A tab of the bar can carry the same label ("Fields", "Lab") and shows the page
    /// as a tab root, with no Back button: only the list item pushes the page.
    fn page(scale: f32, title: &str) -> Shown {
        let mut shown = Shown::sized(scale, 1600.0);
        shown.press_role(Role::ListItem, title);
        shown
    }
}

/// Home's controls as UIKit reads them: the Counter's buttons, the theme control's segments and
/// the Reduce motion switch are buttons (the switch with the toggle trait too); each of the nine
/// pages is a list item named by its title, a leaf element that opens through its click.
#[test]
fn home_controls_reach_voiceover_with_labels() {
    let mut shown = Shown::sized(2.0, 1600.0);
    let tree = shown.tree();
    for name in [
        "Add one",
        "Reset",
        "System",
        "Light",
        "Dark",
        "Reduce motion",
    ] {
        let id = labelled(&tree, name);
        assert_eq!(
            with(&tree, id, ElementRule::of),
            ElementRule::Leaf,
            "{name}"
        );
        assert!(with(&tree, id, traits).contains(TraitSet::BUTTON), "{name}");
    }
    let switch = labelled(&tree, "Reduce motion");
    assert!(with(&tree, switch, traits).contains(TraitSet::TOGGLE));
    for title in [
        "List", "Gestures", "Motion", "Text", "Fields", "Plugins", "Drawing", "Widgets", "Lab",
    ] {
        let id = labelled(&tree, title);
        assert_eq!(with(&tree, id, |n| n.role()), Role::ListItem, "{title}");
        assert_eq!(
            with(&tree, id, ElementRule::of),
            ElementRule::Leaf,
            "{title}"
        );
    }
}

/// A Home row opens a page through its click, so VoiceOver reads it as a button. The List page's
/// rows answer a click too (they select the row).
#[test]
fn rows_that_open_or_select_are_buttons() {
    let mut shown = Shown::sized(2.0, 1600.0);
    let tree = shown.tree();
    for title in [
        "List", "Gestures", "Motion", "Text", "Fields", "Plugins", "Drawing", "Widgets", "Lab",
    ] {
        let id = labelled(&tree, title);
        let found = with(&tree, id, traits);
        assert!(found.contains(TraitSet::BUTTON), "{title}: {found:?}");
    }
    let mut list = Shown::page(2.0, "List");
    let tree = list.tree();
    let rows: Vec<NodeId> = reachable(&tree)
        .into_iter()
        .filter(|(id, _, label)| {
            with(&tree, *id, |n| n.role() == Role::ListItem)
                && label.as_deref().is_some_and(|l| l.starts_with("Row "))
        })
        .map(|(id, _, _)| id)
        .collect();
    assert!(rows.len() >= 3, "several rows are on the page");
    for row in rows {
        assert!(with(&tree, row, traits).contains(TraitSet::BUTTON));
    }
}

#[test]
fn list_rows_offer_delete_as_an_action() {
    // A row is a list item that opens through its click, a leaf element. The core hangs the swipe
    // row's Delete beside it, over the row's whole box: it is the row's one custom action, no
    // element of its own, and a hit anywhere on the row finds the row.
    let mut shown = Shown::page(2.0, "List");
    let tree = shown.tree();
    let elements = reachable(&tree);
    assert!(
        elements
            .iter()
            .all(|(_, _, l)| l.as_deref() != Some("Delete")),
        "no Delete is a stop of its own"
    );
    let rows: Vec<NodeId> = elements
        .iter()
        .filter(|(id, _, label)| {
            with(&tree, *id, |n| n.role() == Role::ListItem)
                && label.as_deref().is_some_and(|l| l.starts_with("Row "))
        })
        .map(|(id, _, _)| *id)
        .collect();
    assert!(rows.len() >= 3, "several rows are on the page");
    for row in rows.into_iter().take(3) {
        assert_eq!(with(&tree, row, ElementRule::of), ElementRule::Leaf);
        let actions: Vec<(NodeId, String)> = with(&tree, row, |n| custom_actions(n).collect());
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].1, "Delete");
        assert_eq!(hit(&tree, center_px(&tree, row)), Some(row));
    }
}

#[test]
fn text_page_paragraphs_are_elements() {
    let mut shown = Shown::page(2.0, "Text");
    let tree = shown.tree();
    let texts: Vec<String> = reachable(&tree)
        .into_iter()
        .filter_map(|(_, _, l)| l)
        .collect();
    for sample in [
        "The quick brown fox jumps over the lazy dog.",
        "0123456789 · 3.14159 · 1,234,567",
    ] {
        assert!(texts.iter().any(|t| t == sample), "{sample:?} is reachable");
    }
}

const TYPED: &str = "tr0ub4dor";

fn bullets(count: usize) -> String {
    BULLET.to_string().repeat(count)
}

/// The Fields page with `TYPED` in its password field, which has the focus.
fn fields_with_a_password() -> Shown {
    let mut shown = Shown::page(2.0, "Fields");
    let tree = shown.tree();
    let field = labelled(&tree, "Password");
    let focused = shown.app.accessibility_action(click(field));
    assert!(focused, "the click focuses the password field");
    assert!(shown.app.paste(TYPED), "the field takes the text");
    shown.settle();
    shown
}

#[test]
fn a_masked_field_maps_to_bullets() {
    let mut shown = fields_with_a_password();
    let tree = shown.tree();
    let field = labelled(&tree, "Password");
    assert_eq!(with(&tree, field, |n| n.role()), Role::PasswordInput);
    assert_eq!(
        with(&tree, field, value).as_deref(),
        Some(bullets(TYPED.chars().count()).as_str())
    );
    // No string UIKit can ask for, on any element, holds the text.
    for (id, _, _) in reachable(&tree) {
        let leaked = with(&tree, id, |n| {
            [label(n), value(n), hint(n)]
                .into_iter()
                .flatten()
                .any(|s| s.contains(TYPED))
        });
        assert!(
            !leaked,
            "a string property of an element holds the typed text"
        );
    }
}

#[test]
fn a_shown_field_maps_to_its_text() {
    // D-SEC-23: a secret the person has shown reads as its text.
    let mut shown = fields_with_a_password();
    let tree = shown.tree();
    let field = labelled(&tree, "Password");
    let reveal: Vec<(NodeId, String)> = with(&tree, field, |n| custom_actions(n).collect());
    assert_eq!(reveal.len(), 1, "the eye is the field's one extra action");
    assert_eq!(reveal[0].1, "Show password");
    let ran = shown.app.accessibility_action(click(reveal[0].0));
    assert!(ran, "the eye can be pressed");
    shown.settle();
    let tree = shown.tree();
    let field = labelled(&tree, "Password");
    assert_eq!(with(&tree, field, |n| n.role()), Role::TextInput);
    assert_eq!(with(&tree, field, value).as_deref(), Some(TYPED));
}

#[test]
fn frames_are_points_at_scale_two() {
    let back = |scale: f32| {
        let mut shown = Shown::page(scale, "Fields");
        let tree = shown.tree();
        let id = labelled(&tree, "Back");
        with(&tree, id, |n| frame(n, f64::from(scale)))
    };
    let (Frame::Rect(twice), Frame::Rect(once)) = (back(2.0), back(1.0)) else {
        panic!("the back button has bounds");
    };
    // The button's box is the layout's: 16 points in, 8 down, 44 high (the control height), whatever
    // the scale.
    for (at_two, at_one) in twice.iter().zip(once) {
        assert!((at_two - at_one).abs() < 0.01, "{twice:?} against {once:?}");
    }
    assert_eq!([twice[0], twice[1], twice[3]], [16.0, 8.0, 44.0]);
}

fn center_px(tree: &Tree, id: NodeId) -> Point {
    let bounds = with(tree, id, |n| n.bounding_box()).expect("the node has bounds");
    Point::new((bounds.x0 + bounds.x1) / 2.0, (bounds.y0 + bounds.y1) / 2.0)
}

#[test]
fn the_hit_finds_the_deepest_element() {
    let mut shown = Shown::page(2.0, "Fields");
    let tree = shown.tree();
    let back = labelled(&tree, "Back");
    assert_eq!(hit(&tree, center_px(&tree, back)), Some(back));
    // The eye sits inside the password field, which is one element: the field answers.
    let field = labelled(&tree, "Password");
    let eye = with(&tree, field, |n| custom_actions(n).next())
        .expect("the eye")
        .0;
    assert_eq!(hit(&tree, center_px(&tree, eye)), Some(field));
    // The scroll view's own margin is a container, which is no answer.
    assert_eq!(hit(&tree, Point::new(4.0, 800.0)), None);
}

#[test]
fn a_mapping_read_counts_its_heap() {
    let mut shown = Shown::at(2.0);
    let tree = shown.tree();
    let id = labelled(&tree, "Lab");
    let mut read = None;
    let ops = heap::ops_here(|| read = with(&tree, id, label));
    assert_eq!(read.as_deref(), Some("Lab"));
    assert_eq!(
        ops, 1,
        "one block for the label's text, which the caller owns"
    );
}

#[test]
fn a_resting_page_plans_nothing() {
    let mut shown = Shown::at(2.0);
    let mut tree = shown.tree();
    let again = shown.app.accessibility_tree();
    let plan = super::plan_of(&mut tree, again, None);
    assert!(
        plan.is_empty(),
        "the same page again is no change: {plan:?}"
    );
}

/// The theme control's segments read as a `UISegmentedControl`'s do: a button, the chosen one
/// with the selected trait; none is a toggle and none has an on or off value.
#[test]
fn a_chosen_segment_is_a_selected_button() {
    let mut shown = Shown::sized(2.0, 1600.0);
    let tree = shown.tree();
    for (name, chosen) in [("System", true), ("Light", false), ("Dark", false)] {
        let id = labelled(&tree, name);
        let expected = if chosen {
            TraitSet::BUTTON | TraitSet::SELECTED
        } else {
            TraitSet::BUTTON
        };
        assert_eq!(with(&tree, id, traits), expected, "{name}");
        assert_eq!(with(&tree, id, value), None, "{name}");
    }
}
