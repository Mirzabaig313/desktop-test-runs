//! Seeded random scenes with what hand-written ones lack: fractional and negative sizes, radii past
//! half a side, translucent and negative borders, nested clips, every kind overlapping, and now and
//! then a NaN or an infinity.
//!
//! A scene is a function of its seed. The darken and the pictures each have a generator of their
//! own, so adding them leaves the other primitives of a seed as they are.

use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};

use super::ordered::{Ordered, render_ordered};
use super::pictures::PictureForm;
use super::{Image, ReferenceAtlases, Routing, fnv1a_64, render, render_routed};
use crate::backend::{Atlas, MAX_PICTURE_TEXTURES, PictureUpload, TextureSlot, TextureUpload};
use crate::color::Rgba;
use crate::geometry::{Rect, Size};
use crate::pack::opaque::FrameOrdering;
use crate::scene::{ColorGlyph, Glyph, Kind, Line, Picture, Quad, Scene, Shadow, kind_index};

/// Small, so a run of thousands is short.
pub(crate) const SURFACE: Size = Size { w: 64, h: 64 };

const ATLAS_SIDE_PX: u32 = 8;

const MAX_NESTED_CLIPS: usize = 3;

/// One in this many generated numbers is NaN or infinite.
const ODD_ONE_IN: u64 = 300;

/// Seeds the generator of the darken, apart from the scene's.
const DARKEN_SEED_MASK: u64 = 0x6461_726b_6e65_7373;

/// Seeds the generator of the pictures, apart from the scene's.
const PICTURE_SEED_MASK: u64 = 0x7069_6374_7572_6573;

/// The texture sizes of the picture slots that are filled, slot 0 first.
pub(crate) const PICTURE_SIZES: [[u32; 2]; 3] = [[6, 4], [3, 7], [1, 1]];

/// splitmix64 (Steele, Lea and Flood, 2014).
#[derive(Clone)]
pub(crate) struct SplitMix64(u64);

impl SplitMix64 {
    pub(crate) const fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub(crate) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// The bias of the remainder does not matter for tests.
    fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }

    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }

    fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u32 << 24) as f32
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + self.unit() * (high - low)
    }

    fn byte(&mut self) -> u8 {
        (self.next_u64() >> 56) as u8
    }
}

/// Declares [`Count`] and the list of its variants.
macro_rules! counts {
    ($($name:ident),* $(,)?) => {
        /// What the generator counts, so a test can show that a run reaches each case.
        #[derive(Clone, Copy, Debug)]
        pub(crate) enum Count {
            $($name),*
        }

        impl Count {
            pub(crate) const ALL: &[Count] = &[$(Count::$name),*];
        }
    };
}

counts!(
    Shadows,
    Quads,
    Lines,
    Glyphs,
    ColorGlyphs,
    TranslucentColorGlyphs,
    NegativeSizes,
    NonFinite,
    NestedClips,
    ClearColouredQuads,
    TransparentBorders,
    NegativeBorders,
    LargeRadii,
    AsymmetricRadii,
    FractionalEdges,
    TranslucentFills,
    Layers,
    // Scenes where overlapping kinds started more layers than the generator asked for.
    OverlapLayers,
    // The counts of darkened scenes stay last: `PLAIN_COUNTS` is where they start, and a plain
    // scene's signature hashes none of them.
    DarkenedShadows,
    DarkenedQuads,
    DarkenedClearColouredQuads,
    DarkenedLines,
    DarkenedGlyphs,
    DarkenedColorGlyphs,
    // Primitives under the full darken.
    FullDarken,
    // Scenes with darkened and plain primitives.
    MixedDarken,
);

/// How many counts a plain scene fills.
const PLAIN_COUNTS: usize = Count::DarkenedShadows as usize;

/// Whether a scene darkens primitives with `Scene::set_darken`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Darkening {
    /// Never. The colour atlas has no texture, so colour glyphs draw nothing. The kept seeds were
    /// recorded so.
    Off,
    /// In half of the scenes, switched between pushes. The colour atlas has a texture.
    Mixed,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Survey([u64; Count::ALL.len()]);

impl Default for Survey {
    fn default() -> Self {
        Self([0; Count::ALL.len()])
    }
}

impl Survey {
    pub(crate) fn get(&self, count: Count) -> u64 {
        self.0[count as usize]
    }

    fn bump(&mut self, count: Count) {
        self.0[count as usize] += 1;
    }

    fn bump_if(&mut self, count: Count, condition: bool) {
        self.0[count as usize] += u64::from(condition);
    }

    fn add(&mut self, other: &Self) {
        for (sum, n) in self.0.iter_mut().zip(other.0) {
            *sum += n;
        }
    }
}

pub(crate) struct Case {
    pub(crate) scene: Scene,
    pub(crate) clear: Rgba,
    pub(crate) atlases: ReferenceAtlases,
    pub(crate) survey: Survey,
}

impl Case {
    pub(crate) fn render(&self) -> Image {
        render(&self.scene, self.clear, SURFACE, &self.atlases).image
    }

    pub(crate) fn render_clamped(&self) -> Image {
        render_routed(
            &self.scene,
            self.clear,
            SURFACE,
            &self.atlases,
            Routing::Clamped,
        )
        .image
    }

    pub(super) fn render_ordered(&self, ordering: FrameOrdering) -> Ordered {
        render_ordered(&self.scene, self.clear, SURFACE, &self.atlases, ordering)
    }

    /// A hash of the clear colour, every instance and every batch.
    pub(crate) fn fingerprint(&self) -> u64 {
        let data = crate::testing::instances(&self.scene);
        let mut bytes = vec![self.clear.0, self.clear.1, self.clear.2, self.clear.3];
        bytes.extend(bytemuck::cast_slice::<_, u8>(&data.shadows));
        bytes.extend(bytemuck::cast_slice::<_, u8>(&data.quads));
        bytes.extend(bytemuck::cast_slice::<_, u8>(&data.lines));
        bytes.extend(bytemuck::cast_slice::<_, u8>(&data.glyphs));
        bytes.extend(bytemuck::cast_slice::<_, u8>(&data.color_glyphs));
        for batch in self.scene.batches() {
            bytes.extend(format!("{batch:?}").bytes());
        }
        fnv1a_64(&bytes)
    }
}

impl Case {
    /// Every position, size, radius, blur and source rectangle the scene kept.
    fn geometry(&self) -> Vec<f32> {
        let data = crate::testing::instances(&self.scene);
        let mut v = Vec::new();
        for q in &data.quads {
            v.extend([q.bounds, q.radii].concat());
            v.push(q.border_width);
        }
        for s in &data.shadows {
            v.extend(s.bounds);
            v.extend([s.radius, s.blur]);
        }
        for l in &data.lines {
            v.extend(l.points);
            v.push(l.half_width);
        }
        for g in &data.glyphs {
            v.extend([g.bounds, g.uv].concat());
        }
        for g in &data.color_glyphs {
            v.extend([g.bounds, g.uv].concat());
        }
        v
    }

    /// Appends nothing for a plain scene, so its signature does not depend on the darkening.
    fn extend_with_darkening(&self, bytes: &mut Vec<u8>) {
        let darkens = kept_darkens(&self.scene);
        if darkens.iter().all(|&b| b == 0) {
            return;
        }
        for n in &self.survey.0[PLAIN_COUNTS..] {
            bytes.extend(n.to_le_bytes());
        }
        bytes.extend(darkens);
    }

    /// A hash of what the generator drew and what the scene kept, recorded beside a kept seed: it
    /// changes when the generator draws another scene for the seed. Nothing in it depends on the
    /// platform's maths. Take it from the scene that is not told the clear colour.
    pub(crate) fn signature(&self) -> u64 {
        let mut bytes = vec![self.clear.0, self.clear.1, self.clear.2, self.clear.3];
        for n in &self.survey.0[..PLAIN_COUNTS] {
            bytes.extend(n.to_le_bytes());
        }
        self.extend_with_darkening(&mut bytes);
        // The generator draws neither, so their counts are always 0.
        let unused = [kind_index(Kind::Picture), kind_index(Kind::Glass)];
        let counts = self.scene.instance_counts().into_iter().enumerate();
        for (_, n) in counts.filter(|(k, _)| !unused.contains(k)) {
            bytes.extend((n as u64).to_le_bytes());
        }
        bytes.extend(
            self.geometry()
                .iter()
                .flat_map(|v| v.to_bits().to_le_bytes()),
        );
        for batch in self.scene.batches() {
            bytes.extend(format!("{batch:?}").bytes());
        }
        fnv1a_64(&bytes)
    }
}

/// The plain scene of `seed`. With `tell_clear` the clear-colour rule runs.
pub(crate) fn generate(seed: u64, tell_clear: bool) -> Case {
    generate_with(seed, tell_clear, Darkening::Off)
}

/// The scene of `seed`, whose primitives do not depend on `darkening`.
pub(crate) fn generate_with(seed: u64, tell_clear: bool, darkening: Darkening) -> Case {
    generate_case(seed, tell_clear, darkening, None)
}

/// The darkened scene of `seed` with pictures between its primitives, in form U for an even seed
/// and form S for an odd one. A picture may have an empty slot, a slot past the bound, a source
/// past its texture's edge or values that are not finite.
pub(crate) fn generate_pictured(seed: u64, tell_clear: bool) -> Case {
    let pictures = SplitMix64::new(seed ^ PICTURE_SEED_MASK);
    generate_case(seed, tell_clear, Darkening::Mixed, Some(pictures))
}

fn generate_case(
    seed: u64,
    tell_clear: bool,
    darkening: Darkening,
    pictures: Option<SplitMix64>,
) -> Case {
    let mut darken_rng = SplitMix64::new(seed ^ DARKEN_SEED_MASK);
    let darkens = darkening == Darkening::Mixed && darken_rng.one_in(2);
    let mut generator = Generator {
        rng: SplitMix64::new(seed),
        survey: Survey::default(),
        scene: Scene::default(),
        clear: Rgba(0, 0, 0, 0),
        clips: Vec::new(),
        darken_rng,
        darkens,
        color_atlas: darkening == Darkening::Mixed,
        pictures,
    };
    generator.clear = generator.rgba();
    if tell_clear {
        generator.scene.set_clear_color(generator.clear);
    }
    generator.fill_scene();
    generator.count_overlap_layers();
    generator.count_darkened();
    let mut atlases = generator.atlases();
    if let Some(rng) = generator.pictures.as_mut() {
        atlases.apply(&picture_textures(rng));
        if seed % 2 == 1 {
            atlases.pictures.set_form(PictureForm::Srgb);
        }
    }
    Case {
        atlases,
        scene: generator.scene,
        clear: generator.clear,
        survey: generator.survey,
    }
}

pub(crate) fn survey(seeds: Range<u64>) -> Survey {
    let mut total = Survey::default();
    for seed in seeds {
        total.add(&generate_with(seed, true, Darkening::Mixed).survey);
    }
    total
}

/// A seed kept in `seeds.txt`, with the signature of its scene when it was kept.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct KeptSeed {
    pub(crate) seed: u64,
    pub(crate) signature: u64,
}

/// Each line has the seed, a date as `YYYY-MM-DD`, the signature as 16 lower-case hex digits and
/// what the seed found. Blank lines and lines that start with `#` are skipped.
pub(crate) fn kept_seeds(text: &str) -> Result<Vec<KeptSeed>, String> {
    let mut seeds = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(kept) = parse_kept_seed(line) else {
            return Err(format!(
                "line {}: want `<seed> <YYYY-MM-DD> <signature> <what it found>`",
                n + 1
            ));
        };
        seeds.push(kept);
    }
    Ok(seeds)
}

fn parse_kept_seed(line: &str) -> Option<KeptSeed> {
    let mut parts = line.split_whitespace();
    let digits = |s: &&str| s.bytes().all(|b| b.is_ascii_digit());
    let seed = parts.next().filter(digits)?.parse().ok()?;
    parts.next().filter(is_date)?;
    let hex = parts
        .next()
        .filter(|s| s.len() == 16 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))?;
    // What it found: at least one word.
    parts.next()?;
    Some(KeptSeed {
        seed,
        signature: u64::from_str_radix(hex, 16).ok()?,
    })
}

fn is_date(text: &&str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            _ => b.is_ascii_digit(),
        })
}

/// Runs `check` for the seeds `0..count` and returns how many gave `Ok(true)`. Returns the failure
/// of the lowest failing seed, whatever the threads' timing. A panic counts as a failure.
pub(crate) fn run_seeds<F>(count: u64, threads: usize, check: &F) -> Result<u64, String>
where
    F: Fn(u64) -> Result<bool, String> + Sync,
{
    let threads = threads.max(1) as u64;
    let lowest = AtomicU64::new(u64::MAX);
    let outcomes: Vec<(u64, Option<(u64, String)>)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|first| {
                let lowest = &lowest;
                scope.spawn(move || {
                    let mut sum = 0;
                    for seed in (first..count).step_by(threads as usize) {
                        if seed > lowest.load(Ordering::Relaxed) {
                            break;
                        }
                        match checked(check, seed) {
                            Ok(dropped) => sum += u64::from(dropped),
                            Err(message) => {
                                lowest.fetch_min(seed, Ordering::Relaxed);
                                return (sum, Some((seed, message)));
                            }
                        }
                    }
                    (sum, None)
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| {
                worker
                    .join()
                    .expect("a worker never panics: checks are caught")
            })
            .collect()
    });
    let first_failure = outcomes
        .iter()
        .filter_map(|(_, failure)| failure.as_ref())
        .min_by_key(|(seed, _)| *seed);
    match first_failure {
        Some((_, message)) => Err(message.clone()),
        None => Ok(outcomes.iter().map(|(sum, _)| sum).sum()),
    }
}

fn checked<F: Fn(u64) -> Result<bool, String>>(check: &F, seed: u64) -> Result<bool, String> {
    catch_unwind(AssertUnwindSafe(|| check(seed)))
        .unwrap_or_else(|_| Err(format!("seed {seed}: the check panicked; run it alone")))
}

struct Generator {
    rng: SplitMix64,
    survey: Survey,
    scene: Scene,
    clear: Rgba,
    /// The clips that are open, the innermost last.
    clips: Vec<Rect>,
    /// Separate from `rng`, so a darken does not change the primitives.
    darken_rng: SplitMix64,
    /// Whether this scene calls `set_darken`.
    darkens: bool,
    /// Whether the colour atlas gets a texture.
    color_atlas: bool,
    /// Draws the pictures and their texels. `None` in a scene without pictures.
    pictures: Option<SplitMix64>,
}

impl Generator {
    fn fill_scene(&mut self) {
        // Most scenes start with a background in the clear colour, as an app's do.
        self.maybe_change_darken();
        if self.rng.one_in(2) {
            self.clear_quad(Some(whole_surface()));
        }
        let steps = 2 + self.rng.below(9);
        for _ in 0..steps {
            self.maybe_change_darken();
            self.maybe_push_picture();
            self.step();
        }
    }

    fn maybe_push_picture(&mut self) {
        let Some(rng) = self.pictures.as_mut() else {
            return;
        };
        if rng.one_in(2) {
            let picture = random_picture(rng);
            self.scene.push_picture(picture);
        }
    }

    fn maybe_change_darken(&mut self) {
        if self.darkens && self.darken_rng.one_in(2) {
            let darken = self.darken_value();
            self.scene.set_darken(darken);
        }
    }

    /// None, full, a middle value, an exact step of 1/255, a value close to the edge between two
    /// steps, and now and then one out of range or NaN.
    fn darken_value(&mut self) -> f32 {
        let step = self.darken_rng.below(255) as f32;
        match self.darken_rng.below(10) {
            0..=2 => 0.0,
            3 => 1.0,
            4 | 5 => self.darken_rng.between(0.05, 0.95),
            6 | 7 => step / 255.0,
            8 => {
                (step
                    + if self.darken_rng.one_in(2) {
                        0.25
                    } else {
                        0.75
                    })
                    / 255.0
            }
            _ => [-0.25, 1.5, f32::NAN][self.darken_rng.below(3) as usize],
        }
    }

    fn count_darkened(&mut self) {
        let scene = &self.scene;
        let clear = self.clear;
        let above_zero =
            |darkens: &mut dyn Iterator<Item = u8>| darkens.filter(|&d| d > 0).count() as u64;
        let by_kind = [
            (
                Count::DarkenedShadows,
                above_zero(&mut scene.shadows.iter().map(|c| c.darken)),
            ),
            (
                Count::DarkenedQuads,
                above_zero(&mut scene.quads.iter().map(|c| c.darken)),
            ),
            (
                Count::DarkenedClearColouredQuads,
                above_zero(
                    &mut scene
                        .quads
                        .iter()
                        .filter(|c| c.item.fill == clear)
                        .map(|c| c.darken),
                ),
            ),
            (
                Count::DarkenedLines,
                above_zero(&mut scene.lines.iter().map(|c| c.darken)),
            ),
            (
                Count::DarkenedGlyphs,
                above_zero(&mut scene.glyphs.iter().map(|c| c.darken)),
            ),
            (
                Count::DarkenedColorGlyphs,
                above_zero(&mut scene.color_glyphs.iter().map(|c| c.darken)),
            ),
        ];
        let all = kept_darkens(scene);
        let full = all.iter().filter(|&&d| d == u8::MAX).count() as u64;
        let mixed = all.iter().any(|&d| d > 0) && all.contains(&0);
        for (count, n) in by_kind {
            self.survey.0[count as usize] += n;
        }
        self.survey.0[Count::FullDarken as usize] += full;
        self.survey.bump_if(Count::MixedDarken, mixed);
    }

    /// The kinds of a layer draw in order, so a layer starts where a batch's kind is not after the
    /// one before it.
    fn count_overlap_layers(&mut self) {
        let batches = self.scene.batches();
        let starts = batches
            .windows(2)
            .filter(|w| w[1].kind <= w[0].kind)
            .count() as u64;
        self.survey.bump_if(
            Count::OverlapLayers,
            starts > self.survey.get(Count::Layers),
        );
    }

    fn step(&mut self) {
        match self.rng.below(24) {
            0..=7 => self.quad(),
            8 | 9 => self.clear_quad(None),
            10 | 11 => self.shadow(),
            12 | 13 => self.line(),
            14..=16 => self.glyph(),
            17 | 18 => self.color_glyph(),
            19 | 20 => self.push_clip(),
            21 | 22 => self.pop_clip(),
            _ => self.new_layer(),
        }
    }

    /// `v`, or once in `ODD_ONE_IN` NaN or an infinity.
    fn odd(&mut self, v: f32) -> f32 {
        if !self.rng.one_in(ODD_ONE_IN) {
            return v;
        }
        self.survey.bump(Count::NonFinite);
        match self.rng.below(3) {
            0 => f32::NAN,
            1 => f32::INFINITY,
            _ => f32::NEG_INFINITY,
        }
    }

    /// A whole pixel, a quarter pixel or any fraction, on and around the surface.
    fn coord(&mut self) -> f32 {
        let v = self.rng.between(-16.0, 80.0);
        let v = match self.rng.below(3) {
            0 => v.round(),
            1 => (v * 4.0).round() / 4.0,
            _ => v,
        };
        self.odd(v)
    }

    /// Mostly a few to a few dozen px, sometimes tiny, huge or negative.
    fn extent(&mut self) -> f32 {
        let v = match self.rng.below(16) {
            0 => -self.rng.between(0.5, 30.0),
            1 | 2 => self.rng.between(0.05, 1.5),
            3 => self.rng.between(32.0, 150.0),
            _ => self.rng.between(1.0, 32.0),
        };
        self.odd(v)
    }

    fn rect(&mut self) -> Rect {
        let rect = Rect {
            x: self.coord(),
            y: self.coord(),
            w: self.extent(),
            h: self.extent(),
        };
        self.survey
            .bump_if(Count::NegativeSizes, rect.w < 0.0 || rect.h < 0.0);
        let fractional = |v: f32| v.is_finite() && v.fract() != 0.0;
        self.survey.bump_if(
            Count::FractionalEdges,
            fractional(rect.x) || fractional(rect.y),
        );
        rect
    }

    fn rgba(&mut self) -> Rgba {
        let alpha = if self.rng.one_in(2) {
            255
        } else {
            self.rng.byte()
        };
        Rgba(self.rng.byte(), self.rng.byte(), self.rng.byte(), alpha)
    }

    fn radii(&mut self, bounds: Rect) -> [f32; 4] {
        let reach = if self.rng.one_in(8) { 100.0 } else { 24.0 };
        let same = self.rng.one_in(3);
        let first = self.rng.between(0.0, reach);
        let mut radii = [first; 4];
        for r in &mut radii {
            if !same {
                *r = if self.rng.one_in(3) {
                    0.0
                } else {
                    self.rng.between(0.0, reach)
                };
            }
            *r = self.odd(*r);
        }
        let half_side = bounds.w.abs().min(bounds.h.abs()) / 2.0;
        self.survey
            .bump_if(Count::LargeRadii, radii.iter().any(|r| *r > half_side));
        self.survey
            .bump_if(Count::AsymmetricRadii, radii.iter().any(|r| *r != radii[0]));
        radii
    }

    fn quad(&mut self) {
        let bounds = self.rect();
        let fill = self.rgba();
        let radii = self.radii(bounds);
        let (border_width, border) = self.border();
        self.push_quad(Quad {
            bounds,
            radii,
            fill,
            border_width,
            border,
        });
    }

    /// A quad in the clear colour, as an app's page background is.
    fn clear_quad(&mut self, bounds: Option<Rect>) {
        let bounds = match bounds {
            Some(bounds) => bounds,
            None if self.rng.one_in(2) => self.clips.last().copied().unwrap_or_else(whole_surface),
            None => self.rect(),
        };
        let radii = if self.rng.one_in(3) {
            self.radii(bounds)
        } else {
            [0.0; 4]
        };
        let (border_width, border) = match self.rng.below(4) {
            0 | 1 => (0.0, Rgba(0, 0, 0, 0)),
            2 => (self.rng.between(0.5, 4.0), Rgba(200, 0, 0, 0)),
            _ => self.border(),
        };
        self.survey.bump(Count::ClearColouredQuads);
        let fill = self.clear;
        self.push_quad(Quad {
            bounds,
            radii,
            fill,
            border_width,
            border,
        });
    }

    fn border(&mut self) -> (f32, Rgba) {
        let width = match self.rng.below(8) {
            0..=3 => 0.0,
            4 => -self.rng.between(0.5, 4.0),
            _ => self.rng.between(0.25, 6.0),
        };
        let width = self.odd(width);
        let mut color = self.rgba();
        if self.rng.one_in(3) {
            color.3 = 0;
        }
        (width, color)
    }

    fn push_quad(&mut self, q: Quad) {
        self.survey.bump(Count::Quads);
        self.survey
            .bump_if(Count::NegativeBorders, q.border_width < 0.0);
        self.survey.bump_if(
            Count::TransparentBorders,
            q.border_width != 0.0 && q.border.3 == 0,
        );
        self.survey
            .bump_if(Count::TranslucentFills, q.fill.3 != 255);
        self.scene.push_quad(q);
    }

    fn shadow(&mut self) {
        let bounds = self.rect();
        let radius = self.rng.between(0.0, 20.0);
        let blur = match self.rng.below(10) {
            0 => 0.0,
            1 => -self.rng.between(0.5, 4.0),
            _ => self.rng.between(0.5, 8.0),
        };
        let (radius, blur, color) = (self.odd(radius), self.odd(blur), self.rgba());
        self.survey.bump(Count::Shadows);
        self.scene.push_shadow(Shadow {
            bounds,
            radius,
            blur,
            color,
        });
    }

    fn line(&mut self) {
        let from = [self.coord(), self.coord()];
        let to = [self.coord(), self.coord()];
        let width = match self.rng.below(12) {
            0 => -self.rng.between(0.5, 3.0),
            1 => 0.0,
            2 => self.rng.between(0.05, 1.0),
            _ => self.rng.between(1.0, 10.0),
        };
        let width = self.odd(width);
        let color = self.rgba();
        self.survey.bump(Count::Lines);
        self.scene.push_line(Line {
            from,
            to,
            width,
            color,
        });
    }

    /// In atlas texels, now and then partly past the atlas.
    fn source(&mut self) -> Rect {
        let side = ATLAS_SIDE_PX as f32;
        let x = self.rng.between(-1.0, side + 1.0);
        let y = self.rng.between(-1.0, side + 1.0);
        let w = self.rng.between(-2.0, side);
        let h = self.rng.between(-2.0, side);
        Rect {
            x: self.odd(x),
            y: self.odd(y),
            w: self.odd(w),
            h: self.odd(h),
        }
    }

    fn glyph(&mut self) {
        let (bounds, uv, color) = (self.rect(), self.source(), self.rgba());
        self.survey.bump(Count::Glyphs);
        self.scene.push_glyph(Glyph { bounds, uv, color });
    }

    fn color_glyph(&mut self) {
        let (bounds, uv) = (self.rect(), self.source());
        let opacity = if self.rng.one_in(3) {
            255
        } else {
            self.rng.byte()
        };
        self.survey.bump(Count::ColorGlyphs);
        self.survey
            .bump_if(Count::TranslucentColorGlyphs, opacity != 255);
        self.scene.push_color_glyph(ColorGlyph {
            bounds,
            uv,
            opacity,
        });
    }

    fn push_clip(&mut self) {
        if self.clips.len() == MAX_NESTED_CLIPS {
            return;
        }
        let rect = self.rect();
        self.survey
            .bump_if(Count::NestedClips, !self.clips.is_empty());
        self.scene.push_clip(rect);
        self.clips.push(rect);
    }

    fn pop_clip(&mut self) {
        if self.clips.pop().is_some() {
            self.scene.pop_clip();
        }
    }

    fn new_layer(&mut self) {
        self.survey.bump(Count::Layers);
        self.scene.new_layer();
    }

    fn atlases(&mut self) -> ReferenceAtlases {
        let side = ATLAS_SIDE_PX;
        let texels = (side * side) as usize;
        let grey: Vec<u8> = (0..texels).map(|_| self.rng.byte()).collect();
        let color: Vec<u8> = (0..4 * texels).map(|_| self.rng.byte()).collect();
        let mut uploads = vec![TextureUpload::Resize(side)];
        if self.color_atlas {
            uploads.push(TextureUpload::ColorResize(side));
        }
        uploads.push(TextureUpload::region(Atlas::Grey, 0, 0, side, side, grey));
        uploads.push(TextureUpload::region(Atlas::Color, 0, 0, side, side, color));
        let mut atlases = ReferenceAtlases::new();
        atlases.apply(&uploads);
        atlases
    }
}

/// In the order of the instance arrays.
fn kept_darkens(scene: &Scene) -> Vec<u8> {
    let mut darkens: Vec<u8> = scene.shadows.iter().map(|c| c.darken).collect();
    darkens.extend(scene.quads.iter().map(|c| c.darken));
    darkens.extend(scene.lines.iter().map(|c| c.darken));
    darkens.extend(scene.glyphs.iter().map(|c| c.darken));
    darkens.extend(scene.color_glyphs.iter().map(|c| c.darken));
    darkens
}

fn whole_surface() -> Rect {
    Rect {
        x: 0.0,
        y: 0.0,
        w: SURFACE.w as f32,
        h: SURFACE.h as f32,
    }
}

/// A picture of a filled slot, the empty slot after them or a slot past the bound. Its source is
/// sometimes past the texture's edge, and it is drawn 1:1 once in four.
fn random_picture(rng: &mut SplitMix64) -> Picture {
    let slot = match rng.below(12) {
        0 => MAX_PICTURE_TEXTURES,
        n => (n as u32) % (PICTURE_SIZES.len() as u32 + 1),
    };
    let [w, h] = PICTURE_SIZES
        .get(slot as usize)
        .map_or([4.0, 4.0], |size| size.map(|n| n as f32));
    let uv = if rng.one_in(8) {
        rect_between(rng, [-1.0, -1.0], [w + 1.0, h + 1.0])
    } else {
        let (x, y) = (rng.between(0.0, w * 0.75), rng.between(0.0, h * 0.75));
        Rect {
            x,
            y,
            w: rng.between(0.25, w - x),
            h: rng.between(0.25, h - y),
        }
    };
    let uv = if rng.one_in(4) { whole_texels(uv) } else { uv };
    let (x, y) = (picture_coord(rng), picture_coord(rng));
    let size = if rng.one_in(4) {
        [uv.w, uv.h]
    } else {
        [picture_extent(rng), picture_extent(rng)]
    };
    let radius = |rng: &mut SplitMix64| match rng.below(3) {
        0 => 0.0,
        _ => {
            let r = rng.between(0.0, 12.0);
            odd_picture_value(rng, r)
        }
    };
    Picture {
        bounds: Rect {
            x,
            y,
            w: size[0],
            h: size[1],
        },
        uv,
        radii: [radius(rng), radius(rng), radius(rng), radius(rng)],
        opacity: if rng.one_in(2) { 255 } else { rng.byte() },
        texture: TextureSlot::new(slot),
        generation: 1,
        opaque: false,
        secret: false,
    }
}

/// A rectangle with its corners between `low` and `high`, either way round.
fn rect_between(rng: &mut SplitMix64, low: [f32; 2], high: [f32; 2]) -> Rect {
    let x = rng.between(low[0], high[0]);
    let y = rng.between(low[1], high[1]);
    Rect {
        x,
        y,
        w: rng.between(low[0], high[0]) - x,
        h: rng.between(low[1], high[1]) - y,
    }
}

/// `r` on whole texels, at least one a side.
fn whole_texels(r: Rect) -> Rect {
    Rect {
        x: r.x.floor(),
        y: r.y.floor(),
        w: r.w.round().max(1.0),
        h: r.h.round().max(1.0),
    }
}

/// A whole pixel, a quarter pixel or any fraction, on and around the surface.
fn picture_coord(rng: &mut SplitMix64) -> f32 {
    let v = rng.between(-8.0, 70.0);
    let v = match rng.below(3) {
        0 => v.round(),
        1 => (v * 4.0).round() / 4.0,
        _ => v,
    };
    odd_picture_value(rng, v)
}

/// Mostly a few to a few dozen px, sometimes under a pixel or negative.
fn picture_extent(rng: &mut SplitMix64) -> f32 {
    let v = match rng.below(12) {
        0 => -rng.between(0.5, 20.0),
        1 => rng.between(0.05, 1.5),
        _ => rng.between(1.0, 40.0),
    };
    odd_picture_value(rng, v)
}

/// `v`, or once in `ODD_ONE_IN` NaN or an infinity.
fn odd_picture_value(rng: &mut SplitMix64, v: f32) -> f32 {
    if !rng.one_in(ODD_ONE_IN) {
        return v;
    }
    [f32::NAN, f32::INFINITY, f32::NEG_INFINITY][rng.below(3) as usize]
}

/// The texels are premultiplied, but one slot in four has any bytes, as a broken decoder could
/// give.
fn picture_textures(rng: &mut SplitMix64) -> Vec<TextureUpload> {
    let mut uploads = Vec::with_capacity(PICTURE_SIZES.len());
    for (slot, [width, height]) in PICTURE_SIZES.into_iter().enumerate() {
        let any_bytes = rng.one_in(4);
        let texels = (width * height) as usize;
        let mut pixels = Vec::with_capacity(4 * texels);
        for _ in 0..texels {
            pixels.extend(random_texel(rng, any_bytes));
        }
        uploads.push(TextureUpload::Picture(PictureUpload::Create {
            slot: TextureSlot::new(slot as u32),
            width,
            height,
            opaque: false,
            pixels,
        }));
    }
    uploads
}

fn random_texel(rng: &mut SplitMix64, any_bytes: bool) -> [u8; 4] {
    if any_bytes {
        return [rng.byte(), rng.byte(), rng.byte(), rng.byte()];
    }
    let alpha = match rng.below(4) {
        0 => 0,
        1 | 2 => 255,
        _ => rng.byte(),
    };
    let channel =
        |rng: &mut SplitMix64| (u16::from(rng.byte()) * u16::from(alpha)).div_ceil(255) as u8;
    [channel(rng), channel(rng), channel(rng), alpha]
}
