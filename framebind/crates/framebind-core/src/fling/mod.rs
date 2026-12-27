//! How a scroll view's fling moves, as the host says (D-ANIM-06, D-IOS-10): one host-set
//! value, [`Env::fling`](crate::Env::fling), read by a scroll view at each release; and the
//! flings a host runs with its platform's own scroller under [`FlingCurve::Host`]
//! ([`HostFling`]), started and stopped through [`PlatformRequest`](crate::PlatformRequest) and reported back with
//! [`App::report_fling`](crate::App::report_fling) before each frame.

mod host;
mod table;
#[cfg(test)]
mod tests;

pub use host::{
    FlingAxis, FlingId, FlingSample, FlingState, HostFling, MAX_HOST_FLINGS, host_fling,
};
pub(crate) use table::{HostFlings, host_flings};

/// Today's slowest release that flings, in dp/s: [`FlingConfig::default`]'s `min_speed`.
const DEFAULT_MIN_SPEED: f32 = 20.0;
/// Today's cap on release speeds, in dp/s: [`FlingConfig::default`]'s `max_speed`.
const DEFAULT_MAX_SPEED: f32 = 8_000.0;

/// How a scroll view's fling moves, as the host says (D-ANIM-06, D-IOS-10). The host sets it
/// with [`App::set_fling_config`](crate::App::set_fling_config); a scroll view reads it at each
/// release from [`Env::fling`](crate::Env::fling). A host that never sets it gets the default:
/// [`FlingCurve::Spline`], 20 and 8,000 dp/s.
///
/// More fields may come, so outside this crate it is built with [`FlingConfig::new`]; the
/// fields stay readable and assignable.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct FlingConfig {
    /// The motion a fling follows.
    pub curve: FlingCurve,
    /// The slowest release that flings, in dp/s: a release slower than this does not fling.
    /// The Android host sends the platform's minimum fling velocity;
    /// [`App::set_fling_config`](crate::App::set_fling_config) holds it finite, above 0 and at
    /// most [`FlingConfig::max_speed`].
    pub min_speed: f32,
    /// The cap on release speeds, in dp/s: a faster release flings at this speed. The Android
    /// host sends the platform's maximum fling velocity;
    /// [`App::set_fling_config`](crate::App::set_fling_config) holds it finite, above 0 and at
    /// least [`FlingConfig::min_speed`].
    pub max_speed: f32,
}

impl FlingConfig {
    /// A config of `curve`, flinging releases from `min_speed` dp/s and capping them at
    /// `max_speed` dp/s. The values are kept as given;
    /// [`App::set_fling_config`](crate::App::set_fling_config) replaces limits that are not
    /// finite, not above 0 or out of order with the default's.
    #[must_use]
    pub const fn new(curve: FlingCurve, min_speed: f32, max_speed: f32) -> FlingConfig {
        FlingConfig {
            curve,
            min_speed,
            max_speed,
        }
    }

    /// This config with usable limits: both finite and above 0 and `min_speed <= max_speed`
    /// (equal is fine), or else both of [`FlingConfig::default`]'s limits. The curve is kept.
    ///
    /// [`Env::fling`](crate::Env::fling) is a signal an app can also write directly, unchecked:
    /// read it through this before using its limits (`f32::clamp` panics on NaN or reversed
    /// bounds). [`App::set_fling_config`](crate::App::set_fling_config) stores what this returns.
    #[must_use]
    pub fn checked(self) -> FlingConfig {
        let usable = |v: f32| v.is_finite() && v > 0.0;
        if usable(self.min_speed) && usable(self.max_speed) && self.min_speed <= self.max_speed {
            self
        } else {
            FlingConfig::new(self.curve, DEFAULT_MIN_SPEED, DEFAULT_MAX_SPEED)
        }
    }
}

impl Default for FlingConfig {
    /// Today's fling: [`FlingCurve::Spline`], releases from 20 dp/s fling, capped at 8,000 dp/s.
    fn default() -> FlingConfig {
        FlingConfig::new(FlingCurve::Spline, DEFAULT_MIN_SPEED, DEFAULT_MAX_SPEED)
    }
}

/// Which motion a fling follows. More curves may come, so a `match` on it outside this crate
/// needs a wildcard arm; a scroll view treats a curve it does not know as
/// [`FlingCurve::Spline`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub enum FlingCurve {
    /// Stock Android's `OverScroller` spline, run in the framework (D-ANIM-03). The default.
    #[default]
    Spline,
    /// The host runs each fling with its platform's own scroller and reports where it is every
    /// frame. A scroll view starts one with [`HostFling::start`] and follows its
    /// [`HostFling::sample`]; a ninth fling at once ([`MAX_HOST_FLINGS`]) runs the spline.
    ///
    /// A host that sets this promises to carry out [`PlatformRequest::FlingStart`](crate::PlatformRequest::FlingStart) and
    /// [`PlatformRequest::FlingStop`](crate::PlatformRequest::FlingStop), and to call
    /// [`App::report_fling`](crate::App::report_fling) for every fling it runs before each
    /// frame until the fling finishes or is stopped. A host that sets it and stays silent has
    /// each fling dropped by the watchdog after three frames with no report: the content stops
    /// where it shows.
    Host,
    /// UIKit's normal deceleration: the speed is multiplied by 0.998 every millisecond. Left to
    /// run out, a fling travels about 0.4995 times its release speed in distance (the speed in
    /// dp/s gives dp: 1,000 dp/s goes about 500 dp). The scroll view of `framebind-widgets` runs
    /// it in the framework, for touch releases and trackpad releases alike, until the speed is
    /// under half a dp per second; no code in this crate runs the motion.
    Decay,
}
