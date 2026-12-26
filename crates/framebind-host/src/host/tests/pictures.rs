//! Pictures through the host: their steps in the frame packet, a new surface, the failed slots
//! the renderer reports, the move to the background with each of the two keep switches, a lock,
//! the `images=` log line, and a steady frame with a picture on screen.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use super::purge::handed;
use super::*;
use crate::testing::{Call, heap};
use framebind_core::image::{DecodeAsk, DecodedImage, ImageDecoder, ImageError, ImageHeader};
use framebind_core::plugin::CancelToken;
use framebind_core::{
    Dimension, Image, ImageFit, ImageState, LayoutStyle, Memo, Offsets, Position, wipe_sensitive,
};
use framebind_render::backend::{MAX_PURGE_PRESENTS, PictureUpload, TextureSlot};
use zeroize::Zeroizing;

/// The side of the test picture, in px.
const SIDE_PX: u32 = 8;
/// How many waits for the image pool a test makes at most: a delivery comes after one.
const MAX_WAITS: usize = 8;

/// A decoder of the tests' own format: the width and height as two little-endian `u32`s, then
/// the RGBA bytes.
struct TinyDecoder;

impl ImageDecoder for TinyDecoder {
    fn header(&self, encoded: &[u8], _cancel: &CancelToken) -> Result<ImageHeader, ImageError> {
        let side = |at: usize| -> Result<u32, ImageError> {
            let bytes = encoded.get(at..at + 4).ok_or(ImageError::Malformed)?;
            Ok(u32::from_le_bytes(bytes.try_into().expect("four bytes")))
        };
        ImageHeader::new(side(0)?, side(4)?)
    }

    fn decode(
        &self,
        encoded: &[u8],
        _ask: DecodeAsk,
        cancel: &CancelToken,
    ) -> Result<DecodedImage, ImageError> {
        let header = self.header(encoded, cancel)?;
        let pixels = Zeroizing::new(encoded[8..].to_vec());
        DecodedImage::new(header.width_px(), header.height_px(), true, pixels)
    }
}

/// The test picture in [`TinyDecoder`]'s format.
fn encoded() -> Zeroizing<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&SIDE_PX.to_le_bytes());
    bytes.extend_from_slice(&SIDE_PX.to_le_bytes());
    bytes.resize(8 + (SIDE_PX * SIDE_PX * 4) as usize, 200);
    Zeroizing::new(bytes)
}

/// What the picture app's root hands out.
#[derive(Clone)]
struct Parts {
    state: Option<Memo<ImageState>>,
    caption: Signal<&'static str>,
}

type Made = Rc<RefCell<Option<Parts>>>;

/// An app with a caption and, when `with_picture`, one 64 dp picture from a loader that counts
/// its runs in `loads` (so a test sees whether a picture was read again or decoded from bytes
/// the cache kept).
fn picture_app(made: &Made, loads: &Arc<AtomicUsize>, with_picture: bool) -> AppConfig {
    let made = Rc::clone(made);
    let loads = Arc::clone(loads);
    AppConfig::new(move || {
        let caption = signal("Waiting");
        move |cx: &mut BuildCx| -> ElementId {
            let root = cx.element();
            let text = framebind_widgets::text(move || caption.get().to_owned()).build(cx);
            let mut children = vec![text];
            let mut state = None;
            if with_picture {
                let loads = Arc::clone(&loads);
                let image = Image::from_loader("photo", move |_cancel| {
                    loads.fetch_add(1, Ordering::SeqCst);
                    Ok(encoded())
                })
                .expect("a short key");
                let picture = cx.image(image, ImageFit::Cover);
                cx.bind_layout(picture, square);
                state = Some(cx.image_state(picture));
                children.push(picture);
            }
            cx.set_children(root, &children);
            *made.borrow_mut() = Some(Parts { state, caption });
            root
        }
    })
}

/// A 64 dp square at the top left, under nothing.
fn square() -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(0.0),
            top: Some(100.0),
            ..Offsets::default()
        },
        width: Dimension::Dp(64.0),
        height: Dimension::Dp(64.0),
        ..LayoutStyle::default()
    }
}

/// A host of the picture app on a fake that keeps its scenes as Vulkan does.
struct Pictured {
    host: TestHost,
    probe: Probe,
    log: Arc<Mutex<Vec<String>>>,
    parts: Parts,
    loads: Arc<AtomicUsize>,
    woke: mpsc::Receiver<()>,
    /// The number of the next frame.
    n: i64,
}

/// [`Pictured`] with `adjust` applied to the app's config and to the fake, after its first
/// frame.
fn pictured_with(
    with_picture: bool,
    adjust: impl FnOnce(AppConfig) -> AppConfig,
    fake_adjust: impl FnOnce(&mut FakeBackend),
) -> Pictured {
    let made = Made::default();
    let loads = Arc::new(AtomicUsize::new(0));
    let (mut host, log) = host_with(adjust(picture_app(&made, &loads, with_picture)));
    host.core.app.set_image_decoder(Some(Arc::new(TinyDecoder)));
    let (tx, woke) = mpsc::channel();
    let tx = Mutex::new(tx);
    host.core.set_wake(Arc::new(move || {
        let _ = tx.lock().expect("wake lock").send(());
    }));
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (mut fake, probe) = FakeBackend::new();
    fake.recycles = true;
    fake_adjust(&mut fake);
    host.attach(Box::new(fake), SIZE);
    let parts = made.borrow().clone().expect("built");
    let mut pictured = Pictured {
        host,
        probe,
        log,
        parts,
        loads,
        woke,
        n: 0,
    };
    pictured.draw();
    pictured
}

fn pictured() -> Pictured {
    pictured_with(true, |config| config, |_| {})
}

impl Pictured {
    /// A repainted frame and what the fake drew of it.
    fn draw(&mut self) -> Drawn {
        self.host.core.app.repaint_all();
        let (_, drawn) = draw(&mut self.host, &self.probe, self.n);
        self.n += 1;
        drawn
    }

    /// Frames, each after the pool's wake, until one draws the picture; that frame.
    fn draw_until_shown(&mut self) -> Drawn {
        for _ in 0..MAX_WAITS {
            let drawn = self.draw();
            if drawn.pictures > 0 {
                return drawn;
            }
            self.wait_for_the_pool();
        }
        panic!("the picture never showed");
    }

    /// Waits until the image pool has delivered, so the next frame has what it decoded.
    fn wait_for_the_pool(&mut self) {
        self.woke
            .recv_timeout(WAIT)
            .expect("the image pool's delivery wakes the host");
        self.host.deliver_plugin();
    }

    fn state(&mut self) -> ImageState {
        let state = self.parts.state.expect("an app with a picture");
        self.host.core.app.update(|| state.get_untracked())
    }

    /// The purges the fake saw, once `n` reached it, after the render thread stopped (a stop
    /// drops a purge still waiting).
    fn purges_after(&mut self, n: usize) -> Vec<PurgeSeen> {
        while purges(&self.probe.calls.lock().expect("calls lock")).len() < n {
            self.probe
                .called
                .recv_timeout(WAIT)
                .expect("the purge came");
        }
        self.host.detach();
        purges(&self.probe.calls.lock().expect("calls lock"))
    }
}

/// A purge as the fake saw it: its picture steps as `(slot, created)`, its presents, whether it
/// keeps the last scene and whether it carries the grey atlas's clear.
type PurgeSeen = (Vec<(u32, bool)>, u32, bool, bool);

/// The picture steps of `uploads`, as `(slot, created)`.
fn picture_steps(uploads: &[TextureUpload]) -> Vec<(u32, bool)> {
    uploads
        .iter()
        .filter_map(|upload| match upload {
            TextureUpload::Picture(PictureUpload::Create { slot, .. }) => {
                Some((slot.index(), true))
            }
            TextureUpload::Picture(PictureUpload::Release { slot }) => Some((slot.index(), false)),
            _ => None,
        })
        .collect()
}

/// The purges among `calls`, as `(picture steps, presents, keep_last, atlas clear)`.
fn purges(calls: &[Call]) -> Vec<PurgeSeen> {
    calls
        .iter()
        .filter_map(|call| match call {
            Call::Purge {
                uploads,
                presents,
                keep_last,
            } => Some((
                picture_steps(uploads),
                *presents,
                *keep_last,
                uploads.contains(&TextureUpload::Clear),
            )),
            _ => None,
        })
        .collect()
}

/// The picture's create rides in the frame packet that draws it, after the glyph steps that
/// frame made.
#[test]
fn picture_steps_ride_the_frame_packet() {
    let mut p = pictured();
    // New glyphs in the frame that draws the picture, so that packet has glyph steps too. The
    // picture is there first: a frame before it takes the glyph steps along.
    p.wait_for_the_pool();
    p.host.core.app.update(|| p.parts.caption.set("Shown xyzq"));
    let drawn = p.draw();
    assert_eq!(drawn.pictures, 1);
    let steps = picture_steps(&drawn.uploads);
    assert_eq!(steps.len(), 1, "one create: {steps:?}");
    assert!(steps[0].1, "a create");
    let first_picture = drawn
        .uploads
        .iter()
        .position(|u| matches!(u, TextureUpload::Picture(_)))
        .expect("the create");
    assert!(
        drawn.uploads[..first_picture]
            .iter()
            .any(|u| matches!(u, TextureUpload::Region { .. })),
        "the glyph steps come first"
    );
    assert!(
        drawn.uploads[first_picture..]
            .iter()
            .all(|u| matches!(u, TextureUpload::Picture(_))),
        "no glyph step after a picture step"
    );
    assert_eq!(p.state(), ImageState::Shown);
}

/// A new surface has no picture texture: every picture is decoded again and created on it.
#[test]
fn attach_marks_pictures_lost() {
    let mut p = pictured();
    p.draw_until_shown();
    let (mut fake, probe) = FakeBackend::new();
    fake.recycles = true;
    p.host.attach(Box::new(fake), SIZE);
    p.probe = probe;
    let drawn = p.draw_until_shown();
    assert!(
        picture_steps(&drawn.uploads)
            .iter()
            .any(|&(_, created)| created),
        "the new surface gets the picture's create: {:?}",
        picture_steps(&drawn.uploads)
    );
}

/// A slot the renderer could not fill reaches the image cache: the picture is decoded and sent
/// once more, and fails `OutOfMemory` the second time.
#[test]
fn a_failed_slot_reaches_the_cache() {
    let mut p = pictured_with(
        true,
        |config| config,
        |fake| {
            for slot in 0..framebind_render::backend::MAX_PICTURE_TEXTURES {
                fake.fail_pictures.insert(TextureSlot::new(slot));
            }
        },
    );
    let mut creates = 0;
    for _ in 0..MAX_WAITS {
        let drawn = p.draw();
        creates += picture_steps(&drawn.uploads)
            .iter()
            .filter(|&&(_, created)| created)
            .count();
        if p.state() == ImageState::Failed(ImageError::OutOfMemory) {
            break;
        }
        // A wake from the pool's delivery, or from the render thread's failed slot.
        let _ = p.woke.recv_timeout(WAIT);
        p.host.deliver_plugin();
    }
    assert_eq!(p.state(), ImageState::Failed(ImageError::OutOfMemory));
    assert_eq!(creates, 2, "the create and its one retry");
}

/// A slot that fails while no frame comes wakes the host, and the delivery that follows hands
/// it to the app, which wants a frame for it.
#[test]
fn a_failed_slot_at_rest_wakes_the_host() {
    let mut p = pictured_with(
        true,
        |config| config,
        |fake| {
            fake.fail_pictures.insert(TextureSlot::new(0));
        },
    );
    let drawn = p.draw_until_shown();
    assert_eq!(picture_steps(&drawn.uploads), [(0, true)]);
    // A wake the pool's delivery left may come first: the render thread's comes after it.
    let mut handed = false;
    for _ in 0..MAX_WAITS {
        p.woke
            .recv_timeout(WAIT)
            .expect("the failed slot wakes the host");
        if p.host.deliver_plugin() {
            handed = true;
            break;
        }
    }
    assert!(handed, "the delivery hands the slot over");
    assert!(p.host.core.frame_due, "a frame is wanted for it");
    let drawn = p.draw_until_shown();
    let steps = picture_steps(&drawn.uploads);
    assert!(
        steps.len() == 1 && steps[0].1,
        "the picture is created again: {steps:?}"
    );
}

/// By default the move to the background takes every picture off the GPU: its release rides
/// in the background's one purge, with the atlas clear, and the picture is read again after
/// the return.
#[test]
fn the_background_releases_pictures_by_default() {
    let mut p = pictured();
    p.draw_until_shown();
    p.host.foreground(false);
    assert_eq!(p.host.core.app.image_stats().bytes_held, 0, "nothing held");
    p.host.foreground(true);
    p.draw_until_shown();
    assert_eq!(p.loads.load(Ordering::SeqCst), 2, "read again");
    assert_eq!(handed(&p.host), 1, "one purge");
    assert_eq!(
        p.purges_after(1),
        [(vec![(0, false)], MAX_PURGE_PRESENTS, false, true)],
        "the release and the atlas clear"
    );
}

/// With `keep_pictures_in_background` the textures still go, and the encoded bytes stay: the
/// picture is decoded again from them after the return, with no second read.
#[test]
fn keep_pictures_in_background_keeps_them() {
    let mut p = pictured_with(true, AppConfig::keep_pictures_in_background, |_| {});
    p.draw_until_shown();
    p.host.foreground(false);
    assert_eq!(
        p.host.core.app.image_stats().bytes_held,
        0,
        "no pixels held"
    );
    p.host.foreground(true);
    p.draw_until_shown();
    assert_eq!(p.loads.load(Ordering::SeqCst), 1, "decoded from kept bytes");
    assert_eq!(handed(&p.host), 1, "one purge");
    let purges = p.purges_after(1);
    assert_eq!(purges[0].0, [(0, false)], "the texture still goes");
}

/// `keep_text_in_background` keeps the text, not the pictures: their bytes are read again.
#[test]
fn keep_text_in_background_does_not_keep_pictures() {
    let mut p = pictured_with(true, AppConfig::keep_text_in_background, |_| {});
    p.draw_until_shown();
    p.host.foreground(false);
    p.host.foreground(true);
    p.draw_until_shown();
    assert_eq!(p.loads.load(Ordering::SeqCst), 2, "read again");
}

/// With the text kept, the pictures still leave the GPU at the move.
#[test]
fn background_releases_pictures_with_text_kept() {
    let mut p = pictured_with(true, AppConfig::keep_text_in_background, |_| {});
    p.draw_until_shown();
    p.host.foreground(false);
    assert_eq!(p.host.core.app.image_stats().bytes_held, 0, "nothing held");
    assert!(
        p.host.core.app.text_painter_mut().cached_paragraphs() > 0,
        "the text stays"
    );
}

/// With both switches, the textures go and the encoded bytes stay.
#[test]
fn background_keeps_encoded_bytes_with_both_switches() {
    let mut p = pictured_with(
        true,
        |config| {
            config
                .keep_text_in_background()
                .keep_pictures_in_background()
        },
        |_| {},
    );
    p.draw_until_shown();
    p.host.foreground(false);
    assert_eq!(
        p.host.core.app.image_stats().bytes_held,
        0,
        "no pixels held"
    );
    p.host.foreground(true);
    p.draw_until_shown();
    assert_eq!(p.loads.load(Ordering::SeqCst), 1, "decoded from kept bytes");
}

/// With the text kept, the move sends one purge that carries the picture's release, presents
/// nothing and keeps the last scene: no masked frame, no atlas clear, and frames go on.
#[test]
fn background_sends_a_picture_purge_with_text_kept() {
    let mut p = pictured_with(true, AppConfig::keep_text_in_background, |_| {});
    p.draw_until_shown();
    p.host.foreground(false);
    assert!(p.host.core.frames_come(), "no frame block");
    assert_eq!(handed(&p.host), 1, "one purge");
    assert_eq!(
        p.purges_after(1),
        [(vec![(0, false)], 0, true, false)],
        "the release, no present, the scene kept, no atlas clear"
    );
}

/// With the text kept, a lock purge still waiting at the move keeps its own presents: the move
/// sends no 0-present purge in its place, and the frame after hands the lock's purge over.
#[test]
fn a_waiting_lock_purge_keeps_its_presents() {
    let mut p = pictured_with(true, AppConfig::keep_text_in_background, |_| {});
    p.draw_until_shown();
    // A lock whose frame has not been handed over: its purge request waits.
    p.host.core.app.wipe_sensitive();
    p.host.core.release_pictures_for_background();
    assert_eq!(handed(&p.host), 0, "no 0-present purge in the lock's place");
    p.draw();
    assert_eq!(handed(&p.host), 1, "the lock's purge, after its frame");
    assert_eq!(
        p.purges_after(1),
        [(vec![], MAX_PURGE_PRESENTS, true, false)],
        "the lock's presents, its scene kept"
    );
}

/// With the text kept and no picture on screen, the move sends no purge at all.
#[test]
fn background_without_pictures_sends_no_extra_purge() {
    let mut p = pictured_with(false, AppConfig::keep_text_in_background, |_| {});
    p.host.foreground(false);
    assert_eq!(handed(&p.host), 0, "no purge");
}

/// A lock wipes the pictures whatever the switches: the release reaches the renderer before
/// the lock's purge, and the kept bytes go, so the picture is read again.
#[test]
fn a_lock_releases_pictures_with_both_switches() {
    let mut p = pictured_with(
        true,
        |config| {
            config
                .keep_text_in_background()
                .keep_pictures_in_background()
        },
        |_| {},
    );
    p.draw_until_shown();
    p.host.core.app.update(wipe_sensitive);
    let lock_frame = p.draw();
    assert_eq!(picture_steps(&lock_frame.uploads), [(0, false)], "released");
    p.draw_until_shown();
    assert_eq!(p.loads.load(Ordering::SeqCst), 2, "the kept bytes went");
    assert_eq!(handed(&p.host), 1, "the lock's purge");
    let purges = p.purges_after(1);
    assert_eq!(
        purges,
        [(vec![], MAX_PURGE_PRESENTS, true, false)],
        "the lock frame carried the release and the clear; the purge keeps the lock screen"
    );
}

/// The `images=` line comes once a second with the `frames=` line, after it, while the app has
/// pictures; an app with none logs no such line.
#[test]
fn the_images_line_logs_with_frames() {
    let mut p = pictured();
    p.host.set_frame_stats_logged(true);
    // Frames that want the next keep the statistics window open across the second.
    let _ticker = animate(&mut p.host);
    p.draw_until_shown();
    while p.n * FRAME_NS < 2 * crate::host::STATS_PERIOD_NS {
        p.draw();
    }
    let logged = lines(&p.log);
    let at = logged
        .iter()
        .position(|line| line.starts_with("images="))
        .expect("an images= line");
    eprintln!("{}", logged[at]);
    assert!(
        logged[at - 1].starts_with("frames=") || logged[at - 1].starts_with("report "),
        "it follows the frame statistics: {logged:?}"
    );
    let keys: Vec<&str> = logged[at]
        .split(' ')
        .map(|field| field.split('=').next().expect("a key"))
        .collect();
    assert_eq!(
        keys,
        [
            "images",
            "decode_p50_us",
            "decode_p95_us",
            "bytes_held",
            "evictions"
        ]
    );
    assert!(
        logged[at].starts_with("images=1 "),
        "one decode: {}",
        logged[at]
    );

    let mut plain = pictured_with(false, |config| config, |_| {});
    plain.host.set_frame_stats_logged(true);
    let _plain_ticker = animate(&mut plain.host);
    while plain.n * FRAME_NS < 2 * crate::host::STATS_PERIOD_NS {
        plain.draw();
    }
    let logged = lines(&plain.log);
    assert!(logged.iter().any(|line| line.starts_with("frames=")));
    assert!(!logged.iter().any(|line| line.starts_with("images=")));
}

/// A frame with a picture on screen and no change to it makes no heap operation on the UI
/// thread: the picture steps it takes and the failed slots it asks for cost nothing at rest.
#[test]
fn steady_frames_with_pictures_allocate_nothing() {
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let mut p = pictured();
    p.draw_until_shown();
    // Warm up: the scenes start going round between the threads.
    for _ in 0..4 {
        p.draw();
    }
    let mut ui = 0;
    for _ in 0..10 {
        let n = p.n;
        let (frame_ui, _) = heap::measure(|| {
            p.host.core.app.repaint_all();
            p.host.frame(n * FRAME_NS);
        });
        ui += frame_ui;
        let drawn = p.probe.drawn.recv_timeout(WAIT).expect("drawn");
        assert_eq!(drawn.pictures, 1, "the picture stays on screen");
        p.n += 1;
    }
    assert_eq!(ui, 0, "UI-thread heap operations over ten frames");
}
