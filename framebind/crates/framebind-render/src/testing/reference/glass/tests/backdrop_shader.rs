//! The backdrop variants' source (`shaders/backdrop.rs`) and the map they hold: one function reads a
//! fragment's position, the main pass's is the identity, and the backdrop's is the plan's page.

use crate::clip::PixelRect;
use crate::geometry::Size;
use crate::picture_plan::PictureStamps;
use crate::test_support::{COMMON_WGSL, LINE_WGSL, normalise, wgsl_function};
use crate::testing::reference::shaders::SurfacePx;

#[path = "../../../../../shaders/backdrop.rs"]
mod backdrop;

const GLASS_WGSL: &str = include_str!("../../../../../shaders/glass.wgsl");

/// The main-pass shader named `name`.
fn main_pass_shader(name: &str) -> &'static str {
    match name {
        "shadow_position" => include_str!("../../../../../shaders/shadow_position.wgsl"),
        "quad_position" => include_str!("../../../../../shaders/quad_position.wgsl"),
        "line" => LINE_WGSL,
        "picture_position" => include_str!("../../../../../shaders/picture_position.wgsl"),
        "glyph_position" => include_str!("../../../../../shaders/glyph_position.wgsl"),
        "color_glyph_position" => {
            include_str!("../../../../../shaders/color_glyph_position.wgsl")
        }
        other => panic!("no shader {other}"),
    }
}

/// The main-pass shader of each backdrop variant, the picture's once for its two colour forms, which share
/// the file.
fn drawn_shaders() -> impl Iterator<Item = &'static str> {
    let [unorm, srgb] = backdrop::BACKDROP_PICTURES.map(|(_, shader)| shader);
    assert_eq!(srgb, format!("{unorm}_srgb"));
    let others = backdrop::BACKDROP_VARIANTS.map(|(_, base)| base);
    others.into_iter().chain([unorm])
}

#[test]
fn surface_px_is_identity_in_main_pass() {
    assert_eq!(
        wgsl_function(COMMON_WGSL, "surface_px"),
        "fn surface_px(position: vec2<f32>) -> vec2<f32> { return position; }"
    );
    // Every shader that computes from the position reads it there and nowhere else.
    let shaders = drawn_shaders().map(|base| (base, main_pass_shader(base)));
    for (name, source) in shaders.chain([("glass", GLASS_WGSL)]) {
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

#[test]
fn backdrop_prelude_maps_the_page() {
    for base in drawn_shaders() {
        let source = backdrop::backdrop_source(COMMON_WGSL, main_pass_shader(base));
        assert_eq!(
            wgsl_function(&source, "surface_px"),
            normalise(
                "fn surface_px(position: vec2<f32>) -> vec2<f32> {
                    return position + pc.surface_origin;
                }"
            ),
            "{base}: SurfacePx::Page copies it"
        );
        assert_eq!(
            wgsl_function(&source, "to_clip"),
            normalise(
                "fn to_clip(pixel: vec2<f32>) -> vec4<f32> {
                    return vec4<f32>((pixel - pc.surface_origin) / pc.viewport
                        * 2.0 - 1.0, 0.0, 1.0);
                }"
            ),
            "{base}: the inverse, over the page's size"
        );
        // The rest is the main pass's, so a page holds the pixels the surface would.
        for name in ["vs_main", "fs_main"] {
            assert_eq!(
                wgsl_function(&source, name),
                wgsl_function(main_pass_shader(base), name),
                "{base}: {name}"
            );
        }
    }
    let page = SurfacePx::Page([120.0, 6.0]);
    assert_eq!(page.of([0.5, 0.5]), [120.5, 6.5], "a pixel's centre");
    assert_eq!(page.of([41.5, 9.5]), [161.5, 15.5], "one pixel is one px");
}

/// The blur passes' shaders, which `run_pass` and `shrink` copy.
const BLUR_WGSL: [(&str, &str); 3] = [
    (
        "shrink",
        include_str!("../../../../../shaders/blur_shrink.wgsl"),
    ),
    (
        "down",
        include_str!("../../../../../shaders/blur_down.wgsl"),
    ),
    ("up", include_str!("../../../../../shaders/blur_up.wgsl")),
];

#[test]
fn blur_shaders_hold_every_read() {
    // The replicas read inside the surface's place, and `nothing_past_the_reach_shows` tests them: the
    // shaders have to hold their reads the same way. Every read of a blur shader goes through `tap`.
    let common = include_str!("../../../../../shaders/blur_common.wgsl");
    assert_eq!(
        wgsl_function(common, "tap"),
        normalise(
            "fn tap(at: vec2<f32>) -> vec4<f32> {
                let clamped = clamp(at, params.region.xy + 0.5, params.region.zw - 0.5);
                return textureSampleLevel(source_level, linear_sampler,
                    clamped / params.source_size, 0.0);
            }"
        )
    );
    assert_eq!(common.matches("textureSample").count(), 1);
    for (name, source) in BLUR_WGSL {
        assert_eq!(source.matches("texture").count(), 0, "{name}");
        assert_eq!(source.matches("source_level").count(), 0, "{name}");
        assert!(source.contains("tap("), "{name}");
    }
    let [(_, shrink), _, _] = BLUR_WGSL;
    assert_eq!(
        wgsl_function(shrink, "fs_main"),
        normalise(
            "@fragment
            fn fs_main(in: BlurOut) -> @location(0) vec4<f32> {
                return tap(in.position.xy * 2.0 + params.page_origin);
            }"
        )
    );
}

#[test]
#[should_panic(expected = "surface_px")]
fn an_edited_surface_px_fails_the_backdrop() {
    let edited = COMMON_WGSL.replace("return position;", "return position + 0.0;");
    backdrop::backdrop_source(&edited, main_pass_shader("quad_position"));
}

#[test]
fn the_plan_places_page_and_region() {
    use crate::draw_plan::glass::{BackdropKeys, GlassPlan};
    use crate::scene::Scene;
    use crate::test_support::{glass_at, rect};
    let surface = Size { w: 400, h: 800 };
    let mut scene = Scene::default();
    scene.push_glass(glass_at(rect(0.0, 0.0, 400.0, 60.0)));
    scene.push_glass(glass_at(rect(41.0, 723.0, 320.0, 60.0)));
    let facts = crate::damage::FrameFacts {
        surface,
        clear: crate::color::Rgba(0, 0, 0, 255),
        atlas_uploaded: false,
    };
    let mut plan = GlassPlan::new();
    plan.make(
        (&scene, &PictureStamps::ALL),
        facts,
        &mut BackdropKeys::new(),
    );
    assert_eq!(plan.surfaces().len(), 2);
    for (i, placed) in plan.surfaces().iter().enumerate() {
        let strip = plan.strip(i as u16, 0).expect("the page in one piece");
        let pass = SurfacePx::Page(strip.target_corner());
        // The centre of a texel of the region, as the shrink maps it on the page, then on the surface.
        let on_surface = |x: u32, y: u32| {
            let [ox, oy] = strip.shrink_origin();
            pass.of([(x as f32 + 0.5) * 2.0 + ox, (y as f32 + 0.5) * 2.0 + oy])
        };
        let PixelRect { x, y, w, h } = placed.region;
        let [ox, oy] = placed.origin_half.map(|v| 2.0 * v as f32 + 1.0);
        assert_eq!(on_surface(x, y), [ox, oy], "between its first two pixels");
        let last = on_surface(x + w - 1, y + h - 1);
        assert!(last[0] + 1.0 >= (placed.reach.x + placed.reach.w) as f32);
        assert!(last[1] + 1.0 >= (placed.reach.y + placed.reach.h) as f32);
    }
    assert_ne!(
        plan.strip(1, 0).map(|strip| strip.shrink_origin()),
        Some([0.0; 2]),
        "its region is not at the target's corner"
    );
}
