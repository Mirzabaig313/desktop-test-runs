//! The screens a lab value can start an app on, and how such a value changes the app's config.
//! Built with the `lab` feature only.

use framebind_core::{App, HostValues, View};
#[cfg(doc)]
use framebind_render::renderer_config::RendererConfig;
use framebind_text::TextPainter;

use super::{AppConfig, CaptureHiding};
use crate::lab_property;

/// A screen for the lab property's key `open`. An app builds it with [`AppConfig::with_lab_root`].
///
/// For Framebind's own lab, [outside the version promise](crate#what-is-promised).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LabScreen {
    /// `open=s6`: a page at rest with one spinner.
    SmallChangeAtRest,
    /// `open=s2`: a feed of cards, at its top.
    CardFeed,
    /// `open=s3`: the card feed under an open sheet. The sheet's "Done" button opens a dialog, and
    /// "Close" closes it.
    StackedSheets,
    /// `open=s7`: a navigator over the card feed. A card's "Open" button pushes a page, and back
    /// pops it.
    Transition,
    /// `open=s9`: like `open=s3`, with a dialog that grows out of a pill.
    IslandDialog,
    /// `open=s7,dim=blend`: like `open=s7`, with the dim drawn as a translucent layer over the page
    /// below.
    TransitionBlendedDim,
    /// `open=glass_weight`: one glass surface over a checker, drawn for 600 frames. With `replay`
    /// and `glass=again` it measures the cost of glass.
    GlassWeight,
    /// `open=https`: compares the HTTPS plugin with a direct platform call.
    Https,
    /// `open=images`: the gallery's Images page.
    Images,
    /// `open=list`: the list page, at its top.
    List,
    /// `open=list_flings`: the list page, which the Apple host flings a fixed number of times. On
    /// other hosts the same as `open=list`.
    ListFlings,
    /// `open=text`: the page of mixed text.
    Text,
    /// `open=fields`: the page of text fields, none focused.
    Fields,
}

/// The result of [`AppConfig::apply_lab_start`].
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct LabStarted {
    /// The screen that the app starts on, if the value names one.
    pub screen: Option<LabScreen>,
}

pub(super) type LabRootBuild = Box<dyn FnOnce(LabScreen, TextPainter, HostValues) -> App>;

impl AppConfig {
    /// Sets a root for the lab screens ([`LabScreen`]). If the app allows the lab override
    /// ([`RendererConfig::with_lab_override`]) and the lab property names a screen, the host builds
    /// the app around `root(screen)` instead of its normal root. Without this call the key `open`
    /// is ignored.
    ///
    /// The lab root replaces an unlock screen too. On a Mac any unsandboxed process of the user can
    /// pass `--lab open=<name>`, so an app for users must leave the override off.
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

    /// Applies the lab property `value`, without its NUL. Pairs that are ignored are logged to
    /// `info` as a count. If the app does not allow the lab override, nothing changes.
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

    /// Applies a lab `value` that only chooses the start: `open`, `dim`, `report` and `capture`. A
    /// release build of the Apple host reads this from its launch argument. The value is taken as a
    /// whole or not at all: `None` if any other key or an ignored pair is in it, if there is no lab
    /// root for its screen, or if the app does not allow the lab override.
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

    /// Builds the lab root for `screen`. The number is 1 if there is no lab root for it, else 0.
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
