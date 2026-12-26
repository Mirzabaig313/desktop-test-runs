//! What an app gives the host: its root view, declared once with `app!`.

use std::fmt;
use std::sync::Arc;

use framebind_core::plugin::PlatformHalf;
use framebind_core::{App, Density, FlingCurve, HostValues, Locale, Rgba, SystemAccent, View};
use framebind_render::renderer_config::RendererConfig;
use framebind_text::TextPainter;

use crate::host::Log;
use crate::host::init::init_guarded;
use crate::lab_property;

/// A screen the lab property `debug.framebind.renderer` can ask an app to start on, with a key
/// of the form `open=<name>`. It reaches the app only through [`AppConfig::with_lab_root`].
///
/// The iPhone and the Mac take the same keys from the launch argument `--lab`, which any
/// unsandboxed process of the user can pass on a Mac. The lab root's screen replaces the app's
/// normal root, so an unlock screen there is skipped unless the lab root builds it too. An app
/// that ships to users leaves [`RendererConfig::with_lab_override`] off.
///
/// The enum is `#[non_exhaustive]`: a lab root matches it with a fallback arm.
///
/// For Framebind's own lab, [outside the version promise](crate#what-is-promised).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LabScreen {
    /// `open=s6`: the renderer lab's scene S6, a page at rest with one spinner, shown on the
    /// whole surface.
    SmallChangeAtRest,
    /// `open=s2`: the renderer lab's scene S2, a feed of cards at its top, shown on the whole
    /// surface. A user's drag or fling scrolls it.
    CardFeed,
    /// `open=s3`: the renderer lab's scene S3, the card feed with an opaque sheet over its lower
    /// 60% and a dialog, shown on the whole surface with the sheet shown and the dialog closed.
    /// The sheet's "Done" button opens the dialog and the dialog's "Close" button closes it.
    StackedSheets,
    /// `open=s7`: the renderer lab's scene S7, a navigator whose root is the card feed at its
    /// top, shown on the whole surface. Each card's "Open" button pushes a text page with the
    /// navigator's own transition, and the system back pops it.
    Transition,
    /// `open=s9`: the renderer lab's scene S3 with its dialog in the island motion, shown on the
    /// whole surface with the sheet shown and the dialog closed. The sheet's "Done" button opens
    /// the dialog, which grows out of a pill, and the dialog's "Close" button closes it.
    IslandDialog,
    /// `open=s7,dim=blend`: scene S7 as for `open=s7`, with the navigator's dim drawn as a
    /// translucent black layer over the page below and not as a darkened page, for a lab run
    /// that compares the two in one build. `dim=blend` names no other screen.
    TransitionBlendedDim,
    /// `open=https`: the HTTPS lab screen, for the HTTPS plugin's comparison against a direct
    /// platform call. The app's lab root gives that screen the host of the measure server its
    /// build trusts.
    Https,
    /// `open=images`: the gallery's Images page as a screen of its own, for the comparison of
    /// pictures against a native page: a hero, rows of photo thumbnails from the app's assets
    /// and cards of the other picture sources. A fling scrolls the thumbnails.
    Images,
    /// `open=list`: the app's list page at its top, at rest.
    List,
    /// `open=list_flings`: the list page as for `open=list`, for a run with no person. The Apple
    /// host flings it a fixed number of times; the other hosts send no fling of their own, so
    /// there it is `open=list`.
    ListFlings,
    /// `open=text`: the app's page of mixed text, at rest.
    Text,
    /// `open=fields`: the app's page of text fields, with no field focused.
    Fields,
}

/// What [`AppConfig::apply_lab_start`] took from a value.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct LabStarted {
    /// The screen the app starts on, when the value names one.
    pub screen: Option<LabScreen>,
}

/// Builds an app around the root an app gave for a lab screen, with the host's text painter and
/// the host's values.
type LabRootBuild = Box<dyn FnOnce(LabScreen, TextPainter, HostValues) -> App>;

/// What an app gives the host. Build it with [`AppConfig::new`]; it is `#[non_exhaustive]`, so
/// fields can be added without a break.
#[non_exhaustive]
pub struct AppConfig {
    /// Builds the app's [`App`] around its root view, with the host's text painter and the
    /// host's values.
    root: Box<dyn FnOnce(TextPainter, HostValues) -> App>,
    /// Builds the app's [`App`] around the root the app gave for a lab screen, set by
    /// [`AppConfig::with_lab_root`]. The host uses it in place of `root` when the lab property
    /// names a screen.
    lab_root: Option<LabRootBuild>,
    /// Which allocator `app!` installed, as the `app!` line wrote it.
    zero_on_free: ZeroOnFreeChoice,
    /// What the app asks of the renderer; [`RendererConfig::new`] unless the app set it.
    renderer: RendererConfig,
    /// The fling curve the app chose; [`FlingCurve::Host`] unless the app set it.
    fling: FlingCurve,
    /// The app keeps its laid-out text on the move to the background
    /// ([`AppConfig::keep_text_in_background`]); false unless it said so.
    keep_text_in_background: bool,
    /// The app keeps its pictures' encoded bytes through the background
    /// ([`AppConfig::keep_pictures_in_background`]); false unless it said so.
    keep_pictures_in_background: bool,
    /// The app accepts touches another app's window covers
    /// ([`AppConfig::accept_obscured_touches`]); false unless it said so.
    accept_obscured_touches: bool,
    /// The desktop hosts move the app to the background when its window loses the focus
    /// ([`AppConfig::mask_on_focus_loss`]); false unless it said so.
    mask_on_focus_loss: bool,
    /// The page colour of each theme, set by [`AppConfig::with_page_colors`].
    page_colors: Option<fn(bool, Density) -> Rgba>,
    /// The plugins' platform halves written in Rust ([`AppConfig::platform_half`]), in the
    /// order given, at most [`MAX_PLATFORM_HALVES`].
    platform_halves: Vec<Arc<dyn PlatformHalf>>,
    /// The halves given past [`MAX_PLATFORM_HALVES`], dropped as they came; the host logs one
    /// refusal line for each when it starts.
    halves_past_bound: usize,
    /// What the host knows at start ([`AppConfig::with_host_values`]); [`HostValues::new`]
    /// unless the host set them.
    host_values: HostValues,
    /// The window's title and app id ([`AppConfig::with_window_identity`]); the desktop hosts
    /// name the window after the program's file when there is none.
    window_identity: Option<WindowIdentity>,
}

/// The most platform halves one app registers ([`AppConfig::platform_half`]). Past it a half
/// is refused at start, with the fixed log line `plugin_half_refused=too_many`; its channel
/// answers as one with no half.
pub const MAX_PLATFORM_HALVES: usize = 32;

/// The platform halves an app registered, taken out of its config when the host starts.
pub(crate) struct PlatformHalves {
    /// At most [`MAX_PLATFORM_HALVES`], in the order given.
    pub(crate) halves: Vec<Arc<dyn PlatformHalf>>,
    /// How many were given past the bound.
    pub(crate) past_bound: usize,
}

impl AppConfig {
    /// An app whose root view `root()` makes. The host calls it once, when it starts.
    ///
    /// A config built here reads [`ZeroOnFreeChoice::NotDeclared`]; the function that
    /// `app!` emits replaces that with the choice its line wrote.
    pub fn new<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> AppConfig {
        AppConfig {
            root: Box::new(move |text, values| App::with_host_values(text, values, root)),
            lab_root: None,
            zero_on_free: ZeroOnFreeChoice::NotDeclared,
            renderer: RendererConfig::new(),
            fling: FlingCurve::Host,
            keep_text_in_background: false,
            keep_pictures_in_background: false,
            accept_obscured_touches: false,
            mask_on_focus_loss: false,
            page_colors: None,
            platform_halves: Vec::new(),
            halves_past_bound: 0,
            host_values: HostValues::new(),
            window_identity: None,
        }
    }

    /// With what the app asks of the renderer: stage choices, the frame report, and whether the
    /// lab property may change them. A config without this call asks for
    /// [`RendererConfig::new`], which changes nothing about how a frame is drawn. The Android
    /// host passes the config to the Vulkan backend each time a surface is created, after it
    /// has applied the lab property if (and only if) the config allows it.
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

    /// With the fling curve the app wants (D-ANIM-06). A config without this call, or with
    /// [`FlingCurve::Host`], runs flings with the phone's own scroller (`OverScroller`), so lists
    /// glide as the phone's own lists do, tuning by the phone's maker included. With
    /// [`FlingCurve::Spline`] the framework runs its own copy of stock Android's `OverScroller`
    /// formula on every phone, the curve Jetpack Compose follows, and the phone's scroller is not
    /// used; the platform's minimum and maximum fling speeds still apply. On a phone whose
    /// scroller glides longer than the stock formula (the test phone's does on slow swipes), the
    /// spline stops sooner and draws fewer frames. A curve this host does not know (the enum is
    /// `#[non_exhaustive]`) counts as the default, [`FlingCurve::Host`].
    ///
    /// The lab key `fling=spline` of `debug.framebind.renderer` sets the spline for a run, in
    /// place of this choice.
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

    /// With a root for the lab screens the lab property can name (`open=<name>`, see
    /// [`LabScreen`]). When the app allows the lab override
    /// ([`RendererConfig::with_lab_override`]) and the property names a screen, the host builds
    /// the app around `root(screen)` in place of the root given to [`AppConfig::new`]; the
    /// closure runs once, when the host starts. A config without this call ignores `open`: the
    /// host counts the key as an ignored pair and builds the normal root. An app that does not
    /// allow the lab override never has the property read.
    ///
    /// On the iPhone and the Mac the launch argument `--lab open=<name>` names the screen, and on
    /// a Mac any unsandboxed process of the user can pass it. `root(screen)` replaces the app's
    /// normal root, so an unlock screen there is skipped unless the lab root builds it too. An
    /// app that ships to users leaves the lab override off.
    ///
    /// ```
    /// use framebind_host::{AppConfig, LabScreen};
    /// use framebind_render::renderer_config::RendererConfig;
    /// use framebind_core::View;
    /// use framebind_gallery::LabStart;
    ///
    /// let config = AppConfig::new(framebind_gallery::gallery)
    ///     .with_renderer(RendererConfig::new().with_lab_override(true))
    ///     .with_lab_root(|screen| match screen {
    ///         LabScreen::SmallChangeAtRest => LabStart::SmallChangeAtRest.root(),
    ///         LabScreen::CardFeed => LabStart::CardFeed.root(),
    ///         LabScreen::StackedSheets => LabStart::StackedSheets.root(),
    ///         LabScreen::Transition => LabStart::Transition.root(),
    ///         LabScreen::IslandDialog => LabStart::IslandDialog.root(),
    ///         _ => Box::new(framebind_gallery::gallery()) as Box<dyn View>,
    ///     });
    /// # let _ = config;
    /// ```
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised).
    #[must_use]
    pub fn with_lab_root<V: View + 'static>(
        mut self,
        root: impl FnOnce(LabScreen) -> V + 'static,
    ) -> AppConfig {
        self.lab_root = Some(Box::new(move |screen, text, values| {
            App::with_host_values(text, values, move || root(screen))
        }));
        self
    }

    /// This config for the lab property `value` (its bytes without the NUL): the renderer
    /// config the keys set, and the lab root built in place of the normal root when `open`
    /// names a screen and the app gave a lab root. A pair that was not applied, `open` without
    /// a lab root included, is logged to `info` as one count, never as text
    /// ([`lab_property::warning_line`]). A config that does not allow the lab override comes
    /// back unchanged and logs nothing.
    #[doc(hidden)]
    pub fn apply_lab_property(self, value: &[u8], info: &dyn Fn(&str)) -> AppConfig {
        let merged = lab_property::merge(self.renderer, value);
        let mut config = self.with_renderer(merged.renderer);
        if let Some(curve) = merged.fling {
            config = config.with_fling_curve(curve);
        }
        let (config, refused) = config.open_screen(merged.screen);
        let ignored = merged.ignored.saturating_add(refused);
        if ignored > 0 {
            info(&lab_property::warning_line(ignored));
        }
        config
    }

    /// This config for a lab start `value` that may choose a page and the frame report and
    /// nothing else (`open`, `dim=blend` beside `open=s7`, `report`): the launch argument of the
    /// Apple host, which a release build reads. The value is the lab property's, read by the same
    /// parser. It is taken whole or refused whole: `None`, with the config unchanged, for a value
    /// with any pair the parser ignores, any other key, no key at all, a screen no lab root
    /// opens, and an app that does not allow the lab override. It logs nothing.
    #[doc(hidden)]
    #[must_use]
    pub fn apply_lab_start(self, value: &[u8]) -> (AppConfig, Option<LabStarted>) {
        let merged = lab_property::merge(self.renderer, value);
        let taken = self.renderer.allows_lab_override()
            && lab_property::parse(value).chooses_a_start_only()
            && merged.ignored == 0
            && (merged.screen.is_none() || self.lab_root.is_some());
        if !taken {
            return (self, None);
        }
        let (config, _) = self
            .with_renderer(merged.renderer)
            .open_screen(merged.screen);
        let started = LabStarted {
            screen: merged.screen,
        };
        (config, Some(started))
    }

    /// Builds the lab root for `screen`, when there is one to open and the app gave a lab root.
    /// The second value is 1 for a screen with no lab root to open it, and 0 otherwise.
    fn open_screen(mut self, screen: Option<LabScreen>) -> (AppConfig, u32) {
        let Some(screen) = screen else {
            return (self, 0);
        };
        let Some(lab_root) = self.lab_root.take() else {
            return (self, 1);
        };
        self.root = Box::new(move |text, values| lab_root(screen, text, values));
        (self, 0)
    }

    /// Keeps what the app has shown when it moves to the background, for an app that shows
    /// nothing sensitive and wants the fastest return.
    ///
    /// By default the Android host wipes on every move to the background (`onStop`): after
    /// the frame that masks revealed secrets, it runs
    /// [`App::wipe_sensitive`](framebind_core::App::wipe_sensitive) (laid-out text, glyph
    /// atlases, accessibility copies, recycled scenes), gives the accessibility service's
    /// adapter a fresh, empty tree, sends the renderer a purge (the masked frame presented into
    /// up to two more swapchain images, then its instance ring, staging bytes and scenes
    /// overwritten), and draws no frame until the app returns (`onStart`). The first frame
    /// after the return lays out and rasterises every text it shows again.
    ///
    /// With this call the move to the background masks revealed secrets and draws that frame,
    /// as before, and does none of the rest: frames go on while the surface lives, and the
    /// caches keep the text. A wipe the app asks for itself
    /// ([`wipe_sensitive`](framebind_core::wipe_sensitive), a lock) still runs and still
    /// purges the renderer.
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

    /// Whether the app keeps its text on the move to the background.
    pub(crate) fn keeps_text_in_background(&self) -> bool {
        self.keep_text_in_background
    }

    /// Keeps the encoded bytes of the pictures on screen through the move to the background, so
    /// they come back on the return without being read again (a file, an asset, a network
    /// fetch through the app's loader).
    ///
    /// By default the move to the background takes every picture off the GPU and drops it with
    /// its key, its pixels and its encoded bytes, wiped; the return reads and decodes each
    /// picture on screen again from its source. With this call the textures and pixels still
    /// go, and the pictures drawn in the last two frames keep their encoded bytes, wiped when
    /// they drop and at most `MAX_KEPT_ENCODED_BYTES` in all
    /// ([`App::set_keep_pictures_in_background`](framebind_core::App::set_keep_pictures_in_background)).
    /// A lock ([`wipe_sensitive`](framebind_core::wipe_sensitive)) drops them whatever this
    /// says. [`AppConfig::keep_text_in_background`] does not keep pictures; the two switches are
    /// apart.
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

    /// Whether the app keeps its pictures' encoded bytes through the background.
    pub(crate) fn keeps_pictures_in_background(&self) -> bool {
        self.keep_pictures_in_background
    }

    /// Turns off the Android host's drop of obscured touches, for an app whose users rely on a
    /// screen dimmer or a chat bubble that sits over it.
    ///
    /// By default the host drops a touch whose window another app's window covers where the
    /// finger landed (`MotionEvent.FLAG_WINDOW_IS_OBSCURED`), so an overlay cannot tap through
    /// to the app. A finger that lands clean and is covered later has its gesture cancelled
    /// (the app gets a `Cancel`), and a finger that lands covered starts no gesture. A touch
    /// that is covered elsewhere on screen (`FLAG_WINDOW_IS_PARTIALLY_OBSCURED`) passes.
    ///
    /// With this call every touch reaches the app as it did before the filter. The app can
    /// still hide other apps' overlays on Android 12 and later by declaring the
    /// `HIDE_OVERLAY_WINDOWS` permission (see the guide "Building an app").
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

    /// Whether the app accepts touches another app's window covers.
    pub(crate) fn accepts_obscured_touches(&self) -> bool {
        self.accept_obscured_touches
    }

    /// Moves the app to the background whenever its window loses the focus, on the desktop
    /// hosts: masked, its text wiped and the renderer purged, as when the window is minimised or
    /// the session locked. By default a window that lost the focus stays as it is, since a
    /// covered window is one click away. Android and Apple have no such state and ignore it.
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

    /// Whether the app asked for [`AppConfig::mask_on_focus_loss`]; a desktop host reads it
    /// before the config is handed to the core.
    pub fn masks_on_focus_loss(&self) -> bool {
        self.mask_on_focus_loss
    }

    /// With the page colour the platform shows before the app has drawn a frame, for each theme
    /// and density: `page_colors(dark, density)` is the colour of the page behind everything,
    /// normally the installed look's background, which can differ between `Touch` and `Compact`.
    /// The host asks for it, with the density the platform last set, to colour the surface before
    /// a frame covers it (the Apple host's layer at start, and behind a resize), so the window does
    /// not flash another colour. A config without this call gives white, and black in the dark theme,
    /// which is what the app draws when its root sets no background. Once a frame has been drawn
    /// the host answers with that frame's own page colour instead ([`HostCore::page_color`]).
    ///
    /// The colour is opaque in practice, and its alpha is passed on as given.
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

    /// The page colour function the app chose, if it chose one.
    pub(crate) fn page_colors(&self) -> Option<fn(bool, Density) -> Rgba> {
        self.page_colors
    }

    /// Adds a plugin's platform half written in Rust. The host routes its channel's calls,
    /// cancels, listens and unlistens to it, on threads of its own, and every other channel
    /// where it did before (the Android host's Kotlin plugins).
    ///
    /// When the host starts it refuses, with one fixed log line each and no channel name, a
    /// half whose `channel` or `concurrency` panics (`plugin_half_refused=panicked`), a
    /// second half for one channel name (`plugin_half_refused=duplicate`), a half whose
    /// [`concurrency`](PlatformHalf::concurrency) is outside 1 to
    /// [`MAX_HALF_THREADS`](framebind_core::plugin::MAX_HALF_THREADS)
    /// (`plugin_half_refused=concurrency`), and a half past [`MAX_PLATFORM_HALVES`]
    /// (`plugin_half_refused=too_many`). A refused half's channel answers as one with no half.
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

    /// With what the host knows when it starts: the app's folders, the device and the app's
    /// version ([`HostValues`]). A platform host calls it on the app's config before
    /// [`HostCore::new`], which hands the values to the app before its root view is built, so
    /// [`app_folders`](framebind_core::app_folders),
    /// [`device_info`](framebind_core::device_info) and
    /// [`app_version`](framebind_core::app_version) answer from them in the root's build, the
    /// lab root's included. A config without this call gives the app [`HostValues::new`], and
    /// those readers answer `None`. A later call replaces the values of an earlier one, and the
    /// call may come before or after the lab property is applied.
    ///
    /// An app has no reason to call it: the host fills the values from the platform.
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

    /// With the title the desktop hosts give the app's window, and the app id the Linux host
    /// gives it (the Wayland toplevel's), in place of the program's file name. A later call
    /// replaces an earlier one. The Android and Apple hosts do not read it.
    ///
    /// The host checks both values when it starts ([`WindowIdentity`] gives the rules) and
    /// refuses a bad one with the fixed line `start_error=BadWindowIdentity` and
    /// [`START_REFUSED_EXIT_CODE`], naming no value. An app made by `framebind create` gets its
    /// identity from `framebind-desktop.properties` through `framebind_desktop::app!`; one set
    /// here wins over that one.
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

    /// The window's title and app id the app named, if it named them.
    pub fn window_identity(&self) -> Option<WindowIdentity> {
        self.window_identity
    }

    /// With `declared`, the identity an `app!` line read at compile time, when the app named
    /// none itself. Called only by the function `framebind_desktop::app!` emits.
    #[doc(hidden)]
    #[must_use]
    pub fn __with_declared_identity(mut self, declared: Option<WindowIdentity>) -> AppConfig {
        if self.window_identity.is_none() {
            self.window_identity = declared;
        }
        self
    }

    /// The registered halves, taken out before the app is built.
    pub(crate) fn take_platform_halves(&mut self) -> PlatformHalves {
        PlatformHalves {
            halves: std::mem::take(&mut self.platform_halves),
            past_bound: std::mem::take(&mut self.halves_past_bound),
        }
    }

    /// The fling curve the app chose.
    #[doc(hidden)]
    pub fn fling_curve(&self) -> FlingCurve {
        self.fling
    }

    /// What the app asks of the renderer.
    #[doc(hidden)]
    pub fn renderer(&self) -> RendererConfig {
        self.renderer
    }

    /// Whether the app's `app!` line installed `ZeroOnFree`
    /// as the global allocator. It reports what the `app!` line wrote, not which allocator the
    /// process runs: with `zero_on_free = off` the app may declare an allocator of its own, even
    /// a `ZeroOnFree`, and this still reads [`ZeroOnFreeChoice::Off`]. The Android host reads it
    /// in `nativeCreate` ([`ZeroOnFreeChoice`]).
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

    /// Records the choice an `app!` line wrote. Called only by the function `app!` emits; an
    /// app has no reason to call it, and a call by hand changes only what
    /// [`AppConfig::zero_on_free`] reports, never the allocator.
    #[doc(hidden)]
    pub fn __declared_by_app(mut self, zero_on_free: ZeroOnFreeChoice) -> AppConfig {
        self.zero_on_free = zero_on_free;
        self
    }

    /// Builds the app around its root view.
    /// The start values of `Env::locale` and `Env::system_accent` the app is built with: the
    /// host values' (`with_host_values`), else `Locale::UNDETERMINED` and no accent.
    pub(crate) fn start_env(&self) -> (Locale, Option<SystemAccent>) {
        let locale = self.host_values.locale().unwrap_or(Locale::UNDETERMINED);
        (locale, self.host_values.system_accent())
    }

    pub(crate) fn build(self, text: TextPainter) -> App {
        (self.root)(text, self.host_values)
    }
}

impl fmt::Debug for AppConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppConfig")
            .field("lab_root", &self.lab_root.is_some())
            .field("zero_on_free", &self.zero_on_free)
            .field("renderer", &self.renderer)
            .field("platform_halves", &self.platform_halves.len())
            .finish_non_exhaustive()
    }
}

/// Which allocator the app's `app!` line installed. `app!` emits it as the
/// constant `FRAMEBIND_ZERO_ON_FREE`, in the module where the line is written, and records it
/// in the [`AppConfig`] it hands the host ([`AppConfig::zero_on_free`]), so an app and the host can
/// both read it at run time.
///
/// At start the Android host writes the fixed line `zero_on_free=off` to the log for `Off`,
/// and refuses to start for `NotDeclared` (an app that writes the exported function by hand
/// instead of using `app!`): it logs `render_error=AppNotDeclared` and returns no host, so the
/// shell shows its start-up error message.
///
/// The enum is exhaustive on purpose: the host decides on each case, and a new case must not
/// compile until the host handles it (D-SEC-09).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZeroOnFreeChoice {
    /// `app!` installed `ZeroOnFree`, over the system allocator or over
    /// the allocator the line named: every block Rust frees through the global allocator is
    /// zeroed first.
    On,
    /// The line wrote `zero_on_free = off`: `app!` installed no allocator, and freed memory
    /// keeps its bytes unless the app's own allocator wipes them.
    Off,
    /// The config was built with [`AppConfig::new`] outside an `app!` line (a host test, for
    /// example), so it does not know which allocator runs.
    NotDeclared,
}

/// The log line the host writes at start when the app turned zeroing on free off.
pub(crate) const ZERO_ON_FREE_OFF_LINE: &str = "zero_on_free=off";

mod identity;

use identity::BAD_WINDOW_IDENTITY_LINE;
pub use identity::{MAX_APP_ID_BYTES, MAX_WINDOW_TITLE_BYTES, MIN_APP_ID_BYTES, WindowIdentity};

/// Why the host refuses to start an app before building it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartRefusal {
    /// The config does not come from an `app!` line
    /// ([`ZeroOnFreeChoice::NotDeclared`]), so the host cannot know which allocator runs.
    NotDeclaredByApp,
}

impl StartRefusal {
    /// The fixed error line the host logs for this refusal.
    pub fn log_line(self) -> &'static str {
        match self {
            StartRefusal::NotDeclaredByApp => "render_error=AppNotDeclared",
        }
    }
}

/// The host's start-up check of the app's allocator choice, before the app is built: `On`
/// passes silently, `Off` passes and writes `ZERO_ON_FREE_OFF_LINE` to `info`, `NotDeclared`
/// is refused. Android's `nativeCreate`, Apple's `framebind_host_create` and the desktop hosts'
/// [`declared_config`] call it; specs built with [`AppConfig::new`] in host tests never pass
/// through it.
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

/// The exit code of a desktop app whose window closed: the process ended normally.
pub const CLOSED_EXIT_CODE: i32 = 0;

/// The exit code of a desktop app the host refused before building it: its config panicked
/// (`render_error=AppInit`), does not come from an `app!` line (`render_error=AppNotDeclared`)
/// or names a bad [`WindowIdentity`] (`start_error=BadWindowIdentity`). A desktop host returns it
/// too when the system gives it no font (`start_error=NoFonts`).
pub const START_REFUSED_EXIT_CODE: i32 = 2;

/// The exit code of a desktop app built for a target with no desktop host (macOS, through
/// `framebind-desktop`): it starts nothing and writes [`UNSUPPORTED_PLATFORM_LINE`].
pub const UNSUPPORTED_PLATFORM_EXIT_CODE: i32 = 5;

/// The error line written with [`UNSUPPORTED_PLATFORM_EXIT_CODE`].
pub const UNSUPPORTED_PLATFORM_LINE: &str = "start_error=UnsupportedPlatform";

/// A desktop host's first step: calls the function an `app!` line wrote, inside
/// [`init_guarded`], records the line's `choice` in the config, and runs [`check_zero_on_free`].
/// It returns the config to build, or `None` after one fixed line on `errors`:
/// `render_error=AppInit` when `config` panics, or the [`StartRefusal`]'s line.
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

/// A desktop host's start, after its panic hook: [`declared_config`], the check of the config's
/// [`WindowIdentity`] when it has one (a bad one writes `start_error=BadWindowIdentity` on
/// `errors`), then `event_loop` with the config. It returns the event loop's exit code, or
/// [`START_REFUSED_EXIT_CODE`] when the config is refused, in which case the event loop never
/// runs.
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

/// Writes one fixed line to standard error: the desktop hosts' log sink. A failed write has
/// nowhere to be reported, so it is dropped. A Windows release build linked for the `windows`
/// subsystem has no standard error, so its lines are lost (`docs/host-contract.md` §1).
pub fn write_stderr_line(line: &str) {
    write_line_to(&mut std::io::stderr().lock(), line.as_bytes());
}

/// Sets the host's panic hook once per process: each panic writes its `panic_at=` line where
/// [`write_stderr_line`] writes. A host's tests set none, since it would hide a failing test's
/// message.
pub fn install_stderr_panic_hook() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    crate::panic_hook::install_in(&INSTALLED, |line| {
        write_line_to(&mut std::io::stderr().lock(), line.as_c_str().to_bytes());
    });
}

/// Writes `line` and one `\n` to `out`, dropping a failed write.
fn write_line_to(out: &mut impl std::io::Write, line: &[u8]) {
    let _ = out.write_all(line);
    let _ = out.write_all(b"\n");
}

#[cfg(test)]
mod tests;
