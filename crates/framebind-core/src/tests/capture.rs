//! `App::set_screen_captured`: the paint draws a solid shape in place of each secret and leaves the
//! layout and the touches as they are.

use std::sync::{Arc, mpsc};

use framebind_text::EditBuffer;

use super::*;
use crate::image::cache::tests::WAIT;
use crate::testing::InstanceData;
use crate::{
    Capitalize, CaptureHiding, EditColors, EnterAction, HostValues, Image, ImageFit, InputConfig,
    InputKind, PaintRect, TextInputConfig, effect,
};

pub(super) type Place = (f32, f32, f32, f32);
type Make = fn(&mut BuildCx, Place) -> ElementId;

pub(super) const AT: Place = (20.0, 40.0, 120.0, 30.0);
pub(super) const PIN: &str = "4711";

pub(super) fn app_of(children: impl Fn(&mut BuildCx) -> Vec<ElementId> + 'static) -> (App, Env) {
    app_starting(CaptureHiding::Secrets, children)
}

/// `start` is the developer's `AppConfig::hide_in_capture`.
pub(super) fn app_starting(
    start: CaptureHiding,
    children: impl Fn(&mut BuildCx) -> Vec<ElementId> + 'static,
) -> (App, Env) {
    let kept = slot::<Env>();
    let keep = Rc::clone(&kept);
    let values = HostValues::new().with_capture_hiding(start);
    let mut app = App::with_host_values(painter(), values, move || {
        move |cx: &mut BuildCx| {
            keep.set(Some(cx.env()));
            let root = cx.element();
            cx.bind_visual(root, || filled(ROOT_BG));
            let kids = children(cx);
            cx.set_children(root, &kids);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    (app, take(&kept))
}

/// `hidden` is false for an app that hides nothing.
fn capture(app: &mut App, captured: bool, hidden: bool) {
    let choice = app.env_for_test().hide_in_capture;
    app.update(|| {
        choice.set(if hidden || !captured {
            CaptureHiding::Secrets
        } else {
            CaptureHiding::Nothing
        });
    });
    app.set_screen_captured(captured);
}

fn at(cx: &mut BuildCx, e: ElementId, place: Place) -> ElementId {
    cx.bind_layout(e, move || placed(place.0, place.1, place.2, place.3));
    e
}

pub(super) fn plain_text(cx: &mut BuildCx, place: Place) -> ElementId {
    let e = cx.text(|| PIN.to_owned(), body);
    at(cx, e, place)
}

fn sensitive() -> TextStyle {
    TextStyle::new(16.0).with_sensitive(true)
}

pub(super) fn sensitive_text(cx: &mut BuildCx, place: Place) -> ElementId {
    let e = cx.text(|| PIN.to_owned(), || (sensitive(), INK));
    at(cx, e, place)
}

fn picture(cx: &mut BuildCx, place: Place) -> ElementId {
    let image = Image::from_rgba_opaque(4, 2, vec![200; 32]).expect("the pixels match");
    let e = cx.image(image, ImageFit::Fill);
    at(cx, e, place)
}

fn shapes(cx: &mut BuildCx, place: Place) -> ElementId {
    cx.canvas(placed(place.0, place.1, place.2, place.3), |p| {
        p.fill_rect(PaintRect::new(0.0, 0.0, 8.0, 8.0), [4.0; 4], INK);
    })
}

/// Nothing marks the canvas itself. The mark beside its text tells how long the text is.
fn sensitive_canvas(cx: &mut BuildCx, place: Place) -> ElementId {
    cx.canvas(placed(place.0, place.1, place.2, place.3), |p| {
        let (w, _) = p.measure_text(PIN, &sensitive());
        p.fill_rect(PaintRect::new(w, 0.0, 2.0, 8.0), [0.0; 4], INK);
        p.text(PIN, (0.0, 0.0), &sensitive(), INK);
    })
}

fn card_of(cx: &mut BuildCx, place: Place, child: ElementId) -> ElementId {
    let e = cx.element();
    cx.bind_visual(e, card_visual);
    cx.set_children(e, &[child]);
    at(cx, e, place)
}

/// A secret's input over `PIN` with a cell of its own that shows a digit.
fn code_input(cx: &mut BuildCx, masked: bool, masks_itself: bool) -> ElementId {
    let field = cx.element();
    cx.bind_visual(field, || filled(CARD));
    let mut held = EditBuffer::new_secret();
    held.insert(PIN);
    let buffer = signal(held);
    let editor = cx.text(String::new, body);
    let colors = || EditColors::new(INK, INK, INK);
    let editable = cx.editable(editor, buffer, move || masked, || false, colors);
    let cell = plain_text(cx, (60.0, 0.0, 20.0, 30.0));
    let children = if masks_itself {
        vec![editor]
    } else {
        vec![editor, cell]
    };
    cx.set_children(field, &children);
    let kind = InputKind::Secret { revealed: !masked };
    let config = move || InputConfig::new(kind, EnterAction::Done, false, Capitalize::None);
    cx.text_input(field, TextInputConfig::new(editable, buffer, config));
    if masks_itself {
        cx.mark_self_masking(field);
    }
    at(cx, field, AT)
}

fn drawn(app: &mut App) -> InstanceData {
    app.repaint_all();
    testing::instances(&app.frame(0).expect("a frame").scene)
}

fn printed(i: &InstanceData) -> String {
    format!(
        "{:?} {:?} {:?} {:?} {:?}",
        i.quads, i.glyphs, i.pictures, i.shadows, i.lines
    )
}

/// Draws until the picture is decoded and in the frame.
fn wait_for_picture(app: &mut App) {
    let (wake, woke) = mpsc::channel();
    app.set_wake(Arc::new(move || {
        let _ = wake.send(());
    }));
    while drawn(app).pictures.is_empty() {
        woke.recv_timeout(WAIT).expect("the decode wakes the host");
        app.deliver_plugin();
    }
}

/// A frame of `children` while secrets are hidden.
fn hidden(children: impl Fn(&mut BuildCx) -> Vec<ElementId> + 'static) -> InstanceData {
    hidden_after(children, |app| {
        app.frame(0);
    })
}

fn hidden_after(
    children: impl Fn(&mut BuildCx) -> Vec<ElementId> + 'static,
    ready: fn(&mut App),
) -> InstanceData {
    let (mut app, _) = app_of(children);
    ready(&mut app);
    capture(&mut app, true, true);
    drawn(&mut app)
}

/// What stands for a secret on the dark [`ROOT_BG`]: a fifth of the way to white.
const SOLID: Rgba = Rgba(59, 67, 75, 255);

/// The solid shape over [`AT`] is last, and everything else is a box.
fn assert_solid(i: &InstanceData, what: &str) {
    assert!(i.glyphs.is_empty(), "{what}: {:?}", i.glyphs);
    assert!(i.pictures.is_empty(), "{what}: {:?}", i.pictures);
    assert!(i.shadows.is_empty(), "{what}: {:?}", i.shadows);
    let last = i.quads.last().unwrap_or_else(|| panic!("{what}: a shape"));
    assert_eq!(last.bounds, [AT.0, AT.1, AT.2, AT.3], "{what}");
    assert_eq!((last.fill, last.border_width), (lin(SOLID), 0.0), "{what}");
}

#[test]
fn every_marked_drawing_is_a_solid_shape() {
    let draw_once: fn(&mut App) = |app| {
        app.frame(0);
    };
    for (what, make, ready) in [
        ("text", plain_text as Make, draw_once),
        ("picture", picture, wait_for_picture),
        ("canvas", shapes, draw_once),
        ("sensitive canvas", sensitive_canvas, draw_once),
    ] {
        let marked = move |cx: &mut BuildCx| {
            let e = make(cx, AT);
            cx.mark_secret(e);
            vec![e]
        };
        let i = hidden_after(marked, ready);
        assert_solid(&i, what);
        assert_eq!(i.quads.len(), 1, "{what}: nothing under it");
    }
}

#[test]
fn a_marked_box_hides_all_below_it() {
    for on_top in [false, true] {
        let i = hidden(move |cx| {
            let copy = plain_text(cx, (200.0, 100.0, 60.0, 20.0));
            cx.set_on_top(copy, on_top);
            let inner = card_of(cx, (4.0, 4.0, 40.0, 20.0), copy);
            let card = card_of(cx, AT, inner);
            cx.mark_secret(card);
            vec![card]
        });
        assert_solid(&i, "card");
        assert_eq!(i.quads.len(), 1);
        assert_eq!(i.quads[0].radii, [5.0; 4]);
    }
}

/// A canvas that nothing marks, with much that tells of `code`: the text, a mark at its end, a grid of
/// its bits as in a QR code, a border, a line, a shadow and a picture.
fn telling_canvas(cx: &mut BuildCx, code: &'static str, opacity: f32) -> ElementId {
    let image = Image::from_rgba_opaque(4, 2, vec![200; 32]).expect("the pixels match");
    let e = cx.canvas(placed(AT.0, AT.1, AT.2, AT.3), move |p| {
        let (w, _) = p.measure_text(code, &sensitive());
        p.fill_rect(PaintRect::new(w, 0.0, 2.0, 8.0), [0.0; 4], INK);
        p.text(code, (0.0, 0.0), &sensitive(), INK);
        for bit in (0..code.len() * 8).filter(|bit| code.as_bytes()[bit / 8] >> (bit % 8) & 1 == 1)
        {
            let (x, y) = ((bit % 8) as f32 * 3.0, (bit / 8) as f32 * 3.0);
            p.fill_rect(PaintRect::new(x, y, 3.0, 3.0), [0.0; 4], INK);
        }
        let end = PaintRect::new(w, 10.0, 8.0, 8.0);
        p.with_clip(end, |p| p.line((w, 10.0), (w + 8.0, 18.0), 1.0, INK));
        p.stroke_rect(end, [0.0; 4], 1.0, INK);
        let style = crate::ShadowStyle {
            dy: 1.0,
            blur: 2.0,
            color: SHADE,
        };
        p.shadow(end, 1.0, style);
        p.image(&image, end, [0.0; 4], ImageFit::Fill);
    });
    cx.bind_visual(e, move || Visual::default().opacity(opacity));
    e
}

/// Not even the length of the text shows, and the next element is drawn as if the canvas had drawn
/// nothing.
#[test]
fn a_hidden_canvas_leaves_only_its_shape() {
    for opacity in [1.0, 0.5] {
        let of = |code: &'static str| {
            let children = move |cx: &mut BuildCx| {
                let canvas = telling_canvas(cx, code, opacity);
                vec![canvas, plain_text(cx, (0.0, 100.0, 60.0, 20.0))]
            };
            hidden_after(children, wait_for_picture)
        };
        let (short, long) = (of("1"), of("1234567"));
        assert_eq!(short.quads.len(), 1, "{opacity}: {:?}", short.quads);
        assert_eq!(short.quads[0].bounds, [AT.0, AT.1, AT.2, AT.3]);
        assert_eq!(short.glyphs.len(), PIN.len(), "the text beside it");
        assert!(short.pictures.is_empty() && short.shadows.is_empty() && short.lines.is_empty());
        assert_eq!(printed(&short), printed(&long), "opacity {opacity}");
    }
}

#[test]
fn a_hidden_canvas_comes_back_whole() {
    let (mut app, _) = app_of(|cx| vec![telling_canvas(cx, PIN, 0.5)]);
    wait_for_picture(&mut app);
    let before = printed(&drawn(&mut app));
    capture(&mut app, true, true);
    assert_ne!(printed(&drawn(&mut app)), before);
    capture(&mut app, false, false);
    assert_eq!(printed(&drawn(&mut app)), before);
}

/// No letter of a secret first shown while hidden goes to the renderer's glyph texture.
#[test]
fn a_hidden_text_sends_no_letters() {
    for make in [sensitive_text as Make, sensitive_canvas] {
        let sent = |secrets_hidden: bool| {
            let (mut app, _) = app_of(move |cx| vec![make(cx, AT)]);
            capture(&mut app, secrets_hidden, secrets_hidden);
            app.frame(0).expect("a frame");
            let uploads = app.text_painter_mut().take_uploads();
            uploads
                .iter()
                .filter(|u| matches!(u, framebind_render::backend::TextureUpload::Region { .. }))
                .count()
        };
        assert!(sent(false) > 0);
        assert_eq!(sent(true), 0);
    }
}

#[test]
fn sensitive_text_needs_no_mark() {
    assert_solid(&hidden(|cx| vec![sensitive_text(cx, AT)]), "text");
    let i = hidden(|cx| vec![sensitive_canvas(cx, AT)]);
    assert_solid(&i, "canvas");
    assert_eq!(i.quads.len(), 1, "without the mark at the text's end");
}

#[test]
fn an_unknown_secret_input_is_a_solid_shape() {
    for masked in [true, false] {
        let i = hidden(move |cx| vec![code_input(cx, masked, false)]);
        assert_solid(&i, "input");
        assert_eq!(i.quads.len(), 1);
    }
}

#[test]
fn an_input_that_masks_itself_shows_its_bullets() {
    let i = hidden(|cx| vec![code_input(cx, true, true)]);
    assert_eq!(i.glyphs.len(), PIN.len(), "its bullets");
    assert_eq!(i.quads[0].fill, lin(CARD), "and its own box");
    let i = hidden(|cx| vec![code_input(cx, false, true)]);
    assert!(i.glyphs.is_empty(), "{:?}", i.glyphs);
    assert_eq!(i.quads.last().expect("a shape").fill, lin(SOLID));
    let i = hidden(|cx| {
        let field = code_input(cx, true, true);
        cx.mark_secret(field);
        vec![field]
    });
    assert_solid(&i, "marked input");
}

#[test]
fn the_shape_tells_no_length() {
    let of = |code: &'static str| {
        hidden(move |cx| {
            let e = cx.text(move || code.to_owned(), body);
            cx.mark_secret(e);
            vec![at(cx, e, AT)]
        })
    };
    assert_eq!(printed(&of("1")), printed(&of("1234567890")));
}

#[test]
fn what_is_not_marked_shows() {
    let children = |cx: &mut BuildCx| vec![plain_text(cx, AT), picture(cx, AT), shapes(cx, AT)];
    let (mut app, _) = app_of(children);
    wait_for_picture(&mut app);
    let before = drawn(&mut app);
    capture(&mut app, true, true);
    let after = drawn(&mut app);
    assert!(!before.glyphs.is_empty() && !before.pictures.is_empty());
    assert_eq!(printed(&after), printed(&before));
}

#[test]
fn the_next_frame_follows_the_capture() {
    let (mut app, env) = app_of(|cx| {
        let e = plain_text(cx, AT);
        cx.mark_secret(e);
        vec![e]
    });
    let glyphs = |app: &mut App| {
        let frame = app.frame(0).expect("the change asks for a frame");
        testing::instances(&frame.scene).glyphs.len()
    };
    let told = |app: &mut App| {
        app.update(move || {
            (
                env.screen_captured.get_untracked(),
                env.secrets_hidden.get_untracked(),
            )
        })
    };
    assert_eq!(glyphs(&mut app), PIN.len());
    assert_eq!(told(&mut app), (false, false));
    capture(&mut app, true, true);
    assert_eq!(glyphs(&mut app), 0);
    assert_eq!(told(&mut app), (true, true));
    capture(&mut app, true, true);
    assert!(app.frame(0).is_none(), "the same again asks for nothing");
    capture(&mut app, false, false);
    assert_eq!(glyphs(&mut app), PIN.len());
    capture(&mut app, true, false);
    assert_eq!(told(&mut app), (true, false));
    assert_eq!(drawn(&mut app).glyphs.len(), PIN.len());
}

#[test]
fn a_panic_on_the_news_shows_no_secret() {
    let (mut app, env) = app_of(|cx| vec![sensitive_text(cx, AT)]);
    assert!(!drawn(&mut app).glyphs.is_empty());
    app.update(move || {
        effect(move || assert!(!env.secrets_hidden.get(), "the app's mistake"));
    });
    let told = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.set_screen_captured(true);
    }));
    assert!(told.is_err());
    let frame = app.frame(0).expect("the change asks for a frame");
    assert!(testing::instances(&frame.scene).glyphs.is_empty());
}

#[test]
fn a_hidden_secret_takes_touches() {
    let taps = Rc::new(Cell::new(0));
    let counted = Rc::clone(&taps);
    let (mut app, _) = app_of(move |cx| {
        let copy = plain_text(cx, (0.0, 0.0, 60.0, 30.0));
        let counted = Rc::clone(&counted);
        cx.on_tap(copy, move || counted.set(counted.get() + 1));
        let card = card_of(cx, AT, copy);
        cx.mark_secret(card);
        vec![card]
    });
    capture(&mut app, true, true);
    app.frame(0);
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        app.pointer(PointerEvent::touch(phase, 0, 30.0, 50.0, 0));
    }
    assert_eq!(taps.get(), 1);
}

/// Glass blurs what is drawn before it, so it cannot show what is in no frame.
#[cfg(feature = "glass")]
#[test]
fn glass_over_a_hidden_secret_stays_glass() {
    let under_glass = |cx: &mut BuildCx| {
        let e = picture(cx, AT);
        cx.mark_secret(e);
        let bar = cx.element();
        let style = crate::GlassStyle::new(SHADE, CARD);
        cx.bind_visual(bar, move || Visual::default().glass(style));
        vec![e, at(cx, bar, AT)]
    };
    let i = hidden_after(under_glass, wait_for_picture);
    assert_solid(&i, "under the glass");
    assert_eq!(i.glass.len(), 1);
    let glass = format!("{:?}", i.glass[0]);
    assert!(glass.contains("flags: 0"), "no fallback: {glass}");
}
