//! Finders, the accessibility tree and clicks.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{BuildCx, Role, Semantics, signal};
use framebind_test::accesskit::{Action, Role as NodeRole};
use framebind_test::{Finder, TestApp};

use crate::support::{button, filled, item, placed, screen};

type Taps = Rc<Cell<u32>>;

/// Save, Cancel and Open buttons at x = 20 dp, 100 dp apart; Save counts its taps.
fn three_buttons() -> (TestApp, Taps) {
    let taps = Taps::default();
    let counted = taps.clone();
    let app = TestApp::new(move || {
        move |cx: &mut BuildCx| {
            let save = button(cx, "Save", (20.0, 100.0), (120.0, 48.0), move || {
                counted.set(counted.get() + 1)
            });
            let cancel = button(cx, "Cancel", (20.0, 200.0), (120.0, 48.0), || {});
            let open = button(cx, "Open", (20.0, 300.0), (120.0, 48.0), || {});
            screen(cx, &[save, cancel, open])
        }
    });
    (app, taps)
}

/// A heading and a button, both labelled "Save".
fn same_label_two_roles() -> TestApp {
    TestApp::new(|| {
        |cx: &mut BuildCx| {
            let heading = item(
                cx,
                Semantics {
                    role: Role::Heading,
                    label: Some("Save".to_owned()),
                    ..Semantics::default()
                },
                (20.0, 100.0),
                (120.0, 48.0),
            );
            let button = button(cx, "Save", (20.0, 200.0), (120.0, 48.0), || {});
            screen(cx, &[heading, button])
        }
    })
}

#[test]
fn a_label_finds_its_node_in_dp() {
    let (mut app, _taps) = three_buttons();
    let found = app.node(&Finder::label("Save"));
    assert_eq!(found.role, NodeRole::Button);
    assert_eq!(found.label.as_deref(), Some("Save"));
    assert!(!found.disabled);
    let b = found.bounds_dp;
    assert_eq!((b.x0, b.y0, b.x1, b.y1), (20.0, 100.0, 140.0, 148.0));
    assert_eq!(found.middle_dp(), (80.0, 124.0));
}

#[test]
fn a_role_finds_every_node_with_it() {
    let (mut app, _taps) = three_buttons();
    let labels: Vec<_> = app
        .nodes(&Finder::role(NodeRole::Button))
        .into_iter()
        .map(|n| n.label)
        .collect();
    assert_eq!(
        labels,
        [
            Some("Save".into()),
            Some("Cancel".into()),
            Some("Open".into())
        ]
    );
    assert!(app.nodes(&Finder::label("Nowhere")).is_empty());
}

#[test]
#[should_panic(expected = "no node with label \"Delete\" and role Button; \
                           3 nodes have role Button: \"Save\", \"Cancel\", \"Open\"")]
fn a_finder_that_matches_nothing_panics() {
    let (mut app, _taps) = three_buttons();
    app.node(&Finder::label("Delete").and_role(NodeRole::Button));
}

#[test]
#[should_panic(expected = "no node with label \"Delete\"; labels in the tree: ")]
fn a_label_that_matches_nothing_lists_the_labels() {
    let (mut app, _taps) = three_buttons();
    app.node(&Finder::label("Delete"));
}

#[test]
#[should_panic(expected = "2 nodes with label \"Save\"; give a role to pick one")]
fn a_finder_that_matches_two_panics() {
    let mut app = same_label_two_roles();
    app.node(&Finder::label("Save"));
}

#[test]
fn a_role_tells_two_same_labels_apart() {
    let mut app = same_label_two_roles();
    let found = app.node(&Finder::label("Save").and_role(NodeRole::Heading));
    assert_eq!(found.bounds_dp.y0, 100.0);
    let found = app.node(&Finder::label("Save").and_role(NodeRole::Button));
    assert_eq!(found.bounds_dp.y0, 200.0);
}

#[test]
fn shows_tells_whether_a_node_is_there() {
    let (mut app, _taps) = three_buttons();
    assert!(app.shows(&Finder::label("Open")));
    assert!(!app.shows(&Finder::label("Delete")));
}

#[test]
fn value_of_reads_the_nodes_value() {
    let mut app = TestApp::new(|| {
        |cx: &mut BuildCx| {
            let meter = item(
                cx,
                Semantics {
                    role: Role::Image,
                    label: Some("Strength".to_owned()),
                    value: Some("Good, 3 of 4".to_owned()),
                    ..Semantics::default()
                },
                (20.0, 100.0),
                (120.0, 48.0),
            );
            let plain = button(cx, "Save", (20.0, 200.0), (120.0, 48.0), || {});
            screen(cx, &[meter, plain])
        }
    });
    assert_eq!(
        app.value_of(&Finder::label("Strength")).as_deref(),
        Some("Good, 3 of 4")
    );
    assert_eq!(app.value_of(&Finder::label("Save")), None);
}

#[test]
fn an_accessibility_click_runs_the_handler() {
    let (mut app, taps) = three_buttons();
    app.accessibility_click(&Finder::label("Save"));
    assert_eq!(taps.get(), 1);
}

#[test]
fn a_click_on_a_disabled_button_is_refused() {
    let mut app = disabled_save();
    assert!(app.node(&Finder::label("Save")).disabled);
    assert!(!app.accessibility_action(&Finder::label("Save"), Action::Click));
}

#[test]
#[should_panic(expected = "the click on label \"Save\" was refused")]
fn accessibility_click_panics_when_refused() {
    let mut app = disabled_save();
    app.accessibility_click(&Finder::label("Save"));
}

/// A "Save" button that is disabled.
fn disabled_save() -> TestApp {
    TestApp::new(|| {
        |cx: &mut BuildCx| {
            let save = item(
                cx,
                Semantics {
                    role: Role::Button,
                    label: Some("Save".to_owned()),
                    disabled: true,
                    ..Semantics::default()
                },
                (20.0, 100.0),
                (120.0, 48.0),
            );
            cx.on_tap(save, || {});
            screen(cx, &[save])
        }
    })
}

#[test]
fn a_label_change_shows_without_a_frame() {
    let slot = Rc::new(Cell::new(None));
    let keep = slot.clone();
    let mut app = TestApp::new(move || {
        let name = signal("Before".to_owned());
        keep.set(Some(name));
        move |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_layout(e, || placed(20.0, 100.0, 120.0, 48.0));
            cx.bind_visual(e, filled);
            cx.bind_semantics(e, move || Semantics {
                role: Role::Button,
                label: Some(name.get()),
                ..Semantics::default()
            });
            screen(cx, &[e])
        }
    });
    let name = slot.get().expect("the root ran");
    assert!(app.shows(&Finder::label("Before")));
    app.update(|| name.set("After".to_owned()));
    assert!(app.shows(&Finder::label("After")), "the app reported it");
    assert!(!app.shows(&Finder::label("Before")));
}

#[test]
fn the_tree_is_rebuilt_after_a_frame() {
    let slot = Rc::new(Cell::new(None));
    let keep = slot.clone();
    let mut app = TestApp::new(move || {
        let width = signal(120.0_f32);
        keep.set(Some(width));
        move |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_layout(e, move || placed(20.0, 100.0, width.get(), 48.0));
            cx.bind_visual(e, filled);
            cx.bind_semantics(e, || Semantics {
                role: Role::Button,
                label: Some("Wide".to_owned()),
                ..Semantics::default()
            });
            screen(cx, &[e])
        }
    });
    let width = slot.get().expect("the root ran");
    let wide = Finder::label("Wide");
    assert_eq!(app.node(&wide).bounds_dp.x1, 140.0);
    app.update(|| width.set(200.0));
    assert!(app.frame(), "the box is wider");
    assert_eq!(
        app.node(&wide).bounds_dp.x1,
        220.0,
        "built from the new frame"
    );
}

/// What `f` panics with, as text.
fn panic_message(f: impl FnOnce()) -> String {
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .expect_err("the closure was meant to panic");
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .expect("a text payload")
}

/// `n` buttons labelled "L0" to "L<n-1>".
fn many_buttons(n: usize) -> TestApp {
    TestApp::new(move || {
        move |cx: &mut BuildCx| {
            let all: Vec<_> = (0..n)
                .map(|i| {
                    button(
                        cx,
                        &format!("L{i}"),
                        (0.0, 50.0 * i as f32),
                        (100.0, 48.0),
                        || {},
                    )
                })
                .collect();
            screen(cx, &all)
        }
    })
}

#[test]
fn a_miss_lists_at_most_twelve_labels() {
    let mut app = many_buttons(15);
    let message = panic_message(|| {
        app.node(&Finder::label("Nowhere"));
    });
    assert!(message.contains("\"L11\""), "{message}");
    assert!(!message.contains("\"L12\""), "{message}");
    assert!(message.ends_with(", and 3 more"), "{message}");
}

#[test]
fn a_role_with_no_nodes_says_so() {
    let mut app = same_label_two_roles();
    let message = panic_message(|| {
        app.node(&Finder::label("Save").and_role(NodeRole::Switch));
    });
    assert_eq!(
        message,
        "no node with label \"Save\" and role Switch; no node has role Switch"
    );
}

#[test]
fn a_tree_with_no_labels_says_so() {
    let mut app = TestApp::new(|| |cx: &mut BuildCx| screen(cx, &[]));
    let message = panic_message(|| {
        app.node(&Finder::label("Nowhere"));
    });
    assert_eq!(
        message,
        "no node with label \"Nowhere\"; the tree has no labelled node"
    );
}

#[test]
fn a_role_only_miss_is_the_bare_head() {
    let mut app = TestApp::new(|| |cx: &mut BuildCx| screen(cx, &[]));
    let message = panic_message(|| {
        app.node(&Finder::role(NodeRole::Button));
    });
    assert_eq!(message, "no node with role Button");
}

#[test]
fn a_failure_message_leaves_out_a_nodes_value() {
    let mut app = TestApp::new(|| {
        |cx: &mut BuildCx| {
            let field = |cx: &mut BuildCx, y: f32| {
                item(
                    cx,
                    Semantics {
                        role: Role::Image,
                        label: Some("Meter".to_owned()),
                        value: Some("hunter2".to_owned()),
                        ..Semantics::default()
                    },
                    (0.0, y),
                    (100.0, 48.0),
                )
            };
            let (a, b) = (field(cx, 0.0), field(cx, 100.0));
            screen(cx, &[a, b])
        }
    });
    let missing = panic_message(|| {
        app.node(&Finder::label("Nowhere"));
    });
    let two = panic_message(|| {
        app.node(&Finder::label("Meter"));
    });
    assert!(two.contains("2 nodes"), "{two}");
    for message in [missing, two] {
        assert!(!message.contains("hunter2"), "{message}");
    }
}
