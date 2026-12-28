//! The clipboard's Wayland objects and the pipes of its transfers.
//!
//! An offer's types are kept as [`Kinds`] bits, never as the strings another client sent. Drag and
//! drop is not supported, so its offers are destroyed at once.

use std::cell::{Cell, RefCell};
use std::os::fd::{AsFd, OwnedFd};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::io::Errno;
use rustix::time::Timespec;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::WlDataDeviceManager;
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};

use framebind_core::image::Zeroizing;
use framebind_host::driver::{Driver, Guarded, guard_dispatch};
use framebind_host::vsync_arm::NextWake;

use super::reader::{PasteSource, Pasted, WaitStep, spawn_reader, text_units};
use super::writer::{ClipSink, Writers};
use super::{ClipboardPort, Kinds};
use crate::event_loop::{Descriptors, boot_ms, boot_ns, now_ns};
use crate::shell_input::LinuxInput;
use crate::wayland::client::{State, WaylandWindow};

/// Without the timer a sensitive clip is cleared at once.
const NO_TIMER_LINE: &str = "clipboard_error=Timer";

/// UI thread only. No app code runs while the cell is borrowed.
pub(in crate::wayland) struct ClipboardClient {
    objects: RefCell<Objects>,
    /// See [`ClipboardClient::has_last_request`].
    has_last_request: Cell<bool>,
}

struct Objects {
    qh: QueueHandle<State>,
    /// `None` if the compositor lacks it. Copy and paste then do nothing.
    manager: Option<WlDataDeviceManager>,
    /// The seat in use and its data device.
    device: Option<(WlSeat, WlDataDevice)>,
    /// Our living sources by number: the clip's, and briefly the one it replaces.
    sources: Vec<(u64, WlDataSource)>,
    /// The offer of the current selection.
    selection: Option<WlDataOffer>,
    /// Receives the result of a running paste.
    reading: Option<Receiver<Pasted>>,
    writers: Writers,
    /// Wakes the loop when a read ends.
    wake: std::sync::Arc<dyn Fn() + Send + Sync>,
}

impl ClipboardClient {
    /// There is no data device until [`ClipboardClient::use_seat`].
    pub(in crate::wayland) fn new(
        globals: &GlobalList,
        qh: &QueueHandle<State>,
        wake: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> ClipboardClient {
        ClipboardClient {
            objects: RefCell::new(Objects {
                qh: qh.clone(),
                manager: globals.bind(qh, 2..=3, ()).ok(),
                device: None,
                sources: Vec::new(),
                selection: None,
                reading: None,
                writers: Writers::default(),
                wake,
            }),
            has_last_request: Cell::new(false),
        }
    }

    /// Creates the data device of `seat`, in place of another seat's.
    pub(in crate::wayland) fn use_seat(&self, seat: &WlSeat) {
        let mut objects = self.objects.borrow_mut();
        if objects
            .device
            .as_ref()
            .is_some_and(|(held, _)| held == seat)
        {
            return;
        }
        objects.seat_gone();
        let device = objects
            .manager
            .as_ref()
            .map(|manager| manager.get_data_device(seat, &objects.qh, ()));
        objects.device = device.map(|device| (seat.clone(), device));
    }

    pub(in crate::wayland) fn seat_gone(&self) {
        self.objects.borrow_mut().seat_gone();
    }

    /// Whether the compositor must read our last requests before the connection ends. Otherwise it
    /// would keep a secret on the clipboard.
    pub(in crate::wayland) fn has_last_request(&self) -> bool {
        self.has_last_request.get()
    }

    /// Carries out what the clipboard decided since the last call, and sets its timer. Call it
    /// after every call into the driver. `press` is the serial of the last press, for a copy.
    /// `newest` is that of the last event, for an owed clear.
    pub(in crate::wayland) fn carry_out(
        &self,
        driver: &mut Driver<WaylandWindow, LinuxInput>,
        press: Option<u32>,
        newest: Option<u32>,
        descriptors: &Descriptors,
    ) {
        let mut objects = self.objects.borrow_mut();
        let errors = driver.errors();
        let clipboard = &mut driver.shell_input.clipboard;
        let now_ns = boot_ns();
        clipboard.carry_out(&mut *objects, press, now_ns);
        clipboard.clear_owed(&mut *objects, newest);
        let Some(setting) = clipboard.timer_change(now_ns) else {
            return;
        };
        if descriptors.set_clip_timer(setting).is_err() {
            errors(NO_TIMER_LINE);
            clipboard.clear_now(&mut *objects);
            clipboard.clear_owed(&mut *objects, newest);
        }
    }

    fn expired(&self, driver: &mut Driver<WaylandWindow, LinuxInput>) {
        let mut objects = self.objects.borrow_mut();
        driver
            .shell_input
            .clipboard
            .expired(&mut *objects, boot_ns());
    }

    /// The result of a finished read. The inner `None` means the paste was refused or the focus
    /// moved since.
    fn take_paste(
        &self,
        driver: &mut Driver<WaylandWindow, LinuxInput>,
    ) -> Option<Option<Zeroizing<Vec<u8>>>> {
        let mut objects = self.objects.borrow_mut();
        let pasted = match objects.reading.as_ref()?.try_recv() {
            Ok(pasted) => pasted,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(super::reader::PasteRefusal::Failed),
        };
        objects.reading = None;
        let focused = driver.core.focused_element();
        let in_place = driver.shell_input.clipboard.read_ended(focused);
        Some(pasted.ok().filter(|_| in_place))
    }
}

impl Objects {
    fn seat_gone(&mut self) {
        if let Some(offer) = self.selection.take() {
            offer.destroy();
        }
        if let Some((_, device)) = self.device.take() {
            device.release();
        }
    }

    /// Does nothing if the source is gone.
    fn destroy_source(&mut self, source: u64) {
        if let Some(at) = self.sources.iter().position(|(held, _)| *held == source) {
            self.sources.swap_remove(at).1.destroy();
        }
    }
}

impl ClipboardPort for Objects {
    fn offer(&mut self, source: u64, kinds: Kinds, serial: u32) -> bool {
        let (Some(manager), Some((_, device))) = (&self.manager, &self.device) else {
            return false;
        };
        let made = manager.create_data_source(&self.qh, source);
        for mime_type in kinds.types() {
            made.offer(mime_type.to_owned());
        }
        device.set_selection(Some(&made), serial);
        self.sources.push((source, made));
        true
    }

    fn withdraw(&mut self, source: u64) {
        self.destroy_source(source);
    }

    fn read(&mut self) -> bool {
        let Some(offer) = &self.selection else {
            return false;
        };
        let Some(mime_type) = offer_kinds(offer).text_type() else {
            return false;
        };
        let Ok((read_end, write_end)) = std::io::pipe() else {
            return false;
        };
        let read_end = OwnedFd::from(read_end);
        if set_nonblocking(&read_end).is_err() {
            return false;
        }
        // `libwayland-client` duplicates the descriptor for the request, so ours can close now. The
        // read ends when the other client closes its copy.
        offer.receive(mime_type.to_owned(), write_end.as_fd());
        drop(write_end);
        let (sender, receiver) = channel();
        let wake = std::sync::Arc::clone(&self.wake);
        let started = spawn_reader(FdEnd(read_end), boot_ms, move |pasted| {
            // The UI thread may be gone at the close. The result is then dropped and wiped.
            let _ = sender.send(pasted);
            wake();
        });
        if started.is_err() {
            return false;
        }
        self.reading = Some(receiver);
        true
    }
}

/// The types that `offer` named.
fn offer_kinds(offer: &WlDataOffer) -> Kinds {
    offer.data::<AtomicU8>().map_or(Kinds::NONE, |bits| {
        Kinds::from_bits(bits.load(Ordering::Relaxed))
    })
}

/// So a read or write after `poll` never blocks.
pub(super) fn set_nonblocking(fd: &OwnedFd) -> rustix::io::Result<()> {
    let flags = fcntl_getfl(fd)?;
    fcntl_setfl(fd, flags | OFlags::NONBLOCK)
}

/// One end of a pipe.
pub(super) struct FdEnd(pub(super) OwnedFd);

impl FdEnd {
    fn wait(&self, flags: PollFlags, timeout_ms: u32) -> WaitStep {
        let timeout = Timespec {
            tv_sec: i64::from(timeout_ms / 1_000),
            tv_nsec: i64::from(timeout_ms % 1_000) * 1_000_000,
        };
        let mut fds = [PollFd::new(&self.0, flags)];
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) | Err(Errno::INTR) => WaitStep::TimedOut,
            // An error or hang-up counts as ready, and the next read or write reports it.
            Ok(_) => WaitStep::Ready,
            Err(_) => WaitStep::Failed,
        }
    }
}

impl PasteSource for FdEnd {
    fn wait_readable(&mut self, timeout_ms: u32) -> WaitStep {
        self.wait(PollFlags::IN, timeout_ms)
    }

    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        rustix::io::read(&self.0, buffer).map_err(std::io::Error::from)
    }
}

impl ClipSink for FdEnd {
    fn wait_writable(&mut self, timeout_ms: u32) -> WaitStep {
        self.wait(PollFlags::OUT, timeout_ms)
    }

    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        rustix::io::write(&self.0, data).map_err(std::io::Error::from)
    }
}

impl State {
    /// The clipboard's timer fired.
    pub(in crate::wayland) fn clip_expired(&mut self) {
        let window = self.window.get_mut();
        self.process.clipboard.expired(&mut window.driver);
        window.apply(&self.process, NextWake::Unchanged);
    }

    /// Gives a finished paste to the app.
    pub(in crate::wayland) fn paste_arrived(&mut self) {
        let window = self.window.get_mut();
        let Some(pasted) = self.process.clipboard.take_paste(&mut window.driver) else {
            return;
        };
        let units = pasted.and_then(|bytes| text_units(&bytes));
        let wanted = units.is_some_and(|units| window.driver.core.paste(&units));
        let next = window.driver.input(wanted, now_ns());
        window.apply(&self.process, next);
    }

    /// Clears a sensitive clip and wipes every clip's text. Must run before the window goes,
    /// because a compositor that keeps clips accepts a new one only from the client with the
    /// keyboard's focus. A second call does nothing.
    pub(in crate::wayland) fn clipboard_exit(&mut self) {
        let driver = &mut self.window.get_mut().driver;
        let newest = self.process.seat.newest_serial();
        let client = &self.process.clipboard;
        let mut objects = client.objects.borrow_mut();
        let clipboard = &mut driver.shell_input.clipboard;
        if clipboard.exiting(&mut *objects, newest) {
            client.has_last_request.set(true);
        }
    }

    /// Keeps the new selection's offer, and confirms a cut if the selection is our copy.
    fn selection_changed(&mut self, offer: Option<WlDataOffer>) {
        let kinds = offer.as_ref().map(offer_kinds);
        {
            let mut objects = self.process.clipboard.objects.borrow_mut();
            if let Some(before) = std::mem::replace(&mut objects.selection, offer) {
                before.destroy();
            }
        }
        let window = self.window.get_mut();
        let confirmed = window.driver.shell_input.clipboard.selection(kinds);
        let next = match confirmed {
            Some(serial) => {
                let wanted = window
                    .driver
                    .core
                    .copied(i64::try_from(serial).unwrap_or(-1));
                window.driver.input(wanted, now_ns())
            }
            None => NextWake::Unchanged,
        };
        window.apply(&self.process, next);
    }

    /// Another client asks for our clip.
    fn send_asked(&mut self, source: u64, mime_type: &str, fd: OwnedFd) {
        let driver = &self.window.get().driver;
        let payload = driver
            .shell_input
            .clipboard
            .payload(source, Kinds::of(mime_type));
        let objects = self.process.clipboard.objects.borrow();
        // Otherwise `fd` closes unwritten: we did not offer the type, or the clip is gone.
        if let Some(payload) = payload
            && set_nonblocking(&fd).is_ok()
        {
            objects.writers.spawn(FdEnd(fd), payload, boot_ms);
        }
    }

    /// Another client took the selection.
    fn source_cancelled(&mut self, source: u64) {
        self.process
            .clipboard
            .objects
            .borrow_mut()
            .destroy_source(source);
        let window = self.window.get_mut();
        window.driver.shell_input.clipboard.cancelled(source);
        window.apply(&self.process, NextWake::Unchanged);
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| match event {
            wl_data_device::Event::Selection { id } => state.selection_changed(id),
            wl_data_device::Event::Enter {
                id: Some(offer), ..
            } => offer.destroy(),
            _ => {}
        });
    }

    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, AtomicU8::new(0)),
    ]);
}

impl Dispatch<WlDataOffer, AtomicU8> for State {
    fn event(
        state: &mut Self,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        kinds: &AtomicU8,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |_| {
            if let wl_data_offer::Event::Offer { mime_type } = event {
                kinds.fetch_or(Kinds::of(&mime_type).bits(), Ordering::Relaxed);
            }
        });
    }
}

impl Dispatch<WlDataSource, u64> for State {
    fn event(
        state: &mut Self,
        _: &WlDataSource,
        event: wl_data_source::Event,
        source: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                state.send_asked(*source, &mime_type, fd);
            }
            wl_data_source::Event::Cancelled => state.source_cancelled(*source),
            _ => {}
        });
    }
}
