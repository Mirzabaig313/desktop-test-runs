//! What an app gives the host.

use std::fmt;
use std::sync::Arc;

use framebind_core::image::ImageDecoder;
use framebind_core::plugin::PlatformHalf;
use framebind_core::{
    App, AppFolders, CaptureHiding, Density, FlingCurve, HostValues, Locale, Rgba, SystemAccent,
    View,
};
use framebind_render::renderer_config::RendererConfig;
use framebind_text::TextPainter;

use crate::driver::{DEFAULT_HEIGHT_DP, DEFAULT_WIDTH_DP};
use crate::host::Log;
use crate::host::init::init_guarded;

#[cfg(any(test, feature = "lab"))]
mod lab;

#[cfg(any(test, feature = "lab"))]
use self::lab::LabRootBuild;
#[cfg(any(test, feature = "lab"))]
pub use self::lab::{LabScreen, LabStarted};

/// What an app gives the host: its root view and its choices. Make one with [`AppConfig::new`].
///
/// ```
/// use framebind_core::{BuildCx, ElementId, View};
/// use framebind_host::AppConfig;
///
/// fn root() -> impl View {
///     |cx: &mut BuildCx| -> ElementId { cx.element() }
/// }
///
/// // An app writes this in its platform crate's `app!` line.
/// let config = AppConfig::new(root).mask_on_focus_loss();
/// assert!(config.masks_on_focus_loss());
/// ```
#[non_exhaustive]
pub struct AppConfig {
    root: Box<dyn FnOnce(TextPainter, HostValues) -> App>,
    /// Used in place of `root` when the lab property names a screen.
    #[cfg(any(test, feature = "lab"))]
    lab_root: Option<LabRootBuild>,
    zero_on_free: ZeroOnFreeChoice,
    renderer: RendererConfig,
    fling: FlingCurve,
    keep_text_in_background: bool,
    keep_pictures_in_background: bool,
    accept_obscured_touches: bool,
    mask_on_focus_loss: bool,
    accept_kept_secret_copies: bool,
    allow_core_dumps: bool,
    hide_in_capture: CaptureHiding,
    page_colors: Option<fn(bool, Density) -> Rgba>,
    platform_halves: Vec<Arc<dyn PlatformHalf>>,
    /// Halves past [`MAX_PLATFORM_HALVES`], dropped at once. Each is logged when the host starts.
    halves_past_bound: usize,
    host_values: HostValues,
    window_identity: Option<WindowIdentity>,
    window_size_dp: Option<(u32, u32)>,
    min_window_size_dp: Option<(u32, u32)>,
    image_decoder: Option<Arc<dyn ImageDecoder>>,
}

/// The most platform halves of one app ([`AppConfig::platform_half`]). Another one is refused with
/// the log line `plugin_half_refused=too_many`.
pub const MAX_PLATFORM_HALVES: usize = 32;

/// The largest side that an app can ask for its window, in dp ([`AppConfig::with_window_size`]).
pub const MAX_WINDOW_SIDE_DP: u32 = 4_096;

/// The platform halves, taken out of the config when the host starts.
pub(crate) struct PlatformHalves {
    /// In the order given.
    pub(crate) halves: Vec<Arc<dyn PlatformHalf>>,
    /// How many were given past [`MAX_PLATFORM_HALVES`].
    pub(crate) past_bound: usize,
}

/// A side the window can have.
fn window_side(dp: u32) -> u32 {
    dp.clamp(1, MAX_WINDOW_SIDE_DP)
}

impl AppConfig {
    /// An app with the root view that `root()` makes. The host calls it once, at the start.
    ///
    /// [`AppConfig::zero_on_free`] is [`ZeroOnFreeChoice::NotDeclared`] until `app!` sets it.
    pub fn new<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> AppConfig {
        AppConfig {
            root: Box::new(move |text, values| App::with_host_values(text, values, root)),
            #[cfg(any(test, feature = "lab"))]
            lab_root: None,
            zero_on_free: ZeroOnFreeChoice::NotDeclared,
            renderer: RendererConfig::new(),
            fling: FlingCurve::Host,
            keep_text_in_background: false,
            keep_pictures_in_background: false,
            accept_obscured_touches: false,
            mask_on_focus_loss: false,
            accept_kept_secret_copies: false,
            allow_core_dumps: false,
            hide_in_capture: CaptureHiding::Secrets,
            page_colors: None,
            platform_halves: Vec::new(),
            halves_past_bound: 0,
            host_values: HostValues::new(),
            window_identity: None,
            window_size_dp: None,
            min_window_size_dp: None,
            image_decoder: None,
        }
    }

    /// Sets the renderer's options. The default is [`RendererConfig::new`].
    ///
    /// ```
    /// use framebind_host::AppConfig;
    /// use framebind_render::renderer_config::RendererConfig;
    ///
    /// let config = AppConfig::new(framebind_gallery::gallery)
    ///     .with_renderer(RendererConfig::new().with_frame_report(true));
    /// # let _ = config;
    /// ```
    #[must_use]
    pub fn with_renderer(mut self, renderer: RendererConfig) -> AppConfig {
        self.renderer = renderer;
        self
    }

    /// Sets the fling curve. With the default, [`FlingCurve::Host`], lists glide like the phone's
    /// own (`OverScroller`), including its maker's tuning. [`FlingCurve::Spline`] is stock
    /// Android's curve on every phone, as in Jetpack Compose. The platform's minimum and maximum
    /// fling speeds apply to both.
    ///
    /// ```
    /// use framebind_host::AppConfig;
    /// use framebind_core::FlingCurve;
    ///
    /// let config = AppConfig::new(framebind_gallery::gallery)
    ///     .with_fling_curve(FlingCurve::Spline);
    /// # let _ = config;
    /// ```
    #[must_use]
    pub fn with_fling_curve(mut self, curve: FlingCurve) -> AppConfig {
        self.fling = curve;
        self
    }

    /// Keeps laid-out text when the app moves to the background, for an app that shows nothing
    /// sensitive and wants the fastest return.
    ///
    /// By default the move to the background wipes everything the app has shown, after a frame that
    /// masks revealed secrets: laid-out text, glyph atlases, the accessibility tree and the
    /// renderer's buffers. Nothing is drawn until the return, whose first frame lays all text out
    /// again.
    ///
    /// With this call only the masked frame is drawn. A wipe that the app asks for itself
    /// ([`wipe_sensitive`](framebind_core::wipe_sensitive)) still runs.
    ///
    /// ```
    /// use framebind_host::AppConfig;
    ///
    /// let config = AppConfig::new(framebind_gallery::gallery).keep_text_in_background();
    /// # let _ = config;
    /// ```
    #[must_use]
    pub fn keep_text_in_background(mut self) -> AppConfig {
        self.keep_text_in_background = true;
        self
    }

    pub(crate) fn keeps_text_in_background(&self) -> bool {
        self.keep_text_in_background
    }

    /// Keeps the encoded bytes of the pictures on screen while the app is in the background, so
    /// that the return does not read them again.
    ///
    /// By default the move to the background drops every picture and wipes its bytes. With this
    /// call the textures and pixels still go, but the pictures of the last two frames keep their
    /// encoded bytes, at most `MAX_KEPT_ENCODED_BYTES` in all
    /// ([`App::set_keep_pictures_in_background`](framebind_core::App::set_keep_pictures_in_background)).
    /// A lock ([`wipe_sensitive`](framebind_core::wipe_sensitive)) drops them anyway.
    /// [`AppConfig::keep_text_in_background`] does not include pictures.
    ///
    /// ```
    /// use framebind_host::AppConfig;
    ///
    /// let config = AppConfig::new(framebind_gallery::gallery).keep_pictures_in_background();
    /// # let _ = config;
    /// ```
    #[must_use]
    pub fn keep_pictures_in_background(mut self) -> AppConfig {
        self.keep_pictures_in_background = true;
        self
    }

    pub(crate) fn keeps_pictures_in_background(&self) -> bool {
        self.keep_pictures_in_background
    }

    /// Accepts touches while another app's window covers this one, for users with a screen dimmer
    /// or a chat bubble. Android only.
    ///
    /// By default the host drops a touch where another app's window covers the finger
    /// (`MotionEvent.FLAG_WINDOW_IS_OBSCURED`), so that an overlay cannot trick the user into a
    /// tap. A gesture that gets covered later is cancelled. A touch passes if the window is only
    /// covered elsewhere (`FLAG_WINDOW_IS_PARTIALLY_OBSCURED`).
    ///
    /// With this call, an app can still hide overlays on Android 12 and later with the
    /// `HIDE_OVERLAY_WINDOWS` permission.
    ///
    /// ```
    /// use framebind_host::AppConfig;
    ///
    /// let config = AppConfig::new(framebind_gallery::gallery).accept_obscured_touches();
    /// # let _ = config;
    /// ```
    #[must_use]
    pub fn accept_obscured_touches(mut self) -> AppConfig {
        self.accept_obscured_touches = true;
        self
    }

    pub(crate) fn accepts_obscured_touches(&self) -> bool {
        self.accept_obscured_touches
    }

    /// Moves the app to the background whenever its window loses the focus: masked, with its text
    /// wiped. Desktops only. By default this happens only when the window is minimised or the
    /// session is locked.
    ///
    /// A picker or dialog of the desktop takes the focus too. On Linux the focus is the keyboard's,
    /// so a machine without a keyboard never loses it.
    ///
    /// ```
    /// use framebind_host::AppConfig;
    ///
    /// let config = AppConfig::new(framebind_gallery::gallery).mask_on_focus_loss();
    /// assert!(config.masks_on_focus_loss());
    /// ```
    #[must_use]
    pub fn mask_on_focus_loss(mut self) -> AppConfig {
        self.mask_on_focus_loss = true;
        self
    }

    /// Whether the app called [`AppConfig::mask_on_focus_loss`].
    pub fn masks_on_focus_loss(&self) -> bool {
        self.mask_on_focus_loss
    }

    /// Allows copying a revealed secret on a Linux desktop that keeps its own copy of every clip,
    /// such as GNOME. By default the Linux host refuses such a copy there: a field offers no Copy
    /// for a revealed secret ([`Env::secret_copies`](framebind_core::Env::secret_copies)), and one
    /// the app asks for is dropped.
    ///
    /// GNOME offers its copy when the app's own goes, even with `x-kde-passwordManagerHint`. With
    /// this call the app accepts that:
    ///
    /// - the clear after 60 s stops pasting while the app runs, but the desktop holds its copy
    ///   until the app's window has the keyboard again;
    /// - if the app ends without the keyboard focus, the desktop offers the secret again until
    ///   something else is copied or the session ends;
    /// - a clipboard history that ignores the hint keeps the secret, as anywhere on Linux.
    ///
    /// ```
    /// use framebind_host::AppConfig;
    ///
    /// let config = AppConfig::new(framebind_gallery::gallery)
    ///     .accept_secret_copies_the_desktop_keeps();
    /// assert!(config.accepts_secret_copies_the_desktop_keeps());
    /// ```
    #[must_use]
    pub fn accept_secret_copies_the_desktop_keeps(mut self) -> AppConfig {
        self.accept_kept_secret_copies = true;
        self
    }

    /// Whether the app called [`AppConfig::accept_secret_copies_the_desktop_keeps`].
    pub fn accepts_secret_copies_the_desktop_keeps(&self) -> bool {
        self.accept_kept_secret_copies
    }

    /// Allows core dumps of a release build on Linux, to debug a crash. Never use it in an app for
    /// users: the file holds everything in the app's memory, including passwords and keys, and
    /// other programs of the user can read it.
    ///
    /// By default the Linux host turns core dumps off at the start, except in builds with debug
    /// assertions.
    ///
    /// ```
    /// use framebind_host::AppConfig;
    ///
    /// let config = AppConfig::new(framebind_gallery::gallery).allow_core_dumps();
    /// assert!(config.allows_core_dumps());
    /// ```
    #[must_use]
    pub fn allow_core_dumps(mut self) -> AppConfig {
        self.allow_core_dumps = true;
        self
    }

    /// Whether the app called [`AppConfig::allow_core_dumps`].
    pub fn allows_core_dumps(&self) -> bool {
        self.allow_core_dumps
    }

    /// Chooses what the app hides while its screen is recorded, mirrored or shared, from the start
    /// on. The default is [`CaptureHiding::Secrets`]. The app changes it while it runs with
    /// [`Env::hide_in_capture`](framebind_core::Env::hide_in_capture).
    ///
    /// An app that lets its user choose passes the strictest choice it offers here: the user's is
    /// known only once the settings are read.
    ///
    /// Only the iPhone's host uses it. iOS reports a capture but does not block it: the report can
    /// be late, some captures are missed, and a screenshot is reported after it was taken. Android
    /// and Windows keep the whole window out of a capture whatever is chosen here. The native Mac
    /// and Linux hear of no capture and hide nothing.
    ///
    /// ```
    /// use framebind_host::{AppConfig, CaptureHiding};
    ///
    /// let config = AppConfig::new(framebind_gallery::gallery).hide_in_capture(CaptureHiding::App);
    /// # let _ = config;
    /// ```
    #[must_use]
    pub fn hide_in_capture(mut self, hiding: CaptureHiding) -> AppConfig {
        self.hide_in_capture = hiding;
        self
    }

    #[cfg(test)]
    pub(crate) fn hides_in_capture(&self) -> CaptureHiding {
        self.hide_in_capture
    }

    /// Sets the page colour to show before the app has drawn a frame: `page_colors(dark, density)`,
    /// normally the background of the app's look. It keeps the window from flashing another colour
    /// at the start and behind a resize. The default is white, or black in the dark theme. After
    /// the first frame the host uses that frame's colour ([`HostCore::page_color`]).
    ///
    /// ```
    /// use framebind_core::Rgba;
    /// use framebind_host::AppConfig;
    ///
    /// let config = AppConfig::new(framebind_gallery::gallery).with_page_colors(|dark, _density| {
    ///     if dark { Rgba(14, 14, 18, 255) } else { Rgba(247, 247, 250, 255) }
    /// });
    /// # let _ = config;
    /// ```
    ///
    /// [`HostCore::page_color`]: crate::host::HostCore::page_color
    #[must_use]
    pub fn with_page_colors(mut self, page_colors: fn(bool, Density) -> Rgba) -> AppConfig {
        self.page_colors = Some(page_colors);
        self
    }

    pub(crate) fn page_colors(&self) -> Option<fn(bool, Density) -> Rgba> {
        self.page_colors
    }

    /// Adds a plugin's platform half written in Rust. The host runs it on threads of its own and
    /// sends it every message of its channel.
    ///
    /// When the host starts, it refuses a half with one of these log lines, and the channel then
    /// answers as if it had none:
    ///
    /// - `plugin_half_refused=panicked`: its `channel` or `concurrency` panicked;
    /// - `plugin_half_refused=duplicate`: the channel already has a half;
    /// - `plugin_half_refused=concurrency`: its [`concurrency`](PlatformHalf::concurrency) is
    ///   outside 1 to [`MAX_HALF_THREADS`](framebind_core::plugin::MAX_HALF_THREADS);
    /// - `plugin_half_refused=too_many`: the app has more than [`MAX_PLATFORM_HALVES`].
    ///
    /// ```
    /// use framebind_core::plugin::{Channel, HalfCall, PlatformHalf};
    /// use framebind_host::AppConfig;
    ///
    /// struct Echo;
    ///
    /// impl PlatformHalf for Echo {
    ///     fn channel(&self) -> Channel {
    ///         Channel::plain("example.echo")
    ///     }
    ///
    ///     fn call(&self, call: HalfCall) {
    ///         let payload = call.payload().to_vec();
    ///         call.reply(Ok(payload));
    ///     }
    /// }
    ///
    /// let config = AppConfig::new(framebind_gallery::gallery).platform_half(Echo);
    /// # let _ = config;
    /// ```
    #[must_use]
    pub fn platform_half(mut self, half: impl PlatformHalf) -> AppConfig {
        if self.platform_halves.len() < MAX_PLATFORM_HALVES {
            self.platform_halves.push(Arc::new(half));
        } else {
            self.halves_past_bound = self.halves_past_bound.saturating_add(1);
        }
        self
    }

    /// Sets what the host knows at the start: the app's folders, the device and the app's version
    /// ([`HostValues`]). A platform host calls it before [`HostCore::new`], so that
    /// [`app_folders`](framebind_core::app_folders), [`device_info`](framebind_core::device_info)
    /// and [`app_version`](framebind_core::app_version) work while the root view is built. A later
    /// call replaces the earlier values.
    ///
    /// An app has no reason to call it. The Linux and Windows hosts only add folders, if there are
    /// none yet.
    ///
    /// ```
    /// use framebind_core::{AppVersion, HostValues};
    /// use framebind_host::AppConfig;
    ///
    /// let version = AppVersion::new("1.0", 1).expect("short, printable");
    /// let config = AppConfig::new(framebind_gallery::gallery)
    ///     .with_host_values(HostValues::new().with_app_version(version));
    /// # let _ = config;
    /// ```
    ///
    /// [`HostCore::new`]: crate::host::HostCore::new
    #[must_use]
    pub fn with_host_values(mut self, values: HostValues) -> AppConfig {
        self.host_values = values;
        self
    }

    /// Sets the window title and the app id on desktops (see [`WindowIdentity`]). A later call
    /// replaces the earlier one. An app made by `framebind create` gets them from
    /// `framebind-desktop.properties`, and a call here wins over that.
    ///
    /// The host refuses an invalid identity at the start, with the log line
    /// `start_error=BadWindowIdentity` and [`START_REFUSED_EXIT_CODE`].
    ///
    /// ```
    /// use framebind_host::AppConfig;
    /// use framebind_host::app_config::WindowIdentity;
    ///
    /// let config = AppConfig::new(framebind_gallery::gallery)
    ///     .with_window_identity(WindowIdentity::new("Framebind Gallery", "dev.framebind.gallery"));
    /// # let _ = config;
    /// ```
    #[must_use]
    pub fn with_window_identity(mut self, identity: WindowIdentity) -> AppConfig {
        self.window_identity = Some(identity);
        self
    }

    /// The window title and app id, if the app set them.
    pub fn window_identity(&self) -> Option<WindowIdentity> {
        self.window_identity
    }

    /// Sets the size of a new window's content on a Mac, Linux and Windows, in dp. The default is
    /// 1024 × 720, and 960 × 720 on a Mac.
    ///
    /// Each side is held between 1 and [`MAX_WINDOW_SIDE_DP`] and is at least that of
    /// [`with_min_window_size`](Self::with_min_window_size). A Mac and Windows make a window no
    /// larger than the screen's free area. On Linux the desktop has the last word: a tiling one
    /// gives the window its own size. A phone's app fills its screen.
    ///
    /// ```
    /// use framebind_host::AppConfig;
    ///
    /// let config = AppConfig::new(framebind_gallery::gallery)
    ///     .with_window_size(1200, 800)
    ///     .with_min_window_size(480, 360);
    /// assert_eq!(config.window_size_dp(), (1200, 800));
    /// ```
    #[must_use]
    pub fn with_window_size(mut self, width_dp: u32, height_dp: u32) -> AppConfig {
        self.window_size_dp = Some((window_side(width_dp), window_side(height_dp)));
        self
    }

    /// Sets the smallest size to which the user can make the window's content on a Mac, Linux and
    /// Windows, in dp. Without it a Mac's window gets no smaller than 360 × 480, and on Linux and
    /// Windows the system decides.
    ///
    /// The app still has to lay itself out in less: a tiling desktop can give the window less, and
    /// so can a small screen.
    #[must_use]
    pub fn with_min_window_size(mut self, width_dp: u32, height_dp: u32) -> AppConfig {
        self.min_window_size_dp = Some((window_side(width_dp), window_side(height_dp)));
        self
    }

    /// The size of a new window's content on Linux and Windows in dp, at least the smallest one. A
    /// Mac's differs when the app set none.
    pub fn window_size_dp(&self) -> (u32, u32) {
        let default = (
            DEFAULT_WIDTH_DP.unsigned_abs(),
            DEFAULT_HEIGHT_DP.unsigned_abs(),
        );
        self.start_size_dp(default)
    }

    /// The smallest size of the window's content in dp, if the app set one.
    pub fn min_window_size_dp(&self) -> Option<(u32, u32)> {
        self.min_window_size_dp
    }

    /// The start size for a host with a default of its own. `None` when the app set no size.
    #[doc(hidden)]
    pub fn __window_size_or(&self, default: (u32, u32)) -> Option<(u32, u32)> {
        let is_asked = self.window_size_dp.is_some() || self.min_window_size_dp.is_some();
        is_asked.then(|| self.start_size_dp(default))
    }

    fn start_size_dp(&self, default: (u32, u32)) -> (u32, u32) {
        let (width, height) = self.window_size_dp.unwrap_or(default);
        let (least_width, least_height) = self.min_window_size_dp.unwrap_or((1, 1));
        (width.max(least_width), height.max(least_height))
    }

    /// The identity that `framebind_desktop::app!` read at compile time. Used if the app set none.
    #[doc(hidden)]
    #[must_use]
    pub fn __with_declared_identity(mut self, declared: Option<WindowIdentity>) -> AppConfig {
        if self.window_identity.is_none() {
            self.window_identity = declared;
        }
        self
    }

    #[doc(hidden)]
    #[must_use]
    pub fn __with_image_decoder(mut self, decoder: Arc<dyn ImageDecoder>) -> AppConfig {
        self.image_decoder = Some(decoder);
        self
    }

    pub(crate) fn take_image_decoder(&mut self) -> Option<Arc<dyn ImageDecoder>> {
        self.image_decoder.take()
    }

    /// Whether the app set its folders itself.
    pub(crate) fn has_folders(&self) -> bool {
        self.host_values.folders().is_some()
    }

    pub(crate) fn with_folders(mut self, folders: AppFolders) -> AppConfig {
        self.host_values = self.host_values.with_folders(folders);
        self
    }

    pub(crate) fn take_platform_halves(&mut self) -> PlatformHalves {
        PlatformHalves {
            halves: std::mem::take(&mut self.platform_halves),
            past_bound: std::mem::take(&mut self.halves_past_bound),
        }
    }

    #[doc(hidden)]
    pub fn fling_curve(&self) -> FlingCurve {
        self.fling
    }

    #[doc(hidden)]
    pub fn renderer(&self) -> RendererConfig {
        self.renderer
    }

    /// Which allocator the `app!` line says it installed. With `zero_on_free = off` this is
    /// [`ZeroOnFreeChoice::Off`] even if the app installs a `ZeroOnFree` itself.
    ///
    /// ```
    /// use framebind_host::{AppConfig, ZeroOnFreeChoice};
    ///
    /// let config = AppConfig::new(framebind_gallery::gallery);
    /// assert_eq!(config.zero_on_free(), ZeroOnFreeChoice::NotDeclared);
    /// ```
    pub fn zero_on_free(&self) -> ZeroOnFreeChoice {
        self.zero_on_free
    }

    /// Called by `app!`. It changes only what [`AppConfig::zero_on_free`] reports, never the
    /// allocator.
    #[doc(hidden)]
    pub fn __declared_by_app(mut self, zero_on_free: ZeroOnFreeChoice) -> AppConfig {
        self.zero_on_free = zero_on_free;
        self
    }

    /// The locale and the accent colour that the app is built with. Without a host value they are
    /// `Locale::UNDETERMINED` and no accent.
    pub(crate) fn start_env(&self) -> (Locale, Option<SystemAccent>) {
        let locale = self.host_values.locale().unwrap_or(Locale::UNDETERMINED);
        (locale, self.host_values.system_accent())
    }

    pub(crate) fn build(self, text: TextPainter) -> App {
        let values = self.host_values.with_capture_hiding(self.hide_in_capture);
        (self.root)(text, values)
    }
}

impl fmt::Debug for AppConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut config = f.debug_struct("AppConfig");
        #[cfg(any(test, feature = "lab"))]
        config.field("lab_root", &self.lab_root.is_some());
        config
            .field("zero_on_free", &self.zero_on_free)
            .field("renderer", &self.renderer)
            .field("platform_halves", &self.platform_halves.len())
            .finish_non_exhaustive()
    }
}

/// Which allocator the app's `app!` line installed. `app!` also emits it as the constant
/// `FRAMEBIND_ZERO_ON_FREE`.
///
/// A host logs `zero_on_free=off` for `Off` and refuses to start for `NotDeclared`, with the log
/// line `render_error=AppNotDeclared`.
///
/// The enum is exhaustive on purpose, so that a new case does not compile until every host handles
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ZeroOnFreeChoice {
    /// `app!` installed `ZeroOnFree`: every block freed through the global allocator is zeroed
    /// first.
    On,
    /// The line has `zero_on_free = off`. Freed memory keeps its bytes, unless the app's own
    /// allocator wipes them.
    Off,
    /// The config was not made by `app!`, so the allocator is unknown.
    NotDeclared,
}

/// Logged at the start for [`ZeroOnFreeChoice::Off`].
pub(crate) const ZERO_ON_FREE_OFF_LINE: &str = "zero_on_free=off";

mod identity;

use identity::BAD_WINDOW_IDENTITY_LINE;
pub use identity::{MAX_APP_ID_BYTES, MAX_WINDOW_TITLE_BYTES, MIN_APP_ID_BYTES, WindowIdentity};

/// Why the host refuses to start an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartRefusal {
    /// The config does not come from an `app!` line ([`ZeroOnFreeChoice::NotDeclared`]).
    NotDeclaredByApp,
}

impl StartRefusal {
    /// The log line for this refusal.
    pub fn log_line(self) -> &'static str {
        match self {
            StartRefusal::NotDeclaredByApp => "render_error=AppNotDeclared",
        }
    }
}

/// Checks the app's allocator choice before the app is built. `Off` is logged to `info`, and
/// `NotDeclared` is refused.
pub fn check_zero_on_free(
    config: AppConfig,
    info: &dyn Fn(&str),
) -> Result<AppConfig, StartRefusal> {
    match config.zero_on_free() {
        ZeroOnFreeChoice::On => Ok(config),
        ZeroOnFreeChoice::Off => {
            info(ZERO_ON_FREE_OFF_LINE);
            Ok(config)
        }
        ZeroOnFreeChoice::NotDeclared => Err(StartRefusal::NotDeclaredByApp),
    }
}

/// The exit code after the window was closed.
pub const CLOSED_EXIT_CODE: i32 = 0;

/// The exit code when a desktop host refuses to start: the config panicked, does not come from an
/// `app!` line, or has an invalid [`WindowIdentity`], or the system has no font. The log says
/// which.
pub const START_REFUSED_EXIT_CODE: i32 = 2;

/// The exit code on a target without a desktop host, such as macOS through `framebind-desktop`.
pub const UNSUPPORTED_PLATFORM_EXIT_CODE: i32 = 5;

/// Logged with [`UNSUPPORTED_PLATFORM_EXIT_CODE`].
pub const UNSUPPORTED_PLATFORM_LINE: &str = "start_error=UnsupportedPlatform";

/// The first step of a desktop host: builds the config that an `app!` line declared and checks it
/// with [`check_zero_on_free`]. `None` if it panics or is refused, after a line on `errors`.
pub fn declared_config(
    config: fn() -> AppConfig,
    choice: ZeroOnFreeChoice,
    info: &dyn Fn(&str),
    errors: &Log,
) -> Option<AppConfig> {
    let config = init_guarded(errors, config)?.__declared_by_app(choice);
    match check_zero_on_free(config, info) {
        Ok(config) => Some(config),
        Err(refusal) => {
            errors(refusal.log_line());
            None
        }
    }
}

/// Starts a desktop host after its panic hook: checks the config ([`declared_config`]) and its
/// [`WindowIdentity`], then runs `event_loop`. Returns the loop's exit code, or
/// [`START_REFUSED_EXIT_CODE`] if the config is refused.
pub fn start_declared_app(
    config: fn() -> AppConfig,
    choice: ZeroOnFreeChoice,
    info: &dyn Fn(&str),
    errors: &Log,
    event_loop: fn(AppConfig, &Log) -> i32,
) -> i32 {
    let Some(config) = declared_config(config, choice, info, errors) else {
        return START_REFUSED_EXIT_CODE;
    };
    if config
        .window_identity()
        .is_some_and(|identity| !identity.is_valid())
    {
        errors(BAD_WINDOW_IDENTITY_LINE);
        return START_REFUSED_EXIT_CODE;
    }
    event_loop(config, errors)
}

/// Writes a log line to standard error. A Windows release build for the `windows` subsystem has
/// none, so its lines are lost.
pub fn write_stderr_line(line: &str) {
    write_line_to(&mut std::io::stderr().lock(), line.as_bytes());
}

/// Installs the panic hook, which writes to standard error. Only the first call has an effect. Do
/// not call it in tests, where it would hide the messages of failures.
pub fn install_stderr_panic_hook() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    crate::panic_hook::install_in(&INSTALLED, |line| {
        write_line_to(&mut std::io::stderr().lock(), line.as_c_str().to_bytes());
    });
}

/// Ignores errors, which could not be reported anywhere.
fn write_line_to(out: &mut impl std::io::Write, line: &[u8]) {
    let _ = out.write_all(line);
    let _ = out.write_all(b"\n");
}

#[cfg(test)]
mod tests;
