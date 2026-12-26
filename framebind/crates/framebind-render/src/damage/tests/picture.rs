//! Pictures in the damage walk: each picture is hashed with its generation and its slot, so an
//! upload damages the pictures of its slot and no other instance.

use super::*;
use crate::backend::{PictureUpload, TextureSlot, TextureUpload};
use crate::scene::Picture;
use crate::testing::reference::SimulatedSwapchain;

const SIDE: u32 = 8;

/// A picture of slot `slot` at generation `generation`, an 8 px square at (`x`, 0) showing the
/// whole of its texture.
fn picture(x: f32, slot: u32, generation: u32) -> Picture {
    let side = SIDE as f32;
    Picture {
        bounds: rect(x, 0.0, side, side),
        uv: rect(0.0, 0.0, side, side),
        radii: [0.0; 4],
        opacity: 255,
        texture: TextureSlot::new(slot),
        generation,
        opaque: true,
        secret: false,
    }
}

/// A scene of one picture for each `(x, slot, generation)`, in this order.
fn pictures(items: &[(f32, u32, u32)]) -> Scene {
    let mut scene = Scene::default();
    for &(x, slot, generation) in items {
        scene.push_picture(picture(x, slot, generation));
    }
    scene
}

/// A create of an 8 px square of one opaque colour into `slot`.
fn create(slot: u32, texel: [u8; 4]) -> TextureUpload {
    let pixels = texel.repeat((SIDE * SIDE) as usize);
    TextureUpload::Picture(PictureUpload::Create {
        slot: TextureSlot::new(slot),
        width: SIDE,
        height: SIDE,
        opaque: true,
        pixels,
    })
}

fn release(slot: u32) -> TextureUpload {
    TextureUpload::Picture(PictureUpload::Release {
        slot: TextureSlot::new(slot),
    })
}

/// The hashes of `scene`'s instances, from a tracker of their own.
fn hashes_of(scene: &Scene) -> Vec<u64> {
    let mut tracker = DamageTracker::new();
    tracker.track(scene, facts());
    tracker.hashes().to_vec()
}

#[test]
fn an_upload_damages_only_its_slots_pictures() {
    // Two images: the first two frames are full redraws, each of an image drawn for the first time.
    let mut swapchain = SimulatedSwapchain::new(2, SURFACE);
    let red = [255, 0, 0, 255];
    let scene = pictures(&[(0.0, 0, 1), (100.0, 1, 1)]);
    swapchain.draw(&scene, CLEAR, &[create(0, red), create(1, red)]);
    let still = swapchain.draw(&scene, CLEAR, &[]);
    assert_eq!(
        still.region, None,
        "the second image is drawn for the first time"
    );
    // Slot 0's picture is replaced: its pictures carry the new generation.
    let uploads = [release(0), create(0, [0, 0, 255, 255])];
    let frame = swapchain.draw(&pictures(&[(0.0, 0, 2), (100.0, 1, 1)]), CLEAR, &uploads);
    assert_eq!(
        frame.region,
        Some([0, 0, SIDE, SIDE]),
        "only slot 0's picture is redrawn"
    );
    assert_eq!(
        frame.difference.differing_pixels, 0,
        "{:?}",
        frame.difference
    );
}

#[test]
fn a_new_generation_changes_the_hash() {
    let before = hashes_of(&pictures(&[(0.0, 3, 1), (100.0, 4, 1)]));
    let after = hashes_of(&pictures(&[(0.0, 3, 2), (100.0, 4, 1)]));
    assert_eq!(before.len(), 2, "both pictures are hashed");
    assert_ne!(before[0], after[0], "the new generation");
    assert_eq!(before[1], after[1], "the other slot's picture");
}

#[test]
fn a_new_slot_changes_the_hash() {
    // Two slots at the same generation show different texels through equal bytes.
    let before = hashes_of(&pictures(&[(0.0, 3, 1)]));
    let after = hashes_of(&pictures(&[(0.0, 5, 1)]));
    assert_eq!(before.len(), 1, "the picture is hashed");
    assert_ne!(before, after);
}

#[test]
fn a_moved_picture_damages_old_and_new() {
    let mut tracker = DamageTracker::new();
    tracker.track(&pictures(&[(0.0, 0, 1)]), facts());
    tracker.commit();
    let damage = tracker.track(&pictures(&[(100.0, 0, 1)]), facts());
    let Damage::Region(region) = damage else {
        panic!("a moved picture is a region: {damage:?}");
    };
    assert_eq!(
        region.rects(),
        [px(0, 0, SIDE, SIDE), px(100, 0, SIDE, SIDE)]
    );
}

#[test]
fn a_picture_upload_is_not_an_atlas_upload() {
    assert!(!atlas_uploaded(&[create(0, [1, 2, 3, 255]), release(1)]));
    assert!(!atlas_uploaded(&[]));
    let region = TextureUpload::region(crate::backend::Atlas::Grey, 0, 0, 1, 1, vec![9]);
    assert!(atlas_uploaded(&[release(1), region]));
}

#[test]
fn packing_and_hashing_pictures_allocates_nothing() {
    use crate::draw_plan::GlassForm;
    use crate::pack::opaque::FrameOrdering;
    use crate::pack::{Ring, SplitFrame, pack_split};
    // A card, pictures of three slots over it, and a card over them: the pictures are numbered,
    // end the card's run and are hashed with their slots.
    let mut scene = Scene::default();
    let card = |x: f32| Quad {
        bounds: rect(x, 0.0, 40.0, 40.0),
        radii: [0.0; 4],
        fill: Rgba(10, 20, 30, 255),
        border_width: 0.0,
        border: Rgba(10, 20, 30, 255),
    };
    scene.push_quad(card(0.0));
    for (i, slot) in [1, 1, 2, 3].into_iter().enumerate() {
        scene.push_picture(picture(10.0 * i as f32, slot, 1));
    }
    scene.push_quad(card(4.0));
    let ring = Ring::new(1 << 16, 2);
    let mut tracker = DamageTracker::new();
    let mut runs = Vec::new();
    let pack = |frame: u32, tracker: &mut DamageTracker, runs: &mut Vec<_>| {
        let split = SplitFrame {
            scene: &scene,
            glass: GlassForm::Fallback,
            surface: SURFACE,
            ordering: FrameOrdering::Depth,
        };
        pack_split(
            &ring,
            frame,
            split,
            Some((tracker, facts())),
            |_, _| {},
            runs,
        )
    };
    // The first frame grows the run list; the next one is a steady frame.
    pack(0, &mut tracker, &mut runs);
    tracker.commit();
    let mut packed = None;
    let ops = heap_ops(|| packed = Some(pack(1, &mut tracker, &mut runs)));
    assert_eq!(ops, 0);
    let packed = packed.expect("set above");
    assert_eq!(packed.arrays[Kind::Picture.index()].1, 4);
    assert!(packed.sequenced, "the pictures are numbered");
}
