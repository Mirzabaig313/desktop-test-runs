//! The glass class of the cost model: the surfaces, the instances under each reach, and the
//! areas of the backdrop, the blur and the composite.

use super::*;
use crate::glass::read_reach_px;
use crate::picture_plan::PictureStamps;
use crate::scene::{Glass, Kind};
use crate::test_support::{glass_at, picture_at, push_glass_or_quad};

const BAR: Rect = Rect {
    x: 200.0,
    y: 200.0,
    w: 400.0,
    h: 80.0,
};

/// [`glass_at`]'s reach past its bounds: its blur of 24 px reaches farther than its sharp read. Its lens
/// reads inside the bounds.
fn reach() -> f32 {
    read_reach_px(24.0)
}

/// The area of `BAR` grown by `reach` on every side.
fn reach_area() -> f64 {
    let r = f64::from(reach());
    (f64::from(BAR.w) + 2.0 * r) * (f64::from(BAR.h) + 2.0 * r)
}

#[test]
fn cost_counts_backdrop_under_reach() {
    let r = reach();
    let mut s = Scene::default();
    // Under the reach, past the bounds: in the backdrop.
    s.push_quad(plain(rect(BAR.x - r + 4.0, BAR.y, 2.0, 2.0), 255));
    // Past the reach: not in it.
    s.push_quad(plain(rect(BAR.x - r - 10.0, BAR.y, 2.0, 2.0), 255));
    s.push_glass(glass_at(BAR));
    // The glass's content draws after it: not in its backdrop.
    s.push_quad(plain(rect(BAR.x + 10.0, BAR.y + 10.0, 20.0, 20.0), 255));
    let c = s.cost(SURFACE).glass;
    assert_eq!(c.surfaces, 1);
    assert_eq!(c.backdrop_instances, 1);
    assert_eq!(c.reused, 0);
    assert_eq!(c.composite_area_px, f64::from(BAR.w * BAR.h));
    let half = reach_area() / 4.0;
    assert!((c.backdrop_area_px - half).abs() < 1e-6, "{c:?}");
    // Its sharp read lies between rungs 0 and 1 and its blurred one between 3 and 4: four passes down,
    // each a quarter of the one before, and three up, to rung 1 at half size and 3 and 4 smaller.
    let down = 1.0 / 4.0 + 1.0 / 16.0 + 1.0 / 64.0 + 1.0 / 256.0;
    let passes = down + 1.0 + 1.0 / 16.0 + 1.0 / 64.0;
    assert!((c.blur_area_px - half * passes).abs() < 1e-6, "{c:?}");
}

/// The cost of one glass bar at [`BAR`] with the given sharp read, blur and mix, over one quad.
fn cost_reading(sharp_px: f32, blur_px: f32, mix: [f32; 2]) -> GlassCost {
    let mut s = Scene::default();
    s.push_quad(plain(BAR, 255));
    s.push_glass(Glass {
        sharp_px,
        blur_px,
        mix,
        ..glass_at(BAR)
    });
    s.cost(SURFACE).glass
}

#[test]
fn cost_counts_only_the_rungs_read() {
    // The blur's passes as a share of the half-size backdrop's area.
    let passes = |sharp_px: f32, blur_px: f32, mix: [f32; 2]| {
        let c = cost_reading(sharp_px, blur_px, mix);
        assert_eq!((c.surfaces, c.backdrop_instances), (1, 1));
        c.blur_area_px / c.backdrop_area_px
    };
    let near = |got: f64, want: f64| assert!((got - want).abs() < 1e-9, "{got} for {want}");
    // The backdrop as it is alone: no pass.
    near(passes(1.0, 24.0, [1.0; 2]), 0.0);
    // A blur on rung 1: down once and up at half size. Clear's.
    near(passes(1.0, 5.228, [0.5; 2]), 0.25 + 1.0);
    // A blur on rung 3, and none of the rungs under it: down to level 3 and up once, to level 2.
    let down = 1.0 / 4.0 + 1.0 / 16.0 + 1.0 / 64.0;
    near(passes(1.0, 21.268, [0.5; 2]), down + 1.0 / 16.0);
    // A sharp read on rung 2 beside it costs its own pass up.
    near(
        passes(10.599, 21.268, [0.5; 2]),
        down + 1.0 / 16.0 + 1.0 / 4.0,
    );
}

#[test]
fn glass_cost_is_cut_to_the_surface() {
    // A bar at the top edge: its reach above the surface is not drawn.
    let mut s = Scene::default();
    let top = Rect { y: 0.0, ..BAR };
    s.push_glass(glass_at(top));
    let c = s.cost(SURFACE).glass;
    let r = f64::from(reach());
    let area = (f64::from(BAR.w) + 2.0 * r) * (f64::from(BAR.h) + r);
    assert!((c.backdrop_area_px - area / 4.0).abs() < 1e-6, "{c:?}");
    // A glass clipped to half of it composites half.
    let mut s = Scene::default();
    s.push_clip(Rect {
        w: BAR.w / 2.0,
        ..BAR
    });
    s.push_glass(glass_at(BAR));
    assert_eq!(
        s.cost(SURFACE).glass.composite_area_px,
        f64::from(BAR.w * BAR.h / 2.0)
    );
}

#[test]
fn earlier_layers_and_kinds_fill_the_backdrop() {
    let mut s = Scene::default();
    s.push_shadow(Shadow {
        bounds: rect(BAR.x, BAR.y, 10.0, 10.0),
        radius: 0.0,
        blur: 2.0,
        color: Rgba(0, 0, 0, 255),
    });
    s.push_line(line([BAR.x, BAR.y + 5.0], [BAR.x + 50.0, BAR.y + 5.0], 2.0));
    // An earlier glass, drawn as its fallback in the backdrop of the later one.
    s.push_glass(glass_at(BAR));
    s.push_quad(plain(rect(BAR.x, BAR.y, 4.0, 4.0), 255));
    s.push_glass(glass_at(Rect {
        y: BAR.y + 40.0,
        ..BAR
    }));
    let c = s.cost(SURFACE).glass;
    assert_eq!(c.surfaces, 2);
    // The first glass's backdrop: the shadow and the line. The second's: those two, the first
    // glass and the quad.
    assert_eq!(c.backdrop_instances, 2 + 4);
}

#[test]
fn a_picture_fills_the_backdrop() {
    let mut s = Scene::default();
    s.push_picture(picture_at(BAR));
    s.push_picture(picture_at(Rect { y: 2000.0, ..BAR }));
    s.push_glass(glass_at(BAR));
    assert_eq!(s.cost(SURFACE).glass.backdrop_instances, 1);
}

#[test]
fn own_shadow_stays_out_of_backdrop() {
    // The glass's own shadow draws in its layer, under it: not in its backdrop.
    let mut s = Scene::default();
    s.push_shadow(Shadow {
        bounds: BAR,
        radius: 8.0,
        blur: 6.0,
        color: Rgba(0, 0, 0, 40),
    });
    s.push_glass(glass_at(BAR));
    assert_eq!(s.cost(SURFACE).glass.backdrop_instances, 0);
}

/// Quads, a shadow and lines, with a glass surface between the kinds when `glass` is set, and
/// its fallback quad in a layer of its own in its place when it is not: the same batches.
fn page(glass: bool) -> Scene {
    let bar = |s: &mut Scene, g: Glass| {
        if !glass {
            s.new_layer();
        }
        push_glass_or_quad(s, g, glass);
        if !glass {
            s.new_layer();
        }
    };
    let mut s = Scene::default();
    s.push_quad(plain(rect(0.0, 0.0, 1080.0, 2400.0), 255));
    bar(&mut s, glass_at(BAR));
    s.push_shadow(Shadow {
        bounds: rect(40.0, 300.0, 400.0, 200.0),
        radius: 8.0,
        blur: 6.0,
        color: Rgba(0, 0, 0, 60),
    });
    s.push_quad(plain(rect(40.0, 300.0, 400.0, 200.0), 255));
    s.push_line(line([50.0, 320.0], [400.0, 330.0], 2.0));
    bar(&mut s, glass_at(Rect { y: 900.0, ..BAR }));
    s.push_quad(plain(rect(30.0, 880.0, 600.0, 300.0), 200));
    s
}

#[test]
fn glass_costs_its_fallback_and_the_pass() {
    let twin = page(false);
    assert_eq!(twin.cost(SURFACE).glass, GlassCost::new());
    // The drawn frame is the twin's with each surface's fallback quad in its place, and the
    // pass's model is in its own class.
    let with_glass = page(true);
    assert!(with_glass.batches().iter().any(|b| b.kind == Kind::Glass));
    assert_eq!(with_glass.batches().len(), twin.batches().len());
    for config in [None, Some(CLAMPED)] {
        let price = |s: &Scene| match &config {
            None => s.cost(SURFACE),
            Some(c) => s.cost_for(SURFACE, c),
        };
        let mut g = price(&with_glass);
        assert_eq!(g.glass.surfaces, 2, "{config:?}");
        g.glass = GlassCost::new();
        assert_eq!(g, price(&twin), "{config:?}");
    }
}

#[test]
fn opaque_path_prices_glass_whole() {
    // The packer never cuts a fallback quad: one rounded instance and one draw, no interior.
    let mut s = Scene::default();
    s.push_glass(glass_at(BAR));
    let cost = s.cost_for(SURFACE, &RendererConfig::new());
    assert_eq!((cost.instances, cost.batches, cost.draws), (1, 1, 1));
    assert_eq!((cost.rounded.instances, cost.opaque_flat.instances), (1, 0));
    assert_eq!(cost.instance_bytes, 96);
}

#[test]
fn fallback_glass_runs_no_pass() {
    let mut s = Scene::default();
    s.push_glass(Glass {
        fallback_only: true,
        ..glass_at(BAR)
    });
    assert_eq!(s.cost(SURFACE).glass, GlassCost::new());
}

#[test]
fn glass_cost_allocates_nothing() {
    let mut s = mixed_batch();
    s.pop_clip();
    s.push_glass(glass_at(BAR));
    s.push_glass(glass_at(Rect { y: 0.0, ..BAR }));
    let mut c = FrameCost::default();
    assert_eq!(heap_ops(|| c = s.cost(SURFACE)), 0);
    assert_eq!(c.glass.surfaces, 2);
}

#[test]
fn glass_that_runs_costs_no_quad() {
    use crate::damage::FrameFacts;
    use crate::draw_plan::glass::{BackdropKeys, GlassPlan};
    let mut s = Scene::default();
    s.push_quad(plain(rect(0.0, 0.0, 10.0, 10.0), 255));
    s.push_glass(glass_at(BAR));
    s.push_glass(Glass {
        fallback_only: true,
        ..glass_at(Rect { y: 900.0, ..BAR })
    });
    let facts = FrameFacts {
        surface: SURFACE,
        clear: crate::color::Rgba(0, 0, 0, 255),
        atlas_uploaded: false,
    };
    let (mut plan, mut keys) = (GlassPlan::new(), BackdropKeys::new());
    let mut cost = || {
        plan.make((&s, &PictureStamps::ALL), facts, &mut keys);
        keys.commit();
        s.cost_routed(SURFACE, ClipRouting::FragmentTest, GlassForm::Pass(&plan))
    };
    let (first, again) = (cost(), cost());
    // The square, the glass and the fallback quad: one batch of glass, two draws.
    assert_eq!((first.instances, first.batches, first.draws), (3, 2, 3));
    assert_eq!(first.instance_bytes, 96 + 208 + 96);
    assert_eq!(first.rounded.instances, 1, "the fallback alone");
    let as_fallbacks = s.cost(SURFACE);
    assert_eq!(as_fallbacks.rounded.instances, 2);
    assert_eq!((first.glass, first.glass.reused), (as_fallbacks.glass, 0));
    assert_eq!((again.glass.surfaces, again.glass.reused), (1, 1));
}
