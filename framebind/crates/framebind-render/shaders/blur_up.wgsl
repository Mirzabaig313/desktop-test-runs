// The up pass of the glass pass's dual Kawase blur (after blur_common.wgsl):
// the target is the next larger level, so an output pixel's centre lies at
// half its position in the source. Its value is four taps on the axes,
// `2 * params.offset` texels away, at 1/12 each, and four on the diagonals,
// `params.offset` away on both axes, at 2/12 each.

@fragment
fn fs_main(in: BlurOut) -> @location(0) vec4<f32> {
    let centre = in.position.xy * 0.5;
    let d = params.offset;
    let axes = tap(centre + vec2<f32>(-2.0 * d, 0.0)) + tap(centre + vec2<f32>(2.0 * d, 0.0))
        + tap(centre + vec2<f32>(0.0, -2.0 * d)) + tap(centre + vec2<f32>(0.0, 2.0 * d));
    let diagonals = tap(centre + vec2<f32>(-d, -d)) + tap(centre + vec2<f32>(d, -d))
        + tap(centre + vec2<f32>(-d, d)) + tap(centre + vec2<f32>(d, d));
    return (axes + 2.0 * diagonals) / 12.0;
}
