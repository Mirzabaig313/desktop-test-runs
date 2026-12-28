//! Partial redraw on the scene set, on the reference's simulated swapchain. Each frame has to equal
//! a full redraw.

use framebind_render::testing::reference::{SimulatedFrame, SimulatedSwapchain};

use super::Shown;
use crate::scene_set::feed::SPINNER_DP;
use crate::scene_set::{Config, Frame, SceneId, Step, Timer};

/// The smallest swapchain, for a short run. The render crate's tests sweep 2 to 5 images.
const IMAGES: usize = 2;

/// Every frame of `id` after the first. The first is drawn once for each image, so that every image
/// has content before.
fn play(id: SceneId, config: Config, dark: bool) -> Vec<(&'static str, SimulatedFrame)> {
    play_frames(id, config, dark, id.frames())
}

/// [`play`] over `frames`, which may go past the scene's own.
fn play_frames(
    id: SceneId,
    config: Config,
    dark: bool,
    frames: &[Frame],
) -> Vec<(&'static str, SimulatedFrame)> {
    let mut shown = Shown::new(id, config, dark);
    let mut swapchain = SimulatedSwapchain::new(IMAGES, shown.surface);
    let mut played = Vec::new();
    for (i, frame) in frames.iter().enumerate() {
        let scene = shown.draw(frame);
        // `take_uploads` drains. The uploads belong to the first draw of this scene.
        let uploads = shown.app.text_painter_mut().take_uploads();
        let draws = if i == 0 { IMAGES } else { 1 };
        for draw in 0..draws {
            let with = if draw == 0 { uploads.as_slice() } else { &[] };
            let drawn = swapchain.draw(&scene, shown.clear, with);
            assert_eq!(
                drawn.difference.differing_pixels,
                0,
                "{} {}: the frame differs from a full redraw (the first pixel {:?})",
                id.name(),
                frame.name,
                drawn.difference.first_differing_px
            );
            if i > 0 {
                played.push((frame.name, drawn));
            }
        }
    }
    played
}

#[test]
fn spinner_damage_stays_inside_the_spinner() {
    let config = Config::PIXEL_6;
    for dark in [false, true] {
        let played = play(SceneId::SmallChange, config, dark);
        assert_eq!(played.len(), 10, "ten spinner steps");
        // The spinner's side, with a pixel at each edge for the box snapped to whole pixels.
        let side = (SPINNER_DP * config.scale).ceil() as u32 + 2;
        for (name, frame) in played {
            let [_, _, w, h] = frame
                .region
                .unwrap_or_else(|| panic!("dark={dark} {name}: the step is full damage"));
            assert!(
                w > 0 && h > 0 && w <= side && h <= side,
                "dark={dark} {name}: {w} x {h} px, the spinner is {side}"
            );
        }
    }
}

/// The form's frames, then six more blinks.
fn form_with_blinks() -> Vec<Frame> {
    const BLINK: Frame = Frame {
        name: "blink",
        steps: &[Step::NextDeadline],
        at_rest: true,
        timer: Some(Timer::Caret),
    };
    let mut frames = SceneId::Form.frames().to_vec();
    frames.extend([BLINK; 6]);
    frames
}

#[test]
fn a_caret_blink_redraws_only_a_region() {
    let played = play_frames(SceneId::Form, Config::PIXEL_6, false, &form_with_blinks());
    assert_eq!(played.len(), 8, "caret on, caret off and six blinks");
    // The focus changes the field, which is full damage. Once every image has the focused field, a
    // blink changes only the caret.
    for (i, (name, frame)) in played.iter().enumerate().skip(IMAGES + 1) {
        let region = frame
            .region
            .unwrap_or_else(|| panic!("frame {i} {name}: the blink is full damage"));
        assert!(
            region[2] * region[3] * 100 < 1080 * 2400,
            "frame {i} {name}: {region:?} is more than 1 percent of the surface"
        );
    }
}

#[test]
fn the_list_and_transition_take_full_damage() {
    for id in [SceneId::List, SceneId::Transition] {
        for (name, frame) in play(id, Config::PIXEL_6, false) {
            assert_eq!(
                frame.region,
                None,
                "{} {name}: a scroll or a slide redraws the whole surface",
                id.name()
            );
        }
    }
}
