//! Pictures in the cost model: a class of their own, and one draw for each run of one slot.

use super::*;
use crate::backend::TextureSlot;
use crate::instances::PictureInstance;
use crate::scene::Picture;

fn picture(bounds: Rect, slot: u32) -> Picture {
    Picture {
        bounds,
        uv: rect(0.0, 0.0, 4.0, 4.0),
        radii: [2.0; 4],
        opacity: 255,
        texture: TextureSlot::new(slot),
        generation: 1,
        opaque: false,
        secret: false,
    }
}

#[test]
fn pictures_have_their_own_cost_class() {
    let mut s = Scene::default();
    s.push_picture(picture(rect(10.0, 20.0, 30.0, 40.0), 0));
    s.push_picture(picture(rect(100.0, 20.0, 10.0, 10.0), 0));
    let c = s.cost(SURFACE);
    assert_eq!(c.picture, ClassCost::new(2, 1300.0));
    assert_eq!(c.rounded, ClassCost::default(), "not a rounded quad");
    assert_eq!(c.instances, 2);
    assert_eq!(c.instance_bytes, 2 * size_of::<PictureInstance>() as u64);
    assert_near(c.overdraw() * c.surface_px, 1300.0);
    assert_near(shaded(&c), 1300.0);
}

#[test]
fn a_picture_outside_its_clip_counts_there() {
    let mut s = Scene::default();
    s.push_clip(rect(0.0, 0.0, 20.0, 100.0));
    s.push_picture(picture(rect(10.0, 0.0, 20.0, 10.0), 0));
    let c = s.cost(SURFACE);
    assert_eq!(c.picture, ClassCost::new(1, 100.0));
    assert_eq!(c.outside_clip, ClassCost::new(1, 100.0));
}

#[test]
fn a_picture_batch_draws_once_per_slot_run() {
    let mut s = Scene::default();
    for (x, slot) in [(0.0, 1), (10.0, 1), (20.0, 2), (30.0, 1)] {
        s.push_picture(picture(rect(x, 0.0, 8.0, 8.0), slot));
    }
    let c = s.cost(SURFACE);
    assert_eq!(c.batches, 1);
    assert_eq!(c.draws, 3, "slots 1, 2 and 1 again");
}

#[test]
fn costing_pictures_allocates_nothing() {
    let depth = RendererConfig::new()
        .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
        .with_stage(RendererStage::ClampedClip, StageChoice::On)
        .with_stage(RendererStage::OpaquePath, StageChoice::On);
    let mut s = Scene::default();
    s.push_quad(Quad {
        bounds: rect(0.0, 0.0, 200.0, 50.0),
        radii: [0.0; 4],
        fill: Rgba(10, 20, 30, 255),
        border_width: 0.0,
        border: Rgba(10, 20, 30, 255),
    });
    for (i, slot) in [1, 1, 2, 3].into_iter().enumerate() {
        s.push_picture(picture(rect(40.0 * i as f32, 0.0, 30.0, 30.0), slot));
    }
    for config in [&CLAMPED, &depth] {
        let mut c = FrameCost::default();
        assert_eq!(heap_ops(|| c = s.cost_for(SURFACE, config)), 0);
        assert_eq!(c.picture.instances, 4);
    }
}
