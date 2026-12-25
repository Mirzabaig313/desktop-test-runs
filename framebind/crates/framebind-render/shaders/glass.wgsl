// Glass surface: the blurred backdrop of its glass layer, bent in a lens band at the edge,
// saturated, lifted and tinted, with the glow, the specular line, the border and the rim highlight
// on top. Output is premultiplied. It draws in the main pass, after the backdrop passes have drawn
// and blurred what lies under it (src/draw_plan/glass/mod.rs). Nothing here is per material: each
// is a set of values of the instance. A surface drawn as its fallback is a quad and never comes
// here. build.rs prepends common.wgsl and rounded_rect.wgsl.
// The CPU replica in `src/testing/reference/glass/composite.rs` copies every function here; a
// snapshot test in `src/testing/reference/glass/tests/composite.rs` fails when one changes.

// The layer's half-size target, level 0: the blurred backdrops, sRGB-encoded, read decoded and
// filtered. Bindings 0 and 2 are the atlas set's, which the Metal slot table maps (shaders/slots.rs).
@group(0) @binding(0) var backdrop_target: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;

// Per-instance attributes; same order and sizes as `GlassInstance`, whose highlight stops and
// widths are three vectors here.
struct GlassInput {
    @location(0) bounds: vec4<f32>,
    @location(1) radii: vec4<f32>,
    @location(2) tint: vec4<f32>,
    // Not read: a surface drawn as its fallback is a quad.
    @location(3) fallback: vec4<f32>,
    @location(4) border: vec4<f32>,
    @location(5) clip: vec4<f32>,
    // The highlight's first four stop positions.
    @location(6) stops_a: vec4<f32>,
    // Its fifth position, then its first three alphas.
    @location(7) stops_b: vec4<f32>,
    // Its last two alphas, its width and the border's width in pixels.
    @location(8) stops_c: vec4<f32>,
    // The place in the backdrop target: x, y, w, h in its texels.
    @location(9) backdrop: vec4<f32>,
    // The specular line's width and alpha, the glow's width and alpha.
    @location(10) bands: vec4<f32>,
    // Saturation, contrast, brightness, the lens's width in pixels.
    @location(11) filters: vec4<f32>,
    // What the white of the three bands of light is multiplied by: the scene's darken.
    @location(12) color_factor: f32,
    // The half-size texel of the surface at the place's corner, x in the low 16 bits.
    @location(13) backdrop_origin: u32,
    // How much of the finished glass is drawn, 0 to 1.
    @location(14) opacity: f32,
}

struct GlassVarying {
    @builtin(position) position: vec4<f32>,
    // The rect centre in framebuffer pixels, then half its size.
    @location(0) @interpolate(flat) rect: vec4<f32>,
    @location(1) @interpolate(flat) radii: vec4<f32>,
    @location(2) @interpolate(flat) tint: vec4<f32>,
    @location(3) @interpolate(flat) border: vec4<f32>,
    @location(4) @interpolate(flat) clip: vec4<f32>,
    @location(5) @interpolate(flat) stops_a: vec4<f32>,
    @location(6) @interpolate(flat) stops_b: vec4<f32>,
    @location(7) @interpolate(flat) stops_c: vec4<f32>,
    // Where the sample may lie in the target: the place, half a texel in on each side.
    @location(8) @interpolate(flat) inside: vec4<f32>,
    // From half-size surface texels to the target's, then the target's size in texels.
    @location(9) @interpolate(flat) mapping: vec4<f32>,
    @location(10) @interpolate(flat) bands: vec4<f32>,
    @location(11) @interpolate(flat) filters: vec4<f32>,
    @location(12) @interpolate(flat) color_factor: f32,
    @location(13) @interpolate(flat) opacity: f32,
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
    out.tint = glass.tint;
    out.border = glass.border;
    out.clip = glass.clip;
    out.stops_a = glass.stops_a;
    out.stops_b = glass.stops_b;
    out.stops_c = glass.stops_c;
    out.inside = vec4<f32>(place.xy + 0.5, place.xy + place.zw - 0.5);
    // A texel of the target was drawn at the centre of the first of the two surface pixels it
    // covers on each axis (backdrop.rs), a quarter of a texel before its own centre: 0.25 puts it
    // back there. `atlas_size` is the backdrop target's size for this pipeline.
    out.mapping = vec4<f32>(place.xy - origin + 0.25, pc.atlas_size);
    out.bands = glass.bands;
    out.filters = glass.filters;
    out.color_factor = glass.color_factor;
    out.opacity = glass.opacity;
    return out;
}

// The light of the specular line, from the top left: a unit vector, y down.
const LIGHT: vec2<f32> = vec2<f32>(-0.70710678, -0.70710678);

// What each channel weighs in a colour's luminance, as the CSS `saturate` filter weighs them.
const LUMINANCE: vec3<f32> = vec3<f32>(0.213, 0.715, 0.072);

// The outward unit normal of the rounded rect at `p`: the gradient of `rounded_rect_distance`,
// from the same `q`. In a corner it points away from the corner's centre, elsewhere along the axis
// of the nearer side.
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

// How far inward the lens moves the sample at the edge, as a multiple of its width: measured on
// macOS's own glass (`LENS_BEND` in src/glass/mod.rs, which a test holds equal, has the table).
const LENS_BEND: f32 = 2.0;

// How far in along the normal the backdrop is read `depth` px in from the edge: `LENS_BEND` lens
// widths at the edge, none from `lens_px` in, so the rim shows a mirrored copy of what lies further
// in. Never more than `LENS_BEND * lens_px`, which the surface's reach counts on, and never past
// the middle of the surface, since the instance's `lens_px` is at most a quarter of its shorter
// side. No lens bends nothing.
fn lens_bend(depth: f32, lens_px: f32) -> f32 {
    if depth >= lens_px {
        return 0.0;
    }
    let left = 1.0 - depth / lens_px;
    return LENS_BEND * lens_px * left * left;
}

// The blurred backdrop at the surface position `at`, linear. The position is clamped half a
// texel inside the place, so the filter reads no other surface's texels.
fn backdrop_at(at: vec2<f32>, inside: vec4<f32>, mapping: vec4<f32>) -> vec3<f32> {
    let texel = clamp(at * 0.5 + mapping.xy, inside.xy, inside.zw);
    return textureSampleLevel(backdrop_target, linear_sampler, texel / mapping.zw, 0.0).rgb;
}

fn srgb_encoded(linear: vec3<f32>) -> vec3<f32> {
    let low = linear * 12.92;
    let high = 1.055 * pow(linear, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, linear <= vec3<f32>(0.0031308));
}

fn srgb_decoded(encoded: vec3<f32>) -> vec3<f32> {
    let low = encoded / 12.92;
    let high = pow((encoded + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, encoded <= vec3<f32>(0.04045));
}

// `linear` saturated, then its contrast around mid-grey and its brightness changed, each on the
// sRGB-encoded value and each result held to 0..1, as the CSS filters work that the values come
// from; back in linear light.
fn processed(linear: vec3<f32>, filters: vec3<f32>) -> vec3<f32> {
    let zero = vec3<f32>(0.0);
    let one = vec3<f32>(1.0);
    let encoded = srgb_encoded(clamp(linear, zero, one));
    let grey = vec3<f32>(dot(encoded, LUMINANCE));
    let saturated = clamp(grey + (encoded - grey) * filters.x, zero, one);
    let contrasted = clamp((saturated - 0.5) * filters.y + 0.5, zero, one);
    return srgb_decoded(clamp(contrasted * filters.z, zero, one));
}

// The share of the pixel's covered part that a band `width` px in from the edge covers: the
// quad's border, over the coverage, so a band of no width covers nothing at the edge either.
fn band_share(d: f32, width: f32, outer: f32) -> f32 {
    return (outer - clamp(0.5 - (d + width), 0.0, 1.0)) / outer;
}

// The glow's strength `depth` px in: 1 at the edge, falling to 0 at `width`.
fn glow_fall(depth: f32, width: f32) -> f32 {
    if depth >= width {
        return 0.0;
    }
    let left = 1.0 - depth / width;
    return left * left;
}

// The value at `t`, between `low` and `high`, of the line from `start` to `end`.
fn ramp(t: f32, low: f32, high: f32, start: f32, end: f32) -> f32 {
    return start + (end - start) * ((t - low) / (high - low));
}

// The highlight's alpha at `t` along its axis, from its five stops. Each ramp is taken only for a
// `t` above its start and at most its end, so no ramp divides by 0.
fn highlight_alpha(t: f32, a: vec4<f32>, b: vec4<f32>, c: vec4<f32>) -> f32 {
    if t <= a.x {
        return b.y;
    }
    if t <= a.y {
        return ramp(t, a.x, a.y, b.y, b.z);
    }
    if t <= a.z {
        return ramp(t, a.y, a.z, b.z, b.w);
    }
    if t <= a.w {
        return ramp(t, a.z, a.w, b.w, c.x);
    }
    if t <= b.x {
        return ramp(t, a.w, b.x, c.x, c.y);
    }
    return c.y;
}

// `color` under white of `factor` at `alpha`.
fn lit(color: vec3<f32>, factor: f32, alpha: f32) -> vec3<f32> {
    return color + (vec3<f32>(factor) - color) * alpha;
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
    // Not below 0 on the antialiased fringe: the bend never passes its most at the edge.
    let depth = max(-d, 0.0);
    let normal = rounded_rect_normal(local, half_size, radius);
    let bent = position - normal * lens_bend(depth, in.filters.w);
    let seen = processed(backdrop_at(bent, in.inside, in.mapping), in.filters.xyz);
    var color = in.tint.rgb + seen * (1.0 - in.tint.a);
    color = lit(color, in.color_factor, in.bands.w * glow_fall(depth, in.bands.z));
    let facing = max(dot(normal, LIGHT), 0.0);
    color = lit(color, in.color_factor, in.bands.y * facing * band_share(d, in.bands.x, outer));
    let line = band_share(d, in.stops_c.w, outer);
    color = color * (1.0 - in.border.a * line) + in.border.rgb * line;
    // The highlight's axis runs from the top left corner, 0, to the bottom right one, 1.
    let t = 0.5 + 0.5 * (local.x + local.y) / (half_size.x + half_size.y);
    let rim = highlight_alpha(t, in.stops_a, in.stops_b, in.stops_c);
    color = lit(color, in.color_factor, rim * band_share(d, in.stops_c.z, outer));
    // The glass holds the backdrop already, processed, so at an opacity of 1 it is opaque where it
    // covers. Below 1 the sharp content shows through by the rest, as through any faded element.
    return vec4<f32>(color * outer, outer) * in.opacity;
}
