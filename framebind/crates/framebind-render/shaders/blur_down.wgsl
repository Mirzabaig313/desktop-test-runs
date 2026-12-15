// The down pass of the glass pass's dual Kawase blur (after blur_common.wgsl):
// the target is the next smaller level, so an output pixel's centre lies at
// twice its position in the source. Its value is the centre tap at 4/8 and the
// four diagonal taps at 1/8 each, `params.offset` texels away on both axes.

@fragment
fn fs_main(in: BlurOut) -> @location(0) vec4<f32> {
    let centre = in.position.xy * 2.0;
    let d = params.offset;
    let corners = tap(centre + vec2<f32>(-d, -d)) + tap(centre + vec2<f32>(d, -d))
        + tap(centre + vec2<f32>(-d, d)) + tap(centre + vec2<f32>(d, d));
    return (4.0 * tap(centre) + corners) / 8.0;
}
