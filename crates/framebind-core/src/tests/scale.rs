//! A scale in `bind_transform`, checked on the scene the paint walk makes: boxes, lengths, text,
//! icons, canvases, clips and the focus ring follow it, and a tree with no scale is drawn as it
//! always was.

use super::{INK, ROOT_BG, body, filled, painter, placed};
use crate::testing;
use crate::{
    App, BuildCx, EditBuffer, EditColors, ElementId, IconData, Key, KeyEvent, Modifiers, PaintRect,
    ShadowStyle, Signal, Transform, Visual, signal,
};
use framebind_render::color::Rgba;
use framebind_render::instances::GlyphInstance;

const BOX: Rgba = Rgba(200, 100, 50, 255);
const EDGE: Rgba = Rgba(50, 60, 70, 255);
const SHADE: Rgba = Rgba(0, 0, 0, 128);
const CARET: Rgba = Rgba(10, 200, 10, 255);
const SELECTION: Rgba = Rgba(30, 90, 200, 120);
const COMPOSING: Rgba = Rgba(200, 30, 90, 255);
const NO_KEYS: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};

/// A 400 × 800 dp window at `scale`: a root, and in it a 200 × 200 dp holder at (0, 0) that
/// `bind` may bind a transform to and that holds `children(cx)`.
pub(super) fn build_app(
    scale: f32,
    bind: impl Fn(&mut BuildCx, ElementId) + 'static,
    children: impl Fn(&mut BuildCx) -> Vec<ElementId> + 'static,
) -> App {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || filled(ROOT_BG));
            let holder = cx.element();
            cx.bind_layout(holder, || placed(0.0, 0.0, 200.0, 200.0));
            let kids = children(cx);
            cx.set_children(holder, &kids);
            bind(cx, holder);
            cx.set_children(root, &[holder]);
            root
        }
    });
    app.set_viewport((400.0 * scale) as u32, (800.0 * scale) as u32, scale);
    app
}

/// `build_app` with the holder bound to `transform`, or to nothing.
pub(super) fn app_with(
    scale: f32,
    transform: Option<Transform>,
    children: impl Fn(&mut BuildCx) -> Vec<ElementId> + 'static,
) -> App {
    let bind = move |cx: &mut BuildCx, holder: ElementId| {
        if let Some(t) = transform {
            cx.bind_transform(holder, move || t);
        }
    };
    build_app(scale, bind, children)
}

/// A 100 × 100 dp box at (0, 0) with a fill, round corners, a border and a shadow.
fn styled_box(cx: &mut BuildCx) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || placed(0.0, 0.0, 100.0, 100.0));
    cx.bind_visual(e, || {
        Visual::default()
            .background(BOX)
            .radii([10.0, 12.0, 14.0, 16.0])
            .border((4.0, EDGE))
            .shadow(ShadowStyle::new(6.0, 8.0, SHADE))
    });
    e
}

fn one_box(cx: &mut BuildCx) -> Vec<ElementId> {
    vec![styled_box(cx)]
}

#[test]
fn a_scaled_box_is_drawn_halved_about_the_centre() {
    let mut app = app_with(2.0, Some(Transform::scale(0.5)), one_box);
    let i = testing::instances(&app.frame(0).expect("a frame").scene);
    let (q, sh) = (i.quads.last().expect("the box"), &i.shadows[0]);
    // The holder is (0, 0, 200, 200); its centre (100, 100) stays; the child at (0, 0) of
    // 100 × 100 is drawn at (50, 50) of 50 × 50 dp, which is twice that in px.
    assert_eq!(q.bounds, [100.0, 100.0, 100.0, 100.0]);
    assert_eq!(q.radii, [10.0, 12.0, 14.0, 16.0], "halved dp, doubled px");
    assert_eq!(q.border_width, 4.0);
    assert_eq!(sh.bounds, [100.0, 106.0, 100.0, 100.0]);
    assert_eq!((sh.blur, sh.radius), (8.0, 10.0));
}

#[test]
fn a_scale_about_the_top_left_keeps_it() {
    let mut app = app_with(1.0, Some(Transform::scale_about(0.5, (0.0, 0.0))), one_box);
    let i = testing::instances(&app.frame(0).expect("a frame").scene);
    assert_eq!(
        i.quads.last().expect("the box").bounds,
        [0.0, 0.0, 50.0, 50.0]
    );
}

#[test]
fn a_scale_then_translation_moves_the_box() {
    let mut app = app_with(
        1.0,
        Some(Transform::scale_about(0.5, (0.0, 0.0)).then_translate(30.0, 10.0)),
        one_box,
    );
    let i = testing::instances(&app.frame(0).expect("a frame").scene);
    assert_eq!(
        i.quads.last().expect("the box").bounds,
        [30.0, 10.0, 50.0, 50.0]
    );
}

#[test]
fn a_scale_above_one_enlarges_about_the_pivot() {
    let mut app = app_with(1.0, Some(Transform::scale_about(2.0, (1.0, 1.0))), one_box);
    let i = testing::instances(&app.frame(0).expect("a frame").scene);
    // The holder's bottom-right corner (200, 200) stays; the box's corner (0, 0) goes to
    // (200 - 2 * 200, 200 - 2 * 200) = (-200, -200).
    assert_eq!(
        i.quads.last().expect("the box").bounds,
        [-200.0, -200.0, 200.0, 200.0]
    );
}

/// A holder inside the holder, 100 × 100 dp at (0, 0), that binds `inner`, with a box in it.
fn nested(inner: Transform) -> impl Fn(&mut BuildCx) -> Vec<ElementId> {
    move |cx| {
        let middle = cx.element();
        cx.bind_layout(middle, || placed(0.0, 0.0, 100.0, 100.0));
        cx.bind_transform(middle, move || inner);
        let leaf = styled_box(cx);
        cx.set_children(middle, &[leaf]);
        vec![middle]
    }
}

#[test]
fn nested_scales_compose_about_each_pivot_as_drawn() {
    let mut app = app_with(
        1.0,
        Some(Transform::scale(0.5)),
        nested(Transform::scale(0.5)),
    );
    let i = testing::instances(&app.frame(0).expect("a frame").scene);
    // The outer scale draws the middle box at (50, 50, 50, 50), centre (75, 75). The inner
    // scale then halves the 100 × 100 leaf (drawn at 0.5, so 50 × 50) about that centre:
    // 25 × 25, at (62.5, 62.5).
    assert_eq!(
        i.quads.last().expect("the leaf").bounds,
        [62.5, 62.5, 25.0, 25.0]
    );
}

#[test]
fn a_translation_under_a_scale_scales_with_it() {
    let mut app = app_with(
        1.0,
        Some(Transform::scale_about(0.5, (0.0, 0.0))),
        nested(Transform::translate(40.0, 20.0)),
    );
    let i = testing::instances(&app.frame(0).expect("a frame").scene);
    // 40 dp of the inner translation are 20 dp drawn; the leaf is 50 × 50.
    assert_eq!(
        i.quads.last().expect("the leaf").bounds,
        [20.0, 10.0, 50.0, 50.0]
    );
}

#[test]
fn scale_zero_paints_and_hits_none_of_the_subtree() {
    let mut app = app_with(1.0, Some(Transform::scale(0.0)), one_box);
    let i = testing::instances(&app.frame(0).expect("a frame").scene);
    assert!(i.quads.is_empty(), "{:?}", i.quads);
    assert!(i.shadows.is_empty());
    // The root and the holder are painted; the box under the zero scale is not.
    assert_eq!(app.painted_count(), 2);
}

#[test]
fn scales_that_multiply_to_zero_stop_the_walk() {
    // Each scale is above 0; their product underflows `f32` to 0, and a zoom of 0 would be
    // divided by (a canvas's origin) and handed to input.
    let tiny = Transform::scale(1e-30);
    let mut app = app_with(1.0, Some(tiny), move |cx| {
        let middle = cx.element();
        cx.bind_layout(middle, || placed(0.0, 0.0, 100.0, 100.0));
        cx.bind_transform(middle, move || tiny);
        let leaf = styled_box(cx);
        let canvas = cx.canvas(placed(0.0, 0.0, 50.0, 50.0), |p| {
            p.fill_rect(PaintRect::new(0.0, 0.0, 10.0, 10.0), [0.0; 4], BOX);
        });
        cx.set_children(middle, &[leaf, canvas]);
        vec![middle]
    });
    let i = testing::instances(&app.frame(0).expect("a frame").scene);
    assert!(i.quads.is_empty() && i.shadows.is_empty(), "{:?}", i.quads);
    // The root, the holder and the middle element; nothing below it.
    assert_eq!(app.painted_count(), 3);
}

#[test]
fn a_clip_is_the_box_as_drawn() {
    let mut app = app_with(1.0, Some(Transform::scale(0.5)), |cx| {
        let clipper = cx.element();
        cx.bind_layout(clipper, || placed(0.0, 0.0, 100.0, 100.0));
        cx.bind_visual(clipper, || Visual::default().clip(true));
        let leaf = styled_box(cx);
        // Laid out at x = 120, drawn at 50 + 0.5 * 120 = 110: past the clipper's drawn edge.
        let outside = cx.element();
        cx.bind_layout(outside, || placed(120.0, 0.0, 20.0, 20.0));
        cx.bind_visual(outside, || filled(EDGE));
        cx.set_children(clipper, &[leaf, outside]);
        vec![clipper]
    });
    let i = testing::instances(&app.frame(0).expect("a frame").scene);
    // The clipper is drawn at (50, 50, 50, 50); what it holds is cut to that box.
    let leaf = i.quads.last().expect("the leaf");
    assert_eq!(leaf.clip, [50.0, 50.0, 50.0, 50.0]);
    // The root, the holder, the clipper and the leaf: the box past the drawn edge is culled.
    assert_eq!(app.painted_count(), 4);
}

#[test]
fn a_child_scaled_into_the_clip_shows() {
    let mut app = app_with(1.0, None, |cx| {
        let clipper = cx.element();
        cx.bind_layout(clipper, || placed(0.0, 0.0, 100.0, 100.0));
        cx.bind_visual(clipper, || Visual::default().clip(true));
        cx.bind_transform(clipper, || Transform::scale_about(0.5, (0.0, 0.0)));
        let far = cx.element();
        cx.bind_layout(far, || placed(150.0, 0.0, 40.0, 40.0));
        cx.bind_visual(far, || filled(BOX));
        cx.set_children(clipper, &[far]);
        vec![clipper]
    });
    let i = testing::instances(&app.frame(0).expect("a frame").scene);
    // Laid out at x = 150, outside the 100 dp clip; drawn at 75, inside it.
    let far = i.quads.last().expect("the far box");
    assert_eq!(far.bounds, [75.0, 0.0, 20.0, 20.0]);
    assert_eq!(far.clip, [0.0, 0.0, 100.0, 100.0]);
}

#[test]
fn a_scaled_canvas_draws_where_the_box_is_drawn() {
    let mut app = app_with(1.0, Some(Transform::scale(0.5)), |cx| {
        let canvas = cx.canvas(placed(20.0, 10.0, 100.0, 50.0), |p| {
            p.fill_rect(PaintRect::new(10.0, 5.0, 40.0, 20.0), [4.0; 4], BOX);
        });
        vec![canvas]
    });
    let i = testing::instances(&app.frame(0).expect("a frame").scene);
    // The canvas at (20, 10) in the holder is drawn at (60, 55); its rect at (10, 5), 40 × 20,
    // at (65, 57.5), 20 × 10, with its radii halved.
    let q = i.quads.last().expect("the rect");
    assert_eq!(q.bounds, [65.0, 57.5, 20.0, 10.0]);
    assert_eq!(q.radii, [2.0; 4]);
}

const DOT: IconData = IconData::new("dot", 24.0, &["M4 4h16v16H4z"], None);

/// A wrapping text in a 70 dp box, and an icon.
fn text_and_icon(cx: &mut BuildCx) -> (ElementId, Vec<ElementId>) {
    let text = cx.text(|| "Hello world again".to_owned(), body);
    cx.bind_layout(text, || placed(10.0, 10.0, 70.0, 100.0));
    let icon = cx.icon(DOT, 24.0, || INK);
    cx.bind_layout(icon, || placed(100.0, 20.0, 24.0, 24.0));
    (text, vec![text, icon])
}

fn text_and_icon_children(cx: &mut BuildCx) -> Vec<ElementId> {
    text_and_icon(cx).1
}

#[test]
fn scaled_glyphs_and_icons_keep_their_atlas_rects() {
    let mut app = app_with(1.0, Some(Transform::scale(0.5)), text_and_icon_children);
    let i = testing::instances(&app.frame(0).expect("a frame").scene);
    assert!(
        i.glyphs.len() > 6,
        "the text and the icon: {}",
        i.glyphs.len()
    );
    for g in &i.glyphs {
        // Drawn half as large as its raster, which is sampled whole.
        assert_eq!(g.bounds[2], 0.5 * g.uv[2], "{g:?}");
        assert_eq!(g.bounds[3], 0.5 * g.uv[3], "{g:?}");
        // Inside the holder as drawn: (50, 50) to (150, 150).
        assert!(
            g.bounds[0] >= 50.0 && g.bounds[0] + g.bounds[2] <= 150.0,
            "{g:?}"
        );
        assert!(
            g.bounds[1] >= 50.0 && g.bounds[1] + g.bounds[3] <= 150.0,
            "{g:?}"
        );
    }
}

#[test]
fn an_animated_scale_makes_no_new_layout() {
    let scale: std::rc::Rc<std::cell::Cell<Option<Signal<f32>>>> = Default::default();
    let out = scale.clone();
    let text_id = super::slot::<ElementId>();
    let in_build = text_id.clone();
    let bind = move |cx: &mut BuildCx, holder: ElementId| {
        let s = signal(0.9_f32);
        out.set(Some(s));
        cx.bind_transform(holder, move || Transform::scale(s.get()));
    };
    let mut app = build_app(1.0, bind, move |cx| {
        let (text, kids) = text_and_icon(cx);
        in_build.set(Some(text));
        kids
    });
    let first = testing::instances(&app.frame(0).expect("a frame").scene)
        .glyphs
        .len();
    let text = super::take(&text_id);
    let (laid, measured, passes) = (
        app.text_layouts_of(text),
        app.measure_calls(),
        app.layout_passes(),
    );
    let s = scale.get().expect("bound");
    for step in 1..10 {
        app.update(|| s.set(0.9 + 0.01 * step as f32));
        let frame = app.frame(16 * step).expect("a frame of motion");
        assert_eq!(testing::instances(&frame.scene).glyphs.len(), first);
    }
    assert_eq!(app.text_layouts_of(text), laid, "no text laid out again");
    assert_eq!(
        (app.measure_calls(), app.layout_passes()),
        (measured, passes)
    );
}

/// The scene of `app`'s next frame as text, every instance field. A glyph's own `Debug` leaves
/// its bounds and its place in the atlas out, so its fields are written here.
fn scene_text(app: &mut App) -> String {
    let i = testing::instances(&app.frame(16).expect("a frame").scene);
    assert!(i.color_glyphs.is_empty(), "their fields are not written");
    let glyph = |g: &GlyphInstance| {
        format!(
            "GlyphInstance {{ bounds: {:?}, uv: {:?}, color: {:?}, clip: {:?} }}",
            g.bounds, g.uv, g.color, g.clip
        )
    };
    let glyphs: Vec<String> = i.glyphs.iter().map(glyph).collect();
    format!(
        "{:?}\n{:?}\n{:?}\n[{}]\n[]",
        i.shadows,
        i.quads,
        i.lines,
        glyphs.join(", ")
    )
}

/// FNV-1a over `text`: a hash to pin the scene by.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A tree with every kind of paint: shadow, border, radii, text, an icon, a canvas, a clip, an
/// editor with a selection and a composing underline, and a focus ring (after a Tab), at a
/// viewport scale that is not a whole number. `transform` goes on the clipping element, whose
/// frame is one where the pivot arithmetic is not exact in `f32`.
fn everything(transform: Option<Transform>) -> String {
    let field = super::slot::<Signal<EditBuffer>>();
    let made = field.clone();
    let mut app = app_with(3.25, None, move |cx| {
        let clipper = cx.element();
        cx.bind_layout(clipper, || placed(5.3, 7.7, 149.7, 139.1));
        cx.bind_visual(clipper, || Visual::default().clip(true).background(EDGE));
        if let Some(t) = transform {
            cx.bind_transform(clipper, move || t);
        }
        let leaf = styled_box(cx);
        cx.on_tap(leaf, || {});
        cx.set_children(clipper, &[leaf]);
        let mut all = text_and_icon(cx).1;
        all.push(cx.canvas(placed(20.0, 120.0, 100.0, 50.0), |p| {
            p.fill_rect(PaintRect::new(3.3, 4.4, 40.0, 20.0), [4.0; 4], BOX);
        }));
        let buffer = signal(EditBuffer::new("Edit me, composing text"));
        made.set(Some(buffer));
        let editor = cx.text(String::new, body);
        cx.bind_layout(editor, || placed(10.3, 170.7, 150.0, 24.0));
        cx.editable(
            editor,
            buffer,
            || false,
            || true,
            || EditColors::new(CARET, SELECTION, COMPOSING),
        );
        all.push(editor);
        all.push(clipper);
        all
    });
    app.frame(0).expect("a frame");
    let buffer = super::take(&field);
    app.update(|| {
        buffer.update(|b| {
            b.set_composing_region_utf16(8, 17);
            b.set_selection_utf16(0, 4);
        });
    });
    assert!(app.key_event(KeyEvent::new(Key::Tab, NO_KEYS)));
    scene_text(&mut app)
}

/// `everything(None)` hashed: every shadow, quad, line and glyph of the tree below as the paint
/// walk made it before a scale existed, with the glyph atlas as it packs now (its first entry at
/// (1, 1)), and the shadow's clip cut to its visible reach (`Scene::push_shadow`). Moving a mark
/// by 0.01 dp, or drawing one glyph a pixel off, changes it.
const UNSCALED_SCENE_HASH: u64 = 14_620_892_232_965_627_592;

#[test]
fn an_unscaled_tree_draws_the_recorded_scene() {
    let plain = everything(None);
    for (what, colour) in [
        ("selection", SELECTION),
        ("composing", COMPOSING),
        ("caret", CARET),
    ] {
        let marker = format!("fill: {:?}", super::lin(colour));
        assert!(plain.contains(&marker), "the editor draws its {what}");
    }
    assert!(plain.contains("border_width"), "the tree paints a border");
    assert_eq!(fnv(&plain), UNSCALED_SCENE_HASH);
}

#[test]
fn a_unit_scale_draws_the_same_scene() {
    let plain = everything(None);
    assert_eq!(everything(Some(Transform::IDENTITY)), plain);
    assert_eq!(everything(Some(Transform::scale(1.0))), plain);
    assert_eq!(everything(Some(Transform::translate(0.0, 0.0))), plain);
}

#[test]
fn a_unit_scale_keeps_the_arithmetic_of_no_scale() {
    // A frame whose pivot arithmetic is not exact in `f32`: 5.3 + (5.3 - P) is not 5.3 for the
    // pivot P in the middle of a 149.7 dp box.
    for transform in [Transform::IDENTITY, Transform::scale(1.0)] {
        let mut app = app_with(3.25, None, move |cx| {
            let clipper = cx.element();
            cx.bind_layout(clipper, || placed(5.3, 7.7, 149.7, 139.1));
            cx.bind_transform(clipper, move || transform);
            let leaf = styled_box(cx);
            cx.set_children(clipper, &[leaf]);
            vec![clipper]
        });
        let i = testing::instances(&app.frame(0).expect("a frame").scene);
        let leaf = i.quads.last().expect("the leaf");
        assert_eq!(leaf.bounds[..2], [5.3_f32 * 3.25, 7.7_f32 * 3.25]);
    }
}

#[test]
fn a_scale_other_than_one_changes_the_scene() {
    assert_ne!(everything(Some(Transform::scale(0.9))), everything(None));
}

#[test]
fn the_focus_ring_scales_with_its_element() {
    let ring_at = |k: f32| {
        let mut app = app_with(1.0, Some(Transform::scale(k)), |cx| {
            let e = cx.element();
            cx.bind_layout(e, || placed(40.0, 40.0, 100.0, 60.0));
            cx.bind_visual(e, || Visual::default().radii([6.0; 4]));
            cx.on_tap(e, || {});
            vec![e]
        });
        app.frame(0).expect("a frame");
        assert!(app.key_event(KeyEvent::new(Key::Tab, NO_KEYS)));
        let i = testing::instances(&app.frame(16).expect("the ring").scene);
        *i.quads.last().expect("the ring")
    };
    let whole = ring_at(1.0);
    let half = ring_at(0.5);
    // A 100 × 60 box at (40, 40) in a 200 × 200 holder; the ring is 2 dp wide, 2 dp out.
    assert_eq!(whole.bounds, [36.0, 36.0, 108.0, 68.0]);
    assert_eq!(whole.border_width, 2.0);
    // Halved about (100, 100): the box is (70, 70, 50, 30), the ring 1 dp wide, 1 dp out (2 dp from the box).
    assert_eq!(half.bounds, [68.0, 68.0, 54.0, 34.0]);
    assert_eq!(half.border_width, 1.0);
    assert_eq!(half.radii, [5.0; 4], "the box's 3 and the ring's 2 outside");
}
