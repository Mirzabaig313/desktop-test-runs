//! `TextField::focus_handle`: a handle bound through the setter moves the focus to the field's
//! box as a tap does (one `StartInput`, the same keyboard), never to a secret field's eye; a
//! shown secret masks again when a handle moves the focus away; a disabled field refuses it.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::{NodeId, Role, TreeUpdate};
use framebind_core::{
    App, BuildCx, EditBuffer, ElementId, EnterAction, Env, FocusHandle, ImeEdit, InputConfig,
    InputKind, PlatformRequest, PointerEvent, PointerPhase, View, signal,
};

use super::eye_middle;
use crate::tests::accessibility::{all, labelled, only, tree};
use crate::tests::painter;
use crate::{column, secret_field, text_field};

const SCALE: f32 = 2.0;
const MS: i64 = 1_000_000;
const EMAIL: &str = "ana@example.com";
const SECRET: &str = "hunter2";
const MASKED: &str = "•••••••";

/// A slot the root's build fills with an element, read by the test.
type Slot = Rc<Cell<Option<ElementId>>>;

/// Handles made inside the root's build, handed out to the test.
type Made = Rc<Cell<Option<(Env, FocusHandle, FocusHandle)>>>;

/// A column of an email field and a password field, each with a focus handle bound through
/// [`crate::TextField::focus_handle`]; the email's Next focuses the password field through its
/// handle. The password field is enabled while `password_enabled`.
struct Form {
    app: App,
    env: Env,
    email: FocusHandle,
    password: FocusHandle,
    email_box: ElementId,
    password_box: ElementId,
    builds: Rc<Cell<u32>>,
    /// The time of the last event or frame, in ms.
    now: i64,
}

/// `view`, built, with its element kept in `slot`.
fn recorded(view: impl View + 'static, slot: Slot) -> impl View {
    move |cx: &mut BuildCx| {
        let id = view.build(cx);
        slot.set(Some(id));
        id
    }
}

impl Form {
    fn new(password_enabled: bool) -> Self {
        let builds = Rc::new(Cell::new(0));
        let made: Made = Rc::default();
        let (email_slot, password_slot): (Slot, Slot) = (Rc::default(), Rc::default());
        let (b, m, es, ps) = (
            builds.clone(),
            made.clone(),
            email_slot.clone(),
            password_slot.clone(),
        );
        let mut app = App::new(painter(), move || {
            move |cx: &mut BuildCx| {
                b.set(b.get() + 1);
                let (email, password) = (FocusHandle::new(), FocusHandle::new());
                m.set(Some((cx.env(), email, password)));
                let mut secret = EditBuffer::new_secret();
                secret.insert(SECRET);
                let email_field = text_field(signal(EditBuffer::new(EMAIL)))
                    .placeholder("Email")
                    .kind(InputKind::Email)
                    .focus_handle(&email)
                    .on_enter(EnterAction::Next, move || password.focus());
                let password_field = secret_field(signal(secret))
                    .placeholder("Password")
                    .focus_handle(&password)
                    .enabled(signal(password_enabled));
                column((
                    recorded(email_field, es.clone()),
                    recorded(password_field, ps.clone()),
                ))
                .build(cx)
            }
        });
        app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
        app.frame(0).expect("first frame");
        let (env, email, password) = made.get().expect("built");
        Form {
            app,
            env,
            email,
            password,
            email_box: email_slot.get().expect("built"),
            password_box: password_slot.get().expect("built"),
            builds,
            now: 0,
        }
    }

    /// `n` frames, 16 ms apart.
    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.now += 16;
            self.app.frame(self.now * MS);
        }
    }

    fn pointer(&mut self, phase: PointerPhase, (x, y): (f32, f32)) {
        let e = PointerEvent::touch(phase, 0, x * SCALE, y * SCALE, self.now * MS);
        self.app.pointer(e);
    }

    /// A 40 ms tap at `at` (dp), 400 ms after the last event, then a frame.
    fn tap(&mut self, at: (f32, f32)) {
        self.now += 400;
        self.pointer(PointerPhase::Down, at);
        self.now += 40;
        self.pointer(PointerPhase::Up, at);
        self.frames(1);
    }

    /// A tap in the middle of the text area of the field whose box is `field`.
    fn tap_field(&mut self, field: ElementId) {
        let f = self.app.layout_of(field).expect("alive");
        self.tap((f.x + 16.0 + 20.0, f.y + f.h / 2.0));
    }

    /// Calls `focus()` on `handle` in an update (which ends in a flush), then draws a frame.
    fn focus(&mut self, handle: FocusHandle) {
        self.app.update(move || handle.focus());
        self.frames(1);
    }

    fn focused(&mut self) -> Option<ElementId> {
        let focus = self.env.focus;
        self.app.update(move || focus.get_untracked())
    }

    fn write_focus(&mut self, to: Option<ElementId>) {
        let focus = self.env.focus;
        self.app.update(move || focus.set(to));
        self.frames(1);
    }
}

/// The keyboard configs of the `StartInput` requests in `requests`.
fn starts(requests: &[PlatformRequest]) -> Vec<InputConfig> {
    requests
        .iter()
        .filter_map(|r| match r {
            PlatformRequest::StartInput { config, .. } => Some(*config),
            _ => None,
        })
        .collect()
}

/// The password field's node and the value it shows: a password input while masked, a text
/// input while shown.
fn password_node(u: &TreeUpdate) -> (NodeId, Option<String>) {
    let (id, node) = if all(u, Role::PasswordInput).is_empty() {
        labelled(u, Role::TextInput, "Password")
    } else {
        only(u, Role::PasswordInput)
    };
    (id, node.value().map(str::to_owned))
}

#[test]
fn next_moves_to_the_field_of_the_handle() {
    let mut f = Form::new(true);
    f.tap_field(f.email_box);
    assert_eq!(f.focused(), Some(f.email_box));
    f.app.take_requests();

    assert!(f.app.ime_edit(ImeEdit::Action(EnterAction::Next)));
    let requests = f.app.take_requests();
    assert_eq!(f.focused(), Some(f.password_box), "the password takes it");
    let configs = starts(&requests);
    assert_eq!(configs.len(), 1, "input restarts once: {requests:?}");
    assert!(
        matches!(configs[0].kind, InputKind::Secret { .. }),
        "for the password field: {requests:?}"
    );
    assert!(!requests.contains(&PlatformRequest::ShowKeyboard));
    f.frames(1);
    let u = tree(&mut f.app);
    let (node, value) = password_node(&u);
    assert_eq!(u.focus, node);
    assert_eq!(value.as_deref(), Some(MASKED), "the secret stays masked");
    assert!(f.app.update(move || f.password.is_focused()));
    assert_eq!(f.builds.get(), 1, "no rebuild");
}

#[test]
fn a_handle_on_a_secret_field_focuses_the_box_not_the_eye() {
    let mut f = Form::new(true);
    f.app.take_requests();
    f.focus(f.password);
    assert_eq!(
        f.focused(),
        Some(f.password_box),
        "the box, which `build` returns"
    );
    let u = tree(&mut f.app);
    let eye = labelled(&u, Role::Button, "Show password").0;
    assert_eq!(u.focus, password_node(&u).0, "the text input has the focus");
    assert_ne!(u.focus, eye, "not the eye");
    assert_eq!(starts(&f.app.take_requests()).len(), 1);
}

#[test]
fn a_handle_starts_the_keyboard_as_a_tap_does() {
    let mut f = Form::new(true);
    f.app.take_requests();
    f.tap_field(f.password_box);
    assert_eq!(f.focused(), Some(f.password_box));
    let by_tap = starts(&f.app.take_requests());
    assert_eq!(by_tap.len(), 1, "a tap starts the keyboard once");
    f.write_focus(None);
    f.app.take_requests();

    f.focus(f.password);
    assert_eq!(f.focused(), Some(f.password_box));
    let requests = f.app.take_requests();
    assert_eq!(starts(&requests), by_tap, "one StartInput, as for the tap");
    assert!(
        !requests.contains(&PlatformRequest::ShowKeyboard),
        "nothing else is opened: {requests:?}"
    );
    assert_eq!(f.builds.get(), 1, "no rebuild");
}

#[test]
fn handle_moving_focus_away_masks_a_shown_secret() {
    let mut f = Form::new(true);
    f.tap_field(f.password_box);
    let at = eye_middle(&mut f.app);
    f.tap(at);
    let u = tree(&mut f.app);
    assert_eq!(password_node(&u).1.as_deref(), Some(SECRET), "revealed");

    f.focus(f.email);
    assert_eq!(f.focused(), Some(f.email_box), "the email takes the focus");
    let u = tree(&mut f.app);
    assert_eq!(
        password_node(&u).1.as_deref(),
        Some(MASKED),
        "masked again, as when a tap moves the focus away"
    );
}

#[test]
fn a_disabled_field_refuses_its_handle() {
    let mut f = Form::new(false);
    f.tap_field(f.email_box);
    assert_eq!(f.focused(), Some(f.email_box));
    f.app.take_requests();

    f.focus(f.password);
    assert_eq!(
        f.focused(),
        Some(f.email_box),
        "the focus stays where it was"
    );
    let requests = f.app.take_requests();
    assert!(starts(&requests).is_empty(), "no keyboard: {requests:?}");
    f.write_focus(None);
    f.app.take_requests();
    f.focus(f.password);
    assert_eq!(f.focused(), None, "and takes none from nothing");
    assert!(starts(&f.app.take_requests()).is_empty(), "no keyboard");
    assert!(!f.app.update(move || f.password.is_focused()));
}
