// Shared by the clamped shaders only: build.rs prepends this file, after common.wgsl, to
// shadow_clamped.wgsl, quad_clamped.wgsl, glyph_clamped.wgsl and color_glyph_clamped.wgsl, and
// compose.rs's `picture_source` to picture_clamped.wgsl in both colour forms. It
// is a file of its own, not part of common.wgsl, because naga writes an unused function into
// the SPIR-V words of every shader that includes it, which would change today's and 0b's words.

// The pixels `outside_clip` keeps for `clip` (x, y, w, h in pixels), inside the surface
// `pc.viewport`, as a rectangle of whole pixels (x, y, w, h, each a whole number held in f32).
// A pixel is kept when its centre `n + 0.5` is not below the left edge and is below the right
// edge, which is the sum `clip.xy + clip.zw` rounded to f32 first, as `outside_clip` computes
// it; so the first kept pixel is `ceil(edge - 0.5)`. A clip that keeps no pixel gives all
// zeros, which collapses a quad clamped to it. `snap_clip` in src/clip.rs is the Rust twin, and
// a test holds the two equal for finite clips. A clip is always finite: the scene builds each
// one by intersecting with NO_CLIP through f32::max and f32::min, which drop a NaN. For a NaN
// or an infinite edge the result of `clamp` and `max` is undefined in WGSL and SPIR-V, so the
// tests' NaN and infinity cases check the Rust replica of this function, not a GPU promise.
fn snap_clip(clip: vec4<f32>) -> vec4<f32> {
    let first = clamp(ceil(clip.xy - vec2<f32>(0.5)), vec2<f32>(0.0), pc.viewport);
    let past = clamp(ceil(clip.xy + clip.zw - vec2<f32>(0.5)), vec2<f32>(0.0), pc.viewport);
    let size = max(past - first, vec2<f32>(0.0));
    if size.x == 0.0 || size.y == 0.0 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(first, size);
}
