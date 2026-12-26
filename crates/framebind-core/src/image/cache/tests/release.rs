//! How pictures go: the background's release, the lock, a lost surface, a failed upload, the
//! last handle's drop, memory pressure, and the keep switch through each.

use std::sync::Arc;

use framebind_render::backend::SlotSet;

use super::*;
use crate::image::{MAX_IMAGES, MAX_KEPT_ENCODED_BYTES};

/// An app showing one asset of `len` encoded bytes, with the keep switch `keep`: the harness,
/// the reader, the decoder's counts and the handle.
fn shown_asset(keep: bool, len: usize) -> (Harness, Arc<TestReader>, Arc<Counts>, ImageHandle) {
    let mut h = harness();
    h.app.set_keep_pictures_in_background(keep);
    let counts = TestDecoder::sized(8, 8).install(&mut h.app);
    let reader = TestReader::of(len);
    h.app
        .set_asset_reader(Some(reader.clone() as Arc<dyn AssetReader>));
    let image = asset_handle("a.png");
    h.show(&[&image]);
    h.settle_shown();
    drop(h.uploads());
    (h, reader, counts, image)
}

#[test]
fn the_background_releases_by_default() {
    let (mut h, reader, _, image) = shown_asset(false, 10);
    assert_eq!(h.cache().kept_bytes(), 0, "nothing kept without the switch");
    h.app.release_pictures(false);
    assert_eq!(steps(&h.uploads()).1.len(), 1);
    assert_eq!(h.cache().state_of(&image), None);
    h.settle_shown();
    assert_eq!(reader.reads(), 2, "read again");
}

#[test]
fn the_switch_keeps_encoded_bytes_in_the_background() {
    let (mut h, reader, counts, image) = shown_asset(true, 10);
    assert_eq!(h.cache().kept_bytes(), 10);
    h.app.release_pictures(true);
    assert_eq!(steps(&h.uploads()).1.len(), 1, "the texture goes");
    assert_eq!(h.cache().state_of(&image), Some("lost"));
    assert_eq!(h.app.image_stats().bytes_held, 0);
    h.settle_shown();
    assert_eq!(
        reader.reads(),
        1,
        "decoded from the kept bytes, not read again"
    );
    assert_eq!(counts.decodes(), 2);
}

#[test]
fn release_pictures_keeps_only_shown_encoded_bytes() {
    let (mut h, _, _, a) = shown_asset(true, 10);
    let b = asset_handle("b.png");
    h.show(&[&a, &b]);
    h.settle_shown();
    assert_eq!(h.cache().kept_bytes(), 20);
    // Two frames without `b`: it is not shown.
    h.show(&[&a]);
    h.frame();
    h.frame();
    h.app.release_pictures(true);
    assert_eq!(h.cache().state_of(&a), Some("lost"));
    assert_eq!(h.cache().state_of(&b), None);
    assert_eq!(h.cache().kept_bytes(), 10);
}

#[test]
fn kept_bytes_stop_at_their_bound() {
    let third = MAX_KEPT_ENCODED_BYTES * 3 / 8;
    let (mut h, _, _, a) = shown_asset(true, third);
    let (b, c) = (asset_handle("b.png"), asset_handle("c.png"));
    h.show(&[&a, &b]);
    h.settle_shown();
    h.show(&[&a, &b, &c]);
    h.settle_shown();
    // Three would pass the bound: the least recently drawn one's bytes went.
    assert_eq!(h.cache().kept_bytes(), 2 * third);
    assert!(h.cache().kept_bytes() <= MAX_KEPT_ENCODED_BYTES);
}

#[test]
fn wipe_sensitive_releases_and_wipes_kept_bytes() {
    let (mut h, reader, _, image) = shown_asset(true, 10);
    h.app.wipe_sensitive();
    assert_eq!(steps(&h.uploads()).1.len(), 1);
    assert_eq!(h.cache().kept_bytes(), 0);
    assert_eq!(h.cache().state_of(&image), None);
    assert!(h.app.take_purge_request());
    h.settle_shown();
    assert_eq!(reader.reads(), 2);
}

#[test]
fn a_lock_drops_kept_bytes_even_with_the_switch() {
    let (mut h, reader, _, _) = shown_asset(true, 10);
    assert_eq!(h.cache().kept_bytes(), 10);
    h.app.wipe_sensitive();
    assert_eq!(h.cache().kept_bytes(), 0);
    h.settle_shown();
    assert_eq!(reader.reads(), 2, "the lock left no bytes to decode from");
}

#[test]
fn wipe_sensitive_drops_pictures_with_the_switch_set() {
    let (mut h, _, _, image) = shown_asset(true, 10);
    h.app.wipe_sensitive();
    assert_eq!(h.cache().live(), 0);
    assert_eq!(h.cache().state_of(&image), None);
}

#[test]
fn wipe_text_leaves_pictures_alone() {
    let (mut h, reader, counts, image) = shown_asset(true, 10);
    h.app.wipe_text();
    assert!(h.uploads().is_empty());
    assert_eq!(h.cache().state_of(&image), Some("on_gpu"));
    assert_eq!(h.cache().kept_bytes(), 10);
    assert!(matches!(h.frame()[..], [Drawn::Shown(_)]));
    assert_eq!((reader.reads(), counts.decodes()), (1, 1));
}

#[test]
fn release_pictures_asks_for_a_purge() {
    let mut h = harness();
    h.app.release_pictures(false);
    assert!(!h.app.take_purge_request(), "nothing released, no purge");
    let (mut h, _, _, _) = shown_asset(false, 10);
    assert!(!h.app.take_purge_request());
    h.app.release_pictures(false);
    assert!(h.app.take_purge_request());
}

/// A picture decoded before the release and not yet delivered: its result drops, wiped, and
/// nothing reaches the GPU, even for an entry the keep switch keeps.
#[test]
fn a_late_delivery_after_release_is_wiped() {
    let (mut h, _, counts, image) = shown_asset(true, 10);
    h.app.images_lost();
    h.frame();
    // The decode from the kept bytes has ended; its result waits.
    h.woke
        .recv_timeout(WAIT)
        .expect("the result wakes the host");
    assert_eq!(counts.decodes(), 2);
    h.app.release_pictures(true);
    assert_eq!(h.cache().state_of(&image), Some("lost"));
    assert!(!h.app.deliver_plugin(), "the result was dropped");
    h.show(&[]);
    h.frame();
    assert!(h.uploads().is_empty());
    assert_eq!(h.app.image_stats().bytes_held, 0);
}

/// The release cancels the running job: it ends `Cancelled`, and every buffer and clone it
/// held drops with it, so only the app's handle holds the source.
#[test]
fn a_job_cancelled_at_release_drops_its_buffers() {
    let mut h = harness();
    let (gate, entered) = Gate::closed();
    let counts = TestDecoder {
        gate: Some(Arc::clone(&gate)),
        ..TestDecoder::sized(8, 8)
    }
    .install(&mut h.app);
    let image = bytes_handle(1);
    h.show(&[&image]);
    h.frame();
    entered.recv_timeout(WAIT).expect("the decode starts");
    assert_eq!(
        Arc::strong_count(&image.0.source),
        3,
        "the handle, the entry, the job"
    );
    h.app.release_pictures(false);
    h.show(&[]);
    gate.open();
    h.deliver_next();
    assert_eq!(counts.decodes(), 1);
    assert_eq!(Arc::strong_count(&image.0.source), 1, "only the handle");
}

#[test]
fn the_last_handle_drop_releases_its_entry() {
    let mut h = harness();
    TestDecoder::sized(8, 8).install(&mut h.app);
    let (a, a_too, b) = (
        asset_handle("a.png"),
        asset_handle("a.png"),
        bytes_handle(1),
    );
    h.app
        .set_asset_reader(Some(TestReader::of(10) as Arc<dyn AssetReader>));
    h.show(&[&a, &a_too, &b]);
    h.settle_shown();
    drop(h.uploads());
    h.show(&[]);
    // One of the two handles of `a` drops: its entry stays.
    drop(a);
    h.frame();
    assert_eq!(h.cache().state_of(&a_too), Some("on_gpu"));
    // The last drops: no frame is asked for, and the next frame releases it.
    drop(a_too);
    assert!(!h.frame_if_wanted());
    h.frame();
    assert_eq!(steps(&h.uploads()).1.len(), 1);
    assert_eq!(h.cache().live(), 1);
    assert_eq!(h.cache().state_of(&b), Some("on_gpu"));
}

#[test]
fn a_lock_drops_every_key() {
    let mut h = harness();
    TestDecoder::sized(8, 8).install(&mut h.app);
    h.app
        .set_asset_reader(Some(TestReader::of(10) as Arc<dyn AssetReader>));
    let images = [
        asset_handle("a.png"),
        asset_handle("b.png"),
        bytes_handle(1),
    ];
    h.show(&images.each_ref());
    h.settle_shown();
    for image in &images {
        assert_eq!(
            Arc::strong_count(&image.0.source),
            2,
            "the handle and the entry"
        );
    }
    h.app.wipe_sensitive();
    assert_eq!(h.cache().live(), 0);
    for image in &images {
        assert_eq!(Arc::strong_count(&image.0.source), 1, "only the handle");
    }
}

#[test]
fn images_lost_decodes_from_kept_bytes() {
    let (mut h, reader, counts, image) = shown_asset(true, 10);
    h.app.images_lost();
    assert!(
        h.uploads().is_empty(),
        "nothing to release on a new surface"
    );
    assert_eq!(h.cache().state_of(&image), Some("lost"));
    h.settle_shown();
    assert_eq!((reader.reads(), counts.decodes()), (1, 2));
}

#[test]
fn images_lost_drops_the_old_surfaces_steps() {
    let mut h = harness();
    TestDecoder::sized(8, 8).install(&mut h.app);
    let image = bytes_handle(1);
    h.show(&[&image]);
    h.settle_shown();
    // The create was never taken: it was for the old surface.
    h.app.images_lost();
    assert!(h.uploads().is_empty());
    let [picture] = h.settle_shown()[..] else {
        panic!("one picture");
    };
    assert_eq!(steps(&h.uploads()), (vec![picture.slot.index()], vec![]));
}

#[test]
fn a_failed_slot_retries_once_then_fails() {
    let mut h = harness();
    let counts = TestDecoder::sized(8, 8).install(&mut h.app);
    let image = bytes_handle(1);
    h.show(&[&image]);
    let [first] = h.settle_shown()[..] else {
        panic!("one picture");
    };
    drop(h.uploads());
    let mut failed = SlotSet::new();
    failed.insert(first.slot);
    h.app.pictures_failed(failed);
    let [second] = h.settle_shown()[..] else {
        panic!("one picture, once more");
    };
    assert!(
        h.uploads()
            .iter()
            .all(|u| !matches!(u, TextureUpload::Picture(PictureUpload::Release { .. })))
    );
    let mut failed = SlotSet::new();
    failed.insert(second.slot);
    h.app.pictures_failed(failed);
    assert_eq!(h.frame(), [Drawn::Failed(ImageError::OutOfMemory)]);
    assert_eq!(counts.decodes(), 2);
    assert_eq!(h.app.image_stats().bytes_held, 0);
}

/// A report about a slot whose new create the host has not taken is about the slot's earlier
/// picture: the new one stays, and its create is sent once.
#[test]
fn a_stale_failure_report_is_skipped() {
    let mut h = harness();
    TestDecoder::sized(1, 1).install(&mut h.app);
    let mut images: Vec<ImageHandle> = (0..MAX_IMAGES).map(|_| bytes_handle(1)).collect();
    h.show(&images.iter().collect::<Vec<_>>());
    let slot = h.settle_shown()[0].slot;
    drop(h.uploads());
    // The first picture goes; a new one takes its slot, and its create waits for the host.
    let gone = images.remove(0);
    h.show(&images.iter().collect::<Vec<_>>());
    drop(gone);
    h.frame();
    drop(h.uploads());
    let new = bytes_handle(2);
    images.push(new.clone());
    h.show(&images.iter().collect::<Vec<_>>());
    assert_eq!(h.settle_shown().last().map(|p| p.slot), Some(slot));
    let mut failed = SlotSet::new();
    failed.insert(slot);
    h.app.pictures_failed(failed);
    assert_eq!(h.cache().state_of(&new), Some("on_gpu"));
    assert_eq!(steps(&h.uploads()), (vec![slot.index()], vec![]));
}

/// A picture whose retry reached the GPU and then left it with a surface gets a retry again.
#[test]
fn a_new_surface_gives_another_retry() {
    let mut h = harness();
    let counts = TestDecoder::sized(8, 8).install(&mut h.app);
    let image = bytes_handle(1);
    h.show(&[&image]);
    let fail = |h: &mut Harness, picture: OnGpu| {
        drop(h.uploads());
        let mut failed = SlotSet::new();
        failed.insert(picture.slot);
        h.app.pictures_failed(failed);
    };
    let [first] = h.settle_shown()[..] else {
        panic!("one picture");
    };
    fail(&mut h, first);
    let [_] = h.settle_shown()[..] else {
        panic!("the retry");
    };
    drop(h.uploads());
    h.app.images_lost();
    let [again] = h.settle_shown()[..] else {
        panic!("on the new surface");
    };
    fail(&mut h, again);
    let [_] = h.settle_shown()[..] else {
        panic!("a retry again");
    };
    assert_eq!(counts.decodes(), 4);
}

/// A picture whose create the host has not taken leaves with no step at all: the create is
/// taken back, wiped, and no release or purge is asked for.
#[test]
fn a_release_takes_back_an_untaken_create() {
    let mut h = harness();
    TestDecoder::sized(8, 8).install(&mut h.app);
    let image = bytes_handle(1);
    h.show(&[&image]);
    h.settle_shown();
    h.app.release_pictures(false);
    assert!(h.uploads().is_empty());
    assert!(!h.app.take_purge_request());
    assert_eq!(h.cache().state_of(&image), None);
}

#[test]
fn memory_pressure_drops_kept_bytes() {
    let (mut h, _, _, image) = shown_asset(true, 10);
    h.app.clear_text_caches();
    assert_eq!(h.cache().kept_bytes(), 0);
    assert_eq!(
        h.cache().state_of(&image),
        Some("on_gpu"),
        "drawn in the last frame"
    );
}
