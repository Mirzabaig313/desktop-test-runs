//! Fonts whose one colour glyph makes the painter do as much as it can.

use super::*;
use crate::raster::tests::with_glyphs;
use crate::raster::work::Work;
use crate::test_support::{colr_table, cpal_table, latin_bytes, latin_num_glyphs, with_table};

/// What a hostile glyph is made of: its paint, `n` times over, and the outlines it names.
pub(super) struct Hostile {
    what: &'static str,
    /// "O" and "I", as `glyf` glyphs.
    outlines: [Vec<u8>; 2],
    paint: Paint,
    /// The box of the glyph in font units; without one the bounds pass finds it.
    clip_box: Option<[i16; 4]>,
}

/// What is repeated.
enum Paint {
    /// A paint of version 1, with the paints it holds.
    Graph(Vec<u8>),
    /// A version 0 layer: "O", given to every glyph, so that the layers' glyphs differ.
    Layers,
}

impl Hostile {
    /// A paint graph that fills "O", as large as the em, with `color`.
    pub(super) fn em(what: &'static str, color: &[u8]) -> Self {
        let em = || square(0, 0, 1000, 1000);
        Hostile {
            what,
            outlines: [em(), em()],
            paint: Paint::Graph(over('O', color)),
            clip_box: None,
        }
    }

    /// The same with the em as the glyph's box.
    pub(super) fn boxed(self) -> Self {
        Hostile {
            clip_box: Some([0, 0, 1000, 1000]),
            ..self
        }
    }

    /// The font whose "H" paints it `n` times: from its version 1 graph, or its version 0 layers.
    pub(super) fn font(&self, n: usize) -> Model {
        self.font_over(&latin_bytes(), n)
    }

    /// [`Hostile::font`] made from `base`, a font of the Latin fixture's glyphs.
    pub(super) fn font_over(&self, base: &[u8], n: usize) -> Model {
        let [o, i] = &self.outlines;
        let colr = match &self.paint {
            Paint::Graph(paint) => graph(paint, n, self.clip_box),
            Paint::Layers => {
                let layers: Vec<_> = (0..latin_num_glyphs()).cycle().take(n).collect();
                let layers: Vec<_> = layers.into_iter().map(|g| (g, 0)).collect();
                colr_table(0, &[(latin_glyph('H'), &layers)])
            }
        };
        let outlines: Vec<_> = match self.paint {
            Paint::Graph(_) => vec![(latin_glyph('O'), &o[..]), (latin_glyph('I'), &i[..])],
            Paint::Layers => (0..latin_num_glyphs()).map(|g| (g, &o[..])).collect(),
        };
        let base = with_glyphs(base, &outlines);
        let base = with_table(&base, b"CPAL", &cpal_table(&[INK]));
        model(&with_table(&base, b"COLR", &colr))
    }

    /// Whether the glyph has no more paints than one may have.
    fn is_walked(&self, n: usize) -> bool {
        let root = match self.paint {
            Paint::Graph(_) => Root::Graph,
            Paint::Layers => Root::Layers,
        };
        let font = self.font(n);
        visits(colr_bytes(&font).expect("COLR"), latin_glyph('H'), root).is_some()
    }

    fn records(&self) -> Records {
        match self.paint {
            Paint::Graph(_) => Records::Graph,
            Paint::Layers => Records::Layers,
        }
    }
}

/// A colour that is neither solid nor clear, so that no channel is 0 or 1.
const INK: [u8; 4] = [200, 120, 40, 128];

/// A `COLR` table of version 1 whose "H" is `paint` `n` times over, as layers, each moved to a place
/// of its own: an outline drawn twice in one place is drawn once.
fn graph(paint: &[u8], n: usize, clip_box: Option<[i16; 4]>) -> Vec<u8> {
    const MOST: usize = 255;
    let runs = n.div_ceil(MOST);
    // The paints: the root (a run of the runs), the runs, a PaintTranslate for each time, then the
    // paint itself. The layers: one for each run, then one for each time.
    let run = |n: usize, first: usize| {
        let mut p = vec![1, n as u8];
        p.extend((first as u32).to_be_bytes());
        p
    };
    let (run_bytes, moved_bytes) = (6, 8);
    let moved_at = run_bytes * (1 + runs);
    let mut paints = run(runs, 0);
    for first in (0..n).step_by(MOST) {
        paints.extend(run(MOST.min(n - first), runs + first));
    }
    for i in 0..n {
        paints.push(14);
        paints.extend(&((moved_bytes * (n - i)) as u32).to_be_bytes()[1..]);
        paints.extend(
            [(i % 64) as i16, (i / 64) as i16]
                .map(i16::to_be_bytes)
                .concat(),
        );
    }
    paints.extend(paint);
    let runs_at = (1..=runs).map(|k| run_bytes * k);
    let layers_at = runs_at.chain((0..n).map(|i| moved_at + moved_bytes * i));
    let base_list = 34u32;
    let layer_list = base_list + 10;
    let clip_list = layer_list + 4 + 4 * (runs + n) as u32;
    let clip_bytes = clip_box.map_or(Vec::new(), |sides| {
        // Format 1, one record: from "H" to "H", its box 12 bytes in; the box, of format 1.
        let mut c = vec![1, 0, 0, 0, 1];
        c.extend(latin_glyph('H').to_be_bytes());
        c.extend(latin_glyph('H').to_be_bytes());
        c.extend([0, 0, 12, 1]);
        c.extend(sides.iter().flat_map(|v| v.to_be_bytes()));
        c
    });
    let paints_at = clip_list + clip_bytes.len() as u32;
    let mut t = vec![0, 1];
    t.extend([0; 12]);
    t.extend(base_list.to_be_bytes());
    t.extend(layer_list.to_be_bytes());
    t.extend(clip_box.map_or(0, |_| clip_list).to_be_bytes());
    t.extend([0; 8]);
    t.extend(1u32.to_be_bytes());
    t.extend(latin_glyph('H').to_be_bytes());
    t.extend((paints_at - base_list).to_be_bytes());
    t.extend(((runs + n) as u32).to_be_bytes());
    for at in layers_at {
        t.extend((paints_at - layer_list + at as u32).to_be_bytes());
    }
    t.extend(clip_bytes);
    t.extend(paints);
    t
}

/// A `glyf` glyph of one contour through `points`, every second one off the curve when `curved`.
fn contour(points: &[(i16, i16)], curved: bool) -> Vec<u8> {
    let side = |low: bool, of: fn(&(i16, i16)) -> i16| {
        let values = points.iter().map(of);
        if low { values.min() } else { values.max() }.expect("a point")
    };
    let mut g = Vec::new();
    let sides = [
        side(true, |p| p.0),
        side(true, |p| p.1),
        side(false, |p| p.0),
        side(false, |p| p.1),
    ];
    for v in [1].into_iter().chain(sides) {
        g.extend(v.to_be_bytes());
    }
    g.extend((points.len() as u16 - 1).to_be_bytes());
    g.extend([0, 0]);
    g.extend((0..points.len()).map(|i| u8::from(!curved || i % 2 == 0)));
    for of in [|p: &(i16, i16)| p.0, |p: &(i16, i16)| p.1] {
        let mut at = 0;
        for p in points {
            g.extend((of(p) - at).to_be_bytes());
            at = of(p);
        }
    }
    g
}

fn square(left: i16, bottom: i16, right: i16, top: i16) -> Vec<u8> {
    contour(
        &[(left, bottom), (right, bottom), (right, top), (left, top)],
        false,
    )
}

/// `n` points that go up and down the em, from its left side to its right one.
fn zigzag(n: i16, curved: bool) -> Vec<u8> {
    let x = |i: i16| (i32::from(i) * 1000 / i32::from(n)) as i16;
    let points: Vec<_> = (0..n).map(|i| (x(i), i % 2 * 1000)).collect();
    contour(&points, curved)
}

/// PaintGlyph of `c` over `child`.
fn over(c: char, child: &[u8]) -> Vec<u8> {
    let mut p = vec![10, 0, 0, 6];
    p.extend(latin_glyph(c).to_be_bytes());
    p.extend(child);
    p
}

/// PaintComposite of `source` onto `backdrop` in `mode`.
fn composite(source: &[u8], mode: CompositeMode, backdrop: &[u8]) -> Vec<u8> {
    let mut p = vec![32, 0, 0, 8, mode as u8];
    p.extend(&(8 + source.len() as u32).to_be_bytes()[1..]);
    p.extend(source);
    p.extend(backdrop);
    p
}

/// PaintTransform that makes `child` `by` times as large.
fn enlarged(by: i32, child: &[u8]) -> Vec<u8> {
    let mut p = vec![12, 0, 0, 7, 0, 0, 0];
    p[4..].copy_from_slice(&(7 + child.len() as u32).to_be_bytes()[1..]);
    p.extend(child);
    for v in [by, 0, 0, by, 0, 0] {
        p.extend((v << 16).to_be_bytes());
    }
    p
}

/// A gradient of `format` with `stops` stops over the first part of its color line, repeated.
fn gradient(format: u8, fields: &[i16], extend: u8, stops: u16) -> Vec<u8> {
    let mut p = vec![format, 0, 0, 4 + 2 * fields.len() as u8];
    p.extend(fields.iter().flat_map(|f| f.to_be_bytes()));
    p.push(extend);
    p.extend(stops.to_be_bytes());
    for i in 0..stops {
        let at = u32::from(i) * 0x4000 / u32::from(stops.max(2) - 1);
        p.extend((at as i16).to_be_bytes());
        p.extend([0, 0]);
        p.extend((0x4000 - i as i16 % 0x2000).to_be_bytes());
    }
    p
}

const REPEAT: u8 = 1;
const REFLECT: u8 = 2;

fn sweep(stops: u16) -> Vec<u8> {
    // Around a point off the middle, over 400 degrees.
    gradient(8, &[417, 533, -0x2000, 0x3000], REFLECT, stops)
}

fn radial(stops: u16) -> Vec<u8> {
    gradient(6, &[400, 500, 0, 560, 500, 170], REFLECT, stops)
}

pub(super) fn linear(stops: u16) -> Vec<u8> {
    gradient(4, &[100, 100, 220, 170, 90, 260], REPEAT, stops)
}

/// Every way to make a colour glyph cost much at `px`.
fn hostiles(px: f32) -> Vec<Hostile> {
    // A box far past the em: 300 px a side.
    let vast = (300_000.0 / px).max(1_000.0) as i16;
    let em = || square(0, 0, 1000, 1000);
    let graph = |what, outline: Vec<u8>, paint: Vec<u8>| Hostile {
        what,
        outlines: [outline, em()],
        paint: Paint::Graph(paint),
        clip_box: None,
    };
    let solid = || over('O', &SOLID);
    let blend = |mode| over('I', &composite(&SOLID, mode, &SOLID));
    let mut all = vec![
        graph("solid clips", em(), solid()),
        graph("clips of 40 lines", zigzag(40, false), solid()),
        graph("clips of 400 lines", zigzag(400, false), solid()),
        graph("clips of 8,000 lines", zigzag(8_000, false), solid()),
        graph("clips of 4,000 curves", zigzag(8_000, true), solid()),
        graph("tiny clips", square(500, 500, 530, 530), solid()).boxed(),
        graph("clips a pixel wide", square(500, 0, 501, 1000), solid()).boxed(),
        graph("clips a pixel high", square(0, 500, 1000, 501), solid()).boxed(),
        graph("clips within a clip", em(), over('I', &solid())),
        // Most of what they are drawn as lies above the clip around them, or beside it.
        Hostile {
            outlines: [zigzag(1_000, true), square(0, 0, 1000, 20)],
            ..graph("curves across a low clip", em(), over('I', &solid()))
        },
        Hostile {
            outlines: [zigzag(1_000, true), square(0, 0, 20, 1000)],
            ..graph("curves beside a narrow clip", em(), over('I', &solid()))
        },
        Hostile {
            outlines: [zigzag(1_000, false), square(0, 0, 1000, 20)],
            ..graph("lines across a low clip", em(), over('I', &solid()))
        },
        graph("sweeps, 3 stops", em(), over('O', &sweep(3))),
        graph("sweeps, 1,000 stops", em(), over('O', &sweep(1_000))),
        graph("sweeps, 60,000 stops", em(), over('O', &sweep(60_000))),
        graph("radials, 3 stops", em(), over('O', &radial(3))),
        graph("radials, 1,000 stops", em(), over('O', &radial(1_000))),
        graph("linears, 3 stops", em(), over('O', &linear(3))),
        graph("a canvas of 300 px", square(0, 0, vast, vast), solid()),
        Hostile {
            paint: Paint::Layers,
            ..graph("version 0 layers", zigzag(400, false), vec![])
        },
        graph(
            "curves far off the canvas",
            zigzag(400, true),
            enlarged(2_000, &solid()),
        )
        .boxed(),
        graph(
            "lines far off the canvas",
            zigzag(400, false),
            enlarged(2_000, &solid()),
        )
        .boxed(),
    ];
    use CompositeMode as M;
    for (what, mode) in [
        ("layers, SrcOver", M::SrcOver),
        ("layers, Clear", M::Clear),
        ("layers, SrcIn", M::SrcIn),
        ("layers, Plus", M::Plus),
        ("layers, SoftLight", M::SoftLight),
        ("layers, ColorBurn", M::ColorBurn),
        ("layers, HslHue", M::HslHue),
        ("layers, HslSaturation", M::HslSaturation),
        ("layers, HslLuminosity", M::HslLuminosity),
    ] {
        all.push(graph(what, em(), blend(mode)).boxed());
    }
    all
}

/// Whether `hostile` draws `n` times over at `px` within the budgets of a glyph, and the larger
/// share it takes of the two: it fits them up to 1.
fn draws(hostile: &Hostile, n: usize, px: f32) -> (bool, f64) {
    let mut scratch = OutlineScratch::default();
    let (font, glyph) = (hostile.font(n), latin_glyph('H'));
    let mut draw = |work: &ColorWork| {
        let drawn = draw_within(&font, glyph, px, &mut scratch, hostile.records(), work);
        (matches!(drawn, ColrGlyph::Drawn { .. }), work.is_over())
    };
    let plenty = ColorWork::new(u64::MAX, u64::MAX);
    assert_eq!(draw(&plenty), (true, false), "{} {n} times", hostile.what);
    let budget = ColorWork::of_glyph(px);
    let share = |all: &Work, budget: &Work| (u64::MAX - all.left()) as f64 / budget.left() as f64;
    let outlines = share(&plenty.outlines, &budget.outlines);
    let passes = share(&plenty.passes, &budget.passes);
    let (drawn, over) = draw(&budget);
    assert_eq!(drawn, !over);
    (drawn, outlines.max(passes))
}

/// The last count of each kind within its budgets draws, and the next one does not: the glyph is
/// then drawn from its outline.
#[test]
fn a_color_glyph_draws_up_to_its_budgets() {
    const PX: f32 = 32.0;
    let mut checked = 0;
    // The ones that draw nothing to see are left out: they fail whatever they cost.
    let seen = |h: &Hostile| !h.what.contains("Clear") && !h.what.contains("far off");
    for hostile in hostiles(PX).iter().filter(|h| seen(h)) {
        let at = |n| draws(hostile, n, PX);
        let mut most = (1, at(1));
        assert!(most.1.0, "{}: one draws", hostile.what);
        // Twice as many until they are refused; some kinds reach the limit on paints first.
        let mut past = most;
        while past.1.0 && hostile.is_walked(2 * past.0) {
            most = past;
            past = (2 * past.0, at(2 * past.0));
        }
        if past.1.0 {
            continue;
        }
        checked += 1;
        while past.0 - most.0 > 1 {
            // Where a line between the two counts meets the budget.
            let along = (1.0 - most.1.1) / (past.1.1 - most.1.1);
            let n = most.0 + ((past.0 - most.0) as f64 * along) as usize;
            let n = n.clamp(most.0 + 1, past.0 - 1);
            let drawn = (n, at(n));
            if drawn.1.0 {
                most = drawn;
            } else {
                past = drawn;
            }
        }
        assert!(most.1.1 <= 1.0, "{}: {} fit", hostile.what, most.0);
        assert!(past.1.1 > 1.0, "{}: {} do not", hostile.what, past.0);
    }
    assert!(checked > 15, "{checked} kinds reached a budget");
}

/// Prints the longest one hostile glyph of each kind takes to draw, over many counts of what it
/// does, and how many nanoseconds each unit of its work took there: a kind far above 1 is charged
/// too little. Run it in release: `cargo test -p framebind-text --release --lib
/// worst_color_glyph_times -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement: run in release with --nocapture"]
fn worst_color_glyph_times() {
    use std::time::{Duration, Instant};
    let mut scratch = OutlineScratch::default();
    let mut draw_once = |hostile: &Hostile, font: &Model, px: f32| {
        let work = ColorWork::of_glyph(px);
        let budget = work.outlines.left() + work.passes.left();
        let start = Instant::now();
        let glyph = latin_glyph('H');
        draw_within(font, glyph, px, &mut scratch, hostile.records(), &work);
        let spent = budget - work.outlines.left() - work.passes.left();
        (start.elapsed(), spent)
    };
    for px in [32.0, 51.0, 100.0, 400.0, 850.0] {
        let mut worst = Duration::ZERO;
        for hostile in hostiles(px) {
            let mut longest = (Duration::ZERO, 0, 0);
            let mut n = 4_000;
            while n > 0 {
                let font = hostile.font(n);
                let took = (0..3).map(|_| draw_once(&hostile, &font, px)).min();
                let (took, spent) = took.expect("three draws");
                longest = longest.max((took, n, spent));
                n = n * 3 / 4;
            }
            let (took, n, spent) = longest;
            let unit = took.as_nanos() as f64 / spent as f64;
            println!(
                "{px} px, {}: {took:?} ({n} times), {unit:.2} ns a unit",
                hostile.what
            );
            worst = worst.max(took);
        }
        println!("{px} px, the worst: {worst:?}");
    }
}
