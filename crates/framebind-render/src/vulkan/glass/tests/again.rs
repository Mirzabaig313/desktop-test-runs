//! The lab's switch that draws every backdrop again in every frame, with replay after the frame: what the
//! glass weight of the cost model is measured with.

use super::*;
use crate::glass_scenes::{BLUE, PAGE, Page, SIDE};
use crate::renderer_config::{IdentityCheck, RendererConfig};
use crate::testing::reference::{ReferenceAtlases, render};
use crate::vulkan::headless::{Headless, glass_binds};

const PASSES: u8 = 2;
/// The frames of a replay line.
const LINE: usize = 20;

fn lab() -> RendererConfig {
    RendererConfig::new()
        .with_lab_override(true)
        .with_frame_report(true)
}

/// The value of `key` in `line`, a number.
fn number(line: &str, key: &str) -> u64 {
    let fields = line.split(' ').filter_map(|field| field.split_once('='));
    let value = fields.into_iter().find(|(name, _)| *name == key);
    let (_, value) = value.unwrap_or_else(|| panic!("no {key} in {line}"));
    value.parse().unwrap_or_else(|_| panic!("{key} in {line}"))
}

#[test]
fn a_scene_that_stands_still_blurs_in_every_frame() {
    let Some(mut gpu) = Headless::new(square(SIDE), &lab().with_glass_drawn_again(true)) else {
        return;
    };
    for frame in 0..4 {
        draw_checked(&mut gpu, "again", Page::new().scene());
        assert!(blurred(&gpu), "frame {frame}");
        let report = gpu.backend().frame_report().expect("asked for");
        let glass = report.cost.glass;
        assert_eq!((glass.surfaces, glass.reused), (2, 0), "frame {frame}");
    }
    // The same images, not new ones for each frame.
    assert!(going(&gpu).is_empty());
}

/// Draws two lines' worth of frames of a page that stands still, each held to the reference, and gives the
/// second line: the first has no glass times, which come two draws late.
fn second_line(gpu: &mut Headless) -> String {
    let mut lines = Vec::new();
    for _ in 0..2 * LINE {
        draw_checked(gpu, "replayed after", Page::new().scene());
        assert!(blurred(gpu));
        lines.extend(gpu.backend_mut().take_replay_line());
    }
    let warnings = gpu.backend_mut().take_warnings();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(lines.len(), 2);
    assert!(lines[0].ends_with(" glass_median_ns=-- glass_p10_ns=-- glass_p90_ns=--"));
    lines.remove(1)
}

#[test]
fn replay_after_the_frame_draws_glass_and_times_both() {
    let config = lab()
        .with_glass_drawn_again(true)
        .with_replay_passes(PASSES);
    let made = [
        Headless::new(square(SIDE), &config),
        Headless::with_depth(square(SIDE), &config),
    ];
    for mut gpu in made.into_iter().flatten() {
        assert!(!gpu.backend().lab_draws_ahead());
        let line = second_line(&mut gpu);
        assert!(line.starts_with("replay passes=2 frames=20 "), "{line}");
        assert!(number(&line, "median_ns") > 0, "{line}");
        assert!(number(&line, "glass_median_ns") > 0, "{line}");
    }
}

#[test]
fn a_secret_stays_solid_when_every_backdrop_is_drawn_again() {
    let config = lab()
        .with_glass_drawn_again(true)
        .with_replay_passes(PASSES);
    let Some(mut gpu) = Headless::new(square(SIDE), &config) else {
        return;
    };
    let mut page = Page::new();
    page.lower = None;
    glass_binds();
    draw_checked(&mut gpu, "glass", page.scene());
    // The frame and each replay pass draw the surface as glass.
    assert_eq!(glass_binds(), 1 + usize::from(PASSES));
    let shown = images(&gpu);
    assert!(!shown.is_empty());
    page.upper.fallback_only = true;
    let image = draw_checked(&mut gpu, "over a secret", page.scene());
    let solid = render(gpu.scene(), PAGE, square(SIDE), &ReferenceAtlases::new()).image;
    assert_close("its fallback", &solid, &image);
    assert!(!blurred(&gpu));
    assert_eq!(glass_binds(), 0, "solid in the frame and in the replay");
    assert_gone_zeroed(&mut gpu, &shown);
    // The page under it changes while it is solid: what comes back is the new page.
    page.card = BLUE;
    draw_checked(&mut gpu, "still over a secret", page.scene());
    assert_eq!(glass_binds(), 0);
    page.upper.fallback_only = false;
    draw_checked(&mut gpu, "glass again", page.scene());
    assert!(blurred(&gpu));
    assert_eq!(glass_binds(), 1 + usize::from(PASSES));
}

#[test]
fn a_readback_beside_the_switch_still_holds_glass_back() {
    // It draws the frame before the frame's backdrops are drawn, whatever replay does.
    let config = lab()
        .with_glass_drawn_again(true)
        .with_replay_passes(PASSES)
        .with_identity_check(IdentityCheck::SelfCheck);
    let Some(mut gpu) = Headless::new(square(SIDE), &config) else {
        return;
    };
    assert!(gpu.backend().lab_draws_ahead());
    gpu.draw(Page::new().scene(), Vec::new(), PAGE);
    assert!(!blurred(&gpu) && images(&gpu).is_empty());
    assert_eq!(glass_binds(), 0);
}
