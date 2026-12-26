//! A field of a secret kind turns a plain buffer secret ([`EditBuffer::make_secret`]): when it
//! takes the keyboard, when the app puts a plain value in later, and before each edit the
//! keyboard, a key or a paste makes, so the bytes are wiped as they change and when they drop.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_text::EditBuffer;

use super::{CTRL, Fields, NONE, fields};
use crate::{
    ImeEdit, InputKind, Key, KeyEvent, MenuAction, PlatformRequest, Signal, clipboard_cut, effect,
};

const HIDDEN: InputKind = InputKind::Secret { revealed: false };
const REVEALED: InputKind = InputKind::Secret { revealed: true };

/// Whether field a's buffer is secret; `b` asks about field b's.
fn is_secret(f: &mut Fields, b: bool) -> bool {
    let buffer = if b { f.b.buffer } else { f.a.buffer };
    f.app.update(|| buffer.with(EditBuffer::is_secret))
}

/// What an effect on field a's buffer saw of `is_secret`. Effects
/// run in a flush before the keyboard is told what changed, so a buffer made secret only then
/// (by `App::report`) is seen plain by the effect that the edit woke.
struct Seen(Rc<RefCell<Vec<bool>>>);

impl Seen {
    fn watch(f: &mut Fields) -> Seen {
        let buffer = f.a.buffer;
        let seen: Rc<RefCell<Vec<bool>>> = Rc::default();
        let log = Rc::clone(&seen);
        f.app.update(move || {
            effect(move || {
                let secret = buffer.with(EditBuffer::is_secret);
                log.borrow_mut().push(secret);
            });
        });
        seen.borrow_mut().clear();
        Seen(seen)
    }

    /// Whether the effect ran, and every time it ran the buffer was secret.
    fn all_secret(&self) -> bool {
        let seen = self.0.borrow();
        !seen.is_empty() && seen.iter().all(|&secret| secret)
    }
}

/// A focused secret field whose buffer the app has replaced with a plain "abc", with no flush
/// after the write (a flush would make it secret before any edit could see it plain).
fn focused_with_a_fresh_plain_value() -> (Fields, Seen) {
    let mut f = fields(EditBuffer::new("hunter2"), HIDDEN);
    f.focus_a();
    let seen = Seen::watch(&mut f);
    let buffer = f.a.buffer;
    f.app
        .write_without_flush(|| buffer.set(EditBuffer::new("abc")));
    (f, seen)
}

#[test]
fn a_secret_field_makes_its_buffer_secret() {
    for kind in [HIDDEN, REVEALED] {
        let mut f = fields(EditBuffer::new("hunter2"), kind);
        assert!(!is_secret(&mut f, false), "plain before the focus");
        f.focus_a();
        assert!(is_secret(&mut f, false), "{kind:?}");
        assert_eq!(f.text(f.a), "hunter2", "the text is as it was");
        assert!(!is_secret(&mut f, true), "another field's buffer is left");
    }
}

#[test]
fn a_new_plain_value_turns_secret_at_the_flush() {
    let mut f = fields(EditBuffer::new("hunter2"), HIDDEN);
    f.focus_a();
    let buffer = f.a.buffer;
    f.app.update(|| buffer.set(EditBuffer::new("abc")));
    assert!(is_secret(&mut f, false));
    assert_eq!(f.text(f.a), "abc");
}

#[test]
fn a_keyboard_edit_before_a_flush_turns_it_secret() {
    let (mut f, seen) = focused_with_a_fresh_plain_value();
    assert!(f.app.ime_edit(ImeEdit::Commit {
        text: "x".to_owned(),
        cursor: 1,
    }));
    assert!(seen.all_secret(), "the edit found a secret buffer");
    assert!(is_secret(&mut f, false));
    assert_eq!(f.text(f.a), "abcx");
}

#[test]
fn a_key_before_a_flush_turns_it_secret() {
    let (mut f, seen) = focused_with_a_fresh_plain_value();
    assert!(f.app.key_event(KeyEvent::new(Key::Char('x'), NONE)));
    assert!(seen.all_secret(), "the edit found a secret buffer");
    assert!(is_secret(&mut f, false));
    assert_eq!(f.text(f.a), "abcx");
}

#[test]
fn a_paste_before_a_flush_turns_it_secret() {
    let (mut f, seen) = focused_with_a_fresh_plain_value();
    assert!(f.app.paste("x"));
    assert!(seen.all_secret(), "the edit found a secret buffer");
    assert!(is_secret(&mut f, false));
    assert_eq!(f.text(f.a), "abcx");
}

#[test]
fn a_text_field_over_a_plain_buffer_stays_plain() {
    for kind in [InputKind::Text, InputKind::Email, InputKind::Multiline] {
        let mut f = fields(EditBuffer::new("abc"), kind);
        f.focus_a();
        assert!(f.app.ime_edit(ImeEdit::Commit {
            text: "x".to_owned(),
            cursor: 1,
        }));
        assert!(f.app.paste("y"));
        assert!(!is_secret(&mut f, false), "{kind:?}");
        assert_eq!(f.text(f.a), "abcxy");
    }
}

/// A plain "hunter2", all selected, written with no flush after it (so the field has not
/// secured it yet), and a cut of it queued by the app. Returns the buffer.
fn queue_a_cut_of_a_plain_value(f: &mut Fields) -> Signal<EditBuffer> {
    let buffer = f.a.buffer;
    let mut plain = EditBuffer::new("hunter2");
    plain.select(0, 7);
    f.app.write_without_flush(|| {
        buffer.set(plain);
        clipboard_cut(buffer);
    });
    buffer
}

/// The `Copy` requests among `requests`.
fn copies(requests: &[PlatformRequest]) -> Vec<&PlatformRequest> {
    requests
        .iter()
        .filter(|r| matches!(r, PlatformRequest::Copy { .. }))
        .collect()
}

#[test]
fn a_secret_field_never_copies_a_cut() {
    for kind in [HIDDEN, REVEALED] {
        let mut f = fields(EditBuffer::new("hunter2"), kind);
        f.focus_a();
        queue_a_cut_of_a_plain_value(&mut f);
        f.app.update(|| ());
        let requests = f.app.take_requests();
        assert!(copies(&requests).is_empty(), "{kind:?}: {requests:?}");
        assert!(!f.app.confirm_copy(1), "{kind:?}: nothing waits");
        assert_eq!(f.text(f.a), "hunter2", "{kind:?}: the text stays");
    }
}

#[test]
fn an_unfocused_secret_field_never_copies_a_cut() {
    let mut f = fields(EditBuffer::new("hunter2"), HIDDEN);
    queue_a_cut_of_a_plain_value(&mut f);
    f.app.update(|| ());
    let requests = f.app.take_requests();
    assert!(copies(&requests).is_empty(), "{requests:?}");
    assert_eq!(f.text(f.a), "hunter2");
}

#[test]
fn a_plain_field_still_copies_its_cut() {
    let mut f = fields(EditBuffer::new("hunter2"), InputKind::Text);
    f.focus_a();
    queue_a_cut_of_a_plain_value(&mut f);
    f.app.update(|| ());
    let requests = f.app.take_requests();
    assert!(
        matches!(
            copies(&requests)[..],
            [PlatformRequest::Copy {
                sensitive: false,
                ..
            }]
        ),
        "{requests:?}"
    );
}

/// A focused revealed secret field (the one a copy may leave) whose plain value, all selected,
/// the app wrote with no flush after it.
fn focused_with_a_plain_selection() -> Fields {
    let mut f = fields(EditBuffer::new("hunter2"), REVEALED);
    f.focus_a();
    let buffer = f.a.buffer;
    let mut plain = EditBuffer::new("hunter2");
    plain.select(0, 7);
    f.app.write_without_flush(|| buffer.set(plain));
    f
}

#[test]
fn ctrl_c_in_a_secret_field_is_sensitive() {
    let mut f = focused_with_a_plain_selection();
    assert!(f.app.key_event(KeyEvent::new(Key::Char('c'), CTRL)));
    let requests = f.app.take_requests();
    assert!(
        matches!(
            copies(&requests)[..],
            [PlatformRequest::Copy {
                sensitive: true,
                ..
            }]
        ),
        "{requests:?}"
    );
}

#[test]
fn a_copy_from_the_keyboard_menu_is_sensitive() {
    let mut f = focused_with_a_plain_selection();
    assert!(f.app.ime_edit(ImeEdit::Menu(MenuAction::Copy)));
    let requests = f.app.take_requests();
    assert!(
        matches!(
            copies(&requests)[..],
            [PlatformRequest::Copy {
                sensitive: true,
                ..
            }]
        ),
        "{requests:?}"
    );
}
