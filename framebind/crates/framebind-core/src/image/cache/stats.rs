//! The image cache's statistics.

/// How many recent decode times the percentiles cover.
const DECODE_TIMES: usize = 64;

/// What the image cache did since the app was made ([`App::image_stats`](crate::App::image_stats)).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ImageStats {
    /// Successful decodes, the copies of `from_rgba` pictures included.
    pub decodes: u64,
    /// The median of the last 64 decode times in µs, or 0 without any. A time covers the decoder's
    /// calls, not the read of the encoded bytes or the wait for another decode.
    pub decode_p50_us: u32,
    /// The 95th percentile of the same times, in µs.
    pub decode_p95_us: u32,
    /// The bytes of decoded pixels held now, waiting for the upload or on the GPU.
    pub bytes_held: usize,
    /// The pictures evicted at a limit or under memory pressure.
    pub evictions: u64,
}

pub(super) struct Stats {
    pub(super) decodes: u64,
    pub(super) evictions: u64,
    times: [u32; DECODE_TIMES],
    /// The index of the next time.
    next: usize,
    /// How many of `times` are set.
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
    pub(super) fn decoded(&mut self, us: u32) {
        self.decodes += 1;
        self.times[self.next] = us;
        self.next = (self.next + 1) % DECODE_TIMES;
        self.filled = (self.filled + 1).min(DECODE_TIMES);
    }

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

/// The nearest-rank percentile of sorted `times`, or 0 without any.
fn percentile(times: &[u32], p: usize) -> u32 {
    if times.is_empty() {
        return 0;
    }
    let rank = (times.len() * p).div_ceil(100).max(1);
    times[rank - 1]
}
