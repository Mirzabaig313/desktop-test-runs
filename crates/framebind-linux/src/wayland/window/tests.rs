use std::path::Path;

use super::*;
use framebind_host::app_config::WindowIdentity;
use framebind_host::driver::Configure;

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

#[test]
fn the_toplevel_gets_the_identity() {
    let identity = WindowIdentity::new("Framebind Gallery", "dev.framebind.gallery");
    let program = Path::new("/opt/app/framebind-gallery-desktop");
    assert_eq!(
        window_names(Some(identity), Some(program)),
        (
            "Framebind Gallery".to_owned(),
            "dev.framebind.gallery".to_owned()
        )
    );
}

#[test]
fn the_file_name_is_the_fallback() {
    let program = Path::new("/opt/app/framebind-gallery-desktop");
    let name = "framebind-gallery-desktop".to_owned();
    assert_eq!(window_names(None, Some(program)), (name.clone(), name));
    let fallback = FALLBACK_APP_NAME.to_owned();
    assert_eq!(window_names(None, None), (fallback.clone(), fallback));
}

#[test]
fn a_bad_identity_is_never_sent() {
    let program = Path::new("/opt/app/framebind-gallery-desktop");
    let name = "framebind-gallery-desktop".to_owned();
    for bad in [
        WindowIdentity::new("A & B", "dev.framebind.gallery"),
        WindowIdentity::new("Gallery", "gallery"),
    ] {
        assert_eq!(
            window_names(Some(bad), Some(program)),
            (name.clone(), name.clone())
        );
    }
}
