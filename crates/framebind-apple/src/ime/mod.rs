//! The text input connection's rules: what a field asks of the keyboard (the editor's traits),
//! the edits the text system makes (the ops of `framebind_host_ime_edit`), and the platform
//! requests as `framebind_host_take_request` hands them to the shell, and the checks of the text
//! and geometry queries.
//!
//! The shell's values are hostile input: [`edit`] gives `None` for anything it does not know, so
//! the call changes nothing. The request kinds and edit ops have Android's numbers
//! (`framebind-android`'s `ime` module), and the two hosts' docs name each other.
//!
//! A sensitive copy and its clear are refused on every target but the iPhone ([`is_refused`]).
//!
//! A request's text is wiped when the request drops. No type here derives `Debug`: a request of
//! a secret field prints its kind only, because its selection is the secret's length, and a
//! sensitive copy prints no length.

use std::fmt;

use framebind_core::{
    Capitalize, EnterAction, Haptic, ImeEdit, ImeSelection, InputConfig, InputKind,
    MAX_SHARE_TEXT_BYTES, MAX_URL_BYTES, MenuAction, PlatformRequest, URL_SCHEMES,
};
use framebind_host::utf16::decode_utf16;
use zeroize::Zeroize;

use crate::codes::{
    CAPITALIZE_NONE, CAPITALIZE_SENTENCES, CAPITALIZE_WORDS, EDIT_ACTION, EDIT_BEGIN_BATCH,
    EDIT_COMMIT, EDIT_COMPOSE, EDIT_END_BATCH, EDIT_FINISH_COMPOSING, EDIT_MENU, EDIT_RESET,
    EDIT_SET_SELECTION, EDITOR_MULTILINE, EDITOR_NO_SUGGESTIONS, EDITOR_NO_WRITING_TOOLS,
    EDITOR_SECURE, HAPTIC_CONFIRM, HAPTIC_LONG_PRESS, HAPTIC_REJECT, HAPTIC_SELECTION, HAPTIC_TAP,
    HAPTIC_THRESHOLD, HAPTIC_TOGGLE_OFF, HAPTIC_TOGGLE_ON, KEYBOARD_ASCII, KEYBOARD_DEFAULT,
    KEYBOARD_EMAIL, KEYBOARD_NUMBERS, KEYBOARD_URL, MAX_IME_QUERY_UNITS, MENU_COPY, MENU_CUT,
    MENU_PASTE, MENU_SELECT_ALL, REQUEST_CLEAR_CLIPBOARD, REQUEST_COPY, REQUEST_HAPTIC,
    REQUEST_HIDE_KEYBOARD, REQUEST_OPEN_APP_SETTINGS, REQUEST_OPEN_URL, REQUEST_PASTE,
    REQUEST_RESTART_INPUT, REQUEST_SELECTION_CHANGED, REQUEST_SHARE_TEXT, REQUEST_SHOW_KEYBOARD,
    REQUEST_START_INPUT, REQUEST_TRAITS_CHANGED, RETURN_DEFAULT, RETURN_DONE, RETURN_GO,
    RETURN_NEXT, RETURN_SEARCH, RETURN_SEND,
};
use crate::content_type::content_type;

#[cfg(test)]
mod tests;

/// What a field asks of the keyboard, as `FramebindEditorInfo` carries it: the keyboard, the
/// return key, the capitals (the header's `FRAMEBIND_KEYBOARD_*`, `_RETURN_*` and
/// `_CAPITALIZE_*` codes) and the `FRAMEBIND_EDITOR_*` flag bits; and last the content type,
/// which `framebind_host_content_type` answers, so another hint reloads the keyboard too.
pub(crate) type Traits = (i32, i32, i32, u32, i32);

/// `FramebindRequest`, as `framebind_host.h` declares it.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct WireRequest {
    pub(crate) kind: i32,
    pub(crate) flags: u32,
    pub(crate) numbers: [i64; 4],
    pub(crate) text_units: usize,
}

/// `FramebindEditorInfo`, as `framebind_host.h` declares it.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct WireEditorInfo {
    pub(crate) keyboard: i32,
    pub(crate) return_key: i32,
    pub(crate) capitalize: i32,
    pub(crate) flags: u32,
    pub(crate) selection_start: i64,
    pub(crate) selection_end: i64,
    pub(crate) composing_start: i64,
    pub(crate) composing_end: i64,
    pub(crate) len_utf16: i64,
}

/// `FramebindRect`, as `framebind_host.h` declares it: a box in window px. No `Debug`: a box is
/// measured from the field's text.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct WireRect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

/// The UTF-16 range of a text or geometry query, or `None` for a negative offset or an `end`
/// before `start`. Offsets past the text are kept: the core holds them to the text.
pub(crate) fn query_range(start: i64, end: i64) -> Option<(usize, usize)> {
    let (start, end) = (usize::try_from(start).ok()?, usize::try_from(end).ok()?);
    (start <= end).then_some((start, end))
}

/// `end`, held to [`MAX_IME_QUERY_UNITS`] units after `start`: a text query answers the start of
/// a longer range, as Android's `MAX_QUERY_UNITS` clamps one.
pub(crate) fn capped_end(start: usize, end: usize) -> usize {
    end.min(start.saturating_add(MAX_IME_QUERY_UNITS))
}

/// What a field with `config` asks of the keyboard. `config` is the field's config as the
/// keyboard is told it (`App::input_config`).
///
/// A secret, masked or revealed, has `EDITOR_SECURE`, `EDITOR_NO_SUGGESTIONS` and
/// `EDITOR_NO_WRITING_TOOLS` with the ASCII keyboard and no capitals: a reveal changes what the
/// framework draws, not what the system does with the input, so it changes no trait. A field that
/// allows no copy has `EDITOR_NO_SUGGESTIONS` and `EDITOR_NO_WRITING_TOOLS`: it says that its text
/// stays in the field, and both hand the text to a service of the system. Email, URL,
/// number and secret fields capitalize nothing. A multi-line field's Return types a newline, so
/// its return key is the default one.
pub(crate) fn editor_traits(config: &InputConfig) -> Traits {
    let secret = config.kind.holds_secret(false);
    let (keyboard, capitalize) = match config.kind {
        InputKind::Text | InputKind::Multiline => {
            (KEYBOARD_DEFAULT, capital_code(config.capitalize))
        }
        InputKind::Email => (KEYBOARD_EMAIL, CAPITALIZE_NONE),
        InputKind::Url => (KEYBOARD_URL, CAPITALIZE_NONE),
        InputKind::Number => (KEYBOARD_NUMBERS, CAPITALIZE_NONE),
        InputKind::Secret { .. } => (KEYBOARD_ASCII, CAPITALIZE_NONE),
    };
    let multiline = config.kind == InputKind::Multiline;
    let return_key = if multiline {
        RETURN_DEFAULT
    } else {
        return_code(config.action)
    };
    let mut flags = 0;
    if secret {
        flags |= EDITOR_SECURE;
    }
    if secret || !config.copy_allowed {
        flags |= EDITOR_NO_WRITING_TOOLS;
    }
    if secret || !config.copy_allowed || !config.suggestions {
        flags |= EDITOR_NO_SUGGESTIONS;
    }
    if multiline {
        flags |= EDITOR_MULTILINE;
    }
    let content = content_type(config.autofill);
    (keyboard, return_key, capitalize, flags, content)
}

fn capital_code(capitalize: Capitalize) -> i32 {
    match capitalize {
        Capitalize::None => CAPITALIZE_NONE,
        Capitalize::Sentences => CAPITALIZE_SENTENCES,
        Capitalize::Words => CAPITALIZE_WORDS,
    }
}

fn return_code(action: EnterAction) -> i32 {
    match action {
        EnterAction::Default => RETURN_DEFAULT,
        EnterAction::Done => RETURN_DONE,
        EnterAction::Next => RETURN_NEXT,
        EnterAction::Go => RETURN_GO,
        EnterAction::Search => RETURN_SEARCH,
        EnterAction::Send => RETURN_SEND,
    }
}

/// A `RETURN_*` code as an action; `None` for a number the header does not name.
fn enter_action(code: i64) -> Option<EnterAction> {
    let code = i32::try_from(code).ok()?;
    Some(match code {
        RETURN_DEFAULT => EnterAction::Default,
        RETURN_DONE => EnterAction::Done,
        RETURN_NEXT => EnterAction::Next,
        RETURN_GO => EnterAction::Go,
        RETURN_SEARCH => EnterAction::Search,
        RETURN_SEND => EnterAction::Send,
        _ => return None,
    })
}

/// A `MENU_*` code as an action; `None` for a number the header does not name.
fn menu_action(code: i64) -> Option<MenuAction> {
    let code = i32::try_from(code).ok()?;
    Some(match code {
        MENU_CUT => MenuAction::Cut,
        MENU_COPY => MenuAction::Copy,
        MENU_PASTE => MenuAction::Paste,
        MENU_SELECT_ALL => MenuAction::SelectAll,
        _ => return None,
    })
}

/// One `framebind_host_ime_edit` call as a keyboard edit, or `None` when any value is bad: an
/// unknown op (Android's region and surrounding deletes among them: UIKit never sends those), an
/// unknown action or menu code, a negative offset, a reversed selection, a cursor outside `i32`,
/// or a text that is missing, too long or not valid UTF-16. `text` is what the op needs for a
/// commit and a compose; an empty text is allowed (it deletes, or cancels a composition). Values
/// an op does not use are not looked at.
pub(crate) fn edit(op: i32, text: Option<&[u16]>, a: i64, b: i64) -> Option<ImeEdit> {
    let text = || text.and_then(decode_utf16);
    let offset = |v: i64| usize::try_from(v).ok();
    Some(match op {
        // The cursor is checked first: a refused call decodes no text.
        EDIT_COMMIT => ImeEdit::Commit {
            cursor: i32::try_from(a).ok()?,
            text: text()?,
        },
        EDIT_COMPOSE => ImeEdit::Compose {
            cursor: i32::try_from(a).ok()?,
            text: text()?,
        },
        EDIT_FINISH_COMPOSING => ImeEdit::FinishComposing,
        EDIT_SET_SELECTION => {
            let (start, end) = (offset(a)?, offset(b)?);
            if start > end {
                return None;
            }
            ImeEdit::SetSelection { start, end }
        }
        EDIT_BEGIN_BATCH => ImeEdit::BeginBatch,
        EDIT_END_BATCH => ImeEdit::EndBatch,
        EDIT_RESET => ImeEdit::Reset,
        EDIT_ACTION => ImeEdit::Action(enter_action(a)?),
        EDIT_MENU => ImeEdit::Menu(menu_action(a)?),
        _ => return None,
    })
}

/// One `framebind_host_ime_replace` call, checked: `HostCore::ime_replace`'s arguments.
pub(crate) struct Replacement {
    pub(crate) range: Option<(usize, usize)>,
    pub(crate) edit: ImeEdit,
    pub(crate) select: Option<(usize, usize)>,
}

/// The values of one `framebind_host_ime_replace` call, or `None` when any is bad: an op that is
/// no commit and no compose, a range or a selection that is neither (-1, -1), which is none, nor
/// two offsets in order, a selection with a commit or past the text's end, and a text [`edit`]
/// refuses.
pub(crate) fn replacement(
    op: i32,
    text: &[u16],
    range: (i64, i64),
    select: (i64, i64),
) -> Option<Replacement> {
    let pair = |ends| match ends {
        (-1, -1) => Some(None),
        (start, end) => query_range(start, end).map(Some),
    };
    let (range, select) = (pair(range)?, pair(select)?);
    let selects = select.is_none_or(|(_, end)| op == EDIT_COMPOSE && end <= text.len());
    if !(matches!(op, EDIT_COMMIT | EDIT_COMPOSE) && selects) {
        return None;
    }
    Some(Replacement {
        range,
        edit: edit(op, Some(text), 1, 0)?,
        select,
    })
}

#[cfg(test)]
thread_local! {
    /// How many texts [`wipe`] zeroed on this thread, for the tests.
    static WIPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many texts [`wipe`] has zeroed on this thread.
#[cfg(test)]
pub(crate) fn wipes() -> usize {
    WIPES.get()
}

/// Wipes `text` (`zeroize`) and counts the wipe in a test. The zeroing allocator the app installs
/// wipes freed blocks too; this is the wipe of rule 8 for the host's own copies.
pub(crate) fn wipe(text: &mut String) {
    #[cfg(test)]
    WIPES.set(WIPES.get() + 1);
    text.zeroize();
}

/// One platform request as the shell takes it: a kind, flags, four numbers and, for a copy, its
/// text. Unused numbers are 0.
///
/// The text is wiped when this drops. `Debug` prints no text, and for a field that holds a secret
/// no number either (a selection is the secret's length).
pub(crate) struct Request {
    pub(crate) kind: i32,
    pub(crate) flags: u32,
    pub(crate) numbers: [i64; 4],
    pub(crate) text: Option<String>,
    /// The request is about a secret field's selection.
    secret: bool,
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = f.debug_struct("Request");
        shown.field("kind", &self.kind);
        if self.secret {
            return shown.finish_non_exhaustive();
        }
        shown
            .field("flags", &self.flags)
            .field("numbers", &self.numbers);
        let sensitive_copy = self.kind == REQUEST_COPY && self.numbers[0] == 1;
        if sensitive_copy {
            return shown.finish_non_exhaustive();
        }
        shown
            .field("text_len", &self.text.as_ref().map(String::len))
            .finish()
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        if let Some(text) = &mut self.text {
            wipe(text);
        }
    }
}

impl Request {
    /// A request with no numbers and no text. `Request` has a `Drop`, so a request with more is
    /// made by setting fields on this, not by struct update.
    fn new(kind: i32) -> Request {
        Request {
            kind,
            flags: 0,
            numbers: [0; 4],
            text: None,
            secret: false,
        }
    }

    /// A request that carries `selection`: its start and end, then its composing range, or -1
    /// and -1 without one.
    fn with_selection(kind: i32, selection: ImeSelection, secret: bool) -> Request {
        let n = |v: usize| i64::try_from(v).unwrap_or(i64::MAX);
        let (composing_start, composing_end) = selection
            .composing
            .map_or((-1, -1), |(start, end)| (n(start), n(end)));
        let mut request = Request::new(kind);
        request.numbers = [
            n(selection.start),
            n(selection.end),
            composing_start,
            composing_end,
        ];
        request.secret = secret;
        request
    }
}

/// Whether this build is for an iPhone: the device target only, whose `target_env` and
/// `target_abi` are empty. Mac Catalyst (`macabi`), the simulators (`sim`) and the Mac
/// (`target_os = "macos"`) are not, so a target not named here refuses sensitive copies: the
/// refusal fails closed.
pub(crate) const ON_IPHONE: bool = cfg!(all(target_os = "ios", target_env = "", target_abi = ""));

/// Whether this host runs on an iPhone: built for the device target (`target`) and told so by the
/// shell (`framebind_host_set_device`, `told`). The same build runs on an Apple-silicon Mac too
/// ("Designed for iPhone", PlayCover), where the pasteboard is the Mac's, so the build alone does
/// not decide it; a host the shell has not told is not an iPhone.
pub(crate) fn is_iphone(target: bool, told: Option<bool>) -> bool {
    target && told == Some(true)
}

/// Whether a copy is refused: a sensitive one (a revealed secret's) everywhere but on an iPhone,
/// where the shell keeps it on the device and lets it expire. On Mac Catalyst the pasteboard is
/// the Mac's, which clipboard histories record, and the simulator can sync its pasteboard with
/// the Mac's (D-SEC-21).
pub(crate) fn refuses_sensitive(on_iphone: bool, sensitive: bool) -> bool {
    sensitive && !on_iphone
}

/// Whether `request` is dropped before the shell sees it: a sensitive copy where
/// [`refuses_sensitive`] refuses it, and there every clear, since the core queues a clear only
/// 60 s after a sensitive copy (`clipboard_copy`), so each belongs to a refused copy. No cut is
/// sensitive (`clipboard_cut` never cuts a secret). A dropped request's text is wiped with it.
pub(crate) fn is_refused(request: &Request, on_iphone: bool) -> bool {
    match request.kind {
        REQUEST_COPY => refuses_sensitive(on_iphone, request.numbers[0] == 1),
        REQUEST_CLEAR_CLIPBOARD => refuses_sensitive(on_iphone, true),
        _ => false,
    }
}

/// `r` as the shell reads it, or `None` for a platform fling, which this host never starts (it
/// runs the decay itself), and for a link that [`opens`] refuses or a text that [`shares`]
/// refuses, whose text is wiped.
///
/// - A start of input is `REQUEST_START_INPUT` when the focus moved and `REQUEST_RESTART_INPUT`
///   when the field that had it changed its config or text. Both carry the selection and the
///   composing range, and `REQUEST_TRAITS_CHANGED` when the field's traits differ from the last
///   ones a start carried (`last_traits`, none before the first).
/// - A selection change carries the same numbers. `config` is the focused field's config: for a
///   secret field the request prints no number.
/// - A copy carries 1 when sensitive and its serial, and its text; a clear carries its serial.
/// - A link and a share carry their text and no number; a haptic its `HAPTIC_*` number first.
pub(crate) fn encode(
    r: PlatformRequest,
    last_traits: &mut Option<Traits>,
    config: Option<&InputConfig>,
) -> Option<Request> {
    let serial = |serial: u64| i64::try_from(serial).unwrap_or(i64::MAX);
    Some(match r {
        PlatformRequest::StartInput {
            config: field,
            selection,
            focus_moved,
            ..
        } => {
            let traits = editor_traits(&field);
            let changed = last_traits.replace(traits) != Some(traits);
            let kind = if focus_moved {
                REQUEST_START_INPUT
            } else {
                REQUEST_RESTART_INPUT
            };
            let secret = field.kind.holds_secret(false);
            let mut request = Request::with_selection(kind, selection, secret);
            if changed {
                request.flags |= REQUEST_TRAITS_CHANGED;
            }
            request
        }
        PlatformRequest::SelectionChanged(selection) => {
            let secret = config.is_some_and(|c| c.kind.holds_secret(false));
            Request::with_selection(REQUEST_SELECTION_CHANGED, selection, secret)
        }
        PlatformRequest::HideKeyboard => Request::new(REQUEST_HIDE_KEYBOARD),
        PlatformRequest::ShowKeyboard => Request::new(REQUEST_SHOW_KEYBOARD),
        PlatformRequest::Paste => Request::new(REQUEST_PASTE),
        PlatformRequest::Copy {
            text,
            sensitive,
            serial: copy_serial,
        } => {
            let mut request = Request::new(REQUEST_COPY);
            request.numbers = [i64::from(sensitive), serial(copy_serial), 0, 0];
            request.text = Some(text);
            request
        }
        PlatformRequest::ClearClipboard { serial: clear } => {
            let mut request = Request::new(REQUEST_CLEAR_CLIPBOARD);
            request.numbers = [0, serial(clear), 0, 0];
            request
        }
        PlatformRequest::FlingStart { .. } | PlatformRequest::FlingStop { .. } => return None,
        // The host actions. A link or a text that breaks the rule is dropped, wiped first.
        PlatformRequest::OpenUrl { url } => with_text(REQUEST_OPEN_URL, url, opens)?,
        PlatformRequest::ShareText { text } => with_text(REQUEST_SHARE_TEXT, text, shares)?,
        PlatformRequest::Haptic(kind) => {
            let mut request = Request::new(REQUEST_HAPTIC);
            request.numbers[0] = haptic_number(kind);
            request
        }
        PlatformRequest::OpenAppSettings => Request::new(REQUEST_OPEN_APP_SETTINGS),
    })
}

/// A request of `kind` that carries `text`, or `None` when `allowed` refuses the text, which is
/// wiped then.
fn with_text(kind: i32, mut text: String, allowed: fn(&str) -> bool) -> Option<Request> {
    if !allowed(&text) {
        wipe(&mut text);
        return None;
    }
    let mut request = Request::new(kind);
    request.text = Some(text);
    Some(request)
}

/// Whether the shell may open `url`: core's rule for `open_url` checked again at the boundary. At
/// most `MAX_URL_BYTES`, printable ASCII only (no space, no control byte) with no `\`, a scheme of
/// `URL_SCHEMES` in lower case, as core queues it, and for a web link `//` and a host.
pub(crate) fn opens(url: &str) -> bool {
    if url.is_empty() || url.len() > MAX_URL_BYTES {
        return false;
    }
    if !url
        .bytes()
        .all(|b| (0x21..=0x7e).contains(&b) && b != b'\\')
    {
        return false;
    }
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    let web = matches!(scheme, "https" | "http");
    URL_SCHEMES.contains(&scheme) && (!web || names_a_host(rest))
}

/// Whether `rest`, what follows a web link's `scheme:`, is `//` and a host that is not empty: what
/// the authority (up to the first `/`, `?` or `#`) holds after its last `@` and before a port, or
/// between `[` and `]`.
fn names_a_host(rest: &str) -> bool {
    let Some(after) = rest.strip_prefix("//") else {
        return false;
    };
    let authority = after.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    match host.strip_prefix('[') {
        Some(bracketed) => bracketed.find(']').is_some_and(|end| end > 0),
        None => !host.is_empty() && !host.starts_with(':'),
    }
}

/// Whether the shell may share `text`: not empty, at most `MAX_SHARE_TEXT_BYTES`, no NUL.
pub(crate) fn shares(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_SHARE_TEXT_BYTES && !text.contains('\0')
}

/// A haptic's `HAPTIC_*` number.
fn haptic_number(kind: Haptic) -> i64 {
    match kind {
        Haptic::Tap => HAPTIC_TAP,
        Haptic::LongPress => HAPTIC_LONG_PRESS,
        Haptic::Selection => HAPTIC_SELECTION,
        Haptic::ToggleOn => HAPTIC_TOGGLE_ON,
        Haptic::ToggleOff => HAPTIC_TOGGLE_OFF,
        Haptic::Confirm => HAPTIC_CONFIRM,
        Haptic::Reject => HAPTIC_REJECT,
        Haptic::Threshold => HAPTIC_THRESHOLD,
    }
}
