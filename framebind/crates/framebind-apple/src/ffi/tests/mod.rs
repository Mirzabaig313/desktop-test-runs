//! The exports, called as Rust functions. The tests run off the main thread, where the shell
//! would not: the main-thread assert and the process-wide installs (the panic hook, the page
//! lock) sit in the export shells under `cfg(not(test))`, and the Catalyst `--check` run
//! covers them.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;

use framebind_core::{
    Axis, AxisScroll, BackEvent, BuildCx, Capitalize, Cursor, Density, Dimension, Edges,
    EditBuffer, EditColors, EnterAction, FlingConfig, FlingCurve, InputConfig, InputKind, Key,
    LayoutStyle, Modifiers, Offsets, Position, Signal, TextInputConfig, Visual, effect, memo,
    signal,
};
use framebind_host::LabScreen;
use framebind_host::handles;
use framebind_host::host::{ACTION_MOVE, NoAccent, PointerSample, TOOL_TYPE_MOUSE, touch_time};
use framebind_host::render_thread::MAX_STALE_REDRAWS;
use framebind_host::testing::{FakeBackend, Probe, WAIT, heap};
use framebind_render::color::Rgba;
use framebind_render::geometry::Size;
use framebind_text::TextStyle;
use objc2::Message;
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2_quartz_core::CAMetalLayer;

use super::*;
use crate::MAX_SURFACE_SIDE_PX;
use crate::ZeroOnFreeChoice;
use crate::codes::{
    FONT_FALLBACK, FONT_PRIMARY, LOG_ERROR, LOG_INFO, POINTER_MOUSE, POINTER_PEN, POINTER_TOUCH,
    SCROLL_BEGIN, SCROLL_END, SCROLL_STEP, SCROLL_UPDATE, TOUCH_BEGAN, TOUCH_ENDED, TOUCH_MOVED,
};
use crate::log::{error_log, info_log};
use crate::test_support::{
    SYSTEM_FONT, entry, fixture_collected, record, recorder, system_font_present, take_lines,
    with_process_sink,
};

mod accessibility;
mod back;
mod background;
mod capture;
mod clipboard;
mod display;
mod fonts;
mod host_actions;
mod input;
mod insets;
mod keys;
mod lab;
mod menu;
mod new_layer;
mod platform_halves;
mod pointer;
mod queries;
mod scale;
mod secondary_click;
mod secrets;
mod swipe;
mod touch_down;
mod wake;

/// What the test binary's `app!` hands the create shell.
#[derive(Clone, Copy)]
enum AppMode {
    /// The gallery, declared as the macro declares it.
    Declared,
    /// [`AppMode::Declared`] that keeps its text in the background.
    #[cfg(not(target_os = "ios"))]
    KeepsText,
    /// A text the app marked as a secret, in an app that hides this in a capture (`capture.rs`).
    Hides(framebind_host::CaptureHiding),
    /// [`AppMode::Hides`] whose own code panics on hearing of a capture.
    PanicsInCapture(framebind_host::CaptureHiding),
    /// The gallery from `AppConfig::new`, which no `app!` line made.
    NotDeclared,
    /// [`AppMode::Declared`] that takes a lab start, with the gallery's own starts for the List
    /// page and the plain gallery for any other screen.
    Lab,
    /// A root closure that panics.
    Panics,
    /// The gallery on S6's spinner, declared as the macro declares it.
    Spinner,
    /// A root that keeps `Env::fling`, with the fling curve the app chose, or none.
    Fling(Option<FlingCurve>),
    /// A root that keeps `Env::safe_area`.
    SafeArea,
    /// A root with an enabled back handler that records every event it gets.
    BackRecorder,
    /// A root with a back handler that is switched off and records every event it gets.
    BackDisabled,
    /// A root with an enabled back handler and, over its top half, a horizontal scroll handler
    /// that models a scroller (`swipe.rs`).
    SwipePages,
    /// A root that shows this one line of text.
    Line(&'static str),
    /// A root that keeps the `Env` signals the display exports write.
    Display,
    /// The gallery with page colours of the app's own choice (`display.rs`).
    PageColors,
    /// A root with a 100 dp box at its top left that records its hover and asks for the text
    /// cursor (`pointer.rs`).
    Hover,
    /// A root with a 100 dp box at its top left that records its clicks, over a back handler that
    /// records its events (`secondary_click.rs`).
    Clicks,
    /// A root with a shortcut of Control-C (`menu.rs`).
    CopyShortcut,
    /// A focused field whose menu shows and takes no key, over a back handler that records its
    /// events (`keys.rs`).
    IdleMenu,
}

/// The `Env` signals `framebind_host_set_density`, `framebind_host_set_display`,
/// `framebind_host_set_window_active` and `framebind_host_set_window_focused` write, and the caret
/// handle's, which the host writes at its start.
#[derive(Clone, Copy)]
struct DisplaySignals {
    density: Signal<framebind_core::Density>,
    reduce_transparency: Signal<bool>,
    increase_contrast: Signal<bool>,
    power_saving: Signal<bool>,
    window_active: Signal<bool>,
    window_focused: Signal<bool>,
    caret_handle: Signal<bool>,
}

/// A click on the box of `AppMode::Clicks`: a tap, or a secondary click at a point in its dp.
#[derive(Clone, Copy, Debug, PartialEq)]
enum BoxClick {
    Tap,
    Secondary(f32, f32),
}

thread_local! {
    static APP_MODE: Cell<AppMode> = const { Cell::new(AppMode::Declared) };
    /// `Env::fling` of the app that `AppMode::Fling` built.
    static ENV_FLING: Cell<Option<Signal<FlingConfig>>> = const { Cell::new(None) };
    /// What the hover box of `AppMode::Hover` saw: `true` for an entry, `false` for an exit.
    static HOVER_LOG: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    /// The clicks the box of `AppMode::Clicks` got, in order.
    static CLICKS: RefCell<Vec<BoxClick>> = const { RefCell::new(Vec::new()) };
    /// How often the shortcut of `AppMode::CopyShortcut` ran.
    static SHORTCUTS: Cell<u32> = const { Cell::new(0) };
    /// The display signals of the app that `AppMode::Display` built.
    static ENV_DISPLAY: Cell<Option<DisplaySignals>> = const { Cell::new(None) };
    /// `Env::safe_area` of the app that `AppMode::SafeArea` built.
    static ENV_SAFE_AREA: Cell<Option<Signal<Edges>>> = const { Cell::new(None) };
    /// The back events the app of `AppMode::BackRecorder` got, in order.
    static BACK_EVENTS: RefCell<Vec<BackEvent>> = const { RefCell::new(Vec::new()) };
    /// What the scroll handler of `AppMode::SwipePages` got, in order.
    static SCROLLER_EVENTS: RefCell<Vec<AxisScroll>> = const { RefCell::new(Vec::new()) };
    /// How far the scroller of `AppMode::SwipePages` is scrolled, in dp: 0 is its start.
    static SCROLLER_OFFSET: Cell<f32> = const { Cell::new(0.0) };
    /// Whether the back handler of `AppMode::SwipePages` is enabled when the app is built.
    static SWIPE_CAN_GO_BACK: Cell<bool> = const { Cell::new(true) };
    /// A handle for the callback `destroy_then_record` to destroy, once.
    static DESTROY_FROM_LOG: Cell<i64> = const { Cell::new(0) };
}

/// An app over one text it marked as a secret that hides `hiding` in a capture, and whose own effect
/// panics on hearing of one when `panics`.
fn code_app(hiding: framebind_host::CaptureHiding, panics: bool) -> AppConfig {
    AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            let hidden = cx.env().secrets_hidden;
            if panics {
                effect(move || assert!(!hidden.get(), "the app's mistake"));
            }
            let style = || (TextStyle::new(32.0), Rgba(0, 0, 0, 255));
            let code = cx.text(|| "4711".to_owned(), style);
            cx.mark_secret(code);
            code
        }
    })
    .hide_in_capture(hiding)
    .__declared_by_app(ZeroOnFreeChoice::On)
}

/// The test binary's own `app!`: the gallery as the app, in the form this thread's mode names.
#[unsafe(no_mangle)]
pub extern "Rust" fn __framebind_apple_app() -> AppConfig {
    match APP_MODE.get() {
        AppMode::Declared => {
            AppConfig::new(framebind_gallery::gallery).__declared_by_app(ZeroOnFreeChoice::On)
        }
        #[cfg(not(target_os = "ios"))]
        AppMode::KeepsText => AppConfig::new(framebind_gallery::gallery)
            .keep_text_in_background()
            .__declared_by_app(ZeroOnFreeChoice::On),
        AppMode::Hides(hiding) => code_app(hiding, false),
        AppMode::PanicsInCapture(hiding) => code_app(hiding, true),
        AppMode::NotDeclared => AppConfig::new(framebind_gallery::gallery),
        AppMode::Lab => AppConfig::new(framebind_gallery::gallery)
            .with_renderer(
                crate::RendererConfig::new()
                    .with_frame_report(true)
                    .with_lab_override(true),
            )
            .with_lab_root(|screen| match screen {
                LabScreen::List | LabScreen::ListFlings => framebind_gallery::LabStart::List.root(),
                _ => Box::new(framebind_gallery::gallery()),
            })
            .__declared_by_app(ZeroOnFreeChoice::On),
        AppMode::Panics => panic!("a root closure that panics"),
        AppMode::Spinner => {
            AppConfig::new(|| framebind_gallery::LabStart::SmallChangeAtRest.root())
                .__declared_by_app(ZeroOnFreeChoice::On)
        }
        AppMode::Fling(chosen) => {
            let config = AppConfig::new(|| {
                |cx: &mut BuildCx| {
                    ENV_FLING.set(Some(cx.env().fling));
                    cx.element()
                }
            });
            match chosen {
                Some(curve) => config.with_fling_curve(curve),
                None => config,
            }
            .__declared_by_app(ZeroOnFreeChoice::On)
        }
        AppMode::SafeArea => AppConfig::new(|| {
            |cx: &mut BuildCx| {
                ENV_SAFE_AREA.set(Some(cx.env().safe_area));
                cx.element()
            }
        })
        .__declared_by_app(ZeroOnFreeChoice::On),
        AppMode::Display => AppConfig::new(|| {
            |cx: &mut BuildCx| {
                let env = cx.env();
                ENV_DISPLAY.set(Some(DisplaySignals {
                    density: env.density,
                    reduce_transparency: env.reduce_transparency,
                    increase_contrast: env.increase_contrast,
                    power_saving: env.power_saving,
                    window_active: env.window_active,
                    window_focused: env.window_focused,
                    caret_handle: env.caret_handle,
                }));
                cx.element()
            }
        })
        .__declared_by_app(ZeroOnFreeChoice::On),
        AppMode::PageColors => AppConfig::new(framebind_gallery::gallery)
            .with_page_colors(|dark, density| match (dark, density) {
                (true, Density::Compact) => Rgba(0x1E, 0x1F, 0x20, 0xFF),
                (false, Density::Compact) => Rgba(0xEC, 0xED, 0xEE, 0xFF),
                (true, _) => Rgba(0x09, 0x12, 0x1B, 0xFF),
                (false, _) => Rgba(0xC9, 0xCA, 0xCB, 0xFF),
            })
            .__declared_by_app(ZeroOnFreeChoice::On),
        AppMode::Hover => AppConfig::new(|| {
            |cx: &mut BuildCx| {
                let root = cx.element();
                let item = cx.element();
                cx.bind_layout(item, || LayoutStyle {
                    position: Position::Absolute,
                    inset: Offsets {
                        start: Some(0.0),
                        top: Some(0.0),
                        ..Offsets::default()
                    },
                    width: Dimension::Dp(100.0),
                    height: Dimension::Dp(100.0),
                    ..LayoutStyle::default()
                });
                let lit = signal(false);
                cx.bind_visual(item, move || {
                    Visual::default().background(if lit.get() {
                        Rgba(10, 200, 10, 255)
                    } else {
                        Rgba(200, 10, 10, 255)
                    })
                });
                cx.set_cursor(item, Cursor::Text);
                cx.on_hover_change(item, move |inside| {
                    HOVER_LOG.with(|log| log.borrow_mut().push(inside));
                    lit.set(inside);
                });
                cx.set_children(root, &[item]);
                root
            }
        })
        .__declared_by_app(ZeroOnFreeChoice::On),
        AppMode::Line(line) => AppConfig::new(move || {
            move |cx: &mut BuildCx| {
                cx.text(
                    move || line.to_owned(),
                    || (TextStyle::new(32.0), Rgba(0, 0, 0, 255)),
                )
            }
        })
        .__declared_by_app(ZeroOnFreeChoice::On),
        AppMode::BackDisabled => AppConfig::new(|| {
            let enabled = signal(false);
            move |cx: &mut BuildCx| {
                let root = cx.element();
                cx.on_back(root, enabled, |event| {
                    BACK_EVENTS.with(|events| events.borrow_mut().push(event));
                    true
                });
                root
            }
        })
        .__declared_by_app(ZeroOnFreeChoice::On),
        AppMode::Clicks => AppConfig::new(|| clickable_box).__declared_by_app(ZeroOnFreeChoice::On),
        AppMode::IdleMenu => AppConfig::new(|| idle_menu).__declared_by_app(ZeroOnFreeChoice::On),
        AppMode::CopyShortcut => AppConfig::new(|| {
            |cx: &mut BuildCx| {
                let root = cx.element();
                let ctrl = Modifiers {
                    ctrl: true,
                    ..Modifiers::default()
                };
                cx.on_shortcut(root, Key::Char('c'), ctrl, || {
                    SHORTCUTS.set(SHORTCUTS.get() + 1);
                });
                root
            }
        })
        .__declared_by_app(ZeroOnFreeChoice::On),
        AppMode::SwipePages => AppConfig::new(|| {
            let enabled = signal(SWIPE_CAN_GO_BACK.get());
            move |cx: &mut BuildCx| swipe_pages(cx, enabled)
        })
        .__declared_by_app(ZeroOnFreeChoice::On),
        AppMode::BackRecorder => AppConfig::new(|| {
            let enabled = signal(true);
            move |cx: &mut BuildCx| {
                let root = cx.element();
                cx.on_back(root, enabled, |event| {
                    BACK_EVENTS.with(|events| events.borrow_mut().push(event));
                    true
                });
                root
            }
        })
        .__declared_by_app(ZeroOnFreeChoice::On),
    }
}

/// The root of `AppMode::IdleMenu`.
fn idle_menu(cx: &mut BuildCx) -> framebind_core::ElementId {
    let root = cx.element();
    cx.on_back(root, signal(true), |event| {
        BACK_EVENTS.with(|events| events.borrow_mut().push(event));
        true
    });
    let buffer = signal(EditBuffer::new("hello"));
    let ink = Rgba(20, 20, 20, 255);
    let field = cx.text(String::new, move || (TextStyle::new(16.0), ink));
    let colors = move || EditColors::new(ink, ink, ink);
    let editable = cx.editable(field, buffer, || false, || true, colors);
    let config = || InputConfig::new(InputKind::Text, EnterAction::Done, false, Capitalize::None);
    cx.text_input(field, TextInputConfig::new(editable, buffer, config));
    cx.on_menu_key(field, memo(|| true), |_| false);
    cx.set_children(root, &[field]);
    cx.env().focus.set(Some(field));
    root
}

/// The root of `AppMode::Clicks`.
fn clickable_box(cx: &mut BuildCx) -> framebind_core::ElementId {
    let root = cx.element();
    cx.on_back(root, signal(true), |event| {
        BACK_EVENTS.with(|events| events.borrow_mut().push(event));
        true
    });
    let place = cx.element();
    cx.bind_layout(place, || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(0.0),
            top: Some(0.0),
            ..Offsets::default()
        },
        width: Dimension::Dp(100.0),
        height: Dimension::Dp(100.0),
        ..LayoutStyle::default()
    });
    let log = |click| CLICKS.with(|clicks| clicks.borrow_mut().push(click));
    cx.on_tap(place, move || log(BoxClick::Tap));
    cx.on_secondary_click_at(place, move |x, y| log(BoxClick::Secondary(x, y)));
    cx.set_children(root, &[place]);
    root
}

/// The root of `AppMode::SwipePages`: a back handler on the root, and over the window's top
/// half a horizontal scroll handler that models a scroller. It takes a begin that moves its
/// content forward (a negative delta), one towards its start only while it is scrolled away from
/// it, and the begin with no direction (the stretch at its start). The bottom half has none.
fn swipe_pages(cx: &mut BuildCx, enabled: Signal<bool>) -> framebind_core::ElementId {
    let root = cx.element();
    cx.on_back(root, enabled, |event| {
        BACK_EVENTS.with(|events| events.borrow_mut().push(event));
        true
    });
    let top = cx.element();
    cx.bind_layout(top, || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(0.0),
            top: Some(0.0),
            ..Offsets::default()
        },
        width: Dimension::Dp(390.0),
        height: Dimension::Dp(422.0),
        ..LayoutStyle::default()
    });
    cx.on_scroll_input(top, Axis::Horizontal, |scroll| {
        SCROLLER_EVENTS.with(|events| events.borrow_mut().push(scroll));
        match scroll {
            AxisScroll::Begin { delta_dp } if delta_dp > 0.0 => SCROLLER_OFFSET.get() > 0.0,
            _ => true,
        }
    });
    cx.set_children(root, &[top]);
    root
}

/// A log callback that destroys the host `DESTROY_FROM_LOG` names, then records the line: a host
/// destroyed from inside a call that holds it.
extern "C" fn destroy_then_record(level: i32, utf8: *const u8, len: usize) {
    let handle = DESTROY_FROM_LOG.replace(0);
    if handle != 0 {
        framebind_host_destroy(handle);
    }
    record(level, utf8, len);
}

/// A host made as the create shell makes it, past the font and config steps, and its handle.
fn new_host() -> i64 {
    new_host_logging_to(record)
}

fn new_host_logging_to(sink: crate::log::LogFn) -> i64 {
    new_host_of(__framebind_apple_app(), sink)
}

/// A host of `config`'s app, with no layer, logging to `sink`, and its handle.
fn new_host_of(config: AppConfig, sink: crate::log::LogFn) -> i64 {
    let host = create_with(
        config,
        fixture_collected(),
        info_log(Some(sink)),
        error_log(Some(sink)),
    )
    .expect("the app's host is built");
    hand_out(host)
}

fn layer() -> Retained<CAMetalLayer> {
    CAMetalLayer::new()
}

fn as_ptr<T: Message>(object: &Retained<T>) -> *mut c_void {
    Retained::as_ptr(object).cast_mut().cast()
}

/// Attaches a fresh layer of `side` by `side` px and returns it with the answer, or `None` for a
/// machine without a Metal device (the backend then refuses, and the test says so).
fn attached(host: i64, side: u32) -> Option<Retained<CAMetalLayer>> {
    let layer = layer();
    // SAFETY: `layer` is a live `CAMetalLayer`, and the test keeps it past every call that uses
    // it. The thread is not the main thread; the duty names the main thread for a layer in a
    // view, and a layer in no window has no thread of its own.
    let made = unsafe { framebind_host_attach_layer(host, as_ptr(&layer), side, side) };
    if !made {
        eprintln!("skipped: no Metal device");
    }
    made.then_some(layer)
}

#[test]
fn a_zero_handle_is_refused() {
    take_lines();
    let layer = layer();
    // SAFETY: the pointer is a live layer; a zero handle refuses before it is read.
    assert!(!unsafe { framebind_host_attach_layer(0, as_ptr(&layer), 64, 64) });
    assert!(!framebind_host_resize(0, 64, 64));
    framebind_host_detach_layer(0);
    assert_eq!(framebind_host_submitted_frames(0), 0);
    assert_eq!(framebind_host_presented_frames(0), u64::MAX);
    assert!(!framebind_host_page_dark(0));
    assert!(!framebind_host_frame(0, 1_000));
    assert!(!framebind_host_config(0, 2.0, 1.0, 0, true));
    assert!(!framebind_host_insets(0, 0, 64, 0, 0));
    assert!(!framebind_host_back(0, 3, 0.0, 2));
    assert!(!framebind_host_can_go_back(0));
    assert!(!framebind_host_back_swipe(0, 0, 0.0, 0.0));
    framebind_host_trackpad_back(0, true);
    assert_eq!(framebind_host_key(0, 5, 0, 0, false, false), 0);
    assert!(!framebind_host_secondary_click(0, 1.0, 1.0, 1_000));
    assert_eq!(framebind_host_menu_enabled(0), 0);
    framebind_host_text_view(0, true);
    input::refuses_a_handle_that_names_no_host(0);
    queries::queries_refuse_a_handle_that_names_no_host(0);
    accessibility::refuses_a_handle_that_names_no_host(0);
    assert_eq!(framebind_host_next_deadline_ns(0), -1);
    framebind_host_foreground(0, false);
    assert!(!framebind_host_enter_background(0));
    assert_eq!(framebind_host_cover(0, 0, true), crate::codes::COVER_UP);
    assert!(!framebind_host_set_captured(0, true));
    framebind_host_destroy(0);
    assert_eq!(framebind_host_abi_version(), crate::ABI_VERSION);
}

#[test]
fn a_destroyed_handle_is_refused() {
    let host = new_host();
    assert_ne!(host, 0);
    framebind_host_destroy(host);
    let layer = layer();
    // SAFETY: as in `a_zero_handle_is_refused`.
    assert!(!unsafe { framebind_host_attach_layer(host, as_ptr(&layer), 64, 64) });
    assert!(!framebind_host_resize(host, 64, 64));
    framebind_host_detach_layer(host);
    assert_eq!(framebind_host_submitted_frames(host), 0);
    assert_eq!(framebind_host_presented_frames(host), u64::MAX);
    assert!(!framebind_host_page_dark(host));
    assert!(!framebind_host_frame(host, 1_000));
    assert!(!framebind_host_config(host, 2.0, 1.0, 0, true));
    assert!(!framebind_host_insets(host, 0, 64, 0, 0));
    assert!(!framebind_host_back(host, 3, 0.0, 2));
    assert!(!framebind_host_can_go_back(host));
    assert!(!framebind_host_back_swipe(host, 0, 0.0, 0.0));
    framebind_host_trackpad_back(host, true);
    assert_eq!(framebind_host_key(host, 5, 0, 0, false, false), 0);
    framebind_host_text_view(host, true);
    input::refuses_a_handle_that_names_no_host(host);
    queries::queries_refuse_a_handle_that_names_no_host(host);
    accessibility::refuses_a_handle_that_names_no_host(host);
    assert_eq!(framebind_host_next_deadline_ns(host), -1);
    framebind_host_foreground(host, false);
    // A second destroy frees nothing and does not fault.
    framebind_host_destroy(host);
}

#[test]
fn handles_are_numbers_not_addresses() {
    let first = new_host();
    let second = new_host();
    assert!((1..=1 << 20).contains(&first), "a small counter");
    assert_eq!(second, first + 1);
    framebind_host_destroy(first);
    framebind_host_destroy(second);
}

/// Calls the create export with `n` entries at `fonts` and no locale, on the recording log.
fn create_with_entries(fonts: *const FontEntry, n: usize) -> i64 {
    // SAFETY: each caller passes a pointer that is null with `n` 0 or 1 (refused unread) or the
    // start of a live array of `n` entries.
    unsafe { framebind_host_create(fonts, n, std::ptr::null(), 0, recorder()) }
}

fn lines_of(level: i32) -> Vec<String> {
    take_lines()
        .into_iter()
        .filter(|(l, _)| *l == level)
        .map(|(_, text)| text)
        .collect()
}

#[test]
fn create_refuses_too_many_font_entries() {
    take_lines();
    let path = b"/System/Library/Fonts/SFNS.ttf";
    let entries: Vec<FontEntry> = (0..=crate::MAX_FONT_ENTRIES)
        .map(|_| entry(path, FONT_PRIMARY))
        .collect();
    assert_eq!(create_with_entries(entries.as_ptr(), entries.len()), 0);
    assert_eq!(lines_of(LOG_ERROR), vec!["font_error=TooManyEntries"]);
}

#[test]
fn create_refuses_a_null_font_array_with_entries() {
    take_lines();
    assert_eq!(create_with_entries(std::ptr::null(), 1), 0);
    assert_eq!(lines_of(LOG_ERROR), vec!["font_error=BadEntry"]);
    assert_eq!(create_with_entries(std::ptr::null(), 0), 0);
    assert_eq!(lines_of(LOG_ERROR), vec!["font_error=PrimaryCount"]);
}

#[test]
fn create_refuses_a_primary_outside_the_folder() {
    take_lines();
    let entries = [entry(b"/Library/Fonts/x.ttf", FONT_PRIMARY)];
    assert_eq!(create_with_entries(entries.as_ptr(), 1), 0);
    assert_eq!(lines_of(LOG_ERROR), vec!["font_error=BadEntry"]);
}

#[test]
fn create_refuses_a_bad_locale() {
    take_lines();
    let entries = [entry(b"/System/Library/Fonts/SFNS.ttf", FONT_PRIMARY)];
    // SAFETY: the font array is live; a null locale with a length is refused unread.
    let made =
        unsafe { framebind_host_create(entries.as_ptr(), 1, std::ptr::null(), 5, recorder()) };
    assert_eq!(made, 0);
    assert_eq!(lines_of(LOG_ERROR), vec!["locale_error=BadLocale"]);
}

#[test]
fn attach_refuses_a_null_layer() {
    let host = new_host();
    // SAFETY: a null layer is refused before it is read.
    assert!(!unsafe { framebind_host_attach_layer(host, std::ptr::null_mut(), 64, 64) });
    assert!(!framebind_host_resize(host, 64, 64), "nothing is attached");
    framebind_host_destroy(host);
}

#[test]
fn attach_refuses_a_non_layer_object() {
    take_lines();
    let host = new_host();
    let object = NSObject::new();
    // SAFETY: `object` is a live Objective-C object; the backend checks its class before it
    // sends it a message.
    assert!(!unsafe { framebind_host_attach_layer(host, as_ptr(&object), 64, 64) });
    assert_eq!(framebind_host_submitted_frames(host), 0);
    framebind_host_frame(host, 1_000);
    assert_eq!(framebind_host_submitted_frames(host), 0, "nothing is drawn");
    assert!(
        lines_of(LOG_ERROR)
            .iter()
            .any(|line| line.starts_with("render_error=")),
        "one fixed error line"
    );
    framebind_host_destroy(host);
}

#[test]
fn sizes_outside_the_texture_are_refused() {
    let host = new_host();
    let layer = layer();
    let too_big = MAX_SURFACE_SIDE_PX + 1;
    for (w, h) in [
        (0, 100),
        (100, 0),
        (too_big, 100),
        (100, too_big),
        (u32::MAX, 1),
    ] {
        // SAFETY: as in `a_zero_handle_is_refused`; a size outside the range is refused unread.
        assert!(!unsafe { framebind_host_attach_layer(host, as_ptr(&layer), w, h) });
    }
    let Some(_layer) = attached(host, 64) else {
        framebind_host_destroy(host);
        return;
    };
    for (w, h) in [(0, 100), (100, 0), (too_big, 100), (100, too_big)] {
        assert!(!framebind_host_resize(host, w, h), "{w} by {h}");
    }
    assert!(framebind_host_resize(host, 128, 96));
    framebind_host_destroy(host);
}

#[test]
fn config_refuses_bad_scales() {
    let host = new_host();
    // `dark` changes with every bad call, so a call that reached the host would show.
    for (scale, font_scale) in [
        (f32::NAN, 1.0),
        (f32::INFINITY, 1.0),
        (0.0, 1.0),
        (-2.0, 1.0),
        (1_000.0, 1.0),
        (2.0, f32::NAN),
        (2.0, 0.0),
        (2.0, -1.0),
        (2.0, f32::INFINITY),
    ] {
        assert!(
            !framebind_host_config(host, scale, font_scale, 0, true),
            "{scale} {font_scale}"
        );
        assert!(!framebind_host_page_dark(host), "nothing changed");
    }
    assert!(framebind_host_config(host, 2.0, 1.0, 0, true));
    assert!(framebind_host_page_dark(host));
    framebind_host_destroy(host);
}

#[test]
fn a_negative_frame_time_is_refused() {
    let host = new_host();
    let Some(_layer) = attached(host, 64) else {
        framebind_host_destroy(host);
        return;
    };
    // A fresh layer wants its first frame: a valid time draws it, a negative one does not.
    assert!(!framebind_host_frame(host, -1));
    assert!(!framebind_host_frame(host, i64::MIN));
    assert_eq!(framebind_host_submitted_frames(host), 0, "nothing is drawn");
    framebind_host_frame(host, 16_000_000);
    assert!(
        framebind_host_submitted_frames(host) >= 1,
        "a valid time draws"
    );
    framebind_host_destroy(host);
}

#[test]
fn a_panicking_export_returns_its_fallback() {
    take_lines();
    with_process_sink(record, || {
        PANIC_IN_GUARD.set(true);
        assert_eq!(framebind_host_submitted_frames(1), 0, "the fallback");
        assert_eq!(
            lines_of(LOG_ERROR),
            vec!["panic=framebind_host_submitted_frames"]
        );
        PANIC_IN_GUARD.set(true);
        assert_eq!(framebind_host_presented_frames(1), u64::MAX);
        assert_eq!(
            lines_of(LOG_ERROR),
            vec!["panic=framebind_host_presented_frames"]
        );
        // The seam fires once: the next call is a normal one.
        assert_eq!(framebind_host_submitted_frames(1), 0);
    });
    assert!(take_lines().is_empty());
}

#[test]
fn a_layer_is_drawn_to_and_let_go() {
    take_lines();
    let host = new_host();
    let Some(layer) = attached(host, 64) else {
        framebind_host_destroy(host);
        return;
    };
    let facts = lines_of(LOG_INFO);
    assert!(
        facts.iter().any(|l| l.starts_with("metal=apple")),
        "one metal line"
    );
    assert!(framebind_host_config(host, 2.0, 1.0, 0, false));
    framebind_host_frame(host, 16_000_000);
    assert!(
        framebind_host_submitted_frames(host) >= 1,
        "a frame is handed over"
    );
    framebind_host_detach_layer(host);
    assert_eq!(
        framebind_host_presented_frames(host),
        u64::MAX,
        "nothing draws now"
    );
    assert!(!framebind_host_resize(host, 64, 64), "no layer is attached");
    // A second layer attaches after a detach; destroy drops the backend before the layer.
    drop(layer);
    let again = attached(host, 64).expect("the second layer attaches");
    framebind_host_destroy(host);
    drop(again);
}

#[test]
fn a_frame_at_rest_allocates_nothing() {
    let host = new_host();
    let Some(_layer) = attached(host, 64) else {
        framebind_host_destroy(host);
        return;
    };
    framebind_host_config(host, 2.0, 1.0, 0, false);
    let mut now = 16_000_000_i64;
    let mut wanted = true;
    for _ in 0..600 {
        if !wanted {
            break;
        }
        wanted = framebind_host_frame(host, now);
        now += 16_000_000;
    }
    assert!(!wanted, "the gallery's first screen settles");
    let before = framebind_host_submitted_frames(host);
    let ops = heap::ops_here(|| {
        assert!(!framebind_host_frame(host, now));
    });
    assert_eq!(ops, 0, "a frame at rest touches no heap");
    assert_eq!(
        framebind_host_submitted_frames(host),
        before,
        "and draws nothing"
    );
    framebind_host_destroy(host);
}

#[test]
fn create_makes_a_host_from_the_system_font() {
    if !system_font_present() {
        return;
    }
    take_lines();
    let entries = [entry(SYSTEM_FONT.as_bytes(), FONT_PRIMARY)];
    let host = create_with_entries(entries.as_ptr(), 1);
    assert_ne!(host, 0, "a host is made");
    assert_eq!(lines_of(LOG_INFO), vec!["fonts=1", "fonts_chain=0"]);
    framebind_host_destroy(host);
}

#[test]
fn create_skips_a_fallback_outside_the_folder() {
    if !system_font_present() {
        return;
    }
    take_lines();
    let entries = [
        entry(SYSTEM_FONT.as_bytes(), FONT_PRIMARY),
        entry(b"/Library/Fonts/x.ttf", FONT_FALLBACK),
    ];
    let host = create_with_entries(entries.as_ptr(), 2);
    assert_ne!(host, 0, "the primary is enough");
    assert_eq!(
        lines_of(LOG_INFO),
        vec!["fonts=1", "fonts_chain=0", "fonts_skipped=1"]
    );
    framebind_host_destroy(host);
}

#[test]
fn create_refuses_a_missing_primary() {
    take_lines();
    let entries = [entry(
        b"/System/Library/Fonts/NoSuchFont-1.ttf",
        FONT_PRIMARY,
    )];
    assert_eq!(create_with_entries(entries.as_ptr(), 1), 0);
    assert_eq!(lines_of(LOG_ERROR), vec!["font_error=Unreadable"]);
}

#[test]
fn create_refuses_an_app_no_macro_declared() {
    if !system_font_present() {
        return;
    }
    take_lines();
    APP_MODE.set(AppMode::NotDeclared);
    let entries = [entry(SYSTEM_FONT.as_bytes(), FONT_PRIMARY)];
    assert_eq!(create_with_entries(entries.as_ptr(), 1), 0);
    assert_eq!(lines_of(LOG_ERROR), vec!["render_error=AppNotDeclared"]);
}

#[test]
fn create_refuses_a_root_that_panics() {
    if !system_font_present() {
        return;
    }
    take_lines();
    APP_MODE.set(AppMode::Panics);
    let entries = [entry(SYSTEM_FONT.as_bytes(), FONT_PRIMARY)];
    assert_eq!(create_with_entries(entries.as_ptr(), 1), 0);
    assert_eq!(lines_of(LOG_ERROR), vec!["render_error=AppInit"]);
}

#[test]
fn a_ninth_host_is_refused() {
    take_lines();
    let hosts: Vec<i64> = (0..handles::MAX_LIVE_HOSTS).map(|_| new_host()).collect();
    assert!(hosts.iter().all(|&host| host != 0));
    assert_eq!(new_host(), 0, "the table is full");
    assert_eq!(lines_of(LOG_ERROR), vec!["render_error=TooManyHosts"]);
    for host in hosts {
        framebind_host_destroy(host);
    }
    assert_ne!(
        new_host_and_destroy(),
        0,
        "a destroyed host gives its place back"
    );
}

fn new_host_and_destroy() -> i64 {
    let host = new_host();
    framebind_host_destroy(host);
    host
}

#[test]
fn a_host_is_not_destroyed_from_another_thread() {
    let host = new_host();
    let lines = with_process_sink(record, || {
        std::thread::spawn(move || {
            take_lines();
            framebind_host_destroy(host);
            take_lines()
        })
        .join()
        .expect("thread")
    });
    assert_eq!(
        lines,
        vec![(LOG_ERROR, "render_error=DestroyWrongThread".to_owned())]
    );
    // The host is still here and still answers.
    assert!(framebind_host_config(host, 2.0, 1.0, 0, false));
    framebind_host_destroy(host);
}

#[test]
fn a_host_is_not_destroyed_while_a_call_holds_it() {
    take_lines();
    let host = new_host_logging_to(destroy_then_record);
    let object = NSObject::new();
    with_process_sink(destroy_then_record, || {
        // The refused attach logs `render_error=...` while it holds the host; that line's
        // callback destroys the host, which is refused, and logs the refusal.
        DESTROY_FROM_LOG.set(host);
        // SAFETY: `object` is a live Objective-C object; the backend checks its class first.
        assert!(!unsafe { framebind_host_attach_layer(host, as_ptr(&object), 64, 64) });
    });
    let errors = lines_of(LOG_ERROR);
    assert!(
        errors
            .iter()
            .any(|line| line == "render_error=DestroyInUse"),
        "{errors:?}"
    );
    // The host survived the refused destroy and a later one frees it.
    assert!(framebind_host_config(host, 2.0, 1.0, 0, false));
    framebind_host_destroy(host);
    assert!(!framebind_host_config(host, 2.0, 1.0, 0, true));
}

// ---- Frames and deadlines, through a fake backend in the slot the layer export uses.

/// The gallery's scale in these tests: physical pixels per point.
const SCALE: f32 = 2.0;
/// One 60 Hz frame, in ns.
const FRAME_NS: i64 = 16_666_667;

/// The frame clock of a test, in ns.
struct Clock(i64);

impl Clock {
    fn next(&mut self) -> i64 {
        self.0 += FRAME_NS;
        self.0
    }
}

/// The gallery drawing into `fake` at `w_px` by `h_px` and scale 2, its first frame settled.
/// The window is no layer: the slot holds a dangling address that nothing reads.
fn gallery_host(w_px: u32, h_px: u32, fake: FakeBackend) -> (i64, Clock) {
    let host = new_host();
    let clock = draw_into(host, Size { w: w_px, h: h_px }, fake);
    (host, clock)
}

/// Draws `host` into `fake` at `size` and scale 2 from now on, its first frame settled.
fn draw_into(host: i64, size: Size, fake: FakeBackend) -> Clock {
    assert!(framebind_host_config(host, SCALE, 1.0, 0, false));
    host_of(host)
        .expect("a live host")
        .attach_backend(size, Box::new(fake));
    let mut clock = Clock(FRAME_NS);
    settle(host, &mut clock);
    clock
}

/// Draws frames until the app wants no more.
fn settle(host: i64, clock: &mut Clock) {
    for _ in 0..600 {
        if !framebind_host_frame(host, clock.next()) {
            return;
        }
    }
    panic!("the app settles within 600 frames");
}

/// The gallery started on S6's spinner, which rests with only its steps scheduled (what the
/// Catalyst app shows on its spinner page), drawing into a fake backend at 780 by 1688 px.
fn spinning_host() -> (i64, Clock, Probe) {
    APP_MODE.set(AppMode::Spinner);
    let (fake, probe) = FakeBackend::new();
    let (host, clock) = gallery_host(780, 1688, fake);
    APP_MODE.set(AppMode::Declared);
    (host, clock, probe)
}

#[test]
fn deadline_is_minus_one_at_rest() {
    assert_eq!(framebind_host_next_deadline_ns(0), -1, "no host");
    let host = new_host();
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "no layer");
    framebind_host_destroy(host);
    let (fake, _probe) = FakeBackend::new();
    let (host, _clock) = gallery_host(780, 1688, fake);
    let mut deadline = 0;
    let ops = heap::ops_here(|| deadline = framebind_host_next_deadline_ns(host));
    assert_eq!(deadline, -1, "the settled home screen has no timer");
    assert_eq!(ops, 0, "asking at rest touches no heap");
    framebind_host_destroy(host);
}

#[test]
fn deadline_follows_a_ticker() {
    let (host, clock, _probe) = spinning_host();
    // The spinner steps 8 times a second, so its next step is 125 ms after the step just drawn.
    let step_ns = 125_000_000;
    let deadline = framebind_host_next_deadline_ns(host);
    assert!(deadline > 0, "a sleeping ticker has a deadline");
    let drawn_at = clock.0;
    assert!(
        (drawn_at..=drawn_at + step_ns).contains(&deadline),
        "the next step is at most one step after the last frame: {} ns",
        deadline - drawn_at
    );
    // A frame at the deadline draws the step and the ticker sleeps again, further on.
    assert!(!framebind_host_frame(host, deadline));
    let next = framebind_host_next_deadline_ns(host);
    assert!(next > deadline, "the next step comes later");
    framebind_host_destroy(host);
}

#[test]
fn background_reports_no_deadline() {
    let (host, mut clock, _probe) = spinning_host();
    assert!(framebind_host_next_deadline_ns(host) >= 0, "it spins");
    framebind_host_foreground(host, false);
    assert_eq!(framebind_host_next_deadline_ns(host), -1);
    let drawn = framebind_host_submitted_frames(host);
    assert!(!framebind_host_frame(host, clock.next()));
    assert_eq!(framebind_host_submitted_frames(host), drawn, "no frame");
    framebind_host_foreground(host, true);
    assert!(
        framebind_host_frame(host, clock.next()) || framebind_host_next_deadline_ns(host) >= 0,
        "the return draws and the spinner goes on"
    );
    assert!(framebind_host_submitted_frames(host) > drawn, "it draws");
    framebind_host_destroy(host);
}

#[test]
fn stale_redraws_stop_at_their_bound() {
    let (mut fake, probe) = FakeBackend::new();
    fake.stale_frames = 1000;
    let host = new_host();
    assert!(framebind_host_config(host, SCALE, 1.0, 0, false));
    host_of(host)
        .expect("a live host")
        .attach_backend(Size { w: 780, h: 1688 }, Box::new(fake));
    framebind_host_frame(host, FRAME_NS);
    for redraw in 0..MAX_STALE_REDRAWS {
        probe
            .redrawn
            .recv_timeout(WAIT)
            .unwrap_or_else(|_| panic!("redraw {redraw}"));
    }
    // Detach joins the render thread, so no redraw is still to come.
    framebind_host_detach_layer(host);
    assert!(
        probe.redrawn.try_recv().is_err(),
        "at most {MAX_STALE_REDRAWS}"
    );
    framebind_host_destroy(host);
}

// ---- Touches: a mouse click and drag, through the exports.

/// Every label in the app's accessibility tree, and the node's middle in px.
fn labelled_middles(host: i64) -> Vec<(String, (f32, f32))> {
    let tree = host_of(host)
        .expect("a live host")
        .core_mut()
        .app_mut()
        .accessibility_tree();
    tree.nodes
        .iter()
        .filter_map(|(_, node)| {
            let label = node.label()?.to_owned();
            let bounds = node.bounds()?;
            let middle = (
                ((bounds.x0 + bounds.x1) / 2.0) as f32 * SCALE,
                ((bounds.y0 + bounds.y1) / 2.0) as f32 * SCALE,
            );
            Some((label, middle))
        })
        .collect()
}

/// The middle, in px, of the node labelled `label`, if the tree has one.
fn middle_px_of(host: i64, label: &str) -> Option<(f32, f32)> {
    labelled_middles(host)
        .into_iter()
        .find_map(|(name, middle)| (name == label).then_some(middle))
}

fn middle_px(host: i64, label: &str) -> (f32, f32) {
    middle_px_of(host, label).unwrap_or_else(|| panic!("a node labelled {label}"))
}

fn shows(host: i64, label: &str) -> bool {
    middle_px_of(host, label).is_some()
}

/// The number of the first "Row n" the tree shows.
fn first_row(host: i64) -> u32 {
    labelled_middles(host)
        .iter()
        .filter_map(|(label, _)| label.strip_prefix("Row ")?.parse().ok())
        .min()
        .expect("the list shows a row")
}

/// Whether the List page's filter chip named `name` is the chosen one. A tap on a chip chooses
/// it, which makes the chip the press these tests fire or cancel: a tap on a plain row has no
/// visible effect.
fn chip_is_chosen(host: i64, name: &str) -> bool {
    let tree = host_of(host)
        .expect("a live host")
        .core_mut()
        .app_mut()
        .accessibility_tree();
    tree.nodes
        .iter()
        .find(|(_, node)| node.role() == accesskit::Role::Button && node.label() == Some(name))
        .and_then(|(_, node)| node.is_selected())
        .unwrap_or_else(|| panic!("a filter chip named {name}"))
}

/// The label of the element that has the focus, if it has one.
fn focused_label(host: i64) -> Option<String> {
    let tree = host_of(host)
        .expect("a live host")
        .core_mut()
        .app_mut()
        .accessibility_tree();
    let focus = tree.focus;
    tree.nodes
        .iter()
        .find(|(id, _)| *id == focus)
        .and_then(|(_, node)| node.label().map(str::to_owned))
}

/// The gallery on its Fields page.
fn fields_host() -> (i64, Clock) {
    let (host, mut clock) = home_host();
    click(host, &mut clock, "Fields");
    assert!(shows(host, "Email"), "the Fields page is open");
    (host, clock)
}

/// The Fields page with the Name field clicked, so the keyboard started for it, and the text
/// input view holding the keyboard as the shell has it after the drain.
fn name_focused() -> (i64, Clock) {
    let (host, mut clock) = fields_host();
    click(host, &mut clock, "Name");
    // The shell makes the text input view first responder when it drains the start of input.
    framebind_host_text_view(host, true);
    (host, clock)
}

/// The text of the field labelled `label`, read from the accessibility tree.
fn field_text(host: i64, label: &str) -> String {
    let tree = host_of(host)
        .expect("a live host")
        .core_mut()
        .app_mut()
        .accessibility_tree();
    tree.nodes
        .iter()
        .find(|(_, node)| node.label() == Some(label))
        .map(|(_, node)| node.value().unwrap_or_default().to_owned())
        .unwrap_or_else(|| panic!("a node labelled {label}"))
}

/// One touch of a mouse.
fn mouse(host: i64, phase: i32, (x, y): (f32, f32), clock: &mut Clock, first: bool) -> bool {
    framebind_host_touch(host, phase, 0, POINTER_MOUSE, x, y, clock.next(), first)
}

/// A click at `at`: the button goes down and up, then the app settles.
fn click_at(host: i64, clock: &mut Clock, at: (f32, f32)) {
    mouse(host, TOUCH_BEGAN, at, clock, true);
    mouse(host, TOUCH_ENDED, at, clock, false);
    settle(host, clock);
}

/// A click on the node labelled `label`.
fn click(host: i64, clock: &mut Clock, label: &str) {
    click_at(host, clock, middle_px(host, label));
}

/// A gallery host on its Home screen, 780 by 1688 px.
fn home_host() -> (i64, Clock) {
    let (fake, _probe) = FakeBackend::new();
    gallery_host(780, 1688, fake)
}

/// A gallery host on the List page.
fn list_host() -> (i64, Clock) {
    let (host, mut clock) = home_host();
    click(host, &mut clock, "List");
    assert!(shows(host, "Back"), "the List page is open");
    (host, clock)
}

/// Puts the mouse down on the list and drags it up 300 px in 15 moves, a frame after each, and
/// leaves it down.
fn drag_list_up(host: i64, clock: &mut Clock) {
    let (x, mut y) = (390.0, 1200.0);
    mouse(host, TOUCH_BEGAN, (x, y), clock, true);
    for _ in 0..15 {
        y -= 20.0;
        mouse(host, TOUCH_MOVED, (x, y), clock, false);
        framebind_host_frame(host, clock.0);
    }
}

#[test]
fn a_click_opens_the_list_page() {
    let (host, mut clock) = home_host();
    assert!(!shows(host, "Back"), "Home has no Back button");
    click(host, &mut clock, "List");
    assert!(shows(host, "Back"), "the List page shows");
    click(host, &mut clock, "Back");
    assert!(!shows(host, "Back"), "its Back button returns Home");
    framebind_host_destroy(host);
}

#[test]
fn every_kind_of_touch_clicks() {
    for kind in [POINTER_TOUCH, POINTER_PEN, POINTER_MOUSE] {
        let (host, mut clock) = home_host();
        let at = middle_px(host, "List");
        for phase in [TOUCH_BEGAN, TOUCH_ENDED] {
            let first = phase == TOUCH_BEGAN;
            framebind_host_touch(host, phase, 0, kind, at.0, at.1, clock.next(), first);
        }
        settle(host, &mut clock);
        assert!(shows(host, "Back"), "kind {kind} opens the page");
        framebind_host_destroy(host);
    }
}

#[test]
fn a_move_adds_no_heap_over_the_core() {
    /// How many moves each path measures. A move that carries a row across the list's edge
    /// builds or drops a row and allocates a few hundred times (the list is virtual), and which
    /// move that is depends on the page's height; the least of several 2 px moves is the cost
    /// of a plain move, since the rows here are about 140 px apart and at most one of the moves crosses.
    const MEASURED: usize = 6;
    let (host, mut clock) = list_host();
    mouse(host, TOUCH_BEGAN, (390.0, 1200.0), &mut clock, true);
    // Warm up: the first moves start the pan and size its buffers.
    let mut y = 1200.0;
    for _ in 0..4 {
        y -= 20.0;
        mouse(host, TOUCH_MOVED, (390.0, y), &mut clock, false);
        framebind_host_frame(host, clock.next());
    }
    let mut through_export = u64::MAX;
    for _ in 0..MEASURED {
        y -= 2.0;
        let time = clock.next();
        let ops = heap::ops_here(|| {
            framebind_host_touch(host, TOUCH_MOVED, 0, POINTER_MOUSE, 390.0, y, time, false);
        });
        through_export = through_export.min(ops);
        framebind_host_frame(host, clock.next());
    }
    let mut through_core = u64::MAX;
    for _ in 0..MEASURED {
        y -= 2.0;
        let sample = PointerSample::new(ACTION_MOVE, 0, TOOL_TYPE_MOUSE, 390.0, y, clock.next());
        let mut held = host_of(host).expect("a live host");
        let ops = heap::ops_here(|| {
            held.core_mut().touch(sample, &mut NoAccent);
        });
        drop(held);
        through_core = through_core.min(ops);
        framebind_host_frame(host, clock.next());
    }
    // Both counts are the app's own signal writes, and they depend on the build profile and the
    // gallery, so the test pins no number: it asserts the core does allocate, so the equality
    // cannot hold at 0 against 0, and that the export adds nothing to it.
    assert!(
        through_core > 0,
        "a pan's move allocates, so the count can differ"
    );
    assert_eq!(through_export, through_core, "the export adds nothing");
    framebind_host_destroy(host);
}

#[test]
fn a_new_click_ends_a_lost_one() {
    let (host, mut clock) = home_host();
    // A button went down and its end never came, as when a window loses a click. The shell
    // holds no id for it, so it calls the next click a first touch under another id; a cancel
    // the shell sent with time 0 (a time that did not convert) does not end it either.
    let lost = middle_px(host, "Gestures");
    mouse(host, TOUCH_BEGAN, lost, &mut clock, true);
    let (x, y) = middle_px(host, "List");
    framebind_host_touch(
        host,
        TOUCH_BEGAN,
        1,
        POINTER_MOUSE,
        x,
        y,
        clock.next(),
        true,
    );
    framebind_host_touch(
        host,
        TOUCH_ENDED,
        1,
        POINTER_MOUSE,
        x,
        y,
        clock.next(),
        false,
    );
    settle(host, &mut clock);
    assert!(shows(host, "Back"), "the lost click did not block this one");
    framebind_host_destroy(host);
}

#[test]
fn a_drag_scrolls_the_list() {
    let (host, mut clock) = list_host();
    let before = first_row(host);
    drag_list_up(host, &mut clock);
    mouse(host, TOUCH_ENDED, (390.0, 900.0), &mut clock, false);
    settle(host, &mut clock);
    assert!(first_row(host) > before, "the list moved up with the drag");
    framebind_host_destroy(host);
}

#[test]
fn touch_refuses_non_finite_positions() {
    let (host, mut clock) = home_host();
    let submitted = framebind_host_submitted_frames(host);
    for (case, bad) in [
        (f32::NAN, 100.0),
        (100.0, f32::NAN),
        (f32::INFINITY, 100.0),
        (100.0, f32::NEG_INFINITY),
    ]
    .into_iter()
    .enumerate()
    {
        for phase in [TOUCH_BEGAN, TOUCH_MOVED] {
            assert!(!mouse(host, phase, bad, &mut clock, true), "case {case}");
        }
        // A press open on the button: a move to a position that is not finite is refused, where
        // a finite one would be taken.
        let list = middle_px(host, "List");
        mouse(host, TOUCH_BEGAN, list, &mut clock, true);
        assert!(
            !mouse(host, TOUCH_MOVED, bad, &mut clock, false),
            "case {case}, press open"
        );
        framebind_host_cancel_touches(host, clock.next());
    }
    assert!(!framebind_host_frame(host, clock.next()));
    assert_eq!(framebind_host_submitted_frames(host), submitted, "no frame");
    click(host, &mut clock, "List");
    assert!(shows(host, "Back"), "the next valid click works");
    framebind_host_destroy(host);
}

#[test]
fn an_ended_at_nan_is_taken_and_a_began_is_not() {
    let (host, mut clock) = home_host();
    let last_touch = |host: i64| {
        host_of(host)
            .expect("a live host")
            .core_mut()
            .last_touch_ns()
    };
    let list = middle_px(host, "List");
    mouse(host, TOUCH_BEGAN, list, &mut clock, true);
    let pressed_at = last_touch(host);
    let nan = (f32::NAN, f32::NAN);
    // A began at NaN is refused before the host: even its last touch time stays.
    mouse(host, TOUCH_BEGAN, nan, &mut clock, true);
    assert_eq!(last_touch(host), pressed_at, "the began changed nothing");
    // An ended at NaN reaches the host, which ends the press and taps nothing.
    mouse(host, TOUCH_ENDED, nan, &mut clock, false);
    assert_eq!(last_touch(host), clock.0, "the ended was taken");
    settle(host, &mut clock);
    assert!(
        !shows(host, "Back"),
        "a press that ends at NaN taps nothing"
    );
    click_at(host, &mut clock, list);
    assert!(
        shows(host, "Back"),
        "and the press is over: the next click works"
    );
    framebind_host_destroy(host);
}

#[test]
fn touch_refuses_unknown_codes() {
    let (host, mut clock) = home_host();
    let (x, y) = middle_px(host, "List");
    let time = clock.next();
    // A began each of these would be, were it taken, and its end would tap the button.
    for (phase, id, kind) in [
        (9, 0, POINTER_MOUSE),
        (-1, 0, POINTER_MOUSE),
        (TOUCH_BEGAN, 0, 9),
        (TOUCH_BEGAN, 0, -1),
        (TOUCH_BEGAN, 32, POINTER_MOUSE),
        (TOUCH_BEGAN, -1, POINTER_MOUSE),
        (TOUCH_BEGAN, i32::MAX, POINTER_MOUSE),
    ] {
        assert!(
            !framebind_host_touch(host, phase, id, kind, x, y, time, true),
            "{phase} {id} {kind}"
        );
    }
    mouse(host, TOUCH_ENDED, (x, y), &mut clock, false);
    settle(host, &mut clock);
    assert!(
        !shows(host, "Back"),
        "nothing was pressed, so nothing tapped"
    );
    // The largest id and a pen are taken: a pen tap with id 31 opens the page.
    for phase in [TOUCH_BEGAN, TOUCH_ENDED] {
        let first = phase == TOUCH_BEGAN;
        framebind_host_touch(host, phase, 31, POINTER_PEN, x, y, clock.next(), first);
    }
    settle(host, &mut clock);
    assert!(shows(host, "Back"), "the pen's tap opened the page");
    // With a press open, a phase the header does not name moves nothing: a move would be taken.
    mouse(host, TOUCH_BEGAN, (390.0, 1200.0), &mut clock, true);
    mouse(host, TOUCH_MOVED, (390.0, 1180.0), &mut clock, false);
    for phase in [3, 9, -1, i32::MAX] {
        let time = clock.next();
        let taken = framebind_host_touch(host, phase, 0, POINTER_MOUSE, 390.0, 1000.0, time, false);
        assert!(!taken, "phase {phase}");
    }
    framebind_host_destroy(host);
}

#[test]
fn cancel_ends_every_gesture() {
    let (host, mut clock) = home_host();
    let list = middle_px(host, "List");
    mouse(host, TOUCH_BEGAN, list, &mut clock, true);
    framebind_host_cancel_touches(host, clock.next());
    mouse(host, TOUCH_ENDED, list, &mut clock, false);
    settle(host, &mut clock);
    assert!(!shows(host, "Back"), "a cancelled press taps nothing");
    click_at(host, &mut clock, list);
    assert!(shows(host, "Back"), "the next click works");

    // A drag that ends flings; one that is cancelled stays where it is.
    drag_list_up(host, &mut clock);
    mouse(host, TOUCH_ENDED, (390.0, 900.0), &mut clock, false);
    let at_release = first_row(host);
    settle(host, &mut clock);
    assert!(
        first_row(host) > at_release,
        "the control: a release flings"
    );

    drag_list_up(host, &mut clock);
    framebind_host_cancel_touches(host, clock.next());
    framebind_host_frame(host, clock.next());
    let at_cancel = first_row(host);
    settle(host, &mut clock);
    assert_eq!(first_row(host), at_cancel, "a cancel starts no fling");
    // A chip pressed and cancelled is not tapped.
    let chip = middle_px(host, "Starred");
    mouse(host, TOUCH_BEGAN, chip, &mut clock, true);
    framebind_host_cancel_touches(host, clock.next());
    mouse(host, TOUCH_ENDED, chip, &mut clock, false);
    settle(host, &mut clock);
    assert!(!chip_is_chosen(host, "Starred"), "no tap fired");
    click_at(host, &mut clock, chip);
    assert!(chip_is_chosen(host, "Starred"), "the control: a click taps");
    framebind_host_destroy(host);
}

#[test]
fn touch_times_go_through_touch_time() {
    let (host, _clock) = home_host();
    let last_touch = |host: i64| {
        host_of(host)
            .expect("a live host")
            .core_mut()
            .last_touch_ns()
    };
    let at = (10.0, 10.0);
    let base = 100_000_000_000;
    // A time, a step back inside the jitter bound, a clock reset, and no time at all.
    let mut last = 0;
    for (sent, expected) in [
        (base, base),
        (base - 1_000_000_000, base),
        (base - 20_000_000_000, base - 20_000_000_000),
        (0, base - 20_000_000_000),
        (-5, base - 20_000_000_000),
    ] {
        framebind_host_touch(host, TOUCH_MOVED, 0, POINTER_MOUSE, at.0, at.1, sent, false);
        assert_eq!(last_touch(host), expected, "sent {sent}");
        assert_eq!(expected, touch_time(last, sent), "as touch_time says");
        last = last_touch(host);
    }
    framebind_host_cancel_touches(host, base);
    assert_eq!(last_touch(host), base, "a cancel's time goes the same way");
    framebind_host_destroy(host);
}

#[test]
fn a_zero_handle_takes_no_touch() {
    assert!(!framebind_host_touch(
        0,
        TOUCH_BEGAN,
        0,
        POINTER_MOUSE,
        1.0,
        1.0,
        1_000,
        true
    ));
    assert!(!framebind_host_cancel_touches(0, 1_000));
    let host = new_host();
    framebind_host_destroy(host);
    assert!(!framebind_host_touch(
        host,
        TOUCH_BEGAN,
        0,
        POINTER_MOUSE,
        1.0,
        1.0,
        1_000,
        true
    ));
    assert!(!framebind_host_cancel_touches(host, 1_000));
}

// ---- Scroll input: a wheel and a trackpad, through the exports.

/// Over the List page's rows, in px.
const LIST_AT: (f32, f32) = (390.0, 1200.0);

/// One scroll input at the clock's next frame time, over the list.
fn scroll(
    host: i64,
    phase: i32,
    delta: (f32, f32),
    velocity: (f32, f32),
    clock: &mut Clock,
) -> bool {
    scroll_over(host, LIST_AT, phase, delta, clock, velocity)
}

/// One scroll input at the clock's next frame time, over the point `at` (px).
fn scroll_over(
    host: i64,
    at: (f32, f32),
    phase: i32,
    delta: (f32, f32),
    clock: &mut Clock,
    velocity: (f32, f32),
) -> bool {
    let time = clock.next();
    framebind_host_scroll(
        host, phase, at.0, at.1, delta.0, delta.1, velocity.0, velocity.1, time,
    )
}

/// A wheel step of `dy_px`.
fn step(host: i64, dy_px: f32, clock: &mut Clock) -> bool {
    scroll(host, SCROLL_STEP, (0.0, dy_px), (0.0, 0.0), clock)
}

/// A trackpad scroll: a begin, `moves` updates of `dy_px` each a frame apart; it is left open.
fn trackpad_moves(host: i64, dy_px: f32, moves: u32, clock: &mut Clock) {
    scroll(host, SCROLL_BEGIN, (0.0, dy_px), (0.0, 0.0), clock);
    for _ in 0..moves {
        scroll(host, SCROLL_UPDATE, (0.0, dy_px), (0.0, 0.0), clock);
        framebind_host_frame(host, clock.0);
    }
}

/// The y, in px, of the node labelled `Row {row}`.
fn row_y(host: i64, row: u32) -> f32 {
    middle_px(host, &format!("Row {row}")).1
}

#[test]
fn a_wheel_step_scrolls_the_list() {
    let (host, mut clock) = list_host();
    let before = first_row(host);
    assert!(step(host, -400.0, &mut clock), "a step asks for a frame");
    settle(host, &mut clock);
    assert!(first_row(host) > before, "the list moved up by the step");
    step(host, 400.0, &mut clock);
    settle(host, &mut clock);
    assert_eq!(first_row(host), before, "the other way brings it back");
    framebind_host_destroy(host);
}

/// A scroll input whose slot `slot` (x, y, dx, dy, vx, vy) holds `bad`.
fn scroll_with(host: i64, phase: i32, slot: usize, bad: f32, clock: &mut Clock) -> bool {
    let mut values = [LIST_AT.0, LIST_AT.1, 0.0, -400.0, 0.0, 0.0];
    values[slot] = bad;
    let [x, y, dx, dy, vx, vy] = values;
    let time = clock.next();
    framebind_host_scroll(host, phase, x, y, dx, dy, vx, vy, time)
}

#[test]
fn scroll_refuses_non_finite_values() {
    let (host, mut clock) = list_host();
    let before = first_row(host);
    for phase in [SCROLL_STEP, SCROLL_BEGIN, SCROLL_UPDATE, SCROLL_END] {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for slot in 0..6 {
                let taken = scroll_with(host, phase, slot, bad, &mut clock);
                assert!(!taken, "phase {phase}, value {slot}: {bad}");
            }
        }
    }
    settle(host, &mut clock);
    assert_eq!(first_row(host), before, "nothing moved");
    assert!(
        step(host, -400.0, &mut clock),
        "the same step with finite values is taken"
    );
    framebind_host_destroy(host);
}

/// Whether the host has a frame due: what it keeps for the next frame (`HostCore::frame_due`).
fn frame_due(host: i64) -> bool {
    host_of(host).expect("a live host").core_mut().frame_due
}

#[test]
fn a_scroll_nothing_takes_wants_no_frame() {
    let (host, mut clock) = list_host();
    settle(host, &mut clock);
    assert!(!frame_due(host), "the list is at rest");
    // A step towards the top edge of a list at its top, and a begin and a step over the page's
    // header, where no scroll view is: nothing takes them, nothing changes, no frame is due.
    let header = (390.0, 40.0);
    let nothing = (0.0, 0.0);
    let taken = [
        scroll_over(
            host,
            LIST_AT,
            SCROLL_STEP,
            (0.0, 400.0),
            &mut clock,
            nothing,
        ),
        scroll_over(
            host,
            header,
            SCROLL_BEGIN,
            (0.0, 400.0),
            &mut clock,
            nothing,
        ),
        scroll_over(
            host,
            header,
            SCROLL_STEP,
            (0.0, -400.0),
            &mut clock,
            nothing,
        ),
    ];
    assert_eq!(taken, [false; 3], "no frame is asked for");
    assert!(!frame_due(host), "and none is due");
    // The same step the other way moves the list, and a frame is due.
    assert!(step(host, -400.0, &mut clock));
    assert!(frame_due(host), "a step the list takes wants a frame");
    framebind_host_destroy(host);
}

#[test]
fn scroll_refuses_unknown_phases() {
    let (host, mut clock) = list_host();
    let before = first_row(host);
    for phase in [-1, 6, 7, i32::MIN, i32::MAX] {
        let taken = scroll(host, phase, (0.0, -400.0), (0.0, 0.0), &mut clock);
        assert!(!taken, "phase {phase}");
    }
    settle(host, &mut clock);
    assert_eq!(first_row(host), before, "nothing moved");
    framebind_host_destroy(host);
}

#[test]
fn cancelled_maps_to_end_without_velocity() {
    // The shell sends a cancelled or failed recognizer as an end with no velocity: a list pulled
    // past its top springs back, and a list scrolled up stays where it is, with no fling.
    let (host, mut clock) = list_host();
    let top = first_row(host);
    let rest = row_y(host, top);
    trackpad_moves(host, 30.0, 6, &mut clock);
    assert!(row_y(host, top) > rest + 20.0, "the top is pulled down");
    scroll(host, SCROLL_END, (0.0, 0.0), (0.0, 0.0), &mut clock);
    settle(host, &mut clock);
    assert!(
        (row_y(host, top) - rest).abs() < 0.5,
        "the list springs back"
    );

    trackpad_moves(host, -30.0, 10, &mut clock);
    framebind_host_frame(host, clock.next());
    let (row, y) = (first_row(host), row_y(host, first_row(host)));
    assert!(row > top, "the list scrolled up");
    scroll(host, SCROLL_END, (0.0, 0.0), (0.0, 0.0), &mut clock);
    settle(host, &mut clock);
    assert_eq!(first_row(host), row);
    assert!((row_y(host, row) - y).abs() < 0.5, "it does not fling");
    framebind_host_destroy(host);

    // With a release velocity the same scroll flings on.
    let (host, mut clock) = list_host();
    trackpad_moves(host, -30.0, 10, &mut clock);
    framebind_host_frame(host, clock.next());
    let row = first_row(host);
    scroll(host, SCROLL_END, (0.0, 0.0), (0.0, -3_000.0), &mut clock);
    settle(host, &mut clock);
    assert!(first_row(host) > row + 3, "a release at speed flings");
    framebind_host_destroy(host);
}

#[test]
fn a_scroll_that_ends_leaves_no_frame_wanted() {
    let (host, mut clock) = list_host();
    trackpad_moves(host, -30.0, 10, &mut clock);
    settle(host, &mut clock);
    // An end with no velocity moves nothing on: the call asks for no frame, no timer is set, and
    // a frame asked for anyway draws nothing.
    let wanted = scroll(host, SCROLL_END, (0.0, 0.0), (0.0, 0.0), &mut clock);
    assert!(!wanted, "an end at rest wants no frame");
    assert_eq!(
        framebind_host_next_deadline_ns(host),
        -1,
        "no timer at rest"
    );
    let drawn = framebind_host_submitted_frames(host);
    assert!(
        !framebind_host_frame(host, clock.next()),
        "no frame at rest"
    );
    assert_eq!(
        framebind_host_submitted_frames(host),
        drawn,
        "none was drawn"
    );
    framebind_host_destroy(host);
}

#[test]
fn scroll_adds_no_heap_over_the_core() {
    let (host, mut clock) = list_host();
    scroll(host, SCROLL_BEGIN, (0.0, -2.0), (0.0, 0.0), &mut clock);
    for _ in 0..4 {
        scroll(host, SCROLL_UPDATE, (0.0, -2.0), (0.0, 0.0), &mut clock);
        framebind_host_frame(host, clock.next());
    }
    let time = clock.next();
    let (x, y) = LIST_AT;
    let through_export = heap::ops_here(|| {
        framebind_host_scroll(host, SCROLL_UPDATE, x, y, 0.0, -2.0, 0.0, 0.0, time);
    });
    framebind_host_frame(host, clock.next());
    let input = framebind_core::ScrollInput::new(
        x,
        y,
        0.0,
        -2.0,
        clock.next(),
        framebind_core::ScrollInputPhase::Update,
    );
    let mut held = host_of(host).expect("a live host");
    let through_core = heap::ops_here(|| {
        held.core_mut().app_mut().scroll_input(input);
    });
    drop(held);
    assert!(
        through_core > 0,
        "an update writes signals, so it allocates"
    );
    assert_eq!(through_export, through_core, "the export adds nothing");
    framebind_host_destroy(host);
}

#[test]
fn scroll_times_go_through_touch_time() {
    let (host, _clock) = home_host();
    let last_touch = |host: i64| {
        host_of(host)
            .expect("a live host")
            .core_mut()
            .last_touch_ns()
    };
    let base = 100_000_000_000;
    let mut last = 0;
    for (sent, expected) in [
        (base, base),
        (base - 1_000_000_000, base),
        (base - 20_000_000_000, base - 20_000_000_000),
        (0, base - 20_000_000_000),
        (-5, base - 20_000_000_000),
    ] {
        framebind_host_scroll(host, SCROLL_STEP, 10.0, 10.0, 0.0, 0.0, 0.0, 0.0, sent);
        assert_eq!(last_touch(host), expected, "sent {sent}");
        assert_eq!(expected, touch_time(last, sent), "as touch_time says");
        last = last_touch(host);
    }
    framebind_host_destroy(host);
}

#[test]
fn a_refused_scroll_leaves_the_touch_time() {
    let (host, _clock) = home_host();
    framebind_host_scroll(
        host,
        SCROLL_STEP,
        1.0,
        1.0,
        0.0,
        0.0,
        0.0,
        0.0,
        5_000_000_000,
    );
    framebind_host_scroll(host, 9, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 9_000_000_000);
    framebind_host_scroll(
        host,
        SCROLL_STEP,
        f32::NAN,
        1.0,
        0.0,
        0.0,
        0.0,
        0.0,
        9_000_000_000,
    );
    let last = host_of(host)
        .expect("a live host")
        .core_mut()
        .last_touch_ns();
    assert_eq!(last, 5_000_000_000, "a refused call changes nothing");
    framebind_host_destroy(host);
}

#[test]
fn a_zero_handle_takes_no_scroll() {
    assert!(!framebind_host_scroll(
        0,
        SCROLL_STEP,
        1.0,
        1.0,
        0.0,
        -40.0,
        0.0,
        0.0,
        1_000
    ));
    let host = new_host();
    framebind_host_destroy(host);
    assert!(!framebind_host_scroll(
        host,
        SCROLL_STEP,
        1.0,
        1.0,
        0.0,
        -40.0,
        0.0,
        0.0,
        1_000
    ));
}

// ---- The fling curve the host sets at create.

/// `Env::fling` of an app that chose `curve` (or none), after the host is made.
fn fling_after_create(curve: Option<FlingCurve>) -> FlingConfig {
    APP_MODE.set(AppMode::Fling(curve));
    let host = new_host();
    APP_MODE.set(AppMode::Declared);
    let fling = ENV_FLING.take().expect("the root kept Env::fling");
    let config = host_of(host)
        .expect("a live host")
        .core_mut()
        .app_mut()
        .update(|| fling.get_untracked());
    framebind_host_destroy(host);
    config
}

#[test]
fn the_ios_host_uses_the_decay() {
    let config = fling_after_create(None);
    let default = FlingConfig::default();
    assert_eq!(
        config,
        FlingConfig::new(FlingCurve::Decay, default.min_speed, default.max_speed),
        "the default limits, on the decay"
    );
    let host_choice = fling_after_create(Some(FlingCurve::Host));
    assert_eq!(host_choice.curve, FlingCurve::Decay, "Host is the default");
}

#[test]
fn an_explicit_spline_is_kept() {
    assert_eq!(
        fling_after_create(Some(FlingCurve::Spline)).curve,
        FlingCurve::Spline
    );
    assert_eq!(
        fling_after_create(Some(FlingCurve::Decay)).curve,
        FlingCurve::Decay
    );
}
