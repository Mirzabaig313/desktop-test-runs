//! `TestApp`: an `App`, a fake clock and the last drawn scene.

use std::sync::Arc;

use accesskit::TreeUpdate;
use framebind_core::image::ImageDecoder;
use framebind_core::plugin::TestNative;
use framebind_core::{App, BuildCx, Edges, FrameOutput, HostValues, Scene, TextPainter, View};

use crate::font::painter;

/// Nanoseconds in a millisecond.
pub(crate) const NS_PER_MS: i64 = 1_000_000;

/// One vsync at 60 Hz, in ns: the time `TestApp::frame` moves the clock by.
pub const FRAME_NS: i64 = 16_666_667;

/// The most frames `TestApp::settle` draws before it gives up: 10 s of frames at 60 Hz.
pub const MAX_SETTLE_FRAMES: u32 = 600;

/// How a `TestApp` is made. Build it with `..TestAppConfig::default()`.
///
/// The default viewport is the gallery's phone: 1080 by 2400 px at a scale of 2.75, about
/// 393 by 873 dp, with no safe area and the fixture font.
pub struct TestAppConfig {
    /// The viewport's width in physical pixels.
    pub width_px: u32,
    /// The viewport's height in physical pixels.
    pub height_px: u32,
    /// Physical pixels per dp. Every position a test gives is in dp, and the harness converts
    /// with this.
    pub scale: f32,
    /// The system bars' insets, in dp.
    pub safe_area: Edges,
    /// The app's text painter; `None` uses [`painter`](crate::painter), the fixture font. Pass
    /// one for text in a script the fixture font lacks.
    pub painter: Option<TextPainter>,
    /// Whether a frame draws new glyphs only up to a budget, as on a host
    /// ([`App::set_first_draws_bounded`]). Off by default: every line is in the first frame that has it.
    pub first_draws_bounded: bool,
}

impl std::fmt::Debug for TestAppConfig {
    /// The viewport and whether a painter was given; never the painter's fonts.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestAppConfig")
            .field("width_px", &self.width_px)
            .field("height_px", &self.height_px)
            .field("scale", &self.scale)
            .field("safe_area", &self.safe_area)
            .field("painter", &self.painter.is_some())
            .field("first_draws_bounded", &self.first_draws_bounded)
            .finish()
    }
}

impl Default for TestAppConfig {
    fn default() -> Self {
        TestAppConfig {
            width_px: 1080,
            height_px: 2400,
            scale: 2.75,
            safe_area: Edges::default(),
            painter: None,
            first_draws_bounded: false,
        }
    }
}

/// An app under test: it owns one `App`, a fake clock, the last scene the app drew and (once
/// asked for) its accessibility tree.
///
/// Time is what the harness passes to `App::frame` and to events. The first frame is drawn at
/// creation, so the clock reads `FRAME_NS` after `new`; from then only the harness's methods
/// move it, so a test never sleeps and never reads a wall clock. Every failure is a panic whose message names what was asked
/// and what was found, and never prints the text a field holds.
///
/// Nothing is kept in a thread-local or a static, so two `TestApp`s on one thread are
/// independent.
pub struct TestApp {
    pub(crate) app: App,
    pub(crate) now_ns: i64,
    pub(crate) scene: Scene,
    /// What the latest drawn frame said about a next frame.
    pub(crate) wants_next: bool,
    /// The accessibility tree, once asked for (see `TestApp::tree`).
    pub(crate) tree: Option<TreeUpdate>,
    /// Physical pixels per dp, as the viewport was set.
    pub(crate) scale: f32,
    /// When the last tap lifted, for the double-tap time.
    pub(crate) last_tap_up_ns: Option<i64>,
}

impl std::fmt::Debug for TestApp {
    /// The clock and the scale only: nothing the app shows.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestApp")
            .field("now_ns", &self.now_ns)
            .field("scale", &self.scale)
            .finish_non_exhaustive()
    }
}

impl TestApp {
    /// An app showing `root`'s view, at [`TestAppConfig::default`].
    pub fn new<V: View>(root: impl FnOnce() -> V) -> TestApp {
        TestApp::from_config(TestAppConfig::default(), root)
    }

    /// An app whose root is one empty element, at [`TestAppConfig::default`], with no native
    /// side: for a test of a plugin's calls, which needs a runtime and a bridge but no view.
    pub fn bare() -> TestApp {
        TestApp::new(|| |cx: &mut BuildCx| cx.element())
    }

    /// An app showing `root`'s view, set up by `config`. It sets the viewport and the safe
    /// area, and draws the first frame at [`FRAME_NS`], so the scene can be read at once.
    pub fn from_config<V: View>(config: TestAppConfig, root: impl FnOnce() -> V) -> TestApp {
        TestApp::make(config, HostValues::new(), root, |_| ()).0
    }

    /// An app at [`TestAppConfig::default`] whose [`TestNative`] is installed before the first
    /// frame, with `set_answers` called on it first, so a call the root's build makes is
    /// answered and delivered by that frame.
    ///
    /// [`install_native`](Self::install_native) cannot do this: the first frame, drawn at
    /// creation, answers every call still held for a native side `Missing`.
    pub fn with_native<V: View>(
        root: impl FnOnce() -> V,
        set_answers: impl FnOnce(&TestNative),
    ) -> (TestApp, Arc<TestNative>) {
        TestApp::make(TestAppConfig::default(), HostValues::new(), root, |app| {
            TestNative::install_with(app, set_answers)
        })
    }

    /// An app at [`TestAppConfig::default`] with `decoder` installed as its image decoder
    /// before the first frame, so a picture the root's build shows can decode. A test keeps its
    /// own clone of a [`FakeDecoder`](crate::images::FakeDecoder) to script it and read its
    /// counts.
    pub fn with_decoder<V: View>(
        root: impl FnOnce() -> V,
        decoder: Arc<dyn ImageDecoder>,
    ) -> TestApp {
        TestApp::make(TestAppConfig::default(), HostValues::new(), root, |app| {
            app.set_image_decoder(Some(decoder));
        })
        .0
    }

    /// An app at [`TestAppConfig::default`] built with the host's `values`
    /// ([`App::with_host_values`]), so [`app_folders`](framebind_core::app_folders),
    /// [`device_info`](framebind_core::device_info) and
    /// [`app_version`](framebind_core::app_version) answer from them in the root's build and
    /// after, as on a host that sets them. A test of code that keeps files gives it folders under
    /// a temporary folder of its own.
    pub fn with_host_values<V: View>(values: HostValues, root: impl FnOnce() -> V) -> TestApp {
        TestApp::make(TestAppConfig::default(), values, root, |_| ()).0
    }

    /// Builds the app on `values`, runs `before_first_frame` on it, and draws the first frame.
    fn make<V: View, B>(
        config: TestAppConfig,
        values: HostValues,
        root: impl FnOnce() -> V,
        before_first_frame: impl FnOnce(&mut App) -> B,
    ) -> (TestApp, B) {
        let TestAppConfig {
            width_px,
            height_px,
            scale,
            safe_area,
            painter: custom,
            first_draws_bounded,
        } = config;
        let mut app = App::with_host_values(custom.unwrap_or_else(painter), values, root);
        app.set_first_draws_bounded(first_draws_bounded);
        app.set_viewport(width_px, height_px, scale);
        app.set_safe_area(safe_area);
        let kept = before_first_frame(&mut app);
        // Marked dirty first, so the first frame is drawn whatever the root built.
        app.repaint_all();
        let Some(first) = app.frame(FRAME_NS) else {
            panic!("repaint_all did not make the first frame draw");
        };
        let FrameOutput {
            scene, wants_next, ..
        } = first;
        let test_app = TestApp {
            app,
            now_ns: FRAME_NS,
            scene,
            wants_next,
            tree: None,
            scale,
            last_tap_up_ns: None,
        };
        (test_app, kept)
    }

    /// Moves the clock one frame on and runs `App::frame`; true when it drew, and the scene is
    /// then the new one. Timers, animations and tickers run in it.
    pub fn frame(&mut self) -> bool {
        self.now_ns += FRAME_NS;
        self.draw()
    }

    /// [`frame`](Self::frame) `n` times.
    pub fn frames(&mut self, n: u32) {
        for _ in 0..n {
            self.frame();
        }
    }

    /// Moves the clock by `ms` without drawing. A timer that falls due fires at the next frame.
    pub fn advance_ms(&mut self, ms: u32) {
        self.now_ns += i64::from(ms) * NS_PER_MS;
    }

    /// Draws frames until one says no next frame is wanted, or none is drawn, and returns the
    /// last scene. A timer or a sleeping ticker whose time has not come does not keep it going:
    /// [`advance_ms`](Self::advance_ms) to it.
    ///
    /// # Panics
    ///
    /// When frames are still wanted after [`MAX_SETTLE_FRAMES`] of them: every test that
    /// settles proves the app goes idle.
    pub fn settle(&mut self) -> &Scene {
        self.settle_within(MAX_SETTLE_FRAMES)
    }

    /// [`settle`](Self::settle) with the caller's bound, for a long animation.
    ///
    /// # Panics
    ///
    /// When frames are still wanted after `max_frames` of them.
    pub fn settle_within(&mut self, max_frames: u32) -> &Scene {
        for _ in 0..max_frames {
            self.now_ns += FRAME_NS;
            if !self.draw() || !self.wants_next {
                return &self.scene;
            }
        }
        let span_ms = i64::from(max_frames) * FRAME_NS / NS_PER_MS;
        let span = if span_ms >= 1000 && span_ms % 1000 == 0 {
            format!("{} s", span_ms / 1000)
        } else {
            format!("{span_ms} ms")
        };
        panic!("the app never went idle: frames still wanted after {max_frames} frames ({span})");
    }

    /// The clock, in ns: `FRAME_NS` after creation, then only what the harness's methods
    /// moved it by.
    pub fn now_ns(&self) -> i64 {
        self.now_ns
    }

    /// The last scene drawn.
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// The `App`, for what the harness lacks.
    pub fn app(&self) -> &App {
        &self.app
    }

    /// The `App`, mutably, for what the harness lacks (raw events, host settings).
    pub fn app_mut(&mut self) -> &mut App {
        &mut self.app
    }

    /// `App::update`: runs `f` in the app's runtime, then flushes what it changed.
    pub fn update<R>(&mut self, f: impl FnOnce() -> R) -> R {
        self.app.update(f)
    }

    /// Runs `App::frame` at the clock. A scene it drew replaces the kept one, which goes back
    /// to the app for the next frame to be built in, as a host does.
    pub(crate) fn draw(&mut self) -> bool {
        let Some(drawn) = self.app.frame(self.now_ns) else {
            self.wants_next = false;
            return false;
        };
        let old = std::mem::replace(&mut self.scene, drawn.scene);
        self.app.recycle_scene(old);
        self.wants_next = drawn.wants_next;
        true
    }
}
