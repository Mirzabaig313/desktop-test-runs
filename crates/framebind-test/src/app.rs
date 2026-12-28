//! [`TestApp`]: an app, a fake clock and the last drawn scene.

use std::sync::Arc;

use accesskit::TreeUpdate;
use framebind_core::image::ImageDecoder;
use framebind_core::plugin::TestNative;
use framebind_core::{App, BuildCx, Edges, FrameOutput, HostValues, Scene, TextPainter, View};

use crate::font::painter;

pub(crate) const NS_PER_MS: i64 = 1_000_000;

/// One frame at 60 Hz, in ns: how far [`TestApp::frame`] moves the clock.
pub const FRAME_NS: i64 = 16_666_667;

/// The most frames [`TestApp::settle`] draws before it gives up: 10 s at 60 Hz.
pub const MAX_SETTLE_FRAMES: u32 = 600;

/// The set-up of a [`TestApp`]. Build it with `..TestAppConfig::default()`.
///
/// The default is a phone of 1080 by 2400 px at a scale of 2.75 (about 393 by 873 dp), with no safe
/// area and the fixture font.
pub struct TestAppConfig {
    /// The viewport's width in physical pixels.
    pub width_px: u32,
    /// The viewport's height in physical pixels.
    pub height_px: u32,
    /// Physical pixels per dp. Tests give every position in dp.
    pub scale: f32,
    /// The system bars' insets, in dp.
    pub safe_area: Edges,
    /// The text painter; `None` is [`painter`] with the fixture font. Pass your own
    /// for a script the fixture font lacks.
    pub painter: Option<TextPainter>,
    /// Whether a frame draws only a limited number of new glyphs, as on a host
    /// ([`App::set_first_draws_bounded`]). Off by default, so the first frame shows all the text.
    pub first_draws_bounded: bool,
}

impl std::fmt::Debug for TestAppConfig {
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

/// An app under test, with a fake clock.
///
/// The first frame is drawn at creation, so the clock starts at [`FRAME_NS`]. After that only the
/// methods here move it: a test never sleeps and never reads a wall clock.
///
/// Every failure is a panic that names what was asked and what was found, and never prints the text
/// of a field. Two `TestApp`s on one thread are independent.
pub struct TestApp {
    pub(crate) app: App,
    pub(crate) now_ns: i64,
    pub(crate) scene: Scene,
    pub(crate) wants_next: bool,
    /// Built by the first call of [`TestApp::tree`].
    pub(crate) tree: Option<TreeUpdate>,
    pub(crate) scale: f32,
    pub(crate) last_tap_up_ns: Option<i64>,
}

impl std::fmt::Debug for TestApp {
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

    /// An app with one empty element, for a test that needs a runtime but no view, such as one of a
    /// plugin's calls.
    pub fn bare() -> TestApp {
        TestApp::new(|| |cx: &mut BuildCx| cx.element())
    }

    /// An app showing `root`'s view, set up by `config`.
    pub fn from_config<V: View>(config: TestAppConfig, root: impl FnOnce() -> V) -> TestApp {
        TestApp::make(config, HostValues::new(), root, |_| ()).0
    }

    /// An app at [`TestAppConfig::default`] whose [`TestNative`] is installed before the first
    /// frame, after `set_answers` ran on it. Use it when the root's build makes a plugin call.
    ///
    /// [`install_native`](Self::install_native) is too late for that: the first frame has already
    /// answered such a call with `Missing`.
    pub fn with_native<V: View>(
        root: impl FnOnce() -> V,
        set_answers: impl FnOnce(&TestNative),
    ) -> (TestApp, Arc<TestNative>) {
        TestApp::make(TestAppConfig::default(), HostValues::new(), root, |app| {
            TestNative::install_with(app, set_answers)
        })
    }

    /// An app at [`TestAppConfig::default`] with `decoder` as its image decoder from the first
    /// frame on. Keep a clone of a [`FakeDecoder`](crate::images::FakeDecoder) to script it and
    /// read its counts.
    pub fn with_decoder<V: View>(
        root: impl FnOnce() -> V,
        decoder: Arc<dyn ImageDecoder>,
    ) -> TestApp {
        TestApp::make(TestAppConfig::default(), HostValues::new(), root, |app| {
            app.set_image_decoder(Some(decoder));
        })
        .0
    }

    /// An app at [`TestAppConfig::default`] with the host's `values` ([`App::with_host_values`]),
    /// for code that reads [`app_folders`](framebind_core::app_folders),
    /// [`device_info`](framebind_core::device_info) or
    /// [`app_version`](framebind_core::app_version). Give code that keeps files a temporary folder
    /// of the test's own.
    pub fn with_host_values<V: View>(values: HostValues, root: impl FnOnce() -> V) -> TestApp {
        TestApp::make(TestAppConfig::default(), values, root, |_| ()).0
    }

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
        // Forces the first frame, whatever the root built.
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

    /// Moves the clock one frame on and draws, running due timers, animations and tickers. Returns
    /// whether a new scene was drawn.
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

    /// Moves the clock by `ms` without drawing. A timer that falls due runs in the next frame.
    pub fn advance_ms(&mut self, ms: u32) {
        self.now_ns += i64::from(ms) * NS_PER_MS;
    }

    /// Draws frames until the app wants no more, and returns the last scene. It does not wait for a
    /// timer or a sleeping ticker: [`advance_ms`](Self::advance_ms) to it.
    ///
    /// # Panics
    ///
    /// When the app still wants frames after [`MAX_SETTLE_FRAMES`].
    pub fn settle(&mut self) -> &Scene {
        self.settle_within(MAX_SETTLE_FRAMES)
    }

    /// [`settle`](Self::settle) with your own limit, for a long animation.
    ///
    /// # Panics
    ///
    /// When the app still wants frames after `max_frames`.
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

    /// The fake clock, in ns.
    pub fn now_ns(&self) -> i64 {
        self.now_ns
    }

    /// The last scene drawn.
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// The app itself, for what the harness lacks.
    pub fn app(&self) -> &App {
        &self.app
    }

    /// The app itself, for what the harness lacks, such as raw events and host settings.
    pub fn app_mut(&mut self) -> &mut App {
        &mut self.app
    }

    /// Closes the window as a desktop does: [`Env::foreground`](framebind_core::Env::foreground)
    /// turns false, then the handlers of [`on_window_close`](framebind_core::on_window_close) run
    /// and their holds are waited for, up to
    /// [`MAX_CLOSE_WAIT_MS`](framebind_core::MAX_CLOSE_WAIT_MS). The app stays, for the test to
    /// look at what it saved.
    pub fn close_window(&mut self) {
        self.app.set_foreground(false);
        self.app.window_closes();
    }

    /// Runs `f` in the app's runtime, then flushes what it changed.
    pub fn update<R>(&mut self, f: impl FnOnce() -> R) -> R {
        self.app.update(f)
    }

    /// Draws at the current time and hands the old scene back to the app, as a host does.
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
