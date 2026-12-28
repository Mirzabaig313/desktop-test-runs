//! The Plugins page's Platform cards, each driven alone through `TestApp`: the actions queue
//! their platform requests, the values card shows the host values and the `Env` values (or
//! "none"), the accent switch installs the look with the platform's accent, the permission card
//! shows each state of the demo plugin's notification access, the connectivity card follows the
//! plugin's events, the file card shows a picked file's size and byte sum, and nothing runs at
//! rest.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Barrier, Mutex, PoisonError};

use framebind_core::plugin::{PermissionState, PluginError, TestNative, Writer};
use framebind_core::{
    AppFolders, AppVersion, BuildCx, DeviceInfo, ElementId, Haptic, HostValues, Locale,
    PlatformRequest, Rgba, SPAWN_THREADS, SystemAccent, View, signal, spawn,
};
use framebind_test::heap::{self, MUTEX_BOX_OPS};
use framebind_test::{Finder, TestApp};
use framebind_widgets::{SOFT, SPACE, column, theme_source};

use super::https_card::{wait_until_changed, wake_channel};
use super::{button_finder, line_finder, line_text, plugin_calls, press_button};
use crate::Layout;
use crate::lab::LookSwitch;
use crate::plugins::platform::{
    actions_card, add_to_sum, connectivity_card, file_card, permission_card, values_card,
};
use crate::tests::support::theme_probe;

const DEMO: &str = "framebind.demo";
const CONNECTIVITY: &str = "framebind.connectivity";
const FILE_PICKER: &str = "framebind.file_picker";

/// The demo plugin's notification access method.
const NOTIFICATIONS_ACCESS: u32 = 4;

/// The twin's fixed bytes of the sum (`PlatformModel.SUM_FIXTURE`) and their sum, 1669.
const SUM_FIXTURE: [u8; 15] = [
    0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF, b'F', b'r', b'a', b'm', b'e', b'b', b'i', b'n', b'd',
];
const SUM_FIXTURE_VALUE: u32 = 1_669;

/// The heap operations of one tap on a haptic button, the request's queueing included.
const TAP_HEAP_OPS: u64 = 11;

/// The heap operations of one tap on the "Use system accent" switch, turning it on.
const SWITCH_TAP_HEAP_OPS: u64 = 16;
/// The heap operations of one tap on "Check notification access", the call sent.
const CHECK_TAP_HEAP_OPS: u64 = 14;
/// The heap operations of delivering one connectivity event to the card's signal.
const EVENT_HEAP_OPS: u64 = 18;
/// The heap operations of one tap on "Pick", the pick handed to a pool thread. It makes a new
/// `CancelToken`, whose lock it takes, and drops the card's old one, so two locks' boxes are in
/// the count: 19 on Apple systems, 17 on the others.
const PICK_TAP_HEAP_OPS: u64 = 17 + 2 * MUTEX_BOX_OPS;

const LIGHT: Rgba = Rgba(0x12, 0x34, 0x56, 255);
const DARK: Rgba = Rgba(0xAB, 0xCD, 0xEF, 255);

/// One card alone, padded as on the page.
fn alone<V: View + 'static>(card: impl FnOnce() -> V + 'static) -> impl FnOnce() -> Box<dyn View> {
    move || Box::new(column((card(),)).padding(SPACE.l))
}

/// The values a phone's host hands over.
fn phone_values() -> HostValues {
    let base = PathBuf::from("/data/user/0/dev.framebind.gallery");
    let folders = AppFolders::new(
        base.join("files"),
        base.join("cache"),
        base.join("no_backup"),
    )
    .expect("absolute folders");
    let device = DeviceInfo::new("Android", "16", 36, "Xiaomi", "25060RK16C").expect("device");
    HostValues::new()
        .with_folders(folders)
        .with_device(device)
        .with_app_version(AppVersion::new("1.2.3", 42).expect("version"))
        .with_locale(Locale::parse("en-GB").expect("a tag"))
        .with_system_accent(SystemAccent::new(LIGHT, DARK))
}

/// The values card alone on `values`, with a Look switch over Soft.
fn values_app(values: HostValues) -> TestApp {
    TestApp::with_host_values(values, || {
        let looks = LookSwitch::new(SOFT, signal(Layout::Soft));
        column((values_card(looks),)).padding(SPACE.l)
    })
}

/// The requests the app queued since the last take.
fn requests(app: &mut TestApp) -> Vec<PlatformRequest> {
    app.app_mut().take_requests()
}

#[test]
fn open_link_queues_one_request() {
    let mut app = TestApp::new(alone(actions_card));
    let _ = requests(&mut app);
    press_button(&mut app, "Open link");
    assert_eq!(
        requests(&mut app),
        [PlatformRequest::OpenUrl {
            url: "https://example.com".to_owned()
        }]
    );
}

#[test]
fn share_queues_the_card_text() {
    let mut app = TestApp::new(alone(actions_card));
    let _ = requests(&mut app);
    press_button(&mut app, "Share text");
    assert_eq!(
        requests(&mut app),
        [PlatformRequest::ShareText {
            text: "Shared from the Platform card".to_owned()
        }]
    );
    press_button(&mut app, "Open app settings");
    assert_eq!(requests(&mut app), [PlatformRequest::OpenAppSettings]);
}

#[test]
fn each_haptic_button_queues_its_kind() {
    let mut app = TestApp::new(alone(actions_card));
    let _ = requests(&mut app);
    // The outbox keeps one haptic at a time, so each tap is taken before the next.
    for (label, kind) in [
        ("Tap", Haptic::Tap),
        ("Long press", Haptic::LongPress),
        ("Selection", Haptic::Selection),
        ("Toggle on", Haptic::ToggleOn),
        ("Toggle off", Haptic::ToggleOff),
        ("Confirm", Haptic::Confirm),
        ("Reject", Haptic::Reject),
        ("Threshold", Haptic::Threshold),
    ] {
        press_button(&mut app, label);
        assert_eq!(
            requests(&mut app),
            [PlatformRequest::Haptic(kind)],
            "{label}"
        );
    }
}

#[test]
fn values_card_shows_the_host_values() {
    let mut app = values_app(phone_values());
    for (name, shown) in [
        ("Locale", "Locale: en-GB"),
        ("Lifecycle", "Lifecycle: Active"),
        ("Folders", "Folders: files, cache, no_backup"),
        ("App version", "App version: 1.2.3 (42)"),
        ("Device", "Device: Android 16 (API 36), Xiaomi 25060RK16C"),
        ("Accent light", "Accent light: #123456"),
        ("Accent dark", "Accent dark: #ABCDEF"),
    ] {
        assert_eq!(line_text(&mut app, name), shown);
    }
    assert!(!app.shows(&line_finder("Accent")), "no accent: none line");
    // The `Env` values follow the host's setters.
    app.app_mut().set_active(false);
    app.app_mut()
        .set_locale(Locale::parse("fr-FR").expect("a tag"));
    app.settle();
    assert_eq!(line_text(&mut app, "Lifecycle"), "Lifecycle: Inactive");
    assert_eq!(line_text(&mut app, "Locale"), "Locale: fr-FR");
    app.app_mut().set_foreground(false);
    app.settle();
    assert_eq!(line_text(&mut app, "Lifecycle"), "Lifecycle: Background");
    app.app_mut().set_system_accent(None);
    app.settle();
    assert_eq!(line_text(&mut app, "Accent"), "Accent: none");
}

#[test]
fn an_unnamed_version_shows_none_and_build() {
    let values = HostValues::new().with_app_version(AppVersion::new("", 7).expect("version"));
    let mut app = values_app(values);
    assert_eq!(line_text(&mut app, "App version"), "App version: none (7)");
}

#[test]
fn values_card_shows_none_without_values() {
    let mut app = values_app(HostValues::new());
    for (name, shown) in [
        ("Locale", "Locale: und"),
        ("Lifecycle", "Lifecycle: Active"),
        ("Folders", "Folders: none"),
        ("App version", "App version: none"),
        ("Device", "Device: none"),
        ("Accent", "Accent: none"),
    ] {
        assert_eq!(line_text(&mut app, name), shown);
    }
}

#[test]
fn the_accent_switch_sets_the_look() {
    let kept = Rc::new(Cell::new(None));
    let probe = Rc::clone(&kept);
    let mut app = TestApp::with_host_values(phone_values(), move || {
        let looks = LookSwitch::new(SOFT, signal(Layout::Soft));
        column((values_card(looks), theme_probe(probe))).padding(SPACE.l)
    });
    let source = kept.get().expect("the probe was built");
    let fill = |app: &mut TestApp| app.update(|| source.get().colors.primary_fill);
    let own = fill(&mut app);
    assert_ne!(own, LIGHT, "the look starts with its own accent");
    let switch = Finder::label("Use system accent");
    app.accessibility_click(&switch);
    app.settle();
    assert_eq!(fill(&mut app), LIGHT, "the light theme takes the accent");
    app.accessibility_click(&switch);
    app.settle();
    assert_eq!(fill(&mut app), own, "off gives the look back its own");
}

#[test]
fn the_accent_switch_title_lines_up_with_the_lines() {
    let kept = Rc::new(Cell::new(None));
    let probe = Rc::clone(&kept);
    let mut app = TestApp::with_host_values(phone_values(), move || {
        let looks = LookSwitch::new(SOFT, signal(Layout::Soft));
        column((values_card(looks), theme_probe(probe))).padding(SPACE.l)
    });
    let source = kept.get().expect("the probe was built");
    let row_padding = app.update(|| source.get().controls.list.row_padding);
    let line_x = app.node(&line_finder("Locale")).bounds_dp.x0;
    // The row's title starts one row padding inside the row's own box.
    let title_x =
        app.node(&Finder::label("Use system accent")).bounds_dp.x0 + f64::from(row_padding);
    assert!(
        (title_x - line_x).abs() <= 0.5,
        "the title starts at {title_x} dp, the lines at {line_x} dp"
    );
}

/// The demo plugin answering every notification access call with the state in `state`, and
/// recording whether the call asked.
fn answers_state(state: Arc<AtomicU8>) -> impl FnOnce(&TestNative) {
    move |native| {
        native.answer(DEMO, move |method, _| {
            assert_eq!(method, NOTIFICATIONS_ACCESS);
            Ok(vec![state.load(Ordering::SeqCst)])
        });
    }
}

#[test]
fn permission_card_shows_each_state() {
    let state = Arc::new(AtomicU8::new(PermissionState::Denied.to_wire()));
    let (mut app, native) =
        TestApp::with_native(alone(permission_card), answers_state(Arc::clone(&state)));
    assert_eq!(
        line_text(&mut app, "Notification access"),
        "Access: not read"
    );
    assert!(plugin_calls(&native).is_empty(), "nothing is read at build");
    let settings = button_finder("Open app settings");
    for (wire, shown) in [
        (PermissionState::Granted, "Access: Granted"),
        (PermissionState::Denied, "Access: Denied"),
        (PermissionState::NotDeclared, "Access: Not declared"),
    ] {
        state.store(wire.to_wire(), Ordering::SeqCst);
        press_button(&mut app, "Check notification access");
        assert_eq!(line_text(&mut app, "Notification access"), shown);
        let calls = plugin_calls(&native);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].payload, [0], "a check does not ask");
        assert!(!app.shows(&settings), "no settings button for {shown}");
    }
    state.store(PermissionState::Blocked.to_wire(), Ordering::SeqCst);
    press_button(&mut app, "Ask for access");
    assert_eq!(
        line_text(&mut app, "Notification access"),
        "Access: Blocked"
    );
    assert_eq!(plugin_calls(&native)[0].payload, [1], "a request asks");
    let _ = requests(&mut app);
    press_button(&mut app, "Open app settings");
    assert_eq!(requests(&mut app), [PlatformRequest::OpenAppSettings]);
    state.store(PermissionState::Granted.to_wire(), Ordering::SeqCst);
    press_button(&mut app, "Check notification access");
    assert!(!app.shows(&settings), "the button goes once granted");
}

#[test]
fn permission_card_shows_a_failed_read() {
    let (mut app, _native) = TestApp::with_native(alone(permission_card), |native| {
        native.answer(DEMO, |_, _| Ok(vec![0xEE]));
    });
    press_button(&mut app, "Check notification access");
    assert_eq!(
        line_text(&mut app, "Notification access"),
        "Access: the read failed"
    );
    let mut app = TestApp::new(alone(permission_card));
    press_button(&mut app, "Check notification access");
    assert_eq!(
        line_text(&mut app, "Notification access"),
        "Access: unavailable"
    );
}

/// The connectivity plugin's state: `bool online`, `bool metered`, `u8 kind`.
fn network(online: bool, metered: bool, kind: u8) -> Vec<u8> {
    let mut w = Writer::new();
    w.bool(online).bool(metered).u8(kind);
    w.finish()
}

#[test]
fn connectivity_card_follows_events() {
    let (mut app, _native) = TestApp::with_native(alone(connectivity_card), |native| {
        native.answer(CONNECTIVITY, |_, _| Ok(network(true, false, 1)));
    });
    app.settle();
    assert_eq!(
        line_text(&mut app, "Connectivity"),
        "Online, not metered, Wi-Fi"
    );
    for (state, shown) in [
        (network(true, true, 2), "Online, metered, cellular"),
        (network(false, false, 0), "Offline, not metered, none"),
        (network(true, false, 3), "Online, not metered, wired"),
        (network(false, true, 4), "Offline, metered, other"),
    ] {
        app.app().plugin_bridge().event(CONNECTIVITY, 1, state);
        app.settle();
        assert_eq!(line_text(&mut app, "Connectivity"), shown);
    }
}

#[test]
fn connectivity_card_without_a_half_is_not_known() {
    let mut app = TestApp::new(alone(connectivity_card));
    app.settle();
    assert_eq!(line_text(&mut app, "Connectivity"), "Not known");
}

/// A file picker reply of a picked file: version 1, picked, the name, the type, the size and
/// the bytes (`plugins/file-picker/wire-vectors.txt`, `pick-reply`).
fn picked(name: &str, file_type: &str, data: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    let size = u32::try_from(data.len()).expect("a test file fits a u32");
    w.u8(1).u8(1).str(name).str(file_type).u32(size);
    w.bytes(data);
    w.finish()
}

/// The file card's status line, or its name line once a file's lines show.
fn file_line(app: &mut TestApp) -> String {
    if app.shows(&line_finder("Name")) {
        line_text(app, "Name")
    } else {
        line_text(app, "File")
    }
}

/// Presses Pick and waits for the card's lines to change.
fn pick_and_wait(app: &mut TestApp) -> String {
    let before = file_line(app);
    let woken = wake_channel(app);
    press_button(app, "Pick");
    wait_until_changed(app, &woken, &before, file_line)
}

#[test]
fn file_card_shows_the_size_and_sum() {
    let reply = picked("fixture.bin", "application/octet-stream", &SUM_FIXTURE);
    let (mut app, native) = TestApp::with_native(alone(file_card), move |native| {
        native.answer(FILE_PICKER, move |_, _| Ok(reply.clone()));
    });
    assert_eq!(line_text(&mut app, "File"), "No file picked");
    assert_eq!(pick_and_wait(&mut app), "Name: fixture.bin");
    assert_eq!(
        line_text(&mut app, "Type"),
        "Type: application/octet-stream"
    );
    assert_eq!(line_text(&mut app, "Size"), "Size: 15 bytes");
    assert_eq!(
        line_text(&mut app, "Sum"),
        format!("Sum: {SUM_FIXTURE_VALUE}")
    );
    let calls = plugin_calls(&native);
    assert_eq!(calls.len(), 1, "one pick");
    assert!(calls[0].sensitive, "the file picker's channel is sensitive");
    app.assert_at_rest();
}

#[test]
fn file_card_shows_no_name_and_refusals() {
    let answer: Arc<Mutex<Result<Vec<u8>, PluginError>>> =
        Arc::new(Mutex::new(Ok(picked("", "text/plain", b"hi"))));
    let held = Arc::clone(&answer);
    let (mut app, _native) = TestApp::with_native(alone(file_card), move |native| {
        native.answer(FILE_PICKER, move |_, _| {
            held.lock().unwrap_or_else(PoisonError::into_inner).clone()
        });
    });
    assert_eq!(pick_and_wait(&mut app), "Name: (no name)");
    let refused = |code| {
        Err(PluginError::Plugin {
            code,
            message: "a fixed message".to_owned(),
        })
    };
    for (next, shown) in [
        (Ok(vec![1, 0]), "No file picked"),
        (refused(1), "File too large"),
        (refused(2), "File unreadable"),
    ] {
        // A named file is picked first, so each answer changes the card's lines.
        *answer.lock().unwrap_or_else(PoisonError::into_inner) =
            Ok(picked("fixture.bin", "text/plain", b"hi"));
        assert_eq!(pick_and_wait(&mut app), "Name: fixture.bin");
        *answer.lock().unwrap_or_else(PoisonError::into_inner) = next;
        assert_eq!(pick_and_wait(&mut app), shown);
    }
}

#[test]
fn file_card_without_a_half_is_unavailable() {
    let mut app = TestApp::new(alone(file_card));
    assert_eq!(pick_and_wait(&mut app), "File picker unavailable");
}

#[test]
fn the_sum_wraps_and_counts_unsigned() {
    assert_eq!(add_to_sum(0, &SUM_FIXTURE), SUM_FIXTURE_VALUE);
    assert_eq!(add_to_sum(0xFFFF_FFFF, &[0x02]), 1);
    assert_eq!(add_to_sum(0, &[0x80, 0xFF]), 383);
    let (head, tail) = SUM_FIXTURE.split_at(6);
    assert_eq!(add_to_sum(add_to_sum(0, head), tail), SUM_FIXTURE_VALUE);
}

#[test]
fn platform_cards_rest_without_frames() {
    let (mut app, _native) = TestApp::with_native(
        || {
            let looks = LookSwitch::new(SOFT, signal(Layout::Soft));
            column((
                actions_card(),
                values_card(looks),
                permission_card(),
                connectivity_card(),
                file_card(),
            ))
            .gap(SPACE.m)
            .padding(SPACE.l)
        },
        |native| native.answer(CONNECTIVITY, |_, _| Ok(network(true, false, 1))),
    );
    app.settle();
    app.assert_steady();
    press_button(&mut app, "Tap");
    let _ = requests(&mut app);
    app.assert_at_rest();
}

#[test]
fn a_haptic_tap_costs_its_pinned_count() {
    let mut app = TestApp::new(alone(actions_card));
    let tap = button_finder("Tap");
    let (x, y) = app.node(&tap).middle_dp();
    // A first tap and take, so what a tap grows once is grown.
    app.tap_at(x, y);
    assert_eq!(requests(&mut app), [PlatformRequest::Haptic(Haptic::Tap)]);
    let ((), ops) = heap::count(|| app.tap_at(x, y));
    assert_eq!(requests(&mut app), [PlatformRequest::Haptic(Haptic::Tap)]);
    // The finger's down and up through the app, the button's press, and the request queued in
    // the outbox, whose list the last take emptied: 11, read from the run.
    assert_eq!(ops, TAP_HEAP_OPS, "heap operations of one haptic tap");
}

#[test]
fn the_look_control_keeps_the_system_accent() {
    let kept = Rc::new(Cell::new(None));
    let probe = Rc::clone(&kept);
    let mut app = TestApp::new(move || {
        move |cx: &mut BuildCx| -> ElementId {
            let looks = LookSwitch::new(SOFT, signal(Layout::Soft));
            probe.set(Some((looks, theme_source(cx))));
            cx.element()
        }
    });
    let (looks, source) = kept.get().expect("the probe was built");
    let fill = |app: &mut TestApp| app.update(|| source.get().colors.primary_fill);
    let own = fill(&mut app);
    app.update(|| looks.use_system_accent(true, Some(SystemAccent::new(LIGHT, DARK))));
    // The Look control's "Glass" segment, then "Soft": each installs its look with the accent.
    app.update(|| looks.choose_at(0));
    assert_eq!(fill(&mut app), LIGHT, "Glass keeps the accent");
    app.update(|| looks.use_system_accent(false, Some(SystemAccent::new(LIGHT, DARK))));
    app.update(|| looks.choose_at(1));
    assert_eq!(fill(&mut app), own, "switched off, Soft has its own fill");
}

#[test]
fn the_platform_cards_follow_the_live_update_card() {
    let mut p = super::super::phone();
    p.open(super::PLUGINS);
    let mut headings: Vec<String> = Vec::new();
    for _ in 0..40 {
        let u = super::scroll_through(&mut p, "Plugins", 0).remove(0);
        for (_, n) in &u.nodes {
            if n.role() == accesskit::Role::Heading
                && let Some(label) = n.label()
                && !headings.iter().any(|h| h == label)
            {
                headings.push(label.to_owned());
            }
        }
        if headings.iter().any(|h| h == "Notifications") {
            break;
        }
        super::scroll_through(&mut p, "Plugins", 1);
    }
    let from = headings
        .iter()
        .position(|h| h == "Live update")
        .expect("the live update card");
    assert_eq!(
        headings[from..],
        [
            "Live update",
            "Platform actions",
            "Platform values",
            "Permission",
            "Connectivity",
            "File",
            "Notifications"
        ],
        "{headings:?}"
    );
}

/// The heap operations of a tap at the middle of the one node `find` matches, after one tap
/// there that grew what a tap grows once.
fn warmed_tap_ops(app: &mut TestApp, find: &Finder) -> u64 {
    let (x, y) = app.node(find).middle_dp();
    app.tap_at(x, y);
    app.settle();
    let _ = requests(app);
    let ((), ops) = heap::count(|| app.tap_at(x, y));
    ops
}

#[test]
fn an_accent_switch_tap_costs_its_pinned_count() {
    let mut app = values_app(phone_values());
    let switch = Finder::label("Use system accent");
    // Two warm taps, on and off, then the counted one turns it on again.
    let (x, y) = app.node(&switch).middle_dp();
    app.tap_at(x, y);
    app.settle();
    let ops = warmed_tap_ops(&mut app, &switch);
    assert_eq!(
        ops, SWITCH_TAP_HEAP_OPS,
        "heap operations of one switch tap"
    );
}

#[test]
fn a_permission_check_costs_its_pinned_count() {
    let state = Arc::new(AtomicU8::new(PermissionState::Granted.to_wire()));
    let (mut app, _native) = TestApp::with_native(alone(permission_card), answers_state(state));
    let ops = warmed_tap_ops(&mut app, &button_finder("Check notification access"));
    assert_eq!(ops, CHECK_TAP_HEAP_OPS, "heap operations of one check");
}

#[test]
fn a_connectivity_event_costs_its_pinned_count() {
    let (mut app, _native) = TestApp::with_native(alone(connectivity_card), |native| {
        native.answer(CONNECTIVITY, |_, _| Ok(network(true, false, 1)));
    });
    app.settle();
    let deliver = |app: &mut TestApp, state: Vec<u8>| {
        app.app().plugin_bridge().event(CONNECTIVITY, 1, state);
        heap::count(|| while app.app_mut().deliver_plugin() {}).1
    };
    let _ = deliver(&mut app, network(true, true, 2));
    app.settle();
    let ops = deliver(&mut app, network(false, false, 0));
    app.settle();
    assert_eq!(
        line_text(&mut app, "Connectivity"),
        "Offline, not metered, none"
    );
    assert_eq!(
        ops, EVENT_HEAP_OPS,
        "heap operations of one delivered event"
    );
}

/// Starts every thread the pool of `spawn` may have, and counts in `ended` the jobs that did it:
/// each waits for the others, so no thread takes two.
fn fill_pool(ended: &Rc<Cell<usize>>) {
    let all_run = Arc::new(Barrier::new(SPAWN_THREADS));
    for _ in 0..SPAWN_THREADS {
        let (all_run, ended) = (Arc::clone(&all_run), Rc::clone(ended));
        let started = spawn(
            move || {
                all_run.wait();
            },
            move |()| ended.set(ended.get() + 1),
        );
        assert!(started, "the pool takes the job");
    }
}

/// The pool is full before the count. A pick's thread wakes the test before it is idle again, so
/// with room in the pool the next tap starts a second thread now and then, and counts its start.
#[test]
fn a_pick_tap_costs_its_pinned_count() {
    let reply = picked("fixture.bin", "application/octet-stream", &SUM_FIXTURE);
    let ended = Rc::new(Cell::new(0));
    let filled = Rc::clone(&ended);
    let root = move || {
        fill_pool(&filled);
        alone(file_card)()
    };
    let (mut app, _native) = TestApp::with_native(root, move |native| {
        native.answer(FILE_PICKER, move |_, _| Ok(reply.clone()));
    });
    let woken = wake_channel(&mut app);
    app.settle();
    while ended.get() < SPAWN_THREADS {
        woken
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the pool's jobs end within the hang guard");
        app.settle();
    }
    assert_eq!(pick_and_wait(&mut app), "Name: fixture.bin");
    let pick = button_finder("Pick");
    let (x, y) = app.node(&pick).middle_dp();
    let woken = wake_channel(&mut app);
    let ((), ops) = heap::count(|| app.tap_at(x, y));
    // The second pick reads the same file: wait for its delivery, then for the lines.
    woken
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the pick's value arrives within the hang guard");
    app.settle();
    assert_eq!(
        line_text(&mut app, "Sum"),
        format!("Sum: {SUM_FIXTURE_VALUE}")
    );
    assert_eq!(ops, PICK_TAP_HEAP_OPS, "heap operations of one pick tap");
}
