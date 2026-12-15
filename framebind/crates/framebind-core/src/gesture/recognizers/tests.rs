use super::*;

#[test]
fn pans_claim_past_the_slop_along_their_axis() {
    assert!(
        !pan_claims(Axis::Vertical, 0.0, 8.0, 8.0),
        "exactly the slop"
    );
    assert!(pan_claims(Axis::Vertical, 0.0, -8.5, 8.0));
    assert!(
        !pan_claims(Axis::Vertical, 9.0, 9.0, 8.0),
        "a tie is not vertical"
    );
    assert!(pan_claims(Axis::Horizontal, -12.0, 3.0, 8.0));
    assert!(!pan_claims(Axis::Horizontal, 3.0, 12.0, 8.0));
    assert!(
        pan_claims(Axis::Both, 6.0, 6.0, 8.0),
        "8.49 along the diagonal"
    );
    assert!(!pan_claims(Axis::Both, 5.0, 5.0, 8.0));
    for axis in [Axis::Horizontal, Axis::Vertical, Axis::Both] {
        assert!(!pan_claims(axis, f32::NAN, f32::NAN, 8.0), "{axis:?}");
    }
}

#[test]
fn near_is_strictly_inside_the_slop() {
    assert!(near((0.0, 0.0), (0.0, 99.9), 100.0));
    assert!(!near((0.0, 0.0), (0.0, 100.0), 100.0), "exactly the slop");
    assert!(
        !near((0.0, 0.0), (60.0, 80.0), 100.0),
        "100 along the diagonal"
    );
    assert!(!near((0.0, 0.0), (f32::NAN, 0.0), 100.0));
}
