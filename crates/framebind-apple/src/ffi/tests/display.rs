//! Density, display settings, the active window and the page colours, through the exports.

use framebind_core::Density;

use super::*;
use crate::codes::{
    DENSITY_COMPACT, DENSITY_TOUCH, DISPLAY_INCREASE_CONTRAST, DISPLAY_POWER_SAVING,
    DISPLAY_REDUCE_MOTION, DISPLAY_REDUCE_TRANSPARENCY,
};

fn display_host() -> (i64, DisplaySignals) {
    APP_MODE.set(AppMode::Display);
    let host = new_host();
    APP_MODE.set(AppMode::Declared);
    let signals = ENV_DISPLAY.take().expect("the root kept the signals");
    (host, signals)
}

fn read<T: Clone + 'static>(host: i64, signal: Signal<T>) -> T {
    host_of(host)
        .expect("a live host")
        .core_mut()
        .app_mut()
        .update(|| signal.get_untracked())
}

fn settings(host: i64, signals: DisplaySignals) -> [bool; 4] {
    [
        read(host, signals.reduce_transparency),
        read(host, signals.increase_contrast),
        read(host, signals.power_saving),
        read(host, signals.reduce_motion),
    ]
}

#[test]
fn a_plain_caret_has_no_handle() {
    let (host, signals) = display_host();
    assert!(!read(host, signals.caret_handle), "from the host's start");
    framebind_host_destroy(host);
}

#[test]
fn density_codes_reach_env() {
    let (host, signals) = display_host();
    assert_eq!(read(host, signals.density), Density::Touch, "the start");
    take_lines();
    assert!(framebind_host_set_density(host, DENSITY_COMPACT));
    assert_eq!(read(host, signals.density), Density::Compact);
    assert_eq!(lines_of(LOG_INFO), vec!["density=compact"]);
    assert!(
        !framebind_host_set_density(host, DENSITY_COMPACT),
        "the same code is no change"
    );
    assert!(lines_of(LOG_INFO).is_empty(), "and logs nothing");
    assert!(framebind_host_set_density(host, DENSITY_TOUCH));
    assert_eq!(read(host, signals.density), Density::Touch);
    assert_eq!(lines_of(LOG_INFO), vec!["density=touch"]);
    framebind_host_destroy(host);
}

#[test]
fn unknown_density_code_is_refused() {
    let (host, signals) = display_host();
    assert!(framebind_host_set_density(host, DENSITY_COMPACT));
    take_lines();
    for code in [-1, 2, 3, 100, i32::MIN, i32::MAX] {
        assert!(!framebind_host_set_density(host, code), "code {code}");
        assert_eq!(
            read(host, signals.density),
            Density::Compact,
            "code {code} changes nothing"
        );
    }
    assert!(take_lines().is_empty(), "a refusal logs nothing");
    framebind_host_destroy(host);
}

#[test]
fn display_flags_reach_env() {
    let (host, signals) = display_host();
    assert_eq!(settings(host, signals), [false; 4], "the start");
    take_lines();
    for (flags, expected) in [
        (DISPLAY_REDUCE_TRANSPARENCY, [true, false, false, false]),
        (DISPLAY_INCREASE_CONTRAST, [false, true, false, false]),
        (DISPLAY_POWER_SAVING, [false, false, true, false]),
        (DISPLAY_REDUCE_MOTION, [false, false, false, true]),
        (
            DISPLAY_REDUCE_TRANSPARENCY
                | DISPLAY_INCREASE_CONTRAST
                | DISPLAY_POWER_SAVING
                | DISPLAY_REDUCE_MOTION,
            [true; 4],
        ),
        (0, [false; 4]),
    ] {
        assert!(framebind_host_set_display(host, flags), "flags {flags}");
        assert_eq!(settings(host, signals), expected, "flags {flags}");
        assert_eq!(
            lines_of(LOG_INFO),
            vec![format!("display={flags}")],
            "one line, the bits only"
        );
        assert!(
            !framebind_host_set_display(host, flags),
            "the same flags are no change"
        );
        assert!(lines_of(LOG_INFO).is_empty(), "and log nothing");
    }
    framebind_host_destroy(host);
}

#[test]
fn unknown_display_bits_are_refused() {
    let (host, signals) = display_host();
    take_lines();
    for flags in [16, 32, 1 << 31, u32::MAX, DISPLAY_REDUCE_TRANSPARENCY | 16] {
        assert!(!framebind_host_set_display(host, flags), "flags {flags}");
        assert_eq!(
            settings(host, signals),
            [false; 4],
            "flags {flags} change none of the four, not even a known bit beside the unknown one"
        );
    }
    assert!(take_lines().is_empty(), "a refusal logs nothing");
    framebind_host_destroy(host);
}

#[test]
fn power_saving_flag_clears_with_the_others() {
    let (host, signals) = display_host();
    assert!(framebind_host_set_display(
        host,
        DISPLAY_POWER_SAVING | DISPLAY_INCREASE_CONTRAST
    ));
    assert!(framebind_host_set_display(host, DISPLAY_INCREASE_CONTRAST));
    assert_eq!(
        settings(host, signals),
        [false, true, false, false],
        "a bit that is gone is off"
    );
    framebind_host_destroy(host);
}

#[test]
fn the_text_settings_reach_the_app_once() {
    let (host, signals) = display_host();
    assert!(framebind_host_config(host, 2.0, 1.0, 0, false));
    // The largest accessibility size of iOS is a little above the largest font scale.
    for (sent, expected) in [(1.35, 1.35), (0.82, 0.82), (3.12, 3.0), (1.0, 1.0)] {
        assert!(framebind_host_config(host, 2.0, sent, 0, false), "{sent}");
        assert_eq!(read(host, signals.font_scale), expected, "{sent}");
        assert!(!framebind_host_config(host, 2.0, sent, 0, false), "{sent}");
    }
    for weight in [300, 0] {
        assert!(framebind_host_config(host, 2.0, 1.0, weight, false));
        assert!(!framebind_host_config(host, 2.0, 1.0, weight, false));
    }
    framebind_host_destroy(host);
}

/// The export, the signal it writes and the name it logs.
type WindowCall = (
    extern "C" fn(i64, bool) -> bool,
    fn(&DisplaySignals) -> Signal<bool>,
    &'static str,
);

const WINDOW_CALLS: [WindowCall; 2] = [
    (
        framebind_host_set_window_active,
        |s| s.window_active,
        "window_active",
    ),
    (
        framebind_host_set_window_focused,
        |s| s.window_focused,
        "window_focused",
    ),
];

#[test]
fn a_window_state_reaches_env_once() {
    for (n, (tell, signal, name)) in WINDOW_CALLS.into_iter().enumerate() {
        let other = WINDOW_CALLS[1 - n].1;
        let (host, signals) = display_host();
        assert!(read(host, signal(&signals)), "{name}: true at the start");
        take_lines();
        assert!(!tell(host, true), "{name}: the start value is no change");
        assert!(
            !host_of(host).expect("a live host").core_mut().frame_due,
            "{name}: and wants no frame"
        );
        for on in [false, true] {
            assert!(tell(host, on), "{name}");
            assert_eq!(read(host, signal(&signals)), on, "{name}");
            assert!(read(host, other(&signals)), "{name}: it alone");
            {
                let mut live = host_of(host).expect("a live host");
                assert!(live.core_mut().frame_due, "{name}: a change wants a frame");
                live.core_mut().frame_due = false;
            }
            assert_eq!(
                lines_of(LOG_INFO),
                vec![format!("{name}={on}")],
                "one line, the value only"
            );
            assert!(!tell(host, on), "{name}: the same value is no change");
            assert!(
                !host_of(host).expect("a live host").core_mut().frame_due,
                "{name}: and wants no frame"
            );
            assert!(lines_of(LOG_INFO).is_empty(), "{name}: and logs nothing");
        }
        framebind_host_destroy(host);
    }
}

#[test]
fn a_window_state_refuses_a_dead_handle() {
    let host = new_host();
    framebind_host_destroy(host);
    take_lines();
    for (tell, _, name) in WINDOW_CALLS {
        for handle in [0, host] {
            for on in [false, true] {
                assert!(!tell(handle, on), "{name}");
            }
        }
    }
    assert!(take_lines().is_empty(), "a refusal logs nothing");
}

/// Unequal channels, so that a wrong byte order shows.
const PAGE_LIGHT: u32 = 0xC9_CA_CB_FF;
const PAGE_DARK: u32 = 0x09_12_1B_FF;

#[test]
fn page_color_is_red_first_and_alpha_last() {
    APP_MODE.set(AppMode::PageColors);
    let host = new_host();
    APP_MODE.set(AppMode::Declared);
    assert_eq!(framebind_host_page_color(host, false), PAGE_LIGHT);
    assert_eq!(framebind_host_page_color(host, true), PAGE_DARK);
    framebind_host_destroy(host);
}

#[test]
fn page_color_defaults_to_white_and_black() {
    let host = new_host();
    assert_eq!(framebind_host_page_color(host, false), 0xFF_FF_FF_FF);
    assert_eq!(framebind_host_page_color(host, true), 0x00_00_00_FF);
    framebind_host_destroy(host);
}

#[test]
fn page_color_follows_the_density() {
    APP_MODE.set(AppMode::PageColors);
    let host = new_host();
    APP_MODE.set(AppMode::Declared);
    assert!(framebind_host_set_density(host, DENSITY_COMPACT));
    assert_eq!(framebind_host_page_color(host, false), 0xEC_ED_EE_FF);
    assert_eq!(framebind_host_page_color(host, true), 0x1E_1F_20_FF);
    assert!(framebind_host_set_density(host, DENSITY_TOUCH));
    assert_eq!(framebind_host_page_color(host, false), PAGE_LIGHT);
    framebind_host_destroy(host);
}

#[test]
fn page_color_follows_the_drawn_page() {
    let (fake, _probe) = FakeBackend::new();
    let (host, _clock) = gallery_host(780, 1688, fake);
    let drawn = host_of(host)
        .expect("a live host")
        .core_mut()
        .page_color(false);
    let packed = u32::from_be_bytes([drawn.0, drawn.1, drawn.2, drawn.3]);
    assert_eq!(framebind_host_page_color(host, false), packed);
    assert_ne!(
        packed, 0xFF_FF_FF_FF,
        "the gallery's page is its own colour, not the fallback white"
    );
    framebind_host_destroy(host);
}

#[test]
fn a_zero_or_destroyed_handle_takes_no_setting() {
    let host = new_host();
    framebind_host_destroy(host);
    for handle in [0, host] {
        assert!(!framebind_host_set_density(handle, DENSITY_COMPACT));
        assert!(!framebind_host_set_display(
            handle,
            DISPLAY_REDUCE_TRANSPARENCY
        ));
        assert_eq!(framebind_host_page_color(handle, false), 0);
        assert_eq!(framebind_host_page_color(handle, true), 0);
    }
}

#[test]
fn repeated_settings_and_page_color_allocate_nothing() {
    let (host, _signals) = display_host();
    assert!(framebind_host_set_density(host, DENSITY_COMPACT));
    assert!(framebind_host_set_display(host, DISPLAY_INCREASE_CONTRAST));
    assert!(framebind_host_set_window_active(host, false));
    assert!(framebind_host_set_window_focused(host, false));
    assert_eq!(
        heap::ops_here(|| {
            framebind_host_set_density(host, DENSITY_COMPACT);
            framebind_host_set_display(host, DISPLAY_INCREASE_CONTRAST);
            framebind_host_set_window_active(host, false);
            framebind_host_set_window_focused(host, false);
        }),
        0,
        "a repeat of what is set"
    );
    assert_eq!(
        heap::ops_here(|| {
            framebind_host_page_color(host, false);
            framebind_host_page_color(host, true);
        }),
        0,
        "the shell asks every frame"
    );
    framebind_host_destroy(host);
}
