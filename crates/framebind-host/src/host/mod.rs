//! The platform-free core of the UI-thread host: it feeds the app with the platform's input and
//! hands frames to the render thread.
//!
//! Values from the platform shell are untrusted. They arrive as plain numbers and are checked
//! before they reach the app.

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

/// `MotionEvent` actions (`getActionMasked`).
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

/// Back events from `HostActivity`: `onBackStarted`, `onBackProgressed`, `onBackCancelled` and
/// `onBackInvoked`. Before API 34 only Invoked is sent.
/// `android/host/src/test/resources/request-and-back-codes.txt` pins these and `EDGE_NONE` for both
/// sides.
pub const BACK_STARTED: i32 = 0;
pub const BACK_PROGRESS: i32 = 1;
pub const BACK_CANCELLED: i32 = 2;
pub const BACK_INVOKED: i32 = 3;

/// `BackEvent.getSwipeEdge()`. `EDGE_NONE` (API 36, 3-button navigation) and unknown values mean no
/// side.
pub const EDGE_LEFT: i32 = 0;
pub const EDGE_RIGHT: i32 = 1;
pub const EDGE_NONE: i32 = 2;

/// `onTrimMemory` levels.
pub const TRIM_MEMORY_RUNNING_LOW: i32 = 10;
pub const TRIM_MEMORY_RUNNING_CRITICAL: i32 = 15;
pub const TRIM_MEMORY_UI_HIDDEN: i32 = 20;
pub const TRIM_MEMORY_BACKGROUND: i32 = 40;

/// `MotionEvent` ids are 0 to 31.
const MAX_POINTER_ID: u32 = 31;
/// Densities outside this are not from a real screen. `framebind-apple` has the same limits in
/// `SCALE_RANGE`.
const DENSITY_RANGE: RangeInclusive<f32> = 0.25..=16.0;
/// The font weight adjustments that can change a weight in 1..=1000. Others are garbage, such as
/// `FONT_WEIGHT_ADJUSTMENT_UNDEFINED` (`Integer.MAX_VALUE`).
const FONT_WEIGHT_ADJUSTMENT_RANGE: RangeInclusive<i32> =
    -MAX_FONT_WEIGHT_ADJUSTMENT..=MAX_FONT_WEIGHT_ADJUSTMENT;
const MAX_FONT_WEIGHT_ADJUSTMENT: i32 = 999;
/// Larger window insets are not from a real screen.
const MAX_INSET_PX: u32 = 1 << 16;
const STATS_PERIOD_NS: i64 = 1_000_000_000;
/// The longest line, with all three times at `u32::MAX` µs, has 61 bytes.
pub const STATS_LINE_BYTES: usize = 64;
/// How long frames keep coming only to look for fonts that load in the background.
const FONTS_OWED_MAX_NS: i64 = 5_000_000_000;

/// Receives log lines.
pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// What the core asks of a platform's accessibility adapter. The adapter holds the tree it last
/// gave the screen reader, and decides when a change goes out.
pub trait AccessibilitySync {
    /// Hands over the app's tree if it changed. Called after a frame and after any call that
    /// reached the app. `now_ns` is on the frame clock, and `None` if no frame will come that could
    /// send a change later.
    fn sync(&mut self, app: &mut App, density: f32, now_ns: Option<i64>);

    /// Hands over the app's tree now, changed or not.
    fn update(&mut self, app: &mut App, density: f32);

    /// How many trees were built. Wraps.
    fn trees_built(&self) -> u32;

    /// When a change that the adapter holds back is due, on the frame clock.
    fn deadline_ns(&self, app: &App) -> Option<i64>;

    /// Replaces the adapter and its tree by a fresh one.
    fn forget_tree(&mut self);
}

/// For a host without an accessibility adapter.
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

/// A platform's held dead key, whose accent already shows in the app's text field.
pub trait AccentHold {
    /// Drops a held dead key and removes its accent from the field. True if the field changed.
    fn drop_accent(&mut self, app: &mut App) -> bool;

    /// Ends a held dead key and keeps its accent as text. True if the field changed.
    fn settle_accent(&mut self, app: &mut App) -> bool;
}

/// For a host without dead keys.
pub struct NoAccent;

impl AccentHold for NoAccent {
    fn drop_accent(&mut self, _app: &mut App) -> bool {
        false
    }

    fn settle_accent(&mut self, _app: &mut App) -> bool {
        false
    }
}

/// The host's state and rules that are the same on every platform.
pub struct HostCore {
    pub app: App,
    pub(crate) render: Option<RenderThread>,
    /// Counts the frames handed over and presented, across surfaces.
    pub progress: Arc<FrameProgress>,
    /// The last frame's clear colour. `None` before the first frame.
    page_clear: Option<Rgba>,
    /// [`AppConfig::with_page_colors`], used until a frame has drawn.
    page_colors: Option<fn(bool, Density) -> Rgba>,
    stats: StatsWindow,
    pub log: Log,
    /// In physical px.
    size: Size,
    /// Physical px per dp.
    pub density: f32,
    system_dark: bool,
    pub(crate) power_saving: bool,
    pub(crate) reduce_motion: bool,
    reduce_transparency: bool,
    window_frame: WindowFrame,
    increase_contrast: bool,
    window_active: bool,
    window_focused: bool,
    capture: capture::Capture,
    control_density: Density,
    locale: Locale,
    system_accent: Option<SystemAccent>,
    active: bool,
    /// In physical px: left, top, right, bottom.
    pub(crate) insets: [u32; 4],
    /// In physical px. 0 while no keyboard is shown.
    keyboard_px: u32,
    /// The app asked for a frame, so the next one is drawn even if it only updates the statistics.
    /// A due ticker counts the same ([`App::ticker_wake_due`]).
    pub frame_due: bool,
    stats_start_ns: Option<i64>,
    log_frame_stats: bool,
    /// The app's settings for the renderer, with the lab property merged in if the app allows it.
    renderer: RendererConfig,
    shown_stats_ns: Option<i64>,
    pub(crate) last_ui: Option<Duration>,
    font_scale: f32,
    font_weight_adjustment: i32,
    /// In ns (see [`touch_time`]).
    pub last_touch_ns: i64,
    /// In ns on the frame clock.
    pub last_frame_ns: i64,
    /// The time of the finger `Up` since the last frame, or 0. The first fling start before the
    /// next frame takes it ([`fling_release_time`]).
    release_ns: i64,
    /// Whether emoji draw in color. `None` until one is drawn.
    pub color_emoji: Option<bool>,
    /// Requests taken from the app that the platform has not fetched yet, oldest first.
    requests: VecDeque<PlatformRequest>,
    /// The frame time since which a background font is awaited, and whether that was logged as too
    /// long.
    fonts_owed_since: Option<i64>,
    fonts_owed_logged: bool,
    /// The queue that the host's pump thread takes plugin calls from.
    plugins: Arc<QueueNative>,
    /// The router to platform halves written in Rust, if there is one. Closed after the queue.
    pub(crate) halves: Option<Arc<Halves>>,
    /// The app is in the background and was wiped. Nothing is drawn until it returns.
    in_background: bool,
    /// [`AppConfig::keep_text_in_background`]
    keep_text_in_background: bool,
    /// [`AppConfig::keep_pictures_in_background`]
    keep_pictures_in_background: bool,
    /// See [`HostCore::set_wake`].
    wake: Option<Wake>,
    plugins_closed: bool,
    /// A lock's purge is due after the next frame.
    lock_purge_owed: bool,
    draws_again: bool,
    new_surface: Option<new_surface::NewSurface>,
    return_check: Option<return_check::ReturnCheck>,
    retry: lost_frame::Retry,
    /// Drops obscured touches ([`AppConfig::accept_obscured_touches`]).
    obscured: ObscuredFilter,
    /// For the non-primary mouse buttons ([`HostCore::mouse_button`]).
    obscured_buttons: ObscuredFilter,
    #[cfg(test)]
    pub(crate) sent: Vec<PointerEvent>,
}

/// Makes `queue`'s wake the wake hook of `app` and `halves`, and returns it.
fn wake_with_queue(app: &mut App, queue: &Arc<QueueNative>, halves: Option<&Halves>) -> Wake {
    let queue = Arc::clone(queue);
    let wake: Wake = Arc::new(move || queue.wake());
    if let Some(halves) = halves {
        halves.set_wake(Arc::clone(&wake));
    }
    app.set_wake(Arc::clone(&wake));
    wake
}

/// The text goes to no field, and may be a password.
fn wipe_edit(edit: ImeEdit) {
    if let ImeEdit::Commit { mut text, .. } | ImeEdit::Compose { mut text, .. } = edit {
        text.zeroize();
    }
}

impl HostCore {
    /// Builds `config`'s app and a host for it, with [`ShellPlugins::Queue`]. See
    /// [`HostCore::with_shell_plugins`].
    pub fn new(fonts: FontCollection, log: Log, config: AppConfig) -> HostCore {
        HostCore::with_shell_plugins(fonts, log, config, ShellPlugins::Queue)
    }

    /// Builds `config`'s app and a host for it.
    ///
    /// A plugin channel with a registered half ([`AppConfig::platform_half`]) goes to that half.
    /// The others go to the [`QueueNative`] queue, or with [`ShellPlugins::None`] nowhere: their
    /// calls are answered `Missing`. With `None` there is no wake hook until the shell sets one
    /// ([`HostCore::set_wake`]).
    ///
    /// Plugin calls that the root view made while it was built are sent here, in order.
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
            capture: capture::Capture::default(),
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

    /// Turns the once-a-second `frames=` log line on or off. It starts on in builds with debug
    /// assertions.
    pub fn set_frame_stats_logged(&mut self, on: bool) {
        self.log_frame_stats = on;
    }

    /// The app's settings for the renderer, for each new backend.
    pub fn renderer_config(&self) -> RendererConfig {
        self.renderer
    }

    /// Runs waiting plugin replies and events, then `ui_channel` values. Frames do this too, but
    /// none come without a surface or in the background. True if anything ran, so that a frame is
    /// wanted.
    ///
    /// # Panics
    ///
    /// Raises the first panic of a callback again, after the others have run (see
    /// [`App::deliver_plugin`]).
    pub fn deliver_plugin(&mut self) -> bool {
        self.clear_owed_wake();
        let failed = self.hand_over_failed_pictures();
        let ran = self.app.deliver_plugin() || failed;
        self.frame_due |= ran;
        ran
    }

    /// Sets the hook that wakes the UI thread for `ui_channel` values, `spawn` results, pictures
    /// and plugin replies, replacing any earlier one. It is called on any thread and must arrange
    /// one [`HostCore::deliver_plugin`] soon, without calling into the host. See [`App::set_wake`]
    /// for its contract. If a wake is owed already, the hook is called at once.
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

    /// Starts drawing to a new surface with `backend`, which was made for `size`.
    pub fn attach(&mut self, backend: Box<dyn RenderBackend>, size: Size) {
        self.detach();
        self.size = size;
        self.apply_viewport();
        // The new surface is blank, and the new backend has no glyphs and no pictures.
        self.app.repaint_all();
        self.app.text_painter_mut().reupload_all();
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

    /// The number of the last frame handed to the renderer, 0 before any. It counts across
    /// surfaces.
    pub fn submitted_frames(&self) -> u64 {
        self.progress.submitted()
    }

    /// The number of the newest frame presented. `u64::MAX` while nothing draws, so that nobody
    /// waits for a frame.
    pub fn presented_frames(&self) -> u64 {
        if self.is_drawing() {
            self.progress.presented()
        } else {
            u64::MAX
        }
    }

    /// Whether the page under the system bars is dark, for the colour of the bar icons. Before the
    /// first frame this is the system's setting.
    pub fn page_dark(&self) -> bool {
        self.page_clear.map_or(self.system_dark, is_dark)
    }

    /// The page colour for the dark or light theme, to colour a surface before a frame covers it.
    /// It is the last frame's clear colour if that frame had this theme, otherwise the app's
    /// [`AppConfig::with_page_colors`], otherwise black or white.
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

    /// Stops the render thread, and returns once the backend has been dropped.
    pub fn detach(&mut self) {
        if let Some(render) = self.render.take() {
            render.stop();
        }
        self.return_check = None;
        self.new_surface = None;
        self.reset_stats();
    }

    /// Applies the display density, the user's font scale and weight adjustment, and the system's
    /// dark setting. Returns true if anything changed.
    ///
    /// A density or font scale that is invalid is ignored. A weight adjustment outside
    /// `FONT_WEIGHT_ADJUSTMENT_RANGE` counts as 0 and is logged without its value.
    ///
    /// `on_density` runs when the density changed, after the viewport and the insets, for state
    /// that the platform keeps in px.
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

    /// Sets the system bar insets in physical px, clamped to 0 and `MAX_INSET_PX`. Returns true if
    /// they changed.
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

    /// Sets the height that the soft keyboard covers, in physical px, clamped like an inset. The
    /// app reads it as `Env::keyboard_inset`. Returns true if it changed.
    pub fn keyboard_inset(&mut self, px: i32) -> bool {
        let px = u32::try_from(px).unwrap_or(0).min(MAX_INSET_PX);
        if px == self.keyboard_px {
            return false;
        }
        self.keyboard_px = px;
        self.apply_keyboard_inset();
        true
    }

    /// Handles one pointer of a touch event. Returns true if a frame is wanted. A fully obscured
    /// touch is dropped unless the app accepts it.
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
        let Some(id) = pointer_id(pointer) else {
            return false;
        };
        let time_ns = self.take_event_time(time_ns);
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
            // An `Up` always ends the press. The app only taps if the position is finite.
            ACTION_UP | ACTION_POINTER_UP => PointerPhase::Up,
            _ if !finite => return false,
            ACTION_DOWN | ACTION_POINTER_DOWN => PointerPhase::Down,
            ACTION_MOVE => PointerPhase::Move,
            _ => return false,
        };
        let mut wanted = false;
        if matches!(action, ACTION_DOWN | ACTION_POINTER_DOWN) {
            // A touch may move the caret or the focus.
            wanted |= accent.drop_accent(&mut self.app);
        } else if action == ACTION_CANCEL {
            // The system took the touch or the window lost the focus. The accent stays as typed.
            wanted |= accent.settle_accent(&mut self.app);
        }
        if action == ACTION_DOWN {
            // A new gesture first ends what the last one left pressed, in case its `Up` was lost.
            wanted |= self.pointer(PointerEvent::cancel(time_ns));
        }
        // Ends every pointer's gesture, not only this one's.
        let event = if action == ACTION_CANCEL {
            PointerEvent::cancel(time_ns)
        } else {
            PointerEvent::touch(phase, id, x, y, time_ns).with_kind(pointer_kind(tool_type))
        };
        wanted |= self.pointer(event);
        self.frame_due |= wanted;
        wanted
    }

    /// Handles a back event. `kind` is a `BACK_*` constant, `fraction` the progress of a
    /// `BACK_PROGRESS`, `edge` the `EDGE_*` constant of a `BACK_STARTED`. Returns whether the app
    /// handled it. Otherwise the platform's default applies. Invalid values are ignored.
    ///
    /// A start or a back first cancels the touch in progress, which would otherwise tap a screen
    /// that is going away.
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

    /// Whether the app would handle a back. `HostActivity` registers its back callback only while
    /// this is true.
    pub fn can_go_back(&self) -> bool {
        self.app.can_go_back()
    }

    /// Applies one keyboard edit that the platform has checked. Returns true if a field took it.
    pub fn ime_edit(&mut self, edit: ImeEdit) -> bool {
        let wanted = self.app.ime_edit(edit);
        self.frame_due |= wanted;
        wanted
    }

    /// Applies one edit of a series that began while `field` was focused
    /// ([`HostCore::focused_element`]). App code that runs between them can move the focus, maybe
    /// into a secret field. The edit is then dropped and its text wiped. Returns true if a frame is
    /// wanted.
    pub fn ime_edit_in(&mut self, field: Option<ElementId>, edit: ImeEdit) -> bool {
        if self.focused_element() == field {
            return self.ime_edit(edit);
        }
        wipe_edit(edit);
        false
    }

    /// Replaces `range` (UTF-16 units) in the focused field by `edit`, a commit or a compose.
    /// Without a range it replaces the composition or the selection. `select` then selects part of
    /// the composed text, counted from its start. Returns true if a frame is wanted.
    ///
    /// A composition other than `range` ends first and keeps its text, since a commit or compose
    /// would replace it.
    ///
    /// # Panics
    ///
    /// Raises the first panic of the app's code again, after closing the batch and wiping text that
    /// was not used.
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

    /// The steps of [`HostCore::ime_replace`] before the batch's end. `edit` is taken when it is
    /// applied, so after a panic an unused one is still there to wipe.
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

    /// In UTF-16 units.
    fn composing_range(&self) -> Option<(usize, usize)> {
        let (selection, _) = self.app.ime_selection()?;
        selection.composing
    }

    /// Pastes the clipboard's text after a Paste request. Text that is too long or not valid UTF-16
    /// is ignored. True if the focused field took it.
    pub fn paste(&mut self, text: &[u16]) -> bool {
        // May be a password. Wiped even if app code panics.
        let Some(text) = utf16::decode_utf16(text).map(Zeroizing::new) else {
            return false;
        };
        let wanted = self.app.paste(&text);
        self.frame_due |= wanted;
        wanted
    }

    /// The clipboard took the copy `serial`. The text of a cut is removed now (see
    /// [`framebind_core::clipboard_cut`]). True if a field changed.
    pub fn copied(&mut self, serial: i64) -> bool {
        let Ok(serial) = u64::try_from(serial) else {
            return false;
        };
        let wanted = self.app.confirm_copy(serial);
        self.frame_due |= wanted;
        wanted
    }

    /// The oldest request that the platform has not fetched. `HostActivity` drains them after every
    /// call into the host.
    ///
    /// The number is 0, or for a fling start the time of the finger `Up` that caused it, if that
    /// passes the check in `fling_release_time`. Each `Up` gives its time to one fling only.
    pub fn next_request(&mut self) -> Option<(PlatformRequest, i64)> {
        self.requests.extend(self.app.take_requests());
        let request = self.requests.pop_front()?;
        let mut up_ns = 0;
        if matches!(request, PlatformRequest::FlingStart { .. }) {
            up_ns = fling_release_time(self.release_ns, self.last_frame_ns);
            self.release_ns = 0;
        }
        Some((request, up_ns))
    }

    /// Moves the app to the foreground or the background.
    ///
    /// On the way to the background a revealed password is masked again. The masked frame is drawn
    /// at once and its tree goes to the accessibility adapter, since no later frame may come. Then,
    /// unless [`AppConfig::keep_text_in_background`] is set:
    ///
    /// - laid-out text and pictures are dropped ([`App::wipe_text`], [`App::release_pictures`]);
    /// - the accessibility adapter is replaced by a fresh one;
    /// - the render thread purges its buffers and presents the masked frame [`MAX_PURGE_PRESENTS`]
    ///   more times, so that no swapchain image keeps an older frame.
    ///
    /// Until the return nothing is drawn, no deadline is reported, and another `false` does
    /// nothing.
    ///
    /// An app that keeps its text only gives up its pictures, on every `false`.
    ///
    /// # Panics
    ///
    /// Raises the first panic of the app's code again, after every other step has run.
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

    /// Whether the app should use less power
    /// ([`Env::power_saving`](framebind_core::Env::power_saving)): the battery saver is on, or the
    /// device has little memory. Returns true if it changed, and the caller then schedules a frame.
    /// The setters below work the same way.
    pub fn power_saving(&mut self, saving: bool) -> bool {
        if saving == self.power_saving {
            return false;
        }
        self.power_saving = saving;
        self.app.set_power_saving(saving);
        true
    }

    /// Whether the user turned animations off
    /// ([`Env::reduce_motion`](framebind_core::Env::reduce_motion)). On Android that is
    /// `ANIMATOR_DURATION_SCALE` at 0.
    pub fn reduce_motion(&mut self, reduce: bool) -> bool {
        if reduce == self.reduce_motion {
            return false;
        }
        self.reduce_motion = reduce;
        self.app.set_reduce_motion(reduce);
        true
    }

    /// How close together the app sets its controls
    /// ([`Env::density`](framebind_core::Env::density)): [`Density::Compact`] for a mouse or
    /// trackpad, [`Density::Touch`] for fingers. Not the display density of [`HostCore::density`].
    pub fn control_density(&mut self, density: Density) -> bool {
        if density == self.control_density {
            return false;
        }
        self.control_density = density;
        self.app.set_density(density);
        true
    }

    /// Whether the user asked for opaque surfaces
    /// ([`Env::reduce_transparency`](framebind_core::Env::reduce_transparency)).
    pub fn reduce_transparency(&mut self, on: bool) -> bool {
        if on == self.reduce_transparency {
            return false;
        }
        self.reduce_transparency = on;
        self.app.set_reduce_transparency(on);
        true
    }

    /// The state of a desktop window ([`Env::window_frame`](framebind_core::Env::window_frame)).
    pub fn window_frame(&mut self, frame: WindowFrame) -> bool {
        if frame == self.window_frame {
            return false;
        }
        self.window_frame = frame;
        self.app.set_window_frame(frame);
        true
    }

    /// Whether the user asked for stronger contrast
    /// ([`Env::increase_contrast`](framebind_core::Env::increase_contrast)).
    pub fn increase_contrast(&mut self, on: bool) -> bool {
        if on == self.increase_contrast {
            return false;
        }
        self.increase_contrast = on;
        self.app.set_increase_contrast(on);
        true
    }

    /// Whether the window looks like the active one
    /// ([`Env::window_active`](framebind_core::Env::window_active)), on a desktop that draws
    /// inactive windows differently. True at start. It only affects drawing. See
    /// [`HostCore::active`] for input.
    pub fn window_active(&mut self, active: bool) -> bool {
        if active == self.window_active {
            return false;
        }
        self.window_active = active;
        self.app.set_window_active(active);
        true
    }

    /// Whether the window has the keyboard focus
    /// ([`Env::window_focused`](framebind_core::Env::window_focused)), on a desktop that draws
    /// other windows differently. True at start. It only affects drawing. See [`HostCore::active`]
    /// for input.
    pub fn window_focused(&mut self, focused: bool) -> bool {
        if focused == self.window_focused {
            return false;
        }
        self.window_focused = focused;
        self.app.set_window_focused(focused);
        true
    }

    /// The system's locale ([`Env::locale`](framebind_core::Env::locale)). The start value goes in
    /// [`HostValues::with_locale`](framebind_core::HostValues::with_locale).
    pub fn locale(&mut self, locale: Locale) -> bool {
        if self.locale == locale {
            return false;
        }
        self.locale = locale;
        self.app.set_locale(locale);
        true
    }

    /// The platform's accent colour ([`Env::system_accent`](framebind_core::Env::system_accent)).
    /// The start value goes in
    /// [`HostValues::with_system_accent`](framebind_core::HostValues::with_system_accent).
    pub fn system_accent(&mut self, accent: Option<SystemAccent>) -> bool {
        if self.system_accent == accent {
            return false;
        }
        self.system_accent = accent;
        self.app.set_system_accent(accent);
        true
    }

    /// Whether the app takes input while it is shown ([`App::set_active`]). False while a system
    /// dialog covers it or the recent apps show (Android's `onPause`).
    pub fn active(&mut self, active: bool) -> bool {
        if active == self.active {
            return false;
        }
        self.active = active;
        self.app.set_active(active);
        true
    }

    /// The app, for a platform's own calls.
    pub fn app(&self) -> &App {
        &self.app
    }

    /// The app, for a platform's own calls.
    pub fn app_mut(&mut self) -> &mut App {
        &mut self.app
    }

    /// The app and the flag that a frame is due.
    pub fn app_and_frame_due(&mut self) -> (&mut App, &mut bool) {
        (&mut self.app, &mut self.frame_due)
    }

    /// Physical px per dp.
    pub fn density(&self) -> f32 {
        self.density
    }

    /// The surface's size in physical px, 0 by 0 before any.
    pub fn size(&self) -> Size {
        self.size
    }

    /// The time of the last frame, in ns on the frame clock. 0 before any.
    pub fn last_frame_ns(&self) -> i64 {
        self.last_frame_ns
    }

    /// The time of the latest pointer event in ns (see [`touch_time`]). 0 before any.
    pub fn last_touch_ns(&self) -> i64 {
        self.last_touch_ns
    }

    /// Asks for a frame.
    pub fn want_frame(&mut self) {
        self.frame_due = true;
    }

    /// Whether a render thread draws. False once its backend has failed.
    fn is_drawing(&self) -> bool {
        self.render.as_ref().is_some_and(RenderThread::is_drawing)
    }

    /// Checks the time of a pointer event ([`touch_time`]) and keeps it as the latest one.
    fn take_event_time(&mut self, time_ns: i64) -> i64 {
        self.last_touch_ns = touch_time(self.last_touch_ns, time_ns);
        self.last_touch_ns
    }

    fn pointer(&mut self, e: PointerEvent) -> bool {
        #[cfg(test)]
        self.sent.push(e);
        self.app.pointer(e)
    }

    /// When the app next needs a frame, in ns on the frame clock: for a timer, a sleeping ticker, a
    /// held accessibility change, or an extra frame of a new surface. A time in the past means now.
    /// `None` while nothing can be drawn, but for a new choice of what a capture hides
    /// ([`HostCore::capture_hiding`]), which the shell's cover follows after a frame.
    ///
    /// Ask after every call that wanted no frame. Waiting plugin work, which such a call may have
    /// queued, makes this now. So does a frame in which the app's code panicked, once.
    pub fn next_deadline_ns(&self, accessibility: &impl AccessibilitySync) -> Option<i64> {
        if self.in_background {
            return None;
        }
        let choice = self.capture_choice_due_ns();
        if !self.is_drawing() {
            return choice;
        }
        let timers = [self.app.next_deadline_ns(), self.draw_again_ns()];
        let timer = timers.into_iter().flatten().min();
        let a11y = accessibility.deadline_ns(&self.app);
        let plugin = self
            .app
            .plugin_work_pending()
            .then(|| self.last_frame_ns.max(self.last_touch_ns));
        [timer, a11y, plugin, self.retry.due_ns(), choice]
            .into_iter()
            .flatten()
            .min()
    }

    /// Builds and submits a frame if anything changed. Returns true if another one is wanted.
    ///
    /// Fonts that loaded in the background are taken in first. While one is awaited, frames keep
    /// coming to look for it, for at most 5 s, since the font thread cannot wake the frame loop.
    ///
    /// If the app's code asked for a purge ([`App::wipe_sensitive`]), it is sent after this frame.
    /// In the background nothing is drawn, since a frame would fill the wiped caches again.
    ///
    /// # Panics
    ///
    /// Raises the first panic of the app's code again, after a purge that is due was sent.
    /// [`HostCore::next_deadline_ns`] then asks for another frame once. If the lost frame was to
    /// hide a secret, an empty page takes its place.
    pub fn frame(&mut self, now_ns: i64, accessibility: &mut impl AccessibilitySync) -> bool {
        self.frame_at(now_ns, accessibility, None)
    }

    /// [`HostCore::frame`] with the time that the frame should be on screen, in ns on the monotonic
    /// clock ([`RenderThread::submit_at`]).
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
        // Even after a panic: the frame may have been handed over before it.
        let checks = self.note_return_check(handed_over);
        self.note_new_surface(now_ns, handed_over);
        self.send_lock_purge(self.submitted_frames() != handed_over, accessibility);
        match drawn {
            Ok(wanted) => wanted || checks,
            Err(panic) => resume_unwind(panic),
        }
    }

    /// A frame without the check for the background and without a purge.
    fn frame_and_fonts(
        &mut self,
        now_ns: i64,
        accessibility: &mut impl AccessibilitySync,
        desired_present_ns: Option<u64>,
    ) -> bool {
        self.last_frame_ns = now_ns;
        // A fling that this frame starts (an overscroll bounce) counts from the frame.
        self.release_ns = 0;
        if self.app.text_painter_mut().poll_fonts() {
            self.app.fonts_changed();
            // A read that still makes progress gets the full wait again.
            self.fonts_owed_since = None;
            self.fonts_owed_logged = false;
        }
        let wanted = self.draw_frame(now_ns, accessibility, desired_present_ns);
        self.log_app_warnings();
        let owed = self.app.text_painter_mut().fonts_pending() && self.is_drawing();
        wanted || self.keep_looking_for_fonts(owed, now_ns)
    }

    /// Whether to draw a frame only to look for an awaited font: for [`FONTS_OWED_MAX_NS`], then no
    /// more.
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

    /// Updates the app's on-screen statistics line and its frame report, at most once a second, and
    /// only in a frame that is drawn anyway, so that the statistics never cause one.
    fn show_frame_stats(&mut self, now_ns: i64, render_us: Option<u32>) {
        // Read untracked, so this wants no frame.
        if (self.frame_due || self.app.ticker_wake_due(now_ns))
            && self.stats_due(now_ns)
            && self.app.shows_frame_stats()
            && let Some(ui) = self.last_ui
        {
            // Read once, so that the line and the report agree.
            let report = self.latest_report();
            // `None` if the app asked for no report or the device has no timestamps.
            let gpu_us = report.and_then(|r| r.gpu_ns).map(micros_of_ns);
            let line = stats_text(micros_of(ui), render_us, gpu_us);
            self.app.set_frame_stats(line);
            self.write_report_to_app(report);
            self.shown_stats_ns = Some(now_ns);
        }
    }

    pub(crate) fn write_report_to_app(&mut self, report: Option<FrameReport>) {
        if let Some(report) = report {
            self.app.set_frame_report(report);
        }
    }

    /// The render thread's last [`FrameReport`], with the UI time of the previous frame. Does not
    /// allocate.
    pub(crate) fn latest_report(&self) -> Option<FrameReport> {
        let mut report = self.render.as_ref()?.last_frame_report()?;
        report.ui_ns = self.last_ui.map_or(0, nanos_of);
        Some(report)
    }

    /// Tells the app when it becomes known whether emoji draw in color. True if that changed.
    fn update_color_emoji(&mut self) -> bool {
        let colorless = self.app.text_painter_mut().emoji_without_color();
        if colorless {
            (self.log)("warning=EmojiWithoutColor");
        }
        // Whatever reads this repaints in the next frame.
        let has_color = self.app.text_painter_mut().color_atlas().is_some();
        let color = color_emoji(self.color_emoji, colorless, has_color);
        let color_changed = color != self.color_emoji;
        if color_changed && let Some(c) = color {
            self.color_emoji = color;
            self.app.set_color_emoji(c);
        }
        color_changed
    }

    fn draw_frame(
        &mut self,
        now_ns: i64,
        accessibility: &mut impl AccessibilitySync,
        desired_present_ns: Option<u64>,
    ) -> bool {
        if !self.is_drawing() {
            // Nothing can receive uploads. The next surface gets every glyph, and pictures
            // decode again.
            drop(self.app.text_painter_mut().take_uploads());
            self.app.images_lost();
            self.reset_stats();
            self.frame_due = false;
            self.note_capture_choice();
            return false;
        }
        // Build this frame in a scene that the renderer is done with.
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
        self.note_capture_choice();
        // Before any more app code runs: the app counts the frame as drawn, so a panic must not
        // lose it.
        let wants_next = frame.map(|frame| self.hand_over(frame, desired_present_ns));
        accessibility.sync(&mut self.app, self.density, Some(now_ns));
        // A reply that came from another thread after this frame's delivery waits for the next one.
        let plugin_work = self.app.plugin_work_pending();
        let Some(wants_next) = wants_next else {
            self.frame_due = plugin_work;
            self.reset_stats_at_rest(now_ns, plugin_work);
            return plugin_work;
        };
        let color_changed = self.update_color_emoji();
        let ui = started.elapsed();
        let ui_us = micros_of(ui);
        // The render time is that of the last finished draw, usually the previous frame.
        if let Some(render_us) = render_us {
            self.stats.record(ui_us, render_us);
        }
        self.log_stats(now_ns);
        // Set after `log_stats`, so that a logged report has the same UI time as the app's.
        self.last_ui = Some(ui);
        let wants_next = wants_next || color_changed || plugin_work;
        self.frame_due = wants_next;
        self.reset_stats_at_rest(now_ns, wants_next);
        wants_next
    }

    /// Hands `frame` and its uploads to the render thread. Returns whether the app wants another
    /// one. Runs none of the app's code.
    fn hand_over(&mut self, frame: FrameOutput, desired_present_ns: Option<u64>) -> bool {
        if frame.effects_capped {
            (self.log)("warning=EffectsCapped");
        }
        let uploads = self.uploads_to_send();
        self.page_clear = Some(frame.clear);
        if let Some(render) = &self.render {
            render.submit_at(
                FramePacket::new(frame.scene, uploads, frame.clear),
                desired_present_ns,
            );
            self.capture
                .handed_over(self.progress.submitted(), frame.hides_secrets);
        }
        frame.wants_next
    }

    /// Logs the app's warnings as fixed names and counts, never as text from the app.
    fn log_app_warnings(&mut self) {
        for w in self.app.take_warnings() {
            if w.count == 1 {
                (self.log)(&format!("warning={}", w.kind));
            } else {
                (self.log)(&format!("warning={} count={}", w.kind, w.count));
            }
        }
    }

    /// Drops all laid-out text and the recycled scenes, for memory pressure. The next frame lays
    /// the text out again. True if a frame is wanted. A lock uses [`App::wipe_sensitive`] instead.
    pub fn clear_text_caches(&mut self) -> bool {
        self.app.clear_text_caches();
        if let Some(render) = &self.render {
            render.drop_spare_scenes();
        }
        self.is_drawing()
    }

    /// `onTrimMemory(level)`. Drops the text caches under memory pressure, but not for `UI_HIDDEN`
    /// alone, after which the app may return soon. True if a frame is wanted.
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

    fn apply_keyboard_inset(&mut self) {
        self.app
            .set_keyboard_inset(self.keyboard_px as f32 / self.density);
    }

    fn stats_due(&self, now_ns: i64) -> bool {
        // A clock that went back counts as due, or the line would freeze.
        self.shown_stats_ns
            .is_none_or(|t| now_ns < t || now_ns - t >= STATS_PERIOD_NS)
    }

    /// Logs the statistics lines once a second of frame time, if they are turned on.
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
            // A line of its own, so that parsers of the `frames=` line keep working.
            if let Some(report) = self.latest_report() {
                (self.log)(&format!("report {report}"));
            }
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

    /// Ends the statistics window when the app is at rest: it wants no frame and has no deadline
    /// within a second. A spinner's pauses are shorter than that and do not end it.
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

/// Checks the platform's back values. `None` for an unknown kind or a progress that is not finite.
/// An unknown edge counts as no side, so that a newer platform's gesture still works.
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

/// Whether emoji draw in color. `colorless` says that one was left blank, which is final. A color
/// atlas proves that they do.
pub fn color_emoji(known: Option<bool>, colorless: bool, has_color_atlas: bool) -> Option<bool> {
    if colorless || known == Some(false) {
        Some(false)
    } else if has_color_atlas {
        Some(true)
    } else {
        known
    }
}

/// `None` for an id that `MotionEvent` never has.
fn pointer_id(id: i32) -> Option<u32> {
    u32::try_from(id).ok().filter(|&id| id <= MAX_POINTER_ID)
}

/// Unknown types are touches.
pub(crate) fn pointer_kind(tool_type: i32) -> PointerKind {
    match tool_type {
        TOOL_TYPE_STYLUS | TOOL_TYPE_ERASER => PointerKind::Pen,
        TOOL_TYPE_MOUSE => PointerKind::Mouse,
        _ => PointerKind::Touch,
    }
}

/// What a root without a background draws. Must match core's private `DEFAULT_CLEAR_LIGHT` and
/// `DEFAULT_CLEAR_DARK`.
const DEFAULT_PAGE_LIGHT: Rgba = Rgba(255, 255, 255, 255);
const DEFAULT_PAGE_DARK: Rgba = Rgba(0, 0, 0, 255);

/// Whether the BT.709 luma is below half. Alpha is ignored.
pub fn is_dark(c: framebind_core::Rgba) -> bool {
    let luma = 2126 * u32::from(c.0) + 7152 * u32::from(c.1) + 722 * u32::from(c.2);
    luma < 128 * 10_000
}

fn micros_of(d: Duration) -> u32 {
    u32::try_from(d.as_micros()).unwrap_or(u32::MAX)
}

fn micros_of_ns(ns: u64) -> u32 {
    u32::try_from(ns / 1000).unwrap_or(u32::MAX)
}

fn nanos_of(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

/// The on-screen line: the UI time, the render thread's time and the GPU's, `--` if unknown.
///
/// Allocated once at [`STATS_LINE_BYTES`], so that the number of heap operations does not depend on
/// the digits.
pub fn stats_text(ui_us: u32, render_us: Option<u32>, gpu_us: Option<u32>) -> String {
    use std::fmt::Write;
    let mut line = String::with_capacity(STATS_LINE_BYTES);
    // Writing to a `String` never fails.
    let _ = write!(line, "ui {:.2} ms · render ", f64::from(ui_us) / 1000.0);
    push_ms_or_unknown(&mut line, render_us);
    line.push_str(" ms · gpu ");
    push_ms_or_unknown(&mut line, gpu_us);
    line.push_str(" ms");
    line
}

fn push_ms_or_unknown(line: &mut String, us: Option<u32>) {
    use std::fmt::Write;
    match us {
        Some(us) => {
            // Writing to a `String` never fails.
            let _ = write!(line, "{:.2}", f64::from(us) / 1000.0);
        }
        None => line.push_str("--"),
    }
}

#[cfg(test)]
mod tests;
