use super::*;

#[test]
fn the_ring_slice_equals_the_gallery_copy() {
    assert_eq!(
        RING_BYTES / u64::from(FRAMES_IN_FLIGHT),
        2 << 20,
        "the gallery keeps a copy of one frame's slice as FRAME_RING_BYTES in \
         framebind-gallery/src/tests/scene_set/opaque/mod.rs; change both"
    );
}
