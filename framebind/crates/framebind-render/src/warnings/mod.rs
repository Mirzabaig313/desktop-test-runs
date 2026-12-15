//! The backend's non-fatal warnings, rate-limited per kind: a kind is reported when first
//! seen, then at most once per [`REPORT_EVERY_FRAMES`] frames, with the number of times it
//! happened since its last report. A condition that holds every frame (a scene too big for the
//! ring) shows up as a count now and then, neither flooding the log nor going silent.

use crate::backend::Warning;

/// Frames between two reports of the same kind: about 10 s at 60 fps.
pub(crate) const REPORT_EVERY_FRAMES: u64 = 600;

/// Reported once when the app chose `RendererStage::ClampedClip` `On` while it opted out of
/// `PositionCoordinates`: the stage is ignored, because the clamped pipelines derive their
/// coordinates from the position. The backend draws as with the stage off. Stage 1 at its
/// default follows an opt-out of stage 0b without this warning. Reported once more when
/// `RendererStage::OpaquePath` is on, at its default or chosen `On`, while stage 1 or stage 0b is
/// opted out, whose clamped quads draw its strips: the stage is not used (the maintainer,
/// 2026-11-30: unlike stage 1, stage 2 always warns).
pub(crate) const WARN_STAGE_NEEDS: &str = "RendererStageNeeds";

/// One kind's occurrences since its last report.
struct Tally {
    kind: &'static str,
    unreported: u32,
    last_report: Option<u64>,
}

#[derive(Default)]
pub(crate) struct WarningLog {
    frame: u64,
    /// One entry per kind ever seen; the kinds are a handful of constants.
    tallies: Vec<Tally>,
    /// Reports not yet taken, one per kind.
    ready: Vec<Warning>,
}

impl WarningLog {
    /// Notes one occurrence of `kind`.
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

    /// Starts the next frame, reporting the counts whose interval has ended.
    pub fn next_frame(&mut self) {
        self.frame += 1;
        for t in &mut self.tallies {
            report_if_due(t, self.frame, &mut self.ready);
        }
    }

    /// The reports due since the last call.
    pub fn take(&mut self) -> Vec<Warning> {
        std::mem::take(&mut self.ready)
    }

    /// Every count not yet taken, due or not: for when the backend goes away, so the
    /// occurrences since the last report are not lost.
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
    // Reports nobody has taken yet merge, so `ready` stays one entry per kind.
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
