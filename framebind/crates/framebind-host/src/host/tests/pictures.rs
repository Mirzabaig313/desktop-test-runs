use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use super::purge::handed;
use super::*;
use crate::test_support::{TinyDecoder, encoded};
use crate::testing::{Call, heap};
use framebind_core::image::ImageError;
use framebind_core::{
    Dimension, Image, ImageFit, ImageState, LayoutStyle, Memo, Offsets, Position, wipe_sensitive,
};
use framebind_render::backend::{MAX_PURGE_PRESENTS, PictureUpload, TextureSlot};

/// How often a test waits for the image pool.
const MAX_WAITS: usize = 8;

#[derive(Clone)]
struct Parts {
    state: Option<Memo<ImageState>>,
    caption: Signal<&'static str>,
}

type Made = Rc<RefCell<Option<Parts>>>;

/// An app with a caption and a picture. `loads` counts how often the picture is read from its
/// source.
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

struct Pictured {
    host: TestHost,
    probe: Probe,
    log: Arc<Mutex<Vec<String>>>,
    parts: Parts,
    loads: Arc<AtomicUsize>,
    woke: mpsc::Receiver<()>,
    n: i64,
}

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
    fn draw(&mut self) -> Drawn {
        self.host.core.app.repaint_all();
        let (_, drawn) = draw(&mut self.host, &self.probe, self.n);
        self.n += 1;
        drawn
    }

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

    /// Waits until the image pool has delivered.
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

    /// Waits for `n` purges before it stops the render thread, which would drop a waiting one.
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

/// Picture steps as `(slot, created)`, presents, `keep_last`, and whether it clears the grey atlas.
type PurgeSeen = (Vec<(u32, bool)>, u32, bool, bool);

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

#[test]
fn picture_steps_ride_the_frame_packet() {
    let mut p = pictured();
    // The picture is decoded first, so that one packet has both kinds of steps.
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

/// It is decoded and sent once more, and fails with `OutOfMemory` the second time.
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
        let _ = p.woke.recv_timeout(WAIT);
        p.host.deliver_plugin();
    }
    assert_eq!(p.state(), ImageState::Failed(ImageError::OutOfMemory));
    assert_eq!(creates, 2, "the create and its one retry");
}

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
    // The first wake can be the pool's.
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

#[test]
fn keep_text_in_background_does_not_keep_pictures() {
    let mut p = pictured_with(true, AppConfig::keep_text_in_background, |_| {});
    p.draw_until_shown();
    p.host.foreground(false);
    p.host.foreground(true);
    p.draw_until_shown();
    assert_eq!(p.loads.load(Ordering::SeqCst), 2, "read again");
}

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

/// A purge without presents must not take the place of the lock's.
#[test]
fn a_waiting_lock_purge_keeps_its_presents() {
    let mut p = pictured_with(true, AppConfig::keep_text_in_background, |_| {});
    p.draw_until_shown();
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

#[test]
fn background_without_pictures_sends_no_extra_purge() {
    let mut p = pictured_with(false, AppConfig::keep_text_in_background, |_| {});
    p.host.foreground(false);
    assert_eq!(handed(&p.host), 0, "no purge");
}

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

#[test]
fn the_images_line_logs_with_frames() {
    let mut p = pictured();
    p.host.set_frame_stats_logged(true);
    // Frames that want the next keep the statistics window open.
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

#[test]
fn steady_frames_with_pictures_allocate_nothing() {
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let mut p = pictured();
    p.draw_until_shown();
    // Fills the spare scenes.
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
