//! A send over scripted descriptors and a fake clock, and the bound on the writer threads.

use std::io::{self, ErrorKind};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use framebind_core::image::Zeroizing;

use super::super::Payload;
use super::super::reader::WaitStep;
use super::super::writer::*;
use super::HANG_GUARD;

/// A descriptor that takes at most `room` bytes a write, or fails.
struct Sink {
    taken: Vec<u8>,
    room: usize,
    fails: Option<ErrorKind>,
}

impl Sink {
    fn new(room: usize) -> Sink {
        Sink {
            taken: Vec::new(),
            room,
            fails: None,
        }
    }
}

impl ClipSink for Sink {
    fn wait_writable(&mut self, _: u32) -> WaitStep {
        WaitStep::Ready
    }

    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if let Some(kind) = self.fails {
            return Err(io::Error::from(kind));
        }
        let count = data.len().min(self.room);
        self.taken.extend_from_slice(&data[..count]);
        Ok(count)
    }
}

/// `data` sent into `sink`, which never stalls, so the clock stands still.
fn send(sink: &mut Sink, data: &[u8]) -> bool {
    write_clip(sink, data, MAX_CLIP_SEND_MS, || 0)
}

#[test]
fn a_send_writes_the_whole_clip() {
    let data: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
    let mut sink = Sink::new(1_000);
    assert!(send(&mut sink, &data));
    assert_eq!(sink.taken, data);
}

#[test]
fn a_slow_reader_ends_the_send() {
    let clock = std::rc::Rc::new(std::cell::Cell::new(0i64));
    struct Stalled(std::rc::Rc<std::cell::Cell<i64>>);
    impl ClipSink for Stalled {
        fn wait_writable(&mut self, timeout_ms: u32) -> WaitStep {
            self.0.set(self.0.get() + i64::from(timeout_ms));
            WaitStep::TimedOut
        }
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            unreachable!("never writable")
        }
    }
    let reads = std::rc::Rc::clone(&clock);
    let sent = write_clip(
        &mut Stalled(std::rc::Rc::clone(&clock)),
        b"x",
        MAX_CLIP_SEND_MS,
        || reads.get(),
    );
    assert!(!sent);
    assert_eq!(clock.get(), i64::from(MAX_CLIP_SEND_MS));
}

#[test]
fn a_closed_reader_ends_the_send() {
    let mut sink = Sink::new(1_000);
    sink.fails = Some(ErrorKind::BrokenPipe);
    assert!(!send(&mut sink, b"hello"));
    let mut full = Sink::new(0);
    assert!(!send(&mut full, b"hello"), "a write of nothing ends it");
}

/// A descriptor that waits for its gate, then fails or panics, and says when it is dropped.
struct Gated {
    gate: Arc<Mutex<Receiver<()>>>,
    dropped: Sender<()>,
    panics: bool,
}

impl ClipSink for Gated {
    fn wait_writable(&mut self, _: u32) -> WaitStep {
        let gate = self
            .gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = gate.recv_timeout(HANG_GUARD);
        WaitStep::Ready
    }

    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        assert!(!self.panics, "a writer's panic");
        Err(io::Error::from(ErrorKind::BrokenPipe))
    }
}

impl Drop for Gated {
    fn drop(&mut self) {
        let _ = self.dropped.send(());
    }
}

fn text() -> Payload {
    Payload::Text(Arc::new(Zeroizing::new(b"clip".to_vec())))
}

#[test]
fn sends_past_the_bound_are_refused() {
    let writers = Writers::default();
    let (open, gate) = channel();
    let gate = Arc::new(Mutex::new(gate));
    let (dropped, ended) = channel();
    let sink = || Gated {
        gate: Arc::clone(&gate),
        dropped: dropped.clone(),
        panics: false,
    };
    for _ in 0..MAX_CLIP_WRITERS {
        assert!(writers.spawn(sink(), text(), || 0));
    }
    assert!(!writers.spawn(sink(), text(), || 0));
    ended
        .recv_timeout(HANG_GUARD)
        .expect("the refused sink is closed at once");
    for _ in 0..MAX_CLIP_WRITERS {
        open.send(()).expect("a writer waits");
        ended.recv_timeout(HANG_GUARD).expect("its send ends");
    }
    assert_eq!(writers.running(), 0);
    assert!(writers.spawn(sink(), text(), || 0), "room again");
    open.send(()).expect("a writer waits");
    ended.recv_timeout(HANG_GUARD).expect("its send ends");
}

#[test]
fn a_panic_ends_only_its_send() {
    let writers = Writers::default();
    let (open, gate) = channel();
    let gate = Arc::new(Mutex::new(gate));
    let (dropped, ended) = channel();
    assert!(writers.spawn(
        Gated {
            gate: Arc::clone(&gate),
            dropped,
            panics: true,
        },
        Payload::Hint,
        || 0,
    ));
    open.send(()).expect("the writer waits");
    ended.recv_timeout(HANG_GUARD).expect("its send ends");
    assert_eq!(writers.running(), 0, "the count is put right on unwind");
}
