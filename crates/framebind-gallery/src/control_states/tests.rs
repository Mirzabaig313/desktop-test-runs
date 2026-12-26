//! The control cards' shared test setup, and what every card holds to: it is steady at rest, and
//! the Widgets page's section builds it. Each card's own behaviour is tested in its own folder.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};

use accesskit::{Node, Role, Toggled};
use framebind_core::View;
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::column;

use super::{
    avatar, checkbox, chip, grouped_list, radio, search_field, section, slider, switch, tab_bar,
    top_bar,
};

/// A phone-wide window, `height_px` tall, at scale 2.
pub(super) fn phone(height_px: u32) -> TestAppConfig {
    TestAppConfig {
        width_px: 800,
        height_px,
        scale: 2.0,
        ..TestAppConfig::default()
    }
}

/// An app that holds `card` alone, in a column as the Widgets page holds it.
pub(super) fn card_app<V: View + 'static>(card: fn() -> V, height_px: u32) -> TestApp {
    TestApp::from_config(phone(height_px), move || column((card(),)))
}

/// What `read` says of the one node `find` matches, read from the accessibility tree.
fn read_node<R>(app: &mut TestApp, find: &Finder, read: impl FnOnce(&Node) -> R) -> R {
    let id = app.node(find).id;
    let tree = app.tree().clone();
    let (_, node) = tree
        .nodes
        .iter()
        .find(|(node, _)| *node == id)
        .expect("in tree");
    read(node)
}

/// The toggle state of the one node `find` matches.
pub(super) fn toggled(app: &mut TestApp, find: &Finder) -> Option<Toggled> {
    read_node(app, find, Node::toggled)
}

/// Whether the one node `find` matches is selected.
pub(super) fn is_selected(app: &mut TestApp, find: &Finder) -> Option<bool> {
    read_node(app, find, Node::is_selected)
}

/// A card's name, and a function that builds its app.
type Card = (&'static str, fn() -> TestApp);

/// Each card's name, and its app as the card's own tests build it.
fn cards() -> [Card; 10] {
    [
        ("avatar", || card_app(avatar::avatar_card, 3200)),
        ("checkbox", || card_app(checkbox::checkbox_card, 1600)),
        ("chip", || card_app(chip::chip_card, 9600)),
        ("grouped list", || {
            card_app(grouped_list::grouped_list_card, 3200)
        }),
        ("radio", || card_app(radio::radio_card, 1600)),
        ("search field", || {
            card_app(search_field::search_field_card, 3200)
        }),
        ("slider", || card_app(slider::slider_card, 1600)),
        ("switch", || card_app(switch::switch_card, 1600)),
        ("tab bar", || card_app(tab_bar::tab_bar_card, 3200)),
        ("top bar", || card_app(top_bar::top_bar_card, 3200)),
    ]
}

/// The words of a panic's payload.
fn panic_words(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("a panic without words")
}

#[test]
fn every_card_is_steady_at_rest() {
    for (name, app) in cards() {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let mut app = app();
            app.settle();
            app.assert_steady();
            app.assert_at_rest();
        }));
        if let Err(payload) = outcome {
            panic!("the {name} card: {}", panic_words(&*payload));
        }
    }
}

#[test]
fn the_section_holds_every_card() {
    // One label each card shows, and the window height its own test of this had.
    let markers = [
        (
            "avatar",
            Finder::label("Ben Cole").and_role(Role::ListItem),
            12800,
        ),
        (
            "checkbox",
            Finder::label("Unchecked").and_role(Role::CheckBox),
            9600,
        ),
        ("chip", Finder::label("Archived"), 9600),
        (
            "grouped list",
            Finder::label("Plain text").and_role(Role::ListItem),
            9600,
        ),
        (
            "radio",
            Finder::label("Red").and_role(Role::RadioButton),
            9600,
        ),
        ("search field", Finder::label("Search rows"), 3200),
        (
            "slider",
            Finder::label("Volume").and_role(Role::Slider),
            9600,
        ),
        (
            "switch",
            Finder::label("Off switch").and_role(Role::Switch),
            6400,
        ),
        ("tab bar", Finder::label("Pages").and_role(Role::Tab), 3200),
        ("top bar", Finder::label("Search"), 3200),
    ];
    for (name, marker, height_px) in markers {
        let mut app = TestApp::from_config(phone(height_px), section);
        app.settle();
        assert!(app.shows(&marker), "the section builds the {name} card");
    }
}
