//! How a scroll view's fling moves, and the flings a host runs with its platform's own scroller.

mod host;
mod table;
#[cfg(test)]
mod tests;

pub use host::{
    FlingAxis, FlingId, FlingSample, FlingState, HostFling, MAX_HOST_FLINGS, host_fling,
};
pub(crate) use table::{HostFlings, host_flings};

const DEFAULT_MIN_SPEED: f32 = 20.0;
const DEFAULT_MAX_SPEED: f32 = 8_000.0;

/// How a scroll view's fling moves. The host sets it with
/// [`App::set_fling_config`](crate::App::set_fling_config), and a scroll view reads it from
/// [`Env::fling`](crate::Env::fling) at each release.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct FlingConfig {
    /// The motion a fling follows.
    pub curve: FlingCurve,
    /// A release slower than this, in dp/s, does not fling.
    pub min_speed: f32,
    /// A faster release flings at this speed, in dp/s.
    pub max_speed: f32,
}

impl FlingConfig {
    /// A config with the values as given. [`FlingConfig::checked`] makes the limits usable.
    #[must_use]
    pub const fn new(curve: FlingCurve, min_speed: f32, max_speed: f32) -> FlingConfig {
        FlingConfig {
            curve,
            min_speed,
            max_speed,
        }
    }

    /// This config with usable limits. If they are not finite, not above 0 or out of order, both
    /// are replaced by the defaults. The curve is kept.
    ///
    /// [`App::set_fling_config`](crate::App::set_fling_config) stores a checked config, but an app
    /// may write [`Env::fling`](crate::Env::fling) directly. Call this before using the limits,
    /// since `f32::clamp` panics on NaN or reversed bounds.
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
    /// [`FlingCurve::Spline`], from 20 dp/s, capped at 8,000 dp/s.
    fn default() -> FlingConfig {
        FlingConfig::new(FlingCurve::Spline, DEFAULT_MIN_SPEED, DEFAULT_MAX_SPEED)
    }
}

/// Which motion a fling follows. Treat a curve you do not know as [`FlingCurve::Spline`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub enum FlingCurve {
    /// The spline of Android's `OverScroller`, run in the framework.
    #[default]
    Spline,
    /// The host runs each fling with its platform's own scroller. A scroll view starts one with
    /// [`HostFling::start`] and follows its [`HostFling::sample`]. Beyond [`MAX_HOST_FLINGS`]
    /// flings at once it runs the spline.
    ///
    /// A host that sets this must carry out
    /// [`PlatformRequest::FlingStart`](crate::PlatformRequest::FlingStart) and
    /// [`PlatformRequest::FlingStop`](crate::PlatformRequest::FlingStop), and call
    /// [`App::report_fling`](crate::App::report_fling) for every running fling before each frame. A
    /// fling with no report for three frames is dropped where it shows.
    Host,
    /// UIKit's normal deceleration: the speed is multiplied by 0.998 every millisecond, so a fling
    /// at 1,000 dp/s goes about 500 dp. The scroll view of `framebind-widgets` runs it.
    Decay,
}
