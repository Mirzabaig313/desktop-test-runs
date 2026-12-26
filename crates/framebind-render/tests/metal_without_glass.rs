//! A build without the `glass` feature draws each glass surface on Metal as its fallback quad: the
//! frame of the reference that does not run the pass. The crate's unit tests build the pass always, so
//! this test is of the library as an app without glass links it.
#![cfg(all(target_vendor = "apple", not(feature = "glass")))]

use framebind_render::color::Rgba;
use framebind_render::geometry::{Rect, Size};
use framebind_render::scene::{Glass, GlassLens, GlassRim, Quad, Scene};
use framebind_render::testing::metal::Renderer;
use framebind_render::testing::reference::{ReferenceAtlases, compare_rgba, render};

const SURFACE: Size = Size { w: 96, h: 96 };
const CLEAR: Rgba = Rgba(30, 60, 90, 255);
const BOUNDS: Rect = Rect {
    x: 8.0,
    y: 20.0,
    w: 80.0,
    h: 40.0,
};
const FALLBACK: Rgba = Rgba(250, 200, 60, 255);

/// Upright red bars, and over them a surface of `BOUNDS`.
fn page() -> Scene {
    let mut scene = Scene::default();
    for i in 0..6u8 {
        scene.push_quad(Quad {
            bounds: Rect {
                x: 16.0 * f32::from(i),
                y: 0.0,
                w: 8.0,
                h: 96.0,
            },
            radii: [0.0; 4],
            fill: Rgba(220, 30, 30, 255),
            border_width: 0.0,
            border: Rgba(0, 0, 0, 0),
        });
    }
    scene.push_glass(Glass {
        bounds: BOUNDS,
        radii: [0.0; 4],
        fallback: FALLBACK,
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
        blur_px: 12.0,
        sharp_px: 0.0,
        tone: [0.0, 1.0, 0.0, 1.0],
        mix: [0.0; 2],
        lens: GlassLens {
            band_px: 0.0,
            curve_px: 0.0,
            blur_share: 0.0,
        },
        rim: GlassRim {
            line: [0.0; 2],
            glow: [0.0; 2],
            line_px: 0.0,
            glow_px: 0.0,
            side_power: 0.0,
            floor: 0.0,
        },
        fallback_only: false,
        opacity: 1.0,
    });
    scene
}

#[test]
fn a_build_without_glass_draws_fallbacks() {
    let Some(mut renderer) = Renderer::new(SURFACE).expect("a Metal renderer") else {
        return;
    };
    let scene = page();
    let image = renderer
        .draw(&scene, Vec::new(), CLEAR)
        .expect("the frame draws");
    assert_eq!(image.pixel(48, 40), [250, 200, 60, 255], "the solid fill");
    let reference = render(&scene, CLEAR, SURFACE, &ReferenceAtlases::new()).image;
    let comparison = compare_rgba(&reference.pixels, &image.pixels, SURFACE.w);
    assert!(
        comparison.max_channel_delta <= 4,
        "{}",
        comparison.max_channel_delta
    );
    assert_eq!(renderer.frame_report(&scene).cost.glass.reused, 0);
}
