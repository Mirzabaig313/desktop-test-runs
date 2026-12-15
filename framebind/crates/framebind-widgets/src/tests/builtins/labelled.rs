//! `labelled`: a caption above a view, or below it, read next to it.

use accesskit::Role;
use framebind_test::{Finder, TestApp};

use super::{assert_follows_theme_without_rebuild, phone_app};
use crate::tests::close_to;
use crate::{SPACE, button, column, labelled, text};

/// The label nodes of the tree in reading order, as (value, top, bottom) in dp.
fn lines(app: &mut TestApp) -> Vec<(String, f64, f64)> {
    app.tree()
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Label)
        .map(|(_, n)| {
            let b = n.bounds().expect("laid out");
            (n.value().expect("a text").to_owned(), b.y0, b.y1)
        })
        .collect()
}

#[test]
fn the_caption_sits_above_the_content() {
    let mut app = phone_app(|| column((labelled("Device", text("Pixel 8")),)));
    let lines = lines(&mut app);
    let names: Vec<_> = lines.iter().map(|l| l.0.as_str()).collect();
    assert_eq!(names, ["Device", "Pixel 8"]);
    let height = |line: &(String, f64, f64)| line.2 - line.1;
    assert!(
        height(&lines[0]) < height(&lines[1]),
        "caption type: smaller"
    );
    assert!(
        close_to((lines[1].1 - lines[0].2) as f32, SPACE.xs, 0.01),
        "a gap apart"
    );
}

#[test]
fn below_puts_it_under() {
    let mut app = phone_app(|| column((labelled("Device", text("Pixel 8")).below(),)));
    let lines = lines(&mut app);
    let names: Vec<_> = lines.iter().map(|l| l.0.as_str()).collect();
    assert_eq!(names, ["Pixel 8", "Device"]);
    assert!(
        close_to((lines[1].1 - lines[0].2) as f32, SPACE.xs, 0.01),
        "a gap apart"
    );
}

#[test]
fn the_caption_is_read_next_to_its_content() {
    let words = |below: bool| {
        let mut app = phone_app(move || {
            let pair = labelled("Device", text("Pixel 8"));
            column((
                text("Before"),
                if below { pair.below() } else { pair },
                text("After"),
            ))
        });
        lines(&mut app).into_iter().map(|l| l.0).collect::<Vec<_>>()
    };
    assert_eq!(words(false), ["Before", "Device", "Pixel 8", "After"]);
    assert_eq!(words(true), ["Before", "Pixel 8", "Device", "After"]);
}

#[test]
fn the_content_keeps_its_own_node() {
    let mut app = phone_app(|| column((labelled("Account", button("Sign out")),)));
    let found = app.node(&Finder::label("Sign out"));
    assert_eq!(found.role, Role::Button, "a button stays a button");
    assert!(found.bounds_dp.y1 - found.bounds_dp.y0 >= 44.0, "and 44 dp");
    assert_eq!(lines(&mut app)[0].0, "Account", "the caption is a node");
}

#[test]
fn a_labelled_view_follows_theme_without_rebuild() {
    let mut app = phone_app(|| column((labelled("Account", button("Sign out")),)));
    assert_follows_theme_without_rebuild(
        &mut app,
        |app| lines(app).iter().map(|l| l.2 - l.1).sum(),
        // The caption is the tree's one label.
        &[Finder::label("Sign out"), Finder::role(Role::Label)],
    );
}

#[test]
fn a_labelled_view_at_rest_allocates_nothing() {
    let mut app = phone_app(|| column((labelled("Device", text("Pixel 8")),)));
    app.assert_steady();
}
