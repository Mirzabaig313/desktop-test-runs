//! Text a program types for the user, as a password manager does on Wayland: a keyboard of its own
//! that brings a keymap holding just the characters it needs, changes it in the middle, and types
//! faster than frames come. The text reaches a password field whole and in order, and is wiped.

use framebind_test::free_spy::watch;

use super::*;
use crate::wayland::keyboard::PressedKey;

/// A keymap with one character on each key, from the evdev code 1 on, and no modifier.
struct TypedKeymap(&'static str);

impl KeyLayout for TypedKeymap {
    fn set_modifiers(&mut self, _masks: ModifierMasks) {}

    fn modifiers(&self) -> Modifiers {
        Modifiers::default()
    }

    fn key(&self, code: u32) -> Option<PressedKey> {
        let place = usize::try_from(code).ok()?.checked_sub(1)?;
        let character = self.0.chars().nth(place)?;
        Some(PressedKey {
            symbol: u32::from(character),
            character: Some(character),
            base: Some(character),
            repeats: true,
            latin: true,
            shift_used: false,
        })
    }
}

/// The password in the pieces its keymaps hold: the same keys mean other characters in each.
const PIECES: [&str; 3] = ["sentpas", "\u{e4}wordLX", "-\u{1f600}7"];
const PASSWORD: &str = "sentpas\u{e4}wordLX-\u{1f600}7";

/// Types the pieces, each after its keymap, with no frame between. Each key goes down before the
/// last one is up, so a keymap comes while a key is held.
fn send(window: &mut Window) {
    let mut held = None;
    for piece in PIECES {
        let layout = Box::new(TypedKeymap(piece));
        window.fixture.driver.key_layout(layout, T);
        for (code, _) in (1..).zip(piece.chars()) {
            window.down(code);
            if let Some(last) = held.replace(code) {
                window.up(last);
            }
        }
    }
    if let Some(last) = held {
        window.up(last);
    }
}

#[test]
fn sent_text_arrives_in_order() {
    let mut window = window();
    window.make_secret(false);
    send(&mut window);
    assert_eq!(window.first(), text(PASSWORD));
    // The user's own keymap comes back.
    let layout = Box::new(FakeLayout::default());
    window.fixture.driver.key_layout(layout, T);
    window.tap(CODE_X);
    assert_eq!(window.first(), text(&format!("{PASSWORD}x")));
}

#[test]
fn a_new_keymap_repeats_no_held_key() {
    let mut window = window();
    window
        .fixture
        .driver
        .key_layout(Box::new(TypedKeymap("ab")), T);
    window.down(1);
    window
        .fixture
        .driver
        .key_layout(Box::new(TypedKeymap("cd")), T);
    window.fire();
    assert_eq!(window.first(), text("a"), "the held key means `c` now");
}

#[test]
fn sent_text_is_wiped() {
    let mut window = window();
    let buffer = window.form.first.buffer;
    window.app(|| buffer.set(EditBuffer::new_secret()));
    window.make_secret(false);
    let ((), frees) = watch(PASSWORD, || {
        send(&mut window);
        drop(window);
    });
    assert_eq!(frees, 0, "no block was freed holding the password");
}
