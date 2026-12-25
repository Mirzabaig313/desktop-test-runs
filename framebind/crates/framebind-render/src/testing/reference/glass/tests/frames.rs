//! The plans of frames that follow one another: which layers a backend would not blur again.

use super::super::pass::{GlassFrame, GlassFrames};
use crate::color::Rgba;
use crate::geometry::{Rect, Size};
use crate::scene::{Glass, Quad, Scene};
use crate::test_support::{glass_at, rect};

const SURFACE: Size = Size { w: 400, h: 600 };
const PAGE: Rgba = Rgba(240, 240, 240, 255);

fn plain(bounds: Rect, fill: Rgba) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    }
}

/// A card of `card` under a glass bar, and far from it a square of `far`.
fn page(card: Rgba, far: Rgba) -> Scene {
    let mut scene = Scene::default();
    scene.push_quad(plain(rect(20.0, 20.0, 200.0, 60.0), card));
    scene.push_quad(plain(rect(20.0, 560.0, 20.0, 20.0), far));
    scene.push_glass(glass_at(rect(0.0, 0.0, 400.0, 40.0)));
    scene
}

#[test]
fn frames_tell_the_reused_layers() {
    let (red, blue) = (Rgba(200, 30, 30, 255), Rgba(30, 30, 200, 255));
    let mut frames = GlassFrames::new();
    let mut plan = |scene: &Scene, uploaded| frames.plan(scene, PAGE, SURFACE, uploaded);
    let blurred = GlassFrame {
        layers: 1,
        reused_layers: 0,
        glass_surfaces: 1,
        fallback_surfaces: 0,
    };
    let reused = GlassFrame {
        reused_layers: 1,
        ..blurred
    };
    assert_eq!(plan(&page(red, red), false), blurred, "the first frame");
    assert_eq!(
        plan(&page(red, blue), false),
        reused,
        "a change away from it"
    );
    assert_eq!(plan(&page(blue, blue), false), blurred, "a change under it");
    assert_eq!(plan(&page(blue, blue), true), blurred, "an atlas upload");
    assert_eq!(plan(&page(blue, blue), false), reused, "the same frame");
}

#[test]
fn frames_count_the_fallback_surfaces() {
    let mut scene = page(PAGE, PAGE);
    scene.push_glass(Glass {
        fallback_only: true,
        ..glass_at(rect(0.0, 400.0, 400.0, 40.0))
    });
    let frame = GlassFrames::new().plan(&scene, PAGE, SURFACE, false);
    assert_eq!((frame.glass_surfaces, frame.fallback_surfaces), (1, 1));
    let empty = GlassFrames::new().plan(&Scene::default(), PAGE, SURFACE, false);
    assert_eq!(empty, GlassFrame::default());
}
