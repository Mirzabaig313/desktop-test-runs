//! The skip state of the damage tracker: while frames keep changing the whole surface, hashing
//! them buys nothing (every one is redrawn in full), so the tracker stops hashing for a run of
//! frames and looks again. Pure code, no device.

/// The frames in a row that must change the whole surface, compared with the frame before them,
/// before the tracker stops hashing.
pub(crate) const MIN_WHOLE_FRAMES_TO_SKIP: u32 = 2;

/// The frames the first skip run lasts, and the length a run goes back to after small damage.
pub(crate) const MIN_SKIPPED_FRAMES: u32 = 4;

/// The most frames one skip run lasts. A run that ends in a probe that is whole again doubles,
/// up to this.
pub(crate) const MAX_SKIPPED_FRAMES: u32 = 32;

/// Where the tracker is in a run of whole frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Every frame is hashed; `whole_in_a_row` counts the compared frames that were whole.
    Hashing { whole_in_a_row: u32 },
    /// The next `left` frames are not hashed.
    Skipping { left: u32 },
    /// Frames are hashed until one is compared (the first has nothing to compare with): if it
    /// is whole the skip run is longer, else hashing goes on.
    Probing,
}

/// The state of a run of whole frames: a few counters, so a frame allocates nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SkipState {
    mode: Mode,
    /// The length of the next skip run.
    next_run: u32,
}

impl SkipState {
    /// Hashing, with no whole frame seen.
    pub(super) const fn new() -> Self {
        Self {
            mode: Mode::Hashing { whole_in_a_row: 0 },
            next_run: MIN_SKIPPED_FRAMES,
        }
    }

    /// Back to hashing every frame: a new swapchain, a purge, a failed frame, a new surface, a
    /// frame after a rest ([`super::DamageTracker::end_skip`]).
    pub(super) fn reset(&mut self) {
        *self = Self::new();
    }

    /// Whether the next frame is not hashed.
    pub(super) fn is_skipping(&self) -> bool {
        matches!(self.mode, Mode::Skipping { left } if left > 0)
    }

    /// A frame began and is not hashed: one frame of the run is used.
    pub(super) fn skipped_frame(&mut self) {
        if let Mode::Skipping { left } = self.mode {
            self.mode = match left.saturating_sub(1) {
                0 => Mode::Probing,
                left => Mode::Skipping { left },
            };
        }
    }

    /// A hashed frame was compared with the frame before it; `whole` says it changed the whole
    /// surface. A frame that was not compared (the first after a skip run, an atlas upload, a
    /// frame too large to hash) says nothing about the content and is not given here.
    pub(super) fn compared_frame(&mut self, whole: bool) {
        match (self.mode, whole) {
            (Mode::Hashing { whole_in_a_row }, true) => {
                let whole_in_a_row = whole_in_a_row + 1;
                self.mode = if whole_in_a_row >= MIN_WHOLE_FRAMES_TO_SKIP {
                    self.start_run()
                } else {
                    Mode::Hashing { whole_in_a_row }
                };
            }
            (Mode::Probing, true) => {
                self.next_run = self.next_run.saturating_mul(2).min(MAX_SKIPPED_FRAMES);
                self.mode = self.start_run();
            }
            (Mode::Hashing { .. } | Mode::Probing, false) => self.reset(),
            (Mode::Skipping { .. }, _) => {}
        }
    }

    fn start_run(&self) -> Mode {
        Mode::Skipping {
            left: self.next_run,
        }
    }
}
