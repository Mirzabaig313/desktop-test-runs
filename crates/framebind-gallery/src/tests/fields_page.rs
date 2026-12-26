//! The Fields page driven through the app: typing, the keyboard's Enter actions, the secret
//! field, the note under the keyboard, Continue and the email's error, and the form states
//! card (the one-time code and the nickname that a button disables).

use accesskit::{
    Action, ActionData, ActionRequest, Invalid, Node, NodeId, Role, Toggled, TreeId, TreeUpdate,
};
use framebind_core::testing;
use framebind_core::testing::AppCounts;
use framebind_core::{
    AutofillHint, Capitalize, Density, EnterAction, ImeEdit, InputConfig, InputKind, Key, KeyEvent,
    MenuAction, Modifiers, PlatformRequest, Rgba, Scene,
};
use framebind_render::color::to_linear_premul;
use framebind_widgets::default_theme;

use super::lab_page::click;
use super::{H, Phone, SAFE, SCALE, W, accessibility, field_boxes, phone, visible};
use crate::build_counts::{Tree, count};
use crate::fields::{self, EMAIL_ERROR, FieldsState};
use crate::probe;

/// The Fields page's button on the home screen.
const FIELDS_PAGE: usize = 5;

/// The keyboard's height on a phone in portrait, in dp.
const KEYBOARD: f32 = 300.0;

/// The border widths of the field boxes that show, in dp and paint order: 2 on the focused one.
fn border_widths(scene: &Scene) -> Vec<f32> {
    testing::instances(scene)
        .quads
        .iter()
        .filter(|q| super::is_field_box(q) && visible(q.bounds, q.clip).is_some())
        .map(|q| (q.border_width / SCALE).round())
        .collect()
}

/// The configs the keyboard was (re)started with.
fn started(requests: &[PlatformRequest]) -> Vec<InputConfig> {
    requests
        .iter()
        .filter_map(|r| match r {
            PlatformRequest::StartInput { config, .. } => Some(*config),
            _ => None,
        })
        .collect()
}

impl Phone {
    /// Opens the Fields page; its state and the page as drawn.
    pub(super) fn open_fields(&mut self) -> (FieldsState, Scene) {
        let scene = self.open(FIELDS_PAGE);
        let state = fields::probe().expect("the Fields page is built");
        // What opening the page queued (nothing for the keyboard: no field has focus).
        assert_eq!(started(&self.app.take_requests()), []);
        (state, scene)
    }

    /// One keyboard call to the focused field.
    fn ime(&mut self, edit: ImeEdit) {
        assert!(self.app.ime_edit(edit), "a field has the focus");
    }

    fn compose(&mut self, text: &str) {
        self.ime(ImeEdit::Compose {
            text: text.to_owned(),
            cursor: 1,
        });
    }

    pub(super) fn commit(&mut self, text: &str) {
        self.ime(ImeEdit::Commit {
            text: text.to_owned(),
            cursor: 1,
        });
    }

    pub(super) fn echo(&mut self, s: FieldsState) -> String {
        self.app.update(|| fields::echo_line(s))
    }
}

/// A phone on its side, as the test phone showed it on 2026-12-26: 390 dp high, 272 of them under
/// the keyboard. The page's title stood fixed and left 4 px for the field being typed in.
#[test]
fn a_short_window_gives_the_titles_room_to_the_field() {
    let mut p = phone();
    let (_, scene) = p.open_fields();
    let email = field_boxes(&scene)[1];
    p.tap(email);
    p.app.set_viewport(2200, 1073, SCALE);
    p.settle();
    assert!(shows_title(&mut p), "no keyboard: the title shows");

    p.keyboard(272.0);
    let scene = p.settle();
    let shown: Vec<f32> = testing::instances(&scene)
        .quads
        .iter()
        .filter(|q| super::is_field_box(q) && (q.border_width / SCALE).round() == 2.0)
        .filter_map(|q| visible(q.bounds, q.clip).map(|v| v[3] / q.bounds[3]))
        .collect();
    assert!(
        matches!(shown[..], [part] if part > 0.999),
        "the focused field shows in full: {shown:?}"
    );
    assert!(!shows_title(&mut p), "the title made room");

    p.keyboard(0.0);
    p.settle();
    assert!(shows_title(&mut p), "the keyboard went: the title is back");
}

/// Whether the page's title is in the accessibility tree: the heading "Fields".
fn shows_title(p: &mut Phone) -> bool {
    let update = accessibility::tree(&mut p.app);
    update
        .nodes
        .iter()
        .any(|(_, n)| n.role() == accesskit::Role::Heading && n.label() == Some("Fields"))
}

#[test]
fn fields_page_types_through_the_app() {
    // The layout checked next holds for `phone()`'s size, system bars and font only.
    let mut p = phone();
    let (s, scene) = p.open_fields();
    assert_eq!(p.echo(s), "name 0 · email 0 <> · note 0");
    let boxes = field_boxes(&scene);
    // Three boxes show: the note lies under the tab bar, which ends the page.
    assert_eq!(boxes.len(), 3, "{boxes:?}");

    // A tap on Name starts the keyboard: words capitalised, Next on its Enter key.
    p.tap(boxes[0]);
    // The host sends the keyboard's height: the tab bar goes and the page ends at the keyboard's
    // top. The three fields show above it, and the note lies under it.
    p.keyboard(KEYBOARD);
    let shown = field_boxes(&p.settle());
    let keyboard_top = H as f32 - KEYBOARD * SCALE;
    assert_eq!(shown.len(), 3, "{shown:?}");
    assert!(
        shown.iter().all(|b| b[1] + b[3] <= keyboard_top + 0.5),
        "every box shown is above the keyboard: {shown:?}"
    );
    let configs = started(&p.app.take_requests());
    assert_eq!(
        configs,
        [InputConfig::new(
            InputKind::Text,
            EnterAction::Next,
            true,
            Capitalize::Words
        )]
    );

    // Gboard composes a word in a batch per key, then commits it and a space; the echo follows
    // each step. "ë" as e + U+0308 and 👍🏽 are one grapheme each.
    for word in ["Z", "Zo", "Zoe", "Zoe\u{308}"] {
        p.ime(ImeEdit::BeginBatch);
        p.compose(word);
        p.ime(ImeEdit::EndBatch);
    }
    assert_eq!(p.echo(s), "name 3 · email 0 <> · note 0");
    p.commit("Zoe\u{308}");
    p.commit(" ");
    p.commit("👍🏽");
    assert_eq!(p.echo(s), "name 5 · email 0 <> · note 0");
    assert_eq!(
        p.app.update(|| s.name.with(|b| b.text().to_owned())),
        "Zoe\u{308} 👍🏽"
    );

    email_after_next(&mut p, s);
    the_note_counts_each_line(&mut p, s);
}

/// The kinds of keyboard started since the last look.
fn started_kinds(p: &mut Phone) -> Vec<InputKind> {
    let requests = p.app.take_requests();
    started(&requests).iter().map(|c| c.kind).collect()
}

/// [`fields_page_types_through_the_app`] after the name: Next goes to Email, whose text the
/// echo shows, and typing never restarted the keyboard.
fn email_after_next(p: &mut Phone, s: FieldsState) {
    p.ime(ImeEdit::Action(EnterAction::Next));
    assert_eq!(started_kinds(p), [InputKind::Email]);
    p.compose("ana");
    p.commit("ana");
    p.commit("@example.com");
    assert_eq!(p.echo(s), "name 5 · email 15 <ana@example.com> · note 0");
    // A backspace from the keyboard.
    p.ime(ImeEdit::DeleteSurrounding {
        before: 4,
        after: 0,
    });
    assert_eq!(p.echo(s), "name 5 · email 11 <ana@example> · note 0");
}

/// [`fields_page_types_through_the_app`] at the page's end: the note takes several lines,
/// each counted, and keeps its newline.
fn the_note_counts_each_line(p: &mut Phone, s: FieldsState) {
    // The user closes the keyboard (Back), the email keeps the focus and the bar is back; then
    // the drag brings the note up.
    p.keyboard(0.0);
    p.settle();
    let x = W as f32 / 2.0;
    p.drag((x, H as f32 * 0.8), (x, H as f32 * 0.2), 20, 30);
    p.settle();
    let note = p.note_box();
    p.tap(note);
    assert_eq!(started_kinds(p), [InputKind::Multiline]);
    p.commit("hi");
    p.commit("\n");
    p.commit("👨‍👩‍👧");
    assert_eq!(p.echo(s), "name 5 · email 11 <ana@example> · note 4");
    assert_eq!(
        p.app.update(|| s.note.with(|b| b.text().to_owned())),
        "hi\n👨‍👩‍👧",
        "a multiline field keeps its newline"
    );
    p.settle();
}

#[test]
fn next_moves_focus_done_hides_keyboard() {
    let mut p = phone();
    let (_, scene) = p.open_fields();
    let boxes = field_boxes(&scene);
    p.tap(boxes[0]);
    p.app.take_requests();

    p.ime(ImeEdit::Action(EnterAction::Next));
    let configs = started(&p.app.take_requests());
    assert_eq!(
        configs.iter().map(|c| c.kind).collect::<Vec<_>>(),
        [InputKind::Email],
        "the keyboard restarts for Email"
    );
    assert_eq!(p.app.input_config().map(|c| c.kind), Some(InputKind::Email));
    // Email's box takes the focus border, 2 dp.
    let widths = border_widths(&p.settle());
    assert_eq!(widths[..3], [1.0, 2.0, 1.0]);
    assert_eq!(
        p.app.input_config().map(|c| c.action),
        Some(EnterAction::Next),
        "Email's Enter key is Next too"
    );

    // Next on Email goes on to the password; Done there closes the keyboard and gives the
    // focus up.
    p.ime(ImeEdit::Action(EnterAction::Next));
    let configs = started(&p.app.take_requests());
    assert_eq!(
        configs,
        [InputConfig::new(
            InputKind::Secret { revealed: false },
            EnterAction::Done,
            false,
            Capitalize::None
        )
        .with_autofill(AutofillHint::Password)]
    );
    let widths = border_widths(&p.settle());
    assert_eq!(widths[..3], [1.0, 1.0, 2.0], "the password has the focus");
    p.ime(ImeEdit::Action(EnterAction::Done));
    let requests = p.app.take_requests();
    assert!(
        requests.contains(&PlatformRequest::HideKeyboard),
        "{requests:?}"
    );
    assert_eq!(p.app.input_config(), None);
    assert!(
        !p.app.ime_edit(ImeEdit::FinishComposing),
        "nothing has focus"
    );
    p.settle();
}

#[test]
fn password_never_reaches_the_echo_line() {
    let mut p = phone();
    let (s, scene) = p.open_fields();
    let boxes = field_boxes(&scene);
    p.tap(boxes[0]);
    p.commit("Al");
    let before = p.echo(s);
    assert_eq!(before, "name 2 · email 0 <> · note 0");

    p.tap(boxes[2]);
    p.compose("hunter");
    p.commit("hunter2");
    p.commit(" 👍🏽");
    assert_eq!(
        p.app.update(|| s.password.with(|b| b.text().to_owned())),
        "hunter2 👍🏽",
        "the password took the text"
    );
    let after = p.echo(s);
    assert_eq!(after, before, "not its text, nor its length");
    assert!(!after.contains("hunter"));

    // Revealed, it still stays out of the echo.
    let eye = boxes[2][0] + boxes[2][2] - 24.0 * SCALE;
    p.settle();
    p.tap([eye, boxes[2][1], 0.0, boxes[2][3]]);
    assert_eq!(
        p.app.input_config().map(|c| c.kind),
        Some(InputKind::Secret { revealed: true })
    );
    p.commit("!");
    assert_eq!(p.echo(s), before);
    p.settle();
    // Nor does it reach the echo line's node, which reads as the line does; only the revealed
    // field holds the text (password_in_the_tree_only_while_revealed checks which nodes). No
    // keyboard is up, so the bar ends the page and the echo line lies under it: a drag brings
    // the line up.
    let x = W as f32 / 2.0;
    p.drag((x, H as f32 * 0.8), (x, H as f32 * 0.2), 20, 30);
    p.settle();
    let u = accessibility::tree(&mut p.app);
    let echo = accessibility::labelled_value(&u, &before);
    assert!(!echo.value().is_some_and(|v| v.contains("hunter")));
    assert!(
        u.nodes
            .iter()
            .filter(|(_, n)| n.role() == accesskit::Role::Label)
            .all(|(_, n)| n.value().is_none_or(|v| !v.contains("hunter"))),
        "no label holds it"
    );
}

/// The Fields page's password buffer is secret after a typed character, and its email buffer
/// is not. The page makes the password buffer with `EditBuffer::new_secret`, so this pins
/// that and that nothing turns the other fields' buffers secret; that a field turns a plain
/// buffer secret itself is tested in `framebind-core` (`text_input::tests::secret_buffer`) and
/// in `framebind-widgets` (`tests/secret_collapse.rs`).
#[test]
fn the_password_buffer_stays_secret_once_typed() {
    let mut p = phone();
    let (s, scene) = p.open_fields();
    let boxes = field_boxes(&scene);
    p.tap(boxes[2]);
    p.commit("h");
    assert!(p.app.update(|| s.password.with(|b| b.is_secret())));
    assert!(!p.app.update(|| s.email.with(|b| b.is_secret())));
}

#[test]
fn note_stays_above_the_keyboard() {
    let mut p = phone();
    p.open_fields();
    let x = W as f32 / 2.0;
    p.drag((x, H as f32 * 0.8), (x, H as f32 * 0.2), 20, 30);
    p.settle();
    let note = p.note_box();
    p.tap(note);
    p.settle();

    // The keyboard opens: the host adds its height to the bottom inset (the IME inset, which
    // covers the gesture bar too) and sends it alone, and the page scrolls the note's caret back
    // into view, with room to spare.
    p.keyboard(KEYBOARD);
    let shrunk = p.settle();
    // The focused box (its border is 2 dp) is the note.
    let note = testing::instances(&shrunk)
        .quads
        .iter()
        .filter(|q| (q.border_width - 2.0 * SCALE).abs() < 0.01)
        .find_map(|q| visible(q.bounds, q.clip))
        .expect("the note still shows");
    // Its padding, its first line and the 16 dp the reveal keeps free show, above the
    // keyboard.
    let keyboard_top = H as f32 - KEYBOARD * SCALE;
    assert!(
        note[3] >= 48.0 * SCALE && note[1] + note[3] <= keyboard_top,
        "the note's first line is above the keyboard: {note:?}, keyboard at {keyboard_top}"
    );
}

#[test]
fn echo_line_shows_while_typing_in_the_note() {
    let mut p = phone();
    let (s, scene) = p.open_fields();
    p.tap(field_boxes(&scene)[0]);
    p.commit("Al");
    let x = W as f32 / 2.0;
    p.drag((x, H as f32 * 0.8), (x, H as f32 * 0.2), 20, 30);
    p.settle();
    let note = p.note_box();
    p.tap(note);
    p.settle();
    p.keyboard(KEYBOARD);
    p.settle();

    // Each line typed, the echo line shows whole, between the status bar and the keyboard.
    let line_height = default_theme(false).type_scale.caption.line_height;
    let keyboard_top = H as f32 / SCALE - KEYBOARD;
    for (typed, count) in [("one", 3), ("\ntwo", 7), ("\nthree", 13)] {
        p.commit(typed);
        p.settle();
        let echo = p.echo(s);
        assert_eq!(echo, format!("name 2 · email 0 <> · note {count}"));
        let u = accessibility::tree(&mut p.app);
        let b = accessibility::labelled_value(&u, &echo)
            .bounds()
            .expect("the echo line has bounds");
        assert!(
            b.y0 >= f64::from(SAFE.top)
                && b.y1 <= f64::from(keyboard_top)
                && b.height() >= f64::from(line_height) - 0.01,
            "the echo line shows above the keyboard: {b:?}, keyboard at {keyboard_top} dp"
        );
    }
}

// ---- Continue, the email's error, the code and the nickname ----

/// The one node of `role` named `name` in `u`.
fn node<'u>(u: &'u TreeUpdate, role: Role, name: &str) -> (NodeId, &'u Node) {
    let id = accessibility::one(u, role, name);
    let (_, n) = u.nodes.iter().find(|(i, _)| *i == id).expect("in the tree");
    (id, n)
}

/// `n`'s bounds as `[x, y, w, h]` px, as `Phone::tap` takes them.
fn px(n: &Node) -> [f32; 4] {
    let b = n.bounds().expect("bounds");
    [b.x0, b.y0, b.width(), b.height()].map(|v| v as f32 * SCALE)
}

/// The menu's buttons in `u`, in tree order.
fn menu_buttons(u: &TreeUpdate) -> Vec<&str> {
    u.nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Button)
        .filter_map(|(_, n)| n.label())
        .filter(|l| ["Cut", "Copy", "Paste", "Select all"].contains(l))
        .collect()
}

/// The glyphs drawn in `Danger` that show, `[x, y, w, h]` px.
fn danger_glyphs(scene: &Scene) -> Vec<[f32; 4]> {
    let danger = to_linear_premul(default_theme(false).colors.danger);
    testing::instances(scene)
        .glyphs
        .iter()
        .filter(|g| g.color == danger)
        .filter_map(|g| visible(g.bounds, g.clip))
        .collect()
}

impl Phone {
    /// `key` from a hardware keyboard, with Ctrl held when `ctrl`.
    fn key(&mut self, key: Key, ctrl: bool) -> bool {
        let held = Modifiers {
            ctrl,
            ..Modifiers::default()
        };
        self.app.key_event(KeyEvent::new(key, held))
    }

    /// The Note field's box, `[x, y, w, h]` px, found by its role and name in the settled
    /// tree: the page's one multiline field.
    fn note_box(&mut self) -> [f32; 4] {
        let u = self.tree();
        px(node(&u, Role::MultilineTextInput, "Note").1)
    }

    /// The settled tree, checked as an adapter takes it.
    fn tree(&mut self) -> TreeUpdate {
        self.settle();
        accessibility::tree(&mut self.app)
    }

    /// Taps the one node of `role` named `name` in the settled tree.
    fn tap_named(&mut self, role: Role, name: &str) {
        let u = self.tree();
        let at = px(node(&u, role, name).1);
        self.tap(at);
        self.settle();
    }

    /// The email's error.
    fn error(&mut self, s: FieldsState) -> Option<&'static str> {
        self.app.update(|| s.email_error.get())
    }

    /// Types "ana" (no `@`) in the email and "pw" in the password.
    fn fill_in(&mut self, boxes: &[[f32; 4]]) {
        self.tap(boxes[1]);
        self.commit("ana");
        self.tap(boxes[2]);
        self.commit("pw");
        self.settle();
    }

    /// Drags the page up until its end shows.
    fn scroll_to_end(&mut self) {
        let x = W as f32 / 2.0;
        for _ in 0..3 {
            self.drag((x, H as f32 * 0.8), (x, H as f32 * 0.2), 20, 30);
            self.settle();
        }
    }
}

#[test]
fn continue_is_disabled_until_both_fields_are_filled() {
    let mut p = phone();
    let (s, scene) = p.open_fields();
    let boxes = field_boxes(&scene);
    assert!(
        node(&p.tree(), Role::Button, "Continue").1.is_disabled(),
        "both empty"
    );
    // An email without `@`: Continue, had it run, would show the error.
    p.tap(boxes[1]);
    p.commit("ana");
    let u = p.tree();
    let (id, button) = node(&u, Role::Button, "Continue");
    assert!(button.is_disabled(), "the password is empty");
    let at = px(button);
    p.app.take_requests();

    p.tap(at);
    assert!(
        !accessibility::act(&mut p.app, id, Action::Click),
        "the click is refused"
    );
    p.settle();
    assert_eq!(p.error(s), None, "neither ran it");
    assert_eq!(started(&p.app.take_requests()), [], "nor moved the focus");
    assert_eq!(p.app.input_config().map(|c| c.kind), Some(InputKind::Email));

    // Both filled in: enabled, and Tab from the password reaches it past the eye.
    p.tap(boxes[2]);
    p.commit("pw");
    let u = p.tree();
    assert!(
        !node(&u, Role::Button, "Continue").1.is_disabled(),
        "both filled in"
    );
    p.app.update(|| s.email.update(|b| b.set_text("")));
    assert!(
        node(&p.tree(), Role::Button, "Continue").1.is_disabled(),
        "the email is empty"
    );
    p.app.update(|| s.email.update(|b| b.set_text("ana")));
    for _ in 0..2 {
        assert!(p.key(Key::Tab, false));
        p.settle();
    }
    assert_eq!(p.tree().focus, id, "Tab reaches Continue");

    // The password emptied while Continue has the focus: disabled, Enter goes to the system.
    p.app.update(|| s.password.update(|b| b.set_text("")));
    assert!(node(&p.tree(), Role::Button, "Continue").1.is_disabled());
    assert!(!p.key(Key::Enter, false), "Enter goes to the system");
    p.settle();
    assert_eq!(p.error(s), None, "Enter ran nothing");

    // Filled in again, Enter runs it.
    p.app.update(|| s.password.update(|b| b.set_text("pw")));
    p.settle();
    assert!(p.key(Key::Enter, false));
    assert_eq!(p.error(s), Some(EMAIL_ERROR), "enabled, it runs");
}

#[test]
fn continue_with_bad_email_focuses_and_shows_error() {
    let mut p = phone();
    p.app.set_accessibility_active(true);
    let (s, scene) = p.open_fields();
    p.fill_in(&field_boxes(&scene));
    let u = p.tree();
    assert_eq!(node(&u, Role::EmailInput, "Email").1.description(), None);
    let at = px(node(&u, Role::Button, "Continue").1);
    p.app.take_requests();

    p.tap(at);
    assert_eq!(
        AppCounts::of(&p.app).pending_announcements,
        1,
        "the error is announced"
    );
    let kinds: Vec<_> = started(&p.app.take_requests())
        .iter()
        .map(|c| c.kind)
        .collect();
    assert_eq!(
        kinds,
        [InputKind::Email],
        "the keyboard starts for the email"
    );
    assert_eq!(p.error(s), Some(EMAIL_ERROR));

    // The email has the focus border, and the message shows in `Danger` between its box and
    // the password's.
    let scene = p.settle();
    assert_eq!(border_widths(&scene)[..3], [1.0, 2.0, 1.0]);
    let boxes = field_boxes(&scene);
    let line = danger_glyphs(&scene);
    assert!(!line.is_empty(), "the message is drawn");
    for g in &line {
        let (top, bottom) = (g[1], g[1] + g[3]);
        assert!(
            top >= boxes[1][1] + boxes[1][3] && bottom <= boxes[2][1],
            "under the email, above the password: {g:?} in {boxes:?}"
        );
    }

    // To a screen reader it is the email's error, said once.
    let u = accessibility::tree(&mut p.app);
    let (_, email) = node(&u, Role::EmailInput, "Email");
    assert_eq!(email.description(), Some(EMAIL_ERROR));
    assert_eq!(email.invalid(), Some(Invalid::True));
    for _ in 0..3 {
        p.app.repaint_all();
        p.frame();
    }
    assert_eq!(AppCounts::of(&p.app).pending_announcements, 0, "once");
}

#[test]
fn a_good_email_clears_the_error() {
    let mut p = phone();
    let (s, scene) = p.open_fields();
    p.fill_in(&field_boxes(&scene));
    p.tap_named(Role::Button, "Continue");
    assert_eq!(p.error(s), Some(EMAIL_ERROR));

    // The email has the focus: the rest of the address goes in, and Continue accepts it.
    p.commit("@example.com");
    let u = p.tree();
    let at = px(node(&u, Role::Button, "Continue").1);
    p.app.take_requests();
    p.tap(at);
    assert_eq!(p.error(s), None);
    let requests = p.app.take_requests();
    assert!(
        requests.contains(&PlatformRequest::HideKeyboard),
        "{requests:?}"
    );
    assert_eq!(p.app.input_config(), None, "the focus is given up");

    let scene = p.settle();
    assert_eq!(danger_glyphs(&scene), [] as [[f32; 4]; 0], "no message");
    let u = accessibility::tree(&mut p.app);
    let (_, email) = node(&u, Role::EmailInput, "Email");
    assert_eq!((email.description(), email.invalid()), (None, None));
}

#[test]
fn the_nickname_field_is_disabled_by_its_switch() {
    let mut p = phone();
    let (s, _) = p.open_fields();
    p.scroll_to_end();
    let u = p.tree();
    let (nickname, n) = node(&u, Role::TextInput, "Nickname");
    assert!(!n.is_disabled(), "enabled at first");

    p.tap_named(Role::Button, "Disable");
    let u = p.tree();
    let (id, n) = node(&u, Role::TextInput, "Nickname");
    assert_eq!(id, nickname, "the same node: nothing was rebuilt");
    assert!(n.is_disabled());
    let (switch, _) = node(&u, Role::Button, "Enable");
    p.app.take_requests();
    p.tap(px(n));
    assert_eq!(
        started(&p.app.take_requests()),
        [],
        "a tap does not focus it"
    );
    assert_eq!(p.app.input_config(), None);

    // Tab from the code goes past its eye and the digits field to the switch, skipping the
    // nickname.
    p.tap_named(Role::PasswordInput, "Code");
    assert!(p.app.input_config().is_some(), "the code has the focus");
    for _ in 0..3 {
        assert!(p.key(Key::Tab, false));
        p.settle();
    }
    assert_eq!(p.tree().focus, switch, "Tab skips the nickname");

    // Enabled again, with no rebuild: a tap focuses it.
    p.tap_named(Role::Button, "Enable");
    assert!(p.app.update(|| s.nickname_on.get()));
    let u = p.tree();
    let (id, n) = node(&u, Role::TextInput, "Nickname");
    assert_eq!(id, nickname, "still the same node");
    assert!(!n.is_disabled());
    p.app.take_requests();
    p.tap(px(n));
    let kinds: Vec<_> = started(&p.app.take_requests())
        .iter()
        .map(|c| c.kind)
        .collect();
    assert_eq!(kinds, [InputKind::Text]);
}

#[test]
fn code_field_eye_says_show_code_never_copies() {
    let mut p = phone();
    let (s, _) = p.open_fields();
    // The password's eye keeps its own name.
    node(&p.tree(), Role::Button, "Show password");
    p.scroll_to_end();
    let u = p.tree();
    let (eye, _) = node(&u, Role::Button, "Show code");
    p.tap_named(Role::PasswordInput, "Code");
    p.commit("123456");

    // Revealed by its eye, the code shows to a screen reader.
    assert!(accessibility::act(&mut p.app, eye, Action::Click));
    let u = p.tree();
    assert_eq!(
        node(&u, Role::Button, "Show code").1.toggled(),
        Some(Toggled::True)
    );
    let code = px(node(&u, Role::TextInput, "Code").1);
    assert_eq!(node(&u, Role::TextInput, "Code").1.value(), Some("123456"));

    // A long press on the code selects it; the menu offers no Copy.
    p.long_press(code[0] + 26.0 * SCALE, code[1] + code[3] / 2.0);
    let u = p.tree();
    let menu = menu_buttons(&u);
    assert!(menu.contains(&"Paste"), "the menu shows: {menu:?}");
    assert!(
        !menu.contains(&"Copy") && !menu.contains(&"Cut"),
        "{menu:?}"
    );

    // Nor do Ctrl+C or the keyboard's Copy queue a copy.
    p.app.take_requests();
    p.key(Key::Char('a'), true);
    p.key(Key::Char('c'), true);
    p.app.ime_edit(ImeEdit::Menu(MenuAction::Copy));
    let requests = p.app.take_requests();
    assert!(
        !requests
            .iter()
            .any(|r| matches!(r, PlatformRequest::Copy { .. })),
        "nothing for the clipboard"
    );
    assert_eq!(
        p.app.update(|| s.code.with(|b| b.text().len())),
        6,
        "nothing cut"
    );
}

#[test]
fn a_focused_nickname_gives_up_the_focus_when_disabled() {
    let mut p = phone();
    let (s, _) = p.open_fields();
    p.scroll_to_end();
    p.tap_named(Role::TextInput, "Nickname");
    assert_eq!(
        p.app.input_config().map(|c| c.kind),
        Some(InputKind::Text),
        "the nickname has the focus"
    );
    let (nickname, _) = node(&p.tree(), Role::TextInput, "Nickname");
    assert_eq!(p.tree().focus, nickname);
    p.app.take_requests();

    p.app.update(|| s.nickname_on.set(false));
    p.settle();
    assert!(
        p.app
            .take_requests()
            .contains(&PlatformRequest::HideKeyboard),
        "the keyboard hides"
    );
    assert_eq!(p.app.input_config(), None, "no field has the focus");
    let u = p.tree();
    assert_ne!(u.focus, nickname, "the focus left it");
    assert!(node(&u, Role::TextInput, "Nickname").1.is_disabled());
}

// ---- The sections, and the States card's four more fields ----

/// The sections' names and their hints, as the page shows them.
const SECTIONS: [(&str, &str); 3] = [
    ("Account", "Next, Next, Done; Continue checks the email"),
    ("Note", "the keyboard opens over it"),
    ("States", "a code, and a field in each state"),
];

/// The tree at the top of the page and after each of three drags up, which together show every
/// section: a node below the fold is not in the tree.
fn scrolled_trees(p: &mut Phone) -> Vec<TreeUpdate> {
    let x = W as f32 / 2.0;
    let mut trees = vec![p.tree()];
    for _ in 0..3 {
        p.drag((x, H as f32 * 0.8), (x, H as f32 * 0.2), 20, 30);
        trees.push(p.tree());
    }
    trees
}

/// How many nodes of `u` are a group named `name` (core's `Role::Group` is a generic container
/// to an adapter).
fn groups_named(u: &TreeUpdate, name: &str) -> usize {
    u.nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::GenericContainer && n.label() == Some(name))
        .count()
}

/// Whether the tree has the tab bar, which the page keeps while no keyboard is up.
fn has_tab_bar(u: &TreeUpdate) -> bool {
    u.nodes.iter().any(|(_, n)| n.label() == Some("Tabs"))
}

#[test]
fn fields_page_reads_as_its_sections() {
    let mut p = phone();
    p.open_fields();
    let trees = scrolled_trees(&mut p);
    for (name, hint) in SECTIONS {
        assert!(
            trees.iter().any(|u| groups_named(u, name) == 1),
            "a group named {name}"
        );
        for u in &trees {
            assert!(groups_named(u, name) <= 1, "{name} is one group");
            // The visible label and hint are not read a second time.
            let again: Vec<_> = u
                .nodes
                .iter()
                .filter(|(_, n)| matches!(n.role(), Role::Label | Role::Heading))
                .filter(|(_, n)| n.label() == Some(name) || n.value() == Some(name))
                .collect();
            assert!(again.is_empty(), "{name} is read once: {again:?}");
            assert_eq!(accessibility::holding(u, hint), [], "{name}'s hint");
        }
    }
    // The Keys card is a group with no hint.
    assert!(
        trees.iter().any(|u| groups_named(u, "Keys") == 1),
        "a group named Keys"
    );
    // The title is the page's one heading.
    accessibility::one(&trees[0], Role::Heading, "Fields");
}

#[test]
fn fields_page_builds_once_across_a_look_change() {
    let mut p = phone();
    p.open_fields();
    p.settle();
    let (builds, elements) = (count(Tree::Fields), AppCounts::of(&p.app).live_elements);
    for fill in [Rgba(200, 40, 40, 255), Rgba(30, 90, 220, 255)] {
        p.app
            .update(|| framebind_widgets::set_look(super::home_page::filled_with(fill)));
        p.settle();
    }
    p.app.set_system_dark(true);
    p.settle();
    assert_eq!(count(Tree::Fields), builds, "the page is built once");
    assert_eq!(
        AppCounts::of(&p.app).live_elements,
        elements,
        "no element made"
    );
}

#[test]
fn fields_page_at_rest_wants_no_frame() {
    let mut p = phone();
    p.open_fields();
    p.settle();
    for _ in 0..3 {
        p.now += super::FRAME_NS;
        assert!(p.app.frame(p.now).is_none(), "no frame at rest");
    }
    assert_eq!(p.app.next_deadline_ns(), None, "no timer at rest");
}

#[test]
fn read_only_field_takes_no_edit() {
    let mut p = phone();
    p.open_fields();
    p.scroll_to_end();
    let u = p.tree();
    let (_, n) = node(&u, Role::TextInput, "Read only");
    assert!(n.is_read_only(), "a service reads it as read only");
    let shown = n.value().map(str::to_owned);
    assert!(
        shown.as_deref().is_some_and(|t| !t.is_empty()),
        "it has text"
    );
    let at = px(n);
    p.app.take_requests();

    // A tap focuses it for copying, and no keyboard opens.
    p.tap(at);
    p.settle();
    assert_eq!(started(&p.app.take_requests()), [], "no keyboard");
    p.app.ime_edit(ImeEdit::Commit {
        text: "x".to_owned(),
        cursor: 1,
    });
    p.key(Key::Char('y'), false);
    p.key(Key::Backspace, false);
    let u = p.tree();
    let (_, n) = node(&u, Role::TextInput, "Read only");
    assert_eq!(n.value().map(str::to_owned), shown, "nothing was edited");
}

#[test]
fn the_disabled_field_takes_no_focus() {
    let mut p = phone();
    p.open_fields();
    p.scroll_to_end();
    let u = p.tree();
    let (_, n) = node(&u, Role::TextInput, "Disabled");
    assert!(n.is_disabled());
    let at = px(n);
    p.app.take_requests();
    p.tap(at);
    p.settle();
    assert_eq!(
        started(&p.app.take_requests()),
        [],
        "a tap starts no keyboard"
    );
    assert_eq!(p.app.input_config(), None, "no field has the focus");
}

#[test]
fn the_error_field_shows_its_message_once() {
    let mut p = phone();
    p.open_fields();
    p.scroll_to_end();
    let u = p.tree();
    let (_, n) = node(&u, Role::TextInput, "Error");
    assert_eq!(n.invalid(), Some(Invalid::True));
    let message = n.description().expect("the error is its description");
    assert!(!message.is_empty());
    let drawn = danger_glyphs(&p.settle());
    assert!(!drawn.is_empty(), "the message is drawn in Danger");
    // The error says nothing of the text: it is the app's own fixed line.
    assert_eq!(accessibility::holding(&u, message).len(), 1, "said once");
}

#[test]
fn search_field_clears_and_hides_the_bar() {
    let mut p = phone();
    p.open_fields();
    p.scroll_to_end();
    let u = p.tree();
    assert!(has_tab_bar(&u));
    let at = px(node(&u, Role::TextInput, "Search").1);
    assert!(
        u.nodes
            .iter()
            .all(|(_, n)| n.label() != Some("Clear search")),
        "no clear button while empty"
    );
    p.tap(at);
    p.keyboard(KEYBOARD);
    p.commit("abc");
    let u = p.tree();
    assert!(!has_tab_bar(&u), "the keyboard is up: the bar goes");
    assert_eq!(node(&u, Role::TextInput, "Search").1.value(), Some("abc"));
    p.tap_named(Role::Button, "Clear search");
    let u = p.tree();
    assert_eq!(node(&u, Role::TextInput, "Search").1.value(), Some(""));
}

/// The height of the one heading named `title`, in dp.
fn heading_height(u: &TreeUpdate, title: &str) -> f64 {
    let (_, n) = node(u, Role::Heading, title);
    n.bounds().expect("the title has bounds").height()
}

#[test]
fn tab_roots_have_a_large_title_and_no_back() {
    let mut large = Vec::new();
    for title in ["Fields", "Lab"] {
        let mut p = phone();
        p.settle();
        let tab = super::node_box(&mut p, Role::Tab, title);
        p.tap(tab);
        let u = p.tree();
        assert!(
            !accessibility::has_back(&u),
            "{title}: a tab root has no Back button"
        );
        large.push((title, heading_height(&u, title)));
    }
    // The same pages pushed from a row: the standard bar, a smaller title, and Back.
    let mut p = phone();
    p.open_fields();
    let u = p.tree();
    assert!(accessibility::has_back(&u), "Fields pushed has Back");
    assert!(
        heading_height(&u, "Fields") < large[0].1,
        "a standard title"
    );
}

#[test]
fn pushed_pages_have_back_and_a_standard_title() {
    let mut p = phone();
    p.open(crate::Page::Lab.index());
    let u = p.tree();
    assert!(accessibility::has_back(&u), "Lab pushed has Back");
    let mut tab = phone();
    tab.settle();
    let at = super::node_box(&mut tab, Role::Tab, "Lab");
    tab.tap(at);
    let root = tab.tree();
    assert!(
        heading_height(&u, "Lab") < heading_height(&root, "Lab"),
        "the pushed title is smaller than the tab root's"
    );
}

#[test]
fn focusing_the_read_only_field_keeps_the_bar() {
    let mut p = phone();
    p.open_fields();
    p.scroll_to_end();
    let u = p.tree();
    assert!(has_tab_bar(&u));
    let at = px(node(&u, Role::TextInput, "Read only").1);
    p.tap(at);
    let u = p.tree();
    // The field has the focus, and no keyboard opens, so nothing takes the bar's place.
    let (focused, _) = node(&u, Role::TextInput, "Read only");
    assert_eq!(u.focus, focused, "the field has the focus");
    assert!(has_tab_bar(&u), "no keyboard is up: the bar stays");
}

// ---- The code's and the nickname's options, and the Keys card ----

/// The code's text.
fn code_text(p: &mut Phone, s: FieldsState) -> String {
    p.app.update(|| s.code.with(|b| b.text().to_owned()))
}

/// The nickname's text.
fn nickname_text(p: &mut Phone, s: FieldsState) -> String {
    p.app.update(|| s.nickname.with(|b| b.text().to_owned()))
}

#[test]
fn the_code_field_takes_six_digits() {
    let mut p = phone();
    let (s, _) = p.open_fields();
    p.scroll_to_end();
    p.tap_named(Role::PasswordInput, "Code");
    p.commit("12a3b-4 5678");
    assert_eq!(code_text(&mut p, s), "123456", "digits only, at most six");
    assert!(p.app.paste("99x"));
    assert_eq!(code_text(&mut p, s), "123456", "a full code takes no more");
    // A secret field still: the keyboard reads bullets.
    assert_eq!(
        p.app.ime_text(framebind_core::ImeText::Before(32)),
        Some("••••••".into())
    );
}

#[test]
fn the_nickname_stops_at_twenty_and_counts() {
    let mut p = phone();
    let (s, _) = p.open_fields();
    p.scroll_to_end();
    assert_eq!(accessibility::holding(&p.tree(), "0 / 20").len(), 1);
    p.tap_named(Role::TextInput, "Nickname");
    p.commit("Nickname dev");
    p.settle();
    assert_eq!(accessibility::holding(&p.tree(), "12 / 20").len(), 1);
    assert!(p.app.paste("0123456789 and more"));
    p.settle();
    assert_eq!(nickname_text(&mut p, s), "Nickname dev01234567");
    assert_eq!(accessibility::holding(&p.tree(), "20 / 20").len(), 1);
    // The counter counts what a person sees: an accent on its own letter (two scalars), a family
    // of three joined people (five scalars) and a letter are three, not eight characters.
    let seen = "e\u{301}\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}x";
    assert_eq!(seen.chars().count(), 8);
    p.app.update(|| s.nickname.update(|b| b.set_text(seen)));
    p.settle();
    assert_eq!(accessibility::holding(&p.tree(), "3 / 20").len(), 1);
}

/// The Keys card's number.
fn number(p: &mut Phone, s: FieldsState) -> i32 {
    p.app.update(|| s.number.get())
}

/// Taps the Search field and presses Tab: the way into the Keys box, as its hint says. Returns the
/// box's node, which has the focus.
fn tab_to_the_number(p: &mut Phone) -> NodeId {
    p.tap_named(Role::TextInput, "Search");
    assert!(p.key(Key::Tab, false), "Tab moves the focus");
    p.settle();
    let (id, _) = node(&p.tree(), Role::Slider, "Number");
    assert_eq!(p.tree().focus, id, "Tab from Search reaches the box");
    id
}

/// What a password manager does with no autofill service, on Windows and on Linux: it types the
/// user name, Tab, and the password.
#[test]
fn tab_goes_from_the_email_to_the_password() {
    for density in [Density::Touch, Density::Compact] {
        let mut p = phone();
        if density == Density::Compact {
            // The home screen's compact rows all show at once.
            p.app.set_density(density);
            p.settle();
            p.tap_named(Role::ListItem, "Fields");
        } else {
            p.open_fields();
        }
        let s = fields::probe().expect("the Fields page is built");
        p.tap_named(Role::EmailInput, "Email");
        for c in "ana@example.org".chars() {
            assert!(p.key(Key::Char(c), false));
        }
        // With no frame between, as a program types.
        assert!(p.key(Key::Tab, false));
        for c in "pw-7".chars() {
            assert!(p.key(Key::Char(c), false));
        }
        let (email, password) = p.app.update(|| {
            let text = |b: &framebind_text::EditBuffer| b.text().to_owned();
            (s.email.with(text), s.password.with(text))
        });
        assert_eq!(email, "ana@example.org", "{density:?}");
        assert_eq!(password, "pw-7", "{density:?}");
    }
}

#[test]
fn the_keys_card_takes_the_arrows() {
    let mut p = phone();
    let (s, _) = p.open_fields();
    p.scroll_to_end();
    assert_eq!(number(&mut p, s), fields::NUMBER_START);
    let id = tab_to_the_number(&mut p);
    for (key, change) in [
        (Key::Up, 1),
        (Key::Right, 1),
        (Key::Down, -1),
        (Key::Left, -1),
    ] {
        let before = number(&mut p, s);
        assert!(p.key(key, false), "{key:?} is taken");
        assert_eq!(number(&mut p, s), before + change, "{key:?}");
    }
    assert!(!p.key(Key::Char('a'), false), "other keys are not taken");
    assert_eq!(number(&mut p, s), fields::NUMBER_START);
    // The ends hold the number, and the box still takes the key.
    for _ in 0..2 * fields::MAX_NUMBER {
        assert!(p.key(Key::Up, false));
    }
    assert_eq!(number(&mut p, s), fields::MAX_NUMBER);
    for _ in 0..2 * fields::MAX_NUMBER {
        assert!(p.key(Key::Down, false));
    }
    assert_eq!(number(&mut p, s), fields::MIN_NUMBER);
    // The box shows the number it holds.
    p.settle();
    let u = p.tree();
    assert_eq!(node(&u, Role::Slider, "Number").1.value(), Some("0"));
    // Tab is never claimed: it leaves the box.
    assert!(p.key(Key::Tab, false));
    p.settle();
    assert_ne!(p.tree().focus, id, "Tab leaves the box");
}

/// `action` with `data` on `id`, as a service does.
fn act_with(p: &mut Phone, id: NodeId, action: Action, data: ActionData) -> bool {
    p.app.accessibility_action(ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: id,
        data: Some(data),
    })
}

#[test]
fn the_number_is_a_slider_for_services() {
    let mut p = phone();
    let (s, _) = p.open_fields();
    p.scroll_to_end();
    let u = p.tree();
    let (id, n) = node(&u, Role::Slider, "Number");
    assert_eq!(n.numeric_value(), Some(f64::from(fields::NUMBER_START)));
    assert_eq!(n.min_numeric_value(), Some(f64::from(fields::MIN_NUMBER)));
    assert_eq!(n.max_numeric_value(), Some(f64::from(fields::MAX_NUMBER)));
    assert_eq!(n.numeric_value_step(), Some(1.0));
    assert!(accessibility::act(&mut p.app, id, Action::Increment));
    assert_eq!(number(&mut p, s), fields::NUMBER_START + 1, "Increment");
    assert!(accessibility::act(&mut p.app, id, Action::Decrement));
    assert_eq!(number(&mut p, s), fields::NUMBER_START, "Decrement");
    assert!(act_with(
        &mut p,
        id,
        Action::SetValue,
        ActionData::NumericValue(99.0)
    ));
    assert_eq!(
        number(&mut p, s),
        fields::MAX_NUMBER,
        "a value past the range is clamped"
    );
    assert!(!act_with(
        &mut p,
        id,
        Action::SetValue,
        ActionData::NumericValue(f64::NAN)
    ));
    assert_eq!(
        number(&mut p, s),
        fields::MAX_NUMBER,
        "a value that is not a number is refused"
    );
    p.settle();
    let u = p.tree();
    let (_, n) = node(&u, Role::Slider, "Number");
    assert_eq!(n.numeric_value(), Some(f64::from(fields::MAX_NUMBER)));
    assert_eq!(n.value(), Some("10"));
}

#[test]
fn a_tap_on_the_number_does_not_focus_it() {
    let mut p = phone();
    p.open_fields();
    p.scroll_to_end();
    let at = px(node(&p.tree(), Role::Slider, "Number").1);
    p.tap(at);
    p.settle();
    let (id, _) = node(&p.tree(), Role::Slider, "Number");
    assert_ne!(p.tree().focus, id, "no pointer path focuses it");
}

#[test]
fn the_page_at_rest_with_the_number_focused() {
    let mut p = phone();
    p.open_fields();
    p.scroll_to_end();
    tab_to_the_number(&mut p);
    for _ in 0..3 {
        p.now += super::FRAME_NS;
        assert!(p.app.frame(p.now).is_none(), "no frame at rest");
    }
    assert_eq!(p.app.next_deadline_ns(), None, "no timer at rest");
}

#[test]
fn the_keys_box_and_counter_fit_compact() {
    for (density, least) in [(Density::Touch, 48.0), (Density::Compact, 24.0)] {
        let mut p = phone();
        // The density chooses the gallery's form, so it comes before the page.
        p.app.set_density(density);
        p.settle();
        click(&mut p, "Fields");
        p.g = probe().expect("the shell is built");
        p.scroll_to_end();
        let u = p.tree();
        let b = node(&u, Role::Slider, "Number").1.bounds().expect("a box");
        let tall = b.y1 - b.y0;
        assert!(tall >= least, "{density:?}: {tall} dp tall");
        let counters = accessibility::holding(&u, "0 / 20").len();
        assert_eq!(counters, 1, "{density:?}: the counter");
    }
}

#[test]
fn the_digits_field_keeps_digits_only() {
    let mut p = phone();
    let (s, _) = p.open_fields();
    p.scroll_to_end();
    p.tap_named(Role::TextInput, "Digits");
    assert_eq!(
        p.app.input_config().map(|c| c.kind),
        Some(InputKind::Text),
        "a plain field: the keyboard shows letters"
    );
    p.commit("a1b2");
    assert_eq!(
        p.app.update(|| s.digits.with(|b| b.text().to_owned())),
        "12"
    );
    assert!(p.app.paste("-3 4x"));
    assert_eq!(
        p.app.update(|| s.digits.with(|b| b.text().to_owned())),
        "1234"
    );
}

/// The hints of the fields the app would give a password manager now.
fn hints(p: &mut Phone) -> Vec<AutofillHint> {
    let mut fields = Vec::new();
    p.app.autofill_fields(&mut fields);
    fields.iter().map(|field| field.hint).collect()
}

/// The email, the password and the code, and no other field of the page. This is the test an app
/// with secrets keeps for its own screens, with an empty list.
#[test]
fn only_the_sign_in_fields_can_be_filled() {
    let mut p = phone();
    assert_eq!(hints(&mut p), [], "the home screen");
    let (s, _) = p.open_fields();
    assert_eq!(
        hints(&mut p),
        [
            AutofillHint::Username,
            AutofillHint::Password,
            AutofillHint::OneTimeCode
        ]
    );
    let mut fields = Vec::new();
    p.app.autofill_fields(&mut fields);
    for (field, text) in fields
        .iter()
        .zip(["ann@example.org", "hunter2", "12 34 567"])
    {
        assert!(p.app.autofill(field.id, text), "{:?}", field.hint);
    }
    p.settle();
    let filled = p
        .app
        .update(|| [s.email, s.password, s.code].map(|b| b.with(|b| b.text().to_owned())));
    assert_eq!(filled, ["ann@example.org", "hunter2", "123456"]);
    // The echo line hears of the email, as after typing, and of nothing else.
    assert_eq!(p.echo(s), "name 0 · email 15 <ann@example.org> · note 0");
}
