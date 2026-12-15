//! The frame's clear colour and the scene's rule that drops a background in it with nothing
//! under it (`Scene::set_clear_color`), seen through `App::frame`.

use super::*;
use crate::testing;

#[test]
fn repainted_frame_drops_clear_coloured_background_too() {
    // As above, a paint that repacks the atlas is painted again into a cleared scene: the
    // second paint drops the root's background as a normal frame does.
    let mut painter = TextPainter::with_atlas(font(), 256, 256);
    painter.atlas_mut().begin_frame();
    painter.draw(
        &mut Scene::default(),
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
        (0.0, 100.0),
        48.0,
        INK,
    );
    painter.atlas_mut().begin_frame();
    let color = slot::<Signal<Rgba>>();
    let c = color.clone();
    let mut app = App::new(painter, move || {
        let color = signal(INK);
        c.set(Some(color));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || filled(ROOT_BG));
            let big = move || (TextStyle::new(48.0).with_line_height(1.2), color.get());
            let t = cx.text(|| "abcdefghijklmnopqrstuvwxyz0123456789".to_string(), big);
            cx.bind_visual(t, || filled(CARD));
            cx.set_children(root, &[t]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let generation = app.text_painter_mut().atlas().generation();
    let first = app.frame(0).expect("frame");
    assert_ne!(
        app.text_painter_mut().atlas().generation(),
        generation,
        "precondition: the atlas repacked during the paint"
    );
    let color = take(&color);
    app.update(|| color.set(OTHER));
    let second = app.frame(0).expect("frame");
    let fills = |f: &crate::FrameOutput| -> Vec<[f32; 4]> {
        testing::instances(&f.scene)
            .quads
            .iter()
            .map(|q| q.fill)
            .collect()
    };
    assert_eq!(first.clear, ROOT_BG);
    assert_eq!(fills(&first), [lin(CARD)], "the text's box alone");
    assert_eq!(fills(&first), fills(&second));
}
