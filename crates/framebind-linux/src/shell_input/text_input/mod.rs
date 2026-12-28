//! Connects the app's focused field with the input method (`wayland::text_input`).
//!
//! **Privacy.** The text and position of a secret field are never read or sent, and text input is
//! disabled for it. A field that allows no copy sends no surrounding text.
//!
//! **A `done` event** becomes one batch of edits in the protocol's order: remove the old preedit,
//! delete, commit, new preedit. A `done` with an invalid event or delete is dropped whole, and the
//! input method is restarted with the field's real state. If an edit moves the focus, the rest of
//! the batch is dropped, because the new field may hold a secret.
//!
//! **Keys.** The compositor offers keys to the input method first, so a key that arrives here is
//! one it let through. If a preedit shows at that time, it is kept as typed text and the input
//! method is restarted. The input method is also restarted when the app ends the preedit itself,
//! for example after a click in the field.

use framebind_core::image::Zeroizing;
use framebind_core::{App, ImeEdit, ImeText, InputConfig, PlatformRequest};
use framebind_host::driver::Driver;
use framebind_host::host::HostCore;
use framebind_host::surface::SurfaceWindow;
use framebind_host::vsync_arm::NextWake;

use super::LinuxInput;
use crate::wayland::text_input::offsets::{
    MAX_SURROUNDING_BYTES, surrounding, units_after, units_before,
};
use crate::wayland::text_input::{
    DoneEdit, FieldView, Outgoing, TextInputSignal, TextInputState, content_type, cursor_rectangle,
};

#[derive(Default)]
pub(crate) struct TextInput {
    state: TextInputState,
    /// Set when the field changed: the number of frames submitted by then. The caret is measured
    /// again after the next one.
    measure_after: Option<u64>,
}

impl TextInput {
    /// Handles a request for text input and returns any other. Sets `wanted` if a frame is needed.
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

    /// Keeps a shown preedit as typed text before a key acts on the field. `None` if there was
    /// none, else whether a frame is needed.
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

    /// Measures the caret again once a frame has laid out the last change. Does not allocate
    /// otherwise.
    pub(super) fn after_frame(&mut self, core: &HostCore) {
        let Some(frames) = self.measure_after else {
            return;
        };
        if core.submitted_frames() > frames {
            self.measure_after = None;
            self.state.rectangle_measured(caret_rectangle(core));
        }
    }

    /// Applies a `done`, or restarts the input method if it was refused. `None` if nothing changed,
    /// else whether a frame is needed.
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

    /// Resets the field if the state asks for it, and has the caret measured after the next frame.
    /// True if the field changed.
    fn after_state(&mut self, core: &mut HostCore) -> bool {
        if self.state.is_enabled() {
            self.measure_after = Some(core.submitted_frames());
        }
        self.state.take_reset() && core.ime_edit(ImeEdit::Reset)
    }
}

/// The driver's entry points for text input events.
pub(crate) trait TextInputEvents {
    /// Handles one event. Call [`TextInputEvents::text_input_requests`] after it.
    fn text_input(&mut self, signal: TextInputSignal, now_ns: i64) -> NextWake;

    /// The requests to send now. The caller must send them. Call it after every call into the
    /// driver.
    fn text_input_requests(&mut self) -> Option<Outgoing>;
}

impl<W: SurfaceWindow> TextInputEvents for Driver<W, LinuxInput> {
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

/// True for a secret, for a read-only field and without a focused field. Such a field is not read
/// and gets no edits.
fn no_field_to_read(app: &App) -> bool {
    open_config(app).is_none()
}

/// The focused field's config, unless it holds a secret.
fn open_config(app: &App) -> Option<InputConfig> {
    app.input_config()
        .filter(|config| !config.kind.holds_secret(false))
}

/// The focused field's surrounding text and caret. Empty for a secret and without a field, and
/// without text if the field allows no copy.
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

/// The caret in surface-local units. `HostCore::density` is the window's scale, so dividing px by
/// it gives those units. `None` for a secret and without a field.
fn caret_rectangle(core: &HostCore) -> Option<[i32; 4]> {
    let app = core.app();
    if no_field_to_read(app) {
        return None;
    }
    let (selection, _) = app.ime_selection()?;
    let rect = app.ime_rect(selection.end, selection.end)?;
    cursor_rectangle(rect, core.density())
}

/// The field's text from `start` to `end`, in UTF-16 units.
fn text_of(app: &App, start: usize, end: usize) -> Option<Zeroizing<String>> {
    app.ime_text(ImeText::Range { start, end })
        .map(Zeroizing::new)
}

/// The result of [`apply_done`].
struct Applied {
    wanted: bool,
    /// Whether the preedit went into the field it was meant for.
    preedit: bool,
}

/// Applies the edits of a `done`. `None`, with nothing changed, if there is no field or the delete
/// is invalid.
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

/// Converts a delete from bytes around `start` and `end` to UTF-16 units. `None` if a length is
/// past [`MAX_SURROUNDING_BYTES`] or the text, or ends inside a character. A text has at least as
/// many bytes as UTF-16 units, so reading as many units as bytes is enough.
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
