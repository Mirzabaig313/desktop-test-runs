use super::*;

#[test]
fn each_render_error_has_a_fixed_word() {
    assert_eq!(
        error_kind(&RenderError::Unsupported("vulkan 1.1")),
        "Unsupported"
    );
    assert_eq!(error_kind(&RenderError::SurfaceLost), "SurfaceLost");
    assert_eq!(error_kind(&RenderError::OutOfDate), "OutOfDate");
    // The device's code is not in the word.
    assert_eq!(error_kind(&RenderError::Device(-4)), "Device");
}
