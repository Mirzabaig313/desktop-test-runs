// Glass surface, a model fitted to Apple's glass: the blurred backdrop read through a lens band at
// the edge, mixed with the sharp read, toned by a curve on its luma in sRGB, with a rim of light
// inside the edge and the border on top. Output is premultiplied. It draws in the main pass, after
// the backdrop passes (src/draw_plan/glass/mod.rs). A material is only a set of instance values. A
// surface drawn as its fallback is a quad and never comes here. build.rs prepends common.wgsl and
// rounded_rect.wgsl.
// The CPU replica in `src/testing/reference/glass/composite.rs` copies every function. A snapshot
// test in `src/testing/reference/glass/tests/composite.rs` fails when one changes.

// The blur ladder's rungs (src/glass/levels.rs), sRGB-encoded and read without a decode, because
// the model was fitted on encoded values. `backdrop_target` is rung 0 (half size), `light_blur`
// rung 1 (same size), and the mip levels of `wide_blurs` are rungs 2 and up, each half the size of
// the one before. Without a rung 1, rung 0 is bound there and no surface reads it. The sampler
// filters between mip levels. Bindings 0 and 2 are the atlas set's, which the Metal slot table maps
// (shaders/slots.rs).
@group(0) @binding(0) var backdrop_target: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var light_blur: texture_2d<f32>;
@group(0) @binding(4) var wide_blurs: texture_2d<f32>;

// Same order and sizes as `GlassInstance`, up to its opacity.
struct GlassInput {
    @location(0) bounds: vec4<f32>,
    @location(1) radii: vec4<f32>,
    @location(2) border: vec4<f32>,
    @location(3) clip: vec4<f32>,
    // Tone curve: q0, q1, q2, s.
    @location(4) tone: vec4<f32>,
    // Lens band B and curve L, then rim line and glow widths, in pixels.
    @location(5) lens_rim: vec4<f32>,
    // Rim levels c_line, c_glow, c_line_dark, c_glow_dark, in steps of 1/255.
    @location(6) rim_c: vec4<f32>,
    // Rim side power and floor, then the sharp read's a_dark and a_light.
    @location(7) rim_mix: vec4<f32>,
    // Place in the backdrop target: x, y, w, h in texels.
    @location(8) backdrop: vec4<f32>,
    @location(9) border_width: f32,
    // Multiplies the tone's lift and the rim: 1 minus the scene's darken.
    @location(10) color_factor: f32,
    // The half-size texel of the surface at the place's corner, x in the low 16 bits.
    @location(11) backdrop_origin: u32,
    // 0 to 1.
    @location(12) opacity: f32,
    // Where the sharp and blurred reads lie on the ladder: a rung, or between two.
    @location(13) sharp_read: f32,
    @location(14) blurred_read: f32,
    // Share of the lens's bend that the blurred read takes.
    @location(15) blurred_bend: f32,
}

struct GlassVarying {
    @builtin(position) position: vec4<f32>,
    // Centre in framebuffer pixels, then half size.
    @location(0) @interpolate(flat) rect: vec4<f32>,
    @location(1) @interpolate(flat) radii: vec4<f32>,
    @location(2) @interpolate(flat) tone: vec4<f32>,
    @location(3) @interpolate(flat) border: vec4<f32>,
    @location(4) @interpolate(flat) clip: vec4<f32>,
    @location(5) @interpolate(flat) lens_rim: vec4<f32>,
    @location(6) @interpolate(flat) rim_c: vec4<f32>,
    @location(7) @interpolate(flat) rim_mix: vec4<f32>,
    // Where the sharp read may lie, in target texels.
    @location(8) @interpolate(flat) sharp_inside: vec4<f32>,
    // Offset from half-size surface texels to the target's (xy), then the target's size in texels.
    @location(9) @interpolate(flat) mapping: vec4<f32>,
    @location(10) @interpolate(flat) border_width: f32,
    @location(11) @interpolate(flat) color_factor: f32,
    @location(12) @interpolate(flat) opacity: f32,
    // Sharp read's rung, blurred read's rung, the latter's share of the bend.
    @location(13) @interpolate(flat) reads: vec3<f32>,
    // As `sharp_inside`, for the blurred read.
    @location(14) @interpolate(flat) blurred_inside: vec4<f32>,
}

// Where a read at `read` may lie in the backdrop target: half a texel inside `place` on both mip
// levels it mixes, so the filter reads only this surface's texels. A place need not be a whole
// number of texels, so the finer level's last texel can end before the smaller level's centre. The
// plan gives a surface whose place is not longer than half a texel of the smaller level its
// fallback (src/draw_plan/glass/mod.rs), as no position lies inside both levels there.
fn inside_place(read: f32, place: vec4<f32>) -> vec4<f32> {
    let texels = vec2<f32>(
        f32(1u << (max(u32(read), 1u) - 1u)),
        f32(1u << (max(u32(ceil(read)), 1u) - 1u)),
    );
    let finer = ceil(place.zw / texels.x) * texels.x - 0.5 * texels.x;
    let smaller = ceil(place.zw / texels.y) * texels.y - 0.5 * texels.y;
    let start = place.xy + 0.5 * texels.y;
    return vec4<f32>(start, max(start, place.xy + min(finer, smaller)));
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, glass: GlassInput) -> GlassVarying {
    let corner = unit_corner(vertex_index);
    let size = glass.bounds.zw;
    let half_size = size * 0.5;
    let origin = vec2<f32>(f32(glass.backdrop_origin & 0xffffu), f32(glass.backdrop_origin >> 16u));
    let place = glass.backdrop;
    var out: GlassVarying;
    out.position = to_clip(glass.bounds.xy + corner * size);
    out.rect = vec4<f32>(glass.bounds.xy + half_size, half_size);
    out.radii = glass.radii;
    out.tone = glass.tone;
    out.border = glass.border;
    out.clip = glass.clip;
    out.lens_rim = glass.lens_rim;
    out.rim_c = glass.rim_c;
    out.rim_mix = glass.rim_mix;
    out.sharp_inside = inside_place(glass.sharp_read, place);
    out.blurred_inside = inside_place(glass.blurred_read, place);
    // A target texel is the mean of two by two surface pixels, so its centre is theirs.
    // `atlas_size` is the backdrop target's size for this pipeline.
    out.mapping = vec4<f32>(place.xy - origin, pc.atlas_size);
    out.border_width = glass.border_width;
    out.color_factor = glass.color_factor;
    out.opacity = glass.opacity;
    out.reads = vec3<f32>(glass.sharp_read, glass.blurred_read, glass.blurred_bend);
    return out;
}

// Rec. 709 luma weights, applied to encoded values.
const REC709: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

// Outward unit normal of the rounded rect at `p`, the gradient of `rounded_rect_distance`: away
// from the corner's centre in a corner, else along the axis of the nearer side.
fn rounded_rect_normal(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> vec2<f32> {
    let r = min(radius, min(half_size.x, half_size.y));
    let q = abs(p) - half_size + vec2<f32>(r);
    let side = select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
    if q.x > 0.0 && q.y > 0.0 {
        return side * normalize(q);
    }
    if q.x > q.y {
        return vec2<f32>(side.x, 0.0);
    }
    return vec2<f32>(0.0, side.y);
}

// How far inward along the normal the backdrop is read, `depth` px from the edge: `band` at the
// edge, none from `curve` in, so the rim mirrors what lies further in. Never more than `band`,
// which the surface's reach counts on, and never past the middle (`half`, half the shorter side),
// so every read stays on its own side. No curve bends nothing.
fn lens_bend(depth: f32, band: f32, curve: f32, half: f32) -> f32 {
    if depth >= curve {
        return 0.0;
    }
    let left = 1.0 - depth / curve;
    return min(band * left * left, max(half - depth, 0.0));
}

// The backdrop at surface position `at`, at rung `read` or between two rungs. The position is held
// `inside` the surface's place.
fn backdrop_at(read: f32, at: vec2<f32>, inside: vec4<f32>, mapping: vec4<f32>) -> vec3<f32> {
    let uv = clamp(at * 0.5 + mapping.xy, inside.xy, inside.zw) / mapping.zw;
    if read >= 2.0 {
        return textureSampleLevel(wide_blurs, linear_sampler, uv, read - 2.0).rgb;
    }
    if read <= 0.0 {
        return textureSampleLevel(backdrop_target, linear_sampler, uv, 0.0).rgb;
    }
    let light = textureSampleLevel(light_blur, linear_sampler, uv, 0.0).rgb;
    if read <= 1.0 {
        return mix(textureSampleLevel(backdrop_target, linear_sampler, uv, 0.0).rgb, light, read);
    }
    return mix(light, textureSampleLevel(wide_blurs, linear_sampler, uv, 0.0).rgb, read - 1.0);
}

fn srgb_decoded(encoded: vec3<f32>) -> vec3<f32> {
    let low = encoded / 12.92;
    let high = pow((encoded + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, encoded <= vec3<f32>(0.04045));
}

// The sharp read over the blurred one, both sRGB-encoded: by `mix.x` where darker, by `mix.y` where
// lighter. The fit mixes encoded values. Mixed in linear light it is 3 to 4 times further from
// Apple's glass.
fn mixed(sharp: vec3<f32>, blurred: vec3<f32>, mix: vec2<f32>) -> vec3<f32> {
    let apart = sharp - blurred;
    return blurred + mix.x * min(apart, vec3<f32>(0.0)) + mix.y * max(apart, vec3<f32>(0.0));
}

// q0 + q1 Y + q2 Y^2 + s (C - Y) on the luma Y of the encoded colour. The lift q0 is times
// `factor`, so a scrim darkens the glass.
fn toned(color: vec3<f32>, tone: vec4<f32>, factor: f32) -> vec3<f32> {
    let y = dot(color, REC709);
    let curve = tone.x * factor + tone.y * y + tone.z * (y * y);
    return vec3<f32>(curve) + tone.w * (color - vec3<f32>(y));
}

// The share of the rim kept by a pixel whose normal's vertical part is `upright`: all at the top
// and bottom, `floor` on the sides. `pow` never gets 0: a power of 0 keeps all, an upright of 0
// none.
fn side_share(upright: f32, power: f32, floor: f32) -> f32 {
    var share = 1.0;
    if power > 0.0 {
        share = 0.0;
        if upright > 0.0 {
            share = pow(upright, power);
        }
    }
    return floor + (1.0 - floor) * share;
}

// A rim term's strength `depth` px in: 1 at the edge, 1/e at `width`. No width draws nothing.
fn fall(depth: f32, width: f32) -> f32 {
    if width <= 0.0 {
        return 0.0;
    }
    return exp(-depth / width);
}

// What the rim adds to the toned, encoded `color`: the line and glow of levels `c` and `widths`,
// brighter over a dark colour, times the side share (`side`: power and floor) and the darken
// `factor`. Darkness is held to 0..1, so no tone curve turns it around.
fn rim_light(
    color: vec3<f32>,
    depth: f32,
    upright: f32,
    c: vec4<f32>,
    widths: vec2<f32>,
    side: vec2<f32>,
    factor: f32,
) -> f32 {
    let dark = clamp(1.0 - (color.x + color.y + color.z) / 3.0, 0.0, 1.0);
    let line = (c.x + c.z * dark) * fall(depth, widths.x);
    let glow = (c.y + c.w * dark) * fall(depth, widths.y);
    return side_share(upright, side.x, side.y) * (line + glow) / 255.0 * factor;
}

// The share of the pixel's covered part that the quad's border, `width` px from the edge, covers.
// No width covers nothing, at the edge too.
fn band_share(d: f32, width: f32, outer: f32) -> f32 {
    return (outer - clamp(0.5 - (d + width), 0.0, 1.0)) / outer;
}

@fragment
fn fs_main(in: GlassVarying) -> @location(0) vec4<f32> {
    let position = surface_px(in.position.xy);
    // Explicit-LOD sampling needs no derivatives, so discarding first is safe.
    if outside_clip(position, in.clip) {
        discard;
    }
    let local = position - in.rect.xy;
    let half_size = in.rect.zw;
    let radius = corner_radius(local, in.radii);
    let d = rounded_rect_distance(local, half_size, radius);
    // Analytic 1-pixel antialiasing, as the quad's edge.
    let outer = clamp(0.5 - d, 0.0, 1.0);
    if outer == 0.0 {
        return vec4<f32>(0.0);
    }
    // Not below 0 on the antialiased fringe, so the bend never passes its value at the edge.
    let depth = max(-d, 0.0);
    let normal = rounded_rect_normal(local, half_size, radius);
    let bend = lens_bend(depth, in.lens_rim.x, in.lens_rim.y, min(half_size.x, half_size.y));
    // The lens bends the sharp read. A wide blur stays put, as Apple's does: bent, it would carry
    // the colour outside the surface further in.
    let sharp = backdrop_at(in.reads.x, position - normal * bend, in.sharp_inside, in.mapping);
    let blurred_from = position - normal * (bend * in.reads.z);
    let blurred = backdrop_at(in.reads.y, blurred_from, in.blurred_inside, in.mapping);
    let tonal = toned(mixed(sharp, blurred, in.rim_mix.zw), in.tone, in.color_factor);
    let upright = abs(normal.y);
    let rim = rim_light(tonal, depth, upright, in.rim_c, in.lens_rim.zw, in.rim_mix.xy, in.color_factor);
    var color = srgb_decoded(clamp(tonal + vec3<f32>(rim), vec3<f32>(0.0), vec3<f32>(1.0)));
    let line = band_share(d, in.border_width, outer);
    color = color * (1.0 - in.border.a * line) + in.border.rgb * line;
    // The glass already holds the toned backdrop, so at opacity 1 it is opaque where it covers.
    // Below 1 the sharp content shows through, as through any faded element.
    return vec4<f32>(color * outer, outer) * in.opacity;
}
