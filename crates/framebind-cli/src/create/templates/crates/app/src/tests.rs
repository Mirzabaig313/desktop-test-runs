//! The counter, driven through a `TestApp`: an app with a fake clock and a font, no phone and no
//! GPU. A test finds what the screen shows in its accessibility tree, as a screen reader does.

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
    // A tap runs the button's handler; the frame after it shows the new count, and the app
    // settles: nothing moves at rest.
    screen.tap(&Finder::label("Add one"));
    screen.settle();
    assert_eq!(screen.value_of(&count).as_deref(), Some("1"));
    screen.tap(&Finder::label("Add one"));
    screen.settle();
    assert_eq!(screen.value_of(&count).as_deref(), Some("2"));
}
