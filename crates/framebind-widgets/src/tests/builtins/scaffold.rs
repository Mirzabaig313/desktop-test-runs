//! `scaffold`: a screen's bar above its body, with the body optionally scrolling, overlays
//! outside the scroll view and the snackbar host around it all.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::Role;
use framebind_core::{Edges, EditBuffer, Signal, View, signal};
use framebind_test::{Finder, TestApp, TestAppConfig};

use super::overlay_traps::warned;
use super::{assert_follows_theme_without_rebuild, height_of};
use crate::tests::snackbar::shows;
use crate::{SPACE, TypeRole, button, column, dialog, scaffold, show_snackbar, text, text_field};

/// A phone 400 × 800 dp at scale 1, so a layout number is dp and a pixel.
fn phone(safe_area: Edges) -> TestAppConfig {
    TestAppConfig {
        width_px: 400,
        height_px: 800,
        scale: 1.0,
        safe_area,
        ..TestAppConfig::default()
    }
}

const LABELS: [&str; 24] = [
    "R00", "R01", "R02", "R03", "R04", "R05", "R06", "R07", "R08", "R09", "R10", "R11", "R12",
    "R13", "R14", "R15", "R16", "R17", "R18", "R19", "R20", "R21", "R22", "R23",
];

/// A column of buttons far taller than the phone.
fn tall_body() -> Vec<Box<dyn View>> {
    LABELS
        .iter()
        .map(|l| Box::new(button(*l)) as Box<dyn View>)
        .collect()
}

/// The top of the node labelled `label`, in dp.
fn top_of(app: &mut TestApp, label: &str) -> f64 {
    app.node(&Finder::label(label)).bounds_dp.y0
}

/// A scrolled scaffold whose offset signal is stored in the returned slot.
fn scrolled() -> (TestApp, Rc<Cell<Option<Signal<f32>>>>) {
    let offset = Rc::new(Cell::new(None));
    let slot = offset.clone();
    let app = TestApp::from_config(phone(Edges::default()), move || {
        let shown = signal(0.0_f32);
        slot.set(Some(shown));
        scaffold(tall_body())
            .top_bar(button("Bar"))
            .scroll()
            .offset(shown)
    });
    (app, offset)
}

/// A slow drag of 60 dp up the body, and the fling it leaves, settled. Rows far below stay in
/// the tree and the ones up the page leave it, so a test reads a row in the middle.
fn drag_up(app: &mut TestApp) {
    app.drag((200.0, 600.0), (200.0, 540.0), 40);
    app.settle();
}

#[test]
fn a_scaffold_puts_the_bar_above_the_body() {
    let mut app = TestApp::from_config(phone(Edges::default()), || {
        scaffold((button("Body"),)).top_bar(button("Bar"))
    });
    let (bar, body) = (top_of(&mut app, "Bar"), top_of(&mut app, "Body"));
    assert_eq!(bar, 0.0, "the bar starts at the top");
    assert!(body >= bar + 44.0, "the body starts under the bar: {body}");
}

#[test]
fn an_unscrolled_body_fills_under_the_bar() {
    let mut app = TestApp::from_config(phone(Edges::default()), || {
        scaffold((button("Body"),)).top_bar(button("Bar"))
    });
    let body = app.node(&Finder::label("Body")).bounds_dp;
    assert_eq!(body.y0, 44.0, "no padding of its own under the bar");
    assert_eq!(body.x0, 0.0, "no padding at the side");
}

#[test]
fn a_scrolled_body_scrolls_under_a_fixed_bar() {
    let (mut app, _) = scrolled();
    let (bar, row) = (top_of(&mut app, "Bar"), top_of(&mut app, "R10"));
    drag_up(&mut app);
    assert_eq!(top_of(&mut app, "Bar"), bar, "the bar stays");
    assert!(
        top_of(&mut app, "R10") < row - 30.0,
        "the body moved up under the bar"
    );
}

#[test]
fn a_scrolled_body_is_padded_and_spaced() {
    let (mut app, _) = scrolled();
    let (bar, first) = (
        app.node(&Finder::label("Bar")),
        app.node(&Finder::label("R00")),
    );
    let second = app.node(&Finder::label("R01"));
    let padding = f64::from(SPACE.l);
    assert_eq!(first.bounds_dp.x0, padding, "padded at the side");
    assert_eq!(
        first.bounds_dp.y0,
        bar.bounds_dp.y1 + padding,
        "padded under the bar"
    );
    assert_eq!(
        second.bounds_dp.y0 - first.bounds_dp.y1,
        f64::from(SPACE.m),
        "the gap between rows"
    );
}

#[test]
fn the_offset_follows_both_ways() {
    let (mut app, offset) = scrolled();
    let offset = offset.get().expect("built");
    let start = top_of(&mut app, "R10");
    drag_up(&mut app);
    let after_drag = app.update(|| offset.get_untracked());
    assert!(after_drag > 30.0, "a drag wrote the offset: {after_drag}");
    let moved = start - top_of(&mut app, "R10");
    assert!(
        (moved - f64::from(after_drag)).abs() < 0.01,
        "the body moved by the offset: {moved} against {after_drag}"
    );
    // Written from outside, the view jumps there.
    app.update(|| offset.set(40.0));
    app.frame();
    let jumped = start - top_of(&mut app, "R10");
    assert!(
        (jumped - 40.0).abs() < 0.01,
        "a jump from outside: {jumped}"
    );
}

#[test]
fn an_offset_without_scroll_does_nothing() {
    let shown = Rc::new(Cell::new(None));
    let slot = shown.clone();
    let mut app = TestApp::from_config(phone(Edges::default()), move || {
        let offset = signal(0.0_f32);
        slot.set(Some(offset));
        scaffold((button("Body"),)).offset(offset)
    });
    let offset = shown.get().expect("built");
    let before = top_of(&mut app, "Body");
    app.update(|| offset.set(300.0));
    app.frame();
    assert_eq!(top_of(&mut app, "Body"), before, "nothing scrolls");
}

/// A scaffold with a bar button that counts its taps, and a dialog over it.
fn with_dialog() -> (TestApp, Signal<bool>, Rc<Cell<u32>>) {
    let made = Rc::new(Cell::new(None));
    let taps = Rc::new(Cell::new(0));
    let (slot, t) = (made.clone(), taps.clone());
    let app = TestApp::from_config(phone(Edges::default()), move || {
        let open = signal(false);
        slot.set(Some(open));
        scaffold(tall_body())
            .top_bar(button("Bar").on_tap(move || t.set(t.get() + 1)))
            .scroll()
            .overlay(dialog(open, "Confirm", text("Sure?")).button("Close", || {}))
    });
    (app, made.get().expect("built"), taps)
}

#[test]
fn an_overlay_is_outside_the_scroll_view() {
    let (mut app, open, taps) = with_dialog();
    assert_eq!(
        warned(app.app_mut(), "DialogInScrollView"),
        0,
        "the dialog is not built in the scroll view"
    );
    let (x, y) = app.node(&Finder::label("Bar")).middle_dp();
    app.update(|| open.set(true));
    app.settle();
    assert!(app.shows(&Finder::label("Confirm")), "the dialog shows");
    assert!(
        !app.shows(&Finder::label("R00")) && !app.shows(&Finder::label("Bar")),
        "the screen behind, bar included, is hidden from accessibility"
    );
    app.tap_at(x, y);
    assert_eq!(taps.get(), 0, "the scrim covers the bar");
}

#[test]
fn snackbars_reach_the_scaffolds_host() {
    let mut app = TestApp::from_config(phone(Edges::default()), || {
        scaffold((button("Body"),)).snackbars()
    });
    app.update(|| show_snackbar("Saved"));
    app.frame();
    assert!(
        shows(app.app_mut(), "Saved"),
        "the scaffold's host shows it"
    );
}

#[test]
fn a_scaffold_without_snackbars_has_no_host() {
    let mut app = TestApp::from_config(phone(Edges::default()), || scaffold((button("Body"),)));
    app.update(|| show_snackbar("Saved"));
    app.frame();
    assert!(!shows(app.app_mut(), "Saved"), "no host, no snackbar");
}

#[test]
fn a_scrolled_field_stays_above_the_keyboard() {
    const KEYBOARD_DP: f32 = 400.0;
    let buffer = Rc::new(RefCell::new(None));
    let slot = buffer.clone();
    let mut app = TestApp::from_config(phone(Edges::default()), move || {
        let value = signal(EditBuffer::new(""));
        *slot.borrow_mut() = Some(value);
        let mut body: Vec<Box<dyn View>> = LABELS[..10]
            .iter()
            .map(|l| Box::new(button(*l)) as Box<dyn View>)
            .collect();
        body.push(Box::new(text_field(value).placeholder("Email")));
        // The root pads by the safe area, the keyboard included, as an app's root does.
        column((scaffold(body).scroll(),)).grow(1.0).safe_area()
    });
    let field = Finder::role(Role::TextInput);
    app.tap(&field);
    assert!(
        app.node(&field).bounds_dp.y1 < 800.0,
        "the field shows before the keyboard"
    );
    assert!(
        app.node(&field).bounds_dp.y1 > f64::from(800.0 - KEYBOARD_DP),
        "it would sit under the keyboard"
    );
    // The keyboard comes up: the bottom inset grows by its height.
    app.app_mut().set_safe_area(Edges {
        bottom: KEYBOARD_DP,
        ..Edges::default()
    });
    app.frames(3);
    let shown = app.node(&field).bounds_dp;
    assert!(
        shown.y1 <= f64::from(800.0 - KEYBOARD_DP),
        "the field's bottom {} is above the keyboard",
        shown.y1
    );
    assert!(shown.y0 >= 0.0, "and still on the screen");
}

#[test]
fn a_scaffold_at_rest_allocates_nothing() {
    let mut app = TestApp::from_config(phone(Edges::default()), || {
        scaffold(tall_body())
            .top_bar(button("Bar"))
            .scroll()
            .snackbars()
            .overlay(dialog(signal(false), "Confirm", text("Sure?")).button("Close", || {}))
    });
    // `assert_steady` counts the heap operations of ten repainted frames (0 each, as this test
    // binary installs the counting allocator) and that no frame is wanted after them.
    app.assert_steady();
}

#[test]
fn theme_and_font_changes_rebuild_nothing() {
    let mut app = TestApp::from_config(phone(Edges::default()), || {
        scaffold((text("Title").style(TypeRole::Headline), button("After")))
            .top_bar(button("Bar"))
            .scroll()
    });
    assert_follows_theme_without_rebuild(
        &mut app,
        height_of(Finder::label("Title")),
        &[
            Finder::label("Bar"),
            Finder::label("Title"),
            Finder::label("After"),
        ],
    );
}
