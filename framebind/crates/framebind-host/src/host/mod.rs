//! The platform-free core of the UI-thread host: the app, fed with the platform's input, and
//! the render thread it hands frames to. A platform host holds one, with what only that
//! platform has (Android's: the accessibility adapter, the dead keys and the platform flings).
//!
//! Everything from the platform arrives here as plain numbers and is checked before it reaches
//! the app: the platform shell is untrusted input.

use std::collections::VecDeque;
use std::ops::RangeInclusive;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;
use std::time::{Duration, Instant};

use framebind_core::plugin::NativeSide;
use framebind_core::{
    App, BackEdge, BackEvent, Density, Edges, ElementId, FrameOutput, ImeEdit, PlatformRequest,
    PointerEvent, PointerKind, PointerPhase, Rgba,
};
use framebind_core::{Locale, SystemAccent, WindowFrame};
use framebind_render::backend::{FramePacket, RenderBackend};
use framebind_render::geometry::Size;
use framebind_render::renderer_config::RendererConfig;
use framebind_render::report::FrameReport;
use framebind_text::unwind::drop_panic_payload;
use framebind_text::{FontCollection, TextPainter};
use zeroize::{Zeroize, Zeroizing};

use crate::app_config::AppConfig;
use crate::plugin_halves::{HALF_KEEP_ALIVE_MS, Halves, ShellPlugins};
use crate::plugin_native::QueueNative;
use crate::render_thread::{FrameProgress, RenderThread, Wake};
use crate::statistics::StatsWindow;
use crate::utf16;
use event_time::fling_release_time;
pub use event_time::touch_time;
pub use key_input::TypingField;
use touch_input::ObscuredFilter;
pub use touch_input::PointerSample;

mod autofill;
mod background;
mod capture;
mod desktop_input;
pub mod event_time;
mod hover_input;
pub mod init;
mod key_input;
mod lost_frame;
mod new_surface;
mod pictures;
mod plugins;
mod return_check;
pub mod touch_input;
pub mod viewport;

/// `MotionEvent` action codes (`getActionMasked`).
pub const ACTION_DOWN: i32 = 0;
pub const ACTION_UP: i32 = 1;
pub const ACTION_MOVE: i32 = 2;
pub const ACTION_CANCEL: i32 = 3;
pub const ACTION_POINTER_DOWN: i32 = 5;
pub const ACTION_POINTER_UP: i32 = 6;

/// `MotionEvent` tool types (`getToolType`).
pub const TOOL_TYPE_FINGER: i32 = 1;
pub const TOOL_TYPE_STYLUS: i32 = 2;
pub const TOOL_TYPE_MOUSE: i32 = 3;
pub const TOOL_TYPE_ERASER: i32 = 4;

/// Back event kinds from `HostActivity` (its `BACK_*` constants): `OnBackAnimationCallback`'s
/// `onBackStarted`, `onBackProgressed`, `onBackCancelled` and `onBackInvoked` (API 34 and
/// later); API 33's `OnBackInvokedCallback` and API 30–32's `onBackPressed` send Invoked only.
/// These and `EDGE_NONE` are checked on both sides against one shared list,
/// `android/host/src/test/resources/request-and-back-codes.txt`.
pub const BACK_STARTED: i32 = 0;
pub const BACK_PROGRESS: i32 = 1;
pub const BACK_CANCELLED: i32 = 2;
pub const BACK_INVOKED: i32 = 3;

/// `BackEvent.getSwipeEdge()` values. `EDGE_NONE` (API 36: predictive back from 3-button
/// navigation) and any value not listed here are neutral: no side, so no sideways shift.
pub const EDGE_LEFT: i32 = 0;
pub const EDGE_RIGHT: i32 = 1;
pub const EDGE_NONE: i32 = 2;

/// `ComponentCallbacks2` trim levels (`onTrimMemory`).
pub const TRIM_MEMORY_RUNNING_LOW: i32 = 10;
pub const TRIM_MEMORY_RUNNING_CRITICAL: i32 = 15;
pub const TRIM_MEMORY_UI_HIDDEN: i32 = 20;
pub const TRIM_MEMORY_BACKGROUND: i32 = 40;

/// Android's largest pointer id (`MotionEvent` ids are 0..=31).
const MAX_POINTER_ID: u32 = 31;
/// Densities outside this are not from a real screen (Android's run from 0.75 to about 4).
/// `framebind-apple` checks a display scale against the same range before it calls
/// `HostCore::config` (`SCALE_RANGE` in its `host.rs`).
const DENSITY_RANGE: RangeInclusive<f32> = 0.25..=16.0;
/// Font weight adjustments (`Configuration.fontWeightAdjustment`; bold text is +300) a weight
/// can take: any wider one moves every weight in 1..=1000 to an end. Others are garbage, such as
/// `FONT_WEIGHT_ADJUSTMENT_UNDEFINED` (`Integer.MAX_VALUE`).
const FONT_WEIGHT_ADJUSTMENT_RANGE: RangeInclusive<i32> =
    -MAX_FONT_WEIGHT_ADJUSTMENT..=MAX_FONT_WEIGHT_ADJUSTMENT;
/// The largest size of a font weight adjustment, up or down: 999.
const MAX_FONT_WEIGHT_ADJUSTMENT: i32 = 999;
/// Window insets larger than this (physical px) are not from a real screen.
const MAX_INSET_PX: u32 = 1 << 16;
const STATS_PERIOD_NS: i64 = 1_000_000_000;
/// Room for the longest on-screen line, all three times at `u32::MAX` µs: 61 bytes (three
/// numbers of 10, `ui `, ` ms · render `, ` ms · gpu ` and ` ms`, the middle dot being two).
pub const STATS_LINE_BYTES: usize = 64;
/// How long frames keep coming only to look for a background font answer.
const FONTS_OWED_MAX_NS: i64 = 5_000_000_000;

/// Where the host writes frame statistics, error kinds and warning kinds.
pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// The one seam to a platform's accessibility adapter: what the core asks of it, and nothing
/// else. The adapter holds the tree it last gave the platform's screen reader and decides when a
/// change goes out.
pub trait AccessibilitySync {
    /// Hands the adapter the app's tree when it changed since the last one, after a frame or
    /// any call that reached the app. `now_ns` is the time on the frame clock, or `None` when
    /// no frame will come to send a change that waits.
    fn sync(&mut self, app: &mut App, density: f32, now_ns: Option<i64>);

    /// Hands the adapter the app's tree now, changed or not.
    fn update(&mut self, app: &mut App, density: f32);

    /// The trees built for the adapter so far (wrapping).
    fn trees_built(&self) -> u32;

    /// When a change the adapter holds back is due, on the frame clock, or `None`.
    fn deadline_ns(&self, app: &App) -> Option<i64>;

    /// Replaces the adapter, and the tree it holds, by a fresh one.
    fn forget_tree(&mut self);
}

/// An [`AccessibilitySync`] for a host with no accessibility adapter: it hands nothing to a
/// screen reader, builds no tree and has no deadline. The Linux host and the native Mac's library
/// use it, and the tests of this crate.
pub struct NoAccessibility;

impl AccessibilitySync for NoAccessibility {
    fn sync(&mut self, _app: &mut App, _density: f32, _now_ns: Option<i64>) {}

    fn update(&mut self, _app: &mut App, _density: f32) {}

    fn trees_built(&self) -> u32 {
        0
    }

    fn deadline_ns(&self, _app: &App) -> Option<i64> {
        None
    }

    fn forget_tree(&mut self) {}
}

/// A platform's held dead key, which the core's touch and back end before they reach the app:
/// the state sits with the platform, the text it stands in sits in the app.
pub trait AccentHold {
    /// Ends a held dead key and takes its accent out of the field while it still shows there.
    /// True when the field changed.
    fn drop_accent(&mut self, app: &mut App) -> bool;

    /// Ends a held dead key and keeps its accent as typed text. True when the field changed.
    fn settle_accent(&mut self, app: &mut App) -> bool;
}

/// A host with no dead keys: every call changes nothing. The Apple host uses it until it has a
/// keyboard, and the tests of this crate use it.
pub struct NoAccent;

impl AccentHold for NoAccent {
    fn drop_accent(&mut self, _app: &mut App) -> bool {
        false
    }

    fn settle_accent(&mut self, _app: &mut App) -> bool {
        false
    }
}

/// The state and the rules of the host that no platform changes: what Android's `Host` holds, less
/// the accessibility adapter, the dead keys and the platform flings.
pub struct HostCore {
    pub app: App,
    pub(crate) render: Option<RenderThread>,
    /// The frames handed over and presented, kept from one render thread (surface) to the next.
    pub progress: Arc<FrameProgress>,
    /// The last frame's clear colour, the page; `None` before the first frame. Whether the page
    /// is dark ([`HostCore::page_dark`]) is read from it.
    page_clear: Option<Rgba>,
    /// The app's page colour for each theme and density, for the time before a frame has drawn
    /// one ([`AppConfig::with_page_colors`]).
    page_colors: Option<fn(bool, Density) -> Rgba>,
    stats: StatsWindow,
    pub log: Log,
    /// The surface in physical px.
    size: Size,
    /// Physical px per dp (`DisplayMetrics.density`).
    pub density: f32,
    system_dark: bool,
    /// Whether the app should use less, as last forwarded to it (see [`HostCore::power_saving`]).
    pub(crate) power_saving: bool,
    /// Whether the user turned animations off, as last forwarded to it (see
    /// [`HostCore::reduce_motion`]).
    pub(crate) reduce_motion: bool,
    /// Whether the user asked for opaque surfaces, as last forwarded to the app (see
    /// [`HostCore::reduce_transparency`]).
    reduce_transparency: bool,
    /// The window's state, as last forwarded to the app (see [`HostCore::window_frame`]).
    window_frame: WindowFrame,
    /// Whether the user asked for stronger contrast, as last forwarded to the app (see
    /// [`HostCore::increase_contrast`]).
    increase_contrast: bool,
    /// Whether the app's window looks like the one the user works in, as last forwarded to the app
    /// (see [`HostCore::window_active`]); true at start, as the app's own value is.
    window_active: bool,
    /// Whether the app's window has the keyboard, as last forwarded to the app (see
    /// [`HostCore::window_focused`]); true at start, as the app's own value is.
    window_focused: bool,
    /// The capture of the screen, as last forwarded to the app (`capture.rs`).
    capture: capture::Capture,
    /// How close together the app sets its controls, as last forwarded to it (see
    /// [`HostCore::control_density`]).
    control_density: Density,
    /// The locale last forwarded to the app (see [`HostCore::locale`]); at start the one the
    /// app was built with.
    locale: Locale,
    /// The accent last forwarded to the app (see [`HostCore::system_accent`]); at start the one
    /// the app was built with.
    system_accent: Option<SystemAccent>,
    /// Whether the app takes input while shown, as last forwarded to it (see
    /// [`HostCore::active`]); true at start, as the app's own value is.
    active: bool,
    /// System bar insets in physical px: left, top, right, bottom.
    pub(crate) insets: [u32; 4],
    /// The soft keyboard's height in physical px, 0 while none is shown (see
    /// [`HostCore::keyboard_inset`]).
    keyboard_px: u32,
    /// The app asked for a frame (a pointer event, or the previous frame wanted another), so
    /// the next frame is drawn whatever the statistics do. A frame that calls a sleeping
    /// ticker has no such flag and counts the same ([`App::ticker_wake_due`]).
    pub frame_due: bool,
    stats_start_ns: Option<i64>,
    /// Whether the once-a-second `frames=` line is logged (`statistics::frame_stats_logged`).
    log_frame_stats: bool,
    /// What the app asked of the renderer (the lab property merged in, when it allows that);
    /// each new backend gets it.
    renderer: RendererConfig,
    /// When the on-screen statistics line last changed.
    shown_stats_ns: Option<i64>,
    /// How long the UI thread took to build the last frame handed over.
    pub(crate) last_ui: Option<Duration>,
    /// The user's font scale (`Configuration.fontScale`), as last forwarded to the app.
    font_scale: f32,
    /// The user's font weight adjustment (`Configuration.fontWeightAdjustment`), as last
    /// forwarded to the app.
    font_weight_adjustment: i32,
    /// The latest pointer event time in ns (see [`touch_time`]).
    pub last_touch_ns: i64,
    /// The time of the last frame asked for, in ns on the frame clock.
    pub last_frame_ns: i64,
    /// The time of the finger `Up` handled since the last frame, 0 without one: the first fling
    /// start taken before the next frame counts from it and clears it ([`fling_release_time`]).
    release_ns: i64,
    /// Whether emoji draw in color, as last told to the app (unknown until one is drawn).
    pub color_emoji: Option<bool>,
    /// Platform requests taken from the app and not yet handed to the platform side, oldest first.
    requests: VecDeque<PlatformRequest>,
    /// The frame time since which a background font answer has been owed (see
    /// [`HostCore::frame`]), and whether that wait was logged as too long.
    fonts_owed_since: Option<i64>,
    fonts_owed_logged: bool,
    /// The app's plugin native side: the queue the host's pump thread takes calls from. Closed
    /// when the host drops.
    plugins: Arc<QueueNative>,
    /// The router to the platform halves written in Rust, when it is the app's native side
    /// (see [`HostCore::with_shell_plugins`]). Closed when the host drops, after the queue.
    pub(crate) halves: Option<Arc<Halves>>,
    /// The app moved to the background and was wiped: no frame is drawn and no deadline is
    /// reported until it returns (see [`HostCore::foreground`]).
    in_background: bool,
    /// The app keeps its text through the background ([`AppConfig::keep_text_in_background`]):
    /// no text wipe, no text purge and no frame block; its pictures still go.
    keep_text_in_background: bool,
    /// The app keeps its pictures' encoded bytes through the background (the move's
    /// [`App::release_pictures`]; [`AppConfig::keep_pictures_in_background`]).
    keep_pictures_in_background: bool,
    /// The app's wake hook ([`HostCore::set_wake`]), which each render thread gets too.
    wake: Option<Wake>,
    /// [`HostCore::close_plugins`] ran.
    plugins_closed: bool,
    /// A lock's purge waits for its frame, its request taken by the text-kept move.
    lock_purge_owed: bool,
    /// Whether a new surface's newest picture is drawn again ([`HostCore::draw_again_on_new_surfaces`]).
    draws_again: bool,
    /// The attached surface while it counts as new (`new_surface.rs`).
    new_surface: Option<new_surface::NewSurface>,
    /// The full repaints after a return to the screen (`return_check.rs`); `None` when none is owed.
    return_check: Option<return_check::ReturnCheck>,
    /// The frame after one in which the app's code panicked (`lost_frame.rs`).
    retry: lost_frame::Retry,
    /// Drops obscured touches unless the app accepts them ([`AppConfig::accept_obscured_touches`]).
    obscured: ObscuredFilter,
    /// The same for the buttons of a mouse other than the primary one, each in a place of its own
    /// ([`HostCore::mouse_button`]).
    obscured_buttons: ObscuredFilter,
    /// Every pointer event given to the app, in order.
    #[cfg(test)]
    pub(crate) sent: Vec<PointerEvent>,
}

/// Makes the wake of `queue` the wake hook of `app` and of the router to its platform halves, and returns it.
fn wake_with_queue(app: &mut App, queue: &Arc<QueueNative>, halves: Option<&Halves>) -> Wake {
    let queue = Arc::clone(queue);
    let wake: Wake = Arc::new(move || queue.wake());
    if let Some(halves) = halves {
        halves.set_wake(Arc::clone(&wake));
    }
    app.set_wake(Arc::clone(&wake));
    wake
}

/// Wipes the text of an edit that goes to no field: it may be a password.
fn wipe_edit(edit: ImeEdit) {
    if let ImeEdit::Commit { mut text, .. } | ImeEdit::Compose { mut text, .. } = edit {
        text.zeroize();
    }
}

impl HostCore {
    /// A host running `config`'s app, which is built here, with `fonts`: as
    /// [`HostCore::with_shell_plugins`] with [`ShellPlugins::Queue`].
    ///
    /// The app's plugin calls go to an [`QueueNative`] queue from here on, those of a channel
    /// with a platform half ([`AppConfig::platform_half`]) excepted. What its root view started
    /// while it was built, before the queue was set, is sent here: its listeners first, then
    /// its calls, which the bridge held until now.
    pub fn new(fonts: FontCollection, log: Log, config: AppConfig) -> HostCore {
        HostCore::with_shell_plugins(fonts, log, config, ShellPlugins::Queue)
    }

    /// A host running `config`'s app, which is built here, with `fonts`, whose channels with
    /// no platform half go where `shell` says.
    ///
    /// With [`ShellPlugins::Queue`] and no half registered, the [`QueueNative`] queue is the
    /// app's native side and its wake the app's wake hook, as before platform halves existed.
    /// Otherwise a router is: each registered half's channel goes to that half
    /// ([`AppConfig::platform_half`]; refusals and the count logged as fixed lines, nothing for
    /// an app that registered none), every other channel to the queue with `Queue`, or nowhere with [`ShellPlugins::None`] (a call
    /// answered `Missing` at once); the wake stays the queue's with `Queue`, and is none with
    /// `None` until the shell sets one ([`HostCore::set_wake`]). Either way the calls the root
    /// view's build held are sent here, in call order.
    pub fn with_shell_plugins(
        fonts: FontCollection,
        log: Log,
        config: AppConfig,
        shell: ShellPlugins,
    ) -> HostCore {
        let mut config = config;
        let registered = config.take_platform_halves();
        let renderer = config.renderer();
        let keep_text_in_background = config.keeps_text_in_background();
        let keep_pictures_in_background = config.keeps_pictures_in_background();
        let obscured = ObscuredFilter::new(config.accepts_obscured_touches());
        let obscured_buttons = ObscuredFilter::new(config.accepts_obscured_touches());
        let page_colors = config.page_colors();
        let capture = capture::Capture::new(config.hides_in_capture());
        let (locale, system_accent) = config.start_env();
        let mut app = config.build(TextPainter::with_collection(fonts));
        app.set_keep_pictures_in_background(keep_pictures_in_background);
        app.set_first_draws_bounded(true);
        let plugins = QueueNative::new(app.plugin_bridge());
        let halves = if shell == ShellPlugins::Queue
            && registered.halves.is_empty()
            && registered.past_bound == 0
        {
            app.plugin_bridge()
                .set_native(Arc::clone(&plugins) as Arc<dyn NativeSide>);
            None
        } else {
            let queue = (shell == ShellPlugins::Queue).then(|| Arc::clone(&plugins));
            let keep_alive = Duration::from_millis(u64::from(HALF_KEEP_ALIVE_MS));
            let halves = Arc::new(Halves::new(
                app.plugin_bridge(),
                queue,
                registered,
                &log,
                keep_alive,
            ));
            app.plugin_bridge()
                .set_native(Arc::clone(&halves) as Arc<dyn NativeSide>);
            Some(halves)
        };
        let queue = (shell == ShellPlugins::Queue).then_some(&plugins);
        let app_wake = queue.map(|queue| wake_with_queue(&mut app, queue, halves.as_deref()));
        HostCore {
            app,
            render: None,
            progress: Arc::default(),
            page_clear: None,
            page_colors,
            stats: StatsWindow::default(),
            log,
            size: Size { w: 0, h: 0 },
            density: 1.0,
            system_dark: false,
            power_saving: false,
            reduce_motion: false,
            reduce_transparency: false,
            window_frame: WindowFrame::default(),
            increase_contrast: false,
            window_active: true,
            window_focused: true,
            capture,
            control_density: Density::Touch,
            locale,
            system_accent,
            active: true,
            insets: [0; 4],
            keyboard_px: 0,
            frame_due: false,
            stats_start_ns: None,
            log_frame_stats: crate::statistics::frame_stats_logged(cfg!(debug_assertions), b""),
            renderer,
            shown_stats_ns: None,
            last_ui: None,
            font_scale: 1.0,
            font_weight_adjustment: 0,
            last_touch_ns: 0,
            last_frame_ns: 0,
            release_ns: 0,
            color_emoji: None,
            requests: VecDeque::new(),
            fonts_owed_since: None,
            fonts_owed_logged: false,
            plugins,
            halves,
            in_background: false,
            keep_text_in_background,
            keep_pictures_in_background,
            wake: app_wake,
            plugins_closed: false,
            lock_purge_owed: false,
            draws_again: false,
            new_surface: None,
            return_check: None,
            retry: lost_frame::Retry::No,
            obscured,
            obscured_buttons,
            #[cfg(test)]
            sent: Vec::new(),
        }
    }

    /// Turns the once-a-second `frames=` log line on or off. A new host logs it only in a build
    /// with debug assertions; the platform side sets it once, when it creates the host.
    pub fn set_frame_stats_logged(&mut self, on: bool) {
        self.log_frame_stats = on;
    }

    /// What the app asked of the renderer, for each backend this host's surface makes.
    pub fn renderer_config(&self) -> RendererConfig {
        self.renderer
    }

    /// Runs the plugin replies and events, then the `ui_channel` values, waiting for the UI
    /// thread (which the platform side posts when a reply or event says one waits, and after
    /// each wait of the pump thread, the wake included). A frame does this first too, but
    /// without a surface, or in the background, no frame comes. True when one ran, so a frame
    /// is wanted.
    ///
    /// # Panics
    ///
    /// Re-raises the first panic of a callback, listener or `on_value`, after the others ran
    /// (see [`App::deliver_plugin`]).
    pub fn deliver_plugin(&mut self) -> bool {
        self.clear_owed_wake();
        let failed = self.hand_over_failed_pictures();
        let ran = self.app.deliver_plugin() || failed;
        self.frame_due |= ran;
        ran
    }

    /// Sets the wake hook of the app ([`App::set_wake`]: `ui_channel` values, `spawn` results,
    /// pictures) and of the platform halves' replies and events, replacing the queue's or any
    /// earlier one. A shell's hook arranges one [`HostCore::deliver_plugin`] on the UI thread
    /// soon, from any thread, without calling into the host; [`App::set_wake`] states its
    /// whole contract. When a wake is already owed (a reply, or a `Missing` answered before
    /// any hook was set), the hook is called once at once.
    pub fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        if let Some(halves) = &self.halves {
            halves.set_wake(Arc::clone(&wake));
        }
        if let Some(render) = &self.render {
            render.set_wake(Some(Arc::clone(&wake)));
        }
        self.app.set_wake(Arc::clone(&wake));
        self.wake = Some(wake);
    }

    /// Starts drawing to a new surface with `backend` (created at `size`).
    pub fn attach(&mut self, backend: Box<dyn RenderBackend>, size: Size) {
        self.detach();
        self.size = size;
        self.apply_viewport();
        // A new surface starts blank, so everything is painted again even when nothing changed.
        self.app.repaint_all();
        // The new backend's atlas texture starts empty.
        self.app.text_painter_mut().reupload_all();
        // And it holds no picture: each decodes again when next drawn.
        self.app.images_lost();
        let log = Arc::clone(&self.log);
        let render = RenderThread::spawn_with_progress(
            backend,
            Box::new(move |line| log(line)),
            Arc::clone(&self.progress),
        );
        render.set_wake(self.wake.clone());
        self.render = Some(render);
        self.new_surface = self.draws_again.then(new_surface::NewSurface::default);
    }

    pub fn resize(&mut self, size: Size) {
        if size == self.size {
            return;
        }
        self.size = size;
        if let Some(render) = &self.render {
            render.resize(size);
        }
        self.apply_viewport();
    }

    /// The number of the last frame handed to the renderer (see [`FrameProgress`]); 0 before
    /// any. The numbers go on across surfaces.
    pub fn submitted_frames(&self) -> u64 {
        self.progress.submitted()
    }

    /// The number of the newest frame presented, so a frame numbered at most this is on
    /// screen or was replaced by one that is. `u64::MAX` while there is no renderer or it
    /// stopped drawing: no frame will come, so nothing should wait for one.
    pub fn presented_frames(&self) -> u64 {
        if self.render.as_ref().is_some_and(RenderThread::is_drawing) {
            self.progress.presented()
        } else {
            u64::MAX
        }
    }

    /// Whether the page under the system bars is dark, from the last frame's background (the
    /// app's own theme choice included), so the bar icons can be made light; the system's dark
    /// setting before the first frame.
    pub fn page_dark(&self) -> bool {
        self.page_clear.map_or(self.system_dark, is_dark)
    }

    /// The colour of the page for the dark or light theme, for a platform to colour the surface
    /// before a frame covers it (the Apple host's layer at start and behind a resize). The last
    /// frame's own clear colour when that frame was of this theme, so it follows the look the app
    /// has installed and the theme it chose; otherwise what the app gave to
    /// [`AppConfig::with_page_colors`] for this theme and the density last set
    /// ([`HostCore::control_density`]), and white or black (the colour a root with no
    /// background draws) when it gave nothing.
    pub fn page_color(&self, dark: bool) -> Rgba {
        if let Some(drawn) = self.page_clear.filter(|&clear| is_dark(clear) == dark) {
            return drawn;
        }
        match self.page_colors {
            Some(page_colors) => page_colors(dark, self.control_density),
            None if dark => DEFAULT_PAGE_DARK,
            None => DEFAULT_PAGE_LIGHT,
        }
    }

    /// Stops the render thread; returns once the backend has been dropped.
    pub fn detach(&mut self) {
        if let Some(render) = self.render.take() {
            render.stop();
        }
        self.return_check = None;
        self.new_surface = None;
        self.reset_stats();
    }

    /// The display density, the user's font scale and font weight adjustment (bold text), and
    /// the system's dark setting. A density that is not finite or out of range is ignored (the
    /// last good one stays). Returns true when something changed.
    ///
    /// A font scale that is not finite or not positive is ignored too; the app clamps the
    /// others to the range it supports. A font weight adjustment past what a weight can take
    /// (`FONT_WEIGHT_ADJUSTMENT_RANGE`) counts as none, and is logged as
    /// `warning=BadFontWeightAdjustment`, without its value.
    ///
    /// `on_density` runs when the density changed, after the viewport, the insets and the
    /// keyboard's inset and before the font and dark settings, with the app and the new density:
    /// the platform's step for state it keeps in px (Android's flings).
    pub fn config(
        &mut self,
        density: f32,
        font_scale: f32,
        font_weight_adjustment: i32,
        dark: bool,
        on_density: impl FnOnce(&mut App, f32),
    ) -> bool {
        let mut changed = false;
        if DENSITY_RANGE.contains(&density) && density != self.density {
            self.density = density;
            self.apply_viewport();
            self.apply_insets();
            self.apply_keyboard_inset();
            on_density(&mut self.app, density);
            changed = true;
        }
        if font_scale.is_finite() && font_scale > 0.0 && font_scale != self.font_scale {
            self.font_scale = font_scale;
            self.app.set_font_scale(font_scale);
            changed = true;
        }
        let font_weight_adjustment =
            if FONT_WEIGHT_ADJUSTMENT_RANGE.contains(&font_weight_adjustment) {
                font_weight_adjustment
            } else {
                (self.log)("warning=BadFontWeightAdjustment");
                0
            };
        if font_weight_adjustment != self.font_weight_adjustment {
            self.font_weight_adjustment = font_weight_adjustment;
            self.app.set_font_weight_adjustment(font_weight_adjustment);
            changed = true;
        }
        if dark != self.system_dark {
            self.system_dark = dark;
            self.app.set_system_dark(dark);
            changed = true;
        }
        changed
    }

    /// System bar insets in physical px. Negative values become 0, huge ones are capped.
    /// Returns true when they changed.
    pub fn insets(&mut self, left: i32, top: i32, right: i32, bottom: i32) -> bool {
        let px = |v: i32| u32::try_from(v).unwrap_or(0).min(MAX_INSET_PX);
        let insets = [px(left), px(top), px(right), px(bottom)];
        if insets == self.insets {
            return false;
        }
        self.insets = insets;
        self.apply_insets();
        true
    }

    /// The height the soft keyboard covers at the window's bottom edge, in physical px (0 while
    /// none is shown), held as [`HostCore::insets`] holds a side: negative values become 0, huge
    /// ones are capped. The app reads it in dp as `Env::keyboard_inset`; the safe area is
    /// [`HostCore::insets`]'s to set. Returns true when it changed.
    pub fn keyboard_inset(&mut self, px: i32) -> bool {
        let px = u32::try_from(px).unwrap_or(0).min(MAX_INSET_PX);
        if px == self.keyboard_px {
            return false;
        }
        self.keyboard_px = px;
        self.apply_keyboard_inset();
        true
    }

    /// Handles one pointer of a platform touch event (see [`PointerSample`]). Returns true when a
    /// frame is wanted. Unless the app accepts them, a fully obscured touch is dropped first
    /// (`ObscuredFilter::judge`). `accent` is the platform's held dead key, if it has one.
    pub fn touch(&mut self, sample: PointerSample, accent: &mut impl AccentHold) -> bool {
        let PointerSample {
            action,
            pointer,
            tool_type,
            x,
            y,
            time_ns,
            flags,
        } = sample;
        let Some(id) = u32::try_from(pointer)
            .ok()
            .filter(|&id| id <= MAX_POINTER_ID)
        else {
            return false;
        };
        let time_ns = touch_time(self.last_touch_ns, time_ns);
        self.last_touch_ns = time_ns;
        if let Some(wanted) = self.refuse_obscured(action, id, flags, time_ns) {
            return wanted;
        }
        self.release_ns = if matches!(action, ACTION_UP | ACTION_POINTER_UP) {
            time_ns
        } else {
            0
        };
        let finite = x.is_finite() && y.is_finite();
        let phase = match action {
            ACTION_CANCEL => PointerPhase::Cancel,
            // An `Up` always goes through so the press ends; the app taps only on a finite one.
            ACTION_UP | ACTION_POINTER_UP => PointerPhase::Up,
            _ if !finite => return false,
            ACTION_DOWN | ACTION_POINTER_DOWN => PointerPhase::Down,
            ACTION_MOVE => PointerPhase::Move,
            _ => return false,
        };
        let mut wanted = false;
        if matches!(action, ACTION_DOWN | ACTION_POINTER_DOWN) {
            // A touch may move the caret or the focus: a held accent goes.
            wanted |= accent.drop_accent(&mut self.app);
        } else if action == ACTION_CANCEL {
            // The system took the touch, or the window lost the focus (the notification
            // shade, another app): the accent stays as typed, no longer held.
            wanted |= accent.settle_accent(&mut self.app);
        }
        if action == ACTION_DOWN {
            // The first finger of a new gesture: whatever the last gesture left pressed (its
            // Up or Cancel was lost, maybe under another pointer id) ends first, so it can
            // never block this one.
            wanted |= self.pointer(PointerEvent::cancel(time_ns));
        }
        // `ACTION_CANCEL` takes every touch (the system took the gesture, or the window lost
        // the focus), so every pointer's gesture ends, not only the one it names.
        let event = if action == ACTION_CANCEL {
            PointerEvent::cancel(time_ns)
        } else {
            PointerEvent::touch(phase, id, x, y, time_ns).with_kind(pointer_kind(tool_type))
        };
        wanted |= self.pointer(event);
        self.frame_due |= wanted;
        wanted
    }

    /// One back event: `kind` is a `BACK_*` constant, `fraction` the gesture's progress
    /// (`BackEvent.getProgress`, read for `BACK_PROGRESS` only) and `edge` where it started
    /// (`getSwipeEdge()`, an `EDGE_*` constant, read for `BACK_STARTED` only). Returns whether
    /// the app handled it; false means the platform's default (the app leaves). An unknown
    /// kind, or a progress that is not finite, is dropped (false); a progress outside 0..=1 is
    /// clamped.
    ///
    /// A start or a back cancels the touch in progress first: the system took the gesture,
    /// and a press left on a screen that is going would tap it on the `Up`.
    pub fn back(
        &mut self,
        kind: i32,
        fraction: f32,
        edge: i32,
        accent: &mut impl AccentHold,
    ) -> bool {
        let Some(event) = back_event(kind, fraction, edge) else {
            return false;
        };
        if matches!(event, BackEvent::Started { .. } | BackEvent::Invoked) {
            let time_ns = self.last_touch_ns;
            self.frame_due |= self.pointer(PointerEvent::cancel(time_ns));
            self.frame_due |= accent.drop_accent(&mut self.app);
        }
        let handled = self.app.back(event);
        self.frame_due |= handled;
        handled
    }

    /// Whether a back now would be handled by the app (a screen to pop). `HostActivity` reads
    /// it after every call into the host and registers its back callback only while it is
    /// true, so a back on the root screen goes straight to the platform.
    pub fn can_go_back(&self) -> bool {
        self.app.can_go_back()
    }

    /// One keyboard edit, decoded and checked by the platform. Returns true when a frame is
    /// wanted (a field took it).
    pub fn ime_edit(&mut self, edit: ImeEdit) -> bool {
        let wanted = self.app.ime_edit(edit);
        self.frame_due |= wanted;
        wanted
    }

    /// One of several edits that belong together, for the field `field`
    /// ([`HostCore::focused_element`] before the first of them). Each edit runs the app's own
    /// code, which can move the focus, into a secret field too: once `field` has lost it, the edit
    /// is dropped and its text wiped. Returns true when a frame is wanted.
    pub fn ime_edit_in(&mut self, field: Option<ElementId>, edit: ImeEdit) -> bool {
        if self.focused_element() == field {
            return self.ime_edit(edit);
        }
        wipe_edit(edit);
        false
    }

    /// `edit`, a commit or a compose, in place of `range` (UTF-16 units), or of the composition or
    /// the selection with `None`, as one batch in the field that has the focus now
    /// ([`HostCore::ime_edit_in`]). A commit and a compose replace the composition when there is
    /// one, so a composition other than `range` ends first and keeps its text. `select` then
    /// selects a part of the text composed, counted from its start. Returns true when a frame is
    /// wanted.
    ///
    /// # Panics
    ///
    /// Re-raises the first panic of the app's own code, with the batch closed and a text that did
    /// not go in wiped: a host whose boundary catches the panic goes on with this app.
    pub fn ime_replace(
        &mut self,
        range: Option<(usize, usize)>,
        edit: ImeEdit,
        select: Option<(usize, usize)>,
    ) -> bool {
        let field = self.focused_element();
        let mut edit = Some(edit);
        let steps = catch_unwind(AssertUnwindSafe(|| {
            self.replace_steps(field, range, &mut edit, select)
        }));
        if let Some(edit) = edit {
            wipe_edit(edit);
        }
        let ended = catch_unwind(AssertUnwindSafe(|| {
            self.ime_edit_in(field, ImeEdit::EndBatch)
        }));
        match (steps, ended) {
            (Ok(wanted), Ok(ended)) => wanted | ended,
            (Ok(_), Err(panic)) => resume_unwind(panic),
            (Err(panic), ended) => {
                if let Err(later) = ended {
                    drop_panic_payload(later);
                }
                resume_unwind(panic)
            }
        }
    }

    /// The steps of [`HostCore::ime_replace`] up to the batch's end, in `field`. `edit` is taken
    /// when its turn comes, so one that a panic kept out is still there.
    fn replace_steps(
        &mut self,
        field: Option<ElementId>,
        range: Option<(usize, usize)>,
        edit: &mut Option<ImeEdit>,
        select: Option<(usize, usize)>,
    ) -> bool {
        let composing = self.composing_range();
        let mut wanted = self.ime_edit(ImeEdit::BeginBatch);
        if let Some((start, end)) = range.filter(|&range| Some(range) != composing) {
            if composing.is_some() {
                wanted |= self.ime_edit_in(field, ImeEdit::FinishComposing);
            }
            wanted |= self.ime_edit_in(field, ImeEdit::SetSelection { start, end });
        }
        if let Some(edit) = edit.take() {
            wanted |= self.ime_edit_in(field, edit);
        }
        if let (Some((from, to)), Some((at, _))) = (select, self.composing_range()) {
            let (start, end) = (at.saturating_add(from), at.saturating_add(to));
            wanted |= self.ime_edit_in(field, ImeEdit::SetSelection { start, end });
        }
        wanted
    }

    /// The focused field's composing range in UTF-16 units.
    fn composing_range(&self) -> Option<(usize, usize)> {
        let (selection, _) = self.app.ime_selection()?;
        selection.composing
    }

    /// The clipboard's text, after a Paste request. Text that is too long or
    /// not valid UTF-16 changes nothing. True when the focused field took it.
    pub fn paste(&mut self, text: &[u16]) -> bool {
        // It may be a password pasted into a secret field: wiped after a panic of app code too.
        let Some(text) = utf16::decode_utf16(text).map(Zeroizing::new) else {
            return false;
        };
        let wanted = self.app.paste(&text);
        self.frame_due |= wanted;
        wanted
    }

    /// The clipboard took the Copy request with `serial`; a cut's text goes
    /// now (see [`framebind_core::clipboard_cut`]). A negative serial changes nothing. True when a
    /// field changed.
    pub fn copied(&mut self, serial: i64) -> bool {
        let Ok(serial) = u64::try_from(serial) else {
            return false;
        };
        let wanted = self.app.confirm_copy(serial);
        self.frame_due |= wanted;
        wanted
    }

    /// The oldest platform request the platform has not had yet, or `None`, with the time of
    /// the finger `Up` that started it when it is a fling start. `HostActivity` drains them
    /// after every call into the host, a frame included (a clipboard clear comes from a
    /// timer).
    ///
    /// A fling start carries the time of the finger `Up` handled since the last frame, when it
    /// passes `fling_release_time`'s check, else 0; any other request carries 0. The first
    /// fling start after an `Up` takes its time; a second one before the next `Up` carries 0.
    pub fn next_request(&mut self) -> Option<(PlatformRequest, i64)> {
        self.requests.extend(self.app.take_requests());
        let request = self.requests.pop_front()?;
        let mut up_ns = 0;
        if matches!(request, PlatformRequest::FlingStart { .. }) {
            up_ns = fling_release_time(self.release_ns, self.last_frame_ns);
            // One `Up` starts one fling from its time; a later start counts from the clock.
            self.release_ns = 0;
        }
        Some((request, up_ns))
    }

    /// Whether the app is in the foreground (`onStart` true, `onStop` false). Going to the
    /// background masks a revealed password again, then wipes what the app has shown.
    ///
    /// The mask reaches TalkBack now, not at the next paint, which may never come (the
    /// surface goes after `onStop`): with a surface, one frame is drawn at once (the time of the
    /// last one, so nothing animates on), which hands the tree over; if it did not (no surface,
    /// or nothing to draw), the tree goes to the adapter anyway. Without one, the tree uses the
    /// last paint's boxes and the field's current state, which is masked by then. The flush
    /// after the move to the foreground raises its events.
    ///
    /// Then, unless the app keeps its text ([`AppConfig::keep_text_in_background`]):
    /// [`App::wipe_text`]; [`App::release_pictures`], keeping the pictures' encoded bytes when
    /// the app keeps its pictures ([`AppConfig::keep_pictures_in_background`]); the
    /// accessibility adapter replaced by a fresh one, accessibility still on; the render
    /// thread's spare scenes dropped and one purge sent to it, with the atlas clear the wipe
    /// queued and the picture releases, [`MAX_PURGE_PRESENTS`] presents of the masked frame and
    /// nothing kept; and from then until the return, [`HostCore::frame`] draws nothing and
    /// [`HostCore::next_deadline_ns`] reports no deadline. In that default, a second `false`
    /// before a `true` does nothing.
    ///
    /// An app that keeps its text keeps its caches, its scenes and its frames, and its pictures
    /// still go: [`App::release_pictures`] as above, and, when that queued a release, one purge
    /// that carries the releases, presents nothing and keeps the last scene. There each `false`
    /// runs the masked frame's step and the release again.
    ///
    /// On the return the next frame lays the text out again and decodes the pictures on screen
    /// again; a purge a wipe asked for in the background is not sent, as nothing was drawn
    /// since the background's purge.
    ///
    /// # Panics
    ///
    /// Re-raises the first panic of app code the move ran, after all of the above: a panic skips no
    /// step but its own.
    ///
    /// [`MAX_PURGE_PRESENTS`]: framebind_render::backend::MAX_PURGE_PRESENTS
    pub fn foreground(&mut self, foreground: bool, accessibility: &mut impl AccessibilitySync) {
        if foreground {
            self.leave_background();
            self.app.set_foreground(true);
            return;
        }
        if self.in_background {
            return;
        }
        let masked = self.mask_for_background(accessibility);
        if self.keep_text_in_background {
            self.release_pictures_for_background();
        } else {
            self.wipe_for_background(accessibility);
        }
        if let Err(panic) = masked {
            resume_unwind(panic);
        }
    }

    /// Whether the app should use less ([`Env::power_saving`](framebind_core::Env::power_saving)):
    /// true while the system's battery saver is on or the device is of a low-memory class
    /// (`PowerManager.isPowerSaveMode()` or `ActivityManager.isLowRamDevice()`, read by
    /// `HostActivity` at start, on each `onStart` and on each battery-saver change). Only a
    /// change reaches the app. Returns true when it changed, as [`HostCore::config`] does: the
    /// caller then schedules a frame, so what reads the value in a binding or a paint is
    /// redrawn (a stepped animation, which reads it untracked, picks it up at its next step;
    /// with nothing that reads it, the frame draws nothing).
    pub fn power_saving(&mut self, saving: bool) -> bool {
        if saving == self.power_saving {
            return false;
        }
        self.power_saving = saving;
        self.app.set_power_saving(saving);
        true
    }

    /// Whether the user turned animations off ([`Env::reduce_motion`](framebind_core::Env::reduce_motion)):
    /// true while the platform's animator duration scale is 0 (`Settings.Global.ANIMATOR_DURATION_SCALE`,
    /// which Android's "Remove animations" sets; read by `HostActivity` at start, on each
    /// `onStart` and on each change of the setting). Only a change reaches the app. Returns
    /// true when it changed, as [`HostCore::power_saving`] does: the caller then schedules a frame,
    /// so what reads the value in a binding or a paint is redrawn.
    pub fn reduce_motion(&mut self, reduce: bool) -> bool {
        if reduce == self.reduce_motion {
            return false;
        }
        self.reduce_motion = reduce;
        self.app.set_reduce_motion(reduce);
        true
    }

    /// How close together the app sets its controls ([`Env::density`](framebind_core::Env::density)):
    /// [`Density::Compact`] for a window used with a mouse or a trackpad, [`Density::Touch`] for
    /// fingers. Not the display density that [`HostCore::density`] returns. Only a change reaches
    /// the app. Returns true when it changed: the caller then schedules a frame, so what reads
    /// the value is laid out again.
    pub fn control_density(&mut self, density: Density) -> bool {
        if density == self.control_density {
            return false;
        }
        self.control_density = density;
        self.app.set_density(density);
        true
    }

    /// Whether the user asked the system for opaque surfaces
    /// ([`Env::reduce_transparency`](framebind_core::Env::reduce_transparency)). Only a change
    /// reaches the app. Returns true when it changed, as [`HostCore::power_saving`] does.
    pub fn reduce_transparency(&mut self, on: bool) -> bool {
        if on == self.reduce_transparency {
            return false;
        }
        self.reduce_transparency = on;
        self.app.set_reduce_transparency(on);
        true
    }

    /// The app's window as the desktop host sees it
    /// ([`Env::window_frame`](framebind_core::Env::window_frame)). Only a change reaches the app.
    /// Returns true when it changed, as [`HostCore::power_saving`] does.
    pub fn window_frame(&mut self, frame: WindowFrame) -> bool {
        if frame == self.window_frame {
            return false;
        }
        self.window_frame = frame;
        self.app.set_window_frame(frame);
        true
    }

    /// Whether the user asked the system for stronger contrast
    /// ([`Env::increase_contrast`](framebind_core::Env::increase_contrast)). Only a change
    /// reaches the app. Returns true when it changed, as [`HostCore::power_saving`] does.
    pub fn increase_contrast(&mut self, on: bool) -> bool {
        if on == self.increase_contrast {
            return false;
        }
        self.increase_contrast = on;
        self.app.set_increase_contrast(on);
        true
    }

    /// Whether the app's window looks like the one the user works in
    /// ([`Env::window_active`](framebind_core::Env::window_active)), on a desktop system that
    /// draws an inactive window apart: true at start, and always on a host that never calls this.
    /// It chooses how a look draws its surfaces and nothing else: whether the app takes input is
    /// [`HostCore::active`], whether it is shown [`HostCore::foreground`]. Only a change reaches
    /// the app. Returns true when it changed, as [`HostCore::power_saving`] does.
    pub fn window_active(&mut self, active: bool) -> bool {
        if active == self.window_active {
            return false;
        }
        self.window_active = active;
        self.app.set_window_active(active);
        true
    }

    /// Whether the app's window has the keyboard
    /// ([`Env::window_focused`](framebind_core::Env::window_focused)), on a desktop system that draws
    /// the controls of a window without it apart: true at start, and always on a host that never
    /// calls this. A look and a text field follow it in what they draw, and nothing else does:
    /// whether the app takes input is [`HostCore::active`]. Only a change reaches the app. Returns
    /// true when it changed, as [`HostCore::window_active`] does.
    pub fn window_focused(&mut self, focused: bool) -> bool {
        if focused == self.window_focused {
            return false;
        }
        self.window_focused = focused;
        self.app.set_window_focused(focused);
        true
    }

    /// The system's locale ([`Env::locale`](framebind_core::Env::locale)), checked by the
    /// caller with [`Locale::parse`], on each change; its start value goes in
    /// [`HostValues::with_locale`](framebind_core::HostValues::with_locale). Only a change
    /// reaches the app; the first call compares with the start value. Returns true when it
    /// changed, as [`HostCore::power_saving`] does.
    pub fn locale(&mut self, locale: Locale) -> bool {
        if self.locale == locale {
            return false;
        }
        self.locale = locale;
        self.app.set_locale(locale);
        true
    }

    /// The platform's accent colour
    /// ([`Env::system_accent`](framebind_core::Env::system_accent)), `None` when it has none,
    /// on each change; its start value goes in
    /// [`HostValues::with_system_accent`](framebind_core::HostValues::with_system_accent). Only
    /// a change reaches the app; the first call compares with the start value. Returns true
    /// when it changed, as [`HostCore::power_saving`] does.
    pub fn system_accent(&mut self, accent: Option<SystemAccent>) -> bool {
        if self.system_accent == accent {
            return false;
        }
        self.system_accent = accent;
        self.app.set_system_accent(accent);
        true
    }

    /// Whether the app takes input while shown ([`App::set_active`]): false while a system
    /// dialog covers it or the recent apps show, true again after (Android's `onPause` and
    /// `onResume`). [`HostCore::foreground`] stays the background's call. Only a change reaches
    /// the app. Returns true when it changed, as [`HostCore::power_saving`] does.
    pub fn active(&mut self, active: bool) -> bool {
        if active == self.active {
            return false;
        }
        self.active = active;
        self.app.set_active(active);
        true
    }

    /// The app, for a platform's own calls into it.
    pub fn app(&self) -> &App {
        &self.app
    }

    /// The app, mutably, for a platform's own calls into it.
    pub fn app_mut(&mut self) -> &mut App {
        &mut self.app
    }

    /// The app and the flag that a frame is due, for an adapter that sets the flag while it
    /// works on the app.
    pub fn app_and_frame_due(&mut self) -> (&mut App, &mut bool) {
        (&mut self.app, &mut self.frame_due)
    }

    /// Physical px per dp, as last set by [`HostCore::config`].
    pub fn density(&self) -> f32 {
        self.density
    }

    /// The surface's size in physical px, as last attached or resized; 0 by 0 before any.
    pub fn size(&self) -> Size {
        self.size
    }

    /// The time of the last frame asked for, in ns on the frame clock; 0 before any.
    pub fn last_frame_ns(&self) -> i64 {
        self.last_frame_ns
    }

    /// The latest pointer event time in ns (see [`touch_time`]); 0 before any.
    pub fn last_touch_ns(&self) -> i64 {
        self.last_touch_ns
    }

    /// Asks for a frame: the next one is drawn whatever the statistics do.
    pub fn want_frame(&mut self) {
        self.frame_due = true;
    }

    fn pointer(&mut self, e: PointerEvent) -> bool {
        #[cfg(test)]
        self.sent.push(e);
        self.app.pointer(e)
    }

    /// When the app next needs a frame for a timer, a sleeping ticker's next step
    /// ([`Ticker::sleep`](framebind_core::Ticker::sleep): a stepped animation), an accessibility
    /// change held back while things moved ([`AccessibilitySync::deadline_ns`]), or an extra frame of a new
    /// surface ([`HostCore::draw_again_on_new_surfaces`]), in ns on the frame clock
    /// (the platform's input and frame clock), or `None`. The host schedules a frame for
    /// it whenever [`HostCore::frame`] or [`HostCore::touch`] wanted none: a timer due within a frame
    /// already makes those return true, but a sleeping ticker and the delay of a press inside a
    /// scrollable get no such lead, so a frame that comes before their time draws nothing and
    /// the deadline is asked for again. A time in the past means "now". `None` while nothing can be drawn
    /// (timers fire only in drawn frames, a new surface asks for a frame anyway, and no change
    /// is held back without a surface), and in the background ([`HostCore::foreground`]).
    ///
    /// Plugin work waiting for the UI thread makes it "now" (the latest frame or touch time):
    /// a call into the app that is not a frame (a tap, a key, a back) may queue a plugin
    /// answer at once (a call over its channel's limit, or refused by a full queue), and
    /// `HostActivity` asks for this deadline after every call that wanted no frame, so the
    /// answer is delivered in the next frame. Without a surface no frame comes: the platform
    /// side's plugin delivery runs it.
    ///
    /// A frame in which the app's code panicked makes it "now" too, one time: a shell whose guard
    /// catches the panic asks here, as after any call that wanted no frame.
    pub fn next_deadline_ns(&self, accessibility: &impl AccessibilitySync) -> Option<i64> {
        if !self.frames_come() {
            return None;
        }
        let timers = [self.app.next_deadline_ns(), self.draw_again_ns()];
        let timer = timers.into_iter().flatten().min();
        let a11y = accessibility.deadline_ns(&self.app);
        let plugin = self
            .app
            .plugin_work_pending()
            .then(|| self.last_frame_ns.max(self.last_touch_ns));
        [timer, a11y, plugin, self.retry.due_ns()]
            .into_iter()
            .flatten()
            .min()
    }

    /// Builds and submits one frame if anything changed. Returns true when another frame is
    /// wanted.
    ///
    /// Fonts read in the background (see `system_fonts::load_in_background`) are taken in
    /// first: when any arrived, every text is laid out again, so text that waited on its font
    /// shows in it. While an answer is still owed, frames keep coming to look for it (the
    /// font thread cannot wake the frame loop by itself: that would take a call into Java),
    /// for at most 5 s of frame time since the last answer: a read that hangs must not keep the
    /// screen drawing for good. Then `warning=FontsOwed` is logged once, and only frames
    /// wanted for other reasons look for the answer. The app's warnings are logged on every
    /// call, as kinds and counts.
    ///
    /// When a wipe ([`App::wipe_sensitive`]: a lock in app code) asked for a renderer purge,
    /// the purge is sent once this frame, the one after the wipe, is handed over (see
    /// [`App::take_purge_request`]).
    ///
    /// In the background ([`HostCore::foreground`]) it draws nothing, wants no next frame and
    /// touches no heap: a frame would lay the text out again and refill the caches the wipe
    /// emptied. What changed meanwhile is drawn on the return.
    ///
    /// # Panics
    ///
    /// Re-raises the first panic of app code the frame ran, once a purge that waited for the frame is
    /// sent. [`HostCore::next_deadline_ns`] then asks for another frame at once; when that one panics
    /// too, for no third. A lost frame that was to take a secret off the screen, the first after a lock's
    /// wipe or after a capture began, is replaced by an empty page in the page's colour.
    pub fn frame(&mut self, now_ns: i64, accessibility: &mut impl AccessibilitySync) -> bool {
        self.frame_at(now_ns, accessibility, None)
    }

    /// [`HostCore::frame`] with the time the frame is wanted on screen: `desired_present_ns`, in
    /// nanoseconds on the monotonic clock (the clock of `now_ns`), goes to the render thread with
    /// the frame's packet ([`RenderThread::submit_at`]). `None` is a frame with no wanted time. A
    /// frame that submits nothing (nothing changed, or the host is in the background, where
    /// nothing is drawn whatever the time) uses no time.
    pub fn frame_at(
        &mut self,
        now_ns: i64,
        accessibility: &mut impl AccessibilitySync,
        desired_present_ns: Option<u64>,
    ) -> bool {
        if self.in_background {
            return false;
        }
        self.draw_again_when_due(now_ns);
        self.continue_return_check(now_ns);
        let handed_over = self.submitted_frames();
        let drawn = self.try_frame(now_ns, accessibility, desired_present_ns);
        // Also after a panic: the frame may have been handed over before it.
        let checks = self.note_return_check(handed_over);
        self.note_new_surface(now_ns, handed_over);
        self.send_lock_purge(self.submitted_frames() != handed_over, accessibility);
        match drawn {
            Ok(wanted) => wanted || checks,
            Err(panic) => resume_unwind(panic),
        }
    }

    /// [`HostCore::frame_at`] without the background's block and the purge step: the masked frame
    /// of the move to the background uses it, as the move sends a purge of its own.
    fn frame_and_fonts(
        &mut self,
        now_ns: i64,
        accessibility: &mut impl AccessibilitySync,
        desired_present_ns: Option<u64>,
    ) -> bool {
        self.last_frame_ns = now_ns;
        // A fling this frame starts (the bounce's throw-back) counts from the frame.
        self.release_ns = 0;
        if self.app.text_painter_mut().poll_fonts() {
            self.app.fonts_changed();
            // An answer came: reads that are still making progress get a fresh wait.
            self.fonts_owed_since = None;
            self.fonts_owed_logged = false;
        }
        let wanted = self.draw_frame(now_ns, accessibility, desired_present_ns);
        self.log_app_warnings();
        let owed = self.app.text_painter_mut().fonts_pending()
            && self.render.as_ref().is_some_and(RenderThread::is_drawing);
        wanted || self.keep_looking_for_fonts(owed, now_ns)
    }

    /// Whether a frame is wanted to look for a font answer that is `owed` at `now_ns`: yes
    /// for [`FONTS_OWED_MAX_NS`] from when it was first owed (or the last answer came), then
    /// no (logged once).
    fn keep_looking_for_fonts(&mut self, owed: bool, now_ns: i64) -> bool {
        if !owed {
            self.fonts_owed_since = None;
            self.fonts_owed_logged = false;
            return false;
        }
        let since = *self.fonts_owed_since.get_or_insert(now_ns);
        if now_ns.saturating_sub(since) < FONTS_OWED_MAX_NS {
            return true;
        }
        if !std::mem::replace(&mut self.fonts_owed_logged, true) {
            (self.log)("warning=FontsOwed");
        }
        false
    }

    /// Sets the app's on-screen statistics line from the last frame's times, at most once a
    /// second, and with it writes the frame report to the app.
    ///
    /// Only in a frame drawn anyway, so a new statistics line never causes a frame: one the
    /// app or the previous frame asked for (`frame_due`), or one that calls a sleeping ticker
    /// ([`App::ticker_wake_due`]: a spinner asks for no next frame between its steps and is
    /// woken at its wake time, and `App::frame` draws when it calls a ticker that goes on).
    /// A timer's wake is not counted: its frame draws only when the callback changes
    /// something. A frame before the wake time draws nothing and writes nothing.
    fn show_frame_stats(&mut self, now_ns: i64, render_us: Option<u32>) {
        // And only for an app that shows it (read untracked: the read wants no frame).
        if (self.frame_due || self.app.ticker_wake_due(now_ns))
            && self.stats_due(now_ns)
            && self.app.shows_frame_stats()
            && let Some(ui) = self.last_ui
        {
            // One read, so the line's GPU time and the app's report are the same publish.
            let report = self.latest_report();
            // The GPU time comes from the report, so an app that asked for none (and a device
            // with no timestamps) shows `--`: the render time needs no report.
            let gpu_us = report.and_then(|r| r.gpu_ns).map(micros_of_ns);
            let line = stats_text(micros_of(ui), render_us, gpu_us);
            self.app.set_frame_stats(line);
            // The report rides on the line's second: written with it, never on its own.
            self.write_report_to_app(report);
            self.shown_stats_ns = Some(now_ns);
        }
    }

    /// Copies `report`, the one the statistics step read, into the app, when the backend makes
    /// one. No heap operation: the signal's write reuses its box.
    pub(crate) fn write_report_to_app(&mut self, report: Option<FrameReport>) {
        if let Some(report) = report {
            self.app.set_frame_report(report);
        }
    }

    /// The numbers the render thread last published (see [`FrameReport`]) with this host's UI
    /// time added: the UI frame before the one being built, whether the report goes to the app
    /// or to the log. `None` when the backend makes no report. Reads a lock and copies: no heap.
    pub(crate) fn latest_report(&self) -> Option<FrameReport> {
        let mut report = self.render.as_ref()?.last_frame_report()?;
        report.ui_ns = self.last_ui.map_or(0, nanos_of);
        Some(report)
    }

    /// Warns when an emoji drew without colour, and tells the app when whether emoji draw in
    /// colour changed. True when it changed.
    fn update_color_emoji(&mut self) -> bool {
        let colorless = self.app.text_painter_mut().emoji_without_color();
        if colorless {
            (self.log)("warning=EmojiWithoutColor");
        }
        // The app learns whether emoji draw in color (the gallery's Text page says so); what
        // reads it repaints in the next frame.
        let has_color = self.app.text_painter_mut().color_atlas().is_some();
        let color = color_emoji(self.color_emoji, colorless, has_color);
        let color_changed = color != self.color_emoji;
        if color_changed && let Some(c) = color {
            self.color_emoji = color;
            self.app.set_color_emoji(c);
        }
        color_changed
    }

    /// [`HostCore::frame_at`] after the fonts were taken in.
    fn draw_frame(
        &mut self,
        now_ns: i64,
        accessibility: &mut impl AccessibilitySync,
        desired_present_ns: Option<u64>,
    ) -> bool {
        let drawing = self.render.as_ref().is_some_and(RenderThread::is_drawing);
        if !drawing {
            // Nothing can receive uploads; `reupload_all` on the next surface sends the whole
            // atlas, and each picture decodes again for it.
            drop(self.app.text_painter_mut().take_uploads());
            self.app.images_lost();
            self.reset_stats();
            self.frame_due = false;
            return false;
        }
        // The scene the renderer is done with, to build this frame in.
        if let Some(scene) = self
            .render
            .as_ref()
            .and_then(RenderThread::take_spare_scene)
        {
            self.app.recycle_scene(scene);
        }
        let started = Instant::now();
        let render_us = self.render.as_ref().and_then(RenderThread::last_render_us);
        self.show_frame_stats(now_ns, render_us);
        self.clear_owed_wake();
        self.hand_over_failed_pictures();
        let frame = self.app.frame(now_ns);
        // Before the app's code runs again (an accessibility build, an effect): the app counts the frame
        // as drawn, so a panic there must not take it.
        let wants_next = frame.map(|frame| self.hand_over(frame, desired_present_ns));
        accessibility.sync(&mut self.app, self.density, Some(now_ns));
        // A plugin reply or event that came from another thread after this frame delivered
        // waits for the next one.
        let plugin_work = self.app.plugin_work_pending();
        let Some(wants_next) = wants_next else {
            self.frame_due = plugin_work;
            self.reset_stats_at_rest(now_ns, plugin_work);
            return plugin_work;
        };
        let color_changed = self.update_color_emoji();
        let ui = started.elapsed();
        let ui_us = micros_of(ui);
        // The render time is the latest finished draw (normally the previous frame), so the
        // first frame after attaching has none.
        if let Some(render_us) = render_us {
            self.stats.record(ui_us, render_us);
        }
        self.log_stats(now_ns);
        // After `log_stats`, so a logged report and a report written to the app (earlier in
        // this frame) carry the same UI time: the previous frame's.
        self.last_ui = Some(ui);
        let wants_next = wants_next || color_changed || plugin_work;
        self.frame_due = wants_next;
        self.reset_stats_at_rest(now_ns, wants_next);
        wants_next
    }

    /// Hands `frame` to the render thread with the uploads it needs. Whether the app wants another. Runs
    /// none of the app's code.
    fn hand_over(&mut self, frame: FrameOutput, desired_present_ns: Option<u64>) -> bool {
        if frame.effects_capped {
            (self.log)("warning=EffectsCapped");
        }
        // Both atlases: grey glyphs and color emoji, then the picture slots.
        let uploads = self.uploads_to_send();
        self.page_clear = Some(frame.clear);
        if let Some(render) = &self.render {
            render.submit_at(
                FramePacket::new(frame.scene, uploads, frame.clear),
                desired_present_ns,
            );
        }
        frame.wants_next
    }

    /// Logs what the app warned of since the last call: fixed kind names and counts only,
    /// never text the app shows.
    fn log_app_warnings(&mut self) {
        for w in self.app.take_warnings() {
            if w.count == 1 {
                (self.log)(&format!("warning={}", w.kind));
            } else {
                (self.log)(&format!("warning={} count={}", w.kind, w.count));
            }
        }
    }

    /// Clears every cache of laid-out text (see [`App::clear_text_caches`]) under memory
    /// pressure ([`HostCore::trim_memory`]); a lock and a sign-out use [`App::wipe_sensitive`]
    /// (`wipe_sensitive()` in app code), and the move to the background runs it itself
    /// ([`HostCore::foreground`]). The scenes recycled between the threads go too, as the
    /// renderer finishes with each ([`RenderThread::drop_spare_scenes`]): their memory holds
    /// the glyph instances of earlier frames. No purge is sent. Nothing on screen changes; the
    /// next frame lays the text out again. True when a frame is wanted for that.
    pub fn clear_text_caches(&mut self) -> bool {
        self.app.clear_text_caches();
        if let Some(render) = &self.render {
            render.drop_spare_scenes();
        }
        self.render.as_ref().is_some_and(RenderThread::is_drawing)
    }

    /// `ComponentCallbacks2.onTrimMemory(level)`. Under memory pressure (`RUNNING_LOW` and
    /// worse while running, or any level from `BACKGROUND` on) the text caches go, as on
    /// lock. `UI_HIDDEN` alone keeps them: the app merely left the screen, and coming back
    /// would lay every text out again for nothing. True when a frame is wanted.
    pub fn trim_memory(&mut self, level: i32) -> bool {
        let pressure = matches!(
            level,
            TRIM_MEMORY_RUNNING_LOW | TRIM_MEMORY_RUNNING_CRITICAL
        ) || level >= TRIM_MEMORY_BACKGROUND;
        pressure && self.clear_text_caches()
    }

    pub fn apply_viewport(&mut self) {
        self.app
            .set_viewport(self.size.w, self.size.h, self.density);
    }

    pub fn apply_insets(&mut self) {
        let dp = |px: u32| px as f32 / self.density;
        let [left, top, right, bottom] = self.insets;
        let area = Edges {
            top: dp(top),
            end: dp(right),
            bottom: dp(bottom),
            start: dp(left),
        };
        self.app.set_safe_area(area);
    }

    /// Sends the keyboard's height to the app in dp, at the current density.
    fn apply_keyboard_inset(&mut self) {
        self.app
            .set_keyboard_inset(self.keyboard_px as f32 / self.density);
    }

    fn stats_due(&self, now_ns: i64) -> bool {
        // A clock that went backwards counts as due, so the line cannot freeze.
        self.shown_stats_ns
            .is_none_or(|t| now_ns < t || now_ns - t >= STATS_PERIOD_NS)
    }

    /// Logs a summary once per second while frames are drawn, when the host logs one at all
    /// ([`HostCore::set_frame_stats_logged`]): the `frames=` line, the `report` line after it
    /// when the backend makes a report, and the `images=` line after those once the app's image
    /// cache has done anything (`statistics::images_line`). They are counted on the frame
    /// times, so an app that draws only at its deadline (a spinner's 8 steps a second) logs them
    /// each second too: the window is not cleared between its steps
    /// ([`HostCore::reset_stats_at_rest`]).
    fn log_stats(&mut self, now_ns: i64) {
        if !self.log_frame_stats {
            return;
        }
        let start = *self.stats_start_ns.get_or_insert(now_ns);
        if now_ns.saturating_sub(start) < STATS_PERIOD_NS {
            return;
        }
        if let Some(s) = self.stats.summary() {
            (self.log)(&format!(
                "frames={} ui_avg_us={} ui_p99_us={} render_avg_us={} render_p99_us={} atlas={}",
                s.frames,
                s.ui_avg_us,
                s.ui_p99_us,
                s.render_avg_us,
                s.render_p99_us,
                self.app.text_painter_mut().atlas().size()
            ));
            // A line of its own, so the parsers of the `frames=` line keep working. Numbers and
            // fixed keys only (`FrameReport`'s `Display`).
            if let Some(report) = self.latest_report() {
                (self.log)(&format!("report {report}"));
            }
            // A line of its own too, after the frame lines, for the same reason.
            if let Some(line) = crate::statistics::images_line(&self.app.image_stats()) {
                (self.log)(&line);
            }
        }
        self.stats.clear();
        self.stats_start_ns = Some(now_ns);
    }

    fn reset_stats(&mut self) {
        self.stats.clear();
        self.stats_start_ns = None;
    }

    /// Ends the statistics window when the app is at rest: no next frame is wanted
    /// (`wants_next`) and the app's next deadline ([`App::next_deadline_ns`]: a timer or a
    /// sleeping ticker, so a caret's 500 ms blink counts as well as a spinner's 125 ms step) is
    /// none or a statistics period or more after `now_ns`. An app paced by a nearer deadline
    /// wants no next frame between its steps, and its window runs on across them, so the
    /// `frames=` line and the report keep their once-a-second cadence; a gap of a second or
    /// more (a 5 s or 60 s timer pending) is rest, so the next window does not count it.
    fn reset_stats_at_rest(&mut self, now_ns: i64, wants_next: bool) {
        let gap_is_rest = self
            .app
            .next_deadline_ns()
            .is_none_or(|d| d.saturating_sub(now_ns) >= STATS_PERIOD_NS);
        if !wants_next && gap_is_rest {
            self.reset_stats();
        }
    }
}

/// A back event from the platform's back values, or `None` for an unknown kind or a progress that
/// is not finite. An unknown edge is neutral ([`BackEdge::None`]): a newer platform's edge
/// must not lose the gesture.
pub(crate) fn back_event(kind: i32, fraction: f32, edge: i32) -> Option<BackEvent> {
    match kind {
        BACK_STARTED => Some(BackEvent::Started {
            edge: match edge {
                EDGE_LEFT => BackEdge::Left,
                EDGE_RIGHT => BackEdge::Right,
                _ => BackEdge::None,
            },
        }),
        BACK_PROGRESS if fraction.is_finite() => Some(BackEvent::Progress {
            fraction: fraction.clamp(0.0, 1.0),
        }),
        BACK_CANCELLED => Some(BackEvent::Cancelled),
        BACK_INVOKED => Some(BackEvent::Invoked),
        _ => None,
    }
}

/// Whether emoji draw in color after a frame, from what was `known` before it: an emoji had
/// neither a color nor an outline (`colorless`: it was left blank, and it stays "no"), or a
/// color glyph
/// made the color atlas (`has_color_atlas`). Unknown until either happens.
pub fn color_emoji(known: Option<bool>, colorless: bool, has_color_atlas: bool) -> Option<bool> {
    if colorless || known == Some(false) {
        Some(false)
    } else if has_color_atlas {
        Some(true)
    } else {
        known
    }
}

/// A platform tool type as a pointer kind. Unknown types are touches.
pub(crate) fn pointer_kind(tool_type: i32) -> PointerKind {
    match tool_type {
        TOOL_TYPE_STYLUS | TOOL_TYPE_ERASER => PointerKind::Pen,
        TOOL_TYPE_MOUSE => PointerKind::Mouse,
        _ => PointerKind::Touch,
    }
}

/// The page colour of an app that sets none: what a root with no background draws. The twins of
/// core's `DEFAULT_CLEAR_LIGHT` and `DEFAULT_CLEAR_DARK` (`app/mod.rs`), which are private.
const DEFAULT_PAGE_LIGHT: Rgba = Rgba(255, 255, 255, 255);
const DEFAULT_PAGE_DARK: Rgba = Rgba(0, 0, 0, 255);

/// Whether a background colour is dark: its luma (BT.709 weights on the sRGB values) below
/// half. Alpha is ignored: the background is the surface's clear colour.
pub fn is_dark(c: framebind_core::Rgba) -> bool {
    let luma = 2126 * u32::from(c.0) + 7152 * u32::from(c.1) + 722 * u32::from(c.2);
    luma < 128 * 10_000
}

/// `d` in microseconds, held to `u32`.
fn micros_of(d: Duration) -> u32 {
    u32::try_from(d.as_micros()).unwrap_or(u32::MAX)
}

/// `ns` nanoseconds in microseconds, held to `u32`.
fn micros_of_ns(ns: u64) -> u32 {
    u32::try_from(ns / 1000).unwrap_or(u32::MAX)
}

/// `d` in nanoseconds, held to `u64`.
fn nanos_of(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

/// The on-screen line: this host's UI time for the last frame, the render thread's CPU time to
/// upload, record and submit for the last draw, and the GPU's time for a draw (`--` when the
/// device gave no timestamps).
///
/// One allocation of [`STATS_LINE_BYTES`], whatever the digits: a line that grew while it was
/// written would cost a different number of heap operations from one second to the next.
pub fn stats_text(ui_us: u32, render_us: Option<u32>, gpu_us: Option<u32>) -> String {
    use std::fmt::Write;
    let mut line = String::with_capacity(STATS_LINE_BYTES);
    // A write into a `String` never fails.
    let _ = write!(line, "ui {:.2} ms · render ", f64::from(ui_us) / 1000.0);
    push_ms_or_unknown(&mut line, render_us);
    line.push_str(" ms · gpu ");
    push_ms_or_unknown(&mut line, gpu_us);
    line.push_str(" ms");
    line
}

/// `us` in ms with two decimals, or `--` when it is not known.
fn push_ms_or_unknown(line: &mut String, us: Option<u32>) {
    use std::fmt::Write;
    match us {
        Some(us) => {
            // A write into a `String` never fails.
            let _ = write!(line, "{:.2}", f64::from(us) / 1000.0);
        }
        None => line.push_str("--"),
    }
}

#[cfg(test)]
mod tests;
