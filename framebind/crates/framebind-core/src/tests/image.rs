//! The image element (`BuildCx::image`) and the `Image` sources, seen through `App::frame`:
//! the picture each element pushes, its fit, its state memo, and that a screen of pictures asks
//! for no frame at rest or while a decode runs.

use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};

use framebind_render::backend::{PictureUpload, SlotSet, TextureUpload};
use framebind_render::instances::PictureInstance;

use super::*;
use crate::image::cache::tests::{Gate, TestDecoder, WAIT};
use crate::image::{
    ImageError, MAX_ASSET_PATH_BYTES, MAX_DECODED_IMAGE_BYTES, MAX_ENCODED_IMAGE_BYTES,
    MAX_IMAGE_SIDE_PX,
};
use crate::{Image, ImageFit, ImageState, Memo, effect};

const FRAME_NS: i64 = 16_666_667;

/// How many waits for a decode a test makes at most before it gives up: a hang guard only.
const MAX_WAITS: usize = 16;

/// Bytes past the encoded cap, in the zeroed data of the test binary, so no page of them is
/// touched or copied.
static TOO_BIG: [u8; MAX_ENCODED_IMAGE_BYTES + 1] = [0; MAX_ENCODED_IMAGE_BYTES + 1];

/// An app showing image elements, its wake hook reporting on a channel, and its last scene.
struct Screen {
    app: App,
    now: i64,
    woke: mpsc::Receiver<()>,
    scene: Option<Scene>,
}

/// One image element: its picture, fit, place in dp, and corner radii.
#[derive(Clone)]
struct Shown {
    image: Image,
    fit: ImageFit,
    at: LayoutStyle,
    radii: [f32; 4],
    /// Given, the element gets a signal in this slot that lays it out at no size while true.
    hide: Option<Rc<Cell<Option<Signal<bool>>>>>,
}

fn shown(image: Image, fit: ImageFit, at: LayoutStyle) -> Shown {
    Shown {
        image,
        fit,
        at,
        radii: [0.0; 4],
        hide: None,
    }
}

/// A screen of `elements` on a 400 by 800 px viewport at scale 1, with `decoder` installed
/// when given; the elements' state memos come back in order.
fn screen(elements: Vec<Shown>, decoder: Option<TestDecoder>) -> (Screen, Vec<Memo<ImageState>>) {
    let states = Rc::new(RefCell::new(Vec::new()));
    let out = Rc::clone(&states);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || sized(400.0, 800.0));
            let mut children = Vec::new();
            for element in elements {
                let id = cx.image(element.image, element.fit);
                let at = element.at;
                let hidden = signal(false);
                if let Some(slot) = &element.hide {
                    slot.set(Some(hidden));
                }
                cx.bind_layout(id, move || {
                    if hidden.get() {
                        LayoutStyle {
                            width: Dimension::Dp(0.0),
                            height: Dimension::Dp(0.0),
                            ..at
                        }
                    } else {
                        at
                    }
                });
                let radii = element.radii;
                cx.bind_visual(id, move || Visual {
                    radii,
                    ..Visual::default()
                });
                out.borrow_mut().push(cx.image_state(id));
                children.push(id);
            }
            cx.set_children(root, &children);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    if let Some(decoder) = decoder {
        decoder.install(&mut app);
    }
    let (tx, woke) = mpsc::channel();
    let tx = Mutex::new(tx);
    app.set_wake(Arc::new(move || {
        tx.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(())
            .ok();
    }));
    let states = states.borrow().clone();
    let screen = Screen {
        app,
        now: 0,
        woke,
        scene: None,
    };
    (screen, states)
}

impl Screen {
    /// A repainted frame; its scene is kept.
    fn frame(&mut self) {
        self.app.repaint_all();
        assert!(self.frame_if_wanted(), "a repainted frame draws");
    }

    /// A frame nothing asked for: whether one was drawn. A drawn scene is kept.
    fn frame_if_wanted(&mut self) -> bool {
        self.now += FRAME_NS;
        let Some(frame) = self.app.frame(self.now) else {
            return false;
        };
        if let Some(old) = self.scene.replace(frame.scene) {
            self.app.recycle_scene(old);
        }
        true
    }

    /// Waits for a job's wake, then delivers as a host does.
    fn deliver_next(&mut self) {
        self.woke
            .recv_timeout(WAIT)
            .expect("a job's result wakes the host");
        self.app.deliver_plugin();
    }

    fn state(&mut self, state: Memo<ImageState>) -> ImageState {
        self.app.update(|| state.get_untracked())
    }

    /// Repainted frames and deliveries until no state in `states` is loading. The frames the
    /// app still wants are drawn before it waits for a wake: a picture past the upload budget
    /// waits a frame for its slot, with no job to wake the host.
    fn settle(&mut self, states: &[Memo<ImageState>]) {
        for _ in 0..MAX_WAITS {
            self.frame();
            for _ in 0..MAX_WAITS {
                if !self.frame_if_wanted() {
                    break;
                }
            }
            let loading = states.iter().any(|&s| self.state(s) == ImageState::Loading);
            if !loading {
                return;
            }
            self.deliver_next();
        }
        panic!("the pictures never left loading");
    }

    /// The pictures of the last scene.
    fn pictures(&self) -> Vec<PictureInstance> {
        let scene = self.scene.as_ref().expect("a frame was drawn");
        testing::instances(scene).pictures
    }
}

/// Premultiplied opaque pixels of `width_px` by `height_px`.
fn opaque(width_px: u32, height_px: u32) -> Image {
    let pixels = vec![200; width_px as usize * height_px as usize * 4];
    Image::from_rgba_opaque(width_px, height_px, pixels).expect("pixels match the sides")
}

/// A decoder whose every decode waits at a closed gate until the test opens it.
fn gated() -> (TestDecoder, Arc<Gate>, mpsc::Receiver<()>) {
    let (gate, entered) = Gate::closed();
    let mut decoder = TestDecoder::sized(32, 32);
    decoder.gate = Some(Arc::clone(&gate));
    (decoder, gate, entered)
}

#[test]
fn an_image_element_draws_one_picture() {
    let element = Shown {
        radii: [8.0, 6.0, 4.0, 2.0],
        ..shown(
            opaque(4, 2),
            ImageFit::Fill,
            placed(10.0, 20.0, 100.0, 50.0),
        )
    };
    let (mut screen, states) = screen(vec![element], None);
    screen.settle(&states);
    let pictures = screen.pictures();
    assert_eq!(pictures.len(), 1, "one picture for one element");
    let picture = pictures[0];
    assert_eq!(picture.bounds, [10.0, 20.0, 100.0, 50.0]);
    assert_eq!(
        picture.uv,
        [0.0, 0.0, 4.0, 2.0],
        "fill stretches the whole picture"
    );
    assert_eq!(picture.radii, [8.0, 6.0, 4.0, 2.0], "the element's radii");
    assert_eq!(picture.opacity, 1.0);
}

#[test]
fn cover_crops_through_the_source_rectangle() {
    // 40 by 20 texels in a 100 dp square: scaled by 5, so 20 by 20 texels fill it, centred.
    let element = shown(
        opaque(40, 20),
        ImageFit::Cover,
        placed(0.0, 0.0, 100.0, 100.0),
    );
    let (mut screen, states) = screen(vec![element], None);
    screen.settle(&states);
    let picture = screen.pictures()[0];
    assert_eq!(picture.bounds, [0.0, 0.0, 100.0, 100.0], "the whole box");
    assert_eq!(picture.uv, [10.0, 0.0, 20.0, 20.0], "the centre square");
}

#[test]
fn contain_letterboxes_and_centres() {
    // 40 by 20 texels in a 100 dp square: scaled by 2.5 to 100 by 50, centred top to bottom.
    let element = shown(
        opaque(40, 20),
        ImageFit::Contain,
        placed(0.0, 0.0, 100.0, 100.0),
    );
    let (mut screen, states) = screen(vec![element], None);
    screen.settle(&states);
    let picture = screen.pictures()[0];
    assert_eq!(picture.bounds, [0.0, 25.0, 100.0, 50.0]);
    assert_eq!(picture.uv, [0.0, 0.0, 40.0, 20.0], "the whole picture");
}

#[test]
fn a_loading_image_draws_nothing() {
    let (decoder, gate, entered) = gated();
    let image = Image::from_static(b"encoded").expect("within the cap");
    let element = shown(image, ImageFit::Cover, placed(0.0, 0.0, 64.0, 64.0));
    let (mut screen, states) = screen(vec![element], Some(decoder));
    screen.frame();
    entered.recv_timeout(WAIT).expect("the decode started");
    assert_eq!(screen.state(states[0]), ImageState::Loading);
    assert!(screen.pictures().is_empty(), "nothing while it decodes");
    gate.open();
}

#[test]
fn the_state_signal_follows_the_entry() {
    let good = Image::from_static(b"encoded").expect("within the cap");
    // Empty bytes: the decoder's header refuses them.
    let bad = Image::from_bytes(Vec::new()).expect("within the cap");
    let elements = vec![
        shown(good, ImageFit::Cover, placed(0.0, 0.0, 64.0, 64.0)),
        shown(bad, ImageFit::Cover, placed(0.0, 100.0, 64.0, 64.0)),
    ];
    let (mut screen, states) = screen(elements, Some(TestDecoder::sized(32, 32)));
    // What an effect over each memo saw, in order: the memo notifies on change only.
    let seen = Rc::new(RefCell::new(Vec::new()));
    for (i, &state) in states.iter().enumerate() {
        let seen = Rc::clone(&seen);
        screen.app.update(|| {
            effect(move || seen.borrow_mut().push((i, state.get())));
        });
    }
    screen.frame();
    // The host's route: the wake, a delivery, and the frames it asks for, none forced.
    for _ in 0..MAX_WAITS {
        let done = states
            .iter()
            .all(|&s| screen.state(s) != ImageState::Loading);
        if done {
            break;
        }
        screen.deliver_next();
        let mut frames = 0;
        while screen.frame_if_wanted() {
            frames += 1;
            assert!(frames < MAX_WAITS, "the frames a delivery asks for end");
        }
    }
    assert_eq!(screen.state(states[0]), ImageState::Shown);
    assert_eq!(
        screen.state(states[1]),
        ImageState::Failed(ImageError::Malformed)
    );
    let per_element = |i: usize| -> Vec<ImageState> {
        seen.borrow()
            .iter()
            .filter(|&&(at, _)| at == i)
            .map(|&(_, s)| s)
            .collect()
    };
    assert_eq!(per_element(0), [ImageState::Loading, ImageState::Shown]);
    assert_eq!(
        per_element(1),
        [
            ImageState::Loading,
            ImageState::Failed(ImageError::Malformed)
        ]
    );
    assert!(!screen.frame_if_wanted(), "at rest once both are settled");
}

#[test]
fn a_failed_decode_asks_for_one_frame() {
    // Empty bytes: the decoder's header refuses them. Nothing else is on screen, so no upload
    // asks for the frame that shows the failure.
    let bad = Image::from_bytes(Vec::new()).expect("within the cap");
    let element = shown(bad, ImageFit::Cover, placed(0.0, 0.0, 64.0, 64.0));
    let (mut screen, states) = screen(vec![element], Some(TestDecoder::sized(32, 32)));
    screen.frame();
    screen.deliver_next();
    assert!(screen.frame_if_wanted(), "the failure asks for a frame");
    assert_eq!(
        screen.state(states[0]),
        ImageState::Failed(ImageError::Malformed)
    );
    assert!(!screen.frame_if_wanted(), "and only one");
}

#[test]
fn from_rgba_uploads_without_a_decoder() {
    let element = shown(opaque(3, 2), ImageFit::Fill, placed(0.0, 0.0, 30.0, 20.0));
    let (mut screen, states) = screen(vec![element], None);
    screen.settle(&states);
    assert_eq!(screen.state(states[0]), ImageState::Shown);
    let uploads = screen.app.take_picture_uploads();
    let created: Vec<_> = uploads
        .iter()
        .filter_map(|upload| match upload {
            TextureUpload::Picture(PictureUpload::Create {
                width,
                height,
                opaque,
                pixels,
                ..
            }) => Some((*width, *height, *opaque, pixels.len())),
            _ => None,
        })
        .collect();
    assert_eq!(created, [(3, 2, true, 24)], "the app's pixels, as they are");
    assert_eq!(screen.pictures().len(), 1);
}

#[test]
fn from_asset_refuses_a_climbing_path() {
    for path in [
        "../secret.png",
        "images/../../secret.png",
        "/etc/hosts",
        "a\\..\\b",
    ] {
        assert_eq!(
            Image::from_asset(path).map(|_| ()),
            Err(ImageError::Malformed),
            "{path:?}"
        );
    }
    let long = "a".repeat(MAX_ASSET_PATH_BYTES + 1);
    assert_eq!(
        Image::from_asset(&long).map(|_| ()),
        Err(ImageError::TooLarge)
    );
    assert!(Image::from_asset("images/photo.jpg").is_ok());
    assert_eq!(
        Image::from_file("relative.png").map(|_| ()),
        Err(ImageError::Malformed),
        "a file path is absolute"
    );
}

#[test]
fn from_bytes_past_the_cap_is_refused() {
    let at_cap = Image::from_bytes(vec![0; MAX_ENCODED_IMAGE_BYTES]);
    assert!(at_cap.is_ok(), "the cap itself is allowed");
    assert_eq!(
        Image::from_bytes(vec![0; MAX_ENCODED_IMAGE_BYTES + 1]).map(|_| ()),
        Err(ImageError::TooLarge)
    );
}

#[test]
fn from_static_past_the_cap_is_refused() {
    assert!(Image::from_static(&TOO_BIG[1..]).is_ok(), "the cap itself");
    assert_eq!(
        Image::from_static(&TOO_BIG).map(|_| ()),
        Err(ImageError::TooLarge)
    );
}

#[test]
fn image_debug_shows_the_kind_and_length_only() {
    let image = Image::from_asset("private/holiday.png").expect("a relative path");
    assert_eq!(format!("{image:?}"), "Image(Asset { len: 19 })");
    let bytes = Image::from_bytes(b"secret bytes".to_vec()).expect("within the cap");
    assert_eq!(format!("{bytes:?}"), "Image(Bytes { len: 12 })");
    let key = b"https://example.com/private".as_slice();
    let loaded = Image::from_loader(key, |_| Err(ImageError::Load)).expect("a short key");
    assert_eq!(format!("{loaded:?}"), "Image(Loader { len: 27 })");
}

#[test]
fn from_rgba_refuses_pixels_that_miss_the_sides() {
    assert_eq!(
        Image::from_rgba(2, 2, vec![0; 15]).map(|_| ()),
        Err(ImageError::Malformed)
    );
    assert_eq!(
        Image::from_rgba(0, 2, Vec::new()).map(|_| ()),
        Err(ImageError::Malformed)
    );
    assert_eq!(
        Image::from_rgba_opaque(MAX_IMAGE_SIDE_PX + 1, 1, Vec::new()).map(|_| ()),
        Err(ImageError::TooManyPixels)
    );
}

#[test]
fn an_image_screen_at_rest_wants_no_frame() {
    let element = shown(opaque(8, 8), ImageFit::Cover, placed(0.0, 0.0, 64.0, 64.0));
    let (mut screen, states) = screen(vec![element], None);
    screen.settle(&states);
    assert!(!screen.frame_if_wanted(), "no frame at rest");
    assert!(!screen.frame_if_wanted(), "nor after it");
    assert_eq!(screen.state(states[0]), ImageState::Shown);
}

#[test]
fn a_pending_decode_asks_for_no_frame() {
    let (decoder, gate, entered) = gated();
    let image = Image::from_static(b"encoded").expect("within the cap");
    let element = shown(image, ImageFit::Cover, placed(0.0, 0.0, 64.0, 64.0));
    let (mut screen, states) = screen(vec![element], Some(decoder));
    screen.frame();
    entered.recv_timeout(WAIT).expect("the decode started");
    assert!(!screen.frame_if_wanted(), "no frame while it decodes");
    gate.open();
    // Only the wake brings the picture: no frame is polled for it.
    screen.deliver_next();
    assert!(screen.frame_if_wanted(), "its arrival asks for a frame");
    assert_eq!(screen.state(states[0]), ImageState::Shown);
    assert_eq!(screen.pictures().len(), 1);
}

#[test]
fn a_full_picture_recovers_its_state() {
    // Each picture holds 16 MiB, so two fill the cache and the third finds it full: which one
    // is the pool's choice, so the test finds it.
    let side = 2_048;
    assert_eq!(side * side * 4, MAX_DECODED_IMAGE_BYTES as u32);
    let hides: Vec<_> = (0..3).map(|_| slot::<Signal<bool>>()).collect();
    let elements = hides
        .iter()
        .enumerate()
        .map(|(i, hide)| Shown {
            hide: Some(Rc::clone(hide)),
            ..shown(
                opaque(side, side),
                ImageFit::Cover,
                placed(100.0 * i as f32, 0.0, 64.0, 64.0),
            )
        })
        .collect();
    let (mut screen, states) = screen(elements, None);
    screen.settle(&states);
    let found: Vec<ImageState> = states.iter().map(|&s| screen.state(s)).collect();
    let full = ImageState::Failed(ImageError::CacheFull);
    let failed = found
        .iter()
        .position(|&s| s == full)
        .expect("one finds it full");
    let others: Vec<usize> = (0..3).filter(|&i| i != failed).collect();
    assert!(
        others.iter().all(|&i| found[i] == ImageState::Shown),
        "the other two are shown: {found:?}"
    );
    // One shown picture leaves the screen: it draws nothing at no size, and is no longer shown
    // two frames on, so the full one decodes again at its next draw.
    let hide = take(&hides[others[0]]);
    screen.app.update(|| hide.set(true));
    screen.frame();
    screen.frame();
    assert_eq!(
        screen.state(states[failed]),
        ImageState::Loading,
        "it decodes again"
    );
    screen.settle(&states[failed..=failed]);
    assert_eq!(
        screen.state(states[failed]),
        ImageState::Shown,
        "and is shown"
    );
}

/// The sides of every picture create queued since the last take.
fn created_sides(screen: &mut Screen) -> Vec<(u32, u32)> {
    screen
        .app
        .take_picture_uploads()
        .iter()
        .filter_map(|upload| match upload {
            TextureUpload::Picture(PictureUpload::Create { width, height, .. }) => {
                Some((*width, *height))
            }
            _ => None,
        })
        .collect()
}

/// The sides one element of 128 dp square, fitted by `fit`, decodes a 2,048 by 1,024 picture
/// at, with a decoder that keeps the aspect.
fn decoded_sides(fit: ImageFit) -> Vec<(u32, u32)> {
    let mut decoder = TestDecoder::sized(2_048, 1_024);
    decoder.keeps_aspect = true;
    let image = Image::from_static(b"encoded").expect("within the cap");
    let element = shown(image, fit, placed(0.0, 0.0, 128.0, 128.0));
    let (mut screen, states) = screen(vec![element], Some(decoder));
    screen.settle(&states);
    created_sides(&mut screen)
}

#[test]
fn cover_decodes_at_the_covering_size() {
    // Cover draws the picture 256 by 128 px and crops it to the box: it decodes at that size.
    assert_eq!(decoded_sides(ImageFit::Cover), [(256, 128)]);
    // Contain draws it inside the box.
    assert_eq!(decoded_sides(ImageFit::Contain), [(128, 64)]);
}

#[test]
fn a_covering_decode_stays_within_both_caps() {
    // A long strip under Cover in a 4,096 px square would cover at its own 32,768 by 64.
    let image = Image::from_static(b"encoded").expect("within the cap");
    let element = shown(image, ImageFit::Cover, placed(0.0, 0.0, 4_096.0, 4_096.0));
    let decoder = TestDecoder::sized(32_768, 64);
    let (mut screen, states) = screen(vec![element], Some(decoder));
    screen.settle(&states);
    assert_eq!(screen.state(states[0]), ImageState::Shown);
    let sides = created_sides(&mut screen);
    assert_eq!(sides, [(4_096, 8)], "scaled down together to the side cap");
    let (w, h) = sides[0];
    assert!(w.max(h) <= MAX_IMAGE_SIDE_PX);
    assert!((w * h * 4) as usize <= MAX_DECODED_IMAGE_BYTES);
}

#[test]
fn a_full_cache_at_rest_asks_one_frame() {
    // Two 16 MiB pictures fill the cache; a third, shown later, finds it full of shown ones.
    let side = 2_048;
    let hide = slot::<Signal<bool>>();
    let elements = vec![
        shown(
            opaque(side, side),
            ImageFit::Cover,
            placed(0.0, 0.0, 64.0, 64.0),
        ),
        shown(
            opaque(side, side),
            ImageFit::Cover,
            placed(100.0, 0.0, 64.0, 64.0),
        ),
        Shown {
            hide: Some(Rc::clone(&hide)),
            ..shown(
                opaque(side, side),
                ImageFit::Cover,
                placed(200.0, 0.0, 64.0, 64.0),
            )
        },
    ];
    let (mut screen, states) = screen(elements, None);
    let hide = take(&hide);
    screen.app.update(|| hide.set(true));
    screen.settle(&states[..2]);
    for _ in 0..MAX_WAITS {
        if !screen.frame_if_wanted() {
            break;
        }
    }
    // Wakes of the first two are spent: the next is the third's.
    while screen.woke.try_recv().is_ok() {}
    screen.app.update(|| hide.set(false));
    assert!(screen.frame_if_wanted(), "the third's first draw");
    screen.deliver_next();
    assert!(
        screen.frame_if_wanted(),
        "finding the cache full asks for a frame"
    );
    assert_eq!(
        screen.state(states[2]),
        ImageState::Failed(ImageError::CacheFull)
    );
    assert!(!screen.frame_if_wanted(), "and only one");
}

#[test]
fn a_failed_upload_asks_for_a_frame() {
    let element = shown(opaque(8, 8), ImageFit::Cover, placed(0.0, 0.0, 64.0, 64.0));
    let (mut screen, states) = screen(vec![element], None);
    screen.settle(&states);
    let slot = screen
        .app
        .take_picture_uploads()
        .iter()
        .find_map(|upload| match upload {
            TextureUpload::Picture(PictureUpload::Create { slot, .. }) => Some(*slot),
            _ => None,
        })
        .expect("its create");
    assert!(!screen.frame_if_wanted(), "at rest");
    let mut failed = SlotSet::new();
    failed.insert(slot);
    screen.app.pictures_failed(failed);
    assert!(
        screen.frame_if_wanted(),
        "the renderer's refusal asks for a frame"
    );
    assert_eq!(
        screen.state(states[0]),
        ImageState::Loading,
        "it decodes again"
    );
}
