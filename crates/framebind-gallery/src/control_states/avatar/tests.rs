//! The avatar card builds with each state and names what it labels.

use accesskit::Role;
use framebind_test::{Finder, TestApp};

use super::avatar_card;
use crate::control_states::tests::{card_app, is_selected};

fn app() -> TestApp {
    card_app(avatar_card, 3200)
}

#[test]
fn rows_hide_their_avatars_and_a_labelled_one_is_an_image() {
    let mut app = app();
    for name in ["Ana Brown", "Ben Cole", "Cy Diaz"] {
        app.node(&Finder::label(name).and_role(Role::ListItem));
    }
    let images = app.nodes(&Finder::role(Role::Image));
    assert_eq!(images.len(), 1, "only the labelled avatar");
    assert_eq!(images[0].label.as_deref(), Some("Dana Evans, selected"));
}

#[test]
fn a_tap_selects_a_row_and_its_avatar_shows_the_check() {
    let mut app = app();
    let row = Finder::label("Ana Brown").and_role(Role::ListItem);
    assert_eq!(is_selected(&mut app, &row), Some(false));
    app.tap(&row);
    app.settle();
    assert_eq!(is_selected(&mut app, &row), Some(true));
}
