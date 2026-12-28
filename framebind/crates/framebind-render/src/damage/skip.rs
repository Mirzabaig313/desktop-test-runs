//! Stops hashing while every frame changes the whole surface, since those frames are redrawn in
//! full anyway. After a run of skipped frames the tracker looks again.

/// Whole frames in a row before a skip run starts.
pub(crate) const MIN_WHOLE_FRAMES_TO_SKIP: u32 = 2;

/// The length of the first skip run.
pub(crate) const MIN_SKIPPED_FRAMES: u32 = 4;

/// The longest skip run. Each run that ends in another whole frame doubles the next, up to this.
pub(crate) const MAX_SKIPPED_FRAMES: u32 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Every frame is hashed.
    Hashing { whole_in_a_row: u32 },
    /// The next `left` frames are not hashed.
    Skipping { left: u32 },
    /// Hashes until a frame can be compared, which takes two. A whole one starts a longer run.
    Probing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SkipState {
    mode: Mode,
    /// The length of the next skip run.
    next_run: u32,
}

impl SkipState {
    pub(super) const fn new() -> Self {
        Self {
            mode: Mode::Hashing { whole_in_a_row: 0 },
            next_run: MIN_SKIPPED_FRAMES,
        }
    }

    /// Hashes every frame again.
    pub(super) fn reset(&mut self) {
        *self = Self::new();
    }

    /// Whether the next frame is not hashed.
    pub(super) fn is_skipping(&self) -> bool {
        matches!(self.mode, Mode::Skipping { left } if left > 0)
    }

    /// Uses up one frame of the run.
    pub(super) fn skipped_frame(&mut self) {
        if let Mode::Skipping { left } = self.mode {
            self.mode = match left.saturating_sub(1) {
                0 => Mode::Probing,
                left => Mode::Skipping { left },
            };
        }
    }

    /// `whole` says whether the frame changed the whole surface. Only for frames that were
    /// compared.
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
