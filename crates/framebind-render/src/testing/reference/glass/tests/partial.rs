//! Partial redraw with the glass pass on: a swapchain of a few images, each frame drawn into the next one as
//! the Vulkan backend draws it, against a full redraw.
//!
//! The damage of a frame is hashed with what each surface is drawn as, grown by the pixels of each surface
//! whose reach it meets, and joined for the image since it was last drawn. A pass over a region redraws every
//! pixel in it as a full frame would and keeps the others, so the model of one is the full frame's pixels
//! inside the region over the image's own. The two are equal when the damage held every pixel that changed.

use bytemuck::bytes_of;

use super::super::pass::render_glass;
use crate::clip::PixelRect;
use crate::color::Rgba;
use crate::damage::{Damage, DamageTracker, FrameFacts, walk_scene};
use crate::draw_plan::GlassForm;
use crate::draw_plan::glass::{BackdropKeys, GlassPlan};
use crate::geometry::{Rect, Size};
use crate::picture_plan::PictureStamps;
use crate::scene::{Glass, GlassLens, Picture, Quad, Scene, Shadow};
use crate::test_support::{flat_picture, glass_at, lens_of, picture_at, rect, release_picture};
use crate::testing::reference::fuzz::SplitMix64;
use crate::testing::reference::{Image, ReferenceAtlases};

const SIZE: Size = Size { w: 200, h: 160 };
const CLEAR: Rgba = Rgba(236, 238, 244, 255);

/// How many images take turns: what a phone's swapchain has.
const IMAGES: usize = 3;

/// The bytes of an image no frame was drawn into.
const UNDRAWN: [u8; 4] = [0xA5; 4];

/// The images, and what the backend keeps between frames.
struct Swapchain {
    tracker: DamageTracker,
    plan: GlassPlan,
    keys: BackdropKeys,
    atlases: ReferenceAtlases,
    images: Vec<(Image, Option<u64>)>,
    next: usize,
}

/// One frame drawn: what its image redrew (`None` for everything), whether a backdrop was drawn, and how many
/// pixels of the image are not a full frame's.
#[derive(Debug)]
struct Drawn {
    region: Option<Vec<PixelRect>>,
    blurred: bool,
    wrong: usize,
}

impl Swapchain {
    fn new() -> Swapchain {
        let mut tracker = DamageTracker::new();
        tracker.new_swapchain(IMAGES);
        Swapchain {
            tracker,
            plan: GlassPlan::new(),
            keys: BackdropKeys::new(),
            atlases: ReferenceAtlases::new(),
            images: vec![(Image::filled(SIZE, UNDRAWN), None); IMAGES],
            next: 0,
        }
    }

    fn draw(&mut self, scene: &Scene) -> Drawn {
        let facts = FrameFacts {
            surface: SIZE,
            clear: CLEAR,
            atlas_uploaded: false,
        };
        let pictures = self.atlases.pictures.stamps();
        self.plan.make((scene, pictures), facts, &mut self.keys);
        let form = GlassForm::Pass(&self.plan);
        let instances = scene.instance_counts().iter().sum();
        let mut walk = self.tracker.begin(facts, instances);
        walk_scene(&mut walk, scene, form);
        walk.finish();
        self.tracker.grow_pending(|damage| form.grow_damage(damage));
        let (image, last_drawn) = &mut self.images[self.next];
        let full = render_glass(scene, CLEAR, SIZE, &self.atlases);
        let region = match self.tracker.region_for_image(*last_drawn) {
            Damage::Full => {
                image.clone_from(&full);
                None
            }
            Damage::Region(region) => {
                for rect in region.rects() {
                    for (x, y) in rect
                        .rows()
                        .flat_map(|y| rect.columns().map(move |x| (x, y)))
                    {
                        image.pixel_mut(x, y).copy_from_slice(&full.pixel(x, y));
                    }
                }
                Some(region.rects().to_vec())
            }
        };
        let pixels = image.pixels.chunks(4).zip(full.pixels.chunks(4));
        let wrong = pixels.filter(|(drawn, full)| drawn != full).count();
        *last_drawn = self.tracker.commit();
        self.next = (self.next + 1) % IMAGES;
        let blurred = self.plan.has_steps();
        self.keys.commit();
        Drawn {
            region,
            blurred,
            wrong,
        }
    }

    /// Draws `scene` into every image, so that each holds it, and then a frame of `scene` changes nothing.
    fn settle(&mut self, scene: &Scene) {
        for _ in 0..IMAGES {
            assert_eq!(self.draw(scene).wrong, 0);
        }
        let still = self.draw(scene);
        assert_eq!(still.region, Some(Vec::new()), "nothing changed");
        assert!(!still.blurred);
    }
}

fn plain(bounds: Rect, fill: Rgba) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: fill,
    }
}

const BAR: Rect = rect(10.0, 100.0, 60.0, 20.0);

/// Glass over `bounds` with a reach of 10 px.
fn small_glass(bounds: Rect) -> Glass {
    Glass {
        blur_px: 4.0,
        sharp_px: 2.0,
        lens: lens_of(0.0),
        ..glass_at(bounds)
    }
}

/// Stripes, a mark of 4 px at `mark`, then `glass`.
fn page(mark: [f32; 2], glass: Glass) -> Scene {
    let mut scene = Scene::default();
    for i in 0..16u8 {
        let shade = Rgba(15 * i, 90, 250 - 15 * i, 255);
        scene.push_quad(plain(rect(0.0, 10.0 * f32::from(i), 200.0, 5.0), shade));
    }
    let [x, y] = mark;
    scene.push_quad(plain(rect(x, y, 4.0, 4.0), Rgba(250, 0, 0, 255)));
    scene.push_glass(glass);
    scene
}

/// Whether `region` holds every pixel of `bounds`, whole pixels.
fn covers(region: &[PixelRect], bounds: Rect) -> bool {
    let [x, y, w, h] = bounds.to_array().map(|v| v as u32);
    (y..y + h).all(|y| {
        (x..x + w).all(|x| {
            let holds = |r: &PixelRect| r.columns().contains(&x) && r.rows().contains(&y);
            region.iter().any(holds)
        })
    })
}

#[test]
fn a_partial_frame_away_from_glass_skips_it() {
    let mut swapchain = Swapchain::new();
    swapchain.settle(&page([150.0, 20.0], small_glass(BAR)));
    // Far from the bar, then beside it, one pixel past the last its reach holds.
    for mark in [[160.0, 20.0], [80.0, 105.0]] {
        let drawn = swapchain.draw(&page(mark, small_glass(BAR)));
        assert_eq!(drawn.wrong, 0);
        assert!(!drawn.blurred, "no backdrop pass");
        let region = drawn.region.expect("a region");
        assert!(!covers(&region, BAR), "{region:?}");
    }
}

#[test]
fn a_partial_frame_under_a_reach_redraws_the_glass() {
    // Beside the bar, inside its reach: not one pixel of the bar is the mark's own damage.
    for (x, inside) in [(76.0, true), (80.0, false)] {
        let mut swapchain = Swapchain::new();
        swapchain.settle(&page([150.0, 105.0], small_glass(BAR)));
        for frame in 0..IMAGES {
            // Each image takes the change once, the later ones with no new damage of their own.
            let drawn = swapchain.draw(&page([x, 105.0], small_glass(BAR)));
            assert_eq!(drawn.wrong, 0, "x {x}, frame {frame}");
            assert_eq!(drawn.blurred, inside && frame == 0, "x {x}, frame {frame}");
            let region = drawn.region.expect("a region");
            assert_eq!(
                covers(&region, BAR),
                inside,
                "x {x}, frame {frame}: {region:?}"
            );
        }
    }
}

/// The bar with each value of its model changed alone.
fn changed_bars() -> [(&'static str, Glass); 8] {
    let bar = small_glass(BAR);
    let mut rim = bar.rim;
    rim.line[0] += 40.0;
    [
        (
            "the tone",
            Glass {
                tone: [0.4, 0.5, 0.0, 1.0],
                ..bar
            },
        ),
        (
            "the blur",
            Glass {
                blur_px: 4.5,
                ..bar
            },
        ),
        (
            "the sharp read",
            Glass {
                sharp_px: 3.0,
                ..bar
            },
        ),
        (
            "the mix",
            Glass {
                mix: [0.9, 0.1],
                ..bar
            },
        ),
        (
            "the lens",
            Glass {
                lens: lens_of(3.0),
                ..bar
            },
        ),
        ("the rim", Glass { rim, ..bar }),
        (
            "the opacity",
            Glass {
                opacity: 0.5,
                ..bar
            },
        ),
        (
            "a secret",
            Glass {
                fallback_only: true,
                ..bar
            },
        ),
    ]
}

#[test]
fn a_change_of_the_model_is_damage() {
    for (what, changed) in changed_bars() {
        let mut swapchain = Swapchain::new();
        swapchain.settle(&page([150.0, 20.0], small_glass(BAR)));
        for frame in 0..IMAGES {
            let drawn = swapchain.draw(&page([150.0, 20.0], changed));
            assert_eq!(drawn.wrong, 0, "{what}, frame {frame}");
            let region = drawn.region.expect("a region");
            assert!(covers(&region, BAR), "{what}, frame {frame}: {region:?}");
        }
        // And back.
        assert_eq!(
            swapchain.draw(&page([150.0, 20.0], small_glass(BAR))).wrong,
            0
        );
        // The same change on a surface drawn as its fallback is none, but for what the fallback shows.
        if !["the opacity", "a secret"].contains(&what) {
            let fallback = |glass| {
                page(
                    [150.0, 20.0],
                    Glass {
                        fallback_only: true,
                        ..glass
                    },
                )
            };
            let mut swapchain = Swapchain::new();
            swapchain.settle(&fallback(small_glass(BAR)));
            let drawn = swapchain.draw(&fallback(changed));
            assert_eq!((drawn.region, drawn.wrong), (Some(Vec::new()), 0), "{what}");
        }
    }
}

#[test]
fn a_picture_under_glass_is_damage_of_the_glass() {
    // Under the reach and not under the glass itself: what changes there is no pixel of the glass.
    let bounds = rect(40.0, 30.0, 60.0, 40.0);
    let glass = small_glass(bounds);
    let near = rect(bounds.x + bounds.w + 2.0, 40.0, 8.0, 8.0);
    let nearer = rect(near.x - 1.0, near.y, near.w, near.h);
    let far = rect(60.0, 92.0, 8.0, 8.0);
    let scene = |photo: Option<(Rect, u32)>| {
        let mut scene = Scene::default();
        scene.push_quad(plain(rect(30.0, 20.0, 40.0, 40.0), Rgba(210, 40, 30, 255)));
        if let Some((at, generation)) = photo {
            scene.push_picture(Picture {
                generation,
                ..picture_at(at)
            });
        }
        scene.push_glass(glass);
        scene
    };
    let (red, green) = (Rgba(210, 40, 30, 255), Rgba(0, 200, 0, 255));
    let mut swapchain = Swapchain::new();
    for (what, photo, uploads, blurs) in [
        ("none", None, vec![], true),
        // Another count of instances is full damage.
        ("not decoded", Some((near, 0)), vec![], false),
        ("decoded", Some((near, 1)), vec![flat_picture(0, red)], true),
        ("it moves", Some((nearer, 1)), vec![], true),
        ("away", Some((far, 1)), vec![], true),
        ("back", Some((near, 1)), vec![], true),
        (
            "another in its slot",
            Some((near, 2)),
            vec![release_picture(0), flat_picture(0, green)],
            true,
        ),
        ("gone", None, vec![release_picture(0)], true),
    ] {
        swapchain.atlases.apply(&uploads);
        for frame in 0..2 * IMAGES {
            let drawn = swapchain.draw(&scene(photo));
            assert_eq!(drawn.wrong, 0, "{what}, frame {frame}");
            assert_eq!(drawn.blurred, blurs && frame == 0, "{what}, frame {frame}");
            if frame == 0
                && blurs
                && let Some(region) = drawn.region
            {
                assert!(covers(&region, bounds), "{what}: {region:?}");
            }
        }
    }
}

#[test]
fn a_reach_that_grows_alone_is_damage() {
    // Past the ladder's last rung a longer blur reads no other rung, and here its reach grows by one pixel,
    // from the second pixel of a half-size texel to its first: the place in the target is the same, and so is
    // the instance, but a row of pixels more shows in the backdrop.
    let bar = |blur_px| Glass {
        blur_px,
        ..small_glass(BAR)
    };
    let (before, after) = (bar(180.4), bar(180.8));
    let reaches = [before, after].map(|glass| crate::scene::glass_read_px(&glass));
    assert_eq!(reaches, [451.0, 452.0]);
    let surface = Size { w: 1200, h: 1200 };
    let facts = FrameFacts {
        surface,
        clear: CLEAR,
        atlas_uploaded: false,
    };
    let (mut tracker, mut plan) = (DamageTracker::new(), GlassPlan::new());
    let mut keys = BackdropKeys::new();
    let mut instances = Vec::new();
    let mut damage = |glass: Glass| {
        let mut scene = Scene::default();
        scene.push_glass(Glass {
            bounds: rect(600.0, 600.0, 40.0, 20.0),
            ..glass
        });
        plan.make((&scene, &PictureStamps::ALL), facts, &mut keys);
        keys.commit();
        instances.extend(plan.placed_instances(&scene).map(|i| bytes_of(&i).to_vec()));
        let mut walk = tracker.begin(facts, 1);
        walk_scene(&mut walk, &scene, GlassForm::Pass(&plan));
        let damage = walk.finish();
        tracker.commit();
        damage
    };
    assert_eq!(damage(before), Damage::Full, "the first frame");
    let Damage::Region(none) = damage(before) else {
        panic!("a frame like the last");
    };
    assert!(none.rects().is_empty());
    let Damage::Region(grown) = damage(after) else {
        panic!("a region");
    };
    assert_eq!(grown.rects().len(), 1);
    assert_eq!(instances[1], instances[2], "its bytes say nothing");
}

#[test]
fn a_grown_region_past_the_bound_is_full() {
    // A sheet over most of the window: a mark of 16 px under it grows to the sheet, past half of the
    // surface, so the image is drawn whole.
    let sheet = small_glass(rect(10.0, 10.0, 180.0, 140.0));
    let mut swapchain = Swapchain::new();
    swapchain.settle(&page([50.0, 50.0], sheet));
    let drawn = swapchain.draw(&page([54.0, 50.0], sheet));
    assert_eq!((drawn.region, drawn.wrong), (None, 0));
}

/// How many sequences of frames the random check draws, and how many frames each has.
const SEQUENCES: u64 = 60;
const FRAMES: usize = 9;

struct Numbers(SplitMix64);

impl Numbers {
    fn below(&mut self, high: u32) -> u32 {
        (self.0.next_u64() % u64::from(high)) as u32
    }

    fn color(&mut self) -> Rgba {
        let [r, g, b, a, ..] = self.0.next_u64().to_le_bytes();
        Rgba(r, g, b, a | 0x80)
    }

    fn bounds(&mut self, most: u32) -> Rect {
        let quarter = |v: u32| v as f32 * 0.25;
        rect(
            quarter(self.below(4 * SIZE.w)) - 8.0,
            quarter(self.below(4 * SIZE.h)) - 8.0,
            quarter(self.below(4 * most) + 8),
            quarter(self.below(4 * most) + 8),
        )
    }
}

/// One thing of a random scene.
#[derive(Clone, Copy)]
enum Part {
    Quad(Rect, Rgba),
    /// Its bounds, its blur and its colour.
    Shadow(Rect, f32, Rgba),
    Glass(Glass),
}

impl Part {
    fn random(numbers: &mut Numbers) -> Part {
        match numbers.below(7) {
            0..=2 => Part::Quad(numbers.bounds(60), numbers.color()),
            3 => {
                let blur = numbers.below(8) as f32;
                Part::Shadow(numbers.bounds(40), blur, numbers.color())
            }
            _ => {
                let blurs = [0.5, 3.0, 5.0, 9.0, 14.0, 24.0];
                let lens = GlassLens {
                    blur_share: [0.0, 1.0][numbers.below(2) as usize],
                    ..lens_of(numbers.below(6) as f32)
                };
                Part::Glass(Glass {
                    blur_px: blurs[numbers.below(6) as usize],
                    sharp_px: blurs[numbers.below(3) as usize],
                    fallback_only: numbers.below(5) == 0,
                    lens,
                    ..glass_at(numbers.bounds(70))
                })
            }
        }
    }

    /// It a little changed: moved, or of another colour or length.
    fn changed(self, numbers: &mut Numbers) -> Part {
        let step = numbers.below(9) as f32 - 4.0;
        let along = |bounds: Rect| rect(bounds.x + step, bounds.y, bounds.w, bounds.h);
        let down = |bounds: Rect| rect(bounds.x, bounds.y + step, bounds.w, bounds.h);
        match (self, numbers.below(3)) {
            (Part::Quad(bounds, _), 0) => Part::Quad(bounds, numbers.color()),
            (Part::Quad(bounds, fill), _) => Part::Quad(along(bounds), fill),
            (Part::Shadow(bounds, blur, color), _) => Part::Shadow(down(bounds), blur, color),
            (Part::Glass(glass), 0) => Part::Glass(Glass {
                fallback_only: !glass.fallback_only,
                ..glass
            }),
            (Part::Glass(glass), 1) => Part::Glass(Glass {
                blur_px: glass.blur_px + 0.5,
                ..glass
            }),
            (Part::Glass(glass), _) => Part::Glass(Glass {
                bounds: down(glass.bounds),
                ..glass
            }),
        }
    }
}

fn scene_of(parts: &[Part]) -> Scene {
    let mut scene = Scene::default();
    for part in parts {
        match *part {
            Part::Quad(bounds, fill) => scene.push_quad(plain(bounds, fill)),
            Part::Shadow(bounds, blur, color) => scene.push_shadow(Shadow {
                bounds,
                radius: 3.0,
                blur,
                color,
            }),
            Part::Glass(glass) => scene.push_glass(glass),
        }
    }
    scene
}

#[test]
fn random_frames_equal_a_full_redraw() {
    let (mut regions, mut wrong) = (0, Vec::new());
    for seed in 0..SEQUENCES {
        let mut numbers = Numbers(SplitMix64::new(seed));
        let count = 4 + numbers.below(9) as usize;
        let mut parts: Vec<Part> = (0..count).map(|_| Part::random(&mut numbers)).collect();
        let mut swapchain = Swapchain::new();
        for frame in 0..FRAMES {
            let drawn = swapchain.draw(&scene_of(&parts));
            regions += usize::from(drawn.region.is_some());
            if drawn.wrong > 0 {
                wrong.push((seed, frame, drawn.wrong));
            }
            let at = numbers.below(parts.len() as u32) as usize;
            match numbers.below(8) {
                0 => {}
                1 => {
                    parts.pop();
                    parts.push(Part::random(&mut numbers));
                }
                2 if parts.len() > 2 => {
                    parts.pop();
                }
                _ => parts[at] = parts[at].changed(&mut numbers),
            }
        }
    }
    assert_eq!(
        wrong,
        [],
        "(seed, frame, pixels) of {regions} partial frames"
    );
    assert!(regions > 100, "{regions} partial frames");
}
