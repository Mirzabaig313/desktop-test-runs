//! `notice`: a message in a box, one live label for accessibility services, with an optional
//! button at its end, in the info or the danger tone.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Live, Node, Role};
use framebind_core::testing::{AppCounts, instances};
use framebind_core::{
    AccessibilityChange, BuildCx, Key, KeyEvent, Modifiers, PointerEvent, PointerPhase, Signal,
    View, signal,
};
use framebind_test::{Finder, TestApp};

use super::super::premul;
use super::{assert_follows_theme_without_rebuild, glyph_colors, height_of, phone_app};
use crate::{NoticeTone, SPACE, column, default_theme, notice, show_when};

const MESSAGE: &str = "Wrong password. Try again.";

/// The nodes of the tree that say `words`, as their label or their value.
fn saying(app: &mut TestApp, words: &str) -> Vec<Node> {
    app.tree()
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some(words) || n.value() == Some(words))
        .map(|(_, n)| n.clone())
        .collect()
}

/// The fills of the quads of the last frame `app` drew.
fn quad_fills(app: &TestApp) -> Vec<[f32; 4]> {
    instances(app.scene())
        .quads
        .iter()
        .map(|q| q.fill)
        .collect()
}

#[test]
fn a_notice_is_a_live_label_read_once() {
    let mut app = phone_app(|| column((notice(MESSAGE),)));
    let found = saying(&mut app, MESSAGE);
    assert_eq!(found.len(), 1, "one node says the message");
    let node = &found[0];
    assert_eq!(node.role(), Role::Label);
    assert_eq!(node.value(), Some(MESSAGE));
    assert_eq!(node.label(), None, "named by its value alone");
    assert_eq!(node.live(), Some(Live::Polite));
}

/// An app over a notice shown while `shown` reads true, with a message that follows `line`; the
/// two signals and the count of root builds.
fn notice_over_signals() -> (TestApp, Signal<bool>, Signal<String>, Rc<Cell<u32>>) {
    let builds = Rc::new(Cell::new(0));
    let slot = Rc::new(Cell::new(None));
    let (b, s) = (Rc::clone(&builds), Rc::clone(&slot));
    let mut app = phone_app(move || {
        move |cx: &mut BuildCx| {
            b.set(b.get() + 1);
            let (shown, line) = (signal(false), signal(MESSAGE.to_owned()));
            s.set(Some((shown, line)));
            column((show_when(
                move || shown.get(),
                move || notice(move || line.get()),
            ),))
            .build(cx)
        }
    });
    app.app_mut().set_accessibility_active(true);
    let (shown, line) = slot.get().expect("built");
    (app, shown, line, builds)
}

#[test]
fn a_changed_message_is_announced_again() {
    let (mut app, shown, line, builds) = notice_over_signals();
    assert!(saying(&mut app, MESSAGE).is_empty(), "hidden at first");

    // It appears: a live node is added, which a screen reader speaks, and nothing else is.
    app.update(|| shown.set(true));
    app.frame();
    assert_eq!(
        app.app().accessibility_urgency(),
        AccessibilityChange::Urgent
    );
    assert_eq!(AppCounts::of(app.app()).pending_announcements, 0, "no copy");
    let first = saying(&mut app, MESSAGE);
    assert_eq!(first.len(), 1, "read once");
    let id = app.node(&Finder::role(Role::Label)).id;

    // The same message again changes nothing a service hears.
    app.update(|| line.set(MESSAGE.to_owned()));
    app.frame();
    assert_eq!(app.app().accessibility_urgency(), AccessibilityChange::None);

    // A new message: the same live node with the new words, sent at once.
    let other = "No connection. Check the network.";
    app.update(|| line.set(other.to_owned()));
    app.frame();
    assert_eq!(
        app.app().accessibility_urgency(),
        AccessibilityChange::Urgent
    );
    assert_eq!(AppCounts::of(app.app()).pending_announcements, 0, "no copy");
    let found = saying(&mut app, other);
    assert_eq!(found.len(), 1, "read once");
    assert_eq!(found[0].live(), Some(Live::Polite));
    assert_eq!(app.node(&Finder::role(Role::Label)).id, id, "the same node");
    assert!(
        saying(&mut app, MESSAGE).is_empty(),
        "the old words are gone"
    );
    assert_eq!(builds.get(), 1, "built once");
}

#[test]
fn a_danger_notice_uses_the_danger_roles() {
    let mut app = phone_app(|| {
        column((notice(MESSAGE)
            .tone(NoticeTone::Danger)
            .button("Try again", || {}),))
    });
    for dark in [false, true] {
        app.app_mut().set_system_dark(dark);
        app.frame();
        let c = default_theme(dark).colors;
        assert!(
            quad_fills(&app).contains(&premul(c.danger_container)),
            "the box is the danger container, dark {dark}"
        );
        let ink = premul(c.on_danger_container);
        assert!(
            glyph_colors(&app).iter().all(|g| *g == ink),
            "the message and the button's label, dark {dark}"
        );
    }
    let info = phone_app(|| column((notice(MESSAGE),)));
    let c = default_theme(false).colors;
    assert!(quad_fills(&info).contains(&premul(c.fill)), "info: Fill");
    assert!(!quad_fills(&info).contains(&premul(c.danger_container)));
    assert!(
        glyph_colors(&info)
            .iter()
            .all(|g| *g == premul(c.on_surface)),
        "info: OnSurface"
    );
}

#[test]
fn the_button_shows_its_press_on_either_tone() {
    for tone in [NoticeTone::Info, NoticeTone::Danger] {
        let mut app =
            phone_app(move || column((notice(MESSAGE).tone(tone).button("Try again", || {}),)));
        for dark in [false, true] {
            app.app_mut().set_system_dark(dark);
            app.frame();
            let c = default_theme(dark).colors;
            assert!(
                !quad_fills(&app).contains(&premul(c.fill_pressed)),
                "{tone:?}"
            );
            // The phone is at scale 1, so a dp is a pixel.
            let b = app.node(&Finder::label("Try again")).bounds_dp;
            let (x, y) = (((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
            app.app_mut()
                .pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, 0));
            app.frame();
            assert!(
                quad_fills(&app).contains(&premul(c.fill_pressed)),
                "{tone:?}, dark {dark}: the press shows"
            );
            app.app_mut().pointer(PointerEvent::cancel(0));
            app.frame();
        }
    }
}

#[test]
fn the_action_is_a_named_button() {
    let taps = Rc::new(Cell::new(0));
    let t = Rc::clone(&taps);
    let mut app = phone_app(move || {
        column((notice(MESSAGE).button("Try again", move || t.set(t.get() + 1)),))
    });
    let found = app.node(&Finder::label("Try again"));
    assert_eq!(found.role, Role::Button);
    assert_eq!(app.nodes(&Finder::label("Try again")).len(), 1, "read once");
    // Drawn at the look's control height, and tapped over its smallest target: a touch just
    // above the drawn box, inside the target, taps it.
    let controls = default_theme(false).controls;
    let b = found.bounds_dp;
    assert!(b.y1 - b.y0 + 0.01 >= f64::from(controls.control_height));
    let reach = (controls.min_target - (b.y1 - b.y0) as f32) / 2.0;
    assert!(reach > 0.5, "the target is taller than the drawn box");
    app.tap_at(((b.x0 + b.x1) / 2.0) as f32, b.y0 as f32 - reach + 0.5);
    assert_eq!(taps.get(), 1, "a tap inside the target");
    app.tap(&Finder::label("Try again"));
    assert_eq!(taps.get(), 2, "a tap");
    app.accessibility_click(&Finder::label("Try again"));
    assert_eq!(taps.get(), 3, "an accessibility click");
    for key in [Key::Tab, Key::Enter] {
        app.app_mut()
            .key_event(KeyEvent::new(key, Modifiers::default()));
        app.frame();
    }
    assert_eq!(taps.get(), 4, "Tab then Enter");
}

#[test]
fn a_long_message_wraps_at_font_scale_2() {
    let long = "The server did not answer, so your notes were not synced. They stay on this \
                phone and sync when the connection is back.";
    let mut app = phone_app(move || column((notice(long).button("Retry", || {}),)));
    let one_line = height_of(Finder::label("Retry"))(&mut app);
    app.app_mut().set_font_scale(2.0);
    app.frame();
    let message = app.node(&Finder::role(Role::Label)).bounds_dp;
    let button = app.node(&Finder::label("Retry")).bounds_dp;
    assert_eq!(
        app.value_of(&Finder::role(Role::Label)).as_deref(),
        Some(long)
    );
    assert!(
        message.y1 - message.y0 > 4.0 * one_line,
        "wrapped onto many lines, none cut: {:?}",
        message
    );
    let pad = f64::from(SPACE.m);
    assert!(message.x0 >= pad, "inside the box's padding: {message:?}");
    assert!(
        button.x1 <= 400.0 - pad + 0.5,
        "the button stays inside the box: {button:?}"
    );
    assert!(
        message.x1 - message.x0 > 150.0,
        "the message keeps most of the width: {message:?}"
    );
    assert!(message.x1 <= button.x0 + 0.5, "the button at its end");
}

#[test]
fn a_notice_follows_theme_without_rebuild() {
    let mut app = phone_app(|| {
        column((notice(MESSAGE)
            .tone(NoticeTone::Danger)
            .button("Try again", || {}),))
    });
    assert_follows_theme_without_rebuild(
        &mut app,
        height_of(Finder::role(Role::Label)),
        &[Finder::role(Role::Label), Finder::label("Try again")],
    );
}

#[test]
fn a_notice_at_rest_allocates_nothing() {
    let mut app = phone_app(|| {
        column((
            notice(MESSAGE).button("Try again", || {}),
            notice(MESSAGE).tone(NoticeTone::Danger),
        ))
    });
    app.assert_steady();
}
