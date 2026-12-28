//! The heap operations of rasterising glyphs that the atlas lacks. The texts are laid out while
//! culled, so the counted frames shape nothing.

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

/// Drawn from the first frame, so its glyphs are in the atlas before any count.
const DRAWN: &str = "abcdefgh";

/// Shows eight glyphs from the atlas: the repaint and the eight quads.
const KNOWN_GLYPHS_OPS: u64 = 7;

/// As [`KNOWN_GLYPHS_OPS`], with one glyph to rasterise and upload.
const ONE_NEW_GLYPH_OPS: u64 = 9;

/// As [`KNOWN_GLYPHS_OPS`], with all eight glyphs to rasterise. The cost is not linear, because the
/// frame's lists grow in steps.
const EIGHT_NEW_GLYPHS_OPS: u64 = 19;

/// A later frame in the same app that shows a text with one new glyph.
const LATER_MISS_FRAME_OPS: u64 = 4;

/// A later frame in the same app that shows a text whose glyphs are in the atlas.
const LATER_KNOWN_FRAME_OPS: u64 = 2;

/// An `Auto` height makes the layout measure the text, culled or not.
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

/// An app that shows [`DRAWN`], and below it a box for each of `hidden` that clips its text away
/// until its signal is set. At one px per dp every text starts on a whole pixel.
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

/// Sets `shown` and draws one frame. Returns its heap operations and the glyph regions it uploaded.
fn reveal(app: &mut TestApp, shown: Signal<bool>) -> (u64, usize) {
    // Takes what earlier frames queued, as a host does.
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

/// Shows each of `hidden` in turn in one app, one frame each.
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
