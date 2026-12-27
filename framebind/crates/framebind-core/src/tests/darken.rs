//! `Visual::darken`, seen through `App::frame`: the walk hands it down the tree and sets it on
//! the scene before each element pushes, and the scene darkens what it stores.

use super::{CARD, EDGE, FONT, INK, PAGE, ROOT_BG, SHADE, body, filled, lin, placed};
use crate::testing::{self, InstanceData};
use crate::{
    App, BuildCx, EditBuffer, EditColors, ElementId, IconData, Key, KeyEvent, Modifiers, PaintRect,
    ShadowStyle, Visual, signal,
};
use framebind_render::color::Rgba;
use framebind_render::geometry::Rect;
use framebind_render::scene::{Quad, Scene};
use framebind_text::{ChainFont, FaceName, FontCollection, TextPainter, TextStyle};

const CARET: Rgba = Rgba(10, 200, 10, 255);
const SELECTION: Rgba = Rgba(30, 90, 200, 120);
const COMPOSING: Rgba = Rgba(200, 30, 90, 255);
const RING: Rgba = Rgba(250, 10, 250, 255);
const DOT: IconData = IconData::new("dot", 24.0, &["M4 4h16v16H4z"], None);
const NO_KEYS: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};

/// A colour emoji font (a subset of Noto Color Emoji, COLRv1) for the colour glyph.
const EMOJI_FONT: &[u8] =
    include_bytes!("../../../framebind-text/tests/fixtures/NotoColorEmoji-COLRv1-subset.ttf");
const GRINNING_FACE: &str = "\u{1F600}";

/// The factor of byte `b`: `1 - b / 255`, as the scene computes it.
fn factor(b: u32) -> f32 {
    1.0 - b as f32 / 255.0
}

/// `0.3` is 77 steps of 1/255.
fn k77() -> f32 {
    factor(77)
}

/// `c` in linear premultiplied form, its red, green and blue times `k`, its alpha left.
fn dark(c: Rgba, k: f32) -> [f32; 4] {
    times(lin(c), k)
}

/// A painter whose fonts hold the text font and the colour emoji font.
fn emoji_painter() -> TextPainter {
    let font = |file: &str, langs| ChainFont::new(file.to_owned(), FaceName::Index(0), langs);
    let emoji = font("emoji.ttf", vec!["und-Zsye".to_owned()]);
    let load = |file: &str| match file {
        "text.ttf" => Some(FONT.to_vec()),
        "emoji.ttf" => Some(EMOJI_FONT.to_vec()),
        _ => None,
    };
    let fonts = FontCollection::from_chain(font("text.ttf", vec![]), vec![emoji], None, load)
        .expect("the fixture fonts form a collection");
    TextPainter::with_collection(fonts)
}

/// A 400 × 800 dp window whose root, in the clear colour, holds `children(cx)`.
fn app_of(children: impl Fn(&mut BuildCx) -> Vec<ElementId> + 'static) -> App {
    let mut app = App::new(emoji_painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || filled(ROOT_BG));
            let kids = children(cx);
            cx.set_children(root, &kids);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app
}

/// A box of `size` (x, y, w, h in dp) with `visual`.
fn boxed(cx: &mut BuildCx, size: (f32, f32, f32, f32), visual: Visual) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, move || placed(size.0, size.1, size.2, size.3));
    cx.bind_visual(e, move || visual);
    e
}

fn instances_of(app: &mut App) -> InstanceData {
    testing::instances(&app.frame(0).expect("a frame").scene)
}

/// The quads' fill colours, in push order.
fn fills(app: &mut App) -> Vec<[f32; 4]> {
    instances_of(app).quads.iter().map(|q| q.fill).collect()
}

/// Every instance field of every kind, as text.
fn text_of(i: &InstanceData) -> String {
    format!(
        "{:?}\n{:?}\n{:?}\n{:?}\n{:?}",
        i.shadows, i.quads, i.lines, i.glyphs, i.color_glyphs
    )
}

/// A holder, darkened by `d` when given, holding a card with a shadow and a border, a text, an
/// emoji, an icon, a canvas that fills a box, draws a line and casts a shadow, and an editor
/// with a selection, a composing underline and a caret.
fn every_kind(d: Option<f32>) -> App {
    app_of(move |cx| {
        let page = filled(PAGE);
        let holder = boxed(
            cx,
            (0.0, 0.0, 360.0, 700.0),
            d.map_or(page, |d| page.darken(d)),
        );
        let card = boxed(
            cx,
            (10.0, 10.0, 100.0, 100.0),
            filled(CARD)
                .radii([8.0; 4])
                .border((2.0, EDGE))
                .shadow(ShadowStyle::new(4.0, 6.0, SHADE)),
        );
        let text = cx.text(|| "Hello".to_owned(), body);
        cx.bind_layout(text, || placed(10.0, 120.0, 200.0, 24.0));
        let emoji = cx.text(|| GRINNING_FACE.to_owned(), || (TextStyle::new(32.0), INK));
        cx.bind_layout(emoji, || placed(10.0, 150.0, 100.0, 48.0));
        let icon = cx.icon(DOT, 24.0, || INK);
        cx.bind_layout(icon, || placed(220.0, 10.0, 24.0, 24.0));
        let canvas = cx.canvas(placed(10.0, 210.0, 120.0, 60.0), |p| {
            p.fill_rect(PaintRect::new(4.0, 4.0, 40.0, 20.0), [4.0; 4], CARD);
            p.line((4.0, 40.0), (100.0, 40.0), 2.0, EDGE);
            p.shadow(
                PaintRect::new(60.0, 4.0, 40.0, 20.0),
                4.0,
                ShadowStyle::new(2.0, 3.0, SHADE),
            );
        });
        let buffer = signal({
            let mut b = EditBuffer::new("Edit me, composing text");
            b.set_composing_region_utf16(8, 17);
            b.set_selection_utf16(0, 4);
            b
        });
        let editor = cx.text(String::new, body);
        cx.bind_layout(editor, || placed(10.0, 290.0, 200.0, 24.0));
        cx.editable(
            editor,
            buffer,
            || false,
            || true,
            || EditColors::new(CARET, SELECTION, COMPOSING),
        );
        cx.set_children(holder, &[card, text, emoji, icon, canvas, editor]);
        vec![holder]
    })
}

/// `plain`'s red, green and blue times `k`, its alpha as it is.
fn times(plain: [f32; 4], k: f32) -> [f32; 4] {
    [plain[0] * k, plain[1] * k, plain[2] * k, plain[3]]
}

#[test]
fn a_subtree_darkens_every_kind_it_pushes() {
    let k = k77();
    let plain = instances_of(&mut every_kind(None));
    let shade = instances_of(&mut every_kind(Some(0.3)));
    // The tree pushes every kind, the editor's marks and the colour glyph among them.
    let plain_fills: Vec<_> = plain.quads.iter().map(|q| q.fill).collect();
    for c in [CARET, SELECTION, COMPOSING] {
        assert!(plain_fills.contains(&lin(c)), "an editor mark of {c:?}");
    }
    assert!(!plain.glyphs.is_empty() && !plain.lines.is_empty());
    assert!(plain.shadows.len() >= 2, "the card's and the canvas's");
    assert!(
        !plain.color_glyphs.is_empty(),
        "the emoji is a colour glyph"
    );
    assert_eq!(shade.quads.len(), plain.quads.len());
    for (d, p) in shade.quads.iter().zip(&plain.quads) {
        assert_eq!(d.fill, times(p.fill, k), "a quad's fill");
        assert_eq!(d.border, times(p.border, k), "a quad's border");
        let mut same = *d;
        (same.fill, same.border) = (p.fill, p.border);
        assert_eq!(format!("{same:?}"), format!("{p:?}"), "geometry is kept");
    }
    assert_eq!(shade.shadows.len(), plain.shadows.len());
    for (d, p) in shade.shadows.iter().zip(&plain.shadows) {
        assert_eq!(d.color, times(p.color, k), "a shadow");
    }
    assert_eq!(shade.lines.len(), plain.lines.len());
    for (d, p) in shade.lines.iter().zip(&plain.lines) {
        assert_eq!(d.color, times(p.color, k), "a line");
    }
    assert_eq!(shade.glyphs.len(), plain.glyphs.len());
    for (d, p) in shade.glyphs.iter().zip(&plain.glyphs) {
        assert_eq!(d.color, times(p.color, k), "a glyph or icon");
    }
    assert_eq!(shade.color_glyphs.len(), plain.color_glyphs.len());
    for (d, p) in shade.color_glyphs.iter().zip(&plain.color_glyphs) {
        assert!(
            format!("{d:?}").contains(&format!("color_factor: {k:?}")),
            "{d:?}"
        );
        assert!(format!("{p:?}").contains("color_factor: 1.0"), "{p:?}");
    }
}

#[test]
fn darken_zero_draws_as_no_binding() {
    let none = text_of(&instances_of(&mut every_kind(None)));
    let zero = text_of(&instances_of(&mut every_kind(Some(0.0))));
    assert_eq!(zero, none);
}

#[test]
fn a_sibling_after_the_subtree_is_not_darkened() {
    let mut app = app_of(|cx| {
        let holder = boxed(cx, (0.0, 0.0, 100.0, 100.0), filled(PAGE).darken(0.3));
        let inner = boxed(cx, (0.0, 0.0, 50.0, 50.0), filled(EDGE));
        cx.set_children(holder, &[inner]);
        let sibling = boxed(cx, (0.0, 200.0, 100.0, 100.0), filled(CARD));
        vec![holder, sibling]
    });
    let k = k77();
    assert_eq!(fills(&mut app), [dark(PAGE, k), dark(EDGE, k), lin(CARD)]);
}

#[test]
fn nested_darkens_compose_as_two_layers() {
    let mut app = app_of(|cx| {
        let outer = boxed(cx, (0.0, 0.0, 100.0, 100.0), filled(PAGE).darken(0.5));
        let inner = boxed(cx, (0.0, 0.0, 50.0, 50.0), filled(CARD).darken(0.5));
        cx.set_children(outer, &[inner]);
        vec![outer]
    });
    // 0.5 over 0.5 is 0.75: 191 steps of 1/255. The outer box keeps its own 0.5, 128 steps.
    assert_eq!(
        fills(&mut app),
        [dark(PAGE, factor(128)), dark(CARD, factor(191))]
    );
}

#[test]
fn one_darken_reaches_the_scene_unchanged() {
    let mut app = app_of(|cx| {
        vec![boxed(
            cx,
            (0.0, 0.0, 100.0, 100.0),
            filled(PAGE).darken(0.3),
        )]
    });
    // The same box pushed by hand under `Scene::set_darken(0.3)`: nothing is composed with 0.
    let mut by_hand = Scene::default();
    by_hand.set_darken(0.3);
    by_hand.push_quad(Quad {
        bounds: Rect {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
        },
        radii: [0.0; 4],
        fill: PAGE,
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    });
    let want = testing::instances(&by_hand).quads[0].fill;
    assert_eq!(fills(&mut app), [want]);
}

#[test]
fn darken_and_opacity_compose() {
    let k = k77();
    let mut faded_page = app_of(|cx| {
        vec![boxed(
            cx,
            (0.0, 0.0, 100.0, 100.0),
            filled(PAGE).opacity(0.5).darken(0.3),
        )]
    });
    assert_eq!(fills(&mut faded_page), [dark(Rgba(30, 40, 50, 128), k)]);
    // The darken is above the opacity here, and the result is the same.
    let mut faded_child = app_of(|cx| {
        let holder = boxed(cx, (0.0, 0.0, 100.0, 100.0), Visual::default().darken(0.3));
        let child = boxed(cx, (0.0, 0.0, 50.0, 50.0), filled(CARD).opacity(0.5));
        cx.set_children(holder, &[child]);
        vec![holder]
    });
    assert_eq!(fills(&mut faded_child), [dark(Rgba(200, 200, 200, 128), k)]);
}

#[test]
fn an_on_top_element_takes_no_ancestor_darken() {
    let mut app = app_of(|cx| {
        let holder = boxed(cx, (0.0, 0.0, 300.0, 300.0), filled(PAGE).darken(0.3));
        let top = boxed(cx, (0.0, 0.0, 50.0, 50.0), filled(CARD));
        cx.set_on_top(top, true);
        cx.set_children(holder, &[top]);
        vec![holder]
    });
    assert_eq!(fills(&mut app), [dark(PAGE, k77()), lin(CARD)]);
}

#[test]
fn an_on_top_elements_own_darken_still_applies() {
    let mut app = app_of(|cx| {
        let holder = boxed(cx, (0.0, 0.0, 300.0, 300.0), filled(PAGE).darken(0.3));
        let top = boxed(cx, (0.0, 0.0, 50.0, 50.0), filled(CARD).darken(0.5));
        cx.set_on_top(top, true);
        // Its own subtree composes with it as usual.
        let inner = boxed(cx, (0.0, 0.0, 20.0, 20.0), filled(EDGE).darken(0.5));
        cx.set_children(top, &[inner]);
        cx.set_children(holder, &[top]);
        vec![holder]
    });
    // 0.5 alone: not composed with the holder's 0.3 (which would be 0.65, 166 steps).
    assert_eq!(
        fills(&mut app),
        [
            dark(PAGE, k77()),
            dark(CARD, factor(128)),
            dark(EDGE, factor(191))
        ]
    );
}

#[test]
fn the_focus_ring_takes_no_ancestor_darken() {
    let mut app = app_of(|cx| {
        let holder = boxed(cx, (0.0, 0.0, 300.0, 300.0), filled(PAGE).darken(0.3));
        let button = boxed(
            cx,
            (20.0, 20.0, 100.0, 50.0),
            filled(CARD).darken(0.3).focus_ring(RING),
        );
        cx.on_tap(button, || {});
        cx.set_children(holder, &[button]);
        vec![holder]
    });
    app.frame(0).expect("a frame");
    assert!(app.key_event(KeyEvent::new(Key::Tab, NO_KEYS)));
    let quads = instances_of(&mut app).quads;
    // The ring is the quad with a border and no fill; the last element the walk painted is
    // darkened, so the ring is where a missing reset shows.
    let ring: Vec<_> = quads.iter().filter(|q| q.border[3] > 0.0).collect();
    assert_eq!(ring.len(), 1, "one ring: {quads:?}");
    assert_eq!(ring[0].border, lin(RING));
    assert_eq!(ring[0].fill, [0.0; 4]);
    let boxes: Vec<_> = quads.iter().filter(|q| q.border[3] == 0.0).collect();
    assert_eq!(boxes[0].fill, dark(PAGE, k77()));
}

#[test]
fn a_darkened_clear_coloured_background_is_kept() {
    let mut app = app_of(|cx| {
        vec![boxed(
            cx,
            (0.0, 0.0, 100.0, 100.0),
            filled(ROOT_BG).darken(0.3),
        )]
    });
    // It is not the clear colour on screen once darkened, so it is drawn.
    assert_eq!(fills(&mut app), [dark(ROOT_BG, k77())]);
    // Undarkened, a background in the clear colour is dropped, the root's own included.
    let mut plain = app_of(|cx| vec![boxed(cx, (0.0, 0.0, 100.0, 100.0), filled(ROOT_BG))]);
    assert_eq!(fills(&mut plain), Vec::<[f32; 4]>::new());
}

#[test]
fn darken_leaves_the_accessibility_tree_alone() {
    // The tree is built from what the last frame drew, so each app draws one first.
    let tree = |d| {
        let mut app = every_kind(d);
        app.frame(0).expect("frame");
        format!("{:?}", app.accessibility_tree())
    };
    let darkened = tree(Some(0.3));
    assert!(darkened.contains("Hello"), "the text is in the tree");
    assert_eq!(darkened, tree(None));
}

#[test]
fn bad_darken_values_clamp_or_vanish() {
    for (given, byte) in [
        (f32::NAN, 0),
        (f32::NEG_INFINITY, 0),
        (-1.0, 0),
        (f32::INFINITY, 255),
        (2.0, 255),
    ] {
        let mut app = app_of(move |cx| {
            vec![boxed(
                cx,
                (0.0, 0.0, 100.0, 100.0),
                filled(PAGE).darken(given),
            )]
        });
        assert_eq!(fills(&mut app), [dark(PAGE, factor(byte))], "{given}");
    }
}

#[test]
fn the_walk_leaves_the_scene_undarkened() {
    let mut app = app_of(|cx| {
        vec![boxed(
            cx,
            (0.0, 0.0, 100.0, 100.0),
            filled(PAGE).darken(0.3),
        )]
    });
    let mut scene = app.frame(0).expect("a frame").scene;
    // A primitive pushed into the frame's scene afterwards is not darkened by what was left.
    scene.push_quad(Quad {
        bounds: Rect {
            x: 200.0,
            y: 200.0,
            w: 10.0,
            h: 10.0,
        },
        radii: [0.0; 4],
        fill: CARD,
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    });
    let quads = testing::instances(&scene).quads;
    assert_eq!(quads.last().expect("the quad").fill, lin(CARD));
}
