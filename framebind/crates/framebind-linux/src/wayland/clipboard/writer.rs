//! Sends our clip to another client on a `clip-writer` thread, because that client decides how fast
//! it reads. Time and the number of threads are limited. A send past the limit closes its
//! descriptor unwritten, which reads as an empty clip.
//!
//! A thread shares the clip's text, so a clip that is cleared during a send is wiped when the send
//! ends.

use std::io::{self, ErrorKind};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use framebind_text::unwind::drop_panic_payload;

use super::Payload;
use super::reader::WaitStep;

/// A send that takes longer is cut off.
pub(crate) const MAX_CLIP_SEND_MS: u32 = 2_000;

pub(crate) const MAX_CLIP_WRITERS: usize = 2;

const WRITER_NAME: &str = "clip-writer";

/// A pipe that is ready to write takes this many bytes without blocking.
const CHUNK_BYTES: usize = 4_096;

/// Where a send writes to.
pub(crate) trait ClipSink {
    /// Waits at most `timeout_ms` for room.
    fn wait_writable(&mut self, timeout_ms: u32) -> WaitStep;
    fn write(&mut self, data: &[u8]) -> io::Result<usize>;
}

/// Writes all of `data`. False if it took too long, the write failed or the reader closed its end.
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

/// The running `clip-writer` threads.
#[derive(Default)]
pub(crate) struct Writers {
    running: Arc<AtomicUsize>,
}

/// Counts a writer while it lives. Also dropped on a panic or when the thread cannot start.
struct Running(Arc<AtomicUsize>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Writers {
    #[cfg(test)]
    pub(crate) fn running(&self) -> usize {
        self.running.load(Ordering::Acquire)
    }

    /// Starts a thread that writes `payload`. False if too many run already or the thread cannot
    /// start. `sink` is then dropped. A panic ends only this send.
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
                // `_running` drops before `sink`, so a reader that sees the end can start another
                // send.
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
