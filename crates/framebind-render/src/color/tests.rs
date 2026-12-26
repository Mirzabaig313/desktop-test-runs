use super::*;

#[test]
fn linear_premul_white_and_transparent() {
    assert_eq!(
        to_linear_premul(Rgba(255, 255, 255, 255)),
        [1.0, 1.0, 1.0, 1.0]
    );
    assert_eq!(to_linear_premul(Rgba(255, 0, 0, 0)), [0.0, 0.0, 0.0, 0.0]);
    for c in &to_linear_premul(Rgba(188, 188, 188, 255))[..3] {
        assert!((c - 0.5029).abs() < 0.002, "{c}");
    }
    let h = to_linear_premul(Rgba(255, 255, 255, 128));
    let a = 128.0 / 255.0;
    for c in h {
        assert!((c - a).abs() < 1e-6);
    }
}
