//! The text input between the app and the input method (`wayland::text_input`): the app's
//! requests as the protocol's state, and a `done`'s edits as calls on the app's core.
//!
//! **The requests.** `StartInput` enables text input for a field with an input method, with its
//! content type, surrounding text and caret, and disables it for a secret; `HideKeyboard`
//! disables it; `SelectionChanged` sends the field's state again; `ShowKeyboard` changes
//! nothing (the manager's version 1 has no `show_input_panel`). Each `enable` gives the field
//! `ImeEdit::Reset`, as a new connection does on the other hosts. No query of a secret field's
//! text or geometry is made, and no surrounding text of a field that allows no copy is read.
//!
//! **A `done`** becomes one batch of edits in the protocol's order: the preedit the last one
//! showed goes (`Compose` of nothing), the delete (its byte lengths counted against the field's
//! text), the commit (`Commit`), and the new preedit (`Compose`, then `SetSelection` for its
//! cursor). A `done` that is refused, by an event the state refused or by a delete that ends
//! past the field's text or inside a code point, applies nothing, and the input method starts
//! again with the field's own state. When one of its edits makes the app move the focus, the rest
//! are dropped: they were for the field before, and the new one may hold a secret.
//!
//! **Keys.** The compositor hands a key to the input method first while text input is enabled,
//! so a key that reaches `wl_keyboard` is one the input method let through: it goes to
//! `App::key_event` first and then types, as with no input method. A key pressed while the
//! input method's preedit shows keeps the preedit as typed first, and the input method is
//! started again, so neither a typed character nor a dead key's accent takes the preedit's
//! place. When the app ends a shown preedit on its own (a click in the field), the input method
//! is started again too, so it drops the preedit it holds.

use framebind_core::image::Zeroizing;
use framebind_core::{App, ImeEdit, ImeText, InputConfig, PlatformRequest};
use framebind_host::driver::Driver;
use framebind_host::host::{AccessibilitySync, HostCore};
use framebind_host::surface::SurfaceWindow;
use framebind_host::vsync_arm::NextWake;

use super::LinuxInput;
use crate::wayland::text_input::offsets::{
    MAX_SURROUNDING_BYTES, surrounding, units_after, units_before,
};
use crate::wayland::text_input::{
    DoneEdit, FieldView, Outgoing, TextInputSignal, TextInputState, content_type, cursor_rectangle,
};

/// What the shell keeps of the text input.
#[derive(Default)]
pub(crate) struct TextInput {
    state: TextInputState,
    /// The count of frames submitted when the field changed: after the next frame, which lays
    /// the change out, the caret is measured again.
    measure_after: Option<u64>,
}

impl TextInput {
    /// Takes one request of the app's; one that is not the text input's comes back. `wanted`
    /// becomes true when the app's field changed (an `ImeEdit::Reset`).
    pub(super) fn request(
        &mut self,
        core: &mut HostCore,
        request: PlatformRequest,
        wanted: &mut bool,
    ) -> Option<PlatformRequest> {
        let view = || field_view(core);
        match request {
            PlatformRequest::StartInput {
                config,
                focus_moved,
                ..
            } => {
                if focus_moved {
                    self.state.focus_moved();
                }
                self.state.start(content_type(&config), view);
            }
            PlatformRequest::HideKeyboard => {
                self.state.focus_moved();
                self.state.start(None, FieldView::default);
            }
            PlatformRequest::ShowKeyboard => {}
            PlatformRequest::SelectionChanged(selection) => {
                if self.state.shows_preedit() && selection.composing.is_none() {
                    self.state.forget_preedit();
                    self.state.restart(view);
                } else {
                    self.state.selection_changed(view);
                }
            }
            other => return Some(other),
        }
        *wanted |= self.after_state(core);
        None
    }

    /// A step of a key acts on the field: a preedit the input method shows is kept as typed
    /// first (module docs). `Some` once it changed something, true when a frame is wanted.
    pub(super) fn keep_preedit(&mut self, core: &mut HostCore) -> Option<bool> {
        if !self.state.shows_preedit() {
            return None;
        }
        self.state.preedit_kept();
        let composing = core
            .typing_field()
            .is_some_and(|field| field.is_composing());
        let wanted = composing && core.ime_edit(ImeEdit::FinishComposing);
        self.state.restart(|| field_view(core));
        Some(wanted | self.after_state(core))
    }

    /// After every call into the app, a frame included: the caret of a change is measured again
    /// once a frame has laid the change out. No heap operation unless a change waits for it.
    pub(super) fn after_frame(&mut self, core: &HostCore) {
        let Some(frames) = self.measure_after else {
            return;
        };
        if core.submitted_frames() > frames {
            self.measure_after = None;
            self.state.rectangle_measured(caret_rectangle(core));
        }
    }

    /// Makes a `done`'s edits on `core`, and starts the input method again after a refusal.
    /// `Some` once the field changed or the input method started again, true when a frame is
    /// wanted.
    fn apply(&mut self, core: &mut HostCore, done: Option<DoneEdit>) -> Option<bool> {
        let mut wanted = None;
        if let Some(done) = done {
            match apply_done(core, done) {
                Some(applied) => {
                    self.state.preedit_applied(applied.preedit);
                    wanted = Some(applied.wanted);
                }
                None => self.state.done_refused(),
            }
        }
        if self.state.take_restart() {
            self.state.forget_preedit();
            self.state.restart(|| field_view(core));
            wanted = Some(wanted.unwrap_or(false) | self.after_state(core));
        }
        wanted
    }

    /// What follows a step of the state: a new connection's `Reset`, and the caret to measure
    /// again after the next frame. True when the field changed.
    fn after_state(&mut self, core: &mut HostCore) -> bool {
        if self.state.is_enabled() {
            self.measure_after = Some(core.submitted_frames());
        }
        self.state.take_reset() && core.ime_edit(ImeEdit::Reset)
    }
}

/// The text input's events, as the shell hands them to the driver.
pub(crate) trait TextInputEvents {
    /// Takes one event of the text input of this window, received at `now_ns`. The shell asks
    /// for [`TextInputEvents::text_input_requests`] after it.
    fn text_input(&mut self, signal: TextInputSignal, now_ns: i64) -> NextWake;

    /// The requests to send on the text input now; `None` when there are none. The shell asks
    /// after every call into the driver, and sends each one it takes.
    fn text_input_requests(&mut self) -> Option<Outgoing>;
}

impl<W: SurfaceWindow, A: AccessibilitySync> TextInputEvents for Driver<W, LinuxInput, A> {
    fn text_input(&mut self, signal: TextInputSignal, now_ns: i64) -> NextWake {
        if self.is_closed() {
            return NextWake::Unchanged;
        }
        let state = &mut self.shell_input.text_input.state;
        match signal {
            TextInputSignal::Enter => {
                state.enter(|| field_view(&self.core));
                let wanted = self.shell_input.text_input.after_state(&mut self.core);
                self.input(wanted, now_ns)
            }
            TextInputSignal::Leave | TextInputSignal::Released => {
                let shown = if matches!(signal, TextInputSignal::Released) {
                    state.released()
                } else {
                    state.leave()
                };
                let composing = self.core.typing_field().is_some_and(|f| f.is_composing());
                if !(shown && composing) {
                    return NextWake::Unchanged;
                }
                let wanted = self.core.ime_edit(ImeEdit::Compose {
                    text: String::new(),
                    cursor: 1,
                });
                self.input(wanted, now_ns)
            }
            signal => {
                let closed = no_field_to_read(self.core.app());
                let done = state.event(signal, closed);
                let Some(wanted) = self.shell_input.text_input.apply(&mut self.core, done) else {
                    return NextWake::Unchanged;
                };
                let next = self.input(wanted, now_ns);
                let text_input = &mut self.shell_input.text_input;
                text_input.state.done_applied(|| field_view(&self.core));
                next
            }
        }
    }

    fn text_input_requests(&mut self) -> Option<Outgoing> {
        self.shell_input.text_input.state.take_outgoing()
    }
}

/// Whether the focused field holds a secret, or no field the keyboard was started for has the
/// focus (none, or a read-only one): nothing of it is read, and no edit goes to it.
fn no_field_to_read(app: &App) -> bool {
    open_config(app).is_none()
}

/// The config of the focused field the keyboard was started for, `None` for a secret.
fn open_config(app: &App) -> Option<InputConfig> {
    app.input_config()
        .filter(|config| !config.kind.holds_secret(false))
}

/// The focused field's surrounding text and caret, read from the app; nothing for a secret or
/// without a field, and no surrounding text of a field that allows no copy. The queries' answers
/// are wiped once the surrounding text is made.
fn field_view(core: &HostCore) -> FieldView {
    let app = core.app();
    let Some(config) = open_config(app) else {
        return FieldView::default();
    };
    let rectangle = caret_rectangle(core);
    let Some((selection, _)) = app.ime_selection().filter(|_| config.copy_allowed) else {
        return FieldView {
            surrounding: None,
            rectangle,
        };
    };
    let (start, end) = selection
        .composing
        .unwrap_or((selection.start, selection.end));
    let before = text_of(app, start.saturating_sub(MAX_SURROUNDING_BYTES), start);
    let selected = if selection.composing.is_some() {
        Some(Zeroizing::new(String::new()))
    } else {
        text_of(
            app,
            end.saturating_sub(MAX_SURROUNDING_BYTES).max(start),
            end,
        )
    };
    let after = text_of(app, end, end.saturating_add(MAX_SURROUNDING_BYTES));
    let surrounding = match (before, selected, after) {
        (Some(before), Some(selected), Some(after)) => {
            Some(surrounding(&before, &selected, &after))
        }
        _ => None,
    };
    FieldView {
        surrounding,
        rectangle,
    }
}

/// The caret's rectangle in the focused field, in surface-local units: its box in px over the
/// window's px per dp (`HostCore::density`), which is the window's scale (`wayland::scale`).
/// `None` for a secret or without a field.
fn caret_rectangle(core: &HostCore) -> Option<[i32; 4]> {
    let app = core.app();
    if no_field_to_read(app) {
        return None;
    }
    let (selection, _) = app.ime_selection()?;
    let rect = app.ime_rect(selection.end, selection.end)?;
    cursor_rectangle(rect, core.density())
}

/// The focused field's text from `start` to `end` in UTF-16 units, wiped when it drops.
fn text_of(app: &App, start: usize, end: usize) -> Option<Zeroizing<String>> {
    app.ime_text(ImeText::Range { start, end })
        .map(Zeroizing::new)
}

/// What a `done`'s edits did.
struct Applied {
    /// A frame is wanted.
    wanted: bool,
    /// Its preedit went into the field it was for.
    preedit: bool,
}

/// Makes `done`'s edits on `core` (module docs). `None`, with nothing applied, without a field and
/// when the delete is refused.
fn apply_done(core: &mut HostCore, done: DoneEdit) -> Option<Applied> {
    let (selection, _) = core.app().ime_selection()?;
    let shown = selection.composing.filter(|_| done.remove_preedit);
    let (start, end) = shown.unwrap_or((selection.start, selection.end));
    let delete = match done.delete {
        Some((before, after)) => Some(delete_units(core.app(), start, end, before, after)?),
        None => None,
    };
    let field = core.focused_element();
    let mut wanted = core.ime_edit(ImeEdit::BeginBatch);
    if shown.is_some() {
        let text = String::new();
        wanted |= core.ime_edit_in(field, ImeEdit::Compose { text, cursor: 1 });
    }
    if let Some((before, after)) = delete {
        wanted |= core.ime_edit_in(field, ImeEdit::DeleteSurrounding { before, after });
    }
    if let Some(mut text) = done.commit {
        let text = std::mem::take(&mut *text);
        wanted |= core.ime_edit_in(field, ImeEdit::Commit { text, cursor: 1 });
    }
    let mut shows = false;
    if let Some(mut preedit) = done.preedit {
        shows = core.focused_element() == field;
        let text = std::mem::take(&mut *preedit.text);
        wanted |= core.ime_edit_in(field, ImeEdit::Compose { text, cursor: 1 });
        let composing = core.app().ime_selection().and_then(|(s, _)| s.composing);
        if let (Some((begin, end)), Some((at, _))) = (preedit.cursor, composing) {
            let (start, end) = (at + begin, at + end);
            wanted |= core.ime_edit_in(field, ImeEdit::SetSelection { start, end });
        }
    }
    wanted |= core.ime_edit_in(field, ImeEdit::EndBatch);
    Some(Applied {
        wanted,
        preedit: shows,
    })
}

/// A delete of `before` bytes before `start` and `after` bytes after `end` in UTF-16 units, or
/// `None` when either is longer than [`MAX_SURROUNDING_BYTES`], ends past the field's text or
/// inside a code point. A text has at least as many bytes as UTF-16 units, so a query of as many
/// units as bytes reaches far enough.
fn delete_units(
    app: &App,
    start: usize,
    end: usize,
    before: u32,
    after: u32,
) -> Option<(usize, usize)> {
    let (before, after) = (usize::try_from(before).ok()?, usize::try_from(after).ok()?);
    if before > MAX_SURROUNDING_BYTES || after > MAX_SURROUNDING_BYTES {
        return None;
    }
    let text_before = text_of(app, start.saturating_sub(before), start)?;
    let text_after = text_of(app, end, end.saturating_add(after))?;
    Some((
        units_before(&text_before, before)?,
        units_after(&text_after, after)?,
    ))
}

#[cfg(test)]
mod tests;
