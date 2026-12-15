//! The seat's objects (`wl_seat`, `wl_pointer`, `wl_keyboard`, `wl_touch` and the cursor's
//! `wp_cursor_shape_device_v1`), and the handlers of their events. Each handler decodes its
//! event into plain numbers, hands them to the driver of the window the event is for, and
//! carries out the answer.
//!
//! A pointer's events name no surface: they are for the window its last enter named, whose id is
//! kept until the leave. A touch's down names its surface, and its later events are for the
//! window that holds its id. A keyboard's keys are for the window its last enter named, as a
//! pointer's events are; its keymap and its pace come before any enter, and go to the window the
//! process has. The serial of a press is not kept: nothing here uses one.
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

use crate::driver::{Guarded, guard_dispatch};
use crate::event_loop::now_ns;
use crate::wayland::client::State;
use crate::wayland::cursor::CursorChange;
use crate::wayland::keyboard::{KeyboardSignal, ModifierMasks};
use crate::wayland::pointer::PointerSignal;
use crate::wayland::seat::{Devices, ListedGlobal, PointerFocus, choose_seat};
use crate::wayland::touch::TouchSignal;
use crate::wayland::window::WindowId;
use crate::xkb::{MappedKeymap, Xkb};

/// No `libxkbcommon`: the window works without a keyboard.
const NO_KEYBOARD_LINE: &str = "keyboard_error=NoLibrary";
/// The compositor's keymap was refused: its format, its size or its text. The last one stays.
const BAD_KEYMAP_LINE: &str = "keyboard_error=Keymap";

/// The seat of the process and what draws its cursor.
pub(super) struct SeatClient {
    /// `None` on a compositor without the protocol: the cursor stays as it is.
    shapes: Option<WpCursorShapeManagerV1>,
    seat: Option<Seat>,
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
    focus: PointerFocus,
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
    over: Option<WindowId>,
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
                focus: PointerFocus::default(),
            });
        }
        if !offered.keyboard {
            self.keyboard = None;
        } else if self.keyboard.is_none() {
            self.keyboard = Some(Keyboard {
                keyboard: self.seat.get_keyboard(qh, ()),
                xkb: Xkb::open(),
                over: None,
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
            shapes: globals.bind(qh, 1..=1, ()).ok(),
            seat: None,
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
    }

    /// Shows the cursor of `change`, where the compositor has the protocol.
    pub(super) fn show_cursor(&self, change: CursorChange) {
        let pointer = self.seat.as_ref().and_then(|seat| seat.pointer.as_ref());
        let device = pointer.and_then(|pointer| pointer.shape.as_ref());
        if let (Some(device), Ok(shape)) = (device, Shape::try_from(change.shape)) {
            device.set_shape(change.serial, shape);
        }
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
            self.devices_changed(Devices::default());
        }
    }

    /// The seat has exactly `offered`: what a lost device left open ends.
    fn devices_changed(&mut self, offered: Devices) {
        let window = self.window.get_mut();
        let next = window.driver.devices(offered, now_ns());
        window.apply(&self.process, next);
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

    /// Hands one event of the keyboard to the window `over`, and one with no window of its own
    /// to the one the process has.
    fn keyboard_event(&mut self, over: Option<WindowId>, signal: KeyboardSignal) {
        let window = match signal {
            KeyboardSignal::Modifiers(_) | KeyboardSignal::RepeatInfo { .. } => {
                Some(self.window.get_mut())
            }
            _ => over.and_then(|id| self.window.find(id)),
        };
        if let Some(window) = window {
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
            .then(|| MappedKeymap::open(file, size))
            .flatten()
            // Mapped until the end of the parse.
            .and_then(|keymap| xkb.layout(&keymap));
        let Some(layout) = layout else {
            (window.driver.errors())(BAD_KEYMAP_LINE);
            return;
        };
        let next = window.driver.key_layout(Box::new(layout), now_ns());
        window.apply(&self.process, next);
    }
}

/// The window `surface` is of, or `None` for a surface the host did not make.
fn window_of(surface: &WlSurface) -> Option<WindowId> {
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
            state.pointer_event(left, PointerSignal::Leave);
            if let Some(signal) = pointer_signal(&event) {
                state.pointer_event(over, signal);
            }
        });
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
            let before = keyboard.over;
            match &event {
                wl_keyboard::Event::Enter { surface, .. } => keyboard.over = window_of(surface),
                wl_keyboard::Event::Leave { .. } => keyboard.over = None,
                _ => {}
            }
            let over = keyboard.over;
            if before != over {
                state.keyboard_event(before, KeyboardSignal::Leave);
            }
            if let Some(signal) = keyboard_signal(&event) {
                state.keyboard_event(over, signal);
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
            let window = match &event {
                wl_touch::Event::Down { surface, .. } => {
                    window_of(surface).and_then(|id| state.window.find(id))
                }
                _ => Some(state.window.get_mut()),
            };
            let (Some(window), Some(signal)) = (window, touch_signal(&event)) else {
                return;
            };
            if let Some(next) = window.driver.touch(signal, now_ns()) {
                window.apply(&state.process, next);
            }
        });
    }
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
