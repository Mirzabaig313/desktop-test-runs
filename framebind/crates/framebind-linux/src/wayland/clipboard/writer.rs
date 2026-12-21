//! What our data source sends on `send`, on a `clip-writer` thread: the clip's bytes into the
//! descriptor the compositor passed, bounded in time ([`MAX_CLIP_SEND_MS`]), so a reader that
//! reads slowly or never holds neither the UI thread nor the thread for long. At most
//! [`MAX_CLIP_WRITERS`] run at once; a send past them is refused by closing its descriptor
//! unwritten, which the other client reads as an empty clip.
//!
//! A thread shares the clip's text with the clipboard ([`Payload::Text`]): when the clip is
//! cancelled or cleared during a send, the text is wiped as the send ends.

use std::io::{self, ErrorKind};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use framebind_text::unwind::drop_panic_payload;

use super::Payload;
use super::reader::WaitStep;

/// How long one send may take, in ms. Past it the send ends, cut short, and its descriptor is
/// closed.
pub(crate) const MAX_CLIP_SEND_MS: u32 = 2_000;

/// How many `clip-writer` threads run at once.
pub(crate) const MAX_CLIP_WRITERS: usize = 2;

/// The thread's name.
const WRITER_NAME: &str = "clip-writer";

/// The bytes one write takes at most: a pipe that is writable takes this many without blocking.
const CHUNK_BYTES: usize = 4_096;

/// The descriptor a send writes into, as the send sees it.
pub(crate) trait ClipSink {
    /// Waits at most `timeout_ms` for room to write.
    fn wait_writable(&mut self, timeout_ms: u32) -> WaitStep;
    /// One write.
    fn write(&mut self, data: &[u8]) -> io::Result<usize>;
}

/// Writes all of `data` into `sink` within `bound_ms`, on the clock `now_ms`. False when it ended
/// before the last byte: the bound, a failed write, or a reader that closed its end.
pub(crate) fn write_clip(
    sink: &mut impl ClipSink,
    data: &[u8],
    bound_ms: u32,
    mut now_ms: impl FnMut() -> i64,
) -> bool {
    let deadline_ms = now_ms().saturating_add(i64::from(bound_ms));
    let mut sent = 0;
    while sent < data.len() {
        let left_ms = deadline_ms.saturating_sub(now_ms());
        if left_ms <= 0 {
            return false;
        }
        match sink.wait_writable(u32::try_from(left_ms).unwrap_or(u32::MAX)) {
            WaitStep::Ready => {}
            WaitStep::TimedOut => continue,
            WaitStep::Failed => return false,
        }
        let end = data.len().min(sent + CHUNK_BYTES);
        match sink.write(&data[sent..end]) {
            Ok(0) => return false,
            Ok(count) => sent += count.min(end - sent),
            Err(error)
                if matches!(error.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock) => {}
            Err(_) => return false,
        }
    }
    true
}

/// The `clip-writer` threads that run.
#[derive(Default)]
pub(crate) struct Writers {
    running: Arc<AtomicUsize>,
}

/// Counts a writer while it lives: dropped as its thread ends, on unwind too, or with the
/// closure of a thread the system refused to start.
struct Running(Arc<AtomicUsize>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Writers {
    /// How many run now.
    #[cfg(test)]
    pub(crate) fn running(&self) -> usize {
        self.running.load(Ordering::Acquire)
    }

    /// Starts a `clip-writer` thread that writes `payload` into `sink`, on the clock `now_ms`.
    /// False, with `sink` dropped (its descriptor closed) unwritten, when [`MAX_CLIP_WRITERS`]
    /// run already or the system refused the thread. A panic in the write ends that send only.
    pub(crate) fn spawn<S, C>(&self, sink: S, payload: Payload, now_ms: C) -> bool
    where
        S: ClipSink + Send + 'static,
        C: FnMut() -> i64 + Send + 'static,
    {
        let counted = self
            .running
            .try_update(Ordering::AcqRel, Ordering::Acquire, |running| {
                (running < MAX_CLIP_WRITERS).then_some(running + 1)
            });
        if counted.is_err() {
            return false;
        }
        let running = Running(Arc::clone(&self.running));
        std::thread::Builder::new()
            .name(WRITER_NAME.to_owned())
            .spawn(move || {
                // Declared first, dropped last: the count is put right before the descriptor
                // closes, so a reader that sees the end finds the room for another send.
                let mut sink = sink;
                let _running = running;
                let sent = catch_unwind(AssertUnwindSafe(|| {
                    write_clip(&mut sink, payload.bytes(), MAX_CLIP_SEND_MS, now_ms)
                }));
                if let Err(payload) = sent {
                    drop_panic_payload(payload);
                }
            })
            .is_ok()
    }
}
