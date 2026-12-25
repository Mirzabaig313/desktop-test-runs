//! Frame tests: statistics, the next deadline, color emoji, scene recycling and the heap
//! cost of steady frames.

use super::*;

#[test]
fn an_app_that_shows_no_stats_line_gets_none_and_the_log_line_stays() {
    let (mut host, probe, log_lines) = attached();
    let made: Rc<Cell<Option<framebind_core::Env>>> = Rc::default();
    let m = Rc::clone(&made);
    let painter = TextPainter::with_collection(FontCollection::single(font()));
    // A root that is not the gallery, and never turns the line on.
    host.core.app = App::new(painter, || {
        move |cx: &mut BuildCx| {
            m.set(Some(cx.env()));
            cx.element()
        }
    });
    host.core.apply_viewport();
    host.core.apply_insets();
    let env = made.get().expect("built");
    let writes = Rc::new(Cell::new(0));
    let w = Rc::clone(&writes);
    host.core.app.update(|| {
        framebind_core::effect(move || {
            env.frame_stats.with(|_| ());
            w.set(w.get() + 1);
        });
    });
    let before = writes.get();
    draw(&mut host, &probe, 0);
    animate(&mut host);
    for i in 1..=61 {
        assert!(draw(&mut host, &probe, i).0);
    }
    assert_eq!(writes.get(), before, "no stats line is formatted or set");
    assert!(
        host.core
            .app
            .update(|| env.frame_stats.with(String::is_empty))
    );
    let logged = lines(&log_lines);
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert!(logged[0].starts_with("frames="), "{}", logged[0]);
}

#[test]
fn stats_are_logged_once_per_second() {
    let (mut host, probe, log_lines) = attached();
    draw(&mut host, &probe, 0);
    // A running animation keeps frames coming (a resting finger wants none).
    animate(&mut host);
    for i in 1..=61 {
        assert!(draw(&mut host, &probe, i).0);
    }
    let logged = lines(&log_lines);
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert!(logged[0].starts_with("frames="), "{}", logged[0]);
    assert!(
        logged[0].ends_with(" render_avg_us=7 render_p99_us=7 atlas=1024"),
        "{}",
        logged[0]
    );
}

/// O-157: a host not asked for the statistics line (a release build without the switch)
/// logs none, however many frames it draws.
#[test]
fn no_stats_line_is_logged_when_the_host_is_not_asked_for_it() {
    let (mut host, probe, log_lines) = attached();
    host.set_frame_stats_logged(false);
    draw(&mut host, &probe, 0);
    animate(&mut host);
    for i in 1..=121 {
        assert!(draw(&mut host, &probe, i).0);
    }
    let logged = lines(&log_lines);
    assert!(
        logged.iter().all(|l| !l.starts_with("frames=")),
        "{logged:?}"
    );
}

#[test]
fn stats_change_at_most_once_a_second() {
    let (mut host, probe, _) = attached();
    let (opened, _) = open_lab_page(&mut host, &probe, 0, false);
    // The page shows the placeholder, so the host's first write in the loop is a fixed change
    // from the placeholder to a line, not two lines that happen to read alike. (The host-level
    // check that a first report shows with the first due frame is in `framebind-host`'s
    // `frame_report.rs`, `reports_reach_the_app_once_a_second`.)
    host.core.app.set_frame_stats(String::new());
    let (shown, _) = draw(&mut host, &probe, opened + 1);
    assert!(!shown, "no frame is wanted after the placeholder");
    // The line is under the Frame rows, below the first screen: the page scrolls to it as a
    // service does.
    let tree = host.core.app.accessibility_tree();
    assert!(
        host.core
            .app
            .accessibility_action(request(Action::ScrollDown, scroller(&tree))),
        "the Lab page scrolls to the line"
    );
    let mut last = opened + 2;
    let d = loop {
        let (wanted, d) = draw(&mut host, &probe, last);
        if !wanted {
            break d;
        }
        last += 1;
        assert!(last < opened + 120, "the scroll settles within 2 s");
    };
    // A frame row of the lists: a press target inside the scroll view, so a press on it starts
    // the press delay timer. The press ends with a cancel, which opens nothing.
    let tree = host.core.app.accessibility_tree();
    let row = tree
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::ListItem)
        .filter(|(_, node)| {
            node.label()
                .is_some_and(|l| l.starts_with('S') && l.contains(": "))
        })
        .find_map(|(_, node)| node.bounds())
        .expect("a frame row is in the tree");
    let button = (
        ((row.x0 + row.x1) / 2.0) as f32 * DENSITY,
        ((row.y0 + row.y1) / 2.0) as f32 * DENSITY,
    );
    // A running animation keeps frames coming (a resting finger wants none).
    let animation = animate(&mut host);
    assert!(
        touch(&mut host, ACTION_DOWN, 0, button.0, button.1),
        "the running ticker wants frames"
    );
    assert!(host.next_deadline_ns().is_some(), "the press's timer");
    let mut previous = d.glyph_uvs;
    let mut changes = Vec::new();
    for i in 1..=130 {
        let (_, d) = draw(&mut host, &probe, last + i);
        if d.glyph_uvs != previous {
            changes.push(i);
        }
        previous = d.glyph_uvs;
    }
    // Only the line's text changes while the button is held.
    assert!(
        changes.first().is_some_and(|&first| first <= 61),
        "the first line shows within a second: {changes:?}"
    );
    for w in changes.windows(2) {
        assert!(w[1] - w[0] >= 60, "at most once per second: {changes:?}");
    }
    assert!(touch(&mut host, ACTION_CANCEL, 0, button.0, button.1));
    host.core.app.update(|| animation.stop());
    let (wanted, _) = draw(&mut host, &probe, last + 131);
    assert!(!wanted);
    // Idle: a frame callback much later draws nothing, statistics included.
    assert!(!host.frame(500 * FRAME_NS));
}

#[test]
fn next_deadline_follows_the_app_timers_while_drawing() {
    let (mut host, probe, _) = attached();
    draw(&mut host, &probe, 0);
    assert_eq!(host.next_deadline_ns(), None, "idle");
    host.core.app.update(|| {
        framebind_core::after(500, || {});
    });
    // Set outside a frame, it counts from the next one.
    assert_eq!(
        host.next_deadline_ns(),
        Some(0),
        "a frame now, to count from"
    );
    host.frame(FRAME_NS);
    assert_eq!(host.next_deadline_ns(), Some(FRAME_NS + 500_000_000));
    assert!(
        !host.frame(2 * FRAME_NS),
        "far away: no frame until the deadline"
    );

    host.detach();
    assert_eq!(host.next_deadline_ns(), None, "nothing can draw");
}

#[test]
fn color_emoji_follows_what_was_drawn() {
    assert_eq!(color_emoji(None, false, false), None, "no emoji drawn yet");
    assert_eq!(color_emoji(None, false, true), Some(true));
    assert_eq!(color_emoji(None, true, false), Some(false));
    assert_eq!(
        color_emoji(Some(true), true, true),
        Some(false),
        "a blank emoji turns it to no"
    );
    assert_eq!(
        color_emoji(Some(false), false, true),
        Some(false),
        "and it stays no: the report comes once"
    );
    assert_eq!(color_emoji(Some(true), false, true), Some(true));
}

#[test]
fn plain_text_leaves_color_emoji_unknown() {
    let (mut host, probe, _) = attached();
    let (wanted, _) = draw(&mut host, &probe, 0);
    assert!(!wanted, "no extra frame for a status that did not change");
    assert_eq!(host.core.color_emoji, None);
}

#[test]
fn stats_text_format() {
    assert_eq!(
        stats_text(310, Some(120), Some(90)),
        "ui 0.31 ms · render 0.12 ms · gpu 0.09 ms"
    );
    assert_eq!(
        stats_text(310, Some(120), None),
        "ui 0.31 ms · render 0.12 ms · gpu -- ms"
    );
    assert_eq!(
        stats_text(1_234, None, None),
        "ui 1.23 ms · render -- ms · gpu -- ms"
    );
}

/// The line is one allocation of its full size whatever its digits, so the once-a-second write
/// costs the same number of heap operations every time.
#[test]
fn the_stats_line_is_one_allocation() {
    use crate::test_support::heap;
    for (ui_us, render_us, gpu_us) in [
        (0, None, None),
        (310, Some(120), Some(90)),
        (1_234_567, Some(9), None),
        (u32::MAX, Some(u32::MAX), Some(u32::MAX)),
    ] {
        let mut line = None;
        let ops = heap::ops_here(|| line = Some(stats_text(ui_us, render_us, gpu_us)));
        let line = line.expect("made");
        assert_eq!(ops, 1, "{line}");
        assert_eq!(line.capacity(), STATS_LINE_BYTES, "{line}: never grown");
    }
}

/// The longest line is 61 bytes (three numbers of 10 bytes at `u32::MAX` µs, the three labels
/// and the two middle dots at two bytes each), which fits [`STATS_LINE_BYTES`].
#[test]
fn the_longest_stats_line_is_61_bytes() {
    let line = stats_text(u32::MAX, Some(u32::MAX), Some(u32::MAX));
    assert_eq!(
        line,
        "ui 4294967.29 ms · render 4294967.29 ms · gpu 4294967.29 ms"
    );
    assert_eq!(line.len(), 61);
    assert!(line.len() <= STATS_LINE_BYTES);
}

// ---- Milestone 2d-3 follow-ups ----

/// G's scene recycling, end to end: steady frames build in the scene the renderer gave
/// back. The fake renderer grows each scene it is given by `PROBE` primitives: a scene
/// that comes back to it has the room, so a steady frame's scene never had to grow, which
/// a fresh scene would. Also measured on the UI thread against a renderer that keeps no
/// scene to give back.
#[test]
fn steady_frames_build_in_the_scene_the_renderer_gave_back() {
    use crate::test_support::heap;
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let run = |recycles: bool| {
        let (mut host, _) = host();
        assert!(host.config(DENSITY, 1.0, 0, false));
        let (mut fake, probe) = FakeBackend::new();
        fake.recycles = recycles;
        host.attach(Box::new(fake), SIZE);
        let _ticker = animate(&mut host);
        // The first two scenes are new: the renderer keeps the last one it drew.
        for n in 0..2 {
            let (_, d) = draw(&mut host, &probe, n);
            assert_eq!(d.grew, recycles, "frame {n} is a new scene");
        }
        let mut grew = Vec::new();
        let (ui, _) = heap::measure(|| {
            for n in 2..12 {
                grew.push(draw(&mut host, &probe, n).1.grew);
            }
        });
        (ui, grew)
    };
    let (fresh, _) = run(false);
    let (reused, grew) = run(true);
    assert_eq!(grew, [false; 10], "every steady frame's scene came back");
    // A fresh scene grows each of its buffers from nothing, every frame.
    assert!(
        fresh >= reused + 10 * 4,
        "UI heap operations: {fresh} fresh, {reused} reused"
    );
}

/// What asks for the frames of [`steady_ui_heap`].
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Drive {
    /// [`App::repaint_all`] before each: everything repaints.
    Invalidate,
    /// A running ticker made in the view's build, as a spinner's is: its calls' scopes
    /// belong to the view's scope.
    ViewTicker,
    /// A running ticker made in `App::update`, with no scope above it.
    RootTicker,
}

/// [`steady_ui_heap`]'s app: its root, with a canvas (or a plain element) as `canvas` says,
/// frames asked for as `drive` says, and each canvas paint counted in `counted`.
pub(super) fn canvas_config(canvas: bool, drive: Drive, counted: Rc<Cell<u32>>) -> AppConfig {
    use framebind_core::{Dimension, IconData, LayoutStyle, PaintRect, Rgba, TextStyle};
    const CHECK: IconData = IconData::new("check", 24.0, &["M20 6 9 17l-5-5"], Some(2.0));
    AppConfig::new(move || {
        // Read by the canvas each paint, so its tracker forgets and subscribes it again
        // every frame.
        let ink = signal(Rgba(30, 90, 200, 255));
        move |cx: &mut BuildCx| -> ElementId {
            if drive == Drive::ViewTicker {
                framebind_core::ticker(|_| true).start();
            }
            let root = cx.element();
            let style = LayoutStyle {
                width: Dimension::Dp(200.0),
                height: Dimension::Dp(120.0),
                ..LayoutStyle::default()
            };
            let child = if canvas {
                let counted = Rc::clone(&counted);
                cx.canvas(style, move |p| {
                    counted.set(counted.get() + 1);
                    let ink = ink.get();
                    let (w, h) = p.size();
                    let all = PaintRect::new(0.0, 0.0, w, h);
                    p.fill_rect(all, [8.0; 4], Rgba(240, 240, 240, 255));
                    p.line((0.0, h), (w, 0.0), 2.0, ink);
                    let points = [(0.0, 60.0), (40.0, 20.0), (80.0, 90.0), (120.0, 40.0)];
                    p.polyline(&points, 2.5, ink);
                    p.text("42 %", (8.0, 8.0), &TextStyle::new(14.0), ink);
                    p.icon(CHECK, PaintRect::new(150.0, 8.0, 24.0, 24.0), ink);
                })
            } else {
                let e = cx.element();
                cx.bind_layout(e, move || style);
                e
            };
            if canvas {
                // An icon element beside it, tinted by the same signal.
                let icon = cx.icon(CHECK, 24.0, move || ink.get());
                cx.set_children(root, &[child, icon]);
            } else {
                cx.set_children(root, &[child]);
            }
            root
        }
    })
}

/// Frames [`steady_ui_heap`] counts, after its warm-up.
pub(super) const STEADY_FRAMES: i64 = 120;

/// The UI thread's heap operations in [`STEADY_FRAMES`] steady frames of an app whose root
/// holds one 200 × 120 dp element: a canvas that draws a rect, a line, a polyline, a text
/// and an icon in a colour it reads from a signal (with an icon element beside it, tinted by
/// the same signal), or (`canvas` false) a plain element of the same size,
/// with frames asked for as `drive` says. Also the canvas's paints and what each counted
/// frame drew.
///
/// A frame in which the host wrote its once-a-second statistics line (`frames=…`, which
/// formats a string for the log) is not counted; the test checks how many there were.
fn steady_ui_heap(canvas: bool, drive: Drive) -> (u64, u32, Vec<Drawn>) {
    use crate::test_support::heap;
    let paints = Rc::new(Cell::new(0_u32));
    let counted = Rc::clone(&paints);
    let config = canvas_config(canvas, drive, counted);
    let (mut host, log_lines) = host_with(config);
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (mut fake, probe) = FakeBackend::new();
    fake.recycles = true;
    host.attach(Box::new(fake), SIZE);
    let _ticker = (drive == Drive::RootTicker).then(|| animate(&mut host));
    let logged = || log_lines.lock().expect("log lock").len();
    // The host's frame, counted, and then the wait for the fake renderer's record of it,
    // not counted: the test's channel frees a block of messages on this thread now and
    // then, which is the test's, not the host's.
    let frame = |host: &mut Host, n: i64| {
        let before = logged();
        let (ui, _) = heap::measure(|| {
            if drive == Drive::Invalidate {
                host.core.app.repaint_all();
            }
            host.frame(n * FRAME_NS);
        });
        let wrote_log = logged() != before;
        let drawn = probe.drawn.recv_timeout(WAIT).expect("frame drawn");
        (ui, wrote_log, drawn)
    };
    // Warm up: the text is laid out and its glyphs rasterised, the reads subscribed, the
    // renderer starts handing scenes back, and the frame statistics window (which an
    // animation's frames fill) reaches its full size.
    let warm_up = framebind_host::statistics::WINDOW as i64 + 3;
    for n in 0..warm_up {
        frame(&mut host, n);
    }
    let warm = paints.get();
    let (mut ui, mut log_frames) = (0, 0);
    let mut drawn = Vec::new();
    for n in warm_up..warm_up + STEADY_FRAMES {
        let (ops, wrote_log, d) = frame(&mut host, n);
        if wrote_log {
            log_frames += 1;
        } else {
            ui += ops;
        }
        drawn.push(d);
    }
    // At most one statistics line a second (60 frames).
    assert!(
        log_frames <= STEADY_FRAMES / 60 + 1,
        "{log_frames} log lines"
    );
    (ui, paints.get() - warm, drawn)
}

/// P2 Task 2: a steady frame touches the heap on neither thread, a plain element's and a
/// canvas's (a rect, a line, a polyline, a text and an icon, in a colour read from a signal,
/// and an icon element: P2 Task 3) alike.
/// This counts the UI thread's heap operations over whole frames, the paint walk and the
/// canvas's paint (its tracker's unlink and resubscribe) included; the render thread draws
/// recycled scenes off the heap (`render_thread`'s
/// `steady_frames_leave_the_render_thread_off_the_heap`). `framebind-core` forbids `unsafe`, so its
/// own test pins the steps that could allocate instead. Frames kept coming by a ticker (an
/// animation) are off the heap too, whether the ticker belongs to a view (its calls' empty
/// scopes leave the view scope's list as it was) or to no scope.
#[test]
fn a_steady_canvas_touches_the_heap_on_neither_thread() {
    use crate::test_support::heap;
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    for drive in [Drive::Invalidate, Drive::ViewTicker, Drive::RootTicker] {
        let (plain, _, _) = steady_ui_heap(false, drive);
        let name = match drive {
            Drive::Invalidate => "invalidated",
            Drive::ViewTicker => "a view's ticker",
            Drive::RootTicker => "a ticker with no scope",
        };
        assert_eq!(
            plain, 0,
            "UI-thread heap operations, a plain element, {name}"
        );
    }
    for drive in [Drive::Invalidate, Drive::ViewTicker] {
        let (with_canvas, paints, drawn) = steady_ui_heap(true, drive);
        assert_eq!(
            paints, STEADY_FRAMES as u32,
            "painted in every steady frame"
        );
        assert!(
            drawn
                .iter()
                .all(|d| !d.grew && d.glyphs > 2 && d.quads.len() == 1),
            "drawn in recycled scenes, the rect, the text and both icons included"
        );
        // The two icons: square masks as wide as 24 dp at the density, from one atlas entry.
        let side = (24.0 * DENSITY).round();
        let side = side + side % 2.0;
        assert!(drawn.iter().all(|d| {
            let icons: Vec<_> = d.glyph_uvs.iter().filter(|uv| uv[2] == side).collect();
            icons.len() == 2 && icons[0] == icons[1]
        }));
        assert_eq!(with_canvas, 0, "UI-thread heap operations, a canvas");
    }
}

/// A spinner made in a view's scope keeps its own frames coming (its ticker,
/// started by its paint) and spins through them off the heap on the UI thread: the ticker's
/// calls, the phase it moves on (a signal updated in place: a `set` would box), the
/// canvas's repaint of eight fading dots and the frame around them allocate nothing. No
/// `repaint_all`: the spinner alone asks for every frame. Its picture changes in
/// steps (8 a second), so it asks for a frame only per step and sleeps between them; each
/// frame here is drawn at the deadline the host reports, over several turns.
#[test]
fn a_spinning_spinner_does_no_ui_heap_operations() {
    use crate::test_support::heap;
    /// Frames counted after the warm-up: eight turns of eight steps.
    const STEPS: usize = 64;
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let config = AppConfig::new(|| |cx: &mut BuildCx| framebind_widgets::spinner().build(cx));
    let (mut host, log_lines) = host_with(config);
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (mut fake, probe) = FakeBackend::new();
    fake.recycles = true;
    host.attach(Box::new(fake), SIZE);
    let logged = || log_lines.lock().expect("log lock").len();
    let mut now = 0;
    // The next frame at the deadline the host reports (a frame just after the last one
    // while the spinner's clock has just started and wants the next frame).
    let mut frame = |host: &mut Host| {
        let wanted = host.next_deadline_ns().unwrap_or(now + FRAME_NS);
        now = wanted.max(now + 1);
        let before = logged();
        let (ui, _) = heap::measure(|| {
            host.frame(now);
        });
        let wrote_log = logged() != before;
        let drawn = probe
            .drawn
            .recv_timeout(WAIT)
            .expect("the spinner asked for it");
        (ui, wrote_log, drawn, now)
    };
    for _ in 0..16 {
        frame(&mut host);
    }
    let (mut ui, mut log_frames) = (0, 0);
    let mut leads = Vec::new();
    let mut times = Vec::new();
    for n in 0..STEPS {
        let (ops, wrote_log, d, at) = frame(&mut host);
        if wrote_log {
            log_frames += 1;
        } else {
            ui += ops;
        }
        assert_eq!(d.quads.len(), 8, "eight dots in step {n}");
        assert!(!d.grew, "a recycled scene");
        // The most opaque dot: where the lead is now.
        let lead = d
            .quads
            .iter()
            .position(|(_, fill)| fill[3] == 1.0)
            .expect("a lead dot");
        leads.push(lead);
        times.push(at);
    }
    // The spinner is paced by its deadline: its statistics line is logged once a second, 8
    // times in the 8 s of steps counted.
    assert_eq!(log_frames, 8, "log lines");
    assert_a_spinner_step_a_frame(&leads, &times);
    assert_eq!(ui, 0, "UI-thread heap operations, a spinning spinner");
}

/// The spinner's lead dot moved one step each frame (`leads`), and the frames (`times`) came
/// one per 125 ms step.
fn assert_a_spinner_step_a_frame(leads: &[usize], times: &[i64]) {
    for pair in leads.windows(2) {
        assert_eq!((pair[0] + 1) % 8, pair[1], "a step a frame: {leads:?}");
    }
    for pair in times.windows(2) {
        let gap = pair[1] - pair[0];
        assert!(
            (124_000_000..=126_000_000).contains(&gap),
            "a frame per 125 ms step: {gap}"
        );
    }
}

/// P2 Task 6, fix round 4: an indeterminate progress bar sweeps 32 times a second (its
/// ticker sleeps between steps) off the heap on the UI thread, over three seconds of
/// frames drawn at the deadlines the host reports. Fix round 6: and 16 times a second
/// while the host says to save power, off the heap too.
#[test]
fn a_sweeping_progress_bar_does_no_ui_heap_operations() {
    use crate::test_support::heap;
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    sweep_heap(false);
    sweep_heap(true);
}

/// [`a_sweeping_progress_bar_does_no_ui_heap_operations`], power saving or not.
fn sweep_heap(saving: bool) {
    use crate::test_support::heap;
    /// Frames counted after the warm-up.
    const STEPS: usize = 60;
    let step_ns: i64 = if saving { 62_500_000 } else { 31_250_000 };
    let config =
        AppConfig::new(|| |cx: &mut BuildCx| framebind_widgets::progress_bar(|| None).build(cx));
    let (mut host, log_lines) = host_with(config);
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (mut fake, probe) = FakeBackend::new();
    fake.recycles = true;
    host.attach(Box::new(fake), SIZE);
    host.power_saving(saving);
    let logged = || log_lines.lock().expect("log lock").len();
    let mut now = 0;
    let mut frame = |host: &mut Host| {
        let wanted = host.next_deadline_ns().unwrap_or(now + FRAME_NS);
        now = wanted.max(now + 1);
        let before = logged();
        let (ui, _) = heap::measure(|| {
            host.frame(now);
        });
        let wrote_log = logged() != before;
        let drawn = probe
            .drawn
            .recv_timeout(WAIT)
            .expect("the sweep asked for it");
        (ui, wrote_log, drawn, now)
    };
    // Past the first statistics window (32 steps a second, a window kept across the steps),
    // whose samples grow while it fills.
    for _ in 0..40 {
        frame(&mut host);
    }
    let (mut ui, mut log_frames) = (0, 0);
    let mut times = Vec::new();
    // The segment's end x per step (`None` while it is wholly off the track).
    let mut ends = Vec::new();
    for _ in 0..STEPS {
        let (ops, wrote_log, d, at) = frame(&mut host);
        if wrote_log {
            log_frames += 1;
        } else {
            ui += ops;
        }
        assert!(!d.grew, "a recycled scene");
        assert!(!d.quads.is_empty(), "the track at least");
        // The segment, after the track, while it shows.
        ends.push(d.quads.get(1).map(|(b, _)| b[0] + b[2]));
        times.push(at);
    }
    // A statistics line a second, at the first step a second on from the last line: every 33rd
    // step at 32 a second (lines at steps 65 and 98 of the 100), every 17th at 16 a second
    // (49, 65, 81 and 97).
    let expected = if saving { 4 } else { 2 };
    assert_eq!(log_frames, expected, "log lines (saving {saving})");
    assert_a_sweep_step_a_frame(&times, step_ns, saving);
    assert_the_sweep_moves(&ends, STEPS);
    assert_eq!(
        ui, 0,
        "UI-thread heap operations, a sweeping bar (saving {saving})"
    );
}

/// The frames (`times`) came one per `step_ns` step.
fn assert_a_sweep_step_a_frame(times: &[i64], step_ns: i64, saving: bool) {
    for pair in times.windows(2) {
        let gap = pair[1] - pair[0];
        assert!(
            (gap - step_ns).abs() < 1_000_000,
            "a step of {step_ns} ns (saving {saving}): {gap}"
        );
    }
}

/// The sweep's segment ends (`ends`, one per step of `steps`) show a moving sweep.
fn assert_the_sweep_moves(ends: &[Option<f32>], steps: usize) {
    // The sweep moves: its segment shows in most steps, and from each step to the next
    // where it shows its end moves.
    let shown = ends.iter().flatten().count();
    assert!(shown > steps / 2, "the segment shows: {ends:?}");
    for pair in ends.windows(2) {
        if let [Some(a), Some(b)] = pair {
            assert_ne!(a, b, "a stuck sweep: {ends:?}");
        }
    }
}

/// Part K task 1: a root built from `Flex::safe_area` and `Flex::background` costs the UI
/// thread no more heap than the hand-built root it replaces (`building-an-app.md` §4, "The
/// safe area") when the system bars change: the same count for one change of the insets and
/// the frame that lays it out, and none in [`STEADY_FRAMES`] steady frames after it.
#[test]
fn safe_area_change_matches_hand_built_root_heap() {
    use crate::test_support::heap;
    use framebind_widgets::{ColorRole, column, text};
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let widget = AppConfig::new(|| {
        column((text(|| "Hello".to_owned()),))
            .safe_area()
            .background(ColorRole::Background)
    });
    let by_hand = AppConfig::new(|| {
        |cx: &mut BuildCx| {
            let env = cx.env();
            let root = cx.element();
            let line = text(|| "Hello".to_owned()).build(cx);
            cx.set_children(root, &[line]);
            cx.bind_layout(root, move || framebind_core::LayoutStyle {
                padding: env.safe_area.get(),
                ..framebind_core::LayoutStyle::default()
            });
            cx.bind_visual(root, move || {
                framebind_core::Visual::default()
                    .background(default_theme(env.dark.get()).colors.background)
            });
            root
        }
    });
    let (widget_change, widget_steady) = safe_area_heap(widget);
    let (hand_change, hand_steady) = safe_area_heap(by_hand);
    assert_eq!(
        widget_change, hand_change,
        "UI-thread heap operations of an insets change and its frame"
    );
    assert_eq!(widget_steady, 0, "steady frames, the widget's root");
    assert_eq!(hand_steady, 0, "steady frames, the hand-built root");
}

/// [`safe_area_change_matches_hand_built_root_heap`] for one root: the UI
/// thread's heap operations of one insets change and its frame, then of [`STEADY_FRAMES`]
/// invalidated frames (those that wrote the statistics line left out).
fn safe_area_heap(config: AppConfig) -> (u64, u64) {
    use crate::test_support::heap;
    let (mut host, log_lines) = host_with(config);
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (mut fake, probe) = FakeBackend::new();
    fake.recycles = true;
    host.attach(Box::new(fake), SIZE);
    let logged = || log_lines.lock().expect("log lock").len();
    let frame = |host: &mut Host, n: i64, change: bool| {
        let before = logged();
        let (ui, _) = heap::measure(|| {
            if change {
                assert!(host.insets(0, 132, 0, 66), "the insets changed");
            } else {
                host.core.app.repaint_all();
            }
            host.frame(n * FRAME_NS);
        });
        let wrote_log = logged() != before;
        probe.drawn.recv_timeout(WAIT).expect("frame drawn");
        (ui, wrote_log)
    };
    let warm_up = framebind_host::statistics::WINDOW as i64 + 3;
    for n in 0..warm_up {
        frame(&mut host, n, false);
    }
    let (change, wrote_log) = frame(&mut host, warm_up, true);
    assert!(!wrote_log, "the change's frame wrote no statistics line");
    let mut steady = 0;
    for n in warm_up + 1..=warm_up + STEADY_FRAMES {
        let (ops, wrote_log) = frame(&mut host, n, false);
        if !wrote_log {
            steady += ops;
        }
    }
    (change, steady)
}

/// Part K task 2: a text given as a fixed `&'static str` reads no signal, so its binding runs
/// at the build and never again: [`STEADY_FRAMES`] invalidated frames over it make no UI-thread
/// heap operation. A text binding that ran again every frame would make a `String` each
/// time, which `framebind-widgets`' own tests (no `unsafe`, so no counting allocator) cannot
/// see: the same text set again is not measured or laid out again.
#[test]
fn a_static_text_at_rest_allocates_nothing() {
    use crate::test_support::heap;
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let config = AppConfig::new(|| framebind_widgets::text("Still"));
    assert_eq!(
        repainted_frames_heap(config),
        0,
        "UI-thread heap operations"
    );
}

/// A page of kanji larger than a frame's budget for new glyphs comes over the first frames; once
/// it is there, a frame that checks each line against the budget allocates nothing.
#[test]
fn a_page_drawn_in_parts_allocates_nothing() {
    use crate::test_support::heap;
    use framebind_core::{Rgba, TextStyle};
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let page = Rc::new(Cell::new(None));
    let made = Rc::clone(&page);
    let config = AppConfig::new(move || {
        let made = Rc::clone(&made);
        move |cx: &mut BuildCx| -> ElementId {
            let text = signal("a".to_owned());
            made.set(Some(text));
            cx.text(
                move || text.get(),
                || (TextStyle::new(36.0), Rgba(0, 0, 0, 255)),
            )
        }
    });
    let mut repainting = Repainting::new(config);
    repainting.frame();
    let kanji = (0x4E00..).step_by(7).filter_map(char::from_u32);
    let kanji: String = kanji.take(300).collect();
    let text = page.get().expect("built");
    let app = &mut repainting.host.core.app;
    app.update(|| text.set(kanji));
    repainting.frame();
    let app = &mut repainting.host.core.app;
    assert!(app.text_painter_mut().owes_glyphs(), "it comes in parts");
    assert_eq!(repainting.steady_heap(), 0, "UI-thread heap operations");
    let app = &mut repainting.host.core.app;
    assert!(!app.text_painter_mut().owes_glyphs());
}

/// The UI thread's heap operations in [`STEADY_FRAMES`] frames of `config`, each after
/// `App::repaint_all`, after a warm-up that fills the statistics window; frames that wrote
/// the statistics line are left out.
fn repainted_frames_heap(config: AppConfig) -> u64 {
    let mut repainting = Repainting::new(config);
    repainting.steady_heap()
}

/// A host of one app, attached to a renderer that gives each scene back, and the number of
/// its next frame.
struct Repainting {
    host: Host,
    probe: Probe,
    log_lines: Arc<Mutex<Vec<String>>>,
    next: i64,
}

impl Repainting {
    fn new(config: AppConfig) -> Repainting {
        let (mut host, log_lines) = host_with(config);
        assert!(host.config(DENSITY, 1.0, 0, false));
        let (mut fake, probe) = FakeBackend::new();
        fake.recycles = true;
        host.attach(Box::new(fake), SIZE);
        Repainting {
            host,
            probe,
            log_lines,
            next: 0,
        }
    }

    /// The UI thread's heap operations in one frame after `App::repaint_all`, and whether the
    /// host wrote its statistics line in it.
    fn frame(&mut self) -> (u64, bool) {
        use crate::test_support::heap;
        let logged = || self.log_lines.lock().expect("log lock").len();
        let before = logged();
        let (host, n) = (&mut self.host, self.next);
        let (ui, _) = heap::measure(|| {
            host.core.app.repaint_all();
            host.frame(n * FRAME_NS);
        });
        self.next += 1;
        let wrote_log = logged() != before;
        self.probe.drawn.recv_timeout(WAIT).expect("frame drawn");
        (ui, wrote_log)
    }

    /// The UI thread's heap operations in [`STEADY_FRAMES`] frames, after a warm-up that fills
    /// the statistics window; frames that wrote the statistics line are left out.
    fn steady_heap(&mut self) -> u64 {
        for _ in 0..framebind_host::statistics::WINDOW + 3 {
            self.frame();
        }
        let mut steady = 0;
        for _ in 0..STEADY_FRAMES {
            let (ops, wrote_log) = self.frame();
            if !wrote_log {
                steady += ops;
            }
        }
        steady
    }
}

/// A lock handler's [`wipe_sensitive`](framebind_core::wipe_sensitive) call makes no
/// heap operation. The wipe it asks for, which runs after the tap's flush, and the frames that
/// lay the text out again and rasterise it are not steady and are not counted; after a new
/// warm-up, [`STEADY_FRAMES`] repainted frames make none.
#[test]
fn wipe_request_and_later_steady_frames_allocate_nothing() {
    use crate::test_support::heap;
    use framebind_core::{Dimension, LayoutStyle, Rgba, TextStyle, wipe_sensitive};
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let call_ops = Rc::new(Cell::new(None));
    let ops = Rc::clone(&call_ops);
    let config = AppConfig::new(move || {
        let ops = Rc::clone(&ops);
        move |cx: &mut BuildCx| -> ElementId {
            let root = cx.element();
            let label = cx.text(
                || "Vault".to_owned(),
                || (TextStyle::new(16.0), Rgba(0, 0, 0, 255)),
            );
            let lock = cx.element();
            cx.bind_layout(lock, || LayoutStyle {
                width: Dimension::Dp(300.0),
                height: Dimension::Dp(200.0),
                ..LayoutStyle::default()
            });
            let ops = Rc::clone(&ops);
            cx.on_tap(lock, move || ops.set(Some(heap::ops_here(wipe_sensitive))));
            cx.set_children(root, &[label, lock]);
            root
        }
    });
    let mut repainting = Repainting::new(config);
    assert_eq!(repainting.steady_heap(), 0, "steady before the wipe");
    let host = &mut repainting.host;
    assert!(host.core.app.text_painter_mut().cached_paragraphs() > 0);
    let (x, y) = (100.0 * DENSITY, 150.0 * DENSITY);
    touch(host, ACTION_DOWN, 0, x, y);
    touch(host, ACTION_UP, 0, x, y);
    assert_eq!(call_ops.get(), Some(0), "the call itself");
    assert_eq!(
        host.core.app.text_painter_mut().cached_paragraphs(),
        0,
        "the wipe ran after the tap"
    );
    assert_eq!(repainting.steady_heap(), 0, "UI-thread heap operations");
}

/// The move to the background (its wipe, purge and masked frame are events, not counted)
/// leaves the steady frames as they were: after the return and a new warm-up,
/// [`STEADY_FRAMES`] repainted frames make no UI-thread heap operation.
#[test]
fn steady_frames_after_a_return_allocate_nothing() {
    use crate::test_support::heap;
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let mut repainting = Repainting::new(AppConfig::new(|| framebind_widgets::text("Vault")));
    assert_eq!(repainting.steady_heap(), 0, "steady before");
    repainting.host.foreground(false);
    assert_eq!(
        repainting
            .host
            .core
            .app
            .text_painter_mut()
            .cached_paragraphs(),
        0,
        "wiped"
    );
    repainting.host.foreground(true);
    assert_eq!(repainting.steady_heap(), 0, "UI-thread heap operations");
}
