//! The heap operations of shaping alone: paragraphs laid out on a `TestApp` but never drawn,
//! so no glyph is rasterised. The cold count is the first layout with a font, the warm one a
//! later layout of new text. A change of the shaping crate re-records both, and a
//! moved pin elsewhere is checked against them. The counting allocator is this binary's global
//! allocator, so it is its own test binary.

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

/// M+ 1p Regular in full: Latin, Cyrillic and Japanese, so every paragraph shapes to real
/// glyphs (the bundled fixture font is Latin only).
const FONT: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

const INK: Rgba = Rgba(20, 30, 40, 255);

/// The paragraphs of the first layout with the font: Latin, Japanese, mixed Latin and Cyrillic.
const COLD: [&str; 3] = [
    "The quick brown fox jumps over the lazy dog while the waves fold slowly onto the shore.",
    "吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。",
    "Notes and заметки in one line: hello мир, good day добрый день.",
];

/// New paragraphs of the same three kinds, laid out once the font has been used.
const WARM: [&str; 3] = [
    "Pack my box with five dozen liquor jugs before the evening train leaves the station.",
    "何でも薄暗いじめじめした所でニャーニャー泣いていた事だけは記憶している。",
    "Lists and списки side by side: thank you спасибо, see you до встречи.",
];

/// The heap operations of the frame that lays out the three `COLD` paragraphs, the first text
/// the font shapes: the signal writes, the text the bindings read, the layout and its
/// paragraph cache, and the shaping (harfrust 0.16.2 on read-fonts 0.47.0: the painter's kept
/// buffer, and a font model whose load probe already shaped once, see `font_open_heap.rs`).
/// Recorded 2026-12-15 (debug, aarch64-apple-darwin) with each paragraph split into runs by
/// script, 1, 12 (Han and Hiragana by turns) and 6 (Latin and Cyrillic by turns), and the font
/// keeping one shape plan per script (`shape/plans.rs`): the frame builds four (Latin, Han,
/// Hiragana, Cyrillic) and every other run finds its plan. 766 with a plan built per run, 260
/// with one run per paragraph and a plan per run (2026-12-12), 426 on rustybuzz 0.20.1 (a face
/// and a buffer per run). 319 before each run's glyphs went straight into the paragraph's list,
/// with no list of the run's own: 2 fewer for each of the 19 runs. 281 before the runtime kept
/// its lists' room (2026-12-17), when the reruns of the text's bindings allocated, and 261
/// before a set reused its signal's box (2026-12-18). The one lock the frame takes for the first
/// time is the shape plans', so it is 255 on Apple systems and 254 on the others.
const COLD_OPS: u64 = 254 + MUTEX_BOX_OPS;

/// The heap operations of each frame that lays out one new paragraph after that, by `WARM`'s
/// order: Latin, Japanese, mixed Latin and Cyrillic, in 1, 13 (Han, Hiragana and Katakana) and
/// 6 runs, every plan but Katakana's kept from the cold frame. Recorded as [`COLD_OPS`]; 101,
/// 476 and 253 with a plan built per run, 101, 98 and 97 with one run per paragraph (a plan
/// built per run), 157, 154 and 153 on rustybuzz 0.20.1. 72, 125 and 82 before each run's glyphs
/// went straight into the paragraph's list: 2 fewer a run. 70, 99 and 70 before the runtime kept
/// its lists' room (2026-12-17), and 62, 91 and 62 before a set reused its box (2026-12-18).
const WARM_OPS: [u64; 3] = [60, 89, 60];

/// A clipping box of 10 by 10 dp holding a text per paragraph, each laid out 300 dp wide
/// below the box: laid out at every change, culled from every paint.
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

/// Placed at `(x, y)` dp, 300 dp wide (10 for the box), `height` high.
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

/// Writes each `(text, paragraph)` and draws one frame; the heap operations of the writes and
/// the frame. The paragraphs are made before counting.
fn layout_ops(app: &mut TestApp, writes: Vec<(Signal<String>, String)>) -> u64 {
    let now = app.now_ns() + FRAME_NS;
    // What earlier frames queued (the atlas's first texture), as a host takes it.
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
    // The text is culled: the frame rasterised nothing, so the count is shaping and layout.
    assert!(app.app_mut().text_painter_mut().take_uploads().is_empty());
    n
}

/// The cold count, then the warm count of each kind, from one app.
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

/// Latin, Cyrillic and Japanese in one paragraph: several script runs in one font.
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
