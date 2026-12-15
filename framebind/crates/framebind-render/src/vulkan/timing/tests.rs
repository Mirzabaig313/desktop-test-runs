use super::*;

const PERIOD_NS: f32 = 38.46;
const VALID_BITS: u32 = 36;

fn clock(valid_bits: u32, period_ns: f32) -> TimestampClock {
    TimestampClock::for_device(true, valid_bits, period_ns).expect("the device can give times")
}

/// A timer with no pool: the pure parts never touch it.
fn timer() -> GpuTimer {
    GpuTimer::with_pool(vk::QueryPool::null(), clock(VALID_BITS, 1.0))
}

#[test]
fn no_valid_bits_means_no_timestamps() {
    assert!(TimestampClock::for_device(true, 0, PERIOD_NS).is_none());
}

#[test]
fn a_zero_period_means_no_timestamps() {
    for period in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(
            TimestampClock::for_device(true, VALID_BITS, period).is_none(),
            "period {period}"
        );
    }
}

#[test]
fn nothing_is_measured_unless_asked() {
    assert!(TimestampClock::for_device(false, VALID_BITS, PERIOD_NS).is_none());
}

#[test]
fn ticks_become_nanoseconds_by_the_period() {
    let c = clock(VALID_BITS, PERIOD_NS);
    assert_eq!(c.elapsed_ns(0, 1_000), 38_460);
    // 13 ticks are 499.98 ns, which rounds to 500: a cut would give 499.
    assert_eq!(c.elapsed_ns(100, 113), 500);
    // 1 tick is 38.46 ns, which rounds down to 38.
    assert_eq!(c.elapsed_ns(7, 8), 38);
    assert_eq!(clock(VALID_BITS, 1.5).elapsed_ns(0, 3), 5, "4.5 rounds up");
}

#[test]
fn the_difference_wraps_inside_the_valid_bits() {
    let c = clock(VALID_BITS, 1.0);
    assert_eq!(c.elapsed_ns((1 << 36) - 10, 5), 15);
    let full = clock(64, 1.0);
    assert_eq!(full.elapsed_ns(u64::MAX - 4, 5), 10);
}

#[test]
fn bits_above_the_valid_bits_are_ignored() {
    let c = clock(VALID_BITS, 1.0);
    let (begin, end) = ((0xABC_u64 << 36) | 100, (0x123_u64 << 36) | 130);
    assert_eq!(c.elapsed_ns(begin, end), 30);
}

#[test]
fn an_unwritten_slot_gives_no_number() {
    let mut t = timer();
    t.mark_submitted(0);
    assert_eq!(t.collect(0, |_| Ok([10, 50])), Some(40));
    // Slot 1 was never submitted, as for a frame that was skipped or whose submit failed: its
    // queries were never reset, so reading them is not allowed, and the last number stays.
    assert_eq!(
        t.collect(1, |_| panic!("an unwritten slot is not read")),
        None
    );
    assert_eq!(t.last_ns(), Some(40));
    // Reading a slot uses its result up: a frame that fails after its read has none to read.
    assert_eq!(
        t.collect(0, |_| panic!("a read slot is not read twice")),
        None
    );
    assert_eq!(t.last_ns(), Some(40));
}

#[test]
fn a_result_not_ready_gives_no_number() {
    let mut t = timer();
    t.mark_submitted(0);
    assert_eq!(t.collect(0, |_| Ok([0, 70])), Some(70));
    t.mark_submitted(1);
    assert_eq!(t.collect(1, |_| Err(vk::Result::NOT_READY)), None);
    assert_eq!(t.last_ns(), Some(70), "never replaced by 0");
    t.mark_submitted(0);
    assert_eq!(t.collect(0, |_| Err(vk::Result::ERROR_DEVICE_LOST)), None);
}

#[test]
fn each_frame_in_flight_uses_two_queries() {
    assert_eq!(MAX_TIMESTAMP_QUERIES, 2 * FRAMES_IN_FLIGHT);
    let mut seen = Vec::new();
    for slot in 0..FRAMES_IN_FLIGHT as usize {
        let first = first_query(slot);
        assert_eq!(first, 2 * slot as u32);
        seen.extend([first, first + 1]);
        // The read asks the pool for the slot's own pair.
        let mut t = timer();
        t.mark_submitted(slot);
        let mut asked = None;
        t.collect(slot, |q| {
            asked = Some(q);
            Ok([0, 1])
        });
        assert_eq!(asked, Some(first));
    }
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), MAX_TIMESTAMP_QUERIES as usize);
    assert!(seen.iter().all(|&q| q < MAX_TIMESTAMP_QUERIES));
}

#[test]
fn a_failed_pool_means_no_timing() {
    let clock = clock(VALID_BITS, 1.0);
    let failed = Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY);
    assert!(GpuTimer::from_pool(failed, clock).is_none());
    let made = GpuTimer::from_pool(Ok(vk::QueryPool::null()), clock).expect("a pool was made");
    assert_eq!(made.last_ns(), None);
}
