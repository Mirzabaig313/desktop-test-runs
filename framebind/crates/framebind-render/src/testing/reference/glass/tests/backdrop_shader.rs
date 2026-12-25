//! The backdrop variants' source (`shaders/backdrop.rs`) and the map they hold: one function reads a
//! fragment's position, the main pass's is the identity, and the backdrop's is the plan's.

use crate::clip::PixelRect;
use crate::draw_plan::glass::SurfaceMap;
use crate::geometry::Size;
use crate::instances::QuadInstance;
use crate::test_support::{COMMON_WGSL, LINE_WGSL, normalise, wgsl_function};
use crate::testing::reference::shaders::SurfacePx;
use bytemuck::Zeroable;

#[path = "../../../../../shaders/backdrop.rs"]
mod backdrop;

const GLASS_WGSL: &str = include_str!("../../../../../shaders/glass.wgsl");

/// The main-pass shader named `name`.
fn main_pass_shader(name: &str) -> &'static str {
    match name {
        "shadow_position" => include_str!("../../../../../shaders/shadow_position.wgsl"),
        "quad_position" => include_str!("../../../../../shaders/quad_position.wgsl"),
        "line" => LINE_WGSL,
        "glyph_position" => include_str!("../../../../../shaders/glyph_position.wgsl"),
        "color_glyph_position" => {
            include_str!("../../../../../shaders/color_glyph_position.wgsl")
        }
        other => panic!("no shader {other}"),
    }
}

#[test]
fn surface_px_is_identity_in_main_pass() {
    assert_eq!(
        wgsl_function(COMMON_WGSL, "surface_px"),
        "fn surface_px(position: vec2<f32>) -> vec2<f32> { return position; }"
    );
    // Every shader that computes from the position reads it there and nowhere else.
    let shaders = backdrop::BACKDROP_VARIANTS.map(|(_, base)| (base, main_pass_shader(base)));
    for (name, source) in shaders.into_iter().chain([("glass", GLASS_WGSL)]) {
        let fragment = wgsl_function(source, "fs_main");
        assert_eq!(fragment.matches("in.position").count(), 1, "{name}");
        assert_eq!(
            fragment.matches("surface_px(in.position.xy)").count(),
            1,
            "{name}"
        );
    }
    // The replica's, bit for bit, the numbers no map would keep among them.
    for value in [0.5, 1267.5, 8191.5, 1e-40, -0.0, 16_777_215.0, f32::MAX] {
        let [x, y] = SurfacePx::MainPass.of([value, -value]);
        assert_eq!(
            [x.to_bits(), y.to_bits()],
            [value.to_bits(), (-value).to_bits()]
        );
    }
}

/// `to_clip` of a backdrop variant, back on the target's pixels.
fn target_px(map: SurfaceMap, surface_px: [f32; 2]) -> [f32; 2] {
    [0, 1].map(|axis| (surface_px[axis] - map.origin[axis]) / map.scale)
}

#[test]
fn backdrop_prelude_maps_subrect() {
    for (_, base) in backdrop::BACKDROP_VARIANTS {
        let source = backdrop::backdrop_source(COMMON_WGSL, main_pass_shader(base));
        assert_eq!(
            wgsl_function(&source, "surface_px"),
            normalise(
                "fn surface_px(position: vec2<f32>) -> vec2<f32> {
                    return position * pc.surface_scale + pc.surface_origin;
                }"
            ),
            "{base}: SurfacePx::Backdrop copies it"
        );
        assert_eq!(
            wgsl_function(&source, "to_clip"),
            normalise(
                "fn to_clip(pixel: vec2<f32>) -> vec4<f32> {
                    return vec4<f32>((pixel - pc.surface_origin) / pc.surface_scale / pc.viewport
                        * 2.0 - 1.0, 0.0, 1.0);
                }"
            ),
            "{base}: the inverse, over the target's size"
        );
        // Only a glyph's fragment stage changes, to read the mean; every vertex stage does but the
        // shadow's, whose blur is wider than a target pixel.
        let (fragment, vertex) = ("fs_main", "vs_main");
        let same = |name: &str| {
            wgsl_function(&source, name) == wgsl_function(main_pass_shader(base), name)
        };
        assert_eq!(same(fragment), !base.contains("glyph"), "{base}");
        assert_eq!(same(vertex), base == "shadow_position", "{base}");
    }
    // A place at (40, 8) of the target that holds the surface from half-size texel (100, 3) on.
    let map = SurfaceMap {
        origin: [119.5, -10.5],
        scale: 2.0,
    };
    let pass = SurfacePx::Backdrop(map);
    assert_eq!(
        pass.of([40.5, 8.5]),
        [200.5, 6.5],
        "the centre of the first of surface pixels 200 and 201, 6 and 7"
    );
    assert_eq!(
        pass.of([41.5, 9.5]),
        [202.5, 8.5],
        "one texel on is two surface px on"
    );
    assert_eq!(
        target_px(map, pass.of([41.5, 9.5])),
        [41.5, 9.5],
        "to_clip is the inverse"
    );
}

/// The texts of `backdrop.rs` that the replicas in `shaders.rs` copy, as they were when those were
/// last brought in line with them: `SurfacePx::{quad, line, glyph_rect}` and `mean_uv`.
#[test]
fn thin_shapes_match_their_replicas() {
    let vertex = |base: &str| {
        let source = backdrop::backdrop_source(COMMON_WGSL, main_pass_shader(base));
        (
            wgsl_function(&source, "vs_main"),
            wgsl_function(&source, "fs_main"),
        )
    };
    let quad = normalise(
        "let thin = raw.bounds.zw < vec2<f32>(2.0);
        let share = clamp(raw.bounds.zw * 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
        let middle = raw.bounds.xy + raw.bounds.zw * 0.5;
        var quad = raw;
        quad.bounds = vec4<f32>(
            select(raw.bounds.xy, middle - 1.5, thin),
            select(raw.bounds.zw, vec2<f32>(2.0), thin),
        );
        quad.fill = raw.fill * (share.x * share.y);
        quad.border = raw.border * (share.x * share.y);",
    );
    assert!(vertex("quad_position").0.contains(&quad));
    let line = normalise(
        "var line = raw;
        line.points = raw.points - 0.5;
        line.half_width = max(raw.half_width, 1.0);
        line.color = raw.color * min(raw.half_width, 1.0);",
    );
    assert!(vertex("line").0.contains(&line));
    for base in ["glyph_position", "color_glyph_position"] {
        let (vertex, fragment) = vertex(base);
        let rect = "to_clip(glyph.bounds.xy - 1.0 + corner * (glyph.bounds.zw + 1.0));";
        assert!(
            vertex.contains(rect) && vertex.contains("out.scaled = 1u;"),
            "{base}"
        );
        let uv = "let uv = in.uv_rect.xy + clamp((position + 0.5 - in.bounds.xy) / in.bounds.zw, \
                  vec2<f32>(0.0), vec2<f32>(1.0)) * in.uv_rect.zw;";
        assert!(fragment.contains(uv), "{base}");
    }
}

#[test]
#[should_panic(expected = "surface_px")]
fn an_edited_surface_px_fails_the_backdrop() {
    let edited = COMMON_WGSL.replace("return position;", "return position + 0.0;");
    backdrop::backdrop_source(&edited, main_pass_shader("quad_position"));
}

#[test]
fn the_plans_map_places_the_region() {
    use crate::draw_plan::glass::{BackdropKeys, GlassPlan};
    use crate::scene::Scene;
    use crate::test_support::{glass_at, rect};
    let surface = Size { w: 400, h: 800 };
    let mut scene = Scene::default();
    scene.push_glass(glass_at(rect(0.0, 0.0, 400.0, 60.0)));
    scene.push_glass(glass_at(rect(40.0, 720.0, 320.0, 60.0)));
    let facts = crate::damage::FrameFacts {
        surface,
        clear: crate::color::Rgba(0, 0, 0, 255),
        atlas_uploaded: false,
    };
    let mut plan = GlassPlan::new();
    plan.make(&scene, facts, &mut BackdropKeys::new());
    assert_eq!(plan.surfaces().len(), 2);
    for placed in plan.surfaces() {
        let pass = SurfacePx::Backdrop(placed.surface_map());
        let PixelRect { x, y, w, h } = placed.region;
        let first = pass.of([x as f32 + 0.5, y as f32 + 0.5]);
        let [ox, oy] = placed.origin_half.map(|v| 2.0 * v as f32 + 0.5);
        assert_eq!(
            first,
            [ox, oy],
            "the place's first texel is the region's first surface pixel"
        );
        // The place covers the reach: the last texel's two pixels hold the reach's last.
        let last = pass.of([(x + w) as f32 - 0.5, (y + h) as f32 - 0.5]);
        assert!(last[0] + 1.5 >= (placed.reach.x + placed.reach.w) as f32);
        assert!(last[1] + 1.5 >= (placed.reach.y + placed.reach.h) as f32);
    }
    assert_ne!(
        plan.surfaces()[1].surface_map().origin,
        [0.0; 2],
        "not at the target's corner"
    );
}

#[test]
fn a_quad_of_no_size_stays_invisible() {
    // `Scene` drops one; the backdrop's widening to two pixels gives it no colour either.
    let map = SurfaceMap {
        origin: [0.0; 2],
        scale: 2.0,
    };
    for side in [0.0, -4.0] {
        let mut quad = QuadInstance::zeroed();
        quad.bounds = [10.0, 10.0, side, 8.0];
        (quad.fill, quad.border) = ([1.0; 4], [1.0; 4]);
        let kept = SurfacePx::Backdrop(map).quad(&quad);
        assert_eq!((kept.fill, kept.border), ([0.0; 4], [0.0; 4]), "{side}");
    }
}
