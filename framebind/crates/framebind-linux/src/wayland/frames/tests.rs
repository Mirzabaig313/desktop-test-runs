//! The frame source over a recording surface and the fake backend: which requests reach the
//! surface, between which backend calls, and on which thread.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use framebind_host::AppConfig;
use framebind_host::host::{HostCore, NoAccessibility};
use framebind_host::testing::{Call, FakeBackend, Probe, WAIT, heap, recording_log};
use framebind_render::backend::{FramePacket, Purge, RenderError, TextureUpload, Warning};
use framebind_render::color::Rgba;
use framebind_render::geometry::Size;
use framebind_render::scene::Scene;

use super::{FrameSource, FrameSurface};
use crate::test_support::fonts;

/// A request on the surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sent {
    Frame,
    Commit,
    Flush,
    Destination(i32, i32),
}

/// Sends each request, with how many backend calls came before it and the thread it was made on.
struct RecordingSurface {
    sent: Sender<(Sent, usize, String)>,
    calls: Arc<Mutex<Vec<Call>>>,
    /// Whether the compositor showed every commit; true unless a test says otherwise.
    shown: AtomicBool,
    /// How many callbacks were asked for that are no tick.
    shown_asked: AtomicUsize,
    /// How many ticks were asked for that no present carries.
    alone_asked: AtomicUsize,
}

impl RecordingSurface {
    fn record(&self, sent: Sent) {
        let before = self.calls.lock().expect("calls lock").len();
        let thread = std::thread::current().name().unwrap_or("").to_owned();
        let _ = self.sent.send((sent, before, thread));
    }
}

impl FrameSurface for RecordingSurface {
    fn request_frame(&self) {
        self.record(Sent::Frame);
    }

    fn request_tick(&self) {
        self.alone_asked.fetch_add(1, Ordering::SeqCst);
        self.record(Sent::Frame);
    }

    fn request_shown(&self) {
        self.shown_asked.fetch_add(1, Ordering::SeqCst);
    }

    fn is_shown(&self) -> bool {
        self.shown.load(Ordering::SeqCst)
    }

    fn commit(&self) {
        self.record(Sent::Commit);
    }

    fn flush(&self) {
        self.record(Sent::Flush);
    }

    fn set_destination(&self, width: i32, height: i32) {
        self.record(Sent::Destination(width, height));
    }
}

/// The backends' size in these tests.
const SIZE: Size = Size { w: 400, h: 300 };

/// Another buffer size.
const LARGER: Size = Size { w: 800, h: 600 };

type SentRequests = Receiver<(Sent, usize, String)>;

/// A frame source over a recording surface that numbers its requests by `probe`'s calls.
fn frames(probe: &Probe) -> (FrameSource<RecordingSurface>, SentRequests) {
    let (sent, requests) = channel();
    let surface = RecordingSurface {
        sent,
        calls: Arc::clone(&probe.calls),
        shown: AtomicBool::new(true),
        shown_asked: AtomicUsize::new(0),
        alone_asked: AtomicUsize::new(0),
    };
    (FrameSource::new(surface), requests)
}

/// The requests so far, each with how many backend calls came before it.
fn sent(requests: &SentRequests) -> Vec<(Sent, usize)> {
    requests.try_iter().map(|(sent, n, _)| (sent, n)).collect()
}

fn packet() -> FramePacket {
    FramePacket::new(Scene::default(), Vec::new(), Rgba(0, 0, 0, 255))
}

/// Marks a tick as wanted, as `FrameSource::ask` does, without a render thread.
fn want(frames: &FrameSource<RecordingSurface>) {
    let want = &frames.requests.wanted;
    want.store(true, std::sync::atomic::Ordering::Release);
}

#[test]
fn the_present_carries_a_wanted_tick() {
    let (fake, probe) = FakeBackend::new();
    let (frames, requests) = frames(&probe);
    let mut backend = frames.backend(Box::new(fake), SIZE);
    want(&frames);
    backend.draw_at(packet(), None).expect("drawn");
    assert_eq!(sent(&requests), [(Sent::Frame, 0), (Sent::Flush, 1)]);
    (frames.send_alone)();
    assert!(sent(&requests).is_empty(), "the present took the tick");
    backend.draw(packet()).expect("drawn");
    assert_eq!(sent(&requests), [(Sent::Flush, 2)], "none was wanted");
}

/// What the background's rule counts on: the tick, or a callback of its own.
#[test]
fn every_present_asks_for_one_callback() {
    let (fake, probe) = FakeBackend::new();
    let (frames, requests) = frames(&probe);
    let mut backend = frames.backend(Box::new(fake), SIZE);
    let shown_asked = || frames.requests.surface.shown_asked.load(Ordering::SeqCst);
    want(&frames);
    backend.draw(packet()).expect("drawn");
    assert_eq!(sent(&requests)[0], (Sent::Frame, 0));
    assert_eq!(shown_asked(), 0, "the tick is the callback");
    backend.draw(packet()).expect("drawn");
    assert_eq!(sent(&requests), [(Sent::Flush, 2)]);
    assert_eq!(shown_asked(), 1);
    let alone_asked = || frames.requests.surface.alone_asked.load(Ordering::SeqCst);
    assert_eq!(alone_asked(), 0, "each went with a present");
    want(&frames);
    (frames.send_alone)();
    assert_eq!(
        sent(&requests),
        [(Sent::Frame, 2), (Sent::Commit, 2), (Sent::Flush, 2)]
    );
    assert_eq!(
        (alone_asked(), shown_asked()),
        (1, 1),
        "and this one with none"
    );
}

/// A purge presents up to twice, and its callback goes with the first: a commit after it asks about
/// the last.
#[test]
fn a_purge_of_two_presents_asks_about_its_last() {
    let (fake, probe) = FakeBackend::new();
    let (frames, requests) = frames(&probe);
    let mut backend = frames.backend(Box::new(fake), SIZE);
    let purge = Purge {
        presents: 2,
        ..Purge::default()
    };
    backend.purge(purge).expect("purged");
    assert_eq!(
        sent(&requests),
        [(Sent::Flush, 1), (Sent::Commit, 1), (Sent::Flush, 1)]
    );
    let surface = &frames.requests.surface;
    assert_eq!(surface.shown_asked.load(Ordering::SeqCst), 2);
}

/// Mesa's present would wait for the frame before, and the close for the render thread.
#[test]
fn an_unshown_background_window_gets_no_present() {
    let (fake, probe) = FakeBackend::new();
    let (frames, requests) = frames(&probe);
    let mut backend = frames.backend(Box::new(fake), SIZE);
    let shown = &frames.requests.surface.shown;
    let with_upload = || {
        FramePacket::new(
            Scene::default(),
            vec![TextureUpload::Clear],
            Rgba(0, 0, 0, 255),
        )
    };
    let calls = || std::mem::take(&mut *probe.calls.lock().expect("calls lock"));
    let whole_purge = || Purge {
        uploads: vec![TextureUpload::Clear],
        presents: 2,
        ..Purge::default()
    };

    shown.store(false, Ordering::SeqCst);
    backend.draw(packet()).expect("in the foreground it draws");
    assert!(matches!(calls().as_slice(), [Call::Draw { .. }]));
    sent(&requests);

    frames.set_background(true);
    backend.draw(with_upload()).expect("let go");
    backend.draw_at(with_upload(), Some(7)).expect("let go");
    backend.redraw().expect("nothing drawn");
    let uploads_kept = || Call::PurgeOffScreen {
        uploads: 1,
        keep_last: true,
    };
    assert_eq!(calls(), [uploads_kept(), uploads_kept()]);
    assert_eq!(backend.presented_frames(), 1);
    backend.purge(whole_purge()).expect("purged");
    let nothing_kept = Call::PurgeOffScreen {
        uploads: 1,
        keep_last: false,
    };
    assert_eq!(calls(), [nothing_kept]);
    assert!(sent(&requests).is_empty(), "nothing reached the surface");

    // The frame before was shown after all: this one waits for nothing.
    shown.store(true, Ordering::SeqCst);
    backend.draw(with_upload()).expect("drawn");
    assert!(matches!(calls().as_slice(), [Call::Draw { .. }]));
    assert_eq!(backend.presented_frames(), 2);

    frames.set_background(false);
    backend.purge(whole_purge()).expect("purged");
    assert!(matches!(
        calls().as_slice(),
        [Call::Purge { presents: 2, .. }]
    ));
}

#[test]
fn a_redraw_and_a_purge_carry_it_too() {
    let (fake, probe) = FakeBackend::new();
    let (frames, requests) = frames(&probe);
    let mut backend = frames.backend(Box::new(fake), SIZE);
    want(&frames);
    backend.redraw().expect("redrawn");
    assert_eq!(sent(&requests), [(Sent::Frame, 0), (Sent::Flush, 1)]);
    want(&frames);
    let purge = Purge {
        uploads: Vec::new(),
        presents: 0,
        keep_last: false,
        off_screen: false,
    };
    backend.purge(purge).expect("purged");
    assert_eq!(
        sent(&requests),
        [(Sent::Frame, 1), (Sent::Commit, 2), (Sent::Flush, 2)],
        "a purge that presents nothing leaves the commit to the frame source"
    );
}

#[test]
fn a_draw_that_presents_nothing_commits() {
    let (mut fake, probe) = FakeBackend::new();
    fake.unpresented = 1;
    fake.results = vec![Ok(()), Err(RenderError::OutOfDate)];
    let (frames, requests) = frames(&probe);
    let mut backend = frames.backend(Box::new(fake), SIZE);
    want(&frames);
    backend.draw(packet()).expect("a skipped frame is no error");
    assert_eq!(
        sent(&requests),
        [(Sent::Frame, 0), (Sent::Commit, 1), (Sent::Flush, 1)]
    );
    want(&frames);
    let failed = backend.draw(packet()).expect_err("the scripted error");
    assert!(matches!(failed, RenderError::OutOfDate), "{failed:?}");
    assert_eq!(
        sent(&requests),
        [(Sent::Frame, 1), (Sent::Commit, 2), (Sent::Flush, 2)]
    );
}

#[test]
fn every_answer_of_the_backend_is_passed_on() {
    let (mut fake, probe) = FakeBackend::new();
    let warning = || Warning::new("AcquireTimeout", 2);
    fake.warnings = vec![warning()];
    fake.report = Some(framebind_host::testing::sample_report());
    fake.replay_lines = vec!["replay".to_owned()];
    fake.identity_lines = vec!["identity".to_owned()];
    fake.retention_lines = vec!["retention".to_owned()];
    fake.stale_frames = 1;
    fake.recycles = true;
    let (frames, _requests) = frames(&probe);
    let mut backend = frames.backend(Box::new(fake), SIZE);
    backend.resize(Size { w: 8, h: 6 }).expect("resized");
    backend.draw_at(packet(), Some(7)).expect("drawn");
    assert!(backend.stale());
    assert_eq!(backend.take_warnings(), [warning()]);
    let drawn = probe.drawn.try_recv().expect("the draw");
    assert_eq!(drawn.desired_present_ns, Some(7));
    assert_eq!(
        *probe.resizes.lock().expect("resizes"),
        [Size { w: 8, h: 6 }]
    );
    assert!(backend.take_spare_scene().is_none(), "one scene is kept");
    backend.draw(packet()).expect("drawn");
    assert!(backend.take_spare_scene().is_some());
    assert_eq!(backend.presented_frames(), 2);
    assert!(backend.frame_report().is_some());
    assert_eq!(backend.take_replay_line().as_deref(), Some("replay"));
    assert_eq!(backend.take_identity_line().as_deref(), Some("identity"));
    assert_eq!(backend.take_retention_line().as_deref(), Some("retention"));
}

/// A host drawing through the frame source's backend over `fake`, with no frame drawn.
fn host(fake: FakeBackend, frames: &FrameSource<RecordingSurface>) -> HostCore {
    let (_, log) = recording_log();
    let config = AppConfig::new(framebind_gallery::gallery);
    let mut core = HostCore::new(fonts(), Arc::new(log), config);
    core.attach(
        frames.backend(Box::new(fake), SIZE),
        Size { w: 400, h: 300 },
    );
    core
}

/// The requests that come until `n` did, each with how many backend calls came before it. Every
/// one is made on the render thread.
fn wait_for(requests: &SentRequests, n: usize) -> Vec<(Sent, usize)> {
    (0..n)
        .map(|_| {
            let (sent, before, thread) = requests.recv_timeout(WAIT).expect("a request");
            assert_eq!(thread, "framebind-render", "{sent:?}");
            (sent, before)
        })
        .collect()
}

#[test]
fn a_tick_asked_mid_draw_follows_the_present() {
    let (fake, probe) = FakeBackend::new();
    let (frames, requests) = frames(&probe);
    let mut core = host(fake.gated(), &frames);
    core.frame(0, &mut NoAccessibility);
    probe.entered.recv_timeout(WAIT).expect("the draw started");
    // The UI thread goes on while the draw holds the render thread, and touches no surface.
    frames.ask(&core);
    assert!(sent(&requests).is_empty());
    probe.go.send(()).expect("release the draw");
    assert_eq!(
        wait_for(&requests, 4),
        [
            (Sent::Flush, 1),
            (Sent::Frame, 1),
            (Sent::Commit, 1),
            (Sent::Flush, 1)
        ],
        "the driver's commit comes before ours"
    );
    core.detach();
    assert!(sent(&requests).is_empty(), "one request for one tick");
}

#[test]
fn a_tick_with_no_frame_is_asked_alone() {
    let (fake, probe) = FakeBackend::new();
    let (frames, requests) = frames(&probe);
    let mut core = host(fake, &frames);
    frames.ask(&core);
    assert_eq!(
        wait_for(&requests, 3),
        [(Sent::Frame, 0), (Sent::Commit, 0), (Sent::Flush, 0)]
    );
    core.detach();
    assert!(probe.calls.lock().expect("calls lock").is_empty());
    frames.ask(&core);
    assert!(sent(&requests).is_empty(), "no thread may touch it now");
}

#[test]
fn asking_for_a_tick_allocates_nothing() {
    let (fake, probe) = FakeBackend::new();
    let (frames, requests) = frames(&probe);
    let mut core = host(fake, &frames);
    frames.ask(&core);
    wait_for(&requests, 3);
    let ops = heap::ops_here(|| frames.ask(&core));
    assert_eq!(ops, 0);
    core.detach();
}

#[test]
fn a_new_destination_goes_with_the_next_present() {
    let (fake, probe) = FakeBackend::new();
    let (frames, requests) = frames(&probe);
    let mut backend = frames.backend(Box::new(fake), SIZE);
    frames.set_destination((200, 150), SIZE);
    assert!(sent(&requests).is_empty(), "nothing from the UI thread");
    backend.draw(packet()).expect("drawn");
    assert_eq!(
        sent(&requests),
        [(Sent::Destination(200, 150), 0), (Sent::Flush, 1)],
        "set before the present, so its commit carries it"
    );
    backend.draw(packet()).expect("drawn");
    assert_eq!(sent(&requests), [(Sent::Flush, 2)], "sent once");
}

#[test]
fn a_destination_waits_for_its_buffer_size() {
    let (fake, probe) = FakeBackend::new();
    let (frames, requests) = frames(&probe);
    let mut backend = frames.backend(Box::new(fake), SIZE);
    frames.set_destination((400, 300), LARGER);
    backend.draw(packet()).expect("drawn");
    assert_eq!(
        sent(&requests),
        [(Sent::Flush, 1)],
        "a present still at the old size carries none"
    );
    backend.resize(LARGER).expect("resized");
    backend.draw(packet()).expect("drawn");
    assert_eq!(
        sent(&requests),
        [(Sent::Destination(400, 300), 1), (Sent::Flush, 2)],
        "the first present at its size carries it"
    );
}

#[test]
fn a_tick_alone_carries_no_destination() {
    let (fake, probe) = FakeBackend::new();
    let (frames, requests) = frames(&probe);
    let mut backend = frames.backend(Box::new(fake), SIZE);
    frames.set_destination((200, 150), SIZE);
    frames.set_destination((300, 200), SIZE);
    want(&frames);
    (frames.send_alone)();
    assert_eq!(
        sent(&requests),
        [(Sent::Frame, 0), (Sent::Commit, 0), (Sent::Flush, 0)],
        "the old buffer is not committed at the new size"
    );
    backend.redraw().expect("redrawn");
    assert_eq!(
        sent(&requests),
        [(Sent::Destination(300, 200), 0), (Sent::Flush, 1)],
        "the latest destination only"
    );
}

#[test]
fn a_present_of_nothing_takes_the_destination_back() {
    let (mut fake, probe) = FakeBackend::new();
    fake.unpresented = 1;
    let (frames, requests) = frames(&probe);
    let mut backend = frames.backend(Box::new(fake), SIZE);
    frames.set_destination((200, 150), SIZE);
    want(&frames);
    backend.draw(packet()).expect("a skipped frame is no error");
    assert_eq!(
        sent(&requests),
        [
            (Sent::Destination(200, 150), 0),
            (Sent::Frame, 0),
            (Sent::Destination(-1, -1), 1),
            (Sent::Commit, 1),
            (Sent::Flush, 1)
        ],
        "the tick's commit shows the old buffer unscaled"
    );
    backend.draw(packet()).expect("drawn");
    assert_eq!(
        sent(&requests),
        [(Sent::Destination(200, 150), 1), (Sent::Flush, 2)],
        "the next present carries it"
    );
}

#[test]
fn a_failed_present_shows_the_last_destination() {
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![Ok(()), Err(RenderError::OutOfDate)];
    let (frames, requests) = frames(&probe);
    let mut backend = frames.backend(Box::new(fake), SIZE);
    frames.set_destination((200, 150), SIZE);
    backend.draw(packet()).expect("drawn");
    sent(&requests);
    frames.set_destination((300, 200), SIZE);
    backend.draw(packet()).expect_err("the scripted error");
    assert_eq!(
        sent(&requests),
        [
            (Sent::Destination(300, 200), 1),
            (Sent::Destination(200, 150), 2),
            (Sent::Flush, 2)
        ],
        "the shown destination is set again"
    );
}

#[test]
fn setting_a_destination_allocates_nothing() {
    let (fake, probe) = FakeBackend::new();
    let (frames, _requests) = frames(&probe);
    let _backend = frames.backend(Box::new(fake), SIZE);
    let ops = heap::ops_here(|| frames.set_destination((1024, 720), SIZE));
    assert_eq!(ops, 0);
}

#[test]
fn a_destination_out_of_range_is_not_set() {
    let (fake, probe) = FakeBackend::new();
    let (frames, requests) = frames(&probe);
    let mut backend = frames.backend(Box::new(fake), SIZE);
    for logical in [(0, 150), (200, -1), (70_000, 150)] {
        frames.set_destination(logical, SIZE);
    }
    backend.draw(packet()).expect("drawn");
    assert_eq!(sent(&requests), [(Sent::Flush, 1)], "none was set");
    frames.set_destination((65_535, 1), SIZE);
    backend.draw(packet()).expect("drawn");
    assert_eq!(
        sent(&requests),
        [(Sent::Destination(65_535, 1), 1), (Sent::Flush, 2)],
        "the largest sides pack whole"
    );
}
