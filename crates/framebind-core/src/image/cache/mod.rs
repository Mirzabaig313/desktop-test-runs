//! The image cache holds every decoded picture of an `App`, from its first draw until its texture
//! is released. It lives on the UI thread, except for its jobs (`jobs.rs`).
//!
//! The first draw of a handle makes an entry, keyed by the picture's source. A job decodes the
//! picture and wakes the host. The next frame moves the pixels, without a copy, into a
//! [`PictureUpload::Create`]. An entry is dropped in the frame after its last handle, when it is
//! evicted, and on a lock ([`ImageCache::release`]).
//!
//! Pixels count against [`MAX_IMAGE_CACHE_BYTES`] from the decode until they leave the GPU. When an
//! entry goes before the host takes its create, the create is removed from the queue.

mod jobs;
mod release;
mod source;
mod stats;
#[cfg(test)]
pub(crate) mod tests;

use std::cell::OnceCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Instant;

use framebind_render::backend::{
    MAX_PICTURE_TEXTURES, PictureUpload, SlotSet, TextureSlot, TextureUpload,
};
use zeroize::Zeroizing;

use super::{
    AssetReader, DecodeAsk, DecodedImage, FileReader, IMAGE_SIZE_STEP_PX, ImageDecoder, ImageError,
    MAX_IMAGE_CACHE_BYTES, MAX_IMAGE_DECODE_THREADS, MAX_IMAGE_ENTRIES, MAX_IMAGE_SIDE_PX,
    MAX_IMAGE_UPLOAD_BYTES, MAX_KEPT_ENCODED_BYTES, MAX_PENDING_IMAGES,
};
use crate::plugin::CancelToken;
use crate::ui_channel::{InboxShared, SPAWN_KEEP_ALIVE, SpawnPool};
use crate::warnings::Warnings;
use jobs::{Delivery, Job, Outcome, Permit, Ports, Results};
pub(crate) use source::{ImageHandle, Loader, Source};
pub use stats::ImageStats;
use stats::Stats;

/// Counted when a new picture finds the cache full of pictures on the screen.
pub(crate) const WARN_IMAGES_OVER_BUDGET: &str = "ImagesOverBudget";

pub(crate) const IMAGE_THREAD: &str = "framebind-image";

/// The number of the last cache. A handle remembers its cache by it.
static LAST_CACHE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Drawn {
    /// Waiting, decoding, decoded or lost.
    Loading,
    Shown(OnGpu),
    Failed(ImageError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OnGpu {
    pub(crate) slot: TextureSlot,
    pub(crate) generation: u32,
    pub(crate) width_px: u32,
    pub(crate) height_px: u32,
    pub(crate) opaque: bool,
}

impl OnGpu {
    fn bytes(&self) -> usize {
        self.width_px as usize * self.height_px as usize * 4
    }
}

enum State {
    /// Gets a job when it is drawn.
    Waiting,
    /// In the queue of entries that wait for a job.
    Queued,
    Decoding {
        job: u64,
        cancel: CancelToken,
    },
    /// The pixels wait for a slot.
    Decoded(DecodedImage),
    OnGpu(OnGpu),
    /// The texture went with its surface, or its first upload failed. Decodes again when drawn.
    Lost,
    Failed(ImageError),
    /// The cache was full of shown pictures when `bytes` of pixels arrived. Draws fail with
    /// [`ImageError::CacheFull`] until the cache's `frees` has moved on or enough pictures are no
    /// longer shown.
    Full {
        frees: u64,
        bytes: usize,
    },
}

struct Entry {
    /// From 1, never reused within the cache.
    id: u64,
    source: Arc<Source>,
    /// The handles that drew it.
    holders: Vec<std::rc::Weak<source::HandleShared>>,
    /// The largest size it was drawn at, for its next decode.
    ask: DecodeAsk,
    /// An element draws it with `Cover`, so its next decode covers the box of `ask`.
    cover: bool,
    /// The frame of the last draw.
    last_drawn: u64,
    state: State,
    /// Encoded bytes for the next decode ([`ImageCache::set_keep_encoded`]).
    kept: Option<Arc<Zeroizing<Vec<u8>>>>,
    /// Its upload failed once and is tried a second time.
    retried: bool,
    /// It found the queue of jobs full, and is queued when a job ends.
    overflowed: bool,
}

impl Entry {
    /// The bytes that count against [`MAX_IMAGE_CACHE_BYTES`].
    fn bytes(&self) -> usize {
        match &self.state {
            State::Decoded(image) => image.pixels().len(),
            State::OnGpu(picture) => picture.bytes(),
            _ => 0,
        }
    }

    fn kept_bytes(&self) -> usize {
        self.kept.as_ref().map_or(0, |kept| kept.len())
    }

    /// Failed or lost, and so evicted first.
    fn is_spent(&self) -> bool {
        matches!(
            self.state,
            State::Failed(_) | State::Full { .. } | State::Lost
        )
    }
}

pub(crate) struct ImageCache {
    id: u64,
    ports: Ports,
    /// `None` is a free index.
    entries: Vec<Option<Entry>>,
    live: usize,
    last_entry: u64,
    last_job: u64,
    /// The frames painted so far.
    frame: u64,
    /// [`source::handles_dropped`] at the last look for entries without a handle.
    handles_seen: u64,
    /// The slots in use once every queued upload is applied.
    used: SlotSet,
    generations: [u32; MAX_PICTURE_TEXTURES as usize],
    /// Where the search for a free slot starts, so that a freed slot is not reused at once.
    next_slot: u32,
    bytes: usize,
    /// How often pixel bytes were freed. [`State::Full`] waits for a change.
    frees: u64,
    kept_bytes: usize,
    /// Entries that wait for a job, newest last.
    pending: VecDeque<u32>,
    /// Decoded entries that wait for a slot, in arrival order.
    uploads_due: VecDeque<u32>,
    /// Uploads for the host to take.
    uploads: Vec<TextureUpload>,
    results: Arc<Results>,
    /// Kept for its capacity, swapped with the result queue's list.
    spare: VecDeque<Delivery>,
    pool: OnceCell<SpawnPool>,
    permit: Arc<Permit>,
    keep_encoded: bool,
    stats: Stats,
    /// The frame of the last over-budget warning.
    warned_at: Option<u64>,
    /// A picture failed since the last frame, and its elements have to show it.
    failed_since_frame: bool,
    /// Measures decode times. Tests replace it.
    pub(crate) clock: fn() -> Instant,
    /// What each test frame draws.
    #[cfg(test)]
    pub(crate) scripted: Vec<(ImageHandle, DecodeAsk)>,
    /// What those draws found.
    #[cfg(test)]
    pub(crate) seen: Vec<Drawn>,
}

impl ImageCache {
    /// A result wakes the host through the app's `inbox`.
    pub(crate) fn new(inbox: Weak<InboxShared>) -> ImageCache {
        ImageCache {
            id: LAST_CACHE.fetch_add(1, Ordering::Relaxed) + 1,
            ports: Ports::default(),
            entries: Vec::new(),
            live: 0,
            last_entry: 0,
            last_job: 0,
            frame: 0,
            handles_seen: source::handles_dropped(),
            used: SlotSet::new(),
            generations: [0; MAX_PICTURE_TEXTURES as usize],
            next_slot: 0,
            bytes: 0,
            frees: 0,
            kept_bytes: 0,
            pending: VecDeque::new(),
            uploads_due: VecDeque::new(),
            uploads: Vec::new(),
            results: Arc::new(Results::new(inbox)),
            spare: VecDeque::new(),
            pool: OnceCell::new(),
            permit: Arc::default(),
            keep_encoded: false,
            stats: Stats::default(),
            warned_at: None,
            failed_since_frame: false,
            clock: Instant::now,
            #[cfg(test)]
            scripted: Vec::new(),
            #[cfg(test)]
            seen: Vec::new(),
        }
    }
}

/// The size to decode for a picture drawn at `width_px` by `height_px`, rounded up to
/// [`IMAGE_SIZE_STEP_PX`]. A side that is not finite and positive counts as 1.
pub(crate) fn ask_for(width_px: f32, height_px: f32) -> DecodeAsk {
    let side = |px: f32| -> u32 {
        if !(px.is_finite() && px > 0.0) {
            return 1;
        }
        let max = MAX_IMAGE_SIDE_PX as f32;
        let px = px.ceil().min(max) as u32;
        px.div_ceil(IMAGE_SIZE_STEP_PX) * IMAGE_SIZE_STEP_PX
    };
    DecodeAsk::new(side(width_px), side(height_px))
}

impl ImageCache {
    pub(crate) fn set_decoder(&mut self, decoder: Option<Arc<dyn ImageDecoder>>) {
        self.ports.decoder = decoder;
    }

    pub(crate) fn set_asset_reader(&mut self, reader: Option<Arc<dyn AssetReader>>) {
        self.ports.assets = reader;
    }

    pub(crate) fn set_file_reader(&mut self, reader: Option<Arc<dyn FileReader>>) {
        self.ports.files = reader;
    }

    /// Whether jobs keep the encoded bytes they read.
    pub(crate) fn set_keep_encoded(&mut self, keep: bool) {
        self.keep_encoded = keep;
    }

    /// For a wake hook that was set after a result arrived.
    pub(crate) fn wake_if_ready(&self) {
        self.results.wake_if_ready();
    }

    pub(crate) fn has_deliveries(&self) -> bool {
        self.results.has_ready()
    }

    /// Whether pixels wait for a slot or elements have to show a failure.
    pub(crate) fn wants_frame(&self) -> bool {
        !self.uploads_due.is_empty() || self.failed_since_frame
    }

    pub(crate) fn take_uploads(&mut self) -> Vec<TextureUpload> {
        std::mem::take(&mut self.uploads)
    }

    pub(crate) fn stats(&self) -> ImageStats {
        self.stats.read(self.bytes)
    }

    /// Runs before the paint: drops entries without a handle, then uploads.
    pub(crate) fn begin_frame(&mut self, warnings: &Warnings) {
        self.frame += 1;
        self.failed_since_frame = false;
        let dropped = source::handles_dropped();
        if dropped != self.handles_seen {
            self.handles_seen = dropped;
            self.drop_unheld();
        }
        self.upload(warnings);
        #[cfg(test)]
        self.draw_scripted(warnings);
    }

    /// Draws `handle` at the size `ask`. Finds or makes its entry and starts its decode. `cover` is
    /// true for a picture fitted with `Cover`.
    pub(crate) fn draw(
        &mut self,
        handle: &ImageHandle,
        ask: DecodeAsk,
        cover: bool,
        warnings: &Warnings,
    ) -> Drawn {
        let Some(index) = self.entry_of(handle, ask, warnings) else {
            self.warn_over_budget(warnings);
            return Drawn::Failed(ImageError::CacheFull);
        };
        let frame = self.frame;
        self.entry_mut(index).last_drawn = frame;
        self.retry_if_room(index);
        let entry = self.entry_mut(index);
        match &entry.state {
            State::OnGpu(picture) => return Drawn::Shown(*picture),
            State::Failed(error) => return Drawn::Failed(*error),
            State::Full { .. } => return Drawn::Failed(ImageError::CacheFull),
            State::Waiting | State::Lost | State::Queued => {
                entry.ask = wider(entry.ask, ask);
                entry.cover |= cover;
            }
            State::Decoding { .. } | State::Decoded(_) => return Drawn::Loading,
        }
        if matches!(entry.state, State::Waiting | State::Lost) {
            self.request_job(index);
        }
        match &self.entry_mut(index).state {
            State::Failed(error) => Drawn::Failed(*error),
            _ => Drawn::Loading,
        }
    }

    /// Lets a picture that found the cache full decode again if there may be room now. Without this
    /// check a full cache would decode in every frame.
    fn retry_if_room(&mut self, index: u32) {
        let State::Full { frees, bytes } = self.entry_mut(index).state else {
            return;
        };
        if frees != self.frees || self.room_after_eviction(bytes, index) {
            self.entry_mut(index).state = State::Waiting;
        }
    }

    /// Whether `bytes` more and a slot would be free after evicting everything not shown, except
    /// entry `except`.
    fn room_after_eviction(&self, bytes: usize, except: u32) -> bool {
        let frame = self.frame;
        let mut evictable = 0;
        let mut slot = false;
        for (i, entry) in self.entries.iter().enumerate() {
            let Some(entry) = entry else {
                continue;
            };
            if i as u32 == except || shown(entry, frame) {
                continue;
            }
            evictable += entry.bytes();
            slot |= matches!(entry.state, State::OnGpu(_));
        }
        let slot =
            slot || (0..MAX_PICTURE_TEXTURES).any(|i| !self.used.contains(TextureSlot::new(i)));
        slot && self.bytes.saturating_sub(evictable) + bytes <= MAX_IMAGE_CACHE_BYTES
    }

    fn free_bytes(&mut self, bytes: usize) {
        if bytes > 0 {
            self.bytes -= bytes;
            self.frees = self.frees.wrapping_add(1);
        }
    }

    /// Takes the results of finished jobs and starts the waiting ones. True when an entry changed.
    pub(crate) fn deliver(&mut self, warnings: &Warnings) -> bool {
        let mut deliveries = std::mem::take(&mut self.spare);
        self.results.take(&mut deliveries);
        let mut changed = false;
        for delivery in deliveries.drain(..) {
            changed |= self.apply(delivery, warnings);
        }
        self.spare = deliveries;
        self.fill_places();
        changed
    }

    /// Ignores the result of a job that the entry no longer waits for.
    fn apply(&mut self, delivery: Delivery, warnings: &Warnings) -> bool {
        let Delivery {
            index,
            job,
            outcome,
            decode_us,
        } = delivery;
        let current = self.entries.get(index as usize).and_then(Option::as_ref);
        let expected = current
            .is_some_and(|entry| matches!(entry.state, State::Decoding { job: j, .. } if j == job));
        if !expected {
            return false;
        }
        match outcome {
            Outcome::Unrun | Outcome::Failed(ImageError::Cancelled) => {
                self.entry_mut(index).state = State::Waiting;
            }
            Outcome::Failed(error) => {
                self.entry_mut(index).state = State::Failed(error);
                self.failed_since_frame = true;
            }
            Outcome::Decoded { image, kept } => {
                self.stats.decoded(decode_us);
                if let Some(kept) = kept {
                    self.keep_bytes(index, kept);
                }
                self.take_decoded(index, image, warnings);
            }
        }
        true
    }

    /// Keeps `image` until its upload. Without room for it the entry becomes [`State::Full`].
    fn take_decoded(&mut self, index: u32, image: DecodedImage, warnings: &Warnings) {
        let len = image.pixels().len();
        if !self.make_room(len, index) {
            // Read after the evictions of `make_room`, so that only a later one counts.
            let frees = self.frees;
            self.entry_mut(index).state = State::Full { frees, bytes: len };
            self.failed_since_frame = true;
            self.warn_over_budget(warnings);
            return;
        }
        self.bytes += len;
        self.entry_mut(index).state = State::Decoded(image);
        self.uploads_due.push_back(index);
    }

    /// Keeps `kept` for `index` and drops the least recently drawn bytes past
    /// [`MAX_KEPT_ENCODED_BYTES`].
    fn keep_bytes(&mut self, index: u32, kept: Arc<Zeroizing<Vec<u8>>>) {
        let len = kept.len();
        while self.kept_bytes + len > MAX_KEPT_ENCODED_BYTES {
            let oldest = self.least_recent(|i, entry| i != index && entry.kept.is_some());
            let Some(oldest) = oldest else {
                return;
            };
            let entry = self.entry_mut(oldest);
            let freed = entry.kept_bytes();
            entry.kept = None;
            self.kept_bytes -= freed;
        }
        let entry = self.entry_mut(index);
        let before = entry.kept_bytes();
        entry.kept = Some(kept);
        self.kept_bytes = self.kept_bytes - before + len;
    }

    /// Evicts pictures that are not shown until `len` bytes fit, but never `except`. False when the
    /// shown ones leave no room.
    fn make_room(&mut self, len: usize, except: u32) -> bool {
        while self.bytes + len > MAX_IMAGE_CACHE_BYTES {
            let frame = self.frame;
            let victim = self
                .least_recent(|i, entry| i != except && entry.bytes() > 0 && !shown(entry, frame));
            let Some(victim) = victim else {
                return false;
            };
            self.evict(victim);
        }
        true
    }

    /// Uploads decoded entries, oldest first, up to [`MAX_IMAGE_UPLOAD_BYTES`]. The first may be
    /// larger.
    fn upload(&mut self, warnings: &Warnings) {
        let mut sent = 0;
        while let Some(&index) = self.uploads_due.front() {
            let len = self.entry_mut(index).bytes();
            if sent > 0 && sent + len > MAX_IMAGE_UPLOAD_BYTES {
                return;
            }
            self.uploads_due.pop_front();
            let Some(slot) = self.free_slot(index) else {
                // `frees` does not move here. Otherwise two pictures without a slot would wake each
                // other in every frame.
                self.bytes -= len;
                let frees = self.frees;
                self.entry_mut(index).state = State::Full { frees, bytes: len };
                self.warn_over_budget(warnings);
                continue;
            };
            self.create(index, slot);
            sent += len;
        }
    }

    /// Moves the pixels of `index` into a create of `slot`.
    fn create(&mut self, index: u32, slot: TextureSlot) {
        let generation = self.generations[slot.index() as usize].wrapping_add(1);
        self.generations[slot.index() as usize] = generation;
        self.used.insert(slot);
        let entry = self.entry_mut(index);
        let State::Decoded(image) = std::mem::replace(&mut entry.state, State::Lost) else {
            unreachable!("only decoded entries wait for a slot");
        };
        let picture = OnGpu {
            slot,
            generation,
            width_px: image.width_px(),
            height_px: image.height_px(),
            opaque: image.is_opaque(),
        };
        // The create wipes them from here on.
        let pixels = std::mem::take(&mut *image.into_pixels());
        entry.state = State::OnGpu(picture);
        self.uploads
            .push(TextureUpload::Picture(PictureUpload::Create {
                slot,
                width: picture.width_px,
                height: picture.height_px,
                opaque: picture.opaque,
                pixels,
            }));
    }

    /// A free slot, or that of the least recently drawn picture that is not shown, which is
    /// evicted. `None` when every slot is shown.
    fn free_slot(&mut self, except: u32) -> Option<TextureSlot> {
        let slots = MAX_PICTURE_TEXTURES;
        for step in 0..slots {
            let slot = TextureSlot::new((self.next_slot + step) % slots);
            if !self.used.contains(slot) {
                self.next_slot = (slot.index() + 1) % slots;
                return Some(slot);
            }
        }
        let frame = self.frame;
        let victim = self.least_recent(|i, entry| {
            i != except && matches!(entry.state, State::OnGpu(_)) && !shown(entry, frame)
        })?;
        let State::OnGpu(picture) = &self.entry_mut(victim).state else {
            unreachable!("picked for its slot");
        };
        let slot = picture.slot;
        self.evict(victim);
        Some(slot)
    }

    /// Finds or makes the entry of `handle`. `None` when there is no room for one.
    fn entry_of(
        &mut self,
        handle: &ImageHandle,
        ask: DecodeAsk,
        warnings: &Warnings,
    ) -> Option<u32> {
        let shared = &handle.0;
        if let Some(binding) = shared.binding.get()
            && binding.cache == self.id
            && self
                .entries
                .get(binding.index as usize)
                .and_then(Option::as_ref)
                .is_some_and(|entry| entry.id == binding.entry)
        {
            return Some(binding.index);
        }
        let found = self.entries.iter().position(|slot| {
            slot.as_ref()
                .is_some_and(|entry| entry.source.same_key(&shared.source))
        });
        let index = match found {
            Some(index) => index as u32,
            None => self.make_entry(Arc::clone(&shared.source), ask, warnings)?,
        };
        let cache = self.id;
        let entry = self.entry_mut(index);
        // A handle drawn by two caches is bound to the last one, and gets here at each draw.
        let held = entry
            .holders
            .iter()
            .any(|holder| std::ptr::eq(holder.as_ptr(), Rc::as_ptr(shared)));
        if !held {
            entry.holders.push(Rc::downgrade(shared));
        }
        shared.binding.set(Some(source::Binding {
            cache,
            index,
            entry: entry.id,
        }));
        Some(index)
    }

    /// Evicts an entry that is not shown when there are too many, failed and lost ones first.
    fn make_entry(
        &mut self,
        source: Arc<Source>,
        ask: DecodeAsk,
        warnings: &Warnings,
    ) -> Option<u32> {
        if self.live >= MAX_IMAGE_ENTRIES {
            let frame = self.frame;
            let spent = self.least_recent(|_, entry| entry.is_spent() && !shown(entry, frame));
            let victim = spent.or_else(|| self.least_recent(|_, entry| !shown(entry, frame)));
            let Some(victim) = victim else {
                self.warn_over_budget(warnings);
                return None;
            };
            self.evict(victim);
        }
        self.last_entry += 1;
        let entry = Entry {
            id: self.last_entry,
            source,
            holders: Vec::new(),
            ask,
            cover: false,
            last_drawn: self.frame,
            state: State::Waiting,
            kept: None,
            retried: false,
            overflowed: false,
        };
        self.live += 1;
        let free = self.entries.iter().position(Option::is_none);
        Some(match free {
            Some(index) => {
                self.entries[index] = Some(entry);
                index as u32
            }
            None => {
                self.entries.push(Some(entry));
                (self.entries.len() - 1) as u32
            }
        })
    }

    /// Starts or queues a job for `index`. Fails with `Unavailable` when the source's port is
    /// missing.
    fn request_job(&mut self, index: u32) {
        let source = Arc::clone(&self.entry_mut(index).source);
        if !self.ports.serve(&source) {
            self.entry_mut(index).state = State::Failed(ImageError::Unavailable);
            return;
        }
        self.last_job += 1;
        let job = self.last_job;
        match self.results.reserve(index, job) {
            Some(place) => self.start(index, job, place),
            None => self.enqueue(index),
        }
    }

    fn start(&mut self, index: u32, job: u64, place: jobs::Place) {
        let cancel = CancelToken::new();
        let work = Job {
            source: Arc::clone(&self.entry_mut(index).source),
            kept: self.entry_mut(index).kept.clone(),
            ports: self.ports.clone(),
            ask: self.entry_mut(index).ask,
            cover: self.entry_mut(index).cover,
            cancel: cancel.clone(),
            keep: self.keep_encoded,
            permit: Arc::clone(&self.permit),
            clock: self.clock,
        };
        let entry = self.entry_mut(index);
        entry.state = State::Decoding { job, cancel };
        // A job that never runs leaves the entry waiting for its next draw, not for the next
        // delivery.
        entry.overflowed = false;
        let pool = self.pool.get_or_init(|| {
            SpawnPool::named(IMAGE_THREAD, MAX_IMAGE_DECODE_THREADS, SPAWN_KEEP_ALIVE)
        });
        // A refused job drops with its place, which reports it as unrun.
        drop(pool.push(Box::new(move || work.run(place))));
    }

    /// Queues `index` for a job. A full queue gives up its oldest entry that was not drawn in this
    /// frame. If all were, `index` is marked as overflowed.
    fn enqueue(&mut self, index: u32) {
        if self.pending.len() >= MAX_PENDING_IMAGES {
            let frame = self.frame;
            let entries = &self.entries;
            let unshown = self.pending.iter().position(|&queued| {
                entries[queued as usize]
                    .as_ref()
                    .is_some_and(|entry| entry.last_drawn != frame)
            });
            let Some(at) = unshown else {
                let entry = self.entry_mut(index);
                entry.state = State::Waiting;
                entry.overflowed = true;
                return;
            };
            if let Some(out) = self.pending.remove(at) {
                self.entry_mut(out).state = State::Waiting;
            }
        }
        self.pending.push_back(index);
        let entry = self.entry_mut(index);
        entry.state = State::Queued;
        entry.overflowed = false;
    }

    /// Starts queued jobs, newest first, then queues the entries that found the queue full. An
    /// entry whose job never ran is not among them, so a pool that cannot start a thread is not
    /// asked again and again.
    fn fill_places(&mut self) {
        while let Some(index) = self.pending.pop_back() {
            self.last_job += 1;
            let job = self.last_job;
            let Some(place) = self.results.reserve(index, job) else {
                self.pending.push_back(index);
                return;
            };
            self.start(index, job, place);
        }
        let frame = self.frame;
        for index in 0..self.entries.len() {
            if self.pending.len() >= MAX_PENDING_IMAGES {
                return;
            }
            let waits = self.entries[index].as_ref().is_some_and(|entry| {
                entry.overflowed && matches!(entry.state, State::Waiting) && shown(entry, frame)
            });
            if waits {
                self.request_job(index as u32);
            }
        }
    }

    /// The least recently drawn entry that `pick` accepts.
    fn least_recent(&self, pick: impl Fn(u32, &Entry) -> bool) -> Option<u32> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, slot)| slot.as_ref().map(|entry| (i as u32, entry)))
            .filter(|&(i, entry)| pick(i, entry))
            .min_by_key(|&(_, entry)| entry.last_drawn)
            .map(|(i, _)| i)
    }

    fn entry_mut(&mut self, index: u32) -> &mut Entry {
        self.entries[index as usize]
            .as_mut()
            .expect("an index the cache holds names a live entry")
    }

    fn warn_over_budget(&mut self, warnings: &Warnings) {
        if self.warned_at != Some(self.frame) {
            self.warned_at = Some(self.frame);
            warnings.note(WARN_IMAGES_OVER_BUDGET, 1);
        }
    }

    #[cfg(test)]
    fn draw_scripted(&mut self, warnings: &Warnings) {
        let scripted = std::mem::take(&mut self.scripted);
        self.seen.clear();
        for (handle, ask) in &scripted {
            let drawn = self.draw(handle, *ask, false, warnings);
            self.seen.push(drawn);
        }
        self.scripted = scripted;
    }

    #[cfg(test)]
    pub(crate) fn pool(&self) -> &SpawnPool {
        self.pool.get_or_init(|| {
            SpawnPool::named(IMAGE_THREAD, MAX_IMAGE_DECODE_THREADS, SPAWN_KEEP_ALIVE)
        })
    }

    /// Sends a message each time a job waits for the permit.
    #[cfg(test)]
    pub(crate) fn report_permit_waits(&self) -> std::sync::mpsc::Receiver<()> {
        let (tx, rx) = std::sync::mpsc::channel();
        *self
            .permit
            .waiting
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tx);
        rx
    }

    #[cfg(test)]
    pub(crate) fn kept_bytes(&self) -> usize {
        self.kept_bytes
    }

    #[cfg(test)]
    pub(crate) fn live(&self) -> usize {
        self.live
    }

    /// The state's name, or `None` without an entry.
    #[cfg(test)]
    pub(crate) fn state_of(&self, handle: &ImageHandle) -> Option<&'static str> {
        let entry = self
            .entries
            .iter()
            .flatten()
            .find(|entry| entry.source.same_key(handle.source()))?;
        Some(match entry.state {
            State::Waiting => "waiting",
            State::Queued => "queued",
            State::Decoding { .. } => "decoding",
            State::Decoded(_) => "decoded",
            State::OnGpu(_) => "on_gpu",
            State::Lost => "lost",
            State::Failed(_) => "failed",
            State::Full { .. } => "full",
        })
    }

    #[cfg(test)]
    pub(crate) fn holders_of(&self, handle: &ImageHandle) -> Option<usize> {
        let entry = self
            .entries
            .iter()
            .flatten()
            .find(|entry| entry.source.same_key(handle.source()))?;
        Some(entry.holders.len())
    }

    #[cfg(test)]
    pub(crate) fn decoded_waiting(&self) -> usize {
        self.uploads_due.len()
    }

    #[cfg(test)]
    pub(crate) fn queued(&self) -> usize {
        self.pending.len()
    }

    /// The capacity of the cache's lists.
    #[cfg(test)]
    pub(crate) fn room(&self) -> [usize; 5] {
        [
            self.entries.capacity(),
            self.pending.capacity(),
            self.uploads_due.capacity(),
            self.uploads.capacity(),
            self.spare.capacity(),
        ]
    }
}

/// Whether `entry` was drawn in this frame or the one before.
fn shown(entry: &Entry, frame: u64) -> bool {
    frame.saturating_sub(entry.last_drawn) < 2
}

fn wider(a: DecodeAsk, b: DecodeAsk) -> DecodeAsk {
    DecodeAsk::new(
        a.max_width_px().max(b.max_width_px()),
        a.max_height_px().max(b.max_height_px()),
    )
}
