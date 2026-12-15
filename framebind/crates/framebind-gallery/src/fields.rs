//! The Fields page. Its root shows the Soft tree here or the Glass tree (`fields_glass.rs`), by the
//! gallery's layout, both over the one [`FieldsState`] the root makes, so a layout switch keeps
//! every field's text. The Soft tree: a large title over three sections, each a card. "Account" has
//! a name, an email, a password and Continue, "Note" a line that echoes what the app reads from the
//! fields through `on_change` and a note, and "States" the other states of a field: a one-time code
//! (a secret field with its own eye label, which never copies), a nickname that a button disables,
//! a read-only field, a disabled one, one with an error and a search field. Next on the name moves
//! to the email, Next on the email to the password (through focus handles), and Done on the
//! password closes the keyboard. Continue under the password is disabled until the email and the
//! password are filled in; it checks the email, showing an error under it and focusing it when it
//! has no `@`.
//!
//! The note sits low on the page, below empty space, so on the phone the keyboard opens over
//! it and the scroll view has to bring its caret back. The echo line sits in the note's card,
//! above the note: the scroll view brings back only the caret, so a line below the note would
//! stay under the keyboard while the note is typed in.
//!
//! The state and every field are `pub(crate)` parts that a tree reads and builds from, so
//! another tree over the same state (the Glass one) writes none of them again. The tab bar goes
//! while the soft keyboard is up (`Env::keyboard_inset`), not while a field has the focus: the
//! read-only field brings up no keyboard, so the bar stays for it.

#[cfg(test)]
use std::cell::Cell;

use framebind_core::{
    BuildCx, Capitalize, Dimension, EditBuffer, ElementId, EnterAction, FocusHandle, InputKind,
    LayoutStyle, Memo, Signal, View, memo, signal,
};
use framebind_widgets::{
    ButtonVariant, ColorRole, MIN_TOUCH_DP, SPACE, TypeRole, button, card, column, row,
    scroll_view, search_field, secret_field, text, text_field,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::home::room_below;
use crate::layout::by_layout;
use crate::section::{page_bar, section};
use crate::{Gallery, fields_glass};

/// The empty space above the note, in dp: it puts the note in the lower part of a phone's
/// screen, or below it, where the keyboard opens. The tab bar ends the page, so the note starts
/// under it, and under the keyboard while that is up. (The platform-views twin reads the next
/// line as text.)
const NOTE_DROP_DP: f32 = 360.0 - (MIN_TOUCH_DP + SPACE.s);

/// The email's error when Continue finds no `@` in it: a fixed text, never the email's.
pub(crate) const EMAIL_ERROR: &str = "Enter an email address";

/// What the States card's error field says: a fixed text, never the field's.
pub(crate) const STATE_ERROR: &str = "This field has an error";

/// The text the read-only field starts with, and its only text.
pub(crate) const READ_ONLY_TEXT: &str = "A value to copy";

/// The page's state, made in its scope (so popping the page drops the buffers, and the
/// password's is wiped).
#[derive(Clone, Copy, Debug)]
pub(crate) struct FieldsState {
    pub(crate) name: Signal<EditBuffer>,
    pub(crate) email: Signal<EditBuffer>,
    pub(crate) password: Signal<EditBuffer>,
    pub(crate) note: Signal<EditBuffer>,
    /// The one-time code, a secret.
    pub(crate) code: Signal<EditBuffer>,
    pub(crate) nickname: Signal<EditBuffer>,
    /// Whether the nickname field is enabled, which its button switches.
    pub(crate) nickname_on: Signal<bool>,
    /// The read-only field's text, which no edit changes.
    pub(crate) read_only: Signal<EditBuffer>,
    /// The disabled field's text; it never changes.
    pub(crate) disabled: Signal<EditBuffer>,
    /// Whether the disabled field is enabled: it never is.
    pub(crate) disabled_on: Signal<bool>,
    /// The error field's text.
    pub(crate) error_text: Signal<EditBuffer>,
    /// The search field's text.
    pub(crate) search: Signal<EditBuffer>,
    /// The email's error, set and cleared by Continue.
    pub(crate) email_error: Signal<Option<&'static str>>,
    /// Whether the email and the password are both filled in: Continue's enabled value.
    filled: Memo<bool>,
    email_focus: FocusHandle,
    password_focus: FocusHandle,
    echo: Signal<Echo>,
}

/// What the echo line shows, written by the fields' `on_change`. The password has no
/// `on_change`, so nothing of it, not even its length, can reach the line.
#[derive(Clone, Debug, Default, PartialEq)]
struct Echo {
    /// Lengths in graphemes.
    name: usize,
    email: usize,
    note: usize,
    email_text: String,
}

#[cfg(test)]
thread_local! {
    /// The state of the Fields page built last, for the tests to drive.
    static PROBE: Cell<Option<FieldsState>> = const { Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn probe() -> Option<FieldsState> {
    PROBE.with(Cell::get)
}

#[cfg(test)]
thread_local! {
    /// How many times this thread built the Fields page's elements.
    static BUILDS: Cell<u32> = const { Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn builds() -> u32 {
    BUILDS.with(Cell::get)
}

/// The echo line: each field's length in graphemes, and the email's text.
pub(crate) fn echo_line(s: FieldsState) -> String {
    s.echo.with(|e| {
        format!(
            "name {} · email {} <{}> · note {}",
            e.name, e.email, e.email_text, e.note
        )
    })
}

fn graphemes(s: &str) -> usize {
    s.graphemes(true).count()
}

/// The page as a tab's root: the large title.
pub(crate) fn screen(g: Gallery) -> impl View {
    page(g, false)
}

/// The page pushed from a row: the standard bar with Back.
pub(crate) fn pushed(g: Gallery) -> impl View {
    page(g, true)
}

/// Runs in the screen's own scope, so the state outlives a layout switch.
fn page(g: Gallery, pushed: bool) -> impl View {
    let s = new_state();
    #[cfg(test)]
    PROBE.with(|p| p.set(Some(s)));
    by_layout(
        g,
        move |g| soft_tree(g, s, pushed),
        move |g| fields_glass::tree(g, s, pushed),
    )
}

/// The Soft tree over `s`.
fn soft_tree(g: Gallery, s: FieldsState, pushed: bool) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        #[cfg(test)]
        BUILDS.with(|builds| builds.set(builds.get() + 1));
        column((
            page_bar(g, "Fields", pushed),
            scroll_view((column((
                section(
                    "Account",
                    Some("Next, Next, Done; Continue checks the email"),
                    account_card(g, s),
                ),
                space(NOTE_DROP_DP),
                section("Note", Some("the keyboard opens over it"), note_card(s)),
                section(
                    "States",
                    Some("a code, and a field in each state"),
                    states_card(s),
                ),
                room_below(),
            ))
            .gap(SPACE.m)
            .padding_xy(SPACE.l, 0.0),)),
        ))
        .grow(1.0)
        .build(cx)
    }
}

/// The page's state, every buffer empty but the read-only field's.
fn new_state() -> FieldsState {
    let (email, password) = (
        signal(EditBuffer::new("")),
        signal(EditBuffer::new_secret()),
    );
    FieldsState {
        name: signal(EditBuffer::new("")),
        email,
        password,
        note: signal(EditBuffer::new("")),
        code: signal(EditBuffer::new_secret()),
        nickname: signal(EditBuffer::new("")),
        nickname_on: signal(true),
        read_only: signal(EditBuffer::new(READ_ONLY_TEXT)),
        disabled: signal(EditBuffer::new("")),
        disabled_on: signal(false),
        error_text: signal(EditBuffer::new("")),
        search: signal(EditBuffer::new("")),
        email_error: signal(None),
        filled: both_filled(email, password),
        email_focus: FocusHandle::new(),
        password_focus: FocusHandle::new(),
        echo: signal(Echo::default()),
    }
}

/// Whether `email` and `password` both hold text. Of each buffer it reads only whether its
/// text is empty (the byte length behind `str::is_empty`), so nothing of the password, not
/// even its length, leaves the memo: only this one bool does.
fn both_filled(email: Signal<EditBuffer>, password: Signal<EditBuffer>) -> Memo<bool> {
    memo(move || {
        let email_filled = email.with(|b| !b.text().is_empty());
        let password_filled = password.with(|b| !b.text().is_empty());
        email_filled && password_filled
    })
}

/// Name, Email, Password and Continue.
fn account_card(g: Gallery, s: FieldsState) -> impl View {
    card((
        name_field(s),
        email_field(s),
        password_field(g, s),
        row((continue_button(g, s),)),
    ))
    .gap(SPACE.s)
}

/// The name: words capitalised, Next moves to the email.
pub(crate) fn name_field(s: FieldsState) -> impl View {
    let (echo, email_focus) = (s.echo, s.email_focus);
    text_field(s.name)
        .placeholder("Name")
        .capitalize(Capitalize::Words)
        .on_enter(EnterAction::Next, move || email_focus.focus())
        .on_change(move |t| echo.update(|e| e.name = graphemes(t)))
}

/// The email: Next moves to the password, and Continue's error shows under it.
pub(crate) fn email_field(s: FieldsState) -> impl View {
    let (echo, password_focus, error) = (s.echo, s.password_focus, s.email_error);
    text_field(s.email)
        .placeholder("Email")
        .kind(InputKind::Email)
        .focus_handle(&s.email_focus)
        .error(move || error.get().map(str::to_owned))
        .on_enter(EnterAction::Next, move || password_focus.focus())
        .on_change(move |t| {
            echo.update(|e| {
                e.email = graphemes(t);
                t.clone_into(&mut e.email_text);
            });
        })
}

/// The password. It has no `on_change`, so nothing of it reaches the echo line. Done gives the
/// focus up, which closes the keyboard; the password then has no caret.
pub(crate) fn password_field(g: Gallery, s: FieldsState) -> impl View {
    let focus = g.env.focus;
    secret_field(s.password)
        .placeholder("Password")
        .focus_handle(&s.password_focus)
        .on_enter(EnterAction::Done, move || focus.set(None))
}

/// Continue: enabled while the email and the password are filled in. An email without `@`
/// gets [`EMAIL_ERROR`] and the focus; a good one clears the error and gives the focus up.
/// It reads the email only, never the password.
pub(crate) fn continue_button(g: Gallery, s: FieldsState) -> impl View {
    let (email, error, email_focus, focus) = (s.email, s.email_error, s.email_focus, g.env.focus);
    button("Continue").enabled(s.filled).on_tap(move || {
        if email.with(|b| b.text().contains('@')) {
            error.set(None);
            focus.set(None);
        } else {
            error.set(Some(EMAIL_ERROR));
            email_focus.focus();
        }
    })
}

/// The echo line, then a note of 3 to 8 lines (then it scrolls).
fn note_card(s: FieldsState) -> impl View {
    card((echo_text(s), note_field(s))).gap(SPACE.s)
}

/// The line that echoes what the fields' `on_change` wrote.
pub(crate) fn echo_text(s: FieldsState) -> impl View {
    text(move || echo_line(s))
        .style(TypeRole::Caption)
        .color(ColorRole::OnSurfaceMuted)
}

/// The note: 3 lines, growing to 8.
pub(crate) fn note_field(s: FieldsState) -> impl View {
    let echo = s.echo;
    text_field(s.note)
        .placeholder("Note")
        .multiline(3, Some(8))
        .on_change(move |t| echo.update(|e| e.note = graphemes(t)))
}

/// The field states: a one-time code, a nickname that its button disables, then the read-only
/// field, the disabled one, the one with an error and a search field.
fn states_card(s: FieldsState) -> impl View {
    card((
        code_field(s),
        nickname_field(s),
        row((disable_button(s),)),
        read_only_field(s),
        disabled_field(s),
        error_field(s),
        search(s),
    ))
    .gap(SPACE.s)
}

/// A one-time code: a secret field that names its eye "Show code" and never copies.
pub(crate) fn code_field(s: FieldsState) -> impl View {
    secret_field(s.code)
        .placeholder("Code")
        .reveal_label("Show code")
        .allow_copy(false)
}

/// A nickname that [`disable_button`] disables and enables again.
pub(crate) fn nickname_field(s: FieldsState) -> impl View {
    text_field(s.nickname)
        .placeholder("Nickname")
        .enabled(s.nickname_on)
}

/// The button that switches the nickname field off and on.
pub(crate) fn disable_button(s: FieldsState) -> impl View {
    let on = s.nickname_on;
    button(move || if on.get() { "Disable" } else { "Enable" }.to_owned())
        .variant(ButtonVariant::Tonal)
        .on_tap(move || on.set(!on.get_untracked()))
}

/// A field that shows its text and takes no edit. It brings up no keyboard, so the tab bar stays
/// while it has the focus.
pub(crate) fn read_only_field(s: FieldsState) -> impl View {
    text_field(s.read_only)
        .placeholder("Read only")
        .read_only(|| true)
}

/// A field that is always disabled.
pub(crate) fn disabled_field(s: FieldsState) -> impl View {
    text_field(s.disabled)
        .placeholder("Disabled")
        .enabled(s.disabled_on)
}

/// A field that always shows [`STATE_ERROR`].
pub(crate) fn error_field(s: FieldsState) -> impl View {
    text_field(s.error_text)
        .placeholder("Error")
        .error(|| Some(STATE_ERROR.to_owned()))
}

/// A search field, with its clear button.
pub(crate) fn search(s: FieldsState) -> impl View {
    search_field(s.search)
}

/// Empty space `dp` tall.
fn space(dp: f32) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let e = cx.element();
        cx.bind_layout(e, move || LayoutStyle {
            height: Dimension::Dp(dp),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        e
    }
}
