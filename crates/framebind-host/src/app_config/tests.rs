//! The host's start-up check of the app's allocator choice (`check_zero_on_free`).

use std::cell::RefCell;

use super::{AppConfig, StartRefusal, ZERO_ON_FREE_OFF_LINE, ZeroOnFreeChoice, check_zero_on_free};

fn config(choice: ZeroOnFreeChoice) -> AppConfig {
    AppConfig::new(framebind_gallery::gallery).__declared_by_app(choice)
}

/// Runs the check, returning its outcome and every line it wrote to the info log.
fn checked(config: AppConfig) -> (Result<ZeroOnFreeChoice, StartRefusal>, Vec<String>) {
    let lines = RefCell::new(Vec::new());
    let info = |line: &str| lines.borrow_mut().push(line.to_owned());
    let outcome = check_zero_on_free(config, &info).map(|config| config.zero_on_free());
    (outcome, lines.into_inner())
}

#[test]
fn zeroing_on_starts_and_logs_nothing() {
    let (outcome, lines) = checked(config(ZeroOnFreeChoice::On));
    assert_eq!(outcome, Ok(ZeroOnFreeChoice::On));
    assert!(lines.is_empty(), "{lines:?}");
}

#[test]
fn zeroing_off_starts_and_logs_one_fixed_line() {
    let (outcome, lines) = checked(config(ZeroOnFreeChoice::Off));
    assert_eq!(outcome, Ok(ZeroOnFreeChoice::Off));
    assert_eq!(lines, [ZERO_ON_FREE_OFF_LINE]);
    assert_eq!(ZERO_ON_FREE_OFF_LINE, "zero_on_free=off");
}

#[test]
fn a_config_not_declared_by_app_is_refused() {
    let (outcome, lines) = checked(AppConfig::new(framebind_gallery::gallery));
    assert_eq!(outcome, Err(StartRefusal::NotDeclaredByApp));
    assert!(lines.is_empty(), "{lines:?}");
    assert_eq!(
        StartRefusal::NotDeclaredByApp.log_line(),
        "render_error=AppNotDeclared"
    );
}

mod declared {
    use std::sync::Arc;

    use super::super::{
        AppConfig, CLOSED_EXIT_CODE, START_REFUSED_EXIT_CODE, UNSUPPORTED_PLATFORM_EXIT_CODE,
        ZeroOnFreeChoice, declared_config, start_declared_app, write_line_to,
    };
    use crate::host::Log;
    use crate::testing::{lines, recording_log};

    fn plain() -> AppConfig {
        AppConfig::new(framebind_gallery::gallery)
    }

    fn panicking() -> AppConfig {
        panic!("the app's config panics")
    }

    /// The choice of the config `declared_config` returns, and its info and error lines.
    fn declared(
        config: fn() -> AppConfig,
        choice: ZeroOnFreeChoice,
    ) -> (Option<ZeroOnFreeChoice>, Vec<String>, Vec<String>) {
        let (info_lines, info) = recording_log();
        let (error_lines, errors) = recording_log();
        let errors: Log = Arc::new(errors);
        let outcome = declared_config(config, choice, &info, &errors).map(|c| c.zero_on_free());
        (outcome, lines(&info_lines), lines(&error_lines))
    }

    #[test]
    fn the_app_line_choice_reaches_the_config() {
        assert_eq!(
            declared(plain, ZeroOnFreeChoice::On),
            (Some(ZeroOnFreeChoice::On), vec![], vec![])
        );
        let off = declared(plain, ZeroOnFreeChoice::Off);
        assert_eq!(off.0, Some(ZeroOnFreeChoice::Off));
        assert_eq!(off.1, ["zero_on_free=off"]);
    }

    #[test]
    fn an_undeclared_choice_is_refused_with_its_line() {
        let (outcome, info, errors) = declared(plain, ZeroOnFreeChoice::NotDeclared);
        assert_eq!(outcome, None);
        assert!(info.is_empty(), "{info:?}");
        assert_eq!(errors, ["render_error=AppNotDeclared"]);
    }

    #[test]
    fn a_panicking_config_is_refused_as_app_init() {
        let (outcome, _, errors) = declared(panicking, ZeroOnFreeChoice::On);
        assert_eq!(outcome, None);
        assert_eq!(errors, ["render_error=AppInit"]);
    }

    #[test]
    fn the_exit_codes_are_fixed_and_distinct() {
        assert_eq!(
            [
                CLOSED_EXIT_CODE,
                START_REFUSED_EXIT_CODE,
                UNSUPPORTED_PLATFORM_EXIT_CODE
            ],
            [0, 2, 5]
        );
    }

    /// The code [`event_loop`] returns, which no start-up step returns.
    const LOOP_CODE: i32 = 7;

    /// A stand-in event loop: it writes the choice of the config it got and returns its code.
    fn event_loop(config: AppConfig, errors: &Log) -> i32 {
        errors(match config.zero_on_free() {
            ZeroOnFreeChoice::On => "loop=on",
            ZeroOnFreeChoice::Off => "loop=off",
            ZeroOnFreeChoice::NotDeclared => "loop=not_declared",
        });
        LOOP_CODE
    }

    /// The code `start_declared_app` returns, and its info and error lines.
    fn started(
        config: fn() -> AppConfig,
        choice: ZeroOnFreeChoice,
    ) -> (i32, Vec<String>, Vec<String>) {
        let (info_lines, info) = recording_log();
        let (error_lines, errors) = recording_log();
        let errors: Log = Arc::new(errors);
        let code = start_declared_app(config, choice, &info, &errors, event_loop);
        (code, lines(&info_lines), lines(&error_lines))
    }

    #[test]
    fn a_refused_start_never_runs_the_event_loop() {
        assert_eq!(
            started(plain, ZeroOnFreeChoice::NotDeclared),
            (
                START_REFUSED_EXIT_CODE,
                vec![],
                vec!["render_error=AppNotDeclared".to_owned()]
            )
        );
        assert_eq!(
            started(panicking, ZeroOnFreeChoice::On),
            (
                START_REFUSED_EXIT_CODE,
                vec![],
                vec!["render_error=AppInit".to_owned()]
            )
        );
    }

    #[test]
    fn a_declared_start_returns_the_event_loop_code() {
        assert_eq!(
            started(plain, ZeroOnFreeChoice::On),
            (LOOP_CODE, vec![], vec!["loop=on".to_owned()])
        );
        assert_eq!(
            started(plain, ZeroOnFreeChoice::Off),
            (
                LOOP_CODE,
                vec!["zero_on_free=off".to_owned()],
                vec!["loop=off".to_owned()]
            )
        );
    }

    #[test]
    fn a_log_line_ends_with_one_line_break() {
        let mut out = Vec::new();
        write_line_to(&mut out, b"render_error=AppInit");
        write_line_to(&mut out, b"panic_at=mod.rs:1");
        assert_eq!(out, b"render_error=AppInit\npanic_at=mod.rs:1\n");
    }
}

mod lab_root {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use framebind_core::FlingCurve;
    use framebind_render::renderer_config::RendererConfig;
    use framebind_text::FontCollection;
    use framebind_widgets::spacer;

    use super::super::{AppConfig, CaptureHiding, LabScreen};
    use crate::host::HostCore as Host;
    use crate::test_support::font;
    use crate::testing::recording_log;

    type Events = Rc<RefCell<Vec<String>>>;

    const COUNT_ONE: &str = "warning=RendererProp count=1";

    /// A config whose normal root and, when `with_lab_root`, lab root note which one ran.
    fn config(with_lab_root: bool) -> (AppConfig, Events) {
        let events = Events::default();
        let normal = Rc::clone(&events);
        let config = AppConfig::new(move || {
            normal.borrow_mut().push("normal".to_owned());
            spacer()
        })
        .with_renderer(RendererConfig::new().with_lab_override(true));
        if !with_lab_root {
            return (config, events);
        }
        let lab = Rc::clone(&events);
        let config = config.with_lab_root(move |screen| {
            lab.borrow_mut().push(format!("lab {screen:?}"));
            spacer()
        });
        (config, events)
    }

    /// Starts a host on `config`, which runs the root it chose.
    pub(super) fn start(config: AppConfig) {
        let (_, log) = recording_log();
        drop(Host::new(
            FontCollection::single(font()),
            Arc::new(log),
            config,
        ));
    }

    /// `config` with the lab property `value`, and the lines it wrote to the log.
    fn applied(config: AppConfig, value: &[u8]) -> (AppConfig, Vec<String>) {
        let lines = RefCell::new(Vec::new());
        let info = |line: &str| lines.borrow_mut().push(line.to_owned());
        (config.apply_lab_property(value, &info), lines.into_inner())
    }

    #[test]
    fn a_screen_with_a_lab_root_builds_it() {
        let (config, events) = config(true);
        let (config, refused) = config.open_screen(Some(LabScreen::SmallChangeAtRest));
        assert_eq!(refused, 0);
        assert!(events.borrow().is_empty(), "nothing runs before the start");
        start(config);
        assert_eq!(*events.borrow(), ["lab SmallChangeAtRest"]);
    }

    #[test]
    fn no_lab_root_builds_the_normal_root() {
        let (config, events) = config(false);
        let (config, refused) = config.open_screen(Some(LabScreen::SmallChangeAtRest));
        assert_eq!(refused, 1);
        start(config);
        assert_eq!(*events.borrow(), ["normal"]);
    }

    #[test]
    fn no_screen_builds_the_normal_root() {
        let (config, events) = config(true);
        let (config, refused) = config.open_screen(None);
        assert_eq!(refused, 0);
        start(config);
        assert_eq!(*events.borrow(), ["normal"]);
    }

    #[test]
    fn the_property_opens_the_lab_root() {
        let (config, events) = config(true);
        let (config, lines) = applied(config, b"open=s6");
        assert!(lines.is_empty(), "{lines:?}");
        start(config);
        assert_eq!(*events.borrow(), ["lab SmallChangeAtRest"]);
    }

    /// What [`AppConfig::apply_lab_start`] made of `value`: the config and the screen it opens,
    /// or `None` for a refused value.
    fn started(config: AppConfig, value: &[u8]) -> (AppConfig, Option<Option<LabScreen>>) {
        let (config, started) = config.apply_lab_start(value);
        (config, started.map(|started| started.screen))
    }

    #[test]
    fn lab_start_opens_page_with_report_off() {
        let (config, events) = config(true);
        let config = {
            let renderer = config.renderer().with_frame_report(true);
            config.with_renderer(renderer)
        };
        let (config, screen) = started(config, b"report=0,open=list");
        assert_eq!(screen, Some(Some(LabScreen::List)));
        assert!(!config.renderer().wants_frame_report());
        start(config);
        assert_eq!(*events.borrow(), ["lab List"]);
    }

    /// Only a lab start says that a recording shows the app: without the value, and in an app that does
    /// not allow the lab, the app's own choice holds.
    #[test]
    fn lab_start_shows_the_app_in_a_capture() {
        let hides = |config: AppConfig, value: &[u8]| {
            let (config, screen) = started(config, value);
            (config.hides_in_capture(), screen.is_some())
        };
        let (secrets, nothing) = (CaptureHiding::Secrets, CaptureHiding::Nothing);
        assert_eq!(hides(config(true).0, b"capture=show"), (nothing, true));
        let both = b"open=list,capture=show";
        assert_eq!(hides(config(true).0, both), (nothing, true));
        assert_eq!(hides(config(true).0, b"open=list"), (secrets, true));
        assert_eq!(hides(config(true).0, b"capture=hide"), (secrets, false));
        assert_eq!(hides(config(false).0, both), (secrets, false));
    }

    #[test]
    fn lab_start_takes_page_and_report_only() {
        // Every other key of the property, a pair the parser counts, no value and one too long.
        let long = [b'x'; crate::statistics::MAX_PROP_VALUE_BYTES];
        for value in [
            &b"report=0,partial=1"[..],
            b"identity=self",
            b"retain=1",
            b"replay=2",
            b"fling=spline",
            b"backend=warp",
            b"report=0,unknown=1",
            b"report=2",
            b"open=s6,open=s2",
            b"open=s6,dim=blend",
            b"dim=blend",
            b"report=0,",
            b"",
            &long,
            b"report=0,open=\xff",
        ] {
            let (config, events) = config(true);
            let before = config.renderer();
            let (config, screen) = started(config, value);
            assert_eq!(screen, None, "{}", value.escape_ascii());
            assert_eq!(config.renderer(), before, "{}", value.escape_ascii());
            start(config);
            assert_eq!(*events.borrow(), ["normal"], "{}", value.escape_ascii());
        }
    }

    #[test]
    fn lab_start_needs_override_and_root() {
        let (closed, events) = config(true);
        let closed = closed.with_renderer(RendererConfig::new().with_frame_report(true));
        let (closed, screen) = started(closed, b"report=0,open=s6");
        assert_eq!(screen, None);
        assert!(closed.renderer().wants_frame_report(), "nothing changed");
        start(closed);
        assert_eq!(*events.borrow(), ["normal"]);

        let (rootless, _) = config(false);
        let before = rootless.renderer();
        let (rootless, screen) = started(rootless, b"report=0,open=s6");
        assert_eq!(screen, None, "no lab root opens it");
        assert_eq!(rootless.renderer(), before);
        let (_, screen) = started(rootless, b"report=0");
        assert_eq!(screen, Some(None), "the report needs none");
    }

    #[test]
    fn the_property_opens_the_card_feed() {
        let (config, events) = config(true);
        let (config, lines) = applied(config, b"open=s2");
        assert!(lines.is_empty(), "{lines:?}");
        start(config);
        assert_eq!(*events.borrow(), ["lab CardFeed"]);
    }

    #[test]
    fn the_property_opens_the_stacked_sheets() {
        let (config, events) = config(true);
        let (config, lines) = applied(config, b"open=s3");
        assert!(lines.is_empty(), "{lines:?}");
        start(config);
        assert_eq!(*events.borrow(), ["lab StackedSheets"]);
    }

    #[test]
    fn the_property_opens_the_island_dialog() {
        let (config, events) = config(true);
        let (config, lines) = applied(config, b"open=s9");
        assert!(lines.is_empty(), "{lines:?}");
        start(config);
        assert_eq!(*events.borrow(), ["lab IslandDialog"]);
    }

    #[test]
    fn the_property_opens_the_transition() {
        let (config, events) = config(true);
        let (config, lines) = applied(config, b"open=s7,partial=1");
        assert!(lines.is_empty(), "{lines:?}");
        start(config);
        assert_eq!(*events.borrow(), ["lab Transition"]);
    }

    #[test]
    fn the_property_opens_the_blended_transition() {
        let (config, events) = config(true);
        let (config, lines) = applied(config, b"open=s7,dim=blend");
        assert!(lines.is_empty(), "{lines:?}");
        start(config);
        assert_eq!(*events.borrow(), ["lab TransitionBlendedDim"]);
    }

    #[test]
    fn misplaced_dim_blend_counts_once_and_opens_screen() {
        let (config, events) = config(true);
        let (config, lines) = applied(config, b"open=s2,dim=blend");
        assert_eq!(lines, ["warning=RendererProp count=1"]);
        start(config);
        assert_eq!(*events.borrow(), ["lab CardFeed"]);
    }

    #[test]
    fn the_blended_transition_needs_a_lab_root() {
        let (config, events) = config(false);
        let (config, lines) = applied(config, b"open=s7,dim=blend");
        assert_eq!(lines, ["warning=RendererProp count=1"]);
        start(config);
        assert_eq!(*events.borrow(), ["normal"]);
    }

    #[test]
    fn open_without_a_lab_root_logs_one_count() {
        let (config, events) = config(false);
        let (config, lines) = applied(config, b"open=s6");
        assert_eq!(lines, [COUNT_ONE]);
        start(config);
        assert_eq!(*events.borrow(), ["normal"]);
    }

    #[test]
    fn open_s3_and_s7_need_a_lab_root() {
        for value in [&b"open=s3"[..], b"open=s7"] {
            let (config, events) = config(false);
            let (config, lines) = applied(config, value);
            assert_eq!(lines, [COUNT_ONE], "{}", value.escape_ascii());
            start(config);
            assert_eq!(*events.borrow(), ["normal"], "{}", value.escape_ascii());
        }
    }

    #[test]
    fn open_values_that_do_not_open_are_counted() {
        for value in [&b"open=s8"[..], b"open=", b"open=S6", b"open=s6x"] {
            let (config, events) = config(true);
            let (config, lines) = applied(config, value);
            assert_eq!(lines, [COUNT_ONE], "{}", value.escape_ascii());
            start(config);
            assert_eq!(*events.borrow(), ["normal"], "{}", value.escape_ascii());
        }
    }

    #[test]
    fn the_counts_of_one_property_are_one_line() {
        // `bogus` and the missing lab root: two pairs, one line, a count and no text.
        let (config, _) = config(false);
        let (_, lines) = applied(config, b"open=s6,bogus=1");
        assert_eq!(lines, ["warning=RendererProp count=2"]);
    }

    #[test]
    fn the_property_is_ignored_without_lab_override() {
        let events = Events::default();
        let (normal, lab) = (Rc::clone(&events), Rc::clone(&events));
        let config = AppConfig::new(move || {
            normal.borrow_mut().push("normal".to_owned());
            spacer()
        })
        .with_lab_root(move |_| {
            lab.borrow_mut().push("lab".to_owned());
            spacer()
        });
        let (config, lines) = applied(config, b"open=s6,bogus=1");
        assert!(lines.is_empty(), "nothing is read or counted: {lines:?}");
        start(config);
        assert_eq!(*events.borrow(), ["normal"]);
    }

    #[test]
    fn the_property_chooses_the_spline() {
        let (config, _) = config(false);
        assert_eq!(config.fling_curve(), FlingCurve::Host);
        let (config, lines) = applied(config, b"fling=spline,report=0");
        assert!(lines.is_empty(), "{lines:?}");
        assert_eq!(config.fling_curve(), FlingCurve::Spline);
    }

    #[test]
    fn the_property_overrides_the_apps_choice() {
        let (config, _) = config(false);
        let config = config.with_fling_curve(FlingCurve::Host);
        let (config, _) = applied(config, b"fling=spline");
        assert_eq!(config.fling_curve(), FlingCurve::Spline);
    }

    #[test]
    fn another_fling_value_keeps_the_choice_and_logs_one_count() {
        let (chosen, _) = config(false);
        let chosen = chosen.with_fling_curve(FlingCurve::Spline);
        let (chosen, lines) = applied(chosen, b"fling=host");
        assert_eq!(lines, [COUNT_ONE]);
        assert_eq!(chosen.fling_curve(), FlingCurve::Spline);
        let (default, _) = config(false);
        let (config, lines) = applied(default, b"fling=");
        assert_eq!(lines, [COUNT_ONE]);
        assert_eq!(config.fling_curve(), FlingCurve::Host);
    }

    #[test]
    fn the_fling_key_is_ignored_without_lab_override() {
        let config = AppConfig::new(spacer);
        let (config, lines) = applied(config, b"fling=spline");
        assert!(lines.is_empty(), "nothing is read or counted: {lines:?}");
        assert_eq!(config.fling_curve(), FlingCurve::Host);
    }

    #[test]
    fn debug_shows_whether_a_lab_root_is_set() {
        let renderer = RendererConfig::new().with_lab_override(true);
        let shown = |lab_root| {
            format!(
                "AppConfig {{ lab_root: {lab_root}, zero_on_free: NotDeclared, renderer: \
                 {renderer:?}, platform_halves: 0, .. }}"
            )
        };
        let (without, _) = config(false);
        let (with, _) = config(true);
        assert_eq!(format!("{without:?}"), shown(false));
        assert_eq!(format!("{with:?}"), shown(true));
    }
}

mod renderer {
    use std::sync::Arc;

    use framebind_render::renderer_config::{RendererConfig, RendererStage, StageChoice};
    use framebind_text::FontCollection;

    use super::AppConfig;
    use crate::host::HostCore as Host;
    use crate::test_support::font;
    use crate::testing::recording_log;

    fn host(config: AppConfig) -> Host {
        let (_, log) = recording_log();
        Host::new(FontCollection::single(font()), Arc::new(log), config)
    }

    #[test]
    fn an_app_config_without_renderer_gets_new_config() {
        let config = AppConfig::new(framebind_gallery::gallery);
        assert_eq!(config.renderer(), RendererConfig::new());
        assert_eq!(host(config).renderer_config(), RendererConfig::new());
    }

    #[test]
    fn the_host_keeps_the_renderer_the_app_gave() {
        let wanted = RendererConfig::new()
            .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
            .with_frame_report(true)
            .with_lab_override(true);
        let config = AppConfig::new(framebind_gallery::gallery).with_renderer(wanted);
        assert_eq!(config.renderer(), wanted);
        assert_eq!(host(config).renderer_config(), wanted);
    }
}

mod fling_curve {
    use framebind_core::FlingCurve;

    use super::AppConfig;

    #[test]
    fn an_app_config_without_a_choice_wants_the_platform_scroller() {
        let config = AppConfig::new(framebind_gallery::gallery);
        assert_eq!(config.fling_curve(), FlingCurve::Host);
    }

    #[test]
    fn with_fling_curve_keeps_the_last_choice() {
        let config =
            AppConfig::new(framebind_gallery::gallery).with_fling_curve(FlingCurve::Spline);
        assert_eq!(config.fling_curve(), FlingCurve::Spline);
        let config = config.with_fling_curve(FlingCurve::Host);
        assert_eq!(config.fling_curve(), FlingCurve::Host);
    }
}

mod platform_halves {
    use framebind_core::plugin::{Channel, HalfCall, PlatformHalf};

    use super::AppConfig;
    use crate::app_config::MAX_PLATFORM_HALVES;

    struct Quiet;

    impl PlatformHalf for Quiet {
        fn channel(&self) -> Channel {
            Channel::plain("test.quiet")
        }

        fn call(&self, call: HalfCall) {
            drop(call);
        }
    }

    #[test]
    fn halves_are_kept_to_the_bound_and_taken_once() {
        let mut config = AppConfig::new(framebind_gallery::gallery);
        for _ in 0..MAX_PLATFORM_HALVES + 2 {
            config = config.platform_half(Quiet);
        }
        assert!(format!("{config:?}").contains("platform_halves: 32"));
        let taken = config.take_platform_halves();
        assert_eq!(
            (taken.halves.len(), taken.past_bound),
            (MAX_PLATFORM_HALVES, 2)
        );
        let again = config.take_platform_halves();
        assert_eq!((again.halves.len(), again.past_bound), (0, 0));
    }
}

mod host_values {
    use std::cell::RefCell;
    use std::rc::Rc;

    use framebind_core::{AppVersion, HostValues, app_version};
    use framebind_render::renderer_config::RendererConfig;
    use framebind_widgets::spacer;

    use super::super::AppConfig;
    use super::lab_root::start;

    /// What each root that ran read from `app_version`, with the root's name.
    type Seen = Rc<RefCell<Vec<(&'static str, Option<AppVersion>)>>>;

    fn version() -> AppVersion {
        AppVersion::new("3.1", 31).expect("short, printable")
    }

    /// A config whose normal root and lab root note what they read, with the lab override on.
    fn recording_config() -> (AppConfig, Seen) {
        let seen = Seen::default();
        let normal = Rc::clone(&seen);
        let lab = Rc::clone(&seen);
        let config = AppConfig::new(move || {
            normal.borrow_mut().push(("normal", app_version()));
            spacer()
        })
        .with_renderer(RendererConfig::new().with_lab_override(true))
        .with_lab_root(move |_| {
            lab.borrow_mut().push(("lab", app_version()));
            spacer()
        });
        (config, seen)
    }

    fn open_lab(config: AppConfig) -> AppConfig {
        config.apply_lab_property(b"open=s6", &|line: &str| panic!("refused: {line}"))
    }

    #[test]
    fn app_config_passes_the_values_to_the_app() {
        let (config, seen) = recording_config();
        start(config.with_host_values(HostValues::new().with_app_version(version())));
        assert_eq!(*seen.borrow(), [("normal", Some(version()))]);
    }

    #[test]
    fn a_config_without_values_gives_none() {
        let (config, seen) = recording_config();
        start(config);
        assert_eq!(*seen.borrow(), [("normal", None)]);
    }

    #[test]
    fn the_lab_root_gets_the_values_too() {
        let values = HostValues::new().with_app_version(version());
        // The host may set the values before or after the lab property is applied.
        let (config, seen) = recording_config();
        start(open_lab(config.with_host_values(values.clone())));
        assert_eq!(*seen.borrow(), [("lab", Some(version()))]);
        let (config, seen) = recording_config();
        start(open_lab(config).with_host_values(values));
        assert_eq!(*seen.borrow(), [("lab", Some(version()))]);
    }

    #[test]
    fn a_later_call_replaces_the_values() {
        let (config, seen) = recording_config();
        let other = AppVersion::new("4.0", 40).expect("short, printable");
        start(
            config
                .with_host_values(HostValues::new().with_app_version(version()))
                .with_host_values(HostValues::new().with_app_version(other.clone())),
        );
        assert_eq!(*seen.borrow(), [("normal", Some(other))]);
    }
}

#[test]
fn focus_loss_masks_only_when_asked() {
    assert!(!AppConfig::new(framebind_gallery::gallery).masks_on_focus_loss());
    let asked = AppConfig::new(framebind_gallery::gallery).mask_on_focus_loss();
    assert!(asked.masks_on_focus_loss());
}
