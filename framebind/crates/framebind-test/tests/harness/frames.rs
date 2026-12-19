//! Making an app, time, frames and settling.

use framebind_core::testing;
use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{BuildCx, Edges, Rgba, Signal, TextStyle, after, signal, ticker};
use framebind_test::{FIXTURE_FONT, FRAME_NS, MAX_SETTLE_FRAMES, TestApp, TestAppConfig};

use crate::support::{first_quad_width, width_app, width_box};

const MS: i64 = 1_000_000;

/// An app whose box widens by one dp on each of the first `ticks` frames, then stays; with
/// `ticks` of `None` it never stops. Returns the app and how many times the ticker ran.
fn ticking_app(ticks: Option<u32>) -> (TestApp, Rc<Cell<u32>>) {
    let runs = Rc::new(Cell::new(0));
    let counted = runs.clone();
    let app = TestApp::new(move || {
        let width: Signal<u32> = signal(0);
        let t = ticker(move |_dt_ms| {
            counted.set(counted.get() + 1);
            width.update(|w| *w += 1);
            ticks.is_none_or(|n| counted.get() < n)
        });
        t.start();
        move |cx: &mut BuildCx| width_box(cx, width)
    });
    (app, runs)
}

#[test]
fn the_first_frame_is_drawn_at_creation() {
    let (app, _width) = width_app();
    assert_eq!(app.now_ns(), FRAME_NS, "the clock is one frame in");
    let quads = testing::instances(app.scene()).quads;
    assert_eq!(quads.len(), 1, "the box is on the scene already");
    assert_eq!(
        quads[0].bounds[2],
        10.0 * 2.75,
        "10 dp at the default scale"
    );
}

#[test]
fn the_default_viewport_is_the_gallerys_phone() {
    let config = TestAppConfig::default();
    assert_eq!((config.width_px, config.height_px), (1080, 2400));
    assert_eq!(config.scale, 2.75);
    assert!(config.painter.is_none(), "the fixture font by default");
}

#[test]
fn from_config_sets_the_viewport_scale() {
    let config = TestAppConfig {
        scale: 2.0,
        ..TestAppConfig::default()
    };
    let app = TestApp::from_config(config, || |cx: &mut BuildCx| width_box(cx, signal(0)));
    assert_eq!(first_quad_width(&app), 20.0, "10 dp at scale 2");
}

#[test]
fn frame_draws_a_change_and_nothing_else() {
    let (mut app, width) = width_app();
    assert!(!app.frame(), "nothing changed, nothing drawn");
    assert_eq!(app.now_ns(), 2 * FRAME_NS, "the clock moved anyway");
    app.update(|| width.set(30));
    assert!(app.frame(), "a change is drawn");
    assert_eq!(first_quad_width(&app), 40.0 * 2.75);
}

#[test]
fn frames_advance_the_clock_by_n_frames() {
    let (mut app, _width) = width_app();
    app.frames(5);
    assert_eq!(app.now_ns(), 6 * FRAME_NS);
}

#[test]
fn update_runs_in_the_apps_runtime() {
    let (mut app, width) = width_app();
    let seen = app.update(|| {
        width.set(5);
        width.get_untracked()
    });
    assert_eq!(seen, 5);
    app.frame();
    assert_eq!(first_quad_width(&app), 15.0 * 2.75);
}

#[test]
fn advance_ms_moves_the_clock_and_fires_timers() {
    let fired = Rc::new(Cell::new(false));
    let seen = fired.clone();
    let mut app = TestApp::new(move || {
        let width = signal(0_u32);
        let _timer = after(300.0, move || width.set(20));
        seen.set(true);
        move |cx: &mut BuildCx| width_box(cx, width)
    });
    assert!(fired.get());
    assert!(!app.frame(), "the timer is not due");
    app.advance_ms(400);
    assert_eq!(app.now_ns(), 2 * FRAME_NS + 400 * MS, "no frame was drawn");
    assert_eq!(first_quad_width(&app), 10.0 * 2.75, "still the old scene");
    assert!(app.frame(), "the due timer fires at the next frame");
    assert_eq!(first_quad_width(&app), 30.0 * 2.75);
}

#[test]
fn settle_returns_once_a_frame_wants_none() {
    let (mut app, runs) = ticking_app(Some(5));
    let (before, ran) = (app.now_ns(), runs.get());
    app.settle();
    let frames = (app.now_ns() - before) / FRAME_NS;
    assert_eq!(
        frames,
        i64::from(runs.get() - ran),
        "it stops at the frame of the last tick, not one later"
    );
    assert!(!app.frame(), "the app is idle");
    assert_eq!(first_quad_width(&app), 15.0 * 2.75);
}

#[test]
fn settle_returns_the_last_scene_drawn() {
    let (mut app, _runs) = ticking_app(Some(3));
    let width = testing::instances(app.settle()).quads[0].bounds[2];
    assert_eq!(width, 13.0 * 2.75);
}

#[test]
#[should_panic(expected = "the app never went idle: frames still wanted after 600 frames (10 s)")]
fn settle_panics_on_an_app_that_never_idles() {
    let (mut app, _runs) = ticking_app(None);
    assert_eq!(MAX_SETTLE_FRAMES, 600);
    app.settle();
}

#[test]
#[should_panic(expected = "frames still wanted after 5 frames (83 ms)")]
fn settle_within_names_the_callers_bound() {
    let (mut app, _runs) = ticking_app(None);
    app.settle_within(5);
}

#[test]
#[should_panic(expected = "frames still wanted after 90 frames (1500 ms)")]
fn settle_within_prints_ms_for_a_part_second() {
    let (mut app, _runs) = ticking_app(None);
    app.settle_within(90);
}

#[test]
fn settle_within_waits_for_the_callers_bound() {
    let (mut app, runs) = ticking_app(Some(700));
    app.settle_within(800);
    assert_eq!(runs.get(), 700, "past the default bound of 600 frames");
}

#[test]
fn the_fixture_font_is_the_recorded_file() {
    assert_eq!(FIXTURE_FONT.len(), 35_016);
}

#[test]
fn the_fixture_font_shapes_latin_text() {
    let app = TestApp::new(|| {
        |cx: &mut BuildCx| {
            let text = cx.text(
                || "Save".to_owned(),
                || (TextStyle::default(), Rgba(0, 0, 0, 255)),
            );
            crate::support::screen(cx, &[text])
        }
    });
    assert_eq!(
        testing::instances(app.scene()).glyphs.len(),
        4,
        "one glyph a letter"
    );
}

#[test]
fn the_config_safe_area_reaches_the_app() {
    let config = TestAppConfig {
        safe_area: Edges {
            top: 48.0,
            ..Edges::default()
        },
        ..TestAppConfig::default()
    };
    let app = TestApp::from_config(config, || {
        |cx: &mut BuildCx| {
            let top = cx.env().safe_area;
            let e = cx.element();
            cx.bind_layout(e, move || {
                crate::support::placed(0.0, 0.0, 10.0 + top.get().top, 10.0)
            });
            cx.bind_visual(e, crate::support::filled);
            crate::support::screen(cx, &[e])
        }
    });
    assert_eq!(
        first_quad_width(&app),
        58.0 * 2.75,
        "10 dp plus the 48 dp inset"
    );
}

#[test]
fn debug_prints_the_viewport_and_no_content() {
    let (app, _width) = width_app();
    let shown = format!("{app:?}");
    assert!(shown.starts_with("TestApp"), "{shown}");
    assert!(shown.contains("now_ns"), "{shown}");
    let config = format!("{:?}", TestAppConfig::default());
    assert!(
        config.contains("1080") && config.contains("2400"),
        "{config}"
    );
    assert!(config.contains("painter: false"), "{config}");
}

#[test]
fn test_app_takes_host_values() {
    use framebind_core::{AppFolders, HostValues, app_folders};

    let dir = std::env::temp_dir();
    let folders = AppFolders::new(dir.join("files"), dir.join("cache"), dir.join("no_backup"))
        .expect("absolute, short, no NUL");
    let seen = Rc::new(Cell::new(None));
    let out = Rc::clone(&seen);
    let app = TestApp::with_host_values(HostValues::new().with_folders(folders), move || {
        out.set(app_folders().map(|f| f.no_backup().to_path_buf()));
        move |cx: &mut BuildCx| cx.element()
    });
    assert_eq!(
        app.now_ns(),
        FRAME_NS,
        "the first frame is drawn, as `new` draws it"
    );
    assert_eq!(seen.take(), Some(dir.join("no_backup")));
}
