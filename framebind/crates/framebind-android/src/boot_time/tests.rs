use std::time::Duration;

use super::*;

#[test]
fn a_negative_second_is_refused() {
    assert_eq!(to_duration(-1, 0), None);
}

#[test]
fn a_nanosecond_count_out_of_range_is_refused() {
    assert_eq!(to_duration(5, -1), None);
    assert_eq!(to_duration(5, 1_000_000_000), None);
}

#[test]
fn a_reading_converts_exactly() {
    assert_eq!(to_duration(0, 0), Some(Duration::ZERO));
    assert_eq!(
        to_duration(12, 999_999_999),
        Some(Duration::new(12, 999_999_999))
    );
}

#[test]
fn the_keeper_never_goes_back() {
    let keeper = NeverBack::new();
    assert_eq!(
        keeper.keep(Some(Duration::from_secs(10))),
        Duration::from_secs(10)
    );
    assert_eq!(
        keeper.keep(Some(Duration::from_secs(9))),
        Duration::from_secs(10)
    );
    assert_eq!(
        keeper.keep(Some(Duration::from_secs(11))),
        Duration::from_secs(11)
    );
}

#[test]
fn a_refused_reading_returns_the_last_value() {
    let keeper = NeverBack::new();
    assert_eq!(keeper.keep(None), Duration::ZERO);
    keeper.keep(Some(Duration::new(3, 500)));
    assert_eq!(keeper.keep(None), Duration::new(3, 500));
}
