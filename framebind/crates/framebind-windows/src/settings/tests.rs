//! The settings' checks: each value's documented numbers, the defaults, and the refusals.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{BuildCx, Signal};
use framebind_host::AppConfig;
use framebind_host::driver::testing::{self, Fixture};

use super::{HCF_HIGHCONTRASTON, MAX_TEXT_SCALE, MIN_TEXT_SCALE, Readings, WindowsSettings};
use crate::input::{FIELD_KEYS, WindowsInput};
use crate::test_support::fonts;

fn of(readings: Readings) -> WindowsSettings {
    WindowsSettings::of(readings)
}

#[test]
fn nothing_read_is_the_defaults() {
    let settings = of(Readings::default());
    assert_eq!(settings, WindowsSettings::default());
    assert!(!settings.dark);
    assert!((settings.text_scale - 1.0).abs() < f32::EPSILON);
}

#[test]
fn the_registry_switches_take_zero_and_one_only() {
    let dark = |value| {
        of(Readings {
            apps_use_light_theme: Some(value),
            ..Readings::default()
        })
        .dark
    };
    assert!(dark(0), "0 is dark");
    assert!(!dark(1));
    assert!(!dark(2), "an undocumented number keeps the default");
    assert!(!dark(u32::MAX));
    // A refusal and the default read the same through `of`, so the switch itself is asked.
    for refused in [2, 7, u32::MAX] {
        assert_eq!(super::registry_flag(refused), None, "{refused}");
    }
    assert_eq!(super::registry_flag(0), Some(false));
    assert_eq!(super::registry_flag(1), Some(true));
    let clear = |value| {
        of(Readings {
            enable_transparency: Some(value),
            ..Readings::default()
        })
        .reduce_transparency
    };
    assert!(clear(0), "transparency off");
    assert!(!clear(1));
    assert!(!clear(7));
}

#[test]
fn high_contrast_is_its_flag_alone() {
    let contrast = |flags| {
        of(Readings {
            high_contrast_flags: Some(flags),
            ..Readings::default()
        })
        .high_contrast
    };
    assert!(contrast(1));
    assert!(contrast(0xFFFF_FFFF));
    assert!(!contrast(0));
    assert!(!contrast(0xFFFF_FFFE), "other flags without it");
}

#[test]
fn animations_off_reduce_motion() {
    let reduce = |animate| {
        of(Readings {
            client_area_animation: Some(animate),
            ..Readings::default()
        })
        .reduce_motion
    };
    assert!(reduce(false));
    assert!(!reduce(true));
}

#[test]
fn the_text_scale_is_held_to_windows_range() {
    let scale = |value| {
        of(Readings {
            text_scale: Some(value),
            ..Readings::default()
        })
        .text_scale
    };
    assert!((scale(1.5) - 1.5).abs() < f32::EPSILON);
    assert!((scale(0.1) - MIN_TEXT_SCALE).abs() < f32::EPSILON);
    assert!((scale(-3.0) - MIN_TEXT_SCALE).abs() < f32::EPSILON);
    assert!((scale(40.0) - MAX_TEXT_SCALE).abs() < f32::EPSILON);
    assert!((scale(f64::MAX) - MAX_TEXT_SCALE).abs() < f32::EPSILON);
    assert!((scale(f64::NAN) - 1.0).abs() < f32::EPSILON, "refused");
    assert!((scale(f64::INFINITY) - 1.0).abs() < f32::EPSILON, "refused");
}

#[test]
fn the_energy_saver_takes_zero_and_one_only() {
    let saving = |flag| {
        of(Readings {
            system_status_flag: Some(flag),
            ..Readings::default()
        })
        .power_saving
    };
    assert!(saving(1));
    assert!(!saving(0));
    assert!(!saving(255), "an undocumented number keeps the default");
}

/// The values of `Env` the settings write, as the app's root read them.
#[derive(Clone, Copy)]
struct Seen {
    system_dark: Signal<bool>,
    font_scale: Signal<f32>,
    increase_contrast: Signal<bool>,
    system_reduce_motion: Signal<bool>,
    reduce_transparency: Signal<bool>,
    power_saving: Signal<bool>,
}

fn settings_app() -> (Fixture<WindowsInput>, Seen) {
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
                reduce_transparency: env.reduce_transparency,
                power_saving: env.power_saving,
            }));
            cx.element()
        }
    });
    let fixture = testing::fixture_with(fonts(), config, FIELD_KEYS, WindowsInput::new());
    (fixture, seen.get().expect("the root was built"))
}

fn read<T: Clone + 'static>(fixture: &mut Fixture<WindowsInput>, signal: Signal<T>) -> T {
    fixture
        .driver
        .core
        .app_mut()
        .update(|| signal.get_untracked())
}

#[test]
fn applied_settings_reach_the_app_once() {
    let (mut fixture, seen) = settings_app();
    let settings = of(Readings {
        apps_use_light_theme: Some(0),
        enable_transparency: Some(0),
        high_contrast_flags: Some(HCF_HIGHCONTRASTON),
        client_area_animation: Some(false),
        text_scale: Some(1.5),
        system_status_flag: Some(1),
    });
    assert!(
        settings.apply(&mut fixture.driver),
        "a change wants a frame"
    );
    assert!(
        !settings.apply(&mut fixture.driver),
        "the same again changes nothing"
    );
    assert!(read(&mut fixture, seen.system_dark));
    assert!((read(&mut fixture, seen.font_scale) - 1.5).abs() < f32::EPSILON);
    assert!(read(&mut fixture, seen.increase_contrast));
    assert!(read(&mut fixture, seen.system_reduce_motion));
    assert!(read(&mut fixture, seen.reduce_transparency));
    assert!(read(&mut fixture, seen.power_saving));
    let back = WindowsSettings::default();
    assert!(back.apply(&mut fixture.driver));
    assert!(!read(&mut fixture, seen.system_dark), "light again");
}

#[test]
fn the_watches_end_before_the_window_is_destroyed() {
    use std::cell::RefCell;

    struct Watch(Rc<RefCell<Vec<&'static str>>>);
    impl Drop for Watch {
        fn drop(&mut self) {
            self.0.borrow_mut().push("watch ended");
        }
    }
    let order = Rc::new(RefCell::new(Vec::new()));
    let watches = RefCell::new(Some(Watch(Rc::clone(&order))));
    super::end_watches_then(&watches, || order.borrow_mut().push("destroyed"));
    assert_eq!(*order.borrow(), ["watch ended", "destroyed"]);
    assert!(watches.borrow().is_none());
    super::end_watches_then(&watches, || order.borrow_mut().push("destroyed"));
    assert_eq!(order.borrow().len(), 3, "a second end has nothing to end");
}

fn power_setting(guid: [u8; 16], length: u32, value: u32) -> [u8; super::POWER_SETTING_BYTES] {
    let mut bytes = [0u8; super::POWER_SETTING_BYTES];
    bytes[..16].copy_from_slice(&guid);
    bytes[16..20].copy_from_slice(&length.to_le_bytes());
    bytes[20..].copy_from_slice(&value.to_le_bytes());
    bytes
}

#[test]
fn the_energy_saver_notice_is_checked() {
    use super::{POWER_SAVING_STATUS_BYTES, energy_saver_of};
    assert_eq!(
        energy_saver_of(&power_setting(POWER_SAVING_STATUS_BYTES, 4, 1)),
        Some(true)
    );
    assert_eq!(
        energy_saver_of(&power_setting(POWER_SAVING_STATUS_BYTES, 4, 0)),
        Some(false)
    );
    assert_eq!(
        energy_saver_of(&power_setting(POWER_SAVING_STATUS_BYTES, 4, 2)),
        None,
        "not 0 or 1"
    );
    assert_eq!(
        energy_saver_of(&power_setting(POWER_SAVING_STATUS_BYTES, 8, 1)),
        None,
        "length"
    );
    assert_eq!(
        energy_saver_of(&power_setting([0; 16], 4, 1)),
        None,
        "another setting"
    );
}

#[test]
fn the_first_energy_saver_notice_is_silent_and_a_change_is_told() {
    let mut saver = super::EnergySaver::default();
    assert!(
        !saver.notice(false),
        "the notice right after the registration"
    );
    assert!(!saver.notice(false), "the same value");
    assert!(saver.notice(true), "a change");
    assert!(!saver.notice(true));
    assert!(saver.notice(false));
}
