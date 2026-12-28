//! The heap operations of shaping alone. The paragraphs are laid out but culled, so no glyph is
//! rasterised.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, LayoutStyle, Offsets, Position, Rgba, Signal, TextPainter, TextStyle,
    Visual, signal,
};
use framebind_test::heap::{CountingAllocator, MUTEX_BOX_OPS, count};
use framebind_test::{FRAME_NS, TestApp, TestAppConfig};
use framebind_text::Font;

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// M+ 1p Regular in full. The bundled fixture font is Latin only.
const FONT: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

const INK: Rgba = Rgba(20, 30, 40, 255);

/// The first text the font shapes: Latin, Japanese, mixed Latin and Cyrillic.
const COLD: [&str; 3] = [
    "The quick brown fox jumps over the lazy dog while the waves fold slowly onto the shore.",
    "吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。",
    "Notes and заметки in one line: hello мир, good day добрый день.",
];

/// New paragraphs of the same three kinds.
const WARM: [&str; 3] = [
    "Pack my box with five dozen liquor jugs before the evening train leaves the station.",
    "何でも薄暗いじめじめした所でニャーニャー泣いていた事だけは記憶している。",
    "Lists and списки side by side: thank you спасибо, see you до встречи.",
];

/// The frame that lays out [`COLD`]. It builds four shape plans (Latin, Han, Hiragana and
/// Cyrillic), which the font keeps, and locks one new `Mutex`, the plans'.
const COLD_OPS: u64 = 254 + MUTEX_BOX_OPS;

/// The frames that lay out one paragraph of [`WARM`] each. Only Katakana needs a new shape plan.
const WARM_OPS: [u64; 3] = [60, 89, 60];

/// A small clipping box that holds a text for each paragraph, laid out below the box and so never
/// painted.
fn app_with_hidden_paragraphs() -> (TestApp, [Signal<String>; 3]) {
    let out: Rc<Cell<Option<[Signal<String>; 3]>>> = Rc::default();
    let given = Rc::clone(&out);
    let config = TestAppConfig {
        width_px: 400,
        height_px: 800,
        scale: 1.0,
        painter: Some(TextPainter::new(
            Font::from_bytes(FONT.to_vec(), 0).expect("the M+ 1p font parses"),
        )),
        ..TestAppConfig::default()
    };
    let app = TestApp::from_config(config, move || {
        let texts = [(); 3].map(|()| signal(String::new()));
        given.set(Some(texts));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let holder = cx.element();
            cx.bind_layout(holder, || placed(0.0, 0.0, Dimension::Dp(10.0)));
            cx.bind_visual(holder, || Visual::default().clip(true));
            let children = [0, 1, 2].map(|i| {
                let text = texts[i];
                let id = cx.text(move || text.get(), || (TextStyle::new(17.0), INK));
                cx.bind_layout(id, move || {
                    placed(0.0, 100.0 + 200.0 * i as f32, Dimension::Auto)
                });
                id
            });
            cx.set_children(holder, &children);
            cx.set_children(root, &[holder]);
            root
        }
    });
    let texts = out.take().expect("built");
    (app, texts)
}

/// A paragraph is 300 dp wide and the box 10.
fn placed(x: f32, y: f32, height: Dimension) -> LayoutStyle {
    let width = if matches!(height, Dimension::Auto) {
        300.0
    } else {
        10.0
    };
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(x),
            top: Some(y),
            ..Offsets::default()
        },
        width: Dimension::Dp(width),
        height,
        ..LayoutStyle::default()
    }
}

/// Writes each paragraph to its signal and draws one frame. Returns the heap operations of both.
fn layout_ops(app: &mut TestApp, writes: Vec<(Signal<String>, String)>) -> u64 {
    let now = app.now_ns() + FRAME_NS;
    // Takes what earlier frames queued, as a host does.
    drop(app.app_mut().text_painter_mut().take_uploads());
    let ((), n) = count(|| {
        app.update(|| {
            for (text, paragraph) in writes {
                text.set(paragraph);
            }
        });
        let frame = app.app_mut().frame(now).expect("a frame that lays out");
        app.app_mut().recycle_scene(frame.scene);
    });
    // Culled text uploads no glyphs.
    assert!(app.app_mut().text_painter_mut().take_uploads().is_empty());
    n
}

/// The cold count, then the warm ones, from one app.
fn shaping_ops() -> (u64, [u64; 3]) {
    let (mut app, texts) = app_with_hidden_paragraphs();
    let before = app.app_mut().text_painter_mut().cached_paragraphs();
    let cold = layout_ops(
        &mut app,
        (0..3).map(|i| (texts[i], COLD[i].to_owned())).collect(),
    );
    let shaped = app.app_mut().text_painter_mut().cached_paragraphs();
    assert_eq!(shaped, before + 3, "the frame shaped the three paragraphs");
    let warm = [0, 1, 2].map(|i| {
        let before = app.app_mut().text_painter_mut().cached_paragraphs();
        let n = layout_ops(&mut app, vec![(texts[i], WARM[i].to_owned())]);
        let shaped = app.app_mut().text_painter_mut().cached_paragraphs();
        assert_eq!(shaped, before + 1, "the frame shaped the new paragraph");
        n
    });
    app.assert_at_rest();
    app.assert_steady();
    (cold, warm)
}

#[test]
fn first_layout_of_a_font_is_pinned() {
    let (cold, _) = shaping_ops();
    assert_eq!(cold, COLD_OPS);
}

#[test]
fn layout_of_new_text_is_pinned() {
    let (_, warm) = shaping_ops();
    assert_eq!(warm, WARM_OPS);
}

/// Several script runs in one font.
const MIXED: &str = "Notes and заметки, hello мир: 日本語のテキスト and done.";

#[test]
fn mixed_script_text_rests_and_stays_steady() {
    let config = TestAppConfig {
        width_px: 400,
        height_px: 800,
        scale: 1.0,
        painter: Some(TextPainter::new(
            Font::from_bytes(FONT.to_vec(), 0).expect("the M+ 1p font parses"),
        )),
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, || {
        |cx: &mut BuildCx| {
            let root = cx.element();
            let id = cx.text(|| MIXED.to_owned(), || (TextStyle::new(17.0), INK));
            cx.bind_layout(id, || placed(0.0, 0.0, Dimension::Auto));
            cx.set_children(root, &[id]);
            root
        }
    });
    let painter = app.app_mut().text_painter_mut();
    assert!(
        painter.cached_paragraphs() > 0,
        "the paragraph was laid out"
    );
    app.assert_steady();
    app.assert_at_rest();
}
