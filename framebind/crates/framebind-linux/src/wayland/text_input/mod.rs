//! `zwp_text_input_v3`, the compositor's channel to the user's input method (IBus, Fcitx, an
//! on-screen keyboard), as plain values: the events the shell decodes ([`TextInputSignal`]), the
//! state the protocol double-buffers until its `done` ([`TextInputState`]), and the requests the
//! shell then sends ([`Outgoing`]). Built on every target, so its tests run on any machine; the
//! shell's objects are in `client` (Linux only).
//!
//! **Secure entry**. A field that holds a secret (`InputKind::holds_secret`,
//! masked or revealed) gets no input method: the host disables text input for it, so no input
//! method sees its keys, and it types through `wl_keyboard` with xkbcommon. Nothing of it is sent:
//! no surrounding text, no content type, no cursor rectangle. A `done` that comes while such a
//! field has the focus changes nothing. Whether the compositor gives the keys back to
//! `wl_keyboard` once text input is disabled is its own, and no test checks it.
//!
//! **Every event is hostile input** (`docs/host-contract.md` §14 duty 6). A text is refused when
//! it is longer than [`MAX_IME_TEXT_BYTES`] or not UTF-8: `wayland-client` decodes an event's
//! string with `String::from_utf8_lossy`, so a byte that is not UTF-8 reaches the host as U+FFFD,
//! and a text that holds U+FFFD is refused with it (a U+FFFD the input method meant is refused
//! too). A preedit's cursor must be the protocol's hidden `-1, -1` or two byte offsets on code
//! points of its text. A refused event drops the whole `done` it belongs to: nothing of it
//! reaches the app. A delete's lengths are checked against the app's text when the `done`
//! applies (`shell_input::text_input`).
//!
//! **Wiping** (rule 8). The host's own copies of the texts are held in buffers that wipe
//! themselves: a text the next event of its kind replaces, one a refusal or a `leave` drops, and
//! the surrounding text until the shell hands it to its request. A text the `done` hands to the
//! app moves into the edit, with no copy. Not wiped by the host: the C string each event's text
//! is read from (the `String` that `wayland-client`'s `from_utf8_lossy(..).into_owned()` makes
//! of it is the host's, and wiped), and the C string `wayland-client` makes of the surrounding
//! text the shell sends; the `ZeroOnFree` allocator zeroes those blocks as they are freed
//! (`docs/host-contract.md` §14 duty 10), and an app that turns it off keeps them.
//! `WAYLAND_DEBUG=1`, which the user sets, makes `libwayland-client` print every request and
//! event, these texts among them.
//!
//! **A field that allows no copy** (`InputConfig::copy_allowed` false) says that its text stays in
//! it: no surrounding text is sent of it, and its content type carries `sensitive_data`.
//!
//! **The serial.** After a `done` whose serial is not our count of commits the state is not sent
//! (the protocol): it is owed, and sent at the next `done` whose serial is, or with the app's next
//! change.
//!
//! **A `done` from before the app moved the focus** has a serial below the commit that enables the
//! new field: the input method meant it for the field before. Its delete and its preedit are
//! dropped, and so is the commit that ends a preedit the field before kept as typed text. Any other
//! commit is text the user typed ahead of the round trip, and it goes where a key pressed then goes,
//! to the field with the focus. A field that starts again in place (a filter, the app's own
//! change) drops nothing.
//!
//! The manager is bound at version 1: from version 2 a cursor rectangle applies only at the next
//! `wl_surface.commit`, which the render thread alone sends (`wayland::frames`). Version 1 has no
//! `show_input_panel`, so the app's `ShowKeyboard` asks nothing of an on-screen keyboard.

use framebind_core::image::Zeroizing;
use framebind_core::{Capitalize, InputConfig, InputKind};

pub(crate) mod offsets;

#[cfg(target_os = "linux")]
pub(super) mod client;

use crate::wayland::seat::WindowFocus;
use crate::wayland::window::WindowId;
use offsets::{Surrounding, units_after, units_of};

/// The longest text the host takes from one `preedit_string` or `commit_string`, in bytes: the
/// protocol's own bound on surrounding text. Longer is refused whole.
pub(crate) const MAX_IME_TEXT_BYTES: usize = 4_000;

/// The protocol's `content_hint` bits the host sends (`text-input-unstable-v3.xml`).
pub(crate) mod hint {
    /// `completion`: suggest word completions.
    pub(crate) const COMPLETION: u32 = 0x1;
    /// `spellcheck`: suggest word corrections.
    pub(crate) const SPELLCHECK: u32 = 0x2;
    /// `auto_capitalization`: upper case at the start of a sentence.
    pub(crate) const AUTO_CAPITALIZATION: u32 = 0x4;
    /// `titlecase`: upper case at the start of each word.
    pub(crate) const TITLECASE: u32 = 0x20;
    /// `sensitive_data`: what is typed is not to be stored.
    pub(crate) const SENSITIVE_DATA: u32 = 0x80;
    /// `multiline`: the field takes several lines.
    pub(crate) const MULTILINE: u32 = 0x200;
}

/// The protocol's `content_purpose` values the host sends.
pub(crate) mod purpose {
    /// `normal`.
    pub(crate) const NORMAL: u32 = 0;
    /// `number`: a number, with its separator and sign.
    pub(crate) const NUMBER: u32 = 3;
    /// `url`.
    pub(crate) const URL: u32 = 5;
    /// `email`.
    pub(crate) const EMAIL: u32 = 6;
}

/// What `set_content_type` says of a field: the `content_hint` bits and the `content_purpose`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ContentType {
    pub(crate) hint: u32,
    pub(crate) purpose: u32,
}

/// The content type of a field with `config` (the keyboard's config, `App::input_config`), or
/// `None` for one that holds a secret: it gets no input method. Completion and spelling are
/// offered only where the field asks for suggestions and allows a copy; a field that allows none
/// says that its text stays in it, and carries `sensitive_data`. Email, URL and number fields
/// capitalize nothing.
pub(crate) fn content_type(config: &InputConfig) -> Option<ContentType> {
    let purpose = match config.kind {
        InputKind::Secret { .. } => return None,
        InputKind::Text | InputKind::Multiline => purpose::NORMAL,
        InputKind::Email => purpose::EMAIL,
        InputKind::Url => purpose::URL,
        InputKind::Number => purpose::NUMBER,
    };
    let mut hint = 0;
    if !config.copy_allowed {
        hint |= hint::SENSITIVE_DATA;
    } else if config.suggestions {
        hint |= hint::COMPLETION | hint::SPELLCHECK;
    }
    if purpose == purpose::NORMAL {
        hint |= match config.capitalize {
            Capitalize::None => 0,
            Capitalize::Sentences => hint::AUTO_CAPITALIZATION,
            Capitalize::Words => hint::TITLECASE,
        };
    }
    if config.kind == InputKind::Multiline {
        hint |= hint::MULTILINE;
    }
    Some(ContentType { hint, purpose })
}

/// The cursor rectangle of a box `[x, y, width, height]` in window px, in surface-local units at
/// `scale` px each: the edges rounded outwards. `None` for a value that is not finite or a box
/// outside `i32`'s range. A secret's box (`[0, y, 0, height]`, D-SEC-20) keeps its zero width;
/// the host sends none for a secret.
pub(crate) fn cursor_rectangle(rect: [f32; 4], scale: f32) -> Option<[i32; 4]> {
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    let [x, y, w, h] = rect.map(|v| v / scale);
    // 2^31: the first value past `i32::MAX`, exact as an `f32`.
    let to_i32 = |v: f32| {
        (v.is_finite() && (-2_147_483_648.0..2_147_483_648.0).contains(&v)).then_some(v as i32)
    };
    Some([
        to_i32(x.floor())?,
        to_i32(y.floor())?,
        to_i32(w.max(0.0).ceil())?,
        to_i32(h.max(0.0).ceil())?,
    ])
}

/// The windows an event of the text input is for: the one to tell of a leave first, and the one
/// the event goes to. `entered` is `Some` for an enter, with the window of its surface (`None`
/// for a surface the host did not make: the event then goes to no window). A leave goes to the
/// window the focus was in, and any other event to the window it is in.
pub(crate) fn route(
    focus: &mut WindowFocus,
    entered: Option<Option<WindowId>>,
    leave: bool,
) -> (Option<WindowId>, Option<WindowId>) {
    match entered {
        Some(window) => (focus.enter(window), window),
        None if leave => (None, focus.leave()),
        None => (None, focus.window()),
    }
}

/// One event of `zwp_text_input_v3`, as plain values. A text is its bytes, wiped when the signal
/// drops. No `Debug`: the texts are typed text.
pub(crate) enum TextInputSignal {
    /// The text input's focus is on the window.
    Enter,
    /// It left the window.
    Leave,
    /// The host released its text input object with its seat: it left the window, and the next
    /// object counts its commits from 0.
    Released,
    /// `preedit_string`: the composing text, with its cursor's byte offsets (`-1, -1` hides it).
    Preedit {
        text: Zeroizing<Vec<u8>>,
        cursor_begin: i32,
        cursor_end: i32,
    },
    /// `commit_string`: the text to insert.
    Commit { text: Zeroizing<Vec<u8>> },
    /// `delete_surrounding_text`: bytes before and after the cursor, outside the selection.
    Delete { before: u32, after: u32 },
    /// `done`: apply what came since the last one. `serial` is the count of our commits the
    /// compositor knew.
    Done { serial: u32 },
}

/// A composing text the input method sent, with its cursor in UTF-16 units from the text's
/// start: `None` when hidden (the caret goes to its end).
pub(crate) struct Preedit {
    pub(crate) text: Zeroizing<String>,
    pub(crate) cursor: Option<(usize, usize)>,
}

/// What a `done` asks of the field, checked but for the delete, which is checked against the
/// app's text when it applies. Applied in the protocol's order: the shown preedit removed, the
/// delete, the commit, then the new preedit.
pub(crate) struct DoneEdit {
    /// The preedit of the last `done` is shown and goes first.
    pub(crate) remove_preedit: bool,
    /// Bytes to delete before and after the cursor.
    pub(crate) delete: Option<(u32, u32)>,
    /// The text to insert.
    pub(crate) commit: Option<Zeroizing<String>>,
    /// The new composing text.
    pub(crate) preedit: Option<Preedit>,
}

/// What the app wants of the text input now, and what the shell sends for it.
#[derive(Default)]
pub(crate) struct FieldView {
    /// The text around the cursor; `None` when it cannot be read.
    pub(crate) surrounding: Option<Surrounding>,
    /// The caret's rectangle; `None` when it cannot be measured.
    pub(crate) rectangle: Option<[i32; 4]>,
}

/// The requests the shell sends next, in this order ([`Outgoing::into_requests`]): `enable` or
/// `disable`, `set_content_type`, `set_surrounding_text`, `set_text_change_cause`,
/// `set_cursor_rectangle`, then `commit`. No `Debug`: the surrounding text is the field's.
#[derive(Default)]
pub(crate) struct Outgoing {
    /// `Some(true)` for `enable`, `Some(false)` for `disable`.
    pub(crate) enable: Option<bool>,
    pub(crate) content: Option<ContentType>,
    pub(crate) surrounding: Option<Surrounding>,
    /// The change came from the app, not the input method (`change_cause.other`).
    pub(crate) cause_other: bool,
    pub(crate) rectangle: Option<[i32; 4]>,
    pub(crate) commit: bool,
}

impl Outgoing {
    /// Whether nothing is to be sent.
    pub(crate) fn is_empty(&self) -> bool {
        !self.commit
    }

    /// The requests, in the order the shell sends them.
    pub(crate) fn into_requests(self) -> impl Iterator<Item = Request> {
        let enable = self.enable.map(|on| {
            if on {
                Request::Enable
            } else {
                Request::Disable
            }
        });
        [
            enable,
            self.content.map(Request::ContentType),
            self.surrounding.map(Request::Surrounding),
            self.cause_other.then_some(Request::CauseOther),
            self.rectangle.map(Request::CursorRectangle),
            self.commit.then_some(Request::Commit),
        ]
        .into_iter()
        .flatten()
    }
}

/// One request of `zwp_text_input_v3`. No `Debug`: the surrounding text is the field's.
pub(crate) enum Request {
    Enable,
    Disable,
    ContentType(ContentType),
    Surrounding(Surrounding),
    /// `set_text_change_cause(other)`.
    CauseOther,
    CursorRectangle([i32; 4]),
    Commit,
}

/// The events since the last `done`, double-buffered as the protocol says: a newer event of a
/// kind replaces the older, whose text wipes itself as it drops.
#[derive(Default)]
struct Pending {
    preedit: Option<Preedit>,
    commit: Option<Zeroizing<String>>,
    delete: Option<(u32, u32)>,
    /// An event since the last `done` was refused: the whole `done` is dropped.
    refused: bool,
}

/// The text input of the window as the protocol sees it (module docs).
#[derive(Default)]
pub(crate) struct TextInputState {
    /// The text input's focus is on the window: the compositor takes requests.
    entered: bool,
    /// An `enable` was asked since the last enter, and no `disable` since.
    enabled: bool,
    /// The content type of the focused field; `None` without one or for a secret.
    wanted: Option<ContentType>,
    /// The commits the shell has sent: the serial a `done` compares with.
    commits: u32,
    pending: Pending,
    /// The last `done` left a preedit in the field.
    preedit_shown: bool,
    /// Whether the last `done`'s serial was our count, until the state it caused is sent.
    last_done_current: Option<bool>,
    /// A change of the field was not sent after a `done` with another serial: it is sent at the
    /// next `done` with ours, or with the app's next change.
    owed: bool,
    /// A `done` was refused: the input method's idea of the field is wrong, so it starts again.
    restart_owed: bool,
    /// The caret's rectangle last asked to be sent.
    rectangle: Option<[i32; 4]>,
    /// The commit that enables the field the app moved the focus to, until a `done` that knew it
    /// came (module docs).
    moved_at: Option<u32>,
    /// The field before kept the preedit as typed text, and the input method has not ended it yet.
    kept_preedit: bool,
    /// An `enable` was asked: the app's field ends its composition, as for a new connection.
    reset_owed: bool,
    out: Outgoing,
}

impl TextInputState {
    /// Whether an `enable` is asked or in force.
    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Whether the input method's preedit is in the field.
    pub(crate) fn shows_preedit(&self) -> bool {
        self.preedit_shown
    }

    /// Forgets the shown preedit: the app ended it.
    pub(crate) fn forget_preedit(&mut self) {
        self.preedit_shown = false;
    }

    /// A key kept the shown preedit as typed. When it then moves the focus, the input method's end of
    /// that preedit is not for the new field.
    pub(crate) fn preedit_kept(&mut self) {
        self.kept_preedit |= self.preedit_shown;
        self.preedit_shown = false;
    }

    /// The edits of a `done` reached the field: whether a preedit shows now.
    pub(crate) fn preedit_applied(&mut self, shown: bool) {
        self.preedit_shown = shown;
    }

    /// A `done`'s edits were refused (an event the state took, or a delete the field's text did
    /// not allow): the shell starts the input method again.
    pub(crate) fn done_refused(&mut self) {
        self.restart_owed = true;
    }

    /// Whether a refused `done` asks for the input method to start again, once.
    pub(crate) fn take_restart(&mut self) -> bool {
        std::mem::take(&mut self.restart_owed)
    }

    /// The requests to send now, counted as one commit; `None` when there are none.
    pub(crate) fn take_outgoing(&mut self) -> Option<Outgoing> {
        if self.out.is_empty() {
            return None;
        }
        self.commits = self.commits.wrapping_add(1);
        Some(std::mem::take(&mut self.out))
    }

    /// The text input's focus came to the window: a focused field is enabled again with
    /// `view`'s state; with none, or a secret, text input is disabled, since an `enable` sent
    /// before stays in force until a `disable`.
    pub(crate) fn enter(&mut self, view: impl FnOnce() -> FieldView) {
        self.entered = true;
        self.pending = Pending::default();
        match self.wanted {
            Some(content) => self.plan_enable(content, view()),
            None => self.send_disable(),
        }
    }

    /// The focus left the window: the compositor takes no requests until the next enter, and
    /// what is pending is dropped. True when a preedit was shown: the shell removes it.
    pub(crate) fn leave(&mut self) -> bool {
        self.entered = false;
        self.enabled = false;
        self.rectangle = None;
        self.pending = Pending::default();
        self.out = Outgoing::default();
        self.last_done_current = None;
        self.owed = false;
        self.restart_owed = false;
        self.moved_at = None;
        self.kept_preedit = false;
        std::mem::take(&mut self.preedit_shown)
    }

    /// The host released its text input object: a leave, and the next object's commits count
    /// from 0.
    pub(crate) fn released(&mut self) -> bool {
        self.commits = 0;
        self.leave()
    }

    /// The app moved the focus, and [`TextInputState::start`] follows: a `done` from before the
    /// compositor hears of it was for the field before (module docs).
    pub(crate) fn focus_moved(&mut self) {
        if self.entered {
            self.kept_preedit |= self.preedit_shown;
            self.moved_at = Some(self.commits.wrapping_add(1));
        }
    }

    /// The app (re)started input on a field of `content`, or on one with no input method (a
    /// secret), or the focus left the fields (`None`): enable it, with `view`'s state, or disable
    /// text input.
    pub(crate) fn start(&mut self, content: Option<ContentType>, view: impl FnOnce() -> FieldView) {
        self.wanted = content;
        self.preedit_shown = false;
        self.last_done_current = None;
        self.owed = false;
        if !self.entered {
            return;
        }
        match content {
            Some(content) => self.plan_enable(content, view()),
            None => self.plan_disable(),
        }
    }

    /// Enables the focused field again with `view`'s state, so the input method starts over:
    /// the app ended its preedit on its own (`shell_input::text_input`).
    pub(crate) fn restart(&mut self, view: impl FnOnce() -> FieldView) {
        self.start(self.wanted, view);
    }

    /// The edits of the last `done` were applied and the requests they made taken: a later
    /// change is the app's own. A state owed since a `done` with another serial is sent now,
    /// with `view`, when this one had ours and its edits sent none.
    pub(crate) fn done_applied(&mut self, view: impl FnOnce() -> FieldView) {
        if self.last_done_current.take() == Some(true) && self.owed && self.enabled {
            self.send_view(view(), false);
        }
    }

    /// Whether an `enable` was asked since the last call: the shell then gives the app's field
    /// `ImeEdit::Reset`, so a composition the input method left ends as typed text.
    pub(crate) fn take_reset(&mut self) -> bool {
        std::mem::take(&mut self.reset_owed)
    }

    /// The caret's rectangle, measured again after the frame that laid out a change: it is sent
    /// when it differs from the last one asked for.
    pub(crate) fn rectangle_measured(&mut self, rectangle: Option<[i32; 4]>) {
        if !self.enabled || self.owed || rectangle.is_none() || rectangle == self.rectangle {
            return;
        }
        self.rectangle = rectangle;
        self.out.rectangle = rectangle;
        self.out.commit = true;
    }

    /// The focused field's selection, composition or text changed: send its state again. A
    /// change a `done` caused is sent only when that `done` had our count of commits (the
    /// protocol), and is owed otherwise; any other change is sent with the cause `other`.
    pub(crate) fn selection_changed(&mut self, view: impl FnOnce() -> FieldView) {
        let from_done = self.last_done_current.take();
        if !self.enabled {
            return;
        }
        if from_done == Some(false) {
            self.owed = true;
            return;
        }
        self.send_view(view(), from_done.is_none());
    }

    /// Asks for `view`'s surrounding text and caret to be sent; `other` for a change the input
    /// method did not cause.
    fn send_view(&mut self, view: FieldView, other: bool) {
        self.owed = false;
        self.out.surrounding = view.surrounding;
        self.out.rectangle = view.rectangle;
        self.rectangle = view.rectangle;
        self.out.cause_other |= other;
        self.out.commit = true;
    }

    /// One event of the text input; a `done` returns what it asks of the field, once checked.
    /// `secret_focused` says whether the focused field holds a secret or takes no keyboard (no
    /// field, or a read-only one): a `done` then changes nothing.
    pub(crate) fn event(
        &mut self,
        signal: TextInputSignal,
        secret_focused: bool,
    ) -> Option<DoneEdit> {
        match signal {
            TextInputSignal::Enter | TextInputSignal::Leave | TextInputSignal::Released => None,
            TextInputSignal::Preedit {
                text,
                cursor_begin,
                cursor_end,
            } => {
                let preedit =
                    checked_text(text).and_then(|text| preedit(text, cursor_begin, cursor_end));
                self.pending.refused |= preedit.is_none();
                self.pending.preedit = preedit;
                None
            }
            TextInputSignal::Commit { text } => {
                let text = checked_text(text);
                self.pending.refused |= text.is_none();
                self.pending.commit = text;
                None
            }
            TextInputSignal::Delete { before, after } => {
                self.pending.delete = (before != 0 || after != 0).then_some((before, after));
                None
            }
            TextInputSignal::Done { serial } => self.done(serial, secret_focused),
        }
    }

    /// The `done` with `serial` (module docs).
    fn done(&mut self, serial: u32, secret_focused: bool) -> Option<DoneEdit> {
        let pending = std::mem::take(&mut self.pending);
        let stale = self
            .moved_at
            .is_some_and(|at| serial.wrapping_sub(at).cast_signed() < 0);
        if !stale {
            self.moved_at = None;
            self.kept_preedit = false;
        }
        if !self.enabled || self.wanted.is_none() || secret_focused {
            return None;
        }
        let pending = if stale {
            self.typed_ahead(pending)?
        } else {
            pending
        };
        if pending.refused {
            self.done_refused();
            return None;
        }
        self.last_done_current = Some(serial == self.commits);
        let preedit = pending.preedit.filter(|p| !p.text.is_empty());
        Some(DoneEdit {
            remove_preedit: self.preedit_shown,
            delete: pending.delete,
            commit: pending.commit.filter(|text| !text.is_empty()),
            preedit,
        })
    }

    /// What a `done` from before the focus moved leaves for the new field: its commit alone, and
    /// nothing when it was about the text of the field before (module docs).
    fn typed_ahead(&mut self, pending: Pending) -> Option<Pending> {
        let composes = pending.preedit.is_some_and(|p| !p.text.is_empty());
        let kept = self.kept_preedit;
        if pending.commit.is_some() || !composes {
            self.kept_preedit = false;
        }
        let commit = pending.commit?;
        if kept || pending.delete.is_some() || pending.refused {
            return None;
        }
        Some(Pending {
            commit: Some(commit),
            ..Pending::default()
        })
    }

    fn plan_enable(&mut self, content: ContentType, view: FieldView) {
        self.enabled = true;
        self.owed = false;
        self.reset_owed = true;
        self.rectangle = view.rectangle;
        self.out = Outgoing {
            enable: Some(true),
            content: Some(content),
            surrounding: view.surrounding,
            cause_other: false,
            rectangle: view.rectangle,
            commit: true,
        };
    }

    fn plan_disable(&mut self) {
        if self.enabled {
            self.send_disable();
        }
    }

    fn send_disable(&mut self) {
        self.enabled = false;
        self.owed = false;
        self.rectangle = None;
        self.out = Outgoing {
            enable: Some(false),
            commit: true,
            ..Outgoing::default()
        };
    }
}

/// `bytes` as a text the host takes, or `None` (wiped) when it is longer than
/// [`MAX_IME_TEXT_BYTES`], is not UTF-8, or holds U+FFFD, which is what `wayland-client` made of
/// bytes that were not (module docs).
fn checked_text(mut bytes: Zeroizing<Vec<u8>>) -> Option<Zeroizing<String>> {
    if bytes.len() > MAX_IME_TEXT_BYTES {
        return None;
    }
    let text = match String::from_utf8(std::mem::take(&mut *bytes)) {
        Ok(text) => Zeroizing::new(text),
        Err(refused) => {
            drop(Zeroizing::new(refused.into_bytes()));
            return None;
        }
    };
    (!text.contains(char::REPLACEMENT_CHARACTER)).then_some(text)
}

/// The preedit `text` with its cursor in UTF-16 units, or `None` for a cursor that is neither
/// hidden (`-1, -1`) nor two byte offsets on code points of `text`. The two may come in either
/// order.
fn preedit(text: Zeroizing<String>, begin: i32, end: i32) -> Option<Preedit> {
    let cursor = if (begin, end) == (-1, -1) {
        None
    } else {
        let unit = |byte: i32| units_after(&text, usize::try_from(byte).ok()?);
        let (begin, end) = (unit(begin)?, unit(end)?);
        Some((begin.min(end), begin.max(end))).filter(|&c| c != (units_of(&text), units_of(&text)))
    };
    Some(Preedit { text, cursor })
}

#[cfg(test)]
mod tests;
