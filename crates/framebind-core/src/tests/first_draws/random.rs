//! Random steps through an [`App`]: when the frames stop, a bounded one shows what one without a
//! bound shows, and what is missing has no room in the atlas.

use std::collections::BTreeMap;
use std::sync::mpsc;
use std::time::Duration;

use framebind_text::{ChainFont, FaceName, FontCollection, TextPainter};

use super::super::placed;
use super::*;
use crate::{ElementId, LayoutStyle, Transform, Visual};

/// The sizes of the grey atlas: about 360 kanji of 51 px fit the larger one.
const ATLAS_PX: (u32, u32) = (512, 1_024);

/// More letters of 51 px than fit side by side in the atlas.
const ROW: usize = 24;

/// The window, in px at a scale of 1.
const WINDOW: (u32, u32) = (1_200, 1_600);

/// xorshift64: a seed gives the same steps on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % n
    }

    fn pick<T: Clone>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())].clone()
    }
}

/// What the app shows.
#[derive(Clone)]
struct Shown {
    /// One long text, and its size.
    page: (String, f32),
    /// Short texts, painted after it.
    list: [String; 6],
    /// Painted after those: a label, and its weight.
    label: (String, u16),
    /// The texts of a dialog, painted last; empty when there is none.
    dialog: [String; 3],
    /// Where all but the label is drawn, in dp.
    at: (f32, f32),
}

/// How many glyphs are at each place.
type Picture = BTreeMap<[u32; 4], usize>;

type Release = mpsc::Sender<()>;
type Answers = mpsc::Receiver<()>;

struct Run {
    app: App,
    shown: Signal<Shown>,
    now: i64,
    scale: f32,
    /// What the last frame showed.
    last: Picture,
    /// Its kanji arrive late.
    is_late: bool,
    /// Lets the font of the kanji arrive, and tells that it has.
    late: Option<(Release, Answers)>,
}

/// A painter whose kanji come from a font that its thread reads once it is let.
fn late_painter() -> (TextPainter, Release, Answers) {
    const LATIN: &[u8] =
        include_bytes!("../../../../framebind-text/tests/fixtures/MPLUS1p-Latin.ttf");
    let font = |file: &str, langs| ChainFont::new(file.to_owned(), FaceName::Index(0), langs);
    let kanji = font("kanji.ttf", vec!["ja".to_owned()]);
    let (release, gate) = mpsc::channel();
    let (notify, answers) = mpsc::channel();
    let load = move |file: &str| match file {
        "latin.ttf" => Some(LATIN.to_vec()),
        _ => {
            // Ends too when the test does.
            let _ = gate.recv();
            Some(super::super::FONT.to_vec())
        }
    };
    let latin = font("latin.ttf", vec![]);
    let mut fonts =
        FontCollection::from_chain(latin, vec![kanji], None, load).expect("a collection");
    let tell = move || notify.send(()).unwrap_or_default();
    fonts.read_in_background(tell).expect("the thread starts");
    (TextPainter::with_collection(fonts), release, answers)
}

/// A text element at `place` that shows `text` in `style`.
fn text_at(
    cx: &mut BuildCx,
    place: LayoutStyle,
    text: impl Fn() -> String + 'static,
    style: impl Fn() -> (f32, u16) + 'static,
) -> ElementId {
    let element = cx.text(text, move || {
        let (px, weight) = style();
        (TextStyle::new(px).with_weight(weight), INK)
    });
    cx.bind_layout(element, move || place);
    element
}

/// The tree: a window that clips a holder, which moves, and the label beside it.
fn build(cx: &mut BuildCx, shown: Signal<Shown>) -> ElementId {
    let root = cx.element();
    let holder = cx.element();
    cx.bind_transform(holder, move || {
        let (x, y) = shown.with(|s| s.at);
        Transform::translate(x, y)
    });
    let mut inside = vec![text_at(
        cx,
        placed(8.0, 8.0, 1_130.0, 1_500.0),
        move || shown.with(|s| s.page.0.clone()),
        move || shown.with(|s| (s.page.1, 400)),
    )];
    for i in 0..6 {
        let y = 40.0 + 60.0 * i as f32;
        let text = move || shown.with(|s| s.list[i].clone());
        inside.push(text_at(cx, placed(300.0, y, 800.0, 60.0), text, || {
            (40.0, 400)
        }));
    }
    for i in 0..3 {
        let y = 700.0 + 80.0 * i as f32;
        let text = move || shown.with(|s| s.dialog[i].clone());
        inside.push(text_at(cx, placed(100.0, y, 1_000.0, 80.0), text, || {
            (36.0, 400)
        }));
    }
    let label = text_at(
        cx,
        placed(20.0, 1_540.0, 1_000.0, 50.0),
        move || shown.with(|s| s.label.0.clone()),
        move || shown.with(|s| (30.0, s.label.1)),
    );
    cx.set_children(holder, &inside);
    let window = cx.element();
    cx.bind_layout(window, || placed(0.0, 0.0, 1_200.0, 1_530.0));
    cx.bind_visual(window, || Visual {
        clip: true,
        ..Visual::default()
    });
    cx.set_children(window, &[holder]);
    cx.set_children(root, &[window, label]);
    root
}

impl Run {
    /// An app whose atlas starts and ends at the sizes `atlas`, or whose kanji arrive late.
    fn new(is_bounded: bool, atlas: Option<(u32, u32)>, first: &Shown) -> Run {
        let made = slot::<Signal<Shown>>();
        let (m, first) = (made.clone(), first.clone());
        let (painter, late) = match atlas {
            Some((initial, max)) => (TextPainter::with_atlas(font(), initial, max), None),
            None => {
                let (painter, release, answers) = late_painter();
                (painter, Some((release, answers)))
            }
        };
        let mut app = App::new(painter, move || {
            move |cx: &mut BuildCx| {
                let shown = signal(first);
                m.set(Some(shown));
                build(cx, shown)
            }
        });
        app.set_first_draws_bounded(is_bounded);
        app.set_viewport(WINDOW.0, WINDOW.1, 1.0);
        Run {
            app,
            shown: take(&made),
            now: 0,
            scale: 1.0,
            last: Picture::new(),
            is_late: atlas.is_none(),
            late,
        }
    }

    /// Draws the next frame. False at rest.
    fn frame(&mut self) -> bool {
        self.now += FRAME_NS;
        let Some(frame) = self.app.frame(self.now) else {
            return false;
        };
        self.app.text_painter_mut().take_uploads();
        self.last.clear();
        for (bounds, _) in glyphs(&frame.scene) {
            *self.last.entry(bounds.map(f32::to_bits)).or_insert(0) += 1;
        }
        true
    }

    /// Frames until none is wanted; the number of them.
    fn rest(&mut self) -> usize {
        for count in 0..400 {
            if !self.frame() {
                return count;
            }
        }
        panic!("the frames end");
    }

    /// What another frame shows when nothing has changed.
    fn repaint(&mut self) -> Picture {
        self.app.repaint_all();
        assert!(self.frame());
        self.last.clone()
    }

    /// What is there after frames enough to try each letter again, without a bound: a page can be
    /// short of letters at rest that have room by then, for lack of a frame.
    fn settle(&mut self) -> Picture {
        self.app.set_first_draws_bounded(false);
        for _ in 0..6 {
            self.repaint();
        }
        self.repaint()
    }
}

/// One thing that happens to both apps.
#[derive(Clone, Debug)]
enum Step {
    Page(usize, f32),
    List(usize),
    Label(usize, u16),
    Dialog(bool),
    /// Moves by so much in each of so many frames.
    Move((f32, f32), usize),
    Frames(usize),
    Rest,
    Wipe,
    NewScale(f32),
    NewSurface,
    Fonts,
}

fn step(random: &mut Random) -> Step {
    match random.below(20) {
        0..=4 => Step::Page(random.below(6), random.pick(&[51.0, 51.0, 40.0, 62.0])),
        5 | 6 => Step::List(random.below(4)),
        7 | 8 => Step::Label(random.below(4), random.pick(&[400, 700])),
        9 | 10 => Step::Dialog(random.below(2) == 0),
        11 | 12 => {
            let by = random.pick(&[(0.3, 0.0), (-0.55, 0.0), (0.0, -90.0), (0.0, 80.0)]);
            Step::Move(by, 1 + random.below(6))
        }
        13..=15 => Step::Frames(1 + random.below(4)),
        16 => Step::Rest,
        17 => Step::Wipe,
        18 => random.pick(&[Step::NewScale(1.0), Step::NewScale(1.02), Step::NewSurface]),
        _ => Step::Fonts,
    }
}

/// Six pages: three that fit the atlas, one that does with little else, two that do not.
fn page(which: usize) -> String {
    let (from, count) = [
        (0, 90),
        (400, 200),
        (900, 260),
        (0, 330),
        (1_300, 450),
        (600, 700),
    ][which];
    kanji_from(from, 1, count)
}

fn list(which: usize) -> [String; 6] {
    let text = kanji_from(2_100 + 40 * which, 1, 36);
    let mut letters = text.chars();
    std::array::from_fn(|_| letters.by_ref().take(6).collect())
}

fn label(which: usize) -> String {
    ["Network", "Settings", "\u{4E00}\u{4E8C}\u{4E09}", ""][which].to_owned()
}

fn dialog(is_open: bool) -> [String; 3] {
    let texts = [
        "Delete the note?",
        "\u{66F8}\u{985E}\u{524A}\u{9664}",
        "Cancel",
    ];
    texts.map(|text| {
        if is_open {
            text.to_owned()
        } else {
            String::new()
        }
    })
}

/// Does `step` to `run`.
fn apply(run: &mut Run, step: &Step) {
    let shown = run.shown;
    match *step {
        Step::Page(which, px) => run
            .app
            .update(|| shown.update(|s| s.page = (page(which), px))),
        Step::List(which) => run.app.update(|| shown.update(|s| s.list = list(which))),
        Step::Label(which, weight) => run
            .app
            .update(|| shown.update(|s| s.label = (label(which), weight))),
        Step::Dialog(is_open) => run
            .app
            .update(|| shown.update(|s| s.dialog = dialog(is_open))),
        Step::Move((x, y), frames) => {
            for _ in 0..frames {
                run.app.update(|| {
                    shown.update(|s| s.at = (s.at.0 + x, (s.at.1 + y).clamp(-900.0, 900.0)));
                });
                run.frame();
            }
        }
        // What a caret or a spinner elsewhere asks for.
        Step::Frames(frames) => {
            for _ in 0..frames {
                run.app.repaint_all();
                run.frame();
            }
        }
        Step::Rest => {
            run.rest();
        }
        Step::Wipe => run.app.wipe_sensitive(),
        Step::NewScale(scale) => {
            run.scale = scale;
            run.app.set_viewport(WINDOW.0, WINDOW.1, scale);
        }
        Step::NewSurface => {
            run.app.text_painter_mut().reupload_all();
            run.app.repaint_all();
        }
        Step::Fonts => {
            if let Some((release, answers)) = run.late.take() {
                drop(release);
                while run.app.text_painter_mut().fonts_pending() {
                    let answer = answers.recv_timeout(Duration::from_secs(60));
                    answer.expect("the font arrives");
                    if run.app.text_painter_mut().poll_fonts() {
                        run.app.fonts_changed();
                    }
                }
            }
        }
    }
}

/// The glyphs of `all` that `some` does not have.
fn missing(all: &Picture, some: &Picture) -> usize {
    let lack = |(at, count): (&[u32; 4], &usize)| count.saturating_sub(*some.get(at).unwrap_or(&0));
    all.iter().map(lack).sum()
}

/// How many of `all` are not in `some`, nor another sub-pixel position of them, less than a pixel
/// away: a letter without room for its own is drawn from one the atlas has.
fn away(all: &Picture, some: &Picture) -> usize {
    let left_over = |a: &Picture, b: &Picture| -> Vec<[f32; 4]> {
        let more = |(at, count): (&[u32; 4], &usize)| {
            let left = count.saturating_sub(*b.get(at).unwrap_or(&0));
            std::iter::repeat_n(at.map(f32::from_bits), left).collect::<Vec<_>>()
        };
        a.iter().flat_map(more).collect()
    };
    let mut others = left_over(some, all);
    let mut count = 0;
    for [x, y, w, h] in left_over(all, some) {
        let near = |o: &[f32; 4]| {
            (o[0] - x).abs() <= 1.0 && (o[2] - w).abs() <= 1.0 && (o[1], o[3]) == (y, h)
        };
        match others.iter().position(near) {
            Some(at) => drop(others.swap_remove(at)),
            None => count += 1,
        }
    }
    count
}

/// What the steps of `seed` end in.
fn check(seed: u64) {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let atlas = (random.below(4) > 0).then_some(ATLAS_PX);
    let first = Shown {
        page: (page(random.below(6)), 51.0),
        list: list(0),
        label: (label(0), 400),
        dialog: dialog(false),
        at: (0.0, 0.0),
    };
    let mut steps: Vec<Step> = (0..4 + random.below(14))
        .map(|_| step(&mut random))
        .collect();
    steps.push(Step::Fonts);
    let [mut bounded, mut whole] = [true, false].map(|is_bounded| {
        let mut run = Run::new(is_bounded, atlas, &first);
        run.frame();
        for step in &steps {
            apply(&mut run, step);
        }
        run
    });
    let what = format!("seed {seed}: {steps:?}");
    let count = bounded.rest();
    let shown = bounded.last.clone();
    assert!(!bounded.frame(), "{what}: no frame at rest");
    assert_eq!(
        bounded.repaint(),
        shown,
        "{what}: another frame is the same"
    );
    assert!(!bounded.frame(), "{what}: and owes nothing");
    whole.rest();
    let at_rest = whole.last.clone();
    let settled = whole.settle();

    // The last page alone, with room for all of it.
    let signal = whole.shown;
    let last = whole.app.update(|| signal.with(Shown::clone));
    let mut alone = Run::new(false, atlas.map(|_| (2_048, 4_096)), &last);
    alone.app.set_viewport(WINDOW.0, WINDOW.1, whole.scale);
    alone.frame();
    apply(&mut alone, &Step::Fonts);
    let complete = alone.settle();

    let lost = away(&complete, &shown);
    let without = missing(&complete, &at_rest);
    let short = missing(&complete, &settled);
    println!(
        "seed {seed}: {count} frames, {} glyphs, {lost} missing, {without} without a bound, {short} settled",
        complete.values().sum::<usize>()
    );
    // What is missing has no room: a painter without a bound tries every letter again here.
    let settled = bounded.settle();
    if lost == missing(&complete, &shown) {
        assert_eq!(
            missing(&settled, &shown),
            0,
            "{what}: letters that had room"
        );
    } else {
        // Letters drawn from another sub-pixel position keep the atlas from taking their own: the
        // painter without a bound draws them all anew, and has others of those just inside and
        // just outside the clip. On a page that fits, no more than a row of them.
        let had_room = lost.saturating_sub(away(&complete, &settled));
        let fits = needed_share(&complete, &bounded) < 1.0;
        assert!(
            !fits || had_room <= ROW,
            "{what}: {had_room} letters that had room"
        );
    }
    // A page that fits is all there. Where not all of it does, the letters that came first have the
    // room, and those are not the same ones in both runs. An atlas that is nearly full holds a few
    // letters more or less with the order they came in.
    let is_nearly_full = needed_share(&complete, &bounded) > 0.6;
    // Letters just outside the clip take room too, and are in no picture: a page that seems to fit
    // may not, and then the painter without a bound lacks letters as well.
    let most = if is_nearly_full { ROW + without } else { 0 };
    assert!(short > 0 || lost <= most, "{what}: {lost} missing");
}

/// How much of the atlas of `run` at its largest side the glyphs of `picture` take, each with the
/// empty row and column beside it.
fn needed_share(picture: &Picture, run: &Run) -> f32 {
    let side = if run.is_late { 2_048 } else { ATLAS_PX.1 } - 1;
    let cell = |[_, _, w, h]: &[u32; 4]| (f32::from_bits(*w) + 1.0) * (f32::from_bits(*h) + 1.0);
    picture.keys().map(cell).sum::<f32>() / (side * side) as f32
}

#[test]
fn random_steps_end_as_without_a_bound() {
    for seed in 1..=12 {
        check(seed);
    }
}

/// `FIRST_DRAW_SEEDS=2000 cargo test -p framebind-core --release --lib many_random -- --ignored`.
#[test]
#[ignore = "minutes of the test above: run in release"]
fn many_random_steps_end_as_without_a_bound() {
    let count = std::env::var("FIRST_DRAW_SEEDS").ok();
    let count = count.and_then(|count| count.parse().ok()).unwrap_or(500);
    for seed in 1..=count {
        check(seed);
    }
}
