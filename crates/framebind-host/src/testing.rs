//! Support for this crate's tests and those of the platform host crates: a fake backend, a
//! recording log and a counting allocator. Not for use outside tests.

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

/// Only guards against a hang.
pub const WAIT: Duration = Duration::from_secs(10);

/// A sample report for a [`FakeBackend`].
pub fn sample_report() -> FrameReport {
    let mut report = FrameReport::new();
    report.render_ns = 7_000;
    report.gpu_ns = Some(5_000);
    report.cost.instances = 3;
    report
}

/// A call into a [`FakeBackend`].
#[derive(Debug, PartialEq)]
pub enum Call {
    /// A draw with this clear colour and number of uploads.
    Draw { clear: Rgba, uploads: usize },
    /// A redraw of the last scene, with its grey glyph count. `None` if no scene was kept.
    Redraw { glyphs: Option<usize> },
    /// A purge.
    Purge {
        uploads: Vec<TextureUpload>,
        presents: u32,
        keep_last: bool,
    },
    /// A purge that presents nothing (`Purge::off_screen`), with this number of uploads.
    PurgeOffScreen { uploads: usize, keep_last: bool },
}

/// One draw.
pub struct Drawn {
    pub clear: Rgba,
    pub uploads: Vec<TextureUpload>,
    pub glyphs: usize,
    /// Grey glyphs whose place in the atlas has not been uploaded since its last clear or resize. A
    /// GPU would draw nothing for them.
    pub missing_glyphs: usize,
    /// Atlas rectangle `[x, y, w, h]` of each glyph.
    pub glyph_uvs: Vec<[f32; 4]>,
    /// Bounds `[x, y, w, h]` in physical px and linear premultiplied fill of each quad.
    pub quads: Vec<([f32; 4], [f32; 4])>,
    pub pictures: usize,
    /// With `recycles`: whether the scene's buffers had to grow for [`PROBE`] more primitives. A
    /// recycled scene has room for them, a new one does not.
    pub grew: bool,
    /// The present time passed to [`Backend::draw_at`].
    pub desired_present_ns: Option<u64>,
}

/// How many primitives of each kind the fake adds to a scene with `recycles`.
pub const PROBE: usize = 512;

pub struct Probe {
    pub drawn: Receiver<Drawn>,
    /// The name of the thread that dropped the backend.
    pub dropped: Receiver<String>,
    pub resizes: Arc<Mutex<Vec<Size>>>,
    pub was_dropped: Arc<AtomicBool>,
    /// Signalled when a gated `draw` has started.
    pub entered: Receiver<()>,
    /// Releases a gated `draw`.
    pub go: Sender<()>,
    pub redrawn: Receiver<()>,
    /// Every draw, redraw and purge. Complete only after the render thread has stopped.
    pub calls: Arc<Mutex<Vec<Call>>>,
    /// Signalled for each entry in `calls`.
    pub called: Receiver<()>,
    /// When the backend was told to end by. The fake ignores it.
    pub deadline: Arc<BackendDeadline>,
}

/// Records every call. It can block in its first draw and return scripted errors.
pub struct FakeBackend {
    drawn: Sender<Drawn>,
    dropped: Sender<String>,
    resizes: Arc<Mutex<Vec<Size>>>,
    was_dropped: Arc<AtomicBool>,
    entered: Sender<()>,
    go: Receiver<()>,
    gated: bool,
    pub results: Vec<Result<(), RenderError>>,
    pub resize_results: Vec<Result<(), RenderError>>,
    pub warnings: Vec<Warning>,
    /// The report to give, if any. `render_ns` grows with each presented draw, so two reports
    /// differ.
    pub report: Option<FrameReport>,
    /// Returned one by one by `take_replay_line`.
    #[cfg(any(test, feature = "lab"))]
    pub replay_lines: Vec<String>,
    /// Returned one by one by `take_identity_line`.
    #[cfg(any(test, feature = "lab"))]
    pub identity_lines: Vec<String>,
    /// Returned one by one by `take_retention_line`.
    #[cfg(any(test, feature = "lab"))]
    pub retention_lines: Vec<String>,
    /// How many times `stale` is true after a draw.
    pub stale_frames: u32,
    /// How many of the next successful draws present nothing.
    pub unpresented: u32,
    presented: u64,
    drew: bool,
    redrawn: Sender<()>,
    /// Keeps the last scene and hands back the one before, as `VulkanBackend` does. Each `Drawn` is
    /// then sent only when the render thread takes the warnings, after it has passed on the spare
    /// scene.
    pub recycles: bool,
    last: Option<Scene>,
    spare: Option<Scene>,
    unsent: Option<Drawn>,
    calls: Arc<Mutex<Vec<Call>>>,
    called: Sender<()>,
    /// The grey glyph count of the kept scene.
    last_glyphs: Option<usize>,
    /// Regions `[x, y, w, h]` uploaded since the grey atlas's last clear or resize.
    grey_regions: Vec<[u32; 4]>,
    /// Slots whose create always fails, as when a GPU is out of memory. See
    /// [`FrameStats::failed_pictures`].
    pub fail_pictures: SlotSet,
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

    /// Makes the first `draw` wait for `Probe::go`.
    pub fn gated(mut self) -> Self {
        self.gated = true;
        self
    }

    fn record(&self, call: Call) {
        self.calls.lock().expect("calls lock").push(call);
        let _ = self.called.send(());
    }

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

    fn apply_picture(&mut self, step: &PictureUpload) {
        if let PictureUpload::Create { slot, .. } = step
            && self.fail_pictures.contains(*slot)
        {
            self.failed_pictures.insert(*slot);
        }
    }

    /// How many of `uvs` were never uploaded.
    fn missing(&self, uvs: &[[f32; 4]]) -> usize {
        let covered = |uv: &[f32; 4]| {
            self.grey_regions.iter().any(|&[x, y, w, h]| {
                let (x, y, w, h) = (x as f32, y as f32, w as f32, h as f32);
                uv[0] >= x && uv[1] >= y && uv[0] + uv[2] <= x + w && uv[1] + uv[3] <= y + h
            })
        };
        uvs.iter().filter(|uv| !covered(uv)).count()
    }

    fn draw_wanting(
        &mut self,
        frame: FramePacket,
        desired_present_ns: Option<u64>,
    ) -> Result<FrameStats, RenderError> {
        if std::mem::take(&mut self.gated) {
            self.entered.send(()).expect("test listens for entered");
            // Bounded: if a test fails before it releases the gate, it joins this thread while it
            // still holds `go`, and a plain `recv` would hang.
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

    /// Drops the same scenes as `VulkanBackend::purge`.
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

/// Adds primitives far away from everything else, so that no new layer starts. Whether that
/// allocates shows whether the scene had room.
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

/// A log that records every line.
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

/// A panic payload whose drop panics too, to test that payloads are dropped inside a second
/// `catch_unwind`.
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
    /// Its drop panics with a text.
    pub fn new() -> Bomb {
        Bomb { inner: None }
    }

    /// Its drop panics with another [`Bomb`].
    pub fn nested() -> Bomb {
        Bomb {
            inner: Some(Box::new(Bomb::new())),
        }
    }
}

/// Counts heap operations on marked threads only, so that tests can run in parallel.
///
/// Install [`Counting`](heap::Counting) as the global allocator of a test binary, outside any other
/// allocator: a `realloc` that `ZeroOnFree` turns into three steps then still counts as one.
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
        // `const` and without a destructor, so reading it never allocates.
        static ROLE: Cell<Option<Role>> = const { Cell::new(None) };
        /// Set while [`ops_here`] counts on this thread.
        static HERE: Cell<Option<u64>> = const { Cell::new(None) };
    }
    static MEASURING: AtomicBool = AtomicBool::new(false);
    static UI: AtomicU64 = AtomicU64::new(0);
    static RENDER: AtomicU64 = AtomicU64::new(0);

    /// Hold this for a whole test that marks threads, since the counters are global.
    pub fn exclusive() -> std::sync::MutexGuard<'static, ()> {
        static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
        SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn mark(role: Role) {
        ROLE.with(|r| r.set(Some(role)));
    }

    /// The heap operations of the marked UI and render threads while `f` runs.
    pub fn measure(f: impl FnOnce()) -> (u64, u64) {
        /// Stops the counting even if `f` panics.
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

    /// Whether a [`measure`] is running.
    pub fn measuring() -> bool {
        MEASURING.load(Ordering::SeqCst)
    }

    /// The heap operations of the calling thread while `f` runs. Not reentrant.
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
        // The allocator also runs while a thread's locals are destroyed.
        let role = ROLE.try_with(Cell::get).ok().flatten();
        match role {
            Some(Role::Ui) => UI.fetch_add(1, Ordering::Relaxed),
            Some(Role::Render) => RENDER.fetch_add(1, Ordering::Relaxed),
            None => 0,
        };
    }

    /// Counts each operation and passes it to the allocator `A`.
    pub struct Counting<A>(A);

    impl<A> Counting<A> {
        pub const fn new(inner: A) -> Counting<A> {
            Counting(inner)
        }
    }

    // SAFETY: every call goes to the wrapped allocator with the same arguments. `bump` neither
    // allocates nor panics.
    unsafe impl<A: GlobalAlloc> GlobalAlloc for Counting<A> {
        /// # Safety
        ///
        /// The contract of `GlobalAlloc::alloc`.
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            bump();
            // SAFETY: the caller upholds the contract of `alloc`.
            unsafe { self.0.alloc(layout) }
        }

        /// # Safety
        ///
        /// The contract of `GlobalAlloc::alloc_zeroed`.
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            bump();
            // SAFETY: as for `alloc`.
            unsafe { self.0.alloc_zeroed(layout) }
        }

        /// # Safety
        ///
        /// The contract of `GlobalAlloc::realloc`.
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            bump();
            // SAFETY: the caller upholds the contract of `realloc`.
            unsafe { self.0.realloc(ptr, layout, new_size) }
        }

        /// # Safety
        ///
        /// The contract of `GlobalAlloc::dealloc`.
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            bump();
            // SAFETY: the caller upholds the contract of `dealloc`.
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
