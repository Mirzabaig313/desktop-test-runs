//! The app, its configuration and environment, surfaces, insets, the foreground, power saving and
//! memory trims.

use super::*;
use framebind_core::testing::AppCounts;

#[test]
fn the_host_runs_any_root_view() {
    let config = AppConfig::new(|| button(|| "Only me".to_owned()));
    let (mut host, probe, _) = attached_with(config);
    draw(&mut host, &probe, 0);
    let tree = host.core.app.accessibility_tree();
    let labelled = |label: &str| tree.nodes.iter().any(|(_, n)| n.label() == Some(label));
    assert!(labelled("Only me"), "the app's own root is built");
    assert!(!labelled("Gallery"), "and not the gallery");
}

#[test]
fn idle_after_the_first_frame() {
    let (mut host, probe, _) = attached();
    let (wanted, drawn) = draw(&mut host, &probe, 0);
    assert!(!wanted, "nothing animates");
    assert_eq!(drawn.clear, default_theme(false).colors.background);
    assert!(drawn.glyphs > 0);
    assert!(!host.frame(FRAME_NS), "no change, no frame");
}

#[test]
fn config_change_relayouts() {
    let (mut host, probe, _) = attached();
    let (_, first) = draw(&mut host, &probe, 0);
    // The page padding is 16 dp.
    assert_eq!(first_card(&first, false)[0], 16.0 * DENSITY);

    assert!(host.config(2.0, 1.0, 0, false), "a new density");
    let (_, d) = draw(&mut host, &probe, 1);
    assert_eq!(first_card(&d, false)[0], 32.0);
    // The page's background is the clear colour, so there is no quad for it.
    assert_eq!(d.clear, default_theme(false).colors.background);
    assert!(filled(&d, default_theme(false).colors.background).is_empty());
    assert!(
        !d.quads
            .iter()
            .any(|(b, _)| *b == [0.0, 0.0, 1080.0, 2400.0])
    );

    assert!(host.config(2.0, 1.0, 0, true), "the system went dark");
    let (_, d) = draw(&mut host, &probe, 2);
    assert_eq!(d.clear, default_theme(true).colors.background);

    assert!(!host.config(2.0, 1.0, 0, true), "the same config again");
    assert!(!host.frame(3 * FRAME_NS));
    for bad in [f32::NAN, f32::INFINITY, 0.0, -2.0, 1e9] {
        assert!(!host.config(bad, 1.0, 0, true), "density {bad} is ignored");
    }
    assert!(!host.frame(4 * FRAME_NS));
}

#[test]
fn font_scale_relayouts_the_text() {
    let (mut host, probe, _) = attached();
    let (_, d) = draw(&mut host, &probe, 0);
    let before = first_card(&d, false);
    assert!(host.config(DENSITY, 2.0, 0, false), "a new font scale");
    let (_, d) = draw(&mut host, &probe, 1);
    let after = first_card(&d, false);
    assert_eq!(after[0], before[0], "the padding is not text");
    assert!(after[1] > before[1] + 20.0, "{before:?} {after:?}");
    assert!(after[3] > before[3] + 20.0, "{before:?} {after:?}");

    assert!(
        !host.config(DENSITY, 2.0, 0, false),
        "the same font scale again"
    );
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -1.0] {
        assert!(
            !host.config(DENSITY, bad, 0, false),
            "font scale {bad} is ignored"
        );
    }
    assert!(!host.frame(2 * FRAME_NS));
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (_, d) = draw(&mut host, &probe, 3);
    assert_eq!(first_card(&d, false), before);
}

#[test]
fn font_weight_adjustment_draws_the_text_heavier() {
    let (mut host, probe, log_lines) = attached();
    // The test font has no weight axis, so heavier text is emboldened and its bitmaps grow.
    let ink = |d: &Drawn| -> f32 { d.glyph_uvs.iter().map(|uv| uv[2] * uv[3]).sum() };
    let (_, d) = draw(&mut host, &probe, 0);
    let regular = ink(&d);
    assert!(regular > 0.0);
    assert!(host.config(DENSITY, 1.0, 300, false), "bold text on");
    let (_, d) = draw(&mut host, &probe, 1);
    let bold = ink(&d);
    assert!(bold > regular, "{regular} {bold}");
    assert!(!host.config(DENSITY, 1.0, 300, false), "the same again");
    assert!(!host.frame(2 * FRAME_NS));

    for good in [-999, -1, 1, 999, 300, 0] {
        assert!(host.config(DENSITY, 1.0, good, false), "{good}");
    }
    assert!(lines(&log_lines).iter().all(|l| !l.contains("FontWeight")));

    // `FONT_WEIGHT_ADJUSTMENT_UNDEFINED` (`Integer.MAX_VALUE`) and others that no weight can take.
    // The warning carries no value.
    let warned = || {
        lines(&log_lines)
            .iter()
            .filter(|l| l.contains("FontWeight"))
            .cloned()
            .collect::<Vec<_>>()
    };
    for (i, bad) in [i32::MAX, i32::MIN, 1000, -1000].into_iter().enumerate() {
        assert!(host.config(DENSITY, 1.0, 300, false), "bold again");
        assert!(host.config(DENSITY, 1.0, bad, false), "{bad}: back to 0");
        assert!(!host.config(DENSITY, 1.0, bad, false), "{bad}: still 0");
        assert_eq!(warned().len(), 2 * (i + 1), "{bad}");
    }
    assert!(
        warned()
            .iter()
            .all(|l| l == "warning=BadFontWeightAdjustment"),
        "{:?}",
        warned()
    );
    let (_, d) = draw(&mut host, &probe, 3);
    assert_eq!(ink(&d), regular, "drawn at the regular weight again");
}

#[test]
fn app_init_failure_is_logged_as_app_init() {
    let (log_lines, log) = recording_log();
    let log: Log = Arc::new(log);
    let failed: Option<()> = init_guarded(&log, || panic!("a view failed to build"));
    assert!(failed.is_none());
    assert_eq!(lines(&log_lines), ["render_error=AppInit"]);

    let (log_lines, errors) = recording_log();
    let errors: Log = Arc::new(errors);
    let (_, log) = recording_log();
    assert!(
        init_guarded(&errors, || Host::new(
            FontCollection::single(font()),
            Arc::new(log),
            gallery()
        ))
        .is_some()
    );
    assert!(lines(&log_lines).is_empty());
}

fn env_host() -> (Host, Probe, framebind_core::Env) {
    let (mut host, probe, _) = attached();
    let made: Rc<Cell<Option<framebind_core::Env>>> = Rc::default();
    let m = Rc::clone(&made);
    let painter = TextPainter::with_collection(FontCollection::single(font()));
    host.core.app = App::new(painter, || {
        let view = framebind_gallery::gallery();
        move |cx: &mut BuildCx| {
            m.set(Some(cx.env()));
            view.build(cx)
        }
    });
    host.core.apply_viewport();
    host.core.apply_insets();
    let env = made.get().expect("built");
    (host, probe, env)
}

/// The bar icons sit on the page, so the app's own theme choice counts too.
#[test]
fn the_page_background_decides_whether_the_bars_are_dark() {
    let (mut host, probe, env) = env_host();
    assert!(
        !host.page_dark(),
        "no frame yet: the system's setting (light)"
    );
    draw(&mut host, &probe, 0);
    assert!(!host.page_dark());
    host.core.app.update(|| env.dark_override.set(Some(true)));
    draw(&mut host, &probe, 1);
    assert!(
        host.page_dark(),
        "the app chose dark while the system is light"
    );
    assert!(host.config(DENSITY, 1.0, 0, true));
    host.core.app.update(|| env.dark_override.set(Some(false)));
    draw(&mut host, &probe, 2);
    assert!(
        !host.page_dark(),
        "the app chose light while the system is dark"
    );
}

#[test]
fn page_darkness_is_the_background_luma() {
    assert!(is_dark(framebind_core::Rgba(0x12, 0x12, 0x12, 255)));
    assert!(
        is_dark(framebind_core::Rgba(0, 0, 0x80, 255)),
        "a dark blue"
    );
    assert!(!is_dark(framebind_core::Rgba(255, 255, 255, 255)));
    assert!(!is_dark(framebind_core::Rgba(0xf5, 0xf5, 0xf5, 255)));
    assert!(
        !is_dark(framebind_core::Rgba(0, 0xc0, 0, 255)),
        "a bright green"
    );
}

/// `HostActivity` waits for the frame it handed over. Without a renderer there is nothing to wait
/// for.
#[test]
fn frame_numbers_go_on_across_surfaces() {
    let (mut host, _) = host();
    assert!(host.config(DENSITY, 1.0, 0, false));
    assert_eq!(host.presented_frames(), u64::MAX, "no renderer");
    let (fake, probe) = FakeBackend::new();
    host.attach(Box::new(fake), SIZE);
    draw(&mut host, &probe, 1);
    assert_eq!(host.submitted_frames(), 1);
    let (fake, probe) = FakeBackend::new();
    host.attach(Box::new(fake), SIZE);
    draw(&mut host, &probe, 2);
    assert_eq!(host.submitted_frames(), 2);
    host.detach();
    assert_eq!(host.presented_frames(), u64::MAX, "the renderer is gone");
}

#[test]
fn host_feeds_the_app_env() {
    let (mut host, probe, env) = env_host();
    assert!(host.config(DENSITY, 1.0, 0, true));
    assert!(
        host.core
            .app
            .update(|| env.system_dark.get_untracked() && env.dark.get_untracked()),
        "the system's dark setting reaches the env"
    );
    assert!(host.insets(0, 132, 0, 66));
    let area = host.core.app.update(|| env.safe_area.get_untracked());
    assert!((area.top - 48.0).abs() < 1e-3 && (area.bottom - 24.0).abs() < 1e-3);
    assert_eq!((area.start, area.end), (0.0, 0.0));

    assert!(
        host.core
            .app
            .update(|| env.frame_stats.with(String::is_empty))
    );
    // The system is dark here.
    let (opened, _) = open_lab_page(&mut host, &probe, 0);
    let _ticker = animate(&mut host);
    draw(&mut host, &probe, opened + 1);
    let stats = host.core.app.update(|| env.frame_stats.get_untracked());
    assert!(stats.starts_with("ui ") && stats.contains(" ms"), "{stats}");
    // No emoji was drawn yet.
    assert_eq!(
        host.core.app.update(|| env.color_emoji.get_untracked()),
        None
    );
}

#[test]
fn keyboard_inset_reaches_env_beside_the_insets() {
    let (mut host, _, env) = env_host();
    host.config(DENSITY, 1.0, 0, false);
    let read = |host: &mut Host| {
        host.core.app.update(|| {
            (
                env.keyboard_inset.get_untracked(),
                env.safe_area.get_untracked().bottom,
            )
        })
    };
    assert_eq!(read(&mut host), (0.0, 0.0), "no keyboard at start");
    // The larger bottom comes as an inset first, then the keyboard alone.
    assert!(host.insets(0, 132, 0, 825));
    assert!(host.keyboard_inset(759), "a change wants a frame");
    let (keyboard, bottom) = read(&mut host);
    assert!((keyboard - 276.0).abs() < 1e-3, "{keyboard}");
    assert!(
        (bottom - 300.0).abs() < 1e-3,
        "the safe area keeps it: {bottom}"
    );
    assert!(!host.keyboard_inset(759), "the same inset wants none");
    assert!(host.keyboard_inset(0), "the keyboard went");
    assert_eq!(read(&mut host).0, 0.0);
    assert!(!host.keyboard_inset(-40), "a negative inset is none");
    assert_eq!(read(&mut host).0, 0.0);
}

/// The JNI entry is built for Android only, so the names are compared as text.
const KEYBOARD_EXPORT: &str = include_str!("../../jni_exports/keyboard.rs");
const BRIDGE_KOTLIN: &str =
    include_str!("../../../../../android/host/src/main/java/dev/framebind/host/RustBridge.kt");

#[test]
fn the_bridge_declares_the_keyboard_export() {
    let export = "pub extern \"system\" fn Java_dev_framebind_host_RustBridge_nativeKeyboardInset<";
    assert_eq!(KEYBOARD_EXPORT.matches(export).count(), 1, "one export");
    assert!(
        KEYBOARD_EXPORT.contains("app.host.keyboard_inset(px)"),
        "it passes the inset to the host's check"
    );
    let declared = "@JvmStatic external fun nativeKeyboardInset(host: Long, px: Int): Boolean";
    assert_eq!(BRIDGE_KOTLIN.matches(declared).count(), 1, "{declared}");
}

#[test]
fn insets_keep_content_off_the_system_bars() {
    let (mut host, probe, _) = attached();
    let (_, d) = draw(&mut host, &probe, 0);
    let before = first_card(&d, false);
    assert!(host.insets(0, 132, 0, 66));
    assert!(!host.insets(0, 132, 0, 66), "unchanged");
    let (_, d) = draw(&mut host, &probe, 1);
    let after = first_card(&d, false);
    assert_eq!(after[0], before[0]);
    assert!(
        (after[1] - before[1] - 132.0).abs() < 0.01,
        "{before:?} {after:?}"
    );
    // The background under the bars is the clear colour.
    assert_eq!(d.clear, default_theme(false).colors.background);
    assert!(filled(&d, default_theme(false).colors.background).is_empty());
    assert!(
        !d.quads
            .iter()
            .any(|(b, _)| *b == [0.0, 0.0, 1080.0, 2400.0])
    );

    assert!(host.insets(-5, i32::MIN, 0, 0), "negative insets are 0");
    let (_, d) = draw(&mut host, &probe, 2);
    assert!((first_card(&d, false)[1] - before[1]).abs() < 0.01);
}

#[test]
fn no_surface_means_no_frames_and_no_queued_uploads() {
    let (mut host, _) = host();
    host.config(DENSITY, 1.0, 0, false);
    assert!(!host.frame(0));
    touch(&mut host, ACTION_DOWN, 0, 1.0, 1.0);
    assert!(
        !host.frame(FRAME_NS),
        "a press cannot draw without a surface"
    );
    touch(&mut host, ACTION_CANCEL, 0, 0.0, 0.0);
    let (fake, probe) = FakeBackend::new();
    host.attach(Box::new(fake), SIZE);
    let (_, d) = draw(&mut host, &probe, 2);
    let resizes = d
        .uploads
        .iter()
        .filter(|u| matches!(u, TextureUpload::Resize(_)))
        .count();
    assert_eq!(d.uploads[0], TextureUpload::Resize(1024));
    let rest = &d.uploads[1..];
    assert!(!rest.is_empty(), "the first frame's glyphs");
    // The new texture is zero, so an atlas without a glyph is not copied.
    let is_glyph = |upload: &TextureUpload| matches!(upload, TextureUpload::Region { w, h, .. } if *w < 256 && *h < 256);
    assert!(rest.iter().all(is_glyph), "{rest:?}");
    assert_eq!(resizes, 1);
}

#[test]
fn a_new_surface_redraws_everything_and_gets_every_glyph() {
    let (mut host, first, _) = attached();
    let (_, before) = draw(&mut host, &first, 0);
    host.detach();
    assert!(first.was_dropped.load(std::sync::atomic::Ordering::SeqCst));
    let (fake, second) = FakeBackend::new();
    host.attach(Box::new(fake), SIZE);
    // Nothing changed in the UI, but the new surface is blank.
    let (_, d) = draw(&mut host, &second, 1);
    assert_eq!(d.quads, before.quads);
    assert_eq!(d.glyph_uvs, before.glyph_uvs);
    assert_eq!(d.uploads[0], TextureUpload::Resize(1024));
    let TextureUpload::Region {
        x: 0,
        y: 0,
        w: 1024,
        h: rows,
        ..
    } = d.uploads[1]
    else {
        panic!("the kept glyphs come in one region: {:?}", d.uploads[1]);
    };
    let bottoms = d.glyph_uvs.iter().map(|uv| uv[1] + uv[3]);
    let lowest = bottoms.fold(0.0, f32::max);
    assert!(
        lowest <= rows as f32 && rows < 1024,
        "{rows} rows hold glyphs down to {lowest}"
    );
}

#[test]
fn resize_forwards_only_changes_and_relayouts() {
    let (mut host, probe, _) = attached();
    let other = Size { w: 2400, h: 1080 };
    host.resize(SIZE);
    host.resize(other);
    let (_, d) = draw(&mut host, &probe, 0);
    // The page's padding is 16 dp.
    assert_eq!(first_card(&d, false)[2], 2400.0 - 2.0 * 16.0 * DENSITY);
    // The scroll view reaches down to the tab bar, 80 dp above the bottom of the 392.7 dp high
    // surface.
    let tree = host.core.app.accessibility_tree();
    let id = scroller(&tree);
    let b = tree
        .nodes
        .iter()
        .find(|(i, _)| *i == id)
        .and_then(|(_, n)| n.bounds())
        .expect("the scroll view has bounds");
    let (w, h) = (
        2400.0 / f64::from(DENSITY),
        1080.0 / f64::from(DENSITY) - 80.0,
    );
    assert!((b.x1 - w).abs() < 0.01, "{b:?}");
    assert!((b.y1 - h).abs() < 0.01, "to the tab bar: {b:?}");
    host.detach();
    assert_eq!(*probe.resizes.lock().expect("resizes lock"), [other]);
}

#[test]
fn foreground_reaches_the_app() {
    let (mut host, _) = host();
    let seen: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let s = Rc::clone(&seen);
    let painter = TextPainter::with_collection(FontCollection::single(font()));
    host.core.app = App::new(painter, move || {
        move |cx: &mut BuildCx| {
            s.set(Some(cx.env().foreground));
            framebind_widgets::spacer().build(cx)
        }
    });
    let foreground = seen.get().expect("built");
    assert!(host.core.app.update(|| foreground.get_untracked()));
    host.foreground(false);
    assert!(!host.core.app.update(|| foreground.get_untracked()));
    host.foreground(true);
    assert!(host.core.app.update(|| foreground.get_untracked()));
}

/// A step takes 31.25 ms, and 62.5 ms while saving power.
#[test]
fn power_saving_change_redraws_readers_in_a_frame() {
    use framebind_core::{Dimension, LayoutStyle, Rgba, Visual};
    const CALM: Rgba = Rgba(10, 200, 10, 255);
    const BUSY: Rgba = Rgba(200, 10, 10, 255);
    let config = AppConfig::new(|| {
        |cx: &mut BuildCx| {
            let saving = cx.env().power_saving;
            let e = cx.element();
            cx.bind_layout(e, || LayoutStyle {
                width: Dimension::Dp(50.0),
                height: Dimension::Dp(50.0),
                ..LayoutStyle::default()
            });
            cx.bind_visual(e, move || {
                Visual::default().background(if saving.get() { CALM } else { BUSY })
            });
            e
        }
    });
    let (mut host, _) = host_with(config);
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (fake, probe) = FakeBackend::new();
    host.attach(Box::new(fake), SIZE);
    // The root's background is the clear colour, not a quad.
    let (_, d) = draw(&mut host, &probe, 0);
    assert_eq!(d.clear, BUSY);
    assert!(host.power_saving(true), "a change wants a frame");
    let (_, d) = draw(&mut host, &probe, 1);
    assert_eq!(d.clear, CALM, "redrawn in it");
    assert!(!host.power_saving(true), "the same value wants none");
    assert!(host.power_saving(false));
    let (_, d) = draw(&mut host, &probe, 2);
    assert_eq!(d.clear, BUSY);
}

#[test]
fn power_saving_reaches_app_and_slows_sweep() {
    let seen: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let s = Rc::clone(&seen);
    let config = AppConfig::new(move || {
        let s = Rc::clone(&s);
        move |cx: &mut BuildCx| {
            s.set(Some(cx.env().power_saving));
            framebind_widgets::progress_bar(|| None).build(cx)
        }
    });
    let (mut host, _) = host_with(config);
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (fake, probe) = FakeBackend::new();
    host.attach(Box::new(fake), SIZE);
    let saving = seen.get().expect("built");
    assert!(
        !host.core.app.update(|| saving.get_untracked()),
        "false at start"
    );
    let mut now = 0;
    let mut gaps = |host: &mut Host, n: usize| -> Vec<i64> {
        let mut times = Vec::new();
        for _ in 0..n {
            now = host
                .next_deadline_ns()
                .unwrap_or(now + FRAME_NS)
                .max(now + 1);
            host.frame(now);
            probe.drawn.recv_timeout(WAIT).expect("a step");
            times.push(now);
        }
        times.windows(2).map(|p| p[1] - p[0]).collect()
    };
    let near = |gaps: &[i64], step: i64| gaps.iter().all(|g| (g - step).abs() < 1_000_000);
    let normal = gaps(&mut host, 6);
    assert!(near(&normal[1..], 31_250_000), "{normal:?}");
    host.power_saving(true);
    assert!(host.core.app.update(|| saving.get_untracked()));
    let slow = gaps(&mut host, 6);
    assert!(near(&slow[1..], 62_500_000), "from the next step: {slow:?}");
    host.power_saving(false);
    assert!(!host.core.app.update(|| saving.get_untracked()));
    let back = gaps(&mut host, 6);
    assert!(near(&back[1..], 31_250_000), "{back:?}");
}

#[test]
fn reduce_motion_reaches_env_and_wants_a_frame() {
    let seen: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let s = Rc::clone(&seen);
    let config = AppConfig::new(move || {
        let s = Rc::clone(&s);
        move |cx: &mut BuildCx| {
            s.set(Some(cx.env().reduce_motion));
            cx.element()
        }
    });
    let (mut host, _) = host_with(config);
    let reduce = seen.get().expect("built");
    assert!(
        !host.core.app.update(|| reduce.get_untracked()),
        "false at start"
    );
    assert!(!host.reduce_motion(false), "the start value wants none");
    assert!(host.reduce_motion(true), "a change wants a frame");
    assert!(host.core.app.update(|| reduce.get_untracked()));
    assert!(!host.reduce_motion(true), "the same value wants none");
    assert!(host.reduce_motion(false));
    assert!(!host.core.app.update(|| reduce.get_untracked()));
}

/// Recycled scenes hold the glyphs of earlier frames, so the next two frames are built in new ones.
#[test]
fn trim_memory_drops_the_recycled_scenes() {
    let (mut host, probe, _) = recycling_with(gallery());
    let _ticker = animate(&mut host);
    let steady: Vec<bool> = (0..5).map(|n| draw(&mut host, &probe, n).1.grew).collect();
    assert_eq!(steady[2..], [false; 3], "steady frames reuse");
    assert!(host.trim_memory(TRIM_MEMORY_RUNNING_LOW));
    let grew: Vec<bool> = (5..9).map(|n| draw(&mut host, &probe, n).1.grew).collect();
    assert_eq!(grew, [true, true, false, false]);
}

#[test]
fn app_warnings_are_logged_as_kinds_and_counts() {
    let (mut host, _probe, log_lines) = attached();
    host.core.app.update(|| {
        framebind_core::warn("ListRowsCut", 3);
        framebind_core::warn("Other", 1);
    });
    host.frame(0);
    let logged: Vec<String> = lines(&log_lines)
        .into_iter()
        .filter(|l| l.starts_with("warning="))
        .collect();
    assert_eq!(logged, ["warning=ListRowsCut count=3", "warning=Other"]);
    // Drained, so it is not logged again.
    host.frame(FRAME_NS);
    let again = lines(&log_lines)
        .into_iter()
        .filter(|l| l.starts_with("warning="))
        .count();
    assert_eq!(again, 2);
}

#[test]
fn only_memory_pressure_clears_the_text_caches() {
    let (mut host, probe, _) = attached();
    draw(&mut host, &probe, 0);
    assert!(!host.frame(FRAME_NS), "settled");
    let measured = AppCounts::of(&host.core.app).measure_calls;
    assert!(
        !host.trim_memory(TRIM_MEMORY_UI_HIDDEN),
        "only left the screen"
    );
    assert!(!host.frame(2 * FRAME_NS));
    assert_eq!(AppCounts::of(&host.core.app).measure_calls, measured);
    for (n, level) in [TRIM_MEMORY_RUNNING_LOW, TRIM_MEMORY_BACKGROUND, 80]
        .into_iter()
        .enumerate()
    {
        let measured = AppCounts::of(&host.core.app).measure_calls;
        assert!(host.trim_memory(level), "level {level} wants a frame");
        let (_, d) = draw(&mut host, &probe, 3 + n as i64);
        assert!(d.glyphs > 0, "the text still shows");
        assert!(
            AppCounts::of(&host.core.app).measure_calls > measured,
            "level {level}: laid out again"
        );
    }
}

/// The backend learns the atlas's size only from the upload stream. Without the resize it would
/// drop every region and draw no text.
#[test]
fn a_trim_before_the_first_frame_keeps_the_atlas_size() {
    let (mut host, probe, _) = attached();
    assert!(host.trim_memory(TRIM_MEMORY_BACKGROUND));
    let (_, d) = draw(&mut host, &probe, 0);
    assert!(
        matches!(d.uploads.first(), Some(TextureUpload::Resize(_))),
        "the resize comes first"
    );
    assert!(d.glyphs > 0);
}

#[test]
fn an_app_init_panic_whose_payload_panics_on_drop_is_logged_and_returns_none() {
    let (log_lines, log) = recording_log();
    let log: Log = Arc::new(log);
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        init_guarded(&log, || -> () {
            std::panic::panic_any(crate::test_support::Bomb::new())
        })
    }));
    assert_eq!(ran.ok(), Some(None), "no unwind out of the guard");
    assert_eq!(lines(&log_lines), ["render_error=AppInit"]);
}
