//! The heap operations of drawing a colour glyph the colour atlas lacks, and of the frame after
//! it, which shows the same glyph from the atlas: a COLRv1 emoji of the Noto COLRv1 subset, a
//! glyph of `COLR` version 0 layers of the Latin fixture's version 0 build, and a strike bitmap
//! of its `CBDT` build, at its strike's size and scaled. A glyph shown from
//! the first frame makes the colour atlas before any count. A text laid out
//! while culled is shown, so the counted frames shape nothing. The counting allocator is this
//! binary's global allocator, so it is its own test binary.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, LayoutStyle, Offsets, Position, Rgba, Signal, TextStyle, Visual, signal,
};
use framebind_test::heap::{CountingAllocator, count};
use framebind_test::{FRAME_NS, TestApp, TestAppConfig};
use framebind_text::{Font, TextPainter};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

const INK: Rgba = Rgba(20, 30, 40, 255);

const NOTO: &[u8] =
    include_bytes!("../../framebind-text/tests/fixtures/NotoColorEmoji-COLRv1-subset.ttf");

/// The Latin fixture with `COLR` version 0 layers: "O" is four overlapping layers, "I" one.
const LAYERED: &[u8] =
    include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Latin-COLRv0.ttf");

/// The Latin fixture with a `CBDT` strike at 32 ppem: "I" and "O" are a red disc of 32 px.
const STRIKE: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Latin-CBDT.ttf");

/// The same disc in an `sbix` strike at 32 ppem, origin offset 0, in a font whose family name is
/// "Apple Color Emoji", so the misses take the `sbix` path with Apple's placement rule.
const SBIX: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Latin-sbix.ttf");

/// Shown from the first frame: the colour atlas exists before any count.
const DRAWN: &str = "\u{1F600}";

/// The emoji the counted frames show: the rocket, a glyph of gradient fills.
const SHOWN: &str = "\u{1F680}";

/// The frame that first shows [`SHOWN`] at 32 px: the repaint, its quad, the emoji painted on
/// the CPU and its atlas upload. The counts here were recorded again on 2026-12-17, when effect
/// reruns came to keep their lists' room (344 and 11 before, the 8 of the clip's binding), and on
/// 2026-12-18, when a set came to reuse its box (336 and 3 before, the 2 of the reveal's write),
/// and on 2026-12-19 (334 before), when the lists a clip is flattened in and the outline's
/// commands came to start with room for 64 items and wipe the block they leave when they grow:
/// one block where `Vec` grew through 4, 8, 16 and 32. And on 2026-12-22 (250 before): the paths
/// are filled in one grid made for the glyph, where zeno's two lists grew with the first paths. And
/// on 2026-12-23 (247 before): that grid is the one the painter keeps, each outline's commands and
/// each clip's mask take the block of the one before, and the paints are counted without tables.
const FIRST_COLOR_MISS_OPS: u64 = 37;

/// The frame after it, which shows [`SHOWN`] again in another place: an atlas hit.
const CACHED_COLOR_OPS: u64 = 1;

/// The frame that first shows "O" of [`LAYERED`] at 32 px: the repaint, its quad, the four
/// layers painted on the CPU (the canvas, a coverage mask and a path, the bounds
/// pass's list) and the atlas upload. 57 before 2026-12-19, when each layer's path began to
/// start with room for 64 commands, and 44 before 2026-12-22, when the paths came to be filled in
/// one grid made for the glyph, where zeno's two lists grew. 40 before 2026-12-23, when the grid came
/// to be the one the painter keeps and the layers to share one mask and one path.
const FIRST_LAYERED_MISS_OPS: u64 = 26;

/// The frame after it, which shows "O" again: an atlas hit.
const CACHED_LAYERED_OPS: u64 = 1;

/// The frame that first shows "O" of [`STRIKE`] at 32 px, its strike's size: the repaint, its
/// quad, the PNG decoded (its rows lose their filter bytes in place and are the bitmap) and the
/// atlas upload. swash drew it in 8, its context's buffers kept from the frame before; the
/// decoder's first version in 10 (a second buffer for the RGBA).
const FIRST_STRIKE_MISS_OPS: u64 = 8;

/// The frame after it, which shows "O" again: an atlas hit.
const CACHED_STRIKE_OPS: u64 = 1;

/// The frame that first shows "O" of [`STRIKE`] at 16 px: as [`FIRST_STRIKE_MISS_OPS`], and the
/// decoded image, the rows between the scaling's passes and the filter's two lists (what each
/// pixel reads, and the weights with their sums), each made and freed (the scaled image is the
/// bitmap); two lists more for one that is not square.
/// swash drew it in 8; the decoder's first version in 14. 12 before 2026-12-23, when the weights came
/// to be kept in lists.
const FIRST_SCALED_STRIKE_MISS_OPS: u64 = 16;

/// The frame after it, which shows "O" at 16 px again: an atlas hit.
const CACHED_SCALED_STRIKE_OPS: u64 = 1;

/// The frames of [`FIRST_STRIKE_MISS_OPS`] to [`CACHED_SCALED_STRIKE_OPS`] for [`SBIX`]: the
/// same, as the font's family name is read once, when "I" is first drawn, with no allocation
/// (the decoder's first version read it on every `sbix` miss, into a new list).
const SBIX_OPS: [u64; 4] = [8, 1, 16, 1];

/// Placed at `(x, y)` dp, `w` dp wide and `height` high.
fn placed(x: f32, y: f32, w: f32, height: Dimension) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(x),
            top: Some(y),
            ..Offsets::default()
        },
        width: Dimension::Dp(w),
        height,
        ..LayoutStyle::default()
    }
}

/// A painter of `font`, `drawn` at the top, and below it one box per `hidden` text that clips
/// while its `shown` is false: laid out from the first frame, drawn once its `shown` is set.
/// Every text is `px` high.
fn app_with_hidden(
    font: &[u8],
    px: f32,
    drawn: &'static str,
    hidden: &'static [&'static str],
) -> (TestApp, Vec<Signal<bool>>) {
    let out: Rc<Cell<Option<Vec<Signal<bool>>>>> = Rc::default();
    let given = Rc::clone(&out);
    let font = Font::from_bytes(font.to_vec(), 0).expect("the font loads");
    let config = TestAppConfig {
        width_px: 400,
        height_px: 800,
        scale: 1.0,
        painter: Some(TextPainter::new(font)),
        ..TestAppConfig::default()
    };
    let app = TestApp::from_config(config, move || {
        let shown: Vec<Signal<bool>> = hidden.iter().map(|_| signal(false)).collect();
        given.set(Some(shown.clone()));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let style = move || (TextStyle::new(px), INK);
            let drawn = cx.text(move || drawn.to_owned(), style);
            cx.bind_layout(drawn, || placed(0.0, 0.0, 300.0, Dimension::Auto));
            let mut children = vec![drawn];
            for (i, (&text, &on)) in hidden.iter().zip(&shown).enumerate() {
                let y = 100.0 + 100.0 * i as f32;
                let holder = cx.element();
                cx.bind_layout(holder, move || placed(0.0, y, 10.0, Dimension::Dp(10.0)));
                cx.bind_visual(holder, move || Visual::default().clip(!on.get()));
                let id = cx.text(move || text.to_owned(), style);
                cx.bind_layout(id, || placed(0.0, 100.0, 300.0, Dimension::Auto));
                cx.set_children(holder, &[id]);
                children.push(holder);
            }
            cx.set_children(root, &children);
            root
        }
    });
    let shown = out.take().expect("built");
    (app, shown)
}

/// Sets `shown` and draws one frame: its heap operations and the glyph regions it uploaded.
fn reveal(app: &mut TestApp, shown: Signal<bool>) -> (u64, usize) {
    drop(app.app_mut().text_painter_mut().take_uploads());
    let paragraphs = app.app_mut().text_painter_mut().cached_paragraphs();
    let now = app.now_ns() + FRAME_NS;
    let ((), n) = count(|| {
        app.update(|| shown.set(true));
        let frame = app
            .app_mut()
            .frame(now)
            .expect("a frame that shows the text");
        app.app_mut().recycle_scene(frame.scene);
    });
    let after = app.app_mut().text_painter_mut().cached_paragraphs();
    assert_eq!(after, paragraphs, "the counted frame shaped nothing");
    let uploads = app.app_mut().text_painter_mut().take_uploads().len();
    (n, uploads)
}

#[test]
fn a_color_miss_and_the_frame_after_are_pinned() {
    let (mut app, shown) = app_with_hidden(NOTO, 32.0, DRAWN, &[SHOWN, SHOWN]);
    let counts: Vec<(u64, usize)> = shown.iter().map(|&on| reveal(&mut app, on)).collect();
    app.assert_at_rest();
    app.assert_steady();
    assert_eq!(counts, [(FIRST_COLOR_MISS_OPS, 1), (CACHED_COLOR_OPS, 0)]);
}

#[test]
fn layered_miss_and_next_frame_are_pinned() {
    let (mut app, shown) = app_with_hidden(LAYERED, 32.0, "I", &["O", "O"]);
    let counts: Vec<(u64, usize)> = shown.iter().map(|&on| reveal(&mut app, on)).collect();
    app.assert_at_rest();
    app.assert_steady();
    assert_eq!(
        counts,
        [(FIRST_LAYERED_MISS_OPS, 1), (CACHED_LAYERED_OPS, 0)]
    );
}

#[test]
fn strike_misses_and_next_frames_are_pinned() {
    let counts = |font: &[u8]| {
        let mut got = Vec::new();
        for px in [32.0, 16.0] {
            let (mut app, shown) = app_with_hidden(font, px, "I", &["O", "O"]);
            got.extend(shown.iter().map(|&on| reveal(&mut app, on)));
            app.assert_at_rest();
            app.assert_steady();
        }
        got
    };
    let uploads = [1, 0, 1, 0];
    let cbdt = [
        FIRST_STRIKE_MISS_OPS,
        CACHED_STRIKE_OPS,
        FIRST_SCALED_STRIKE_MISS_OPS,
        CACHED_SCALED_STRIKE_OPS,
    ];
    let pinned = |ops: [u64; 4]| -> Vec<(u64, usize)> { ops.into_iter().zip(uploads).collect() };
    assert_eq!(counts(STRIKE), pinned(cbdt), "CBDT");
    assert_eq!(counts(SBIX), pinned(SBIX_OPS), "sbix");
}
