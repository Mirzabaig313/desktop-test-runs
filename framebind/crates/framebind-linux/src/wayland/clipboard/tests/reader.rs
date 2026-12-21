//! The paste's read over scripted pipes and a fake clock, and the checks of its text.

use std::cell::Cell;
use std::collections::VecDeque;
use std::io::{self, ErrorKind};
use std::rc::Rc;
use std::sync::mpsc::channel;
use std::time::Duration;

use framebind_host::utf16::MAX_TEXT_UNITS;

use super::super::reader::*;
use framebind_test::free_spy::watch;

use super::HANG_GUARD;

/// What a scripted pipe does at its next read.
enum Step {
    Bytes(Vec<u8>),
    /// That many bytes of the letter `a`, without a script entry for each chunk.
    Letters(usize),
    Fail(ErrorKind),
    Panic,
}

/// A pipe that is always ready and reads its script, then its end; with `stalls`, every wait
/// times out after the whole time it was given, on `clock`.
struct Scripted {
    steps: VecDeque<Step>,
    stalls: bool,
    /// Every wait fails.
    broken: bool,
    clock: Rc<Cell<i64>>,
}

impl Scripted {
    fn new(steps: Vec<Step>) -> Scripted {
        Scripted {
            steps: steps.into(),
            stalls: false,
            broken: false,
            clock: Rc::default(),
        }
    }
}

impl PasteSource for Scripted {
    fn wait_readable(&mut self, timeout_ms: u32) -> WaitStep {
        if self.broken {
            return WaitStep::Failed;
        }
        if self.stalls {
            self.clock.set(self.clock.get() + i64::from(timeout_ms));
            return WaitStep::TimedOut;
        }
        WaitStep::Ready
    }

    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self.steps.pop_front() {
            None => Ok(0),
            Some(Step::Bytes(bytes)) => {
                buffer[..bytes.len()].copy_from_slice(&bytes);
                Ok(bytes.len())
            }
            Some(Step::Letters(left)) => {
                let count = left.min(buffer.len());
                buffer[..count].fill(b'a');
                if left > count {
                    self.steps.push_front(Step::Letters(left - count));
                }
                Ok(count)
            }
            Some(Step::Fail(kind)) => Err(io::Error::from(kind)),
            Some(Step::Panic) => panic!("a reader's panic"),
        }
    }
}

/// `source` read with the production bound on its own clock.
fn read(mut source: Scripted) -> Pasted {
    let clock = Rc::clone(&source.clock);
    read_paste(&mut source, MAX_PASTE_READ_MS, move || clock.get())
}

#[test]
fn a_paste_is_read_to_its_end() {
    let steps = vec![
        Step::Bytes("hé".into()),
        Step::Fail(ErrorKind::Interrupted),
        Step::Fail(ErrorKind::WouldBlock),
        Step::Bytes("llo".into()),
    ];
    let bytes = read(Scripted::new(steps)).expect("read");
    assert_eq!(&bytes[..], "héllo".as_bytes());
}

#[test]
fn a_paste_at_the_bound_is_read() {
    let bytes = read(Scripted::new(vec![Step::Letters(MAX_PASTE_BYTES)])).expect("read");
    assert_eq!(bytes.len(), MAX_PASTE_BYTES);
}

#[test]
fn a_paste_past_the_bound_is_refused() {
    let pasted = read(Scripted::new(vec![Step::Letters(MAX_PASTE_BYTES + 1)]));
    assert_eq!(pasted.err(), Some(PasteRefusal::TooLong));
}

#[test]
fn a_slow_paste_ends_at_the_bound() {
    let mut source = Scripted::new(Vec::new());
    source.stalls = true;
    let clock = Rc::clone(&source.clock);
    assert_eq!(read(source).err(), Some(PasteRefusal::TimedOut));
    assert_eq!(clock.get(), i64::from(MAX_PASTE_READ_MS));
}

#[test]
fn a_failed_pipe_refuses_the_paste() {
    let steps = vec![
        Step::Bytes(b"ab".to_vec()),
        Step::Fail(ErrorKind::BrokenPipe),
    ];
    assert_eq!(read(Scripted::new(steps)).err(), Some(PasteRefusal::Failed));
    let mut broken = Scripted::new(vec![Step::Bytes(b"ab".to_vec())]);
    broken.broken = true;
    assert_eq!(read(broken).err(), Some(PasteRefusal::Failed));
}

#[test]
fn a_paste_of_bad_utf8_is_refused() {
    for bytes in [&b"\xff"[..], b"ab\xc3", b"\xed\xa0\x80", b"\xc0\x80"] {
        assert!(text_units(bytes).is_none(), "{bytes:?}");
    }
}

#[test]
fn a_paste_past_the_unit_limit_is_refused() {
    let at = "a".repeat(MAX_TEXT_UNITS);
    assert_eq!(
        text_units(at.as_bytes()).map(|units| units.len()),
        Some(MAX_TEXT_UNITS)
    );
    let past = "a".repeat(MAX_TEXT_UNITS + 1);
    assert!(text_units(past.as_bytes()).is_none());
}

#[test]
fn text_units_count_a_surrogate_pair_twice() {
    let units = text_units("a😀".as_bytes()).expect("UTF-8");
    assert_eq!(&units[..], &[0x61, 0xD83D, 0xDE00]);
}

/// A scripted pipe that can cross to the reader thread: it holds no clock of its own.
struct Sendable(Vec<u8>, bool);

impl PasteSource for Sendable {
    fn wait_readable(&mut self, _: u32) -> WaitStep {
        WaitStep::Ready
    }

    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        assert!(!self.1, "a reader's panic");
        let count = self.0.len().min(buffer.len());
        buffer[..count].copy_from_slice(&self.0[..count]);
        self.0.drain(..count);
        Ok(count)
    }
}

#[test]
fn a_reader_panic_refuses_that_paste_only() {
    let (sender, receiver) = channel();
    let deliver = |sender: std::sync::mpsc::Sender<Pasted>| move |pasted| drop(sender.send(pasted));
    spawn_reader(Sendable(b"x".to_vec(), true), || 0, deliver(sender.clone())).expect("started");
    let first = receiver.recv_timeout(HANG_GUARD).expect("delivered");
    assert_eq!(first.err(), Some(PasteRefusal::Panicked));
    spawn_reader(Sendable(b"next".to_vec(), false), || 0, deliver(sender)).expect("started");
    let second = receiver.recv_timeout(HANG_GUARD).expect("delivered");
    assert_eq!(second.expect("read").as_slice(), b"next");
    assert!(
        receiver.recv_timeout(Duration::from_millis(1)).is_err(),
        "each once"
    );
}

#[test]
fn read_paste_leaves_a_panic_to_its_thread() {
    // `read_paste` itself does not catch: the thread does (`spawn_reader`).
    let caught = std::panic::catch_unwind(|| read(Scripted::new(vec![Step::Panic])));
    assert!(caught.is_err());
}

/// The marker a pasted text holds in the wipe tests. The test keeps no heap copy of it: the
/// source writes it from this literal.
const MARKER: &str = "clip-reader-marker";

/// A pipe that reads `left` bytes of [`MARKER`] over and over, `per_read` at a time, then its end.
struct Markers {
    left: usize,
    per_read: usize,
}

impl PasteSource for Markers {
    fn wait_readable(&mut self, _: u32) -> WaitStep {
        WaitStep::Ready
    }

    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.left.min(self.per_read).min(buffer.len());
        for (at, byte) in buffer[..count].iter_mut().enumerate() {
            *byte = MARKER.as_bytes()[at % MARKER.len()];
        }
        self.left -= count;
        Ok(count)
    }
}

#[test]
fn a_grown_paste_frees_only_wiped_blocks() {
    // Reads of one marker each make the buffer grow many times before the end.
    let mut source = Markers {
        left: MARKER.len() * 200,
        per_read: MARKER.len(),
    };
    // The text is dropped inside the watch, as the paste is done with it.
    let (read, freed) = watch(MARKER, || {
        read_paste(&mut source, MAX_PASTE_READ_MS, || 0).map(|bytes| bytes.len())
    });
    assert_eq!(read, Ok(MARKER.len() * 200));
    assert_eq!(freed, 0, "a block was freed holding pasted text");
}

#[test]
fn a_refused_paste_frees_only_wiped_blocks() {
    let mut source = Markers {
        left: MAX_PASTE_BYTES + 1,
        per_read: 4_096,
    };
    let (read, freed) = watch(MARKER, || {
        read_paste(&mut source, MAX_PASTE_READ_MS, || 0).map(|bytes| bytes.len())
    });
    assert_eq!(read, Err(PasteRefusal::TooLong));
    assert_eq!(freed, 0, "a block was freed holding pasted text");
}
