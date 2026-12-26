//! The icon and the icon button, each against the component contract
//! (`docs/component-contract.md`).

use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Action, Role};
use framebind_core::{App, Key, KeyEvent, Signal, signal};

use super::accessibility::{act, all, labelled, summary, tree};
use super::{
    NONE, Slot, app_at, bounds, counted, fills_at, glyph_colors_at, label, middle, painter, premul,
    probe, tap,
};
use crate::{ButtonVariant, ColorRole, column, default_theme, icon, icon_button, icons};

#[test]
fn an_icon_without_a_label_is_hidden_from_accessibility() {
    let mut app = app_at(400, 1.0, || {
        column((
            icon(icons::CHECK),
            icon(icons::TRASH).label(label("Deleted")),
        ))
    });
    let u = tree(&mut app);
    let images: Vec<_> = all(&u, Role::Image)
        .into_iter()
        .map(|(_, n)| n.label())
        .collect();
    assert_eq!(
        images,
        [Some("Deleted")],
        "only the labelled one: {:?}",
        summary(&u)
    );
}

#[test]
fn an_icon_follows_the_theme_and_keeps_its_size() {
    let builds = Rc::new(Cell::new(0));
    let slot = Slot::default();
    let s = slot.clone();
    let mut app = App::new(
        painter(),
        counted(&builds, move || {
            column((
                probe(icon(icons::STAR), &s),
                icon(icons::STAR).size(32.0).color(ColorRole::Danger),
            ))
        }),
    );
    app.set_viewport(800, 1600, 2.0);
    app.frame(0).expect("frame");
    for dark in [false, true] {
        app.set_system_dark(dark);
        let c = default_theme(dark).colors;
        assert_eq!(
            glyph_colors_at(&mut app, 0),
            [premul(c.on_surface), premul(c.danger)],
            "dark={dark}"
        );
    }
    let size = |app: &App| {
        let f = app.layout_of(slot.get().expect("built")).expect("alive");
        (f.w, f.h)
    };
    assert_eq!(size(&app), (24.0, 24.0), "dp, whatever the scale");
    app.set_font_scale(2.0);
    app.set_font_weight_adjustment(300);
    app.frame(0);
    assert_eq!(size(&app), (24.0, 24.0), "an icon is not text");
    assert_eq!(builds.get(), 1, "no rebuild");
}

#[test]
fn an_icon_button_is_named_by_its_label_and_activates_with_the_keyboard() {
    let taps = Rc::new(Cell::new(0));
    let t = taps.clone();
    let slot = Slot::default();
    let s = slot.clone();
    let enabled: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let e = enabled.clone();
    let mut app = app_at(400, 2.0, move || {
        let on = signal(true);
        e.set(Some(on));
        column((probe(
            icon_button(icons::X, label("Close"))
                .on_tap(move || t.set(t.get() + 1))
                .enabled(on),
            &s,
        ),))
    });
    let f = app.layout_of(slot.get().expect("built")).expect("alive");
    assert_eq!((f.w, f.h), (44.0, 44.0), "the control height, in dp");
    let u = tree(&mut app);
    let (close, node) = labelled(&u, Role::Button, "Close");
    assert!(!node.is_disabled());
    assert!(all(&u, Role::Image).is_empty(), "the icon is not read");

    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(tree(&mut app).focus, close);
    assert!(app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert!(app.key_event(KeyEvent::new(Key::Char(' '), NONE)));
    assert_eq!(taps.get(), 2);
    assert!(act(&mut app, close, Action::Click));
    assert_eq!(taps.get(), 3);

    // Disabled: said so, and nothing activates it.
    let on = enabled.get().expect("built");
    app.update(|| on.set(false));
    app.frame(0);
    let u = tree(&mut app);
    assert!(labelled(&u, Role::Button, "Close").1.is_disabled());
    assert!(!app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert!(!act(&mut app, close, Action::Click));
    let (x, y) = middle(bounds(&u, close));
    tap(&mut app, x * 2.0, y * 2.0);
    assert_eq!(taps.get(), 3);
}

#[test]
fn an_icon_button_takes_its_colours_from_the_theme() {
    let builds = Rc::new(Cell::new(0));
    let mut app = App::new(
        painter(),
        counted(&builds, || {
            column((icon_button(icons::PLUS, label("Add"))
                .variant(ButtonVariant::Filled)
                .on_tap(|| {}),))
        }),
    );
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    for dark in [false, true] {
        app.set_system_dark(dark);
        let c = default_theme(dark).colors;
        assert_eq!(
            fills_at(&mut app, 0),
            [premul(c.primary_fill)],
            "dark={dark}"
        );
        assert_eq!(glyph_colors_at(&mut app, 0), [premul(c.on_primary)]);
    }
    // Font scale and bold text: no text, nothing to change, no rebuild.
    app.set_font_scale(2.0);
    app.set_font_weight_adjustment(300);
    assert_eq!(
        fills_at(&mut app, 0),
        [premul(default_theme(true).colors.primary_fill)]
    );
    assert_eq!(builds.get(), 1, "no rebuild");
}
