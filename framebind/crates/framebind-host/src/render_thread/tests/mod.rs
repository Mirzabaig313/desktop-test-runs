use super::*;
use crate::testing::{Bomb, FakeBackend, WAIT, heap, lines, recording_log, sample_report};
use framebind_render::backend::Warning;
use framebind_render::backend::{
    Backend, FramePacket, FrameStats, Purge, RenderError, TextureUpload,
};
use framebind_render::color::Rgba;
use framebind_render::geometry::Size;
use framebind_render::report::FrameReport;
use framebind_render::scene::Scene;

mod error_kind;
#[cfg(target_vendor = "apple")]
mod metal;
mod pictures;
mod present_time;
mod purge;
mod surface_call;

fn region(n: u8) -> TextureUpload {
    TextureUpload::Region {
        x: u32::from(n),
        y: 0,
        w: 1,
        h: 1,
        data: vec![n],
    }
}

fn packet(n: u8) -> FramePacket {
    FramePacket::new(Scene::default(), vec![region(n)], Rgba(n, 0, 0, 255))
}

#[test]
fn newest_packet_replaces_pending_one() {
    let (fake, probe) = FakeBackend::new();
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake.gated()), Box::new(log));
    rt.submit(packet(1));
    probe.entered.recv_timeout(WAIT).expect("draw 1 started");
    rt.submit(packet(2));
    rt.submit(packet(3));
    probe.go.send(()).expect("release draw 1");
    let first = probe.drawn.recv_timeout(WAIT).expect("draw 1");
    let second = probe.drawn.recv_timeout(WAIT).expect("draw 2");
    assert_eq!(first.clear, Rgba(1, 0, 0, 255));
    assert_eq!(second.clear, Rgba(3, 0, 0, 255));
    rt.stop();
    assert!(probe.drawn.try_recv().is_err(), "packet 2 was never drawn");
}

#[test]
fn presented_names_the_newest_packet_on_screen_across_surfaces() {
    let progress = Arc::new(FrameProgress::default());
    // Skipped: no image in time.
    let (mut fake, probe) = FakeBackend::new();
    fake.unpresented = 1;
    let (_, log) = recording_log();
    let rt =
        RenderThread::spawn_with_progress(Box::new(fake), Box::new(log), Arc::clone(&progress));
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    rt.stop();
    assert_eq!(progress.submitted(), 1);
    assert_eq!(progress.presented(), 0, "a skipped frame is not on screen");
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![Ok(()), Err(RenderError::OutOfDate)];
    let (_, log) = recording_log();
    let rt =
        RenderThread::spawn_with_progress(Box::new(fake), Box::new(log), Arc::clone(&progress));
    rt.submit(packet(2));
    probe.drawn.recv_timeout(WAIT).expect("draw 2");
    rt.submit(packet(3));
    probe.drawn.recv_timeout(WAIT).expect("draw 3");
    rt.stop();
    assert_eq!(progress.submitted(), 3);
    assert_eq!(
        progress.presented(),
        2,
        "packet 3 failed: packet 2 is the newest shown"
    );
}

#[test]
fn a_presented_redraw_counts_for_its_packet() {
    let progress = Arc::new(FrameProgress::default());
    let (mut fake, probe) = FakeBackend::new();
    fake.unpresented = 1;
    fake.stale_frames = 1;
    let (_, log) = recording_log();
    let rt =
        RenderThread::spawn_with_progress(Box::new(fake), Box::new(log), Arc::clone(&progress));
    rt.submit(packet(1));
    probe.redrawn.recv_timeout(WAIT).expect("redrawn");
    rt.stop();
    assert_eq!(progress.presented(), 1);
}

/// Nobody may wait for a packet that is never drawn.
#[test]
fn a_packet_after_a_failure_is_not_numbered() {
    let progress = Arc::new(FrameProgress::default());
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![Err(RenderError::SurfaceLost)];
    let (_, log) = recording_log();
    let rt =
        RenderThread::spawn_with_progress(Box::new(fake), Box::new(log), Arc::clone(&progress));
    rt.submit(packet(1));
    probe
        .dropped
        .recv_timeout(WAIT)
        .expect("backend dropped after the failure");
    rt.submit(packet(2));
    rt.stop();
    assert_eq!(progress.submitted(), 1);
    assert_eq!(progress.presented(), 0);
}

#[test]
fn replaced_packet_keeps_its_uploads() {
    let (fake, probe) = FakeBackend::new();
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake.gated()), Box::new(log));
    rt.submit(packet(1));
    probe.entered.recv_timeout(WAIT).expect("draw 1 started");
    rt.submit(packet(2));
    rt.submit(packet(3));
    probe.go.send(()).expect("release draw 1");
    let _ = probe.drawn.recv_timeout(WAIT).expect("draw 1");
    let second = probe.drawn.recv_timeout(WAIT).expect("draw 2");
    assert_eq!(second.uploads, [region(2), region(3)]);
    rt.stop();
}

/// After a rotation, a single frame drawn at the old size would stay on the screen of an idle app.
#[test]
fn stale_frame_is_redrawn_until_it_matches() {
    let (mut fake, probe) = FakeBackend::new();
    fake.stale_frames = 2;
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw");
    probe.redrawn.recv_timeout(WAIT).expect("redraw 1");
    probe.redrawn.recv_timeout(WAIT).expect("redraw 2");
    rt.stop();
    assert!(
        probe.redrawn.try_recv().is_err(),
        "no redraw once it matches"
    );
}

#[test]
fn stale_redraws_are_bounded() {
    let (mut fake, probe) = FakeBackend::new();
    fake.stale_frames = 1000;
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw");
    for i in 0..MAX_STALE_REDRAWS {
        probe
            .redrawn
            .recv_timeout(WAIT)
            .unwrap_or_else(|_| panic!("redraw {i}"));
    }
    rt.stop();
    assert!(
        probe.redrawn.try_recv().is_err(),
        "at most {MAX_STALE_REDRAWS}"
    );
}

#[test]
fn render_thread_runs_under_its_shared_name() {
    let (fake, probe) = FakeBackend::new();
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.stop();
    assert_eq!(
        probe.dropped.try_recv().expect("backend dropped"),
        RENDER_THREAD_NAME
    );
}

#[test]
fn surface_lost_stops_render_thread() {
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![Err(RenderError::SurfaceLost)];
    let (log_lines, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    assert_eq!(
        probe.dropped.recv_timeout(WAIT).expect("backend dropped"),
        "framebind-render"
    );
    assert!(!rt.is_drawing());
    rt.submit(packet(2));
    rt.stop();
    assert!(probe.drawn.try_recv().is_err(), "no draw after SurfaceLost");
    assert_eq!(lines(&log_lines), ["render_error=SurfaceLost"]);
}

#[test]
fn device_error_drops_backend_and_logs_the_kind() {
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![Err(RenderError::Device(-4))];
    let (log_lines, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    probe.dropped.recv_timeout(WAIT).expect("backend dropped");
    rt.submit(packet(2));
    rt.stop();
    assert!(
        probe.drawn.try_recv().is_err(),
        "no draw after a device error"
    );
    // The device's code must not be in the log.
    assert_eq!(lines(&log_lines), ["render_error=Device"]);
}

#[test]
fn out_of_date_keeps_drawing() {
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![Err(RenderError::OutOfDate)];
    let (log_lines, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    rt.submit(packet(2));
    let second = probe.drawn.recv_timeout(WAIT).expect("draw 2");
    assert_eq!(second.clear, Rgba(2, 0, 0, 255));
    assert!(rt.is_drawing());
    rt.stop();
    assert!(lines(&log_lines).is_empty());
}

#[test]
fn stop_joins_and_drops_backend() {
    let (fake, probe) = FakeBackend::new();
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.stop();
    assert!(probe.was_dropped.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(
        probe
            .dropped
            .try_recv()
            .expect("dropped before stop returned"),
        "framebind-render"
    );
}

#[test]
fn resize_reaches_the_backend() {
    let (fake, probe) = FakeBackend::new();
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    let size = Size { w: 10, h: 20 };
    rt.resize(size);
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    rt.stop();
    assert_eq!(*probe.resizes.lock().expect("resizes lock"), [size]);
}

#[test]
fn out_of_date_resize_still_draws_the_packet() {
    let (mut fake, probe) = FakeBackend::new();
    fake.resize_results = vec![Err(RenderError::OutOfDate)];
    let (log_lines, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake.gated()), Box::new(log));
    // Draw 1 holds the thread, so the resize and packet 2 arrive together.
    rt.submit(packet(1));
    probe.entered.recv_timeout(WAIT).expect("draw 1 started");
    rt.resize(Size { w: 10, h: 20 });
    rt.submit(packet(2));
    probe.go.send(()).expect("release draw 1");
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    let second = probe
        .drawn
        .recv_timeout(WAIT)
        .expect("draw 2 despite OutOfDate");
    assert_eq!(second.uploads, [region(2)]);
    assert!(rt.is_drawing());
    rt.stop();
    assert!(lines(&log_lines).is_empty());
}

#[test]
fn surface_lost_on_resize_drops_the_packet_and_backend() {
    let (mut fake, probe) = FakeBackend::new();
    fake.resize_results = vec![Err(RenderError::SurfaceLost)];
    let (log_lines, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.resize(Size { w: 10, h: 20 });
    probe.dropped.recv_timeout(WAIT).expect("backend dropped");
    rt.submit(packet(1));
    rt.stop();
    assert!(probe.drawn.try_recv().is_err());
    assert_eq!(lines(&log_lines), ["render_error=SurfaceLost"]);
}

#[test]
fn warnings_are_logged_after_draw() {
    let (mut fake, probe) = FakeBackend::new();
    fake.warnings = vec![Warning::new("RingOverflow", 1)];
    let (log_lines, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    rt.stop();
    assert_eq!(lines(&log_lines), ["warning=RingOverflow"]);
}

#[test]
fn a_replay_line_is_logged_as_given() {
    let (mut fake, probe) = FakeBackend::new();
    let line = "replay passes=2 frames=20 median_ns=5 p10_ns=4 p90_ns=6 surface_px=100";
    fake.replay_lines = vec![line.to_owned()];
    let (log_lines, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    rt.submit(packet(2));
    probe.drawn.recv_timeout(WAIT).expect("draw 2");
    rt.stop();
    assert_eq!(lines(&log_lines), [line]);
}

#[test]
fn an_identity_line_is_logged_as_given() {
    let (mut fake, probe) = FakeBackend::new();
    let line = "identity stage=self differing_pixels=0 max_channel_delta=0 pixels=100 pass=1";
    fake.identity_lines = vec![line.to_owned()];
    let (log_lines, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    rt.submit(packet(2));
    probe.drawn.recv_timeout(WAIT).expect("draw 2");
    rt.stop();
    assert_eq!(lines(&log_lines), [line]);
}

#[test]
fn a_retention_line_is_logged_as_given() {
    let (mut fake, probe) = FakeBackend::new();
    let line = "retention images=3 usage=31 kept=1 differing=0";
    fake.retention_lines = vec![line.to_owned()];
    let (log_lines, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    rt.submit(packet(2));
    probe.drawn.recv_timeout(WAIT).expect("draw 2");
    rt.stop();
    assert_eq!(lines(&log_lines), [line]);
}

#[test]
fn no_replay_line_is_logged_without_one() {
    let (fake, probe) = FakeBackend::new();
    let (log_lines, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    rt.stop();
    assert!(lines(&log_lines).is_empty());
}

#[test]
fn reports_the_last_render_time() {
    let (fake, probe) = FakeBackend::new();
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    assert_eq!(rt.last_render_us(), None);
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    rt.submit(packet(2));
    // Draw 1's time is stored before draw 2 starts.
    probe.drawn.recv_timeout(WAIT).expect("draw 2");
    assert_eq!(rt.last_render_us(), Some(7));
    rt.stop();
}

/// Sends each `Drawn` only after the frame's report was published (`recycles`).
fn reporting_fake(report: Option<FrameReport>) -> (FakeBackend, crate::testing::Probe) {
    let (mut fake, probe) = FakeBackend::new();
    fake.recycles = true;
    fake.report = report;
    (fake, probe)
}

#[test]
fn a_drawn_frame_publishes_a_report_when_on() {
    let (fake, probe) = reporting_fake(Some(sample_report()));
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    assert_eq!(rt.last_frame_report(), None, "before any draw");
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    // The fake adds the number of presented frames.
    let mut want = sample_report();
    want.render_ns += 1;
    assert_eq!(rt.last_frame_report(), Some(want));
    rt.submit(packet(2));
    probe.drawn.recv_timeout(WAIT).expect("draw 2");
    want.render_ns += 1;
    assert_eq!(rt.last_frame_report(), Some(want), "the latest draw's");
    rt.stop();
}

#[test]
fn no_report_is_published_when_off() {
    let (fake, probe) = reporting_fake(None);
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    for n in 1..=2 {
        rt.submit(packet(n));
        probe.drawn.recv_timeout(WAIT).expect("a draw");
    }
    assert_eq!(rt.last_render_us(), Some(7), "the draws happened");
    assert_eq!(rt.last_frame_report(), None);
    rt.stop();
}

#[test]
fn a_failed_draw_publishes_no_report() {
    let (mut fake, probe) = reporting_fake(Some(sample_report()));
    fake.results = vec![Err(RenderError::OutOfDate)];
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    assert_eq!(rt.last_frame_report(), None);
    rt.stop();
}

/// Counts the frames that a [`Recycler`] has finished.
type Finished = Arc<(Mutex<u32>, Condvar)>;

/// Holds the render thread until the test opens it.
#[derive(Default)]
struct Gate {
    /// `(entered, open)`
    state: Mutex<(bool, bool)>,
    cv: Condvar,
}

impl Gate {
    fn pass(&self) {
        let mut state = lock(&self.state);
        state.0 = true;
        self.cv.notify_all();
        let (state, _) = self
            .cv
            .wait_timeout_while(state, WAIT, |s| !s.1)
            .unwrap_or_else(PoisonError::into_inner);
        assert!(state.1, "the test opens the gate within WAIT");
    }

    fn wait_entered(&self) {
        let (state, _) = self
            .cv
            .wait_timeout_while(lock(&self.state), WAIT, |s| !s.0)
            .unwrap_or_else(PoisonError::into_inner);
        assert!(state.0, "the render thread reached the gate");
    }

    fn open(&self) {
        lock(&self.state).1 = true;
        self.cv.notify_all();
    }
}

enum Hold {
    Draw(u32),
    Redraw,
}

/// Keeps the last scene and hands back the one before, as `VulkanBackend` does.
struct Recycler {
    last: Option<Scene>,
    spare: Option<Scene>,
    warnings: Vec<Warning>,
    unreported: Vec<Warning>,
    finished: Finished,
    track: bool,
    report: bool,
    draws: u32,
    gate: Option<(Hold, Arc<Gate>)>,
    /// From this draw on, `stale` is true until `redraws` redraws have run.
    stale_from: u32,
    redraws: u32,
    /// Hands scenes back without emptying them, so that only the wipe can empty a freed scene.
    keeps_spares_full: bool,
}

impl Recycler {
    fn new(finished: &Finished) -> Self {
        Recycler {
            last: None,
            spare: None,
            warnings: Vec::new(),
            unreported: Vec::new(),
            finished: Arc::clone(finished),
            track: false,
            report: false,
            draws: 0,
            gate: None,
            stale_from: u32::MAX,
            redraws: 0,
            keeps_spares_full: false,
        }
    }

    /// The render thread takes the warnings last, so the frame is finished here.
    fn finish(&self) {
        let (count, cv) = &*self.finished;
        *lock(count) += 1;
        cv.notify_all();
    }
}

impl Backend for Recycler {
    fn resize(&mut self, _: Size) -> Result<(), RenderError> {
        Ok(())
    }

    fn draw(&mut self, frame: FramePacket) -> Result<FrameStats, RenderError> {
        if self.track {
            heap::mark(heap::Role::Render);
        }
        self.draws += 1;
        if let Some((Hold::Draw(n), gate)) = &self.gate
            && *n == self.draws
        {
            gate.pass();
        }
        if let Some(mut old) = self.last.replace(frame.scene) {
            if !self.keeps_spares_full {
                old.clear();
            }
            self.spare = Some(old);
        }
        Ok(FrameStats::default())
    }

    fn purge(&mut self, purge: Purge) -> Result<(), RenderError> {
        drop(purge);
        Ok(())
    }
}

impl RenderBackend for Recycler {
    fn take_warnings(&mut self) -> Vec<Warning> {
        self.finish();
        std::mem::take(&mut self.warnings)
    }

    fn flush_warnings(&mut self) -> Vec<Warning> {
        std::mem::take(&mut self.unreported)
    }

    fn take_spare_scene(&mut self) -> Option<Scene> {
        self.spare.take()
    }

    fn stale(&self) -> bool {
        self.draws >= self.stale_from && self.redraws > 0
    }

    fn redraw(&mut self) -> Result<FrameStats, RenderError> {
        if let Some((Hold::Redraw, gate)) = &self.gate {
            gate.pass();
        }
        self.redraws -= 1;
        Ok(FrameStats::default())
    }

    fn presented_frames(&self) -> u64 {
        0
    }

    fn frame_report(&self) -> Option<FrameReport> {
        self.report.then(|| {
            let mut report = FrameReport::new();
            if let Some(scene) = &self.last {
                report.cost = scene.cost(Size { w: 1080, h: 2400 });
            }
            report
        })
    }
}

fn wait_finished(finished: &Finished, n: u32) {
    let (count, cv) = &**finished;
    let (count, _) = cv
        .wait_timeout_while(lock(count), WAIT, |done| *done < n)
        .unwrap_or_else(PoisonError::into_inner);
    assert!(*count >= n, "frame {n} finished");
}

fn fill(scene: &mut Scene) {
    use framebind_render::geometry::Rect;
    use framebind_render::scene::{Glyph, Quad};
    let ink = Rgba(10, 20, 30, 255);
    for row in 0..50 {
        let y = row as f32 * 40.0;
        let r = |x: f32, w: f32| Rect { x, y, w, h: 30.0 };
        scene.push_quad(Quad {
            bounds: r(0.0, 300.0),
            radii: [4.0; 4],
            fill: ink,
            border_width: 0.0,
            border: ink,
        });
        for g in 0..10 {
            scene.push_glyph(Glyph {
                bounds: r(400.0 + g as f32 * 9.0, 8.0),
                uv: r(0.0, 8.0),
                color: ink,
            });
        }
    }
}

fn list_packet(scene: Scene) -> FramePacket {
    FramePacket::new(scene, Vec::new(), Rgba(255, 255, 255, 255))
}

fn new_list() -> Scene {
    let mut s = Scene::default();
    fill(&mut s);
    s
}

#[test]
fn the_scene_before_the_last_comes_back_emptied() {
    let finished = Finished::default();
    let rt = RenderThread::spawn(Box::new(Recycler::new(&finished)), Box::new(|_: &str| {}));
    assert!(rt.take_spare_scene().is_none());
    rt.submit(list_packet(new_list()));
    wait_finished(&finished, 1);
    assert!(
        rt.take_spare_scene().is_none(),
        "the only scene is kept for redraws"
    );
    rt.submit(list_packet(new_list()));
    wait_finished(&finished, 2);
    let spare = rt.take_spare_scene().expect("the first scene came back");
    assert!(spare.is_empty());
    assert!(rt.take_spare_scene().is_none(), "taken");
    rt.stop();
}

#[test]
fn scenes_drawn_before_the_spares_were_dropped_never_come_back() {
    let finished = Finished::default();
    let gate = Arc::new(Gate::default());
    let mut backend = Recycler::new(&finished);
    backend.gate = Some((Hold::Draw(3), Arc::clone(&gate)));
    let rt = RenderThread::spawn(Box::new(backend), Box::new(|_: &str| {}));
    for n in 1..=2 {
        rt.submit(list_packet(new_list()));
        wait_finished(&finished, n);
    }
    rt.drop_spare_scenes();
    assert!(rt.take_spare_scene().is_none(), "the waiting spare went");
    rt.submit(list_packet(new_list()));
    gate.wait_entered();
    rt.submit(list_packet(new_list()));
    rt.drop_spare_scenes();
    gate.open();
    wait_finished(&finished, 4);
    assert!(
        rt.take_spare_scene().is_none(),
        "scenes 2 and 3 are freed, not handed back"
    );
    // Scene 4 is from before and is freed. Scene 5 comes back when scene 6 replaces it.
    for n in 5..=6 {
        rt.submit(list_packet(new_list()));
        wait_finished(&finished, n);
        let back = rt.take_spare_scene();
        assert_eq!(back.is_some(), n == 6, "after draw {n}");
    }
    rt.stop();
}

#[test]
fn steady_frames_leave_the_render_thread_off_the_heap() {
    let _serial = heap::exclusive();
    let finished = Finished::default();
    let mut backend = Recycler::new(&finished);
    backend.track = true;
    let rt = RenderThread::spawn(Box::new(backend), Box::new(|_: &str| {}));
    heap::mark(heap::Role::Ui);
    // The second frame makes the first scene a spare.
    for n in 1..=2 {
        rt.submit(list_packet(new_list()));
        wait_finished(&finished, n);
    }
    let reused = heap::measure(|| {
        for n in 3..13 {
            let mut scene = rt.take_spare_scene().expect("a spare after every frame");
            fill(&mut scene);
            rt.submit(list_packet(scene));
            wait_finished(&finished, n);
        }
    });
    assert_eq!(reused, (0, 0), "(UI, render) heap operations");
    let (ui, render) = heap::measure(|| {
        for n in 13..23 {
            rt.submit(list_packet(new_list()));
            wait_finished(&finished, n);
        }
    });
    assert!(
        ui > 0,
        "new scenes are allocated and old ones freed on the UI thread"
    );
    assert_eq!(render, 0, "render-thread heap operations");
    rt.stop();
}

#[test]
fn steady_reported_frames_leave_render_thread_off_heap() {
    let _serial = heap::exclusive();
    let finished = Finished::default();
    let mut backend = Recycler::new(&finished);
    backend.track = true;
    backend.report = true;
    let rt = RenderThread::spawn(Box::new(backend), Box::new(|_: &str| {}));
    heap::mark(heap::Role::Ui);
    for n in 1..=2 {
        rt.submit(list_packet(new_list()));
        wait_finished(&finished, n);
    }
    let reused = heap::measure(|| {
        for n in 3..13 {
            let mut scene = rt.take_spare_scene().expect("a spare after every frame");
            fill(&mut scene);
            rt.submit(list_packet(scene));
            wait_finished(&finished, n);
        }
    });
    assert_eq!(reused, (0, 0), "(UI, render) heap operations");
    let report = rt.last_frame_report().expect("a report is published");
    assert_eq!(
        report.cost.instances,
        50 + 500,
        "the list's quads and glyphs"
    );
    rt.stop();
}

#[test]
fn counted_warnings_are_logged_with_their_count() {
    let finished = Finished::default();
    let mut backend = Recycler::new(&finished);
    backend.warnings = vec![
        Warning::new("RingOverflow", 12),
        Warning::new("FenceTimeout", 1),
    ];
    let (log_lines, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(backend), Box::new(log));
    rt.submit(list_packet(Scene::default()));
    wait_finished(&finished, 1);
    rt.stop();
    assert_eq!(
        lines(&log_lines),
        ["warning=RingOverflow count=12", "warning=FenceTimeout"]
    );
}

/// Two draws finish without a submit in between, so two spares come back at once.
#[test]
fn overlapping_draws_never_free_a_scene_on_the_render_thread() {
    let _serial = heap::exclusive();
    let finished = Finished::default();
    let gate = Arc::new(Gate::default());
    let mut backend = Recycler::new(&finished);
    backend.track = true;
    backend.gate = Some((Hold::Draw(3), Arc::clone(&gate)));
    let rt = RenderThread::spawn(Box::new(backend), Box::new(|_: &str| {}));
    heap::mark(heap::Role::Ui);
    for n in 1..=2 {
        rt.submit(list_packet(new_list()));
        wait_finished(&finished, n);
    }
    let (three, four) = (list_packet(new_list()), list_packet(new_list()));
    // The gate's lock and condvar may allocate on first use, which must not happen while measuring.
    drop(gate.cv.wait_timeout(lock(&gate.state), Duration::ZERO));
    let (_, render) = heap::measure(|| {
        rt.submit(three);
        gate.wait_entered();
        // Waits while draw 3 runs. Draw 4 follows without a submit in between.
        rt.submit(four);
        gate.open();
        wait_finished(&finished, 4);
    });
    assert_eq!(render, 0, "render-thread heap operations");
    let spares = [rt.take_spare_scene(), rt.take_spare_scene()];
    assert!(
        spares.iter().all(Option::is_some),
        "both spares wait for the UI thread"
    );
    rt.stop();
}

/// Redraws can take up to 6 × 16 ms, and the UI thread needs the spare before that.
#[test]
fn the_spare_is_handed_over_before_the_redraws() {
    let finished = Finished::default();
    let gate = Arc::new(Gate::default());
    let mut backend = Recycler::new(&finished);
    backend.gate = Some((Hold::Redraw, Arc::clone(&gate)));
    backend.stale_from = 2;
    backend.redraws = 1;
    let rt = RenderThread::spawn(Box::new(backend), Box::new(|_: &str| {}));
    rt.submit(list_packet(new_list()));
    wait_finished(&finished, 1);
    rt.submit(list_packet(new_list()));
    gate.wait_entered();
    assert!(
        rt.take_spare_scene().is_some(),
        "the spare while the thread redraws"
    );
    gate.open();
    wait_finished(&finished, 2);
    rt.stop();
}

#[test]
fn an_out_of_date_frame_is_redrawn() {
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![Err(RenderError::OutOfDate)];
    fake.stale_frames = 1;
    let (log_lines, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw");
    probe.redrawn.recv_timeout(WAIT).expect("redrawn");
    rt.stop();
    assert!(lines(&log_lines).is_empty());
}

#[test]
fn final_warning_counts_are_logged_on_stop() {
    let finished = Finished::default();
    let mut backend = Recycler::new(&finished);
    backend.unreported = vec![Warning::new("RingOverflow", 5)];
    let (log_lines, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(backend), Box::new(log));
    rt.submit(list_packet(Scene::default()));
    wait_finished(&finished, 1);
    assert!(lines(&log_lines).is_empty(), "not due while drawing");
    rt.stop();
    assert_eq!(lines(&log_lines), ["warning=RingOverflow count=5"]);
}

/// Panics in every draw, with a payload whose drop panics too.
struct PanickingBackend(std::sync::mpsc::Sender<()>);

impl Backend for PanickingBackend {
    fn resize(&mut self, _: Size) -> Result<(), RenderError> {
        Ok(())
    }

    fn draw(&mut self, _: FramePacket) -> Result<FrameStats, RenderError> {
        self.0.send(()).ok();
        std::panic::panic_any(Bomb::nested())
    }

    fn purge(&mut self, purge: Purge) -> Result<(), RenderError> {
        drop(purge);
        Ok(())
    }
}

impl RenderBackend for PanickingBackend {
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
        0
    }
}

#[test]
fn a_backend_panic_whose_payload_panics_on_drop_is_logged_and_stop_returns() {
    let (lines_seen, log) = recording_log();
    let (drew, drawing) = std::sync::mpsc::channel();
    let rt = RenderThread::spawn(Box::new(PanickingBackend(drew)), Box::new(log));
    rt.submit(packet(1));
    drawing.recv_timeout(WAIT).expect("the draw starts");
    // An uncaught payload would panic again when `stop` drops the result of the join.
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.stop()));
    assert!(stopped.is_ok(), "stop returns");
    assert_eq!(lines(&lines_seen), ["render_error=Panic"]);
}

#[test]
fn a_log_sink_panic_whose_payload_panics_on_drop_does_not_reach_stop() {
    let (drew, drawing) = std::sync::mpsc::channel();
    // The sink panics after the backend's panic was caught, so `stop` gets that payload from the
    // join.
    let log: LogSink = Box::new(|_| std::panic::panic_any(Bomb::new()));
    let rt = RenderThread::spawn(Box::new(PanickingBackend(drew)), log);
    rt.submit(packet(1));
    drawing.recv_timeout(WAIT).expect("the draw starts");
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.stop()));
    assert!(stopped.is_ok(), "stop returns");
}
