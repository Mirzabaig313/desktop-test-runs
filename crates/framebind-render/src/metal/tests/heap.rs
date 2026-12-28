//! A steady frame makes no Rust heap operation.

use super::super::Renderer;
use super::{atlas_uploads, every_kind_scene, metal_or_skip};
use crate::alloc_count::heap_ops;
use crate::color::Rgba;
use crate::geometry::Size;

const CLEAR: Rgba = Rgba(10, 20, 30, 255);

/// In a debug build objc2's message checks allocate on every call that takes a struct, so this
/// needs `--release`.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "objc2's debug-build message checks allocate on Metal calls with a struct argument; run with --release"
)]
fn a_steady_frame_allocates_nothing() {
    let surface = Size { w: 64, h: 64 };
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface)) else {
        return;
    };
    renderer.core.set_report(true);
    let scene = every_kind_scene();
    renderer
        .draw(&scene, atlas_uploads(), CLEAR)
        .expect("first frame");
    for _ in 0..2 {
        renderer
            .draw(&scene, Vec::new(), CLEAR)
            .expect("warm-up frame");
    }
    let ops = heap_ops(|| {
        renderer
            .draw(&scene, Vec::new(), CLEAR)
            .expect("steady frame");
        assert!(renderer.frame_report(Some(&scene)).is_some());
    });
    assert_eq!(ops, 0);
}
