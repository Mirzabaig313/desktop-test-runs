//! The heap operations of rasterising glyphs the atlas lacks: a text laid out while culled is
//! shown, so the counted frame rasterises its glyphs and shapes nothing (each counted frame
//! asserts that the paragraph cache did not grow). Showing a text whose glyphs the atlas holds
//! is the base; one and eight new outline glyphs at 17 px, and a second frame with a miss in
//! the same app, give the cost per glyph and per frame. The font-crate move re-records them, and a moved pin elsewhere is checked
//! against them. The counting allocator is this binary's global allocator, so it is its own
//! test binary.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, LayoutStyle, Offsets, Position, Rgba, Signal, TextStyle, Visual, signal,
};
use framebind_test::heap::{CountingAllocator, count};
use framebind_test::{FRAME_NS, TestApp, TestAppConfig};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

const INK: Rgba = Rgba(20, 30, 40, 255);

/// The text drawn from the first frame: its glyphs are in the atlas before any count.
const DRAWN: &str = "abcdefgh";

/// The heap operations of the frame that shows a text of eight glyphs the atlas holds, at the
/// same sub-pixel positions as `DRAWN`'s: the repaint and the eight quads, nothing rasterised.
/// 17 before the runtime kept its lists' room (2026-12-17): the binding's rerun made 8, and
/// every frame below is 8 lower for it. 2 lower again since the reveal's `set` reuses its box
/// (2026-12-18).
const KNOWN_GLYPHS_OPS: u64 = 7;

/// The same frame when one of the eight glyphs is new: the base plus one outline glyph at
/// 17 px rasterised and its atlas upload, 2 operations: recorded with swash 0.2.10, and the same
/// with read-fonts' outline filled by `raster/fill`, whose lists and grid the painter keeps.
const ONE_NEW_GLYPH_OPS: u64 = 9;

/// The same frame when all eight glyphs are new. The cost is not linear in the glyphs: 1, 2,
/// 4, 5 and 8 new glyphs add 2, 3, 5, 7 and 12 over the base (measured with the texts
/// `abcdefgQ`, `abcdefQR`, `abcdQRST`, `abcQRSTU`, `QRSTUVWX`), about one per glyph plus the
/// steps where the frame's lists grow.
const EIGHT_NEW_GLYPHS_OPS: u64 = 19;

/// In the same app, after a frame that showed one new glyph: the frame that shows a second
/// text with one new glyph. It is 2 over `LATER_KNOWN_FRAME_OPS`, as the first such frame is
/// over its base: the cost comes with every frame that rasterises, not once per painter.
const LATER_MISS_FRAME_OPS: u64 = 4;

/// In the same app, after a frame that showed one new glyph: the frame that shows a second
/// text whose glyphs the atlas holds (the base of `LATER_MISS_FRAME_OPS`).
const LATER_KNOWN_FRAME_OPS: u64 = 2;

/// Placed at `(x, y)` dp, `w` dp wide and `height` high. A text's height is `Auto`, so the
/// layout pass measures it, culled or not.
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

/// `DRAWN` at the top, and below it one box per `hidden` text that clips while its `shown`
/// is false, holding the text past its edge: laid out from the first frame, drawn once its
/// `shown` is set. One px per dp, so every text starts on a whole pixel.
fn app_with_hidden(hidden: &'static [&'static str]) -> (TestApp, Vec<Signal<bool>>) {
    let out: Rc<Cell<Option<Vec<Signal<bool>>>>> = Rc::default();
    let given = Rc::clone(&out);
    let config = TestAppConfig {
        width_px: 400,
        height_px: 800,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let app = TestApp::from_config(config, move || {
        let shown: Vec<Signal<bool>> = hidden.iter().map(|_| signal(false)).collect();
        given.set(Some(shown.clone()));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let style = || (TextStyle::new(17.0), INK);
            let drawn = cx.text(|| DRAWN.to_owned(), style);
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
/// The frame shapes nothing: the text was laid out while culled.
fn reveal(app: &mut TestApp, shown: Signal<bool>) -> (u64, usize) {
    // What earlier frames queued (the atlas's texture, glyphs drawn), as a host takes it.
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

/// Shows each of `hidden` in turn, one frame each, in one app: each frame's operations and
/// uploads.
fn reveal_in_turn(hidden: &'static [&'static str]) -> Vec<(u64, usize)> {
    let (mut app, shown) = app_with_hidden(hidden);
    let counts = shown.iter().map(|&on| reveal(&mut app, on)).collect();
    app.assert_at_rest();
    app.assert_steady();
    counts
}

#[test]
fn showing_known_glyphs_rasterises_nothing() {
    assert_eq!(reveal_in_turn(&[DRAWN]), [(KNOWN_GLYPHS_OPS, 0)]);
}

#[test]
fn one_new_glyph_is_pinned() {
    assert_eq!(reveal_in_turn(&["abcdefgQ"]), [(ONE_NEW_GLYPH_OPS, 1)]);
}

#[test]
fn eight_new_glyphs_are_pinned() {
    assert_eq!(reveal_in_turn(&["QRSTUVWX"]), [(EIGHT_NEW_GLYPHS_OPS, 8)]);
}

#[test]
fn a_later_miss_frame_is_pinned() {
    let counts = reveal_in_turn(&["abcdefgQ", "abcdefgR"]);
    assert_eq!(counts, [(ONE_NEW_GLYPH_OPS, 1), (LATER_MISS_FRAME_OPS, 1)]);
}

#[test]
fn a_later_frame_without_miss_is_pinned() {
    let counts = reveal_in_turn(&["abcdefgQ", DRAWN]);
    assert_eq!(counts, [(ONE_NEW_GLYPH_OPS, 1), (LATER_KNOWN_FRAME_OPS, 0)]);
}
