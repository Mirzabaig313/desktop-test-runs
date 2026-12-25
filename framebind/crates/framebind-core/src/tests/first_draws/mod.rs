//! [`App::set_first_draws_bounded`]: a page of new letters comes over several frames, which are asked
//! for until the last line is there, and a window whose text is all new gets more of a frame.

mod random;
mod turns;

use std::sync::OnceLock;

use framebind_text::EditBuffer;

use super::{FRAME_NS, INK, font, painter, sized, slot, take};
use crate::{App, BuildCx, EditColors, Scene, Signal, signal, testing};
use framebind_render::color::Rgba;
use framebind_text::TextStyle;

/// A page's text size, in dp at a scale of 1.
const PX: f32 = 100.0;

/// `count` kanji of the fixture font, every `step`th from the `from`th on.
fn kanji_from(from: usize, step: usize, count: usize) -> String {
    static ALL: OnceLock<Vec<char>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let font = font();
        let has = |c: &char| framebind_text::shape(&font, &c.to_string(), PX)[0].id != 0;
        ('\u{4E00}'..='\u{9FFF}').filter(has).collect()
    });
    all.iter().skip(from).step_by(step).take(count).collect()
}

/// 300 kanji, from the `from`th on: about 2.5 budgets of a frame, and less than a window's.
fn kanji(from: usize) -> String {
    kanji_from(from, 7, 300)
}

fn style() -> (TextStyle, Rgba) {
    (TextStyle::new(PX), INK)
}

/// An app of 2,200 by 2,000 px that shows a text, "a" at first, drawn once.
fn shown(is_bounded: bool) -> (App, Signal<String>) {
    let made = slot::<Signal<String>>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let text = signal("a".to_owned());
            m.set(Some(text));
            let root = cx.element();
            let page = cx.text(move || text.get(), style);
            cx.bind_layout(page, || sized(2_200.0, 2_000.0));
            cx.set_children(root, &[page]);
            root
        }
    });
    app.set_first_draws_bounded(is_bounded);
    app.set_viewport(2_200, 2_000, 1.0);
    let first = app.frame(0).expect("the first frame");
    assert!(!first.wants_next);
    (app, take(&made))
}

fn glyphs(scene: &Scene) -> Vec<([f32; 4], [f32; 4])> {
    let glyphs = testing::instances(scene).glyphs;
    glyphs.iter().map(|g| (g.bounds, g.uv)).collect()
}

/// The glyphs of each frame from the time `now` on, until none is wanted.
fn frames(app: &mut App, now: &mut i64) -> Vec<Vec<([f32; 4], [f32; 4])>> {
    let mut all = Vec::new();
    loop {
        *now += FRAME_NS;
        let frame = app.frame(*now).expect("a frame that was wanted");
        // As a host does: a queue nobody takes is made one upload, which costs new glyphs their turn.
        app.text_painter_mut().take_uploads();
        all.push(glyphs(&frame.scene));
        if !frame.wants_next {
            *now += FRAME_NS;
            assert!(app.frame(*now).is_none(), "no frame at rest");
            return all;
        }
        assert!(all.len() < 50, "the frames end");
    }
}

#[test]
fn waiting_lines_want_frames_and_then_none() {
    let page = kanji(0);
    let (mut whole, text) = shown(false);
    whole.update(|| text.set(page.clone()));
    let whole = frames(&mut whole, &mut 0);
    assert_eq!((whole.len(), whole[0].len()), (1, 300), "off by default");

    let (mut app, text) = shown(true);
    app.update(|| text.set(page));
    let bounded = frames(&mut app, &mut 0);
    assert!(bounded.len() > 1);
    assert!(bounded.windows(2).all(|two| two[0].len() < two[1].len()));
    assert_eq!(bounded.last(), whole.last());
}

/// All of a window's text is new in its first frame.
#[test]
fn the_first_frame_has_the_windows_budget() {
    let page = kanji(0);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let text = cx.text(move || page.clone(), style);
            cx.bind_layout(text, || sized(2_200.0, 2_000.0));
            text
        }
    });
    app.set_first_draws_bounded(true);
    app.set_viewport(2_200, 2_000, 1.0);
    let first = app.frame(0).expect("the first frame");
    assert_eq!((glyphs(&first.scene).len(), first.wants_next), (300, false));
}

/// Each thing that makes all of the window's text new gives one frame the larger budget.
#[test]
fn a_renewed_window_gets_its_budget_once() {
    type Renewal = (&'static str, fn(&mut App));
    let renewals: [Renewal; 5] = [
        ("a scale", |app| app.set_viewport(2_200, 2_000, 0.99)),
        ("a font scale", |app| app.set_font_scale(0.99)),
        ("a weight", |app| app.set_font_weight_adjustment(300)),
        ("a wipe", App::wipe_sensitive),
        ("memory pressure", App::clear_text_caches),
    ];
    for (what, renew) in renewals {
        let (mut app, text) = shown(true);
        let mut now = 0;
        // Few enough that the atlas holds them at two sizes, and more than a frame's budget.
        app.update(|| text.set(kanji_from(0, 7, 200)));
        assert!(frames(&mut app, &mut now).len() > 1, "{what}");
        renew(&mut app);
        let renewed = frames(&mut app, &mut now);
        assert_eq!((renewed.len(), renewed[0].len()), (1, 200), "{what}");
        app.update(|| text.set(kanji(3)));
        assert!(frames(&mut app, &mut now).len() > 1, "{what}: once");
    }
}

/// A wipe while lines wait: the next frame has the window's budget, and the text comes whole.
#[test]
fn a_wipe_while_lines_wait_starts_again() {
    let (mut app, text) = shown(true);
    app.update(|| text.set(kanji(0)));
    let first = app.frame(FRAME_NS).expect("a frame");
    assert!(first.wants_next && glyphs(&first.scene).len() < 300);
    app.wipe_sensitive();
    assert!(app.text_painter_mut().atlas().is_empty());
    let after = frames(&mut app, &mut FRAME_NS.clone());
    assert_eq!((after.len(), after[0].len()), (1, 300));
}

#[test]
fn the_accessibility_tree_does_not_wait() {
    let page = kanji(0);
    let (mut app, text) = shown(true);
    app.update(|| text.set(page.clone()));
    let first = app.frame(FRAME_NS).expect("a frame");
    assert!(first.wants_next);
    let has_it = |app: &mut App| {
        let tree = app.accessibility_tree();
        let mut nodes = tree.nodes.iter();
        nodes.any(|(_, node)| [node.label(), node.value()].contains(&Some(&page)))
    };
    assert!(app.take_accessibility_change());
    assert!(has_it(&mut app));
    frames(&mut app, &mut FRAME_NS.clone());
    assert!(
        !app.take_accessibility_change(),
        "a line that comes is no change"
    );
}

/// One line of 300 kanji: a text shows none of it in its first frame, and a field what it has.
#[test]
fn a_field_shows_the_letters_it_has() {
    for is_field in [false, true] {
        let made = slot::<Signal<EditBuffer>>();
        let m = made.clone();
        let mut app = App::new(painter(), move || {
            move |cx: &mut BuildCx| {
                let buffer = signal(EditBuffer::new("a"));
                m.set(Some(buffer));
                let root = cx.element();
                let words = move || match is_field {
                    true => String::new(),
                    false => buffer.with(|b| b.text().to_owned()),
                };
                let line = cx.text(words, style);
                cx.bind_layout(line, || sized(31_000.0, 200.0));
                if is_field {
                    let colors = || EditColors {
                        caret: INK,
                        selection: INK,
                        composing: INK,
                    };
                    cx.editable(line, buffer, || false, || true, colors);
                }
                cx.set_children(root, &[line]);
                root
            }
        });
        app.set_first_draws_bounded(true);
        app.set_viewport(31_000, 200, 1.0);
        app.frame(0).expect("the first frame");
        let buffer = take(&made);
        app.update(|| buffer.set(EditBuffer::new(&kanji(0))));
        let all = frames(&mut app, &mut 0);
        assert!(all.len() > 1);
        assert_eq!(all[0].is_empty(), !is_field, "field: {is_field}");
        assert_eq!(all.last().expect("a frame").len(), 300);
    }
}
