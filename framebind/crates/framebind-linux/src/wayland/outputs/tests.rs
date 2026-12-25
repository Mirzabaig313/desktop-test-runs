use super::{MAX_INTEGER_SCALE, MAX_OUTPUTS, Outputs, integer_scale};

#[test]
fn an_output_has_scale_1_until_it_says() {
    let mut outputs = Outputs::default();
    assert!(outputs.added(7));
    assert_eq!(outputs.scale_of(7), Some(1));
    assert!(outputs.scale_sent(7, 2), "a new scale is a change");
    assert_eq!(outputs.scale_of(7), Some(2));
    assert!(!outputs.scale_sent(7, 2), "the same scale again is none");
}

#[test]
fn an_unknown_output_has_no_scale() {
    let mut outputs = Outputs::default();
    assert_eq!(outputs.scale_of(3), None);
    assert!(
        !outputs.scale_sent(3, 2),
        "a scale for no output is dropped"
    );
    assert_eq!(outputs.scale_of(3), None);
}

#[test]
fn an_output_scale_out_of_range_is_refused() {
    let mut outputs = Outputs::default();
    outputs.added(1);
    outputs.scale_sent(1, 3);
    let max = i32::try_from(MAX_INTEGER_SCALE).expect("small");
    for factor in [0, -1, -120, max + 1, i32::MAX] {
        assert!(!outputs.scale_sent(1, factor), "factor {factor}");
        assert_eq!(outputs.scale_of(1), Some(3), "the last good one stays");
    }
}

#[test]
fn integer_scales_hold_to_their_range() {
    assert_eq!(integer_scale(0), None);
    assert_eq!(integer_scale(-2), None);
    assert_eq!(integer_scale(1), Some(1));
    let max = i32::try_from(MAX_INTEGER_SCALE).expect("small");
    assert_eq!(integer_scale(max), Some(MAX_INTEGER_SCALE));
    assert_eq!(integer_scale(max + 1), None);
}

#[test]
fn outputs_past_the_bound_are_not_kept() {
    let mut outputs = Outputs::default();
    let bound = u32::try_from(MAX_OUTPUTS).expect("small");
    for name in 0..bound {
        assert!(outputs.added(name), "output {name}");
    }
    assert!(!outputs.added(bound), "one past the bound is refused");
    assert_eq!(outputs.scale_of(bound), None);
    assert!(outputs.removed(0));
    assert!(outputs.added(bound), "a removed output makes room");
}

#[test]
fn an_output_is_kept_once_and_removed_once() {
    let mut outputs = Outputs::default();
    assert!(outputs.added(5));
    assert!(!outputs.added(5), "the same name again");
    assert!(outputs.removed(5));
    assert!(!outputs.removed(5), "gone already");
    assert_eq!(outputs.scale_of(5), None);
}
