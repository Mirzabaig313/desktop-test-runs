//! `Text::live` and `Text::name`: a text an accessibility service announces when it changes, and
//! a text named apart from its words.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Live, Node, Role};
use framebind_core::{BuildCx, LiveRegion, Signal, View, signal};
use framebind_test::{Finder, TestApp};

use super::{assert_follows_theme_without_rebuild, height_of, phone_app};
use crate::{TypeRole, column, text};

/// The nodes of the tree that say `words`, as their label or their value.
fn saying(app: &mut TestApp, words: &str) -> Vec<Node> {
    app.tree()
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some(words) || n.value() == Some(words))
        .map(|(_, n)| n.clone())
        .collect()
}

/// The one node that says `words`.
fn only_saying(app: &mut TestApp, words: &str) -> Node {
    let mut found = saying(app, words);
    assert_eq!(found.len(), 1, "one node says {words:?}");
    found.remove(0)
}

#[test]
fn a_live_text_is_a_label_announced_politely() {
    let mut app = TestApp::new(|| column((text("Saved").live(LiveRegion::Polite),)));
    let node = only_saying(&mut app, "Saved");
    assert_eq!(node.role(), Role::Label);
    assert_eq!(node.value(), Some("Saved"));
    assert_eq!(node.label(), None, "named by its value alone");
    assert_eq!(node.live(), Some(Live::Polite));
}

#[test]
fn a_live_title_stays_a_heading() {
    let mut app = phone_app(|| {
        column((text("3 new")
            .style(TypeRole::Title)
            .live(LiveRegion::Polite),))
    });
    let node = only_saying(&mut app, "3 new");
    assert_eq!(node.role(), Role::Heading);
    assert_eq!(node.label(), Some("3 new"));
    assert_eq!(node.live(), Some(Live::Polite));
}

#[test]
fn a_named_title_is_not_a_heading() {
    let mut app = phone_app(|| column((text("3").style(TypeRole::Title).name("Unread"),)));
    let node = only_saying(&mut app, "3");
    assert_eq!(node.role(), Role::Label);
    assert!(!app.shows(&Finder::role(Role::Heading)), "no heading");
}

#[test]
fn a_live_heading_changes_without_a_rebuild() {
    let builds = Rc::new(Cell::new(0));
    let slot = Rc::new(Cell::new(None));
    let (b, s) = (Rc::clone(&builds), slot.clone());
    let mut app = phone_app(move || {
        move |cx: &mut BuildCx| {
            b.set(b.get() + 1);
            let line = signal("3 new".to_owned());
            s.set(Some(line));
            column((text(move || line.get())
                .style(TypeRole::Headline)
                .live(LiveRegion::Polite),))
            .build(cx)
        }
    });
    let line: Signal<String> = slot.get().expect("built");
    let id = app.node(&Finder::label("3 new")).id;
    app.update(|| line.set("4 new".to_owned()));
    app.frame();
    let node = app.node(&Finder::label("4 new"));
    assert_eq!((node.id, node.role), (id, Role::Heading), "same heading");
    assert_eq!(builds.get(), 1, "built once");
    assert_eq!(saying(&mut app, "4 new").len(), 1, "read once");
}

#[test]
fn a_named_text_has_name_and_value() {
    let mut app = TestApp::new(|| column((text("3").name("Unread notes"),)));
    let node = only_saying(&mut app, "3");
    assert_eq!(node.role(), Role::Label);
    assert_eq!(node.label(), Some("Unread notes"));
    assert_eq!(node.value(), Some("3"));
    assert_eq!(node.live(), None, "named, not live");
    assert_eq!(saying(&mut app, "Unread notes").len(), 1, "found by name");
}

#[test]
fn a_live_text_is_read_once() {
    let mut app = TestApp::new(|| {
        column((text("Signed in")
            .style(TypeRole::Headline)
            .name("Status")
            .live(LiveRegion::Polite),))
    });
    let labels = app
        .tree()
        .nodes
        .iter()
        .filter(|(_, n)| n.value() == Some("Signed in") || n.label() == Some("Signed in"))
        .count();
    assert_eq!(labels, 1, "one node holds the words");
    assert_eq!(app.nodes(&Finder::label("Status")).len(), 1, "and one name");
}

/// An app over a live text that follows a signal, the signal, and the count of root builds.
fn live_over_signal() -> (TestApp, Signal<String>, Rc<Cell<u32>>) {
    let builds = Rc::new(Cell::new(0));
    let slot = Rc::new(Cell::new(None));
    let (b, s) = (Rc::clone(&builds), slot.clone());
    let app = TestApp::new(move || {
        move |cx: &mut BuildCx| {
            b.set(b.get() + 1);
            let line = signal("Saving".to_owned());
            s.set(Some(line));
            column((text(move || line.get())
                .name("Status")
                .live(LiveRegion::Polite),))
            .build(cx)
        }
    });
    (app, slot.get().expect("built"), builds)
}

#[test]
fn a_live_change_needs_no_rebuild() {
    let (mut app, line, builds) = live_over_signal();
    let before = app.node(&Finder::label("Status")).id;
    let counts = app.counts();
    app.update(|| line.set("Saved".to_owned()));
    app.frame();
    assert_eq!(
        app.value_of(&Finder::label("Status")).as_deref(),
        Some("Saved")
    );
    assert_eq!(
        app.node(&Finder::label("Status")).id,
        before,
        "same element"
    );
    assert_eq!(builds.get(), 1, "built once");
    assert_eq!(app.counts().live_elements, counts.live_elements);
    assert_eq!(app.counts().live_reactive_nodes, counts.live_reactive_nodes);
}

#[test]
fn a_live_text_follows_theme_without_rebuild() {
    let mut app = TestApp::new(|| {
        column((text("Signed in")
            .style(TypeRole::Headline)
            .name("Status")
            .live(LiveRegion::Polite),))
    });
    assert_follows_theme_without_rebuild(
        &mut app,
        height_of(Finder::label("Status")),
        &[Finder::label("Status")],
    );
}

#[test]
fn a_live_text_at_rest_allocates_nothing() {
    let mut app =
        TestApp::new(|| column((text("Signed in").name("Status").live(LiveRegion::Polite),)));
    app.assert_steady();
}

#[test]
fn a_text_without_live_or_name_is_unchanged() {
    let mut app = TestApp::new(|| {
        column((
            text("Plain"),
            text("Heading").style(TypeRole::Headline),
            text("Large").style(TypeRole::Title),
        ))
    });
    let plain = only_saying(&mut app, "Plain");
    assert_eq!(plain.role(), Role::Label);
    assert_eq!((plain.label(), plain.value()), (None, Some("Plain")));
    assert_eq!(plain.live(), None);
    for words in ["Heading", "Large"] {
        let node = only_saying(&mut app, words);
        assert_eq!(node.role(), Role::Heading, "{words}");
        assert_eq!(node.label(), Some(words));
        assert_eq!(node.live(), None);
    }
}
