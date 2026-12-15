//! Flings run by the platform's own scroller (D-ANIM-06), on the Rust side of the Android host:
//! the platform's fling limits in, and each frame's reports on the running flings in. The two
//! requests out (`REQUEST_FLING_START`, `REQUEST_FLING_STOP`) are encoded with the others, in
//! `ime::encode`.
//!
//! Kotlin's numbers are px; the app's are dp. Everything here is untrusted input (spec §7.2)
//! and is checked before it reaches the app. A report entry that fails a check is ignored
//! silently: it carries no user data, and a host that keeps sending bad ones shows as a fling
//! that stops (the core's watchdog).

use framebind_core::{App, FlingConfig, FlingCurve, FlingId, FlingState, MAX_HOST_FLINGS};

use super::Host;
use framebind_host::host::touch_time;

/// Floats per fling in `nativeFlingSamples`' array: `[id, travelled px, speed px/s, state]`.
pub const SAMPLE_FLOATS: usize = 4;
/// The most floats one `nativeFlingSamples` call reads: one entry per host-fling slot.
pub const MAX_SAMPLE_FLOATS: usize = SAMPLE_FLOATS * MAX_HOST_FLINGS;

/// A report entry's state number (its fourth float).
const STATE_MOVING: f32 = 0.0;
const STATE_FINISHED: f32 = 1.0;
const STATE_DROPPED: f32 = 2.0;
/// Every fling id is below this (`FlingId`), and every whole `f32` below it is exact.
const ID_LIMIT: f32 = 16_777_216.0;

/// The platform's fling limits as Kotlin last sent them (`nativeFlingConfig`), in px/s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FlingLimitsPx {
    enabled: bool,
    min_px: i32,
    max_px: i32,
}

impl FlingLimitsPx {
    /// The app's config at `density`, for the curve the app `chose`. The platform's scroller
    /// runs only when the app did not ask for the spline (a curve this host does not know counts
    /// as the default) and Kotlin says it is enabled. Limits that are not positive or out of
    /// order are kept here as sent: `App::set_fling_config` replaces them with the defaults'.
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

/// How many floats of `nativeFlingSamples`' array, `len` floats long, to read for `count`
/// entries: whole entries only, at most the array holds and at most [`MAX_HOST_FLINGS`]. A
/// negative count reads none.
pub fn fling_sample_floats(len: usize, count: i32) -> usize {
    let entries = usize::try_from(count)
        .unwrap_or(0)
        .min(len / SAMPLE_FLOATS)
        .min(MAX_HOST_FLINGS);
    entries * SAMPLE_FLOATS
}

/// One checked report entry, in dp.
struct Report {
    id: FlingId,
    travelled: f32,
    speed: f32,
    state: FlingState,
}

impl Report {
    /// `entry` (`[id, travelled px, speed px/s, state]`) at `density`, or `None` when a value
    /// fails its check: the id a whole number below 2^24, the distance and speed finite and not
    /// negative, the state 0, 1 or 2.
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
            // Checked above: a whole number in `0..2^24`, so the cast is exact.
            id: FlingId::new(id as u32)?,
            travelled: travelled / density,
            speed: speed / density,
            state,
        })
    }
}

impl Host {
    /// The platform's fling limits (`ViewConfiguration`'s scaled minimum and maximum fling
    /// velocity, px/s) and whether the host runs flings with its own scroller
    /// (`FlingCurve::Host`) or leaves them to the spline. Sent by `HostActivity` with every
    /// configuration, after `nativeConfig`. Converted to dp/s at the current density, and again
    /// on each density change; limits that are not positive or out of order keep the
    /// defaults'. Returns true when they changed, as [`Host::config`] does.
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

    /// One frame's reports on the flings the host runs, before that frame (`doFrame`, before
    /// `nativeFrame`): `[id, travelled px, speed px/s, state]` per fling, state 0 moving,
    /// 1 finished, 2 dropped. Whole entries are read, at most [`MAX_HOST_FLINGS`]; an entry
    /// with a bad value is ignored. The time follows the event-time rule ([`touch_time`])
    /// against the last frame's. Touches no heap.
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

/// After a density change to `density`: every running host fling is dropped (Kotlin's px would
/// be read at the wrong scale) and the platform's `limits`, if it sent any, are converted
/// again for the curve the app `chose`.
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
