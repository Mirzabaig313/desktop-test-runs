//! Which texts go first, and what they may spend.

use super::*;

/// A text at 30 px and what became of it.
struct Label {
    layout: TextLayout,
    turn: TextTurn,
}

impl Label {
    fn new(p: &mut TextPainter, text: &str) -> Self {
        Label {
            layout: p.layout(text, &TextStyle::new(30.0), None),
            turn: TextTurn::default(),
        }
    }
}

/// The glyphs each of `labels` shows in one frame that draws them over `page`. Neither budget is
/// passed by more than a glyph.
fn over(p: &mut TextPainter, page: &TextLayout, labels: &mut [Label]) -> Vec<usize> {
    let mut scene = Scene::default();
    p.begin_frame(FirstDraws::Frame);
    p.draw_layout(&mut scene, page, AT, INK);
    let shown = labels.iter_mut().map(|label| {
        let before = drawn(&scene);
        p.draw_text_layout(&mut scene, &label.layout, AT, 1.0, INK, &mut label.turn);
        drawn(&scene) - before
    });
    let shown = shown.collect();
    p.take_uploads();
    let [page_last, turn_last] = p.frame_work.before_last;
    assert!(page_last < FRAME_GLYPH_WORK && turn_last < TURN_GLYPH_WORK);
    shown
}

/// 60 crafted glyphs take 20 frames. The texts over them come one a frame, from the last, and one
/// whose letters change is not away for a frame.
#[test]
fn texts_over_a_crafted_page_come_one_a_frame() {
    let text = kanji(60);
    let mut p = TextPainter::new(hostile_font(&text, HOSTILE_POINTS));
    let hostile = page(&mut p, &text, 32.0);
    let mut none = [];
    over(&mut p, &hostile, &mut none);
    let mut labels = ["Delete", "it", "Cancel"].map(|text| Label::new(&mut p, text));
    let shown: Vec<_> = (0..4)
        .map(|_| over(&mut p, &hostile, &mut labels))
        .collect();
    assert_eq!(shown, [[0, 0, 0], [0, 0, 6], [0, 2, 6], [6, 2, 6]]);
    labels[0].layout = p.layout("Rename", &TextStyle::new(30.0), None);
    assert_eq!(over(&mut p, &hostile, &mut labels), [6, 2, 6]);
    assert!(p.owes_glyphs(), "the page goes on");
    let mut count = 5;
    while p.owes_glyphs() {
        over(&mut p, &hostile, &mut labels);
        count += 1;
    }
    assert!((15..=21).contains(&count), "{count} frames");
}

/// What the texts that go first spend together ends at a budget of its own, and a long text that
/// was on screen does not go first.
#[test]
fn going_first_has_an_end() {
    let text = kanji(12);
    let mut p = TextPainter::new(hostile_font(&text, HOSTILE_POINTS));
    let crafted: Vec<String> = text.chars().map(String::from).collect();
    let hostile = page(&mut p, &crafted[..10].concat(), 32.0);
    let nothing = p.layout("a", &TextStyle::new(30.0), None);
    let mut labels = ["aa", "bb"].map(|text| Label::new(&mut p, text));
    assert_eq!(over(&mut p, &nothing, &mut labels), [2, 2]);
    // Both turn into crafted letters as the page comes: one is paid for, and the other waits.
    for (label, letter) in labels.iter_mut().zip(&crafted[10..]) {
        label.layout = p.layout(letter, &TextStyle::new(32.0), None);
    }
    assert_eq!(over(&mut p, &hostile, &mut labels), [1, 0]);

    let mut p = TextPainter::new(font());
    let long = "a".repeat(MAX_LABEL_GLYPHS + 1);
    for (count, shown) in [(MAX_LABEL_GLYPHS, true), (MAX_LABEL_GLYPHS + 1, false)] {
        let mut label = [Label::new(&mut p, &long[..count])];
        over(&mut p, &nothing, &mut label);
        let next = format!("{}{}", &long[..count - 1], if shown { "x" } else { "y" });
        label[0].layout = p.layout(&next, &TextStyle::new(30.0), None);
        p.begin_frame(FirstDraws::Frame);
        spend_all(&mut p);
        let Label { layout, turn } = &mut label[0];
        let mut scene = Scene::default();
        p.draw_text_layout(&mut scene, layout, AT, 1.0, INK, turn);
        assert_eq!(drawn(&scene) > 0, shown, "{count} letters");
    }
}

/// While lines wait, a letter that the atlas has at another position leaves them the budget, and
/// gets its own when none waits.
#[test]
fn a_stand_in_leaves_the_budget_to_lines() {
    let mut p = TextPainter::new(font());
    let moving = p.layout("Network", &TextStyle::new(32.0), None);
    frame(&mut p, &moving, FirstDraws::All);
    let waiting = p.layout("xyz", &TextStyle::new(32.0), None);
    p.begin_frame(FirstDraws::Frame);
    spend_all(&mut p);
    p.draw_layout(&mut Scene::default(), &waiting, AT, INK);
    let before = p.rasterised();
    let mut counts = Vec::new();
    for _ in 0..3 {
        let mut scene = Scene::default();
        p.begin_frame(FirstDraws::Frame);
        p.draw_layout(&mut scene, &moving, (4.5, 4.0), INK);
        let moved = p.rasterised() - before;
        p.draw_layout(&mut scene, &waiting, (4.0, 90.0), INK);
        counts.push((moved, drawn(&scene), p.owes_glyphs()));
    }
    let [(0, 10, true), (own, 10, false), (last, 10, false)] = counts[..] else {
        panic!("{counts:?}");
    };
    assert!(own > 3 && own == last, "{counts:?}");
}

/// A page of more emoji without room than the painter keeps whatever their age is drawn once, and
/// a text behind it comes, whoever draws it.
#[test]
fn a_page_without_room_keeps_no_text_away() {
    let count = room::UNPACKABLE_KEPT + 400;
    let text = kanji(count);
    let base = full_bytes();
    let plain = font();
    let png = png_rgba(16, 16, &[200; 16 * 16 * 4]);
    let glyphs: Vec<_> = text
        .chars()
        .map(|c| glyph_of(&plain, c).expect("the font has it"))
        .collect();
    let mut sorted = glyphs.clone();
    sorted.sort_unstable();
    let glyphs: Vec<_> = sorted
        .iter()
        .map(|g| CbdtGlyph::of(*g, &png, 0, 14))
        .collect();
    let font = Font::from_bytes(with_cbdt(&base, 16, &glyphs), 0).expect("the font loads");
    let mut p = TextPainter::new(font);
    p.color_atlas_sizes = (128, 128);
    let emoji = page(&mut p, &text, 51.0);
    let cancel = p.layout("Cancel", &TextStyle::new(30.0), None);
    let mut frames = 0;
    let shown = loop {
        let mut scene = Scene::default();
        p.begin_frame(FirstDraws::Frame);
        p.draw_layout(&mut scene, &emoji, AT, INK);
        p.draw_layout(&mut scene, &cancel, AT, INK);
        p.take_uploads();
        frames += 1;
        if !p.owes_glyphs() {
            break testing::instances(&scene).glyphs.len();
        }
        assert!(frames < 1_000, "the frames end");
    };
    println!("{count} emoji of which few fit: {frames} frames");
    assert_eq!(shown, 6);
    assert_eq!(p.rasterised(), count + 6);
}
