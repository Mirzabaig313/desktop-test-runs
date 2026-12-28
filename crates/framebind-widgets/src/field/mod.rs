//! Text fields: [`text_field`] and [`secret_field`].
//!
//! A field is a box, which takes the focus and the [`text_input`](BuildCx::text_input), around a
//! clipping viewport with the text and its placeholder. The text scrolls inside the viewport by a
//! paint transform, so following the caret needs no layout. The handles and the selection menu are
//! on-top children of the box.

mod autofill;
mod caret;
mod enabled;
mod error;
mod eye;
mod focus;
pub(crate) mod geometry;
pub(crate) mod input;
mod layout;
mod menu;
mod read_only;
mod slots;
mod touch;

use std::rc::Rc;

use framebind_core::{
    AutofillHint, BuildCx, Capitalize, EditBuffer, Editable, ElementId, EnabledValue, EnterAction,
    Env, FocusHandle, InputKind, LayoutFrame, Memo, Semantics, Signal, View, memo, signal, untrack,
};

use crate::look::{ThemeSource, theme_source};
use crate::text_value::TextValue;
use crate::theme::TypeRole;

use autofill::filled_mark;
use caret::{attach_editable, keep_blinking};
use enabled::give_up_focus_while_disabled;
pub(crate) use enabled::is_enabled;
use error::{ErrorLine, build_error_line};
use eye::{Blocked, build_eye};
use geometry::{TextPlace, follow_caret, size_viewport};
use input::{connect_text_input, notify_changes, set_filter};
use layout::{build_cursor_cover, fill_viewport, style_box};
use menu::{Controls, Touch};
use read_only::is_read_only;
use slots::{Slots, build_clear, build_leading};
use touch::{handle_touches, hide_controls};

/// In dp.
const CARET_WIDTH: f32 = 2.0;
/// How far inside the text area a one-line field keeps its caret, in dp.
const CARET_INSET: f32 = 8.0;
/// How long the caret is on, and then off. Android's value.
const BLINK_MS: u32 = 500;
/// The selection's alpha over the accent.
const SELECTION_ALPHA: u8 = 0x55;

type ChangeHandler = Box<dyn FnMut(&str)>;
type Reader = Rc<dyn Fn() -> String>;
type ErrorMessage = Box<dyn Fn() -> Option<String>>;
type ReadOnlyValue = Box<dyn Fn() -> bool>;
type AcceptChar = Box<dyn Fn(char) -> bool>;

/// A text field: see [`text_field`] and [`secret_field`].
#[must_use]
pub struct TextField {
    buffer: Signal<EditBuffer>,
    secret: bool,
    placeholder: Option<TextValue>,
    /// `(min, max)` lines for a multiline field.
    lines: Option<(u32, Option<u32>)>,
    kind: InputKind,
    /// `None` is sentences for plain text and nothing for the other kinds.
    capitalize: Option<Capitalize>,
    action: Option<(EnterAction, Box<dyn FnMut()>)>,
    on_change: Option<ChangeHandler>,
    error: Option<ErrorMessage>,
    enabled: Option<EnabledValue>,
    read_only: Option<ReadOnlyValue>,
    focus_handle: Option<FocusHandle>,
    /// `None` is "Show password".
    reveal_label: Option<TextValue>,
    /// The eye's words while the secret is masked and while it shows. `None` is "Show" and "Hide".
    reveal_text: Option<(TextValue, TextValue)>,
    /// `None` disables the eye during a capture, without a reason.
    reveal_blocked: Option<TextValue>,
    copy_allowed: bool,
    /// What a search field adds.
    slots: Option<Slots>,
    accept: Option<AcceptChar>,
    max_chars: Option<usize>,
    autofill: Option<AutofillHint>,
}

/// A one-line text field over `buffer`.
///
/// It is as tall as the look's `Controls::control_height`. [`TextField::multiline`] makes it wrap
/// and grow. Without that the text scrolls sideways, and a line break that is typed or pasted
/// becomes a space.
///
/// - **Touch:** a tap sets the caret, and a tap on the focused field also brings the keyboard back.
///   A double tap or a long press selects a word and shows a menu with Cut, Copy, Paste and Select
///   all. Handles move the caret and the ends of the selection.
/// - **Mouse:** a click sets the caret. A right click opens the menu at the pointer. There are no
///   handles.
/// - **Keyboard:** Tab moves the focus in and out, and the context-menu key opens the menu. The
///   usual shortcuts for the clipboard and for Select all work.
/// - **Focus:** the border shows it, not a focus ring. In a window that does not have the keyboard
///   ([`Env::window_active`](framebind_core::Env::window_active),
///   [`Env::window_focused`](framebind_core::Env::window_focused)) the caret is hidden.
/// - **Screen readers:** a text input with the [placeholder](TextField::placeholder) as its name
///   and hint. A visible label from [`labelled`](crate::labelled) does not name the field.
///
/// Inside a [`scroll_view`](crate::scroll_view) the caret stays in view above the keyboard.
///
/// A buffer from [`EditBuffer::new_secret`] makes this a [`secret_field`]. A buffer that turns
/// secret later is masked from then on, but has no eye to show it.
///
/// ```
/// use framebind_core::{EditBuffer, EnterAction, InputKind, View, signal};
/// use framebind_widgets::{labelled, text_field};
///
/// fn app() -> impl View {
///     let email = signal(EditBuffer::new(""));
///     let sent = signal(false);
///     labelled(
///         "Email",
///         text_field(email)
///             .placeholder("Email address")
///             .kind(InputKind::Email)
///             .error(move || {
///                 let missing = sent.get() && email.with(|e| e.text().is_empty());
///                 missing.then(|| "Type your email address".to_owned())
///             })
///             .on_enter(EnterAction::Send, move || sent.set(true)),
///     )
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn text_field(buffer: Signal<EditBuffer>) -> TextField {
    TextField {
        buffer,
        secret: false,
        placeholder: None,
        lines: None,
        kind: InputKind::Text,
        capitalize: None,
        action: None,
        on_change: None,
        error: None,
        enabled: None,
        read_only: None,
        focus_handle: None,
        reveal_label: None,
        reveal_text: None,
        reveal_blocked: None,
        copy_allowed: true,
        slots: None,
        accept: None,
        max_chars: None,
        autofill: None,
    }
}

/// A one-line password field over `buffer`, masked with one bullet per character. The button at its
/// end, the eye, shows and hides the secret.
///
/// Make the buffer with [`EditBuffer::new_secret`], which wipes its bytes. A plain buffer turns
/// secret only when the field first takes the keyboard, or when a line break in it is replaced.
///
/// A masked secret cannot be copied. A shown one is copied as sensitive, where the platform allows
/// it, and clears from the clipboard after 60 s. A secret can never be cut. A double tap or a long
/// press on a masked secret selects all of it, as a word would show where the spaces are.
///
/// A shown secret is masked again when the focus leaves the field, on a press outside it, when the
/// app goes to the background, and when the screen starts to be recorded, mirrored or shared on a
/// platform that reports it ([`Env::secrets_hidden`](framebind_core::Env::secrets_hidden)). During
/// such a capture the eye shows nothing, and [`TextField::reveal_blocked_text`] can say why.
///
/// The bullets show how many characters there are. Screen readers read a masked secret as bullets
/// only, and the eye as a toggle button with the name "Show password"
/// ([`TextField::reveal_label`]).
///
/// ```
/// use framebind_core::{AutofillHint, EditBuffer, View, signal};
/// use framebind_widgets::{labelled, secret_field};
///
/// fn app() -> impl View {
///     // A buffer that wipes itself, and never shows its text in `Debug`.
///     let password = signal(EditBuffer::new_secret());
///     labelled(
///         "Password",
///         secret_field(password)
///             .placeholder("Password")
///             .autofill(AutofillHint::Password),
///     )
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn secret_field(buffer: Signal<EditBuffer>) -> TextField {
    TextField {
        secret: true,
        ..text_field(buffer)
    }
}

impl TextField {
    /// The text shown while the field is empty. It is also the field's name for screen readers. A
    /// closure follows the signals it reads.
    pub fn placeholder(mut self, s: impl Into<TextValue>) -> Self {
        self.placeholder = Some(s.into());
        self
    }

    /// Lets the text wrap and Enter type a line break. The field grows with its text from
    /// `min_lines` (at least 1) to `max_lines`, or without a limit for `None`, and then scrolls.
    pub fn multiline(mut self, min_lines: u32, max_lines: Option<u32>) -> Self {
        let min = min_lines.max(1);
        self.lines = Some((min, max_lines.map(|m| m.max(min))));
        self
    }

    /// The keyboard to ask for: `Email`, `Url`, `Number` or `Text`, the default. `Secret` and
    /// `Multiline` are ignored: use [`secret_field`] and [`TextField::multiline`]. A secret always
    /// gets a password keyboard.
    pub fn kind(mut self, k: InputKind) -> Self {
        debug_assert!(
            !matches!(k, InputKind::Secret { .. } | InputKind::Multiline),
            "use secret_field or multiline"
        );
        if !matches!(k, InputKind::Secret { .. } | InputKind::Multiline) {
            self.kind = k;
        }
        self
    }

    /// The capitals that the keyboard offers. By default sentences for plain text and none for the
    /// other kinds. Never any for a secret. Android ignores it for emails, URLs and numbers.
    pub fn capitalize(mut self, c: Capitalize) -> Self {
        self.capitalize = Some(c);
        self
    }

    /// Labels the keyboard's Enter key `a` and calls `f` when it is pressed. In a multiline field
    /// Enter types a line break instead.
    pub fn on_enter(mut self, a: EnterAction, f: impl FnMut() + 'static) -> Self {
        self.action = Some((a, Box::new(f)));
        self
    }

    /// Called with the text after each change of it, but not of the selection. `f` may read and
    /// change the buffer: a change calls it again. It gets a copy, which is wiped afterwards for a
    /// secret.
    pub fn on_change(mut self, f: impl FnMut(&str) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }
}

/// `f` of the buffer (tracked), or the default once the buffer is gone. A field can outlive a
/// buffer made in a scope that is disposed first, and must not panic then.
pub(crate) fn read<R: Default>(b: Signal<EditBuffer>, f: impl FnOnce(&EditBuffer) -> R) -> R {
    b.try_with(f).unwrap_or_default()
}

/// Changes the buffer, unless it is gone (see [`read`]).
pub(crate) fn edit(b: Signal<EditBuffer>, f: impl FnOnce(&mut EditBuffer)) {
    b.try_update(f);
}

/// What the steps of the build share.
#[derive(Clone, Copy)]
struct Parts {
    /// Takes the focus and the text input.
    field: ElementId,
    /// Clips the text and the placeholder.
    viewport: ElementId,
    text: ElementId,
    buffer: Signal<EditBuffer>,
    /// Whether it was built as a secret's field, and so has the eye. A buffer can turn secret
    /// later: ask [`Parts::is_masked`] before text shows.
    secret: bool,
    multiline: bool,
    env: Env,
    source: ThemeSource,
    focus: Signal<Option<ElementId>>,
    font_scale: Signal<f32>,
    revealed: Signal<bool>,
    /// The "on" half of the blink. False while the caret is hidden in a window without the
    /// keyboard.
    blink_on: Signal<bool>,
    /// In dp, sideways in one line and down in several.
    scroll: Signal<f32>,
    focused: Memo<bool>,
    empty: Memo<bool>,
    /// For a field with an [error](TextField::error).
    error_line: Option<ErrorLine>,
    /// The box keeps the eye's width free at its end.
    eye_frame: Option<Signal<LayoutFrame>>,
    enabled: Option<EnabledValue>,
    read_only: Option<Memo<bool>>,
    copy_allowed: bool,
    /// Whether autofill filled the field ([`TextField::autofill`]).
    filled: Option<Memo<bool>>,
    search: bool,
}

impl Parts {
    /// Whether the text shows as bullets (tracked).
    fn is_masked(self) -> bool {
        is_masked(self.buffer, self.secret, self.revealed)
    }
}

/// Whether a field over `buffer` shows bullets (tracked). Only a field built for a secret has an
/// eye that can set `revealed`.
fn is_masked(buffer: Signal<EditBuffer>, secret: bool, revealed: Signal<bool>) -> bool {
    if secret {
        !revealed.get()
    } else {
        read(buffer, EditBuffer::is_secret)
    }
}

fn create_parts(
    cx: &mut BuildCx,
    buffer: Signal<EditBuffer>,
    secret: bool,
    multiline: bool,
) -> Parts {
    let env = cx.env();
    let (focus, font_scale) = (env.focus, env.font_scale);
    let source = theme_source(cx);

    let field = cx.element();
    let viewport = cx.element();
    let body = move || {
        let theme = source.get();
        let style = theme.type_scale.get(TypeRole::Body);
        (style.text_style(), theme.colors.on_surface)
    };
    let text = cx.text(String::new, body);
    let revealed = signal(false);
    let blink_on = signal(true);
    let scroll = signal(0.0_f32);
    let focused = memo(move || focus.get() == Some(field));
    let empty = memo(move || read(buffer, |b| b.text().is_empty()));
    Parts {
        field,
        viewport,
        text,
        buffer,
        secret,
        multiline,
        env,
        source,
        focus,
        font_scale,
        revealed,
        blink_on,
        scroll,
        focused,
        empty,
        error_line: None,
        eye_frame: None,
        enabled: None,
        read_only: None,
        copy_allowed: true,
        filled: None,
        search: false,
    }
}

/// The box's name, its error and whether it is disabled, for screen readers.
fn name_box(
    cx: &mut BuildCx,
    p: Parts,
    placeholder: Option<Reader>,
    error: Option<Memo<Option<String>>>,
) {
    let enabled = p.enabled;
    cx.bind_semantics(p.field, move || Semantics {
        label: placeholder
            .as_ref()
            .map(|read| read())
            .filter(|text| !text.is_empty()),
        error: error.and_then(|m| m.get()),
        disabled: !is_enabled(enabled),
        // The border shows the focus.
        focus_ring: false,
        ..Semantics::default()
    });
}

/// The handles and the menu, as the box's last children.
fn attach_controls(
    cx: &mut BuildCx,
    p: Parts,
    editable: Editable,
    viewport_frame: Signal<LayoutFrame>,
    text_frame: Signal<LayoutFrame>,
    mut children: Vec<ElementId>,
) -> Controls {
    let Parts {
        field,
        buffer,
        secret,
        multiline,
        source,
        revealed,
        scroll,
        focused,
        ..
    } = p;
    let place = TextPlace {
        viewport: viewport_frame,
        text: text_frame,
        scroll,
        multiline,
    };
    let touch = Touch::new();
    let controls = Controls {
        buffer,
        editable,
        place,
        field_frame: cx.frame_signal(field),
        focused,
        secret,
        revealed,
        source,
        touch,
        enabled: p.enabled,
        read_only: p.read_only,
        secret_copies: cx.env().secret_copies,
        has_caret_handle: cx.env().caret_handle,
        touch_input: cx.env().touch_input,
        copy_allowed: p.copy_allowed,
    };
    children.extend(menu::build(cx, field, controls));
    cx.set_children(field, &children);
    controls
}

impl View for TextField {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let TextField {
            buffer,
            secret,
            placeholder,
            lines,
            kind,
            capitalize,
            action,
            on_change,
            error,
            enabled,
            read_only,
            focus_handle,
            reveal_label,
            reveal_text,
            reveal_blocked,
            copy_allowed,
            slots,
            accept,
            max_chars,
            autofill,
        } = self;
        // Either the constructor or the buffer makes a field secret.
        let secret = secret || untrack(|| read(buffer, EditBuffer::is_secret));
        let multiline = lines.is_some();
        let mut p = create_parts(cx, buffer, secret, multiline);
        p.enabled = enabled;
        p.read_only = read_only.map(memo);
        p.copy_allowed = copy_allowed;
        p.search = slots.is_some();
        p.filled = filled_mark(cx, p, autofill);
        if let Some(handle) = focus_handle {
            cx.bind_focus_handle(p.field, &handle);
        }
        // One memo that all readers share. Setting an equal message again reaches none of them.
        let error = error.map(memo);

        let placeholder = placeholder.map(TextValue::into_reader);
        let name = match &slots {
            Some(slots) => slots.name_or(placeholder.clone()),
            None => placeholder.clone(),
        };
        name_box(cx, p, name, error);
        fill_viewport(cx, p, placeholder);
        let blocked = secret.then(|| Blocked::new(p, reveal_blocked));
        let notice = blocked.and_then(|b| b.notice);
        p.error_line =
            (error.is_some() || notice.is_some()).then(|| build_error_line(cx, p, error, notice));

        let eye = blocked.map(|blocked| {
            cx.mark_self_masking(p.field);
            build_eye(cx, p, reveal_label, reveal_text, blocked)
        });
        p.eye_frame = eye.map(|e| cx.frame_signal(e));
        give_up_focus_while_disabled(p, eye);
        let mut children = Vec::new();
        children.extend(slots.as_ref().map(|_| build_leading(cx, p)));
        children.push(p.viewport);
        children.extend(enabled.map(|value| build_cursor_cover(cx, value, p.source)));
        children.extend(eye);
        if let Some(slots) = slots.filter(|_| !secret) {
            children.extend(build_clear(cx, p, slots.clear_label(), enabled));
        }
        // Before the handles and the menu, which stay on top.
        children.extend(p.error_line.map(|e| e.line));

        style_box(cx, p);
        let editable = attach_editable(cx, p);
        let geometry = editable.geometry();
        size_viewport(cx, p, geometry, lines);
        let (viewport_frame, text_frame) = follow_caret(cx, p, geometry);
        keep_blinking(p);
        notify_changes(p, editable, on_change);

        let controls = attach_controls(cx, p, editable, viewport_frame, text_frame, children);
        hide_controls(cx, p, controls.touch);
        handle_touches(cx, p.field, p.focus, controls);
        connect_text_input(cx, p, editable, (kind, autofill), capitalize, action);
        set_filter(cx, p.field, accept, max_chars, multiline);
        p.field
    }
}
