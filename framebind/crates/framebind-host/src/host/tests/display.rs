//! What the platform tells the core about how the app is used and shown: the control density,
//! Reduce Transparency, Increase Contrast and the active window reach `Env` and want a frame only on a
//! change, and the page colour the platform shows before the first frame.

use super::*;
use crate::app_config::CaptureHiding;
use crate::testing::Call;
use framebind_core::{Density, Rgba};
use framebind_widgets::{DEFAULT_LOOK, Look, LookInput, Theme, set_look};

/// The `Env` signals the settings write, kept from the app's root.
#[derive(Clone, Copy)]
struct Seen {
    density: Signal<Density>,
    reduce_transparency: Signal<bool>,
    increase_contrast: Signal<bool>,
    window_active: Signal<bool>,
    window_focused: Signal<bool>,
}

/// A host whose root keeps the signals of `Env` that the settings write.
fn settings_host() -> (TestHost, Seen) {
    let seen: Rc<Cell<Option<Seen>>> = Rc::default();
    let kept = Rc::clone(&seen);
    let config = AppConfig::new(move || {
        let kept = Rc::clone(&kept);
        move |cx: &mut BuildCx| {
            let env = cx.env();
            kept.set(Some(Seen {
                density: env.density,
                reduce_transparency: env.reduce_transparency,
                increase_contrast: env.increase_contrast,
                window_active: env.window_active,
                window_focused: env.window_focused,
            }));
            cx.element()
        }
    });
    let (host, _) = host_with(config);
    (host, seen.get().expect("the root was built"))
}

fn read<T: Clone + 'static>(host: &mut TestHost, signal: Signal<T>) -> T {
    host.core.app.update(|| signal.get_untracked())
}

#[test]
fn control_density_reaches_env_once() {
    let (mut host, seen) = settings_host();
    assert_eq!(read(&mut host, seen.density), Density::Touch, "the start");
    assert!(
        !host.core.control_density(Density::Touch),
        "the start value is no change"
    );
    assert!(host.core.control_density(Density::Compact));
    assert_eq!(read(&mut host, seen.density), Density::Compact);
    assert!(
        !host.core.control_density(Density::Compact),
        "the same density again is no change"
    );
    assert!(host.core.control_density(Density::Touch));
    assert_eq!(read(&mut host, seen.density), Density::Touch);
}

#[test]
fn equal_display_setting_wants_no_frame() {
    let (mut host, seen) = settings_host();
    assert!(!host.core.reduce_transparency(false), "the start value");
    assert!(
        host.core.reduce_transparency(true),
        "a change wants a frame"
    );
    assert!(read(&mut host, seen.reduce_transparency));
    assert!(!host.core.reduce_transparency(true), "the same again");
    assert!(host.core.reduce_transparency(false));
    assert!(!read(&mut host, seen.reduce_transparency));

    assert!(!host.core.increase_contrast(false), "the start value");
    assert!(host.core.increase_contrast(true), "a change wants a frame");
    assert!(read(&mut host, seen.increase_contrast));
    assert!(!host.core.increase_contrast(true), "the same again");
    assert!(host.core.increase_contrast(false));
    assert!(!read(&mut host, seen.increase_contrast));
    assert!(
        !read(&mut host, seen.reduce_transparency),
        "each setting is its own"
    );
}

#[test]
fn window_active_reaches_env_once() {
    let (mut host, seen) = settings_host();
    assert!(read(&mut host, seen.window_active), "true at the start");
    assert!(!host.core.window_active(true), "the start value");
    assert!(host.core.window_active(false), "a change wants a frame");
    assert!(!read(&mut host, seen.window_active));
    assert!(!host.core.window_active(false), "the same again");
    assert!(host.core.window_active(true));
    assert!(read(&mut host, seen.window_active));
}

#[test]
fn window_focused_reaches_env_once_and_alone() {
    let (mut host, seen) = settings_host();
    assert!(read(&mut host, seen.window_focused), "true at the start");
    assert!(!host.core.window_focused(true), "the start value");
    assert!(host.core.window_focused(false), "a change wants a frame");
    assert!(!read(&mut host, seen.window_focused));
    assert!(
        read(&mut host, seen.window_active),
        "a window behind a sheet is still the active one"
    );
    assert!(!host.core.window_focused(false), "the same again");
    assert!(host.core.window_focused(true));
    assert!(read(&mut host, seen.window_focused));
}

const ACTIVE_PAGE: Rgba = Rgba(10, 200, 10, 255);
const INACTIVE_PAGE: Rgba = Rgba(200, 10, 10, 255);

/// A root whose background, the frame's clear colour, names `Env::window_active`.
fn window_page() -> AppConfig {
    AppConfig::new(|| {
        |cx: &mut BuildCx| {
            let env = cx.env();
            let e = cx.element();
            cx.bind_visual(e, move || {
                let page = if env.window_active.get() {
                    ACTIVE_PAGE
                } else {
                    INACTIVE_PAGE
                };
                framebind_core::Visual::default().background(page)
            });
            e
        }
    })
}

#[test]
fn window_active_is_kept_over_a_lost_surface() {
    let (mut host, probe, _) = attached_with(window_page());
    let mut frame = 0;
    let mut page = |host: &mut TestHost, probe: &Probe| {
        frame += 1;
        draw(host, probe, frame).1.clear
    };
    assert_eq!(page(&mut host, &probe), ACTIVE_PAGE);
    assert!(host.core.window_active(false));
    assert_eq!(page(&mut host, &probe), INACTIVE_PAGE, "redrawn in a frame");

    host.detach();
    let (fake, probe) = FakeBackend::new();
    host.attach(Box::new(fake), SIZE);
    assert_eq!(
        page(&mut host, &probe),
        INACTIVE_PAGE,
        "on the new surface too"
    );
    assert!(!host.core.window_active(false), "still what was sent");
}

/// The end of a session's glass is the backend's (`framebind-render`, `glass/session`). All that a
/// backend hears of the signal is the next scene.
#[test]
fn window_active_reaches_the_backend_only_as_a_scene() {
    let (mut host, probe, _) = attached_with(window_page());
    let take_calls = || std::mem::take(&mut *probe.calls.lock().expect("calls lock"));
    draw(&mut host, &probe, 0);
    take_calls();
    for (n, (active, clear)) in [(false, INACTIVE_PAGE), (true, ACTIVE_PAGE)]
        .into_iter()
        .enumerate()
    {
        host.core.window_active(active);
        draw(&mut host, &probe, n as i64 + 1);
        assert_eq!(take_calls(), [Call::Draw { clear, uploads: 0 }]);
    }
}

/// The page colours of this test's `AppConfig::with_page_colors`: unequal channels, so a swapped
/// byte or a swapped theme shows.
fn recorded_page(dark: bool, _density: Density) -> Rgba {
    if dark {
        Rgba(9, 18, 27, 255)
    } else {
        Rgba(201, 202, 203, 255)
    }
}

#[test]
fn page_color_before_a_frame_is_the_apps() {
    let config = gallery().with_page_colors(recorded_page);
    let (host, _) = host_with(config);
    assert_eq!(
        host.core.page_color(false),
        recorded_page(false, Density::Touch)
    );
    assert_eq!(
        host.core.page_color(true),
        recorded_page(true, Density::Touch)
    );
}

#[test]
fn page_color_defaults_to_white_and_black() {
    let (host, _) = host_with(gallery());
    assert_eq!(host.core.page_color(false), Rgba(255, 255, 255, 255));
    assert_eq!(host.core.page_color(true), Rgba(0, 0, 0, 255));
}

#[test]
fn page_color_follows_the_installed_look() {
    let config = gallery().with_page_colors(recorded_page);
    let (mut host, probe, _) = attached_with(config);
    let (_, drawn) = draw(&mut host, &probe, 0);
    assert_eq!(drawn.clear, default_theme(false).colors.background);
    assert_eq!(
        host.core.page_color(false),
        default_theme(false).colors.background,
        "the page that was drawn, not the app's choice for a page before one"
    );
    assert_eq!(
        host.core.page_color(true),
        recorded_page(true, Density::Touch),
        "the other theme has no page drawn, so the app's choice"
    );

    host.core.app.update(|| set_look(DENSITY_LOOK));
    draw(&mut host, &probe, 1);
    let other = density_look_page(false, Density::Touch);
    assert_ne!(
        other,
        default_theme(false).colors.background,
        "the other look's page differs"
    );
    assert_eq!(host.core.page_color(false), other, "the look that was set");
}

/// A look whose page differs between `Touch` and `Compact`, as Glass's does: the colours of the
/// two densities are unequal in both themes.
fn density_page(input: LookInput, mut theme: Theme) -> Theme {
    theme.colors.background = match (input.density, input.dark) {
        (Density::Compact, false) => Rgba(236, 236, 236, 255),
        (Density::Compact, true) => Rgba(30, 30, 30, 255),
        (_, false) => Rgba(242, 242, 247, 255),
        (_, true) => Rgba(0, 0, 0, 255),
    };
    theme
}

const DENSITY_LOOK: Look = DEFAULT_LOOK.with_adjust(density_page);

fn density_look_page(dark: bool, density: Density) -> Rgba {
    DENSITY_LOOK
        .theme(LookInput::new(dark, density))
        .colors
        .background
}

#[test]
fn page_color_before_a_frame_matches_the_first_frame() {
    let config = AppConfig::new(|| {
        framebind_gallery::gallery_with_looks(
            DENSITY_LOOK,
            DENSITY_LOOK,
            framebind_gallery::Layout::Soft,
        )
    })
    .with_page_colors(density_look_page);
    let (mut host, _) = host_with(config);
    assert!(host.core.control_density(Density::Compact));
    let before = host.core.page_color(false);
    assert_eq!(
        before,
        Rgba(236, 236, 236, 255),
        "the Mac's page, not the phone's"
    );
    assert_eq!(host.core.page_color(true), Rgba(30, 30, 30, 255));
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (fake, probe) = FakeBackend::new();
    host.attach(Box::new(fake), SIZE);
    let (_, drawn) = draw(&mut host, &probe, 0);
    assert_eq!(
        drawn.clear, before,
        "the first frame draws the colour the layer showed"
    );
}

/// A host of an app that chose `hiding`, or nothing, told of a capture: what `Env` then says of the
/// capture and of the secrets, and what a shell is told that the app hides.
fn told_of_a_capture(hiding: Option<CaptureHiding>) -> (bool, bool, CaptureHiding) {
    let seen: Rc<Cell<Option<[Signal<bool>; 2]>>> = Rc::default();
    let kept = Rc::clone(&seen);
    let config = AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            let env = cx.env();
            kept.set(Some([env.screen_captured, env.secrets_hidden]));
            cx.element()
        }
    });
    let config = match hiding {
        Some(hiding) => config.hide_in_capture(hiding),
        None => config,
    };
    let (mut host, _) = host_with(config);
    let [captured, hidden] = seen.get().expect("the root was built");
    assert!(!host.core.screen_captured(false), "the start value");
    assert!(host.core.screen_captured(true), "a change wants a frame");
    assert!(!host.core.screen_captured(true), "the same again");
    let told = (
        read(&mut host, captured),
        read(&mut host, hidden),
        host.core.capture_hiding(),
    );
    assert!(host.core.screen_captured(false));
    assert!(!read(&mut host, captured) && !read(&mut host, hidden));
    told
}

#[test]
fn a_capture_hides_what_the_app_chose() {
    let default = (true, true, CaptureHiding::Secrets);
    assert_eq!(told_of_a_capture(None), default);
    for (hiding, told) in [
        (CaptureHiding::Secrets, (true, true, CaptureHiding::Secrets)),
        (CaptureHiding::App, (true, true, CaptureHiding::App)),
        (
            CaptureHiding::Nothing,
            (true, false, CaptureHiding::Nothing),
        ),
    ] {
        assert_eq!(told_of_a_capture(Some(hiding)), told, "{hiding:?}");
    }
}

/// The glyphs of each frame handed over since `seen` frames were.
fn glyphs_since(host: &TestHost, probe: &Probe, seen: &mut u64) -> Vec<usize> {
    let handed = host.submitted_frames();
    let new = handed - std::mem::replace(seen, handed);
    let drawn = |_| probe.drawn.recv_timeout(WAIT).expect("a frame").glyphs;
    (0..new).map(drawn).collect()
}

/// The frame that was to hide the secret is lost to a panic: an empty page is drawn in its place at once,
/// and the app's own page once it can be. An app that hides nothing keeps the page it had.
#[test]
fn a_lost_frame_as_a_capture_starts_leaves_no_secret() {
    for (hiding, blank) in [
        (CaptureHiding::Secrets, vec![0]),
        (CaptureHiding::App, vec![0]),
        (CaptureHiding::Nothing, vec![]),
    ] {
        let config = AppConfig::new(|| {
            |cx: &mut BuildCx| {
                let code = framebind_widgets::text("4711").build(cx);
                cx.mark_secret(code);
                code
            }
        });
        let (mut host, probe, _) = attached_with(config.hide_in_capture(hiding));
        let mut seen = 0;
        host.frame(0);
        assert_eq!(glyphs_since(&host, &probe, &mut seen), [4]);
        host.core.screen_captured(true);
        for n in 1..3 {
            host.core.app.update(|| {
                framebind_core::after(0, || panic!("the app's mistake"));
            });
            let framed =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| host.frame(n * FRAME_NS)));
            assert!(framed.is_err(), "the panic goes on");
            let expected = if n == 1 { blank.clone() } else { vec![] };
            assert_eq!(
                glyphs_since(&host, &probe, &mut seen),
                expected,
                "{hiding:?}: frame {n}"
            );
        }
        host.core.app.repaint_all();
        host.frame(3 * FRAME_NS);
        let shown = if blank.is_empty() { 4 } else { 0 };
        let page = glyphs_since(&host, &probe, &mut seen);
        assert_eq!(page, [shown], "{hiding:?}: the app's page");
    }
}
