//! The cache in an app's frames: uploads and generations, frames at rest and while a decode
//! runs, a steady frame's cost, and the statistics.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use super::*;
use crate::image::MAX_IMAGES;
use crate::testing::AppCounts;

#[test]
fn each_upload_takes_the_slots_next_generation() {
    let mut h = harness();
    TestDecoder::sized(1, 1).install(&mut h.app);
    let mut images: Vec<ImageHandle> = (0..MAX_IMAGES).map(|_| bytes_handle(1)).collect();
    h.show(&images.iter().collect::<Vec<_>>());
    let first = h.settle_shown();
    assert!(first.iter().all(|picture| picture.generation == 1));
    // Pictures take slots as their decodes arrive: the first handle's is any one.
    let slot = first[0].slot.index();
    drop(h.uploads());
    // The first picture's handle goes; its slot is released, and a new picture takes it.
    let gone = images.remove(0);
    h.show(&images.iter().collect::<Vec<_>>());
    drop(gone);
    h.frame();
    assert_eq!(steps(&h.uploads()), (vec![], vec![slot]));
    let new = bytes_handle(2);
    images.push(new.clone());
    h.show(&images.iter().collect::<Vec<_>>());
    let seen = h.settle_shown();
    let picture = *seen.last().expect("the new one");
    assert_eq!((picture.slot.index(), picture.generation), (slot, 2));
    assert_eq!(steps(&h.uploads()), (vec![slot], vec![]));
}

#[test]
fn an_opaque_decode_marks_its_create() {
    for opaque in [true, false] {
        let mut h = harness();
        TestDecoder {
            opaque,
            ..TestDecoder::sized(4, 4)
        }
        .install(&mut h.app);
        let image = bytes_handle(1);
        h.show(&[&image]);
        let [picture] = h.settle_shown()[..] else {
            panic!("one picture");
        };
        assert_eq!(picture.opaque, opaque);
        let uploads = h.uploads();
        let [TextureUpload::Picture(PictureUpload::Create { opaque: sent, .. })] = &uploads[..]
        else {
            panic!("one create");
        };
        assert_eq!(*sent, opaque);
    }
}

#[test]
fn pictures_at_rest_want_no_frame() {
    let mut h = harness();
    TestDecoder::sized(8, 8).install(&mut h.app);
    let image = bytes_handle(1);
    h.show(&[&image]);
    h.settle_shown();
    drop(h.uploads());
    for _ in 0..3 {
        assert!(!h.frame_if_wanted());
    }
}

/// A frame starts the decode, then no frame is wanted until its delivery, which a wake
/// brings; the picture's upload then wants one.
#[test]
fn a_running_decode_asks_for_no_frame() {
    let mut h = harness();
    let (gate, entered) = Gate::closed();
    TestDecoder {
        gate: Some(Arc::clone(&gate)),
        ..TestDecoder::sized(8, 8)
    }
    .install(&mut h.app);
    let image = bytes_handle(1);
    h.show(&[&image]);
    h.frame();
    entered.recv_timeout(WAIT).expect("the decode starts");
    assert!(!h.frame_if_wanted());
    assert!(!h.app.plugin_work_pending());
    gate.open();
    assert!(h.deliver_next(), "the delivery changed an entry");
    assert!(h.frame_if_wanted(), "the upload wants a frame");
    assert!(matches!(h.cache().seen[..], [Drawn::Shown(_)]));
}

/// A steady frame with pictures on the GPU allocates nothing. `framebind-core` forbids
/// `unsafe`, so it cannot hold a counting allocator: each step of the cache that could touch
/// the heap is pinned instead. No job starts, no step is queued, no list of the cache grows,
/// and the app makes no element, layout node or reactive node.
#[test]
fn a_steady_frame_with_pictures_allocates_nothing() {
    let mut h = harness();
    let counts = TestDecoder::sized(16, 16).install(&mut h.app);
    let images = [1, 2, 3].map(bytes_handle);
    h.show(&images.each_ref());
    h.settle_shown();
    drop(h.uploads());
    // Warm up: the scene and the lists reach their room.
    for _ in 0..3 {
        h.frame();
    }
    let room = h.cache().room();
    let app_counts = AppCounts::of(&h.app);
    let decodes = counts.decodes();
    for _ in 0..20 {
        assert!(h.frame().iter().all(|d| matches!(d, Drawn::Shown(_))));
        assert!(h.uploads().is_empty());
    }
    assert_eq!(h.cache().room(), room);
    assert_eq!(AppCounts::of(&h.app), app_counts);
    assert_eq!(counts.decodes(), decodes);
    assert!(!h.app.plugin_work_pending());
}

#[test]
fn image_stats_count_decodes_and_evictions() {
    let mut h = harness();
    assert_eq!(h.app.image_stats(), crate::image::ImageStats::default());
    TestDecoder::sized(4, 4).install(&mut h.app);
    let (a, b) = (bytes_handle(1), bytes_handle(2));
    h.show(&[&a, &b]);
    h.settle_shown();
    drop(h.uploads());
    let stats = h.app.image_stats();
    assert_eq!(
        (stats.decodes, stats.bytes_held, stats.evictions),
        (2, 2 * 64, 0)
    );
    assert!(stats.decode_p50_us <= stats.decode_p95_us);
    // Memory pressure evicts what the last frame did not draw.
    h.show(&[&a]);
    h.frame();
    h.app.clear_text_caches();
    let stats = h.app.image_stats();
    assert_eq!((stats.bytes_held, stats.evictions), (64, 1));
    assert_eq!(
        steps(&h.uploads()).1.len(),
        1,
        "the evicted picture's slot is released"
    );
}

/// The decode time is the decoder's own: the loader's fetch is left out. The test's clock moves
/// only when the loader and the decoder move it.
#[test]
fn decode_times_count_only_the_decoder() {
    static NOW_US: AtomicU64 = AtomicU64::new(0);
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    fn clock() -> Instant {
        *ORIGIN.get_or_init(Instant::now) + Duration::from_micros(NOW_US.load(Ordering::SeqCst))
    }
    struct Timed;
    impl ImageDecoder for Timed {
        fn header(&self, _: &[u8], _: &CancelToken) -> Result<ImageHeader, ImageError> {
            NOW_US.fetch_add(5, Ordering::SeqCst);
            ImageHeader::new(4, 4)
        }
        fn decode(
            &self,
            _: &[u8],
            _: DecodeAsk,
            _: &CancelToken,
        ) -> Result<DecodedImage, ImageError> {
            NOW_US.fetch_add(7, Ordering::SeqCst);
            DecodedImage::new(4, 4, true, Zeroizing::new(vec![255; 64]))
        }
    }
    let mut h = harness();
    h.app.set_image_decoder(Some(Arc::new(Timed)));
    h.cache().clock = clock;
    let load: Loader = Arc::new(|_: &CancelToken| {
        NOW_US.fetch_add(1_000_000, Ordering::SeqCst);
        Ok(Zeroizing::new(vec![1; 4]))
    });
    let image = ImageHandle::new(Source::loader(b"k", load).expect("short key"));
    h.show(&[&image]);
    h.settle_shown();
    let stats = h.app.image_stats();
    assert_eq!((stats.decode_p50_us, stats.decode_p95_us), (12, 12));
}

/// One handle drawn by two apps on one thread: each entry keeps one holder for it, however many
/// frames draw it.
#[test]
fn two_apps_drawing_one_handle_keep_one_holder() {
    let (mut one, mut two) = (harness(), harness());
    TestDecoder::sized(8, 8).install(&mut one.app);
    TestDecoder::sized(8, 8).install(&mut two.app);
    let image = bytes_handle(1);
    one.show(&[&image]);
    two.show(&[&image]);
    one.settle_shown();
    two.settle_shown();
    for _ in 0..5 {
        one.frame();
        two.frame();
    }
    assert_eq!(one.cache().holders_of(&image), Some(1));
    assert_eq!(two.cache().holders_of(&image), Some(1));
}
