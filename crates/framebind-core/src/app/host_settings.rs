//! What the host tells the app about the platform and the user's settings.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use framebind_layout::Edges;

use super::lifecycle::write_lifecycle;
use super::{
    App, MAX_FONT_SCALE, MAX_FONT_WEIGHT_ADJUSTMENT, MAX_SCALE, MIN_FONT_SCALE, MIN_SCALE,
};
use crate::fling::{FlingConfig, FlingId, FlingState};
use crate::lifecycle::Lifecycle;
use crate::locale::Locale;
use crate::system_accent::SystemAccent;
use crate::{Density, FieldKeyRules, FrameReport, Signal, WindowSize};
#[cfg(doc)]
use crate::{Env, PlatformRequest};

impl App {
    /// Names the toolkit reported to accessibility services, by default this crate's name. Set
    /// before the first [`App::accessibility_tree`].
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_toolkit_name(&mut self, name: &'static str) {
        self.toolkit_name = name;
    }

    /// Sets the viewport in physical px and its scale in physical px per dp. A scale that is 0,
    /// negative or not finite becomes 1. Others are clamped to 0.25..=16. [`Env::window_size`]
    /// becomes the viewport in dp.
    pub fn set_viewport(&mut self, width_px: u32, height_px: u32, scale: f32) {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale.clamp(MIN_SCALE, MAX_SCALE)
        } else {
            1.0
        };
        {
            let mut tree = self.tree.borrow_mut();
            if self.viewport != (width_px, height_px) {
                self.viewport = (width_px, height_px);
                tree.layout_dirty = true;
                tree.paint_dirty = true;
                tree.a11y_dirty = true;
            }
            tree.set_scale(scale);
        }
        let env = self.env;
        self.rt.enter(|| {
            if env.scale.get_untracked() != scale {
                env.scale.set(scale);
            }
            let window = WindowSize::new(width_px as f32 / scale, height_px as f32 / scale);
            if env.window_size.get_untracked() != window {
                env.window_size.set(window);
            }
        });
        self.flush_then_wipe();
    }

    /// Sets the user's font scale, a factor on every text size. NaN becomes 1. Others are clamped
    /// to 0.5..=3. A change lays out every text again.
    pub fn set_font_scale(&mut self, font_scale: f32) {
        let font_scale = if font_scale.is_nan() {
            1.0
        } else {
            font_scale.clamp(MIN_FONT_SCALE, MAX_FONT_SCALE)
        };
        self.tree.borrow_mut().set_font_scale(font_scale);
        self.write_if_changed(self.env.font_scale, font_scale);
    }

    /// Sets the user's font weight adjustment, which is added to every style's weight. A bold text
    /// setting is typically +300. Clamped to -999..=999, and the resulting weight to 1..=1000. A
    /// change lays out every text again.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_font_weight_adjustment(&mut self, adjustment: i32) {
        let adjustment = adjustment.clamp(-MAX_FONT_WEIGHT_ADJUSTMENT, MAX_FONT_WEIGHT_ADJUSTMENT);
        self.tree
            .borrow_mut()
            .set_font_weight_adjustment(adjustment);
        self.flush_then_wipe();
    }

    /// Tells the app whether it is in the foreground ([`Env::foreground`] and [`Env::lifecycle`]).
    /// The focus stays as it is.
    ///
    /// Going to the background drops the [announcements](crate::announce) waiting or shown, every
    /// fling the host runs ([`App::drop_host_flings`]) and the host actions still waiting, such as
    /// [`open_url`](crate::open_url). Links and shared texts are wiped. An effect's panic is raised
    /// only after that.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_foreground(&mut self, foreground: bool) {
        // First, so that an effect reacting to the change cannot keep one.
        self.announcer.set_foreground(foreground);
        let env = self.env;
        let lifecycle = Lifecycle::of(foreground, self.active);
        self.rt.enter(|| {
            if env.foreground.get_untracked() != foreground {
                env.foreground.set(foreground);
            }
            write_lifecycle(env, lifecycle);
        });
        let flushed = catch_unwind(AssertUnwindSafe(|| self.flush_then_wipe()));
        if !foreground {
            self.drop_announcements();
            self.drop_host_flings();
            crate::host_actions::drop_pending(&self.outbox);
        }
        if let Err(panic) = flushed {
            resume_unwind(panic);
        }
    }

    /// Tells the app the platform's dark setting ([`Env::system_dark`]). [`Env::dark`] follows it
    /// unless the app chose a theme ([`Env::dark_override`]).
    pub fn set_system_dark(&mut self, dark: bool) {
        self.write_if_changed(self.env.system_dark, dark);
    }

    /// Tells the app that the device's language and region changed ([`Env::locale`]). The start
    /// value comes in [`HostValues::with_locale`](crate::HostValues::with_locale).
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_locale(&mut self, locale: Locale) {
        self.write_if_changed(self.env.locale, locale);
    }

    /// Tells the app that the platform's accent colour changed ([`Env::system_accent`]), `None`
    /// when it has none. The start value comes in
    /// [`HostValues::with_system_accent`](crate::HostValues::with_system_accent).
    ///
    /// An accent with an alpha below 255 becomes `None`: a see-through accent breaks the contrast a
    /// look checks.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_system_accent(&mut self, accent: Option<SystemAccent>) {
        let accent = SystemAccent::opaque(accent);
        self.write_if_changed(self.env.system_accent, accent);
    }

    /// Tells the app the space the system bars cover on each side, in dp ([`Env::safe_area`]).
    /// Sides that are negative or not finite become 0.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_safe_area(&mut self, area: Edges) {
        let side = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let area = Edges {
            top: side(area.top),
            end: side(area.end),
            bottom: side(area.bottom),
            start: side(area.start),
        };
        self.write_if_changed(self.env.safe_area, area);
    }

    /// Tells the app the height the soft keyboard covers at the window's bottom edge, in dp
    /// ([`Env::keyboard_inset`]). A height that is negative or not finite becomes 0. Does not
    /// change [`Env::safe_area`]: the host includes the keyboard in its bottom edge too.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_keyboard_inset(&mut self, dp: f32) {
        let dp = if dp.is_finite() { dp.max(0.0) } else { 0.0 };
        self.write_if_changed(self.env.keyboard_inset, dp);
    }

    /// Tells the app whether to use less power ([`Env::power_saving`]): true while the system asks
    /// apps to save power, or on a low-memory device.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_power_saving(&mut self, saving: bool) {
        self.write_if_changed(self.env.power_saving, saving);
    }

    /// Tells the app whether the user turned animations off ([`Env::system_reduce_motion`]).
    /// [`Env::reduce_motion`] follows it unless the app chose ([`Env::reduce_motion_override`]).
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_reduce_motion(&mut self, reduce: bool) {
        self.write_if_changed(self.env.system_reduce_motion, reduce);
    }

    /// Tells the app whether the user asked for opaque surfaces ([`Env::reduce_transparency`]).
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_reduce_transparency(&mut self, on: bool) {
        self.write_if_changed(self.env.reduce_transparency, on);
    }

    /// Tells the app whether the user asked for stronger contrast ([`Env::increase_contrast`]).
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_increase_contrast(&mut self, on: bool) {
        self.write_if_changed(self.env.increase_contrast, on);
    }

    /// Tells the app whether its screen is recorded, mirrored or shared ([`Env::screen_captured`]).
    /// It hides nothing: call [`App::set_secrets_hidden`] first.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_screen_captured(&mut self, captured: bool) {
        self.write_if_changed(self.env.screen_captured, captured);
    }

    /// Hides the app's secrets for a capture of the screen ([`Env::secrets_hidden`]). While
    /// `hidden` is true, the paint itself leaves secrets out of every frame, whatever a widget does
    /// and even if app code panics on the change.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_secrets_hidden(&mut self, hidden: bool) {
        self.tree.borrow_mut().set_hide_secrets(hidden);
        self.write_if_changed(self.env.secrets_hidden, hidden);
    }

    /// Writes `now` to `signal` when it differs, then runs the effects.
    pub(super) fn write_if_changed<T: Clone + PartialEq>(&mut self, signal: Signal<T>, now: T) {
        self.rt.enter(|| {
            if signal.get_untracked() != now {
                signal.set(now);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app whether its window is the frontmost one ([`Env::window_active`]), for a
    /// desktop system that draws inactive windows differently.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_window_active(&mut self, active: bool) {
        self.write_if_changed(self.env.window_active, active);
    }

    /// Tells the app whether its window has the keyboard ([`Env::window_focused`]), for a desktop
    /// system that draws the controls of a window without it differently.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_window_focused(&mut self, focused: bool) {
        self.write_if_changed(self.env.window_focused, focused);
    }

    /// Tells the app whether the platform blurs what lies behind a surface
    /// ([`Env::backdrop_blur_available`]). For a host whose glass depends on the system's blur.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_backdrop_blur_available(&mut self, available: bool) {
        self.write_if_changed(self.env.backdrop_blur_available, available);
    }

    /// Tells the app whether the platform accepts the copy of a shown secret
    /// ([`Env::secret_copies`]). A host that drops such copies says false once, before the first
    /// frame.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_secret_copies(&mut self, taken: bool) {
        self.write_if_changed(self.env.secret_copies, taken);
    }

    /// Tells the app whether a text field shows a handle under its caret after a tap
    /// ([`Env::caret_handle`]). A host whose platform shows none says false once, before the first
    /// frame.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_caret_handle(&mut self, shown: bool) {
        self.write_if_changed(self.env.caret_handle, shown);
    }

    /// Sets how close together controls are ([`Env::density`]): [`Density::Compact`] for a mouse or
    /// a trackpad, [`Density::Touch`] for fingers. A change also sets [`Env::touch_input`] until
    /// the next press or key.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_density(&mut self, density: Density) {
        let env = self.env;
        self.rt.enter(|| {
            if env.density.get_untracked() != density {
                env.density.set(density);
                env.touch_input.set(density == Density::Touch);
            }
        });
        self.flush_then_wipe();
    }

    /// Sets how a scroll view's fling moves ([`Env::fling`]) and the speed a swipe row's release is
    /// capped at. The host calls it at start and when the platform's values change.
    ///
    /// Speed limits that are not finite, not above 0 or out of order are replaced by the defaults.
    /// The curve is kept.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_fling_config(&mut self, config: FlingConfig) {
        // Checked before the comparison: a NaN limit never equals itself.
        let config = config.checked();
        self.write_if_changed(self.env.fling, config);
    }

    /// Sets which keys a focused field takes on this platform in addition to the common ones. The
    /// host calls it once at start.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_field_key_rules(&mut self, rules: FieldKeyRules) {
        self.field_key_rules = rules;
    }

    /// Reports on a fling the host runs ([`HostFling`](crate::HostFling)): `travelled` dp forwards
    /// since its start, at `speed` dp/s, for the frame at `time_ns`. The host calls it for each
    /// such fling before each [`App::frame`].
    ///
    /// A report for an id no fling holds is ignored, and so is one with a value that is not finite.
    /// Within a fling neither `travelled` nor `time_ns` goes back, and a negative `speed` counts as
    /// 0. After [`FlingState::Finished`] or [`FlingState::Dropped`] the host sends no more, and
    /// gets no [`PlatformRequest::FlingStop`].
    ///
    /// Asks for no frame, since the fling's ticker already does.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn report_fling(
        &mut self,
        id: FlingId,
        travelled: f32,
        speed: f32,
        state: FlingState,
        time_ns: i64,
    ) {
        self.flings.report(id, travelled, speed, state, time_ns);
    }

    /// Ends every fling the host runs as [`FlingState::Dropped`] where it last was, and queues a
    /// [`PlatformRequest::FlingStop`] for each. The host calls it when the display density changes,
    /// because later reports would be at the wrong scale.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn drop_host_flings(&mut self) {
        self.flings.drop_all(self.clock.frame_ns(), &self.outbox);
    }

    /// Tells the app whether emoji draw in colour ([`Env::color_emoji`]): false when an emoji was
    /// left blank for want of a colour and an outline glyph.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_color_emoji(&mut self, color: bool) {
        self.write_if_changed(self.env.color_emoji, Some(color));
    }

    /// Whether the app shows the frame statistics line ([`Env::show_frame_stats`]). The host
    /// formats a line only then.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn shows_frame_stats(&self) -> bool {
        let show = self.env.show_frame_stats;
        self.rt.enter(|| show.get_untracked())
    }

    /// Gives the app the frame statistics line ([`Env::frame_stats`]).
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_frame_stats(&mut self, line: String) {
        let env = self.env;
        self.rt.enter(|| {
            if env.frame_stats.with(|s| *s != line) {
                env.frame_stats.set(line);
            }
        });
        self.flush_then_wipe();
    }

    /// Gives the app the latest frame report ([`Env::frame_report`]). Ignored while
    /// [`App::shows_frame_stats`] is false. A report alone asks for no frame.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_frame_report(&mut self, report: FrameReport) {
        if !self.shows_frame_stats() {
            return;
        }
        let env = self.env;
        self.rt.enter(|| {
            if env.frame_report.with(|r| *r != Some(report)) {
                env.frame_report.set(Some(report));
            }
        });
        self.flush_then_wipe();
    }
}
