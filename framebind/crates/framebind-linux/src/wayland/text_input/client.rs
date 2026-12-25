//! The text input's objects (`zwp_text_input_manager_v3`, bound at version 1, and the seat's
//! `zwp_text_input_v3`), the handler of their events and the requests the driver asks for.
//!
//! A compositor without the manager gets no text input object: typing then comes from
//! `wl_keyboard` alone, as before. The text input's events name a surface only at its enter and
//! leave; the others are for the window its last enter named. An event's texts are taken into
//! wiping buffers before anything else is looked at, so an event of an object the host released,
//! or for no window, is wiped as it drops.

use framebind_core::image::Zeroizing;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::{
    self, ZwpTextInputManagerV3,
};
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    self, ChangeCause, ContentHint, ContentPurpose, ZwpTextInputV3,
};

use super::{Outgoing, Request, TextInputSignal, route};
use crate::event_loop::now_ns;
use crate::shell_input::text_input::TextInputEvents;
use crate::wayland::client::State;
use crate::wayland::seat::WindowFocus;
use crate::wayland::seat_client::window_of;
use crate::wayland::window::WindowId;
use framebind_host::driver::guard_dispatch;

/// The text input of the process's seat, where the compositor has the protocol.
pub(in crate::wayland) struct TextInputClient {
    manager: Option<ZwpTextInputManagerV3>,
    /// The seat's text input; `None` without a manager or a seat.
    text_input: Option<ZwpTextInputV3>,
    /// The window its last enter named, until its leave.
    focus: WindowFocus,
}

impl TextInputClient {
    /// The manager of `globals`, where the compositor has it.
    pub(in crate::wayland) fn new(globals: &GlobalList, qh: &QueueHandle<State>) -> Self {
        TextInputClient {
            manager: globals.bind(qh, 1..=1, ()).ok(),
            text_input: None,
            focus: WindowFocus::default(),
        }
    }

    /// The host took `seat`: its text input is made.
    pub(in crate::wayland) fn seat_taken(&mut self, seat: &WlSeat, qh: &QueueHandle<State>) {
        self.release();
        if let Some(manager) = &self.manager {
            self.text_input = Some(manager.get_text_input(seat, qh, ()));
        }
    }

    /// Releases the seat's text input. Returns the window that had its focus, to tell of the
    /// leave.
    pub(in crate::wayland) fn release(&mut self) -> Option<WindowId> {
        if let Some(text_input) = self.text_input.take() {
            text_input.destroy();
        }
        self.focus.leave()
    }

    /// Sends `out`'s requests in their order. Nothing without a text input; the surrounding
    /// text then wipes itself as it drops.
    pub(in crate::wayland) fn send(&self, out: Outgoing) {
        let Some(text_input) = &self.text_input else {
            return;
        };
        for request in out.into_requests() {
            match request {
                Request::Enable => text_input.enable(),
                Request::Disable => text_input.disable(),
                Request::ContentType(content) => {
                    let purpose =
                        ContentPurpose::try_from(content.purpose).unwrap_or(ContentPurpose::Normal);
                    text_input
                        .set_content_type(ContentHint::from_bits_truncate(content.hint), purpose);
                }
                Request::Surrounding(mut surrounding) => {
                    // The text moves into the request: `wayland-client` makes its C string of it
                    // and frees both unwiped (module docs of `text_input`).
                    let text = std::mem::take(&mut *surrounding.text);
                    text_input.set_surrounding_text(text, surrounding.cursor, surrounding.anchor);
                }
                Request::CauseOther => text_input.set_text_change_cause(ChangeCause::Other),
                Request::CursorRectangle([x, y, width, height]) => {
                    text_input.set_cursor_rectangle(x, y, width, height);
                }
                Request::Commit => text_input.commit(),
            }
        }
    }
}

impl Drop for TextInputClient {
    /// The text input goes before its manager.
    fn drop(&mut self) {
        self.release();
        if let Some(manager) = self.manager.take() {
            manager.destroy();
        }
    }
}

impl State {
    /// Hands one event of the text input to the window `target`; nothing without one.
    fn text_input_event(&mut self, target: Option<WindowId>, signal: TextInputSignal) {
        if let Some(window) = target.and_then(|id| self.window.find(id)) {
            let next = window.driver.text_input(signal, now_ns());
            window.apply(&self.process, next);
        }
    }

    /// The seat went: its text input is released, and the window is told (a leave, and a new
    /// object's count of commits).
    pub(in crate::wayland) fn text_input_gone(&mut self) {
        self.process.seat.text_input.release();
        let window = self.window.id();
        self.text_input_event(Some(window), TextInputSignal::Released);
    }
}

/// An event's text as bytes in a buffer that wipes itself; a null text is empty.
fn bytes(text: Option<String>) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(text.unwrap_or_default().into_bytes())
}

impl Dispatch<ZwpTextInputV3, ()> for State {
    fn event(
        state: &mut Self,
        text_input: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| {
            let mut entered = None;
            let signal = match event {
                zwp_text_input_v3::Event::Enter { surface } => {
                    entered = Some(window_of(&surface));
                    TextInputSignal::Enter
                }
                zwp_text_input_v3::Event::Leave { .. } => TextInputSignal::Leave,
                zwp_text_input_v3::Event::PreeditString {
                    text,
                    cursor_begin,
                    cursor_end,
                } => TextInputSignal::Preedit {
                    text: bytes(text),
                    cursor_begin,
                    cursor_end,
                },
                zwp_text_input_v3::Event::CommitString { text } => {
                    TextInputSignal::Commit { text: bytes(text) }
                }
                zwp_text_input_v3::Event::DeleteSurroundingText {
                    before_length,
                    after_length,
                } => TextInputSignal::Delete {
                    before: before_length,
                    after: after_length,
                },
                zwp_text_input_v3::Event::Done { serial } => TextInputSignal::Done { serial },
                _ => return,
            };
            let client = &mut state.process.seat.text_input;
            if client.text_input.as_ref() != Some(text_input) {
                return;
            }
            let leave = matches!(signal, TextInputSignal::Leave);
            let (left, target) = route(&mut client.focus, entered, leave);
            state.text_input_event(left, TextInputSignal::Leave);
            state.text_input_event(target, signal);
        });
    }
}

impl Dispatch<ZwpTextInputManagerV3, ()> for State {
    /// `zwp_text_input_manager_v3` has no events.
    fn event(
        state: &mut Self,
        _: &ZwpTextInputManagerV3,
        _: zwp_text_input_manager_v3::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |_| {});
    }
}
