//! What the host tells the app about the platform and the user's settings: the toolkit name,
//! the viewport, the font scale and weight, the foreground, the dark setting, the safe area,
//! the keyboard's inset, power saving, the display settings and the density, the fling config
//! and the flings the host runs, colour emoji, the locale, the system accent, and the frame
//! statistics line and report.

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
// Named only by the doc links.
#[cfg(doc)]
use crate::{Env, PlatformRequest};

impl App {
    /// Names the toolkit that accessibility services are told made the tree. The default is
    /// this crate's name; an app that ships the framework under its own name sets that here,
    /// before the first [`App::accessibility_tree`].
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_toolkit_name(&mut self, name: &'static str) {
        self.toolkit_name = name;
    }

    /// Sets the viewport in physical px and its scale (physical px per dp). A scale that is 0,
    /// negative or not finite becomes 1; others are clamped to 0.25..=16. [`Env::window_size`]
    /// becomes the viewport in dp; a call that leaves it as it is writes nothing.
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

    /// Sets the user's font scale: text is laid out and painted at its dp size × `font_scale`
    /// (× the viewport scale, into physical px). NaN becomes 1; others are clamped to 0.5..=3.
    /// A change relayouts every text, as a scale change does.
    pub fn set_font_scale(&mut self, font_scale: f32) {
        let font_scale = if font_scale.is_nan() {
            1.0
        } else {
            font_scale.clamp(MIN_FONT_SCALE, MAX_FONT_SCALE)
        };
        self.tree.borrow_mut().set_font_scale(font_scale);
        let env = self.env;
        self.rt.enter(|| {
            if env.font_scale.get_untracked() != font_scale {
                env.font_scale.set(font_scale);
            }
        });
        self.flush_then_wipe();
    }

    /// Sets the user's font weight adjustment, from the platform's text settings (a bold text
    /// setting is typically +300): text is laid out and drawn at its style's weight plus
    /// `adjustment`, held to 1..=1000 (see `TextStyle::weight` for how a font shows it).
    /// Adjustments past ±999 count as ±999. A change relayouts every text, as a font scale
    /// change does: a variable font's advances change with its weight.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_font_weight_adjustment(&mut self, adjustment: i32) {
        let adjustment = adjustment.clamp(-MAX_FONT_WEIGHT_ADJUSTMENT, MAX_FONT_WEIGHT_ADJUSTMENT);
        self.tree
            .borrow_mut()
            .set_font_weight_adjustment(adjustment);
        self.flush_then_wipe();
    }

    /// Tells the app whether it is in the foreground ([`Env::foreground`]). Only a change
    /// writes the signal; the focus is left as it is, and nothing is redrawn unless a binding
    /// that reads the signal changes something. In the background no
    /// [announcement](crate::announce) is kept (nothing can be spoken from there), and going
    /// there drops (and wipes) those waiting or shown, so none is spoken stale on return. Going
    /// there also drops every fling the host runs ([`App::drop_host_flings`]): they end where
    /// they show, and nothing jumps on return.
    /// It also drops the host actions still waiting ([`open_url`](crate::open_url) and the
    /// others), a link's and a share's text wiped, as the host can carry none out there.
    /// In the same flush it writes [`Env::lifecycle`]: `Background` on false, and on true
    /// `Active` or `Inactive` by the last [`App::set_active`] (only a change writes it).
    /// An effect's panic goes on only after all of that was dropped.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_foreground(&mut self, foreground: bool) {
        // First, so an effect reacting to the change cannot keep one.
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
        // After the flush: whatever its effects did, a panic included, nothing is left.
        if !foreground {
            self.drop_announcements();
            self.drop_host_flings();
            crate::host_actions::drop_pending(&self.outbox);
        }
        if let Err(panic) = flushed {
            resume_unwind(panic);
        }
    }

    /// Tells the app the platform's dark setting ([`Env::system_dark`]). [`Env::dark`] follows
    /// it unless the app chose a theme ([`Env::dark_override`]). Only a change writes the
    /// signal.
    pub fn set_system_dark(&mut self, dark: bool) {
        let env = self.env;
        self.rt.enter(|| {
            if env.system_dark.get_untracked() != dark {
                env.system_dark.set(dark);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app the device's language and region ([`Env::locale`]) on every change; the
    /// start value comes in [`HostValues::with_locale`](crate::HostValues::with_locale). Only a
    /// change writes the signal; a write allocates nothing (the tag is held in the value).
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_locale(&mut self, locale: Locale) {
        let env = self.env;
        self.rt.enter(|| {
            if env.locale.get_untracked() != locale {
                env.locale.set(locale);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app the platform's accent colour ([`Env::system_accent`]) on every change,
    /// `None` when the platform has none; the start value comes in
    /// [`HostValues::with_system_accent`](crate::HostValues::with_system_accent). An accent with
    /// either alpha below 255 is refused and written as `None`: a see-through accent breaks the
    /// contrast a look checks. Only a change writes the signal.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_system_accent(&mut self, accent: Option<SystemAccent>) {
        let accent = SystemAccent::opaque(accent);
        let env = self.env;
        self.rt.enter(|| {
            if env.system_accent.get_untracked() != accent {
                env.system_accent.set(accent);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app the space the system bars cover on each side, in dp ([`Env::safe_area`]).
    /// NaN, infinite and negative sides become 0. Only a change writes the signal.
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
        let env = self.env;
        self.rt.enter(|| {
            if env.safe_area.get_untracked() != area {
                env.safe_area.set(area);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app the height the soft keyboard covers at the window's bottom edge, in dp
    /// ([`Env::keyboard_inset`]): 0 while no soft keyboard is shown. NaN, infinite and negative
    /// values become 0, as a side of [`App::set_safe_area`] does. Only a change writes the
    /// signal. It does not change [`Env::safe_area`]: a host sends the keyboard in both, the
    /// safe area's bottom edge as before and this value on its own. A host that knows no soft
    /// keyboard never calls it, and the value stays 0.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_keyboard_inset(&mut self, dp: f32) {
        let dp = if dp.is_finite() { dp.max(0.0) } else { 0.0 };
        let env = self.env;
        self.rt.enter(|| {
            if env.keyboard_inset.get_untracked() != dp {
                env.keyboard_inset.set(dp);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app whether to use less ([`Env::power_saving`]): true while the system asks
    /// apps to save power or the device is of a low-memory class. Only a change writes the
    /// signal.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_power_saving(&mut self, saving: bool) {
        let env = self.env;
        self.rt.enter(|| {
            if env.power_saving.get_untracked() != saving {
                env.power_saving.set(saving);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app whether the user turned animations off ([`Env::system_reduce_motion`]):
    /// true while the platform's "remove animations" setting is on. [`Env::reduce_motion`]
    /// follows it unless the app chose ([`Env::reduce_motion_override`]). Only a change writes
    /// the signal.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_reduce_motion(&mut self, reduce: bool) {
        let env = self.env;
        self.rt.enter(|| {
            if env.system_reduce_motion.get_untracked() != reduce {
                env.system_reduce_motion.set(reduce);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app whether the user asked for opaque surfaces
    /// ([`Env::reduce_transparency`]). Only a change writes the signal.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_reduce_transparency(&mut self, on: bool) {
        let env = self.env;
        self.rt.enter(|| {
            if env.reduce_transparency.get_untracked() != on {
                env.reduce_transparency.set(on);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app whether the user asked for stronger contrast
    /// ([`Env::increase_contrast`]). Only a change writes the signal.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_increase_contrast(&mut self, on: bool) {
        let env = self.env;
        self.rt.enter(|| {
            if env.increase_contrast.get_untracked() != on {
                env.increase_contrast.set(on);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app whether its screen is recorded, mirrored or shared ([`Env::screen_captured`]).
    /// It hides nothing: [`App::set_secrets_hidden`], called first, does. Only a change writes the
    /// signal.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_screen_captured(&mut self, captured: bool) {
        self.write_if_changed(self.env.screen_captured, captured);
    }

    /// Tells the app whether its secrets are hidden for a capture of the screen
    /// ([`Env::secrets_hidden`]). From this call on no frame draws a secret in the clear while
    /// `hidden` is true, also when the app's own code panics on hearing of it: the paint leaves them
    /// out by itself, whatever a widget does. Only a change writes the signal.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_secrets_hidden(&mut self, hidden: bool) {
        self.tree.borrow_mut().set_hide_secrets(hidden);
        self.write_if_changed(self.env.secrets_hidden, hidden);
    }

    fn write_if_changed(&mut self, signal: Signal<bool>, now: bool) {
        self.rt.enter(|| {
            if signal.get_untracked() != now {
                signal.set(now);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app whether its window is the one the user works in ([`Env::window_active`]): on a
    /// desktop system that draws inactive windows apart, false when another window or another app
    /// comes to the front, and true when it is in front again. Only a change writes the signal.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_window_active(&mut self, active: bool) {
        let env = self.env;
        self.rt.enter(|| {
            if env.window_active.get_untracked() != active {
                env.window_active.set(active);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app whether its window has the keyboard ([`Env::window_focused`]): on a desktop
    /// system that draws the controls of a window without it apart, false when a sheet, a panel or
    /// another window takes the keyboard, and true when the window has it again. Only a change writes
    /// the signal.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_window_focused(&mut self, focused: bool) {
        let env = self.env;
        self.rt.enter(|| {
            if env.window_focused.get_untracked() != focused {
                env.window_focused.set(focused);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app whether the platform blurs what lies behind a surface on this device now
    /// ([`Env::backdrop_blur_available`], which says why no host of the framework calls this): at
    /// start and on every change, by a host whose glass depends on the system's blur. Only a change
    /// writes the signal.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_backdrop_blur_available(&mut self, available: bool) {
        let env = self.env;
        self.rt.enter(|| {
            if env.backdrop_blur_available.get_untracked() != available {
                env.backdrop_blur_available.set(available);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app whether the platform takes the copy of a shown secret
    /// ([`Env::secret_copies`]). A host that drops such a copy says false once, before the first
    /// frame; one that says nothing takes it. Only a change writes the signal.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_secret_copies(&mut self, taken: bool) {
        let env = self.env;
        self.rt.enter(|| {
            if env.secret_copies.get_untracked() != taken {
                env.secret_copies.set(taken);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app whether a text field shows a handle under its caret after a tap
    /// ([`Env::caret_handle`]). A host whose platform shows none says false once, before the first
    /// frame; one that says nothing has it. Only a change writes the signal.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_caret_handle(&mut self, shown: bool) {
        let env = self.env;
        self.rt.enter(|| {
            if env.caret_handle.get_untracked() != shown {
                env.caret_handle.set(shown);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app how close together to set its controls ([`Env::density`]): the host
    /// chooses [`Density::Compact`] for a window used with a mouse or a trackpad and
    /// [`Density::Touch`] for fingers. Only a change writes the signal, and then
    /// [`Env::touch_input`] too, which holds until the next press or key.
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

    /// Tells the app how a scroll view's fling moves ([`Env::fling`]), and the speed a swipe
    /// row's release is capped at (its `max_speed`): the host calls it once at start with its
    /// platform's curve and fling speed limits, and again when they change.
    /// Limits that are not finite, not above 0 or out of order (`min_speed` above `max_speed`)
    /// are replaced by [`FlingConfig::default`]'s; the curve is kept. Only a change writes the
    /// signal.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_fling_config(&mut self, config: FlingConfig) {
        // Checked before the comparison: a NaN limit never equals itself, so an unchecked
        // config would write on every call.
        let config = config.checked();
        let env = self.env;
        self.rt.enter(|| {
            if env.fling.get_untracked() != config {
                env.fling.set(config);
            }
        });
        self.flush_then_wipe();
    }

    /// Tells the app which keys a focused field has on this platform beside the ones of every
    /// platform ([`FieldKeyRules`]). The host calls it once at start; neither rule holds
    /// before.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_field_key_rules(&mut self, rules: FieldKeyRules) {
        self.field_key_rules = rules;
    }

    /// Hands the app the host's report on one fling it runs ([`HostFling`](crate::HostFling)):
    /// `travelled` dp since its start, forwards along its axis, at `speed` dp/s now, for the
    /// frame at `time_ns`. The host calls it before each [`App::frame`], once per fling it runs
    /// (a first report of 0, or a final position repeated, is fine). The fling's handle sees
    /// it from [`HostFling::sample`](crate::HostFling::sample) in that frame.
    ///
    /// A report for an id no fling holds now (stopped, ended, dropped, never started) is
    /// ignored, as is one with a `travelled` or `speed` not finite, whatever its state (a
    /// `Finished` one so ignored leaves the fling to the watchdog). Neither `travelled` nor
    /// `time_ns` goes back within a fling, and a negative `speed` is 0. The host checks the
    /// time as an event's. [`FlingState::Finished`] or [`FlingState::Dropped`] ends the fling:
    /// the host sends no more and needs no [`PlatformRequest::FlingStop`]. Writes no signal
    /// and touches no heap, so it asks for no frame: the fling's ticker already does.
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

    /// Drops every fling the host runs: each ends as [`FlingState::Dropped`] where it last was
    /// (its handle's [`sample`](crate::HostFling::sample) says so, timed at the last frame),
    /// and a [`PlatformRequest::FlingStop`] is queued for each. The content stays where it
    /// shows. The host calls it when the display density changes (a report's px would be read
    /// at the wrong scale); [`App::set_foreground`] calls it on the way to the background, where
    /// a platform scroller would run on and jump on return.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn drop_host_flings(&mut self) {
        self.flings.drop_all(self.clock.frame_ns(), &self.outbox);
    }

    /// Tells the app whether emoji draw in colour ([`Env::color_emoji`]): false when an emoji
    /// had neither a colour nor an outline, so it was left blank. Only a change writes the
    /// signal.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_color_emoji(&mut self, color: bool) {
        let env = self.env;
        self.rt.enter(|| {
            if env.color_emoji.get_untracked() != Some(color) {
                env.color_emoji.set(Some(color));
            }
        });
        self.flush_then_wipe();
    }

    /// Whether the app shows the frame statistics line ([`Env::show_frame_stats`]), read
    /// without tracking: a platform formats a line for [`App::set_frame_stats`] only then.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn shows_frame_stats(&self) -> bool {
        let show = self.env.show_frame_stats;
        self.rt.enter(|| show.get_untracked())
    }

    /// Gives the app the platform's frame statistics line ([`Env::frame_stats`]). Only a
    /// change writes the signal. A platform sends one only while
    /// [`App::shows_frame_stats`] is true.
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

    /// Gives the app the platform's latest frame report ([`Env::frame_report`]): numbers only.
    /// Ignored while [`App::shows_frame_stats`] is false, so an app that shows no statistics
    /// writes no signal for them. Only a change writes the signal, and a report alone asks for
    /// no frame: what reads it repaints in a frame that is drawn anyway.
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
