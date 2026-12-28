//! Reads a paste on a `clip-reader` thread, because the other client decides how fast it writes.
//! Time and size are limited, and all bytes read are kept in wiping buffers.

use std::io::{self, ErrorKind};
use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_core::image::Zeroizing;
use framebind_host::utf16::MAX_TEXT_UNITS;
use framebind_text::unwind::drop_panic_payload;

/// A paste that takes longer is refused.
pub(crate) const MAX_PASTE_READ_MS: u32 = 2_000;

/// A UTF-16 unit takes at most 3 UTF-8 bytes. A longer paste is refused, not cut.
pub(crate) const MAX_PASTE_BYTES: usize = MAX_TEXT_UNITS * 3;

const READER_NAME: &str = "clip-reader";

const CHUNK_BYTES: usize = 4_096;

/// The result of waiting for a pipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WaitStep {
    /// Data, the end or room to write. An error counts too, and the next call reports it.
    Ready,
    /// The time is up, or a signal ended the wait.
    TimedOut,
    Failed,
}

/// Where a paste reads from.
pub(crate) trait PasteSource {
    /// Waits at most `timeout_ms` for data or the end.
    fn wait_readable(&mut self, timeout_ms: u32) -> WaitStep;
    /// 0 means the end.
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize>;
}

/// Why a paste was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PasteRefusal {
    TooLong,
    TimedOut,
    Failed,
    Panicked,
}

pub(crate) type Pasted = Result<Zeroizing<Vec<u8>>, PasteRefusal>;

/// Reads `source` to its end.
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

/// Makes room by moving to a new buffer. `Vec` would free the old one without wiping it.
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

/// The paste in UTF-16 units. `None` if it is not UTF-8 or longer than [`MAX_TEXT_UNITS`].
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

/// Delivers the result exactly once. If the thread panics first, it delivers
/// [`PasteRefusal::Panicked`], so the clipboard does not wait forever.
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

/// Starts the thread. `deliver` is called once, on that thread.
///
/// # Errors The system refused to start the thread. `deliver` is not called then.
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
