//! The clipboard's Wayland objects (`wl_data_device_manager`, the seat's `wl_data_device`, our
//! `wl_data_source`s and the selection's `wl_data_offer`), the handlers of their events, and the
//! pipes of the transfers.
//!
//! Every handler runs inside [`guard_dispatch`]. An offer's types are kept as [`Kinds`] bits in
//! its user data, never as the strings the compositor sends. The selection's offer is the one
//! offer kept; a drag-and-drop offer is destroyed when it comes, as the host takes no drops.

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
use wayland_client::protocol::wl_data_device_manager::{self, WlDataDeviceManager};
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
use crate::accessibility::LinuxSync;
use crate::event_loop::{Descriptors, boot_ms, boot_ns, now_ns};
use crate::shell_input::LinuxInput;
use crate::wayland::client::{State, WaylandWindow};

/// The clipboard's timer could not be set: a sensitive clip is cleared at once.
const NO_TIMER_LINE: &str = "clipboard_error=Timer";

/// The clipboard's objects. UI thread only; the cell is borrowed for one step at a time, and no
/// app code runs while it is.
pub(in crate::wayland) struct ClipboardClient {
    objects: RefCell<Objects>,
    /// The close asked the compositor to drop its copy of a secret
    /// ([`ClipboardClient::has_last_request`]).
    has_last_request: Cell<bool>,
}

/// What [`ClipboardClient`]'s cell holds: the port the clipboard's decisions are carried out on.
struct Objects {
    qh: QueueHandle<State>,
    /// `None` on a compositor without it: copy and paste do nothing.
    manager: Option<WlDataDeviceManager>,
    /// The data device of the seat the host takes its input from, with that seat.
    device: Option<(WlSeat, WlDataDevice)>,
    /// Our sources that stand, by their number: our clip's, and one replaced in the same step.
    sources: Vec<(u64, WlDataSource)>,
    /// The selection's offer, the one offer kept.
    selection: Option<WlDataOffer>,
    /// The paste's read that runs: its result comes on this.
    reading: Option<Receiver<Pasted>>,
    writers: Writers,
    /// Wakes the loop when a read ends.
    wake: std::sync::Arc<dyn Fn() + Send + Sync>,
}

impl ClipboardClient {
    /// The clipboard of `globals`, with no data device until a seat is used; `wake` wakes the loop.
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

    /// The host takes its input from `seat`: its data device is made, in place of another
    /// seat's.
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

    /// The seat is gone: its data device and the selection's offer go.
    pub(in crate::wayland) fn seat_gone(&self) {
        self.objects.borrow_mut().seat_gone();
    }

    /// Whether the compositor has to read our last requests before the connection ends, or a
    /// secret stays on the clipboard.
    pub(in crate::wayland) fn has_last_request(&self) -> bool {
        self.has_last_request.get()
    }

    /// Carries out what `driver`'s clipboard decided since the last step, a copy with `press`,
    /// the serial of the seat's last press, and a clear that is owed with `newest`, the serial of
    /// its last event, and sets its timer on `descriptors`. The shell calls it after every call
    /// into the driver.
    pub(in crate::wayland) fn carry_out(
        &self,
        driver: &mut Driver<WaylandWindow, LinuxInput, LinuxSync>,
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

    /// The clipboard's timer fired.
    fn expired(&self, driver: &mut Driver<WaylandWindow, LinuxInput, LinuxSync>) {
        let mut objects = self.objects.borrow_mut();
        driver
            .shell_input
            .clipboard
            .expired(&mut *objects, boot_ns());
    }

    /// The paste's read that ended, if one did: its bytes, or `None` when it was refused or the
    /// focus moved since the paste was asked for (the bytes are wiped then).
    fn take_paste(
        &self,
        driver: &mut Driver<WaylandWindow, LinuxInput, LinuxSync>,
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

    /// Destroys our source `source` and forgets it; nothing for one that is gone.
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
        // `libwayland-client` duplicates the descriptor as it writes the request (its
        // `wl_closure_marshal`; not checked here), so ours closes now and the source client's
        // close is the end the read waits for.
        offer.receive(mime_type.to_owned(), write_end.as_fd());
        drop(write_end);
        let (sender, receiver) = channel();
        let wake = std::sync::Arc::clone(&self.wake);
        let started = spawn_reader(FdEnd(read_end), boot_ms, move |pasted| {
            // The UI thread may be gone at the close: the result is dropped then, and wiped.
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

/// The types `offer` named, as its user data holds them.
fn offer_kinds(offer: &WlDataOffer) -> Kinds {
    offer.data::<AtomicU8>().map_or(Kinds::NONE, |bits| {
        Kinds::from_bits(bits.load(Ordering::Relaxed))
    })
}

/// Sets `fd` non-blocking, so a read or write after `poll` never waits.
pub(super) fn set_nonblocking(fd: &OwnedFd) -> rustix::io::Result<()> {
    let flags = fcntl_getfl(fd)?;
    fcntl_setfl(fd, flags | OFlags::NONBLOCK)
}

/// One end of a pipe, read by a paste or written by a send.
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
            // An error or a hang-up is ready too: the read or write that follows reports it.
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
    /// The clipboard's timer fired: a sensitive clip still ours is cleared.
    pub(in crate::wayland) fn clip_expired(&mut self) {
        let window = self.window.get_mut();
        self.process.clipboard.expired(&mut window.driver);
        window.apply(&self.process, NextWake::Unchanged);
    }

    /// The wake: a paste's read that ended hands its text to the field it was asked for in.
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

    /// The host is closing: a sensitive clip still ours is cleared, and every clip's text wiped.
    /// Before the window goes, since a compositor that keeps clips lets only the client with the
    /// keyboard's focus replace one; a second call finds nothing.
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

    /// The compositor named a new selection: the offer kept, and our cut confirmed when it is
    /// our copy's.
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

    /// Our source `source` asks for the clip as `mime_type`, written into `fd`.
    fn send_asked(&mut self, source: u64, mime_type: &str, fd: OwnedFd) {
        let driver = &self.window.get().driver;
        let payload = driver
            .shell_input
            .clipboard
            .payload(source, Kinds::of(mime_type));
        let objects = self.process.clipboard.objects.borrow();
        // A type we did not offer, a clip that is gone, or too many sends: `fd` closes unwritten.
        if let Some(payload) = payload
            && set_nonblocking(&fd).is_ok()
        {
            objects.writers.spawn(FdEnd(fd), payload, boot_ms);
        }
    }

    /// Our source `source` was cancelled: another client took the selection.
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

impl Dispatch<WlDataDeviceManager, ()> for State {
    /// `wl_data_device_manager` has no events.
    fn event(
        state: &mut Self,
        _: &WlDataDeviceManager,
        _: wl_data_device_manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |_| {});
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    /// A new offer (its types come next), the selection, and drag-and-drop, which the host does
    /// not take: its offer is destroyed at once.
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
    /// The types the offer has, kept as bits.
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
    /// Another client asks for our clip, or our source is cancelled.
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
