//! A panel that grows from scale 0.9 to 1.0, with fractional edges, a scaled glyph and optionally a
//! fade. A partial redraw equals a full one.

use super::*;
use crate::test_support::Zoom;

/// The pivot is the panel's centre.
const PANEL: [f32; 4] = [36.0, 12.0, 56.0, 36.0];
const PIVOT: [f32; 2] = [64.0, 30.0];

const ENTER_FRAMES: usize = 16;

/// The last is exactly 1.0, where the walk takes its unscaled arithmetic.
fn scale_at(i: usize) -> f32 {
    if i + 1 == ENTER_FRAMES {
        1.0
    } else {
        0.9 + 0.1 * i as f32 / (ENTER_FRAMES - 1) as f32
    }
}

fn faded(colour: Rgba, opacity: f32) -> Rgba {
    Rgba(
        colour.0,
        colour.1,
        colour.2,
        (f32::from(colour.3) * opacity).round() as u8,
    )
}

/// Different texels, so a linear read differs from a nearest one.
fn glyph_texels() -> TextureUpload {
    let data = (0..64_u32).map(|i| (i * 37 % 251) as u8).collect();
    TextureUpload::region(Atlas::Grey, 0, 0, 8, 8, data)
}

/// A scrim that does not move, then the panel at scale `k`. Without a shadow, the panel's own edges
/// are the reach of the change.
fn dialog(k: f32, opacity: f32, shadow: bool, uploads: Vec<TextureUpload>) -> Shot {
    let zoom = Zoom::about(k, PIVOT);
    let [x, y, w, h] = PANEL;
    let mut shot = shot(PAPER, |s| {
        backdrop(s);
        s.push_quad(quad(rect(0.0, 0.0, 128.0, 96.0), Rgba(0, 0, 0, 60)));
        if shadow {
            s.push_shadow(Shadow {
                bounds: zoom.rect(rect(x, y + 3.0, w, h)),
                radius: zoom.length(6.0),
                blur: zoom.length(4.0),
                color: faded(Rgba(0, 0, 0, 90), opacity),
            });
        }
        s.push_quad(Quad {
            bounds: zoom.rect(rect(x, y, w, h)),
            radii: zoom.radii([6.0; 4]),
            fill: faded(Rgba(255, 255, 255, 255), opacity),
            border_width: zoom.length(1.0),
            border: faded(Rgba(120, 120, 130, 255), opacity),
        });
        s.push_line(Line {
            from: zoom.point([x + 6.0, y + 18.0]),
            to: zoom.point([x + w - 6.0, y + 18.0]),
            width: zoom.length(1.5),
            color: faded(Rgba(120, 120, 130, 255), opacity),
        });
        s.push_quad(Quad {
            bounds: zoom.rect(rect(x + 30.0, y + 24.0, 20.0, 8.0)),
            radii: zoom.radii([4.0; 4]),
            fill: faded(INK, opacity),
            border_width: 0.0,
            border: Rgba(0, 0, 0, 0),
        });
        s.push_glyph(Glyph {
            bounds: zoom.rect(rect(x + 6.0, y + 6.0, 8.0, 8.0)),
            uv: rect(0.0, 0.0, 8.0, 8.0),
            color: faded(INK, opacity),
        });
    });
    shot.uploads = uploads;
    shot
}

/// The enter, then `settled` frames of the panel at rest.
fn enter(fade: bool, shadow: bool, settled: usize) -> Vec<Shot> {
    let opacity = |i: usize| {
        if fade {
            (i + 1) as f32 / ENTER_FRAMES as f32
        } else {
            1.0
        }
    };
    let mut shots = vec![dialog(
        scale_at(0),
        opacity(0),
        shadow,
        vec![TextureUpload::Resize(32), glyph_texels()],
    )];
    shots.extend((1..ENTER_FRAMES).map(|i| dialog(scale_at(i), opacity(i), shadow, Vec::new())));
    shots.extend((0..settled).map(|_| dialog(1.0, 1.0, shadow, Vec::new())));
    shots
}

/// From the `images`th frame on, no frame may be full damage or reach outside `reach`.
fn check_regions(frames: &[SimulatedFrame], images: usize, reach: [u32; 4]) {
    for (i, frame) in frames.iter().enumerate().skip(images) {
        let region = frame
            .region
            .unwrap_or_else(|| panic!("{images} images, frame {i} is full damage"));
        assert!(
            region[2] * region[3] == 0 || inside(region, reach),
            "{images} images, frame {i}: {region:?}"
        );
    }
}

/// The panel at 0.9 and at 1.0, and the shadow's blur.
const REACH_WITH_SHADOW: [u32; 4] = [20, 0, 88, 64];
const REACH_WITHOUT_SHADOW: [u32; 4] = [34, 10, 60, 40];

#[test]
fn a_scale_up_equals_a_full_redraw() {
    for images in 2..=5 {
        let frames = play(images, &enter(false, true, 4));
        check_regions(&frames, images, REACH_WITH_SHADOW);
    }
}

#[test]
fn a_fading_scale_equals_a_full_redraw() {
    for images in 2..=5 {
        let frames = play(images, &enter(true, true, 4));
        check_regions(&frames, images, REACH_WITH_SHADOW);
    }
}

#[test]
fn a_scale_and_back_equals_a_full_redraw() {
    // The exit repeats the frames in reverse, so its hashes meet extents that the enter left.
    let mut shots = enter(true, true, 3);
    let mut exit: Vec<Shot> = enter(true, true, 0).into_iter().rev().collect();
    exit.iter_mut().for_each(|s| s.uploads.clear());
    shots.extend(exit);
    for images in 2..=5 {
        let frames = play(images, &shots);
        check_regions(&frames, images, REACH_WITH_SHADOW);
    }
}

#[test]
fn a_shadowless_panel_equals_a_full_redraw() {
    // Without the shadow the change is only the panel's own, fractional edges.
    for fade in [false, true] {
        for images in 2..=5 {
            let frames = play(images, &enter(fade, false, 4));
            check_regions(&frames, images, REACH_WITHOUT_SHADOW);
        }
    }
}
