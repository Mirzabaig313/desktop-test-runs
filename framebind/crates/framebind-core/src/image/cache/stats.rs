//! The image cache's statistics, for the host's `images=` log line.

/// How many recent decode times the percentiles are read from.
const DECODE_TIMES: usize = 64;

/// What the image cache did since the app was made, for the host's `images=` log line
/// ([`App::image_stats`](crate::App::image_stats)). The cache keeps the numbers in place, so
/// reading them allocates nothing. The upload time is the frame report's, not the cache's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ImageStats {
    /// How many decodes ended with a picture (a `from_rgba` copy counts as one).
    pub decodes: u64,
    /// The median time of the last 64 such decodes, in µs, on their pool thread: the decoder's
    /// header and decode calls only (for a `from_rgba` picture, its copy), not the read or
    /// fetch of the encoded bytes or a wait for the large-decode permit; 0 before the first.
    pub decode_p50_us: u32,
    /// The 95th percentile of the same times, in µs.
    pub decode_p95_us: u32,
    /// The decoded pixel bytes the cache holds now, waiting for upload or on the GPU.
    pub bytes_held: usize,
    /// How many pictures were evicted at a bound or under memory pressure.
    pub evictions: u64,
}

/// The counters behind [`ImageStats`].
pub(super) struct Stats {
    pub(super) decodes: u64,
    pub(super) evictions: u64,
    times: [u32; DECODE_TIMES],
    /// Where the next time goes.
    next: usize,
    /// How many of `times` hold a time.
    filled: usize,
}

impl Default for Stats {
    fn default() -> Stats {
        Stats {
            decodes: 0,
            evictions: 0,
            times: [0; DECODE_TIMES],
            next: 0,
            filled: 0,
        }
    }
}

impl Stats {
    /// Counts one decode of `us` µs.
    pub(super) fn decoded(&mut self, us: u32) {
        self.decodes += 1;
        self.times[self.next] = us;
        self.next = (self.next + 1) % DECODE_TIMES;
        self.filled = (self.filled + 1).min(DECODE_TIMES);
    }

    /// The statistics, with `bytes_held` from the cache. Sorts a copy of the times on the
    /// stack: no heap.
    pub(super) fn read(&self, bytes_held: usize) -> ImageStats {
        let mut sorted = self.times;
        let times = &mut sorted[..self.filled];
        times.sort_unstable();
        ImageStats {
            decodes: self.decodes,
            decode_p50_us: percentile(times, 50),
            decode_p95_us: percentile(times, 95),
            bytes_held,
            evictions: self.evictions,
        }
    }
}

/// The nearest-rank `p`th percentile of sorted `times`; 0 when there are none.
fn percentile(times: &[u32], p: usize) -> u32 {
    if times.is_empty() {
        return 0;
    }
    let rank = (times.len() * p).div_ceil(100).max(1);
    times[rank - 1]
}
