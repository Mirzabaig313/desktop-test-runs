//! Glass in a frame drawn with depth, as every phone draws one: pass A's interiors hide it where a later
//! opaque quad covers it, and nothing it covers is hidden for it.

use super::*;
use crate::backend::TextureUpload;
use crate::color::Rgba;
use crate::draw_plan::FrameLayout;
use crate::draw_plan::glass::MAX_BACKDROP_INSTANCES;
use crate::glass_scenes::{BLUE, Page, RED, SIDE, cut_scene, plain, upper_bars};
use crate::renderer_config::RendererConfig;
use crate::scene::{Picture, Scene};
use crate::test_support::{flat_picture, glass_at, glass_page, picture_at, rect};
use crate::testing::reference::ReferenceAtlases;
use crate::vulkan::headless::Headless;

fn depth_gpu(side: u32) -> Option<Headless> {
    Headless::with_depth(square(side), &RendererConfig::new())
}

fn draw_with_depth(gpu: &mut Headless, what: &str, scene: Scene) {
    draw_checked(gpu, what, scene);
    assert_eq!(gpu.backend().frame_layout, FrameLayout::Depth, "{what}");
}

#[test]
fn depth_frames_match_the_reference() {
    let Some(mut gpu) = depth_gpu(SIDE) else {
        return;
    };
    draw_with_depth(&mut gpu, "two bars with depth", Page::new().scene());
    for (name, page) in upper_bars() {
        draw_with_depth(&mut gpu, name, page.scene());
    }
}

#[test]
fn a_later_card_covers_glass() {
    let Some(mut gpu) = depth_gpu(SIDE) else {
        return;
    };
    // Opaque cards before, between and after the surfaces, which lie over one another, and a scrim last.
    let mut scene = Scene::default();
    scene.push_quad(plain(rect(0.0, 0.0, 400.0, 200.0), RED));
    scene.push_glass(glass_at(rect(20.0, 20.0, 200.0, 120.0)));
    scene.push_quad(plain(rect(100.0, 60.0, 80.0, 60.0), BLUE));
    scene.push_glass(glass_at(rect(60.0, 80.0, 200.0, 120.0)));
    scene.push_glass(glass_at(rect(280.0, 80.0, 100.0, 60.0)));
    scene.push_quad(plain(rect(200.0, 100.0, 120.0, 60.0), RED));
    scene.push_quad(plain(rect(0.0, 150.0, 400.0, 250.0), Rgba(0, 0, 0, 90)));
    draw_with_depth(&mut gpu, "cards over glass", scene);
}

#[test]
fn surfaces_of_many_layers_keep_their_order() {
    let Some(mut gpu) = depth_gpu(96) else {
        return;
    };
    draw_with_depth(
        &mut gpu,
        "surfaces over others with depth",
        glass_page(true),
    );
}

#[test]
fn a_strip_drawn_twice_has_no_seam_with_depth() {
    let Some(mut gpu) = depth_gpu(crate::glass_scenes::CUT_SIDE) else {
        return;
    };
    let glasses = &crate::glass_scenes::TOOLBAR_AND_SIDEBAR;
    draw_with_depth(
        &mut gpu,
        "a toolbar and a sidebar with depth",
        cut_scene(glasses),
    );
}

/// Two surfaces, each with a layer of its own. What `under` draws lies under the first one and turns it to its
/// fallback; the second one lies on an opaque card and stays glass. A new backend draws them: a target that
/// the first layer had from an earlier frame would hide a second layer that needs it.
fn draw_beside_a_dead_layer(
    what: &str,
    uploads: Vec<TextureUpload>,
    under: impl FnOnce(&mut Scene),
) {
    let Some(mut gpu) = depth_gpu(SIDE) else {
        return;
    };
    let mut scene = Scene::default();
    scene.push_quad(plain(rect(0.0, 0.0, 400.0, 400.0), BLUE));
    under(&mut scene);
    scene.push_glass(glass_at(rect(10.0, 10.0, 160.0, 80.0)));
    scene.push_quad(plain(rect(200.0, 200.0, 150.0, 100.0), RED));
    scene.push_glass(glass_at(rect(180.0, 220.0, 180.0, 60.0)));
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&uploads);
    draw_uploading(&mut gpu, what, scene, uploads, &atlases);
    assert_eq!(gpu.backend().frame_layout, FrameLayout::Depth, "{what}");
    let plan = gpu.backend().glass.plan().expect("a plan");
    let live: Vec<bool> = plan.layers().iter().map(|layer| layer.is_live()).collect();
    assert_eq!(live, [false, true], "{what}");
}

#[test]
fn glass_beside_a_layer_turned_solid_keeps_its_order() {
    let uploads = vec![flat_picture(0, RED)];
    draw_beside_a_dead_layer("a secret photo under the first layer", uploads, |scene| {
        scene.push_picture(Picture {
            secret: true,
            ..picture_at(rect(20.0, 20.0, 100.0, 60.0))
        });
    });
}

#[test]
fn glass_beside_a_full_layer_keeps_its_order() {
    draw_beside_a_dead_layer("a first layer past its instances", Vec::new(), |scene| {
        for i in 0..=MAX_BACKDROP_INSTANCES {
            let at = rect(
                20.0 + (i % 60) as f32 * 2.0,
                20.0 + (i / 60) as f32,
                1.0,
                1.0,
            );
            scene.push_quad(plain(at, RED));
        }
    });
}
