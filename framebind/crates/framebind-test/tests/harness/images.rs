//! The fake image ports and `with_decoder`.

use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use framebind_core::BuildCx;
use framebind_core::image::{
    AssetPath, AssetReader, DecodeAsk, ImageDecoder, ImageError, MAX_SOURCE_SIDE_PX,
};
use framebind_core::plugin::CancelToken;
use framebind_test::TestApp;
use framebind_test::images::{FakeAssets, FakeDecoder};

/// The hang guard of every wait on another thread here.
const HANG_GUARD: Duration = Duration::from_secs(10);

const ASK: DecodeAsk = DecodeAsk::new(512, 512);

#[test]
fn the_fake_decoder_answers_scripted_errors() {
    let live = CancelToken::new();
    let decoder = FakeDecoder::new();
    let encoded = FakeDecoder::encode(4, 4, [10, 20, 30, 255]);
    decoder.fail_next_decode(ImageError::Unsupported);
    decoder.fail_next_decode(ImageError::Platform);
    assert_eq!(
        decoder.decode(&encoded, ASK, &live).map(|_| ()),
        Err(ImageError::Unsupported)
    );
    assert_eq!(
        decoder.decode(&encoded, ASK, &live).map(|_| ()),
        Err(ImageError::Platform)
    );
    assert!(
        decoder.decode(&encoded, ASK, &live).is_ok(),
        "the script is used up"
    );
    decoder.fail_next_header(ImageError::Malformed);
    assert_eq!(decoder.header(&encoded, &live), Err(ImageError::Malformed));
    assert!(decoder.header(&encoded, &live).is_ok());
    assert_eq!((decoder.headers(), decoder.decodes()), (2, 3));
}

#[test]
fn the_fake_decoder_reads_headers_apart() {
    let live = CancelToken::new();
    let decoder = FakeDecoder::new();
    decoder.fail_next_decode(ImageError::Platform);
    let encoded = FakeDecoder::encode(1_200, 800, [0, 0, 0, 255]);
    let header = decoder
        .header(&encoded, &live)
        .expect("a test-format header");
    assert_eq!((header.width_px(), header.height_px()), (1_200, 800));
    assert_eq!(decoder.decodes(), 0, "a header read decodes nothing");
    // A header past the caps is refused from its sides alone: no buffer of its size is made.
    let huge = FakeDecoder::encode(MAX_SOURCE_SIDE_PX + 1, 1, [0, 0, 0, 255]);
    assert_eq!(decoder.header(&huge, &live), Err(ImageError::TooManyPixels));
    assert_eq!(decoder.header(b"FBTI", &live), Err(ImageError::Malformed));
    assert_eq!(
        decoder.header(b"PNG?????????????", &live),
        Err(ImageError::Unsupported)
    );
    assert_eq!((decoder.headers(), decoder.decodes()), (4, 0));
    assert_eq!(
        decoder.decode(&encoded, ASK, &live).map(|_| ()),
        Err(ImageError::Platform),
        "a decode script waits for a decode"
    );
}

#[test]
fn the_fake_decoder_fits_the_ask_and_premultiplies() {
    let live = CancelToken::new();
    let decoder = FakeDecoder::new();
    let wide = FakeDecoder::encode(1_200, 600, [200, 100, 50, 128]);
    let image = decoder.decode(&wide, ASK, &live).expect("decodes");
    assert_eq!((image.width_px(), image.height_px()), (512, 256));
    assert!(!image.is_opaque());
    assert_eq!(&image.pixels()[..4], &[100, 50, 25, 128]);
    let tall = FakeDecoder::encode(300, 900, [1, 2, 3, 255]);
    let image = decoder.decode(&tall, ASK, &live).expect("decodes");
    assert_eq!((image.width_px(), image.height_px()), (170, 512));
    assert!(image.is_opaque());
    let small = FakeDecoder::encode(40, 30, [1, 2, 3, 255]);
    let image = decoder.decode(&small, ASK, &live).expect("decodes");
    assert_eq!(
        (image.width_px(), image.height_px()),
        (40, 30),
        "never scaled up"
    );
}

#[test]
fn a_closed_gate_parks_decodes_until_opened() {
    let live = CancelToken::new();
    let decoder = Arc::new(FakeDecoder::new());
    let gate = decoder.close_gate();
    let (done_tx, done) = mpsc::channel();
    let worker = Arc::clone(&decoder);
    let thread = thread::spawn(move || {
        let encoded = FakeDecoder::encode(8, 8, [9, 9, 9, 255]);
        let decoded = worker
            .decode(&encoded, ASK, &CancelToken::new())
            .map(|image| image.width_px());
        let _ = done_tx.send(decoded);
    });
    assert!(gate.wait_parked(HANG_GUARD), "the decode parked");
    assert!(done.try_recv().is_err(), "a parked decode has not answered");
    gate.open();
    assert_eq!(done.recv_timeout(HANG_GUARD), Ok(Ok(8)));
    thread.join().expect("the decode thread ends");
    let encoded = FakeDecoder::encode(8, 8, [9, 9, 9, 255]);
    assert!(
        decoder.decode(&encoded, ASK, &live).is_ok(),
        "an opened gate stays open"
    );
}

#[test]
fn a_dropped_gate_lets_parked_decodes_go() {
    let decoder = Arc::new(FakeDecoder::new());
    let gate = decoder.close_gate();
    let (done_tx, done) = mpsc::channel();
    let worker = Arc::clone(&decoder);
    let thread = thread::spawn(move || {
        let encoded = FakeDecoder::encode(8, 8, [9, 9, 9, 255]);
        let decoded = worker.decode(&encoded, ASK, &CancelToken::new());
        let _ = done_tx.send(decoded.is_ok());
    });
    assert!(gate.wait_parked(HANG_GUARD), "the decode parked");
    drop(gate);
    assert_eq!(done.recv_timeout(HANG_GUARD), Ok(true));
    thread.join().expect("the decode thread ends");
}

#[test]
fn fake_assets_read_with_the_cap() {
    let live = CancelToken::new();
    let assets = FakeAssets::new();
    assets.insert("images/a.png", b"encoded".to_vec());
    assets.fail("images/broken.png", ImageError::Io);
    let path = |p| AssetPath::new(p).expect("a relative path");
    let read = assets
        .read(&path("images/a.png"), 7, &live)
        .expect("within the cap");
    assert_eq!(read.as_slice(), b"encoded");
    assert_eq!(
        assets.read(&path("images/a.png"), 6, &live).map(|_| ()),
        Err(ImageError::TooLarge)
    );
    assert_eq!(
        assets.read(&path("images/b.png"), 64, &live).map(|_| ()),
        Err(ImageError::NotFound)
    );
    assert_eq!(
        assets
            .read(&path("images/broken.png"), 64, &live)
            .map(|_| ()),
        Err(ImageError::Io)
    );
    assert_eq!(assets.reads(), 4);
    assert_eq!(
        format!("{assets:?}"),
        "FakeAssets { assets: 1, reads: 4, .. }"
    );
}

#[test]
fn with_decoder_installs_before_the_first_frame() {
    let decoder = Arc::new(FakeDecoder::new());
    let app = TestApp::with_decoder(|| |cx: &mut BuildCx| cx.element(), decoder.clone());
    assert_eq!(Arc::strong_count(&decoder), 2, "the app holds the decoder");
    assert!(app.now_ns() > 0, "the first frame was drawn");
    drop(app);
    assert_eq!(Arc::strong_count(&decoder), 1, "the app's clone dropped");
}

#[test]
fn a_cancelled_token_stops_each_fake_port() {
    let decoder = FakeDecoder::new();
    decoder.fail_next_header(ImageError::Platform);
    decoder.fail_next_decode(ImageError::Platform);
    let encoded = FakeDecoder::encode(4, 4, [10, 20, 30, 255]);
    let assets = FakeAssets::new();
    assets.insert("images/a.png", b"encoded".to_vec());
    let path = AssetPath::new("images/a.png").expect("a relative path");
    let cancelled = CancelToken::new();
    cancelled.cancel();
    assert_eq!(
        decoder.header(&encoded, &cancelled),
        Err(ImageError::Cancelled)
    );
    assert_eq!(
        decoder.decode(&encoded, ASK, &cancelled).map(|_| ()),
        Err(ImageError::Cancelled)
    );
    assert_eq!(
        assets.read(&path, 64, &cancelled).map(|_| ()),
        Err(ImageError::Cancelled)
    );
    assert_eq!(
        (decoder.headers(), decoder.decodes(), assets.reads()),
        (1, 1, 1)
    );
    // A cancelled call uses no scripted error: the next live calls still meet them.
    let live = CancelToken::new();
    assert_eq!(decoder.header(&encoded, &live), Err(ImageError::Platform));
    assert_eq!(
        decoder.decode(&encoded, ASK, &live).map(|_| ()),
        Err(ImageError::Platform)
    );
}

#[test]
fn a_cancel_at_the_gate_answers_cancelled() {
    let decoder = Arc::new(FakeDecoder::new());
    let gate = decoder.close_gate();
    let token = CancelToken::new();
    let (done_tx, done) = mpsc::channel();
    let (worker, worker_token) = (Arc::clone(&decoder), token.clone());
    let thread = thread::spawn(move || {
        let encoded = FakeDecoder::encode(8, 8, [9, 9, 9, 255]);
        let decoded = worker.decode(&encoded, ASK, &worker_token);
        let _ = done_tx.send(decoded.map(|_| ()));
    });
    assert!(gate.wait_parked(HANG_GUARD), "the decode parked");
    token.cancel();
    assert!(done.try_recv().is_err(), "a parked decode has not answered");
    gate.open();
    assert_eq!(
        done.recv_timeout(HANG_GUARD),
        Ok(Err(ImageError::Cancelled))
    );
    thread.join().expect("the decode thread ends");
}
