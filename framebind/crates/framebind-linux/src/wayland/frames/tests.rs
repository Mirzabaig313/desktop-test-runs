//! The frame source over a recording surface and the fake backend: which requests reach the
//! surface, between which backend calls, and on which thread.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use framebind_host::AppConfig;
use framebind_host::host::{HostCore, NoAccessibility};
use framebind_host::testing::{Call, FakeBackend, Probe, WAIT, heap, recording_log};
use framebind_render::backend::{FramePacket, Purge, RenderError, Warning};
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
}

/// Sends each request, with how many backend calls came before it and the thread it was made on.
struct RecordingSurface {
    sent: Sender<(Sent, usize, String)>,
    calls: Arc<Mutex<Vec<Call>>>,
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

    fn commit(&self) {
        self.record(Sent::Commit);
    }

    fn flush(&self) {
        self.record(Sent::Flush);
    }
}

type SentRequests = Receiver<(Sent, usize, String)>;

/// A frame source over a recording surface that numbers its requests by `probe`'s calls.
fn frames(probe: &Probe) -> (FrameSource<RecordingSurface>, SentRequests) {
    let (sent, requests) = channel();
    let surface = RecordingSurface {
        sent,
        calls: Arc::clone(&probe.calls),
    };
    (FrameSource::new(surface), requests)
}

/// The requests so far, each with how many backend calls came before it.
fn sent(requests: &SentRequests) -> Vec<(Sent, usize)> {
    requests.try_iter().map(|(sent, n, _)| (sent, n)).collect()
}

fn packet() -> FramePacket {
    FramePacket {
        scene: Scene::default(),
        uploads: Vec::new(),
        clear: Rgba(0, 0, 0, 255),
    }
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
    let mut backend = frames.backend(Box::new(fake));
    want(&frames);
    backend.draw_at(packet(), None).expect("drawn");
    assert_eq!(sent(&requests), [(Sent::Frame, 0), (Sent::Flush, 1)]);
    (frames.send_alone)();
    assert!(sent(&requests).is_empty(), "the present took the tick");
    backend.draw(packet()).expect("drawn");
    assert_eq!(sent(&requests), [(Sent::Flush, 2)], "none was wanted");
}

#[test]
fn a_redraw_and_a_purge_carry_it_too() {
    let (fake, probe) = FakeBackend::new();
    let (frames, requests) = frames(&probe);
    let mut backend = frames.backend(Box::new(fake));
    want(&frames);
    backend.redraw().expect("redrawn");
    assert_eq!(sent(&requests), [(Sent::Frame, 0), (Sent::Flush, 1)]);
    want(&frames);
    let purge = Purge {
        uploads: Vec::new(),
        presents: 0,
        keep_last: false,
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
    let mut backend = frames.backend(Box::new(fake));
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
    let warning = || Warning {
        kind: "AcquireTimeout",
        count: 2,
    };
    fake.warnings = vec![warning()];
    fake.report = Some(framebind_host::testing::sample_report());
    fake.replay_lines = vec!["replay".to_owned()];
    fake.identity_lines = vec!["identity".to_owned()];
    fake.retention_lines = vec!["retention".to_owned()];
    fake.stale_frames = 1;
    fake.recycles = true;
    let (frames, _requests) = frames(&probe);
    let mut backend = frames.backend(Box::new(fake));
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
    core.attach(frames.backend(Box::new(fake)), Size { w: 400, h: 300 });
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
