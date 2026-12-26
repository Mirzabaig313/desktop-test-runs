//! Random frames with fixed seeds: a frame that redraws a part of its image equals the same frame drawn from
//! nothing on another device, and no image of the pass holds a secret's colour. The seeds fix the scenes and what
//! happens between them, but not how many frames redraw a part alone: 21 to 27 of 160 in different runs.

use std::time::Duration;

use super::*;
use crate::backend::{Backend, PictureUpload, Purge, TextureSlot, TextureUpload};
use crate::color::Rgba;
use crate::draw_plan::glass::GLASS_TARGET_IDLE_NS;
use crate::geometry::{Rect, Size};
use crate::glass_scenes::{NO_RIM, PAGE, atlas_uploads, plain};
use crate::identity::compare_rgba;
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
use crate::scene::{Glass, GlassLens, Glyph, Quad, Scene, Shadow};
use crate::test_support::{glass_at, lens_of, picture_at, rect};
use crate::testing::reference::fuzz::SplitMix64;
use crate::vulkan::headless::Headless;

/// The surfaces the frames are drawn on: even and odd sides, one smaller than a page's strip step.
const SIZES: [Size; 4] = [
    Size { w: 200, h: 160 },
    Size { w: 61, h: 97 },
    Size { w: 129, h: 33 },
    Size { w: 40, h: 40 },
];

const SECRET: Rgba = Rgba(255, 0, 255, 255);

struct Rng(SplitMix64);

impl Rng {
    fn below(&mut self, high: u32) -> u32 {
        (self.0.next_u64() % u64::from(high)) as u32
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as u32) as usize]
    }

    /// A box with corners on quarters of a pixel, at most `most` px a side, some of it off the surface.
    fn bounds(&mut self, size: Size, most: u32) -> Rect {
        let quarters = |v: u32| v as f32 * 0.25;
        rect(
            quarters(self.below(4 * size.w)) - 8.0,
            quarters(self.below(4 * size.h)) - 8.0,
            quarters(self.below(4 * most) + 6),
            quarters(self.below(4 * most) + 6),
        )
    }

    fn step(&mut self) -> f32 {
        (self.below(17) as f32 - 8.0) * 0.5
    }
}

/// What the frames of a run are made of.
#[derive(Clone, Copy, PartialEq)]
enum Theme {
    /// Every kind in every colour, a photo among them.
    Any,
    /// Greens alone, which the glass keeps, and secrets, the one thing with red or blue in it.
    GreensAndSecrets,
}

#[derive(Clone, Copy)]
enum Part {
    Quad(Rect, Rgba, f32),
    Secret(Rect),
    Shadow(Rect, u8),
    Glyph(Rect, Rgba),
    Photo(Rect),
    Glass(Glass),
    Layer,
}

fn color(rng: &mut Rng, theme: Theme) -> Rgba {
    let [r, g, b, a, ..] = rng.0.next_u64().to_le_bytes();
    let a = a.max(127);
    match theme {
        Theme::Any => Rgba(r, g, b, a),
        Theme::GreensAndSecrets => Rgba(0, g, 0, a),
    }
}

fn random_glass(rng: &mut Rng, size: Size, theme: Theme) -> Glass {
    let blurs = [0.0, 2.0, 5.0, 9.0, 24.0, 60.0];
    let most = rng.pick(&[20, 70, 200]);
    let glass = Glass {
        blur_px: rng.pick(&blurs),
        sharp_px: rng.pick(&blurs[..4]),
        fallback: color(rng, theme),
        opacity: rng.pick(&[1.0, 1.0, 0.5]),
        lens: GlassLens {
            blur_share: rng.pick(&[0.0, 0.5, 1.0]),
            ..lens_of(rng.below(14) as f32)
        },
        ..glass_at(rng.bounds(size, most))
    };
    match theme {
        Theme::Any => glass,
        // Its tone keeps the colours it reads, and nothing it draws of its own has red or blue.
        Theme::GreensAndSecrets => Glass {
            tone: [0.0, 1.0, 0.0, 1.0],
            rim: NO_RIM,
            border: Rgba(0, 200, 0, 90),
            fallback: Rgba(0, 200, 0, 255),
            ..glass
        },
    }
}

fn random_part(rng: &mut Rng, size: Size, theme: Theme) -> Part {
    match rng.below(12) {
        0..=2 => Part::Quad(
            rng.bounds(size, 120),
            color(rng, theme),
            rng.pick(&[0.0, 6.0]),
        ),
        3 => Part::Shadow(rng.bounds(size, 40), rng.below(256) as u8),
        4 => Part::Glyph(rng.bounds(size, 24), color(rng, theme)),
        5 => Part::Layer,
        6 | 7 if theme == Theme::GreensAndSecrets => Part::Secret(rng.bounds(size, 30)),
        6 => Part::Photo(rng.bounds(size, 24)),
        _ => Part::Glass(random_glass(rng, size, theme)),
    }
}

fn change(part: &mut Part, rng: &mut Rng, (size, theme): (Size, Theme)) {
    let (dx, dy) = (rng.step(), rng.step());
    let moved = |r: Rect| rect(r.x + dx, r.y + dy, r.w, r.h);
    match part {
        Part::Quad(_, fill, _) if rng.below(2) == 0 => *fill = color(rng, theme),
        Part::Quad(b, ..) | Part::Shadow(b, _) | Part::Glyph(b, _) => *b = moved(*b),
        Part::Secret(b) | Part::Photo(b) => *b = moved(*b),
        Part::Layer => {}
        Part::Glass(glass) => match rng.below(5) {
            0 => glass.bounds = moved(glass.bounds),
            1 => glass.blur_px = (glass.blur_px + dx * 0.25).max(0.0),
            2 => glass.opacity = (glass.opacity + dx * 0.05).clamp(0.05, 1.0),
            3 => glass.mix = [rng.below(11) as f32 / 10.0, rng.below(11) as f32 / 10.0],
            _ => *glass = random_glass(rng, size, theme),
        },
    }
}

/// Changes up to three parts: one moves or looks another way, comes, goes, or swaps its place.
fn mutate(parts: &mut Vec<Part>, rng: &mut Rng, run: (Size, Theme)) {
    for _ in 0..rng.below(4) {
        let at = rng.below(parts.len() as u32) as usize;
        match rng.below(8) {
            0 if parts.len() < 20 => parts.insert(at, random_part(rng, run.0, run.1)),
            1 if parts.len() > 3 => {
                parts.remove(at);
            }
            2 => {
                let other = rng.below(parts.len() as u32) as usize;
                parts.swap(at, other);
            }
            _ => change(&mut parts[at], rng, run),
        }
    }
}

/// Whether a pixel of `secret` can show in what `reach` holds.
fn near(secret: &Rect, reach: Rect) -> bool {
    secret.x - 1.0 < reach.x + reach.w
        && reach.x < secret.x + secret.w + 1.0
        && secret.y - 1.0 < reach.y + reach.h
        && reach.y < secret.y + secret.h + 1.0
}

/// The scene of `parts`, each surface over a secret marked as the paint walk marks it, and the secrets.
fn scene_of(parts: &[Part]) -> (Scene, Vec<Rect>) {
    let (mut scene, mut secrets) = (Scene::default(), Vec::new());
    for part in parts {
        match *part {
            Part::Quad(bounds, fill, radius) => scene.push_quad(Quad {
                radii: [radius; 4],
                ..plain(bounds, fill)
            }),
            Part::Secret(bounds) => {
                scene.push_quad(plain(bounds, SECRET));
                secrets.push(bounds);
            }
            Part::Shadow(bounds, alpha) => scene.push_shadow(Shadow {
                bounds,
                radius: 3.0,
                blur: 4.0,
                color: Rgba(0, 0, 0, alpha),
            }),
            Part::Glyph(bounds, color) => scene.push_glyph(Glyph {
                bounds,
                uv: rect(0.0, 0.0, 8.0, 8.0),
                color,
            }),
            Part::Photo(bounds) => scene.push_picture(picture_at(bounds)),
            Part::Layer => scene.new_layer(),
            Part::Glass(mut glass) => {
                if let Some(reach) = scene.glass_reach(&glass) {
                    glass.fallback_only = secrets.iter().any(|secret| near(secret, reach));
                }
                scene.push_glass(glass);
            }
        }
    }
    (scene, secrets)
}

fn first_uploads() -> Vec<TextureUpload> {
    let mut uploads = atlas_uploads();
    uploads.push(TextureUpload::Picture(PictureUpload::Create {
        slot: TextureSlot::new(0),
        width: 2,
        height: 2,
        opaque: true,
        pixels: [
            [250, 10, 10, 255],
            [10, 250, 10, 255],
            [10, 10, 250, 255],
            [9, 9, 9, 255],
        ]
        .concat(),
    }));
    uploads
}

fn partial_gpu(size: Size, depth: bool) -> Option<Headless> {
    let config = RendererConfig::new()
        .with_lab_override(true)
        .with_stage(RendererStage::PartialRedraw, StageChoice::On);
    match depth {
        true => Headless::with_depth(size, &config),
        false => Headless::new(size, &config),
    }
}

/// What a host does between two frames now and then: a new swapchain, a purge, a long rest.
fn disturb(gpu: &mut Headless, rng: &mut Rng, size: Size) {
    match rng.below(16) {
        0 => gpu.backend_mut().resize(size).expect("a swapchain"),
        1 => {
            let purge = Purge {
                uploads: Vec::new(),
                presents: rng.below(3),
                keep_last: true,
            };
            gpu.backend_mut().purge(purge).expect("the purge");
        }
        2 => {
            let rest = Duration::from_nanos(GLASS_TARGET_IDLE_NS as u64 / 2 + 1);
            gpu.backend_mut().glass.age(rest);
        }
        _ => {}
    }
}

#[test]
fn random_partial_frames_equal_whole_ones() {
    const FRAMES: usize = 80;
    let (mut partial_frames, mut kept, mut over_photos) = (0, 0, 0);
    for (seed, size) in (0u64..).zip(SIZES) {
        let Some(mut gpu) = partial_gpu(size, seed % 2 == 1) else {
            return;
        };
        let mut whole = Headless::new(size, &RendererConfig::new()).expect("a device, as above");
        let mut rng = Rng(SplitMix64::new(seed));
        let run = (size, Theme::Any);
        let mut parts: Vec<Part> = (0..12)
            .map(|_| random_part(&mut rng, size, run.1))
            .collect();
        let mut held = None;
        for frame in 0..FRAMES {
            let uploads = || {
                if frame == 0 {
                    first_uploads()
                } else {
                    Vec::new()
                }
            };
            if frame > 0 {
                // Another image than the last frame's, now and then, which missed what came since.
                match held.take() {
                    Some(image) => gpu.give_back(image),
                    None if rng.below(3) == 0 => held = Some(gpu.hold_image()),
                    None => disturb(&mut gpu, &mut rng, size),
                }
            }
            let shown = gpu.draw(scene_of(&parts).0, uploads(), PAGE);
            whole.backend_mut().glass.retire_all();
            let fresh = whole.draw(scene_of(&parts).0, uploads(), PAGE);
            let difference = compare_rgba(&fresh.pixels, &shown.pixels, size.w);
            assert_eq!(
                difference.max_channel_delta, 0,
                "{size:?}, frame {frame}: {difference:?}"
            );
            let partial = gpu.backend().partial.as_ref().expect("it is on");
            let pixels = u64::from(size.w) * u64::from(size.h);
            partial_frames += usize::from(partial.redrawn_pixels() < pixels);
            if let Some(plan) = gpu.backend().glass.plan() {
                kept += usize::from(plan.reused_surfaces() > 0);
                let scene = gpu.scene();
                let solid =
                    |g: &usize| plan.draws_fallback(*g) && !scene.glass[*g].item.fallback_only;
                over_photos += (0..scene.glass.len()).filter(solid).count();
            }
            mutate(&mut parts, &mut rng, run);
        }
        held.into_iter().for_each(|image| gpu.give_back(image));
    }
    println!("random frames | partial {partial_frames} kept {kept} over photos {over_photos}");
    assert!(partial_frames > 10 && kept > 10 && over_photos > 10);
}

/// The texels of `bytes` with red or blue in them.
fn secret_texels(bytes: &[u8]) -> usize {
    let texels = bytes.as_chunks::<4>().0.iter();
    texels.filter(|texel| texel[0] > 0 || texel[2] > 0).count()
}

#[test]
fn random_frames_keep_secrets_out_of_every_image() {
    const FRAMES: usize = 45;
    // The harness fills new memory with a byte that has red in it, so an older owner's texel shows too.
    let clear = Rgba(0, 180, 0, 255);
    let (mut marked, mut read) = (0, 0);
    for (seed, size) in (100u64..).zip(SIZES) {
        let Some(mut gpu) = partial_gpu(size, seed % 2 == 1) else {
            return;
        };
        let mut rng = Rng(SplitMix64::new(seed));
        let run = (size, Theme::GreensAndSecrets);
        let mut parts: Vec<Part> = (0..12)
            .map(|_| random_part(&mut rng, size, run.1))
            .collect();
        for frame in 0..FRAMES {
            let (scene, secrets) = scene_of(&parts);
            marked += scene.glass.iter().filter(|g| g.item.fallback_only).count();
            let uploads = if frame == 0 {
                atlas_uploads()
            } else {
                Vec::new()
            };
            gpu.submit(scene, uploads, clear).expect("a frame");
            // Two frames in flight, then a look.
            if frame % 3 == 0 {
                let shown = gpu.image();
                for image in images(&gpu) {
                    let bytes = gpu.read(image);
                    assert_eq!(
                        secret_texels(&bytes),
                        0,
                        "{size:?}, frame {frame}: {image:?}"
                    );
                    read += 1;
                }
                for image in going(&gpu) {
                    assert!(!holds_pixels(&mut gpu, image), "{size:?}, frame {frame}");
                }
                for (x, y) in (0..size.h).flat_map(|y| (0..size.w).map(move |x| (x, y))) {
                    let pixel = rect(x as f32, y as f32, 1.0, 1.0);
                    let inside = secrets.iter().any(|secret| near(secret, pixel));
                    let leaks = secret_texels(&shown.pixel(x, y)) > 0 && !inside;
                    assert!(!leaks, "{size:?}, frame {frame}: a secret at {x}, {y}");
                }
            }
            mutate(&mut parts, &mut rng, run);
        }
    }
    println!("random secrets | surfaces over one {marked}, images read {read}");
    assert!(marked > 50 && read > 50);
}
