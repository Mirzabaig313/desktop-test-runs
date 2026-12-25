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
//! The States card's filters are options of the field (`accept` and `max_chars`), so no
//! `on_change` fixes the text afterwards: the code takes digits only and six at most, a plain
//! "Digits" field digits only (the keyboard shows letters, so a filtered letter is seen), and
//! the nickname twenty characters with a counter under it. A fourth card, "Keys", holds a box
//! that is a slider to a screen reader and takes the arrow keys through `BuildCx::on_key` and
//! `BuildCx::on_adjust`.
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
    Adjust, Align, BuildCx, Capitalize, Dimension, Edges, EditBuffer, ElementId, EnterAction,
    FocusHandle, InputKind, Key, KeyEvent, LayoutStyle, Memo, RangeValue, Role, Semantics, Signal,
    View, Visual, memo, signal,
};
use framebind_widgets::{
    ButtonVariant, ColorRole, MIN_TOUCH_DP, RADIUS, SPACE, TypeRole, button, caption, card, column,
    row, scroll_view, search_field, secret_field, text, text_field, theme_source,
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

/// How many digits the one-time code takes.
const CODE_DIGITS: usize = 6;

/// How many characters the nickname takes.
const MAX_NICKNAME_CHARS: usize = 20;

/// The Keys card's number at the start, and its lowest and highest value.
pub(crate) const NUMBER_START: i32 = 5;
pub(crate) const MIN_NUMBER: i32 = 0;
pub(crate) const MAX_NUMBER: i32 = 10;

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
    /// The plain field that takes digits only.
    pub(crate) digits: Signal<EditBuffer>,
    /// The nickname's length in graphemes, for its counter.
    nickname_len: Memo<usize>,
    /// The Keys card's number.
    pub(crate) number: Signal<i32>,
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
                section("Keys", None, keys_card(s)),
                room_below(),
            ))
            .gap(SPACE.m)
            .padding_xy(SPACE.l, 0.0),))
            .under_bars(),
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
    let nickname = signal(EditBuffer::new(""));
    FieldsState {
        name: signal(EditBuffer::new("")),
        email,
        password,
        note: signal(EditBuffer::new("")),
        code: signal(EditBuffer::new_secret()),
        digits: signal(EditBuffer::new("")),
        nickname,
        nickname_on: signal(true),
        read_only: signal(EditBuffer::new(READ_ONLY_TEXT)),
        disabled: signal(EditBuffer::new("")),
        disabled_on: signal(false),
        error_text: signal(EditBuffer::new("")),
        search: signal(EditBuffer::new("")),
        email_error: signal(None),
        filled: both_filled(email, password),
        nickname_len: memo(move || nickname.with(|b| graphemes(b.text()))),
        number: signal(NUMBER_START),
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
        digits_field(s),
        nickname_field(s),
        nickname_counter(s),
        row((disable_button(s),)),
        read_only_field(s),
        disabled_field(s),
        error_field(s),
        search(s),
    ))
    .gap(SPACE.s)
}

/// A one-time code: a secret field that takes [`CODE_DIGITS`] digits and no more, names its eye
/// "Show code" and never copies.
pub(crate) fn code_field(s: FieldsState) -> impl View {
    secret_field(s.code)
        .placeholder("Code")
        .reveal_label("Show code")
        .allow_copy(false)
        .accept(|c| c.is_ascii_digit())
        .max_chars(CODE_DIGITS)
}

/// A nickname of at most [`MAX_NICKNAME_CHARS`] characters that [`disable_button`] disables and
/// enables again.
pub(crate) fn nickname_field(s: FieldsState) -> impl View {
    text_field(s.nickname)
        .placeholder("Nickname")
        .max_chars(MAX_NICKNAME_CHARS)
        .enabled(s.nickname_on)
}

/// The line under the nickname: how many of its characters are used, as "12 / 20".
pub(crate) fn nickname_counter(s: FieldsState) -> impl View {
    let used = s.nickname_len;
    text(move || format!("{} / {MAX_NICKNAME_CHARS}", used.get()))
        .style(TypeRole::Caption)
        .color(ColorRole::OnSurfaceMuted)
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

/// A plain field that takes digits only, with the keyboard's letters: a letter typed is seen
/// refused.
pub(crate) fn digits_field(s: FieldsState) -> impl View {
    text_field(s.digits)
        .placeholder("Digits")
        .accept(|c| c.is_ascii_digit())
}

/// A search field, with its clear button.
pub(crate) fn search(s: FieldsState) -> impl View {
    search_field(s.search)
}

/// The Keys card: a line that says what to do, and the box that takes the arrow keys.
fn keys_card(s: FieldsState) -> impl View {
    card((keys_hint(), keys_box(s))).gap(SPACE.s)
}

/// The line over the Keys box.
pub(crate) fn keys_hint() -> impl View {
    caption("Tab to the box, then press the arrow keys. Tab leaves it")
}

/// A box that shows [`FieldsState::number`], between [`MIN_NUMBER`] and [`MAX_NUMBER`]. To a
/// screen reader it is a slider named "Number" with that range and a step of 1 (`on_adjust`:
/// increment, decrement and set value). The claim `on_key` is there to show a custom widget's
/// keys: it takes Up and Down, and Left and Right adjust as on any slider. Tab is never
/// claimed, so it leaves the box, and any other key is not taken. A tap does not focus it.
pub(crate) fn keys_box(s: FieldsState) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let number = s.number;
        let source = theme_source(cx);
        let over = signal(false);
        let e = cx.element();
        let shown = text(move || number.get().to_string())
            .style(TypeRole::Headline)
            .build(cx);
        cx.set_children(e, &[shown]);
        cx.bind_layout(e, || LayoutStyle {
            padding: Edges::all(SPACE.l),
            align_items: Align::Center,
            ..LayoutStyle::default()
        });
        cx.bind_visual(e, move || {
            let theme = source.get();
            let (colors, controls) = (theme.colors, theme.controls);
            Visual::default()
                .background(if over.get() {
                    colors.hover
                } else {
                    colors.fill
                })
                .radii([RADIUS.m; 4])
                .focus_ring(colors.focus)
                .focus_ring_width(controls.focus_ring_width)
                .focus_ring_offset(controls.focus_ring_offset)
                .focus_ring_gap(controls.focus_ring_gap.then_some(colors.surface))
        });
        cx.on_hover_change(e, move |pointer_over| over.set(pointer_over));
        cx.on_key(e, move |event| claim_vertical(number, event));
        cx.on_adjust(e, move |adjust| adjust_number(number, adjust));
        cx.bind_semantics(e, move || {
            let now = number.get();
            Semantics {
                role: Role::Slider,
                label: Some("Number".to_owned()),
                value: Some(now.to_string()),
                range: Some(
                    RangeValue::new(now as f32, MIN_NUMBER as f32, MAX_NUMBER as f32)
                        .with_step(1.0),
                ),
                ..Semantics::default()
            }
        });
        cx.bind_semantics(shown, || Semantics {
            hidden: true,
            ..Semantics::default()
        });
        e
    }
}

/// Moves `number` by `by` and holds it in its range.
fn step_number(number: Signal<i32>, by: i32) {
    number.update(|n| *n = (*n + by).clamp(MIN_NUMBER, MAX_NUMBER));
}

/// The claim: Up and Down step the number, and say so even at an end of the range, so the focus
/// stays on the box. Any other key is not taken.
fn claim_vertical(number: Signal<i32>, event: KeyEvent) -> bool {
    match event.key {
        Key::Up => step_number(number, 1),
        Key::Down => step_number(number, -1),
        _ => return false,
    }
    true
}

/// What a screen reader's increment, decrement and set value, and the keys the claim leaves,
/// do to `number`.
fn adjust_number(number: Signal<i32>, adjust: Adjust) {
    match adjust {
        Adjust::Increment => step_number(number, 1),
        Adjust::Decrement => step_number(number, -1),
        // The core clamps into the range, and the value is whole at the step of 1.
        Adjust::Set(value) => number.set((value.round() as i32).clamp(MIN_NUMBER, MAX_NUMBER)),
        // `Adjust` is `#[non_exhaustive]`.
        _ => {}
    }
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
