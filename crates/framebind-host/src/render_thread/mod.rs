//! The render thread: owns the backend and draws the newest packet.
//!
//! The UI thread hands over at most one pending packet; a newer packet
//! replaces it (keeping its atlas uploads). It also hands over purges
//! ([`RenderThread::purge`]), at most `MAX_PENDING_PURGES` pending, which run
//! in their place among the packets, and a call that touches the window's surface
//! ([`RenderThread::surface_call`]), at most one pending, which runs after them.
//! Scenes the backend is done with go back to the UI thread, to build the next
//! frame in or to be freed there, so the render thread spends no frame time on
//! them. On a fatal error the thread drops the backend itself and stops
//! drawing; `stop` drops it before returning.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(doc)]
use framebind_core::App;
#[cfg(doc)]
use framebind_render::backend::Backend;
#[cfg(doc)]
use framebind_render::backend::FrameStats;
use framebind_render::backend::{
    BackendDeadline, FramePacket, MAX_PICTURE_TEXTURES, PictureUpload, Purge, RenderBackend,
    RenderError, SlotSet, TextureUpload, Warning,
};
use framebind_render::geometry::Size;
use framebind_render::report::FrameReport;
use framebind_render::scene::Scene;
use framebind_text::unwind::drop_panic_payload;

use crate::thread_name::{KernelName, RENDER_THREAD_NAME, keep_name};
pub use surface_call::SurfaceCall;

mod surface_call;

/// Where the render thread writes error kinds and warning kinds.
pub type LogSink = Box<dyn Fn(&str) + Send>;

/// The host's wake hook, as the render thread calls it (see [`RenderThread::set_wake`]).
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// Redraws of a stale frame before giving up (see [`RenderBackend::stale`]).
pub const MAX_STALE_REDRAWS: u32 = 6;
/// Pause before each redraw: on rotation the surface reports its new size a moment late,
/// so an immediate redraw would often hit the old size again. 6 × 16 ms bounds the wait.
const STALE_RETRY: Duration = Duration::from_millis(16);
/// Purges handed over that have not run: a second one merges into the pending one (see
/// [`RenderThread::purge`]).
pub(crate) const MAX_PENDING_PURGES: usize = 1;
// `Inbox::purge` is one `Option`: this bound and that field change together.
const _: () = assert!(MAX_PENDING_PURGES == 1);
/// Surface calls handed over that have not run: a newer one replaces the pending one (see
/// [`RenderThread::surface_call`]).
pub(crate) const MAX_PENDING_SURFACE_CALLS: usize = 1;
// `Inbox::surface_call` is one `Option`: this bound and that field change together.
const _: () = assert!(MAX_PENDING_SURFACE_CALLS == 1);

#[cfg(test)]
thread_local! {
    /// How often this thread read the published report (`RenderThread::last_frame_report`):
    /// a test seam, so a test can pin how many locks a statistics step takes.
    pub(crate) static REPORT_READS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// How far the frames have come, shared by the UI thread and every render thread of one host,
/// so it keeps counting across surfaces. Packets are numbered from 1 as they are handed over;
/// `HostActivity` reports its window drawn once the packet it handed over, or a newer one, is
/// presented (`nativeSubmittedFrames`, `nativePresentedFrames`). Reading never blocks.
#[derive(Debug, Default)]
pub struct FrameProgress {
    submitted: AtomicU64,
    presented: AtomicU64,
}

impl FrameProgress {
    /// The number of the last packet handed to a render thread that will draw it; 0 before
    /// any. A packet a stopped render thread refuses is not numbered.
    pub fn submitted(&self) -> u64 {
        self.submitted.load(Ordering::SeqCst)
    }

    /// The number of the newest packet whose frame was presented, by a draw or a redraw; 0
    /// before any. Never goes back. A packet replaced before it was drawn is never presented
    /// itself, but the newer one that replaced it is, with a higher number.
    pub fn presented(&self) -> u64 {
        self.presented.load(Ordering::SeqCst)
    }

    /// Records that `run` (a draw or redraw of packet `seq`) presented a frame when the
    /// backend's count moved past `before`.
    fn note(&self, backend: &dyn RenderBackend, before: u64, seq: u64) {
        if backend.presented_frames() != before {
            self.presented.fetch_max(seq, Ordering::SeqCst);
        }
    }
}

#[derive(Default)]
struct Inbox {
    packet: Option<FramePacket>,
    /// The [`Inbox::epoch`] `packet` was submitted in.
    packet_epoch: u64,
    /// `packet`'s number (see [`FrameProgress`]).
    packet_seq: u64,
    /// The time `packet`'s frame is wanted on screen ([`RenderThread::submit_at`]). It travels
    /// with its packet: a packet that replaces `packet` brings its own, or none.
    packet_present_ns: Option<u64>,
    /// The purge handed over that has not run; one at most ([`MAX_PENDING_PURGES`]).
    purge: Option<Purge>,
    /// How many purges were handed over, merged ones included.
    purges_asked: u64,
    /// The newest of them that has run, its backend's waits included.
    purges_run: u64,
    /// The thread has dropped its backend and runs nothing more.
    ended: bool,
    /// `purge` was handed over before `packet`, so it runs first; otherwise after it.
    purge_first: bool,
    /// How many times the spare scenes were dropped ([`RenderThread::drop_spare_scenes`]). A
    /// scene drawn from a packet of an earlier epoch is freed once the backend is done with it,
    /// never handed back.
    epoch: u64,
    resize: Option<Size>,
    /// The surface call handed over that has not run; one at most ([`MAX_PENDING_SURFACE_CALLS`]).
    surface_call: Option<SurfaceCall>,
    stopping: bool,
    /// Scenes the backend is done with, for the UI thread. Two slots are enough for the
    /// render thread never to free one: `submit` empties both, and between two submits at
    /// most two draws finish (the one running at the first submit, and the packet that
    /// submit queued).
    spares: [Option<Scene>; 2],
}

#[derive(Default)]
struct Shared {
    inbox: Mutex<Inbox>,
    wake: Condvar,
    /// Notified when a purge has run and when the thread has ended ([`RenderThread::wait_for_purges`]).
    purged: Condvar,
    /// False once the backend failed and was dropped (or the thread ended).
    drawing: AtomicBool,
    last_render_us: Mutex<Option<u32>>,
    /// The backend's report after the last successful draw, when it makes one. A `Copy` value
    /// with no heap, so writing it takes the lock and nothing else.
    last_report: Mutex<Option<FrameReport>>,
    /// The picture slots the draws and redraws marked failed since the UI thread last took
    /// them ([`RenderThread::take_failed_pictures`]): a union, so a draw that failed none does
    /// not hide one that did.
    failed_pictures: Mutex<SlotSet>,
    /// The host's wake, called after a draw that marked a slot failed
    /// ([`RenderThread::set_wake`]). Never held while it runs.
    host_wake: Mutex<Option<Wake>>,
    /// How many scenes [`Shared::wipe`] overwrote, on either thread.
    #[cfg(test)]
    scene_wipes: AtomicU64,
    /// How many purges the inbox took ([`RenderThread::purge`]), merged ones included.
    #[cfg(test)]
    purges_taken: AtomicU64,
    /// How many scenes [`Shared::wipe`] left holding an instance: the effect of the wipe, which
    /// `scene_wipes` alone does not show.
    #[cfg(test)]
    scenes_left_full: AtomicU64,
}

impl Shared {
    /// Overwrites `scene` ([`Scene::wipe`]) and frees it: it was drawn before the spares were
    /// dropped ([`RenderThread::drop_spare_scenes`]), so its memory holds the glyph instances
    /// of what was shown then. Called outside the inbox's lock.
    fn wipe(&self, mut scene: Scene) {
        scene.wipe();
        #[cfg(test)]
        {
            self.scene_wipes.fetch_add(1, Ordering::SeqCst);
            if !scene.is_empty() {
                self.scenes_left_full.fetch_add(1, Ordering::SeqCst);
            }
        }
        drop(scene);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic elsewhere must not cascade; the data stays usable.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct RenderThread {
    shared: Arc<Shared>,
    progress: Arc<FrameProgress>,
    /// When the backend's waits end, for this side to set while the thread is busy.
    deadline: Option<Arc<BackendDeadline>>,
    handle: Option<JoinHandle<()>>,
}

impl RenderThread {
    /// A render thread with a progress of its own.
    #[cfg(test)]
    pub fn spawn(backend: Box<dyn RenderBackend>, log: LogSink) -> RenderThread {
        Self::spawn_with_progress(backend, log, Arc::default())
    }

    /// A render thread that numbers its packets and records what it presents in `progress`,
    /// which the host keeps from one surface to the next.
    pub fn spawn_with_progress(
        backend: Box<dyn RenderBackend>,
        log: LogSink,
        progress: Arc<FrameProgress>,
    ) -> RenderThread {
        let shared = Arc::new(Shared::default());
        shared.drawing.store(true, Ordering::SeqCst);
        let worker = Arc::clone(&shared);
        let worker_progress = Arc::clone(&progress);
        let deadline = backend.deadline();
        let handle = std::thread::Builder::new()
            .name(RENDER_THREAD_NAME.into())
            .spawn(move || {
                let caught = catch_unwind(AssertUnwindSafe(|| {
                    run(&worker, &worker_progress, backend, &log)
                }));
                worker.drawing.store(false, Ordering::SeqCst);
                // `run` dropped the backend, on a panic too.
                lock(&worker.inbox).ended = true;
                worker.purged.notify_all();
                if let Err(payload) = caught {
                    drop_panic_payload(payload);
                    log("render_error=Panic");
                }
            })
            .ok();
        if handle.is_none() {
            shared.drawing.store(false, Ordering::SeqCst);
            lock(&shared.inbox).ended = true;
        }
        RenderThread {
            shared,
            progress,
            deadline,
            handle,
        }
    }

    /// The caller stops this thread and wants it ended at `at`: the backend's waits end by then, when
    /// it can cut them ([`BackendDeadline::end_by`]).
    pub fn end_by(&self, at: Instant) {
        if let Some(deadline) = &self.deadline {
            deadline.end_by(at);
        }
    }

    /// Queues `packet`, replacing a packet that has not started drawing yet.
    /// The replaced packet's uploads are kept, ahead of the new ones.
    ///
    /// A packet handed over after a pending purge runs after it. When a packet is pending
    /// with a purge after it, the new packet replaces that packet and the purge runs after the
    /// new one: the purge's uploads go between the two packets' uploads, so every upload keeps
    /// its place.
    ///
    /// Also frees a spare scene nobody took (see [`Self::take_spare_scene`]), here on the UI
    /// thread and outside the lock the render thread waits on; a replaced packet built before
    /// [`Self::drop_spare_scenes`] is overwritten first.
    pub fn submit(&self, packet: FramePacket) {
        self.submit_at(packet, None);
    }

    /// [`Self::submit`] with the time the frame is wanted on screen, in nanoseconds on the
    /// monotonic clock (`Choreographer`'s frame-time clock): the render thread passes it to
    /// [`Backend::draw_at`] with the packet, and a backend that can give a present a time does.
    /// `None` is a frame with no wanted time, as for [`Self::submit`]. A packet that replaces
    /// a waiting one takes its own time, not the replaced packet's.
    pub fn submit_at(&self, mut packet: FramePacket, desired_present_ns: Option<u64>) {
        if !self.is_drawing() {
            return;
        }
        let (moved, replaced, spare) = {
            let mut inbox = lock(&self.shared.inbox);
            if inbox.stopping {
                return;
            }
            let mut moved = Vec::new();
            if !inbox.purge_first
                && inbox.packet.is_some()
                && let Some(purge) = inbox.purge.as_mut()
            {
                moved = put_ahead(&mut packet.uploads, std::mem::take(&mut purge.uploads));
            }
            let old_epoch = inbox.packet_epoch < inbox.epoch;
            let replaced = inbox.packet.take().map(|old| {
                let emptied = put_ahead(&mut packet.uploads, old.uploads);
                // Only a merged list can hold a create the host took before the cache released
                // its picture: such a create would wait here with no byte bound.
                let cancelled = cancel_released_creates(&mut packet.uploads);
                (emptied, cancelled, old.scene, old_epoch)
            });
            if inbox.purge.is_some() && replaced.is_none() {
                inbox.purge_first = true;
            }
            inbox.packet = Some(packet);
            inbox.packet_epoch = inbox.epoch;
            // Under the lock, so the render thread takes each packet with its own number.
            inbox.packet_seq = self.progress.submitted.fetch_add(1, Ordering::SeqCst) + 1;
            inbox.packet_present_ns = desired_present_ns;
            self.shared.wake.notify_one();
            (moved, replaced, inbox.spares.each_mut().map(Option::take))
        };
        drop((moved, spare));
        if let Some((emptied, cancelled, scene, old_epoch)) = replaced {
            // The cancelled creates' pixels are wiped as they drop, here outside the lock.
            drop((emptied, cancelled));
            if old_epoch {
                self.shared.wipe(scene);
            }
        }
    }

    /// Hands `purge` to the render thread (see [`Backend::purge`]): it runs after the packet
    /// handed over before it, and a packet handed over after it waits until it has run. A
    /// call of its own, never a frame; it asks for none. Nothing happens once the thread has
    /// stopped drawing: the backend's drop wiped what it held.
    ///
    /// One purge waits at most (`MAX_PENDING_PURGES`): a second one merges into it, its
    /// uploads after the first's, the larger number of presents, and the last scene kept only
    /// when both keep it. When a packet waits between the two, the first purge's uploads go
    /// ahead of that packet's, where they were, and the merged purge runs after the packet.
    pub fn purge(&self, purge: Purge) {
        if !self.is_drawing() {
            return;
        }
        let emptied = {
            let mut inbox = lock(&self.shared.inbox);
            if inbox.stopping {
                return;
            }
            let emptied = queue_purge(&mut inbox, purge);
            inbox.purges_asked += 1;
            #[cfg(test)]
            self.shared.purges_taken.fetch_add(1, Ordering::SeqCst);
            self.shared.wake.notify_one();
            emptied
        };
        drop(emptied);
    }

    /// Waits until every purge handed over so far has run, its waits for the GPU included, or the
    /// thread has ended and dropped its backend, which clears what the purge would have; at most
    /// `timeout`. False when that time ran out first: the purge still runs. True at once when none
    /// waits.
    ///
    /// The caller may be the UI thread. The render thread takes no lock the caller can hold but the
    /// inbox's, which this wait gives up, and it never waits for the UI thread: its log sink and its
    /// wake hook ([`Self::set_wake`]) must not either. If one did, the time limit ends the wait.
    pub fn wait_for_purges(&self, timeout: Duration) -> bool {
        let inbox = lock(&self.shared.inbox);
        let asked = inbox.purges_asked;
        let (inbox, _) = self
            .shared
            .purged
            .wait_timeout_while(inbox, timeout, |i| !self.purges_done(i, asked))
            .unwrap_or_else(PoisonError::into_inner);
        self.purges_done(&inbox, asked)
    }

    /// Whether the purges up to `asked` need no more waiting for. A thread that stopped drawing takes
    /// no purge, and is done only once its backend is gone.
    fn purges_done(&self, inbox: &Inbox, asked: u64) -> bool {
        inbox.ended || (self.is_drawing() && inbox.purges_run >= asked)
    }

    /// Hands `call` to the render thread, which runs it once, between its frames: after the
    /// packet, the purge and the resize handed over before it, and after the redraws of a stale
    /// frame. With no packet pending it wakes the thread for the call alone; nothing is drawn.
    ///
    /// One call waits at most (`MAX_PENDING_SURFACE_CALLS`): a newer one replaces it, so a call
    /// reads what it has to do from state of its own instead of counting on one run per
    /// hand-over. None runs once the thread has stopped drawing. [`Self::stop`] drops a waiting
    /// one and returns after a running one has finished, so the surface outlives the call as it
    /// outlives the backend.
    pub fn surface_call(&self, call: SurfaceCall) {
        if !self.is_drawing() {
            return;
        }
        let replaced = {
            let mut inbox = lock(&self.shared.inbox);
            if inbox.stopping {
                return;
            }
            let replaced = inbox.surface_call.replace(call);
            self.shared.wake.notify_one();
            replaced
        };
        drop(replaced);
    }

    /// How many scenes this thread's spares and packets overwrote before they were freed.
    #[cfg(test)]
    pub(crate) fn scene_wipes(&self) -> u64 {
        self.shared.scene_wipes.load(Ordering::SeqCst)
    }

    /// How many purges this thread's inbox took, merged ones included.
    #[cfg(test)]
    pub(crate) fn purges_taken(&self) -> u64 {
        self.shared.purges_taken.load(Ordering::SeqCst)
    }

    /// The picture steps of the packet waiting in the inbox, as `(slot, created)`.
    #[cfg(test)]
    pub(crate) fn waiting_picture_steps(&self) -> Vec<(u32, bool)> {
        let inbox = lock(&self.shared.inbox);
        let uploads = inbox.packet.as_ref().map_or(&[][..], |p| &p.uploads[..]);
        uploads
            .iter()
            .filter_map(|upload| match upload {
                TextureUpload::Picture(PictureUpload::Create { slot, .. }) => {
                    Some((slot.index(), true))
                }
                TextureUpload::Picture(PictureUpload::Release { slot }) => {
                    Some((slot.index(), false))
                }
                _ => None,
            })
            .collect()
    }

    /// The picture slots the backend marked failed since the last call (see
    /// [`FrameStats::failed_pictures`]), gathered over every draw and redraw since.
    pub fn take_failed_pictures(&self) -> SlotSet {
        std::mem::take(&mut *lock(&self.shared.failed_pictures))
    }

    /// Sets the hook the thread calls after a draw that marked a picture slot failed, from the
    /// render thread, outside its locks: the host's wake ([`App::set_wake`]'s contract), so the
    /// app hears of the failure when no frame comes. `None` removes it.
    pub fn set_wake(&self, wake: Option<Wake>) {
        let old = std::mem::replace(&mut *lock(&self.shared.host_wake), wake);
        // The old hook's last reference may drop here, outside the lock.
        drop(old);
    }

    /// Resizes the swapchain before the next draw.
    pub fn resize(&self, size: Size) {
        let mut inbox = lock(&self.shared.inbox);
        inbox.resize = Some(size);
        self.shared.wake.notify_one();
    }

    /// False once the backend has failed and been dropped.
    pub fn is_drawing(&self) -> bool {
        self.shared.drawing.load(Ordering::SeqCst)
    }

    /// A scene the renderer has finished with, emptied but keeping its memory, to build the
    /// next frame in. Call it before building that frame: [`Self::submit`] frees a spare scene
    /// nobody took, so its memory is always released on the UI thread and never piles up.
    pub fn take_spare_scene(&self) -> Option<Scene> {
        lock(&self.shared.inbox)
            .spares
            .iter_mut()
            .find_map(Option::take)
    }

    /// Frees the spare scenes waiting for the UI thread, and from now on every scene drawn
    /// so far (the one on screen, a packet still waiting) once the renderer is done with it,
    /// instead of handing it back: a cleared scene still holds the glyph instances of its
    /// frames in its memory, so each is overwritten ([`Scene::wipe`]) before it is freed. For
    /// a wipe (the move to the background in `Host::foreground`, and the purge after a lock
    /// that [`App::take_purge_request`](framebind_core::App::take_purge_request) reports) and
    /// for memory pressure ([`HostCore::clear_text_caches`]). The spares go here, on the UI thread
    /// and outside the lock; the older scenes go on the render thread, once, and a waiting
    /// packet that a newer one replaces goes in [`Self::submit`].
    ///
    /// [`HostCore::clear_text_caches`]: crate::host::HostCore::clear_text_caches
    pub fn drop_spare_scenes(&self) {
        let spares = {
            let mut inbox = lock(&self.shared.inbox);
            inbox.epoch += 1;
            inbox.spares.each_mut().map(Option::take)
        };
        for scene in spares.into_iter().flatten() {
            self.shared.wipe(scene);
        }
    }

    /// Record-and-submit time of the most recent successful draw.
    pub fn last_render_us(&self) -> Option<u32> {
        *lock(&self.shared.last_render_us)
    }

    /// The backend's part of the report as of the most recent successful draw: `None` until
    /// the first one, and always when the backend makes no report (`ui_ns` is 0 in it; the
    /// host adds its own). Reading never blocks for long: the lock is held for a copy.
    pub fn last_frame_report(&self) -> Option<FrameReport> {
        #[cfg(test)]
        REPORT_READS.with(|reads| reads.set(reads.get() + 1));
        *lock(&self.shared.last_report)
    }

    /// Discards any pending packet, purge and surface call, lets an in-progress one finish, drops
    /// the backend on the render thread and joins it. The backend's drop wipes what a pending
    /// purge would have; one taken from the inbox with the packet in progress has not started and is
    /// skipped too.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        let dropped = {
            let mut inbox = lock(&self.shared.inbox);
            inbox.stopping = true;
            inbox.resize = None;
            self.shared.wake.notify_one();
            (
                inbox.packet.take(),
                inbox.purge.take(),
                inbox.surface_call.take(),
                inbox.spares.each_mut().map(Option::take),
            )
        };
        drop(dropped);
        if let Some(handle) = self.handle.take() {
            // The thread catches its own panics, so join only fails if the log sink panicked
            // after the catch; there is nothing more to clean up then.
            if let Err(payload) = handle.join() {
                drop_panic_payload(payload);
            }
        }
    }
}

impl Drop for RenderThread {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Puts `before` ahead of `uploads`, in order, and returns the emptied vector, for the caller
/// to free outside the lock.
fn put_ahead(
    uploads: &mut Vec<TextureUpload>,
    mut before: Vec<TextureUpload>,
) -> Vec<TextureUpload> {
    before.append(uploads);
    std::mem::replace(uploads, before)
}

/// Takes out of `uploads` each picture create that a release of the same slot follows, with
/// that release, keeping the order of the rest. A release pairs with the latest create of its
/// slot before it; a release with none stays, as its slot's create reached the renderer already.
/// Returns the cancelled steps and the emptied list they were sorted out of, for the caller to
/// drop outside the lock (the steps' drop wipes the pixels). Allocates nothing when no pair is
/// found, and keeps no list of marks when one is.
fn cancel_released_creates(uploads: &mut Vec<TextureUpload>) -> [Vec<TextureUpload>; 2] {
    if !has_released_create(uploads) {
        return [Vec::new(), Vec::new()];
    }
    let capacity = uploads.len();
    let mut all = std::mem::replace(uploads, Vec::with_capacity(capacity));
    let mut cancelled = Vec::new();
    // Where each slot's latest create waits in `uploads`, while no release followed it.
    let mut open = [None::<usize>; MAX_PICTURE_TEXTURES as usize];
    for step in all.drain(..) {
        match picture_step(&step) {
            Some((slot, true)) => {
                open[slot] = Some(uploads.len());
                uploads.push(step);
            }
            Some((slot, false)) => match open[slot].take() {
                Some(at) => {
                    cancelled.push(uploads.remove(at));
                    cancelled.push(step);
                    // The steps after the create moved down by one.
                    for place in open.iter_mut().flatten().filter(|place| **place > at) {
                        *place -= 1;
                    }
                }
                None => uploads.push(step),
            },
            None => uploads.push(step),
        }
    }
    [cancelled, all]
}

/// Whether `uploads` holds a picture create that a later release of its slot follows. No heap.
fn has_released_create(uploads: &[TextureUpload]) -> bool {
    let mut open = [false; MAX_PICTURE_TEXTURES as usize];
    for upload in uploads {
        match picture_step(upload) {
            Some((slot, true)) => open[slot] = true,
            Some((slot, false)) if open[slot] => return true,
            _ => {}
        }
    }
    false
}

/// The slot index of a picture step below `MAX_PICTURE_TEXTURES`, and whether it is a create;
/// `None` for a glyph step and for a slot past the bound, which the picture plan refuses.
fn picture_step(upload: &TextureUpload) -> Option<(usize, bool)> {
    let TextureUpload::Picture(step) = upload else {
        return None;
    };
    let (slot, created) = match step {
        PictureUpload::Create { slot, .. } => (slot, true),
        PictureUpload::Release { slot } => (slot, false),
        _ => return None,
    };
    let index = slot.index() as usize;
    (index < MAX_PICTURE_TEXTURES as usize).then_some((index, created))
}

/// Puts `purge` in the inbox in the order it was handed over (see [`RenderThread::purge`]).
/// Returns the emptied upload vectors, for the caller to free outside the lock.
fn queue_purge(inbox: &mut Inbox, mut purge: Purge) -> [Vec<TextureUpload>; 2] {
    let Some(pending) = inbox.purge.as_mut() else {
        inbox.purge = Some(purge);
        inbox.purge_first = false;
        return [Vec::new(), Vec::new()];
    };
    let mut moved = Vec::new();
    if inbox.purge_first
        && let Some(packet) = inbox.packet.as_mut()
    {
        moved = put_ahead(&mut packet.uploads, std::mem::take(&mut pending.uploads));
        inbox.purge_first = false;
    }
    pending.uploads.append(&mut purge.uploads);
    pending.presents = pending.presents.max(purge.presents);
    pending.keep_last &= purge.keep_last;
    // A present that could wait is the worse of the two.
    pending.off_screen |= purge.off_screen;
    [moved, purge.uploads]
}

/// What the render thread takes from the inbox at once, to run in order.
struct Work {
    packet: Option<FramePacket>,
    /// The [`Inbox::epoch`] and the number of `packet`.
    epoch: u64,
    seq: u64,
    /// The time `packet`'s frame is wanted on screen.
    present_ns: Option<u64>,
    purge: Option<Purge>,
    /// [`Inbox::purges_asked`] when the work was taken: `purge` holds every purge up to it.
    purges_asked: u64,
    /// `purge` runs before `packet`.
    purge_first: bool,
    resize: Option<Size>,
    /// Runs last.
    surface_call: Option<SurfaceCall>,
}

/// Whether [`RenderThread::stop`] was called: the backend goes next.
fn is_stopping(shared: &Shared) -> bool {
    lock(&shared.inbox).stopping
}

/// Waits for work and takes all of it; `None` once the thread is stopping.
fn wait_for_work(shared: &Shared) -> Option<Work> {
    let mut inbox = lock(&shared.inbox);
    while !inbox.stopping
        && inbox.packet.is_none()
        && inbox.resize.is_none()
        && inbox.purge.is_none()
        && inbox.surface_call.is_none()
    {
        inbox = shared
            .wake
            .wait(inbox)
            .unwrap_or_else(PoisonError::into_inner);
    }
    if inbox.stopping {
        return None;
    }
    Some(Work {
        packet: inbox.packet.take(),
        epoch: inbox.packet_epoch,
        seq: inbox.packet_seq,
        present_ns: inbox.packet_present_ns.take(),
        purge: inbox.purge.take(),
        purges_asked: inbox.purges_asked,
        purge_first: std::mem::take(&mut inbox.purge_first),
        resize: inbox.resize.take(),
        surface_call: inbox.surface_call.take(),
    })
}

/// Waits up to `timeout`; false as soon as there is new work (a packet, a resize or a stop).
/// A purge or a surface call handed over meanwhile waits for the redraws: it is no newer frame,
/// and a stale lock screen cut short would stay at the old size.
fn wait_quietly(shared: &Shared, timeout: Duration) -> bool {
    let inbox = lock(&shared.inbox);
    let (inbox, _) = shared
        .wake
        .wait_timeout_while(inbox, timeout, |i| {
            !i.stopping && i.packet.is_none() && i.resize.is_none()
        })
        .unwrap_or_else(PoisonError::into_inner);
    !inbox.stopping && inbox.packet.is_none() && inbox.resize.is_none()
}

/// Redraws packet `seq`'s scene while the backend says it is stale and `result` is still a
/// success or out of date, up to [`MAX_STALE_REDRAWS`] times, each after [`STALE_RETRY`]
/// with no new work. Returns the last draw's result.
fn redraw_while_stale(
    shared: &Shared,
    progress: &FrameProgress,
    backend: &mut Box<dyn RenderBackend>,
    seq: u64,
    mut result: Result<(), RenderError>,
) -> Result<(), RenderError> {
    let mut redraws = 0;
    // A frame still out of date after a fresh swapchain reached nothing; it is stale
    // and redrawn like one drawn at the wrong size.
    while matches!(result, Ok(()) | Err(RenderError::OutOfDate))
        && backend.stale()
        && redraws < MAX_STALE_REDRAWS
    {
        if !wait_quietly(shared, STALE_RETRY) {
            // A newer packet, a resize or a stop replaces the redraw.
            break;
        }
        // The backend redraws the scene of packet `seq`, the one it just drew.
        let before = backend.presented_frames();
        result = backend
            .redraw()
            .map(|stats| note_failed_pictures(shared, stats.failed_pictures));
        progress.note(backend.as_ref(), before, seq);
        redraws += 1;
    }
    result
}

/// Where the render thread is: the epoch and number of the packet whose scene the backend
/// keeps as its last one (see `Inbox::epoch`), which is the next draw's spare.
#[derive(Default)]
struct Shown {
    epoch: u64,
    seq: u64,
}

/// The fixed word a host's line names `error` by: `Unsupported`, `SurfaceLost`, `OutOfDate`,
/// `Device`, or `Other` for a kind added later. Never the error's text or code, so a line such as
/// `render_error=<kind>` says what failed and nothing the device or driver reported. Every host
/// uses it for its start-up line, the render thread for the line it logs when it stops drawing,
/// and the Windows host for its fallbacks.
pub fn error_kind(error: &RenderError) -> &'static str {
    match error {
        RenderError::Unsupported(_) => "Unsupported",
        RenderError::SurfaceLost => "SurfaceLost",
        RenderError::OutOfDate => "OutOfDate",
        RenderError::Device(_) => "Device",
        _ => "Other",
    }
}

/// Whether the backend goes on after `result`: an out-of-date swapchain is recreated by the
/// next draw or present, so the packet and the purge still go.
fn goes_on(result: &Result<(), RenderError>) -> bool {
    matches!(result, Ok(()) | Err(RenderError::OutOfDate))
}

fn run(
    shared: &Shared,
    progress: &FrameProgress,
    mut backend: Box<dyn RenderBackend>,
    log: &LogSink,
) {
    let mut shown = Shown::default();
    let name = KernelName::of(RENDER_THREAD_NAME);
    while let Some(work) = wait_for_work(shared) {
        let Work {
            packet,
            epoch,
            seq,
            present_ns,
            mut purge,
            purges_asked,
            purge_first,
            resize,
            surface_call,
        } = work;
        let mut result = resize.map_or(Ok(()), |size| backend.resize(size));
        if purge_first && !is_stopping(shared) {
            result = purge_after(result, purge.take(), backend.as_mut(), progress, &shown);
        }
        if let (true, Some(packet)) = (goes_on(&result), packet) {
            result = draw_packet(
                shared,
                progress,
                &mut backend,
                &mut shown,
                (packet, epoch, seq),
                present_ns,
            );
        }
        if purge.is_some() && is_stopping(shared) {
            // The backend's drop clears what the purge would, in one wait and not in several.
            break;
        }
        result = purge_after(result, purge, backend.as_mut(), progress, &shown);
        // After an error the backend goes first: its drop clears what the purge would have.
        if goes_on(&result) {
            note_purges_run(shared, purges_asked);
        }
        if let (true, Some(call)) = (goes_on(&result), surface_call) {
            call();
        }
        // The backend's first calls into the platform on this thread (acquire, present, a new
        // swapchain) may get it attached to the Java VM, which then renames it `Thread-<n>`.
        keep_name(&name);
        #[cfg(any(test, feature = "lab"))]
        log_lab_lines(log, backend.as_mut());
        log_warnings(log, backend.take_warnings());
        if !goes_on(&result) {
            // SurfaceLost: wait for the next surface. Device/Unsupported: the backend may
            // be in a bad state; never draw with it again.
            if let Err(e) = result {
                log(&format!("render_error={}", error_kind(&e)));
            }
            break;
        }
    }
    shared.drawing.store(false, Ordering::SeqCst);
    log_warnings(log, backend.flush_warnings());
    drop(backend);
}

/// Draws `packet` (with its epoch and number) wanted on screen at `present_ns`, hands the scene
/// the backend is done with to the UI thread, and redraws while the frame is stale. A redraw
/// has no wanted time.
fn draw_packet(
    shared: &Shared,
    progress: &FrameProgress,
    backend: &mut Box<dyn RenderBackend>,
    shown: &mut Shown,
    (packet, epoch, seq): (FramePacket, u64, u64),
    present_ns: Option<u64>,
) -> Result<(), RenderError> {
    let before = backend.presented_frames();
    let result = backend.draw_at(packet, present_ns).map(|stats| {
        *lock(&shared.last_render_us) = Some(stats.record_and_submit_us);
        note_failed_pictures(shared, stats.failed_pictures);
    });
    progress.note(backend.as_ref(), before, seq);
    if result.is_ok() {
        publish_frame_report(shared, backend.as_ref());
    }
    // Before the redraws, which can take a while: the UI thread may build its next frame in
    // it meanwhile.
    hand_over_spare(shared, backend.as_mut(), shown.epoch);
    // A failed draw may have kept its scene or not: the older epoch, to be safe.
    if result.is_ok() {
        *shown = Shown { epoch, seq };
    } else {
        shown.epoch = shown.epoch.min(epoch);
    }
    redraw_while_stale(shared, progress, backend, seq, result)
}

/// Runs `purge`, when there is one and `result` lets the backend go on, and returns its
/// result; otherwise returns `result`. The purge's presents show the kept scene, so they
/// count for the packet `shown` drew. After an error the backend is dropped, and its drop
/// wipes what the purge would have.
fn purge_after(
    result: Result<(), RenderError>,
    purge: Option<Purge>,
    backend: &mut dyn RenderBackend,
    progress: &FrameProgress,
    shown: &Shown,
) -> Result<(), RenderError> {
    let Some(purge) = purge.filter(|_| goes_on(&result)) else {
        return result;
    };
    let before = backend.presented_frames();
    let purged = backend.purge(purge);
    progress.note(backend, before, shown.seq);
    purged
}

/// Every purge up to `purges_asked` has run: whoever waits for them goes on.
fn note_purges_run(shared: &Shared, purges_asked: u64) {
    let mut inbox = lock(&shared.inbox);
    if inbox.purges_run < purges_asked {
        inbox.purges_run = purges_asked;
        shared.purged.notify_all();
    }
}

/// Logs the lab's replay, readback and retention lines that are due.
#[cfg(any(test, feature = "lab"))]
fn log_lab_lines(log: &LogSink, backend: &mut dyn RenderBackend) {
    if let Some(line) = backend.take_replay_line() {
        log(&line);
    }
    if let Some(line) = backend.take_identity_line() {
        log(&line);
    }
    if let Some(line) = backend.take_retention_line() {
        log(&line);
    }
}

/// Adds `failed` to the slots waiting for the UI thread, then, when it holds any, calls the
/// host's wake outside both locks, so the app hears of them with no frame (a frame takes them
/// too, [`RenderThread::take_failed_pictures`]).
fn note_failed_pictures(shared: &Shared, failed: SlotSet) {
    if failed.is_empty() {
        return;
    }
    {
        let mut waiting = lock(&shared.failed_pictures);
        for slot in failed.iter() {
            waiting.insert(slot);
        }
    }
    let wake = lock(&shared.host_wake).clone();
    if let Some(wake) = wake {
        wake();
    }
}

/// Keeps the backend's report of the frame it just drew for the UI thread, when it makes one.
fn publish_frame_report(shared: &Shared, backend: &dyn RenderBackend) {
    if let Some(report) = backend.frame_report() {
        *lock(&shared.last_report) = Some(report);
    }
}

/// Puts a scene the backend is done with into a free spare slot for the UI thread, unless it
/// was drawn from a packet of `epoch` and the spares were dropped since (see
/// [`RenderThread::drop_spare_scenes`]): it is overwritten and freed then.
fn hand_over_spare(shared: &Shared, backend: &mut dyn RenderBackend, epoch: u64) {
    let Some(scene) = backend.take_spare_scene() else {
        return;
    };
    let mut inbox = lock(&shared.inbox);
    if epoch < inbox.epoch {
        drop(inbox);
        shared.wipe(scene);
        return;
    }
    if let Some(slot) = inbox.spares.iter_mut().find(|s| s.is_none()) {
        *slot = Some(scene);
    } else {
        // Cannot happen (see `Inbox::spares`); if it ever did, free it outside the lock.
        drop(inbox);
        drop(scene);
    }
}

fn log_warnings(log: &LogSink, warnings: Vec<Warning>) {
    for w in warnings {
        if w.count == 1 {
            log(&format!("warning={}", w.kind));
        } else {
            log(&format!("warning={} count={}", w.kind, w.count));
        }
    }
}

#[cfg(test)]
mod tests;
