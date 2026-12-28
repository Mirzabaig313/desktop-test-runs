// The rounded rectangle's distance field. Prepended to the shaders of `WITH_ROUNDED_RECT`
// (compose.rs), their variants, and the picture shaders. Kept out of common.wgsl because naga
// writes unused functions into the SPIR-V of every shader that includes them.
// The CPU replica in `src/testing/reference/shaders.rs` copies both functions. A snapshot test in
// `src/testing/reference/tests/quad.rs` fails when they change.

// Radii are top-left, top-right, bottom-right, bottom-left. y points down.
fn corner_radius(p: vec2<f32>, radii: vec4<f32>) -> f32 {
    if p.y < 0.0 {
        return select(radii.y, radii.x, p.x < 0.0);
    }
    return select(radii.z, radii.w, p.x < 0.0);
}

// Signed distance to a rounded rect centred on the origin, negative inside.
fn rounded_rect_distance(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let r = min(radius, min(half_size.x, half_size.y));
    let q = abs(p) - half_size + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}
