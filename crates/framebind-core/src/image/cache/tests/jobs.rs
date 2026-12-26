//! The cache's jobs: the pool of its own, the reserved places, the permit, the readers and the
//! checks a job makes.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use zeroize::Zeroizing;

use super::*;
use crate::image::cache::jobs::{RGBA_COPIES_HERE, covering};
use crate::image::{MAX_ENCODED_IMAGE_BYTES, MAX_IMAGE_KEY_BYTES, MAX_PENDING_IMAGES};
use crate::spawn;
use crate::ui_channel::WorkerStep;

#[test]
fn a_shown_image_is_decoded_once() {
    let mut h = harness();
    let counts = TestDecoder::sized(32, 16).install(&mut h.app);
    let image = bytes_handle(1);
    h.show(&[&image]);
    assert_eq!(h.frame(), [Drawn::Loading]);
    h.settle_shown();
    for _ in 0..5 {
        assert!(matches!(h.frame()[..], [Drawn::Shown(_)]));
    }
    assert_eq!(counts.decodes(), 1);
    let (creates, releases) = steps(&h.uploads());
    assert_eq!((creates.len(), releases.len()), (1, 0));
}

#[test]
fn the_pool_threads_are_named_framebind_image() {
    let mut h = harness();
    let counts = TestDecoder::sized(8, 8).install(&mut h.app);
    let image = bytes_handle(1);
    h.show(&[&image]);
    h.settle_shown();
    let threads = counts
        .threads
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    assert_eq!(threads[..], [Some("framebind-image".to_owned())]);
}

#[test]
fn no_decoder_fails_unavailable_with_no_job() {
    let mut h = harness();
    let image = bytes_handle(1);
    h.show(&[&image]);
    assert_eq!(h.frame(), [Drawn::Failed(ImageError::Unavailable)]);
    // No job ran, so nothing comes back.
    assert!(!h.app.plugin_work_pending());
}

/// Two image threads are made idle, then held where a push wakes them, before they take the
/// two decodes: the app's own `spawn` still runs and delivers.
#[test]
fn an_app_spawn_runs_while_two_decodes_park() {
    let mut h = harness();
    let (gate, entered) = Gate::closed();
    let counts = TestDecoder {
        gate: Some(Arc::clone(&gate)),
        ..TestDecoder::sized(8, 8)
    }
    .install(&mut h.app);
    let (step_tx, steps) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let held = Arc::new(Mutex::new(false));
    let hold = Arc::clone(&held);
    let released = Mutex::new(released);
    let step_tx = Mutex::new(step_tx);
    h.cache().pool().park_workers(move |step| {
        step_tx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(step)
            .ok();
        if step == WorkerStep::Woken && *hold.lock().unwrap_or_else(PoisonError::into_inner) {
            let released = released.lock().unwrap_or_else(PoisonError::into_inner);
            released
                .recv_timeout(WAIT)
                .expect("the test releases the worker");
        }
    });
    // Two decodes at once start both threads; once they end, both go idle.
    let (a, b) = (bytes_handle(1), bytes_handle(2));
    h.show(&[&a, &b]);
    h.frame();
    for _ in 0..2 {
        entered.recv_timeout(WAIT).expect("a decode starts");
    }
    gate.open();
    let mut idle = 0;
    while idle < 2 {
        if steps.recv_timeout(WAIT).expect("a worker reports") == WorkerStep::Idle {
            idle += 1;
        }
    }
    h.deliver_until(|cache| cache.decoded_waiting() == 2);
    // Now the two next decodes are held where their pushes wake the idle threads.
    *held.lock().unwrap_or_else(PoisonError::into_inner) = true;
    let (c, d) = (bytes_handle(3), bytes_handle(4));
    h.show(&[&a, &b, &c, &d]);
    h.frame();
    let mut woken = 0;
    while woken < 2 {
        if steps.recv_timeout(WAIT).expect("a worker reports") == WorkerStep::Woken {
            woken += 1;
        }
    }
    let got: Rc<Cell<Option<u32>>> = Rc::default();
    let g = Rc::clone(&got);
    assert!(h.app.update(move || spawn(|| 7, move |v| g.set(Some(v)))));
    while got.get().is_none() {
        h.deliver_next();
    }
    assert_eq!(got.get(), Some(7));
    assert_eq!(counts.decodes(), 2, "the held decodes have not run");
    release.send(()).ok();
    release.send(()).ok();
    h.settle_shown();
    assert_eq!(counts.decodes(), 4);
}

/// Decodes that panic each hand their place back, so later decodes still run.
#[test]
fn the_in_flight_count_recovers_without_done() {
    let mut h = harness();
    let counts = TestDecoder {
        panics_on: Some(9),
        ..TestDecoder::sized(8, 8)
    }
    .install(&mut h.app);
    let bad = [bytes_handle(9), bytes_handle(9)];
    h.show(&[&bad[0], &bad[1]]);
    h.frame();
    h.finish(&bad[0]);
    h.finish(&bad[1]);
    assert_eq!(
        h.frame(),
        [
            Drawn::Failed(ImageError::Platform),
            Drawn::Failed(ImageError::Platform)
        ]
    );
    let good = [bytes_handle(1), bytes_handle(2)];
    h.show(&[&good[0], &good[1]]);
    h.settle_shown();
    assert_eq!(counts.decodes(), 2);
}

/// The pool cannot start a thread: the job drops unrun, its place comes back as a delivery,
/// and its entry waits again; the next draw asks again.
#[test]
fn a_refused_job_puts_the_entry_back() {
    let mut h = harness();
    let counts = TestDecoder::sized(8, 8).install(&mut h.app);
    h.cache().pool().refuse_thread_starts();
    let image = bytes_handle(1);
    h.show(&[&image]);
    assert_eq!(h.frame(), [Drawn::Loading]);
    assert_eq!(h.cache().state_of(&image), Some("decoding"));
    assert!(h.deliver_next());
    assert_eq!(h.cache().state_of(&image), Some("waiting"));
    // At rest it asks the pool nothing more: no job, no result, no wake.
    assert!(!h.app.plugin_work_pending());
    assert!(h.woke.try_recv().is_err());
    // The place came back: the next draw starts (and loses) a job again.
    assert_eq!(h.frame(), [Drawn::Loading]);
    assert!(h.deliver_next());
    assert_eq!(h.cache().state_of(&image), Some("waiting"));
    assert_eq!(counts.decodes(), 0);
}

/// An entry that found the queue full gets a job when the queue empties, and the pool refuses
/// it: the delivery puts the entry back to waiting, and at rest nothing asks the pool again.
#[test]
fn an_overflowed_entry_is_not_asked_again_at_rest() {
    let mut h = harness();
    let counts = TestDecoder::sized(8, 8).install(&mut h.app);
    h.cache().pool().refuse_thread_starts();
    // Two take the places, the queue fills, and the last finds it full.
    let mut queued: Vec<ImageHandle> = (0..2 + MAX_PENDING_IMAGES)
        .map(|_| bytes_handle(1))
        .collect();
    let overflowed = bytes_handle(2);
    let mut drawn: Vec<&ImageHandle> = queued.iter().collect();
    drawn.push(&overflowed);
    h.show(&drawn);
    h.frame();
    assert_eq!(h.cache().queued(), MAX_PENDING_IMAGES);
    assert_eq!(h.cache().state_of(&overflowed), Some("waiting"));
    // The others go and a frame draws nothing: the queue is empty, the entry still shown.
    h.show(&[]);
    queued.clear();
    h.frame();
    assert_eq!(h.cache().queued(), 0);
    // The delivery gives it a job, which the pool refuses; the next takes it back.
    h.deliver_next();
    assert_eq!(h.cache().state_of(&overflowed), Some("decoding"));
    // The frames' own deliveries left wakes behind: drop them, so only the last delivery's
    // effect is seen.
    while h.woke.try_recv().is_ok() {}
    assert!(
        h.app.plugin_work_pending(),
        "the refused job's result waits"
    );
    h.app.deliver_plugin();
    assert_eq!(h.cache().state_of(&overflowed), Some("waiting"));
    assert!(!h.app.plugin_work_pending());
    assert!(h.woke.try_recv().is_err(), "no wake at rest");
    assert_eq!(counts.decodes(), 0);
}

/// A result that came back before the host set its wake hook wakes the host at `set_wake`,
/// once, also when a value of the app's waits too.
#[test]
fn set_wake_wakes_for_a_waiting_picture() {
    for with_value in [false, true] {
        let mut app = App::new(painter(), move || {
            if with_value {
                crate::ui_channel(|_: u32| {}).send(1).ok();
            }
            |cx: &mut BuildCx| cx.element()
        });
        app.set_viewport(400, 800, 1.0);
        TestDecoder::sized(8, 8).install(&mut app);
        // A refused job's result comes back at once, with no hook to call.
        app.image_cache().pool().refuse_thread_starts();
        app.image_cache().scripted = vec![(bytes_handle(1), ASK)];
        app.repaint_all();
        let frame = app.frame(FRAME_NS).expect("a repainted frame draws");
        app.recycle_scene(frame.scene);
        assert!(app.plugin_work_pending());
        let calls = Arc::new(AtomicUsize::new(0));
        let c = Arc::clone(&calls);
        app.set_wake(Arc::new(move || {
            c.fetch_add(1, Ordering::SeqCst);
        }));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "with a value: {with_value}"
        );
    }
}

/// A result that asked hook A before the host replaced it wakes the new hook B once, at
/// `set_wake`: B was never asked.
#[test]
fn replaced_hook_wakes_for_a_waiting_picture() {
    let mut app = App::new(painter(), || |cx: &mut BuildCx| cx.element());
    app.set_viewport(400, 800, 1.0);
    let first = Arc::new(AtomicUsize::new(0));
    let f = Arc::clone(&first);
    app.set_wake(Arc::new(move || {
        f.fetch_add(1, Ordering::SeqCst);
    }));
    TestDecoder::sized(8, 8).install(&mut app);
    // A refused job's result comes back at once and asks hook A.
    app.image_cache().pool().refuse_thread_starts();
    app.image_cache().scripted = vec![(bytes_handle(1), ASK)];
    app.repaint_all();
    let frame = app.frame(FRAME_NS).expect("a repainted frame draws");
    app.recycle_scene(frame.scene);
    assert!(app.plugin_work_pending());
    assert_eq!(first.load(Ordering::SeqCst), 1, "hook A asked once");
    let second = Arc::new(AtomicUsize::new(0));
    let s = Arc::clone(&second);
    app.set_wake(Arc::new(move || {
        s.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(second.load(Ordering::SeqCst), 1, "hook B");
}

/// A source waits for the large-decode permit while another holds it; its entry drops: its
/// job ends at once, while the permit is still held.
#[test]
fn dropping_an_entry_ends_its_permit_wait() {
    let mut h = harness();
    let (gate, entered) = Gate::closed();
    TestDecoder {
        gate: Some(Arc::clone(&gate)),
        ..TestDecoder::sized(5_000, 4_000)
    }
    .install(&mut h.app);
    let waits = h.cache().report_permit_waits();
    let (a, b) = (bytes_handle(1), bytes_handle(2));
    h.show(&[&a]);
    h.frame();
    entered.recv_timeout(WAIT).expect("`a` holds the permit");
    h.show(&[&a, &b]);
    h.frame();
    waits.recv_timeout(WAIT).expect("`b` waits for the permit");
    h.show(&[&a]);
    drop(b);
    h.frame();
    // `b`'s job was cancelled and woken: its result wakes the host with the gate still shut.
    h.deliver_next();
    gate.open();
    h.settle_shown();
}

/// The app drops while one large decode holds the permit and another waits for it: the
/// waiting job ends at once, its thread retiring, while the permit is still held.
#[test]
fn dropping_the_app_ends_a_permit_wait() {
    let mut h = harness();
    let (gate, entered) = Gate::closed();
    TestDecoder {
        gate: Some(Arc::clone(&gate)),
        ..TestDecoder::sized(5_000, 4_000)
    }
    .install(&mut h.app);
    let (step_tx, steps) = mpsc::channel();
    let step_tx = Mutex::new(step_tx);
    h.cache().pool().park_workers(move |step| {
        step_tx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(step)
            .ok();
    });
    let waits = h.cache().report_permit_waits();
    let (a, b) = (bytes_handle(1), bytes_handle(2));
    h.show(&[&a]);
    h.frame();
    entered.recv_timeout(WAIT).expect("`a` holds the permit");
    h.show(&[&a, &b]);
    h.frame();
    waits.recv_timeout(WAIT).expect("`b` waits for the permit");
    let retired = || {
        while steps.recv_timeout(WAIT).expect("a worker reports") != WorkerStep::Retired {}
    };
    drop(h);
    retired();
    gate.open();
    retired();
}

/// Three decodes, two places: the third starts only when a delivery frees a place, at rest,
/// with no frame; none of the three is refused.
#[test]
fn a_delivery_is_never_refused_at_rest() {
    let mut h = harness();
    let counts = TestDecoder::sized(8, 8).install(&mut h.app);
    let (step_tx, steps) = mpsc::channel();
    let step_tx = Mutex::new(step_tx);
    h.cache().pool().park_workers(move |step| {
        step_tx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(step)
            .ok();
    });
    let images = [bytes_handle(1), bytes_handle(2), bytes_handle(3)];
    h.show(&[&images[0], &images[1], &images[2]]);
    h.frame();
    // Both threads have run out of work: every job they were given has ended.
    let mut idle = 0;
    while idle < 2 {
        if steps.recv_timeout(WAIT).expect("a worker reports") == WorkerStep::Idle {
            idle += 1;
        }
    }
    h.deliver_next();
    assert_eq!(h.cache().decoded_waiting(), 2);
    // The delivery started the third job; its result wakes the host with no frame.
    h.deliver_next();
    assert_eq!(h.cache().decoded_waiting(), 3);
    assert_eq!(counts.decodes(), 3);
}

#[test]
fn a_second_large_source_waits_for_the_permit() {
    let mut h = harness();
    let (gate, entered) = Gate::closed();
    // 5,000 by 4,000 is 20 MP, above the 16 MP of a large decode.
    let counts = TestDecoder {
        gate: Some(Arc::clone(&gate)),
        ..TestDecoder::sized(5_000, 4_000)
    }
    .install(&mut h.app);
    let waits = h.cache().report_permit_waits();
    let (a, b) = (bytes_handle(1), bytes_handle(2));
    h.show(&[&a, &b]);
    h.frame();
    entered.recv_timeout(WAIT).expect("one large decode starts");
    waits
        .recv_timeout(WAIT)
        .expect("the other waits for the permit");
    assert_eq!(counts.headers.load(Ordering::SeqCst), 2);
    assert_eq!(
        counts
            .threads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len(),
        1,
        "only one large decode runs"
    );
    gate.open();
    h.settle_shown();
    assert_eq!(counts.decodes(), 2);
}

#[test]
fn an_asset_is_read_through_the_reader_with_its_cap() {
    let mut h = harness();
    TestDecoder::sized(8, 8).install(&mut h.app);
    let reader = TestReader::of(100);
    h.app
        .set_asset_reader(Some(reader.clone() as Arc<dyn AssetReader>));
    let image = asset_handle("photos/a.png");
    h.show(&[&image]);
    h.settle_shown();
    assert_eq!(reader.reads(), 1);
    assert_eq!(
        reader.caps.lock().unwrap_or_else(PoisonError::into_inner)[..],
        [MAX_ENCODED_IMAGE_BYTES]
    );
    assert_eq!(
        reader.paths.lock().unwrap_or_else(PoisonError::into_inner)[..],
        ["photos/a.png".to_owned()]
    );
}

#[test]
fn a_file_past_the_cap_is_never_read_whole() {
    let mut h = harness();
    TestDecoder::sized(8, 8).install(&mut h.app);
    // The reader finds the size past the cap and reads nothing.
    let reader = TestReader::of(MAX_ENCODED_IMAGE_BYTES + 1);
    h.app
        .set_file_reader(Some(reader.clone() as Arc<dyn FileReader>));
    let file = ImageHandle::new(Source::File(
        FilePath::new("/data/a.png").expect("absolute"),
    ));
    h.show(&[&file]);
    h.frame();
    h.finish(&file);
    assert_eq!(h.frame(), [Drawn::Failed(ImageError::TooLarge)]);
    assert_eq!(
        reader.caps.lock().unwrap_or_else(PoisonError::into_inner)[..],
        [MAX_ENCODED_IMAGE_BYTES]
    );
}

/// A reader that ignores the cap is held to it by the job.
#[test]
fn bytes_past_the_cap_from_a_reader_are_refused() {
    let mut h = harness();
    let counts = TestDecoder::sized(8, 8).install(&mut h.app);
    let reader = Arc::new(TestReader {
        ignores_cap: true,
        ..Arc::into_inner(TestReader::of(MAX_ENCODED_IMAGE_BYTES + 1)).expect("one holder")
    });
    h.app.set_asset_reader(Some(reader as Arc<dyn AssetReader>));
    let image = asset_handle("big.png");
    h.show(&[&image]);
    h.frame();
    h.finish(&image);
    assert_eq!(h.frame(), [Drawn::Failed(ImageError::TooLarge)]);
    assert_eq!(
        counts.headers.load(Ordering::SeqCst),
        0,
        "nothing reached the decoder"
    );
}

#[test]
fn an_oversize_loader_result_is_refused() {
    let mut h = harness();
    let counts = TestDecoder::sized(8, 8).install(&mut h.app);
    let load: Loader =
        Arc::new(|_: &CancelToken| Ok(Zeroizing::new(vec![1; MAX_ENCODED_IMAGE_BYTES + 1])));
    let image = ImageHandle::new(Source::loader(b"https://example/a", load).expect("short key"));
    h.show(&[&image]);
    h.frame();
    h.finish(&image);
    assert_eq!(h.frame(), [Drawn::Failed(ImageError::TooLarge)]);
    assert_eq!(counts.headers.load(Ordering::SeqCst), 0);
}

#[test]
fn a_loader_key_past_the_bound_is_refused() {
    let load: Loader = Arc::new(|_: &CancelToken| Ok(Zeroizing::new(vec![1])));
    let at = vec![b'k'; MAX_IMAGE_KEY_BYTES];
    assert!(Source::loader(&at, Arc::clone(&load)).is_ok());
    let past = vec![b'k'; MAX_IMAGE_KEY_BYTES + 1];
    assert_eq!(
        Source::loader(&past, load).err(),
        Some(ImageError::TooLarge)
    );
}

#[test]
fn held_bytes_past_the_cap_are_refused() {
    let past = Zeroizing::new(vec![1; MAX_ENCODED_IMAGE_BYTES + 1]);
    assert_eq!(Source::bytes(past).err(), Some(ImageError::TooLarge));
    let at = Zeroizing::new(vec![1; MAX_ENCODED_IMAGE_BYTES]);
    assert!(Source::bytes(at).is_ok());
}

/// The threat model relies on the output being sized by the ask.
#[test]
fn a_decode_wider_than_its_ask_is_refused() {
    let mut h = harness();
    TestDecoder {
        ignores_ask: true,
        ..TestDecoder::sized(200, 50)
    }
    .install(&mut h.app);
    let image = bytes_handle(1);
    h.show(&[&image]);
    h.frame();
    h.finish(&image);
    assert_eq!(h.frame(), [Drawn::Failed(ImageError::TooManyPixels)]);
    assert_eq!(h.app.image_stats().bytes_held, 0);
}

#[test]
fn from_rgba_copies_off_the_ui_thread() {
    let mut h = harness();
    let pixels: Vec<u8> = (0..16).collect();
    let source = Source::rgba(2, 2, false, Zeroizing::new(pixels.clone())).expect("2 x 2 x 4");
    let image = ImageHandle::new(source);
    h.show(&[&image]);
    h.settle_shown();
    assert_eq!(
        RGBA_COPIES_HERE.with(Cell::get),
        0,
        "no copy on the UI thread"
    );
    let uploads = h.uploads();
    let [
        TextureUpload::Picture(PictureUpload::Create {
            pixels: sent,
            opaque,
            ..
        }),
    ] = &uploads[..]
    else {
        panic!("one create: {uploads:?}");
    };
    assert_eq!((sent, *opaque), (&pixels, false));
}

#[test]
fn rgba_of_a_wrong_length_is_refused() {
    let short = Zeroizing::new(vec![0; 15]);
    assert_eq!(
        Source::rgba(2, 2, true, short).err(),
        Some(ImageError::Malformed)
    );
    let zero = Zeroizing::new(Vec::new());
    assert_eq!(
        Source::rgba(0, 2, true, zero).err(),
        Some(ImageError::Malformed)
    );
}

static BUNDLED: [u8; 4] = [1, 2, 3, 4];

/// A bundled slice needs no reader, and two handles of one slice share one entry.
#[test]
fn a_bundled_slice_needs_no_reader() {
    let mut h = harness();
    let counts = TestDecoder::sized(8, 8).install(&mut h.app);
    let source = || Source::bundled(&BUNDLED).expect("within the cap");
    let (a, b) = (ImageHandle::new(source()), ImageHandle::new(source()));
    h.show(&[&a, &b]);
    h.settle_shown();
    assert_eq!((h.cache().live(), counts.decodes()), (1, 1));
}

#[test]
fn a_covering_ask_stays_within_both_caps() {
    use crate::image::{DecodeAsk, ImageHeader, MAX_DECODED_IMAGE_BYTES, MAX_IMAGE_SIDE_PX};
    let within = |ask: DecodeAsk| {
        let (w, h) = (ask.max_width_px(), ask.max_height_px());
        w <= MAX_IMAGE_SIDE_PX
            && h <= MAX_IMAGE_SIDE_PX
            && (w * h * 4) as usize <= MAX_DECODED_IMAGE_BYTES
    };
    let header = |w, h| ImageHeader::new(w, h).expect("within the source caps");
    // Covering 2048 by 1024 in a 128 px square takes the height: 256 by 128.
    let ask = covering(header(2_048, 1_024), DecodeAsk::new(128, 128));
    assert_eq!((ask.max_width_px(), ask.max_height_px()), (256, 128));
    // Never above the source.
    let ask = covering(header(100, 50), DecodeAsk::new(4_096, 4_096));
    assert_eq!((ask.max_width_px(), ask.max_height_px()), (100, 50));
    // The side cap binds: a long strip in a 4,096 px box.
    let ask = covering(header(32_768, 64), DecodeAsk::new(4_096, 4_096));
    assert!(within(ask), "{ask:?}");
    assert_eq!((ask.max_width_px(), ask.max_height_px()), (4_096, 8));
    // The byte cap binds: 4,096 square would be 64 MiB.
    let ask = covering(header(8_192, 8_192), DecodeAsk::new(4_096, 4_096));
    assert!(within(ask), "{ask:?}");
    assert_eq!((ask.max_width_px(), ask.max_height_px()), (2_048, 2_048));
}
