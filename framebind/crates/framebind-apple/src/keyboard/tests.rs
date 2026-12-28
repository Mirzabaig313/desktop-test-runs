use super::KeyboardPlace;

fn covered(view_height: f32, screen_bottom: f32, top: f32, bottom: f32) -> i32 {
    KeyboardPlace {
        view_height,
        screen_bottom,
        top,
        bottom,
    }
    .covered_px()
}

#[test]
fn a_docked_keyboard_covers_the_bottom() {
    assert_eq!(covered(2532.0, 2532.0, 1524.0, 2532.0), 1008);
    assert_eq!(covered(2532.0, 2532.0, 1524.4, 2531.6), 1008, "rounded up");
    assert_eq!(covered(1170.0, 1170.0, 543.0, 1170.0), 627, "landscape");
}

#[test]
fn the_bar_of_a_hardware_keyboard_covers_what_shows_of_it() {
    assert_eq!(covered(2360.0, 2360.0, 2222.0, 2900.0), 138);
}

#[test]
fn no_keyboard_covers_nothing() {
    assert_eq!(covered(2532.0, 2532.0, 0.0, 0.0), 0);
    assert_eq!(covered(2532.0, 2532.0, 2532.0, 3540.0), 0, "below");
}

#[test]
fn a_floating_or_undocked_keyboard_covers_nothing() {
    assert_eq!(covered(2360.0, 2360.0, 1200.0, 1900.0), 0);
}

#[test]
fn a_window_above_the_screens_bottom_is_covered_less() {
    // The window ends 300 px above the screen's bottom.
    assert_eq!(covered(1500.0, 1800.0, 1000.0, 1800.0), 500);
    assert_eq!(covered(1500.0, 1800.0, 1600.0, 1800.0), 0, "not reached");
    // The keyboard floats over the window's bottom edge.
    assert_eq!(covered(1500.0, 1800.0, 1000.0, 1600.0), 0);
}

#[test]
fn a_keyboard_over_the_whole_view_covers_its_height() {
    assert_eq!(covered(400.0, 900.0, -100.0, 900.0), 400);
}

#[test]
fn hostile_values_cover_nothing() {
    let good = [2000.0, 2000.0, 1000.0, 2000.0];
    for at in 0..4 {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut v = good;
            v[at] = bad;
            assert_eq!(covered(v[0], v[1], v[2], v[3]), 0, "{at}: {bad}");
        }
    }
    assert_eq!(covered(-2000.0, 2000.0, 1000.0, 2000.0), 0);
    assert_eq!(covered(2000.0, 2000.0, 2000.0, 1000.0), 0, "upside down");
}
