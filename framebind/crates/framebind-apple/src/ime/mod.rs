//! What a field asks of the keyboard, the text system's edits, and the platform requests in the
//! form the shell takes them. Bad values from the shell are refused before they reach the app.
//!
//! A request's text is wiped when the request drops. [`Request`] prints no text, and no number of a
//! secret's selection, which gives away the secret's length. The wire types have no `Debug`.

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

/// What a field asks of the keyboard: the keyboard, the return key, the capitals, the `EDITOR_*`
/// flags and the content type. A new hint has to reload the keyboard, so the content type is here
/// too.
pub(crate) type Traits = (i32, i32, i32, u32, i32);

/// `FramebindRequest` in `framebind_host.h`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct WireRequest {
    pub(crate) kind: i32,
    pub(crate) flags: u32,
    pub(crate) numbers: [i64; 4],
    pub(crate) text_units: usize,
}

/// `FramebindEditorInfo` in `framebind_host.h`.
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

/// `FramebindRect` in `framebind_host.h`, in window px. No `Debug`: the box is measured from the
/// field's text.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct WireRect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

/// `None` for a negative offset and a reversed range. The core holds offsets to the text.
pub(crate) fn query_range(start: i64, end: i64) -> Option<(usize, usize)> {
    let (start, end) = (usize::try_from(start).ok()?, usize::try_from(end).ok()?);
    (start <= end).then_some((start, end))
}

/// `end`, at most [`MAX_IME_QUERY_UNITS`] units after `start`.
pub(crate) fn capped_end(start: usize, end: usize) -> usize {
    end.min(start.saturating_add(MAX_IME_QUERY_UNITS))
}

/// What a field with `config` asks of the keyboard.
///
/// A revealed secret has the traits of a masked one: the system must handle its input the same. A
/// field that allows no copy keeps its text to itself, so it has no suggestions and no Writing
/// Tools, which both hand the text to the system. Return types a newline in a field with several
/// lines, so its return key is the default one.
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

/// `None` for an unknown code.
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

/// `None` for an unknown code.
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

/// One `framebind_host_ime_edit` call as a keyboard edit. `None` for an unknown op or code, a bad
/// offset or cursor, and a text that is missing, too long or not valid UTF-16. An empty text is
/// valid: it deletes, or cancels a composition. Values the op does not use are not checked.
pub(crate) fn edit(op: i32, text: Option<&[u16]>, a: i64, b: i64) -> Option<ImeEdit> {
    let text = || text.and_then(decode_utf16);
    let offset = |v: i64| usize::try_from(v).ok();
    Some(match op {
        // The cursor comes first, so that a refused call decodes no text.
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

/// One `framebind_host_ime_replace` call, checked.
pub(crate) struct Replacement {
    pub(crate) range: Option<(usize, usize)>,
    pub(crate) edit: ImeEdit,
    pub(crate) select: Option<(usize, usize)>,
}

/// `None` for an op other than commit and compose, a range that is neither (-1, -1) nor two offsets
/// in order, a selection with a commit or past the text's end, and a text [`edit`] refuses.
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
    /// How many texts [`wipe`] zeroed.
    static WIPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn wipes() -> usize {
    WIPES.get()
}

/// Zeroes `text`. The app's allocator does so too, but an app can turn that off.
pub(crate) fn wipe(text: &mut String) {
    #[cfg(test)]
    WIPES.set(WIPES.get() + 1);
    text.zeroize();
}

/// One platform request as the shell takes it. Unused numbers are 0. The text is wiped on drop.
pub(crate) struct Request {
    pub(crate) kind: i32,
    pub(crate) flags: u32,
    pub(crate) numbers: [i64; 4],
    pub(crate) text: Option<String>,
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
    /// `Request` has a `Drop`, so struct update syntax does not work on it: callers set the fields
    /// they need.
    fn new(kind: i32) -> Request {
        Request {
            kind,
            flags: 0,
            numbers: [0; 4],
            text: None,
            secret: false,
        }
    }

    /// The numbers are the selection, then the composing range, or -1 and -1 without one.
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

/// Whether this build is for an iPhone or iPad. Mac Catalyst (`macabi`), the simulators (`sim`) and
/// the Mac are not, and neither is a target that is unknown here.
pub(crate) const ON_IPHONE: bool = cfg!(all(target_os = "ios", target_env = "", target_abi = ""));

/// Whether this host runs on an iPhone. The build alone does not decide it: an iPhone app also runs
/// on a Mac with Apple silicon, where the pasteboard is the Mac's. So the shell has to say so too
/// (`told`).
pub(crate) fn is_iphone(target: bool, told: Option<bool>) -> bool {
    target && told == Some(true)
}

/// A sensitive copy is refused everywhere but on an iPhone, where the shell keeps it on the device
/// and lets it expire. Clipboard histories record a Mac's pasteboard, and the simulator can sync
/// its own with the Mac's.
pub(crate) fn refuses_sensitive(on_iphone: bool, sensitive: bool) -> bool {
    sensitive && !on_iphone
}

/// Whether `request` is dropped before the shell sees it. The core queues a clear only after a
/// sensitive copy, so where those are refused every clear is refused too.
pub(crate) fn is_refused(request: &Request, on_iphone: bool) -> bool {
    match request.kind {
        REQUEST_COPY => refuses_sensitive(on_iphone, request.numbers[0] == 1),
        REQUEST_CLEAR_CLIPBOARD => refuses_sensitive(on_iphone, true),
        _ => false,
    }
}

/// `r` as the shell reads it. `None` for a platform fling, which this host does not run, and for a
/// link or a shared text that breaks the rules. The text is wiped then.
///
/// - The start of input and a selection change carry the selection and the composing range.
///   `REQUEST_TRAITS_CHANGED` says that the traits differ from `last_traits`.
/// - A copy carries 1 when it is sensitive, then its serial. A clear carries its serial in the same
///   place.
/// - A haptic carries its `HAPTIC_*` number.
///
/// `config` is the focused field's. For a secret, the request's `Debug` prints no number.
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

/// `None` when `allowed` refuses the text, which is wiped then.
fn with_text(kind: i32, mut text: String, allowed: fn(&str) -> bool) -> Option<Request> {
    if !allowed(&text) {
        wipe(&mut text);
        return None;
    }
    let mut request = Request::new(kind);
    request.text = Some(text);
    Some(request)
}

/// Whether the shell may open `url`. The core checked it when it was queued, and this checks it
/// again: at most `MAX_URL_BYTES` of printable ASCII with no `\`, a scheme of `URL_SCHEMES` in
/// lower case, and a host for a web link.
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

/// Whether `rest`, what follows a web link's `scheme:`, is `//` and a host that is not empty. The
/// host is what the authority holds after its last `@` and before a port, or between brackets.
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

/// Whether the shell may share `text`.
pub(crate) fn shares(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_SHARE_TEXT_BYTES && !text.contains('\0')
}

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
