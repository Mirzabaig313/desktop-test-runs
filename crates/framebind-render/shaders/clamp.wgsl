// Prepended by build.rs, after common.wgsl, to the clamped shaders and their depth variants, and by
// compose.rs's `picture_source` to picture_clamped.wgsl. Kept out of common.wgsl because naga
// writes unused functions into the SPIR-V of every shader that includes them.

// The whole pixels that `outside_clip` keeps for `clip` (x, y, w, h in pixels), inside the surface
// `pc.viewport`, as x, y, w, h. A pixel is kept when its centre `n + 0.5` is not below the left
// edge and is below the right edge, `clip.xy + clip.zw` rounded to f32 as `outside_clip` computes
// it. So the first kept pixel is `ceil(edge - 0.5)`. A clip that keeps no pixel gives all zeros,
// which collapses a quad clamped to it. `snap_clip` in src/clip/mod.rs is the Rust twin. A test
// holds it equal to the CPU replica of this function for finite clips. A clip is always finite: the
// scene builds each one by intersecting with NO_CLIP through f32::max and f32::min, which drop a
// NaN. For a NaN or infinite edge, WGSL and SPIR-V leave `clamp` and `max` undefined, so the tests
// of those cases check the Rust replica, not a GPU promise.
fn snap_clip(clip: vec4<f32>) -> vec4<f32> {
    let first = clamp(ceil(clip.xy - vec2<f32>(0.5)), vec2<f32>(0.0), pc.viewport);
    let past = clamp(ceil(clip.xy + clip.zw - vec2<f32>(0.5)), vec2<f32>(0.0), pc.viewport);
    let size = max(past - first, vec2<f32>(0.0));
    if size.x == 0.0 || size.y == 0.0 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(first, size);
}
