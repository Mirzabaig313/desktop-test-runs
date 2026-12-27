//! The image element's heap operations, through its public path (`BuildCx::image`): a steady
//! frame with pictures on the GPU makes none, and a picture's arrival makes its pinned count.
//! Core's own unit tests cannot use the counting allocator (`#![forbid(unsafe_code)]`), so the
//! element's exact counts live here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use framebind_core::image::ImageDecoder;
use framebind_core::plugin::CancelToken;
use framebind_core::{
    BuildCx, Dimension, ElementId, Image, ImageFit, ImageState, LayoutStyle, Memo, Offsets,
    PaintRect, Position, Rgba, Signal, TextStyle, signal,
};
use framebind_test::images::FakeDecoder;
use framebind_test::{TestApp, heap};

/// A hang guard for the waits on the image pool: never reached when the code works.
pub(super) const WAIT: Duration = Duration::from_secs(10);

/// How many waits for the pool a test makes at most before it gives up: a wake delivers at least
/// one picture, and a screen holds at most `MAX_IMAGES` + 1.
const MAX_WAITS: usize = 256;

/// The heap operations of a later picture's delivery on the UI thread (`App::deliver_plugin`)
/// beside the drop of its finished job's cancel token, which the delivery frees: the token's
/// shared block, and the lock the standard library allocates for it where its mutex is not
/// inline, so the test measures that drop on its own ([`token_drop_ops`]). Recorded on
/// 2026-12-18 from a run on that day's tree.
const DELIVERY_OPS_BESIDE_TOKEN: u64 = 0;

/// The heap operations of the frame after it, which gives the picture a slot, queues its create,
/// draws it and publishes its state: the one is the list of picture steps, made again since the
/// host took the last one. Recorded on 2026-12-18 from a run on that day's tree.
const ARRIVAL_FRAME_OPS: u64 = 1;

/// The heap operations of dropping a cancel token whose lock was taken, as a job's is.
pub(super) fn token_drop_ops() -> u64 {
    let token = CancelToken::new();
    assert!(!token.is_cancelled());
    heap::count(|| drop(token)).1
}

/// A screen.
pub(super) struct Screen {
    pub(super) app: TestApp,
    states: Vec<Memo<ImageState>>,
    /// Shows the items past the first `visible` ones, which start at no size.
    pub(super) reveal: Signal<bool>,
    /// Puts the first item at no size, so it is no longer drawn.
    pub(super) hide_first: Signal<bool>,
    pub(super) woke: mpsc::Receiver<()>,
    pub(super) decoder: Arc<FakeDecoder>,
}

/// What a screen's item builds from its picture: the element the screen places, and the image
/// element whose state the screen reads (the same element, or one inside it).
pub(super) type Item = Rc<dyn Fn(&mut BuildCx, Image) -> (ElementId, ElementId)>;

/// A screen of `count` image elements, each a 64 dp square of its own 32 px picture, the first
/// `visible` of them shown at start, with the fake decoder and a wake hook reporting on a
/// channel.
fn screen(count: usize, visible: usize) -> Screen {
    screen_with(
        count,
        visible,
        Rc::new(|cx: &mut BuildCx, image| {
            let id = cx.image(image, ImageFit::Cover);
            (id, id)
        }),
    )
}

/// [`screen`] with each picture given to `item`; the element it returns is placed as a 64 dp
/// square.
pub(super) fn screen_with(count: usize, visible: usize, item: Item) -> Screen {
    let states = Rc::new(RefCell::new(Vec::new()));
    let signals = Rc::new(Cell::new(None));
    let (out, signals_out) = (Rc::clone(&states), Rc::clone(&signals));
    let decoder = Arc::new(FakeDecoder::new());
    let mut app = TestApp::with_decoder(
        move || {
            move |cx: &mut BuildCx| {
                let root = cx.element();
                let (shown, hidden) = (signal(false), signal(false));
                signals_out.set(Some((shown, hidden)));
                let children: Vec<ElementId> = (0..count)
                    .map(|i| {
                        // One colour each: a picture of its own, not one shared entry.
                        let encoded = FakeDecoder::encode(32, 32, [i as u8, 0, 0, 255]);
                        let image = Image::from_bytes(encoded).expect("within the cap");
                        let (id, image_id) = item(cx, image);
                        cx.bind_layout(id, move || {
                            let on = (i < visible || shown.get()) && !(i == 0 && hidden.get());
                            placed(i, on)
                        });
                        out.borrow_mut().push(cx.image_state(image_id));
                        id
                    })
                    .collect();
                cx.set_children(root, &children);
                root
            }
        },
        Arc::clone(&decoder) as Arc<dyn ImageDecoder>,
    );
    let (tx, woke) = mpsc::channel();
    let tx = Mutex::new(tx);
    app.app_mut().set_wake(Arc::new(move || {
        tx.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(())
            .ok();
    }));
    let states = states.borrow().clone();
    let (reveal, hide_first) = signals.get().expect("the root's build made them");
    Screen {
        app,
        states,
        reveal,
        hide_first,
        woke,
        decoder,
    }
}

/// The place of item `i`: 64 dp squares, six to a row; at no size when not `visible`.
fn placed(i: usize, visible: bool) -> LayoutStyle {
    let side = if visible { 64.0 } else { 0.0 };
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some((i % 6) as f32 * 64.0),
            top: Some((i / 6) as f32 * 64.0),
            ..Offsets::default()
        },
        width: Dimension::Dp(side),
        height: Dimension::Dp(side),
        ..LayoutStyle::default()
    }
}

impl Screen {
    pub(super) fn state(&mut self, i: usize) -> ImageState {
        let state = self.states[i];
        self.app.update(|| state.get_untracked())
    }

    /// Waits for the pool's wakes and draws the frames they ask for until the first `n`
    /// pictures are shown. The picture steps are taken after each, as a host takes them.
    pub(super) fn settle(&mut self, n: usize) {
        self.settle_until(|screen| (0..n).all(|i| screen.state(i) == ImageState::Shown));
    }

    /// [`Screen::settle`] until `done` holds.
    pub(super) fn settle_until(&mut self, done: impl Fn(&mut Screen) -> bool) {
        for _ in 0..MAX_WAITS {
            self.app.settle();
            self.app.app_mut().take_picture_uploads();
            if done(self) {
                return;
            }
            self.woke
                .recv_timeout(WAIT)
                .expect("a decode wakes the host");
            self.app.app_mut().deliver_plugin();
        }
        panic!("the pictures were never all shown");
    }
}

#[test]
fn an_image_element_steady_frame_allocates_nothing() {
    let mut screen = screen(1, 1);
    screen.settle(1);
    assert_eq!(screen.app.scene().picture_instances().len(), 1);
    screen.app.assert_steady();
}

#[test]
fn pictures_drawn_by_elements_allocate_nothing() {
    // Thirty pictures on screen.
    let mut screen = screen(30, 30);
    screen.settle(30);
    let app = &mut screen.app;
    assert_eq!(app.scene().picture_instances().len(), 30);
    // Two repainted frames to warm up, then twenty counted.
    for n in 0..22 {
        app.app_mut().repaint_all();
        let (drawn, ops) = heap::count(|| app.frame());
        assert!(drawn, "a repainted frame draws");
        if n >= 2 {
            assert_eq!(ops, 0, "frame {n}: {ops} heap operations");
        }
    }
    assert_eq!(app.scene().picture_instances().len(), 30);
    app.assert_at_rest();
}

#[test]
fn an_image_element_arrival_costs_its_pinned_count() {
    // A first picture shown before, so the counted arrival is a later picture's.
    let mut screen = screen(2, 1);
    screen.settle(1);
    let gate = screen.decoder.close_gate();
    let reveal = screen.reveal;
    screen.app.update(|| reveal.set(true));
    // The second element's first draw: its entry is made and its decode starts.
    assert!(screen.app.frame(), "the reveal draws");
    assert!(gate.wait_parked(WAIT), "its decode started");
    assert_eq!(screen.state(1), ImageState::Loading);
    assert!(!screen.app.frame(), "no frame while it decodes");
    // Wakes of the first picture's delivery are spent: the next is this decode's.
    while screen.woke.try_recv().is_ok() {}
    gate.open();
    screen
        .woke
        .recv_timeout(WAIT)
        .expect("the decode wakes the host");
    let app = &mut screen.app;
    let (_, delivery) = heap::count(|| app.app_mut().deliver_plugin());
    let (drawn, frame) = heap::count(|| app.frame());
    assert!(drawn, "the arrival draws");
    app.app_mut().take_picture_uploads();
    assert_eq!(screen.state(1), ImageState::Shown);
    assert_eq!(screen.app.scene().picture_instances().len(), 2);
    assert_eq!(
        (delivery, frame),
        (
            DELIVERY_OPS_BESIDE_TOKEN + token_drop_ops(),
            ARRIVAL_FRAME_OPS
        ),
        "heap operations of the delivery and of the frame"
    );
}

/// While secrets are hidden a canvas with sensitive text runs its callback and gives the scene nothing of
/// it: that takes no heap operation in a steady frame.
#[test]
fn a_hidden_canvas_paint_allocates_nothing() {
    let encoded = FakeDecoder::encode(32, 32, [9, 0, 0, 255]);
    let image = Image::from_bytes(encoded).expect("within the cap");
    let decoder: Arc<dyn ImageDecoder> = Arc::new(FakeDecoder::new());
    let view = move || {
        move |cx: &mut BuildCx| {
            let image = image.clone();
            cx.canvas(placed(0, true), move |p| {
                let style = TextStyle::new(12.0).with_sensitive(true);
                let ink = Rgba(1, 2, 3, 255);
                for i in 0..30 {
                    let x = (i % 6) as f32 * 4.0;
                    p.fill_rect(PaintRect::new(x, i as f32, 4.0, 1.0), [0.0; 4], ink);
                }
                p.text("4711", (0.0, 0.0), &style, ink);
                p.image(
                    &image,
                    PaintRect::new(0.0, 0.0, 64.0, 64.0),
                    [8.0; 4],
                    ImageFit::Cover,
                );
            })
        }
    };
    let mut app = TestApp::with_decoder(view, decoder);
    let (tx, woke) = mpsc::channel();
    app.app_mut().set_wake(Arc::new(move || {
        tx.send(()).ok();
    }));
    while app.scene().picture_instances().len() == 0 {
        woke.recv_timeout(WAIT).expect("a decode wakes the host");
        app.app_mut().deliver_plugin();
        app.settle();
        app.app_mut().take_picture_uploads();
    }
    app.app_mut().set_secrets_hidden(true);
    for n in 0..12 {
        app.app_mut().repaint_all();
        let (drawn, ops) = heap::count(|| app.frame());
        assert!(drawn, "a repainted frame draws");
        if n >= 2 {
            assert_eq!(ops, 0, "frame {n}: {ops} heap operations");
        }
    }
    let counts = app.scene().instance_counts();
    assert_eq!(
        counts.iter().sum::<usize>(),
        1,
        "the shape alone: {counts:?}"
    );
}

#[test]
fn a_steady_canvas_paint_with_images_allocates_nothing() {
    // Thirty pictures drawn by one canvas, each its own, as the elements' test draws them.
    let images: Vec<Image> = (0..30)
        .map(|i| {
            let encoded = FakeDecoder::encode(32, 32, [i as u8, 0, 0, 255]);
            Image::from_bytes(encoded).expect("within the cap")
        })
        .collect();
    let decoder: Arc<dyn ImageDecoder> = Arc::new(FakeDecoder::new());
    let mut app = TestApp::with_decoder(
        move || {
            move |cx: &mut BuildCx| {
                let root = cx.element();
                let images = images.clone();
                let canvas = cx.canvas(placed(0, true), move |p| {
                    for (i, image) in images.iter().enumerate() {
                        let (x, y) = ((i % 6) as f32 * 64.0, (i / 6) as f32 * 64.0);
                        let rect = PaintRect::new(x, y, 64.0, 64.0);
                        p.image(image, rect, [8.0; 4], ImageFit::Cover);
                    }
                });
                cx.bind_layout(canvas, || LayoutStyle {
                    width: Dimension::Dp(384.0),
                    height: Dimension::Dp(320.0),
                    ..LayoutStyle::default()
                });
                cx.set_children(root, &[canvas]);
                root
            }
        },
        decoder,
    );
    let (tx, woke) = mpsc::channel();
    let tx = Mutex::new(tx);
    app.app_mut().set_wake(Arc::new(move || {
        tx.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(())
            .ok();
    }));
    for _ in 0..MAX_WAITS {
        app.settle();
        app.app_mut().take_picture_uploads();
        if app.scene().picture_instances().len() == 30 {
            break;
        }
        woke.recv_timeout(WAIT).expect("a decode wakes the host");
        app.app_mut().deliver_plugin();
    }
    assert_eq!(app.scene().picture_instances().len(), 30);
    // Two repainted frames to warm up, then twenty counted.
    for n in 0..22 {
        app.app_mut().repaint_all();
        let (drawn, ops) = heap::count(|| app.frame());
        assert!(drawn, "a repainted frame draws");
        if n >= 2 {
            assert_eq!(ops, 0, "frame {n}: {ops} heap operations");
        }
    }
    assert_eq!(app.scene().picture_instances().len(), 30);
    app.assert_at_rest();
}

#[test]
fn a_canvas_picture_arrival_costs_its_pinned_count() {
    // Two pictures in one canvas, the second drawn once `reveal` is set: the counted arrival
    // is a later picture's, as in the element's test.
    let images: Vec<Image> = (0..2)
        .map(|i| {
            let encoded = FakeDecoder::encode(32, 32, [i as u8, 0, 0, 255]);
            Image::from_bytes(encoded).expect("within the cap")
        })
        .collect();
    let decoder = Arc::new(FakeDecoder::new());
    let reveal_out = Rc::new(Cell::new(None));
    let reveal_in = Rc::clone(&reveal_out);
    let mut app = TestApp::with_decoder(
        move || {
            move |cx: &mut BuildCx| {
                let root = cx.element();
                let reveal = signal(false);
                reveal_in.set(Some(reveal));
                let images = images.clone();
                let canvas = cx.canvas(placed(0, true), move |p| {
                    let shown = if reveal.get() { 2 } else { 1 };
                    for (i, image) in images.iter().take(shown).enumerate() {
                        let rect = PaintRect::new(0.0, i as f32 * 32.0, 32.0, 32.0);
                        p.image(image, rect, [0.0; 4], ImageFit::Cover);
                    }
                });
                cx.set_children(root, &[canvas]);
                root
            }
        },
        Arc::clone(&decoder) as Arc<dyn ImageDecoder>,
    );
    let reveal = reveal_out.get().expect("the root's build made it");
    let (tx, woke) = mpsc::channel();
    let tx = Mutex::new(tx);
    app.app_mut().set_wake(Arc::new(move || {
        tx.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(())
            .ok();
    }));
    for _ in 0..MAX_WAITS {
        app.settle();
        app.app_mut().take_picture_uploads();
        if app.scene().picture_instances().len() == 1 {
            break;
        }
        woke.recv_timeout(WAIT).expect("a decode wakes the host");
        app.app_mut().deliver_plugin();
    }
    assert_eq!(app.scene().picture_instances().len(), 1);
    let gate = decoder.close_gate();
    app.update(|| reveal.set(true));
    assert!(app.frame(), "the reveal draws");
    assert!(gate.wait_parked(WAIT), "its decode started");
    assert!(!app.frame(), "no frame while it decodes");
    while woke.try_recv().is_ok() {}
    gate.open();
    woke.recv_timeout(WAIT).expect("the decode wakes the host");
    let (_, delivery) = heap::count(|| app.app_mut().deliver_plugin());
    let (drawn, frame) = heap::count(|| app.frame());
    assert!(drawn, "the arrival draws");
    app.app_mut().take_picture_uploads();
    assert_eq!(app.scene().picture_instances().len(), 2);
    assert_eq!(
        (delivery, frame),
        (
            DELIVERY_OPS_BESIDE_TOKEN + token_drop_ops(),
            ARRIVAL_FRAME_OPS
        ),
        "heap operations of the delivery and of the frame"
    );
}
