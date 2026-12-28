//! The D-Bus client's settings, device-free: a fake of the portal's answers runs on the real
//! `framebind-dbus` thread and reports through the same `Client` as the bus code; the decoder
//! takes the values the bus code makes; the slot's settings reach `Env` through `HostCore`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use framebind_core::{BuildCx, Signal};
use framebind_host::AppConfig;
use framebind_host::host::Log;
use framebind_host::testing::{heap, lines, recording_log};
use std::cell::Cell;
use std::rc::Rc;

use super::settings::{
    APPEARANCE, Change, Decoded, GNOME_A11Y_INTERFACE, GNOME_INTERFACE, GNOME_WM_PREFERENCES,
    MAX_BUTTON_LAYOUT_BYTES, MAX_TEXT_SCALE, MAX_VARIANT_LAYERS, MIN_TEXT_SCALE, PORTAL_KEYS,
    POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED, PortalValue, SystemSettings, decode,
};
use super::*;
use crate::test_support::{Fixture, fixture_of};

/// The `Env` signals the settings write, kept from the app's root.
#[derive(Clone, Copy)]
struct Seen {
    system_dark: Signal<bool>,
    font_scale: Signal<f32>,
    increase_contrast: Signal<bool>,
    system_reduce_motion: Signal<bool>,
    power_saving: Signal<bool>,
}

/// A driver whose app's root keeps the `Env` signals the settings write.
fn settings_app() -> (Fixture, Seen) {
    let seen: Rc<Cell<Option<Seen>>> = Rc::default();
    let kept = Rc::clone(&seen);
    let config = AppConfig::new(move || {
        let kept = Rc::clone(&kept);
        move |cx: &mut BuildCx| {
            let env = cx.env();
            kept.set(Some(Seen {
                system_dark: env.system_dark,
                font_scale: env.font_scale,
                increase_contrast: env.increase_contrast,
                system_reduce_motion: env.system_reduce_motion,
                power_saving: env.power_saving,
            }));
            cx.element()
        }
    });
    let fixture = fixture_of(config);
    (fixture, seen.get().expect("the root was built"))
}

fn read<T: Clone + 'static>(fixture: &mut Fixture, signal: Signal<T>) -> T {
    fixture
        .driver
        .core
        .app_mut()
        .update(|| signal.get_untracked())
}

/// A slot whose wake hook counts its calls, and the count.
fn counted_slot() -> (Arc<SettingsSlot>, Arc<AtomicUsize>) {
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&wakes);
    let slot = SettingsSlot::new(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    (slot, wakes)
}

/// A client, its slot, the slot's wake count and the client's log.
type Fake = (
    Client,
    Arc<SettingsSlot>,
    Arc<AtomicUsize>,
    Arc<Mutex<Vec<String>>>,
);

/// A client over a counted slot, with its log.
fn client() -> Fake {
    let (slot, wakes) = counted_slot();
    let (log_lines, log) = recording_log();
    let client = Client::new(Arc::clone(&slot), Arc::new(log));
    (client, slot, wakes, log_lines)
}

/// The longest a test waits for the fake to reach its wait: a hang guard only.
const HANG_GUARD: std::time::Duration = std::time::Duration::from_secs(10);

/// Runs a fake of the portal on the `framebind-dbus` thread: `before` gives its answers, the
/// thread then waits for the stop as the bus code does, and `after` runs once the stop fired.
/// The host's close comes only after `before` is done. Returns the client's log.
fn run_fake(
    slot: &Arc<SettingsSlot>,
    before: impl FnOnce(&Client) + Send + 'static,
    after: impl FnOnce(&Client) + Send + 'static,
) -> Vec<String> {
    let (log_lines, log) = recording_log();
    let errors: Log = Arc::new(log);
    let (ready_tx, ready) = std::sync::mpsc::sync_channel(1);
    let mut thread =
        DbusThread::spawn(Arc::clone(slot), errors, HANG_GUARD, move |client, stop| {
            before(client);
            // A `before` that panics drops the sender, and the wait below ends at once.
            let _ = ready_tx.send(());
            stop.wait();
            after(client);
        });
    let _ = ready.recv_timeout(HANG_GUARD);
    thread.close();
    lines(&log_lines)
}

fn nothing(_: &Client) {}

fn color_scheme(value: u32) -> PortalValue {
    PortalValue::U32(value)
}

#[test]
fn a_dark_color_scheme_sets_system_dark() {
    let (mut fixture, seen) = settings_app();
    let (client, slot, _, _) = client();
    assert!(!read(&mut fixture, seen.system_dark), "light at start");
    client.value(APPEARANCE, "color-scheme", &color_scheme(1));
    assert!(slot.apply(&mut fixture.driver), "a change wants a frame");
    assert!(read(&mut fixture, seen.system_dark));
    client.value(APPEARANCE, "color-scheme", &color_scheme(2));
    assert!(slot.apply(&mut fixture.driver));
    assert!(!read(&mut fixture, seen.system_dark), "prefer light");
}

#[test]
fn a_read_answer_inside_two_variants_is_taken() {
    let twice = PortalValue::Variant(Box::new(PortalValue::Variant(Box::new(color_scheme(1)))));
    assert_eq!(
        decode(APPEARANCE, "color-scheme", &twice),
        Decoded::Change(Change::Dark(true))
    );
}

#[test]
fn a_value_wrapped_too_deep_is_refused() {
    let mut value = color_scheme(1);
    for _ in 0..=MAX_VARIANT_LAYERS {
        value = PortalValue::Variant(Box::new(value));
    }
    assert_eq!(decode(APPEARANCE, "color-scheme", &value), Decoded::Refused);
}

#[test]
fn a_value_of_the_wrong_type_is_refused() {
    let (mut fixture, seen) = settings_app();
    let (client, slot, wakes, log_lines) = client();
    client.value(APPEARANCE, "color-scheme", &PortalValue::Bool(true));
    client.value(GNOME_INTERFACE, "text-scaling-factor", &PortalValue::U32(2));
    client.value(GNOME_INTERFACE, "enable-animations", &PortalValue::U32(0));
    client.value(APPEARANCE, "accent-color", &PortalValue::F64(0.5));
    client.value(APPEARANCE, "contrast", &PortalValue::Other);
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "nothing reached the slot");
    assert!(slot.take().is_none());
    assert!(!slot.apply(&mut fixture.driver));
    assert!(!read(&mut fixture, seen.system_dark));
    assert_eq!(read(&mut fixture, seen.font_scale), 1.0);
    assert_eq!(
        lines(&log_lines),
        vec![REFUSED_LINE; 5],
        "fixed words, never the value"
    );
}

/// A value of the type each key the host reads has: the portal's documentation and GNOME's
/// schema.
fn typed_value(key: &str) -> PortalValue {
    match key {
        "accent-color" => PortalValue::Rgb(0.2, 0.4, 0.6),
        "text-scaling-factor" => PortalValue::F64(1.5),
        "enable-animations" => PortalValue::Bool(false),
        "high-contrast" => PortalValue::Bool(true),
        "button-layout" => PortalValue::Str("appmenu:minimize,maximize,close".to_owned()),
        _ => PortalValue::U32(1),
    }
}

#[test]
fn every_key_the_host_reads_has_a_decoder() {
    for (namespace, key) in PORTAL_KEYS {
        assert!(
            matches!(
                decode(namespace, key, &typed_value(key)),
                Decoded::Change(_)
            ),
            "{namespace} {key}"
        );
    }
}

#[test]
fn an_unknown_key_is_ignored() {
    let (client, slot, wakes, log_lines) = client();
    client.value(APPEARANCE, "button-placement", &PortalValue::Other);
    client.value("org.example.unknown", "color-scheme", &color_scheme(1));
    client.value(GNOME_INTERFACE, "gtk-theme", &PortalValue::Other);
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    assert!(slot.take().is_none());
    assert!(lines(&log_lines).is_empty(), "an unknown key logs nothing");
}

#[test]
fn an_undocumented_number_is_no_preference() {
    for key in ["color-scheme", "contrast", "reduced-motion"] {
        for number in [0, 2, 7, u32::MAX] {
            let Decoded::Change(change) = decode(APPEARANCE, key, &PortalValue::U32(number)) else {
                panic!("a number is a preference");
            };
            let mut settings = SystemSettings::default();
            settings.take(change);
            assert_eq!(settings, SystemSettings::default(), "{key}={number}");
        }
    }
}

#[test]
fn a_text_scale_outside_the_range_is_clamped() {
    let (mut fixture, seen) = settings_app();
    let (client, slot, _, log_lines) = client();
    assert_eq!(
        decode(
            GNOME_INTERFACE,
            "text-scaling-factor",
            &PortalValue::F64(9.0)
        ),
        Decoded::Change(Change::TextScale(MAX_TEXT_SCALE)),
        "held by the host, not left to the app"
    );
    client.value(
        GNOME_INTERFACE,
        "text-scaling-factor",
        &PortalValue::F64(9.0),
    );
    assert!(slot.apply(&mut fixture.driver));
    assert_eq!(read(&mut fixture, seen.font_scale), MAX_TEXT_SCALE);
    client.value(
        GNOME_INTERFACE,
        "text-scaling-factor",
        &PortalValue::F64(0.01),
    );
    assert!(slot.apply(&mut fixture.driver));
    assert_eq!(read(&mut fixture, seen.font_scale), MIN_TEXT_SCALE);
    client.value(
        GNOME_INTERFACE,
        "text-scaling-factor",
        &PortalValue::F64(1.25),
    );
    assert!(slot.apply(&mut fixture.driver));
    assert_eq!(read(&mut fixture, seen.font_scale), 1.25);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        client.value(
            GNOME_INTERFACE,
            "text-scaling-factor",
            &PortalValue::F64(bad),
        );
    }
    assert!(
        slot.take().is_none(),
        "a scale that is not a number is refused"
    );
    assert_eq!(read(&mut fixture, seen.font_scale), 1.25);
    assert_eq!(lines(&log_lines), vec![REFUSED_LINE], "once for the key");
}

#[test]
fn a_refused_value_is_logged_once_per_key() {
    let (client, _, _, log_lines) = client();
    for _ in 0..100 {
        client.value(APPEARANCE, "color-scheme", &PortalValue::Bool(true));
    }
    client.value(APPEARANCE, "contrast", &PortalValue::Other);
    client.value(APPEARANCE, "contrast", &PortalValue::Other);
    client.value(
        POWER_PROFILE_MONITOR,
        POWER_SAVER_ENABLED,
        &PortalValue::U32(1),
    );
    assert_eq!(
        lines(&log_lines),
        vec![REFUSED_LINE; 3],
        "a line per key, not per message"
    );
}

#[test]
fn a_scale_change_keeps_the_portals_values() {
    let (mut fixture, seen) = settings_app();
    let (client, slot, _, _) = client();
    client.value(
        GNOME_INTERFACE,
        "text-scaling-factor",
        &PortalValue::F64(1.5),
    );
    client.value(APPEARANCE, "color-scheme", &color_scheme(1));
    assert!(slot.apply(&mut fixture.driver));
    let scaled = framebind_host::driver::Configure {
        width: 2048,
        height: 1440,
        scale: 2.0,
        suspended: false,
    };
    fixture.configure(scaled, framebind_host::driver::testing::FRAME_NS * 300);
    assert_eq!(
        fixture.driver.core.density(),
        2.0,
        "the new scale reached the app"
    );
    assert_eq!(
        read(&mut fixture, seen.font_scale),
        1.5,
        "the portal's text scale stays"
    );
    assert!(read(&mut fixture, seen.system_dark), "and its dark setting");
}

#[test]
fn a_fractional_scale_keeps_the_portals_values() {
    use crate::wayland::outputs::Outputs;
    use crate::wayland::scale::WindowScale;
    let (mut fixture, seen) = settings_app();
    let (client, slot, _, _) = client();
    client.value(
        GNOME_INTERFACE,
        "text-scaling-factor",
        &PortalValue::F64(1.25),
    );
    client.value(APPEARANCE, "color-scheme", &color_scheme(1));
    assert!(slot.apply(&mut fixture.driver));
    let mut scale = WindowScale::new(true);
    let outputs = Outputs::default();
    for (step, scale_120ths) in [150_u32, 180, 150].into_iter().enumerate() {
        assert!(scale.fractional_scale(scale_120ths));
        let asked = scale.rescale(&outputs).unwrap_or_else(|| {
            scale.configure(framebind_host::driver::Configure::default(), &outputs)
        });
        let at = framebind_host::driver::testing::FRAME_NS * (300 + 10 * step as i64);
        fixture.configure(asked.configure, at);
        assert_eq!(
            fixture.driver.core.density(),
            scale_120ths as f32 / 120.0,
            "the window's scale reached the app"
        );
        assert_eq!(
            read(&mut fixture, seen.font_scale),
            1.25,
            "the portal's text scale stays at {scale_120ths}/120"
        );
        assert!(read(&mut fixture, seen.system_dark), "and its dark setting");
    }
}

#[test]
fn a_value_the_settings_hold_makes_no_wake() {
    let (client, slot, wakes, _) = client();
    client.value(APPEARANCE, "color-scheme", &color_scheme(0));
    client.value(
        GNOME_INTERFACE,
        "enable-animations",
        &PortalValue::Bool(true),
    );
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "the defaults again");
    assert!(slot.take().is_none());
}

#[test]
fn gnome_high_contrast_stands_in_for_a_missing_contrast() {
    let (mut fixture, seen) = settings_app();
    let (client, slot, _, _) = client();
    client.value(
        GNOME_A11Y_INTERFACE,
        "high-contrast",
        &PortalValue::Bool(true),
    );
    assert!(slot.apply(&mut fixture.driver));
    assert!(read(&mut fixture, seen.increase_contrast));
}

#[test]
fn the_first_read_ends_the_wait_for_it() {
    let (slot, _) = counted_slot();
    let (release_tx, release) = std::sync::mpsc::sync_channel::<()>(1);
    let (log_lines, log) = recording_log();
    let mut thread = DbusThread::spawn(
        Arc::clone(&slot),
        Arc::new(log),
        HANG_GUARD,
        move |client, stop| {
            let _ = release.recv_timeout(HANG_GUARD);
            client.value(APPEARANCE, "color-scheme", &color_scheme(1));
            client.first_read_done();
            stop.wait();
        },
    );
    assert!(
        !slot.wait_first_read(std::time::Duration::ZERO),
        "the read waits for the release"
    );
    release_tx.send(()).expect("the body waits for the release");
    assert!(slot.wait_first_read(HANG_GUARD));
    let mut expected = SystemSettings::default();
    expected.take(Change::Dark(true));
    assert_eq!(
        slot.take(),
        Some(expected),
        "the read's values are there for the first frame"
    );
    thread.close();
    assert!(lines(&log_lines).is_empty());
}

#[test]
fn no_portal_ends_the_wait_for_the_first_read() {
    let (slot, _) = counted_slot();
    let (_, log) = recording_log();
    let mut thread = DbusThread::spawn(
        Arc::clone(&slot),
        Arc::new(log),
        HANG_GUARD,
        |client, stop| {
            client.unavailable();
            stop.wait();
        },
    );
    assert!(
        slot.wait_first_read(HANG_GUARD),
        "the fallback ends the wait"
    );
    thread.close();
}

#[test]
fn a_thread_that_ends_ends_the_wait_and_so_does_the_close() {
    let (slot, _) = counted_slot();
    let log = run_fake(
        &slot,
        |_| panic!("the body panics before any read"),
        nothing,
    );
    assert_eq!(log, vec!["panic=dbus"]);
    assert!(slot.wait_first_read(HANG_GUARD));
    let (closed, _) = counted_slot();
    let (_, log) = recording_log();
    let mut thread =
        DbusThread::spawn(Arc::clone(&closed), Arc::new(log), HANG_GUARD, |_, stop| {
            stop.wait();
        });
    thread.close();
    assert!(closed.wait_first_read(std::time::Duration::ZERO));
}

#[test]
fn contrast_and_reduced_motion_reach_env() {
    let (mut fixture, seen) = settings_app();
    let (client, slot, _, _) = client();
    client.value(APPEARANCE, "contrast", &PortalValue::U32(1));
    client.value(APPEARANCE, "reduced-motion", &PortalValue::U32(1));
    assert!(slot.apply(&mut fixture.driver));
    assert!(read(&mut fixture, seen.increase_contrast));
    assert!(read(&mut fixture, seen.system_reduce_motion));
    client.value(APPEARANCE, "reduced-motion", &PortalValue::U32(0));
    assert!(slot.apply(&mut fixture.driver));
    assert!(!read(&mut fixture, seen.system_reduce_motion));
}

#[test]
fn animations_off_reduce_motion() {
    let (mut fixture, seen) = settings_app();
    let (client, slot, _, _) = client();
    client.value(
        GNOME_INTERFACE,
        "enable-animations",
        &PortalValue::Bool(false),
    );
    assert!(slot.apply(&mut fixture.driver));
    assert!(read(&mut fixture, seen.system_reduce_motion));
    client.value(
        GNOME_INTERFACE,
        "enable-animations",
        &PortalValue::Bool(true),
    );
    assert!(slot.apply(&mut fixture.driver));
    assert!(!read(&mut fixture, seen.system_reduce_motion));
}

#[test]
fn a_power_saver_profile_sets_power_saving() {
    let (mut fixture, seen) = settings_app();
    let (client, slot, _, _) = client();
    let on = PortalValue::Variant(Box::new(PortalValue::Bool(true)));
    client.value(POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED, &on);
    assert!(slot.apply(&mut fixture.driver));
    assert!(read(&mut fixture, seen.power_saving));
    client.value(
        POWER_PROFILE_MONITOR,
        POWER_SAVER_ENABLED,
        &PortalValue::Bool(false),
    );
    assert!(slot.apply(&mut fixture.driver));
    assert!(!read(&mut fixture, seen.power_saving));
}

#[test]
fn an_accent_is_kept_and_one_out_of_range_is_unset() {
    let decoded = |red| {
        decode(
            APPEARANCE,
            "accent-color",
            &PortalValue::Rgb(red, 0.5, 0.25),
        )
    };
    assert_eq!(
        decoded(1.0),
        Decoded::Change(Change::Accent(Some([1.0, 0.5, 0.25])))
    );
    assert_eq!(decoded(1.5), Decoded::Change(Change::Accent(None)));
    assert_eq!(decoded(f64::NAN), Decoded::Change(Change::Accent(None)));
    let mut settings = SystemSettings::default();
    settings.take(Change::Accent(Some([1.0, 0.5, 0.25])));
    assert_eq!(settings.accent(), Some([1.0, 0.5, 0.25]));
}

#[test]
fn values_before_a_take_make_one_wake_and_the_latest_wins() {
    let (client, slot, wakes, _) = client();
    client.value(APPEARANCE, "color-scheme", &color_scheme(1));
    client.value(APPEARANCE, "color-scheme", &color_scheme(0));
    client.value(APPEARANCE, "contrast", &PortalValue::U32(1));
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "one wake for the three");
    let mut expected = SystemSettings::default();
    expected.take(Change::HighContrast(true));
    assert_eq!(slot.take(), Some(expected), "the latest of each setting");
    assert!(slot.take().is_none(), "taken once");
    client.value(APPEARANCE, "color-scheme", &color_scheme(1));
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        2,
        "a value after the take wakes again"
    );
}

#[test]
fn a_take_with_nothing_new_allocates_nothing() {
    let (mut fixture, _) = settings_app();
    let (client, slot, _, _) = client();
    client.value(APPEARANCE, "color-scheme", &color_scheme(1));
    assert!(slot.apply(&mut fixture.driver));
    let ops = heap::ops_here(|| {
        assert!(!slot.apply(&mut fixture.driver));
    });
    assert_eq!(ops, 0, "a wake with no new setting touches no heap");
}

#[test]
fn a_signal_after_close_reaches_nothing() {
    let (slot, wakes) = counted_slot();
    let log = run_fake(
        &slot,
        |client| client.value(APPEARANCE, "color-scheme", &color_scheme(1)),
        |client| client.value(APPEARANCE, "contrast", &PortalValue::U32(1)),
    );
    assert!(log.is_empty(), "{log:?}");
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "only the value before the close"
    );
    let mut expected = SystemSettings::default();
    expected.take(Change::Dark(true));
    assert_eq!(
        slot.take(),
        Some(expected),
        "the contrast after the close is not there"
    );
}

#[test]
fn the_thread_ends_with_the_host() {
    let (slot, _) = counted_slot();
    let ended = Arc::new(AtomicBool::new(false));
    let name = Arc::new(Mutex::new(None));
    let (seen_end, seen_name) = (Arc::clone(&ended), Arc::clone(&name));
    let log = run_fake(
        &slot,
        move |_| {
            *seen_name.lock().expect("name lock") =
                std::thread::current().name().map(str::to_owned);
        },
        move |_| seen_end.store(true, Ordering::SeqCst),
    );
    assert!(ended.load(Ordering::SeqCst), "the close ended the body");
    assert!(log.is_empty(), "no late close: {log:?}");
    assert_eq!(
        name.lock().expect("name lock").as_deref(),
        Some(THREAD_NAME)
    );
}

/// Every lock is told, a repeated one too: the user's input ended the first for the app, and
/// `swaylock` never said that it was over.
#[test]
fn every_lock_reaches_the_ui_thread() {
    let (client, slot, wakes, _) = client();
    assert_eq!(slot.take_session_lock(), None);
    for wake in 1..=2 {
        client.session_locked(LockSource::Logind, true);
        client.session_locked(LockSource::GnomeScreenSaver, true);
        assert_eq!(wakes.load(Ordering::SeqCst), wake, "one wake for the two");
        assert!(slot.take().is_none(), "no setting changed");
        assert_eq!(slot.take_session_lock(), Some(true));
        assert_eq!(slot.take_session_lock(), None, "taken once");
    }
}

#[test]
fn a_session_is_unlocked_once_nobody_says_locked() {
    use LockSource::{FreedesktopScreenSaver, Logind};

    let mut locks = SessionLocks::default();
    assert_eq!(locks.says(Logind, false), None, "it was not locked");
    assert_eq!(locks.says(Logind, true), Some(true));
    assert_eq!(locks.says(FreedesktopScreenSaver, true), Some(true));
    assert_eq!(locks.says(FreedesktopScreenSaver, false), None);
    assert_eq!(locks.says(Logind, false), Some(false));
}

#[test]
fn the_last_word_on_the_lock_wins() {
    let (client, slot, _, _) = client();
    client.session_locked(LockSource::Logind, true);
    client.session_locked(LockSource::Logind, false);
    assert_eq!(slot.take_session_lock(), Some(false));
}

#[test]
fn a_lock_after_the_close_reaches_nothing() {
    let (slot, wakes) = counted_slot();
    run_fake(&slot, nothing, |client| {
        client.session_locked(LockSource::Logind, true);
    });
    assert_eq!(slot.take_session_lock(), None);
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
}

#[test]
fn a_second_close_does_nothing() {
    let (slot, _) = counted_slot();
    let (log_lines, log) = recording_log();
    let mut thread = DbusThread::spawn(Arc::clone(&slot), Arc::new(log), HANG_GUARD, |_, stop| {
        stop.wait()
    });
    thread.close();
    thread.close();
    drop(thread);
    assert!(lines(&log_lines).is_empty());
}

#[test]
fn a_missing_portal_and_a_dead_bus_log_the_defaults_once() {
    let (mut fixture, seen) = settings_app();
    let (slot, wakes) = counted_slot();
    let log = run_fake(
        &slot,
        |client| {
            // No portal on the bus, then the bus gone: both are the same fallback.
            client.unavailable();
            client.unavailable();
        },
        nothing,
    );
    assert_eq!(log, vec![DEFAULTS_LINE]);
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    assert!(!slot.apply(&mut fixture.driver), "the defaults stand");
    assert!(!read(&mut fixture, seen.system_dark));
    assert_eq!(read(&mut fixture, seen.font_scale), 1.0);
}

#[test]
fn a_panic_in_a_dbus_callback_loses_that_message_only() {
    let (slot, _) = counted_slot();
    let log = run_fake(
        &slot,
        |client| {
            client.value(APPEARANCE, "color-scheme", &color_scheme(1));
            client.guarded(|| panic!("a callback panics"));
            client.value(APPEARANCE, "contrast", &PortalValue::U32(1));
        },
        nothing,
    );
    assert_eq!(log, vec!["panic=dbus"], "the entry only, never the message");
    let mut expected = SystemSettings::default();
    expected.take(Change::Dark(true));
    expected.take(Change::HighContrast(true));
    assert_eq!(slot.take(), Some(expected), "the values around it arrived");
}

#[test]
fn a_thread_that_does_not_end_is_left_after_its_line() {
    let (slot, wakes) = counted_slot();
    let (log_lines, log) = recording_log();
    let (release_tx, release) = std::sync::mpsc::sync_channel::<()>(1);
    let (left_tx, left) = std::sync::mpsc::sync_channel(1);
    // A body that does not end on the stop: a fault the close must not wait for.
    let mut thread = DbusThread::spawn(
        Arc::clone(&slot),
        Arc::new(log),
        std::time::Duration::ZERO,
        move |client, _| {
            let _ = release.recv_timeout(HANG_GUARD);
            client.value(APPEARANCE, "color-scheme", &color_scheme(1));
            let _ = left_tx.send(());
        },
    );
    thread.close();
    assert_eq!(lines(&log_lines), vec![CLOSE_LATE_LINE]);
    release_tx.send(()).expect("the body waits for the release");
    left.recv_timeout(HANG_GUARD)
        .expect("the body ends once released");
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        0,
        "its value after the close reaches nothing"
    );
    assert!(slot.take().is_none());
}

#[test]
fn a_panicking_body_ends_the_thread() {
    let (slot, _) = counted_slot();
    let log = run_fake(&slot, |_| panic!("the body panics"), nothing);
    assert_eq!(log, vec!["panic=dbus"]);
}

/// The bus code on Linux, against buses this test makes: a path with no bus, an address of
/// another transport, and a socket that takes the connection and never answers. No session bus
/// is needed.
#[cfg(target_os = "linux")]
#[path = "../../../framebind-portal/tests/fixture/mod.rs"]
mod fixture;

#[cfg(target_os = "linux")]
mod bus {
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::str::FromStr;

    use framebind_portal::Bus;
    use zbus::Address;
    use zbus::OwnedVariant;

    use crate::test_support::{APP_ID, APP_ID_TURN};

    use super::following::Pauses;
    use super::*;

    /// The pauses before a lost bus is looked for, short.
    const SHORT: Pauses = Pauses::new(20, 200, 10_000);

    /// Waits until the log has `expected`, and nothing else.
    fn wait_lines(log_lines: &Arc<Mutex<Vec<String>>>, expected: &[&str]) {
        let begun = std::time::Instant::now();
        while lines(log_lines) != expected {
            let so_far = lines(log_lines);
            assert!(begun.elapsed() < HANG_GUARD, "{so_far:?} for {expected:?}");
            std::thread::yield_now();
        }
    }

    /// A path in the temporary folder for this test's socket, gone at the end.
    struct SocketPath(PathBuf);

    impl SocketPath {
        fn new(name: &str) -> SocketPath {
            let pid = std::process::id();
            SocketPath(std::env::temp_dir().join(format!("framebind-dbus-{pid}-{name}")))
        }

        fn address(&self) -> Address {
            let path = self
                .0
                .to_str()
                .expect("the temporary folder's path is UTF-8");
            Address::from_str(&format!("unix:path={path}")).expect("a unix address parses")
        }
    }

    impl Drop for SocketPath {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    /// They are moved about on the thread's stack before they run (`following`).
    #[test]
    fn the_threads_futures_are_small() {
        let (slot, _) = counted_slot();
        let (_, log) = recording_log();
        let client = Client::new(slot, Arc::new(log));
        let sizes = portal::sizes(&client, &Stop::default());
        assert!(sizes.iter().all(|bytes| *bytes <= 8_192), "{sizes:?}");
    }

    /// Starts the bus code on `address` on the `framebind-dbus` thread; the thread and the log.
    fn serve(address: Address) -> (DbusThread, Arc<Mutex<Vec<String>>>) {
        serve_with(address, HANG_GUARD)
    }

    /// [`serve`] whose close waits at most `close_wait`.
    fn serve_with(
        address: Address,
        close_wait: std::time::Duration,
    ) -> (DbusThread, Arc<Mutex<Vec<String>>>) {
        let (slot, _) = counted_slot();
        let (log_lines, log) = recording_log();
        let thread = DbusThread::spawn(slot, Arc::new(log), close_wait, move |client, stop| {
            portal::serve_at(&Bus::At(address), client, stop, SHORT);
        });
        (thread, log_lines)
    }

    #[test]
    fn the_bus_values_become_the_decoders_values() {
        use zbus::Variant;
        use zbus::wire::StructureBuilder;

        let deep = |layers: usize| {
            let mut value = Variant::U32(1);
            for _ in 0..layers {
                value = Variant::Variant(Box::new(value));
            }
            value
        };
        // A `Read` answer: the deserialized `v` still holds one variant.
        let read = portal::portal_value(&deep(1), 0);
        assert_eq!(read, PortalValue::Variant(Box::new(PortalValue::U32(1))));
        assert_eq!(
            decode(APPEARANCE, "color-scheme", &read),
            Decoded::Change(Change::Dark(true))
        );
        let too_deep = portal::portal_value(&deep(MAX_VARIANT_LAYERS + 1), 0);
        assert_eq!(
            decode(APPEARANCE, "color-scheme", &too_deep),
            Decoded::Refused
        );
        let rgb = StructureBuilder::new()
            .add_field(0.25_f64)
            .add_field(0.5_f64)
            .add_field(1.0_f64)
            .build()
            .expect("three fields make a structure");
        assert_eq!(
            portal::portal_value(&Variant::Structure(rgb), 0),
            PortalValue::Rgb(0.25, 0.5, 1.0)
        );
        let pair = StructureBuilder::new()
            .add_field(0.25_f64)
            .add_field(0.5_f64)
            .build()
            .expect("two fields make a structure");
        assert_eq!(
            portal::portal_value(&Variant::Structure(pair), 0),
            PortalValue::Other
        );
        assert_eq!(
            portal::portal_value(&Variant::from("dark"), 0),
            PortalValue::Str("dark".to_owned()),
            "a short string is copied for `button-layout`"
        );
        let long = "c".repeat(MAX_BUTTON_LAYOUT_BYTES + 1);
        assert_eq!(
            portal::portal_value(&Variant::from(long.as_str()), 0),
            PortalValue::Other,
            "a longer string is not copied"
        );
    }

    /// It is looked for again until the close, which waits for no pause.
    #[test]
    fn a_bus_that_is_not_there_is_logged_once() {
        let missing = SocketPath::new("missing");
        let (mut thread, log_lines) = serve_with(missing.address(), CLOSE_WAIT);
        wait_lines(&log_lines, &[DEFAULTS_LINE, SESSION_BUS_LINE]);
        // Several tries later.
        std::thread::sleep(std::time::Duration::from_millis(300));
        thread.close();
        assert_eq!(lines(&log_lines), [DEFAULTS_LINE, SESSION_BUS_LINE]);
    }

    #[test]
    fn an_address_of_another_transport_is_not_used() {
        let tcp = Address::from_str("tcp:host=127.0.0.1,port=9").expect("the address parses");
        // `zbus` takes this for an address only with its feature `unixexec`.
        let program = Address::from_str("unixexec:path=/bin/true").ok();
        for address in std::iter::once(tcp).chain(program) {
            let (mut thread, log_lines) = serve(address);
            wait_lines(&log_lines, &[DEFAULTS_LINE, SESSION_BUS_LINE]);
            thread.close();
        }
    }

    #[test]
    fn the_pauses_grow_to_their_cap_and_begin_again() {
        use std::time::Duration;

        let mut pauses = Pauses::OF_THE_HOST;
        let short = |pauses: &mut Pauses| pauses.after(Duration::from_secs(59));
        let grown: Vec<u32> = (0..8).map(|_| short(&mut pauses)).collect();
        let expected = [1, 2, 4, 8, 16, 32, 60, 60].map(|seconds| seconds * 1_000);
        assert_eq!(grown, expected);
        assert_eq!(pauses.after(Duration::from_secs(60)), 1_000, "it held");
        assert_eq!(short(&mut pauses), 2_000);
    }

    /// No thread of the process wakes in a pause, the one in the pause included.
    #[test]
    #[ignore = "runs in a process of its own: run with --ignored on Linux"]
    fn a_pause_wakes_no_thread() {
        if !super::fixture::is_alone("dbus::tests::bus::a_pause_wakes_no_thread") {
            return;
        }
        let missing = SocketPath::new("pause");
        let bus = Bus::At(missing.address());
        let (log_lines, log) = recording_log();
        let (slot, _) = counted_slot();
        let pauses = Pauses::new(60_000, 60_000, 1);
        let mut thread = DbusThread::spawn(slot, Arc::new(log), CLOSE_WAIT, move |client, stop| {
            portal::serve_system_at(&bus, client, stop, pauses);
        });
        wait_lines(&log_lines, &[SYSTEM_BUS_LINE]);
        std::thread::sleep(std::time::Duration::from_millis(500));
        let before = super::fixture::sleeps_of_others();
        std::thread::sleep(std::time::Duration::from_millis(2_000));
        assert_eq!(super::fixture::sleeps_of_others(), before);
        thread.close();
        assert_eq!(lines(&log_lines), [SYSTEM_BUS_LINE], "ended in the pause");
    }

    #[test]
    fn a_bus_that_never_answers_ends_with_the_close() {
        let socket = SocketPath::new("silent");
        let listener = UnixListener::bind(&socket.0).expect("the test's socket binds");
        let (mut thread, log_lines) = serve_with(socket.address(), CLOSE_WAIT);
        // The connection is taken and never answered: the thread waits in the handshake.
        let (taken_tx, taken) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let _ = taken_tx.send(listener.accept().map(|(stream, _)| stream));
        });
        let stream = taken
            .recv_timeout(HANG_GUARD)
            .expect("the bus code connects");
        thread.close();
        assert!(
            lines(&log_lines).is_empty(),
            "ended by the stop, within the host's close wait"
        );
        drop(stream);
    }

    /// A private `dbus-daemon`, killed when this drops.
    struct Daemon(std::process::Child);

    impl Drop for Daemon {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Starts a private session `dbus-daemon` and reads the address it prints.
    fn private_bus() -> (Daemon, Address) {
        use std::io::BufRead;

        let mut child = std::process::Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("dbus-daemon starts");
        let stdout = child.stdout.take().expect("the address pipe was asked for");
        let daemon = Daemon(child);
        let mut line = String::new();
        std::io::BufReader::new(stdout)
            .read_line(&mut line)
            .expect("dbus-daemon prints its address");
        let address = Address::from_str(line.trim()).expect("the printed address parses");
        (daemon, address)
    }

    /// The settings portal's `ReadAll` and `SettingChanged`, as the test serves them; each
    /// `ReadAll` is told on `reads`.
    struct FakeSettings {
        reads: std::sync::mpsc::SyncSender<()>,
    }

    #[zbus::interface(name = "org.freedesktop.portal.Settings")]
    impl FakeSettings {
        fn read_all(
            &self,
            namespaces: Vec<String>,
        ) -> std::collections::HashMap<String, std::collections::HashMap<String, OwnedVariant>>
        {
            let _ = self.reads.try_send(());
            let mut all = std::collections::HashMap::new();
            if namespaces.iter().any(|name| name == APPEARANCE) {
                let keys = [("color-scheme".to_owned(), OwnedVariant::from(1u32))];
                all.insert(APPEARANCE.to_owned(), keys.into_iter().collect());
            }
            if namespaces.iter().any(|name| name == GNOME_INTERFACE) {
                let keys = [("text-scaling-factor".to_owned(), OwnedVariant::from(1.5f64))];
                all.insert(GNOME_INTERFACE.to_owned(), keys.into_iter().collect());
            }
            all
        }

        #[zbus(signal)]
        async fn setting_changed(
            emitter: &zbus::object_server::SignalEmitter<'_>,
            namespace: &str,
            key: &str,
            value: zbus::Variant<'_>,
        ) -> zbus::Result<()>;
    }

    /// The power profile portal's property, as the test serves it.
    struct FakePowerProfiles;

    #[zbus::interface(name = "org.freedesktop.portal.PowerProfileMonitor")]
    impl FakePowerProfiles {
        #[zbus(property, name = "power-saver-enabled")]
        fn power_saver_enabled(&self) -> bool {
            true
        }
    }

    /// The portal's object.
    const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";

    /// The portal's registry, as the test serves it: the id it was told goes to `told`.
    struct FakeRegistry {
        told: std::sync::mpsc::SyncSender<String>,
    }

    #[zbus::interface(name = "org.freedesktop.host.portal.Registry")]
    impl FakeRegistry {
        fn register(
            &self,
            app_id: String,
            _options: std::collections::HashMap<String, OwnedVariant>,
        ) {
            let _ = self.told.try_send(app_id);
        }
    }

    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn the_portal_hears_the_apps_id_first() {
        // Another test of the process may have set it: the same one.
        let turn = APP_ID_TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = framebind_portal::set_app_id(APP_ID);
        drop(turn);
        let (_daemon, address) = private_bus();
        let (portal, reads) = fake_portal(&address);
        let (told_tx, told) = std::sync::mpsc::sync_channel(4);
        zbus::block_on(
            portal
                .object_server()
                .at(PORTAL_PATH, FakeRegistry { told: told_tx }),
        )
        .expect("the registry is served");
        let (mut thread, _) = serve(address);
        reads.recv_timeout(HANG_GUARD).expect("the client reads");
        // Told before the read came, so it waits for nothing.
        assert_eq!(told.try_recv().as_deref(), Ok(APP_ID));
        thread.close();
    }

    /// The fake portal on the bus at `address`, and its reads.
    fn fake_portal(address: &Address) -> (zbus::Connection, std::sync::mpsc::Receiver<()>) {
        let (reads_tx, reads) = std::sync::mpsc::sync_channel(4);
        let portal = zbus::block_on(async {
            zbus::connection::Builder::address(address.clone())
                .name("org.freedesktop.portal.Desktop")
                .serve_at(PORTAL_PATH, FakeSettings { reads: reads_tx })
                .serve_at(PORTAL_PATH, FakePowerProfiles)
                .build()
                .await
        })
        .expect("the fake portal is on the bus");
        (portal, reads)
    }

    /// How many connections the bus has, asked on `peer`.
    fn count_connections(peer: &zbus::Connection) -> usize {
        zbus::block_on(async {
            let bus = zbus::fdo::DBusProxy::new(peer).await?;
            let names = bus.list_names().await?;
            zbus::Result::Ok(names.iter().filter(|name| name.starts_with(':')).count())
        })
        .expect("the bus lists its names")
    }

    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn the_close_leaves_no_connection() {
        let (_daemon, address) = private_bus();
        let (portal, reads) = fake_portal(&address);
        let before = count_connections(&portal);
        let (mut thread, log_lines) = serve_with(address, CLOSE_WAIT);
        // The second read comes after the subscriptions: the signal streams are there.
        for _ in 0..2 {
            reads
                .recv_timeout(HANG_GUARD)
                .expect("the client reads twice");
        }
        assert_eq!(count_connections(&portal), before + 1);
        thread.close();
        assert!(lines(&log_lines).is_empty(), "ended within the close wait");
        // The bus sees the closed socket in its own time.
        let begun = std::time::Instant::now();
        while count_connections(&portal) > before {
            assert!(begun.elapsed() < HANG_GUARD, "the connection stays");
        }
    }

    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn a_fake_portal_on_a_private_bus_reaches_the_slot() {
        let (_daemon, address) = private_bus();
        let (portal, reads) = fake_portal(&address);
        let (wakes_tx, wakes) = std::sync::mpsc::sync_channel(8);
        let slot = SettingsSlot::new(Arc::new(move || {
            let _ = wakes_tx.try_send(());
        }));
        let (log_lines, log) = recording_log();
        let mut thread = DbusThread::spawn(Arc::clone(&slot), Arc::new(log), HANG_GUARD, {
            let address = address.clone();
            move |client, stop| portal::serve_at(&Bus::At(address), client, stop, SHORT)
        });
        assert!(slot.wait_first_read(HANG_GUARD), "the first read came");
        let mut expected = SystemSettings::default();
        expected.take(Change::Dark(true));
        expected.take(Change::TextScale(1.5));
        expected.take(Change::PowerSaver(true));
        assert_eq!(slot.take(), Some(expected));
        wakes
            .recv_timeout(HANG_GUARD)
            .expect("the first read's values woke the UI thread");
        // The second `ReadAll` comes after the subscriptions: a signal from then on arrives.
        for _ in 0..2 {
            reads
                .recv_timeout(HANG_GUARD)
                .expect("the client reads twice");
        }
        zbus::block_on(async {
            let settings = portal
                .object_server()
                .interface::<_, FakeSettings>(PORTAL_PATH)
                .await?;
            FakeSettings::setting_changed(
                settings.signal_emitter(),
                APPEARANCE,
                "contrast",
                zbus::Variant::U32(1),
            )
            .await
        })
        .expect("the change is sent");
        wakes
            .recv_timeout(HANG_GUARD)
            .expect("the change wakes the UI thread");
        expected.take(Change::HighContrast(true));
        assert_eq!(slot.take(), Some(expected));
        thread.close();
        assert!(lines(&log_lines).is_empty(), "{:?}", lines(&log_lines));
    }
    /// `systemd-logind`'s session, as the test serves it.
    struct FakeSession {
        locked: bool,
        /// How often the hint was read.
        hint_reads: AtomicUsize,
    }

    #[zbus::interface(name = "org.freedesktop.login1.Session")]
    impl FakeSession {
        #[zbus(property)]
        fn id(&self) -> String {
            "7".to_owned()
        }

        #[zbus(property)]
        fn locked_hint(&self) -> bool {
            self.hint_reads.fetch_add(1, Ordering::SeqCst);
            self.locked
        }

        #[zbus(signal)]
        async fn lock(emitter: &zbus::object_server::SignalEmitter<'_>) -> zbus::Result<()>;

        #[zbus(signal)]
        async fn unlock(emitter: &zbus::object_server::SignalEmitter<'_>) -> zbus::Result<()>;
    }

    /// The path of the session `7`, which its signals come from.
    const SESSION_PATH: &str = "/org/freedesktop/login1/session/_37";

    /// `systemd-logind`'s manager, which knows the session `7`.
    struct FakeLogind;

    #[zbus::interface(name = "org.freedesktop.login1.Manager")]
    impl FakeLogind {
        fn get_session(&self, id: String) -> zbus::fdo::Result<zbus::OwnedObjectPath> {
            if id != "7" {
                return Err(zbus::fdo::Error::Failed("no such session".to_owned()));
            }
            zbus::OwnedObjectPath::try_from(SESSION_PATH)
                .map_err(|_| zbus::fdo::Error::Failed("no path".to_owned()))
        }
    }

    /// A slot whose wakes come on a channel, and `body` on the `framebind-dbus` thread.
    fn follow(
        body: impl FnOnce(&Client, &Stop) + Send + 'static,
    ) -> (DbusThread, Arc<SettingsSlot>, std::sync::mpsc::Receiver<()>) {
        let (wakes_tx, wakes) = std::sync::mpsc::sync_channel(8);
        let slot = SettingsSlot::new(Arc::new(move || {
            let _ = wakes_tx.try_send(());
        }));
        let (_, log) = recording_log();
        let thread = DbusThread::spawn(Arc::clone(&slot), Arc::new(log), HANG_GUARD, body);
        (thread, slot, wakes)
    }

    /// Whether the UI thread is told that the session is `locked`: `tell` says it again until then,
    /// since nothing tells the test when the client has subscribed.
    fn hears(
        slot: &SettingsSlot,
        wakes: &std::sync::mpsc::Receiver<()>,
        locked: bool,
        tell: impl Fn() -> zbus::Result<()>,
    ) -> bool {
        let begun = std::time::Instant::now();
        while begun.elapsed() < HANG_GUARD {
            tell().expect("the signal is sent");
            let woken = wakes.recv_timeout(std::time::Duration::from_millis(50));
            // As the UI thread does: the take clears the wake owed.
            let _ = slot.take();
            if woken.is_ok() && slot.take_session_lock() == Some(locked) {
                return true;
            }
        }
        false
    }

    const LOGIND_SESSION: &str = "org.freedesktop.login1.Session";

    /// The fake `systemd-logind` on the bus at `address`.
    fn fake_logind(address: &Address) -> zbus::Connection {
        zbus::block_on(async {
            let session = || FakeSession {
                locked: false,
                hint_reads: AtomicUsize::new(0),
            };
            zbus::connection::Builder::address(address.clone())
                .name("org.freedesktop.login1")
                .serve_at("/org/freedesktop/login1", FakeLogind)
                .serve_at("/org/freedesktop/login1/session/auto", session())
                .serve_at(SESSION_PATH, session())
                .build()
                .await
        })
        .expect("the fake logind is on the bus")
    }

    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn logind_tells_of_the_sessions_lock() {
        let (_daemon, address) = private_bus();
        let logind = fake_logind(&address);
        let (mut thread, slot, wakes) = follow(move |client, stop| {
            portal::serve_system_at(&Bus::At(address), client, stop, SHORT);
        });
        let session = zbus::block_on(
            logind
                .object_server()
                .interface::<_, FakeSession>(SESSION_PATH),
        )
        .expect("the session is served");
        let emitter = session.signal_emitter();
        let lock = || zbus::block_on(FakeSession::lock(emitter));
        assert!(hears(&slot, &wakes, true, lock));
        let unlock = || zbus::block_on(FakeSession::unlock(emitter));
        assert!(hears(&slot, &wakes, false, unlock));
        // What GNOME's and KDE's lock screens set.
        let hint = || {
            zbus::block_on(async {
                session.get_mut().await.locked = true;
                session.get().await.locked_hint_changed(emitter).await
            })
        };
        assert!(hears(&slot, &wakes, true, hint));
        thread.close();
    }

    /// RUSTSEC-2026-0724: with `zbus` before 6.9.0 the host heard no lock after such a message.
    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn a_message_with_an_unknown_header_field_hides_no_lock() {
        let bus = super::fixture::TestBus::start();
        let relay = super::fixture::Relay::before(&bus);
        let logind = fake_logind(&bus.address);
        let address = relay.address.clone();
        let (mut thread, slot, wakes) = follow(move |client, stop| {
            portal::serve_system_at(&Bus::At(address), client, stop, SHORT);
        });
        let session = zbus::block_on(
            logind
                .object_server()
                .interface::<_, FakeSession>(SESSION_PATH),
        )
        .expect("the session is served");
        let emitter = session.signal_emitter();
        let lock = || zbus::block_on(FakeSession::lock(emitter));
        assert!(hears(&slot, &wakes, true, lock), "the host listens");
        let unlock = || zbus::block_on(FakeSession::unlock(emitter));
        assert!(hears(&slot, &wakes, false, unlock));
        let unknown = super::fixture::UNKNOWN_FIELD;
        let fields = [(2, LOGIND_SESSION), (3, "Odd"), (unknown, "later")];
        relay.pass_on(&super::fixture::raw_signal(0, SESSION_PATH, &fields));
        assert!(hears(&slot, &wakes, true, lock), "the host is deaf");
        thread.close();
    }

    /// `systemd-logind` behind a relay, and the host that follows it there.
    struct Gap {
        relay: super::fixture::Relay,
        logind: zbus::Connection,
        slot: Arc<SettingsSlot>,
        wakes: std::sync::mpsc::Receiver<()>,
        thread: DbusThread,
        _bus: super::fixture::TestBus,
    }

    impl Gap {
        fn new() -> Gap {
            Gap::with(SHORT)
        }

        fn with(pauses: Pauses) -> Gap {
            let bus = super::fixture::TestBus::start();
            let relay = super::fixture::Relay::before(&bus);
            let logind = fake_logind(&bus.address);
            let address = relay.address.clone();
            let (thread, slot, wakes) = follow(move |client, stop| {
                portal::serve_system_at(&Bus::At(address), client, stop, pauses);
            });
            Gap {
                relay,
                logind,
                slot,
                wakes,
                thread,
                _bus: bus,
            }
        }

        fn session(&self) -> zbus::object_server::InterfaceRef<FakeSession> {
            let server = self.logind.object_server();
            zbus::block_on(server.interface::<_, FakeSession>(SESSION_PATH))
                .expect("the session is served")
        }

        /// Whether the host hears `Lock` or `Unlock`.
        fn hears_ask(&self, locked: bool) -> bool {
            let session = self.session();
            hears(&self.slot, &self.wakes, locked, || {
                let emitter = session.signal_emitter();
                if locked {
                    zbus::block_on(FakeSession::lock(emitter))
                } else {
                    zbus::block_on(FakeSession::unlock(emitter))
                }
            })
        }

        /// Whether the host hears of a change of the hint.
        fn hears_hint(&self, locked: bool) -> bool {
            let session = self.session();
            hears(&self.slot, &self.wakes, locked, || {
                zbus::block_on(async {
                    session.get_mut().await.locked = locked;
                    let emitter = session.signal_emitter();
                    session.get().await.locked_hint_changed(emitter).await
                })
            })
        }

        /// Ends the host's connection, sets the hint with no signal, and waits until the host read
        /// it over a new one.
        fn come_back_to(&self, locked: bool) {
            let session = self.session();
            self.relay.cut();
            zbus::block_on(async { session.get_mut().await.locked = locked });
            let reads =
                || zbus::block_on(async { session.get().await.hint_reads.load(Ordering::SeqCst) });
            let before = reads();
            let begun = std::time::Instant::now();
            while reads() == before {
                assert!(begun.elapsed() < HANG_GUARD, "the host reads the hint");
                std::thread::yield_now();
            }
        }

        /// What the UI thread is told within `ms` milliseconds.
        fn told_within(&self, ms: u64) -> Option<bool> {
            let begun = std::time::Instant::now();
            while begun.elapsed() < std::time::Duration::from_millis(ms) {
                let _ = self
                    .wakes
                    .recv_timeout(std::time::Duration::from_millis(10));
                let _ = self.slot.take();
                if let Some(locked) = self.slot.take_session_lock() {
                    return Some(locked);
                }
            }
            None
        }
    }

    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn a_lock_told_while_the_bus_was_lost_is_heard() {
        let mut gap = Gap::new();
        assert!(gap.hears_ask(true));
        assert!(gap.hears_ask(false));
        gap.come_back_to(true);
        assert_eq!(gap.told_within(10_000), Some(true));
        assert!(gap.hears_ask(false), "and it is followed on");
        gap.thread.close();
    }

    /// GNOME's and KDE's lock screens set the hint, so its word ends the lock that it told.
    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn an_unlock_told_while_the_bus_was_lost_is_heard() {
        let mut gap = Gap::new();
        assert!(gap.hears_hint(true));
        gap.come_back_to(false);
        assert_eq!(gap.told_within(10_000), Some(false));
        gap.thread.close();
    }

    /// `swaylock` sets no hint: "not locked" is no word of its.
    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn a_lost_bus_ends_no_lock_that_was_asked_for() {
        let mut gap = Gap::new();
        assert!(gap.hears_ask(true));
        gap.come_back_to(false);
        assert_eq!(gap.told_within(300), None, "the app stays masked");
        assert!(gap.hears_ask(false), "until the word comes");
        gap.thread.close();
    }

    /// Pauses with a grace that ends long before the first try.
    const LONG_LOST: Pauses = Pauses::new(600, 600, 50);

    /// A lock could be told in the gap, so the app is masked, once, until the hint was read.
    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn a_long_loss_while_unlocked_counts_as_a_lock() {
        let mut gap = Gap::with(LONG_LOST);
        assert!(gap.hears_ask(true));
        assert!(gap.hears_ask(false));
        gap.relay.cut();
        assert_eq!(gap.told_within(400), Some(true));
        assert_eq!(gap.told_within(10_000), Some(false), "the hint was read");
        gap.thread.close();
    }

    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn a_long_loss_while_locked_ends_no_lock() {
        let mut gap = Gap::with(LONG_LOST);
        assert!(gap.hears_ask(true));
        gap.come_back_to(false);
        let _ = gap.told_within(1);
        assert_eq!(gap.told_within(300), None);
        assert!(gap.hears_ask(false), "until the word comes");
        gap.thread.close();
    }

    /// The tests above with a loss in the grace say the same of what else is told.
    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn a_short_loss_tells_nothing() {
        let mut gap = Gap::new();
        assert!(gap.hears_ask(true));
        assert!(gap.hears_ask(false));
        gap.come_back_to(false);
        assert_eq!(gap.told_within(300), None);
        gap.thread.close();
    }

    #[test]
    fn a_system_bus_that_was_never_there_masks_nothing() {
        let missing = SocketPath::new("never");
        let bus = Bus::At(missing.address());
        let (mut thread, slot, wakes) = follow(move |client, stop| {
            portal::serve_system_at(&bus, client, stop, Pauses::new(20, 20, 1));
        });
        assert!(
            wakes
                .recv_timeout(std::time::Duration::from_millis(300))
                .is_err()
        );
        assert_eq!(slot.take_session_lock(), None);
        thread.close();
    }

    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn a_system_bus_that_comes_late_is_followed() {
        let mut bus = super::fixture::TestBus::start();
        let address = bus.lasting_address();
        bus.stop();
        let (wakes_tx, wakes) = std::sync::mpsc::sync_channel(8);
        let slot = SettingsSlot::new(Arc::new(move || {
            let _ = wakes_tx.try_send(());
        }));
        let (log_lines, log) = recording_log();
        let mut thread = DbusThread::spawn(Arc::clone(&slot), Arc::new(log), HANG_GUARD, {
            let bus = Bus::At(address.clone());
            move |client, stop| portal::serve_system_at(&bus, client, stop, SHORT)
        });
        wait_lines(&log_lines, &[SYSTEM_BUS_LINE]);
        bus.restart();
        // The host finds a bus with no `logind` first.
        wait_lines(&log_lines, &[SYSTEM_BUS_LINE, NO_LOGIND_LINE]);
        let logind = fake_logind(&address);
        let session = zbus::block_on(
            logind
                .object_server()
                .interface::<_, FakeSession>(SESSION_PATH),
        )
        .expect("the session is served");
        let lock = || zbus::block_on(FakeSession::lock(session.signal_emitter()));
        assert!(hears(&slot, &wakes, true, lock));
        thread.close();
        assert_eq!(lines(&log_lines), [SYSTEM_BUS_LINE, NO_LOGIND_LINE]);
    }

    /// Signals of a foreign program that fill `zbus`'s queue of the first stream, while the host
    /// waits for the second: with the first one unread, the answer behind them was never read.
    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn a_flood_between_the_subscriptions_hides_no_lock() {
        let bus = super::fixture::TestBus::start();
        let fields = [(2, LOGIND_SESSION), (3, "Lock"), (7, ":1.99")];
        let flood = super::fixture::raw_signal(0, SESSION_PATH, &fields).repeat(500);
        // The second match rule is the first to name the member.
        let relay = super::fixture::Relay::flooding(&bus, "member='PropertiesChanged'", flood);
        let logind = fake_logind(&bus.address);
        let address = relay.address.clone();
        let (log_lines, log) = recording_log();
        let (wakes_tx, wakes) = std::sync::mpsc::sync_channel(8);
        let slot = SettingsSlot::new(Arc::new(move || {
            let _ = wakes_tx.try_send(());
        }));
        let mut thread = DbusThread::spawn(
            Arc::clone(&slot),
            Arc::new(log),
            HANG_GUARD,
            move |client, stop| portal::serve_system_at(&Bus::At(address), client, stop, SHORT),
        );
        let session = zbus::block_on(
            logind
                .object_server()
                .interface::<_, FakeSession>(SESSION_PATH),
        )
        .expect("the session is served");
        let lock = || zbus::block_on(FakeSession::lock(session.signal_emitter()));
        assert!(hears(&slot, &wakes, true, lock));
        thread.close();
        assert!(lines(&log_lines).is_empty(), "over the first connection");
    }

    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn a_portal_that_comes_late_is_read() {
        let (_daemon, address) = private_bus();
        let (log_lines, log) = recording_log();
        let (slot, _) = counted_slot();
        let mut thread = DbusThread::spawn(Arc::clone(&slot), Arc::new(log), HANG_GUARD, {
            let address = address.clone();
            move |client, stop| portal::serve_at(&Bus::At(address), client, stop, SHORT)
        });
        wait_lines(&log_lines, &[DEFAULTS_LINE]);
        // The host waits for the name's owner by then.
        std::thread::sleep(std::time::Duration::from_millis(300));
        let (_portal, reads) = fake_portal(&address);
        for _ in 0..2 {
            reads.recv_timeout(HANG_GUARD).expect("the host reads");
        }
        thread.close();
        assert_eq!(lines(&log_lines), [DEFAULTS_LINE]);
    }

    /// The screen saver of KDE's lock screen, as the test serves it.
    struct FakeScreenSaver;

    #[zbus::interface(name = "org.freedesktop.ScreenSaver")]
    impl FakeScreenSaver {
        #[zbus(signal)]
        async fn active_changed(
            emitter: &zbus::object_server::SignalEmitter<'_>,
            active: bool,
        ) -> zbus::Result<()>;
    }

    /// On a session bus with no portal, whose end does not end the following of the lock.
    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn a_screen_saver_tells_of_the_lock() {
        let (_daemon, address) = private_bus();
        let path = "/org/freedesktop/ScreenSaver";
        let saver = zbus::block_on(async {
            zbus::connection::Builder::address(address.clone())
                .name("org.freedesktop.ScreenSaver")
                .serve_at(path, FakeScreenSaver)
                .build()
                .await
        })
        .expect("the fake screen saver is on the bus");
        let (mut thread, slot, wakes) = follow(move |client, stop| {
            portal::serve_at(&Bus::At(address), client, stop, SHORT);
        });
        let served = zbus::block_on(saver.object_server().interface::<_, FakeScreenSaver>(path))
            .expect("the saver is served");
        let emitter = served.signal_emitter();
        for active in [true, false] {
            let tell = || zbus::block_on(FakeScreenSaver::active_changed(emitter, active));
            assert!(hears(&slot, &wakes, active, tell));
        }
        thread.close();
    }
}

fn layout(text: &str) -> PortalValue {
    PortalValue::Variant(Box::new(PortalValue::Str(text.to_owned())))
}

#[test]
fn the_button_layout_is_read() {
    let (client, slot, wakes, log_lines) = client();
    client.value(
        GNOME_WM_PREFERENCES,
        "button-layout",
        &layout("close,minimize:maximize"),
    );
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    let settings = slot.take().expect("a value came");
    assert_eq!(
        settings.buttons(),
        framebind_core::ButtonLayout::parse("close,minimize:maximize")
    );
    assert!(lines(&log_lines).is_empty());
}

#[test]
fn a_button_layout_change_replaces_it() {
    let (client, slot, wakes, _) = client();
    client.value(
        GNOME_WM_PREFERENCES,
        "button-layout",
        &layout(":minimize,close"),
    );
    let _ = slot.take();
    client.value(GNOME_WM_PREFERENCES, "button-layout", &layout("close:"));
    assert_eq!(wakes.load(Ordering::SeqCst), 2, "the change wakes again");
    let settings = slot.take().expect("the change came");
    assert_eq!(
        settings.buttons(),
        framebind_core::ButtonLayout::parse("close:")
    );
}

#[test]
fn a_missing_button_layout_keeps_close_only() {
    let (client, slot, _, _) = client();
    assert_eq!(
        SystemSettings::default().buttons(),
        framebind_core::ButtonLayout::CLOSE_ONLY
    );
    client.value(APPEARANCE, "color-scheme", &color_scheme(1));
    let settings = slot.take().expect("a value came");
    assert_eq!(settings.buttons(), framebind_core::ButtonLayout::CLOSE_ONLY);
}

#[test]
fn a_malformed_button_layout_is_refused() {
    let (client, slot, wakes, log_lines) = client();
    client.value(
        GNOME_WM_PREFERENCES,
        "button-layout",
        &PortalValue::Bool(true),
    );
    let long = "close,".repeat(MAX_BUTTON_LAYOUT_BYTES / 6 + 1);
    assert!(long.len() > MAX_BUTTON_LAYOUT_BYTES);
    client.value(GNOME_WM_PREFERENCES, "button-layout", &layout(&long));
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "nothing reached the slot");
    assert!(slot.take().is_none());
    assert_eq!(lines(&log_lines), vec![REFUSED_LINE], "once for the key");
    // Unknown names count for nothing: a layout with no button, not an error.
    assert_eq!(
        decode(
            GNOME_WM_PREFERENCES,
            "button-layout",
            &layout("icon,\u{0}:spacer")
        ),
        Decoded::Change(Change::Buttons(framebind_core::ButtonLayout::parse("")))
    );
}

#[test]
fn the_power_saver_and_the_button_layout_log_their_own_refusals() {
    let (client, _, _, log_lines) = client();
    client.value(GNOME_WM_PREFERENCES, "button-layout", &PortalValue::U32(1));
    client.value(
        POWER_PROFILE_MONITOR,
        POWER_SAVER_ENABLED,
        &PortalValue::U32(1),
    );
    assert_eq!(lines(&log_lines), vec![REFUSED_LINE; 2], "a bit per key");
}

#[test]
fn the_same_button_layout_makes_no_wake_or_frame() {
    let (mut fixture, _) = settings_app();
    let (client, slot, wakes, _) = client();
    // GNOME's default, written another way: the layout the settings hold already.
    client.value(
        GNOME_WM_PREFERENCES,
        "button-layout",
        &layout("appmenu:close"),
    );
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "no wake at rest");
    assert!(slot.take().is_none());
    // The frame the shell sets with the same layout again changes nothing in the app.
    let mut frame = framebind_core::WindowFrame::default();
    frame.buttons = framebind_core::ButtonLayout::parse("close:minimize");
    assert!(fixture.driver.core.window_frame(frame));
    frame.buttons = framebind_core::ButtonLayout::parse("close:minimize");
    assert!(!fixture.driver.core.window_frame(frame), "no frame owed");
}
