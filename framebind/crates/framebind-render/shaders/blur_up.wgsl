// The up pass of the glass pass's dual Kawase blur (after blur_common.wgsl):
// the target is a rung of the next larger level's size, so an output pixel's
// centre lies at half its position in the source. Its value is four taps on the
// axes, two texels away, at 1/12 each, and four on the diagonals, one texel away
// on both axes, at 2/12 each.

@fragment
fn fs_main(in: BlurOut) -> @location(0) vec4<f32> {
    let centre = in.position.xy * 0.5;
    let axes = tap(centre + vec2<f32>(-2.0, 0.0)) + tap(centre + vec2<f32>(2.0, 0.0))
        + tap(centre + vec2<f32>(0.0, -2.0)) + tap(centre + vec2<f32>(0.0, 2.0));
    let diagonals = tap(centre + vec2<f32>(-1.0, -1.0)) + tap(centre + vec2<f32>(1.0, -1.0))
        + tap(centre + vec2<f32>(-1.0, 1.0)) + tap(centre + vec2<f32>(1.0, 1.0));
    return (axes + 2.0 * diagonals) / 12.0;
}
