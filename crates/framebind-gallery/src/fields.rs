//! The Fields page: a sign-in form, a note, what a capture of the screen hides, a field in each
//! state, and a custom widget that takes the arrow keys.
//!
//! [`FieldsState`] is made once in the page's scope. The Soft tree here and the Glass tree in
//! `fields_glass.rs` are built from the same field functions over it, so a layout switch keeps
//! every text.

#[cfg(test)]
use std::cell::Cell;

use framebind_core::{
    Adjust, Align, AutofillHint, BuildCx, Capitalize, CaptureHiding, Edges, EditBuffer, ElementId,
    EnterAction, FocusHandle, InputKind, Key, KeyEvent, LayoutStyle, Memo, RangeValue, Role,
    Semantics, Signal, View, Visual, memo, signal,
};
use framebind_widgets::{
    ButtonVariant, ColorRole, MIN_TOUCH_DP, RADIUS, SPACE, TypeRole, button, caption, card, column,
    row, search_field, secret_field, segment, segmented, text, text_field, theme_source,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::home::{room_below, space};
use crate::layout::{by_layout, fixed_bar_page, page_bar, roomy_bar};
use crate::section::section;
use crate::{Gallery, fields_glass, hide_from_readers};

/// Empty space in dp that puts the note low on a phone, where the keyboard opens over it and the
/// page has to scroll its caret into view.
const NOTE_DROP_DP: f32 = 360.0 - (MIN_TOUCH_DP + SPACE.s);

pub(crate) const EMAIL_ERROR: &str = "Enter an email address";

pub(crate) const STATE_ERROR: &str = "This field has an error";

pub(crate) const READ_ONLY_TEXT: &str = "A value to copy";

const CODE_DIGITS: usize = 6;

const MAX_NICKNAME_CHARS: usize = 20;

pub(crate) const NUMBER_START: i32 = 5;
pub(crate) const MIN_NUMBER: i32 = 0;
pub(crate) const MAX_NUMBER: i32 = 10;

/// The page's state. Popping the page drops the buffers, which wipes the password.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FieldsState {
    pub(crate) name: Signal<EditBuffer>,
    pub(crate) email: Signal<EditBuffer>,
    pub(crate) password: Signal<EditBuffer>,
    pub(crate) note: Signal<EditBuffer>,
    pub(crate) code: Signal<EditBuffer>,
    pub(crate) nickname: Signal<EditBuffer>,
    pub(crate) nickname_on: Signal<bool>,
    /// The text never changes.
    pub(crate) read_only: Signal<EditBuffer>,
    pub(crate) disabled: Signal<EditBuffer>,
    /// Always false.
    pub(crate) disabled_on: Signal<bool>,
    pub(crate) error_text: Signal<EditBuffer>,
    pub(crate) search: Signal<EditBuffer>,
    /// Set and cleared by Continue.
    pub(crate) email_error: Signal<Option<&'static str>>,
    /// Whether the email and the password are both filled in.
    filled: Memo<bool>,
    pub(crate) digits: Signal<EditBuffer>,
    /// In graphemes, for the counter.
    nickname_len: Memo<usize>,
    pub(crate) number: Signal<i32>,
    email_focus: FocusHandle,
    password_focus: FocusHandle,
    echo: Signal<Echo>,
}

/// What the echo line shows, written by the fields' `on_change`. The password has no `on_change`,
/// so nothing of it reaches the line, not even its length.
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
    /// The state of the page built last, for the tests to drive.
    static PROBE: Cell<Option<FieldsState>> = const { Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn probe() -> Option<FieldsState> {
    PROBE.with(Cell::get)
}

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

/// The page as a tab's root, with the large title.
pub(crate) fn screen(g: Gallery) -> impl View {
    page(g, false)
}

/// The page pushed over another one, with Back in its bar.
pub(crate) fn pushed(g: Gallery) -> impl View {
    page(g, true)
}

/// The state is made here, in the screen's scope, so it outlives a layout switch.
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

fn soft_tree(g: Gallery, s: FieldsState, pushed: bool) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        #[cfg(test)]
        crate::build_counts::bump(crate::build_counts::Tree::Fields);
        fixed_bar_page(
            roomy_bar(move || page_bar(g, "Fields", pushed)),
            (
                section(
                    "Account",
                    Some("Next, Next, Done; Continue checks the email"),
                    account_card(g, s),
                ),
                space(NOTE_DROP_DP),
                section("Note", Some("the keyboard opens over it"), note_card(s)),
                section(
                    "Screen capture",
                    Some("what an iPhone hides then"),
                    card((capture_choice(g),)),
                ),
                section(
                    "States",
                    Some("a code, and a field in each state"),
                    states_card(s),
                ),
                section("Keys", None, keys_card(s)),
                room_below(),
            ),
            None,
        )
        .build(cx)
    }
}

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

/// Reads only whether the password is empty, so neither its text nor its length leaves the memo.
fn both_filled(email: Signal<EditBuffer>, password: Signal<EditBuffer>) -> Memo<bool> {
    memo(move || {
        let email_filled = email.with(|b| !b.text().is_empty());
        let password_filled = password.with(|b| !b.text().is_empty());
        email_filled && password_filled
    })
}

fn account_card(g: Gallery, s: FieldsState) -> impl View {
    card((
        name_field(s),
        email_field(s),
        password_field(g, s),
        row((continue_button(g, s),)),
    ))
    .gap(SPACE.s)
}

pub(crate) fn name_field(s: FieldsState) -> impl View {
    let (echo, email_focus) = (s.echo, s.email_focus);
    text_field(s.name)
        .placeholder("Name")
        .capitalize(Capitalize::Words)
        .on_enter(EnterAction::Next, move || email_focus.focus())
        .on_change(move |t| echo.update(|e| e.name = graphemes(t)))
}

/// The user signs in with the email, so the password manager gets it as the user name.
pub(crate) fn email_field(s: FieldsState) -> impl View {
    let (echo, password_focus, error) = (s.echo, s.password_focus, s.email_error);
    text_field(s.email)
        .placeholder("Email")
        .kind(InputKind::Email)
        .autofill(AutofillHint::Username)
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

/// No `on_change`, so nothing of the password reaches the echo line. Done closes the keyboard.
pub(crate) fn password_field(g: Gallery, s: FieldsState) -> impl View {
    let focus = g.env.focus;
    secret_field(s.password)
        .placeholder("Password")
        .autofill(AutofillHint::Password)
        .focus_handle(&s.password_focus)
        .on_enter(EnterAction::Done, move || focus.set(None))
}

/// Checks that the email has an `@`: shows [`EMAIL_ERROR`] and focuses the field when it has none.
/// Never reads the password.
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

fn note_card(s: FieldsState) -> impl View {
    card((echo_text(s), note_field(s))).gap(SPACE.s)
}

pub(crate) fn echo_text(s: FieldsState) -> impl View {
    text(move || echo_line(s))
        .style(TypeRole::Caption)
        .color(ColorRole::OnSurfaceMuted)
}

/// 3 lines, growing to 8.
pub(crate) fn note_field(s: FieldsState) -> impl View {
    let echo = s.echo;
    text_field(s.note)
        .placeholder("Note")
        .multiline(3, Some(8))
        .on_change(move |t| echo.update(|e| e.note = graphemes(t)))
}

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

/// A one-time code of [`CODE_DIGITS`] digits: a secret field that cannot be copied.
pub(crate) fn code_field(s: FieldsState) -> impl View {
    secret_field(s.code)
        .placeholder("Code")
        .autofill(AutofillHint::OneTimeCode)
        .reveal_label("Show code")
        .allow_copy(false)
        .accept(|c| c.is_ascii_digit())
        .max_chars(CODE_DIGITS)
}

pub(crate) fn nickname_field(s: FieldsState) -> impl View {
    text_field(s.nickname)
        .placeholder("Nickname")
        .max_chars(MAX_NICKNAME_CHARS)
        .enabled(s.nickname_on)
}

/// The nickname's length, as "12 / 20".
pub(crate) fn nickname_counter(s: FieldsState) -> impl View {
    let used = s.nickname_len;
    text(move || format!("{} / {MAX_NICKNAME_CHARS}", used.get()))
        .style(TypeRole::Caption)
        .color(ColorRole::OnSurfaceMuted)
}

pub(crate) fn disable_button(s: FieldsState) -> impl View {
    let on = s.nickname_on;
    button(move || if on.get() { "Disable" } else { "Enable" }.to_owned())
        .variant(ButtonVariant::Tonal)
        .on_tap(move || on.set(!on.get_untracked()))
}

pub(crate) fn read_only_field(s: FieldsState) -> impl View {
    text_field(s.read_only)
        .placeholder("Read only")
        .read_only(|| true)
}

pub(crate) fn disabled_field(s: FieldsState) -> impl View {
    text_field(s.disabled)
        .placeholder("Disabled")
        .enabled(s.disabled_on)
}

pub(crate) fn error_field(s: FieldsState) -> impl View {
    text_field(s.error_text)
        .placeholder("Error")
        .error(|| Some(STATE_ERROR.to_owned()))
}

/// Takes digits only. The keyboard keeps its letters, so a letter typed is seen to be refused.
pub(crate) fn digits_field(s: FieldsState) -> impl View {
    text_field(s.digits)
        .placeholder("Digits")
        .accept(|c| c.is_ascii_digit())
}

pub(crate) fn search(s: FieldsState) -> impl View {
    search_field(s.search)
}

fn keys_card(s: FieldsState) -> impl View {
    card((keys_hint(), keys_box(s))).gap(SPACE.s)
}

pub(crate) fn keys_hint() -> impl View {
    caption("Tab to the box, then press the arrow keys. Tab leaves it")
}

/// A number to change with the arrow keys. To a screen reader it is a slider.
///
/// `on_key` claims Up and Down. Left and Right arrive as `on_adjust`, as on any slider, and Tab
/// leaves the box.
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
        hide_from_readers(cx, shown);
        e
    }
}

/// In the order of the control.
const CAPTURE_CHOICES: [(CaptureHiding, &str); 3] = [
    (CaptureHiding::Secrets, "Secrets"),
    (CaptureHiding::App, "Whole app"),
    (CaptureHiding::Nothing, "Nothing"),
];

/// Chooses what a capture of the screen hides. It lasts for this run of the gallery.
pub(crate) fn capture_choice(g: Gallery) -> impl View {
    let choice = g.env.hide_in_capture;
    column((
        segmented(CAPTURE_CHOICES.map(|(_, name)| segment(name)))
            .selected(move || {
                let now = choice.get();
                CAPTURE_CHOICES
                    .iter()
                    .position(|(c, _)| *c == now)
                    .unwrap_or(0)
            })
            .on_change(move |index| {
                if let Some((hiding, _)) = CAPTURE_CHOICES.get(index) {
                    choice.set(*hiding);
                }
            })
            .label("Hidden while the screen is recorded or shared"),
        caption(move || capture_words(g).to_owned()),
    ))
    .gap(SPACE.s)
}

fn capture_words(g: Gallery) -> &'static str {
    match g.env.hide_in_capture.get() {
        CaptureHiding::App => {
            "Hides the whole app under a cover while the screen is recorded or shared"
        }
        CaptureHiding::Nothing if g.env.secrets_hidden.get() => {
            "The secrets stay hidden until this recording or call has ended"
        }
        CaptureHiding::Nothing => {
            "Hides nothing: a password that you reveal is in the recording. Android and Windows keep the \
             window out of it all the same"
        }
        // `CaptureHiding` is `#[non_exhaustive]`.
        _ => "Hides passwords and codes while the screen is recorded or shared. The rest shows",
    }
}

fn step_number(number: Signal<i32>, by: i32) {
    number.update(|n| *n = (*n + by).clamp(MIN_NUMBER, MAX_NUMBER));
}

/// True at an end of the range too, so the arrow does not move the focus.
fn claim_vertical(number: Signal<i32>, event: KeyEvent) -> bool {
    match event.key {
        Key::Up => step_number(number, 1),
        Key::Down => step_number(number, -1),
        _ => return false,
    }
    true
}

fn adjust_number(number: Signal<i32>, adjust: Adjust) {
    match adjust {
        Adjust::Increment => step_number(number, 1),
        Adjust::Decrement => step_number(number, -1),
        Adjust::Set(value) => number.set((value.round() as i32).clamp(MIN_NUMBER, MAX_NUMBER)),
        _ => {}
    }
}
