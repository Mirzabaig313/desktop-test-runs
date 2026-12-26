//! Pictures behind glass, for the backends' tests: the photos and the scenes that are compared with the CPU
//! reference, the frames of one slot's life, and random frames whose photos hide boxes no glass may show.

use crate::backend::{TextureSlot, TextureUpload};
use crate::color::Rgba;
use crate::draw_plan::glass::{GlassPlan, GlassStep};
use crate::geometry::{Rect, Size};
use crate::glass_scenes::{BLUE, CUT_SIDE, NO_RIM, Page, RED, bare_glass, cut_scene, plain};
use crate::scene::{Glass, Glyph, Picture, Scene};
use crate::test_support::{create_picture, flat_picture, glass_at, lens_of, rect, release_picture};
use crate::testing::reference::fuzz::SplitMix64;

/// The slots of [`photo_scenes`]: smooth ramps, a see-through disc, fine stripes and one colour.
const RAMPS: u32 = 1;
const DISC: u32 = 2;
const STRIPES: u32 = 3;
const GREEN: u32 = 4;

pub(crate) fn photo_uploads() -> Vec<TextureUpload> {
    let ramp = |v: u32, of: u32| (255 * v / of) as u8;
    vec![
        create_picture(RAMPS, [48, 32], true, |x, y| {
            [ramp(x, 47), ramp(y, 31), 255 - ramp(x + y, 78), 255]
        }),
        // Premultiplied, its alpha falling from the middle to the edge.
        create_picture(DISC, [16, 16], false, |x, y| {
            let (dx, dy) = (2 * x as i32 - 15, 2 * y as i32 - 15);
            let a = (255 - (dx * dx + dy * dy) * 255 / 400).max(0) as u8;
            [a, a / 3, 0, a]
        }),
        create_picture(STRIPES, [64, 64], true, |x, y| match (x / 3 + y / 5) % 2 {
            0 => [240, 230, 40, 255],
            _ => [20, 40, 90, 255],
        }),
        flat_picture(GREEN, Rgba(20, 190, 60, 255)),
    ]
}

/// The whole of slot `slot` of [`photo_uploads`] over `bounds`.
fn photo(slot: u32, bounds: Rect) -> Picture {
    let (w, h) = match slot {
        RAMPS => (48.0, 32.0),
        DISC => (16.0, 16.0),
        STRIPES => (64.0, 64.0),
        _ => (2.0, 2.0),
    };
    Picture {
        bounds,
        uv: rect(0.0, 0.0, w, h),
        radii: [0.0; 4],
        opacity: 255,
        texture: TextureSlot::new(slot),
        generation: 1,
        opaque: slot != DISC,
        secret: false,
    }
}

/// The page of [`Page`] with what `pictures` draws under its two bars.
fn under_bars(pictures: impl FnOnce(&mut Scene)) -> Scene {
    let mut scene = Scene::default();
    for i in 0..20u8 {
        let shade = Rgba(40 + 10 * i, 90, 230 - 10 * i, 255);
        scene.push_quad(plain(rect(0.0, 20.0 * f32::from(i), 400.0, 9.0), shade));
    }
    pictures(&mut scene);
    let page = Page::new();
    scene.push_glass(page.upper);
    page.lower.into_iter().for_each(|bar| scene.push_glass(bar));
    scene
}

/// Pictures behind glass in every form, by name, on a surface of [`SIDE`](crate::glass_scenes::SIDE) px a
/// side, with [`photo_uploads`] in the slots.
pub(crate) fn photo_scenes() -> Vec<(&'static str, Scene)> {
    vec![
        (
            "one to one",
            under_bars(|s| s.push_picture(photo(RAMPS, rect(40.0, 20.0, 48.0, 32.0)))),
        ),
        (
            "scaled up",
            under_bars(|s| {
                s.push_picture(photo(RAMPS, rect(10.0, 0.0, 330.0, 120.0)));
                s.push_picture(photo(DISC, rect(100.25, 320.5, 140.0, 70.75)));
            }),
        ),
        (
            "scaled down",
            under_bars(|s| {
                s.push_picture(photo(STRIPES, rect(60.0, 20.0, 40.0, 40.0)));
                s.push_picture(photo(STRIPES, rect(130.3, 14.7, 21.0, 33.0)));
            }),
        ),
        ("cut, round and faded", under_bars(cut_round_and_faded)),
        ("many slots in a layer", under_bars(many_slots)),
        ("after the upper bar", after_the_upper_bar()),
        ("between surfaces", between_surfaces()),
        ("read as it is", read_as_it_is()),
    ]
}

fn cut_round_and_faded(s: &mut Scene) {
    s.push_picture(Picture {
        radii: [20.0, 4.0, 30.0, 0.0],
        ..photo(RAMPS, rect(30.0, 5.0, 120.0, 60.0))
    });
    s.push_picture(Picture {
        opacity: 120,
        ..photo(STRIPES, rect(160.0, 5.0, 64.0, 64.0))
    });
    // A crop that ends on a part of a texel, under a clip with edges off the pixels.
    s.push_clip(rect(230.5, 12.25, 60.0, 40.5));
    s.push_picture(Picture {
        uv: rect(4.5, 3.25, 30.0, 20.5),
        ..photo(RAMPS, rect(220.0, 0.0, 90.0, 80.0))
    });
    s.pop_clip();
    s.set_darken(0.4);
    s.push_picture(photo(GREEN, rect(70.0, 330.0, 80.0, 60.0)));
    s.set_darken(0.0);
}

/// Small photos of four slots in turn, two of one slot after each other among them, with a quad and a glyph
/// between two rows of them.
fn many_slots(s: &mut Scene) {
    let slots = [RAMPS, DISC, DISC, STRIPES, GREEN];
    for i in 0..10usize {
        let at = rect(20.0 + 30.0 * i as f32, 8.0, 26.0, 26.0);
        s.push_picture(photo(slots[i % 5], at));
    }
    s.push_quad(plain(rect(0.0, 26.0, 400.0, 6.0), RED));
    s.push_glyph(Glyph {
        bounds: rect(60.0, 24.0, 16.0, 16.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        color: Rgba(255, 255, 255, 255),
    });
    for i in 0..10usize {
        let at = rect(22.0 + 30.0 * i as f32, 30.0, 26.0, 26.0);
        s.push_picture(photo(slots[(i + 2) % 5], at));
    }
}

/// Two bars, and drawn between them a photo that covers a card under the lower one.
fn after_the_upper_bar() -> Scene {
    let page = Page::new();
    let card = rect(40.0, 320.0, 300.0, 80.0);
    let mut s = Scene::default();
    s.push_quad(plain(rect(0.0, 0.0, 400.0, 400.0), BLUE));
    s.push_quad(plain(card, RED));
    s.push_glass(page.upper);
    s.push_picture(photo(GREEN, card));
    page.lower.into_iter().for_each(|bar| s.push_glass(bar));
    s
}

/// A photo, glass over it, a second photo over that glass, and glass over both.
fn between_surfaces() -> Scene {
    let mut s = Scene::default();
    s.push_quad(plain(rect(0.0, 0.0, 400.0, 400.0), BLUE));
    s.push_picture(photo(RAMPS, rect(40.0, 40.0, 240.0, 160.0)));
    s.push_glass(glass_at(rect(60.0, 60.0, 200.0, 80.0)));
    s.push_picture(photo(STRIPES, rect(150.0, 90.0, 64.0, 64.0)));
    s.push_glass(glass_at(rect(100.0, 100.0, 220.0, 120.0)));
    s
}

/// Glass that shows its backdrop with no blur past 4 px, over photos drawn as they are and scaled.
fn read_as_it_is() -> Scene {
    let mut s = Scene::default();
    s.push_picture(photo(STRIPES, rect(40.0, 40.0, 64.0, 64.0)));
    s.push_picture(photo(RAMPS, rect(104.0, 40.0, 180.0, 64.0)));
    s.push_glass(Glass {
        bounds: rect(30.0, 50.0, 260.0, 41.0),
        ..bare_glass()
    });
    s
}

/// Pages of two bars with one photo, which the paint walk marks nowhere, and the bar over it: the upper one,
/// which shares its layer with the other, and the lower one, which has a layer of its own.
pub(crate) fn one_bar_over_a_photo() -> [(Scene, usize); 2] {
    let upper = under_bars(|s| s.push_picture(photo(RAMPS, rect(40.0, 20.0, 48.0, 32.0))));
    [(upper, 0), (after_the_upper_bar(), 1)]
}

/// `scene` with every picture marked as a secret or none, and every glass surface marked as the paint walk
/// does or none.
pub(crate) fn marked(mut scene: Scene, picture: bool, walk: bool) -> Scene {
    let pictures = scene.pictures.iter_mut();
    pictures.for_each(|p| p.item.secret = picture);
    let glass = scene.glass.iter_mut();
    glass.for_each(|g| g.item.fallback_only = walk);
    scene
}

/// How many slots [`Refills`] fills: so many that the releases of two frames pass Vulkan's deferred list.
const REFILLED: u32 = 110;

/// Random frames for a backend that waits for none: a grid of photos, a slot each, over boxes of a colour
/// they hide, under glass. Each frame frees three in four of the slots and fills them anew.
pub(crate) struct Refills {
    numbers: SplitMix64,
    size: Size,
    generations: [u32; REFILLED as usize],
}

impl Refills {
    pub(crate) fn new(seed: u64, size: Size) -> Refills {
        Refills {
            numbers: SplitMix64::new(seed),
            size,
            generations: [0; REFILLED as usize],
        }
    }

    /// The next frame's steps. The first one fills every slot.
    pub(crate) fn uploads(&mut self) -> Vec<TextureUpload> {
        let mut steps = Vec::new();
        for slot in 0..REFILLED {
            let [r, g, b, change, ..] = self.numbers.next_u64().to_le_bytes();
            let filled = &mut self.generations[slot as usize];
            if *filled > 0 {
                if change < 64 {
                    continue;
                }
                steps.push(release_picture(slot));
            }
            *filled += 1;
            steps.push(flat_picture(slot, Rgba(r, g, b, 255)));
        }
        steps
    }

    pub(crate) fn scene(&self) -> Scene {
        let mut s = Scene::default();
        let (w, h) = (self.size.w as f32 / 11.0, self.size.h as f32 / 10.0);
        for (slot, generation) in (0u32..).zip(self.generations) {
            let at = rect((slot % 11) as f32 * w, (slot / 11) as f32 * h, w, h);
            s.push_quad(plain(at, HIDDEN));
            s.push_picture(Picture {
                texture: TextureSlot::new(slot),
                generation,
                ..photo(GREEN, at)
            });
        }
        let (w, h) = (self.size.w as f32 - 20.0, self.size.h as f32 - 20.0);
        s.push_glass(glass_at(rect(10.0, 10.0, w, h)));
        s
    }
}

/// A photo across every cut of the pages of a toolbar and a sidebar, on a surface of [`CUT_SIDE`] px a side.
pub(crate) fn cut_photo_scene(glasses: &[Rect]) -> Scene {
    let mut s = cut_scene(&[]);
    let side = CUT_SIDE as f32;
    s.push_picture(Picture {
        opacity: 220,
        ..photo(RAMPS, rect(20.0, 0.0, side - 40.0, side))
    });
    s.push_picture(photo(STRIPES, rect(60.0, 490.0, 128.0, 300.0)));
    glasses
        .iter()
        .for_each(|&bounds| s.push_glass(glass_at(bounds)));
    s
}

/// Two frames of a phone's page that scrolls under a tab bar: a grid three wide.
pub(crate) struct Grid {
    pub(crate) scenes: Vec<Scene>,
    pub(crate) uploads: Vec<TextureUpload>,
}

/// How many photos of its own a grid has.
const GRID_PHOTOS: u32 = 24;

/// A grid of photos, each of a slot of its own and scaled down to its place, or the same grid of plain boxes,
/// under a tab bar with the Glass look's widest blur on a phone's surface. Every scene lies a few pixels past
/// the one before it, so each draws the backdrop again.
pub(crate) fn grid_scenes(size: Size, photos: bool) -> Grid {
    let side = size.w as f32 / 3.0;
    let scene = |by: u32| {
        let mut s = Scene::default();
        s.push_quad(plain(
            rect(0.0, 0.0, size.w as f32, size.h as f32),
            Rgba(250, 250, 250, 255),
        ));
        for i in 0..GRID_PHOTOS {
            let at = rect(
                side * (i % 3) as f32 + 3.0,
                side * (i / 3) as f32 - 7.0 * by as f32,
                side - 6.0,
                side - 6.0,
            );
            if photos {
                s.push_picture(Picture {
                    uv: rect(0.0, 0.0, 512.0, 512.0),
                    texture: TextureSlot::new(i),
                    ..photo(GREEN, at)
                });
            } else {
                s.push_quad(plain(at, Rgba((10 * i) as u8, 120, 200, 255)));
            }
        }
        s.push_glass(Glass {
            blur_px: 102.0,
            ..glass_at(rect(63.0, size.h as f32 - 249.0, 1080.0, 186.0))
        });
        s
    };
    let uploads = (0..GRID_PHOTOS).map(|slot| {
        create_picture(slot, [512, 512], true, |x, y| {
            [x as u8, (y / 2) as u8, (10 * slot) as u8, 255]
        })
    });
    Grid {
        scenes: (0..10).map(scene).collect(),
        uploads: if photos {
            uploads.collect()
        } else {
            Vec::new()
        },
    }
}

/// The passes and draws of `plan`'s steps, and the textures they bind for pictures.
pub(crate) fn step_counts(plan: &GlassPlan) -> String {
    let (mut passes, mut draws, mut instances, mut pictures) = (0, 0, 0, 0);
    plan.steps(&mut |step| match step {
        GlassStep::PageBegin { .. } | GlassStep::ShrinkBegin { .. } | GlassStep::Blur { .. } => {
            passes += 1;
        }
        GlassStep::BackdropDraw { count, texture, .. } => {
            draws += 1;
            instances += count;
            pictures += u32::from(texture.is_some());
        }
        GlassStep::ShrinkStrip { .. } | GlassStep::BlurRegion { .. } => draws += 1,
        GlassStep::BackdropBegin { .. } | GlassStep::BackdropEnd { .. } => {}
    });
    let page = plan.page_target();
    format!(
        "{passes} passes, {draws} draws, {instances} instances, {pictures} pictures, page {}x{}",
        page.w, page.h
    )
}

/// One frame of a slot's life under a glass bar.
pub(crate) struct Step {
    pub(crate) what: &'static str,
    pub(crate) scene: Scene,
    pub(crate) uploads: Vec<TextureUpload>,
    /// The frame draws and blurs the backdrop again.
    pub(crate) blurs: bool,
}

/// The life of slot 0 under glass, with everything that puts another picture, or none, in front of it: the
/// scene says the same of the photo in every frame but the last ones, its generation too, so only what the
/// slot holds tells the frames apart. A frame that changes nothing follows each change.
pub(crate) fn slot_life() -> Vec<Step> {
    let scene = |photo: Option<(Rect, u32)>| {
        let mut s = Scene::default();
        s.push_quad(plain(rect(0.0, 0.0, 400.0, 400.0), BLUE));
        if let Some((bounds, slot)) = photo {
            s.push_picture(Picture {
                texture: TextureSlot::new(slot),
                uv: rect(0.0, 0.0, 2.0, 2.0),
                ..self::photo(GREEN, bounds)
            });
        }
        s.push_glass(glass_at(rect(100.0, 100.0, 200.0, 60.0)));
        s
    };
    let here = rect(80.0, 60.0, 260.0, 160.0);
    let there = rect(80.0, 61.0, 260.0, 160.0);
    let first = Rgba(0, 200, 0, 255);
    let steps = [
        (
            "a photo",
            Some((here, 0)),
            vec![flat_picture(0, first)],
            true,
        ),
        (
            "freed and filled in one frame",
            Some((here, 0)),
            vec![release_picture(0), flat_picture(0, RED)],
            true,
        ),
        ("freed", Some((here, 0)), vec![release_picture(0)], true),
        (
            "filled again",
            Some((here, 0)),
            vec![flat_picture(0, first)],
            true,
        ),
        ("it goes", None, vec![], true),
        ("one not decoded", Some((here, 1)), vec![], false),
        (
            "its decode ends",
            Some((here, 1)),
            vec![flat_picture(1, RED)],
            true,
        ),
        ("it moves", Some((there, 1)), vec![], true),
        (
            "another slot, the first photo",
            Some((there, 0)),
            vec![],
            true,
        ),
        (
            "both freed",
            None,
            vec![release_picture(0), release_picture(1)],
            true,
        ),
    ];
    let steps = steps.into_iter().flat_map(|(what, photo, uploads, blurs)| {
        let step = |uploads, blurs| Step {
            what,
            scene: scene(photo),
            uploads,
            blurs,
        };
        [step(uploads, blurs), step(Vec::new(), false)]
    });
    steps.collect()
}

/// The colour of a box a photo hides: red and blue, which nothing else in [`HiddenBoxes`]' frames has.
const HIDDEN: Rgba = Rgba(255, 0, 255, 255);

/// The page [`HiddenBoxes`] are drawn over.
pub(crate) const HIDDEN_PAGE: Rgba = Rgba(0, 60, 0, 255);

/// How many slots the frames of [`HiddenBoxes`] use.
const HIDDEN_SLOTS: usize = 6;

/// Random frames after one another. Each photo is one bright green, its slot's, and hides a box of
/// [`HIDDEN`], which no one marked as a secret; everything else is a dark green or glass that keeps the
/// colours it reads. Between frames slots are freed and filled with other greens. Every other frame or so is
/// the last one again with one slot filled anew, so that a part of it changes.
pub(crate) struct HiddenBoxes {
    numbers: SplitMix64,
    size: Size,
    /// The green each slot holds.
    slots: [Option<u8>; HIDDEN_SLOTS],
    generations: [u32; HIDDEN_SLOTS],
    /// The numbers the last scene was made from.
    last: Option<SplitMix64>,
}

/// One of them.
pub(crate) struct HiddenFrame {
    pub(crate) scene: Scene,
    pub(crate) uploads: Vec<TextureUpload>,
    /// The boxes the frame's photos hide.
    pub(crate) boxes: usize,
    /// A pixel in the middle of a glass surface that reads nothing but one photo, and that photo's green.
    pub(crate) shown: Option<([u32; 2], u8)>,
}

/// How many texels of `bytes` have red or blue in them.
pub(crate) fn leaks(bytes: &[u8]) -> usize {
    let texels = bytes.as_chunks::<4>().0.iter();
    texels.filter(|texel| texel[0] > 0 || texel[2] > 0).count()
}

impl HiddenBoxes {
    pub(crate) fn new(seed: u64, size: Size) -> HiddenBoxes {
        HiddenBoxes {
            numbers: SplitMix64::new(seed),
            size,
            slots: [None; HIDDEN_SLOTS],
            generations: [0; HIDDEN_SLOTS],
            last: None,
        }
    }

    fn below(&mut self, high: u32) -> u32 {
        (self.numbers.next_u64() % u64::from(high)) as u32
    }

    /// Whole pixels on the surface, from `least` up to `most` a side.
    fn bounds(&mut self, least: u32, most: u32) -> Rect {
        let Size { w, h } = self.size;
        let mut side = |of: u32| {
            let length = (least + self.below(most - least + 1)).min(of);
            (self.below(of - length + 1) as f32, length as f32)
        };
        let ((x, w), (y, h)) = (side(w), side(h));
        rect(x, y, w, h)
    }

    /// Up to three slots change: an empty one is filled, a full one freed or filled anew.
    fn uploads(&mut self) -> Vec<TextureUpload> {
        let mut steps = Vec::new();
        for _ in 0..self.below(4) {
            let slot = self.below(HIDDEN_SLOTS as u32);
            let i = slot as usize;
            // The plan takes one release and one create of a slot in a frame.
            if steps.iter().any(|(of, _)| *of == slot) {
                continue;
            }
            if self.slots[i].take().is_some() {
                steps.push((slot, release_picture(slot)));
                if self.below(2) == 0 {
                    continue;
                }
            }
            steps.push((slot, self.fill(i)));
        }
        steps.into_iter().map(|(_, step)| step).collect()
    }

    fn fill(&mut self, slot: usize) -> TextureUpload {
        let green = 120 + self.below(130) as u8;
        self.slots[slot] = Some(green);
        self.generations[slot] += 1;
        flat_picture(slot as u32, Rgba(0, green, 0, 255))
    }

    /// One of the slots that hold a photo; `None` when none does.
    fn held(&mut self) -> Option<usize> {
        let held = (0..HIDDEN_SLOTS).filter(|&i| self.slots[i].is_some());
        let held: Vec<usize> = held.collect();
        let at = self.below(held.len().max(1) as u32) as usize;
        held.get(at).copied()
    }

    /// A photo of a slot that holds one, over a box it hides. The photo is as large as the box or larger, and
    /// with round corners the box lies inside them; some are under a clip, and between some and their box a
    /// glass surface is drawn that reads neither.
    fn push_photo(&mut self, scene: &mut Scene, bounds: Rect) -> Option<u8> {
        let slot = self.held()?;
        let radius = [0.0, 0.0, 6.0][self.below(3) as usize];
        // A corner of radius r covers what lies 0.3 r in on both axes, with a pixel for its soft edge.
        let inset = if radius > 0.0 { 4.0 } else { 0.0 };
        let clip = (self.below(2) == 0).then(|| self.bounds(8, 80));
        clip.into_iter().for_each(|clip| scene.push_clip(clip));
        scene.push_quad(plain(
            rect(
                bounds.x + inset,
                bounds.y + inset,
                bounds.w - 2.0 * inset,
                bounds.h - 2.0 * inset,
            ),
            HIDDEN,
        ));
        if clip.is_none() && self.below(3) == 0 {
            self.push_glass_apart(scene, bounds);
        }
        scene.push_picture(Picture {
            bounds,
            uv: rect(0.0, 0.0, 2.0, 2.0),
            radii: [radius; 4],
            opacity: 255,
            texture: TextureSlot::new(slot as u32),
            generation: self.generations[slot],
            opaque: true,
            secret: false,
        });
        clip.into_iter().for_each(|_| scene.pop_clip());
        self.slots[slot].filter(|_| clip.is_none() && radius == 0.0)
    }

    /// A small glass surface somewhere, unless it reads a pixel of `box_` or one beside it.
    fn push_glass_apart(&mut self, scene: &mut Scene, box_: Rect) {
        let bounds = self.bounds(8, 40);
        let glass = Glass {
            blur_px: 2.0,
            sharp_px: 0.0,
            ..self.glass(bounds)
        };
        let apart = |reach: &Rect| {
            reach.x > box_.x + box_.w + 1.0
                || reach.y > box_.y + box_.h + 1.0
                || reach.x + reach.w + 1.0 < box_.x
                || reach.y + reach.h + 1.0 < box_.y
        };
        if scene.glass_reach(&glass).is_some_and(|r| apart(&r)) {
            scene.push_glass(glass);
        }
    }

    /// Glass over `bounds` that keeps the colours it reads and draws greens alone.
    fn glass(&mut self, bounds: Rect) -> Glass {
        let blurs = [0.0, 2.0, 5.0, 9.0, 24.0, 60.0];
        Glass {
            blur_px: blurs[self.below(6) as usize],
            sharp_px: blurs[self.below(3) as usize],
            tone: [0.0, 1.0, 0.0, 1.0],
            rim: NO_RIM,
            border: Rgba(0, 200, 0, 90),
            fallback: Rgba(0, 30, 0, 255),
            lens: lens_of(self.below(12) as f32),
            ..glass_at(bounds)
        }
    }

    pub(crate) fn next(&mut self) -> HiddenFrame {
        let again = self.last.clone().filter(|_| self.below(2) == 0);
        if let Some((numbers, slot)) = again.zip(self.held()) {
            // The slots that hold a photo stay the same ones, so the same numbers make the same scene.
            let uploads = vec![release_picture(slot as u32), self.fill(slot)];
            let goes_on = std::mem::replace(&mut self.numbers, numbers);
            let frame = self.frame(uploads);
            self.numbers = goes_on;
            return frame;
        }
        let uploads = self.uploads();
        self.last = Some(self.numbers.clone());
        self.frame(uploads)
    }

    fn frame(&mut self, uploads: Vec<TextureUpload>) -> HiddenFrame {
        let mut scene = Scene::default();
        let mut boxes = 0;
        for _ in 0..4 + self.below(12) {
            match self.below(5) {
                0 => {
                    let green = self.below(90) as u8;
                    let bounds = self.bounds(4, 90);
                    scene.push_quad(plain(bounds, Rgba(0, green, 0, 255)));
                }
                1 | 2 => {
                    let bounds = self.bounds(12, 70);
                    self.push_photo(&mut scene, bounds);
                    boxes += usize::from(self.slots.iter().any(Option::is_some));
                }
                3 => {
                    let bounds = self.bounds(8, 120);
                    let glass = self.glass(bounds);
                    scene.push_glass(glass);
                }
                _ => scene.new_layer(),
            }
        }
        // At the end, so nothing lies over them: a photo, and glass that reaches nothing else.
        let bounds = self.bounds(40, 70);
        let green = self.push_photo(&mut scene, bounds);
        let middle = Glass {
            blur_px: 2.0,
            sharp_px: 0.0,
            border_width: 0.0,
            ..self.glass(rect(
                bounds.x + 12.0,
                bounds.y + 12.0,
                bounds.w - 24.0,
                bounds.h - 24.0,
            ))
        };
        let inside = scene.glass_reach(&middle).is_some_and(|reach| {
            reach.x >= bounds.x
                && reach.y >= bounds.y
                && reach.x + reach.w <= bounds.x + bounds.w
                && reach.y + reach.h <= bounds.y + bounds.h
        });
        scene.push_glass(middle);
        let centre = [bounds.x + bounds.w / 2.0, bounds.y + bounds.h / 2.0].map(|v| v as u32);
        HiddenFrame {
            scene,
            uploads,
            boxes,
            shown: green.filter(|_| inside).map(|green| (centre, green)),
        }
    }
}
