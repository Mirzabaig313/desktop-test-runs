//! Frame sequences on the simulated swapchain: every frame of every image, drawn with `LOAD`
//! inside its region, equals a full redraw byte for byte.

use super::super::swapchain::LoadAreas;
use super::*;
use crate::damage::skip::MAX_SKIPPED_FRAMES;

mod scaled;

/// The surface of every sequence here, in px: 12,288 of them, so a region of more than 6,144
/// is full damage.
const SURFACE: Size = Size { w: 128, h: 96 };
const PAPER: Rgba = Rgba(240, 240, 235, 255);
const INK: Rgba = Rgba(30, 40, 90, 255);

/// One frame to draw: the scene, its clear colour and the atlas uploads that come with it.
struct Shot {
    scene: Scene,
    clear: Rgba,
    uploads: Vec<TextureUpload>,
}

fn shot(clear: Rgba, push: impl FnOnce(&mut Scene)) -> Shot {
    let mut scene = Scene::default();
    push(&mut scene);
    Shot {
        scene,
        clear,
        uploads: Vec::new(),
    }
}

/// A rounded quad with a border: antialiased edges that blend over what is under them.
fn card(bounds: Rect, fill: Rgba) -> Quad {
    Quad {
        bounds,
        radii: [3.0; 4],
        fill,
        border_width: 1.0,
        border: Rgba(120, 120, 130, 255),
    }
}

/// What every sequence draws besides its moving part: a card at the foot and a translucent
/// band above it. Nothing covers the surface above them, so a moving part there is drawn
/// over the clear colour alone, and a pixel it leaves stays unless something repaints it.
fn backdrop(scene: &mut Scene) {
    scene.push_quad(card(rect(6.0, 72.0, 116.0, 18.0), Rgba(255, 255, 255, 255)));
    scene.push_quad(quad(rect(6.0, 62.0, 116.0, 6.0), Rgba(0, 0, 0, 40)));
}

/// Fails when the frame differs from a full redraw.
fn check(frame: &SimulatedFrame, index: usize) {
    assert_eq!(
        frame.difference.differing_pixels, 0,
        "frame {index} on image {}: pixels differ from a full redraw (the first at {:?})",
        frame.image, frame.difference.first_differing_px
    );
}

/// Draws every shot on a swapchain of `images` images and checks each against a full redraw,
/// twice: with the pass over the region's rectangles, and with the pass the backend records,
/// over the region's bounding box. Gives the frames of the first.
fn play(images: usize, shots: &[Shot]) -> Vec<SimulatedFrame> {
    let frames = play_with(images, LoadAreas::Rectangles, shots);
    play_with(images, LoadAreas::Box, shots);
    frames
}

/// [`play`] with one pass model.
fn play_with(images: usize, areas: LoadAreas, shots: &[Shot]) -> Vec<SimulatedFrame> {
    let mut swapchain = SimulatedSwapchain::new(images, SURFACE);
    swapchain.set_load_areas(areas);
    shots
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let frame = swapchain.draw(&s.scene, s.clear, &s.uploads);
            check(&frame, i);
            frame
        })
        .collect()
}

/// Whether `inner` lies inside `outer`, both `[x, y, w, h]` in px.
fn inside(inner: [u32; 4], outer: [u32; 4]) -> bool {
    inner[0] >= outer[0]
        && inner[1] >= outer[1]
        && inner[0] + inner[2] <= outer[0] + outer[2]
        && inner[1] + inner[3] <= outer[1] + outer[3]
}

/// Eight dots round (64, 48); the lead dot is opaque and the others fade by their distance
/// behind it.
fn spinner(scene: &mut Scene, step: usize) {
    for dot in 0..8_usize {
        let angle = dot as f32 * std::f32::consts::TAU / 8.0;
        let (x, y) = (64.0 + 16.0 * angle.cos(), 48.0 + 16.0 * angle.sin());
        let age = (dot + 8 - step % 8) % 8;
        let alpha = 255 - 30 * age as u8;
        scene.push_quad(card(
            rect(x - 3.0, y - 3.0, 6.0, 6.0),
            Rgba(30, 40, 90, alpha),
        ));
    }
}

/// An 8 px square on its `step`th of eight places along a row, never on the place before.
fn hopper(scene: &mut Scene, step: usize) {
    let x = 12.5 + 12.0 * (step % 8) as f32;
    scene.push_quad(card(rect(x, 20.5, 8.0, 8.0), INK));
}

#[test]
fn a_spinner_step_equals_a_full_redraw() {
    let shots: Vec<_> = (0..12)
        .map(|step| {
            shot(PAPER, |s| {
                backdrop(s);
                spinner(s, step);
            })
        })
        .collect();
    let frames = play(3, &shots);
    // From the fourth frame on every image has been drawn: the step redraws the spinner's
    // box and nothing else.
    for (i, frame) in frames.iter().enumerate().skip(3) {
        let region = frame
            .region
            .unwrap_or_else(|| panic!("frame {i} is full damage"));
        assert!(inside(region, [44, 28, 40, 40]), "frame {i}: {region:?}");
    }
}

#[test]
fn a_glass_step_equals_a_full_redraw() {
    // A glass surface slides off a square that stays.
    let shots: Vec<_> = (0..10)
        .map(|step| {
            shot(PAPER, |s| {
                backdrop(s);
                hopper(s, 0);
                let x = 10.5 + 4.0 * step as f32;
                s.push_glass(crate::test_support::glass_at(rect(x, 16.0, 30.0, 20.0)));
            })
        })
        .collect();
    let frames = play(3, &shots);
    for (i, frame) in frames.iter().enumerate().skip(3) {
        assert!(frame.region.is_some(), "frame {i} is full damage");
    }
}

/// A blinking caret in a field, in the two forms a text field can draw it. A field with a
/// translucent fill: the caret sits over blended and antialiased pixels and the bare clear
/// colour, so a pass that does not clear its region leaves the caret's old pixels.
fn blinking_caret(always_pushed: bool) -> Vec<Shot> {
    (0..10)
        .map(|step| {
            let shown = step % 2 == 0;
            shot(PAPER, |s| {
                backdrop(s);
                s.push_quad(card(rect(14.0, 30.0, 100.0, 20.0), Rgba(30, 40, 90, 40)));
                let caret = rect(60.0, 33.0, 1.5, 14.0);
                if always_pushed {
                    let alpha = if shown { 255 } else { 0 };
                    s.push_quad(quad(caret, Rgba(20, 20, 20, alpha)));
                } else if shown {
                    s.push_quad(quad(caret, Rgba(20, 20, 20, 255)));
                }
                s.push_quad(quad(rect(14.0, 56.0, 60.0, 4.0), INK));
            })
        })
        .collect()
}

/// The caret form that pushes its quad only while it shows, then the form that always pushes
/// it with alpha 0 while it hides. Both equal a full redraw. The first form is full damage on
/// every frame, because each blink changes the instance count; the test records that cost and
/// does not rank the forms. The second changes only the caret's bytes, so it redraws a region.
#[test]
fn a_caret_blink_equals_a_full_redraw() {
    for images in 2..=5 {
        let shown_only = play(images, &blinking_caret(false));
        for (i, frame) in shown_only.iter().enumerate() {
            assert_eq!(frame.region, None, "{images} images, frame {i}");
        }
        let always = play(images, &blinking_caret(true));
        for (i, frame) in always.iter().enumerate().skip(images) {
            let region = frame
                .region
                .unwrap_or_else(|| panic!("{images} images, frame {i} is full damage"));
            assert!(
                inside(region, [59, 32, 3, 16]),
                "{images} images, frame {i}: {region:?}"
            );
        }
    }
}

fn rows(ids: &[u32]) -> Shot {
    shot(PAPER, |s| {
        backdrop(s);
        for (i, id) in ids.iter().enumerate() {
            let width = 30.0 + 8.0 * (*id % 9) as f32;
            s.push_quad(quad(rect(12.0, 10.0 + 14.0 * i as f32, width, 10.0), INK));
        }
    })
}

#[test]
fn an_inserted_row_equals_a_full_redraw() {
    let mut shots: Vec<_> = (0..4).map(|_| rows(&[1, 2, 3, 4, 5])).collect();
    // A row between the second and third: every later row moves down.
    shots.extend((0..4).map(|_| rows(&[1, 2, 99, 3, 4, 5])));
    let frames = play(3, &shots);
    assert_eq!(frames[4].region, None, "the insert is full damage");
}

/// A glyph whose instance never changes, over a grey atlas that `uploads` rewrites.
fn glyph_shot(uploads: Vec<TextureUpload>) -> Shot {
    let mut shot = shot(BLACK, |s| {
        s.push_quad(quad(rect(2.0, 2.0, 40.0, 30.0), Rgba(60, 60, 200, 255)));
        s.push_glyph(Glyph {
            bounds: rect(20.0, 10.0, 4.0, 4.0),
            uv: rect(0.0, 0.0, 4.0, 4.0),
            color: WHITE,
        });
    });
    shot.uploads = uploads;
    shot
}

fn texels(byte: u8) -> TextureUpload {
    TextureUpload::region(Atlas::Grey, 0, 0, 4, 4, vec![byte; 16])
}

#[test]
fn an_atlas_upload_equals_a_full_redraw() {
    let mut shots = vec![glyph_shot(vec![TextureUpload::Resize(32), texels(220)])];
    shots.extend((0..2).map(|_| glyph_shot(Vec::new())));
    // The same glyph instance over new texels: nothing in the instances differs.
    shots.push(glyph_shot(vec![texels(40)]));
    shots.extend((0..3).map(|_| glyph_shot(Vec::new())));
    let frames = play(3, &shots);
    assert_eq!(frames[3].region, None, "an atlas upload is full damage");
}

#[test]
fn a_theme_switch_equals_a_full_redraw() {
    let themed = |clear: Rgba, ink: Rgba, step: usize| {
        shot(clear, move |s| {
            s.push_quad(card(rect(6.0, 6.0, 116.0, 84.0), clear));
            s.push_quad(quad(rect(14.0, 14.0, 50.0, 8.0), ink));
            s.push_quad(card(rect(14.0, 30.0, 100.0, 20.0), ink));
            hopper(s, step);
        })
    };
    let mut shots: Vec<_> = (0..4).map(|i| themed(PAPER, INK, i)).collect();
    shots.extend((4..8).map(|i| themed(INK, PAPER, i)));
    shots.extend((8..11).map(|i| themed(PAPER, INK, i)));
    let frames = play(3, &shots);
    assert_eq!(frames[4].region, None, "the switch to dark is full damage");
    assert_eq!(frames[8].region, None, "the switch to light is full damage");
}

#[test]
fn a_resize_equals_a_full_redraw() {
    let mut swapchain = SimulatedSwapchain::new(3, SURFACE);
    let shot_at = |step| shot(PAPER, |s| hopper(s, step));
    let mut frames = Vec::new();
    for step in 0..6 {
        let s = shot_at(step);
        frames.push(swapchain.draw(&s.scene, s.clear, &s.uploads));
    }
    swapchain.resize(Size { w: 96, h: 128 });
    for step in 6..14 {
        let s = shot_at(step);
        frames.push(swapchain.draw(&s.scene, s.clear, &s.uploads));
    }
    for (i, frame) in frames.iter().enumerate() {
        check(frame, i);
    }
    // The new swapchain's three images are drawn in full, then regions return.
    assert!(
        frames[6..9].iter().all(|f| f.region.is_none()),
        "{frames:?}"
    );
    assert!(frames[9..].iter().all(|f| f.region.is_some()), "{frames:?}");
}

/// Six dots, as a masked field shows them, or six bars, as it shows revealed text; the bars
/// cover each dot and reach past it on both sides.
fn secret(revealed: bool) -> Shot {
    shot(PAPER, |s| {
        backdrop(s);
        s.push_quad(card(
            rect(10.0, 30.0, 108.0, 20.0),
            Rgba(250, 250, 255, 255),
        ));
        for i in 0..6 {
            let x = 14.0 + 16.0 * i as f32;
            if revealed {
                s.push_quad(quad(rect(x - 2.0, 34.0, 10.0, 12.0), INK));
            } else {
                s.push_quad(card(rect(x, 38.0, 6.0, 6.0), INK));
            }
        }
    })
}

#[test]
fn a_remasked_secret_equals_a_full_redraw() {
    let mut shots: Vec<_> = (0..3).map(|_| secret(false)).collect();
    shots.extend((0..3).map(|_| secret(true)));
    shots.extend((0..4).map(|_| secret(false)));
    let frames = play(3, &shots);
    // Both the reveal and the mask are partial redraws of the field, never full damage.
    assert!(frames[3].region.is_some(), "the reveal");
    assert!(frames[6].region.is_some(), "the mask again");
}

#[test]
fn a_failed_frame_equals_a_full_redraw() {
    let mut swapchain = SimulatedSwapchain::new(3, SURFACE);
    let (before, failed) = (shot(PAPER, |s| hopper(s, 0)), shot(PAPER, |s| hopper(s, 3)));
    let mut frames = Vec::new();
    for _ in 0..4 {
        frames.push(swapchain.draw(&before.scene, before.clear, &[]));
    }
    // The frame is hashed, an image is acquired and written part way, and nothing is presented.
    swapchain.fail_frame(&failed.scene, failed.clear);
    // The same scene is drawn again: the failed frame's hashes must not make it look drawn.
    for _ in 0..4 {
        frames.push(swapchain.draw(&failed.scene, failed.clear, &[]));
    }
    for (i, frame) in frames.iter().enumerate() {
        check(frame, i);
    }
    assert_eq!(
        frames[4].region, None,
        "the frame after a failed one is full damage"
    );
}

#[test]
fn every_image_count_from_two_to_five() {
    for images in 2..=5 {
        let shots: Vec<_> = (0..24)
            .map(|step| {
                shot(PAPER, |s| {
                    backdrop(s);
                    hopper(s, step);
                })
            })
            .collect();
        let frames = play(images, &shots);
        // Once every image has been drawn, each frame redraws a few squares' boxes.
        for (i, frame) in frames.iter().enumerate().skip(images) {
            let region = frame
                .region
                .unwrap_or_else(|| panic!("{images} images, frame {i} is full damage"));
            assert!(
                inside(region, [12, 20, 96, 9]),
                "{images} images, frame {i}: {region:?}"
            );
        }
    }
}

#[test]
fn two_separate_changes_equal_a_full_redraw() {
    // The top-left square hops on even frames, the lower one on odd frames: a region of two
    // rectangles that no single one of them holds.
    let shots: Vec<_> = (0..18)
        .map(|step| {
            shot(PAPER, |s| {
                backdrop(s);
                let near = 6 + 12 * (step / 2 % 2);
                let far = 6 + 12 * ((step + 1) / 2 % 2);
                s.push_quad(card(rect(near as f32 + 0.5, 10.5, 8.0, 8.0), INK));
                s.push_quad(card(rect(60.0 + far as f32 + 0.5, 40.5, 8.0, 8.0), INK));
            })
        })
        .collect();
    let frames = play(3, &shots);
    assert!(frames[3..].iter().all(|f| f.region.is_some()), "{frames:?}");
}

/// Two squares hop in step at the two ends of a row, with a translucent rounded card between
/// them that never changes. The region is the two squares' rectangles; its bounding box also
/// holds a strip of the card.
fn squares_around_a_card() -> Vec<Shot> {
    (0..12)
        .map(|step| {
            shot(PAPER, |s| {
                backdrop(s);
                let hop = 12.0 * (step % 2) as f32;
                s.push_quad(card(rect(6.5 + hop, 20.5, 8.0, 8.0), INK));
                s.push_quad(card(rect(40.0, 16.0, 48.0, 18.0), Rgba(30, 40, 90, 60)));
                s.push_quad(card(rect(106.5 - hop, 20.5, 8.0, 8.0), INK));
            })
        })
        .collect()
}

#[test]
fn a_box_pass_over_a_gap_equals_a_full_redraw() {
    let frames = play_with(3, LoadAreas::Box, &squares_around_a_card());
    for (i, frame) in frames.iter().enumerate().skip(3) {
        let region = frame
            .region
            .unwrap_or_else(|| panic!("frame {i} is full damage"));
        // The box spans both squares, so it holds the card between them.
        assert!(region[2] > 90, "frame {i}: {region:?}");
    }
}

#[test]
fn a_pass_that_clears_less_than_it_draws_differs() {
    // The wrong pass: it clears the two rectangles and draws over the whole box, so the card
    // between them is blended over its own earlier pixels. The scene shows that, which is
    // what makes the box test above able to fail.
    let mut swapchain = SimulatedSwapchain::new(3, SURFACE);
    swapchain.set_load_areas(LoadAreas::ClearRectanglesDrawBox);
    let differing: u64 = squares_around_a_card()
        .iter()
        .map(|s| {
            swapchain
                .draw(&s.scene, s.clear, &s.uploads)
                .difference
                .differing_pixels
        })
        .sum();
    assert!(differing > 0, "the gap's card is drawn twice over");
}

/// A frame of a fling: a pane over the whole surface whose colour alternates, so each frame
/// changes every pixel.
fn fling_frame(i: usize) -> Shot {
    pane_frame(i % 2)
}

/// A pane over the whole surface in the `colour`th of four colours, over the backdrop.
fn pane_frame(colour: usize) -> Shot {
    let pane = Rgba(200, 200 - 40 * colour as u8, 190, 255);
    shot(PAPER, |s| {
        backdrop(s);
        s.push_quad(quad(rect(0.0, 0.0, 128.0, 96.0), pane));
    })
}

/// A frame of the screen at rest after fling frame `i`: its pane, and the spinner at `step`.
fn spinner_frame(i: usize, step: usize) -> Shot {
    let mut shot = fling_frame(i);
    spinner(&mut shot.scene, step);
    shot
}

fn fling_then_spinner(flung: usize, spun: usize) -> Vec<Shot> {
    let flung_frames = (0..flung).map(fling_frame);
    let spun_frames = (0..spun).map(|step| spinner_frame(flung - 1, step));
    flung_frames.chain(spun_frames).collect()
}

/// A fling is skipped in runs, and its frames equal a full redraw whichever frame the tracker
/// hashed. Once the spinner runs, the steps are redrawn in their box again within one skip run
/// and a probe, and every frame on the way equals a full redraw too.
#[test]
fn fling_then_spinner_equals_a_full_redraw() {
    let flung = 40;
    let shots = fling_then_spinner(flung, 80);
    for images in 2..=5 {
        let frames = play(images, &shots);
        let first_partial = frames
            .iter()
            .position(|f| f.region.is_some())
            .expect("the spinner is redrawn in a region");
        // A run of up to the cap, the probe's two frames, and the images the baseline's full
        // damage still reaches.
        let bound = flung + MAX_SKIPPED_FRAMES as usize + 2 + images;
        assert!(
            first_partial <= bound,
            "{images} images: frame {first_partial}"
        );
        for (i, frame) in frames.iter().enumerate().skip(bound) {
            let region = frame
                .region
                .unwrap_or_else(|| panic!("{images} images, frame {i} is full damage"));
            assert!(inside(region, [44, 28, 40, 40]), "frame {i}: {region:?}");
        }
    }
}

/// A small change in the middle of a skip run is drawn in full, and the fling goes on after it.
#[test]
fn a_change_in_a_fling_equals_a_redraw() {
    // Frames 3 to 6 are the first skip run (frames 1 and 2 were whole and hashed). The spinner
    // appears in frame 4 and is gone from frame 5 on.
    let mut shots: Vec<_> = (0..4).map(fling_frame).collect();
    shots.push(spinner_frame(3, 0));
    shots.extend((4..14).map(fling_frame));
    for images in 2..=5 {
        let frames = play(images, &shots);
        assert!(
            frames[3..7].iter().all(|f| f.region.is_none()),
            "{frames:?}"
        );
    }
}

/// The screen goes back to what the last hashed frame drew, after a skip run that drew other
/// panes. Compared with the hashes from before the run it would read as unchanged, and the
/// acquired image, which holds one of the run's panes, would keep it.
#[test]
fn a_return_to_the_old_scene_is_redrawn() {
    // Frames 0 to 2 are hashed (the second and third compare, both whole), 3 to 6 are the skip
    // run, 7 and 8 the probe, and the rest hashed again.
    let colours = [0, 1, 0, 2, 3, 2, 3, 0, 0, 0, 0, 0];
    let shots: Vec<_> = colours.iter().map(|&c| pane_frame(c)).collect();
    for images in 2..=5 {
        let frames = play(images, &shots);
        assert_eq!(
            frames[7].region, None,
            "{images} images: the probe's first frame"
        );
    }
}

#[test]
#[should_panic(expected = "a simulated swapchain has 2 to 5 images")]
fn one_image_is_refused() {
    SimulatedSwapchain::new(1, SURFACE);
}

#[test]
#[should_panic(expected = "a simulated swapchain has 2 to 5 images")]
fn six_images_are_refused() {
    SimulatedSwapchain::new(6, SURFACE);
}
