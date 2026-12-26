//! Which text gets its new letters first: a label that is on screen, the texts over a page that
//! fills for a long time, and those behind one that moves.

use framebind_text::TextPainter;

use super::super::placed;
use super::*;
use crate::Transform;

/// A text, its size in px, its weight and where it is moved to.
type Look = (String, f32, u16, f32);

/// The height of a text's box, in px: each is drawn in one of its own.
const BOX_PX: f32 = 20_000.0;

/// An app of `N` texts, painted in this order.
struct Texts<const N: usize> {
    app: App,
    looks: [Signal<Look>; N],
    now: i64,
}

impl<const N: usize> Texts<N> {
    /// Draws `texts`, each of 40 px, to the last letter.
    fn new(texts: [&str; N], field: Option<usize>) -> Self {
        let made = slot::<[Signal<Look>; N]>();
        let m = made.clone();
        let texts = texts.map(str::to_owned);
        // Room for a page that takes many frames.
        let painter = TextPainter::with_atlas(font(), 4_096, 4_096);
        let mut app = App::new(painter, move || {
            move |cx: &mut BuildCx| {
                let looks = texts.map(|text| signal((text, 40.0, 400, 0.0)));
                m.set(Some(looks));
                let root = cx.element();
                let elements: Vec<_> = (0..N)
                    .map(|i| element(cx, looks[i], i, field == Some(i)))
                    .collect();
                cx.set_children(root, &elements);
                root
            }
        });
        app.set_first_draws_bounded(true);
        app.set_viewport(2_300, 100, 1.0);
        let looks = take(&made);
        let mut texts = Texts { app, looks, now: 0 };
        while texts.frame().1 {}
        texts
    }

    /// The glyphs of each text in the next frame, and whether another is wanted.
    fn frame(&mut self) -> ([usize; N], bool) {
        self.now += FRAME_NS;
        let frame = self.app.frame(self.now).expect("a frame that was wanted");
        self.app.text_painter_mut().take_uploads();
        let mut counts = [0; N];
        for (bounds, _) in glyphs(&frame.scene) {
            counts[(bounds[1] / BOX_PX) as usize] += 1;
        }
        (counts, frame.wants_next)
    }

    fn set(&mut self, i: usize, text: &str, px: f32, weight: u16) {
        let look = self.looks[i];
        self.app
            .update(|| look.set((text.to_owned(), px, weight, 0.0)));
    }

    fn change(&mut self, i: usize, change: impl FnOnce(&mut Look)) {
        let look = self.looks[i];
        self.app.update(|| look.update(change));
    }
}

/// The text `look` in the `i`th box, as a field or not.
fn element(cx: &mut BuildCx, look: Signal<Look>, i: usize, is_field: bool) -> crate::ElementId {
    let style = move || {
        let (px, weight) = look.with(|l| (l.1, l.2));
        (TextStyle::new(px).with_weight(weight), INK)
    };
    let text = move || look.with(|l| l.0.clone());
    let words = move || if is_field { String::new() } else { text() };
    let element = cx.text(words, style);
    if is_field {
        let buffer = signal(EditBuffer::new(&text()));
        crate::effect(move || buffer.set(EditBuffer::new(&text())));
        let colors = || EditColors {
            caret: Rgba(0, 0, 0, 0),
            selection: INK,
            composing: INK,
        };
        cx.editable(element, buffer, || false, || true, colors);
    }
    let holder = cx.element();
    cx.bind_transform(holder, move || {
        Transform::translate(look.with(|l| l.3), 0.0)
    });
    cx.bind_layout(element, move || {
        placed(0.0, BOX_PX * i as f32, 2_260.0, BOX_PX)
    });
    cx.set_children(holder, &[element]);
    holder
}

/// A label whose weight or letters change in the frame that new pages are painted above and below
/// it is in that frame.
#[test]
fn a_label_on_screen_stays() {
    for (text, weight) in [("Settings", 700), ("Networks", 400)] {
        let mut app = Texts::new(["", "Settings", "", "Settings"], None);
        app.set(0, &kanji_from(0, 1, 500), 51.0, 400);
        app.set(1, text, 40.0, weight);
        app.set(2, &kanji_from(500, 1, 500), 51.0, 400);
        app.set(3, text, 40.0, weight);
        let mut frames = 0;
        loop {
            let ([above, label, below, last], wants) = app.frame();
            frames += 1;
            assert_eq!([label, last], [8, 8], "{text} in frame {frames}");
            if !wants {
                assert_eq!([above, below], [500, 500]);
                break;
            }
        }
        assert!(frames > 3, "{frames}");
    }
}

/// A page of 1,400 kanji takes many frames. The texts of a dialog over it come one in each frame
/// from its second on, the last painted first, and those of a list painted before it do not hold
/// them.
#[test]
fn a_dialog_over_a_long_page_comes() {
    let mut app = Texts::new(["", "", "", "", ""], None);
    app.set(0, &kanji_from(0, 1, 1_300), 100.0, 400);
    app.frame();
    app.set(1, &kanji_from(1_300, 1, 100), 100.0, 400);
    app.frame();
    let dialog = ["Delete it?", "\u{524A}\u{9664}\u{3059}\u{308B}", "Cancel"];
    for (i, text) in dialog.iter().enumerate() {
        app.set(2 + i, text, 60.0, 700);
    }
    let shown: Vec<[usize; 3]> = (0..4)
        .map(|_| {
            let ([.., title, body, button], wants) = app.frame();
            assert!(wants);
            [title, body, button]
        })
        .collect();
    assert_eq!(shown, [[0, 0, 0], [0, 0, 6], [0, 4, 6], [9, 4, 6]]);
    let mut more = 0;
    while app.frame().1 {
        more += 1;
    }
    assert!(more > 2, "the page went on for {more} frames");
}

/// A field over such a page, with another one painted after it, shows its letters in its second
/// frame, and a letter typed later in the frame of its own.
#[test]
fn a_field_over_a_long_page_does_not_wait() {
    let mut app = Texts::new(["", "", ""], Some(1));
    app.set(0, &kanji_from(0, 1, 1_400), 100.0, 400);
    app.set(2, &kanji_from(1_400, 1, 200), 100.0, 400);
    app.frame();
    app.set(1, "\u{2022}\u{2022}\u{2022}", 60.0, 400);
    assert_eq!(app.frame().0[1], 0);
    assert_eq!(app.frame().0[1], 3);
    app.set(1, "\u{2022}\u{2022}\u{2022}K", 60.0, 400);
    let ([page, field, _], wants) = app.frame();
    assert!(wants && page < 1_400);
    assert_eq!(field, 4);
}

/// A page that slides sideways needs its letters at new positions, and one that grows needs new
/// letters, in every frame. A text behind it comes in its second frame.
#[test]
fn a_text_behind_a_moving_one_comes() {
    let slide: fn(&mut Look) = |l| l.3 += 0.3;
    let grow: fn(&mut Look) = |l| l.1 += 1.0;
    for (what, change) in [("slides", slide), ("grows", grow)] {
        let mut app = Texts::new(["", ""], None);
        app.set(0, &kanji_from(0, 1, 200), 100.0, 400);
        while app.frame().1 {}
        app.set(1, "Cancel", 60.0, 700);
        let shown: Vec<[usize; 2]> = (0..4)
            .map(|_| {
                app.change(0, change);
                app.frame().0
            })
            .collect();
        assert!(shown[1..].iter().all(|s| s[1] == 6), "{what}: {shown:?}");
        if what == "slides" {
            assert!(shown.iter().all(|s| s[0] == 200), "{shown:?}");
        }
    }
}

/// A label that a canvas draws stays too, while a page painted before the canvas fills.
#[test]
fn a_canvas_label_stays() {
    let made = slot::<Signal<bool>>();
    let m = made.clone();
    let page = kanji(0);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let is_new = signal(false);
            m.set(Some(is_new));
            let root = cx.element();
            let page = cx.text(
                move || {
                    if is_new.get() {
                        page.clone()
                    } else {
                        String::new()
                    }
                },
                style,
            );
            cx.bind_layout(page, || placed(0.0, 0.0, 2_300.0, 2_000.0));
            let labels = cx.canvas(placed(0.0, 2_000.0, 2_300.0, 200.0), move |p| {
                let text = if is_new.get() { "Networks" } else { "Settings" };
                p.text(text, (4.0, 4.0), &TextStyle::new(40.0), INK);
            });
            cx.set_children(root, &[page, labels]);
            root
        }
    });
    app.set_first_draws_bounded(true);
    app.set_viewport(2_300, 2_200, 1.0);
    app.frame(0).expect("the first frame");
    let is_new = take(&made);
    app.update(|| is_new.set(true));
    let mut now = 0;
    let all = frames(&mut app, &mut now);
    assert!(all.len() > 1);
    for frame in &all {
        let label = frame.iter().filter(|(bounds, _)| bounds[1] >= 2_000.0);
        assert_eq!(label.count(), 8);
    }
    assert_eq!(all.last().expect("a frame").len(), 308);
}
