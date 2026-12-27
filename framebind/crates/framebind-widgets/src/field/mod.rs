//! Text fields: [`text_field`] (one line or several) and [`secret_field`].
//!
//! A field is a box (the focus element, with the [`text_input`](BuildCx::text_input)) around a
//! clipping viewport that holds the editable text and its placeholder. The text scrolls inside
//! the viewport by a paint transform, so following the caret never lays out again. Taps on the
//! box anywhere, padding included, go to the text through the viewport's frame and scroll.
//! The handles and the selection menu are on-top children of the box (see `menu`).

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

/// The caret's width (as the editable paints it), in dp.
const CARET_WIDTH: f32 = 2.0;
/// How far inside the text area a one-line field keeps its caret, in dp.
const CARET_INSET: f32 = 8.0;
/// Half a blink: the caret is on this long, then off this long (Android's 500 ms).
const BLINK_MS: u32 = 500;
/// The selection's alpha over the primary colour.
const SELECTION_ALPHA: u8 = 0x55;

/// What [`TextField::on_change`] calls.
type ChangeHandler = Box<dyn FnMut(&str)>;
/// What reads a [`TextValue`]'s text: see [`TextValue::into_reader`].
type Reader = Rc<dyn Fn() -> String>;
/// What [`TextField::error`] reads the message from.
type ErrorMessage = Box<dyn Fn() -> Option<String>>;
/// What [`TextField::read_only`] reads.
type ReadOnlyValue = Box<dyn Fn() -> bool>;
/// What [`TextField::accept`] asks about each character.
type AcceptChar = Box<dyn Fn(char) -> bool>;

/// A text field: see [`text_field`] and [`secret_field`].
#[must_use]
pub struct TextField {
    buffer: Signal<EditBuffer>,
    secret: bool,
    /// `None`: no placeholder, so no hint and no accessibility name.
    placeholder: Option<TextValue>,
    /// `Some((min, max))` for a multiline field.
    lines: Option<(u32, Option<u32>)>,
    kind: InputKind,
    /// `None`: sentences for plain text, none for other kinds.
    capitalize: Option<Capitalize>,
    action: Option<(EnterAction, Box<dyn FnMut()>)>,
    on_change: Option<ChangeHandler>,
    error: Option<ErrorMessage>,
    enabled: Option<EnabledValue>,
    read_only: Option<ReadOnlyValue>,
    focus_handle: Option<FocusHandle>,
    /// The eye's accessibility name; `None`: "Show password".
    reveal_label: Option<TextValue>,
    /// The eye's visible words, for masked and for shown; `None`: "Show" and "Hide".
    reveal_text: Option<(TextValue, TextValue)>,
    /// What [`TextField::reveal_blocked_text`] set; `None`: the eye is disabled without a word.
    reveal_blocked: Option<TextValue>,
    /// Copy and cut are offered and run (see [`TextField::allow_copy`]).
    copy_allowed: bool,
    /// What a search field adds; `None` for every other field.
    slots: Option<Slots>,
    /// What [`TextField::accept`] set; `None`: every character.
    accept: Option<AcceptChar>,
    /// What [`TextField::max_chars`] set; `None`: no limit.
    max_chars: Option<usize>,
    /// What [`TextField::autofill`] set; `None`: autofill is told nothing.
    autofill: Option<AutofillHint>,
}

/// A one-line field over `buffer`: a box with a 1 dp `Outline` border (2 dp `Primary` while it
/// has the focus in a window that has the keyboard), `RADIUS.m` corners, `SPACE.l` side padding,
/// top and bottom padding that centres one body line in `Controls::control_height` (at most `SPACE.m`) and at least
/// `Controls::control_height` tall (44 dp at `Touch` in the default look). It is tapped over
/// `Controls::min_target` through a hit outset.
///
/// - **Touch:** a tap focuses it ([`Env::focus`](framebind_core::Env::focus) becomes its box) and
///   puts the caret under the finger. A tap on the field that already has the focus also asks
///   for the keyboard, which the user may have closed with Back. A double tap on the text
///   selects a word, and so does a long press; a drag after the long press extends the
///   selection word by word. Off the text (past a line's end, on an empty line, below the
///   last line) either places the caret with its handle instead, and a drag moves it. Both
///   show the menu.
/// - **A mouse or a trackpad** places the caret and selects in the same ways, with no handles and no
///   menu: those are a finger's and a pen's ([`Env::touch_input`](framebind_core::Env::touch_input)).
/// - **A right click** (two fingers on a trackpad) focuses it and opens the menu at the pointer,
///   inside the window. On the selection it keeps it; on other text it selects the word there, as
///   a Mac does, and off the text it places the caret. The context-menu key opens the menu over
///   the caret or the selection.
/// - **Handles** (22 dp `Primary`, painted above everything): a round one under the caret
///   after a tap, hidden 4 s after the last touch or edit (a tap on it shows the menu), and
///   two teardrops at the selection's ends while there is a selection that a finger or a pen made
///   or last changed. Dragging one moves its end; the ends cross over when one passes the other. A
///   selection changed with a hardware key loses them, and the menu.
/// - **The menu** floats 8 dp above the selection (below it and its handles when the window
///   has no room above) with the actions that apply: Cut and Copy with a selection, Paste,
///   and Select all unless everything is selected. An action, an edit, a tap on the field, a
///   press anywhere outside the field, its handles and the menu, or losing the focus hides it,
///   and it hides while a handle is dragged.
/// - **Caret:** 2 dp in `Primary`, shown only while focused with no selection; the selection
///   shows only while focused too. It blinks 500 ms
///   on and 500 ms off on a timer (no frames in between), and goes solid on every change. With
///   no caret no timer runs. In a window that is not the active one
///   ([`Env::window_active`](framebind_core::Env::window_active)) or has not the keyboard
///   ([`Env::window_focused`](framebind_core::Env::window_focused)) the caret is hidden, the border
///   is the resting one, and the selection stays.
/// - **One line:** the text never wraps. It scrolls sideways under the clip to keep the caret
///   8 dp inside the text area, and a line break that arrives (a paste, a keyboard commit)
///   becomes a space: one for each `\r\n`, `\r` or `\n`, with the selection and the
///   composition moved to match.
/// - **Menu actions** (Ctrl shortcuts, the keyboard's menu): Cut and Copy the selection, Paste
///   through the platform, Select all.
/// - Inside a [`scroll_view`](crate::scroll_view), the caret stays in view above the keyboard
///   ([`BuildCx::on_reveal`]).
/// - **Keys** ([`App::key_event`](framebind_core::App::key_event)): Tab and the D-pad move the focus
///   into and out of it, and its border, not a focus ring, shows that it has it.
/// - **Accessibility:** the box is the text input, named by the placeholder, which is also its
///   accessibility placeholder (TalkBack reads it as the field's hint, with or without text);
///   the placeholder's own text is not read. A service's click does what a tap does with no
///   finger to place the caret: it focuses the field with the caret at the end of the text,
///   or, on the field that has the focus, asks for the keyboard and leaves the caret where it
///   is (the reader may have moved it by character).
/// - **A secret buffer** ([`EditBuffer::new_secret`]) makes it a [`secret_field`], whatever its
///   [kind](TextField::kind): masked, with the eye, a password keyboard and the copy rules of one.
///   For a PIN, take digits only with [`TextField::accept`]. A buffer that turns secret once the field
///   is built is masked from then on, with no eye to show it.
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

/// A one-line password field over `buffer`, which should come from
/// [`EditBuffer::new_secret`], so its bytes are wiped. A plain buffer turns secret
/// ([`EditBuffer::make_secret`]) when the field first takes the keyboard, when the field turns a
/// line break in it into a space, and again before an edit if the app writes a new plain value
/// later: the wipe holds from then on, but the bytes
/// the buffer held while it was plain are wiped once, at the turn. Until then the keyboard
/// still reads only bullets: that is keyed on the field. Masked (one `•` per grapheme) until its
/// trailing eye button (at least `Controls::min_target` wide; [`TextField::reveal_text`] sets its two words)
/// reveals it; the keyboard is told each time ([`InputKind::Secret`]), so it switches layout.
/// The eye takes the place of the trailing padding.
///
/// A masked secret never copies, a revealed one copies as sensitive (the platform keeps it out
/// of previews and clears it after 60 s), and a secret never cuts; its menu offers only what
/// it may do. A double tap or a long press on a masked secret selects all of it, as Android
/// does: selecting a word would show where its spaces are.
///
/// A shown secret is masked again when the focus leaves the field (for anything but its box
/// or its eye), when a press (a touch or an accessibility click) lands outside the field, its
/// eye, handles and menu ([`Env::press`](framebind_core::Env)), and when the app goes to the
/// background ([`Env::foreground`](framebind_core::Env)), and when the screen starts to be recorded,
/// mirrored or shared where the platform tells of it
/// ([`Env::secrets_hidden`](framebind_core::Env::secrets_hidden)), so it does not stay on screen, or in the
/// accessibility tree, after its use. To
/// accessibility services the eye is a toggle button named "Show password" (or the
/// [`TextField::reveal_label`]), on while the secret shows; a masked secret is read as bullets
/// only.
///
/// While secrets are hidden for a capture the eye reveals nothing and is dimmed;
/// [`TextField::reveal_blocked_text`] lets it say why. The bullets still tell how many characters
/// there are. When the capture ends the secret stays masked until the user reveals it.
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
///         secret_field(password).autofill(AutofillHint::Password),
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
    /// Shown in `OnSurfaceMuted` while the field is empty. It is also the field's accessibility
    /// name; an empty text gives no name. A closure follows the signals it reads, so a
    /// translated placeholder changes with the language, and the name with it, with no rebuild.
    pub fn placeholder(mut self, s: impl Into<TextValue>) -> Self {
        self.placeholder = Some(s.into());
        self
    }

    /// Several lines: the text wraps, Enter types a newline, and the field grows from
    /// `min_lines` (at least 1) to `max_lines` (no limit when `None`), then scrolls itself to
    /// follow the caret. While it grows, the enclosing scroll view keeps the caret in view.
    pub fn multiline(mut self, min_lines: u32, max_lines: Option<u32>) -> Self {
        let min = min_lines.max(1);
        self.lines = Some((min, max_lines.map(|m| m.max(min))));
        self
    }

    /// The keyboard to ask for: `Email`, `Url` or `Number` (`Text` by default). Not `Secret`
    /// (use [`secret_field`]) or `Multiline` (use [`TextField::multiline`]); those are ignored.
    /// A field that holds a secret, by [`secret_field`] or by its buffer, asks for a password
    /// keyboard whatever this says.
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

    /// The capitals the keyboard offers: by default sentences for plain text (one line or
    /// several), none for the other kinds. A secret field never asks for any. Android applies
    /// it to plain text only: on an email, URL or number field the keyboard ignores it.
    pub fn capitalize(mut self, c: Capitalize) -> Self {
        self.capitalize = Some(c);
        self
    }

    /// The keyboard's Enter key shows `a` and calls `f` (in a one-line field; a multiline one
    /// types a newline).
    pub fn on_enter(mut self, a: EnterAction, f: impl FnMut() + 'static) -> Self {
        self.action = Some((a, Box::new(f)));
        self
    }

    /// Called with the text after each change of it (not of the selection alone). It gets a
    /// copy, with no borrow of the buffer held, so it may read the buffer or change it (a
    /// change calls it again with the new text). A secret buffer's copy is wiped after the
    /// call.
    pub fn on_change(mut self, f: impl FnMut(&str) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }
}

/// `f` of the buffer (tracked), or `R::default()` once the buffer is gone. A field may outlive
/// its buffer (one made in a scope disposed first): it then shows and does nothing, and must
/// not panic in a binding, a handler or the menu.
pub(crate) fn read<R: Default>(b: Signal<EditBuffer>, f: impl FnOnce(&EditBuffer) -> R) -> R {
    b.try_with(f).unwrap_or_default()
}

/// Changes the buffer with `f`, unless it is gone (see [`read`]).
pub(crate) fn edit(b: Signal<EditBuffer>, f: impl FnOnce(&mut EditBuffer)) {
    b.try_update(f);
}

/// What the steps of [`TextField`]'s build share: its elements, settings and signals.
#[derive(Clone, Copy)]
struct Parts {
    /// The box: the focus element and the text input.
    field: ElementId,
    /// The clipping viewport around the text and the placeholder.
    viewport: ElementId,
    /// The editable text.
    text: ElementId,
    buffer: Signal<EditBuffer>,
    /// Built as a secret's field ([`secret_field`], or any over a secret buffer), so it has the eye.
    /// Ask [`Parts::is_masked`] before text shows: a buffer can turn secret later.
    secret: bool,
    multiline: bool,
    env: Env,
    source: ThemeSource,
    focus: Signal<Option<ElementId>>,
    font_scale: Signal<f32>,
    /// A secret shows (the eye was tapped).
    revealed: Signal<bool>,
    /// The caret's blink is in its "on" half; false while a window without the keyboard hides it.
    blink_on: Signal<bool>,
    /// The text's scroll inside the viewport, in dp: sideways in one line, down in several.
    scroll: Signal<f32>,
    focused: Memo<bool>,
    empty: Memo<bool>,
    /// The line under the box, for a field with an [error](TextField::error).
    error_line: Option<ErrorLine>,
    /// The eye's layout frame, for a secret field: its width is the room the box keeps at its
    /// end.
    eye_frame: Option<Signal<LayoutFrame>>,
    /// What the field follows while it is [enabled](TextField::enabled); `None`: always.
    enabled: Option<EnabledValue>,
    /// What the field follows while it is [read-only](TextField::read_only); `None`: never.
    read_only: Option<Memo<bool>>,
    /// The field copies and cuts ([`TextField::allow_copy`]).
    copy_allowed: bool,
    /// What a hinted field holds came from autofill ([`TextField::autofill`]).
    filled: Option<Memo<bool>>,
    /// The field is a search field: the look's search shape and room for its slots.
    search: bool,
}

impl Parts {
    /// Whether the text shows as bullets now (tracked).
    fn is_masked(self) -> bool {
        is_masked(self.buffer, self.secret, self.revealed)
    }
}

/// Whether a field over `buffer`, built as a `secret`'s or not, shows bullets now (tracked): the
/// field or its buffer holds a secret ([`InputKind::holds_secret`]) and it is not `revealed`. Only a
/// field built as a secret's has an eye to reveal it.
fn is_masked(buffer: Signal<EditBuffer>, secret: bool, revealed: Signal<bool>) -> bool {
    if secret {
        !revealed.get()
    } else {
        read(buffer, EditBuffer::is_secret)
    }
}

/// Makes the field's box, viewport and text, and the signals the build's steps share.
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

/// The box's accessibility name (the placeholder, if any), its error (the message the error
/// line shows) and whether it is disabled.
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
        // Out of the focus order and the accessibility actions while disabled.
        disabled: !is_enabled(enabled),
        // Its 2 dp `Primary` border shows the focus, from a key or a touch.
        focus_ring: false,
        ..Semantics::default()
    });
}

/// The handles and the menu (see `menu`) as the box's last children, after `children`.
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
    // The handles and the menu.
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
        // The buffer says so as well as the constructor: the one-secret rule.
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
        // One read of the app's message that every reader shares: an equal one set again
        // reaches none of them.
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
        // A search field's magnifier comes first, its clear button and Escape after the text.
        let mut children = Vec::new();
        children.extend(slots.as_ref().map(|_| build_leading(cx, p)));
        children.push(p.viewport);
        children.extend(enabled.map(|value| build_cursor_cover(cx, value, p.source)));
        children.extend(eye);
        // A secret has the eye there instead.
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
