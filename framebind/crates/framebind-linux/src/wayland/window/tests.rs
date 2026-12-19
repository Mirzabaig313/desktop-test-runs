use framebind_host::host::viewport::{MAX_SURFACE_SIDE_PX, Viewport};

use std::path::Path;

use super::*;

fn viewport(width_px: u32, height_px: u32) -> Viewport {
    Viewport {
        width_px,
        height_px,
        scale: 1.0,
    }
}

#[test]
fn a_first_zero_configure_takes_the_default() {
    let mut size = WindowSize::default();
    assert_eq!(
        size.configure(0, 0, 1.0),
        Configured::Resized(viewport(1024, 720))
    );
}

#[test]
fn a_configure_of_zero_keeps_the_last_size() {
    let mut size = WindowSize::default();
    assert_eq!(
        size.configure(800, 600, 1.0),
        Configured::Resized(viewport(800, 600))
    );
    assert_eq!(size.configure(0, 0, 1.0), Configured::Same);
    assert_eq!(
        size.configure(0, 500, 1.0),
        Configured::Resized(viewport(800, 500)),
        "a zero side alone keeps that side"
    );
}

#[test]
fn a_configure_above_the_bound_is_refused() {
    let mut size = WindowSize::default();
    size.configure(800, 600, 1.0);
    let past = i32::try_from(MAX_SURFACE_SIDE_PX + 1).expect("the bound fits an i32");
    assert_eq!(size.configure(past, 600, 1.0), Configured::Refused);
    assert_eq!(size.configure(800, past, 1.0), Configured::Refused);
    assert_eq!(size.configure(-1, 600, 1.0), Configured::Refused);
    assert_eq!(
        size.configure(0, 0, 1.0),
        Configured::Same,
        "a refused size leaves the last one"
    );
}

#[test]
fn a_bad_scale_is_refused() {
    let mut size = WindowSize::default();
    assert_eq!(size.configure(800, 600, f32::NAN), Configured::Refused);
    assert_eq!(size.configure(800, 600, 0.0), Configured::Refused);
}

#[test]
fn the_same_size_again_is_no_change() {
    let mut size = WindowSize::default();
    size.configure(800, 600, 1.0);
    assert_eq!(size.configure(800, 600, 1.0), Configured::Same);
}

/// The states array as the compositor sends it.
fn states(of: &[u32]) -> Vec<u8> {
    of.iter().flat_map(|state| state.to_ne_bytes()).collect()
}

#[test]
fn a_suspended_state_is_read() {
    // Maximized, activated, suspended.
    assert!(is_suspended(&states(&[1, 4, 9])));
    assert!(!is_suspended(&states(&[1, 4])));
    assert!(!is_suspended(&[]));
}

#[test]
fn a_malformed_states_array_is_not_suspended() {
    let mut cut = states(&[4, 9]);
    cut.pop();
    assert!(!is_suspended(&cut), "half a state is none");
    let shifted = [&[0_u8], states(&[9]).as_slice()].concat();
    assert!(!is_suspended(&shifted), "states start at the first byte");
    assert!(!is_suspended(&states(&[
        u32::MAX,
        0x0900_0000,
        0x0009_0000
    ])));
}

#[test]
fn the_app_name_is_the_program_file_name() {
    let path = Path::new("/opt/app/framebind-gallery-desktop");
    assert_eq!(app_name(Some(path)), "framebind-gallery-desktop");
}

#[test]
fn an_unusable_program_name_falls_back() {
    assert_eq!(app_name(None), FALLBACK_APP_NAME);
    assert_eq!(app_name(Some(Path::new("/"))), FALLBACK_APP_NAME);
    assert_eq!(
        app_name(Some(Path::new("/tmp/has space"))),
        FALLBACK_APP_NAME
    );
    let long = "a".repeat(MAX_APP_NAME_BYTES + 1);
    assert_eq!(app_name(Some(Path::new(&long))), FALLBACK_APP_NAME);
    let longest = "a".repeat(MAX_APP_NAME_BYTES);
    assert_eq!(app_name(Some(Path::new(&longest))), longest);
}

#[test]
fn an_event_for_an_unknown_window_is_dropped() {
    let mut window = OnlyWindow::new(WindowId::FIRST, Configure::default());
    assert_eq!(window.id(), WindowId::FIRST);
    assert_eq!(window.find(WindowId(0)), None);
    assert_eq!(window.find(WindowId(2)), None);
    let asked = Configure {
        width: 800,
        ..Configure::default()
    };
    *window.find(WindowId::FIRST).expect("the open window") = asked;
    assert_eq!(*window.get(), asked, "its own event reaches it");
    assert_eq!(*window.get_mut(), asked);
}
