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
#[test]
fn a_screen_reader_that_comes_on_wakes_once_and_is_taken() {
    let (client, slot, wakes, log_lines) = client();
    client.screen_reader(&PortalValue::Bool(true));
    client.screen_reader(&PortalValue::Bool(true));
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "a repeated word wakes nothing"
    );
    let _ = slot.take();
    assert_eq!(slot.take_screen_reader(), Some(true));
    assert_eq!(slot.take_screen_reader(), None, "taken once");
    client.screen_reader(&PortalValue::Variant(Box::new(PortalValue::Bool(false))));
    let _ = slot.take();
    assert_eq!(
        slot.take_screen_reader(),
        Some(false),
        "a `Get` answer's variant"
    );
    assert!(lines(&log_lines).is_empty());
}

#[test]
fn no_screen_reader_at_rest_wakes_nothing() {
    let (client, slot, wakes, _) = client();
    client.screen_reader(&PortalValue::Bool(false));
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "off is the start: no wake");
    assert_eq!(slot.take_screen_reader(), None);
}

#[test]
fn a_malformed_screen_reader_switch_is_refused_once() {
    let (client, slot, wakes, log_lines) = client();
    let deep = PortalValue::Variant(Box::new(PortalValue::Variant(Box::new(PortalValue::Bool(
        true,
    )))));
    for value in [
        PortalValue::U32(1),
        PortalValue::Str("true".to_owned()),
        PortalValue::Other,
        deep,
    ] {
        client.screen_reader(&value);
    }
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "nothing changes");
    assert_eq!(slot.take_screen_reader(), None);
    assert_eq!(lines(&log_lines), vec![REFUSED_LINE], "logged once");
}

#[test]
fn a_screen_reader_after_the_close_reaches_nothing() {
    let (client, slot, wakes, _) = client();
    slot.close();
    client.screen_reader(&PortalValue::Bool(true));
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    assert_eq!(slot.take_screen_reader(), None);
}

mod bus {
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::str::FromStr;

    use framebind_portal::Bus;
    use zbus::Address;
    use zbus::zvariant::OwnedValue;

    use crate::test_support::{APP_ID, APP_ID_TURN};

    use super::*;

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
            portal::serve_at(&Bus::At(address), client, stop);
        });
        (thread, log_lines)
    }

    #[test]
    fn the_bus_values_become_the_decoders_values() {
        use zbus::zvariant::{StructureBuilder, Value};

        let deep = |layers: usize| {
            let mut value = Value::U32(1);
            for _ in 0..layers {
                value = Value::Value(Box::new(value));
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
            portal::portal_value(&Value::Structure(rgb), 0),
            PortalValue::Rgb(0.25, 0.5, 1.0)
        );
        let pair = StructureBuilder::new()
            .add_field(0.25_f64)
            .add_field(0.5_f64)
            .build()
            .expect("two fields make a structure");
        assert_eq!(
            portal::portal_value(&Value::Structure(pair), 0),
            PortalValue::Other
        );
        assert_eq!(
            portal::portal_value(&Value::from("dark"), 0),
            PortalValue::Str("dark".to_owned()),
            "a short string is copied for `button-layout`"
        );
        let long = "c".repeat(MAX_BUTTON_LAYOUT_BYTES + 1);
        assert_eq!(
            portal::portal_value(&Value::from(long.as_str()), 0),
            PortalValue::Other,
            "a longer string is not copied"
        );
    }

    #[test]
    fn a_bus_that_is_not_there_logs_the_defaults_and_ends() {
        let missing = SocketPath::new("missing");
        let (mut thread, log_lines) = serve(missing.address());
        assert!(
            thread.ended_within(HANG_GUARD),
            "the thread ends on its own"
        );
        thread.close();
        assert_eq!(lines(&log_lines), vec![DEFAULTS_LINE]);
    }

    #[test]
    fn an_address_of_another_transport_is_not_used() {
        for address in ["unixexec:path=/bin/true", "tcp:host=127.0.0.1,port=9"] {
            let address = Address::from_str(address).expect("the address parses");
            let (mut thread, log_lines) = serve(address);
            assert!(thread.ended_within(HANG_GUARD));
            thread.close();
            assert_eq!(lines(&log_lines), vec![DEFAULTS_LINE]);
        }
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
        ) -> std::collections::HashMap<String, std::collections::HashMap<String, OwnedValue>>
        {
            let _ = self.reads.try_send(());
            let mut all = std::collections::HashMap::new();
            if namespaces.iter().any(|name| name == APPEARANCE) {
                let keys = [("color-scheme".to_owned(), OwnedValue::from(1u32))];
                all.insert(APPEARANCE.to_owned(), keys.into_iter().collect());
            }
            if namespaces.iter().any(|name| name == GNOME_INTERFACE) {
                let keys = [("text-scaling-factor".to_owned(), OwnedValue::from(1.5f64))];
                all.insert(GNOME_INTERFACE.to_owned(), keys.into_iter().collect());
            }
            all
        }

        #[zbus(signal)]
        async fn setting_changed(
            emitter: &zbus::object_server::SignalEmitter<'_>,
            namespace: &str,
            key: &str,
            value: zbus::zvariant::Value<'_>,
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
            _options: std::collections::HashMap<String, OwnedValue>,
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
            zbus::connection::Builder::address(address.clone())?
                .name("org.freedesktop.portal.Desktop")?
                .serve_at(PORTAL_PATH, FakeSettings { reads: reads_tx })?
                .serve_at(PORTAL_PATH, FakePowerProfiles)?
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
            move |client, stop| portal::serve_at(&Bus::At(address), client, stop)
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
                zbus::zvariant::Value::U32(1),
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
    }

    #[zbus::interface(name = "org.freedesktop.login1.Session")]
    impl FakeSession {
        #[zbus(property)]
        fn id(&self) -> String {
            "7".to_owned()
        }

        #[zbus(property)]
        fn locked_hint(&self) -> bool {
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
        fn get_session(&self, id: String) -> zbus::fdo::Result<zbus::zvariant::OwnedObjectPath> {
            if id != "7" {
                return Err(zbus::fdo::Error::Failed("no such session".to_owned()));
            }
            zbus::zvariant::OwnedObjectPath::try_from(SESSION_PATH)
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

    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn logind_tells_of_the_sessions_lock() {
        let (_daemon, address) = private_bus();
        let logind = zbus::block_on(async {
            let session = || FakeSession { locked: false };
            zbus::connection::Builder::address(address.clone())?
                .name("org.freedesktop.login1")?
                .serve_at("/org/freedesktop/login1", FakeLogind)?
                .serve_at("/org/freedesktop/login1/session/auto", session())?
                .serve_at(SESSION_PATH, session())?
                .build()
                .await
        })
        .expect("the fake logind is on the bus");
        let (mut thread, slot, wakes) = follow(move |client, stop| {
            portal::serve_system_at(&Bus::At(address), client, stop);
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
            zbus::connection::Builder::address(address.clone())?
                .name("org.freedesktop.ScreenSaver")?
                .serve_at(path, FakeScreenSaver)?
                .build()
                .await
        })
        .expect("the fake screen saver is on the bus");
        let (mut thread, slot, wakes) = follow(move |client, stop| {
            portal::serve_at(&Bus::At(address), client, stop);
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

    /// The accessibility bus's switch, as the test serves it.
    struct FakeStatus {
        enabled: bool,
    }

    #[zbus::interface(name = "org.a11y.Status")]
    impl FakeStatus {
        #[zbus(property)]
        fn is_enabled(&self) -> bool {
            self.enabled
        }
    }

    /// A `PropertiesChanged` signal of `interface` with `changed`.
    fn properties_changed(
        interface: &str,
        changed: &[(&str, zbus::zvariant::Value<'_>)],
    ) -> zbus::message::Message {
        let changed: std::collections::HashMap<&str, &zbus::zvariant::Value<'_>> =
            changed.iter().map(|(name, value)| (*name, value)).collect();
        zbus::message::Message::signal(
            "/org/a11y/bus",
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
        )
        .expect("a signal's header")
        .build(&(interface, changed, Vec::<&str>::new()))
        .expect("a signal's body")
    }

    #[test]
    fn only_is_enabled_of_the_status_interface_switches() {
        use zbus::zvariant::Value;

        let (client, slot, wakes, log_lines) = client();
        let other = properties_changed("org.a11y.Other", &[("IsEnabled", Value::Bool(true))]);
        a11y_status::status_changed(&other, &client);
        let missing = properties_changed(
            "org.a11y.Status",
            &[("ScreenReaderEnabled", Value::Bool(true))],
        );
        a11y_status::status_changed(&missing, &client);
        assert_eq!(
            wakes.load(Ordering::SeqCst),
            0,
            "another interface or property changes nothing"
        );
        assert_eq!(slot.take_screen_reader(), None);
        let on = properties_changed("org.a11y.Status", &[("IsEnabled", Value::Bool(true))]);
        a11y_status::status_changed(&on, &client);
        let _ = slot.take();
        assert_eq!(slot.take_screen_reader(), Some(true));
        assert!(lines(&log_lines).is_empty(), "nothing refused");
    }

    /// The path of a real desktop's first screen reader: the launcher is not on the bus when the
    /// thread subscribes, and comes later with the switch on. On the host's own `framebind-dbus`
    /// thread, with its stack, where a GitHub run overflowed (2026-12-28).
    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn a_launcher_that_comes_later_switches_on_the_hosts_thread() {
        let (_daemon, address) = private_bus();
        let (wakes_tx, wakes) = std::sync::mpsc::sync_channel(8);
        let slot = SettingsSlot::new(Arc::new(move || {
            let _ = wakes_tx.try_send(());
        }));
        let (log_lines, log) = recording_log();
        let mut thread = DbusThread::spawn(Arc::clone(&slot), Arc::new(log), HANG_GUARD, {
            let address = address.clone();
            move |client, stop| portal::serve_at(&Bus::At(address), client, stop)
        });
        // Time for the subscription with no owner, a hang guard only.
        std::thread::sleep(std::time::Duration::from_millis(500));
        let status = zbus::block_on(async {
            zbus::connection::Builder::address(address.clone())?
                .serve_at("/org/a11y/bus", FakeStatus { enabled: false })?
                .name("org.a11y.Bus")?
                .build()
                .await
        })
        .expect("the fake launcher comes on the bus");
        zbus::block_on(async {
            let iface = status
                .object_server()
                .interface::<_, FakeStatus>("/org/a11y/bus")
                .await?;
            let mut fake = iface.get_mut().await;
            fake.enabled = true;
            fake.is_enabled_changed(iface.signal_emitter()).await
        })
        .expect("the switch is turned on");
        wakes
            .recv_timeout(HANG_GUARD)
            .expect("the switch woke the UI thread");
        let _ = slot.take();
        assert_eq!(slot.take_screen_reader(), Some(true));
        thread.close();
        assert!(!lines(&log_lines).contains(&REFUSED_LINE.to_owned()));
    }

    #[test]
    #[ignore = "needs dbus-daemon: run with --ignored on Linux"]
    fn the_screen_readers_switch_reaches_the_slot() {
        let (_daemon, address) = private_bus();
        let status = zbus::block_on(async {
            zbus::connection::Builder::address(address.clone())?
                .name("org.a11y.Bus")?
                .serve_at("/org/a11y/bus", FakeStatus { enabled: true })?
                .build()
                .await
        })
        .expect("the fake launcher is on the bus");
        let (wakes_tx, wakes) = std::sync::mpsc::sync_channel(8);
        let slot = SettingsSlot::new(Arc::new(move || {
            let _ = wakes_tx.try_send(());
        }));
        let (log_lines, log) = recording_log();
        let mut thread = DbusThread::spawn(Arc::clone(&slot), Arc::new(log), HANG_GUARD, {
            let address = address.clone();
            move |client, stop| portal::serve_at(&Bus::At(address), client, stop)
        });
        wakes
            .recv_timeout(HANG_GUARD)
            .expect("the read woke the UI thread");
        let _ = slot.take();
        assert_eq!(slot.take_screen_reader(), Some(true));
        zbus::block_on(async {
            let iface = status
                .object_server()
                .interface::<_, FakeStatus>("/org/a11y/bus")
                .await?;
            let mut fake = iface.get_mut().await;
            fake.enabled = false;
            fake.is_enabled_changed(iface.signal_emitter()).await
        })
        .expect("the change is sent");
        wakes
            .recv_timeout(HANG_GUARD)
            .expect("the change woke the UI thread");
        let _ = slot.take();
        assert_eq!(slot.take_screen_reader(), Some(false));
        thread.close();
        assert!(
            !lines(&log_lines).contains(&REFUSED_LINE.to_owned()),
            "nothing refused"
        );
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
