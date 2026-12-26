//! Seeded random scenes for the reference renderer: a splitmix64 generator and a scene
//! generator that covers what the scene set does not hold (fractional and negative sizes,
//! radii past half a side, negative and transparent borders, translucent fills, nested clips,
//! every kind overlapping, and NaN and infinite values at a low rate).
//!
//! A scene is a function of its seed: the same seed draws the same numbers in the same order
//! whether the scene is told the clear colour or not, so the two builds differ only in the
//! rule. A scene can also darken some of its primitives ([`Darkening::Mixed`]): the darken
//! comes from a second generator seeded from the seed, so the primitives are the plain scene's
//! and only their darken differs. A scene can also hold pictures between its primitives
//! ([`generate_pictured`]): they come from a third generator, so the other primitives are the
//! darkened scene's. Test code: the reference is not compiled into a release build.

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

/// The surface every fuzz scene is drawn on, in px. Small, so a run of thousands is short.
pub(crate) const SURFACE: Size = Size { w: 64, h: 64 };

/// The side of both glyph atlases, in texels.
const ATLAS_SIDE_PX: u32 = 8;

/// The most clips a scene nests.
const MAX_NESTED_CLIPS: usize = 3;

/// One in this many generated numbers is NaN or infinite.
const ODD_ONE_IN: u64 = 300;

/// Mixed into a seed to seed the generator of the darken, so its numbers are not the scene's.
const DARKEN_SEED_MASK: u64 = 0x6461_726b_6e65_7373;

/// Mixed into a seed to seed the generator of the pictures, so its numbers are not the scene's.
const PICTURE_SEED_MASK: u64 = 0x7069_6374_7572_6573;

/// The width and height in texels of the picture slots a pictured scene fills, slot 0 first. A
/// picture of the next slot finds no texture and draws nothing.
pub(crate) const PICTURE_SIZES: [[u32; 2]; 3] = [[6, 4], [3, 7], [1, 1]];

/// splitmix64 (Steele, Lea and Flood, 2014), which is also how `java.util.SplittableRandom`
/// mixes: a counter stepped by the golden-ratio constant, then mixed. Every seed, even 0 and
/// consecutive ones, starts a different sequence.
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

    /// A number in `0..n`. The bias of the remainder (below 2^-40 for the small `n` used
    /// here) does not matter for tests.
    fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }

    /// True once in `n` calls.
    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }

    /// A number in `[0, 1)` with 24 bits.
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

/// Declares [`Count`] and the list of every variant, so a count is named once.
macro_rules! counts {
    ($($name:ident),* $(,)?) => {
        /// What the generator counts, so a test can show the run reaches each case it claims.
        #[derive(Clone, Copy, Debug)]
        pub(crate) enum Count {
            $($name),*
        }

        impl Count {
            /// Every count, in declaration order.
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
    // Scenes where overlapping kinds forced more layers than the generator asked for.
    OverlapLayers,
    // The counts below are of the darkened scenes ([`Darkening::Mixed`]) and stay last:
    // `PLAIN_COUNTS` is where they start, and a plain scene's signature hashes none of them.
    // Kept primitives pushed under a darken above 0, by kind.
    DarkenedShadows,
    DarkenedQuads,
    DarkenedClearColouredQuads,
    DarkenedLines,
    DarkenedGlyphs,
    DarkenedColorGlyphs,
    // Kept primitives pushed under the full darken (255 steps), of any kind.
    FullDarken,
    // Scenes that hold darkened and undarkened primitives both.
    MixedDarken,
);

/// How many counts a plain scene fills: the ones before `DarkenedShadows`.
const PLAIN_COUNTS: usize = Count::DarkenedShadows as usize;

/// Whether a generated scene darkens primitives with `Scene::set_darken`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Darkening {
    /// Never: the scene the generator drew before darkening existed, which the kept seeds name.
    /// Its colour atlas has no texture, as it had none then, so its colour glyphs draw nothing.
    Off,
    /// Half of the scenes darken, switching the darken between pushes so darkened and plain
    /// primitives of every kind mix; the others are the plain scene. The colour atlas has a
    /// texture, so colour glyphs draw and a darken can show on them.
    Mixed,
}

/// How often each [`Count`] happened.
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

/// A generated scene with what draws it.
pub(crate) struct Case {
    pub(crate) scene: Scene,
    /// The colour the surface is cleared to.
    pub(crate) clear: Rgba,
    pub(crate) atlases: ReferenceAtlases,
    pub(crate) survey: Survey,
}

impl Case {
    /// The scene drawn on [`SURFACE`].
    pub(crate) fn render(&self) -> Image {
        render(&self.scene, self.clear, SURFACE, &self.atlases).image
    }

    /// The scene drawn on [`SURFACE`] with each quad, shadow and glyph cut to its snapped clip
    /// and no clip test for them, and a line with no clip test only when it lies inside its clip.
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

    /// The scene drawn on [`SURFACE`] from the packer's split frame in `ordering`.
    pub(super) fn render_ordered(&self, ordering: FrameOrdering) -> Ordered {
        render_ordered(&self.scene, self.clear, SURFACE, &self.atlases, ordering)
    }

    /// FNV-1a of the clear colour, every instance's bytes and every batch: two scenes with
    /// the same fingerprint were built from the same pushes.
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
    /// Every position, size, radius, blur and source rectangle the scene kept, in order.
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

    /// The darken counts and every kept primitive's darken byte, appended only when some
    /// primitive is darkened: a plain scene hashes as it did before darkening existed.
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

    /// FNV-1a of what the generator drew and what the scene kept, with nothing that depends on
    /// the platform's maths (no colour in linear light): the clear colour, every count of the
    /// survey, the instance counts, the geometry and the batches. Recorded beside a kept seed, so a change
    /// of the generator, which draws another scene for the seed, fails loudly. Take it from the
    /// scene that is not told the clear colour, so a change of the rule leaves it alone.
    pub(crate) fn signature(&self) -> u64 {
        let mut bytes = vec![self.clear.0, self.clear.1, self.clear.2, self.clear.3];
        for n in &self.survey.0[..PLAIN_COUNTS] {
            bytes.extend(n.to_le_bytes());
        }
        self.extend_with_darkening(&mut bytes);
        // The generator draws no picture or glass, so their counts, always 0, are left out.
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

/// The plain scene of `seed`; `tell_clear` tells it the clear colour first, so the clear-colour
/// rule runs. The two builds draw the same numbers.
pub(crate) fn generate(seed: u64, tell_clear: bool) -> Case {
    generate_with(seed, tell_clear, Darkening::Off)
}

/// The scene of `seed` with the darkening of `darkening`. Its primitives are the plain scene's
/// whatever `darkening` is: the darken is drawn from a generator of its own.
pub(crate) fn generate_with(seed: u64, tell_clear: bool, darkening: Darkening) -> Case {
    generate_case(seed, tell_clear, darkening, None)
}

/// The darkened scene of `seed` ([`Darkening::Mixed`]) with pictures pushed between its
/// primitives, and the textures of the slots of [`PICTURE_SIZES`] in its atlases, drawn in form U
/// for an even seed and in form S for an odd one. Its other
/// primitives are those of the scene without pictures: the pictures and their texels are drawn
/// from a generator of their own. A picture may draw from a slot with no texture, from past the
/// slot bound, past its texture's edge, or with values that are not finite.
pub(crate) fn generate_pictured(seed: u64, tell_clear: bool) -> Case {
    let pictures = SplitMix64::new(seed ^ PICTURE_SEED_MASK);
    generate_case(seed, tell_clear, Darkening::Mixed, Some(pictures))
}

/// The scene of `seed` with the darkening of `darkening`, and with pictures drawn from `pictures`
/// when it is given.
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
        // Odd seeds draw form S, so both colour forms go through the run.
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

/// What the scenes of `seeds` hold, summed.
pub(crate) fn survey(seeds: Range<u64>) -> Survey {
    let mut total = Survey::default();
    for seed in seeds {
        total.add(&generate_with(seed, true, Darkening::Mixed).survey);
    }
    total
}

/// A seed kept in `seeds.txt` with the signature of its scene when it was kept.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct KeptSeed {
    pub(crate) seed: u64,
    pub(crate) signature: u64,
}

/// The seeds in `text`, one per line: the seed in decimal digits, the date as `YYYY-MM-DD`,
/// the signature as 16 lower-case hex digits, then what it found. Blank lines and lines
/// starting with `#` are skipped.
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

/// Runs `check` for the seeds `0..count` on `threads` threads, seed `n` on thread
/// `n % threads`, and returns the sum of its `Ok(true)` answers. When a check fails, the
/// failure of the lowest failing seed is returned, whatever the threads' timing: each thread
/// goes up its own seeds and stops at its first failure, and no thread passes the lowest
/// failure found so far. A check that panics counts as a failure of its seed.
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

/// `check(seed)`, with a panic turned into a failure that names the seed.
fn checked<F: Fn(u64) -> Result<bool, String>>(check: &F, seed: u64) -> Result<bool, String> {
    catch_unwind(AssertUnwindSafe(|| check(seed)))
        .unwrap_or_else(|_| Err(format!("seed {seed}: the check panicked; run it alone")))
}

struct Generator {
    rng: SplitMix64,
    survey: Survey,
    scene: Scene,
    clear: Rgba,
    /// The clips pushed and still open, the innermost last: a background may fill it.
    clips: Vec<Rect>,
    /// Draws the darken, apart from `rng`, so darkening a scene leaves its primitives alone.
    darken_rng: SplitMix64,
    /// Whether this scene calls `set_darken` at all.
    darkens: bool,
    /// Whether the colour atlas gets a texture; without one a colour glyph draws nothing.
    color_atlas: bool,
    /// Draws the pictures and their texels, apart from `rng`; `None` in a scene with no picture.
    pictures: Option<SplitMix64>,
}

impl Generator {
    fn fill_scene(&mut self) {
        // As an app does: most scenes start with a background in the clear colour.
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

    /// In a pictured scene, once in two steps: pushes a picture.
    fn maybe_push_picture(&mut self) {
        let Some(rng) = self.pictures.as_mut() else {
            return;
        };
        if rng.one_in(2) {
            let picture = random_picture(rng);
            self.scene.push_picture(picture);
        }
    }

    /// In a darkening scene, once in two steps: sets another darken, which the primitives
    /// pushed next are stored with, so darkened and plain ones mix in a scene.
    fn maybe_change_darken(&mut self) {
        if self.darkens && self.darken_rng.one_in(2) {
            let darken = self.darken_value();
            self.scene.set_darken(darken);
        }
    }

    /// A darken that matters: none, the full darken, a mid value, an exact step of 1/255, a
    /// value a quarter step either side of the edge between two steps (they round to
    /// neighbouring bytes), and now and then one past the range or NaN, which `set_darken`
    /// takes as 1 and 0.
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

    /// What the scene kept under a darken, by kind, and whether darkened and plain primitives
    /// mix in it.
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

    /// A layer starts where a batch's kind is not after the one before it: the kinds of a
    /// layer draw in order. More such starts than layers the generator asked for means a
    /// primitive overlapping an earlier one of a later kind started a layer of its own.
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

    // Numbers.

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

    /// A position: a whole pixel, a quarter pixel, or any fraction, on and around the surface.
    fn coord(&mut self) -> f32 {
        let v = self.rng.between(-16.0, 80.0);
        let v = match self.rng.below(3) {
            0 => v.round(),
            1 => (v * 4.0).round() / 4.0,
            _ => v,
        };
        self.odd(v)
    }

    /// A length: mostly a few to a few dozen px, sometimes tiny, huge or negative.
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

    // Primitives.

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

    /// A quad in the clear colour: what an app paints as a page background, usually over the
    /// surface or the clip, with no border, a transparent one, or a visible or negative one.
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

    /// A source rectangle in atlas texels, partly past the atlas now and then.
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

    // Clips and layers.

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

    /// Both atlases with an 8-texel side and random bytes in every texel.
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

/// The darken of every kept primitive, shadows first, in the order of the instance arrays.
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

/// A picture drawn from `rng`: of one of the filled slots, the empty one after them, or now and
/// then one past the slot bound; most often a source rectangle inside its texture, sometimes past
/// its edge; drawn 1:1 (the nearest sampler) once in four, else scaled; with or without corner
/// radii and a fade; and a value that is not finite once in `ODD_ONE_IN`.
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

/// `r` with its corners on whole texels, keeping at least one texel a side.
fn whole_texels(r: Rect) -> Rect {
    Rect {
        x: r.x.floor(),
        y: r.y.floor(),
        w: r.w.round().max(1.0),
        h: r.h.round().max(1.0),
    }
}

/// A picture's position: a whole pixel, a quarter pixel or any fraction, on and around the surface.
fn picture_coord(rng: &mut SplitMix64) -> f32 {
    let v = rng.between(-8.0, 70.0);
    let v = match rng.below(3) {
        0 => v.round(),
        1 => (v * 4.0).round() / 4.0,
        _ => v,
    };
    odd_picture_value(rng, v)
}

/// A picture's side: mostly a few to a few dozen px, sometimes under a pixel or negative.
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

/// A create of each slot of [`PICTURE_SIZES`], with texels drawn from `rng`: premultiplied
/// (no channel above its alpha), most alphas 0 or 255, except once in four a slot of any bytes,
/// as a broken decoder could give.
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

/// One texel: four random bytes when `any_bytes`, else a premultiplied encoded texel.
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
