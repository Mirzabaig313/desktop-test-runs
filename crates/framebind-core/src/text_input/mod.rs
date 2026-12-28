//! Focus and the keyboard: what a text field registers ([`BuildCx::text_input`]), the keyboard
//! (IME) and hardware-key calls the [`App`](crate::App) takes for the focused field, and the
//! requests it queues for the platform ([`PlatformRequest`]).
//!
//! Offsets crossing to the platform are UTF-16 code units, as Android's `InputConnection` uses;
//! [`EditBuffer`] converts them. The request queue belongs to the runtime, so event handlers, which
//! have no `App`, can add to it.

mod filter;
mod key_code;
mod key_command;
mod key_rules;

use std::cell::{Cell, RefCell};
use std::fmt;
use std::ops::Range;
use std::rc::Rc;

use framebind_text::EditBuffer;

use crate::animation::after;
use crate::autofill::AutofillHint;
use crate::editable::Editable;
use crate::element::{ActionHandler, ElementId, MenuHandler, wipe};
use crate::fling::{FlingAxis, FlingId};
use crate::host_actions::{Haptic, MAX_PENDING_PER_KIND};
use crate::reactive::extension;
use crate::reactive::{Scope, Signal, create_root_scope, effect, untrack};
use crate::view::{BuildCx, owned};
pub use filter::EditFilter;
pub use key_code::KeyCode;
pub(crate) use key_command::{KeyCommand, key_command};
pub use key_rules::FieldKeyRules;

/// How long a sensitive copy stays on the clipboard, in ms, before [`clipboard_copy`] queues
/// [`PlatformRequest::ClearClipboard`]. The desktop hosts' `framebind_host::clip_policy` times its
/// clear from it too. Equal to Kotlin's `Clipboard.SENSITIVE_CLEAR_MS`.
pub const SENSITIVE_CLIP_MS: u32 = 60_000;

/// What kind of text a field takes, which picks the keyboard's layout.
///
/// Exhaustive: a new variant may come in any release ([what is promised](crate#what-is-promised)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputKind {
    /// One line of plain text.
    Text,
    /// Several lines: Enter inserts a line break.
    Multiline,
    /// An email address.
    Email,
    /// A web address.
    Url,
    /// A number: the keyboard shows digits. Nothing filters what is typed or pasted.
    Number,
    /// A password. While `revealed` the keyboard gets the visible-password variation.
    Secret {
        /// Whether the user chose to show the password.
        revealed: bool,
    },
}

impl InputKind {
    /// Whether an input of this kind holds a secret, over a buffer that is or is not a secret one
    /// ([`EditBuffer::is_secret`]): either is enough. The keyboard, accessibility and the editor's
    /// own text all follow this rule, and a widget that can hold a secret must follow it for
    /// anything it shows or hands on (copying, a reveal button, an accessibility value).
    pub fn holds_secret(self, secret_buffer: bool) -> bool {
        matches!(self, InputKind::Secret { .. }) || secret_buffer
    }
}

/// What the keyboard's Enter key says and does in a one-line field.
///
/// Exhaustive: a new variant may come in any release ([what is promised](crate#what-is-promised)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EnterAction {
    /// Whatever the keyboard picks for the field.
    Default,
    /// Finish editing.
    Done,
    /// Move to the next field.
    Next,
    /// Go to the address or target typed.
    Go,
    /// Search for the text typed.
    Search,
    /// Send the text typed.
    Send,
}

/// Automatic capitals the keyboard offers.
///
/// Exhaustive: a new variant may come in any release ([what is promised](crate#what-is-promised)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Capitalize {
    /// No automatic capitals.
    None,
    /// The first letter of each sentence.
    Sentences,
    /// The first letter of each word.
    Words,
}

/// What the focused field asks of the keyboard.
///
/// More settings may come, so outside this crate it is built with [`InputConfig::new`] and
/// changed with its `with_*` setters; the fields stay readable and assignable.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct InputConfig {
    /// The kind of text, which picks the keyboard's layout.
    pub kind: InputKind,
    /// What the Enter key says and does in a one-line field.
    pub action: EnterAction,
    /// Whether the keyboard may suggest and correct words. Never for a secret.
    pub suggestions: bool,
    /// The automatic capitals the keyboard offers.
    pub capitalize: Capitalize,
    /// The field shows its text and keeps its selection but takes no edit: it starts no keyboard,
    /// and keyboard edits and the Backspace, Delete, character and (multiline) Enter keys change
    /// nothing. Selecting, moving, Copy, Select all and the Enter action still work, and
    /// accessibility services are told it is read-only. False by default.
    pub read_only: bool,
    /// Whether the text may be copied or cut. Where false, Copy and Cut do nothing, from a key, the
    /// keyboard's menu or the platform's. True by default. A secret keeps its own rules either way.
    pub copy_allowed: bool,
    /// What the field holds, so the user's password manager can fill it. With `None`, the default,
    /// the platform's autofill is told nothing about the field. A hint that does not
    /// [fit](AutofillHint::fits) the field is ignored.
    pub autofill: Option<AutofillHint>,
}

impl InputConfig {
    /// An editable, copyable config with no autofill hint.
    pub const fn new(
        kind: InputKind,
        action: EnterAction,
        suggestions: bool,
        capitalize: Capitalize,
    ) -> Self {
        InputConfig {
            kind,
            action,
            suggestions,
            capitalize,
            read_only: false,
            copy_allowed: true,
            autofill: None,
        }
    }

    /// With [`InputConfig::kind`] set.
    #[must_use]
    pub const fn with_kind(self, kind: InputKind) -> InputConfig {
        InputConfig { kind, ..self }
    }

    /// With [`InputConfig::action`] set.
    #[must_use]
    pub const fn with_action(self, action: EnterAction) -> InputConfig {
        InputConfig { action, ..self }
    }

    /// With [`InputConfig::suggestions`] set.
    #[must_use]
    pub const fn with_suggestions(self, suggestions: bool) -> InputConfig {
        InputConfig {
            suggestions,
            ..self
        }
    }

    /// With [`InputConfig::capitalize`] set.
    #[must_use]
    pub const fn with_capitalize(self, capitalize: Capitalize) -> InputConfig {
        InputConfig { capitalize, ..self }
    }

    /// With [`InputConfig::read_only`] set.
    #[must_use]
    pub const fn with_read_only(self, read_only: bool) -> InputConfig {
        InputConfig { read_only, ..self }
    }

    /// With [`InputConfig::copy_allowed`] set.
    #[must_use]
    pub const fn with_copy_allowed(self, copy_allowed: bool) -> InputConfig {
        InputConfig {
            copy_allowed,
            ..self
        }
    }

    /// With [`InputConfig::autofill`] set. Never hint a master password or a vault entry: the
    /// autofill service the user chose learns that the field is on the screen, and may write into
    /// it.
    #[must_use]
    pub const fn with_autofill(self, hint: AutofillHint) -> InputConfig {
        InputConfig {
            autofill: Some(hint),
            ..self
        }
    }

    /// Whether the menu action is refused here, whoever asks for it.
    pub(crate) fn refuses_menu(&self, action: MenuAction) -> bool {
        !self.copy_allowed && matches!(action, MenuAction::Copy | MenuAction::Cut)
    }

    /// What the keyboard is told. A secret buffer under any other kind becomes a masked `Secret`,
    /// so the keyboard never shows, suggests from or learns from it. A secret gets no suggestions.
    /// An autofill hint that does not fit the field is left out.
    pub(crate) fn for_keyboard(self, secret_buffer: bool) -> InputConfig {
        let secret = self.kind.holds_secret(secret_buffer);
        let kind = match self.kind {
            InputKind::Secret { .. } => self.kind,
            _ if secret => InputKind::Secret { revealed: false },
            other => other,
        };
        InputConfig {
            kind,
            suggestions: self.suggestions && !secret,
            autofill: self
                .autofill
                .filter(|hint| hint.fits(self.kind, secret_buffer)),
            ..self
        }
    }
}

/// A text-menu action, from the field's own menu, the keyboard, or a Ctrl shortcut.
///
/// Exhaustive: a new variant may come in any release ([what is promised](crate#what-is-promised)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuAction {
    /// Copy the selection to the clipboard and delete it.
    Cut,
    /// Copy the selection to the clipboard.
    Copy,
    /// Replace the selection with the clipboard's text.
    Paste,
    /// Select all the text.
    SelectAll,
}

/// One keyboard call, as Android's `InputConnection` makes it (see
/// [`App::ime_edit`](crate::App::ime_edit)). Offsets and counts are UTF-16 code units, except
/// `DeleteSurroundingCodePoints`, which counts code points.
///
/// Its `Debug` output names the kind of edit only: an edit does not know whether its field is a
/// secret, so no text, position, length or count is printed.
///
/// Exhaustive: a new variant may come in any release ([what is promised](crate#what-is-promised)).
#[derive(Clone, PartialEq, Eq)]
pub enum ImeEdit {
    /// `commitText`.
    Commit {
        /// The text to insert in place of the composition or selection.
        text: String,
        /// Where the cursor goes, as Android's `newCursorPosition`.
        cursor: i32,
    },
    /// `setComposingText`.
    Compose {
        /// The new composing text.
        text: String,
        /// Where the cursor goes, as Android's `newCursorPosition`.
        cursor: i32,
    },
    /// `setComposingRegion`.
    ComposeRegion {
        /// Where the region starts, in UTF-16 code units.
        start: usize,
        /// Where the region ends, in UTF-16 code units.
        end: usize,
    },
    /// `finishComposingText`.
    FinishComposing,
    /// `deleteSurroundingText`.
    DeleteSurrounding {
        /// UTF-16 code units to delete before the selection.
        before: usize,
        /// UTF-16 code units to delete after the selection.
        after: usize,
    },
    /// `deleteSurroundingTextInCodePoints`.
    DeleteSurroundingCodePoints {
        /// How many code points to delete before the selection.
        before: usize,
        /// How many code points to delete after the selection.
        after: usize,
    },
    /// `setSelection`.
    SetSelection {
        /// The selection's anchor, in UTF-16 code units.
        start: usize,
        /// The selection's moving end, in UTF-16 code units.
        end: usize,
    },
    /// `beginBatchEdit`.
    BeginBatch,
    /// `endBatchEdit`.
    EndBatch,
    /// `performEditorAction`.
    Action(EnterAction),
    /// `performContextMenuAction`.
    Menu(MenuAction),
    /// The platform made a new keyboard connection (`onCreateInputConnection`), after a restart it
    /// asked for or one of its own, such as an app switch. The field's composition ends (its text
    /// stays) and any batch left open closes.
    Reset,
}

impl fmt::Debug for ImeEdit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImeEdit::Commit { .. } => no_fields(f, "Commit"),
            ImeEdit::Compose { .. } => no_fields(f, "Compose"),
            ImeEdit::ComposeRegion { .. } => no_fields(f, "ComposeRegion"),
            ImeEdit::FinishComposing => f.write_str("FinishComposing"),
            ImeEdit::DeleteSurrounding { .. } => no_fields(f, "DeleteSurrounding"),
            ImeEdit::DeleteSurroundingCodePoints { .. } => {
                no_fields(f, "DeleteSurroundingCodePoints")
            }
            ImeEdit::SetSelection { .. } => no_fields(f, "SetSelection"),
            ImeEdit::BeginBatch => f.write_str("BeginBatch"),
            ImeEdit::EndBatch => f.write_str("EndBatch"),
            ImeEdit::Action(a) => f.debug_tuple("Action").field(a).finish(),
            ImeEdit::Menu(m) => f.debug_tuple("Menu").field(m).finish(),
            ImeEdit::Reset => f.write_str("Reset"),
        }
    }
}

impl ImeEdit {
    /// Whether a read-only field refuses the call.
    pub(crate) fn changes_text(&self) -> bool {
        matches!(
            self,
            ImeEdit::Commit { .. }
                | ImeEdit::Compose { .. }
                | ImeEdit::ComposeRegion { .. }
                | ImeEdit::DeleteSurrounding { .. }
                | ImeEdit::DeleteSurroundingCodePoints { .. }
        )
    }
}

/// `name { .. }`: a value printed with every field left out.
fn no_fields(f: &mut fmt::Formatter<'_>, name: &str) -> fmt::Result {
    f.debug_struct(name).finish_non_exhaustive()
}

/// A keyboard text query (see [`App::ime_text`](crate::App::ime_text)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImeText {
    /// `getTextBeforeCursor(n)`: up to `n` UTF-16 units before the selection.
    Before(usize),
    /// `getTextAfterCursor(n)`: up to `n` UTF-16 units after the selection.
    After(usize),
    /// `getSelectedText`.
    Selected,
    /// The text between two UTF-16 offsets, held to the text (iOS's `text(in:)`). An `end` before
    /// `start` gives `Some("")`.
    Range {
        /// The first UTF-16 offset.
        start: usize,
        /// The UTF-16 offset the range ends at.
        end: usize,
    },
}

/// A hardware (or keyboard-sent) key press.
///
/// Its `Debug` output hides a `Char`'s character: it may be typed into a password. More keys
/// may come.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Key {
    /// Deletes before the cursor.
    Backspace,
    /// Deletes after the cursor (forward delete). With Shift it cuts on a platform with
    /// [clipboard keys](FieldKeyRules::clipboard_keys).
    Delete,
    /// Enter or Return.
    Enter,
    /// Tab: moves the focus (with Shift, backwards).
    Tab,
    /// Escape. The framework takes it only when a [claim](crate::BuildCx::on_key) takes it;
    /// otherwise [`App::key_event`](crate::App::key_event) returns false, so the platform
    /// handles it.
    Escape,
    /// Left arrow.
    Left,
    /// Right arrow.
    Right,
    /// Up arrow.
    Up,
    /// Down arrow.
    Down,
    /// Home: to the start of the line in a field (with Ctrl, of the text); the lowest value
    /// of a focused [adjustable](crate::BuildCx::on_adjust) element.
    Home,
    /// End: to the end of the line in a field (with Ctrl, of the text); the highest value of
    /// a focused [adjustable](crate::BuildCx::on_adjust) element.
    End,
    /// Page Up. A [claim](crate::BuildCx::on_key) takes it, or a focused
    /// [adjustable](crate::BuildCx::on_adjust) element (a tenth of its range up); otherwise it
    /// does nothing.
    PageUp,
    /// Page Down. A [claim](crate::BuildCx::on_key) takes it, or a focused
    /// [adjustable](crate::BuildCx::on_adjust) element (a tenth of its range down); otherwise
    /// it does nothing.
    PageDown,
    /// Insert. The framework takes it only when a [claim](crate::BuildCx::on_key) or a
    /// [shortcut](crate::BuildCx::on_shortcut) does; while a field has the focus, only a shortcut
    /// takes it, or the field where Shift+Insert pastes and Ctrl+Insert copies
    /// ([`FieldKeyRules::clipboard_keys`]).
    Insert,
    /// A function key, 1 to 24: `Key::F(5)` is F5. A host sends no other number. The framework
    /// takes it only when a [claim](crate::BuildCx::on_key) or a
    /// [shortcut](crate::BuildCx::on_shortcut) does; while a field has the focus, only a shortcut
    /// takes it.
    F(u8),
    /// The context-menu key (a keyboard's Menu key, or Shift+F10): see
    /// [`BuildCx::on_context_key`](crate::BuildCx::on_context_key).
    ContextMenu,
    /// A printable character, already resolved by the platform (shift and alt applied).
    Char(char),
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Key::Backspace => "Backspace",
            Key::Delete => "Delete",
            Key::Enter => "Enter",
            Key::Tab => "Tab",
            Key::Escape => "Escape",
            Key::Left => "Left",
            Key::Right => "Right",
            Key::Up => "Up",
            Key::Down => "Down",
            Key::Home => "Home",
            Key::End => "End",
            Key::PageUp => "PageUp",
            Key::PageDown => "PageDown",
            Key::Insert => "Insert",
            Key::F(number) => return write!(f, "F({number})"),
            Key::ContextMenu => "ContextMenu",
            Key::Char(_) => "Char(_)",
        };
        f.write_str(name)
    }
}

/// One key press for [`App::key_event`](crate::App::key_event). Build one with
/// [`KeyEvent::new`], and [`KeyEvent::with_repeat`], [`KeyEvent::with_soft`] or
/// [`KeyEvent::with_code`]; more fields may come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct KeyEvent {
    /// The key pressed.
    pub key: Key,
    /// The modifier keys held with it.
    pub modifiers: Modifiers,
    /// A repeat of a key held down (Android's repeat count above 0). A held Enter or Space
    /// clicks once; arrows and Backspace act on every repeat.
    pub repeat: bool,
    /// Sent by a soft keyboard (Android's `FLAG_SOFT_KEYBOARD`), not typed on hardware: its
    /// Up and Down never leave a field, and its Tab moves only between text inputs.
    pub soft: bool,
    /// Where the key is on the keyboard, whatever the layout; [`KeyCode::UNKNOWN`] when the
    /// platform does not say.
    pub code: KeyCode,
}

impl KeyEvent {
    /// A hardware press of `key` with `modifiers`, not a repeat.
    #[must_use]
    pub const fn new(key: Key, modifiers: Modifiers) -> KeyEvent {
        KeyEvent {
            key,
            modifiers,
            repeat: false,
            soft: false,
            code: KeyCode::UNKNOWN,
        }
    }

    /// With [`KeyEvent::repeat`] set.
    #[must_use]
    pub const fn with_repeat(self, repeat: bool) -> KeyEvent {
        KeyEvent { repeat, ..self }
    }

    /// With [`KeyEvent::soft`] set.
    #[must_use]
    pub const fn with_soft(self, soft: bool) -> KeyEvent {
        KeyEvent { soft, ..self }
    }

    /// With [`KeyEvent::code`] set.
    #[must_use]
    pub const fn with_code(self, code: KeyCode) -> KeyEvent {
        KeyEvent { code, ..self }
    }
}

/// The modifier keys held with a [`Key`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    /// Shift is held: Tab goes backwards, and moves in a field extend the selection.
    pub shift: bool,
    /// Control is held: Ctrl+X, C, V and A run the field's text-menu actions, the arrows move by
    /// word, and Home and End go to the ends of the text.
    pub ctrl: bool,
    /// Alt (Option) is held. Whether a field types a character held with it is the platform's
    /// ([`FieldKeyRules::alt_shortcuts`]).
    pub alt: bool,
    /// Meta (Command, the Windows key) is held. A field takes no character typed with Meta
    /// held: those shortcuts are the system's, and [`App::key_event`](crate::App::key_event)
    /// returns false for them.
    pub meta: bool,
}

/// The focused field's selection and composing range for the keyboard, in UTF-16 code units,
/// start before end.
///
/// Its `Debug` prints no field: a selection does not know whether its field is a secret.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ImeSelection {
    /// Where the selection starts.
    pub start: usize,
    /// Where the selection ends (equal to `start` for a cursor).
    pub end: usize,
    /// The composing range (start, end), while the keyboard composes.
    pub composing: Option<(usize, usize)>,
}

impl ImeSelection {
    /// The selection from `start` to `end`, with the composing range while the keyboard composes.
    pub const fn new(start: usize, end: usize, composing: Option<(usize, usize)>) -> ImeSelection {
        ImeSelection {
            start,
            end,
            composing,
        }
    }
}

impl fmt::Debug for ImeSelection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImeSelection").finish_non_exhaustive()
    }
}

/// Something the platform must do, queued by the app and taken with
/// [`App::take_requests`](crate::App::take_requests), in order.
///
/// Its `Debug` output never shows a copy's text, nor the length of a sensitive copy, nor the
/// length and selection of a field of a secret kind.
///
/// Exhaustive: a new variant may come in any release ([what is promised](crate#what-is-promised)).
#[derive(Clone, PartialEq)]
pub enum PlatformRequest {
    /// Focus moved to a field, its config changed, its text changed other than by the
    /// keyboard, or its [edit filter](EditFilter) changed the keyboard's commit or composition:
    /// (re)start input with this config and selection.
    StartInput {
        /// What the keyboard is told about the field.
        config: InputConfig,
        /// The field's selection and composing range.
        selection: ImeSelection,
        /// The field's length in UTF-16 code units.
        len_utf16: usize,
        /// Whether the focus came to this field (from another element or from none). False
        /// for a restart on the field that had the focus already (its config or its text
        /// changed): the host then shows the keyboard only when this is true, so a keyboard
        /// the user closed stays closed.
        focus_moved: bool,
    },
    /// The focused field was tapped again: show the keyboard if the user had closed it.
    ShowKeyboard,
    /// The focus left the text inputs: hide the keyboard.
    HideKeyboard,
    /// The focused field's selection or composing range moved, or a keyboard edit was applied:
    /// tell the keyboard where they are now (Android's `updateSelection`).
    SelectionChanged(ImeSelection),
    /// Put `text` on the clipboard, marked sensitive when `sensitive`. `serial` names this copy
    /// for a later [`PlatformRequest::ClearClipboard`]; serials only grow.
    Copy {
        /// The text to copy.
        text: String,
        /// Whether the platform should mark the clip sensitive (hide its preview).
        sensitive: bool,
        /// Names this copy for a later clear.
        serial: u64,
    },
    /// Clear the clipboard if it still holds the clip from the Copy with this serial.
    ClearClipboard {
        /// The serial of the [`PlatformRequest::Copy`] to clear.
        serial: u64,
    },
    /// Read the clipboard and hand its text to [`App::paste`](crate::App::paste).
    Paste,
    /// Start a fling with the platform's own scroller, from 0, forwards along `axis`, at
    /// `speed` dp/s (finite, above 0; the app keeps the direction), and report where it is
    /// with [`App::report_fling`](crate::App::report_fling) before every frame until it
    /// finishes or a [`PlatformRequest::FlingStop`] names it. Queued by
    /// [`HostFling::start`](crate::HostFling::start), only while
    /// [`Env::fling`](crate::Env::fling) says [`FlingCurve::Host`](crate::FlingCurve::Host).
    FlingStart {
        /// Names the fling in its reports and its stop.
        id: FlingId,
        /// The release speed, in dp/s.
        speed: f32,
        /// The axis to fling along.
        axis: FlingAxis,
    },
    /// Stop the fling `id` where it is, and report no more for it. Not sent for a fling the
    /// host reported finished or dropped.
    FlingStop {
        /// The fling of the [`PlatformRequest::FlingStart`] to stop.
        id: FlingId,
    },
    /// Open `url` with the app that handles it. Queued by [`open_url`](crate::open_url), which
    /// checked it: printable ASCII, at most [`MAX_URL_BYTES`](crate::MAX_URL_BYTES), a scheme of
    /// [`URL_SCHEMES`](crate::URL_SCHEMES), written in lower case. A host repeats the scheme
    /// check before it opens it.
    OpenUrl {
        /// The link.
        url: String,
    },
    /// Show the platform's share sheet with `text`. Queued by
    /// [`share_text`](crate::share_text): not empty, no NUL, at most
    /// [`MAX_SHARE_TEXT_BYTES`](crate::MAX_SHARE_TEXT_BYTES).
    ShareText {
        /// The text to share.
        text: String,
    },
    /// Play this haptic. Queued by [`haptic`](crate::haptic).
    Haptic(Haptic),
    /// Open the app's own page of the system settings. Queued by
    /// [`open_app_settings`](crate::open_app_settings).
    OpenAppSettings,
}

impl fmt::Debug for PlatformRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlatformRequest::StartInput {
                config,
                selection,
                len_utf16,
                focus_moved,
            } => fmt_start_input(f, config, selection, *len_utf16, *focus_moved),
            PlatformRequest::ShowKeyboard => f.write_str("ShowKeyboard"),
            PlatformRequest::HideKeyboard => f.write_str("HideKeyboard"),
            PlatformRequest::SelectionChanged(s) => {
                f.debug_tuple("SelectionChanged").field(s).finish()
            }
            PlatformRequest::Copy {
                text,
                sensitive,
                serial,
            } => fmt_copy(f, text, *sensitive, *serial),
            PlatformRequest::ClearClipboard { serial } => f
                .debug_struct("ClearClipboard")
                .field("serial", serial)
                .finish(),
            PlatformRequest::Paste => f.write_str("Paste"),
            PlatformRequest::FlingStart { id, speed, axis } => f
                .debug_struct("FlingStart")
                .field("id", id)
                .field("speed", speed)
                .field("axis", axis)
                .finish(),
            PlatformRequest::FlingStop { id } => {
                f.debug_struct("FlingStop").field("id", id).finish()
            }
            PlatformRequest::OpenUrl { url } => {
                f.debug_struct("OpenUrl").field("len", &url.len()).finish()
            }
            PlatformRequest::ShareText { text } => f
                .debug_struct("ShareText")
                .field("len", &text.len())
                .finish(),
            PlatformRequest::Haptic(kind) => f.debug_tuple("Haptic").field(kind).finish(),
            PlatformRequest::OpenAppSettings => f.write_str("OpenAppSettings"),
        }
    }
}

/// A field of a secret kind prints no selection and no length.
fn fmt_start_input(
    f: &mut fmt::Formatter<'_>,
    config: &InputConfig,
    selection: &ImeSelection,
    len_utf16: usize,
    focus_moved: bool,
) -> fmt::Result {
    let mut s = f.debug_struct("StartInput");
    s.field("config", config);
    if config.kind.holds_secret(false) {
        return s.field("focus_moved", &focus_moved).finish_non_exhaustive();
    }
    s.field("selection", selection)
        .field("len_utf16", &len_utf16)
        .field("focus_moved", &focus_moved)
        .finish()
}

/// A sensitive copy prints no length.
fn fmt_copy(f: &mut fmt::Formatter<'_>, text: &str, sensitive: bool, serial: u64) -> fmt::Result {
    let mut s = f.debug_struct("Copy");
    if sensitive {
        return s
            .field("sensitive", &true)
            .field("serial", &serial)
            .finish_non_exhaustive();
    }
    s.field("len", &text.len())
        .field("sensitive", &false)
        .field("serial", &serial)
        .finish()
}

/// What a text field registers with [`BuildCx::text_input`]. Build one with
/// [`TextInputConfig::new`] and the `with_` methods; more fields may come.
#[non_exhaustive]
pub struct TextInputConfig {
    /// The element that shows `buffer`, for line motions.
    pub editable: Editable,
    /// The text, selection and composing range the field edits.
    pub buffer: Signal<EditBuffer>,
    /// Read after every flush while the field has focus. Input restarts when what the keyboard is
    /// told changes; to it, a secret buffer always counts as a secret.
    pub input_config: Box<dyn Fn() -> InputConfig>,
    /// Enter in a one-line field, and the keyboard's editor action.
    pub on_action: Option<Box<dyn FnMut(EnterAction)>>,
    /// Cut, Copy, Paste and Select all, from Ctrl shortcuts and the keyboard. The widget decides
    /// what is allowed (a masked secret never copies) and does it, with [`clipboard_copy`] and
    /// [`clipboard_paste`].
    pub on_menu: Option<Box<dyn FnMut(MenuAction)>>,
}

/// Shows which handlers are set, and no text.
impl fmt::Debug for TextInputConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextInputConfig")
            .field("editable", &self.editable)
            .field("on_action", &self.on_action.is_some())
            .field("on_menu", &self.on_menu.is_some())
            .finish_non_exhaustive()
    }
}

impl TextInputConfig {
    /// A text input that edits `buffer`, with no handler for Enter or the menu.
    #[must_use]
    pub fn new(
        editable: Editable,
        buffer: Signal<EditBuffer>,
        input_config: impl Fn() -> InputConfig + 'static,
    ) -> TextInputConfig {
        TextInputConfig {
            editable,
            buffer,
            input_config: Box::new(input_config),
            on_action: None,
            on_menu: None,
        }
    }

    /// With [`TextInputConfig::on_action`] set.
    #[must_use]
    pub fn with_on_action(mut self, on_action: impl FnMut(EnterAction) + 'static) -> Self {
        self.on_action = Some(Box::new(on_action));
        self
    }

    /// With [`TextInputConfig::on_menu`] set.
    #[must_use]
    pub fn with_on_menu(mut self, on_menu: impl FnMut(MenuAction) + 'static) -> Self {
        self.on_menu = Some(Box::new(on_menu));
        self
    }
}

/// What a [`TextInputConfig`] leaves on its element; the handlers have their own slots.
#[derive(Clone)]
pub(crate) struct TextInputSlot {
    pub editable: Editable,
    pub buffer: Signal<EditBuffer>,
    /// Shared, so it is called with no tree borrow held.
    pub config: Rc<dyn Fn() -> InputConfig>,
}

impl BuildCx<'_> {
    /// Makes `e` a text input: while [`Env::focus`](crate::Env::focus) is `e`, the keyboard and
    /// hardware keys edit `config.buffer` (see [`App::ime_edit`](crate::App::ime_edit) and
    /// [`App::key_event`](crate::App::key_event)). The widget sets the focus itself, in its tap
    /// handler.
    ///
    /// Each handler call runs in a fresh scope below the current one. An element has one text
    /// input: a later call drops the earlier config and handlers. If `e` has focus, input restarts
    /// when the config the keyboard sees or the buffer's revision differs. A removed `e` is
    /// ignored.
    ///
    /// A secret kind makes the editor's text a secret for good, whatever the buffer: while revealed
    /// it is laid out sensitive (no paragraph cache entry, nothing sent to the font reading
    /// thread), and every copy of it that the element drops or [`Editable::with_text`] gives is
    /// wiped.
    pub fn text_input(&mut self, e: ElementId, config: TextInputConfig) {
        let TextInputConfig {
            editable,
            buffer,
            input_config,
            on_action,
            on_menu,
        } = config;
        let config: Rc<dyn Fn() -> InputConfig> = Rc::from(input_config);
        // A reveal or an edit can change the accessibility tree with nothing repainted, so each
        // marks it. The effect runs in `e`'s scope, and holds the config weakly so that a
        // replaced one is dropped.
        let weak = Rc::downgrade(&config);
        let tree = Rc::downgrade(self.tree);
        let editor = editable.id();
        let mut seen = None;
        self.in_scope_of(e, move || {
            effect(move || {
                let Some(config) = weak.upgrade() else { return };
                let config = config();
                let (kind, read_only) = (config.kind, config.read_only);
                let revision = buffer.try_with(EditBuffer::revision);
                let secret_buffer = buffer.try_with(EditBuffer::is_secret) == Some(true);
                if kind.holds_secret(secret_buffer)
                    && let Some(tree) = tree.upgrade()
                {
                    tree.borrow_mut().mark_secret_box(e);
                }
                // A secret kind must mark the editor before a reveal lays its text out.
                if kind.holds_secret(false)
                    && let Some(tree) = tree.upgrade()
                {
                    tree.borrow_mut().mark_secret_input(editor);
                }
                if seen
                    .replace((kind, read_only, revision))
                    .is_some_and(|s| s != (kind, read_only, revision))
                    && let Some(tree) = tree.upgrade()
                {
                    // Typing and a reveal or re-mask reach a screen reader as they happen.
                    let mut tree = tree.borrow_mut();
                    tree.a11y_dirty = true;
                    tree.a11y_urgent = true;
                }
            });
        });
        let mut slot = Some(TextInputSlot {
            editable,
            buffer,
            config,
        });
        let mut on_action: Option<ActionHandler> =
            on_action.map(|f| Box::new(owned(f)) as ActionHandler);
        let mut on_menu: Option<MenuHandler> = on_menu.map(|f| Box::new(owned(f)) as MenuHandler);
        {
            let mut tree = self.tree.borrow_mut();
            let tree = &mut *tree;
            if let Some(element) = tree.elements.get_mut(e) {
                std::mem::swap(&mut element.rare.text_input, &mut slot);
                std::mem::swap(&mut element.rare.on_ime_action, &mut on_action);
                std::mem::swap(&mut element.rare.on_menu, &mut on_menu);
                // A text input is a node of its own kind to accessibility.
                tree.a11y_dirty = true;
                // A fill meant for the old input does not reach the new one.
                if let Some(autofill) = tree.autofill.get_mut(&e) {
                    autofill.id = None;
                }
            }
        }
        // Dropped with no borrow held: they are user closures.
        drop((slot, on_action, on_menu));
    }
}

/// The requests waiting for the platform, one queue per runtime.
#[derive(Default)]
pub(crate) struct Outbox {
    requests: RefCell<Vec<PlatformRequest>>,
    /// The last copy serial handed out.
    serial: Cell<u64>,
    /// Owns the clipboard-clear timers. A root scope that is never disposed, so removing the field
    /// that copied a secret cannot cancel the clear.
    timers: Cell<Option<Scope>>,
    /// The last [`clipboard_cut`], until the platform confirms its copy.
    cut: RefCell<Option<PendingCut>>,
    /// [`Env::foreground`](crate::Env::foreground); `None` in a runtime with no app, which counts
    /// as the background.
    foreground: Cell<Option<Signal<bool>>>,
}

/// A cut whose text goes once its copy is on the clipboard. A later edit or selection change
/// cancels it.
pub(crate) struct PendingCut {
    serial: u64,
    pub buffer: Signal<EditBuffer>,
    pub revision: u64,
    pub range: Range<usize>,
    /// The focused field whose buffer is `buffer`. `None` until the flush after the cut names it,
    /// as [`clipboard_cut`] cannot see the focus.
    pub element: Option<ElementId>,
}

impl Outbox {
    pub(crate) fn push(&self, r: PlatformRequest) {
        self.requests.borrow_mut().push(r);
    }

    pub(crate) fn take(&self) -> Vec<PlatformRequest> {
        std::mem::take(&mut *self.requests.borrow_mut())
    }

    /// Queues `r` last and hands back the pending request of its kind, taken out for the caller to
    /// wipe.
    // Takes out one request, so it keeps the bound only while `MAX_PENDING_PER_KIND` is 1.
    pub(crate) fn replace_kind(&self, r: PlatformRequest) -> Option<PlatformRequest> {
        let kind = std::mem::discriminant(&r);
        let mut requests = self.requests.borrow_mut();
        let old = requests
            .iter()
            .position(|q| std::mem::discriminant(q) == kind)
            .map(|i| requests.remove(i));
        debug_assert!(
            requests
                .iter()
                .filter(|q| std::mem::discriminant(*q) == kind)
                .count()
                < MAX_PENDING_PER_KIND,
            "a kind queued here is queued nowhere else"
        );
        requests.push(r);
        old
    }

    /// Drops every pending request that `picks` picks, its text wiped first.
    pub(crate) fn drop_where(&self, picks: fn(&PlatformRequest) -> bool) {
        for r in self.requests.borrow_mut().extract_if(.., |r| picks(r)) {
            wipe_request(r);
        }
    }

    pub(crate) fn set_foreground(&self, foreground: Signal<bool>) {
        self.foreground.set(Some(foreground));
    }

    /// Whether the app is in the foreground, read untracked; false in a runtime with no app. It
    /// reads a signal: call it with no borrow held.
    pub(crate) fn in_foreground(&self) -> bool {
        self.foreground.get().and_then(|f| f.try_get_untracked()) == Some(true)
    }

    /// The pending cut, if its copy is `serial`'s. Another copy's confirmation leaves it waiting.
    pub(crate) fn take_cut(&self, serial: u64) -> Option<PendingCut> {
        let mut cut = self.cut.borrow_mut();
        if cut.as_ref().is_some_and(|c| c.serial == serial) {
            cut.take()
        } else {
            None
        }
    }

    pub(crate) fn waiting_cut(&self) -> Option<(Signal<EditBuffer>, Option<ElementId>)> {
        self.cut.borrow().as_ref().map(|c| (c.buffer, c.element))
    }

    pub(crate) fn name_cut_field(&self, e: ElementId) {
        if let Some(cut) = self.cut.borrow_mut().as_mut() {
            cut.element = Some(e);
        }
    }

    /// Drops the waiting cut: its text stays.
    pub(crate) fn cancel_cut(&self) {
        self.cut.borrow_mut().take();
    }

    /// Drops the waiting cut, and wipes and drops the copy it queued if the platform has not taken
    /// it: a secret never goes out as a plain copy.
    pub(crate) fn refuse_cut(&self) {
        let Some(cut) = self.cut.borrow_mut().take() else {
            return;
        };
        let queued = {
            let mut requests = self.requests.borrow_mut();
            let at = requests.iter().position(
                |r| matches!(r, PlatformRequest::Copy { serial, .. } if *serial == cut.serial),
            );
            at.map(|i| requests.remove(i))
        };
        if let Some(PlatformRequest::Copy { mut text, .. }) = queued {
            wipe(&mut text);
        }
    }

    fn next_serial(&self) -> u64 {
        let serial = self.serial.get() + 1;
        self.serial.set(serial);
        serial
    }
}

impl Drop for Outbox {
    /// Wipes the text of the requests no host took.
    fn drop(&mut self) {
        for r in self.requests.get_mut().drain(..) {
            wipe_request(r);
        }
    }
}

/// Drops `r`, wiping the text of a copy, a link or a share first.
pub(crate) fn wipe_request(r: PlatformRequest) {
    match r {
        PlatformRequest::Copy { mut text, .. }
        | PlatformRequest::OpenUrl { url: mut text }
        | PlatformRequest::ShareText { mut text } => wipe(&mut text),
        _ => {}
    }
}

pub(crate) fn outbox() -> Rc<Outbox> {
    extension::<Outbox>()
}

/// Queues a [`PlatformRequest::Copy`] of `text`. A `sensitive` copy (a revealed password) is
/// marked so the platform keeps it out of previews, and 60 s later a
/// [`PlatformRequest::ClearClipboard`] with its serial is queued, to clear it if it is still on
/// the clipboard. The app owns that timer, so it fires even when the caller's field is gone.
///
/// For event handlers and effects.
///
/// ```
/// use framebind_core::{EditBuffer, Signal, clipboard_copy};
///
/// /// Copies a password: the clip is marked sensitive and cleared after a minute.
/// fn copy_password(password: Signal<EditBuffer>) {
///     password.with(|p| clipboard_copy(p.text(), true));
/// }
/// ```
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn clipboard_copy(text: &str, sensitive: bool) {
    let out = outbox();
    let serial = out.next_serial();
    out.push(PlatformRequest::Copy {
        text: text.to_owned(),
        sensitive,
        serial,
    });
    if sensitive {
        let timers = out.timers.get().unwrap_or_else(|| {
            let s = create_root_scope();
            out.timers.set(Some(s));
            s
        });
        timers.run(|| {
            after(SENSITIVE_CLIP_MS, move || {
                outbox().push(PlatformRequest::ClearClipboard { serial });
            })
        });
    }
}

/// Cuts `buffer`'s selection: queues a plain [`PlatformRequest::Copy`] of it, and deletes it only
/// once [`App::confirm_copy`](crate::App::confirm_copy) confirms that copy, so a copy the system
/// refuses (too large, say) loses nothing.
///
/// Nothing is deleted if the text or selection changed in between, if no focused field has
/// `buffer` at the cut, or if that field loses focus, turns [disabled](crate::Semantics::disabled)
/// or gets a false [enabled value](crate::BuildCx::bind_enabled) before the confirmation, even if
/// it recovers. Only the latest cut waits.
///
/// A secret is never cut, as the copy would be plaintext and not marked sensitive. This does
/// nothing for a secret buffer. For a plain buffer in a field of a secret kind
/// ([`InputKind::holds_secret`]), the next flush withdraws and wipes the queued copy before the
/// platform sees it. Does nothing for an empty selection or a disposed buffer.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn clipboard_cut(buffer: Signal<EditBuffer>) {
    if !buffer.is_alive() {
        return;
    }
    let out = outbox();
    let pending = untrack(|| {
        buffer.with(|b| {
            let range = b.selection();
            if range.is_empty() || b.is_secret() {
                return None;
            }
            let serial = out.next_serial();
            out.push(PlatformRequest::Copy {
                text: b.selected_text().to_owned(),
                sensitive: false,
                serial,
            });
            Some(PendingCut {
                serial,
                buffer,
                revision: b.revision(),
                range,
                element: None,
            })
        })
    });
    if pending.is_some() {
        *out.cut.borrow_mut() = pending;
    }
}

/// Queues a [`PlatformRequest::Paste`]: the platform reads the clipboard and answers with
/// [`App::paste`](crate::App::paste).
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn clipboard_paste() {
    outbox().push(PlatformRequest::Paste);
}

/// Queues a [`PlatformRequest::ShowKeyboard`], for a tap on the field that already has focus, as
/// the user may have closed the keyboard.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn show_keyboard() {
    outbox().push(PlatformRequest::ShowKeyboard);
}

/// What the keyboard was last told about the focused field, in bytes, which are cheap to compare
/// on every flush.
///
/// Its `Debug` prints the config, the revision and, for a field not of a secret kind, the
/// selection's length; never a position.
#[derive(Clone, PartialEq)]
pub(crate) struct Reported {
    /// As [`InputConfig::for_keyboard`] gives it.
    pub config: InputConfig,
    pub revision: u64,
    pub selection: Range<usize>,
    pub composing: Option<Range<usize>>,
}

impl fmt::Debug for Reported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("Reported");
        s.field("config", &self.config)
            .field("revision", &self.revision);
        if !self.config.kind.holds_secret(false) {
            s.field("selection_len", &self.selection.len());
        }
        s.finish_non_exhaustive()
    }
}

impl Reported {
    pub(crate) fn of(config: InputConfig, b: &EditBuffer) -> Reported {
        Reported {
            config: config.for_keyboard(b.is_secret()),
            revision: b.revision(),
            selection: b.selection(),
            composing: b.composing(),
        }
    }
}

/// The keyboard's view of the focus, kept by the app between calls.
#[derive(Default)]
pub(crate) struct ImeState {
    /// The field the keyboard was last started for.
    pub focused: Option<ElementId>,
    pub reported: Option<Reported>,
    /// Open `beginBatchEdit`s: selection reports wait until the outermost end.
    pub batch: u32,
    /// An edit or key command ran since the last report: report even an unchanged selection, as the
    /// keyboard may expect another (a caret it put inside a grapheme is rounded).
    pub pending: bool,
    /// The edit filter changed a keyboard edit: the next report restarts input.
    pub restart: bool,
    /// The x that Up and Down aim for, valid only while the caret is where the last of them put it
    /// in the same text.
    pub goal: Option<Goal>,
}

/// Its `Debug` prints the revision only: `x` is a caret position and `focus` an offset.
#[derive(Clone, Copy)]
pub(crate) struct Goal {
    pub x: f32,
    pub focus: usize,
    pub revision: u64,
}

impl fmt::Debug for Goal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Goal")
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl ImeState {
    /// Forgets the field, its batch and its goal.
    pub(crate) fn clear(&mut self) {
        *self = ImeState::default();
    }
}

/// The selection and text length the keyboard is told, in UTF-16 code units.
pub(crate) fn ime_selection(b: &EditBuffer) -> (ImeSelection, usize) {
    let (start, end) = b.selection_utf16();
    (
        ImeSelection {
            start,
            end,
            composing: b.composing_utf16(),
        },
        b.len_utf16(),
    )
}

#[cfg(test)]
mod tests;
