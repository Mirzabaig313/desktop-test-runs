//! A darkened opaque quad stays opaque: the opaque path splits it as before, and the interior it
//! draws flat carries the darkened fill.

use super::*;
use crate::color::to_linear_premul;

#[test]
fn a_darkened_opaque_quad_splits_with_darkened_fill() {
    let fill = Rgba(255, 128, 32, 255);
    let mut scene = Scene::default();
    scene.set_darken(0.3);
    scene.push_quad(solid(10.0, 10.0, 100.0, 100.0, fill));
    let (packed, bytes, _) = pack_cut(&scene, FrameOrdering::Depth);
    assert!(packed.split && !packed.split_skipped);
    let array = packed.arrays[OPAQUE_ARRAY];
    assert_eq!(array.1, 1, "the quad is cut into an interior");
    let interior: OpaqueInstance = read_instance(&bytes, array, 0);
    let [r, g, b, a] = to_linear_premul(fill);
    let k = 1.0 - 77.0 / 255.0;
    assert_eq!(interior.fill, [r * k, g * k, b * k, a]);
    assert_eq!(interior.fill[3], 1.0, "still opaque");
    // The strips carry the darkened colour too.
    let quads = packed.arrays[kind_index(Kind::Quad)];
    assert!(quads.1 > 0);
    for i in 0..quads.1 {
        let strip: QuadInstance = read_instance(&bytes, quads, i);
        assert_eq!(strip.fill, interior.fill);
    }
}
