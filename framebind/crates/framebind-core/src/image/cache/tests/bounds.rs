//! The cache's bounds and the behaviour at each: bytes, slots, entries, the queue of jobs and
//! the upload budget.

use std::sync::Arc;

use super::*;
use crate::image::cache::{WARN_IMAGES_OVER_BUDGET, ask_for};
use crate::image::{MAX_IMAGE_CACHE_BYTES, MAX_IMAGE_ENTRIES, MAX_IMAGES, MAX_PENDING_IMAGES};

/// 2,048 by 2,048: 16 MiB of pixels, half the cache.
const HALF: DecodeAsk = DecodeAsk::new(2_048, 2_048);

fn over_budget_warnings(app: &mut App) -> u64 {
    app.take_warnings()
        .iter()
        .filter(|w| w.kind == WARN_IMAGES_OVER_BUDGET)
        .map(|w| w.count)
        .sum()
}

#[test]
fn shown_entries_are_never_evicted() {
    let mut h = harness();
    TestDecoder::sized(2_048, 2_048).install(&mut h.app);
    let [a, b, c, d] = [1, 2, 3, 4].map(bytes_handle);
    h.show_at(&[(&a, HALF), (&b, HALF)]);
    h.settle_shown();
    assert_eq!(h.app.image_stats().bytes_held, MAX_IMAGE_CACHE_BYTES);
    // A third while both are shown finds no room.
    h.show_at(&[(&a, HALF), (&b, HALF), (&c, HALF)]);
    h.frame();
    h.finish(&c);
    let seen = h.frame();
    assert!(matches!(seen[..2], [Drawn::Shown(_), Drawn::Shown(_)]));
    assert_eq!(seen[2], Drawn::Failed(ImageError::CacheFull));
    assert_eq!(over_budget_warnings(&mut h.app), 1);
    assert_eq!(h.app.image_stats().evictions, 0);
    // Two frames without `a`: it is no longer shown, and the next picture evicts it.
    h.show_at(&[(&b, HALF)]);
    h.frame();
    h.frame();
    h.show_at(&[(&b, HALF), (&d, HALF)]);
    let seen = h.settle_shown();
    assert_eq!(seen.len(), 2);
    assert_eq!(h.cache().state_of(&a), None);
    assert_eq!(h.app.image_stats().evictions, 1);
    assert_eq!(h.app.image_stats().bytes_held, MAX_IMAGE_CACHE_BYTES);
}

/// `c` found the cache full of shown pictures. Once `a` and `b` leave the screen, `c` is tried
/// again: it decodes, and the least recently drawn of the two makes room.
#[test]
fn a_full_picture_decodes_once_room_is_free() {
    let mut h = harness();
    let counts = TestDecoder::sized(2_048, 2_048).install(&mut h.app);
    let [a, b, c] = [1, 2, 3].map(bytes_handle);
    h.show_at(&[(&a, HALF), (&b, HALF)]);
    h.settle_shown();
    h.show_at(&[(&a, HALF), (&b, HALF), (&c, HALF)]);
    h.frame();
    h.finish(&c);
    assert_eq!(h.frame()[2], Drawn::Failed(ImageError::CacheFull));
    h.show_at(&[(&c, HALF)]);
    // In this frame `a` and `b` still count as shown; from the next one they do not.
    assert_eq!(h.frame(), [Drawn::Failed(ImageError::CacheFull)]);
    let [_] = h.settle_shown()[..] else {
        panic!("`c` alone");
    };
    assert_eq!(counts.decodes(), 4);
    assert_eq!(h.app.image_stats().evictions, 1);
}

/// While the pictures that fill the cache stay on screen, the pictures that found it full are
/// not decoded again, frame after frame.
#[test]
fn full_pictures_wait_while_the_cache_is_shown() {
    let mut h = harness();
    let counts = TestDecoder::sized(2_048, 2_048).install(&mut h.app);
    let [a, b, c, d] = [1, 2, 3, 4].map(bytes_handle);
    h.show_at(&[(&a, HALF), (&b, HALF)]);
    h.settle_shown();
    h.show_at(&[(&a, HALF), (&b, HALF), (&c, HALF), (&d, HALF)]);
    h.frame();
    h.finish(&c);
    h.finish(&d);
    let full = Drawn::Failed(ImageError::CacheFull);
    assert_eq!(h.frame()[2..], [full, full]);
    for _ in 0..5 {
        assert_eq!(h.frame()[2..], [full, full]);
    }
    assert_eq!(counts.decodes(), 4);
    assert!(!h.app.plugin_work_pending());
}

/// An entry drawn while the queue was full of entries drawn in that frame is queued when a job
/// ends, with no frame.
#[test]
fn an_overflowed_entry_is_queued_when_a_job_ends() {
    let mut h = harness();
    let (gate, entered) = Gate::closed();
    TestDecoder {
        gate: Some(Arc::clone(&gate)),
        ..TestDecoder::sized(8, 8)
    }
    .install(&mut h.app);
    let images: Vec<ImageHandle> = (0..2 + MAX_PENDING_IMAGES)
        .map(|_| bytes_handle(1))
        .collect();
    let overflowed = bytes_handle(2);
    let mut drawn: Vec<&ImageHandle> = images.iter().collect();
    drawn.push(&overflowed);
    h.show(&drawn);
    h.frame();
    entered.recv_timeout(WAIT).expect("a decode starts");
    entered.recv_timeout(WAIT).expect("a decode starts");
    assert_eq!(h.cache().state_of(&overflowed), Some("waiting"));
    gate.open();
    h.deliver_until(|cache| cache.decoded_waiting() == drawn.len());
    assert_eq!(h.cache().state_of(&overflowed), Some("decoded"));
}

#[test]
fn uploads_stop_at_the_frame_budget() {
    let mut h = harness();
    TestDecoder::sized(1_024, 1_024).install(&mut h.app);
    let ask = DecodeAsk::new(1_024, 1_024);
    let images = [1, 2, 3].map(bytes_handle);
    h.show_at(&images.each_ref().map(|i| (i, ask)));
    h.frame();
    h.deliver_until(|cache| cache.decoded_waiting() == 3);
    // 4 MiB each: two fill the 8 MiB of a frame, the third waits for the next one.
    let seen = h.frame();
    assert_eq!(
        seen.iter().filter(|d| matches!(d, Drawn::Shown(_))).count(),
        2
    );
    assert_eq!(steps(&h.uploads()).0.len(), 2);
    assert!(h.frame_if_wanted(), "the waiting upload wants a frame");
    assert_eq!(steps(&h.uploads()).0.len(), 1);
    assert!(!h.frame_if_wanted());
}

#[test]
fn an_oversize_create_goes_alone_in_a_frame() {
    let mut h = harness();
    TestDecoder::sized(2_048, 2_048).install(&mut h.app);
    let (big, small) = (bytes_handle(1), bytes_handle(2));
    h.show_at(&[(&big, HALF), (&small, DecodeAsk::new(1_024, 1_024))]);
    h.frame();
    h.deliver_until(|cache| cache.decoded_waiting() == 2);
    // Whichever came first, the 16 MiB create is alone in its frame.
    h.frame();
    let first = h.uploads();
    h.frame();
    let second = h.uploads();
    assert_eq!((steps(&first).0.len(), steps(&second).0.len()), (1, 1));
    let lens: Vec<usize> = [first, second]
        .iter()
        .flatten()
        .filter_map(|u| match u {
            TextureUpload::Picture(PictureUpload::Create { pixels, .. }) => Some(pixels.len()),
            _ => None,
        })
        .collect();
    assert!(
        lens.contains(&(16 << 20)) && lens.contains(&(4 << 20)),
        "{lens:?}"
    );
}

/// At the entry bound, a failed entry not shown goes before a shown one does, and before an
/// older picture on the GPU.
#[test]
fn the_entry_bound_evicts_failed_entries_first() {
    let mut h = harness();
    TestDecoder::sized(8, 8).install(&mut h.app);
    let good = bytes_handle(0);
    h.show(&[&good]);
    h.settle_shown();
    h.app.set_image_decoder(None);
    let failed: Vec<ImageHandle> = (0..MAX_IMAGE_ENTRIES - 1)
        .map(|_| bytes_handle(1))
        .collect();
    h.show(&failed.iter().collect::<Vec<_>>());
    assert!(
        h.frame()
            .iter()
            .all(|d| *d == Drawn::Failed(ImageError::Unavailable))
    );
    assert_eq!(h.cache().live(), MAX_IMAGE_ENTRIES);
    h.show(&[]);
    h.frame();
    h.frame();
    let new = bytes_handle(2);
    h.show(&[&new]);
    h.frame();
    assert_eq!(h.cache().live(), MAX_IMAGE_ENTRIES);
    assert_eq!(
        h.cache().state_of(&good),
        Some("on_gpu"),
        "the older picture stays"
    );
    assert_eq!(h.app.image_stats().evictions, 1);
}

#[test]
fn the_entry_bound_refuses_when_all_are_shown() {
    let mut h = harness();
    let images: Vec<ImageHandle> = (0..=MAX_IMAGE_ENTRIES).map(|_| bytes_handle(1)).collect();
    h.show(&images.iter().collect::<Vec<_>>());
    let seen = h.frame();
    assert_eq!(
        seen[MAX_IMAGE_ENTRIES],
        Drawn::Failed(ImageError::CacheFull)
    );
    assert_eq!(h.cache().live(), MAX_IMAGE_ENTRIES);
    assert_eq!(over_budget_warnings(&mut h.app), 1);
}

#[test]
fn the_slot_bound_refuses_when_all_are_shown() {
    let mut h = harness();
    TestDecoder::sized(1, 1).install(&mut h.app);
    let images: Vec<ImageHandle> = (0..=MAX_IMAGES).map(|_| bytes_handle(1)).collect();
    h.show(&images.iter().collect::<Vec<_>>());
    let seen = h.settle();
    let shown = seen.iter().filter(|d| matches!(d, Drawn::Shown(_))).count();
    assert_eq!(shown, MAX_IMAGES);
    assert!(seen.contains(&Drawn::Failed(ImageError::CacheFull)));
    assert!(over_budget_warnings(&mut h.app) >= 1);
}

#[test]
fn a_full_queue_replaces_an_unshown_job() {
    let mut h = harness();
    let (gate, entered) = Gate::closed();
    TestDecoder {
        gate: Some(Arc::clone(&gate)),
        ..TestDecoder::sized(8, 8)
    }
    .install(&mut h.app);
    // Two decode behind the gate; the rest wait in the queue, in draw order.
    let images: Vec<ImageHandle> = (0..2 + MAX_PENDING_IMAGES)
        .map(|_| bytes_handle(1))
        .collect();
    h.show(&images.iter().collect::<Vec<_>>());
    h.frame();
    entered.recv_timeout(WAIT).expect("a decode starts");
    entered.recv_timeout(WAIT).expect("a decode starts");
    assert_eq!(h.cache().queued(), MAX_PENDING_IMAGES);
    // A new one in a frame that draws nothing else replaces the oldest queued one.
    let new = bytes_handle(2);
    h.show(&[&new]);
    h.frame();
    assert_eq!(h.cache().queued(), MAX_PENDING_IMAGES);
    assert_eq!(h.cache().state_of(&images[2]), Some("waiting"));
    assert_eq!(h.cache().state_of(&new), Some("queued"));
    // When every queued one was drawn in this frame, a new one waits with no job.
    let later = bytes_handle(3);
    let mut drawn: Vec<&ImageHandle> = images[3..].iter().collect();
    drawn.push(&new);
    drawn.push(&later);
    h.show(&drawn);
    h.frame();
    assert_eq!(h.cache().state_of(&later), Some("waiting"));
    assert_eq!(h.cache().queued(), MAX_PENDING_IMAGES);
    gate.open();
}

#[test]
fn the_ask_rounds_up_to_its_step() {
    let sides = |ask: DecodeAsk| (ask.max_width_px(), ask.max_height_px());
    assert_eq!(sides(ask_for(1.0, 64.0)), (64, 64));
    assert_eq!(sides(ask_for(64.5, 129.0)), (128, 192));
    assert_eq!(sides(ask_for(5_000.0, 4_096.0)), (4_096, 4_096));
    assert_eq!(sides(ask_for(f32::NAN, -3.0)), (1, 1));
}

#[test]
fn handles_with_one_key_share_an_entry() {
    let mut h = harness();
    TestDecoder::sized(8, 8).install(&mut h.app);
    let reader = TestReader::of(10);
    h.app
        .set_asset_reader(Some(reader.clone() as Arc<dyn AssetReader>));
    let (a, b) = (asset_handle("a.png"), asset_handle("a.png"));
    h.show(&[&a, &b]);
    h.settle_shown();
    assert_eq!(h.cache().live(), 1);
    assert_eq!(reader.reads(), 1);
}
