//! A paste's read on the `clip-reader` thread: the selection's text from the pipe the source
//! client writes into, bounded in time ([`MAX_PASTE_READ_MS`]) and size ([`MAX_PASTE_BYTES`]),
//! then checked as UTF-8 and counted in UTF-16 units ([`MAX_TEXT_UNITS`]) before it reaches the
//! app. Every byte read is held in a wiping buffer, and every refusal wipes what was read.
//!
//! The read runs on a thread of its own because the other client decides how fast it writes; the
//! UI thread never waits for it. One runs at a time (the clipboard refuses a second paste while
//! one reads), and it ends after its one read, within the bound.

use std::io::{self, ErrorKind};
use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_core::image::Zeroizing;
use framebind_host::utf16::MAX_TEXT_UNITS;
use framebind_text::unwind::drop_panic_payload;

/// How long a paste's read may take, in ms: the source client's whole write, from the read's
/// start. Past it the paste is refused.
pub(crate) const MAX_PASTE_READ_MS: u32 = 2_000;

/// The most bytes a paste may read: [`MAX_TEXT_UNITS`] UTF-16 units take at most 3 UTF-8 bytes
/// each. More is refused whole, never cut.
pub(crate) const MAX_PASTE_BYTES: usize = MAX_TEXT_UNITS * 3;

/// The thread's name.
const READER_NAME: &str = "clip-reader";

/// The bytes one read takes at most.
const CHUNK_BYTES: usize = 4_096;

/// What a wait on a pipe's end found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WaitStep {
    /// It is ready: data or the end to read, room to write.
    Ready,
    /// The time given passed first, or a signal ended the wait.
    TimedOut,
    /// The wait failed.
    Failed,
}

/// The read end of the pipe a paste reads, as the read sees it.
pub(crate) trait PasteSource {
    /// Waits at most `timeout_ms` for data or the end.
    fn wait_readable(&mut self, timeout_ms: u32) -> WaitStep;
    /// One read; 0 is the end.
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize>;
}

/// Why a paste was refused. Its `Debug` holds no text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PasteRefusal {
    /// More than [`MAX_PASTE_BYTES`].
    TooLong,
    /// The source client did not finish within the bound.
    TimedOut,
    /// The pipe failed.
    Failed,
    /// The read panicked.
    Panicked,
}

/// The bytes a paste read, or why it was refused.
pub(crate) type Pasted = Result<Zeroizing<Vec<u8>>, PasteRefusal>;

/// Reads `source` to its end within `bound_ms`, on the clock `now_ms`, into a wiping buffer.
pub(crate) fn read_paste(
    source: &mut impl PasteSource,
    bound_ms: u32,
    mut now_ms: impl FnMut() -> i64,
) -> Pasted {
    let deadline_ms = now_ms().saturating_add(i64::from(bound_ms));
    let mut text = Zeroizing::new(Vec::new());
    let mut chunk = Zeroizing::new([0u8; CHUNK_BYTES]);
    loop {
        let left_ms = deadline_ms.saturating_sub(now_ms());
        if left_ms <= 0 {
            return Err(PasteRefusal::TimedOut);
        }
        match source.wait_readable(u32::try_from(left_ms).unwrap_or(u32::MAX)) {
            WaitStep::Ready => {}
            WaitStep::TimedOut => continue,
            WaitStep::Failed => return Err(PasteRefusal::Failed),
        }
        let count = match source.read(&mut chunk[..]) {
            Ok(0) => return Ok(text),
            Ok(count) => count.min(CHUNK_BYTES),
            Err(error)
                if matches!(error.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock) =>
            {
                continue;
            }
            Err(_) => return Err(PasteRefusal::Failed),
        };
        if text.len().saturating_add(count) > MAX_PASTE_BYTES {
            return Err(PasteRefusal::TooLong);
        }
        grow(&mut text, count);
        text.extend_from_slice(&chunk[..count]);
    }
}

/// Makes room in `text` for `more` bytes in a new buffer, so the old one is wiped as it drops
/// rather than freed by a growth unwiped.
fn grow(text: &mut Zeroizing<Vec<u8>>, more: usize) {
    let needed = text.len() + more;
    if needed <= text.capacity() {
        return;
    }
    let capacity = needed
        .max(text.capacity().saturating_mul(2))
        .min(MAX_PASTE_BYTES);
    let mut bigger = Zeroizing::new(Vec::with_capacity(capacity));
    bigger.extend_from_slice(text);
    *text = bigger;
}

/// The paste's bytes as UTF-16 units for `HostCore::paste`, in a wiping buffer; `None` for bytes
/// that are not UTF-8 or for more than [`MAX_TEXT_UNITS`] units.
pub(crate) fn text_units(bytes: &[u8]) -> Option<Zeroizing<Vec<u16>>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let count = text.encode_utf16().count();
    if count > MAX_TEXT_UNITS {
        return None;
    }
    let mut units = Zeroizing::new(Vec::with_capacity(count));
    units.extend(text.encode_utf16());
    Some(units)
}

/// Hands the read's result to the UI thread once: by [`Delivery::deliver`], or as
/// [`PasteRefusal::Panicked`] when the thread unwinds before it, so the clipboard never waits for
/// a read that ended.
struct Delivery<F: FnOnce(Pasted)>(Option<F>);

impl<F: FnOnce(Pasted)> Delivery<F> {
    fn deliver(&mut self, pasted: Pasted) {
        if let Some(deliver) = self.0.take() {
            deliver(pasted);
        }
    }
}

impl<F: FnOnce(Pasted)> Drop for Delivery<F> {
    fn drop(&mut self) {
        self.deliver(Err(PasteRefusal::Panicked));
    }
}

/// Starts the `clip-reader` thread on `source`, on the clock `now_ms`; `deliver` gets its
/// result once, on that thread (it sends it to the UI thread and wakes the loop). A panic in the
/// read refuses that paste only. The error is the thread's start, refused by the system; the
/// paste is then refused and nothing is delivered.
pub(crate) fn spawn_reader<S, C, F>(source: S, now_ms: C, deliver: F) -> io::Result<()>
where
    S: PasteSource + Send + 'static,
    C: FnMut() -> i64 + Send + 'static,
    F: FnOnce(Pasted) + Send + 'static,
{
    std::thread::Builder::new()
        .name(READER_NAME.to_owned())
        .spawn(move || {
            let mut delivery = Delivery(Some(deliver));
            let mut source = source;
            let read = catch_unwind(AssertUnwindSafe(|| {
                read_paste(&mut source, MAX_PASTE_READ_MS, now_ms)
            }));
            let pasted = read.unwrap_or_else(|payload| {
                drop_panic_payload(payload);
                Err(PasteRefusal::Panicked)
            });
            delivery.deliver(pasted);
        })
        .map(drop)
}
