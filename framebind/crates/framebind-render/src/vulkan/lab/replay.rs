//! The numbers of replay mode. The times of a frame's passes give one median, and a line reports
//! the last [`REPLAY_WINDOW_FRAMES`] of them. Only the text of a line allocates.

use ash::vk;

use crate::renderer_config::MAX_REPLAY_PASSES;
use crate::vulkan::timing::TimestampClock;

/// A line is due each time this many frames were added.
pub(super) const REPLAY_WINDOW_FRAMES: usize = 20;

/// A start and an end for each pass.
pub(super) const MAX_REPLAY_QUERIES: usize = 2 * MAX_REPLAY_PASSES as usize;

/// `passes`, or 0 when the lab is not allowed or the count is out of range.
pub(in crate::vulkan) fn allowed_replay_passes(lab_override: bool, passes: u8) -> u8 {
    if lab_override && (1..=MAX_REPLAY_PASSES).contains(&passes) {
        passes
    } else {
        0
    }
}

/// The median and two percentiles of a window, in nanoseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WindowStats {
    pub median_ns: u64,
    pub p10_ns: u64,
    pub p90_ns: u64,
}

impl WindowStats {
    /// `None` for no values or more than [`REPLAY_WINDOW_FRAMES`]. The percentiles are nearest
    /// ranks.
    pub(super) fn of(values: &[u64]) -> Option<Self> {
        let n = values.len();
        if n == 0 || n > REPLAY_WINDOW_FRAMES {
            return None;
        }
        let mut sorted = [0_u64; REPLAY_WINDOW_FRAMES];
        sorted[..n].copy_from_slice(values);
        let sorted = &mut sorted[..n];
        sorted.sort_unstable();
        Some(Self {
            median_ns: median_of_sorted(sorted)?,
            p10_ns: nearest_rank(sorted, 10)?,
            p90_ns: nearest_rank(sorted, 90)?,
        })
    }
}

/// The mean of the two middle values for an even count, rounded up.
fn median_of_sorted(sorted: &[u64]) -> Option<u64> {
    let n = sorted.len();
    if n == 0 {
        return None;
    }
    if n % 2 == 1 {
        return Some(sorted[n / 2]);
    }
    let (low, high) = (u128::from(sorted[n / 2 - 1]), u128::from(sorted[n / 2]));
    u64::try_from((low + high).div_ceil(2)).ok()
}

/// The value at rank `ceil(percent * n / 100)`, at least the first.
fn nearest_rank(sorted: &[u64], percent: usize) -> Option<u64> {
    let rank = (percent * sorted.len()).div_ceil(100).max(1);
    sorted.get(rank - 1).copied()
}

/// The medians of the last frames.
#[derive(Debug)]
pub(super) struct ReplayWindow {
    frames: [u64; REPLAY_WINDOW_FRAMES],
    /// The next slot is this modulo the size.
    pushed: u64,
    stats: Option<WindowStats>,
}

impl ReplayWindow {
    pub(super) fn new() -> Self {
        Self {
            frames: [0; REPLAY_WINDOW_FRAMES],
            pushed: 0,
            stats: None,
        }
    }

    /// Adds a frame's median. Returns whether a line is due.
    pub(super) fn push(&mut self, frame_median_ns: u64) -> bool {
        let slot = usize::try_from(self.pushed % REPLAY_WINDOW_FRAMES as u64).unwrap_or(0);
        self.frames[slot] = frame_median_ns;
        self.pushed = self.pushed.saturating_add(1);
        let full = self.pushed >= REPLAY_WINDOW_FRAMES as u64;
        self.stats = if full {
            WindowStats::of(&self.frames)
        } else {
            None
        };
        full && self.pushed.is_multiple_of(REPLAY_WINDOW_FRAMES as u64)
    }

    /// `None` until the window is full.
    pub(super) fn stats(&self) -> Option<WindowStats> {
        self.stats
    }
}

/// Writes the time of each pass to `times` and returns how many there are. `stamps` has a start and
/// an end for each pass. `None` for an odd count, or more passes than fit.
pub(super) fn pass_times_ns(
    clock: TimestampClock,
    stamps: &[u64],
    times: &mut [u64],
) -> Option<usize> {
    let (pairs, odd) = stamps.as_chunks::<2>();
    if pairs.is_empty() || !odd.is_empty() || pairs.len() > times.len() {
        return None;
    }
    for (time, [start, end]) in times.iter_mut().zip(pairs) {
        *time = clock.elapsed_ns(*start, *end);
    }
    Some(pairs.len())
}

/// The median time of a frame's passes in nanoseconds. `read` fills in the timestamps, two for each
/// pass. `None` when they are not ready.
pub(super) fn frame_median_ns(
    clock: TimestampClock,
    passes: u8,
    read: impl FnOnce(&mut [u64]) -> Result<(), vk::Result>,
) -> Option<u64> {
    if passes == 0 || passes > MAX_REPLAY_PASSES {
        return None;
    }
    let mut stamps = [0_u64; MAX_REPLAY_QUERIES];
    let stamps = &mut stamps[..2 * usize::from(passes)];
    read(stamps).ok()?;
    let mut times = [0_u64; MAX_REPLAY_PASSES as usize];
    let count = pass_times_ns(clock, stamps, &mut times)?;
    let times = &mut times[..count];
    times.sort_unstable();
    median_of_sorted(times)
}

/// The glass pass's times since the last line, with
/// [`RendererConfig::with_glass_drawn_again`](crate::renderer_config::RendererConfig::with_glass_drawn_again).
#[derive(Debug, Default)]
struct GlassTimes {
    times: [u64; REPLAY_WINDOW_FRAMES],
    count: usize,
}

impl GlassTimes {
    /// A time past the end of the window is dropped.
    fn push(&mut self, gpu_ns: u64) {
        if let Some(slot) = self.times.get_mut(self.count) {
            *slot = gpu_ns;
            self.count += 1;
        }
    }

    /// Starts over. `None` when a frame gave no time.
    fn take(&mut self) -> Option<WindowStats> {
        let count = std::mem::take(&mut self.count);
        (count == REPLAY_WINDOW_FRAMES)
            .then(|| WindowStats::of(&self.times))
            .flatten()
    }
}

/// The part of a line about the glass pass, `--` for each number when there is none.
fn glass_part(stats: Option<WindowStats>) -> String {
    match stats {
        Some(s) => format!(
            " glass_median_ns={} glass_p10_ns={} glass_p90_ns={}",
            s.median_ns, s.p10_ns, s.p90_ns
        ),
        None => " glass_median_ns=-- glass_p10_ns=-- glass_p90_ns=--".to_owned(),
    }
}

pub(super) fn replay_line(passes: u8, stats: WindowStats, surface_px: u64) -> String {
    format!(
        "replay passes={passes} frames={REPLAY_WINDOW_FRAMES} median_ns={} p10_ns={} p90_ns={} \
         surface_px={surface_px}",
        stats.median_ns, stats.p10_ns, stats.p90_ns
    )
}

/// The state of replay mode.
#[derive(Debug)]
pub(super) struct ReplayState {
    passes: u8,
    window: ReplayWindow,
    /// The statistics of the line that is due, and the size of the surface in pixels.
    line_due: Option<(WindowStats, u64)>,
    /// `Some` when the lines have the glass pass's times.
    glass: Option<GlassTimes>,
    /// What the line that is due says of the glass pass.
    glass_due: Option<WindowStats>,
}

impl ReplayState {
    pub(super) fn new(passes: u8) -> Self {
        Self {
            passes,
            window: ReplayWindow::new(),
            line_due: None,
            glass: None,
            glass_due: None,
        }
    }

    pub(super) fn with_glass_times(mut self, on: bool) -> Self {
        self.glass = on.then(GlassTimes::default);
        self
    }

    /// Does nothing without [`ReplayState::with_glass_times`].
    pub(super) fn note_glass(&mut self, gpu_ns: u64) {
        if let Some(glass) = &mut self.glass {
            glass.push(gpu_ns);
        }
    }

    /// The passes for each frame.
    pub(super) fn passes(&self) -> u8 {
        self.passes
    }

    /// Adds a frame's median, measured on a surface of `surface_px` pixels.
    pub(super) fn note(&mut self, frame_median_ns: u64, surface_px: u64) {
        if self.window.push(frame_median_ns)
            && let Some(stats) = self.window.stats()
        {
            self.line_due = Some((stats, surface_px));
            self.glass_due = self.glass.as_mut().and_then(GlassTimes::take);
        }
    }

    /// `None` until the window is full.
    pub(super) fn median_ns(&self) -> Option<u64> {
        self.window.stats().map(|stats| stats.median_ns)
    }

    /// The line that is due, once.
    pub(super) fn take_line(&mut self) -> Option<String> {
        let (stats, surface_px) = self.line_due.take()?;
        let mut line = replay_line(self.passes, stats, surface_px);
        if self.glass.is_some() {
            line.push_str(&glass_part(self.glass_due.take()));
        }
        Some(line)
    }
}
