//! What Android's autofill is told and when, the fields it gets, and the fills that come back.

use super::*;
use crate::host::autofill::*;
use framebind_core::{AutofillHint, InputKind};
use framebind_host::utf16::MAX_TEXT_UNITS;

/// A sign-in form, a note with no hint below it, and what the tests drive them with.
struct SignIn {
    host: Host,
    probe: Probe,
    log: Arc<Mutex<Vec<String>>>,
    parts: Parts,
    /// The next frame's number.
    frame: i64,
}

#[derive(Clone, Copy)]
struct Parts {
    user: ElementId,
    password: ElementId,
    note: ElementId,
    user_text: Signal<EditBuffer>,
    password_text: Signal<EditBuffer>,
    focus: Signal<Option<ElementId>>,
    /// The form is on the screen.
    shown: Signal<bool>,
    /// The room above the form, in dp.
    above: Signal<f32>,
}

fn sign_in() -> SignIn {
    let made: Rc<Cell<Option<Parts>>> = Rc::default();
    let given = Rc::clone(&made);
    let config = AppConfig::new(move || {
        let (user_text, password_text) = (
            signal(EditBuffer::new("")),
            signal(EditBuffer::new_secret()),
        );
        let note_text = signal(EditBuffer::new(""));
        let (shown, above) = (signal(true), signal(0.0_f32));
        move |cx: &mut BuildCx| -> ElementId {
            let user = text_field(user_text)
                .kind(InputKind::Email)
                .autofill(AutofillHint::Username)
                .build(cx);
            let password = secret_field(password_text)
                .autofill(AutofillHint::Password)
                .build(cx);
            let note = text_field(note_text).build(cx);
            let form = cx.element();
            cx.set_children(form, &[user, password]);
            cx.bind_layout(form, move || framebind_core::LayoutStyle {
                margin: framebind_core::Edges {
                    top: above.get(),
                    ..framebind_core::Edges::ZERO
                },
                ..framebind_core::LayoutStyle::default()
            });
            cx.bind_semantics(form, move || framebind_core::Semantics {
                hidden: !shown.get(),
                ..framebind_core::Semantics::default()
            });
            let root = cx.element();
            cx.set_children(root, &[form, note]);
            given.set(Some(Parts {
                user,
                password,
                note,
                user_text,
                password_text,
                focus: cx.env().focus,
                shown,
                above,
            }));
            root
        }
    });
    let (mut host, probe, log) = attached_with(config);
    host.active(true);
    let mut form = SignIn {
        host,
        probe,
        log,
        parts: made.get().expect("built"),
        frame: 0,
    };
    form.draw();
    assert_eq!(form.told(), []);
    form
}

impl SignIn {
    /// Draws what waits to be drawn.
    fn draw(&mut self) {
        self.host.core.app.repaint_all();
        draw(&mut self.host, &self.probe, self.frame);
        self.frame += 1;
    }

    fn set<T: 'static>(&mut self, signal: Signal<T>, value: T) {
        self.host.core.app.update(|| signal.set(value));
    }

    fn focus(&mut self, field: ElementId) {
        let focus = self.parts.focus;
        self.set(focus, Some(field));
    }

    /// What Kotlin tells Android's autofill next: the kinds and the ids.
    fn told(&mut self) -> Vec<(i32, i64)> {
        drain(&mut self.host)
            .iter()
            .filter(|r| r.kind >= ime::REQUEST_AUTOFILL_ENTER)
            .map(|r| (r.kind, r.numbers()[ime::SLOT_AUTOFILL_ID]))
            .collect()
    }

    /// The fields as `nativeAutofillFields` gives them.
    fn fields(&mut self) -> Vec<[i32; FIELD_INTS]> {
        let mut out = [0; MAX_FIELD_INTS];
        let n = self.host.autofill_fields(&mut out);
        let (fields, _) = out.as_chunks::<FIELD_INTS>();
        fields[..n].to_vec()
    }

    /// The ids of the user name and the password.
    fn ids(&mut self) -> (i32, i32) {
        let fields = self.fields();
        assert_eq!(fields.len(), 2);
        (fields[0][FIELD_ID], fields[1][FIELD_ID])
    }

    fn texts(&mut self) -> (String, String) {
        let (user, password) = (self.parts.user_text, self.parts.password_text);
        (
            text_of(&mut self.host, user),
            text_of(&mut self.host, password),
        )
    }
}

const ENTER: i32 = ime::REQUEST_AUTOFILL_ENTER;
const EXIT: i32 = ime::REQUEST_AUTOFILL_EXIT;
const CANCEL: i32 = ime::REQUEST_AUTOFILL_CANCEL;

/// Typing in a field with no hint tells Android's autofill nothing, and no field is given.
#[test]
fn an_unhinted_field_tells_nothing() {
    let (mut host, probe, _) = focused_field(true);
    let kinds: Vec<_> = drain(&mut host).iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [ime::REQUEST_START_INPUT]);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("hunter2")), 1, 0));
    draw(&mut host, &probe, 0);
    let kinds: Vec<_> = drain(&mut host).iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [ime::REQUEST_SELECTION_CHANGED]);
    let mut out = [7; MAX_FIELD_INTS];
    assert_eq!(host.autofill_fields(&mut out), 0);
    assert!(out.iter().all(|&n| n == 7), "nothing is written");
}

/// The form is on the screen, and Android hears nothing until one of its fields has the focus: the
/// host does not even look for hinted fields.
#[test]
fn a_note_beside_a_form_tells_nothing() {
    let mut f = sign_in();
    let note = f.parts.note;
    f.focus(note);
    assert_eq!(f.told(), []);
    assert!(!f.host.autofill.looked());
}

#[test]
fn a_hinted_field_is_entered_after_its_keyboard() {
    let mut f = sign_in();
    let (user, _) = f.ids();
    let field = f.parts.user;
    f.focus(field);
    let requests = drain(&mut f.host);
    let kinds: Vec<_> = requests.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [ime::REQUEST_START_INPUT, ENTER]);
    assert_eq!(
        requests[1].numbers()[ime::SLOT_AUTOFILL_ID],
        i64::from(user)
    );
    f.draw();
    assert_eq!(f.told(), [], "once");
}

#[test]
fn the_fields_are_given_without_their_texts() {
    let mut f = sign_in();
    let (user, password) = f.ids();
    let field = f.parts.password;
    f.focus(field);
    let empty = f.fields();
    assert_eq!(
        empty[0][..3],
        [
            user,
            hint_number(AutofillHint::Username),
            ime::TYPE_CLASS_TEXT | ime::TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
        ]
    );
    assert_eq!(
        empty[1][..3],
        [
            password,
            hint_number(AutofillHint::Password),
            ime::TYPE_CLASS_TEXT
                | ime::TYPE_TEXT_VARIATION_PASSWORD
                | ime::TYPE_TEXT_FLAG_NO_SUGGESTIONS,
        ]
    );
    assert_eq!((empty[0][FIELD_FOCUSED], empty[1][FIELD_FOCUSED]), (0, 1));
    let [left, top, width, height] =
        [FIELD_LEFT, FIELD_TOP, FIELD_WIDTH, FIELD_HEIGHT].map(|slot| empty[1][slot]);
    assert_eq!((left, width), (0, SIZE.w as i32), "a secret's whole row");
    assert!(top >= empty[0][FIELD_TOP] + empty[0][FIELD_HEIGHT] && height > 0);
    // Long texts change none of the numbers.
    assert!(f.host.autofill(user, &utf16("somebody@example.org")));
    assert!(
        f.host
            .autofill(password, &utf16("a much longer secret text"))
    );
    f.draw();
    assert_eq!(f.fields(), empty);
}

#[test]
fn a_short_array_gets_the_fields_that_fit() {
    let mut f = sign_in();
    let mut out = [0; FIELD_INTS + 3];
    assert_eq!(f.host.autofill_fields(&mut out), 1);
    assert_eq!(out[FIELD_INTS..], [0; 3]);
    assert_eq!(f.host.autofill_fields(&mut []), 0);
}

/// Android learns "empty or not", and never the text.
#[test]
fn an_edit_leaves_and_emptying_enters_again() {
    let mut f = sign_in();
    let user = i64::from(f.ids().0);
    let field = f.parts.user;
    f.focus(field);
    assert_eq!(f.told(), [(ENTER, user)]);
    assert!(f.host.ime_edit(ime::OP_COMMIT, Some(&utf16("a")), 1, 0));
    assert_eq!(f.told(), [(EXIT, user)]);
    assert!(f.host.ime_edit(ime::OP_COMMIT, Some(&utf16("b")), 1, 0));
    assert_eq!(f.told(), []);
    assert!(f.host.ime_edit(ime::OP_DELETE_SURROUNDING, None, 2, 0));
    assert_eq!(f.told(), [(ENTER, user)]);
}

#[test]
fn the_last_field_is_left_first() {
    let mut f = sign_in();
    let (user, password) = f.ids();
    let parts = f.parts;
    f.focus(parts.user);
    f.told();
    f.focus(parts.password);
    assert_eq!(
        f.told(),
        [(EXIT, i64::from(user)), (ENTER, i64::from(password))]
    );
    // A field with no hint on the same screen: the form is still there.
    f.focus(parts.note);
    assert_eq!(f.told(), [(EXIT, i64::from(password))]);
    f.draw();
    assert_eq!(f.told(), []);
}

/// The one end of a session: cancelled once, and nothing after. No request commits.
#[test]
fn the_form_gone_cancels_once() {
    let mut f = sign_in();
    let user = i64::from(f.ids().0);
    let parts = f.parts;
    f.focus(parts.user);
    f.told();
    f.set(parts.focus, None);
    f.set(parts.shown, false);
    f.draw();
    assert_eq!(f.told(), [(EXIT, user), (CANCEL, 0)]);
    f.draw();
    assert_eq!(f.told(), []);
    assert_eq!(f.fields(), Vec::<[i32; FIELD_INTS]>::new());
    // The same form shown again is a new session, on the same field.
    f.set(parts.shown, true);
    f.draw();
    f.focus(parts.user);
    assert_eq!(f.told(), [(ENTER, user)]);
}

/// The password manager's unlock screen stops the activity: the session goes on, no fill is taken
/// or kept there, and the fields fill after the return.
#[test]
fn the_background_keeps_the_session_and_refuses_fills() {
    let mut f = sign_in();
    let (user, password) = f.ids();
    let field = f.parts.user;
    f.focus(field);
    f.told();
    f.host.foreground(false);
    assert_eq!(f.told(), []);
    assert_eq!(f.fields().len(), 0);
    assert!(!f.host.autofill(password, &utf16("hunter2")));
    f.host.foreground(true);
    f.draw();
    assert_eq!(f.told(), []);
    assert_eq!(f.texts(), (String::new(), String::new()));
    assert!(f.host.autofill(user, &utf16("ann")));
    assert!(f.host.autofill(password, &utf16("hunter2")));
    assert_eq!(f.texts(), ("ann".to_owned(), "hunter2".to_owned()));
}

#[test]
fn a_fill_hides_suggestions_and_keeps_focus() {
    let mut f = sign_in();
    let (user, password) = f.ids();
    let field = f.parts.user;
    f.focus(field);
    f.told();
    assert!(f.host.autofill(password, &utf16("hunter2")));
    assert_eq!(f.told(), [], "another field's text");
    assert!(f.host.autofill(user, &utf16("ann")));
    assert_eq!(f.told(), [(EXIT, i64::from(user))]);
    assert_eq!(f.host.core.app.focused_element(), Some(field));
}

/// Android ignores a field entered or left while the activity is paused, so neither is told then,
/// and the state at the return is told whole.
#[test]
fn entering_and_leaving_wait_for_the_resume() {
    let mut f = sign_in();
    let (user, password) = f.ids();
    let parts = f.parts;
    f.focus(parts.user);
    f.told();
    f.host.active(false);
    // The keyboard closes under the unlock screen, so the form moves; then the focus moves too.
    f.set(parts.above, 40.0);
    f.draw();
    f.host.autofill.moving = false;
    assert_eq!(f.told(), []);
    f.host.active(true);
    let user_id = i64::from(user);
    assert_eq!(
        f.told(),
        [(EXIT, user_id), (ENTER, user_id)],
        "the box that moved"
    );
    f.host.active(false);
    f.focus(parts.password);
    assert_eq!(f.told(), []);
    f.host.active(true);
    assert_eq!(
        f.told(),
        [(EXIT, i64::from(user)), (ENTER, i64::from(password))]
    );
}

/// A field focused before the first resume is entered then.
#[test]
fn a_field_focused_at_start_is_entered() {
    let mut f = sign_in();
    let user = i64::from(f.ids().0);
    let field = f.parts.user;
    f.host.active(false);
    f.focus(field);
    assert_eq!(f.told(), []);
    f.host.active(true);
    assert_eq!(f.told(), [(ENTER, user)]);
}

/// The end of the session waits for nothing but the start: paused, it is told at once, and a form
/// that goes in the background is cancelled at the return.
#[test]
fn the_cancel_is_not_lost_while_paused() {
    for stopped in [false, true] {
        let mut f = sign_in();
        let parts = f.parts;
        f.focus(parts.user);
        f.told();
        f.host.active(false);
        if stopped {
            f.host.foreground(false);
        }
        f.set(parts.focus, None);
        f.set(parts.shown, false);
        if stopped {
            assert_eq!(f.told(), []);
            f.host.foreground(true);
        }
        f.draw();
        assert_eq!(f.told(), [(CANCEL, 0)], "stopped: {stopped}");
        f.host.active(true);
        assert_eq!(f.told(), []);
    }
}

/// The user's look at the password is not told: its input type is the masked one either way.
#[test]
fn a_shown_password_is_given_as_masked() {
    let mut f = sign_in();
    let kind = InputKind::Secret { revealed: true };
    let mut fields = Vec::new();
    f.host.core.app.autofill_fields(&mut fields);
    let masked = field_numbers(&fields[1]);
    fields[1].config = fields[1].config.with_kind(kind);
    assert_eq!(field_numbers(&fields[1]), masked);
}

/// Android hangs its menu from the box it was given, so a box that moved is given again, once, when
/// things have come to rest. Android ignores a field entered twice, so it is left first.
#[test]
fn a_moved_box_is_given_again_at_rest() {
    let mut f = sign_in();
    let user = i64::from(f.ids().0);
    let parts = f.parts;
    f.focus(parts.user);
    f.draw();
    f.told();
    f.set(parts.above, 40.0);
    f.draw();
    f.host.autofill.moving = true;
    assert_eq!(f.told(), [], "still moving");
    f.host.autofill.moving = false;
    assert_eq!(f.told(), [(EXIT, user), (ENTER, user)]);
    assert_eq!(f.told(), []);
}

/// The menu Android opens has the key focus and keeps Enter, Space and Tab for its rows, so the
/// first key typed closes it, whoever typed it: left open, the Enter that submits would pick a
/// suggestion.
#[test]
fn the_first_typed_key_leaves_the_field() {
    let mut f = sign_in();
    let user = i64::from(f.ids().0);
    let field = f.parts.user;
    f.focus(field);
    f.told();
    let a = |f: &mut SignIn| {
        f.host
            .key(ime::KEYCODE_A, 0, 'a' as i32, false, false)
            .handled
    };
    assert!(a(&mut f));
    assert_eq!(f.told(), [(EXIT, user)]);
    assert!(a(&mut f));
    assert_eq!(f.told(), []);
}

/// Hostile values from the service: each is refused whole, changes nothing and logs nothing.
#[test]
fn bad_fills_change_nothing() {
    let mut f = sign_in();
    let (user, password) = f.ids();
    assert!(f.host.autofill(user, &utf16("ann")));
    let lines = f.log.lock().expect("log").len();
    let text = utf16("x");
    for id in [0, -1, i32::MIN, i32::MAX, password + 1_000_000] {
        assert!(!f.host.autofill(id, &text), "id {id}");
    }
    let long = vec![0x61; MAX_TEXT_UNITS + 1];
    for bad in [&[0x61, 0xD800][..], &[0xDC00, 0x61], &long, &[]] {
        assert!(!f.host.autofill(user, bad), "{} units", bad.len());
    }
    assert_eq!(f.texts(), ("ann".to_owned(), String::new()));
    assert_eq!(f.log.lock().expect("log").len(), lines, "nothing is logged");
}

/// Each look while a form is open costs no heap operation, so a frame's does not either.
#[test]
fn a_look_at_the_form_allocates_nothing() {
    let _serial = crate::test_support::heap::exclusive();
    crate::test_support::heap::mark(crate::test_support::heap::Role::Ui);
    let mut f = sign_in();
    let field = f.parts.user;
    f.focus(field);
    f.told();
    f.draw();
    f.told();
    let (ops, _) = crate::test_support::heap::measure(|| {
        for _ in 0..10 {
            assert!(f.host.take_request().is_none());
        }
    });
    assert_eq!(ops, 0);
}
