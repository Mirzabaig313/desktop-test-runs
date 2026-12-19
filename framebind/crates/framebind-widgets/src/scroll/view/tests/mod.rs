//! The scroll view's fling as the host configures it: the in-framework spline, pinned frame by
//! frame, and a fling run by the host (`FlingCurve::Host`), followed from a fake host's reports.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{Action, ActionRequest, Role, TreeId};
use framebind_core::testing::AppCounts;
use framebind_core::{
    App, BuildCx, Dimension, EditBuffer, FlingAxis, FlingConfig, FlingCurve, FlingId, FlingSample,
    FlingState, ImeEdit, LayoutStyle, PlatformRequest, PointerEvent, PointerPhase, Rgba, Scope,
    Signal, SpringConfig, TextPainter, View, Visual, create_scope, signal,
};
use framebind_text::Font;

use crate::scroll::physics::{Motion, Scroll};
use crate::{scroll_view, text_field};

mod glide;
mod settle;

const FONT: &[u8] =
    include_bytes!("../../../../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");

const MS: i64 = 1_000_000;
/// A row's length along the scroll axis, in dp.
const ROW: f32 = 100.0;
/// The fake host's curve, shaped like the test phone's vertical flings (spec §1): the speed
/// decays by this much per second, so a fling travels its speed / 2.15 (0.46 s × the speed).
const DECAY: f32 = 2.15;

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// dp travelled `s` seconds into the fake host's fling at `v` dp/s.
fn fake_travelled(v: f32, s: f32) -> f32 {
    v / DECAY * (1.0 - (-DECAY * s).exp())
}

/// The fake host's fling speed `s` seconds into a fling at `v` dp/s.
fn fake_speed(v: f32, s: f32) -> f32 {
    v * (-DECAY * s).exp()
}

/// What the fake host reports `elapsed_ms` into a fling at `v` dp/s, as the Android host does:
/// 0 and the start speed until the platform's clock passes the start, and `Finished` at the
/// final distance (with the speed it still has) once within 1 dp of it. The shift tests
/// (`scroll/tests/shift.rs`) and the list's (`list/tests/anchor.rs`) feed their glides from it
/// too.
pub(crate) fn fake_report(v: f32, elapsed_ms: i64) -> (f32, f32, FlingState) {
    if elapsed_ms <= 0 {
        return (0.0, v, FlingState::Moving);
    }
    let s = elapsed_ms as f32 / 1e3;
    let (travelled, speed) = (fake_travelled(v, s), fake_speed(v, s));
    if v / DECAY - travelled <= 1.0 {
        (v / DECAY, speed, FlingState::Finished)
    } else {
        (travelled, speed, FlingState::Moving)
    }
}

fn close(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

/// A host that runs flings: it takes the requests after every call into the app and reports
/// each running fling before each frame.
#[derive(Default)]
struct FakeHost {
    /// From an event to the platform's start of a fling it asked for, in ms (probe P2: 1 to
    /// 14 ms). A fling asked for inside a frame starts at the frame's time.
    delay: i64,
    /// It claims the curve and never reports.
    silent: bool,
    /// The flings it runs: id, speed (dp/s) and start (ms).
    running: Vec<(FlingId, f32, i64)>,
    /// Every `FlingStart` it took: id, speed, axis.
    starts: Vec<(FlingId, f32, FlingAxis)>,
    /// Every `FlingStop` it took.
    stops: Vec<FlingId>,
}

impl FakeHost {
    /// The one fling asked for.
    fn only_start(&self) -> (FlingId, f32, FlingAxis) {
        assert_eq!(self.starts.len(), 1, "one FlingStart: {:?}", self.starts);
        self.starts[0]
    }
}

/// What the scroll view of a [`Rig`] holds.
#[derive(Clone, Copy)]
enum Content {
    /// One tappable block, this many [`ROW`]s long.
    Rows(usize),
    /// 100 dp of space, a text field holding "hello", then 5,000 dp of space.
    Field,
}

/// A 400 × 800 dp screen filled by a scroll view, with its offset signal, its content's length
/// (a [`Content::Rows`] block's), the app's `Env::fling`, the block's taps and the field's
/// buffer. `now` is the time of the last event or frame sent, in ms.
struct Rig {
    app: App,
    offset: Signal<f32>,
    length: Signal<f32>,
    env_fling: Signal<FlingConfig>,
    taps: Rc<Cell<u32>>,
    buffer: Signal<EditBuffer>,
    horizontal: bool,
    now: i64,
    host: FakeHost,
}

/// A scroll view over one block of `rows` × [`ROW`] dp, vertical or horizontal.
fn rig(rows: usize, horizontal: bool) -> Rig {
    rig_of(Content::Rows(rows), horizontal)
}

type Made = (
    Signal<f32>,
    Signal<f32>,
    Signal<FlingConfig>,
    Signal<EditBuffer>,
);

fn rig_of(content: Content, horizontal: bool) -> Rig {
    let slot: Rc<RefCell<Option<Made>>> = Rc::default();
    let taps: Rc<Cell<u32>> = Rc::default();
    let (s, t) = (slot.clone(), taps.clone());
    let mut app = App::new(painter(), move || {
        let (offset, buffer) = (signal(0.0_f32), signal(EditBuffer::new("hello")));
        let rows = if let Content::Rows(n) = content { n } else { 0 };
        let length = signal(rows as f32 * ROW);
        move |cx: &mut BuildCx| {
            *s.borrow_mut() = Some((offset, length, cx.env().fling, buffer));
            let view = match content {
                Content::Rows(_) => scroll_view((block(length, horizontal, t.clone()),)),
                Content::Field => scroll_view((gap(100.0), text_field(buffer), gap(5_000.0))),
            };
            let view = view.offset(offset);
            if horizontal { view.horizontal() } else { view }.build(cx)
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    let (offset, length, env_fling, buffer) = slot.borrow_mut().take().expect("built");
    let host = FakeHost::default();
    let now = 0;
    Rig {
        app,
        offset,
        length,
        env_fling,
        taps,
        buffer,
        horizontal,
        now,
        host,
    }
}

/// A tappable block `length` dp long along the scroll axis, stretched across it.
fn block(length: Signal<f32>, horizontal: bool, taps: Rc<Cell<u32>>) -> impl View + 'static {
    move |cx: &mut BuildCx| {
        let e = cx.element();
        cx.bind_layout(e, move || {
            let (width, height) = if horizontal {
                (Dimension::Dp(length.get()), Dimension::Auto)
            } else {
                (Dimension::Auto, Dimension::Dp(length.get()))
            };
            LayoutStyle {
                width,
                height,
                shrink: 0.0,
                ..LayoutStyle::default()
            }
        });
        cx.bind_visual(e, || Visual::default().background(Rgba(200, 200, 200, 255)));
        cx.on_tap(e, move || taps.set(taps.get() + 1));
        e
    }
}

/// `dp` of space in a vertical scroll view.
fn gap(dp: f32) -> impl View + 'static {
    move |cx: &mut BuildCx| {
        let e = cx.element();
        cx.bind_layout(e, move || LayoutStyle {
            height: Dimension::Dp(dp),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        e
    }
}

impl Rig {
    /// The host runs flings, with the default limits.
    fn host_flings(&mut self) {
        let mut config = FlingConfig::default();
        config.curve = FlingCurve::Host;
        self.app.set_fling_config(config);
    }

    /// A touch at `along` dp on the scroll axis (the middle of the screen across it).
    fn touch(&mut self, phase: PointerPhase, along: f32, ms: i64) {
        self.now = ms;
        let (x, y) = if self.horizontal {
            (along, 400.0)
        } else {
            (200.0, along)
        };
        self.app
            .pointer(PointerEvent::touch(phase, 0, x, y, ms * MS));
        self.drain(ms + self.host.delay);
    }

    /// A flick towards the end (the offset grows; towards the start for a negative `step`)
    /// from `from`: five moves of `step` dp 10 ms apart, released at the last one (`step` ×
    /// 100 dp/s). The first move claims the pan, so the drag itself scrolls 4 × `step`. Ends
    /// at `ms + 50`.
    fn flick(&mut self, from: f32, step: f32, ms: i64) {
        self.touch(PointerPhase::Down, from, ms);
        for i in 1..=5 {
            self.touch(PointerPhase::Move, from - step * i as f32, ms + 10 * i);
        }
        self.touch(PointerPhase::Up, from - step * 5.0, ms + 50);
    }

    /// A release at `speed` dp/s towards the end: a pan claimed at `ms`, held, then five even
    /// moves 10 ms apart from `ms + 200`, released at the last one (at `ms + 250`).
    fn release_at(&mut self, speed: f32, ms: i64) {
        self.touch(PointerPhase::Down, 700.0, ms);
        self.touch(PointerPhase::Move, 680.0, ms + 10);
        for i in 0..=5 {
            let at = 680.0 - speed / 100.0 * i as f32;
            self.touch(PointerPhase::Move, at, ms + 200 + 10 * i as i64);
        }
        self.touch(PointerPhase::Up, 680.0 - speed / 20.0, ms + 250);
    }

    /// From rest at the end (1,200 dp of 2,000): pulled 600 dp past the end, held, then flicked
    /// back in fast (capped at 8,000 dp/s), released at 430 ms. A critically damped spring
    /// crosses back over its edge only faster than ω × the distance out (√700 × about 90 dp).
    fn pull_past_the_end_and_flick_back(&mut self) {
        self.set_offset(1_200.0);
        self.frame(16);
        self.touch(PointerPhase::Down, 700.0, 100);
        self.touch(PointerPhase::Move, 690.0, 110);
        self.touch(PointerPhase::Move, 90.0, 150);
        for i in 0..=3 {
            self.touch(PointerPhase::Move, 90.0 + 100.0 * i as f32, 400 + 10 * i);
        }
        self.touch(PointerPhase::Up, 390.0, 430);
    }

    /// Takes the app's requests as the Android host does after every call: a fling asked for
    /// starts at `start_ms`.
    fn drain(&mut self, start_ms: i64) {
        for request in self.app.take_requests() {
            match request {
                PlatformRequest::FlingStart {
                    id, speed, axis, ..
                } => {
                    self.host.starts.push((id, speed, axis));
                    self.host.running.push((id, speed, start_ms));
                }
                PlatformRequest::FlingStop { id, .. } => {
                    self.host.stops.push(id);
                    self.host.running.retain(|r| r.0 != id);
                }
                _ => {}
            }
        }
    }

    /// The host's reports for the frame at `ms`, before the frame (none from a silent host).
    fn report(&mut self, ms: i64) {
        if self.host.silent {
            return;
        }
        for &(id, speed, start) in &self.host.running {
            let (travelled, now_speed, state) = fake_report(speed, ms - start);
            self.app
                .report_fling(id, travelled, now_speed, state, ms * MS);
        }
        self.host
            .running
            .retain(|&(_, speed, start)| fake_report(speed, ms - start).2 == FlingState::Moving);
    }

    /// The host reports, then the frame at `ms` is drawn; whether another one is wanted.
    fn frame(&mut self, ms: i64) -> bool {
        self.report(ms);
        self.frame_without_reports(ms)
    }

    /// The frame at `ms` with no report before it (one not from the host's frame callback).
    fn frame_without_reports(&mut self, ms: i64) -> bool {
        self.now = ms;
        let more = self.app.frame(ms * MS).is_some_and(|f| f.wants_next);
        self.drain(ms);
        more
    }

    fn offset(&mut self) -> f32 {
        let s = self.offset;
        self.app.update(|| s.get_untracked())
    }

    /// Writes the offset from outside (a jump).
    fn set_offset(&mut self, v: f32) {
        let s = self.offset;
        self.app.update(|| s.set(v));
        self.drain(self.now);
    }

    fn set_length(&mut self, dp: f32) {
        let s = self.length;
        self.app.update(|| s.set(dp));
        self.drain(self.now);
    }

    /// An accessibility service pages the scroll view forwards.
    fn page_down(&mut self) -> bool {
        let tree = self.app.accessibility_tree();
        let (id, _) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::ScrollView)
            .expect("a scroll view");
        let paged = self.app.accessibility_action(ActionRequest {
            action: Action::ScrollDown,
            target_tree: TreeId::ROOT,
            target_node: *id,
            data: None,
        });
        self.drain(self.now);
        paged
    }

    /// Frames every `every` ms after `self.now` while they are wanted (at most 1,000), with
    /// the offset after each.
    fn run(&mut self, every: i64) -> Vec<f32> {
        let mut offsets = Vec::new();
        for _ in 0..1_000 {
            let more = self.frame(self.now + every);
            offsets.push(self.offset());
            if !more {
                return offsets;
            }
        }
        panic!("the scroll view never settled");
    }

    /// At rest: no frame wanted, no deadline.
    fn assert_at_rest(&mut self) {
        assert!(
            self.app.frame((self.now + 8) * MS).is_none(),
            "no frame at rest"
        );
        assert_eq!(self.app.next_deadline_ns(), None, "no deadline");
    }
}

/// The offsets of `offsets` as bit patterns, to compare exactly.
fn bits(offsets: &[f32]) -> Vec<u32> {
    offsets.iter().map(|o| o.to_bits()).collect()
}

/// The fallback, where no host runs flings (the default `FlingConfig`), is the recorded
/// spline, frame by frame, into the end too: the offsets were recorded from the code before
/// host-run flings existed. The offsets into the end were re-recorded on 2026-12-04, when the
/// edge bounce moved to the half-pixel settle; apart from that rule the fallback is the
/// recorded spline, and `the_rerecorded_end_differs_only_in_the_tail` shows the frames before
/// the bounce's tail are the old ones, bit for bit.
#[test]
fn the_spline_fallback_matches_its_record() {
    for (rows, pinned) in [(200, &SPLINE_IN_RANGE[..]), (20, &SPLINE_INTO_THE_END[..])] {
        let mut r = rig(rows, false);
        r.flick(600.0, 60.0, 0);
        assert_eq!(r.offset(), 240.0, "the drag itself scrolls");
        let offsets = r.run(8);
        assert_eq!(bits(&offsets), pinned, "{rows} rows: {offsets:?}");
        assert!(r.host.starts.is_empty(), "no FlingStart");
        let end = r.now;
        assert!(r.app.frame((end + 8) * MS).is_none(), "no frame at rest");
        assert_eq!(r.app.next_deadline_ns(), None);
    }
}

/// The re-recorded offsets into the end are the old record up to the bounce's tail: the same
/// 59 frames bit for bit (the spline, the crossing of the edge and the first bounce frames),
/// then the edge, where the old record went on for 37 frames that each move under half a
/// pixel (at density 1: under 0.5 dp, and by less than that a frame).
#[test]
fn the_rerecorded_end_differs_only_in_the_tail() {
    let kept = SPLINE_INTO_THE_END.len() - 1;
    assert_eq!(
        SPLINE_INTO_THE_END[..kept],
        SPLINE_INTO_THE_END_BEFORE[..kept]
    );
    let edge = 1_200.0_f32;
    assert_eq!(
        SPLINE_INTO_THE_END[kept],
        edge.to_bits(),
        "ends at the edge"
    );
    let away = |bits: u32| (f32::from_bits(bits) - edge).abs();
    assert!(
        away(SPLINE_INTO_THE_END_BEFORE[kept - 1]) >= 0.5,
        "still half a dp out before"
    );
    let dropped = &SPLINE_INTO_THE_END_BEFORE[kept..];
    assert!(
        dropped.iter().all(|&b| away(b) < 0.5),
        "the dropped frames are within half a dp"
    );
    let moved = dropped
        .windows(2)
        .map(|w| (f32::from_bits(w[1]) - f32::from_bits(w[0])).abs());
    assert!(
        moved.into_iter().all(|m| m < 0.5),
        "and each moves under half a dp"
    );
}

/// The spline's bounce thrown back into the content (a release past the end, flicked back
/// in), under the default config, frame by frame: the offsets were recorded from the code before
/// host-run flings existed (the committed `scroll/mod.rs`, built in a scratch copy of the
/// workspace). This test never changes.
#[test]
fn the_spline_throw_back_is_unchanged() {
    let mut r = rig(20, false);
    r.pull_past_the_end_and_flick_back();
    assert_eq!(
        r.offset().to_bits(),
        1_151_421_735,
        "released at 1,290.411 dp"
    );
    let offsets = r.run(8);
    assert_eq!(bits(&offsets), SPLINE_THROW_BACK, "{offsets:?}");
    assert!(r.host.starts.is_empty(), "no FlingStart");
    r.assert_at_rest();
}

/// A scroll view of 200 rows with host flings on, flicked at 3,000 dp/s towards the end at
/// 100 ms (released at 150 ms, at 120 dp), and its fling's id.
fn gliding() -> (Rig, FlingId) {
    let mut r = rig(200, false);
    r.host_flings();
    r.flick(600.0, 30.0, 100);
    let (id, _, _) = r.host.only_start();
    (r, id)
}

/// Under `FlingCurve::Host` a release asks the host for a fling along the view's axis at the
/// release speed, and the content follows the reports: the offset at the release plus (or
/// less) the distance reported, whatever the frame interval.
#[test]
fn a_host_fling_follows_the_reports() {
    for horizontal in [false, true] {
        for dir in [1.0_f32, -1.0] {
            let mut r = rig(200, horizontal);
            r.host_flings();
            if dir < 0.0 {
                r.set_offset(10_000.0);
                r.frame(16);
            }
            r.flick(200.0, 30.0 * dir, 100);
            let (_, speed, axis) = r.host.only_start();
            let want_axis = if horizontal {
                FlingAxis::Horizontal
            } else {
                FlingAxis::Vertical
            };
            assert_eq!(axis, want_axis);
            assert!(close(speed, 3_000.0, 0.5), "the release speed: {speed}");
            let released = r.offset();
            // 120 Hz and 60 Hz frames in turn.
            let mut ms = 150;
            for every in [8, 17, 8, 17, 9, 16] {
                ms += every;
                assert!(r.frame(ms), "gliding");
                let want = released + dir * fake_travelled(speed, (ms - 150) as f32 / 1e3);
                let got = r.offset();
                assert!(
                    close(got, want, 1e-3),
                    "{horizontal} {dir} at {ms}: {got} vs {want}"
                );
            }
        }
    }
}

/// The host's `Finished` report ends the fling at its final distance, though the platform's
/// speed is not 0 then (probe P4): that speed goes nowhere, no stop is sent, and no frame is
/// wanted after it. Nothing is wanted before the fling either.
#[test]
fn a_host_fling_ends_on_finished_and_wants_no_frame() {
    let mut r = rig(200, false);
    r.host_flings();
    r.assert_at_rest();
    r.flick(600.0, 30.0, 100);
    let (_, speed, _) = r.host.only_start();
    let released = r.offset();
    let offsets = r.run(8);
    assert_eq!(offsets.last().copied(), Some(released + speed / DECAY));
    assert!(offsets.windows(2).all(|w| w[1] >= w[0]), "never back");
    assert!(r.host.running.is_empty(), "the host finished it");
    assert!(r.host.stops.is_empty(), "a finished fling needs no stop");
    r.assert_at_rest();
    assert_eq!(r.offset(), released + speed / DECAY);
}

/// A frame with no new report (after a start inside a frame, or a frame the host's frame
/// callback did not draw) moves the content on at the last speed for that frame's time; a
/// later report behind that does not move it back.
#[test]
fn a_host_fling_with_no_report_moves_on_at_its_speed() {
    let (mut r, _) = gliding();
    let speed = r.host.only_start().1;
    assert!(r.frame(158));
    let (d1, v1) = (fake_travelled(speed, 0.008), fake_speed(speed, 0.008));
    assert!(close(r.offset(), 120.0 + d1, 1e-3));
    assert!(r.frame_without_reports(198), "40 ms with no report");
    let ahead = 120.0 + d1 + v1 * 0.040;
    assert!(close(r.offset(), ahead, 1e-3), "{} vs {ahead}", r.offset());
    let behind = 120.0 + fake_travelled(speed, 0.049);
    assert!(behind < ahead, "the setup: the next report is behind");
    assert!(r.frame(199));
    assert!(close(r.offset(), ahead, 1e-3), "held, not moved back");
    assert!(r.frame(240));
    let want = 120.0 + fake_travelled(speed, 0.090);
    assert!(close(r.offset(), want, 1e-3), "following again");
}

/// The host starts the platform's fling a few ms after the `Up` (probe P2), so its first
/// report can be 0: the content waits there. A host that repeats a distance (a fling ends with
/// the position at its final value, then says finished) holds it, and the end wants no frame.
#[test]
fn a_first_report_of_zero_and_a_repeated_final_position() {
    let mut r = rig(200, false);
    r.host_flings();
    r.host.delay = 10;
    r.flick(600.0, 30.0, 100);
    let (id, speed, _) = r.host.only_start();
    assert!(r.frame(158), "before the platform's start");
    assert_eq!(r.offset(), 120.0, "it waits for the platform");
    assert!(r.frame(166));
    let d = fake_travelled(speed, 0.006);
    assert!(close(r.offset(), 120.0 + d, 1e-3));
    r.host.running.clear();
    r.app
        .report_fling(id, d, 40.0, FlingState::Moving, 174 * MS);
    assert!(r.frame_without_reports(174));
    assert!(close(r.offset(), 120.0 + d, 1e-3), "the same distance");
    r.app
        .report_fling(id, d + 0.5, 16.0, FlingState::Moving, 182 * MS);
    assert!(r.frame_without_reports(182));
    r.app
        .report_fling(id, d + 0.5, 16.0, FlingState::Finished, 190 * MS);
    assert!(!r.frame_without_reports(190), "it ends");
    assert_eq!(r.offset(), 120.0 + (d + 0.5));
    r.assert_at_rest();
}

/// A touch during a host fling stops it (a `FlingStop`), the content stays where it shows, and
/// the touch does not tap; at rest the next tap taps.
#[test]
fn touch_stops_a_host_fling_without_tap() {
    let (mut r, id) = gliding();
    r.frame(158);
    r.frame(166);
    let shown = r.offset();
    r.touch(PointerPhase::Down, 300.0, 170);
    assert_eq!(r.host.stops, [id]);
    assert!(!r.frame(178));
    r.touch(PointerPhase::Up, 300.0, 200);
    assert_eq!(r.taps.get(), 0, "the stopping touch never taps");
    assert_eq!(r.offset(), shown);
    r.assert_at_rest();
    r.touch(PointerPhase::Down, 300.0, 1_000);
    r.touch(PointerPhase::Up, 300.0, 1_020);
    assert_eq!(r.taps.get(), 1);
}

/// A jump (an outside write of the offset), an accessibility page and a caret reveal each stop
/// the host fling where they put the content.
#[test]
fn jump_page_and_reveal_stop_a_host_fling() {
    let (mut r, id) = gliding();
    r.frame(158);
    r.set_offset(5_000.0);
    assert_eq!(r.host.stops, [id], "a jump");
    assert_eq!(r.run(8), [5_000.0]);
    r.assert_at_rest();

    let (mut r, id) = gliding();
    r.frame(158);
    let before = r.offset();
    assert!(r.page_down());
    assert_eq!(r.host.stops, [id], "a page");
    assert_eq!(r.run(8), [before + 752.0]);
    r.assert_at_rest();

    // The field (100..148 dp) focused, then flung out of view; typing reveals its caret.
    let mut r = rig_of(Content::Field, false);
    r.host_flings();
    r.touch(PointerPhase::Down, 124.0, 100);
    r.touch(PointerPhase::Up, 124.0, 100);
    for ms in [116, 132, 148] {
        r.frame(ms);
    }
    r.flick(600.0, 30.0, 1_000);
    let (id, _, _) = r.host.only_start();
    r.frame(1_058);
    r.frame(1_066);
    assert!(
        r.offset() > 148.0,
        "the field is out of view: {}",
        r.offset()
    );
    let commit = ImeEdit::Commit {
        text: "!".to_owned(),
        cursor: 1,
    };
    assert!(r.app.ime_edit(commit));
    r.drain(r.now);
    r.run(8);
    assert_eq!(r.host.stops, [id], "a reveal");
    let caret_at_top = 100.0 + (44.0 - 24.0) / 2.0 - 16.0;
    assert!(close(r.offset(), caret_at_top, 1e-3), "{}", r.offset());
    let text = r.buffer;
    assert_eq!(
        r.app.update(|| text.with(|b| b.text().to_owned())),
        "hello!"
    );
    // The focused caret blinks, so frames still come; the content stays.
    for ms in [r.now + 100, r.now + 600] {
        r.frame(ms);
        assert!(close(r.offset(), caret_at_top, 1e-3));
    }
    assert_eq!(r.host.stops, [id]);
}

/// Content that shrinks under the offset mid-glide clamps it and stops the host fling; content
/// that shrinks ahead of it lets the glide go on into the new end, where it bounces.
#[test]
fn content_shrinking_mid_host_fling() {
    let (mut r, id) = gliding();
    r.frame(158);
    r.frame(166);
    assert!(r.offset() > 150.0);
    // The new length reaches the view with the next frame's layout.
    r.set_length(900.0);
    assert!(r.run(8).iter().all(|&o| o == 100.0));
    assert_eq!(r.host.stops, [id]);
    r.assert_at_rest();

    let (mut r, id) = gliding();
    r.frame(158);
    r.set_length(1_400.0);
    assert!(r.frame(166));
    assert!(r.host.stops.is_empty(), "in range: it glides on");
    let offsets = r.run(8);
    assert_eq!(r.host.stops, [id], "stopped at the new end");
    assert!(offsets.iter().any(|&o| o > 600.0), "bounced off 600");
    assert_eq!(offsets.last().copied(), Some(600.0));
    r.assert_at_rest();
}

/// Past an edge, the spring takes the speed at the crossing, placed between two reports by
/// interpolation (spec §6), for the rest of the frame; the host fling stops. Into the start
/// through the view: it bounces, settles and then asks for nothing.
#[test]
fn host_fling_hands_its_speed_to_edge_spring() {
    // The physics: 100 dp before the end (1,000), gliding at 3,000 dp/s.
    let v = 3_000.0;
    let mut s = Scroll::new(900.0);
    s.set_sizes(800.0, 1_800.0);
    assert!(s.fling_with(v, &mut |_| true));
    let report = |ms: i64| {
        let at = ms as f32 / 1e3;
        let (d, speed) = (fake_travelled(v, at), fake_speed(v, at));
        Some(FlingSample::new(d, speed, ms * MS, FlingState::Moving))
    };
    let mut refuse = |_| false;
    assert!(s.advance(16.0, report(16), &mut refuse));
    assert!(matches!(s.motion, Motion::Gliding(_)), "{:?}", s.motion);
    assert!(
        s.advance(24.0, report(40), &mut refuse),
        "crossed at about 35 ms"
    );
    let Motion::Settling {
        edge,
        side,
        v: spring_v,
    } = s.motion
    else {
        panic!("bouncing: {:?}", s.motion);
    };
    assert_eq!((edge, side), (1_000.0, 1.0));
    // Exactly: the fake curve reaches 100 dp at t, at the speed v − 2.15 × 100. Linear
    // interpolation places the crossing within about 0.1 ms of it.
    let t_ms = -(1.0 - 100.0 * DECAY / v).ln() / DECAY * 1e3;
    let (d, want_v) = SpringConfig::SNAPPY.step(0.0, v - DECAY * 100.0, 40.0 - t_ms);
    assert!(
        close(s.offset, 1_000.0 + d, 0.5),
        "{} vs {}",
        s.offset,
        1_000.0 + d
    );
    assert!(
        close(spring_v, want_v, want_v.abs() * 0.01),
        "{spring_v} vs {want_v}"
    );

    // The view: released at 180 dp going 3,000 dp/s towards the start.
    let mut r = rig(20, false);
    r.host_flings();
    r.set_offset(300.0);
    r.frame(16);
    r.flick(100.0, -30.0, 100);
    assert_eq!(r.offset(), 180.0);
    let (id, _, _) = r.host.only_start();
    let offsets = r.run(8);
    assert_eq!(r.host.stops, [id], "stopped at the edge");
    let low = offsets.iter().copied().fold(f32::MAX, f32::min);
    assert!(
        (-200.0..0.0).contains(&low),
        "bounced within the cap: {low}"
    );
    assert_eq!(offsets.last().copied(), Some(0.0));
    r.assert_at_rest();
}

/// The bounce's throw-back into the content (a spring pushed back over its edge) starts a host
/// fling inside a frame, from where it crossed, and the content follows its reports.
#[test]
fn the_throw_back_starts_a_host_fling() {
    let mut r = rig(20, false);
    r.host_flings();
    r.pull_past_the_end_and_flick_back();
    assert!(r.offset() > 1_200.0, "released past the end");
    assert!(r.host.starts.is_empty(), "a release past the edge springs");
    let mut ms = 430;
    while r.host.starts.is_empty() {
        ms += 8;
        assert!(r.frame(ms) && ms < 1_000, "the spring throws it back");
    }
    let (_, speed, axis) = r.host.only_start();
    assert_eq!(axis, FlingAxis::Vertical);
    assert!(speed > 20.0, "{speed}");
    let from = r.offset();
    assert!(from < 1_200.0, "back inside: {from}");
    for _ in 0..5 {
        ms += 8;
        assert!(r.frame(ms));
        let want = from - fake_travelled(speed, (ms - r.host.running[0].2) as f32 / 1e3);
        assert!(close(r.offset(), want, 1e-3), "{} vs {want}", r.offset());
    }
}

/// A fling the core reports as `Dropped` ends where it shows and asks for no frame: dropped by
/// the host, by the watchdog when the host stays silent, and when the app goes to the
/// background.
#[test]
fn dropped_stops_where_shown() {
    let (mut r, id) = gliding();
    r.frame(158);
    r.frame(166);
    let shown = r.offset();
    r.host.running.clear();
    r.app
        .report_fling(id, 900.0, 1_000.0, FlingState::Dropped, 174 * MS);
    assert!(!r.frame_without_reports(174), "no frame after it");
    assert_eq!(r.offset(), shown);
    r.assert_at_rest();

    let mut r = rig(200, false);
    r.host_flings();
    r.host.silent = true;
    r.flick(600.0, 30.0, 100);
    let (id, _, _) = r.host.only_start();
    assert!(
        r.frame(158) && r.frame(166),
        "two silent frames: on at the start speed"
    );
    let shown = r.offset();
    assert!(shown > 120.0);
    assert!(!r.frame(174), "the third: dropped by the watchdog");
    assert_eq!(r.offset(), shown);
    assert_eq!(r.host.stops, [id]);
    r.assert_at_rest();

    let (mut r, id) = gliding();
    r.frame(158);
    let shown = r.offset();
    r.app.set_foreground(false);
    r.drain(160);
    assert_eq!(r.host.stops, [id]);
    r.app.set_foreground(true);
    r.drain(170);
    r.frame(174);
    assert_eq!(r.offset(), shown);
    r.assert_at_rest();
}

/// The slowest release that flings and the cap on release speeds come from `Env::fling`.
#[test]
fn the_limits_come_from_the_config() {
    // 30 dp/s flings under the default limits (20): on the spline, and from the host.
    let mut r = rig(200, false);
    r.release_at(30.0, 100);
    let released = r.offset();
    assert!(
        r.frame(r.now + 8) && r.offset() > released,
        "the spline flings"
    );
    assert!(r.host.starts.is_empty(), "no FlingStart");
    let mut r = rig(200, false);
    r.host_flings();
    r.release_at(30.0, 100);
    assert!(close(r.host.only_start().1, 30.0, 0.01));

    // A host's limits of 50 and 6,000 dp/s: 30 does not fling, 9,000 flings at 6,000.
    let mut r = rig(200, false);
    r.app
        .set_fling_config(FlingConfig::new(FlingCurve::Host, 50.0, 6_000.0));
    r.release_at(30.0, 100);
    assert!(r.host.starts.is_empty());
    let released = r.offset();
    assert!(!r.frame(r.now + 8));
    assert_eq!(r.offset(), released);
    r.release_at(9_000.0, 1_000);
    assert_eq!(r.host.only_start().1, 6_000.0);

    // The default cap, 8,000.
    let mut r = rig(200, false);
    r.host_flings();
    r.release_at(9_000.0, 100);
    assert_eq!(r.host.only_start().1, 8_000.0);
}

/// `Env::fling` is a signal an app can write directly, unchecked: limits that are NaN,
/// negative or reversed are read as the defaults' (`f32::clamp` would panic on them).
#[test]
fn bad_limits_written_into_env_fling_fall_back_to_the_defaults() {
    for (min, max) in [(f32::NAN, f32::NAN), (20.0, -100.0), (9_000.0, 100.0)] {
        let mut r = rig(200, false);
        let env_fling = r.env_fling;
        let bad = FlingConfig::new(FlingCurve::Host, min, max);
        r.app.update(|| env_fling.set(bad));
        r.release_at(10_000.0, 100);
        assert_eq!(r.host.only_start().1, 8_000.0, "{min} {max}");
        // And on the spline: it flings, capped too.
        let mut r = rig(200, false);
        let env_fling = r.env_fling;
        let bad = FlingConfig::new(FlingCurve::Spline, min, max);
        r.app.update(|| env_fling.set(bad));
        r.release_at(10_000.0, 100);
        let released = r.offset();
        assert!(r.frame(r.now + 8) && r.offset() > released, "{min} {max}");
    }
}

/// A gliding frame makes nothing new (the step-pinning method, testing guide §5): no reactive
/// node, no layout, the same scene in the same room. Writing the offset is the only heap work
/// a fling frame does, as on the spline.
#[test]
fn a_gliding_frame_makes_nothing_new() {
    let (mut r, _) = gliding();
    let glide = |r: &mut Rig, ms: i64| {
        r.report(ms);
        let drawn = r.app.frame(ms * MS).expect("gliding");
        assert!(drawn.wants_next);
        let seen = (
            drawn.scene.instance_counts(),
            drawn.scene.instance_capacities(),
        );
        r.app.recycle_scene(drawn.scene);
        seen
    };
    glide(&mut r, 158);
    let seen = glide(&mut r, 166);
    let nodes = AppCounts::of(&r.app).live_reactive_nodes;
    let (measures, layouts) = (
        AppCounts::of(&r.app).measure_calls,
        AppCounts::of(&r.app).layout_passes,
    );
    for i in 0..10 {
        assert_eq!(
            glide(&mut r, 174 + 8 * i),
            seen,
            "the same scene, in the same room"
        );
    }
    assert_eq!(
        AppCounts::of(&r.app).live_reactive_nodes,
        nodes,
        "no reactive node made"
    );
    assert_eq!(AppCounts::of(&r.app).measure_calls, measures);
    assert_eq!(AppCounts::of(&r.app).layout_passes, layouts);
    assert!(r.host.stops.is_empty() && r.host.starts.len() == 1);
}

/// The view going (its scope disposed, as when a page is closed) mid-glide stops its host
/// fling: `host_fling()` is made in the view's scope, beside its ticker.
#[test]
fn the_view_going_stops_its_host_fling() {
    let made: Rc<RefCell<Option<Scope>>> = Rc::default();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let owner = create_scope(None);
            *m.borrow_mut() = Some(owner);
            owner.run(|| scroll_view((gap(20_000.0),)).build(cx))
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    let mut config = FlingConfig::default();
    config.curve = FlingCurve::Host;
    app.set_fling_config(config);
    let touch = |phase, y: f32, ms: i64| PointerEvent::touch(phase, 0, 200.0, y, ms * MS);
    app.pointer(touch(PointerPhase::Down, 600.0, 100));
    for i in 1..=5 {
        app.pointer(touch(
            PointerPhase::Move,
            600.0 - 30.0 * i as f32,
            100 + 10 * i,
        ));
    }
    app.pointer(touch(PointerPhase::Up, 450.0, 150));
    let started: Vec<FlingId> = app
        .take_requests()
        .into_iter()
        .filter_map(|r| match r {
            PlatformRequest::FlingStart { id, .. } => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(started.len(), 1, "gliding");
    let owner = made.borrow().expect("built");
    app.update(move || owner.dispose());
    let stopped = app
        .take_requests()
        .into_iter()
        .any(|r| matches!(r, PlatformRequest::FlingStop { id, .. } if id == started[0]));
    assert!(stopped, "a FlingStop for its fling");
}

// ---- pinned values ----

/// Today's spline fling on 20,000 dp of content: the offset at every 8 ms frame after a
/// release at 6,000 dp/s from 240 dp, until it stops (f32 bit patterns).
const SPLINE_IN_RANGE: [u32; 260] = [
    1133512092, 1135083122, 1136653103, 1138221537, 1139789970, 1141101126, 1141881110, 1142659745,
    1143433377, 1144207008, 1144975494, 1145740781, 1146505878, 1147262070, 1148018261, 1148769380,
    1149376468, 1149748600, 1150115550, 1150481436, 1150845576, 1151203978, 1151562381, 1151916590,
    1152268416, 1152619899, 1152963484, 1153307069, 1153646967, 1153982286, 1154317605, 1154645887,
    1154972930, 1155297753, 1155616073, 1155934392, 1156247005, 1156556662, 1156865751, 1157166393,
    1157467037, 1157695909, 1157842199, 1157988488, 1158130769, 1158272457, 1158413008, 1158550572,
    1158688136, 1158822683, 1158955807, 1159088613, 1159217934, 1159347255, 1159474488, 1159599530,
    1159724571, 1159845884, 1159966749, 1160086548, 1160203825, 1160321101, 1160435682, 1160549108,
    1160662142, 1160771808, 1160881475, 1160989422, 1161095711, 1161202001, 1161305000, 1161407686,
    1161509301, 1161608611, 1161707919, 1161804943, 1161901084, 1161996835, 1162089870, 1162182904,
    1162274262, 1162364132, 1162454002, 1162541097, 1162627996, 1162713949, 1162798055, 1162882163,
    1162964234, 1163045601, 1163126543, 1163205012, 1163283482, 1163360621, 1163436677, 1163512732,
    1163586325, 1163659803, 1163732442, 1163803583, 1163874724, 1163943973, 1164012634, 1164080919,
    1164147334, 1164213750, 1164278897, 1164343091, 1164407286, 1164469435, 1164531533, 1164592816,
    1164652773, 1164712729, 1164771149, 1164829148, 1164886783, 1164942847, 1164998913, 1165053808,
    1165107898, 1165161990, 1165214277, 1165266557, 1165318143, 1165368694, 1165419243, 1165468364,
    1165517141, 1165565564, 1165612647, 1165659731, 1165705788, 1165751200, 1165796584, 1165840491,
    1165884398, 1165927653, 1165970013, 1166012374, 1166034970, 1166055360, 1166075596, 1166095314,
    1166115032, 1166134270, 1166153232, 1166172167, 1166190458, 1166208750, 1166226744, 1166244365,
    1166261986, 1166279070, 1166296056, 1166312874, 1166329192, 1166345509, 1166361432, 1166377146,
    1166392824, 1166407932, 1166423040, 1166437866, 1166452368, 1166466868, 1166480886, 1166494831,
    1166508623, 1166522006, 1166535389, 1166548404, 1166561243, 1166574038, 1166586329, 1166598620,
    1166610662, 1166622441, 1166634219, 1166645535, 1166656793, 1166667913, 1166678697, 1166689481,
    1166699916, 1166710198, 1166720432, 1166730235, 1166740040, 1166749617, 1166758974, 1166768332,
    1166777270, 1166786167, 1166794923, 1166803371, 1166811820, 1166819954, 1166827965, 1166835924,
    1166843523, 1166851122, 1166858503, 1166865689, 1166872875, 1166879670, 1166886436, 1166893070,
    1166899445, 1166905820, 1166911909, 1166917899, 1166923832, 1166929427, 1166935023, 1166940417,
    1166945647, 1166950876, 1166955760, 1166960626, 1166965362, 1166969862, 1166974363, 1166978600,
    1166982752, 1166986848, 1166990658, 1166994468, 1166998082, 1167001549, 1167005015, 1167008164,
    1167011304, 1167014319, 1167017127, 1167019934, 1167022496, 1167024989, 1167027424, 1167029601,
    1167031778, 1167033774, 1167035645, 1167037515, 1167039086, 1167040654, 1167042104, 1167043375,
    1167044646, 1167045684, 1167046665, 1167047586, 1167048279, 1167048973, 1167049495, 1167049908,
    1167050317, 1167050453, 1167050590, 1167050669,
];

/// The same flick on 2,000 dp of content (the end at 1,200 dp): the spline into the end, the
/// bounce past it and back, to the half-pixel rule at density 1 and 8 ms frames (f32 bit
/// patterns). Re-recorded from [`SPLINE_INTO_THE_END_BEFORE`] when the bounce moved to that
/// rule: the same frames to the 59th, then the edge.
const SPLINE_INTO_THE_END: [u32; 60] = [
    1133512092, 1135083122, 1136653103, 1138221537, 1139789970, 1141101126, 1141881110, 1142659745,
    1143433377, 1144207008, 1144975494, 1145740781, 1146505878, 1147262070, 1148018261, 1148769380,
    1149376468, 1149748600, 1150115550, 1150481436, 1150832081, 1151072220, 1151215246, 1151289472,
    1151315941, 1151310173, 1151283504, 1151244117, 1151197836, 1151148724, 1151099545, 1151052112,
    1151007548, 1150966485, 1150929208, 1150895768, 1150866057, 1150839869, 1150816941, 1150796983,
    1150779696, 1150764787, 1150751978, 1150741010, 1150731647, 1150723676, 1150716906, 1150711169,
    1150706317, 1150702222, 1150698771, 1150695868, 1150693429, 1150691383, 1150689668, 1150688233,
    1150687033, 1150686031, 1150685195, 1150681088,
];

/// The same flick on 2,000 dp of content as it ran before the edge bounce rested by the half-pixel
/// rule (the old record of [`SPLINE_INTO_THE_END`]): the spline into the end, the bounce past it
/// and back, to the 0.01 dp rule (f32 bit patterns).
const SPLINE_INTO_THE_END_BEFORE: [u32; 96] = [
    1133512092, 1135083122, 1136653103, 1138221537, 1139789970, 1141101126, 1141881110, 1142659745,
    1143433377, 1144207008, 1144975494, 1145740781, 1146505878, 1147262070, 1148018261, 1148769380,
    1149376468, 1149748600, 1150115550, 1150481436, 1150832081, 1151072220, 1151215246, 1151289472,
    1151315941, 1151310173, 1151283504, 1151244117, 1151197836, 1151148724, 1151099545, 1151052112,
    1151007548, 1150966485, 1150929208, 1150895768, 1150866057, 1150839869, 1150816941, 1150796983,
    1150779696, 1150764787, 1150751978, 1150741010, 1150731647, 1150723676, 1150716906, 1150711169,
    1150706317, 1150702222, 1150698771, 1150695868, 1150693429, 1150691383, 1150689668, 1150688233,
    1150687033, 1150686031, 1150685195, 1150684498, 1150683917, 1150683434, 1150683032, 1150682698,
    1150682421, 1150682191, 1150682000, 1150681842, 1150681711, 1150681603, 1150681513, 1150681439,
    1150681378, 1150681327, 1150681285, 1150681250, 1150681221, 1150681197, 1150681178, 1150681162,
    1150681149, 1150681138, 1150681129, 1150681122, 1150681116, 1150681111, 1150681107, 1150681104,
    1150681101, 1150681099, 1150681097, 1150681095, 1150681094, 1150681093, 1150681092, 1150681088,
];

/// The spline's throw-back (see `the_spline_throw_back_is_unchanged`): the offset at every
/// 8 ms frame after the release, until it stops (f32 bit patterns).
const SPLINE_THROW_BACK: [u32; 134] = [
    1150983035, 1150684756, 1150489289, 1150335137, 1150181323, 1150027913, 1149875120, 1149723459,
    1149573087, 1149423928, 1149276113, 1149021123, 1148733625, 1148450102, 1148170475, 1147894588,
    1147624982, 1147359894, 1147099329, 1146843309, 1146593698, 1146349252, 1146109669, 1145874897,
    1145645470, 1145422192, 1145203533, 1144989506, 1144780726, 1144577574, 1144379058, 1144185169,
    1143995815, 1143811890, 1143632384, 1143457028, 1143285707, 1143119013, 1142956974, 1142798689,
    1142644025, 1142493246, 1142346926, 1142204059, 1142064558, 1141928305, 1141796399, 1141667519,
    1141541734, 1141419042, 1141299765, 1141183702, 1141070272, 1140959439, 1140851756, 1140643710,
    1140439458, 1140239952, 1140045174, 1139856972, 1139673060, 1139493402, 1139317984, 1139148320,
    1138983014, 1138821550, 1138663896, 1138510904, 1138362468, 1138217700, 1138076458, 1137938738,
    1137805628, 1137675970, 1137549508, 1137426012, 1137307062, 1137191220, 1137078310, 1136968298,
    1136861738, 1136758664, 1136658298, 1136560572, 1136465796, 1136374532, 1136285726, 1136199362,
    1136115454, 1136034912, 1135956812, 1135881020, 1135807476, 1135736848, 1135668608, 1135602528,
    1135538614, 1135477114, 1135418116, 1135361122, 1135306122, 1135253120, 1135202830, 1135154342,
    1135107656, 1135062780, 1135020338, 1134979792, 1134940942, 1134903786, 1134868684, 1134835570,
    1134804048, 1134774116, 1134745884, 1134719738, 1134695094, 1134671952, 1134650308, 1134630608,
    1134612466, 1134595728, 1134580364, 1134566708, 1134554662, 1134543940, 1134534532, 1134526560,
    1134520280, 1134515256, 1134511474, 1134508922, 1134508064, 1134507822,
];
