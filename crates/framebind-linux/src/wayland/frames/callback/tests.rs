//! The frame callback over a socket pair: the test plays the compositor's side by hand, so it
//! needs `libwayland-client` and no display.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

use framebind_host::testing::heap;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{EventQueue, delegate_noop};

use super::*;

/// The id `libwayland-client` gives the display.
const DISPLAY_ID: u32 = 1;
/// `wl_display.delete_id` and `wl_callback.done`, as the wire numbers them.
const DELETE_ID: u32 = 1;
const DONE: u32 = 0;
/// An event with one argument: the object's id, the size and opcode, the argument.
const EVENT_BYTES: u32 = 12;
/// Callbacks before the count, so the tables inside the libraries have their room.
const WARM_UP: u32 = 16;

struct NoEvents;

delegate_noop!(NoEvents: ignore WlRegistry);
delegate_noop!(NoEvents: ignore WlCompositor);
delegate_noop!(NoEvents: ignore WlSurface);

/// The window's side of the connection, and the compositor's end of the socket.
struct Wire {
    conn: Connection,
    _queue: EventQueue<NoEvents>,
    frames: WaylandFrames,
    ticks: Arc<Ticks>,
    compositor: UnixStream,
}

fn wire() -> Wire {
    let (client, compositor) = UnixStream::pair().expect("a socket pair");
    let conn = Connection::from_socket(client).expect("libwayland-client is installed");
    let queue = conn.new_event_queue::<NoEvents>();
    let qh = queue.handle();
    let registry = conn.display().get_registry(&qh, ());
    let globals: WlCompositor = registry.bind(1, 6, &qh, ());
    let surface = globals.create_surface(&qh, ());
    let ticks = Arc::new(Ticks::default());
    let frames = WaylandFrames::new(conn.clone(), surface, None, Arc::clone(&ticks), || {
        panic!("the socket has room");
    });
    frames.flush();
    Wire {
        conn,
        _queue: queue,
        frames,
        ticks,
        compositor,
    }
}

/// The numbers the compositor's end received since the last call.
fn received(compositor: &mut UnixStream) -> Vec<u32> {
    let mut bytes = [0u8; 4096];
    let n = compositor.read(&mut bytes).expect("the requests arrive");
    let (words, rest) = bytes[..n].as_chunks::<4>();
    assert!(rest.is_empty(), "whole words");
    words.iter().map(|word| u32::from_ne_bytes(*word)).collect()
}

impl Wire {
    /// Asks for one tick and commits, and returns the new callback's id from the wire.
    fn request(&mut self) -> u32 {
        self.frames.request_frame();
        self.frames.commit();
        self.frames.flush();
        // `wl_surface.frame` is first: the surface's id, the size and opcode, the new id.
        received(&mut self.compositor)[2]
    }

    /// The compositor's answer: the callback's `done`, then its id is free again.
    fn answer(&mut self, callback: u32) {
        let event = |object: u32, opcode: u32, argument: u32| {
            [object, EVENT_BYTES << 16 | opcode, argument]
        };
        let words = [
            event(callback, DONE, 0),
            event(DISPLAY_ID, DELETE_ID, callback),
        ];
        let bytes: Vec<u8> = words
            .iter()
            .flatten()
            .flat_map(|word| word.to_ne_bytes())
            .collect();
        self.compositor
            .write_all(&bytes)
            .expect("the answer is sent");
    }

    /// Reads and dispatches the answer, as the event loop does.
    fn dispatch(&self) {
        let guard = self.conn.prepare_read().expect("nothing is queued");
        guard.read().expect("the answer is read");
    }
}

#[test]
fn a_done_callback_is_one_tick() {
    let mut wire = wire();
    received(&mut wire.compositor);
    let callback = wire.request();
    assert!(!wire.ticks.take(), "asked, and not answered");
    wire.answer(callback);
    wire.dispatch();
    assert!(wire.ticks.take());
    assert!(!wire.ticks.take(), "and only once");
}

/// The frame a present waits for: every callback counts, and only a tick is one.
#[test]
fn a_commit_counts_as_shown_once_it_is() {
    let mut wire = wire();
    received(&mut wire.compositor);
    assert!(wire.frames.is_shown(), "nothing was asked");
    let tick = wire.request();
    wire.frames.request_shown();
    wire.frames.commit();
    wire.frames.flush();
    let shown = received(&mut wire.compositor)[2];
    assert!(!wire.frames.is_shown());
    wire.answer(tick);
    wire.dispatch();
    assert!(wire.ticks.take());
    assert!(!wire.frames.is_shown(), "one more is to come");
    wire.answer(shown);
    wire.dispatch();
    assert!(wire.frames.is_shown());
    assert!(!wire.ticks.take(), "no tick for the app");
}

/// A caret that blinks asks for a tick with no present. A window hidden since never gets it, and its
/// masked frame must go out all the same: no present waits for that tick.
#[test]
fn a_tick_asked_alone_does_not_hold_back_a_present() {
    let mut wire = wire();
    received(&mut wire.compositor);
    wire.frames.request_tick();
    wire.frames.commit();
    wire.frames.flush();
    let callback = received(&mut wire.compositor)[2];
    assert!(wire.frames.is_shown(), "no present is on its way");
    wire.answer(callback);
    wire.dispatch();
    assert!(wire.ticks.take(), "a tick as any other");
    assert!(wire.frames.is_shown());
}

/// The exact count of rule 11's exception candidate: what one tick costs on Rust's heap inside
/// `wayland-backend`, on each side of it (module docs).
#[test]
fn a_frame_callback_costs_four_heap_operations() {
    let mut wire = wire();
    received(&mut wire.compositor);
    for _ in 0..WARM_UP {
        let callback = wire.request();
        wire.answer(callback);
        wire.dispatch();
        assert!(wire.ticks.take());
    }
    let asked = heap::ops_here(|| {
        wire.frames.request_frame();
        wire.frames.commit();
        wire.frames.flush();
    });
    let callback = received(&mut wire.compositor)[2];
    wire.answer(callback);
    let answered = heap::ops_here(|| wire.dispatch());
    assert!(wire.ticks.take());
    assert_eq!(asked, 2, "two allocations with the request");
    assert_eq!(answered, 2, "two frees with its answer");
}

#[test]
fn the_close_waits_for_the_compositor_to_read() {
    let mut wire = wire();
    received(&mut wire.compositor);
    let conn = wire.conn.clone();
    let waits = std::thread::spawn(move || wait_for_compositor(&conn, 10_000));
    // `wl_display.sync`: the display's id, the size and opcode, the new callback's id.
    let sync = received(&mut wire.compositor)[2];
    wire.answer(sync);
    assert!(waits.join().expect("no panic"));
}

/// A compositor that hangs, and one that is gone, end the wait.
#[test]
fn the_close_waits_no_longer_than_its_bound() {
    let wire = wire();
    assert!(!wait_for_compositor(&wire.conn, 20));
    drop(wire.compositor);
    assert!(!wait_for_compositor(&wire.conn, 10_000));
}
