//! The text options of a field that take a `TextValue`: the placeholder, the eye's name and the
//! eye's visible words. Each follows the signals a closure reads, with no rebuild.

use framebind_core::testing;
use std::cell::Cell;
use std::rc::Rc;

use accesskit::Role;
use framebind_core::{App, BuildCx, EditBuffer, Rgba, Signal, View, signal};
use framebind_render::color::to_linear_premul;

use super::{FRAME_NS, app_at, tap_eye};
use crate::tests::accessibility::{all, labelled, name_and_placeholder, only, tree, words};
use crate::{default_theme, secret_field, text_field};

/// How many glyphs the next frame draws in colour `c`.
fn glyphs_in(app: &mut App, c: Rgba) -> usize {
    app.repaint_all();
    let drawn = app.frame(0).expect("drawn");
    let ink = to_linear_premul(c);
    testing::instances(&drawn.scene)
        .glyphs
        .iter()
        .filter(|g| g.color == ink)
        .count()
}

/// An app over `make(buffer)` that also hands back the signal `make` gets, for the test to set.
fn app_over_word<V: View + 'static>(
    make: impl FnOnce(Signal<&'static str>) -> V + 'static,
) -> (App, Signal<&'static str>) {
    let slot: Rc<Cell<Option<Signal<&'static str>>>> = Rc::new(Cell::new(None));
    let put = Rc::clone(&slot);
    let app = app_at(400, 1.0, move || {
        let word = signal("Name");
        put.set(Some(word));
        make(word)
    });
    (app, slot.get().expect("set by the build"))
}

/// Sets `word`, draws a frame, and returns the new accessibility tree.
fn say(app: &mut App, word: Signal<&'static str>, to: &'static str) -> accesskit::TreeUpdate {
    app.update(move || word.set(to));
    // A name alone paints nothing, so a frame may be skipped.
    let _ = app.frame(FRAME_NS);
    tree(app)
}

#[test]
fn a_closure_placeholder_follows_its_signal() {
    let (mut app, word) = app_over_word(|word| {
        text_field(signal(EditBuffer::new(""))).placeholder(move || word.get().to_owned())
    });
    let muted = default_theme(false).colors.on_surface_muted;
    assert_eq!(glyphs_in(&mut app, muted), 4, "\"Name\" shows");
    let u = tree(&mut app);
    let (id, field) = only(&u, Role::TextInput);
    assert_eq!(field.label(), Some("Name"));
    assert_eq!(
        name_and_placeholder(&u, id),
        (Some("Name".into()), Some("Name".into()))
    );

    let u = say(&mut app, word, "Nom");
    assert_eq!(glyphs_in(&mut app, muted), 3, "\"Nom\" shows");
    let (id, field) = only(&u, Role::TextInput);
    assert_eq!(field.label(), Some("Nom"), "the field's name follows");
    assert_eq!(
        name_and_placeholder(&u, id),
        (Some("Nom".into()), Some("Nom".into()))
    );
}

#[test]
fn an_owned_placeholder_names_the_field() {
    let mut app = app_at(400, 1.0, || {
        text_field(signal(EditBuffer::new(""))).placeholder(String::from("Owned"))
    });
    let u = tree(&mut app);
    assert_eq!(only(&u, Role::TextInput).1.label(), Some("Owned"));
}

#[test]
fn an_empty_placeholder_names_nothing() {
    let mut app = app_at(400, 1.0, || {
        text_field(signal(EditBuffer::new(""))).placeholder("")
    });
    assert_eq!(
        glyphs_in(&mut app, default_theme(false).colors.on_surface_muted),
        0
    );
    let u = tree(&mut app);
    assert_eq!(only(&u, Role::TextInput).1.label(), None);
}

#[test]
fn a_closure_that_goes_empty_drops_the_name() {
    let (mut app, word) = app_over_word(|word| {
        text_field(signal(EditBuffer::new(""))).placeholder(move || word.get().to_owned())
    });
    let u = say(&mut app, word, "");
    assert_eq!(only(&u, Role::TextInput).1.label(), None);
    assert_eq!(
        glyphs_in(&mut app, default_theme(false).colors.on_surface_muted),
        0
    );
}

#[test]
fn a_closure_reveal_label_follows_its_signal() {
    let (mut app, word) = app_over_word(|word| {
        secret_field(signal(EditBuffer::new_secret())).reveal_label(move || word.get().to_owned())
    });
    let u = tree(&mut app);
    assert_eq!(labelled(&u, Role::Button, "Name").1.label(), Some("Name"));
    let u = say(&mut app, word, "Afficher");
    assert_eq!(
        labelled(&u, Role::Button, "Afficher").1.label(),
        Some("Afficher")
    );
    assert_eq!(all(&u, Role::Button).len(), 1, "still one eye");
}

#[test]
fn an_owned_reveal_label_names_the_eye() {
    let mut app = app_at(400, 1.0, || {
        secret_field(signal(EditBuffer::new_secret())).reveal_label(String::from("Show code"))
    });
    let u = tree(&mut app);
    labelled(&u, Role::Button, "Show code");
    assert!(words(&u).contains(&"Show code"));
}

/// How many glyphs of the eye's colour (`Primary`) the next frame draws: the eye's words.
fn eye_glyphs(app: &mut App) -> usize {
    glyphs_in(app, default_theme(false).colors.primary)
}

#[test]
fn the_eye_shows_the_apps_words() {
    let mut app = app_at(400, 1.0, || {
        secret_field(signal(EditBuffer::new_secret())).reveal_text("Ver", "Ocultar")
    });
    assert_eq!(eye_glyphs(&mut app), 3, "\"Ver\" while masked");
    tap_eye(&mut app);
    assert_eq!(eye_glyphs(&mut app), 7, "\"Ocultar\" while shown");
    tap_eye(&mut app);
    assert_eq!(eye_glyphs(&mut app), 3, "\"Ver\" again");
}

#[test]
fn default_eye_words_are_show_and_hide() {
    let mut app = app_at(400, 1.0, || secret_field(signal(EditBuffer::new_secret())));
    assert_eq!(eye_glyphs(&mut app), 4, "\"Show\"");
    // The glyphs of "Show" and of "Hide" differ, and both are four letters.
    let masked = glyph_ids(&mut app);
    tap_eye(&mut app);
    assert_eq!(eye_glyphs(&mut app), 4, "\"Hide\"");
    assert_ne!(glyph_ids(&mut app), masked, "another word");
}

/// The atlas coordinates of the eye's glyphs, in drawing order: they tell the letters apart.
fn glyph_ids(app: &mut App) -> Vec<[f32; 4]> {
    app.repaint_all();
    let drawn = app.frame(0).expect("drawn");
    let ink = to_linear_premul(default_theme(false).colors.primary);
    testing::instances(&drawn.scene)
        .glyphs
        .iter()
        .filter(|g| g.color == ink)
        .map(|g| g.uv)
        .collect()
}

#[test]
fn closure_words_follow_their_signals() {
    let (mut app, word) = app_over_word(|word| {
        secret_field(signal(EditBuffer::new_secret()))
            .reveal_text(move || word.get().to_owned(), "Ocultar")
    });
    assert_eq!(eye_glyphs(&mut app), 4, "\"Name\"");
    app.update(move || word.set("Ver"));
    let _ = app.frame(FRAME_NS);
    assert_eq!(
        eye_glyphs(&mut app),
        3,
        "\"Ver\": the closure's signal changed"
    );
}

#[test]
fn owned_words_show() {
    let mut app = app_at(400, 1.0, || {
        secret_field(signal(EditBuffer::new_secret()))
            .reveal_text(String::from("Ver"), String::from("Ocultar"))
    });
    assert_eq!(eye_glyphs(&mut app), 3);
}

#[test]
fn services_read_the_name_not_the_words() {
    let mut app = app_at(400, 1.0, || {
        secret_field(signal(EditBuffer::new_secret()))
            .reveal_label("Mostrar contrasena")
            .reveal_text("Ver", "Ocultar")
    });
    for toggled in [accesskit::Toggled::False, accesskit::Toggled::True] {
        let u = tree(&mut app);
        let (_, eye) = labelled(&u, Role::Button, "Mostrar contrasena");
        assert_eq!(eye.toggled(), Some(toggled));
        let read: Vec<&str> = words(&u).into_iter().filter(|w| w.len() > 3).collect();
        assert!(
            read.iter()
                .all(|w| !w.contains("Show") && !w.contains("Hide")),
            "no English word is read: {read:?}"
        );
        // As before, the eye's own text is not read beside its name.
        assert!(
            !read.iter().any(|w| *w == "Ver" || *w == "Ocultar"),
            "{read:?}"
        );
        tap_eye(&mut app);
    }
}

#[test]
fn reveal_text_on_a_plain_field_adds_nothing() {
    let mut app = app_at(400, 1.0, || {
        text_field(signal(EditBuffer::new("abc"))).reveal_text("Ver", "Ocultar")
    });
    assert_eq!(eye_glyphs(&mut app), 0, "no eye, so no word in its colour");
    assert!(all(&tree(&mut app), Role::Button).is_empty());
}

/// The eye's bounds in dp, and the box's.
fn eye_and_box(app: &mut App) -> (accesskit::Rect, accesskit::Rect) {
    let u = tree(app);
    let eye = all(&u, Role::Button)
        .into_iter()
        .find(|(_, n)| n.toggled().is_some())
        .and_then(|(_, n)| n.bounds())
        .expect("the eye");
    // A masked secret is a password input; a shown one, a text input.
    let field = [Role::PasswordInput, Role::TextInput]
        .into_iter()
        .find_map(|r| all(&u, r).into_iter().next())
        .and_then(|(_, n)| n.bounds())
        .expect("the box");
    (eye, field)
}

#[test]
fn the_eye_fits_the_wider_word() {
    let mut plain = app_at(400, 1.0, || secret_field(signal(EditBuffer::new_secret())));
    let (eye, field) = eye_and_box(&mut plain);
    assert_eq!(eye.x1 - eye.x0, 48.0, "the touch target without the option");
    assert_eq!(eye.x1, field.x1, "at the box's end");

    let mut wide = app_at(400, 1.0, || {
        secret_field(signal(EditBuffer::new_secret())).reveal_text("Ver", "Ocultar")
    });
    let (masked, field) = eye_and_box(&mut wide);
    assert!(
        masked.x1 - masked.x0 > 48.0,
        "wider than the touch target for \"Ocultar\", though \"Ver\" shows: {masked:?}"
    );
    assert!((masked.x1 - field.x1).abs() < 0.01, "at the box's end");
    assert_eq!(
        masked.y1 - masked.y0,
        field.y1 - field.y0,
        "as tall as the box"
    );
    tap_eye(&mut wide);
    let (shown, _) = eye_and_box(&mut wide);
    assert_eq!(shown, masked, "a tap moves neither the eye nor its edges");
    tap_eye(&mut wide);
    assert_eq!(eye_and_box(&mut wide).0, masked, "nor does the tap back");
}

/// The right edge of the field's own text area in px: the clip its glyphs are drawn in.
fn text_area_end(app: &mut App) -> f32 {
    app.repaint_all();
    let drawn = app.frame(0).expect("drawn");
    let ink = to_linear_premul(default_theme(false).colors.on_surface);
    let clip = testing::instances(&drawn.scene)
        .glyphs
        .iter()
        .find(|g| g.color == ink)
        .expect("the secret's bullets")
        .clip;
    clip[0] + clip[2]
}

#[test]
fn the_text_area_ends_where_the_eye_starts() {
    let builds = Rc::new(Cell::new(0));
    let counted = Rc::clone(&builds);
    let mut app = app_at(400, 1.0, move || {
        move |cx: &mut BuildCx| {
            counted.set(counted.get() + 1);
            let mut buffer = EditBuffer::new_secret();
            buffer.insert("123456");
            secret_field(signal(buffer))
                .reveal_text("Mostrar", "Ocultar")
                .build(cx)
        }
    });
    let (eye, _) = eye_and_box(&mut app);
    assert!(
        text_area_end(&mut app) <= eye.x0 as f32 + 0.01,
        "at the start: the text area ends at {} px, the eye starts at {}",
        text_area_end(&mut app),
        eye.x0
    );
    app.set_font_scale(2.0);
    app.set_font_weight_adjustment(300);
    let _ = app.frame(FRAME_NS);
    let _ = app.frame(2 * FRAME_NS);
    let (eye, _) = eye_and_box(&mut app);
    assert!(
        eye.x1 - eye.x0 >= 48.0,
        "at least the touch target: {eye:?}"
    );
    assert!(
        eye.x1 - eye.x0 > 80.0,
        "the bigger bold words widen the eye: {eye:?}"
    );
    let end = text_area_end(&mut app);
    assert!(
        end <= eye.x0 as f32 + 0.01,
        "the text area ends at {end} px, the eye starts at {}",
        eye.x0
    );
    assert_eq!(builds.get(), 1, "no rebuild");
}

#[test]
fn a_secret_field_with_long_words_settles() {
    let mut app = app_at(400, 1.0, || {
        secret_field(signal(EditBuffer::new_secret())).reveal_text("Mostrar", "Ocultar")
    });
    super::assert_steady(&mut app);
}
