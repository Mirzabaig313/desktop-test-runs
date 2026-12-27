//! A plain field over a secret buffer is a secret's field: `InputKind::holds_secret` asks the buffer
//! as well as the kind, on every side the text can leave by.

use super::*;

/// Its letters are of two heights, bullets of one.
const TEXT: &str = "abc";

/// `make` over an empty secret buffer, focused, holding [`TEXT`].
fn over_a_secret<V: View + 'static>(
    make: impl FnOnce(Signal<EditBuffer>) -> V + 'static,
) -> Harness {
    let mut h = harness(400.0, EditBuffer::new_secret(), make);
    h.tap(100.0, 24.0, 100);
    h.commit(TEXT);
    h.frames(1);
    h
}

fn number(buffer: Signal<EditBuffer>) -> TextField {
    text_field(buffer).kind(InputKind::Number)
}

/// Whether the text is drawn as bullets: one glyph for each character, all of one height.
fn drawn_masked(h: &mut Harness) -> bool {
    let ink = default_theme(false).colors.on_surface;
    let glyphs = secret_glyphs(h, ink);
    assert_eq!(glyphs.len(), TEXT.len());
    glyphs.iter().all(|g| g.bounds[3] == glyphs[0].bounds[3])
}

#[test]
fn it_is_masked_on_every_side() {
    let fields: [fn(Signal<EditBuffer>) -> TextField; 3] =
        [number, text_field, |b| text_field(b).multiline(2, None)];
    for make in fields {
        let mut h = over_a_secret(make);
        assert!(drawn_masked(&mut h), "on the screen");
        let u = tree(&mut h.app);
        assert_eq!(only(&u, Role::PasswordInput).1.value(), Some("•••"));
        assert!(!words(&u).contains(&TEXT));
        let config = h.app.input_config().expect("focused");
        assert_eq!(config.kind, InputKind::Secret { revealed: false });
        assert!(!config.suggestions);
        assert_eq!(h.app.ime_text(ImeText::Before(32)), Some("•••".into()));
        h.app.take_requests();
        for action in [MenuAction::SelectAll, MenuAction::Copy, MenuAction::Cut] {
            h.app.ime_edit(ImeEdit::Menu(action));
        }
        assert_eq!(copies(&h.app.take_requests()), []);
        assert_eq!(h.text(), TEXT, "no cut");
    }
}

#[test]
fn its_eye_reveals_it_and_the_background_masks_it() {
    let mut h = over_a_secret(number);
    let u = tree(&mut h.app);
    let eye = labelled(&u, Role::Button, "Show password").0;
    assert!(act(&mut h.app, eye, Action::Click));
    h.frames(1);
    assert!(!drawn_masked(&mut h), "revealed");
    assert_eq!(
        h.app.input_config().map(|c| c.kind),
        Some(InputKind::Secret { revealed: true })
    );
    assert_eq!(
        only(&tree(&mut h.app), Role::TextInput).1.value(),
        Some(TEXT)
    );
    h.app.take_requests();
    h.app.ime_edit(ImeEdit::Menu(MenuAction::SelectAll));
    h.app.ime_edit(ImeEdit::Menu(MenuAction::Copy));
    assert_eq!(copies(&h.app.take_requests()), [(TEXT.to_owned(), true)]);
    h.app.set_foreground(false);
    assert!(drawn_masked(&mut h), "masked again");
}

/// A long press selects a word of a plain text, which would show where a secret's spaces are.
#[test]
fn a_long_press_selects_all_of_it() {
    let mut h = harness(400.0, EditBuffer::new_secret(), text_field);
    h.tap(100.0, 24.0, 100);
    h.commit("two words");
    h.frames(2);
    h.hold(PAD_X + 10.0, 24.0, 400);
    h.lift(PAD_X + 10.0, 24.0);
    assert_eq!(h.selection(), 0..9);
}

/// So does a double tap, once the tap that focused the field is too old to be its first.
#[test]
fn a_double_tap_selects_all_of_it() {
    let mut h = harness(400.0, EditBuffer::new_secret(), text_field);
    h.tap(100.0, 24.0, 100);
    h.commit("two words");
    h.frames(2);
    h.tap(PAD_X + 10.0, 24.0, 1_000);
    h.tap(PAD_X + 10.0, 24.0, 100);
    assert_eq!(h.selection(), 0..9);
}

/// A password hint goes on a secret's field, and this is one.
#[test]
fn it_takes_a_password_hint() {
    let mut h = harness(400.0, EditBuffer::new_secret(), |b| {
        text_field(b).autofill(framebind_core::AutofillHint::Password)
    });
    let mut fields = Vec::new();
    h.app.autofill_fields(&mut fields);
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].config.kind, InputKind::Secret { revealed: false });
}

/// A buffer that turns secret once the field is built is masked from then on, with no eye.
#[test]
fn a_buffer_that_turns_secret_later_is_masked() {
    let mut h = harness(400.0, EditBuffer::new(TEXT), text_field);
    assert!(!drawn_masked(&mut h));
    let buffer = h.buffer;
    h.app.update(|| buffer.update(EditBuffer::make_secret));
    h.frames(1);
    assert!(drawn_masked(&mut h));
    let u = tree(&mut h.app);
    assert_eq!(only(&u, Role::PasswordInput).1.value(), Some("•••"));
    assert!(all(&u, Role::Button).is_empty());
}

/// A search field is not for secrets; given one, it masks it, with the eye in the clear button's
/// place.
#[test]
fn a_search_field_masks_it_too() {
    let mut h = harness(400.0, EditBuffer::new_secret(), crate::search_field);
    h.tap(100.0, 24.0, 100);
    h.commit(TEXT);
    h.frames(1);
    assert!(drawn_masked(&mut h));
    let u = tree(&mut h.app);
    let buttons = all(&u, Role::Button);
    assert_eq!(buttons.len(), 1);
    assert_eq!(buttons[0].1.label(), Some("Show password"));
}

fn diagnose<V: View + 'static>(
    name: &str,
    buffer: fn() -> EditBuffer,
    make: fn(Signal<EditBuffer>) -> V,
    out: &mut Vec<String>,
) {
    for x in [10.0, 40.0] {
        for (first, between) in [(1_000, 0), (1_000, 6), (100, 0)] {
            let mut h = harness(400.0, buffer(), make);
            h.tap(100.0, 24.0, 100);
            h.commit("two words");
            h.frames(2);
            h.tap(PAD_X + x, 24.0, first);
            let one = h.selection();
            h.frames(between);
            h.tap(PAD_X + x, 24.0, 100);
            let two = h.selection();
            h.frames(3);
            out.push(format!(
                "{name} x{x} f{first} n{between}: {one:?} {two:?} {:?}",
                h.selection()
            ));
        }
    }
}

#[test]
fn diagnosis_of_the_double_tap() {
    let mut out = Vec::new();
    diagnose("secret", EditBuffer::new_secret, text_field, &mut out);
    diagnose("plain", || EditBuffer::new(""), text_field, &mut out);
    diagnose(
        "secret_field",
        EditBuffer::new_secret,
        crate::secret_field,
        &mut out,
    );
    panic!("{}", out.join(" | "));
}
