//! Framebind's own lab: the screens a lab value can start an app on, and what the value does to the
//! app's config. It is part of a build with the crate's `lab` feature only.

use framebind_core::{App, HostValues, View};
#[cfg(doc)]
use framebind_render::renderer_config::RendererConfig;
use framebind_text::TextPainter;

use super::{AppConfig, CaptureHiding};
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
    /// `open=glass_weight`: the renderer lab's calibration scene of the glass pass, one glass surface over
    /// a checker, drawn for 600 frames and then at rest. With `replay` and `glass=again` the log holds the
    /// figures the glass weight of the cost model is worked out from.
    GlassWeight,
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
pub(super) type LabRootBuild = Box<dyn FnOnce(LabScreen, TextPainter, HostValues) -> App>;

impl AppConfig {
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

    /// This config for a lab start `value` that may choose a page, the frame report and
    /// whether a capture shows the app, and nothing else (`open`, `dim=blend` beside `open=s7`,
    /// `report`, `capture=show`): the launch argument of the
    /// Apple host, which a release build reads. The value is the lab property's, read by the same
    /// parser. It is taken whole or refused whole: `None`, with the config unchanged, for a value
    /// with any pair the parser ignores, any other key, no key at all, a screen no lab root
    /// opens, and an app that does not allow the lab override. It logs nothing.
    #[doc(hidden)]
    #[must_use]
    pub fn apply_lab_start(self, value: &[u8]) -> (AppConfig, Option<LabStarted>) {
        let merged = lab_property::merge(self.renderer, value);
        let parsed = lab_property::parse(value);
        let taken = self.renderer.allows_lab_override()
            && parsed.chooses_a_start_only()
            && merged.ignored == 0
            && (merged.screen.is_none() || self.lab_root.is_some());
        if !taken {
            return (self, None);
        }
        let hiding = match parsed.show_in_capture {
            Some(true) => CaptureHiding::Nothing,
            _ => self.hide_in_capture,
        };
        let (config, _) = self
            .hide_in_capture(hiding)
            .with_renderer(merged.renderer)
            .open_screen(merged.screen);
        let started = LabStarted {
            screen: merged.screen,
        };
        (config, Some(started))
    }

    /// Builds the lab root for `screen`, when there is one to open and the app gave a lab root.
    /// The second value is 1 for a screen with no lab root to open it, and 0 otherwise.
    pub(super) fn open_screen(mut self, screen: Option<LabScreen>) -> (AppConfig, u32) {
        let Some(screen) = screen else {
            return (self, 0);
        };
        let Some(lab_root) = self.lab_root.take() else {
            return (self, 1);
        };
        self.root = Box::new(move |text, values| lab_root(screen, text, values));
        (self, 0)
    }
}
