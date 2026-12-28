//! The state of `zwp_text_input_v3`, the protocol for input methods (IBus, Fcitx, on-screen
//! keyboards).
//!
//! **Secret fields** get no input method. Text input is disabled for them and nothing about them is
//! sent. Whether the compositor then hands keys back to `wl_keyboard` is not checked.
//!
//! **Events are not trusted.** A text is refused if it is longer than [`MAX_IME_TEXT_BYTES`], not
//! UTF-8 or contains U+FFFD, which `wayland-client` puts in place of invalid bytes. A preedit's
//! cursor must be on character boundaries. One refused event drops the whole `done`.
//!
//! **Wiping.** The host's own copies of texts are wiped. The C strings of `libwayland-client` and
//! `wayland-client` are wiped only by the `ZeroOnFree` allocator. `WAYLAND_DEBUG=1` prints all of
//! them.
//!
//! **Serials.** After a `done` with an old serial the protocol forbids sending state. It is then
//! sent with the next current `done` or with the app's next change.
//!
//! **After a focus change** a `done` may still be meant for the previous field. Its delete and
//! preedit are dropped, and so is a commit that ends a preedit the previous field kept. Any other
//! commit is text typed ahead, and goes to the field that has the focus.
//!
//! Only version 1 is bound: from version 2 on a cursor rectangle needs a `wl_surface.commit`, which
//! only the render thread makes (`wayland::frames`).

use framebind_core::image::Zeroizing;
use framebind_core::{Capitalize, InputConfig, InputKind};

pub(crate) mod offsets;

#[cfg(target_os = "linux")]
pub(super) mod client;

use crate::wayland::seat::WindowFocus;
use crate::wayland::window::WindowId;
use offsets::{Surrounding, units_after, units_of};

/// In bytes. The protocol's limit for surrounding text.
pub(crate) const MAX_IME_TEXT_BYTES: usize = 4_000;

/// The `content_hint` bits that are sent.
pub(crate) mod hint {
    pub(crate) const COMPLETION: u32 = 0x1;
    pub(crate) const SPELLCHECK: u32 = 0x2;
    /// Upper case at the start of a sentence.
    pub(crate) const AUTO_CAPITALIZATION: u32 = 0x4;
    /// Upper case at the start of each word.
    pub(crate) const TITLECASE: u32 = 0x20;
    /// The input method must not store what is typed.
    pub(crate) const SENSITIVE_DATA: u32 = 0x80;
    pub(crate) const MULTILINE: u32 = 0x200;
}

/// The `content_purpose` values that are sent.
pub(crate) mod purpose {
    pub(crate) const NORMAL: u32 = 0;
    pub(crate) const NUMBER: u32 = 3;
    pub(crate) const URL: u32 = 5;
    pub(crate) const EMAIL: u32 = 6;
}

/// The arguments of `set_content_type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ContentType {
    pub(crate) hint: u32,
    pub(crate) purpose: u32,
}

/// The content type of a field, or `None` for a secret. Completion and spelling need a field that
/// wants suggestions and allows copies. A field that allows no copy is marked as sensitive.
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

/// Converts `[x, y, width, height]` from pixels to surface-local units, rounded outwards. `None` if
/// the result is not finite or does not fit an `i32`.
pub(crate) fn cursor_rectangle(rect: [f32; 4], scale: f32) -> Option<[i32; 4]> {
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    let [x, y, w, h] = rect.map(|v| v / scale);
    // 2^31, the first value past `i32::MAX`.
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

/// Updates `focus` and returns the window to send a leave, then the window the event is for.
///
/// `entered` is `Some` for an enter, with the surface's window or `None` for an unknown surface.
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

/// An event of `zwp_text_input_v3`. No `Debug`, because it holds typed text.
pub(crate) enum TextInputSignal {
    Enter,
    Leave,
    /// The host released the text input with its seat. A new one counts its commits from 0.
    Released,
    /// The cursor is in bytes. `-1, -1` hides it.
    Preedit {
        text: Zeroizing<Vec<u8>>,
        cursor_begin: i32,
        cursor_end: i32,
    },
    Commit {
        text: Zeroizing<Vec<u8>>,
    },
    /// Bytes before and after the cursor, outside the selection.
    Delete {
        before: u32,
        after: u32,
    },
    /// Applies the events since the last `done`. `serial` is the number of our commits the
    /// compositor had seen.
    Done {
        serial: u32,
    },
}

/// A preedit. The cursor is in UTF-16 units, or `None` when hidden.
pub(crate) struct Preedit {
    pub(crate) text: Zeroizing<String>,
    pub(crate) cursor: Option<(usize, usize)>,
}

/// The edits of a `done`, to apply in the order of the fields. The delete still has to be checked
/// against the field's text.
pub(crate) struct DoneEdit {
    /// Remove the preedit of the last `done`.
    pub(crate) remove_preedit: bool,
    /// In bytes before and after the cursor.
    pub(crate) delete: Option<(u32, u32)>,
    pub(crate) commit: Option<Zeroizing<String>>,
    pub(crate) preedit: Option<Preedit>,
}

/// What is sent about the focused field.
#[derive(Default)]
pub(crate) struct FieldView {
    /// `None` if it cannot be read or must not be sent.
    pub(crate) surrounding: Option<Surrounding>,
    /// `None` if it cannot be measured.
    pub(crate) rectangle: Option<[i32; 4]>,
}

/// The requests to send next. No `Debug`, because it holds the field's text.
#[derive(Default)]
pub(crate) struct Outgoing {
    /// `enable` if true, `disable` if false.
    pub(crate) enable: Option<bool>,
    pub(crate) content: Option<ContentType>,
    pub(crate) surrounding: Option<Surrounding>,
    /// The change came from the app and not from the input method.
    pub(crate) cause_other: bool,
    pub(crate) rectangle: Option<[i32; 4]>,
    pub(crate) commit: bool,
}

impl Outgoing {
    pub(crate) fn is_empty(&self) -> bool {
        !self.commit
    }

    /// The requests in the order to send them.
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

/// A request of `zwp_text_input_v3`. No `Debug`, because it holds the field's text.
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

/// The events since the last `done`. A newer one replaces an older one of its kind.
#[derive(Default)]
struct Pending {
    preedit: Option<Preedit>,
    commit: Option<Zeroizing<String>>,
    delete: Option<(u32, u32)>,
    /// An event was refused, so the whole `done` is dropped.
    refused: bool,
}

/// The window's text input. See the module docs.
#[derive(Default)]
pub(crate) struct TextInputState {
    /// The window has the text input's focus, so requests may be sent.
    entered: bool,
    /// Text input was enabled since the last enter and not disabled again.
    enabled: bool,
    /// The focused field's content type. `None` without a field and for a secret.
    wanted: Option<ContentType>,
    /// The number of commits sent, which a `done`'s serial is compared with.
    commits: u32,
    pending: Pending,
    /// A preedit shows in the field.
    preedit_shown: bool,
    /// Whether the last `done` had the current serial. Cleared once the change it caused was
    /// handled.
    last_done_current: Option<bool>,
    /// A change was held back because the last `done` had an old serial.
    owed: bool,
    /// A `done` was refused, so the input method has to start again.
    restart_owed: bool,
    /// The rectangle that was sent last.
    rectangle: Option<[i32; 4]>,
    /// The commit that enables a newly focused field. Set until a `done` has seen it.
    moved_at: Option<u32>,
    /// The previous field kept a preedit as typed text, and the input method has not ended it yet.
    kept_preedit: bool,
    /// The app's field has to end its composition because text input was enabled again.
    reset_owed: bool,
    out: Outgoing,
}

impl TextInputState {
    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) fn shows_preedit(&self) -> bool {
        self.preedit_shown
    }

    /// The app ended the preedit.
    pub(crate) fn forget_preedit(&mut self) {
        self.preedit_shown = false;
    }

    /// A key turned the preedit into typed text. If that key also moves the focus, the input
    /// method's end of the preedit is not for the new field.
    pub(crate) fn preedit_kept(&mut self) {
        self.kept_preedit |= self.preedit_shown;
        self.preedit_shown = false;
    }

    /// Whether a preedit shows after a `done` was applied.
    pub(crate) fn preedit_applied(&mut self, shown: bool) {
        self.preedit_shown = shown;
    }

    /// A `done` was refused, so the input method has to start again.
    pub(crate) fn done_refused(&mut self) {
        self.restart_owed = true;
    }

    /// Clears the request to start the input method again, and returns whether there was one.
    pub(crate) fn take_restart(&mut self) -> bool {
        std::mem::take(&mut self.restart_owed)
    }

    /// The requests to send now, counted as one commit.
    pub(crate) fn take_outgoing(&mut self) -> Option<Outgoing> {
        if self.out.is_empty() {
            return None;
        }
        self.commits = self.commits.wrapping_add(1);
        Some(std::mem::take(&mut self.out))
    }

    /// The window got the text input's focus. Without a field to enable, text input is disabled,
    /// because an earlier `enable` stays in force.
    pub(crate) fn enter(&mut self, view: impl FnOnce() -> FieldView) {
        self.entered = true;
        self.pending = Pending::default();
        match self.wanted {
            Some(content) => self.plan_enable(content, view()),
            None => self.send_disable(),
        }
    }

    /// The window lost the text input's focus. True if a preedit shows, which the shell then
    /// removes.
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

    /// The text input object was released. True if a preedit shows.
    pub(crate) fn released(&mut self) -> bool {
        self.commits = 0;
        self.leave()
    }

    /// The app moved the focus. [`TextInputState::start`] follows. A `done` that has not seen the
    /// change is for the previous field.
    pub(crate) fn focus_moved(&mut self) {
        if self.entered {
            self.kept_preedit |= self.preedit_shown;
            self.moved_at = Some(self.commits.wrapping_add(1));
        }
    }

    /// Starts input on a field, or disables it with `None` for a secret or when no field has the
    /// focus.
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

    /// Enables the focused field again, so the input method starts over.
    pub(crate) fn restart(&mut self, view: impl FnOnce() -> FieldView) {
        self.start(self.wanted, view);
    }

    /// The edits of the last `done` were applied, so later changes are the app's. Sends a change
    /// that was held back if this `done` had the current serial and caused no change itself.
    pub(crate) fn done_applied(&mut self, view: impl FnOnce() -> FieldView) {
        if self.last_done_current.take() == Some(true) && self.owed && self.enabled {
            self.send_view(view(), false);
        }
    }

    /// Whether text input was enabled since the last call. The shell then sends the field an
    /// `ImeEdit::Reset`.
    pub(crate) fn take_reset(&mut self) -> bool {
        std::mem::take(&mut self.reset_owed)
    }

    /// Sends a caret rectangle that was measured after a frame, if it changed.
    pub(crate) fn rectangle_measured(&mut self, rectangle: Option<[i32; 4]>) {
        if !self.enabled || self.owed || rectangle.is_none() || rectangle == self.rectangle {
            return;
        }
        self.rectangle = rectangle;
        self.out.rectangle = rectangle;
        self.out.commit = true;
    }

    /// The field's text, selection or composition changed. If a `done` with an old serial caused
    /// it, it is held back.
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

    /// `other` marks a change that the input method did not cause.
    fn send_view(&mut self, view: FieldView, other: bool) {
        self.owed = false;
        self.out.surrounding = view.surrounding;
        self.out.rectangle = view.rectangle;
        self.rectangle = view.rectangle;
        self.out.cause_other |= other;
        self.out.commit = true;
    }

    /// Handles an event. A `done` returns its edits. With `closed` it changes nothing: the focused
    /// field holds a secret, is read-only or missing.
    pub(crate) fn event(&mut self, signal: TextInputSignal, closed: bool) -> Option<DoneEdit> {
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
            TextInputSignal::Done { serial } => self.done(serial, closed),
        }
    }

    /// Handles the end of a batch of events.
    fn done(&mut self, serial: u32, closed: bool) -> Option<DoneEdit> {
        let pending = std::mem::take(&mut self.pending);
        let stale = self
            .moved_at
            .is_some_and(|at| serial.wrapping_sub(at).cast_signed() < 0);
        if !stale {
            self.moved_at = None;
            self.kept_preedit = false;
        }
        if !self.enabled || self.wanted.is_none() || closed {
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

    /// What a `done` meant for the previous field leaves for the new one: its commit, if it is text
    /// typed ahead.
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

/// Checks a text from the compositor and wipes it if it is refused.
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

/// `None` if the cursor is neither hidden (`-1, -1`) nor on character boundaries. Its two ends may
/// come in either order.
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
