//! Tests of the counter. `TestApp` runs the app without a phone or a GPU. A test finds what is on
//! the screen by its accessibility label.

use framebind_test::{Finder, TestApp};

use crate::{NAME, app};

#[test]
fn the_screen_shows_the_apps_name() {
    let mut screen = TestApp::new(app);
    assert!(screen.shows(&Finder::label(NAME)));
}

#[test]
fn add_one_counts_up() {
    let mut screen = TestApp::new(app);
    let count = Finder::label("Count");
    assert!(screen.shows(&count));
    assert_eq!(screen.value_of(&count).as_deref(), Some("0"));
    screen.tap(&Finder::label("Add one"));
    screen.settle();
    assert_eq!(screen.value_of(&count).as_deref(), Some("1"));
    screen.tap(&Finder::label("Add one"));
    screen.settle();
    assert_eq!(screen.value_of(&count).as_deref(), Some("2"));
}
