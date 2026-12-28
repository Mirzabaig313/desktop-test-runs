//! The image cache's jobs: what runs on its pool threads, and the queue of their results.
//!
//! A job starts only with a reserved [`Place`] in the result queue, so its result always fits. A
//! place that is dropped without a result, because the job never ran or a hook panicked, reports
//! [`Outcome::Unrun`]. The cache thus gets every place back.
//!
//! Lock order: neither the inbox nor a wake is called under the queue's lock. A cancel token's lock
//! may be taken under the permit's lock, never the other way round.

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

pub(super) enum Outcome {
    /// The picture, and the encoded bytes if they are kept.
    Decoded {
        image: DecodedImage,
        kept: Option<Arc<Zeroizing<Vec<u8>>>>,
    },
    /// Failed or cancelled.
    Failed(ImageError),
    /// The pool refused or dropped the job.
    Unrun,
}

/// The result of job number `job`, for the entry `index`.
pub(super) struct Delivery {
    pub(super) index: u32,
    pub(super) job: u64,
    pub(super) outcome: Outcome,
    /// The time of the decoder's calls in µs, or of the copy for a `from_rgba` source.
    pub(super) decode_us: u32,
}

/// The queue between the pool threads and the UI thread.
pub(super) struct Results {
    state: Mutex<ResultState>,
    inbox: Weak<InboxShared>,
}

#[derive(Default)]
struct ResultState {
    ready: VecDeque<Delivery>,
    /// Places of jobs whose results the cache has not taken.
    reserved: usize,
    /// The cache is gone, and later results are dropped.
    closed: bool,
}

impl Results {
    pub(super) fn new(inbox: Weak<InboxShared>) -> Results {
        Results {
            state: Mutex::default(),
            inbox,
        }
    }

    /// No user code runs under the lock, so the state of a poisoned one is whole.
    fn lock(&self) -> MutexGuard<'_, ResultState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A place for one result. `None` when all are taken or the queue is closed.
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

    /// Moves the results into `into`, which must be empty, and frees their places.
    pub(super) fn take(&self, into: &mut VecDeque<Delivery>) {
        let mut state = self.lock();
        std::mem::swap(&mut state.ready, into);
        state.reserved -= into.len();
    }

    pub(super) fn has_ready(&self) -> bool {
        !self.lock().ready.is_empty()
    }

    pub(super) fn wake_if_ready(&self) {
        if self.has_ready() {
            self.ask_wake();
        }
    }

    /// Refuses every later result and drops the ready ones.
    pub(super) fn close(&self) {
        let ready = {
            let mut state = self.lock();
            state.closed = true;
            std::mem::take(&mut state.ready)
        };
        drop(ready);
    }

    /// Queues `delivery` and asks for a wake. A closed queue drops it.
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
        // Wakes and wipes outside the lock.
        if refused.is_none() {
            self.ask_wake();
        }
        drop(refused);
    }

    fn ask_wake(&self) {
        if let Some(inbox) = self.inbox.upgrade() {
            inbox.ask_wake();
        }
    }
}

/// A job's reserved place in the result queue. Dropped without a result, it sends
/// [`Outcome::Unrun`].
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

/// Held while decoding a source above [`LARGE_DECODE_PIXELS`], so that only one runs at a time.
#[derive(Default)]
pub(super) struct Permit {
    taken: Mutex<bool>,
    freed: Condvar,
    /// Told each time a job waits.
    #[cfg(test)]
    pub(super) waiting: Mutex<Option<std::sync::mpsc::Sender<()>>>,
}

impl Permit {
    /// No user code runs under the lock, so the flag of a poisoned one is right.
    fn lock(&self) -> MutexGuard<'_, bool> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for the permit, or fails with `Cancelled`.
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

    /// Lets waiting jobs notice that they were cancelled.
    pub(super) fn wake_all(&self) {
        let _taken = self.lock();
        self.freed.notify_all();
    }
}

/// Gives the permit back when dropped, also during a panic.
struct PermitHeld<'a>(&'a Permit);

impl Drop for PermitHeld<'_> {
    fn drop(&mut self) {
        *self.0.lock() = false;
        self.0.freed.notify_all();
    }
}

#[derive(Clone, Default)]
pub(super) struct Ports {
    pub(super) decoder: Option<Arc<dyn ImageDecoder>>,
    pub(super) assets: Option<Arc<dyn AssetReader>>,
    pub(super) files: Option<Arc<dyn FileReader>>,
}

impl Ports {
    /// Whether everything that a job for `source` needs is installed.
    pub(super) fn serve(&self, source: &Source) -> bool {
        match source {
            Source::Rgba { .. } => true,
            Source::Asset(_) => self.assets.is_some() && self.decoder.is_some(),
            Source::File(_) => self.files.is_some() && self.decoder.is_some(),
            _ => self.decoder.is_some(),
        }
    }
}

pub(super) struct Job {
    pub(super) source: Arc<Source>,
    /// Encoded bytes from an earlier read.
    pub(super) kept: Option<Arc<Zeroizing<Vec<u8>>>>,
    pub(super) ports: Ports,
    pub(super) ask: DecodeAsk,
    /// Decode a picture that covers the ask's box (see [`covering`]).
    pub(super) cover: bool,
    pub(super) cancel: CancelToken,
    /// Hand the encoded bytes back with the picture.
    pub(super) keep: bool,
    pub(super) permit: Arc<Permit>,
    pub(super) clock: fn() -> Instant,
}

impl Job {
    /// Runs the job on a pool thread and sends its result. A panic becomes
    /// [`ImageError::Platform`].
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
        // Wipes the job's buffers here on the pool thread.
        drop(self);
        place.send(outcome, decode_us);
    }

    /// `spent` collects the time of the decoder's calls or of the copy.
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
        // For a port or a loader that ignores the limit.
        if read.len() > cap {
            return Err(ImageError::TooLarge);
        }
        Ok(Encoded::Read(read))
    }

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
        // A decoder that ignores the ask must not decide how much memory is used.
        if image.width_px() > ask.max_width_px() || image.height_px() > ask.max_height_px() {
            return Err(ImageError::TooManyPixels);
        }
        check(&self.cancel)?;
        Ok(image)
    }

    /// Adds the time `step` takes to `spent`.
    fn timed<T>(&self, spent: &Cell<Duration>, step: impl FnOnce() -> T) -> T {
        let started = (self.clock)();
        let out = step();
        spent.set(spent.get() + ((self.clock)() - started));
        out
    }
}

/// Encoded bytes that the job read itself, or that someone else holds.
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

/// The size at which a picture with `header`'s sides covers the box of `ask`, within
/// [`MAX_IMAGE_SIDE_PX`] and [`MAX_DECODED_IMAGE_BYTES`], and never larger than the source.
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
    DecodeAsk::new(w as u32, h as u32)
}

/// Copies the pixels of a `from_rgba` source on the pool thread.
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

/// In whole µs, saturating.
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
    /// Copies made on this thread.
    pub(super) static RGBA_COPIES_HERE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
