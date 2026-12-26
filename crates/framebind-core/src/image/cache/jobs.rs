//! The image cache's jobs: what runs on its pool threads, the queue their results come back
//! on, and the one large-decode permit.
//!
//! A job starts only with a place reserved in the result queue ([`Results::reserve`]), so the
//! queue never holds more than [`MAX_IMAGE_DECODE_THREADS`] results and a finished job's send
//! always finds room: no delivery is refused, and none waits for a frame. Every started job
//! delivers exactly once: its [`Place`] sends the result, and a place dropped unsent (a job
//! dropped unrun, a wake hook that panicked) sends [`Outcome::Unrun`] from its `Drop`, so the
//! place comes back to the cache on every path.
//!
//! The wake is the app's inbox's (`InboxShared::ask_wake`), so the host's hook has one
//! framework reference: a result is queued, and the inbox's wake is asked for after the
//! queue's lock is let go. The delivery ends the inbox's wake cycle before it takes this
//! queue, so a result queued after the take asks a wake of its own.
//!
//! Locks: the result queue's lock guards the queue and the reservations, and is held only to
//! change them; the inbox's lock is never taken under it. The permit's
//! lock guards one flag, and a job holds it only to look at the flag and its cancel token (the
//! token's lock is taken under it, never the other way); the cache cancels a token and then
//! wakes the permit's waiters, with neither lock held across the other.

use std::cell::Cell;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use super::super::{
    AssetReader, DecodeAsk, DecodedImage, FileReader, ImageDecoder, ImageError, ImageHeader,
    LARGE_DECODE_PIXELS, MAX_DECODED_IMAGE_BYTES, MAX_ENCODED_IMAGE_BYTES,
    MAX_IMAGE_DECODE_THREADS, MAX_IMAGE_SIDE_PX,
};
use super::source::Source;
use crate::plugin::CancelToken;
use crate::ui_channel::InboxShared;
use crate::unwind::drop_panic_payload;

/// What a finished job hands back.
pub(super) enum Outcome {
    /// The picture, checked against the job's ask, with the encoded bytes the keep switch
    /// keeps.
    Decoded {
        image: DecodedImage,
        kept: Option<Arc<Zeroizing<Vec<u8>>>>,
    },
    /// The job failed, or was cancelled.
    Failed(ImageError),
    /// The job never ran: the pool refused or dropped it.
    Unrun,
}

/// One result, for the entry `index` whose job was number `job`.
pub(super) struct Delivery {
    pub(super) index: u32,
    pub(super) job: u64,
    pub(super) outcome: Outcome,
    /// How long the decoder's header and decode calls took, in µs (for a `from_rgba` source,
    /// its copy): no read, fetch or wait for the permit; 0 for a job that decoded nothing.
    pub(super) decode_us: u32,
}

/// The result queue the pool threads share with the UI thread.
pub(super) struct Results {
    state: Mutex<ResultState>,
    /// The app's inbox, whose wake a result asks for.
    inbox: Weak<InboxShared>,
}

#[derive(Default)]
struct ResultState {
    ready: VecDeque<Delivery>,
    /// Places taken by jobs not yet delivered, the ready ones included.
    reserved: usize,
    /// Set when the cache drops: a result sent then drops on its pool thread, wiped.
    closed: bool,
}

impl Results {
    /// An empty queue whose results wake the host through `inbox`.
    pub(super) fn new(inbox: Weak<InboxShared>) -> Results {
        Results {
            state: Mutex::default(),
            inbox,
        }
    }

    /// A poisoned lock is taken over: no user code runs under it, so its state is whole.
    fn lock(&self) -> MutexGuard<'_, ResultState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// UI thread: a place for one job's result, or `None` when every place is taken or the
    /// queue is closed.
    pub(super) fn reserve(self: &Arc<Self>, index: u32, job: u64) -> Option<Place> {
        let mut state = self.lock();
        if state.closed || state.reserved >= MAX_IMAGE_DECODE_THREADS {
            return None;
        }
        state.reserved += 1;
        Some(Place {
            results: Arc::clone(self),
            index,
            job,
            sent: false,
        })
    }

    /// UI thread: moves the ready results into `into` (empty), freeing their places.
    pub(super) fn take(&self, into: &mut VecDeque<Delivery>) {
        let mut state = self.lock();
        std::mem::swap(&mut state.ready, into);
        state.reserved -= into.len();
    }

    /// Whether a result waits.
    pub(super) fn has_ready(&self) -> bool {
        !self.lock().ready.is_empty()
    }

    /// UI thread, once the host set its wake hook: asks for a wake when results wait.
    pub(super) fn wake_if_ready(&self) {
        if self.has_ready() {
            self.ask_wake();
        }
    }

    /// UI thread (the cache's drop): refuses every later result, which then drops on its pool
    /// thread, and drops the ready ones here, outside the lock.
    pub(super) fn close(&self) {
        let ready = {
            let mut state = self.lock();
            state.closed = true;
            std::mem::take(&mut state.ready)
        };
        drop(ready);
    }

    /// Queues `delivery` and asks for the cycle's wake. A closed queue, or one holding
    /// [`MAX_IMAGE_DECODE_THREADS`] results, hands it back to drop on this thread; a job's
    /// reserved place means the second never happens.
    fn push(&self, delivery: Delivery) {
        let refused = {
            let mut state = self.lock();
            if state.closed || state.ready.len() >= MAX_IMAGE_DECODE_THREADS {
                Some(delivery)
            } else {
                state.ready.push_back(delivery);
                None
            }
        };
        // Outside the lock: the pixels are wiped as they drop.
        if refused.is_none() {
            self.ask_wake();
        }
        drop(refused);
    }

    /// Asks the app's inbox for the delivery cycle's wake, with no lock of this queue held. A
    /// hook that panics leaves the queue whole, and the panic goes on.
    fn ask_wake(&self) {
        if let Some(inbox) = self.inbox.upgrade() {
            inbox.ask_wake();
        }
    }
}

/// A job's reserved place in the result queue. Sending fills it; dropping it unsent fills it
/// with [`Outcome::Unrun`], so the cache gets the place back on every path.
pub(super) struct Place {
    results: Arc<Results>,
    index: u32,
    job: u64,
    sent: bool,
}

impl Place {
    fn send(mut self, outcome: Outcome, decode_us: u32) {
        self.sent = true;
        self.results.push(Delivery {
            index: self.index,
            job: self.job,
            outcome,
            decode_us,
        });
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if !self.sent {
            self.sent = true;
            self.results.push(Delivery {
                index: self.index,
                job: self.job,
                outcome: Outcome::Unrun,
                decode_us: 0,
            });
        }
    }
}

/// The one large-decode permit: a source above [`LARGE_DECODE_PIXELS`] decodes only while it
/// holds it.
#[derive(Default)]
pub(super) struct Permit {
    taken: Mutex<bool>,
    freed: Condvar,
    /// Told each time a job waits for the permit.
    #[cfg(test)]
    pub(super) waiting: Mutex<Option<std::sync::mpsc::Sender<()>>>,
}

impl Permit {
    /// A poisoned lock is taken over: no user code runs under it (a job only reads and sets
    /// the flag and reads its own cancel token), so the flag is whole.
    fn lock(&self) -> MutexGuard<'_, bool> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Pool thread: waits for the permit, or answers `Cancelled` once `cancel` is cancelled.
    fn take(&self, cancel: &CancelToken) -> Result<PermitHeld<'_>, ImageError> {
        let mut taken = self.lock();
        loop {
            if cancel.is_cancelled() {
                return Err(ImageError::Cancelled);
            }
            if !*taken {
                *taken = true;
                return Ok(PermitHeld(self));
            }
            #[cfg(test)]
            if let Some(tx) = &*self.waiting.lock().unwrap_or_else(PoisonError::into_inner) {
                tx.send(()).ok();
            }
            taken = self
                .freed
                .wait(taken)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// UI thread, after cancelling tokens: wakes every waiter, so a cancelled one ends.
    pub(super) fn wake_all(&self) {
        let _taken = self.lock();
        self.freed.notify_all();
    }
}

/// The permit, given back when it drops (on unwind too).
struct PermitHeld<'a>(&'a Permit);

impl Drop for PermitHeld<'_> {
    fn drop(&mut self) {
        *self.0.lock() = false;
        self.0.freed.notify_all();
    }
}

/// The ports a job may call, cloned from the app's when the job starts.
#[derive(Clone, Default)]
pub(super) struct Ports {
    pub(super) decoder: Option<Arc<dyn ImageDecoder>>,
    pub(super) assets: Option<Arc<dyn AssetReader>>,
    pub(super) files: Option<Arc<dyn FileReader>>,
}

impl Ports {
    /// Whether a job for `source` can run: what it needs is installed.
    pub(super) fn serve(&self, source: &Source) -> bool {
        match source {
            Source::Rgba { .. } => true,
            Source::Asset(_) => self.assets.is_some() && self.decoder.is_some(),
            Source::File(_) => self.files.is_some() && self.decoder.is_some(),
            _ => self.decoder.is_some(),
        }
    }
}

/// One job's input.
pub(super) struct Job {
    pub(super) source: Arc<Source>,
    /// Encoded bytes kept from an earlier read, read in place of the source.
    pub(super) kept: Option<Arc<Zeroizing<Vec<u8>>>>,
    pub(super) ports: Ports,
    pub(super) ask: DecodeAsk,
    /// An element draws the picture with `Cover`: the decode covers the ask's box (see
    /// [`covering`]).
    pub(super) cover: bool,
    pub(super) cancel: CancelToken,
    /// The keep switch was on when the job started.
    pub(super) keep: bool,
    pub(super) permit: Arc<Permit>,
    /// The clock the decode time is read from: `Instant::now`, or a test's.
    pub(super) clock: fn() -> Instant,
}

impl Job {
    /// Pool thread: runs the job and delivers its result in `place`. A port's panic is caught
    /// and delivered as [`ImageError::Platform`]; its payload is dropped safely.
    pub(super) fn run(self, place: Place) {
        let spent = Cell::new(Duration::ZERO);
        let outcome = match catch_unwind(AssertUnwindSafe(|| self.work(&spent))) {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(error)) => Outcome::Failed(error),
            Err(payload) => {
                drop_panic_payload(payload);
                Outcome::Failed(ImageError::Platform)
            }
        };
        let decode_us = micros(spent.get());
        // Every input buffer of the job drops here, on the pool thread, wiped.
        drop(self);
        place.send(outcome, decode_us);
    }

    /// The job's steps; the decoder's calls, or the copy, add their time to `spent`.
    fn work(&self, spent: &Cell<Duration>) -> Result<Outcome, ImageError> {
        check(&self.cancel)?;
        if let Source::Rgba {
            width_px,
            height_px,
            opaque,
            pixels,
            ..
        } = &*self.source
        {
            return self.timed(spent, || {
                copy_pixels(*width_px, *height_px, *opaque, pixels)
            });
        }
        let encoded = self.read()?;
        let image = self.decode(encoded.bytes(), spent)?;
        let kept = match encoded {
            Encoded::Read(bytes) if self.keep && self.source.keeps_encoded() => {
                Some(Arc::new(bytes))
            }
            _ => None,
        };
        Ok(Outcome::Decoded { image, kept })
    }

    /// The encoded bytes: kept ones, or the source's.
    fn read(&self) -> Result<Encoded<'_>, ImageError> {
        if let Some(kept) = &self.kept {
            return Ok(Encoded::Borrowed(kept));
        }
        let unavailable = ImageError::Unavailable;
        let cap = MAX_ENCODED_IMAGE_BYTES;
        let read = match &*self.source {
            Source::Static(bytes) => return Ok(Encoded::Borrowed(bytes)),
            Source::Bytes { bytes, .. } => return Ok(Encoded::Borrowed(bytes)),
            Source::Asset(path) => {
                let reader = self.ports.assets.as_ref().ok_or(unavailable)?;
                reader.read(path, cap, &self.cancel)?
            }
            Source::File(path) => {
                let reader = self.ports.files.as_ref().ok_or(unavailable)?;
                reader.read(path, cap, &self.cancel)?
            }
            Source::Loader { load, .. } => load(&self.cancel)?,
            Source::Rgba { .. } => return Err(ImageError::Malformed),
        };
        // A port or a loader that ignores the cap is refused here; the bytes drop wiped.
        if read.len() > cap {
            return Err(ImageError::TooLarge);
        }
        Ok(Encoded::Read(read))
    }

    /// The header, the permit when the source is large, then the decode, held to the ask. The
    /// two decoder calls add their time to `spent`; the wait for the permit does not.
    fn decode(&self, encoded: &[u8], spent: &Cell<Duration>) -> Result<DecodedImage, ImageError> {
        let decoder = self.ports.decoder.as_ref().ok_or(ImageError::Unavailable)?;
        let header = self.timed(spent, || decoder.header(encoded, &self.cancel))?;
        let _permit = if header.pixels() > LARGE_DECODE_PIXELS {
            Some(self.permit.take(&self.cancel)?)
        } else {
            None
        };
        check(&self.cancel)?;
        let ask = if self.cover {
            covering(header, self.ask)
        } else {
            self.ask
        };
        let image = self.timed(spent, || decoder.decode(encoded, ask, &self.cancel))?;
        // The threat model relies on the output being sized by the ask: a larger one is
        // refused, its pixels wiped as it drops.
        if image.width_px() > ask.max_width_px() || image.height_px() > ask.max_height_px() {
            return Err(ImageError::TooManyPixels);
        }
        check(&self.cancel)?;
        Ok(image)
    }
}

impl Job {
    /// Runs `step`, adding the time it takes to `spent`.
    fn timed<T>(&self, spent: &Cell<Duration>, step: impl FnOnce() -> T) -> T {
        let started = (self.clock)();
        let out = step();
        spent.set(spent.get() + ((self.clock)() - started));
        out
    }
}

/// A job's encoded bytes: read by it (wiped when they drop) or held by another.
enum Encoded<'a> {
    Read(Zeroizing<Vec<u8>>),
    Borrowed(&'a [u8]),
}

impl Encoded<'_> {
    fn bytes(&self) -> &[u8] {
        match self {
            Encoded::Read(bytes) => bytes,
            Encoded::Borrowed(bytes) => bytes,
        }
    }
}

/// The ask that covers `ask`'s box with the picture of `header`'s sides, as `Cover` draws it:
/// the source scaled by the larger of the two side ratios, never above 1, each side rounded up,
/// then both sides scaled down together to fit [`MAX_IMAGE_SIDE_PX`] and
/// [`MAX_DECODED_IMAGE_BYTES`].
pub(super) fn covering(header: ImageHeader, ask: DecodeAsk) -> DecodeAsk {
    let (sw, sh) = (f64::from(header.width_px()), f64::from(header.height_px()));
    let scale = (f64::from(ask.max_width_px()) / sw)
        .max(f64::from(ask.max_height_px()) / sh)
        .min(1.0);
    let (w, h) = ((sw * scale).ceil(), (sh * scale).ceil());
    let side_fit = f64::from(MAX_IMAGE_SIDE_PX) / w.max(h);
    let bytes_fit = (MAX_DECODED_IMAGE_BYTES as f64 / (w * h * 4.0)).sqrt();
    let fit = side_fit.min(bytes_fit).min(1.0);
    let (w, h) = if fit < 1.0 {
        ((w * fit).floor(), (h * fit).floor())
    } else {
        (w, h)
    };
    // Each within 1 to 32,768 here, so the casts are exact; `DecodeAsk::new` keeps them
    // within 1 to 4,096.
    DecodeAsk::new(w as u32, h as u32)
}

/// `from_rgba`'s copy into a create's own buffer, on the pool thread.
fn copy_pixels(
    width_px: u32,
    height_px: u32,
    opaque: bool,
    pixels: &[u8],
) -> Result<Outcome, ImageError> {
    #[cfg(test)]
    RGBA_COPIES_HERE.with(|n| n.set(n.get() + 1));
    let image = DecodedImage::new(width_px, height_px, opaque, Zeroizing::new(pixels.to_vec()))?;
    Ok(Outcome::Decoded { image, kept: None })
}

/// `spent` in whole µs, at most `u32::MAX`.
fn micros(spent: Duration) -> u32 {
    u32::try_from(spent.as_micros()).unwrap_or(u32::MAX)
}

fn check(cancel: &CancelToken) -> Result<(), ImageError> {
    if cancel.is_cancelled() {
        return Err(ImageError::Cancelled);
    }
    Ok(())
}

#[cfg(test)]
thread_local! {
    /// `from_rgba` copies made on this thread: where the tests see a copy run.
    pub(super) static RGBA_COPIES_HERE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
