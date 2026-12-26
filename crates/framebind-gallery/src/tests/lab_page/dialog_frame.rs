//! The lab page's S3 dialog frame is the scene set's settled dialog from its first drawn frame:
//! the dialog's fade would otherwise sit inside the run of 20 frames and its numbers.

use framebind_render::color::to_linear_premul;
use framebind_widgets::default_theme;

use super::{frame_label, lab, leave, press, quads};
use crate::scene_set::SceneId;
use crate::tests::Phone;
use framebind_core::testing;

/// Whether `fill` is the card's surface colour at an opacity between clear and whole.
fn half_faded_surface(fill: [f32; 4]) -> bool {
    let surface = to_linear_premul(default_theme(false).colors.surface);
    fill[3] > 0.0 && fill[3] < 1.0 && (0..3).all(|i| (fill[i] / fill[3] - surface[i]).abs() < 0.002)
}

#[test]
fn the_s3_dialog_frame_is_never_half_faded() {
    let mut p = lab();
    press(&mut p, &frame_label(SceneId::StackedSheets, 2));
    let scrim = default_theme(false).colors.scrim;
    let mut whole = false;
    while let Some(scene) = p.frame() {
        let drawn = testing::instances(&scene);
        let faded = drawn.quads.iter().any(|q| half_faded_surface(q.fill));
        assert!(!faded, "a faded frame");
        whole |= !quads(&scene, scrim).is_empty();
    }
    assert!(whole, "the dialog is drawn, scrim and all");
}

#[test]
fn the_platform_setting_outlives_a_lab_scene() {
    let mut p = lab();
    let reduce = p.g.env.reduce_motion;
    let setting = |p: &mut Phone| p.app.update(|| reduce.get_untracked());
    press(&mut p, &frame_label(SceneId::StackedSheets, 2));
    p.settle();
    // The platform turns animations off while the scene is shown, and the scene ends.
    p.app.set_reduce_motion(true);
    leave(&mut p, SceneId::StackedSheets, 2);
    assert!(setting(&mut p), "the platform's value is the app's");
    p.app.set_reduce_motion(false);
    press(&mut p, &frame_label(SceneId::StackedSheets, 2));
    p.settle();
    p.app.set_reduce_motion(true);
    p.app.set_reduce_motion(false);
    leave(&mut p, SceneId::StackedSheets, 2);
    assert!(!setting(&mut p));
}
