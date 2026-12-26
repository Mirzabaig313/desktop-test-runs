//! The glass scenes, S10 to S13: what each holds, that its fallback is a solid box, what keeps a
//! blur from one frame to the next, and where no glass may be drawn.

use framebind_core::Scene;
use framebind_core::testing;
use framebind_render::testing::reference::{GlassFrame, GlassFrames, Image};

use super::{Shown, at_every_config_and_theme, frames_of};
use crate::scene_set::glass::material::{Material, Tier, fallback, style};
use crate::scene_set::{Config, Controls, SceneId};

const GLASS_SCENES: [SceneId; 4] = [
    SceneId::GlassBars,
    SceneId::GlassSheet,
    SceneId::GlassMaterials,
    SceneId::GlassFallback,
];

/// Each frame of `id` by name, with its scene and its image with the glass pass run.
fn drawn(id: SceneId, config: Config, dark: bool) -> Vec<(&'static str, Scene, Image)> {
    let mut shown = Shown::new(id, config, dark);
    let mut frames = Vec::new();
    for frame in id.frames() {
        let scene = shown.draw(frame);
        let image = shown.render_glass(&scene);
        frames.push((frame.name, scene, image));
    }
    frames
}

/// The bounds of glass surface `i` of `scene`, in px: x, y, w, h.
fn bounds(scene: &Scene, i: usize) -> [f32; 4] {
    testing::instances(scene).glass[i].bounds
}

/// The pixels of `image` in row `y` from `x` to `x + w`.
fn row(image: &Image, y: f32, x: f32, w: f32) -> Vec<[u8; 4]> {
    let (from, to) = (x.ceil() as u32, (x + w).floor() as u32);
    (from..to).map(|x| image.pixel(x, y as u32)).collect()
}

fn opaque(c: framebind_core::Rgba) -> [u8; 4] {
    [c.0, c.1, c.2, 255]
}

#[test]
fn fallback_frame_equals_solid_scene() {
    at_every_config_and_theme(|config, dark| {
        for id in GLASS_SCENES {
            let solid_controls = || Controls {
                solid_glass: true,
                ..Controls::new()
            };
            let mut glass = Shown::new(id, config, dark);
            let mut solid = Shown::with_controls(id, config, dark, solid_controls);
            for frame in id.frames() {
                let what = format!(
                    "{} {} at {} dark={dark}",
                    id.name(),
                    frame.name,
                    config.name
                );
                let (scene, twin) = (glass.draw(frame), solid.draw(frame));
                assert_eq!(testing::instances(&twin).glass.len(), 0, "{what}");
                let image = glass.render(&scene).image;
                assert!(
                    image == solid.render(&twin).image,
                    "{what}: the fallback is the box"
                );
                assert!(
                    image != glass.render_glass(&scene),
                    "{what}: the pass draws glass"
                );
            }
        }
    });
}

#[test]
fn spinner_frame_reuses_backdrop() {
    at_every_config_and_theme(|config, dark| {
        let what = format!("{} dark={dark}", config.name);
        let mut shown = Shown::new(SceneId::GlassBars, config, dark);
        let mut plans = GlassFrames::new();
        let mut planned = Vec::new();
        let mut images = Vec::new();
        for frame in SceneId::GlassBars.frames() {
            let scene = shown.draw(frame);
            let uploads = shown.app.text_painter_mut().take_uploads();
            shown.atlases.apply(&uploads);
            let plan = plans.plan(&scene, shown.clear, shown.surface, !uploads.is_empty());
            planned.push((
                plan.layers,
                plan.reused_layers,
                plan.glass_surfaces,
                plan.fallback_surfaces,
            ));
            images.push((
                bounds(&scene, 0),
                bounds(&scene, 2),
                shown.render_glass(&scene),
            ));
        }
        // One layer of three surfaces in every frame. The spinner's step keeps its blur: so nothing
        // that changed lies in any surface's reach. A scroll does not.
        let expected = [(1, 0, 3, 0), (1, 0, 3, 0), (1, 0, 3, 0), (1, 1, 3, 0)];
        assert_eq!(planned, expected, "{what}");
        let (top, tabs, before) = &images[2];
        let after = &images[3].2;
        assert!(before != after, "{what}: the spinner steps");
        for [x, y, w, h] in [top, tabs] {
            for line in 0..*h as u32 {
                let y = y + line as f32;
                assert!(
                    row(before, y, *x, *w) == row(after, y, *x, *w),
                    "{what}: the bars stay"
                );
            }
        }
    });
}

#[test]
fn the_fifth_layer_is_drawn_solid() {
    at_every_config_and_theme(|config, dark| {
        let frames = drawn(SceneId::GlassFallback, config, dark);
        let (name, scene, image) = &frames[0];
        assert_eq!(*name, "five layers");
        let plan = GlassFrames::new().plan(scene, shown_clear(dark), surface(config), false);
        let counts = (plan.layers, plan.glass_surfaces, plan.fallback_surfaces);
        assert_eq!(counts, (4, 4, 1), "{}", config.name);
        let pixel = |i: usize| {
            // Near the bar's start, clear of its label and of its rim.
            let [x, y, w, h] = bounds(scene, i);
            image.pixel((x + w * 0.2) as u32, (y + h * 0.5) as u32)
        };
        assert_eq!(pixel(4), opaque(fallback(dark)), "the fifth");
        assert_ne!(pixel(3), opaque(fallback(dark)), "the fourth");
    });
}

/// The page colour, which the scene is cleared to.
fn shown_clear(dark: bool) -> framebind_core::Rgba {
    framebind_widgets::default_theme(dark).colors.background
}

fn surface(config: Config) -> framebind_render::geometry::Size {
    framebind_render::geometry::Size {
        w: config.width_px,
        h: config.height_px,
    }
}

#[test]
fn nothing_shows_through_over_a_secret() {
    at_every_config_and_theme(|config, dark| {
        let what = format!("{} dark={dark}", config.name);
        let id = SceneId::GlassFallback;
        let mut shown = Shown::new(id, config, dark);
        let scene = frames_of(&mut shown, id).pop().expect("two frames").1;
        let plan = GlassFrames::new().plan(&scene, shown.clear, shown.surface, false);
        assert_eq!(
            (plan.glass_surfaces, plan.fallback_surfaces),
            (2, 1),
            "{what}"
        );
        // The field is the one secret: an icon or a dot of its mask lies under the bar.
        let [x, y, w, h] = bounds(&scene, 0);
        let glyphs = testing::instances(&scene).glyphs;
        let under = |g: [f32; 4]| g[1] < y + h && g[1] + g[3] > y && g[0] >= x && g[0] < x + w;
        assert!(
            glyphs.iter().any(|g| under(g.bounds)),
            "{what}: the mask is under the bar"
        );
        // With the pass and without it the bar is its solid fill: in every row there are only the fill,
        // and the title's own colours between it and the text colour; left of the title and inside the
        // edge line, only the fill.
        let solid = opaque(fallback(dark));
        for image in [shown.render_glass(&scene), shown.render(&scene).image] {
            for line in 3..h as u32 - 3 {
                let left = row(&image, y + line as f32, x + 3.0, w * 0.25);
                assert!(
                    left.iter().all(|p| *p == solid),
                    "{what}: row {line} shows the fill only"
                );
            }
        }
    });
}

/// How far apart the darkest and the lightest pixel of the middle row of `scene`'s surface `i` are, in
/// levels of green, away from its ends and its label.
fn spread(scene: &Scene, image: &Image, i: usize) -> u8 {
    let [x, y, w, h] = bounds(scene, i);
    let greens = (0..8).flat_map(|line| {
        let at = y + h * (0.3 + 0.05 * line as f32);
        row(image, at, x + w * 0.11, w * 0.09)
    });
    let greens: Vec<u8> = greens.map(|p| p[1]).collect();
    greens.iter().max().expect("a row") - greens.iter().min().expect("a row")
}

#[test]
fn text_is_read_through_clear_glass_only() {
    at_every_config_and_theme(|config, dark| {
        let frames = drawn(SceneId::GlassMaterials, config, dark);
        // The second bar lies over the paragraph.
        let spreads: Vec<u8> = frames
            .iter()
            .map(|(_, s, image)| spread(s, image, 1))
            .collect();
        let [regular, clear, blur, reduced] = spreads[..] else {
            panic!("four materials: {spreads:?}");
        };
        let what = format!("{} dark={dark}: {spreads:?}", config.name);
        assert!(clear >= 40, "{what}");
        for blurred in [regular, blur, reduced] {
            assert!(u16::from(blurred) * 3 < u16::from(clear), "{what}");
        }
    });
}

#[test]
fn each_material_has_values_of_its_own() {
    use Material::{Blur, Clear, ReducedTransparency, Regular};
    for dark in [false, true] {
        let of = |material| style(material, Tier::Bar, dark);
        // Clear has a lens, a light blur and no shadow; Blur is Regular with neither lens nor rim light.
        let clear = of(Clear);
        assert!(clear.large.lens[0].0 > 0.0 && clear.large.blur_dp < 3.0);
        assert_eq!(clear.shadow, None);
        let (regular, blur) = (of(Regular), of(Blur));
        assert_eq!(
            (blur.large.blur_dp, blur.tint),
            (regular.large.blur_dp, regular.tint)
        );
        assert_eq!(blur.large.lens, [(0.0, 0.0); 2]);
        assert_eq!(
            (blur.large.rim.line, blur.small.rim.glow),
            ([0.0; 2], [0.0; 2])
        );
        assert!(regular.shadow.is_some());
        // A heavier tint and a wider blur, with no sharp read, when less may show.
        let reduced = of(ReducedTransparency);
        assert!(reduced.tint.3 > 200 && reduced.small.blur_dp > regular.small.blur_dp);
        assert_eq!(reduced.large.mix, [0.0; 2]);
        let sheet = style(Regular, Tier::Sheet, dark);
        assert!(sheet.tint.3 > regular.tint.3);
    }
}

#[test]
fn the_sheet_rises_to_its_height() {
    at_every_config_and_theme(|config, dark| {
        let frames = drawn(SceneId::GlassSheet, config, dark);
        let tops: Vec<f32> = frames.iter().map(|(_, s, _)| bounds(s, 0)[1]).collect();
        let bottom = config.height_px as f32;
        assert!(
            (bottom - tops[1] - 480.0 * config.scale).abs() < 1.0,
            "{tops:?}"
        );
        assert!(
            (bottom - tops[0] - 240.0 * config.scale).abs() < 1.0,
            "{tops:?}"
        );
    });
}

#[test]
fn a_frame_after_another_plans_the_same_glass() {
    // The plan of a frame does not depend on the one before it, but for what is reused.
    let mut shown = Shown::new(SceneId::GlassMaterials, Config::PIXEL_6, false);
    let mut plans = GlassFrames::new();
    for frame in SceneId::GlassMaterials.frames() {
        let scene = shown.draw(frame);
        let in_turn = plans.plan(&scene, shown.clear, shown.surface, false);
        let alone = GlassFrames::new().plan(&scene, shown.clear, shown.surface, false);
        assert_eq!(counts(in_turn), counts(alone), "{}", frame.name);
        assert_eq!(in_turn.reused_layers, 0, "{}: another material", frame.name);
    }
}

fn counts(plan: GlassFrame) -> [usize; 3] {
    [plan.layers, plan.glass_surfaces, plan.fallback_surfaces]
}
