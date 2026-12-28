//! The render thread. It owns the backend and draws the newest packet.
//!
//! At most one packet waits, and a newer one replaces it but keeps its uploads. Purges
//! ([`RenderThread::purge`]) keep their place among the packets. Finished scenes go back to the UI
//! thread to be reused or freed. After a fatal error the thread drops the backend and stops
//! drawing.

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

/// Receives error and warning kinds.
pub type LogSink = Box<dyn Fn(&str) + Send>;

/// See [`RenderThread::set_wake`].
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// How often a stale frame is redrawn (see [`RenderBackend::stale`]).
pub const MAX_STALE_REDRAWS: u32 = 6;
/// The pause before each redraw. On rotation the surface reports its new size a moment late.
const STALE_RETRY: Duration = Duration::from_millis(16);
/// A second purge merges into the waiting one.
pub(crate) const MAX_PENDING_PURGES: usize = 1;
// `Inbox::purge` is one `Option`.
const _: () = assert!(MAX_PENDING_PURGES == 1);
/// A newer surface call replaces the waiting one.
pub(crate) const MAX_PENDING_SURFACE_CALLS: usize = 1;
// `Inbox::surface_call` is one `Option`.
const _: () = assert!(MAX_PENDING_SURFACE_CALLS == 1);

#[cfg(test)]
thread_local! {
    /// Counts reads of the report on this thread, so that a test can check how many locks a step
    /// takes.
    pub(crate) static REPORT_READS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Counts the frames of a host across its surfaces. Packets are numbered from 1. `HostActivity`
/// reports its window as drawn once its packet or a newer one is presented.
#[derive(Debug, Default)]
pub struct FrameProgress {
    submitted: AtomicU64,
    presented: AtomicU64,
}

impl FrameProgress {
    /// The number of the last packet handed to a drawing render thread. 0 before any.
    pub fn submitted(&self) -> u64 {
        self.submitted.load(Ordering::SeqCst)
    }

    /// The number of the newest packet presented. 0 before any. It never goes back.
    pub fn presented(&self) -> u64 {
        self.presented.load(Ordering::SeqCst)
    }

    /// Records packet `seq` as presented if the backend's count is no longer `before`.
    fn note(&self, backend: &dyn RenderBackend, before: u64, seq: u64) {
        if backend.presented_frames() != before {
            self.presented.fetch_max(seq, Ordering::SeqCst);
        }
    }
}

#[derive(Default)]
struct Inbox {
    packet: Option<FramePacket>,
    /// The [`Inbox::epoch`] when `packet` was submitted.
    packet_epoch: u64,
    /// See [`FrameProgress`].
    packet_seq: u64,
    /// When `packet` should be on screen ([`RenderThread::submit_at`]).
    packet_present_ns: Option<u64>,
    purge: Option<Purge>,
    /// Includes merged ones.
    purges_asked: u64,
    /// How many of them have run, including the backend's waits.
    purges_run: u64,
    /// The thread has dropped its backend.
    ended: bool,
    /// `purge` runs before `packet`.
    purge_first: bool,
    /// Incremented when the spare scenes are dropped ([`RenderThread::drop_spare_scenes`]). A scene
    /// from an earlier epoch is wiped and freed instead of reused.
    epoch: u64,
    resize: Option<Size>,
    surface_call: Option<SurfaceCall>,
    stopping: bool,
    /// Finished scenes for the UI thread. Two are enough: `submit` empties both, and at most two
    /// draws finish between two submits.
    spares: [Option<Scene>; 2],
}

#[derive(Default)]
struct Shared {
    inbox: Mutex<Inbox>,
    wake: Condvar,
    /// Signalled when a purge has run and when the thread has ended.
    purged: Condvar,
    /// False once the backend was dropped.
    drawing: AtomicBool,
    last_render_us: Mutex<Option<u32>>,
    /// From the last successful draw.
    last_report: Mutex<Option<FrameReport>>,
    /// All slots that failed since the UI thread last took them
    /// ([`RenderThread::take_failed_pictures`]).
    failed_pictures: Mutex<SlotSet>,
    /// Never locked while the hook runs.
    host_wake: Mutex<Option<Wake>>,
    /// Counts calls of [`Shared::wipe`].
    #[cfg(test)]
    scene_wipes: AtomicU64,
    /// Counts purges, including merged ones.
    #[cfg(test)]
    purges_taken: AtomicU64,
    /// Counts scenes that still had an instance after [`Shared::wipe`].
    #[cfg(test)]
    scenes_left_full: AtomicU64,
}

impl Shared {
    /// Overwrites and frees `scene`, whose memory holds glyphs from before the spares were dropped.
    /// Call it without the inbox's lock.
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
    // A panic elsewhere must not spread. The data stays usable.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct RenderThread {
    shared: Arc<Shared>,
    progress: Arc<FrameProgress>,
    /// Lets this side end the backend's waits while the thread is busy.
    deadline: Option<Arc<BackendDeadline>>,
    handle: Option<JoinHandle<()>>,
}

impl RenderThread {
    #[cfg(test)]
    pub fn spawn(backend: Box<dyn RenderBackend>, log: LogSink) -> RenderThread {
        Self::spawn_with_progress(backend, log, Arc::default())
    }

    /// Starts a render thread that counts its packets in `progress`.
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

    /// Ends the backend's waits by `at`, if it supports that ([`BackendDeadline::end_by`]). Call it
    /// before stopping the thread.
    pub fn end_by(&self, at: Instant) {
        if let Some(deadline) = &self.deadline {
            deadline.end_by(at);
        }
    }

    /// Queues `packet`. It replaces a packet that has not started drawing, and keeps that one's
    /// uploads ahead of its own. Uploads always keep their order, also around a waiting purge.
    ///
    /// It also frees a spare scene that nobody took, here on the UI thread.
    pub fn submit(&self, packet: FramePacket) {
        self.submit_at(packet, None);
    }

    /// [`Self::submit`] with the time that the frame should be on screen, in ns on the monotonic
    /// clock (that of `Choreographer`). See [`Backend::draw_at`].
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
                // Merging can put a create next to the release of its picture. Without this, such
                // creates could pile up.
                let cancelled = cancel_released_creates(&mut packet.uploads);
                (emptied, cancelled, old.scene, old_epoch)
            });
            if inbox.purge.is_some() && replaced.is_none() {
                inbox.purge_first = true;
            }
            inbox.packet = Some(packet);
            inbox.packet_epoch = inbox.epoch;
            // Under the lock, so that each packet is taken with its own number.
            inbox.packet_seq = self.progress.submitted.fetch_add(1, Ordering::SeqCst) + 1;
            inbox.packet_present_ns = desired_present_ns;
            self.shared.wake.notify_one();
            (moved, replaced, inbox.spares.each_mut().map(Option::take))
        };
        drop((moved, spare));
        if let Some((emptied, cancelled, scene, old_epoch)) = replaced {
            // Dropping the creates wipes their pixels, which should not happen under the lock.
            drop((emptied, cancelled));
            if old_epoch {
                self.shared.wipe(scene);
            }
        }
    }

    /// Queues `purge` (see [`Backend::purge`]). It runs after the packets before it and ahead of
    /// those after it, and draws no frame of its own. Ignored once the thread has stopped drawing,
    /// since the backend's drop wiped everything.
    ///
    /// If a purge waits already they are merged: both uploads, the larger number of presents, and
    /// the last scene kept only if both keep it.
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

    /// Waits up to `timeout` until every purge so far has run, or the thread has ended and dropped
    /// its backend. False if the time ran out. The purge still runs then.
    ///
    /// The UI thread may call this, so the log sink and the wake hook must never wait for the UI
    /// thread.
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

    /// A thread that stopped drawing takes no purge, and is done once its backend is gone.
    fn purges_done(&self, inbox: &Inbox, asked: u64) -> bool {
        inbox.ended || (self.is_drawing() && inbox.purges_run >= asked)
    }

    /// Runs `call` once on the render thread, after the work handed over before it. It draws
    /// nothing.
    ///
    /// A newer call replaces a waiting one, so a call must read what to do from shared state and
    /// not count its runs. After [`Self::stop`] returns none runs any more, so the surface may be
    /// released.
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

    #[cfg(test)]
    pub(crate) fn scene_wipes(&self) -> u64 {
        self.shared.scene_wipes.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    pub(crate) fn purges_taken(&self) -> u64 {
        self.shared.purges_taken.load(Ordering::SeqCst)
    }

    /// As `(slot, created)`.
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

    /// Takes the picture slots that failed since the last call ([`FrameStats::failed_pictures`]).
    pub fn take_failed_pictures(&self) -> SlotSet {
        std::mem::take(&mut *lock(&self.shared.failed_pictures))
    }

    /// Sets the hook that is called on the render thread after a picture slot failed, so that the
    /// app hears of it even without a frame. See [`App::set_wake`] for its contract.
    pub fn set_wake(&self, wake: Option<Wake>) {
        let old = std::mem::replace(&mut *lock(&self.shared.host_wake), wake);
        // Its last reference may drop here, outside the lock.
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

    /// Takes a finished scene to build the next frame in, empty but with its memory.
    /// [`Self::submit`] frees one that was not taken.
    pub fn take_spare_scene(&self) -> Option<Scene> {
        lock(&self.shared.inbox)
            .spares
            .iter_mut()
            .find_map(Option::take)
    }

    /// Wipes and frees the spare scenes, and later every scene drawn so far instead of reusing it.
    /// A cleared scene still has the glyphs of earlier frames in its memory. Used for a lock, the
    /// background and memory pressure.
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

    /// The time to record and submit the last successful draw.
    pub fn last_render_us(&self) -> Option<u32> {
        *lock(&self.shared.last_render_us)
    }

    /// The backend's report of the last successful draw, if it makes one. `ui_ns` is 0, for the
    /// host to fill in.
    pub fn last_frame_report(&self) -> Option<FrameReport> {
        #[cfg(test)]
        REPORT_READS.with(|reads| reads.set(reads.get() + 1));
        *lock(&self.shared.last_report)
    }

    /// Discards pending work, lets a running step finish, drops the backend on the render thread
    /// and joins it. The drop wipes what a pending purge would have.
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
            // The thread catches its own panics. Join only fails if the log sink panicked after
            // that.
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

/// Puts `before` ahead of `uploads`. Returns the emptied vector, to be freed outside the lock.
fn put_ahead(
    uploads: &mut Vec<TextureUpload>,
    mut before: Vec<TextureUpload>,
) -> Vec<TextureUpload> {
    before.append(uploads);
    std::mem::replace(uploads, before)
}

/// Removes each picture create that is followed by a release of the same slot, together with that
/// release. A release without a create stays, since its create reached the renderer earlier.
///
/// Returns the removed steps and the emptied list, to be dropped outside the lock. Allocates
/// nothing if there is no such pair.
fn cancel_released_creates(uploads: &mut Vec<TextureUpload>) -> [Vec<TextureUpload>; 2] {
    if !has_released_create(uploads) {
        return [Vec::new(), Vec::new()];
    }
    let capacity = uploads.len();
    let mut all = std::mem::replace(uploads, Vec::with_capacity(capacity));
    let mut cancelled = Vec::new();
    // The position in `uploads` of each slot's latest create without a release.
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
                    // The steps after the removed create moved down by one.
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

/// Whether a picture create is followed by a release of its slot.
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

/// The slot of a picture step, and whether it is a create. `None` for a glyph step and for a slot
/// past the limit, which the renderer refuses.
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

/// Queues `purge` in order (see [`RenderThread::purge`]). Returns the emptied vectors, to be freed
/// outside the lock.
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
    // Waiting for a present is the worse case.
    pending.off_screen |= purge.off_screen;
    [moved, purge.uploads]
}

/// What the render thread takes from the inbox at once.
struct Work {
    packet: Option<FramePacket>,
    /// The [`Inbox::epoch`] and the number of `packet`.
    epoch: u64,
    seq: u64,
    present_ns: Option<u64>,
    purge: Option<Purge>,
    /// `purge` includes every purge up to this count.
    purges_asked: u64,
    /// `purge` runs before `packet`.
    purge_first: bool,
    resize: Option<Size>,
    surface_call: Option<SurfaceCall>,
}

fn is_stopping(shared: &Shared) -> bool {
    lock(&shared.inbox).stopping
}

/// Waits for work and takes all of it. `None` once the thread is stopping.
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

/// Waits up to `timeout`. False as soon as there is a new packet, a resize or a stop. A purge has
/// to wait for the redraws, or a stale lock screen would stay at the old size.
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

/// Redraws the scene of packet `seq` while the backend says that it is stale. Returns the last
/// result.
fn redraw_while_stale(
    shared: &Shared,
    progress: &FrameProgress,
    backend: &mut Box<dyn RenderBackend>,
    seq: u64,
    mut result: Result<(), RenderError>,
) -> Result<(), RenderError> {
    let mut redraws = 0;
    // An out-of-date frame reached nothing, so it is redrawn like a stale one.
    while matches!(result, Ok(()) | Err(RenderError::OutOfDate))
        && backend.stale()
        && redraws < MAX_STALE_REDRAWS
    {
        if !wait_quietly(shared, STALE_RETRY) {
            break;
        }
        let before = backend.presented_frames();
        result = backend
            .redraw()
            .map(|stats| note_failed_pictures(shared, stats.failed_pictures));
        progress.note(backend.as_ref(), before, seq);
        redraws += 1;
    }
    result
}

/// The epoch and number of the packet whose scene the backend keeps, which becomes the next spare.
#[derive(Default)]
struct Shown {
    epoch: u64,
    seq: u64,
}

/// A fixed name for `error` in log lines. It never includes text or codes from the device or
/// driver.
pub fn error_kind(error: &RenderError) -> &'static str {
    match error {
        RenderError::Unsupported(_) => "Unsupported",
        RenderError::SurfaceLost => "SurfaceLost",
        RenderError::OutOfDate => "OutOfDate",
        RenderError::Device(_) => "Device",
        _ => "Other",
    }
}

/// Whether the backend can continue. The next draw or present recreates an out-of-date swapchain.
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
            // The backend's drop does the same with a single wait.
            break;
        }
        result = purge_after(result, purge, backend.as_mut(), progress, &shown);
        // After an error the backend goes first, and its drop does what the purge would have.
        if goes_on(&result) {
            note_purges_run(shared, purges_asked);
        }
        if let (true, Some(call)) = (goes_on(&result), surface_call) {
            call();
        }
        // The backend's first calls on this thread can attach it to the Java VM, which renames it.
        keep_name(&name);
        #[cfg(any(test, feature = "lab"))]
        log_lab_lines(log, backend.as_mut());
        log_warnings(log, backend.take_warnings());
        if !goes_on(&result) {
            // After `SurfaceLost` a new surface follows. After any other error the backend may be
            // in a bad state and is not used again.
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

/// Draws `packet`, hands the finished scene to the UI thread, and redraws while the frame is stale.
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
    // Before the redraws, so that the UI thread can already build its next frame in it.
    hand_over_spare(shared, backend.as_mut(), shown.epoch);
    // A failed draw may or may not have kept its scene. The older epoch is the safe choice.
    if result.is_ok() {
        *shown = Shown { epoch, seq };
    } else {
        shown.epoch = shown.epoch.min(epoch);
    }
    redraw_while_stale(shared, progress, backend, seq, result)
}

/// Runs `purge` if `result` allows it. Its presents show the kept scene, so they count for the
/// packet in `shown`.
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

fn note_purges_run(shared: &Shared, purges_asked: u64) {
    let mut inbox = lock(&shared.inbox);
    if inbox.purges_run < purges_asked {
        inbox.purges_run = purges_asked;
        shared.purged.notify_all();
    }
}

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

/// Notes failed picture slots and calls the host's wake, outside the locks.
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

fn publish_frame_report(shared: &Shared, backend: &dyn RenderBackend) {
    if let Some(report) = backend.frame_report() {
        *lock(&shared.last_report) = Some(report);
    }
}

/// Offers a finished scene to the UI thread. One from before the spares were dropped is wiped and
/// freed instead.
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
        // Does not happen (see `Inbox::spares`). Free it outside the lock.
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
