use crate::host::viewport::{MAX_SURFACE_SIDE_PX, Viewport};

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

#[test]
fn a_default_configure_is_unscaled_and_shown() {
    let asked = Configure::default();
    assert_eq!((asked.width, asked.height), (0, 0));
    assert_eq!(asked.scale, UNSCALED);
    assert!(!asked.suspended);
    let mut size = WindowSize::default();
    assert_eq!(
        size.configure(asked.width, asked.height, asked.scale),
        Configured::Resized(viewport(1024, 720)),
        "a shell that starts from the default configure draws"
    );
}
