//! Random frames through a painter, over atlases so small that they are full all the time, with
//! letters that cost much and colour glyphs. `framebind-core`'s random test does the same through
//! an `App`.

use std::collections::BTreeMap;

use super::*;

/// xorshift64: a seed gives the same frames on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % n
    }
}

/// A text on screen: what it says, its size, where it is, and what became of it.
struct Text {
    words: String,
    px: f32,
    at: (f32, f32),
    turn: TextTurn,
}

/// A painter and what it draws.
struct Run {
    p: TextPainter,
    texts: Vec<Text>,
    draws: FirstDraws,
}

/// About as many letters as fit side by side in the atlas.
const ROW: usize = 16;

/// Where each glyph is, and whether it is a colour glyph.
type Picture = BTreeMap<([u32; 4], bool), usize>;

impl Run {
    fn frame(&mut self) -> Picture {
        let mut scene = Scene::default();
        self.p.begin_frame(self.draws);
        let generation = self.p.atlas_generation();
        let is_full = |atlas: &GlyphAtlas| atlas.size() == atlas.max_size();
        let packs_first = self.draws != FirstDraws::All
            && is_full(self.p.atlas())
            && self.p.color_atlas().is_some_and(is_full);
        self.draw(&mut scene);
        if self.p.atlas_generation() != generation {
            assert!(
                !packs_first,
                "atlases of the largest side move nothing in a frame"
            );
            scene.clear();
            let before = self.p.atlas_generation();
            self.draw(&mut scene);
            assert_eq!(self.p.atlas_generation(), before, "the second scene stands");
        }
        self.p.take_uploads();
        let [frame_last, turn_last] = self.p.frame_work.before_last;
        assert!(self.draws == FirstDraws::All || frame_last < WINDOW_GLYPH_WORK);
        assert!(self.draws != FirstDraws::Frame || frame_last < FRAME_GLYPH_WORK);
        assert!(turn_last < TURN_GLYPH_WORK);
        let all = testing::instances(&scene);
        let grey = all.glyphs.iter().map(|g| (g.bounds, false));
        let color = all.color_glyphs.iter().map(|g| (g.bounds, true));
        let mut picture = Picture::new();
        for (bounds, is_color) in grey.chain(color) {
            *picture
                .entry((bounds.map(f32::to_bits), is_color))
                .or_insert(0) += 1;
        }
        picture
    }

    fn draw(&mut self, scene: &mut Scene) {
        for text in &mut self.texts {
            let style = TextStyle::new(text.px);
            let layout = self.p.layout(&text.words, &style, Some(400.0));
            self.p
                .draw_text_layout(scene, &layout, text.at, 1.0, INK, &mut text.turn);
        }
    }

    /// Frames until none is owed: the last picture, and how many there were.
    fn rest(&mut self) -> (Picture, usize) {
        for count in 1..2_000 {
            let picture = self.frame();
            if !self.p.owes_glyphs() {
                return (picture, count);
            }
        }
        panic!("the frames end");
    }

    /// What a painter without a bound has at last, which tries again what found no room.
    fn settle(&mut self) -> Picture {
        self.draws = FirstDraws::All;
        for _ in 0..2 * room::UNPACKABLE_RETRY_FRAMES {
            self.frame();
        }
        self.frame()
    }
}

fn missing(all: &Picture, some: &Picture) -> usize {
    let lack = |(at, count): (_, &usize)| count.saturating_sub(*some.get(at).unwrap_or(&0));
    all.iter().map(lack).sum()
}

/// 90 kanji of which each costs about an eighth of a frame's budget, or is a bitmap in colour.
fn costly_font(letters: &str) -> Vec<u8> {
    let plain = font();
    let glyph = |c: char| glyph_of(&plain, c).expect("the font has it");
    let outline = zigzag(1_000, 1, 1_000, 1_000);
    let (outlines, bitmaps): (Vec<_>, Vec<_>) =
        letters.chars().enumerate().partition(|(i, _)| i % 3 > 0);
    let outlines: Vec<(u16, &[u8])> = outlines
        .iter()
        .map(|(_, c)| (glyph(*c), &outline[..]))
        .collect();
    let png = png_rgba(32, 32, &[200; 32 * 32 * 4]);
    let mut bitmaps: Vec<u16> = bitmaps.iter().map(|(_, c)| glyph(*c)).collect();
    bitmaps.sort_unstable();
    let bitmaps: Vec<_> = bitmaps
        .iter()
        .map(|g| CbdtGlyph::of(*g, &png, 0, 28))
        .collect();
    with_cbdt(&with_glyphs(&full_bytes(), &outlines), 32, &bitmaps)
}

/// The frames of `seed` with the bound and without one, and what is missing when they stop.
fn check(seed: u64, letters: &[char], font: &[u8]) {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut steps: Vec<[usize; 5]> = (0..3 + random.below(12))
        .map(|_| [8, 3, 90, 60, 9].map(|n| random.below(n)))
        .collect();
    // The last thing to happen is a new text, with no frame after it.
    steps.push([
        0,
        random.below(3),
        random.below(90),
        20 + random.below(50),
        0,
    ]);
    let run = |draws, sides: (u32, u32)| {
        let mut p = TextPainter::with_atlas(
            Font::from_bytes(font.to_vec(), 0).expect("loads"),
            64,
            sides.0,
        );
        p.color_atlas_sizes = (64, sides.1);
        let texts = [(24.0, 0.0), (24.0, 400.0), (20.0, 800.0)].map(|(px, y)| Text {
            words: letters[..12].iter().collect(),
            px,
            at: (4.0, y + 4.0),
            turn: TextTurn::default(),
        });
        let texts = texts.into();
        Run { p, texts, draws }
    };
    let play = |run: &mut Run| {
        run.frame();
        let draws = run.draws;
        for &[what, which, from, count, frames] in &steps {
            let text = &mut run.texts[which];
            match what {
                0..=3 => {
                    let some = letters.iter().cycle().skip(from).take(count);
                    text.words = some.collect();
                }
                4 | 5 => text.at.0 += 0.3 * count as f32,
                6 => text.px = 16.0 + from as f32 / 6.0,
                _ if frames == 8 => run.p.wipe(),
                _ if draws == FirstDraws::Frame => run.draws = FirstDraws::Window,
                _ => {}
            }
            for _ in 0..frames.saturating_sub(3) {
                run.frame();
                run.draws = draws;
            }
            run.draws = draws;
        }
    };
    // About 90 letters of 24 px, and 25 in colour.
    let mut bounded = run(FirstDraws::Frame, (256, 128));
    play(&mut bounded);
    let (shown, count) = bounded.rest();
    assert_eq!(
        bounded.frame(),
        shown,
        "seed {seed}: a frame more changes nothing"
    );
    assert!(!bounded.p.owes_glyphs(), "seed {seed}");
    let mut whole = run(FirstDraws::All, (256, 128));
    play(&mut whole);
    let at_rest = whole.frame();
    let mut alone = run(FirstDraws::All, (2_048, 1_024));
    play(&mut alone);
    let complete = alone.settle();
    let lost = missing(&complete, &shown);
    let without = missing(&complete, &at_rest);
    let short = missing(&complete, &whole.settle());
    println!(
        "seed {seed}: {count} frames, {lost} missing, {without} without a bound, {short} settled"
    );
    // What is missing has no room: a painter without a bound tries every letter again here.
    let had_room = missing(&bounded.settle(), &shown);
    assert_eq!(had_room, 0, "seed {seed}: letters that had room");
    // A page that fits is all there. Where not all of it does, the letters that came first have the
    // room, and those are not the same ones in both runs. An atlas that is nearly full, or in which
    // three letters of the largest size fit side by side, holds a few more or less with the order.
    let color = bounded.p.color_atlas().map_or(0.0, GlyphAtlas::taken_share);
    let is_nearly_full = bounded.p.atlas().taken_share().max(color) > 0.5;
    let most = if is_nearly_full { ROW } else { 0 };
    assert!(short > 0 || lost <= most, "seed {seed}: {lost} missing");
}

fn check_all(seeds: std::ops::RangeInclusive<u64>) {
    let letters = kanji(90);
    let font = costly_font(&letters);
    let letters: Vec<char> = letters.chars().collect();
    for seed in seeds {
        check(seed, &letters, &font);
    }
}

#[test]
fn random_frames_end_with_all_that_fits() {
    check_all(1..=12);
}

/// `FIRST_DRAW_SEEDS=5000 cargo test -p framebind-text --release --lib many_random -- --ignored`.
#[test]
#[ignore = "minutes of the test above: run in release"]
fn many_random_frames_end_with_all_that_fits() {
    let count = std::env::var("FIRST_DRAW_SEEDS").ok();
    let count = count.and_then(|count| count.parse().ok());
    check_all(1..=count.unwrap_or(1_000));
}
