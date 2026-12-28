//! Flings run by the platform's own scroller: its limits and each frame's reports come in here.
//! Start and stop requests go out through `ime::encode`.
//!
//! Kotlin's numbers are px, the app's are dp. A report that fails a check is ignored without a log
//! line. A host that sends only bad ones shows as a fling that stops.

use framebind_core::{App, FlingConfig, FlingCurve, FlingId, FlingState, MAX_HOST_FLINGS};

use super::Host;
use framebind_host::host::touch_time;

/// Floats per fling in `nativeFlingSamples`' array: `[id, travelled px, speed px/s, state]`.
pub const SAMPLE_FLOATS: usize = 4;
/// One entry per host-fling slot.
pub const MAX_SAMPLE_FLOATS: usize = SAMPLE_FLOATS * MAX_HOST_FLINGS;

const STATE_MOVING: f32 = 0.0;
const STATE_FINISHED: f32 = 1.0;
const STATE_DROPPED: f32 = 2.0;
/// Every fling id is below this, and every whole `f32` below it is exact.
const ID_LIMIT: f32 = 16_777_216.0;

/// From `ViewConfiguration`, in px/s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FlingLimitsPx {
    enabled: bool,
    min_px: i32,
    max_px: i32,
}

impl FlingLimitsPx {
    /// The platform's scroller runs unless the app chose the spline or Kotlin disabled it. Bad
    /// limits pass through: `App::set_fling_config` replaces them with the defaults.
    fn config(self, density: f32, chose: FlingCurve) -> FlingConfig {
        let curve = match chose {
            FlingCurve::Spline => FlingCurve::Spline,
            _ if self.enabled => FlingCurve::Host,
            _ => FlingCurve::Spline,
        };
        let dp = |px: i32| px as f32 / density;
        FlingConfig::new(curve, dp(self.min_px), dp(self.max_px))
    }
}

/// How many floats to read of an array of `len` for `count` entries: whole entries only, at most
/// [`MAX_HOST_FLINGS`].
pub fn fling_sample_floats(len: usize, count: i32) -> usize {
    let entries = usize::try_from(count)
        .unwrap_or(0)
        .min(len / SAMPLE_FLOATS)
        .min(MAX_HOST_FLINGS);
    entries * SAMPLE_FLOATS
}

struct Report {
    id: FlingId,
    travelled: f32,
    speed: f32,
    state: FlingState,
}

impl Report {
    /// Reads `[id, travelled px, speed px/s, state]`. `None` when a value fails its check.
    fn read(entry: [f32; SAMPLE_FLOATS], density: f32) -> Option<Report> {
        let [id, travelled, speed, state] = entry;
        let whole = (0.0..ID_LIMIT).contains(&id) && id.fract() == 0.0;
        let usable = |v: f32| v.is_finite() && v >= 0.0;
        if !whole || !usable(travelled) || !usable(speed) {
            return None;
        }
        let state = match state {
            STATE_MOVING => FlingState::Moving,
            STATE_FINISHED => FlingState::Finished,
            STATE_DROPPED => FlingState::Dropped,
            _ => return None,
        };
        Some(Report {
            // A whole number in `0..2^24`, so the cast is exact.
            id: FlingId::new(id as u32)?,
            travelled: travelled / density,
            speed: speed / density,
            state,
        })
    }
}

impl Host {
    /// The platform's fling limits in px/s, and whether its scroller runs the flings. Sent with
    /// every configuration, after `nativeConfig`. True when they changed.
    pub fn fling_config(&mut self, enabled: bool, min_px: i32, max_px: i32) -> bool {
        let limits = FlingLimitsPx {
            enabled,
            min_px,
            max_px,
        };
        if self.fling_px == Some(limits) {
            return false;
        }
        self.fling_px = Some(limits);
        let density = self.core.density();
        self.core
            .app_mut()
            .set_fling_config(limits.config(density, self.fling_choice));
        true
    }

    /// One frame's reports, sent before that frame: `[id, travelled px, speed px/s, state]` per
    /// fling, the state 0 moving, 1 finished or 2 dropped. A bad entry is ignored. Allocates
    /// nothing.
    pub fn fling_samples(&mut self, time_ns: i64, samples: &[f32]) {
        let time_ns = touch_time(self.core.last_frame_ns(), time_ns);
        let density = self.core.density();
        let (entries, _part) = samples.as_chunks::<SAMPLE_FLOATS>();
        for &entry in entries.iter().take(MAX_HOST_FLINGS) {
            if let Some(r) = Report::read(entry, density) {
                self.core
                    .app_mut()
                    .report_fling(r.id, r.travelled, r.speed, r.state, time_ns);
            }
        }
    }
}

/// After a density change: drops the running flings, whose px would be read at the wrong scale, and
/// converts the limits again.
pub(super) fn rescale_host_flings(
    app: &mut App,
    density: f32,
    limits: Option<FlingLimitsPx>,
    chose: FlingCurve,
) {
    app.drop_host_flings();
    if let Some(limits) = limits {
        app.set_fling_config(limits.config(density, chose));
    }
}
