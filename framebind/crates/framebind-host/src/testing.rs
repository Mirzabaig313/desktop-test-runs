//! Test support shared by this crate's tests and by the tests of a platform host crate: a fake
//! render backend, a recording log and a counting allocator. It is public and always compiled,
//! like `framebind_render::testing`; a platform host crate uses it from its tests only.

use framebind_core::testing;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use framebind_render::backend::{
    Backend, BackendDeadline, FramePacket, FrameStats, PictureUpload, Purge, RenderBackend,
    RenderError, SlotSet, TextureUpload, Warning,
};
use framebind_render::color::Rgba;
use framebind_render::geometry::{Rect, Size};
use framebind_render::report::FrameReport;
use framebind_render::scene::{Glyph, Quad, Scene};

/// Generous bound for waiting on another thread; tests never sleep.
pub const WAIT: Duration = Duration::from_secs(10);

/// The report the tests give a [`FakeBackend`]: every number but the three set is 0.
pub fn sample_report() -> FrameReport {
    let mut report = FrameReport::new();
    report.render_ns = 7_000;
    report.gpu_ns = Some(5_000);
    report.cost.instances = 3;
    report
}

/// One call into a [`FakeBackend`], in the order the render thread made them.
#[derive(Debug, PartialEq)]
pub enum Call {
    /// A draw of a packet with this clear colour and this many uploads.
    Draw { clear: Rgba, uploads: usize },
    /// A redraw of the kept last scene, with its grey glyph count (`None`: no scene kept).
    Redraw { glyphs: Option<usize> },
    /// A purge as the fake was given it.
    Purge {
        uploads: Vec<TextureUpload>,
        presents: u32,
        keep_last: bool,
    },
    /// A purge that presents nothing (`Purge::off_screen`), with this many uploads.
    PurgeOffScreen { uploads: usize, keep_last: bool },
}

/// One `draw` call as the fake saw it.
pub struct Drawn {
    pub clear: Rgba,
    pub uploads: Vec<TextureUpload>,
    pub glyphs: usize,
    /// Grey glyphs whose atlas rectangle no region uploaded since the grey atlas's last clear
    /// or resize covers: on a GPU they would sample cleared texels and draw nothing.
    pub missing_glyphs: usize,
    /// Atlas rectangle `[x, y, w, h]` of each glyph instance, in order.
    pub glyph_uvs: Vec<[f32; 4]>,
    /// Physical bounds `[x, y, w, h]` and linear premultiplied fill of each quad, in order.
    pub quads: Vec<([f32; 4], [f32; 4])>,
    /// How many pictures the scene draws.
    pub pictures: usize,
    /// In `recycles` mode: whether the scene's buffers had to grow to take [`PROBE`] more quads
    /// and glyphs. A scene the renderer gave back has room from its earlier probe; a fresh
    /// one does not.
    pub grew: bool,
    /// The wanted present time the frame came with ([`Backend::draw_at`]): `None` for a frame
    /// the host sent no time with, and for one drawn with [`Backend::draw`].
    pub desired_present_ns: Option<u64>,
}

/// Primitives of each kind the recycling fake adds to every scene it is given.
pub const PROBE: usize = 512;

/// The test's side of a [`FakeBackend`].
pub struct Probe {
    pub drawn: Receiver<Drawn>,
    /// Receives the name of the thread that dropped the backend.
    pub dropped: Receiver<String>,
    pub resizes: Arc<Mutex<Vec<Size>>>,
    pub was_dropped: Arc<AtomicBool>,
    /// Signalled when a gated `draw` has started.
    pub entered: Receiver<()>,
    /// Releases a gated `draw`.
    pub go: Sender<()>,
    /// Signalled on every `redraw`.
    pub redrawn: Receiver<()>,
    /// Every draw, redraw and purge, in order. Read it after the render thread has stopped
    /// (`Host::detach`, `RenderThread::stop`) to see all of them.
    pub calls: Arc<Mutex<Vec<Call>>>,
    /// Signalled once for each call recorded in `calls`.
    pub called: Receiver<()>,
    /// The time the backend was told to have ended by. The fake waits for nothing it could cut.
    pub deadline: Arc<BackendDeadline>,
}

/// Records every call; can block in its first `draw` and return scripted
/// errors.
pub struct FakeBackend {
    drawn: Sender<Drawn>,
    dropped: Sender<String>,
    resizes: Arc<Mutex<Vec<Size>>>,
    was_dropped: Arc<AtomicBool>,
    entered: Sender<()>,
    go: Receiver<()>,
    gated: bool,
    /// Results for successive draws; `Ok` once exhausted.
    pub results: Vec<Result<(), RenderError>>,
    /// Results for successive resizes; `Ok` once exhausted.
    pub resize_results: Vec<Result<(), RenderError>>,
    pub warnings: Vec<Warning>,
    /// The report the backend gives (`None`: the report is off). Each draw that presented adds
    /// its count to `render_ns`, so the reports of two draws differ.
    pub report: Option<FrameReport>,
    /// The replay lines the backend gives, one for each call of `take_replay_line`, in order.
    #[cfg(any(test, feature = "lab"))]
    pub replay_lines: Vec<String>,
    /// The readback check's lines the backend gives, one for each call of `take_identity_line`,
    /// in order.
    #[cfg(any(test, feature = "lab"))]
    pub identity_lines: Vec<String>,
    /// The retention check's lines the backend gives, one for each call of
    /// `take_retention_line`, in order.
    #[cfg(any(test, feature = "lab"))]
    pub retention_lines: Vec<String>,
    /// How many times `stale` answers true after a draw (each `redraw` uses one).
    pub stale_frames: u32,
    /// How many of the next draws that succeed present nothing (as a skipped frame).
    pub unpresented: u32,
    /// Draws and redraws that presented a frame.
    presented: u64,
    drew: bool,
    redrawn: Sender<()>,
    /// Keeps the last scene and hands the one before it back (`take_spare_scene`), as
    /// `VulkanBackend` does. Each `Drawn` then goes out when the render thread takes the
    /// warnings, after it has put the spare where the UI thread takes it from.
    pub recycles: bool,
    last: Option<Scene>,
    spare: Option<Scene>,
    unsent: Option<Drawn>,
    calls: Arc<Mutex<Vec<Call>>>,
    called: Sender<()>,
    /// The grey glyph count of the kept last scene, `None` when none is kept.
    last_glyphs: Option<usize>,
    /// The grey atlas regions `[x, y, w, h]` uploaded since its last clear or resize.
    grey_regions: Vec<[u32; 4]>,
    /// The picture slots whose create the fake refuses, every time, as a GPU out of memory
    /// would: each refusal comes back in the frame's [`FrameStats::failed_pictures`].
    pub fail_pictures: SlotSet,
    /// The slots refused since the last frame's statistics.
    failed_pictures: SlotSet,
    deadline: Arc<BackendDeadline>,
}

impl FakeBackend {
    pub fn new() -> (FakeBackend, Probe) {
        let (drawn_tx, drawn) = channel();
        let (dropped_tx, dropped) = channel();
        let (entered_tx, entered) = channel();
        let (go, go_rx) = channel();
        let (redrawn_tx, redrawn) = channel();
        let resizes = Arc::new(Mutex::new(Vec::new()));
        let was_dropped = Arc::new(AtomicBool::new(false));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (called_tx, called) = channel();
        let deadline = Arc::<BackendDeadline>::default();
        let fake = FakeBackend {
            drawn: drawn_tx,
            dropped: dropped_tx,
            resizes: Arc::clone(&resizes),
            was_dropped: Arc::clone(&was_dropped),
            entered: entered_tx,
            go: go_rx,
            gated: false,
            results: Vec::new(),
            resize_results: Vec::new(),
            warnings: Vec::new(),
            report: None,
            #[cfg(any(test, feature = "lab"))]
            replay_lines: Vec::new(),
            #[cfg(any(test, feature = "lab"))]
            identity_lines: Vec::new(),
            #[cfg(any(test, feature = "lab"))]
            retention_lines: Vec::new(),
            stale_frames: 0,
            unpresented: 0,
            presented: 0,
            drew: false,
            redrawn: redrawn_tx,
            recycles: false,
            last: None,
            spare: None,
            unsent: None,
            calls: Arc::clone(&calls),
            called: called_tx,
            last_glyphs: None,
            grey_regions: Vec::new(),
            fail_pictures: SlotSet::new(),
            failed_pictures: SlotSet::new(),
            deadline: Arc::clone(&deadline),
        };
        let probe = Probe {
            drawn,
            dropped,
            resizes,
            was_dropped,
            entered,
            go,
            redrawn,
            calls,
            called,
            deadline,
        };
        (fake, probe)
    }

    /// Makes the first `draw` wait for `Probe::go` after signalling `entered`.
    pub fn gated(mut self) -> Self {
        self.gated = true;
        self
    }

    fn record(&self, call: Call) {
        self.calls.lock().expect("calls lock").push(call);
        let _ = self.called.send(());
    }

    /// Applies `uploads` to the grey atlas model and the picture slots, in order.
    fn apply(&mut self, uploads: &[TextureUpload]) {
        for upload in uploads {
            match upload {
                TextureUpload::Resize(_) | TextureUpload::Clear => self.grey_regions.clear(),
                TextureUpload::Region { x, y, w, h, .. } => {
                    self.grey_regions.push([*x, *y, *w, *h]);
                }
                TextureUpload::Picture(step) => self.apply_picture(step),
                _ => {}
            }
        }
    }

    /// A create of a slot [`FakeBackend::fail_pictures`] holds marks the slot failed; every
    /// other step is taken as applied.
    fn apply_picture(&mut self, step: &PictureUpload) {
        if let PictureUpload::Create { slot, .. } = step
            && self.fail_pictures.contains(*slot)
        {
            self.failed_pictures.insert(*slot);
        }
    }

    /// How many of `uvs` no uploaded grey region covers.
    fn missing(&self, uvs: &[[f32; 4]]) -> usize {
        let covered = |uv: &[f32; 4]| {
            self.grey_regions.iter().any(|&[x, y, w, h]| {
                let (x, y, w, h) = (x as f32, y as f32, w as f32, h as f32);
                uv[0] >= x && uv[1] >= y && uv[0] + uv[2] <= x + w && uv[1] + uv[3] <= y + h
            })
        };
        uvs.iter().filter(|uv| !covered(uv)).count()
    }

    /// The draw behind `draw` and `draw_at`: the frame as the fake records it, with the wanted
    /// present time it came with.
    fn draw_wanting(
        &mut self,
        frame: FramePacket,
        desired_present_ns: Option<u64>,
    ) -> Result<FrameStats, RenderError> {
        if std::mem::take(&mut self.gated) {
            self.entered.send(()).expect("test listens for entered");
            // Bounded: a test that fails before releasing the gate drops its
            // `RenderThread` (joining this thread) while the `Probe` still
            // holds `go`, so a plain `recv` would hang that test forever.
            self.go
                .recv_timeout(WAIT)
                .expect("test releases the gate within WAIT");
        }
        let glyph_uvs: Vec<[f32; 4]> = testing::instances(&frame.scene)
            .glyphs
            .iter()
            .map(|g| g.uv)
            .collect();
        let quads = testing::instances(&frame.scene)
            .quads
            .iter()
            .map(|q| (q.bounds, q.fill))
            .collect();
        let pictures = testing::instances(&frame.scene).pictures.len();
        self.drew = true;
        self.record(Call::Draw {
            clear: frame.clear,
            uploads: frame.uploads.len(),
        });
        self.apply(&frame.uploads);
        let missing_glyphs = self.missing(&glyph_uvs);
        self.last_glyphs = Some(glyph_uvs.len());
        let mut drawn = Drawn {
            clear: frame.clear,
            quads,
            pictures,
            glyphs: glyph_uvs.len(),
            missing_glyphs,
            glyph_uvs,
            uploads: frame.uploads,
            grew: false,
            desired_present_ns,
        };
        if self.recycles {
            let mut scene = frame.scene;
            drawn.grew = heap::ops_here(|| probe(&mut scene)) > 0;
            if let Some(mut old) = self.last.replace(scene) {
                old.clear();
                self.spare = Some(old);
            }
            self.unsent = Some(drawn);
        } else {
            let _ = self.drawn.send(drawn);
        }
        let result = if self.results.is_empty() {
            Ok(())
        } else {
            self.results.remove(0)
        };
        if result.is_ok() {
            if self.unpresented > 0 {
                self.unpresented -= 1;
            } else {
                self.presented += 1;
            }
        }
        result.map(|()| FrameStats {
            record_and_submit_us: 7,
            failed_pictures: std::mem::take(&mut self.failed_pictures),
        })
    }
}

impl Backend for FakeBackend {
    fn resize(&mut self, size: Size) -> Result<(), RenderError> {
        self.resizes.lock().expect("resizes lock").push(size);
        if self.resize_results.is_empty() {
            Ok(())
        } else {
            self.resize_results.remove(0)
        }
    }

    fn draw(&mut self, frame: FramePacket) -> Result<FrameStats, RenderError> {
        self.draw_wanting(frame, None)
    }

    fn draw_at(
        &mut self,
        frame: FramePacket,
        desired_present_ns: Option<u64>,
    ) -> Result<FrameStats, RenderError> {
        self.draw_wanting(frame, desired_present_ns)
    }

    /// Records the purge and drops what `VulkanBackend::purge` wipes: the spare scene, and the
    /// last one unless `keep_last`. The uploads reach the atlas model, as the purge's first
    /// present or the next draw applies them. A test backend: its scenes are test data, so they
    /// are dropped, not overwritten.
    fn purge(&mut self, purge: Purge) -> Result<(), RenderError> {
        self.apply(&purge.uploads);
        self.spare = None;
        if !purge.keep_last {
            self.last = None;
            self.last_glyphs = None;
        }
        self.record(if purge.off_screen {
            Call::PurgeOffScreen {
                uploads: purge.uploads.len(),
                keep_last: purge.keep_last,
            }
        } else {
            Call::Purge {
                uploads: purge.uploads,
                presents: purge.presents,
                keep_last: purge.keep_last,
            }
        });
        Ok(())
    }
}

/// Adds [`PROBE`] quads and glyphs to `scene`, away from anything drawn, so no new layer is
/// started: whether that allocates tells whether the scene's buffers had room.
fn probe(scene: &mut Scene) {
    let far = Rect {
        x: 1.0e6,
        y: 1.0e6,
        w: 1.0,
        h: 1.0,
    };
    for _ in 0..PROBE {
        scene.push_quad(Quad {
            bounds: far,
            radii: [0.0; 4],
            fill: Rgba(1, 1, 1, 255),
            border_width: 0.0,
            border: Rgba(0, 0, 0, 0),
        });
    }
    for _ in 0..PROBE {
        scene.push_glyph(Glyph {
            bounds: far,
            uv: far,
            color: Rgba(1, 1, 1, 255),
        });
    }
}

impl RenderBackend for FakeBackend {
    fn take_warnings(&mut self) -> Vec<Warning> {
        if let Some(drawn) = self.unsent.take() {
            let _ = self.drawn.send(drawn);
        }
        std::mem::take(&mut self.warnings)
    }

    fn take_spare_scene(&mut self) -> Option<Scene> {
        self.spare.take()
    }

    fn stale(&self) -> bool {
        self.drew && self.stale_frames > 0
    }

    fn redraw(&mut self) -> Result<FrameStats, RenderError> {
        self.stale_frames = self.stale_frames.saturating_sub(1);
        self.presented += 1;
        self.record(Call::Redraw {
            glyphs: self.last_glyphs,
        });
        let _ = self.redrawn.send(());
        Ok(FrameStats::default())
    }

    fn presented_frames(&self) -> u64 {
        self.presented
    }

    fn deadline(&self) -> Option<Arc<BackendDeadline>> {
        Some(Arc::clone(&self.deadline))
    }

    fn frame_report(&self) -> Option<FrameReport> {
        self.report.map(|mut report| {
            report.render_ns += self.presented;
            report
        })
    }

    #[cfg(any(test, feature = "lab"))]
    fn take_replay_line(&mut self) -> Option<String> {
        (!self.replay_lines.is_empty()).then(|| self.replay_lines.remove(0))
    }

    #[cfg(any(test, feature = "lab"))]
    fn take_identity_line(&mut self) -> Option<String> {
        (!self.identity_lines.is_empty()).then(|| self.identity_lines.remove(0))
    }

    #[cfg(any(test, feature = "lab"))]
    fn take_retention_line(&mut self) -> Option<String> {
        (!self.retention_lines.is_empty()).then(|| self.retention_lines.remove(0))
    }
}

impl Drop for FakeBackend {
    fn drop(&mut self) {
        self.was_dropped.store(true, Ordering::SeqCst);
        let name = std::thread::current().name().unwrap_or("").to_owned();
        let _ = self.dropped.send(name);
    }
}

/// A log sink that records every line.
pub fn recording_log() -> (
    Arc<Mutex<Vec<String>>>,
    impl Fn(&str) + Send + Sync + 'static,
) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&lines);
    let log = move |line: &str| sink.lock().expect("log lock").push(line.to_owned());
    (lines, log)
}

pub fn lines(log: &Mutex<Vec<String>>) -> Vec<String> {
    log.lock().expect("log lock").clone()
}

/// A value whose own drop panics: as a panic payload, it tests that a payload is dropped
/// inside a second `catch_unwind`. Its drop panics with `inner` as the payload when given, or
/// else with a text.
pub struct Bomb {
    inner: Option<Box<Bomb>>,
}

impl Drop for Bomb {
    fn drop(&mut self) {
        match self.inner.take() {
            Some(inner) => std::panic::panic_any(*inner),
            None => panic!("the payload's drop panics"),
        }
    }
}

impl Default for Bomb {
    fn default() -> Bomb {
        Bomb::new()
    }
}

impl Bomb {
    /// A bomb whose drop panics with a text.
    pub fn new() -> Bomb {
        Bomb { inner: None }
    }

    /// A bomb whose drop panics with a plain [`Bomb`] as the payload, whose own drop panics
    /// again.
    pub fn nested() -> Bomb {
        Bomb {
            inner: Some(Box::new(Bomb::new())),
        }
    }
}

/// Counts heap operations on the threads a test marks, so a test can pin "touches the heap
/// on neither thread". Other tests' threads are never marked, so they are not counted.
///
/// A global allocator belongs to one test binary, so each crate whose tests count installs
/// [`Counting`](heap::Counting) over the allocator its tests run on: `framebind-android` over `ZeroOnFree`, so its
/// unit tests run on the allocator that wipes on free; this crate over the system allocator.
/// The counter is the outer layer: a `realloc`, which `ZeroOnFree` turns into an allocation, a
/// copy and a free inside itself, still counts as one operation.
///
/// `framebind-render` has a near twin, `alloc_count`, for its own tests. They count differently:
/// this one counts threads a test marks, across threads (the UI and the render thread of one
/// frame); that one counts the calling thread only.
pub mod heap {
    use std::alloc::{GlobalAlloc, Layout};
    use std::cell::Cell;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Role {
        Ui,
        Render,
    }

    thread_local! {
        // Const-initialised without a destructor: reading it never allocates.
        static ROLE: Cell<Option<Role>> = const { Cell::new(None) };
        /// `Some(n)` while [`ops_here`] counts on this thread.
        static HERE: Cell<Option<u64>> = const { Cell::new(None) };
    }
    static MEASURING: AtomicBool = AtomicBool::new(false);
    static UI: AtomicU64 = AtomicU64::new(0);
    static RENDER: AtomicU64 = AtomicU64::new(0);

    /// Held for the whole of a test that marks threads: the counters are global, so two such
    /// tests at once would count each other.
    pub fn exclusive() -> std::sync::MutexGuard<'static, ()> {
        static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
        SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn mark(role: Role) {
        ROLE.with(|r| r.set(Some(role)));
    }

    /// Heap operations of the UI-marked and the render-marked threads while `f` runs.
    pub fn measure(f: impl FnOnce()) -> (u64, u64) {
        /// Stops the counting however `f` ends: a panicking `f` must not leave every later
        /// test's allocations counted.
        struct Stop;
        impl Drop for Stop {
            fn drop(&mut self) {
                MEASURING.store(false, Ordering::SeqCst);
            }
        }
        UI.store(0, Ordering::SeqCst);
        RENDER.store(0, Ordering::SeqCst);
        MEASURING.store(true, Ordering::SeqCst);
        let stop = Stop;
        f();
        drop(stop);
        (UI.load(Ordering::SeqCst), RENDER.load(Ordering::SeqCst))
    }

    /// Whether a [`measure`] is counting now.
    pub fn measuring() -> bool {
        MEASURING.load(Ordering::SeqCst)
    }

    /// The heap operations of the calling thread alone while `f` runs, whatever else is
    /// measured. Not reentrant.
    pub fn ops_here(f: impl FnOnce()) -> u64 {
        struct Stop;
        impl Drop for Stop {
            fn drop(&mut self) {
                let _ = HERE.try_with(|c| c.set(None));
            }
        }
        HERE.with(|c| c.set(Some(0)));
        let stop = Stop;
        f();
        let n = HERE.with(Cell::get).unwrap_or(0);
        drop(stop);
        n
    }

    fn bump() {
        let _ = HERE.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + 1));
            }
        });
        if !MEASURING.load(Ordering::Relaxed) {
            return;
        }
        // `try_with`: the allocator also runs while a thread's locals are torn down.
        let role = ROLE.try_with(Cell::get).ok().flatten();
        match role {
            Some(Role::Ui) => UI.fetch_add(1, Ordering::Relaxed),
            Some(Role::Render) => RENDER.fetch_add(1, Ordering::Relaxed),
            None => 0,
        };
    }

    /// A global allocator that counts, then hands every call to the allocator `A` it wraps.
    pub struct Counting<A>(A);

    impl<A> Counting<A> {
        /// A counter over `inner`, for a test binary's `#[global_allocator]`.
        pub const fn new(inner: A) -> Counting<A> {
            Counting(inner)
        }
    }

    // SAFETY: every call goes straight to the wrapped allocator with the caller's arguments, so
    // its `GlobalAlloc` contract is the caller's; `bump` neither allocates nor panics.
    unsafe impl<A: GlobalAlloc> GlobalAlloc for Counting<A> {
        /// # Safety
        ///
        /// The caller keeps `GlobalAlloc::alloc`'s contract.
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            bump();
            // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract.
            unsafe { self.0.alloc(layout) }
        }

        /// # Safety
        ///
        /// The caller keeps `GlobalAlloc::alloc_zeroed`'s contract.
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            bump();
            // SAFETY: as for `alloc`.
            unsafe { self.0.alloc_zeroed(layout) }
        }

        /// # Safety
        ///
        /// The caller keeps `GlobalAlloc::realloc`'s contract.
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            bump();
            // SAFETY: the caller upholds `GlobalAlloc::realloc`'s contract.
            unsafe { self.0.realloc(ptr, layout, new_size) }
        }

        /// # Safety
        ///
        /// The caller keeps `GlobalAlloc::dealloc`'s contract.
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            bump();
            // SAFETY: the caller upholds `GlobalAlloc::dealloc`'s contract.
            unsafe { self.0.dealloc(ptr, layout) }
        }
    }

    #[test]
    fn a_panicking_measure_stops_counting() {
        let _serial = exclusive();
        let ran = std::panic::catch_unwind(|| measure(|| panic!("inside the measured code")));
        assert!(ran.is_err());
        assert!(!measuring(), "counting stopped with the panic");
    }
}
