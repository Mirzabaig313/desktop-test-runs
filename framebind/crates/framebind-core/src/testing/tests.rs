use crate::test_support::painter;
use crate::testing::AppCounts;
use crate::{App, BuildCx, Dimension, LayoutStyle, Urgency, announce, signal};

const FRAME_NS: i64 = 16_666_667;

/// A painted app with one box and one text.
fn app() -> App {
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            let root = cx.element();
            let text = cx.text(
                || "Hello".to_owned(),
                || (crate::TextStyle::default(), crate::Rgba(0, 0, 0, 255)),
            );
            let boxed = cx.element();
            cx.bind_layout(boxed, || LayoutStyle {
                width: Dimension::Dp(100.0),
                height: Dimension::Dp(50.0),
                ..LayoutStyle::default()
            });
            cx.set_children(root, &[text, boxed]);
            root
        }
    });
    app.set_viewport(400, 400, 1.0);
    assert!(app.frame(FRAME_NS).is_some());
    app
}

#[test]
fn counts_equal_the_apps_own_readings() {
    let app = app();
    let counts = AppCounts::of(&app);
    assert_eq!(counts.measure_calls, app.measure_calls());
    assert_eq!(counts.layout_passes, app.layout_passes());
    assert_eq!(counts.live_elements, app.live_elements());
    assert_eq!(counts.layout_nodes, app.layout_nodes());
    assert_eq!(counts.live_reactive_nodes, app.live_reactive_nodes());
    assert_eq!(counts.pending_announcements, app.pending_announcements());
}

#[test]
fn the_first_frame_measured_and_laid_out() {
    let counts = AppCounts::of(&app());
    assert!(counts.measure_calls > 0, "the text was measured");
    assert!(counts.layout_passes > 0, "the tree was laid out");
    assert_eq!(counts.live_elements, 3);
    assert_eq!(counts.layout_nodes, 3, "one layout node per element");
    assert!(counts.live_reactive_nodes > 0);
}

#[test]
fn a_snapshot_is_a_copy_that_compares() {
    let mut app = app();
    let before = AppCounts::of(&app);
    let copy = before;
    assert_eq!(before, copy);
    app.update(|| {
        signal(0_u8);
    });
    assert_ne!(
        AppCounts::of(&app),
        before,
        "a new signal changes the reactive count"
    );
    assert_eq!(copy, before, "the earlier snapshot did not move");
}

#[test]
fn pending_announcements_count_what_waits_for_a_tree() {
    let mut app = app();
    app.set_accessibility_active(true);
    assert_eq!(AppCounts::of(&app).pending_announcements, 0);
    app.update(|| announce("Saved", Urgency::Polite));
    assert_eq!(AppCounts::of(&app).pending_announcements, 1);
    drop(app.accessibility_tree());
    assert_eq!(
        AppCounts::of(&app).pending_announcements,
        0,
        "the build handed it over"
    );
}
