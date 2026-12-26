//! The numbers of replay mode: the passes' timestamps become one median per frame, a fixed
//! window of the last [`REPLAY_WINDOW_FRAMES`] frames' medians becomes the reported median and
//! percentiles, and a line of numbers says so once for each window's worth of frames.
//!
//! All of it is pure over fixed arrays: nothing here allocates on the frame path (rule 11),
//! and the only heap use is the text of a line, made when one is taken. The Vulkan calls that
//! produce the timestamps are in [`super`].

use ash::vk;

use crate::renderer_config::MAX_REPLAY_PASSES;
use crate::vulkan::timing::TimestampClock;

/// Frames whose medians the window keeps. The reported median and percentiles are over these,
/// and a line is made once for every this many frames.
pub(super) const REPLAY_WINDOW_FRAMES: usize = 20;

/// Size of the replay query pool: a start and an end timestamp for each of
/// [`MAX_REPLAY_PASSES`] passes.
pub(super) const MAX_REPLAY_QUERIES: usize = 2 * MAX_REPLAY_PASSES as usize;

/// The passes replay may draw: `passes` when the config allows the lab override and the count
/// is in `1..=MAX_REPLAY_PASSES`, else 0 (replay off).
pub(in crate::vulkan) fn allowed_replay_passes(lab_override: bool, passes: u8) -> u8 {
    if lab_override && (1..=MAX_REPLAY_PASSES).contains(&passes) {
        passes
    } else {
        0
    }
}

/// The median, 10th and 90th percentile of a set of frame medians, in nanoseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WindowStats {
    pub median_ns: u64,
    pub p10_ns: u64,
    pub p90_ns: u64,
}

impl WindowStats {
    /// The statistics of `values`, in any order; `None` for no values or more than
    /// [`REPLAY_WINDOW_FRAMES`]. The median of an even count is the mean of the two middle
    /// values, a half rounded up; a percentile is the nearest rank (the value at rank
    /// `ceil(percent * n / 100)` of the sorted set).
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

/// The median of `sorted`: the middle value, or the mean of the two middle ones with a half
/// rounded up. `None` for an empty set.
fn median_of_sorted(sorted: &[u64]) -> Option<u64> {
    let n = sorted.len();
    if n == 0 {
        return None;
    }
    if n % 2 == 1 {
        return Some(sorted[n / 2]);
    }
    let (low, high) = (u128::from(sorted[n / 2 - 1]), u128::from(sorted[n / 2]));
    // The mean of two u64 values fits a u64.
    u64::try_from((low + high).div_ceil(2)).ok()
}

/// The value at the nearest rank of `percent` in `sorted` (at least rank 1).
fn nearest_rank(sorted: &[u64], percent: usize) -> Option<u64> {
    let rank = (percent * sorted.len()).div_ceil(100).max(1);
    sorted.get(rank - 1).copied()
}

/// The last [`REPLAY_WINDOW_FRAMES`] frame medians, as a ring.
#[derive(Debug)]
pub(super) struct ReplayWindow {
    frames: [u64; REPLAY_WINDOW_FRAMES],
    /// How many frames were pushed, saturating; the ring's next slot is this modulo the size.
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

    /// Adds a frame's median, dropping the oldest once the window is full. True when a line is
    /// due: the number of frames pushed so far is a multiple of [`REPLAY_WINDOW_FRAMES`], so
    /// the first line comes when the window first fills and one more for every window's worth
    /// of frames after.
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

    /// The statistics of the window; `None` until it is full.
    pub(super) fn stats(&self) -> Option<WindowStats> {
        self.stats
    }
}

/// The pass times in nanoseconds from `stamps`, a start and an end timestamp for each pass in
/// order, written to the front of `times`. The number of passes; `None` for no stamps, an odd
/// count (a read that failed halfway) or more passes than `times` has room for.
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

/// The median pass time of one frame of `passes` passes, in nanoseconds. `read` fills the
/// timestamps (two for each pass, a start then an end); a result that is not ready or a read
/// that fails gives no number, never 0. `None` too for 0 passes or more than
/// [`MAX_REPLAY_PASSES`].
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

/// The times of the glass pass since the last line, when the lab draws every backdrop again in every frame
/// ([`RendererConfig::with_glass_drawn_again`](crate::renderer_config::RendererConfig::with_glass_drawn_again)).
#[derive(Debug, Default)]
struct GlassTimes {
    times: [u64; REPLAY_WINDOW_FRAMES],
    count: usize,
}

impl GlassTimes {
    /// Adds a frame's time; one past a line's worth is dropped.
    fn push(&mut self, gpu_ns: u64) {
        if let Some(slot) = self.times.get_mut(self.count) {
            *slot = gpu_ns;
            self.count += 1;
        }
    }

    /// The statistics of the times since the last call, which start again. `None` when a frame of them gave
    /// no time (the first frames, whose times come two draws late, and a session whose glass ended), so a
    /// line never holds old times.
    fn take(&mut self) -> Option<WindowStats> {
        let count = std::mem::take(&mut self.count);
        (count == REPLAY_WINDOW_FRAMES)
            .then(|| WindowStats::of(&self.times))
            .flatten()
    }
}

/// What a replay line says of the glass pass: ` glass_median_ns=<n> glass_p10_ns=<n> glass_p90_ns=<n>`, `--`
/// for a number there is not.
fn glass_part(stats: Option<WindowStats>) -> String {
    match stats {
        Some(s) => format!(
            " glass_median_ns={} glass_p10_ns={} glass_p90_ns={}",
            s.median_ns, s.p10_ns, s.p90_ns
        ),
        None => " glass_median_ns=-- glass_p10_ns=-- glass_p90_ns=--".to_owned(),
    }
}

/// The line replay logs: fixed keys and numbers only (rule 7).
pub(super) fn replay_line(passes: u8, stats: WindowStats, surface_px: u64) -> String {
    format!(
        "replay passes={passes} frames={REPLAY_WINDOW_FRAMES} median_ns={} p10_ns={} p90_ns={} \
         surface_px={surface_px}",
        stats.median_ns, stats.p10_ns, stats.p90_ns
    )
}

/// What replay mode knows: how many passes it draws, the window of frame medians, the glass pass's times
/// when the lab asks for them, and the line that is due. No Vulkan object: [`super::Lab`] holds those.
#[derive(Debug)]
pub(super) struct ReplayState {
    passes: u8,
    window: ReplayWindow,
    /// The numbers of the line that is due and not yet taken, with the surface it was
    /// measured on.
    line_due: Option<(WindowStats, u64)>,
    /// `Some` when the lab draws every glass backdrop again in every frame.
    glass: Option<GlassTimes>,
    /// What the due line says of the glass pass.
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

    /// With the glass pass's times in each line, or not.
    pub(super) fn with_glass_times(mut self, on: bool) -> Self {
        self.glass = on.then(GlassTimes::default);
        self
    }

    /// Takes the GPU time of a frame's glass pass; nothing without [`ReplayState::with_glass_times`].
    pub(super) fn note_glass(&mut self, gpu_ns: u64) {
        if let Some(glass) = &mut self.glass {
            glass.push(gpu_ns);
        }
    }

    /// The passes drawn for each frame.
    pub(super) fn passes(&self) -> u8 {
        self.passes
    }

    /// Takes a frame's median pass time, measured on a surface of `surface_px` pixels.
    pub(super) fn note(&mut self, frame_median_ns: u64, surface_px: u64) {
        if self.window.push(frame_median_ns)
            && let Some(stats) = self.window.stats()
        {
            self.line_due = Some((stats, surface_px));
            self.glass_due = self.glass.as_mut().and_then(GlassTimes::take);
        }
    }

    /// The median of the window, once it is full; the report's `replay_median_ns`.
    pub(super) fn median_ns(&self) -> Option<u64> {
        self.window.stats().map(|stats| stats.median_ns)
    }

    /// The line that is due, once; `None` when none is. The text is the only allocation.
    pub(super) fn take_line(&mut self) -> Option<String> {
        let (stats, surface_px) = self.line_due.take()?;
        let mut line = replay_line(self.passes, stats, surface_px);
        if self.glass.is_some() {
            line.push_str(&glass_part(self.glass_due.take()));
        }
        Some(line)
    }
}
