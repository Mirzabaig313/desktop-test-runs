//! The caches an app keeps: text laid out again when fonts change, the text caches cleared
//! and wiped, and the recycled scene.

use super::{CARD, FRAME_NS, body, painter, quads, slot, take};
use crate::testing;
use crate::{App, BuildCx, Signal, create_scope, signal};

/// A root with one text leaf, painted once.
fn one_text() -> App {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let t = cx.text(|| "Hello 日本".to_owned(), body);
            cx.set_children(root, &[t]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    app
}

#[test]
fn fonts_changed_lays_every_text_out_again() {
    let mut app = one_text();
    assert!(app.frame(FRAME_NS).is_none(), "settled");
    let measured = app.measure_calls();
    app.fonts_changed();
    assert!(app.frame(2 * FRAME_NS).is_some(), "new fonts want a frame");
    assert!(app.measure_calls() > measured, "measured again");
}

#[test]
fn clear_text_caches_reaches_painter_and_elements() {
    let mut app = one_text();
    assert!(
        app.text_painter_mut().cached_paragraphs() > 0,
        "the first frame shaped and kept the text"
    );
    assert!(!app.text_painter_mut().atlas().is_empty(), "and its glyphs");
    // The host took the first frame's uploads.
    drop(app.text_painter_mut().take_uploads());
    let measured = app.measure_calls();
    app.clear_text_caches();
    assert_eq!(
        app.text_painter_mut().cached_paragraphs(),
        0,
        "the painter's paragraphs go"
    );
    assert!(app.text_painter_mut().atlas().is_empty(), "its glyphs go");
    let f = app
        .frame(FRAME_NS)
        .expect("the cleared layouts want a frame");
    assert!(
        app.measure_calls() > measured,
        "the element's layouts went too"
    );
    let glyphs = testing::instances(&f.scene).glyphs;
    assert!(!glyphs.is_empty(), "the text still shows");
    assert!(
        !app.text_painter_mut().atlas().is_empty(),
        "rasterised again for this frame"
    );
    // The GPU texture follows: blanked whole first, then refilled with what this frame drew.
    let uploads = app.text_painter_mut().take_uploads();
    assert_eq!(
        uploads[0],
        framebind_render::backend::TextureUpload::Clear,
        "the texture is blanked first"
    );
    assert!(uploads.len() > 1, "then the glyphs drawn go up again");
}

#[test]
fn sensitive_text_is_wiped_when_replaced_and_when_it_goes() {
    // A vault value or a one-time code in a plain text element.
    for sensitive in [true, false] {
        let made = slot::<(Signal<String>, crate::Scope)>();
        let m = made.clone();
        let mut app = App::new(painter(), move || {
            move |cx: &mut BuildCx| {
                let root = cx.element();
                let code = signal("493 201".to_owned());
                let scope = create_scope(None);
                let t = scope.run(|| {
                    cx.text(
                        move || code.get(),
                        move || {
                            let (mut style, ink) = body();
                            style.sensitive = sensitive;
                            (style, ink)
                        },
                    )
                });
                cx.set_children(root, &[t]);
                m.set(Some((code, scope)));
                root
            }
        });
        app.set_viewport(400, 800, 1.0);
        app.frame(0).expect("frame");
        let cached = app.text_painter_mut().cached_paragraphs();
        let (code, scope) = take(&made);
        let w = crate::element::wipes();
        app.update(move || code.set("118 734".to_owned()));
        app.frame(FRAME_NS).expect("the new code shows");
        let replaced = crate::element::wipes() - w;
        let kept = app.text_painter_mut().cached_paragraphs() - cached;
        app.update(move || scope.dispose());
        let gone = crate::element::wipes() - w - replaced;
        if sensitive {
            assert_eq!((replaced, gone, kept), (1, 1, 0), "wiped, never cached");
        } else {
            assert_eq!((replaced, gone), (0, 0), "plain text is not wiped");
            assert!(kept > 0, "and it is cached");
        }
    }
}

/// The words bound as the element's semantics (a heading's name, a named text's value) are the same
/// secret: wiped when replaced, when an equal value is bound again, and when the element goes.
#[test]
fn sensitive_words_for_accessibility_are_wiped_too() {
    for sensitive in [true, false] {
        let made = slot::<(Signal<String>, Signal<u32>, crate::Scope)>();
        let m = made.clone();
        let mut app = App::new(painter(), move || {
            move |cx: &mut BuildCx| {
                let root = cx.element();
                let code = signal("493 201".to_owned());
                let again = signal(0);
                let scope = create_scope(None);
                let t = scope.run(|| {
                    let style = move || (body().0.with_sensitive(sensitive), body().1);
                    let t = cx.text(|| "shown elsewhere".to_owned(), style);
                    cx.bind_semantics(t, move || {
                        again.get();
                        crate::Semantics {
                            label: Some(code.get()),
                            ..Default::default()
                        }
                    });
                    t
                });
                cx.set_children(root, &[t]);
                m.set(Some((code, again, scope)));
                root
            }
        });
        app.set_viewport(400, 800, 1.0);
        app.frame(0).expect("frame");
        let (code, again, scope) = take(&made);
        let mut wiped = Vec::new();
        for step in 0..3 {
            let before = crate::element::wipes();
            app.update(|| match step {
                0 => code.set("118 734".to_owned()),
                1 => again.set(1),
                _ => scope.dispose(),
            });
            wiped.push(crate::element::wipes() - before);
        }
        // The last step wipes the element's text and its words.
        let expected = if sensitive { [1, 1, 2] } else { [0, 0, 0] };
        assert_eq!(wiped, expected, "sensitive: {sensitive}");
    }
}

// ---- scenes ----------------------------------------------------------------------------------

#[test]
fn a_recycled_scene_is_emptied_before_it_is_filled() {
    let mut app = one_text();
    app.repaint_all();
    let mut scene = app.frame(FRAME_NS).expect("frame").scene;
    let painted = scene.instance_counts();
    // Left-overs from the renderer's last use never show.
    scene.push_quad(framebind_render::scene::Quad {
        bounds: framebind_render::geometry::Rect {
            x: 0.0,
            y: 0.0,
            w: 5.0,
            h: 5.0,
        },
        radii: [0.0; 4],
        fill: CARD,
        border_width: 0.0,
        border: CARD,
    });
    app.recycle_scene(scene);
    app.repaint_all();
    let again = app.frame(2 * FRAME_NS).expect("frame").scene;
    assert_eq!(again.instance_counts(), painted);
}

#[test]
fn clear_text_caches_drops_the_recycled_scene() {
    // Its memory still holds the glyph instances of the frames it held.
    let mut app = one_text();
    app.repaint_all();
    let scene = app.frame(FRAME_NS).expect("frame").scene;
    let glyphs = framebind_render::scene::Kind::Glyph.index();
    assert!(scene.instance_counts()[glyphs] > 0, "the frame drew glyphs");
    app.recycle_scene(scene);
    assert!(app.spare_scene_room().is_some(), "kept for the next frame");
    app.clear_text_caches();
    assert_eq!(app.spare_scene_room(), None, "dropped with the text caches");
    assert!(
        app.frame(2 * FRAME_NS).is_some(),
        "the next frame is built afresh"
    );
}

#[test]
fn a_recycled_scene_far_larger_than_the_last_frame_is_dropped() {
    // One long screen's memory is not kept for the life of the surface.
    let mut app = one_text();
    app.repaint_all();
    let drawn = app.frame(FRAME_NS).expect("frame").scene.instance_counts();
    let quads_at = framebind_render::scene::Kind::Quad.index();
    assert!(drawn[quads_at] < 100, "{drawn:?}");
    // Room for 4,000 quads: far more than the frame drew, and past the 1,024 floor.
    app.recycle_scene(quads(4_000));
    assert_eq!(app.spare_scene_room(), None, "dropped");
    // Under the floor, a spare is kept however little the frame drew.
    app.recycle_scene(quads(1_000));
    assert!(
        app.spare_scene_room().is_some_and(|r| r[quads_at] >= 1_000),
        "kept"
    );
}
