//! The seat's objects (`wl_seat`, `wl_pointer`, `wl_keyboard`, `wl_touch` and the cursor's
//! `wp_cursor_shape_device_v1`), and the handlers of their events. Each handler decodes its
//! event into plain numbers, hands them to the driver of the window the event is for, and
//! carries out the answer.
//!
//! A pointer's events name no surface: they are for the window its last enter named, whose id is
//! kept until the leave. A touch's down names its surface, and its later events are for the
//! window that holds its id. A keyboard's keys are for the window its last enter named, as a
//! pointer's events are; its keymap and its pace come before any enter, and go to the window the
//! process has. The serials of the seat's presses are kept from the same events, the last press
//! of a key, a button or a finger ([`SeatClient::last_press`]) for the requests that need one, a
//! copy among them, and the buttons and fingers still held for the window's own frame
//! (`decoration_client`), whose move, resize and window menu name one. The seat's data device is
//! the clipboard's.
//!
//! An object the host has released may still have events in the queue. They are dropped, so a
//! device that went away opens nothing again.

use std::os::fd::OwnedFd;

use wayland_client::globals::{GlobalList, GlobalListContents};
use wayland_client::protocol::wl_keyboard::{self, KeymapFormat, WlKeyboard};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::protocol::wl_touch::{self, WlTouch};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    self, Shape, WpCursorShapeDeviceV1,
};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::{
    self, WpCursorShapeManagerV1,
};

use crate::background::PlaceEvent;
use crate::event_loop::now_ns;
use crate::shell_input::keyboard::KeyboardEvents;
use crate::shell_input::seat::SeatEvents;
use crate::wayland::client::State;
use crate::wayland::cursor::CursorChange;
use crate::wayland::decorations::{SeatSerial, route_serial};
use crate::wayland::keyboard::{KeyboardSignal, ModifierMasks};
use crate::wayland::pointer::PointerSignal;
use crate::wayland::seat::{Devices, ListedGlobal, WindowFocus, choose_seat, keyboard_window};
use crate::wayland::text_input::client::TextInputClient;
use crate::wayland::touch::TouchSignal;
use crate::wayland::window::WindowId;
use crate::xkb::{Xkb, read_keymap};
use framebind_host::driver::{Guarded, guard_dispatch};

/// No `libxkbcommon`: the window works without a keyboard.
const NO_KEYBOARD_LINE: &str = "keyboard_error=NoLibrary";
/// The compositor's keymap was refused: its format, its size or its text. The last one stays.
const BAD_KEYMAP_LINE: &str = "keyboard_error=Keymap";

/// The seat of the process, what draws its cursor and its text input.
pub(super) struct SeatClient {
    /// First, so its text input goes before the seat.
    pub(super) text_input: TextInputClient,
    /// `None` on a compositor without the protocol: the cursor stays as it is.
    shapes: Option<WpCursorShapeManagerV1>,
    seat: Option<Seat>,
    /// The serial of the seat's last press of a key, a button or a finger.
    last_press: Option<u32>,
    /// The serial of the seat's last event that has one.
    newest_serial: Option<u32>,
}

/// The seat the host takes its input from.
struct Seat {
    /// Its name in the registry, by which the compositor says that it is gone.
    name: u32,
    seat: WlSeat,
    pointer: Option<Pointer>,
    keyboard: Option<Keyboard>,
    touch: Option<WlTouch>,
}

/// The seat's pointer.
struct Pointer {
    pointer: WlPointer,
    shape: Option<WpCursorShapeDeviceV1>,
    focus: WindowFocus,
}

impl Drop for Pointer {
    fn drop(&mut self) {
        if let Some(shape) = self.shape.take() {
            shape.destroy();
        }
        self.pointer.release();
    }
}

/// The seat's keyboard.
struct Keyboard {
    keyboard: WlKeyboard,
    /// What reads its keymaps; `None` without the library.
    xkb: Option<Xkb>,
    /// The window its last enter named, until its leave.
    focus: WindowFocus,
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        // Since version 3, and a seat is bound at 5 or later.
        self.keyboard.release();
    }
}

impl Seat {
    /// Gets and releases the devices so that exactly `offered` are held.
    fn hold(
        &mut self,
        offered: Devices,
        shapes: Option<&WpCursorShapeManagerV1>,
        qh: &QueueHandle<State>,
    ) {
        if !offered.pointer {
            self.pointer = None;
        } else if self.pointer.is_none() {
            let pointer = self.seat.get_pointer(qh, ());
            self.pointer = Some(Pointer {
                shape: shapes.map(|shapes| shapes.get_pointer(&pointer, qh, ())),
                pointer,
                focus: WindowFocus::default(),
            });
        }
        if !offered.keyboard {
            self.keyboard = None;
        } else if self.keyboard.is_none() {
            self.keyboard = Some(Keyboard {
                keyboard: self.seat.get_keyboard(qh, ()),
                xkb: Xkb::open(),
                focus: WindowFocus::default(),
            });
        }
        if !offered.touch {
            if let Some(touch) = self.touch.take() {
                touch.release();
            }
        } else if self.touch.is_none() {
            self.touch = Some(self.seat.get_touch(qh, ()));
        }
    }
}

impl Drop for Seat {
    /// The devices go before their seat.
    fn drop(&mut self) {
        self.pointer = None;
        self.keyboard = None;
        if let Some(touch) = self.touch.take() {
            touch.release();
        }
        self.seat.release();
    }
}

impl SeatClient {
    /// The seat and the cursor protocol of `globals`, each where the compositor has it.
    pub(super) fn new(globals: &GlobalList, qh: &QueueHandle<State>) -> SeatClient {
        let mut client = SeatClient {
            text_input: TextInputClient::new(globals, qh),
            shapes: globals.bind(qh, 1..=1, ()).ok(),
            seat: None,
            last_press: None,
            newest_serial: None,
        };
        client.take_seat(globals.registry(), globals.contents(), qh);
        client
    }

    /// Takes the first usable seat of `globals` when the host has none.
    pub(super) fn take_seat(
        &mut self,
        registry: &WlRegistry,
        globals: &GlobalListContents,
        qh: &QueueHandle<State>,
    ) {
        if self.seat.is_some() {
            return;
        }
        let chosen = globals.with_list(|globals| {
            choose_seat(globals.iter().map(|global| ListedGlobal {
                name: global.name,
                interface: &global.interface,
                version: global.version,
            }))
        });
        self.seat = chosen.map(|(name, version)| Seat {
            name,
            seat: registry.bind(name, version, qh, ()),
            pointer: None,
            keyboard: None,
            touch: None,
        });
        if let Some(seat) = &self.seat {
            self.text_input.seat_taken(&seat.seat, qh);
        }
    }

    /// The serial of the seat's last press of a key, a button or a finger; `None` before the first
    /// and after the seat went.
    pub(super) fn last_press(&self) -> Option<u32> {
        self.last_press
    }

    /// The serial of the seat's last event that has one, as [`SeatClient::last_press`]: what names a
    /// request that has to be newer than an earlier one.
    pub(super) fn newest_serial(&self) -> Option<u32> {
        self.newest_serial
    }

    /// Keeps the serial of an event, when it has one.
    fn note_serial(&mut self, serial: Option<u32>) {
        self.newest_serial = serial.or(self.newest_serial);
    }

    /// Shows the cursor of `change`, where the compositor has the protocol.
    pub(super) fn show_cursor(&self, change: CursorChange) {
        let pointer = self.seat.as_ref().and_then(|seat| seat.pointer.as_ref());
        let device = pointer.and_then(|pointer| pointer.shape.as_ref());
        if let (Some(device), Ok(shape)) = (device, Shape::try_from(change.shape)) {
            device.set_shape(change.serial, shape);
        }
    }

    /// The seat of the presses the window's requests name, while there is one.
    pub(super) fn wl_seat(&self) -> Option<&WlSeat> {
        self.seat.as_ref().map(|seat| &seat.seat)
    }

    /// The pointer held, when `pointer` is it and not one released before.
    fn pointer_mut(&mut self, pointer: &WlPointer) -> Option<&mut Pointer> {
        let held = self.seat.as_mut()?.pointer.as_mut()?;
        (held.pointer == *pointer).then_some(held)
    }

    /// The keyboard held, when `keyboard` is it and not one released before.
    fn keyboard_mut(&mut self, keyboard: &WlKeyboard) -> Option<&mut Keyboard> {
        let held = self.seat.as_mut()?.keyboard.as_mut()?;
        (held.keyboard == *keyboard).then_some(held)
    }

    /// Whether `touch` is the touch screen held.
    fn holds_touch(&self, touch: &WlTouch) -> bool {
        let seat = self.seat.as_ref();
        seat.and_then(|seat| seat.touch.as_ref()) == Some(touch)
    }
}

impl State {
    /// The global `name` is gone. When it was the seat, what its devices left open ends and they
    /// go.
    pub(super) fn seat_removed(&mut self, name: u32) {
        let gone = self
            .process
            .seat
            .seat
            .take_if(|seat| seat.name == name)
            .is_some();
        if gone {
            self.process.seat.last_press = None;
            self.process.seat.newest_serial = None;
            self.process.clipboard.seat_gone();
            self.devices_changed(Devices::default());
            self.text_input_gone();
        }
    }

    /// The seat has exactly `offered`: what a lost device left open ends.
    fn devices_changed(&mut self, offered: Devices) {
        let window = self.window.get_mut();
        window.decorations.devices(offered);
        let next = window.driver.devices(offered, now_ns());
        window.apply(&self.process, next);
        if !offered.keyboard {
            window.placed(PlaceEvent::KeyboardGone, &self.process);
        }
    }

    /// One event of the seat that carries a press's serial or ends a press, for the window
    /// `over`: a press's serial is kept as the seat's last ([`SeatClient::last_press`]), and the
    /// window's own frame keeps the presses still held (`decoration_client`), through
    /// `decorations::route_serial`, which builds and is tested on every target. True when the
    /// frame took the press, one on a resize edge, which the app is not told.
    fn seat_serial(&mut self, over: Option<WindowId>, event: SeatSerial) -> bool {
        if event.press().is_some() {
            // Before the app has the press, so that it is no longer hidden when it comes.
            self.placed(over, PlaceEvent::Pressed);
        }
        let mut window = over.and_then(|id| self.window.find(id));
        let frame = window.as_deref_mut().map(|window| {
            let viewport = window.driver.viewport();
            (&mut window.decorations, viewport)
        });
        let Some(call) = route_serial(event, &mut self.process.seat.last_press, frame) else {
            return false;
        };
        if let Some(window) = window {
            window.carry_out(self.process.seat.wl_seat(), call);
        }
        true
    }

    /// `event` happened to the window `id` ([`WindowState::placed`]); nothing without one.
    fn placed(&mut self, id: Option<WindowId>, event: PlaceEvent) {
        if let Some(window) = id.and_then(|id| self.window.find(id)) {
            window.placed(event, &self.process);
        }
    }

    /// The keyboard came to the window `id`, or left it: a clear the clipboard owes is tried again
    /// at the step that follows, and the app's place may change.
    fn focus_changed(&mut self, id: Option<WindowId>, focused: bool) {
        if let Some(window) = id.and_then(|id| self.window.find(id)) {
            if focused {
                window.driver.shell_input.clipboard.focus_came();
            }
            window.placed(PlaceEvent::Focused(focused), &self.process);
        }
    }

    /// Hands one event of the pointer to the window `over`; nothing without one.
    fn pointer_event(&mut self, over: Option<WindowId>, signal: PointerSignal) {
        let Some(window) = over.and_then(|id| self.window.find(id)) else {
            return;
        };
        if let Some(next) = window.driver.pointer(signal, now_ns()) {
            window.apply(&self.process, next);
        }
    }
}

impl State {
    /// A keyboard the seat did not have came: the driver gets the user's compose table.
    fn keyboard_came(&mut self) {
        let driver = &mut self.window.get_mut().driver;
        let seat = self.process.seat.seat.as_ref();
        let xkb = seat.and_then(|seat| seat.keyboard.as_ref()?.xkb.as_ref());
        let Some(xkb) = xkb else {
            (driver.errors())(NO_KEYBOARD_LINE);
            return;
        };
        if let Some(compose) = xkb.compose() {
            driver.compose_keys(Box::new(compose));
        }
    }

    /// Hands one event of the keyboard to its window (`keyboard_window`): `focused` has the
    /// keyboard.
    fn keyboard_event(&mut self, focused: Option<WindowId>, signal: KeyboardSignal) {
        let target = keyboard_window(&signal, focused, self.window.id());
        if let Some(window) = target.and_then(|id| self.window.find(id)) {
            let next = window.driver.keyboard(signal, now_ns());
            window.apply(&self.process, next);
        }
    }

    /// Reads the keymap in `file` and hands it to the driver. One that is refused changes nothing.
    fn keymap(
        &mut self,
        keyboard: &WlKeyboard,
        format: WEnum<KeymapFormat>,
        file: OwnedFd,
        size: u32,
    ) {
        let window = self.window.get_mut();
        let Some(held) = self.process.seat.keyboard_mut(keyboard) else {
            return;
        };
        // Without the library there is nothing to read it with, and a line said so.
        let Some(xkb) = &held.xkb else {
            return;
        };
        let layout = matches!(format, WEnum::Value(KeymapFormat::XkbV1))
            .then(|| read_keymap(file, size))
            .flatten()
            .and_then(|text| xkb.layout(&text));
        let Some(layout) = layout else {
            (window.driver.errors())(BAD_KEYMAP_LINE);
            return;
        };
        let next = window.driver.key_layout(Box::new(layout), now_ns());
        window.apply(&self.process, next);
    }
}

/// The window `surface` is of, or `None` for a surface the host did not make.
pub(super) fn window_of(surface: &WlSurface) -> Option<WindowId> {
    surface.data::<WindowId>().copied()
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        wl_seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| {
            let wl_seat::Event::Capabilities { capabilities } = event else {
                return;
            };
            let offered = Devices::of(capabilities.into());
            let client = &mut state.process.seat;
            let Some(seat) = client.seat.as_mut().filter(|seat| seat.seat == *wl_seat) else {
                return;
            };
            let had_keyboard = seat.keyboard.is_some();
            seat.hold(offered, client.shapes.as_ref(), qh);
            state.process.clipboard.use_seat(wl_seat);
            state.devices_changed(offered);
            if offered.keyboard && !had_keyboard {
                state.keyboard_came();
            }
        });
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        wl_pointer: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| {
            let Some(pointer) = state.process.seat.pointer_mut(wl_pointer) else {
                return;
            };
            let left = match &event {
                wl_pointer::Event::Enter { surface, .. } => pointer.focus.enter(window_of(surface)),
                wl_pointer::Event::Leave { .. } => pointer.focus.leave(),
                _ => None,
            };
            let over = pointer.focus.window();
            state.process.seat.note_serial(pointer_serial(&event));
            state.pointer_event(left, PointerSignal::Leave);
            state.frame_follows_pointer(left, over, &event);
            if let Some(serial) = button_serial(&event)
                && state.seat_serial(over, serial)
            {
                return;
            }
            if let Some(signal) = pointer_signal(&event) {
                state.pointer_event(over, signal);
            }
            state.frame_cursor(over);
        });
    }
}

/// The serial of a pointer `event`, for the ones that have one.
fn pointer_serial(event: &wl_pointer::Event) -> Option<u32> {
    match *event {
        wl_pointer::Event::Enter { serial, .. }
        | wl_pointer::Event::Leave { serial, .. }
        | wl_pointer::Event::Button { serial, .. } => Some(serial),
        _ => None,
    }
}

/// The serial of a keyboard `event`, as [`pointer_serial`].
fn keyboard_serial(event: &wl_keyboard::Event) -> Option<u32> {
    match *event {
        wl_keyboard::Event::Enter { serial, .. }
        | wl_keyboard::Event::Leave { serial, .. }
        | wl_keyboard::Event::Key { serial, .. }
        | wl_keyboard::Event::Modifiers { serial, .. } => Some(serial),
        _ => None,
    }
}

/// The serial of a touch `event`, as [`pointer_serial`].
fn serial_of_touch(event: &wl_touch::Event) -> Option<u32> {
    match *event {
        wl_touch::Event::Down { serial, .. } | wl_touch::Event::Up { serial, .. } => Some(serial),
        _ => None,
    }
}

/// The serial's part of a pointer `event`: a button's press or its release.
fn button_serial(event: &wl_pointer::Event) -> Option<SeatSerial> {
    match *event {
        wl_pointer::Event::Button {
            serial,
            button,
            state: WEnum::Value(wl_pointer::ButtonState::Pressed),
            ..
        } => Some(SeatSerial::Press { serial, button }),
        wl_pointer::Event::Button { button, .. } => Some(SeatSerial::Release { button }),
        _ => None,
    }
}

/// The plain numbers of one `wl_pointer` event; `None` for one that has none to hand on.
fn pointer_signal(event: &wl_pointer::Event) -> Option<PointerSignal> {
    Some(match *event {
        wl_pointer::Event::Enter {
            serial,
            surface_x: x,
            surface_y: y,
            ..
        } => PointerSignal::Enter { serial, x, y },
        wl_pointer::Event::Motion {
            time: time_ms,
            surface_x: x,
            surface_y: y,
        } => PointerSignal::Motion { time_ms, x, y },
        wl_pointer::Event::Button {
            time: time_ms,
            button,
            state,
            ..
        } => PointerSignal::Button {
            time_ms,
            button,
            state: state.into(),
        },
        wl_pointer::Event::Axis {
            time: time_ms,
            axis,
            value,
        } => PointerSignal::Axis {
            time_ms,
            axis: axis.into(),
            value,
        },
        wl_pointer::Event::AxisSource { axis_source } => {
            PointerSignal::AxisSource(axis_source.into())
        }
        wl_pointer::Event::AxisStop {
            time: time_ms,
            axis,
        } => PointerSignal::AxisStop {
            time_ms,
            axis: axis.into(),
        },
        wl_pointer::Event::AxisDiscrete {
            axis,
            discrete: steps,
        } => PointerSignal::AxisDiscrete {
            axis: axis.into(),
            steps,
        },
        wl_pointer::Event::AxisValue120 { axis, value120 } => PointerSignal::AxisValue120 {
            axis: axis.into(),
            value120,
        },
        wl_pointer::Event::Frame => PointerSignal::Frame,
        // A leave is handed to the window it left. `axis_relative_direction` says which way the
        // fingers went; the content goes the way of the axis.
        _ => return None,
    })
}

impl Dispatch<WlKeyboard, ()> for State {
    fn event(
        state: &mut Self,
        wl_keyboard: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| {
            let event = match event {
                wl_keyboard::Event::Keymap { format, fd, size } => {
                    state.keymap(wl_keyboard, format, fd, size);
                    return;
                }
                event => event,
            };
            let Some(keyboard) = state.process.seat.keyboard_mut(wl_keyboard) else {
                return;
            };
            let left = match &event {
                wl_keyboard::Event::Enter { surface, .. } => {
                    keyboard.focus.enter(window_of(surface))
                }
                wl_keyboard::Event::Leave { .. } => keyboard.focus.leave(),
                _ => None,
            };
            let focused = keyboard.focus.window();
            state.process.seat.note_serial(keyboard_serial(&event));
            if let wl_keyboard::Event::Key {
                serial,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } = event
            {
                state.seat_serial(focused, SeatSerial::Key { serial });
            }
            state.keyboard_event(left, KeyboardSignal::Leave);
            state.focus_changed(left, false);
            if matches!(event, wl_keyboard::Event::Enter { .. }) {
                state.focus_changed(focused, true);
            }
            if let Some(signal) = keyboard_signal(&event) {
                state.keyboard_event(focused, signal);
            }
        });
    }
}

/// The plain numbers of one `wl_keyboard` event; `None` for one that has none to hand on.
fn keyboard_signal(event: &wl_keyboard::Event) -> Option<KeyboardSignal> {
    Some(match *event {
        // The keys down at an enter are no presses, so they are not read.
        wl_keyboard::Event::Enter { .. } => KeyboardSignal::Enter,
        wl_keyboard::Event::Key { key, state, .. } => KeyboardSignal::Key {
            code: key,
            state: state.into(),
        },
        wl_keyboard::Event::Modifiers {
            mods_depressed: depressed,
            mods_latched: latched,
            mods_locked: locked,
            group,
            ..
        } => KeyboardSignal::Modifiers(ModifierMasks {
            depressed,
            latched,
            locked,
            group,
        }),
        wl_keyboard::Event::RepeatInfo { rate, delay } => KeyboardSignal::RepeatInfo {
            rate,
            delay_ms: delay,
        },
        // A leave is handed to the window it left, and the keymap is read on its own.
        _ => return None,
    })
}

impl Dispatch<WlTouch, ()> for State {
    fn event(
        state: &mut Self,
        wl_touch: &WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| {
            if !state.process.seat.holds_touch(wl_touch) {
                return;
            }
            let id = match &event {
                wl_touch::Event::Down { surface, .. } => window_of(surface),
                _ => Some(state.window.id()),
            };
            state.process.seat.note_serial(serial_of_touch(&event));
            if let Some(serial) = touch_serial(&event) {
                state.seat_serial(id, serial);
            }
            let window = id.and_then(|id| state.window.find(id));
            let (Some(window), Some(signal)) = (window, touch_signal(&event)) else {
                return;
            };
            if let Some(next) = window.driver.touch(signal, now_ns()) {
                window.apply(&state.process, next);
            }
        });
    }
}

/// The serial's part of a `wl_touch` event: a touch's down, its up or the cancel of every touch.
fn touch_serial(event: &wl_touch::Event) -> Option<SeatSerial> {
    Some(match *event {
        wl_touch::Event::Down { serial, id, .. } => SeatSerial::TouchDown { serial, id },
        wl_touch::Event::Up { id, .. } => SeatSerial::TouchUp { id },
        wl_touch::Event::Cancel => SeatSerial::TouchCancel,
        _ => return None,
    })
}

/// The plain numbers of one `wl_touch` event; `None` for one that has none to hand on.
fn touch_signal(event: &wl_touch::Event) -> Option<TouchSignal> {
    Some(match *event {
        wl_touch::Event::Down {
            time: time_ms,
            id,
            x,
            y,
            ..
        } => TouchSignal::Down { time_ms, id, x, y },
        wl_touch::Event::Motion {
            time: time_ms,
            id,
            x,
            y,
        } => TouchSignal::Motion { time_ms, id, x, y },
        wl_touch::Event::Up {
            time: time_ms, id, ..
        } => TouchSignal::Up { time_ms, id },
        wl_touch::Event::Frame => TouchSignal::Frame,
        wl_touch::Event::Cancel => TouchSignal::Cancel,
        _ => return None,
    })
}

impl Dispatch<WpCursorShapeManagerV1, ()> for State {
    /// `wp_cursor_shape_manager_v1` has no events.
    fn event(
        state: &mut Self,
        _: &WpCursorShapeManagerV1,
        _: wp_cursor_shape_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |_| {});
    }
}

impl Dispatch<WpCursorShapeDeviceV1, ()> for State {
    /// `wp_cursor_shape_device_v1` has no events.
    fn event(
        state: &mut Self,
        _: &WpCursorShapeDeviceV1,
        _: wp_cursor_shape_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |_| {});
    }
}
