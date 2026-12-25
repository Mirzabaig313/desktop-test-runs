//! The image cache: every decoded picture of an `App`, from its first draw to its texture's
//! release. UI thread only, except its jobs (`jobs.rs`), which run on the cache's own pool,
//! `framebind-image`.
//!
//! An entry is made the first time a handle is drawn, keyed by its source, and is in one
//! [`State`]. A job decodes it on the pool; its result comes back on the cache's result queue
//! and wakes the host; the next frame gives the decoded pixels a renderer slot, moving them into
//! a [`PictureUpload::Create`] with no copy, within [`MAX_IMAGE_UPLOAD_BYTES`] a frame. An
//! entry drops, its key and kept bytes wiped, the frame after its last handle drops, when it is
//! evicted at a bound, and on a lock ([`ImageCache::release`]).
//!
//! The bytes the cache counts against [`MAX_IMAGE_CACHE_BYTES`] are every entry's decoded
//! pixels, whether they wait here, in a create the host has not taken, in the renderer's queue
//! or on the GPU: each picture once. A create whose entry goes before the host takes it is
//! taken back out of the queue (wiped), with no release, so what the cache queues and the host
//! has not taken stays within that bound too.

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

/// The warning counted when a picture finds the cache full of pictures on screen: an entry,
/// a slot or the byte bound.
pub(crate) const WARN_IMAGES_OVER_BUDGET: &str = "ImagesOverBudget";

/// The name of the cache's pool threads.
pub(crate) const IMAGE_THREAD: &str = "framebind-image";

/// Names each cache, so a handle's binding is never read against another app's cache.
static LAST_CACHE: AtomicU64 = AtomicU64::new(0);

/// What a draw finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Drawn {
    /// Not on the GPU yet: waiting, decoding, decoded or lost.
    Loading,
    /// On the GPU.
    Shown(OnGpu),
    /// It cannot be shown.
    Failed(ImageError),
}

/// A picture on the GPU: its slot, the slot's generation for it, its sides and whether the
/// decoder found no alpha.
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

/// Where an entry stands.
enum State {
    /// No job: it gets one when it is drawn (or, drawn lately, when a job ends).
    Waiting,
    /// In the cache's queue of entries waiting for a job.
    Queued,
    /// Its job `job` runs, with `cancel`.
    Decoding {
        job: u64,
        cancel: CancelToken,
    },
    /// Its pixels wait for a slot.
    Decoded(DecodedImage),
    OnGpu(OnGpu),
    /// Its texture went with a surface, or its upload failed once: it decodes again when
    /// drawn.
    Lost,
    Failed(ImageError),
    /// It found the cache full of shown pictures, with `bytes` of pixels: it fails
    /// [`ImageError::CacheFull`] until room was freed since (the cache's count of frees has
    /// moved from `frees`) or the pictures not shown hold enough to make room, and then waits
    /// for its next draw to decode again.
    Full {
        frees: u64,
        bytes: usize,
    },
}

/// One picture of the cache.
struct Entry {
    /// From 1, never reused within the cache.
    id: u64,
    source: Arc<Source>,
    /// Every handle that drew it; it drops the frame after none is left.
    holders: Vec<std::rc::Weak<source::HandleShared>>,
    /// The largest size it was drawn at, asked of its next decode.
    ask: DecodeAsk,
    /// An element draws it with `Cover`: its next decode covers `ask`'s box, which serves a
    /// `Contain` or `Fill` draw of it too.
    cover: bool,
    /// The frame it was last drawn in.
    last_drawn: u64,
    state: State,
    /// Encoded bytes kept by the keep switch.
    kept: Option<Arc<Zeroizing<Vec<u8>>>>,
    /// Its upload failed once, and it has not left the GPU since by any other way.
    retried: bool,
    /// It was drawn while the queue of jobs was full of entries drawn in that frame: it is
    /// queued when a job ends, with no frame.
    overflowed: bool,
}

impl Entry {
    /// The decoded bytes it counts against the cache's bound.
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

    /// Whether it failed or lost its texture: evicted first at the entry bound.
    fn is_spent(&self) -> bool {
        matches!(
            self.state,
            State::Failed(_) | State::Full { .. } | State::Lost
        )
    }
}

/// The image cache of one app.
pub(crate) struct ImageCache {
    id: u64,
    ports: Ports,
    /// Indexed by entry index; `None` is free.
    entries: Vec<Option<Entry>>,
    live: usize,
    last_entry: u64,
    last_job: u64,
    /// The frames painted so far.
    frame: u64,
    /// The release note last read ([`source::handles_dropped`]).
    handles_seen: u64,
    /// The slots that hold a picture, once every step queued applies.
    used: SlotSet,
    generations: [u32; MAX_PICTURE_TEXTURES as usize],
    /// Where the search for a free slot starts: slots go round, so a freed slot is not
    /// reused at once.
    next_slot: u32,
    bytes: usize,
    /// How many times pixel bytes left the cache's count (each picture on the GPU among them
    /// freeing its slot too): what a picture that found the cache full waits to see move.
    frees: u64,
    kept_bytes: usize,
    /// Entries waiting for a place, newest last.
    pending: VecDeque<u32>,
    /// Decoded entries waiting for a slot, in arrival order.
    uploads_due: VecDeque<u32>,
    /// Upload steps for the host to take.
    uploads: Vec<TextureUpload>,
    results: Arc<Results>,
    /// The deliveries being handled, swapped with the result queue's.
    spare: VecDeque<Delivery>,
    pool: OnceCell<SpawnPool>,
    permit: Arc<Permit>,
    keep_encoded: bool,
    stats: Stats,
    /// The frame the over-budget warning last counted in.
    warned_at: Option<u64>,
    /// A delivery left an entry failed, or the renderer refused a picture's upload, since the
    /// last frame: a frame is wanted, so the elements that draw it show its state.
    failed_since_frame: bool,
    /// The clock jobs read their decode time from: `Instant::now`, or a test's.
    pub(crate) clock: fn() -> Instant,
    /// The draws each test frame makes, as the element will.
    #[cfg(test)]
    pub(crate) scripted: Vec<(ImageHandle, DecodeAsk)>,
    /// What those draws found, in order.
    #[cfg(test)]
    pub(crate) seen: Vec<Drawn>,
}

impl ImageCache {
    /// An empty cache whose results wake the host through the app's `inbox`.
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

/// The ask for a picture drawn `width_px` by `height_px`: each side rounded up to
/// [`IMAGE_SIZE_STEP_PX`], within 1 to [`MAX_IMAGE_SIDE_PX`]; a side that is not finite or not
/// positive asks for 1.
pub(crate) fn ask_for(width_px: f32, height_px: f32) -> DecodeAsk {
    let side = |px: f32| -> u32 {
        if !(px.is_finite() && px > 0.0) {
            return 1;
        }
        let max = MAX_IMAGE_SIDE_PX as f32;
        // Within 1..=4,096, so the cast is exact.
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

    /// Whether jobs keep the encoded bytes they read (the keep switch).
    pub(crate) fn set_keep_encoded(&mut self, keep: bool) {
        self.keep_encoded = keep;
    }

    /// The host set its wake hook: results that wait wake it now.
    pub(crate) fn wake_if_ready(&self) {
        self.results.wake_if_ready();
    }

    /// Whether a job's result waits for [`ImageCache::deliver`].
    pub(crate) fn has_deliveries(&self) -> bool {
        self.results.has_ready()
    }

    /// Whether a frame is wanted: decoded pixels wait for a slot, or a delivery or the
    /// renderer's refusal left an entry failed or lost, whose elements show it at their next
    /// paint.
    pub(crate) fn wants_frame(&self) -> bool {
        !self.uploads_due.is_empty() || self.failed_since_frame
    }

    /// The upload steps queued since the last call, in order.
    pub(crate) fn take_uploads(&mut self) -> Vec<TextureUpload> {
        std::mem::take(&mut self.uploads)
    }

    pub(crate) fn stats(&self) -> ImageStats {
        self.stats.read(self.bytes)
    }

    /// The frame's step before its paint: drops the entries whose handles are gone, then gives
    /// decoded pixels their slots within the frame's upload budget.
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

    /// The element's draw of `handle` at `ask`, with `cover` when it fits the picture with
    /// `Cover`: finds or makes its entry, marks it drawn in this frame, and asks for a job when
    /// it has no picture.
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

    /// Puts entry `index` back to waiting, to decode at this draw, when it found the cache full
    /// and room was freed since or the pictures not shown hold enough to make room. While
    /// neither holds it decodes nothing, so a full cache costs no decode a frame.
    fn retry_if_room(&mut self, index: u32) {
        let State::Full { frees, bytes } = self.entry_mut(index).state else {
            return;
        };
        if frees != self.frees || self.room_after_eviction(bytes, index) {
            self.entry_mut(index).state = State::Waiting;
        }
    }

    /// Whether evicting every picture not shown, never `except`, would leave room for `bytes`
    /// more within [`MAX_IMAGE_CACHE_BYTES`] and a slot.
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

    /// Takes `bytes` of pixels off the cache's count, counting the free a picture that found
    /// the cache full waits for.
    fn free_bytes(&mut self, bytes: usize) {
        if bytes > 0 {
            self.bytes -= bytes;
            self.frees = self.frees.wrapping_add(1);
        }
    }

    /// Takes the jobs' results: each picture waits for a slot, each failure is kept, a
    /// cancelled or unrun job's entry waits again. Then it starts the jobs that waited for a
    /// place. True when an entry changed.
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

    /// Applies one result, if its entry still waits for that job; a late one drops, wiped.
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

    /// Holds `image` for `index` within the byte bound, evicting pictures not shown to make
    /// room; with none to evict it fails `CacheFull`, its pixels wiped, until room is freed.
    fn take_decoded(&mut self, index: u32, image: DecodedImage, warnings: &Warnings) {
        let len = image.pixels().len();
        if !self.make_room(len, index) {
            // Counted after the evictions `make_room` made: only a later free retries it.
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

    /// Keeps `kept` for `index`, dropping the least recently drawn kept bytes past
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

    /// Frees `len` bytes under the bound by evicting pictures not drawn in the last two frames,
    /// least recently drawn first, never `except`. False when the shown ones leave no room.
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

    /// Gives the decoded entries their slots, oldest first, within [`MAX_IMAGE_UPLOAD_BYTES`];
    /// the first create of a frame may pass it alone.
    fn upload(&mut self, warnings: &Warnings) {
        let mut sent = 0;
        while let Some(&index) = self.uploads_due.front() {
            let len = self.entry_mut(index).bytes();
            if sent > 0 && sent + len > MAX_IMAGE_UPLOAD_BYTES {
                return;
            }
            self.uploads_due.pop_front();
            let Some(slot) = self.free_slot(index) else {
                // Its own bytes are no free for another: two full pictures would wake each
                // other, frame after frame.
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

    /// Moves `index`'s pixels into a create of `slot`, with the slot's next generation.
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
        // Moved, not copied: the create's drop wipes them from here on.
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

    /// A free slot, going round from the last one given; with none free, the slot of the least
    /// recently drawn picture not shown, which is evicted. `None` when every slot is shown.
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

    /// The entry of `handle`: its binding, else an entry of the same key, else a new one.
    /// `None` when the entry bound leaves no room.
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
        // A handle drawn by two caches of one thread loses its binding to the other cache at
        // each draw and is found by its key again: it is held once.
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

    /// A new entry for `source`, evicting one not shown at the entry bound (failed and lost
    /// ones first).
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

    /// Starts a job for `index`, or queues it for a place. A source whose port is missing
    /// fails `Unavailable` with no job.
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
        // It has its job: a job that ends unrun or cancelled leaves it waiting for its next
        // draw, not for the next delivery's refill.
        entry.overflowed = false;
        let pool = self.pool.get_or_init(|| {
            SpawnPool::named(IMAGE_THREAD, MAX_IMAGE_DECODE_THREADS, SPAWN_KEEP_ALIVE)
        });
        // A refused job drops here with its place, which delivers it unrun: its entry waits
        // again at the next delivery.
        drop(pool.push(Box::new(move || work.run(place))));
    }

    /// Queues `index` for a place: at the bound it replaces the oldest queued entry not drawn
    /// in this frame, which waits with no job; with none, `index` waits with no job.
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

    /// Starts queued jobs into the free places, newest first, then queues the entries drawn in
    /// the last two frames that found the queue full. An entry whose job never ran or was
    /// cancelled is not among them, since a job's start clears its mark: it asks again when
    /// next drawn, so a pool that cannot start a thread is not asked again at rest.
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

    /// The least recently drawn entry that `pick` takes.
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

    /// The pool, for tests that park its threads.
    #[cfg(test)]
    pub(crate) fn pool(&self) -> &SpawnPool {
        self.pool.get_or_init(|| {
            SpawnPool::named(IMAGE_THREAD, MAX_IMAGE_DECODE_THREADS, SPAWN_KEEP_ALIVE)
        })
    }

    /// The large-decode permit's wait reports, for tests.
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

    /// The kept encoded bytes, for tests.
    #[cfg(test)]
    pub(crate) fn kept_bytes(&self) -> usize {
        self.kept_bytes
    }

    /// The live entries, for tests.
    #[cfg(test)]
    pub(crate) fn live(&self) -> usize {
        self.live
    }

    /// The state of `handle`'s entry by name, `None` with no entry, for tests.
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

    /// How many handles `handle`'s entry holds, `None` with no entry, for tests.
    #[cfg(test)]
    pub(crate) fn holders_of(&self, handle: &ImageHandle) -> Option<usize> {
        let entry = self
            .entries
            .iter()
            .flatten()
            .find(|entry| entry.source.same_key(handle.source()))?;
        Some(entry.holders.len())
    }

    /// The decoded entries waiting for a slot, for tests.
    #[cfg(test)]
    pub(crate) fn decoded_waiting(&self) -> usize {
        self.uploads_due.len()
    }

    /// The entries waiting for a place, for tests.
    #[cfg(test)]
    pub(crate) fn queued(&self) -> usize {
        self.pending.len()
    }

    /// The room the cache's lists keep, for tests that pin a steady frame.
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

/// The larger of two asks, side by side.
fn wider(a: DecodeAsk, b: DecodeAsk) -> DecodeAsk {
    DecodeAsk::new(
        a.max_width_px().max(b.max_width_px()),
        a.max_height_px().max(b.max_height_px()),
    )
}
