//! The CPU time's unit.

use super::cpu_ticks_of;

#[test]
fn the_cpu_time_is_counted_in_ten_ms_ticks() {
    assert_eq!(cpu_ticks_of(0, 0), Some(0));
    assert_eq!(cpu_ticks_of(99_999, 0), Some(0), "under one tick");
    assert_eq!(cpu_ticks_of(50_000, 50_000), Some(1));
    assert_eq!(cpu_ticks_of(1_000_000, 2_500_000), Some(35));
    assert_eq!(cpu_ticks_of(u64::MAX, 1), None);
}
