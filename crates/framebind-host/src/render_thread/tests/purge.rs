//! The purge message: purges and packets run in the order the UI thread handed them over, a
//! second purge merges into the first, and the scenes freed after `drop_spare_scenes` are
//! overwritten before they go.

use super::*;
use crate::testing::{Call, Probe};

fn purge_of(n: u8, presents: u32, keep_last: bool) -> Purge {
    Purge {
        uploads: vec![region(n)],
        presents,
        keep_last,
        off_screen: false,
    }
}

/// A render thread over a fake held in its first draw, of packet 1.
fn held() -> (RenderThread, Probe) {
    let (fake, probe) = FakeBackend::new();
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake.gated()), Box::new(log));
    rt.submit(packet(1));
    probe.entered.recv_timeout(WAIT).expect("draw 1 started");
    (rt, probe)
}

/// Lets the held draw go, waits for `n` calls in all (a stop drops a packet still waiting),
/// stops the thread, and returns every call the fake saw.
fn release_and_stop(rt: RenderThread, probe: &Probe, n: usize) -> Vec<Call> {
    probe.go.send(()).expect("release draw 1");
    for i in 0..n {
        probe
            .called
            .recv_timeout(WAIT)
            .unwrap_or_else(|_| panic!("call {i} came"));
    }
    rt.stop();
    std::mem::take(&mut *probe.calls.lock().expect("calls lock"))
}

fn drew(n: u8, uploads: usize) -> Call {
    Call::Draw {
        clear: Rgba(n, 0, 0, 255),
        uploads,
    }
}

fn purged(uploads: Vec<TextureUpload>, presents: u32, keep_last: bool) -> Call {
    Call::Purge {
        uploads,
        presents,
        keep_last,
    }
}

/// The uploads of the draws the fake reported, in order.
fn drawn_uploads(probe: &Probe) -> Vec<Vec<TextureUpload>> {
    probe.drawn.try_iter().map(|d| d.uploads).collect()
}

#[test]
fn a_purge_runs_after_the_packet_before_it() {
    let (rt, probe) = held();
    rt.submit(packet(2));
    rt.purge(purge_of(9, 1, false));
    assert_eq!(
        release_and_stop(rt, &probe, 3),
        [drew(1, 1), drew(2, 1), purged(vec![region(9)], 1, false)]
    );
}

#[test]
fn a_packet_after_a_purge_waits_for_it() {
    let (rt, probe) = held();
    rt.purge(purge_of(9, 1, false));
    rt.submit(packet(2));
    assert_eq!(
        release_and_stop(rt, &probe, 3),
        [drew(1, 1), purged(vec![region(9)], 1, false), drew(2, 1)]
    );
}

/// The bound of one pending purge: a second one merges into it, uploads appended, the larger
/// number of presents, the last scene kept only when both keep it.
#[test]
fn two_purges_merge() {
    for (first, second, kept) in [
        (true, false, false),
        (false, true, false),
        (true, true, true),
    ] {
        let (rt, probe) = held();
        rt.purge(purge_of(8, 1, first));
        rt.purge(purge_of(9, 2, second));
        assert_eq!(
            release_and_stop(rt, &probe, 2),
            [drew(1, 1), purged(vec![region(8), region(9)], 2, kept)],
            "keep_last {first} then {second}"
        );
    }
    assert_eq!(MAX_PENDING_PURGES, 1);
}

/// One that must not present is not made to by the other, whichever comes first.
#[test]
fn a_merged_purge_stays_off_screen() {
    for first in [true, false] {
        let (rt, probe) = held();
        for off_screen in [first, !first] {
            rt.purge(Purge {
                off_screen,
                ..purge_of(9, 1, false)
            });
        }
        let merged = Call::PurgeOffScreen {
            uploads: 2,
            keep_last: false,
        };
        assert_eq!(release_and_stop(rt, &probe, 2), [drew(1, 1), merged]);
    }
}

/// A packet, a purge, then a packet: the newer packet replaces the first as ever, and the
/// purge runs after it, so no upload changes its place: the first packet's, the purge's (an
/// atlas clear), the newer packet's.
#[test]
fn a_packet_after_packet_and_purge_keeps_upload_order() {
    let (rt, probe) = held();
    rt.submit(packet(2));
    rt.purge(purge_of(9, 2, false));
    rt.submit(packet(3));
    let calls = release_and_stop(rt, &probe, 3);
    assert_eq!(
        calls,
        [drew(1, 1), drew(3, 3), purged(Vec::new(), 2, false)]
    );
    let uploads = drawn_uploads(&probe);
    assert_eq!(uploads[1], [region(2), region(9), region(3)]);
}

/// A purge, a packet, then a purge: the second purge merges into the first, which then runs
/// after the packet; the first purge's uploads go ahead of the packet's, where they were.
#[test]
fn a_purge_after_purge_and_packet_runs_last() {
    let (rt, probe) = held();
    rt.purge(purge_of(8, 2, false));
    rt.submit(packet(2));
    rt.purge(purge_of(9, 0, true));
    let calls = release_and_stop(rt, &probe, 3);
    assert_eq!(
        calls,
        [drew(1, 1), drew(2, 2), purged(vec![region(9)], 2, false)]
    );
    let uploads = drawn_uploads(&probe);
    assert_eq!(uploads[1], [region(8), region(2)]);
}

/// A lock screen drawn to a swapchain of the old size is redrawn before its purge runs: a
/// waiting purge does not cut the redraws short, as a packet does.
#[test]
fn a_stale_frame_is_redrawn_before_a_purge() {
    let (mut fake, probe) = FakeBackend::new();
    fake.stale_frames = 1;
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake.gated()), Box::new(log));
    rt.submit(packet(1));
    probe.entered.recv_timeout(WAIT).expect("draw 1 started");
    rt.purge(purge_of(9, 0, true));
    assert_eq!(
        release_and_stop(rt, &probe, 3),
        [
            drew(1, 1),
            Call::Redraw { glyphs: Some(0) },
            purged(vec![region(9)], 0, true)
        ]
    );
}

/// The sequence of `scenes_drawn_before_the_spares_were_dropped_never_come_back`, counting the
/// scenes overwritten: the spare waiting when the spares are dropped (on the UI thread),
/// scenes 2 and 3, drawn before the second drop (on the render thread), and scene 4, freed
/// when scene 5 replaces it. Scene 5, drawn after, comes back unwiped.
#[test]
fn scenes_freed_after_drop_spare_scenes_are_wiped() {
    let finished = Finished::default();
    let gate = Arc::new(Gate::default());
    let mut backend = Recycler::new(&finished);
    backend.gate = Some((Hold::Draw(3), Arc::clone(&gate)));
    backend.keeps_spares_full = true;
    let rt = RenderThread::spawn(Box::new(backend), Box::new(|_: &str| {}));
    let wipes = || rt.shared.scene_wipes.load(Ordering::SeqCst);
    for n in 1..=2 {
        rt.submit(list_packet(new_list()));
        wait_finished(&finished, n);
    }
    rt.drop_spare_scenes();
    assert_eq!(wipes(), 1, "the spare that waited");
    rt.submit(list_packet(new_list()));
    gate.wait_entered();
    rt.submit(list_packet(new_list()));
    rt.drop_spare_scenes();
    gate.open();
    wait_finished(&finished, 4);
    assert_eq!(wipes(), 3, "scenes 2 and 3");
    for n in 5..=6 {
        rt.submit(list_packet(new_list()));
        wait_finished(&finished, n);
        drop(rt.take_spare_scene());
    }
    assert_eq!(wipes(), 4, "scene 4; scene 5 came back as it was");
    assert_eq!(
        rt.shared.scenes_left_full.load(Ordering::SeqCst),
        0,
        "every scene wiped holds no instance after the wipe"
    );
    rt.stop();
}

/// A packet handed over before `drop_spare_scenes` and replaced before it was drawn is
/// overwritten as it goes: it was built before the wipe.
#[test]
fn a_replaced_packet_from_before_the_drop_is_wiped() {
    let (rt, probe) = held();
    rt.submit(packet(2));
    rt.drop_spare_scenes();
    let wipes = || rt.shared.scene_wipes.load(Ordering::SeqCst);
    assert_eq!(wipes(), 0, "no spare waited");
    rt.submit(packet(3));
    assert_eq!(wipes(), 1, "packet 2's scene");
    rt.submit(packet(4));
    assert_eq!(wipes(), 1, "packet 3 came after the drop");
    let calls = release_and_stop(rt, &probe, 2);
    assert_eq!(calls, [drew(1, 1), drew(4, 3)]);
}

#[test]
fn a_wait_for_purges_ends_with_the_purge() {
    let (rt, probe) = held();
    assert!(rt.wait_for_purges(Duration::ZERO), "none was handed over");
    rt.purge(purge_of(9, 0, false));
    rt.purge(purge_of(10, 0, false));
    // Draw 1 holds the thread, so the purges wait: the time limit ends the wait.
    assert!(!rt.wait_for_purges(Duration::ZERO));
    let calls = std::thread::scope(|scope| {
        let waiter = scope.spawn(|| {
            let ran = rt.wait_for_purges(WAIT);
            (ran, probe_purges(&probe.calls))
        });
        probe.go.send(()).expect("release draw 1");
        waiter.join().expect("the waiter")
    });
    assert_eq!(
        calls,
        (true, 1),
        "both, merged into one, before the wait ended"
    );
    rt.stop();
}

/// How many purges the fake has carried out.
fn probe_purges(calls: &Mutex<Vec<Call>>) -> usize {
    let calls = calls.lock().expect("calls lock");
    let purges = calls.iter().filter(|c| matches!(c, Call::Purge { .. }));
    purges.count()
}

#[test]
fn a_wait_for_purges_ends_with_the_thread() {
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![Err(RenderError::SurfaceLost)];
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake.gated()), Box::new(log));
    rt.submit(packet(1));
    probe.entered.recv_timeout(WAIT).expect("draw 1 started");
    rt.purge(purge_of(9, 0, false));
    probe.go.send(()).expect("release draw 1");
    // The draw fails and the purge never runs: the backend's drop takes its place.
    assert!(rt.wait_for_purges(WAIT));
    assert!(probe.was_dropped.load(Ordering::SeqCst), "dropped first");
    assert_eq!(probe_purges(&probe.calls), 0);
}

/// A backend held in each draw, which records what it was asked for.
struct HeldInDraw {
    draws: u32,
    entered: std::sync::mpsc::Sender<()>,
    go: std::sync::mpsc::Receiver<()>,
    calls: Arc<Mutex<Vec<&'static str>>>,
}

impl HeldInDraw {
    fn hold(&self) {
        self.entered.send(()).expect("the test listens");
        self.go.recv_timeout(WAIT).expect("the test lets go");
    }
}

impl Backend for HeldInDraw {
    fn resize(&mut self, _: Size) -> Result<(), RenderError> {
        Ok(())
    }

    fn draw(&mut self, _: FramePacket) -> Result<FrameStats, RenderError> {
        self.draws += 1;
        lock(&self.calls).push("draw");
        self.hold();
        Ok(FrameStats::default())
    }

    fn purge(&mut self, _: Purge) -> Result<(), RenderError> {
        lock(&self.calls).push("purge");
        Ok(())
    }
}

impl framebind_render::backend::RenderBackend for HeldInDraw {
    fn take_warnings(&mut self) -> Vec<Warning> {
        Vec::new()
    }

    fn stale(&self) -> bool {
        false
    }

    fn redraw(&mut self) -> Result<FrameStats, RenderError> {
        Ok(FrameStats::default())
    }

    fn presented_frames(&self) -> u64 {
        u64::from(self.draws)
    }
}

/// A purge taken from the inbox together with the packet before it has not started when the stop
/// comes during that packet's draw: the backend's drop takes its place.
#[test]
fn a_stop_during_the_draw_skips_the_purge() {
    let (entered_tx, entered) = std::sync::mpsc::channel();
    let (go, go_rx) = std::sync::mpsc::channel();
    let calls = Arc::default();
    let backend = HeldInDraw {
        draws: 0,
        entered: entered_tx,
        go: go_rx,
        calls: Arc::clone(&calls),
    };
    let rt = RenderThread::spawn(Box::new(backend), Box::new(|_: &str| {}));
    rt.submit(packet(1));
    entered.recv_timeout(WAIT).expect("draw 1 started");
    // Both wait while draw 1 is held, so the thread takes them at once.
    rt.submit(packet(2));
    rt.purge(purge_of(9, 1, false));
    go.send(()).expect("release draw 1");
    entered.recv_timeout(WAIT).expect("draw 2 started");
    let shared = Arc::clone(&rt.shared);
    let stopper = std::thread::spawn(move || rt.stop());
    let inbox = lock(&shared.inbox);
    let (inbox, _) = shared
        .wake
        .wait_timeout_while(inbox, WAIT, |inbox| !inbox.stopping)
        .unwrap_or_else(PoisonError::into_inner);
    assert!(inbox.stopping, "the stop came");
    drop(inbox);
    go.send(()).expect("release draw 2");
    stopper.join().expect("stopped");
    assert_eq!(*lock(&calls), ["draw", "draw"], "no purge");
}
