//! Rate limit for a backend's non-fatal warnings. Each kind is reported when it first happens, then
//! at most once per [`REPORT_EVERY_FRAMES`] frames, with a count.

use crate::backend::Warning;

/// About 10 s at 60 fps.
pub(crate) const REPORT_EVERY_FRAMES: u64 = 600;

/// The config asks for a renderer stage that the backend cannot use, so the choice is ignored.
/// `ClampedClip` needs `PositionCoordinates`, and `OpaquePath` needs both.
pub(crate) const WARN_STAGE_NEEDS: &str = "RendererStageNeeds";

/// The device could not make the clamped pipelines, or the position pipelines had failed. The
/// backend draws with the set it had.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(dead_code, reason = "on iOS no backend draws these stages")
)]
pub(crate) const WARN_CLAMPED_UNAVAILABLE: &str = "ClampedPipelinesFailed";

/// The device could not make the flat pipeline, so the opaque path stays off.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(dead_code, reason = "on iOS no backend draws these stages")
)]
pub(crate) const WARN_OPAQUE_UNAVAILABLE: &str = "OpaquePipelineFailed";

/// The device could not give its depth mode, so the opaque path keeps paint order with runs. Also
/// reported when the lab asked for depth on a device without it.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(dead_code, reason = "on iOS no backend draws these stages")
)]
pub(crate) const WARN_DEPTH_UNAVAILABLE: &str = "DepthModeFailed";

struct Tally {
    kind: &'static str,
    unreported: u32,
    last_report: Option<u64>,
}

#[derive(Default)]
pub(crate) struct WarningLog {
    frame: u64,
    /// One entry per kind seen so far.
    tallies: Vec<Tally>,
    /// Reports not taken yet, at most one per kind.
    ready: Vec<Warning>,
}

impl WarningLog {
    pub fn note(&mut self, kind: &'static str) {
        let i = match self.tallies.iter().position(|t| t.kind == kind) {
            Some(i) => i,
            None => {
                self.tallies.push(Tally {
                    kind,
                    unreported: 0,
                    last_report: None,
                });
                self.tallies.len() - 1
            }
        };
        let t = &mut self.tallies[i];
        t.unreported = t.unreported.saturating_add(1);
        report_if_due(t, self.frame, &mut self.ready);
    }

    /// Starts the next frame and reports the counts whose interval has ended.
    pub fn next_frame(&mut self) {
        self.frame += 1;
        for t in &mut self.tallies {
            report_if_due(t, self.frame, &mut self.ready);
        }
    }

    /// Takes the reports that are due.
    pub fn take(&mut self) -> Vec<Warning> {
        std::mem::take(&mut self.ready)
    }

    /// Takes every count, due or not. For a backend that is about to be dropped.
    pub fn flush(&mut self) -> Vec<Warning> {
        for t in &mut self.tallies {
            t.last_report = None;
            report_if_due(t, self.frame, &mut self.ready);
        }
        self.take()
    }
}

fn report_if_due(t: &mut Tally, frame: u64, ready: &mut Vec<Warning>) {
    let due = t
        .last_report
        .is_none_or(|last| frame - last >= REPORT_EVERY_FRAMES);
    if t.unreported == 0 || !due {
        return;
    }
    match ready.iter_mut().find(|w| w.kind == t.kind) {
        Some(w) => w.count = w.count.saturating_add(t.unreported),
        None => ready.push(Warning {
            kind: t.kind,
            count: t.unreported,
        }),
    }
    t.unreported = 0;
    t.last_report = Some(frame);
}

#[cfg(test)]
mod tests;
